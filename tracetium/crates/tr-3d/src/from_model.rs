//! tr-model → tr-3d: board solid description and component placements from
//! the shared document model ([`tr_model::Board`]), then STEP / glTF via the
//! existing exporters.
//!
//! Conventions taken from tr-model (README): coordinates in 10 pm units, Y up,
//! angles CCW in degrees as seen from the top, bottom-side part = T · Rz(θ) · MirrorY (tr-model 0.13.1; was
//! documented as mirror X).
//! Assumptions not (yet) fixed by the model:
//! a slot's `length` is end-to-end; slot `rotation` and the hole `offset` are
//! relative to the pad (offset rotated by the pad rotation, slot rotation added
//! to it); a bottom component's `rotation` is measured as seen from the top
//! and applied after the flip.

use crate::assembly::{
    export_assembly_to, export_system_to, BoardSpec, ExportError, ExportReport, Placement, Side,
    SystemBoard, SystemInstance, SystemPart, SystemReport,
};
use crate::brep::{Profile, Seg};
use crate::geom::Transform;
use crate::p21::StepFile;
use std::collections::BTreeMap;
use tr_model::{
    units::to_mm, Board, BodyModel, Component, ComponentBody, Contour, HoleKind, Point, RegionKind,
};

/// What to take from the model.
#[derive(Clone, Debug)]
pub struct ModelExportOptions {
    /// Include through vias as drilled holes (blind / buried vias are never
    /// drilled through the whole board and are always skipped).
    pub vias: bool,
    /// Minimum drill diameter (mm) that becomes a hole; smaller ones are skipped.
    pub min_drill_mm: f64,
    /// Thickness when the stack-up has none (mm).
    pub default_thickness_mm: f64,
    pub color: Option<[f64; 3]>,
    /// Also export the outer-layer artwork as solids (one part per layer,
    /// see [`crate::layers::layer_step_models`]); `None` = board + bodies only.
    /// Large boards make large files (~6 kB per primitive).
    pub layers: Option<crate::layers::LayerArtOptions>,
}

impl Default for ModelExportOptions {
    fn default() -> Self {
        ModelExportOptions {
            vias: true,
            min_drill_mm: 0.0,
            default_thickness_mm: 1.6,
            color: Some([0.05, 0.35, 0.10]),
            layers: None,
        }
    }
}

/// Where a component's 3D model comes from (the model has no 3D-model
/// reference yet – the caller resolves it).
#[derive(Clone, Debug)]
pub struct ModelRef {
    /// Key into the STEP model map.
    pub key: String,
    /// Model frame → footprint frame (offset / rotation of the 3D model).
    pub offset: Transform,
}

fn pmm(p: Point) -> [f64; 2] {
    [to_mm(p.x), to_mm(p.y)]
}

/// Contour → profile (mm). A single-vertex full-circle arc is split in two
/// halves (the B-rep writer needs distinct edge end points).
pub fn contour_profile(c: &Contour) -> Profile {
    let n = c.vertices.len();
    let mut out = Profile::new();
    for (i, v) in c.vertices.iter().enumerate() {
        let next = c.vertices[(i + 1) % n].p;
        match v.arc {
            None => out.push(Seg::Line { start: pmm(v.p) }),
            Some(a) => {
                let (s, ctr) = (pmm(v.p), pmm(a.center));
                out.push(Seg::Arc {
                    start: s,
                    center: ctr,
                    ccw: a.ccw,
                });
                if next == v.p {
                    // full circle: add the opposite point as a second arc start
                    out.push(Seg::Arc {
                        start: [2.0 * ctr[0] - s[0], 2.0 * ctr[1] - s[1]],
                        center: ctr,
                        ccw: a.ccw,
                    });
                }
            }
        }
    }
    out
}

/// Capsule (segment with radius) used for the overlap checks.
#[derive(Clone, Copy, Debug)]
struct Capsule {
    a: [f64; 2],
    b: [f64; 2],
    r: f64,
}

fn seg_dist2(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (qx, qy) = (a[0] + t * dx - p[0], a[1] + t * dy - p[1]);
    qx * qx + qy * qy
}

fn segs_intersect(a: [f64; 2], b: [f64; 2], c: [f64; 2], d: [f64; 2]) -> bool {
    let o = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| {
        (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])
    };
    let (d1, d2, d3, d4) = (o(a, b, c), o(a, b, d), o(c, d, a), o(c, d, b));
    ((d1 > 0.0) != (d2 > 0.0)) && ((d3 > 0.0) != (d4 > 0.0))
}

fn capsule_dist(p: &Capsule, q: &Capsule) -> f64 {
    if segs_intersect(p.a, p.b, q.a, q.b) {
        return 0.0;
    }
    [
        seg_dist2(p.a, q.a, q.b),
        seg_dist2(p.b, q.a, q.b),
        seg_dist2(q.a, p.a, p.b),
        seg_dist2(q.b, p.a, p.b),
    ]
    .into_iter()
    .fold(f64::MAX, f64::min)
    .sqrt()
}

