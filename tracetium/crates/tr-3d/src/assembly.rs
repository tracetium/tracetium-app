//! PCB assembly → STEP AP214 export by direct entity-graph construction.
//!
//! The board is written as an extruded B-rep ([`crate::brep::extrude`]);
//! component models are parsed, renumbered and merged into the output graph
//! once per distinct model, then instanced with
//! NEXT_ASSEMBLY_USAGE_OCCURRENCE + CONTEXT_DEPENDENT_SHAPE_REPRESENTATION
//! (REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION over an
//! ITEM_DEFINED_TRANSFORMATION) – the standard AP214 assembly mechanism.

use crate::brep::{self, Profile, Writer};
use crate::geom::{v3, Transform, V3};
use crate::p21::{Param, Record, StepFile};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

/// Board description (millimetres). Bottom face at z = 0, top face at z = thickness.
#[derive(Clone, Debug)]
pub struct BoardSpec {
    pub name: String,
    pub outline: Profile,
    /// Through cutouts (milled slots, non-plated holes of any shape …).
    pub cutouts: Vec<Profile>,
    /// Round drilled holes: (x, y, diameter).
    pub holes: Vec<(f64, f64, f64)>,
    /// Oblong (routed) holes: (x1, y1, x2, y2, width) – centre line and width.
    pub slots: Vec<(f64, f64, f64, f64, f64)>,
    pub thickness: f64,
    pub color: Option<[f64; 3]>,
}

