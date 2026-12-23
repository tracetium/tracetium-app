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

fn rep_context_in(f: &StepFile, rep: u64) -> Option<u64> {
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
/// the items of `root_rep`; returns (old→new id map, that placement's id).
pub fn merge_graph_with_origin(
    w: &mut Writer,
    src: &StepFile,
    root_rep: u64,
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
        if *id == root_rep {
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
    let board = &checked;
    let mut rep = ExportReport {
        warnings: board_warnings,
        ..ExportReport::default()
    };
    let app = w.application_context();
    let ctx = w.context_mm(1e-7);
    let mut styles = Styles::default();

    // --- assembly root (its representation is written last, with all placements)
    let asm_origin = w.axis2(V3::default(), V3::Z, V3::X);
    let asm_rep = w.reserve(1);
    let asm_pd = w.product(app, "PCB_ASSEMBLY", "PCB assembly", asm_rep, "assembly");
    let asm = AsmTarget {
        pd: asm_pd,
        rep: asm_rep,
    };
    let mut asm_items = vec![asm_origin];
    let mut seq = 0usize;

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
        styles.style(w, solid, c);
    }
    seq += 1;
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
            seq,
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
                styles.style(w, s, c);
            }
        }
        seq += 1;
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
                seq,
            )
            .1,
        );
        rep.generated += 1;
    }

    // --- components
    let mut merged: HashMap<String, (u64, u64, u64)> = HashMap::new(); // model -> (pd, rep, origin)
    let mut rejected: HashMap<String, String> = HashMap::new(); // model -> why it is left out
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
        if let Some(why) = rejected.get(&pl.model) {
            rep.skipped.push(pl.refdes.clone());
            rep.warnings.push(format!("{}: {why}", pl.refdes));
            continue;
        }
        let entry = match merged.get(&pl.model) {
            Some(e) => *e,
            None => {
                // one broken library model must not cost the whole board export, and
                // copied verbatim it would break the board file for other readers
                let (pruned, why) = match crate::vet::prune(model) {
                    Ok(p) => (p, None),
                    Err(e) => (None, Some(format!("model '{}' left out: {e}", pl.model))),
                };
                if let Some(p) = &pruned {
                    rep.warnings.push(format!(
                        "model '{}': {} damaged record(s) outside the shape removed ({} presentation) – first defect: {}",
                        pl.model, p.removed, p.presentation_removed, p.first_defect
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
                            model: pl.model.clone(),
                        }
                        .to_string()
                    })
                });
                if let Some(why) = why {
                    rep.skipped.push(pl.refdes.clone());
                    rep.warnings.push(format!("{}: {why}", pl.refdes));
                    rejected.insert(pl.model.clone(), why);
                    continue;
                }
                let root = roots[0];
                if roots.len() > 1 {
                    rep.warnings.push(format!(
                        "model '{}': {} root products, using the first",
                        pl.model,
                        roots.len()
                    ));
                }
                match length_unit_mm(model) {
                    Some(u) if (u - 1.0).abs() > 1e-12 => rep.warnings.push(format!(
                        "model '{}': length unit is {u} mm (kept; the reader converts per context)",
                        pl.model
                    )),
                    None => rep
                        .warnings
                        .push(format!("model '{}': length unit not recognised", pl.model)),
                    _ => {}
                }
                if rep_context_in(model, root.rep).is_none() {
                    rep.warnings.push(format!(
                        "model '{}': root representation has no context",
                        pl.model
                    ));
                }
                let dangling = dangling_refs(model);
                if dangling > 0 {
                    rep.warnings.push(format!("model '{}': {dangling} reference(s) to missing entities written as unset ($)", pl.model));
                }
                let (map, origin) = merge_graph_with_origin(w, model, root.rep);
                // find_roots only returns roots whose PD and representation exist
                let e = (map[&root.pd], map[&root.rep], origin);
                rep.models_merged += 1;
                merged.insert(pl.model.clone(), e);
                e
            }
        };
        let t = pl.transform(board.thickness);
        seq += 1;
        asm_items.push(
            instance(
                w,
                asm,
                ChildShape {
                    pd: entry.0,
                    rep: entry.1,
                    origin: entry.2,
                },
                &t,
                &pl.refdes,
                seq,
            )
            .1,
        );
        rep.instances += 1;
    }

    w.insert(
        asm_rep,
        Record::simple(
            "SHAPE_REPRESENTATION",
            vec![
                Param::text("PCB assembly"),
                Param::List(asm_items.iter().map(|&i| Param::Ref(i)).collect()),
                Param::Ref(ctx),
            ],
        ),
    );
    if !styles.styled.is_empty() {
        w.simple(
            "MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION",
            vec![
                Param::text(""),
                Param::List(styles.styled.iter().map(|&s| Param::Ref(s)).collect()),
                Param::Ref(ctx),
            ],
        );
    }
    rep.entities = w.entity_count() as usize;
    Ok(rep)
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