/// Uniform grid over capsules for neighbour queries.
struct Grid {
    cell: f64,
    map: std::collections::HashMap<(i64, i64), Vec<usize>>,
}

impl Grid {
    fn new(cell: f64) -> Grid {
        Grid {
            cell: cell.max(1e-3),
            map: Default::default(),
        }
    }
    fn range(&self, c: &Capsule, pad: f64) -> (i64, i64, i64, i64) {
        let f = |v: f64| (v / self.cell).floor() as i64;
        (
            f(c.a[0].min(c.b[0]) - c.r - pad),
            f(c.a[1].min(c.b[1]) - c.r - pad),
            f(c.a[0].max(c.b[0]) + c.r + pad),
            f(c.a[1].max(c.b[1]) + c.r + pad),
        )
    }
    fn insert(&mut self, c: &Capsule, i: usize) {
        let (x0, y0, x1, y1) = self.range(c, 0.0);
        for x in x0..=x1 {
            for y in y0..=y1 {
                self.map.entry((x, y)).or_default().push(i);
            }
        }
    }
    fn query(&self, c: &Capsule, out: &mut Vec<usize>) {
        out.clear();
        let (x0, y0, x1, y1) = self.range(c, 0.0);
        for x in x0..=x1 {
            for y in y0..=y1 {
                if let Some(v) = self.map.get(&(x, y)) {
                    out.extend_from_slice(v);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
    }
}

/// A drilled feature collected from the model.
#[derive(Clone, Debug)]
enum Drill {
    Round { x: f64, y: f64, d: f64 },
    Slot { a: [f64; 2], b: [f64; 2], w: f64 },
    Square { c: [f64; 2], side: f64, rot: f64 },
}

impl Drill {
    fn capsule(&self) -> Capsule {
        match *self {
            Drill::Round { x, y, d } => Capsule {
                a: [x, y],
                b: [x, y],
                r: d / 2.0,
            },
            Drill::Slot { a, b, w } => Capsule { a, b, r: w / 2.0 },
            Drill::Square { c, side, .. } => Capsule {
                a: c,
                b: c,
                r: side * std::f64::consts::FRAC_1_SQRT_2,
            },
        }
    }
}

/// Board → [`BoardSpec`] (mm). Holes that overlap each other or cross the
/// outline / a cut-out would make the solid non-manifold; they are dropped
/// and reported in the returned warnings (exactly coincident duplicates – a
/// pad and a via drilled at the same spot – are merged silently).
pub fn board_spec(b: &Board, opts: &ModelExportOptions) -> (BoardSpec, Vec<String>) {
    let mut warn = vec![];
    let shape = b.shape();
    let outline = contour_profile(&shape.outline);
    let mut cutouts: Vec<Profile> = shape
        .cutouts
        .iter()
        .map(|(_, c)| contour_profile(c))
        .collect();
    let known: Vec<&Contour> = shape.cutouts.iter().map(|(_, c)| c).collect();
    for r in b
        .regions()
        .iter()
        .filter(|r| r.kind == RegionKind::BoardCutout)
    {
        if !known.contains(&&r.shape.outer) {
            cutouts.push(contour_profile(&r.shape.outer));
        }
    }
    let mut thickness = to_mm(b.stackup().thickness());
    if thickness <= 0.0 {
        thickness = opts.default_thickness_mm;
        warn.push(format!("stack-up has no thickness, using {thickness} mm"));
    }

    // collect drills
    let mut drills: Vec<(String, Drill)> = vec![];
    for p in b.pads().iter() {
        let Some(h) = p.hole else { continue };
        let d = to_mm(h.diameter);
        if d <= 0.0 || d < opts.min_drill_mm {
            continue;
        }
        let c = h.offset.rotated(Point::ORIGIN, p.rotation);
        let c = pmm(Point::new(p.position.x + c.x, p.position.y + c.y));
        let part = p.component.and_then(|c| b.component(c));
        let name = match part {
            Some(c) => format!("pad {}-{}", c.designator, p.name),
            None => format!("pad {}", p.name),
        };
        let dr = match h.kind {
            HoleKind::Round => Drill::Round {
                x: c[0],
                y: c[1],
                d,
            },
            HoleKind::Square => Drill::Square {
                c,
                side: d,
                rot: p.rotation,
            },
            HoleKind::Slot { length, rotation } => {
                let half = ((to_mm(length) - d) / 2.0).max(0.0);
                let a = (p.rotation + rotation).to_radians();
                let (dx, dy) = (half * a.cos(), half * a.sin());
                Drill::Slot {
                    a: [c[0] - dx, c[1] - dy],
                    b: [c[0] + dx, c[1] + dy],
                    w: d,
                }
            }
        };
        drills.push((name, dr));
    }
    if opts.vias {
        let last = b.copper_count().saturating_sub(1);
        for v in b.vias().iter() {
            let d = to_mm(v.hole);
            if v.from != 0 || v.to < last || d <= 0.0 || d < opts.min_drill_mm {
                continue;
            }
            let c = pmm(v.position);
            drills.push((
                "via".into(),
                Drill::Round {
                    x: c[0],
                    y: c[1],
                    d,
                },
            ));
        }
    }

    // overlap / boundary checks
    let caps: Vec<Capsule> = drills.iter().map(|(_, d)| d.capsule()).collect();
    let max_r = caps.iter().map(|c| c.r).fold(0.0, f64::max);
    let mut grid = Grid::new((max_r * 4.0).max(0.5));
    for (i, c) in caps.iter().enumerate() {
        grid.insert(c, i);
    }
    let mut bgrid = Grid::new((max_r * 4.0).max(0.5));
    let mut bsegs: Vec<Capsule> = vec![];
    let tol = 1e-3; // mm, flattening of curved boundaries for the check only
    let mut boundaries: Vec<&Contour> = vec![&shape.outline];
    boundaries.extend(known.iter().copied());
    let region_cut: Vec<&Contour> = b
        .regions()
        .iter()
        .filter(|r| r.kind == RegionKind::BoardCutout)
        .map(|r| &r.shape.outer)
        .collect();
    boundaries.extend(region_cut);
    for c in boundaries {
        let pts: Vec<[f64; 2]> = c.flatten(tr_model::mm(tol)).into_iter().map(pmm).collect();
        for k in 0..pts.len() {
            let s = Capsule {
                a: pts[k],
                b: pts[(k + 1) % pts.len()],
                r: 0.0,
            };
            bgrid.insert(&s, bsegs.len());
            bsegs.push(s);
        }
    }
    let outline_pts: Vec<[f64; 2]> = shape
        .outline
        .flatten(tr_model::mm(tol))
        .into_iter()
        .map(pmm)
        .collect();
    let inside = |p: [f64; 2]| -> bool {
        let mut c = false;
        for k in 0..outline_pts.len() {
            let (a, bb) = (outline_pts[k], outline_pts[(k + 1) % outline_pts.len()]);
            if (a[1] > p[1]) != (bb[1] > p[1])
                && p[0] < a[0] + (p[1] - a[1]) / (bb[1] - a[1]) * (bb[0] - a[0])
            {
                c = !c;
            }
        }
        c
    };
    let eps = 1e-6;
    let mut keep = vec![true; drills.len()];
    let mut near = vec![];
    for i in 0..drills.len() {
        let ci = &caps[i];
        if !inside(ci.a) {
            warn.push(format!(
                "{} at ({:.3}, {:.3}) outside the board outline – skipped",
                drills[i].0, ci.a[0], ci.a[1]
            ));
            keep[i] = false;
            continue;
        }
        bgrid.query(ci, &mut near);
        if near
            .iter()
            .any(|&k| capsule_dist(ci, &bsegs[k]) < ci.r + eps)
        {
            warn.push(format!(
                "{} at ({:.3}, {:.3}) crosses the board edge or a cut-out – skipped",
                drills[i].0, ci.a[0], ci.a[1]
            ));
            keep[i] = false;
            continue;
        }
        grid.query(ci, &mut near);
        for &k in &near {
            if k >= i || !keep[k] {
                continue;
            }
            let ck = &caps[k];
            let same = (ci.a[0] - ck.a[0]).abs() < eps
                && (ci.a[1] - ck.a[1]).abs() < eps
                && (ci.b[0] - ck.b[0]).abs() < eps
                && (ci.b[1] - ck.b[1]).abs() < eps;
            if same {
                // coincident: keep the larger one
                if ci.r > ck.r {
                    keep[k] = false;
                } else {
                    keep[i] = false;
                    break;
                }
            } else if capsule_dist(ci, ck) < ci.r + ck.r + eps {
                warn.push(format!(
                    "{} at ({:.3}, {:.3}) overlaps {} at ({:.3}, {:.3}) – skipped",
                    drills[i].0, ci.a[0], ci.a[1], drills[k].0, ck.a[0], ck.a[1]
                ));
                keep[i] = false;
                break;
            }
        }
    }
    let mut holes = vec![];
    let mut slots = vec![];
    for ((_, d), k) in drills.iter().zip(&keep) {
        if !*k {
            continue;
        }
        match *d {
            Drill::Round { x, y, d } => holes.push((x, y, d)),
            Drill::Slot { a, b, w } => slots.push((a[0], a[1], b[0], b[1], w)),
            Drill::Square { c, side, rot } => {
                let h = side / 2.0;
                let (s, co) = rot.to_radians().sin_cos();
                let pts: Vec<[f64; 2]> = [[-h, -h], [h, -h], [h, h], [-h, h]]
                    .iter()
                    .map(|p| [c[0] + co * p[0] - s * p[1], c[1] + s * p[0] + co * p[1]])
                    .collect();
                cutouts.push(crate::brep::polygon(&pts));
            }
        }
    }
    let name = if b.name().is_empty() {
        "BOARD".to_string()
    } else {
        b.name().to_string()
    };
    (
        BoardSpec {
            name,
            outline,
            cutouts,
            holes,
            slots,
            thickness,
            color: opts.color,
        },
        warn,
    )
}

/// Component → placement, with the 3D model chosen by `resolve`.
pub fn placement(c: &Component, m: &ModelRef) -> Placement {
    let p = pmm(c.position);
    Placement {
        refdes: c.designator.clone(),
        model: m.key.clone(),
        x: p[0],
        y: p[1],
        // tr-model 0.13.1: a bottom part is T · Rz(θ) · MirrorY (RefEDA's own flip stores 180° − θ); this crate's
        // bottom flip is Ry(180°) (mirror X), and Rz(θ) · Rx(180°) = Rz(θ + 180°) · Ry(180°)
        rotation_deg: match c.side {
            tr_model::Side::Top => c.rotation,
            tr_model::Side::Bottom => (c.rotation + 180.0).rem_euclid(360.0),
        },
        side: match c.side {
            tr_model::Side::Top => Side::Top,
            tr_model::Side::Bottom => Side::Bottom,
        },
        model_offset: m.offset,
    }
}

/// Board + placements from the model. Components for which `resolve` returns
/// `None` are listed in the second value (no 3D model).
pub fn placements(
    b: &Board,
    resolve: impl Fn(&Component) -> Option<ModelRef>,
) -> (Vec<Placement>, Vec<String>) {
    let mut out = vec![];
    let mut missing = vec![];
    for c in b.components().iter() {
        match resolve(c) {
            Some(m) => out.push(placement(c, &m)),
            None => missing.push(c.designator.clone()),
        }
    }
    (out, missing)
}

/// One-call board → STEP AP214 export from the model.
pub fn export_board_step(
    b: &Board,
    models: &BTreeMap<String, StepFile>,
    resolve: impl Fn(&Component) -> Option<ModelRef>,
    opts: &ModelExportOptions,
    file_name: &str,
    timestamp: &str,
) -> Result<(String, ExportReport), ExportError> {
    let (pls, missing) = placements(b, resolve);
    let mut notes: Vec<String> = missing
        .iter()
        .map(|d| format!("{d}: no 3D model"))
        .collect();
    let (text, mut rep) = export_common(
        b,
        models,
        BTreeMap::new(),
        pls,
        &mut notes,
        opts,
        file_name,
        timestamp,
        None,
    )?;
    rep.skipped.extend(missing);
    Ok((text, rep))
}

/// Shared tail of the board exports: board spec, layer parts (generated
/// straight into the stream), assembly; notes go before the assembly warnings.
#[allow(clippy::too_many_arguments)]
fn export_common(
    b: &Board,
    models: &BTreeMap<String, StepFile>,
    generated: BTreeMap<String, StepFile>,
    pls: Vec<Placement>,
    notes: &mut Vec<String>,
    opts: &ModelExportOptions,
    file_name: &str,
    timestamp: &str,
    out: Option<Box<dyn std::io::Write + Send>>,
) -> Result<(String, ExportReport), ExportError> {
    let (spec, mut warn) = board_spec(b, opts);
    let shapes = match &opts.layers {
        Some(lo) => {
            let (shapes, rep) =
                crate::layers::layer_shapes_on(b, &spec.loops(), spec.thickness, lo);
            if rep.mask_left_out {
                warn.push(crate::layers::MASK_LEFT_OUT.to_string());
            }
            shapes
        }
        None => vec![],
    };
    let parts = crate::layers::layer_generated_parts(&shapes);
    let res = if generated.is_empty() {
        export_assembly_to(&spec, models, parts, &pls, file_name, timestamp, out)
    } else {
        let mut all = models.clone();
        all.extend(generated);
        export_assembly_to(&spec, &all, parts, &pls, file_name, timestamp, out)
    };
    let (text, mut rep) = res?;
    warn.append(notes);
    warn.append(&mut rep.warnings);
    rep.warnings = warn;
    Ok((text, rep))
}

// ---------------------------------------------------------------------------
// 3D bodies from the model (tr-model 0.3.0: `ComponentBody`, `EmbeddedModel`)

/// Model → board transform of a body in the tr-3d frame (board bottom face at
/// z = 0, top face at z = `thickness`). tr-model documents the placement with
/// the board top at z = 0:
/// `T(x, y, z_side) · S · T(0, 0, dz) · Rz(r[2]) · Ry(r[1]) · Rx(r[0])`,
/// top: `S = I, z_side = 0`; bottom: `S = Rx(180°), z_side = −thickness`.
/// tr-3d adds `+thickness` to z.
pub fn body_transform(body: &ComponentBody, thickness: f64) -> Transform {
    use crate::geom::v3;
    let p = pmm(body.position);
    let (s, z_side) = match body.side {
        tr_model::Side::Top => (Transform::IDENTITY, 0.0),
        tr_model::Side::Bottom => (Transform::rot_x(180.0), -thickness),
    };
    Transform::translation(v3(p[0], p[1], z_side + thickness))
        .then_after(&s)
        .then_after(&Transform::translation(v3(0.0, 0.0, to_mm(body.dz))))
        .then_after(&Transform::rot_z(body.rotation[2]))
        .then_after(&Transform::rot_y(body.rotation[1]))
        .then_after(&Transform::rot_x(body.rotation[0]))
}

/// Key of the generated solid of an extruded body in the model map.
pub fn extruded_key(body: &ComponentBody) -> String {
    format!("extruded-body-{}", body.id.0)
}

fn body_name(b: &Board, body: &ComponentBody) -> String {
    body.component
        .and_then(|c| b.component(c))
        .map_or_else(|| format!("BODY{}", body.id.0), |c| c.designator.clone())
}

/// Placement that reproduces [`body_transform`] through the generic
/// assembly placement (`T(0, 0, thickness) · model_offset` for a top
/// placement at the origin). `Placement::side` is the frame of the placement, always the top one here: the side the
/// body is mounted on comes from [`placed_bodies`].
fn body_placement(name: String, key: String, t: Transform, thickness: f64) -> Placement {
    Placement {
        refdes: name,
        model: key,
        x: 0.0,
        y: 0.0,
        rotation_deg: 0.0,
        side: Side::Top,
        model_offset: Transform::translation(crate::geom::v3(0.0, 0.0, -thickness)).then_after(&t),
    }
}

/// Solid of an extruded body: its outline (board coordinates, mm) between
/// `standoff` and `overall` height above the board surface on its side
/// (below the bottom face for bottom bodies). `None` without an outline or
/// with a non-positive height.
pub fn extruded_body_model(body: &ComponentBody, thickness: f64) -> Option<StepFile> {
    if body.outline.vertices.len() < 2
        && !(body.outline.vertices.len() == 1 && body.outline.vertices[0].arc.is_some())
    {
        return None;
    }
    let (lo, hi) = (to_mm(body.standoff), to_mm(body.overall));
    if hi <= lo {
        return None;
    }
    let mut prof = contour_profile(&body.outline);
    if crate::brep::signed_area(&prof) < 0.0 {
        prof = crate::brep::reverse(&prof);
    }
    let (z0, z1) = match body.side {
        tr_model::Side::Top => (thickness + lo, thickness + hi),
        tr_model::Side::Bottom => (-hi, -lo),
    };
    let name = format!("EXTRUDED_BODY_{}", body.id.0);
    Some(crate::assembly::part_file(
        &name,
        |wr| {
            vec![crate::brep::extrude(
                wr,
                Transform::IDENTITY,
                std::slice::from_ref(&prof),
                z0,
                z1,
                &name,
            )]
        },
        Some([0.25, 0.25, 0.25]),
    ))
}

/// Placements for every 3D body of the board (STEP bodies keyed by their
/// `model_id`, extruded bodies by [`extruded_key`]) plus the generated
/// solids of the extruded bodies, and notes for bodies without geometry.
pub fn body_placements(
    b: &Board,
    thickness: f64,
) -> (Vec<Placement>, BTreeMap<String, StepFile>, Vec<String>) {
    let (placed, generated, notes) = placed_bodies(b, thickness);
    let pls = placed.into_iter().map(|(_, p)| p).collect();
    (pls, generated, notes)
}

/// A 3D body's placement with the board side the body is mounted on.
pub type PlacedBody = (tr_model::Side, Placement);

/// [`body_placements`] with the side of every body, for a view that treats the two sides differently.
pub fn placed_bodies(
    b: &Board,
    thickness: f64,
) -> (Vec<PlacedBody>, BTreeMap<String, StepFile>, Vec<String>) {
    let mut pls = vec![];
    let mut generated = BTreeMap::new();
    let mut notes = vec![];
    for body in b.bodies().iter() {
        let name = body_name(b, body);
        match &body.model {
            BodyModel::Step { model_id } => {
                let t = body_transform(body, thickness);
                pls.push((
                    body.side,
                    body_placement(name, model_id.clone(), t, thickness),
                ));
            }
            BodyModel::Extruded => match extruded_body_model(body, thickness) {
                Some(f) => {
                    let key = extruded_key(body);
                    generated.insert(key.clone(), f);
                    // geometry is already in board coordinates
                    let pl = body_placement(name, key, Transform::IDENTITY, thickness);
                    pls.push((body.side, pl));
                }
                None => notes.push(format!("{name}: extruded body without outline / height")),
            },
        }
    }
    (pls, generated, notes)
}

/// One-call board → STEP export using the model's own 3D bodies: STEP
/// bodies take their model from `models` (keyed by `EmbeddedModel::id` /
/// `model_id`; see [`embedded_step`] for the stored bytes), extruded bodies
/// are generated. Missing models are skipped and reported, never fatal.
pub fn export_board_step_bodies(
    b: &Board,
    models: &BTreeMap<String, StepFile>,
    opts: &ModelExportOptions,
    file_name: &str,
    timestamp: &str,
) -> Result<(String, ExportReport), ExportError> {
    export_board_step_bodies_impl(b, models, opts, file_name, timestamp, None)
}

/// [`export_board_step_bodies`] streamed into `out` (a file, a socketless
/// pipe …): the output is never held in memory, layer artwork is generated
/// straight into the stream – the export for large boards. The returned text
/// is empty; `ExportReport::bytes` gives the size.
pub fn export_board_step_bodies_to(
    b: &Board,
    models: &BTreeMap<String, StepFile>,
    opts: &ModelExportOptions,
    file_name: &str,
    timestamp: &str,
    out: Box<dyn std::io::Write + Send>,
) -> Result<ExportReport, ExportError> {
    export_board_step_bodies_impl(b, models, opts, file_name, timestamp, Some(out)).map(|r| r.1)
}

fn export_board_step_bodies_impl(
    b: &Board,
    models: &BTreeMap<String, StepFile>,
    opts: &ModelExportOptions,
    file_name: &str,
    timestamp: &str,
    out: Option<Box<dyn std::io::Write + Send>>,
) -> Result<(String, ExportReport), ExportError> {
    let th = board_spec(b, opts).0.thickness;
    let (pls, generated, mut notes) = body_placements(b, th);
    export_common(
        b, models, generated, pls, &mut notes, opts, file_name, timestamp, out,
    )
}

/// One board document of a multi-board assembly for [`export_system_step`].
pub struct SystemBoardModel {
    /// Name of the board in the file (made unique when two boards have the same one).
    pub name: String,
    pub board: Board,
    /// STEP models of the board's bodies by `model_id` (the ids of two boards need not agree).
    pub models: BTreeMap<String, StepFile>,
}

/// A mechanical part of a multi-board assembly for [`export_system_step`].
pub struct SystemPartModel {
    /// Instance name (the designator, `Chassis`).
    pub name: String,
    /// Name of the STEP file and what is in it; parts from one file are written once.
    pub file: String,
    pub model: std::sync::Arc<StepFile>,
    /// One colour (sRGB, 0 to 1) for the whole part instead of those in the file.
    pub colour: Option<[f64; 3]>,
    /// File frame → assembly frame.
    pub transform: Transform,
}

/// Key of the model `file` in `models`: that of an equal one, else `key`, with `other` behind it when it is taken.
fn shared_key(
    models: &mut BTreeMap<String, StepFile>,
    key: &str,
    other: &str,
    file: StepFile,
) -> String {
    let same = models
        .iter()
        .find(|(_, f)| f.entities.len() == file.entities.len() && f.entities == file.entities);
    if let Some((k, _)) = same {
        return k.clone();
    }
    let mut k = key.to_string();
    if models.contains_key(&k) {
        k = format!("{key} ({other})");
    }
    models.insert(k.clone(), file);
    k
}

/// Several boards with their 3D bodies as one STEP file: the root product `name`, one sub-assembly per instance
/// (a board entry of the assembly, `transform` = its placement) and in it the board solid and the bodies as
/// [`export_board_step_bodies`] writes them. The board frame (bottom face at z = 0) is the one of
/// [`bodies_scene`], so the same placement puts the board where the 3D view shows it. Equal models of different
/// boards are written once. Beside the boards stand the mechanical `parts`. The report has one entry per board of
/// `boards` and one per part.
#[allow(clippy::too_many_arguments)]
pub fn export_system_step(
    name: &str,
    boards: Vec<SystemBoardModel>,
    instances: &[SystemInstance],
    parts: Vec<SystemPartModel>,
    opts: &ModelExportOptions,
    file_name: &str,
    timestamp: &str,
    out: Option<Box<dyn std::io::Write + Send>>,
) -> Result<(String, SystemReport), ExportError> {
    let mut models: BTreeMap<String, StepFile> = BTreeMap::new();
    let mut names: Vec<String> = vec![name.to_string()];
    let mut out_boards = vec![];
    let mut notes = vec![];
    for (i, b) in boards.into_iter().enumerate() {
        let (mut spec, mut warn) = board_spec(&b.board, opts);
        let (mut pls, generated, mut body_notes) = body_placements(&b.board, spec.thickness);
        warn.append(&mut body_notes);
        // the board's own model keys → keys of the whole file
        let mut keys: BTreeMap<String, String> = BTreeMap::new();
        for (key, file) in b.models.into_iter().chain(generated) {
            let global = shared_key(&mut models, &key, &format!("board {}", i + 1), file);
            keys.insert(key, global);
        }
        // a model this board does not have: never the model another board has under that key
        let mut skip = vec![];
        pls.retain_mut(|p| match keys.get(&p.model) {
            Some(k) => {
                p.model = k.clone();
                true
            }
            None => {
                warn.push(format!("{}: model '{}' not provided", p.refdes, p.model));
                skip.push(p.refdes.clone());
                false
            }
        });
        let product = unique_name(&b.name, &mut names);
        spec.name = unique_name(&format!("{product} PCB"), &mut names);
        out_boards.push(SystemBoard {
            name: product,
            board: spec,
            placements: pls,
        });
        notes.push((warn, skip));
    }
    let mut out_parts = vec![];
    for (i, p) in parts.into_iter().enumerate() {
        let (key, file) = match p.colour {
            Some(rgb) => (
                format!("{} {rgb:.3?}", p.file),
                crate::recolour::recoloured(&p.model, rgb),
            ),
            None => (p.file, StepFile::clone(&p.model)),
        };
        out_parts.push(SystemPart {
            name: p.name,
            model: shared_key(&mut models, &key, &format!("part {}", i + 1), file),
            transform: p.transform,
        });
    }
    let (text, mut rep) = export_system_to(
        name,
        &out_boards,
        instances,
        &out_parts,
        &models,
        file_name,
        timestamp,
        out,
    )?;
    for (r, (mut warn, skip)) in rep.boards.iter_mut().zip(notes) {
        if let Ok(r) = r {
            warn.append(&mut r.warnings);
            r.warnings = warn;
            r.skipped.extend(skip);
        }
    }
    Ok((text, rep))
}

/// `want`, or `want (2)`, `want (3)` … when the name is taken; readers may join products of one name.
fn unique_name(want: &str, taken: &mut Vec<String>) -> String {
    let want = if want.is_empty() { "BOARD" } else { want };
    let name = std::iter::once(want.to_string())
        .chain((2..).map(|n| format!("{want} ({n})")))
        .find(|n| !taken.contains(n))
        .unwrap_or_default();
    taken.push(name.clone());
    name
}

/// 3D view of the board with its bodies: STEP bodies use `meshes` (keyed by
/// `model_id`, model frame, mm – e.g. from the mesh cache), extruded bodies
/// are triangulated directly. Same transforms as [`export_board_step_bodies`].
pub fn bodies_scene(
    b: &Board,
    meshes: &BTreeMap<String, crate::mesh::Mesh>,
    opts: &ModelExportOptions,
    tol: f64,
) -> (Vec<u8>, crate::view::SceneReport) {
    bodies_scene_layers(b, meshes, opts, None, tol).0
}

/// [`bodies_scene`] with the outer-layer artwork (copper, silkscreen) of
/// [`crate::layers::layer_art`] when `layers` is given (one node per layer,
/// named after the stack-up layer).
pub fn bodies_scene_layers(
    b: &Board,
    meshes: &BTreeMap<String, crate::mesh::Mesh>,
    opts: &ModelExportOptions,
    layers: Option<&crate::layers::LayerArtOptions>,
    tol: f64,
) -> (
    (Vec<u8>, crate::view::SceneReport),
    Option<crate::layers::LayerArtReport>,
) {
    let mut out = vec![];
    let (rep, lrep) = bodies_scene_layers_to(b, meshes, opts, layers, tol, &mut out)
        .expect("writing to a Vec cannot fail");
    ((out, rep), lrep)
}

/// [`bodies_scene_layers`] streamed to `w` (e.g. a `BufWriter<File>`): the
/// .glb is never held in memory. Returns the scene and layer-art reports.
pub fn bodies_scene_layers_to<W: std::io::Write>(
    b: &Board,
    meshes: &BTreeMap<String, crate::mesh::Mesh>,
    opts: &ModelExportOptions,
    layers: Option<&crate::layers::LayerArtOptions>,
    tol: f64,
    w: &mut W,
) -> std::io::Result<(
    crate::view::SceneReport,
    Option<crate::layers::LayerArtReport>,
)> {
    let (spec, _) = board_spec(b, opts);
    let (extra, lrep) = match layers {
        Some(lo) => {
            let (l, r) = crate::layers::layer_art_on(b, &spec.loops(), spec.thickness, lo);
            (
                l.into_iter().map(|l| (l.name, l.mesh)).collect::<Vec<_>>(),
                Some(r),
            )
        }
        None => (vec![], None),
    };
    let (pls, _, _) = body_placements(b, spec.thickness);
    let mut generated: BTreeMap<String, crate::mesh::Mesh> = BTreeMap::new();
    for body in b.bodies().iter() {
        if body.model != BodyModel::Extruded {
            continue;
        }
        let (lo, hi) = (to_mm(body.standoff), to_mm(body.overall));
        if body.outline.vertices.is_empty() || hi <= lo {
            continue;
        }
        let (z0, z1) = match body.side {
            tr_model::Side::Top => (spec.thickness + lo, spec.thickness + hi),
            tr_model::Side::Bottom => (-hi, -lo),
        };
        let mut m = crate::view::extrusion_mesh(&[contour_profile(&body.outline)], z0, z1, tol);
        m.paint([0.25, 0.25, 0.25]);
        generated.insert(extruded_key(body), m);
    }
    let lookup = |k: &str| generated.get(k).or_else(|| meshes.get(k));
    Ok((
        crate::view::board_scene_lookup_to(&spec, &pls, &lookup, &extra, tol, w)?,
        lrep,
    ))
}

/// Scene-level vetting summary of a board's 3D bodies: every model
/// once, with its tag and designators ([`crate::vet::model_list`]). Generated
/// extruded bodies are always clean; `tag_of` answers for STEP models (e.g.
/// `GlbMeta::vet` of their cache entries).
pub fn bodies_model_list(
    b: &Board,
    tag_of: &dyn Fn(&str) -> Option<String>,
) -> crate::vet::ModelList {
    // keys do not depend on the thickness; the stack-up value keeps the placements real
    let (pls, generated, _) = body_placements(b, to_mm(b.stackup().thickness()));
    crate::vet::model_list(&pls, &|k: &str| {
        if generated.contains_key(k) {
            Some("clean".into())
        } else {
            tag_of(k)
        }
    })
}

/// [`bodies_model_list`] from the cache metadata of each STEP model
/// (`GlbMeta`: vetting tag and whether the native mesh needs the fallback
/// mesher). Generated extruded bodies are clean and complete.
pub fn bodies_model_list_meta(
    b: &Board,
    meta_of: &dyn Fn(&str) -> Option<crate::glb::GlbMeta>,
) -> crate::vet::ModelList {
    let (pls, generated, _) = body_placements(b, to_mm(b.stackup().thickness()));
    crate::vet::model_list_meta(&pls, &|k: &str| {
        if generated.contains_key(k) {
            Some(crate::glb::GlbMeta {
                source: "tr-3d".into(),
                vet: "clean".into(),
                ..Default::default()
            })
        } else {
            meta_of(k)
        }
    })
}

#[derive(Debug, Clone, PartialEq)]
pub enum EmbeddedError {
    Inflate(String),
    NotStep,
}

impl std::fmt::Display for EmbeddedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EmbeddedError::Inflate(e) => write!(f, "embedded model: inflate failed ({e})"),
            EmbeddedError::NotStep => write!(f, "embedded model: data is not an ISO 10303-21 file"),
        }
    }
}
impl std::error::Error for EmbeddedError {}