/// Board side of a placed component.
impl BoardSpec {
    /// All profile loops of the board: outline first, then cutouts, round
    /// holes and slots (zero-size holes/slots dropped).
    pub fn loops(&self) -> Vec<Profile> {
        let mut loops: Vec<Profile> = vec![self.outline.clone()];
        loops.extend(self.cutouts.iter().cloned());
        for &(x, y, d) in &self.holes {
            if d > 0.0 {
                loops.push(brep::circle([x, y], d * 0.5));
            }
        }
        for &(x1, y1, x2, y2, wd) in &self.slots {
            if wd > 0.0 {
                loops.push(brep::slot([x1, y1], [x2, y2], wd));
            }
        }
        loops
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Top,
    Bottom,
}

/// One placed component instance.
#[derive(Clone, Debug)]
pub struct Placement {
    pub refdes: String,
    /// Key into the model map passed to [`export_assembly`].
    pub model: String,
    pub x: f64,
    pub y: f64,
    /// Rotation about board +Z in degrees, applied after the bottom-side flip.
    pub rotation_deg: f64,
    pub side: Side,
    /// Model offset/rotation relative to the footprint origin (applied first).
    pub model_offset: Transform,
}

impl Placement {
    /// Full model → board transform:
    /// `T(x, y, z_side) · Rz(rotation) · Flip(side) · model_offset`,
    /// where the bottom-side flip is a 180° rotation about the footprint Y
    /// axis (mirrors footprint X, model +Z points to board −Z).
    pub fn transform(&self, board_thickness: f64) -> Transform {
        let (z, flip) = match self.side {
            Side::Top => (board_thickness, Transform::IDENTITY),
            Side::Bottom => (0.0, Transform::rot_y(180.0)),
        };
        Transform::translation(v3(self.x, self.y, z))
            .then_after(&Transform::rot_z(self.rotation_deg))
            .then_after(&flip)
            .then_after(&self.model_offset)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExportError {
    MissingModel {
        refdes: String,
        model: String,
    },
    NoRootProduct {
        model: String,
    },
    BadBoard(String),
    /// Nothing can be placed in the file; the reasons.
    Empty(String),
    /// Writing the output failed.
    Io(String),
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExportError::MissingModel { refdes, model } => {
                write!(f, "{refdes}: model '{model}' not provided")
            }
            ExportError::NoRootProduct { model } => write!(
                f,
                "model '{model}': no root product with a shape representation"
            ),
            ExportError::BadBoard(m) => write!(f, "board: {m}"),
            ExportError::Empty(m) => write!(f, "nothing to export – {m}"),
            ExportError::Io(m) => write!(f, "write: {m}"),
        }
    }
}
impl std::error::Error for ExportError {}

#[derive(Debug, Default, Clone)]
pub struct ExportReport {
    pub entities: usize,
    pub models_merged: usize,
    /// Merged models with damaged records outside the shape removed ([`crate::vet::prune`]).
    pub models_pruned: usize,
    pub instances: usize,
    pub skipped: Vec<String>,
    pub warnings: Vec<String>,
    /// Parts generated straight into the output ([`GeneratedPart`]).
    pub generated: usize,
    /// Output size (streaming exports).
    pub bytes: u64,
    /// Geometry instances saved by sharing identical points / directions / vectors.
    pub shared: u64,
}

/// Location of a product's shape inside a merged graph.
#[derive(Debug, Clone, Copy)]
pub struct RootShape {
    pub pd: u64,
    pub rep: u64,
}

/// Find root PRODUCT_DEFINITIONs (not the child of any assembly usage) that
/// carry a shape representation.
pub fn find_roots(f: &StepFile) -> Vec<RootShape> {
    let mut children = HashSet::new();
    for r in f.entities.values() {
        for leaf in r.type_names() {
            if leaf.ends_with("USAGE_OCCURRENCE")
                || leaf == "ASSEMBLY_COMPONENT_USAGE"
                || leaf == "PRODUCT_DEFINITION_USAGE"
            {
                if let Some(c) = r
                    .part(leaf)
                    .and_then(|p| p.params.get(4))
                    .and_then(|p| p.as_ref_id())
                {
                    children.insert(c);
                }
            }
        }
    }
    let mut pds_of: HashMap<u64, u64> = HashMap::new(); // PDS -> PD
    for (id, r) in &f.entities {
        if let Some(p) = r.part("PRODUCT_DEFINITION_SHAPE") {
            if let Some(d) = p.params.get(2).and_then(|p| p.as_ref_id()) {
                pds_of.insert(*id, d);
            }
        }
    }
    let mut out = vec![];
    for r in f.entities.values() {
        if let Some(p) = r.part("SHAPE_DEFINITION_REPRESENTATION") {
            let (Some(pds), Some(rep)) = (
                p.params.first().and_then(|p| p.as_ref_id()),
                p.params.get(1).and_then(|p| p.as_ref_id()),
            ) else {
                continue;
            };
            if let Some(&pd) = pds_of.get(&pds) {
                if f.get(pd).is_some_and(|r| r.is("PRODUCT_DEFINITION"))
                    && f.get(rep).is_some()
                    && !children.contains(&pd)
                {
                    out.push(RootShape { pd, rep });
                }
            }
        }
    }
    out.sort_by_key(|r| r.pd);
    out.dedup_by_key(|r| r.pd);
    out
}

/// Length unit scale (to mm) of the first length unit in the file, if recognisable.
pub fn length_unit_mm(f: &StepFile) -> Option<f64> {
    crate::units::file_unit_mm(f)
}

/// Copy all entities of `src` into `w` with fresh ids. Returns old→new id map.
/// Placeholder id for references to entities missing in a merged model;
/// replaced by `$` before the record is written (an `#0` would make the
/// whole output invalid).
const DANGLING: u64 = u64::MAX;

fn unset_param(p: &mut Param) {
    match p {
        Param::Ref(DANGLING) => *p = Param::Unset,
        Param::List(l) => l.iter_mut().for_each(unset_param),
        Param::Typed(_, b) => unset_param(b),
        _ => {}
    }
}

fn unset_dangling(r: &mut Record) {
    match r {
        Record::Simple(p) => p.params.iter_mut().for_each(unset_param),
        Record::Complex(ps) => ps
            .iter_mut()
            .for_each(|p| p.params.iter_mut().for_each(unset_param)),
    }
}

/// Number of references in `f` to entities it does not contain.
pub fn dangling_refs(f: &StepFile) -> usize {
    let mut n = 0;
    for r in f.entities.values() {
        r.for_each_ref(&mut |x| {
            if !f.entities.contains_key(&x) {
                n += 1;
            }
        });
    }
    n
}

pub fn merge_graph(w: &mut Writer, src: &StepFile) -> HashMap<u64, u64> {
    let base = w.reserve(src.entities.len() as u64);
    let map: HashMap<u64, u64> = src
        .entities
        .keys()
        .enumerate()
        .map(|(i, &id)| (id, base + i as u64))
        .collect();
    for (id, rec) in &src.entities {
        let mut r = rec.clone();
        r.map_refs(&|x| *map.get(&x).unwrap_or(&DANGLING));
        unset_dangling(&mut r);
        w.insert(map[id], r);
    }
    map
}

pub(crate) fn rep_context_in(f: &StepFile, rep: u64) -> Option<u64> {
    match f.entities.get(&rep)? {
        Record::Simple(p) => p.params.get(2)?.as_ref_id(),
        Record::Complex(ps) => ps
            .iter()
            .find(|p| p.name == "REPRESENTATION")?
            .params
            .get(2)?
            .as_ref_id(),
    }
}

/// Push `item` onto the items list of a representation record.
fn push_rep_item(rec: &mut Record, item: u64) {
    let items = match rec {
        Record::Simple(p) => p.params.get_mut(1),
        Record::Complex(ps) => ps
            .iter_mut()
            .find(|p| p.name == "REPRESENTATION")
            .and_then(|p| p.params.get_mut(1)),
    };
    if let Some(Param::List(items)) = items {
        items.push(Param::Ref(item));
    }
}

/// Copy `src` into `w` with fresh ids (works in streaming mode: records are
/// emitted once, already edited). An identity AXIS2_PLACEMENT_3D is added to
/// the items of every `root_reps`; returns (old→new id map, that placement's id).
pub fn merge_graph_with_origin(
    w: &mut Writer,
    src: &StepFile,
    root_reps: &[u64],
) -> (HashMap<u64, u64>, u64) {
    let base = w.reserve(src.entities.len() as u64);
    let map: HashMap<u64, u64> = src
        .entities
        .keys()
        .enumerate()
        .map(|(i, &id)| (id, base + i as u64))
        .collect();
    let origin = w.axis2(V3::default(), V3::Z, V3::X);
    for (id, rec) in &src.entities {
        let mut r = rec.clone();
        r.map_refs(&|x| *map.get(&x).unwrap_or(&DANGLING));
        unset_dangling(&mut r);
        if root_reps.contains(id) {
            push_rep_item(&mut r, origin);
        }
        w.insert(map[id], r);
    }
    (map, origin)
}

/// Emits the solids of a [`GeneratedPart`] and returns them with their colours.
pub type PartBuilder<'a> = Box<dyn FnOnce(&mut Writer) -> Vec<(u64, Option<[f64; 3]>)> + 'a>;

/// A part generated straight into the output (board-frame geometry, placed
/// with the identity): layer artwork, generated bodies. `build` emits the
/// solids into the shared writer and returns them with their colours; it runs
/// when the part is written, so its data need not exist before.
pub struct GeneratedPart<'a> {
    /// Instance name (NAUO).
    pub name: String,
    /// Product id / name.
    pub product: String,
    pub build: PartBuilder<'a>,
}

