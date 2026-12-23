//! Pour diagnostics (run 15): per-piece numbers for a poured or stored fill
//! and a classified XOR between a re-pour and a stored fill, so a corpus
//! comparison (a local reference test, private boards, local
//! only) can report *what kind* of copper differs without exporting any design
//! content: areas, widths, distances and the kind of the nearest feature.
//!
//! Nothing here changes copper; it is read-only analysis on top of
//! [`crate::boolean`], [`crate::dist`] and the geometry board's index.

use crate::board::{GeomBoard, Kind};
use crate::boolean::{self, Shapes};
use crate::dist::{core_dist, Core, CoreKind};
use crate::index::{LayerId, ObjId};
use crate::model::{ring_of, CONTOUR_TOL};
use crate::shape::*;
use tr_model::{Board, NetId};

/// One connected piece of copper.
#[derive(Clone, Debug, PartialEq)]
pub struct PieceInfo {
    /// Area, model units² (10 pm)².
    pub area: f64,
    pub bbox: BBox,
    /// Number of holes (voids) in the piece.
    pub holes: usize,
    /// Smallest distance from the piece to the board outline / a board
    /// cut-out boundary (model units); `f64::INFINITY` without an outline.
    pub edge_dist: f64,
    /// Largest distance of a piece vertex from the board outline / cut-outs.
    pub edge_dist_max: f64,
    /// Lower bound of the widest disc that fits in the piece (diameter, model
    /// units, resolved to [`WIDTH_RES`], at most [`WIDTH_CAP`]): erosion by
    /// `width / 2` leaves copper.
    pub width: Coord,
    /// Nearest copper object on the layer (excluding the polygon itself):
    /// (id, kind, same net as the pour, distance in model units; 0 = touches
    /// or overlaps). `None` when nothing lies within [`NEAR_REACH`].
    pub nearest: Option<(ObjId, Kind, bool, f64)>,
}

impl PieceInfo {
    /// Touches (or overlaps) copper of the pour's own net: a piece without
    /// this is an island in the RefEDA "dead copper" sense.
    pub fn touches_net(&self) -> bool {
        matches!(self.nearest, Some((_, _, true, d)) if d <= 0.0)
    }
}

/// Width resolution of [`PieceInfo::width`]: 1 µm.
pub const WIDTH_RES: Coord = UM;
/// Widths are measured up to this (wider pieces report `WIDTH_CAP`): 2 mm.
pub const WIDTH_CAP: Coord = 2 * MM;
/// Search radius for [`PieceInfo::nearest`]: 2 mm.
pub const NEAR_REACH: Coord = 2 * MM;

/// What a difference piece most likely comes from: the feature nearest to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DiffClass {
    /// Board outline or cut-out is the nearest feature.
    Edge,
    /// A pad / via of the pour's own net (connection style, thermal spokes).
    SameNetLand,
    /// Other same-net copper (track, arc, fill, region, pour – pour over same
    /// net).
    SameNetOther,
    /// Copper of another net (clearance).
    OtherNet,
    /// The whole piece exists in one fill only and touches no same-net copper
    /// (island / dead copper kept or removed differently).
    Island,
    /// Nothing within [`NEAR_REACH`].
    Open,
}

/// One XOR piece between a re-pour and a stored fill.
#[derive(Clone, Debug)]
pub struct DiffPiece {
    /// `true`: copper only in the re-pour; `false`: only in the stored fill.
    pub extra: bool,
    pub info: PieceInfo,
    pub class: DiffClass,
}

fn rings_of(sh: &[Vec<boolean::IP>]) -> Vec<Vec<Pt>> {
    sh.iter()
        .map(|r| r.iter().map(|p| boolean::pt(*p)).collect())
        .collect()
}

/// Board outline + cut-outs as closed polyline cores.
fn edge_cores(b: &Board) -> Vec<Core> {
    let mut v = Vec::new();
    let mut add = |mut ring: Vec<Pt>| {
        if ring.len() >= 3 {
            ring.push(ring[0]);
            v.push(Core::new(CoreKind::Polyline(ring), 0.0));
        }
    };
    if !b.outline().is_empty() {
        let ring = ring_of(b.outline(), CONTOUR_TOL);
        // zero-width outline slits are no board edge when pours ignore them
        // (RefEDA probe P3 outline half, run 59)
        add(if crate::model::OUTLINE_SLITS {
            ring
        } else {
            boolean::drop_ring_spikes(&ring)
        });
    }
    // a zero-area cut-out is no board edge (RefEDA probe P3, run 45)
    for (_, c) in b
        .board_cutouts()
        .filter(|(_, c)| !boolean::ring_is_flat(&ring_of(c, CONTOUR_TOL)))
    {
        add(ring_of(c, CONTOUR_TOL));
    }
    v
}