/// Largest inflated embedded model accepted (a compression bomb in a board
/// file must not take the application's memory). 512 MiB of STEP text is
/// far above any component model.
pub const EMBEDDED_MAX_BYTES: usize = 512 << 20;

/// STEP text of an embedded model stream as the board reader returns it
/// (zlib; raw deflate and uncompressed text are accepted too).
pub fn embedded_step(raw: &[u8]) -> Result<String, EmbeddedError> {
    let is_step = |d: &[u8]| {
        let start = d.iter().position(|c| !c.is_ascii_whitespace()).unwrap_or(0);
        d[start..].starts_with(b"ISO-10303-21")
    };
    let data = if is_step(raw) {
        raw.to_vec()
    } else {
        miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(raw, EMBEDDED_MAX_BYTES)
            .or_else(|_| {
                miniz_oxide::inflate::decompress_to_vec_with_limit(raw, EMBEDDED_MAX_BYTES)
            })
            // not the error itself: it holds the data unpacked so far
            .map_err(|e| EmbeddedError::Inflate(format!("{:?}", e.status)))?
    };
    if !is_step(&data) {
        return Err(EmbeddedError::NotStep);
    }
    Ok(String::from_utf8_lossy(&data).into_owned())
}

/// Mesh of an embedded model through the cache, keyed by the checksum stored
/// with the model (`model.checksum`; contents hash when empty). `load_raw`
/// returns the model's raw stream (zlib as the board reader delivers it) and
/// is only called on a cache miss.
pub fn embedded_model_mesh(
    cache: &crate::cache::MeshCache,
    model: &tr_model::EmbeddedModel,
    load_raw: impl FnOnce() -> std::io::Result<Vec<u8>>,
) -> Result<crate::cache::Cached, crate::cache::CacheError> {
    let alias = if model.checksum.is_empty() {
        String::new()
    } else {
        format!("embedded:{}", model.checksum)
    };
    cache.get_or_build_aliased(&alias, || {
        let raw = load_raw()?;
        embedded_step(&raw)
            .map(String::into_bytes)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e.to_string()))
    })
}