/// Shared presentation style per colour (one COLOUR_RGB … PRESENTATION_STYLE_ASSIGNMENT
/// chain per distinct colour, one STYLED_ITEM per solid).
#[derive(Default)]
struct Styles {
    psa: HashMap<[u64; 3], u64>,
    styled: Vec<u64>,
}

impl Styles {
    fn style(&mut self, w: &mut Writer, item: u64, rgb: [f64; 3]) {
        let key = [rgb[0].to_bits(), rgb[1].to_bits(), rgb[2].to_bits()];
        let psa = match self.psa.get(&key) {
            Some(&p) => p,
            None => {
                let col = w.simple(
                    "COLOUR_RGB",
                    vec![
                        Param::text(""),
                        Param::Real(rgb[0]),
                        Param::Real(rgb[1]),
                        Param::Real(rgb[2]),
                    ],
                );
                let fasc = w.simple(
                    "FILL_AREA_STYLE_COLOUR",
                    vec![Param::text(""), Param::Ref(col)],
                );
                let fas = w.simple(
                    "FILL_AREA_STYLE",
                    vec![Param::text(""), Param::List(vec![Param::Ref(fasc)])],
                );
                let ssfa = w.simple("SURFACE_STYLE_FILL_AREA", vec![Param::Ref(fas)]);
                let sss = w.simple(
                    "SURFACE_SIDE_STYLE",
                    vec![Param::text(""), Param::List(vec![Param::Ref(ssfa)])],
                );
                let ssu = w.simple(
                    "SURFACE_STYLE_USAGE",
                    vec![Param::Enum("BOTH".into()), Param::Ref(sss)],
                );
                let p = w.simple(
                    "PRESENTATION_STYLE_ASSIGNMENT",
                    vec![Param::List(vec![Param::Ref(ssu)])],
                );
                self.psa.insert(key, p);
                p
            }
        };
        self.styled.push(w.simple(
            "STYLED_ITEM",
            vec![
                Param::text("color"),
                Param::List(vec![Param::Ref(psa)]),
                Param::Ref(item),
            ],
        ));
    }
}