/// Widest-disc lower bound of one piece by bisection on erosion.
fn piece_width(sh: &Shapes) -> Coord {
    let bb = boolean::shape_bboxes(sh)[0];
    let fits =
        |w: Coord| boolean::area(&boolean::offset(sh, -(w / 2), boolean::Join::Miter(0.5))) > 0.0;
    let mut hi = (bb.max.x - bb.min.x).min(bb.max.y - bb.min.y) + WIDTH_RES; // never fits
    if hi > WIDTH_CAP {
        if fits(WIDTH_CAP) {
            return WIDTH_CAP;
        }
        hi = WIDTH_CAP;
    }
    let mut lo: Coord = 0;
    while hi - lo > WIDTH_RES {
        let mid = (lo + hi) / 2;
        if fits(mid) {
            lo = mid
        } else {
            hi = mid
        }
    }
    lo
}

fn info(
    g: &GeomBoard,
    layer: LayerId,
    net: Option<NetId>,
    skip: Option<ObjId>,
    edges: &[Core],
    sh: &Shapes,
) -> PieceInfo {
    let rings = rings_of(&sh[0]);
    let bbox = boolean::shape_bboxes(sh)[0];
    let core = Core::new(CoreKind::Area(rings.clone()), 0.0);
    let mut edge_dist = f64::INFINITY;
    let mut edge_dist_max: f64 = 0.0;
    for e in edges {
        edge_dist = edge_dist.min(core_dist(&core, e));
    }
    if !edges.is_empty() {
        for p in rings.iter().flatten() {
            let pc = Core::new(CoreKind::Point(*p), 0.0);
            let d = edges
                .iter()
                .map(|e| core_dist(&pc, e))
                .fold(f64::INFINITY, f64::min);
            edge_dist_max = edge_dist_max.max(d);
        }
    } else {
        edge_dist_max = f64::INFINITY;
    }
    let mut nearest: Option<(ObjId, Kind, bool, f64)> = None;
    for id in g.index.query_box(layer, bbox.inflate(NEAR_REACH)) {
        if Some(id) == skip {
            continue;
        }
        let Some(o) = g.get(id) else { continue };
        let Some(part) = o.part_on(layer) else {
            continue;
        };
        let d = (core_dist(&core, &part.core) - part.core.r).max(0.0);
        if d > NEAR_REACH as f64 {
            continue;
        }
        let same = net.is_some() && o.net == net;
        // nearest; on ties prefer same-net copper (a touching land decides
        // "connected"), then the lower id (deterministic)
        let better = match nearest {
            None => true,
            Some((nid, _, ns, nd)) => {
                d < nd || (d == nd && (same && !ns || same == ns && id < nid))
            }
        };
        if better {
            nearest = Some((id, o.kind, same, d));
        }
    }
    PieceInfo {
        area: boolean::area(sh),
        bbox,
        holes: sh[0].len() - 1,
        edge_dist,
        edge_dist_max,
        width: piece_width(sh),
        nearest,
    }
}

/// Per-piece numbers of `fill` (grid shapes, e.g. a pour result or a stored
/// fill after [`fill_shapes`]) on copper layer `layer` for a pour of `net`.
/// `skip` = the polygon's own geometry id (its stored fill is in `g`).
pub fn pieces(
    g: &GeomBoard,
    b: &Board,
    layer: LayerId,
    net: Option<NetId>,
    skip: Option<ObjId>,
    fill: &Shapes,
) -> Vec<PieceInfo> {
    let edges = edge_cores(b);
    fill.iter()
        .filter(|s| !s.is_empty())
        .map(|s| info(g, layer, net, skip, &edges, &vec![s.clone()]))
        .collect()
}