/// Build the whole assembly. `models` maps model keys to parsed STEP files.
pub fn export_assembly(
    board: &BoardSpec,
    models: &BTreeMap<String, StepFile>,
    placements: &[Placement],
    file_name: &str,
    timestamp: &str,
) -> Result<(String, ExportReport), ExportError> {
    export_assembly_to(
        board,
        models,
        vec![],
        placements,
        file_name,
        timestamp,
        None,
    )
}

/// [`export_assembly`] with generated parts, streamed into `out` (nothing of the
/// output is kept in memory). Identical points / directions / vectors are
/// shared. Returns the report (with `bytes`).
pub fn export_assembly_to(
    board: &BoardSpec,
    models: &BTreeMap<String, StepFile>,
    generated: Vec<GeneratedPart<'_>>,
    placements: &[Placement],
    file_name: &str,
    timestamp: &str,
    out: Option<Box<dyn std::io::Write + Send>>,
) -> Result<(String, ExportReport), ExportError> {
    let mut w = Writer::streaming(&StepFile::ap214_header(file_name, timestamp), out);
    w.share_geometry(true);
    let mut rep = write_assembly(&mut w, board, models, generated, placements)?;
    let end = w
        .finish_stream()
        .map_err(|e| ExportError::Io(e.to_string()))?;
    rep.bytes = end.bytes;
    rep.shared = end.shared;
    Ok((end.text, rep))
}

/// What the boards of one output file share: contexts, colour styles and the component models written so far.
struct Shared {
    app: u64,
    ctx: u64,
    styles: Styles,
    /// Model key → the root products the model was written as (mostly one).
    merged: HashMap<String, Vec<ChildShape>>,
    /// Model key → why the model is left out.
    rejected: HashMap<String, String>,
    /// Running number of the instances (NAUO ids).
    seq: usize,
}

impl Shared {
    fn new(w: &mut Writer) -> Shared {
        Shared {
            app: w.application_context(),
            ctx: w.context_mm(1e-7),
            styles: Styles::default(),
            merged: HashMap::new(),
            rejected: HashMap::new(),
            seq: 0,
        }
    }

    /// Colours of all solids; written once, last.
    fn finish(self, w: &mut Writer) {
        if self.styles.styled.is_empty() {
            return;
        }
        w.simple(
            "MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION",
            vec![
                Param::text(""),
                Param::List(self.styles.styled.iter().map(|&s| Param::Ref(s)).collect()),
                Param::Ref(self.ctx),
            ],
        );
    }
}

/// Emit the assembly into `w` (store or stream mode).
pub fn write_assembly(
    w: &mut Writer,
    board: &BoardSpec,
    models: &BTreeMap<String, StepFile>,
    generated: Vec<GeneratedPart<'_>>,
    placements: &[Placement],
) -> Result<ExportReport, ExportError> {
    // the board solid is written without a kernel: refuse unusable outlines,
    // drop openings that would break the face (each reported)
    let (checked, board_warnings) =
        crate::boardcheck::sanitize(board).map_err(ExportError::BadBoard)?;
    let mut rep = ExportReport {
        warnings: board_warnings,
        ..ExportReport::default()
    };
    let mut shared = Shared::new(w);
    let names = ["PCB_ASSEMBLY", "PCB assembly"];
    write_board(
        w,
        &mut shared,
        names,
        &checked,
        models,
        generated,
        placements,
        &mut rep,
    );
    shared.finish(w);
    rep.entities = w.entity_count() as usize;
    Ok(rep)
}

/// One board with its parts as an assembly product (`names` = product id and name); `board` is sanitised.
/// Returns the product, so it can be placed inside another assembly.
#[allow(clippy::too_many_arguments)]
fn write_board(
    w: &mut Writer,
    shared: &mut Shared,
    names: [&str; 2],
    board: &BoardSpec,
    models: &BTreeMap<String, StepFile>,
    generated: Vec<GeneratedPart<'_>>,
    placements: &[Placement],
    rep: &mut ExportReport,
) -> ChildShape {
    let (app, ctx) = (shared.app, shared.ctx);

    // --- assembly root (its representation is written last, with all placements)
    let asm_origin = w.axis2(V3::default(), V3::Z, V3::X);
    let asm_rep = w.reserve(1);
    let asm_pd = w.product(app, names[0], names[1], asm_rep, "assembly");
    let asm = AsmTarget {
        pd: asm_pd,
        rep: asm_rep,
    };
    let mut asm_items = vec![asm_origin];

    // --- board part
    let loops = board.loops();
    let solid = brep::extrude(
        w,
        Transform::IDENTITY,
        &loops,
        0.0,
        board.thickness,
        &board.name,
    );
    let board_origin = w.axis2(V3::default(), V3::Z, V3::X);
    let board_rep = w.simple(
        "ADVANCED_BREP_SHAPE_REPRESENTATION",
        vec![
            Param::text(&board.name),
            Param::List(vec![Param::Ref(solid), Param::Ref(board_origin)]),
            Param::Ref(ctx),
        ],
    );
    let board_pd = w.product(app, &board.name, &board.name, board_rep, "part");
    if let Some(c) = board.color {
        shared.styles.style(w, solid, c);
    }
    shared.seq += 1;
    asm_items.push(
        instance(
            w,
            asm,
            ChildShape {
                pd: board_pd,
                rep: board_rep,
                origin: board_origin,
            },
            &Transform::IDENTITY,
            &board.name,
            shared.seq,
        )
        .1,
    );

    // --- generated parts (board frame)
    for g in generated {
        let solids = (g.build)(w);
        if solids.is_empty() {
            continue;
        }
        let origin = w.axis2(V3::default(), V3::Z, V3::X);
        let mut items: Vec<Param> = solids.iter().map(|&(s, _)| Param::Ref(s)).collect();
        items.push(Param::Ref(origin));
        let prep = w.simple(
            "ADVANCED_BREP_SHAPE_REPRESENTATION",
            vec![Param::text(&g.product), Param::List(items), Param::Ref(ctx)],
        );
        let pd = w.product(app, &g.product, &g.product, prep, "part");
        for &(s, c) in &solids {
            if let Some(c) = c {
                shared.styles.style(w, s, c);
            }
        }
        shared.seq += 1;
        asm_items.push(
            instance(
                w,
                asm,
                ChildShape {
                    pd,
                    rep: prep,
                    origin,
                },
                &Transform::IDENTITY,
                &g.name,
                shared.seq,
            )
            .1,
        );
        rep.generated += 1;
    }

    // --- components
    for pl in placements {
        let Some(model) = models.get(&pl.model) else {
            rep.skipped.push(pl.refdes.clone());
            rep.warnings.push(
                ExportError::MissingModel {
                    refdes: pl.refdes.clone(),
                    model: pl.model.clone(),
                }
                .to_string(),
            );
            continue;
        };
        let entry = match merge_model(w, shared, &pl.model, model, rep) {
            Ok((roots, new)) => {
                if new && roots.len() > 1 {
                    rep.warnings.push(format!(
                        "model '{}': {} root products, using the first",
                        pl.model,
                        roots.len()
                    ));
                }
                roots[0]
            }
            Err(why) => {
                rep.skipped.push(pl.refdes.clone());
                rep.warnings.push(format!("{}: {why}", pl.refdes));
                continue;
            }
        };
        let t = pl.transform(board.thickness);
        shared.seq += 1;
        asm_items.push(instance(w, asm, entry, &t, &pl.refdes, shared.seq).1);
        rep.instances += 1;
    }

    w.insert(
        asm_rep,
        Record::simple(
            "SHAPE_REPRESENTATION",
            vec![
                Param::text(names[1]),
                Param::List(asm_items.iter().map(|&i| Param::Ref(i)).collect()),
                Param::Ref(ctx),
            ],
        ),
    );
    ChildShape {
        pd: asm_pd,
        rep: asm_rep,
        origin: asm_origin,
    }
}