/// Model fill shapes → one set of grid shapes (union, so tile-form or
/// overlapping stored regions count as their copper area).
pub fn fill_shapes(fill: &[tr_model::Shape], tol: Coord) -> Shapes {
    let polys: Vec<Shapes> = fill
        .iter()
        .map(|s| boolean::to_polys(&Shape::Polygon(crate::model::poly_of(s, tol)), tol, false))
        .collect();
    boolean::union_all(polys.iter())
}

/// Classified XOR between a re-pour (`poured`) and a stored fill (`stored`)
/// of the polygon `skip` (geometry id) of `net` on `layer`. Pieces smaller
/// than `min_area` (model units²) are dropped (vertex noise).
#[allow(clippy::too_many_arguments)]
pub fn diff(
    g: &GeomBoard,
    b: &Board,
    layer: LayerId,
    net: Option<NetId>,
    skip: Option<ObjId>,
    poured: &Shapes,
    stored: &Shapes,
    min_area: f64,
) -> Vec<DiffPiece> {
    let edges = edge_cores(b);
    let mut out = Vec::new();
    for (extra, x, y) in [(true, poured, stored), (false, stored, poured)] {
        // whole pieces of x that y does not touch at all: islands
        let whole: Vec<Shapes> = x.iter().map(|s| vec![s.clone()]).collect();
        for s in boolean::difference(x, y) {
            let one: Shapes = vec![s];
            let a = boolean::area(&one);
            if a < min_area {
                continue;
            }
            let i = info(g, layer, net, skip, &edges, &one);
            let is_whole = whole.iter().any(|w| {
                (boolean::area(w) - a).abs() <= 1e-6 * a.max(1.0)
                    && boolean::area(&boolean::intersection(w, &one)) >= a * (1.0 - 1e-9)
            });
            let class = classify(&i, is_whole);
            out.push(DiffPiece {
                extra,
                info: i,
                class,
            });
        }
    }
    out.sort_by(|p, q| q.info.area.total_cmp(&p.info.area));
    out
}

fn classify(i: &PieceInfo, whole: bool) -> DiffClass {
    if whole && !i.touches_net() {
        return DiffClass::Island;
    }
    let obj = i.nearest.map(|n| n.3).unwrap_or(f64::INFINITY);
    if i.edge_dist <= obj && i.edge_dist.is_finite() {
        return DiffClass::Edge;
    }
    match i.nearest {
        None => DiffClass::Open,
        Some((_, Kind::Pad | Kind::Via, true, _)) => DiffClass::SameNetLand,
        Some((_, _, true, _)) => DiffClass::SameNetOther,
        Some(_) => DiffClass::OtherNet,
    }
}

/// Summary of [`diff`]: (class, extra) → (pieces, total area model units²).
pub fn summarize(d: &[DiffPiece]) -> std::collections::BTreeMap<(DiffClass, bool), (usize, f64)> {
    let mut m = std::collections::BTreeMap::new();
    for p in d {
        let e = m.entry((p.class, p.extra)).or_insert((0usize, 0.0f64));
        e.0 += 1;
        e.1 += p.info.area;
    }
    m
}

/// One call for a corpus comparison: re-pour polygon `id` (untiled
/// [`crate::model::pour_polygon`], the polygon's own stored fill ignored) and
/// classify the XOR against its stored `fill`. `None` when the polygon has no
/// stored fill, is not on a copper layer or is outline-only. Pieces under
/// 1 µm² are dropped. Returns (re-poured shapes, stored shapes, pieces).
pub fn polygon_diff(
    g: &GeomBoard,
    b: &Board,
    id: tr_model::PolygonId,
    rule: &dyn crate::drc::ClearanceRule,
) -> Option<(Shapes, Shapes, Vec<DiffPiece>)> {
    let p = b.polygon(id)?;
    let stored = p.fill.as_ref()?;
    let tr_model::Layer::Copper(layer) = p.layer else {
        return None;
    };
    let tol = crate::model::pour_tol(p.settings.arc_tolerance);
    let poured = fill_shapes(&crate::model::pour_polygon(g, b, id, rule)?, tol);
    let stored = fill_shapes(stored, tol);
    let d = diff(
        g,
        b,
        layer,
        p.net,
        Some(crate::model::gid(id)),
        &poured,
        &stored,
        (UM * UM) as f64,
    );
    Some((poured, stored, d))
}