/// Writes the model `key` when the file does not have it yet. Returns its root products (at least one) and whether it
/// was written now; `Err` = why the model cannot be in the file.
fn merge_model(
    w: &mut Writer,
    shared: &mut Shared,
    key: &str,
    model: &StepFile,
    rep: &mut ExportReport,
) -> Result<(Vec<ChildShape>, bool), String> {
    if let Some(why) = shared.rejected.get(key) {
        return Err(why.clone());
    }
    if let Some(e) = shared.merged.get(key) {
        return Ok((e.clone(), false));
    }
    // one broken library model must not cost the whole board export, and
    // copied verbatim it would break the board file for other readers
    let (pruned, why) = match crate::vet::prune(model) {
        Ok(p) => (p, None),
        Err(e) => (None, Some(format!("model '{key}' left out: {e}"))),
    };
    if let Some(p) = &pruned {
        rep.warnings.push(format!(
            "model '{key}': {} damaged record(s) outside the shape removed ({} presentation) – first defect: {}",
            p.removed, p.presentation_removed, p.first_defect
        ));
        rep.models_pruned += 1;
    }
    let model = pruned.as_ref().map(|p| &p.file).unwrap_or(model);
    let roots = if why.is_none() {
        find_roots(model)
    } else {
        vec![]
    };
    let why = why.or_else(|| {
        roots.is_empty().then(|| {
            ExportError::NoRootProduct {
                model: key.to_string(),
            }
            .to_string()
        })
    });
    if let Some(why) = why {
        shared.rejected.insert(key.to_string(), why.clone());
        return Err(why);
    }
    match length_unit_mm(model) {
        Some(u) if (u - 1.0).abs() > 1e-12 => rep.warnings.push(format!(
            "model '{key}': length unit is {u} mm (kept; the reader converts per context)"
        )),
        None => rep
            .warnings
            .push(format!("model '{key}': length unit not recognised")),
        _ => {}
    }
    if rep_context_in(model, roots[0].rep).is_none() {
        rep.warnings
            .push(format!("model '{key}': root representation has no context"));
    }
    let dangling = dangling_refs(model);
    if dangling > 0 {
        rep.warnings.push(format!(
            "model '{key}': {dangling} reference(s) to missing entities written as unset ($)"
        ));
    }
    let reps: Vec<u64> = roots.iter().map(|r| r.rep).collect();
    let (map, origin) = merge_graph_with_origin(w, model, &reps);
    // find_roots only returns roots whose PD and representation exist
    let e: Vec<ChildShape> = roots
        .iter()
        .map(|root| ChildShape {
            pd: map[&root.pd],
            rep: map[&root.rep],
            origin,
        })
        .collect();
    rep.models_merged += 1;
    shared.merged.insert(key.to_string(), e.clone());
    Ok((e, true))
}

/// A board of a multi-board assembly ([`export_system_to`]).
pub struct SystemBoard {
    /// Product name of the board with its parts.
    pub name: String,
    pub board: BoardSpec,
    pub placements: Vec<Placement>,
}

/// One place of a [`SystemBoard`] in the assembly.
#[derive(Clone, Debug)]
pub struct SystemInstance {
    /// Instance name (the designator of the board entry, `MB1`).
    pub name: String,
    /// Index into the boards.
    pub board: usize,
    /// Board frame (bottom face at z = 0) → assembly frame.
    pub transform: Transform,
}

/// A mechanical part of the assembly that is on no board: a whole STEP model.
#[derive(Clone, Debug)]
pub struct SystemPart {
    /// Instance name (the designator, `Chassis`).
    pub name: String,
    /// Key into the models.
    pub model: String,
    /// Model frame → assembly frame.
    pub transform: Transform,
}

/// Result of [`export_system_to`].
#[derive(Debug, Default, Clone)]
pub struct SystemReport {
    /// What happened to each board, in the order given; `Err` = the board has no usable outline and is left out.
    pub boards: Vec<Result<ExportReport, String>>,
    /// Boards placed in the file.
    pub placed: usize,
    /// What happened to each mechanical part, in the order given: warnings about its model, or why it is left out.
    pub parts: Vec<Result<Vec<String>, String>>,
    pub entities: usize,
    pub bytes: u64,
}

/// Several boards as one STEP file, two levels deep: the root product `name` holds one sub-assembly per
/// [`SystemInstance`], and each of those the board solid and the component models of its board. Beside them it
/// holds the mechanical `parts`; a model with several root products gives one instance per root (`Chassis`,
/// `Chassis (2)`). A board placed more than once and a model used in several places (same key in `models`) are
/// written once.
#[allow(clippy::too_many_arguments)]
pub fn export_system_to(
    name: &str,
    boards: &[SystemBoard],
    instances: &[SystemInstance],
    parts: &[SystemPart],
    models: &BTreeMap<String, StepFile>,
    file_name: &str,
    timestamp: &str,
    out: Option<Box<dyn std::io::Write + Send>>,
) -> Result<(String, SystemReport), ExportError> {
    let checked: Vec<Result<(BoardSpec, Vec<String>), String>> = boards
        .iter()
        .map(|b| crate::boardcheck::sanitize(&b.board))
        .collect();
    let no_board = !instances
        .iter()
        .any(|i| checked.get(i.board).is_some_and(|c| c.is_ok()));
    if parts.is_empty() && no_board {
        let why = checked.iter().find_map(|c| c.as_ref().err());
        return Err(ExportError::BadBoard(why.map_or_else(
            || "no board to export".to_string(),
            |w| w.to_string(),
        )));
    }
    let mut w = Writer::streaming(&StepFile::ap214_header(file_name, timestamp), out);
    w.share_geometry(true);
    let mut shared = Shared::new(&mut w);
    let origin = w.axis2(V3::default(), V3::Z, V3::X);
    let rep = w.reserve(1);
    let root = AsmTarget {
        pd: w.product(shared.app, name, name, rep, "assembly"),
        rep,
    };
    let mut report = SystemReport::default();
    let mut shapes: Vec<Option<ChildShape>> = vec![];
    for (i, (b, c)) in boards.iter().zip(checked).enumerate() {
        let used = instances.iter().any(|n| n.board == i);
        match c {
            Ok((spec, warnings)) => {
                let mut r = ExportReport {
                    warnings,
                    ..ExportReport::default()
                };
                shapes.push(used.then(|| {
                    write_board(
                        &mut w,
                        &mut shared,
                        [&b.name, &b.name],
                        &spec,
                        models,
                        vec![],
                        &b.placements,
                        &mut r,
                    )
                }));
                report.boards.push(Ok(r));
            }
            Err(e) => {
                shapes.push(None);
                report.boards.push(Err(e));
            }
        }
    }
    let mut items = vec![Param::Ref(origin)];
    for n in instances {
        let Some(child) = shapes.get(n.board).copied().flatten() else {
            continue;
        };
        shared.seq += 1;
        let (_, place) = instance(&mut w, root, child, &n.transform, &n.name, shared.seq);
        items.push(Param::Ref(place));
        report.placed += 1;
    }
    let mut names: HashSet<String> = instances.iter().map(|i| i.name.clone()).collect();
    names.extend(parts.iter().map(|p| p.name.clone()));
    for p in parts {
        let mut r = ExportReport::default();
        let merged = match models.get(&p.model) {
            Some(m) => merge_model(&mut w, &mut shared, &p.model, m, &mut r),
            None => Err(format!("model '{}' not provided", p.model)),
        };
        report.parts.push(merged.map(|(roots, _)| {
            let mut n = 1usize;
            for (i, child) in roots.into_iter().enumerate() {
                let mut name = p.name.clone();
                // a further root product gets a name nothing else has
                while i > 0 && !names.insert(name.clone()) {
                    n += 1;
                    name = format!("{} ({n})", p.name);
                }
                shared.seq += 1;
                let (_, place) = instance(&mut w, root, child, &p.transform, &name, shared.seq);
                items.push(Param::Ref(place));
            }
            r.warnings
        }));
    }
    // a file without anything in it is no export
    if no_board && report.parts.iter().all(|p| p.is_err()) {
        let boards = report.boards.iter().filter_map(|b| b.as_ref().err());
        let left_out = parts.iter().zip(&report.parts);
        let why: Vec<String> = boards
            .cloned()
            .chain(left_out.filter_map(|(p, e)| Some(format!("{}: {}", p.name, e.as_ref().err()?))))
            .collect();
        return Err(ExportError::Empty(why.join("; ")));
    }
    w.insert(
        rep,
        Record::simple(
            "SHAPE_REPRESENTATION",
            vec![
                Param::text(name),
                Param::List(items),
                Param::Ref(shared.ctx),
            ],
        ),
    );
    shared.finish(&mut w);
    report.entities = w.entity_count() as usize;
    let end = w
        .finish_stream()
        .map_err(|e| ExportError::Io(e.to_string()))?;
    report.bytes = end.bytes;
    Ok((end.text, report))
}

/// Assembly product/representation that receives instances.
#[derive(Clone, Copy, Debug)]
pub struct AsmTarget {
    pub pd: u64,
    pub rep: u64,
}

/// A child product: definition, shape representation and an identity placement item inside that representation.
#[derive(Clone, Copy, Debug)]
pub struct ChildShape {
    pub pd: u64,
    pub rep: u64,
    pub origin: u64,
}

/// Instance `child` inside `asm` with transform `t` (child frame → assembly frame)
/// and add the placement to the items of `asm.rep` (store mode only – use
/// [`instance`] when streaming). Returns the NAUO id.
pub fn add_instance(
    w: &mut Writer,
    asm: AsmTarget,
    child: ChildShape,
    t: &Transform,
    name: &str,
    seq: usize,
) -> u64 {
    let (nauo, place) = instance(w, asm, child, t, name, seq);
    if let Some(rec) = w.file.entities.get_mut(&asm.rep) {
        push_rep_item(rec, place);
    }
    nauo
}

/// Instance records without touching `asm.rep`; returns (NAUO, placement) – the
/// caller lists the placement among the assembly representation's items.
pub fn instance(
    w: &mut Writer,
    asm: AsmTarget,
    child: ChildShape,
    t: &Transform,
    name: &str,
    seq: usize,
) -> (u64, u64) {
    let place = w.axis2_from(t);
    let nauo = w.simple(
        "NEXT_ASSEMBLY_USAGE_OCCURRENCE",
        vec![
            Param::text(&seq.to_string()),
            Param::text(name),
            Param::text(""),
            Param::Ref(asm.pd),
            Param::Ref(child.pd),
            Param::Unset,
        ],
    );
    let pds = w.simple(
        "PRODUCT_DEFINITION_SHAPE",
        vec![Param::text(name), Param::text(""), Param::Ref(nauo)],
    );
    let idt = w.simple(
        "ITEM_DEFINED_TRANSFORMATION",
        vec![
            Param::text(""),
            Param::text(""),
            Param::Ref(child.origin),
            Param::Ref(place),
        ],
    );
    let rr = w.complex(vec![
        (
            "REPRESENTATION_RELATIONSHIP",
            vec![
                Param::text(""),
                Param::text(""),
                Param::Ref(child.rep),
                Param::Ref(asm.rep),
            ],
        ),
        (
            "REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION",
            vec![Param::Ref(idt)],
        ),
        ("SHAPE_REPRESENTATION_RELATIONSHIP", vec![]),
    ]);
    w.simple(
        "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION",
        vec![Param::Ref(rr), Param::Ref(pds)],
    );
    (nauo, place)
}

/// Wrap a set of solids as a single-part AP214 file (used for synthetic models).
pub fn part_file(
    name: &str,
    build: impl FnOnce(&mut Writer) -> Vec<u64>,
    color: Option<[f64; 3]>,
) -> StepFile {
    let mut w = Writer::new();
    let app = w.application_context();
    let ctx = w.context_mm(1e-7);
    let solids = build(&mut w);
    let mut items: Vec<Param> = solids.iter().map(|&s| Param::Ref(s)).collect();
    let o = w.axis2(V3::default(), V3::Z, V3::X);
    items.push(Param::Ref(o));
    let rep = w.simple(
        "ADVANCED_BREP_SHAPE_REPRESENTATION",
        vec![Param::text(name), Param::List(items), Param::Ref(ctx)],
    );
    w.product(app, name, name, rep, "part");
    if let Some(c) = color {
        let st: Vec<u64> = solids.iter().map(|&s| w.color(s, c)).collect();
        w.simple(
            "MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION",
            vec![
                Param::text(""),
                Param::List(st.iter().map(|&s| Param::Ref(s)).collect()),
                Param::Ref(ctx),
            ],
        );
    }
    w.file.header = StepFile::ap214_header(name, "2026-01-01T00:00:00");
    w.file
}
