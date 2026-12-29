//! One report for tr-check: every geometric check of this crate on an
//! tr-model board, as [`Finding`]s of one type, sorted deterministically.
//!
//! Kinds and what their fields mean (DESIGN.md §6c):
//!
//! | kind | `layer` | `objs` | `actual` / `required` |
//! |---|---|---|---|
//! | `Clearance` | copper layer | the pair (a < b) | gap / rule |
//! | `BoardEdge` | copper layer | copper object, outline ([`OUTLINE_ID`]) or cut-out id | gap / rule (0 = outside) |
//! | `HoleToHole` | first shared copper layer | the two drilled pads / vias | gap / rule |
//! | `AnnularRing` | copper layer | the pad / via | ring / rule (0 = breakout) |
//! | `Short` | copper layer | two touching objects of different nets, a copper text (no net) touching netted copper (probe T1e), or two SMD pads with a missing net ([`crate::board::ShortKey::shorts`]) | 0 / 0 |
//! | `Open` | – | smallest object id of every island of the net, ascending | islands / 1 |
//! | `StarvedThermal` | pour layer | pad / via, polygon | spokes connected / asked |
//! | `Width` | copper layer | the track / arc | width / violated bound of its `Width` rule |
//! | `Neck` | pour layer | the polygon | thinnest local copper width / min width (all sites: [`crate::neck::polygon_necks`]) |
//! | `Neck` | plane layer | the plane piece at the site | thinnest plane copper width / `plane_neck_width` (all sites: [`plane_neck_state`]) |
//! | `Keepout` | copper layer | copper object, keep-out primitive (Keep-Out layer or keep-out flag) | gap / rule ([`crate::model::check_keepouts`]) |
//!
//! `nets` = the nets involved (sorted, no-net excluded), `at` = a location
//! for markers (witness point of the closest approach, drill centre, …).

use crate::board::GeomBoard;
use crate::conn::{Connectivity, OnlineConn};
use crate::dist::core_witness;
use crate::drc::{check_board, check_board_par, OnlineDrc, Violation};
use crate::index::{LayerId, ObjId};
use crate::model::{
    check_board_edge_poured, check_keepouts, gid, Applied, EdgeChecker, KeepoutChecker,
    ModelClearance, PourCache, OUTLINE_ID,
};
use crate::shape::{Coord, Pt};
use std::collections::{BTreeMap, BTreeSet};
use tr_model::{Board, NetId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FindingKind {
    Clearance,
    BoardEdge,
    HoleToHole,
    AnnularRing,
    Short,
    Open,
    StarvedThermal,
    Width,
    Neck,
    /// Copper too close to (or on) a keep-out primitive (run 35).
    Keepout,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub kind: FindingKind,
    pub layer: Option<LayerId>,
    pub objs: Vec<ObjId>,
    pub nets: Vec<NetId>,
    pub actual: f64,
    pub required: Coord,
    pub at: Pt,
}

/// Which checks [`check_all`] runs (all by default).
#[derive(Clone, Copy, Debug)]
pub struct CheckOpts {
    pub clearance: bool,
    pub board_edge: bool,
    pub hole_to_hole: bool,
    pub annular_ring: bool,
    pub shorts: bool,
    pub opens: bool,
    /// Needs the [`PourCache`] that poured the polygons.
    pub thermals: bool,
    /// Clearance check on scoped threads ([`check_board_par`], same output).
    pub parallel: bool,
    /// Track / arc widths against the `Width` rules.
    pub widths: bool,
    /// Polygon fills thinner than their min-neck setting (or `neck_width`).
    pub necks: bool,
    /// Min copper width for every polygon fill (> 0 overrides the polygons'
    /// own min-neck settings; 0 = per polygon, polygons without one unchecked).
    pub neck_width: Coord,
    /// Min copper width of plane layers (needs the [`PourCache`] with its
    /// plane cache; 0 = planes unchecked). No model setting exists for it
    /// (the reference has none); relief spokes narrower than it are sites.
    pub plane_neck_width: Coord,
    /// Copper ↔ keep-out primitives ([`crate::model::check_keepouts`]).
    pub keepouts: bool,
    /// Regions with this id or above are pieces of poured copper: the board-edge check takes the distances of the
    /// kind "Poly" for them (see [`ModelClearance::pour_pieces_from`]).
    pub pour_from: ObjId,
}

impl CheckOpts {
    /// Nothing selected (combine with struct update syntax).
    pub fn none() -> Self {
        CheckOpts {
            clearance: false,
            board_edge: false,
            hole_to_hole: false,
            annular_ring: false,
            shorts: false,
            opens: false,
            thermals: false,
            parallel: true,
            widths: false,
            necks: false,
            neck_width: 0,
            plane_neck_width: 0,
            keepouts: false,
            pour_from: ObjId::MAX,
        }
    }
}

impl Default for CheckOpts {
    fn default() -> Self {
        CheckOpts {
            clearance: true,
            board_edge: true,
            hole_to_hole: true,
            annular_ring: true,
            shorts: true,
            opens: true,
            thermals: true,
            parallel: true,
            widths: true,
            necks: true,
            neck_width: 0,
            plane_neck_width: 0,
            keepouts: true,
            pour_from: ObjId::MAX,
        }
    }
}

fn nets_of(g: &GeomBoard, ids: &[ObjId]) -> Vec<NetId> {
    let mut v: Vec<NetId> = ids
        .iter()
        .filter_map(|id| g.get(*id).and_then(|o| o.net))
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

fn from_violation(g: &GeomBoard, kind: FindingKind, v: Violation) -> Finding {
    let objs = if v.a == v.b {
        vec![v.a]
    } else {
        vec![v.a, v.b]
    };
    let nets = nets_of(g, &objs);
    Finding {
        kind,
        layer: Some(v.layer),
        objs,
        nets,
        actual: v.actual,
        required: v.required,
        at: v.at,
    }
}

fn centre(g: &GeomBoard, id: ObjId) -> Pt {
    let Some(b) = g.get(id).map(|o| o.bbox()) else {
        return Pt::new(0, 0);
    };
    Pt::new(b.min.x / 2 + b.max.x / 2, b.min.y / 2 + b.max.y / 2)
}

/// Run the selected checks. `g` must be in sync with `b` (pour fills
/// included); `pours` is the cache that poured them (thermal check only).
/// Sorted by (kind, layer, objs).
pub fn check_all(
    g: &GeomBoard,
    b: &Board,
    pours: Option<&PourCache>,
    opts: &CheckOpts,
) -> Vec<Finding> {
    let mut out: Vec<Finding> = Vec::new();
    // touching different-net pairs are clearance violations with gap 0 when
    // every rule asks for a positive gap: shorts come for free then
    let mut short_pairs: Option<Vec<(LayerId, ObjId, ObjId, Pt)>> = None;
    if opts.clearance {
        let rule = ModelClearance::new(b);
        let v = if opts.parallel {
            check_board_par(g, &rule)
        } else {
            check_board(g, &rule)
        };
        if opts.shorts && rule.min_rule() > 0 {
            let mut sp: Vec<(LayerId, ObjId, ObjId, Pt)> = v
                .iter()
                .filter(|x| x.actual <= 0.0)
                .filter(|x| {
                    let (oa, ob) = (g.get(x.a).unwrap(), g.get(x.b).unwrap());
                    let copper =
                        |o: &crate::board::Obj| o.part_on(x.layer).is_some_and(|p| !p.npth);
                    crate::board::obj_shorts(oa, ob) && copper(oa) && copper(ob)
                })
                .map(|x| (x.layer, x.a, x.b, x.at))
                .collect();
            sp.sort_unstable_by_key(|p| (p.1, p.2, p.0));
            short_pairs = Some(sp);
        }
        out.extend(
            v.into_iter()
                .map(|v| from_violation(g, FindingKind::Clearance, v)),
        );
    }
    if opts.board_edge {
        for v in check_board_edge_poured(g, b, opts.pour_from, Default::default()) {
            let mut f = from_violation(g, FindingKind::BoardEdge, v);
            f.nets = nets_of(g, &f.objs[..1]);
            out.push(f);
        }
    }
    if opts.keepouts {
        out.extend(
            check_keepouts(g, b)
                .into_iter()
                .map(|v| keepout_finding(g, &v)),
        );
    }
    if opts.hole_to_hole {
        out.extend(
            crate::holes::check_hole_to_hole(b)
                .into_iter()
                .map(|v| from_violation(g, FindingKind::HoleToHole, v)),
        );
    }
    if opts.annular_ring {
        out.extend(
            crate::holes::check_annular_ring(b)
                .into_iter()
                .map(|v| from_violation(g, FindingKind::AnnularRing, v)),
        );
    }
    // connectivity (shorts / opens) and thermals are independent: run them
    // side by side when parallel
    let want_conn = opts.shorts || opts.opens;
    let therm_cache = pours.filter(|_| opts.thermals);
    let (cf, tf) = if opts.parallel && want_conn && therm_cache.is_some() {
        std::thread::scope(|sc| {
            let h = sc.spawn(|| thermal_findings(g, b, therm_cache.unwrap()));
            let c = conn_findings(g, opts, short_pairs);
            (c, h.join().expect("thermal thread"))
        })
    } else {
        let c = if want_conn {
            conn_findings(g, opts, short_pairs)
        } else {
            Vec::new()
        };
        (
            c,
            therm_cache
                .map(|c| thermal_findings(g, b, c))
                .unwrap_or_default(),
        )
    };
    out.extend(cf);
    out.extend(tf);
    if opts.widths {
        out.extend(width_findings(b));
    }
    if opts.necks {
        out.extend(neck_findings(b, pours, opts.neck_width, opts.parallel));
    }
    if let (Some(planes), w) = (pours.and_then(|c| c.planes()), opts.plane_neck_width) {
        if w > 0 {
            out.extend(plane_neck_findings(g, planes, w));
        }
    }
    sort_findings(&mut out);
    out
}

/// Width rule slack: file unit rounding (RefEDA stores 0.1 µin steps).
pub const WIDTH_SLACK: Coord = 3 * crate::shape::NM;

/// Slack of copper clearance and of the clearance to keep-outs, MEASURED in RefEDA 26.10.1 (batch check, limits 10 mil
/// and 0.175 mm, straight and oblique gaps): 19 file units (48 nm) short of the rule is passed, 20 (51 nm) reported.
/// More than the rounding of places and sizes to file units can add up to.
pub const GAP_SLACK: Coord = 50 * crate::shape::NM;

/// Slack of the board-edge clearance, MEASURED as [`GAP_SLACK`]: 20 file units short is passed, 21 reported.
pub const EDGE_SLACK: Coord = 20 * tr_model::units::FILE_UNIT_REFEDA;

/// Slack of hole to hole, MEASURED as [`GAP_SLACK`]: half a file unit (an odd diameter) is passed, one unit and
/// 0.75 unit in an oblique direction are reported. The annular ring has none: half a unit is reported.
pub const HOLE_SLACK: Coord = tr_model::units::FILE_UNIT_REFEDA / 2;

/// How much the outline of object `id` on copper layer `l` may be off because its arcs are flattened
/// ([`crate::model::CONTOUR_TOL`]): 0 for tracks, plain pads, vias and shapes without arcs. Added to the slack, so
/// that the flattening alone never makes a violation.
pub fn chord_slack(b: &Board, id: ObjId, l: LayerId) -> Coord {
    use tr_model::{KeepoutGeom, ObjKind, ObjectId, PadShape};
    let curved = |s: &tr_model::Shape| s.outer.has_arcs() || s.holes.iter().any(|h| h.has_arcs());
    let flattened = match b.kind_of(ObjectId(id)) {
        Some(ObjKind::Text) => true,
        Some(ObjKind::Region) => b
            .region(tr_model::RegionId(id))
            .is_some_and(|r| curved(&r.shape)),
        Some(ObjKind::Pad) => b.pad(tr_model::PadId(id)).is_some_and(|p| {
            matches!(p.shape_on(l, b.copper_count().max(1)), Some(PadShape::Custom { shape }) if curved(shape))
        }),
        Some(ObjKind::Keepout) => b
            .keepouts()
            .iter()
            .any(|k| k.id.0 == id && matches!(&k.geom, KeepoutGeom::Area(a) if curved(a))),
        _ => false,
    };
    if flattened {
        crate::model::CONTOUR_TOL
    } else {
        0
    }
}

/// Is `actual` short of `required` by more than `slack`? Touching or overlapping (`actual` ≤ 0) is never excused.
pub fn short_of(actual: f64, required: Coord, slack: Coord) -> bool {
    let req = required as f64;
    actual < req - 1e-6 && (actual <= 0.0 || actual + (slack as f64) < req)
}

/// The `Width` finding of one track / arc (copper, not keep-out), if its
/// width is outside the range of the first matching `Width` rule (query kind
/// "Track" / "Arc"; no rule = unchecked).
pub fn width_finding(b: &Board, id: tr_model::ObjectId) -> Option<Finding> {
    use crate::model::{copper_ref, resolve_unary};
    use tr_model::rules::{ObjCtx, RuleKind};
    use tr_model::CopperRef;
    let (layer, width, net, comp, kind, flags, at) = match copper_ref(b, id)? {
        CopperRef::Track(t) => (
            t.layer,
            t.width,
            t.net,
            t.component,
            "Track",
            t.flags,
            Pt::new(t.start.x / 2 + t.end.x / 2, t.start.y / 2 + t.end.y / 2),
        ),
        CopperRef::Arc(a) => {
            let m = a.start_angle + (a.end_angle - a.start_angle).rem_euclid(360.0) / 2.0;
            let at = a.point_at(m);
            (a.layer, a.width, a.net, a.component, "Arc", a.flags, at)
        }
        _ => return None,
    };
    let tr_model::Layer::Copper(l) = layer else {
        return None;
    };
    if flags.keepout {
        return None;
    }
    let name = b.net_name(net);
    let classes: Vec<&str> = net
        .map(|x| b.classes_of(x).map(|c| c.name.as_str()).collect())
        .unwrap_or_default();
    let ctx = ObjCtx {
        net: name,
        classes: &classes,
        layer: Some(layer),
        component: comp
            .and_then(|c| b.component(c))
            .map(|c| c.designator.as_str()),
        diff_pair: net.and_then(|x| b.diff_pair_of(x)).map(|d| d.name.as_str()),
    };
    let Some(tr_model::Rule {
        kind: RuleKind::Width { width: r },
        ..
    }) = resolve_unary(b, |k| matches!(k, RuleKind::Width { .. }), &ctx, Some(kind))
    else {
        return None;
    };
    let bound = if width + WIDTH_SLACK < r.min {
        r.min
    } else if r.max > 0 && width > r.max + WIDTH_SLACK {
        r.max
    } else {
        return None;
    };
    Some(Finding {
        kind: FindingKind::Width,
        layer: Some(l),
        objs: vec![id.0],
        nets: net.into_iter().collect(),
        actual: width as f64,
        required: bound,
        at,
    })
}

/// [`width_finding`] for every track and arc.
pub fn width_findings(b: &Board) -> Vec<Finding> {
    let ids = b
        .tracks()
        .iter()
        .map(|t| tr_model::ObjectId::from(t.id))
        .chain(b.arcs().iter().map(|a| tr_model::ObjectId::from(a.id)));
    ids.filter_map(|id| width_finding(b, id)).collect()
}

/// The `Neck` finding of one polygon: its thinnest site. A polygon `pours`
/// poured with at least that min width is skipped: the pour's opening leaves
/// no neck (checked by `online_props` and `timing_budget_width_and_neck_check`
/// without the shortcut).
pub fn neck_finding(
    b: &Board,
    pours: Option<&PourCache>,
    id: tr_model::PolygonId,
    override_width: Coord,
) -> Option<Finding> {
    let st = neck_state(b, pours, id, override_width)?;
    neck_of(b, id, &st)
}

/// Every neck site of one polygon with the width and tolerance they were
/// taken at (kept by [`OnlineCheck`] to update them after a re-pour). `None`:
/// not a copper polygon, no fill or width, or skipped by the pour guarantee.
#[derive(Clone, Debug)]
pub struct NeckState {
    pub width: Coord,
    pub tol: Coord,
    pub blocks: crate::neck::BlockSites,
    /// the fill's pieces (converted shapes reused by the next update)
    pub cells: crate::neck::FillCells,
}

/// The sites of one polygon from scratch (see [`neck_finding`] for the skip).
pub fn neck_state(
    b: &Board,
    pours: Option<&PourCache>,
    id: tr_model::PolygonId,
    override_width: Coord,
) -> Option<NeckState> {
    let p = b.polygon(id)?;
    let tr_model::Layer::Copper(_) = p.layer else {
        return None;
    };
    let width = crate::neck::polygon_min_width(p, override_width);
    if width <= 0 || p.fill.as_ref().is_none_or(|f| f.is_empty()) {
        return None;
    }
    if pours
        .and_then(|c| c.poured_min_width(id))
        .is_some_and(|m| m >= width)
    {
        return None;
    }
    let tol = crate::model::pour_tol(p.settings.arc_tolerance);
    let (blocks, cells) = crate::neck::polygon_blocks_cells(p, override_width)?;
    Some(NeckState {
        width,
        tol,
        blocks,
        cells,
    })
}

/// The polygon's sites after a re-pour that changed its copper only inside
/// `changed` (the pour cache's dirty regions): [`crate::neck::BlockSites::update`]
/// on the new fill when width and tolerance are unchanged (equal to the
/// from-scratch result), else from scratch.
pub fn neck_state_update(
    b: &Board,
    pours: Option<&PourCache>,
    id: tr_model::PolygonId,
    override_width: Coord,
    old: &NeckState,
    changed: &[crate::shape::BBox],
) -> Option<NeckState> {
    let p = b.polygon(id)?;
    let tr_model::Layer::Copper(_) = p.layer else {
        return None;
    };
    let width = crate::neck::polygon_min_width(p, override_width);
    let tol = crate::model::pour_tol(p.settings.arc_tolerance);
    let fill = p.fill.as_ref().filter(|f| !f.is_empty() && width > 0)?;
    if pours
        .and_then(|c| c.poured_min_width(id))
        .is_some_and(|m| m >= width)
    {
        return None;
    }
    if width != old.width || tol != old.tol {
        return neck_state(b, pours, id, override_width);
    }
    let cells = crate::neck::FillCells::of_model_fill_reusing(fill, tol, Some(&old.cells));
    let mut blocks = old.blocks.clone();
    blocks.update(&cells, changed);
    Some(NeckState {
        width,
        tol,
        blocks,
        cells,
    })
}

/// The `Neck` finding of a polygon's sites: the thinnest one.
/// Under probe P1d's `Keep` answer ([`crate::model::THIN_PIECES`]) whole
/// pieces the pour's flat tip cuts leave thin
/// ([`crate::neck::is_flat_cut_piece`]) are no finding: a stored fill poured
/// that way keeps them (the sites themselves stay in [`NeckState`]).
fn neck_of(b: &Board, id: tr_model::PolygonId, st: &NeckState) -> Option<Finding> {
    let p = b.polygon(id)?;
    let tr_model::Layer::Copper(l) = p.layer else {
        return None;
    };
    let keep = crate::model::THIN_PIECES == crate::pour::ThinPieces::Keep;
    let w = st
        .blocks
        .sites
        .iter()
        .filter(|s| !(keep && crate::neck::is_flat_cut_piece(s, st.width)))
        .min_by_key(|s| (s.thickness, s.at.x, s.at.y))?;
    Some(Finding {
        kind: FindingKind::Neck,
        layer: Some(l),
        objs: vec![gid(id)],
        nets: p.net.into_iter().collect(),
        actual: w.thickness as f64,
        required: st.width,
        at: w.at,
    })
}

/// [`neck_finding`] for every copper polygon (in parallel when asked).
pub fn neck_findings(
    b: &Board,
    pours: Option<&PourCache>,
    override_width: Coord,
    parallel: bool,
) -> Vec<Finding> {
    let ids = neck_polygons(b, override_width);
    if parallel {
        crate::tiled::par_map(ids.len(), |k| {
            neck_finding(b, pours, ids[k], override_width)
        })
        .into_iter()
        .flatten()
        .collect()
    } else {
        ids.iter()
            .filter_map(|id| neck_finding(b, pours, *id, override_width))
            .collect()
    }
}

/// Neck sites of plane layer `l`'s copper at `width` (tile pieces of the
/// plane cache as cells, the cache's chord tolerance; run 18). `None`: no
/// such plane layer, no copper or no width.
pub fn plane_neck_state(
    planes: &crate::plane::PlaneCache,
    l: LayerId,
    width: Coord,
) -> Option<NeckState> {
    if width <= 0 {
        return None;
    }
    let pl = planes.layer(l)?;
    let cells = crate::neck::FillCells::from_pieces(pl.copper());
    if cells.is_empty() {
        return None;
    }
    let tol = planes.opts.tol;
    Some(NeckState {
        width,
        tol,
        blocks: crate::neck::BlockSites::new(&cells, width, tol, crate::neck::BLOCK_PITCH),
        cells,
    })
}

/// [`plane_neck_state`] after a plane update that recomputed the tiles in
/// `changed` (`PlaneChanges::boxes` of the layer): blocks reading them
/// re-evaluated, equal to the from-scratch state.
pub fn plane_neck_state_update(
    planes: &crate::plane::PlaneCache,
    l: LayerId,
    old: &NeckState,
    changed: &[crate::shape::BBox],
) -> Option<NeckState> {
    let pl = planes.layer(l)?;
    if old.tol != planes.opts.tol {
        return plane_neck_state(planes, l, old.width);
    }
    let cells = crate::neck::FillCells::from_pieces(pl.copper());
    if cells.is_empty() {
        return None;
    }
    let mut blocks = old.blocks.clone();
    blocks.update(&cells, changed);
    Some(NeckState {
        width: old.width,
        tol: old.tol,
        blocks,
        cells,
    })
}

/// The `Neck` finding of a plane layer: its thinnest site, `objs` = the
/// plane piece nearest to the site (the site lies in its copper).
fn plane_neck_of(g: &GeomBoard, l: LayerId, st: &NeckState) -> Option<Finding> {
    let w = st
        .blocks
        .sites
        .iter()
        .min_by_key(|s| (s.thickness, s.at.x, s.at.y))?;
    let probe = crate::shape::Shape::Circle { c: w.at, r: 0 };
    let near = crate::shape::BBox {
        min: w.at,
        max: w.at,
    }
    .inflate(st.width + st.tol);
    let piece = g
        .index
        .query_box(l, near)
        .filter(|id| crate::plane::is_plane_id(*id))
        .filter_map(|id| {
            g.get(id)
                .and_then(|o| o.part_on(l))
                .map(|p| ((crate::dist::distance(&p.shape, &probe) * 1e3) as i64, id))
        })
        .min()?
        .1;
    let objs = vec![piece];
    Some(Finding {
        kind: FindingKind::Neck,
        layer: Some(l),
        nets: nets_of(g, &objs),
        objs,
        actual: w.thickness as f64,
        required: st.width,
        at: w.at,
    })
}

/// One `Neck` finding per plane layer thinner than `width` somewhere.
pub fn plane_neck_findings(
    g: &GeomBoard,
    planes: &crate::plane::PlaneCache,
    width: Coord,
) -> Vec<Finding> {
    planes
        .layers
        .iter()
        .filter_map(|pl| {
            plane_neck_state(planes, pl.layer, width).and_then(|st| plane_neck_of(g, pl.layer, &st))
        })
        .collect()
}

/// Polygons with a fill and a width to check.
fn neck_polygons(b: &Board, override_width: Coord) -> Vec<tr_model::PolygonId> {
    b.polygons()
        .iter()
        .filter(|p| {
            crate::neck::polygon_min_width(p, override_width) > 0
                && p.fill.as_ref().is_some_and(|f| !f.is_empty())
        })
        .map(|p| p.id)
        .collect()
}

/// Every short-circuit pair ([`crate::board::obj_shorts`]: different nets, a
/// copper text touching netted copper, or pads with a missing net), per layer, located at the closest-approach witness.
fn shorts(g: &GeomBoard, pairs: &[(LayerId, ObjId, ObjId)]) -> Vec<Finding> {
    pairs
        .iter()
        .map(|&(l, a, b)| {
            let (oa, ob) = (g.get(a).unwrap(), g.get(b).unwrap());
            let at = core_witness(&oa.part_on(l).unwrap().core, &ob.part_on(l).unwrap().core);
            short_finding(g, l, a, b, at)
        })
        .collect()
}

/// The `Short` finding of a touching pair whose witness is known (the
/// clearance violation of the same pair, same order, has it).
fn short_finding(g: &GeomBoard, l: LayerId, a: ObjId, b: ObjId, at: Pt) -> Finding {
    let (oa, ob) = (g.get(a).unwrap(), g.get(b).unwrap());
    // a copper text has no net (probe T1e short): only the other's
    let mut nets: Vec<NetId> = [oa.net, ob.net].into_iter().flatten().collect();
    nets.sort_unstable();
    Finding {
        kind: FindingKind::Short,
        layer: Some(l),
        objs: vec![a, b],
        nets,
        actual: 0.0,
        required: 0,
        at,
    }
}

/// True if `id` is the board outline pseudo object of [`FindingKind::BoardEdge`].
pub fn is_outline(id: ObjId) -> bool {
    id == OUTLINE_ID
}

/// Starved plane relief: objs = [drill], layer = the plane layer.
fn plane_relief_finding(g: &GeomBoard, r: &crate::plane::PlaneRelief) -> Finding {
    let objs = vec![r.id];
    Finding {
        kind: FindingKind::StarvedThermal,
        layer: Some(r.layer),
        nets: nets_of(g, &objs),
        at: centre(g, r.id),
        objs,
        actual: r.connected as f64,
        required: r.expected as Coord,
    }
}

/// Starved thermal findings of every polygon poured by `cache`, and starved
/// plane reliefs of its plane layers.
fn thermal_findings(g: &GeomBoard, b: &Board, cache: &PourCache) -> Vec<Finding> {
    let mut out = Vec::new();
    if let Some(pc) = cache.planes() {
        out.extend(
            pc.relief_report()
                .iter()
                .filter(|r| r.starved())
                .map(|r| plane_relief_finding(g, r)),
        );
    }
    let polys: Vec<(tr_model::PolygonId, LayerId)> = b
        .polygons()
        .iter()
        .filter_map(|p| match p.layer {
            tr_model::Layer::Copper(i) => Some((p.id, i)),
            _ => None,
        })
        .collect();
    let reps = crate::tiled::par_map(polys.len(), |k| {
        thermal_of(g, cache, polys[k].0, polys[k].1)
    });
    for rep in reps {
        out.extend(rep);
    }
    out
}

/// Starved thermal findings of one polygon on copper layer `l`.
fn thermal_of(
    g: &GeomBoard,
    cache: &PourCache,
    pid: tr_model::PolygonId,
    l: LayerId,
) -> Vec<Finding> {
    cache
        .thermal_report(g, pid)
        .into_iter()
        .filter(|t| t.starved())
        .map(|t| thermal_finding(g, pid, l, &t))
        .collect()
}

fn thermal_finding(
    g: &GeomBoard,
    pid: tr_model::PolygonId,
    l: LayerId,
    t: &crate::tiled::ThermalCheck,
) -> Finding {
    let objs = vec![t.id, gid(pid)];
    Finding {
        kind: FindingKind::StarvedThermal,
        layer: Some(l),
        nets: nets_of(g, &objs[..1]),
        at: centre(g, t.id),
        objs,
        actual: t.connected as f64,
        required: t.expected as Coord,
    }
}

/// Short and open findings from the connectivity graph.
fn conn_findings(
    g: &GeomBoard,
    opts: &CheckOpts,
    short_pairs: Option<Vec<(LayerId, ObjId, ObjId, Pt)>>,
) -> Vec<Finding> {
    let mut out = Vec::new();
    let conn = match (opts.shorts, short_pairs) {
        (true, Some(p)) => {
            // witnesses from the clearance violations of the same pairs
            out.extend(
                p.into_iter()
                    .map(|(l, a, b, at)| short_finding(g, l, a, b, at)),
            );
            Connectivity::build(g)
        }
        (true, None) => {
            let (c, pairs) = Connectivity::build_with_shorts(g);
            out.extend(shorts(g, &pairs));
            c
        }
        (false, _) => Connectivity::build(g),
    };
    if opts.opens {
        for (net, comps) in conn.islands_per_net() {
            if comps.len() < 2 {
                continue;
            }
            let mut objs: Vec<ObjId> = comps
                .iter()
                .map(|k| {
                    *conn.components[*k]
                        .objs
                        .iter()
                        .find(|id| g.get(**id).and_then(|o| o.net) == Some(net))
                        .unwrap()
                })
                .collect();
            objs.sort_unstable();
            out.push(open_finding(g, net, objs));
        }
    }
    out
}

fn open_finding(g: &GeomBoard, net: NetId, objs: Vec<ObjId>) -> Finding {
    let at = centre(g, objs[1]);
    Finding {
        kind: FindingKind::Open,
        layer: None,
        actual: objs.len() as f64,
        objs,
        nets: vec![net],
        required: 1,
        at,
    }
}

fn sort_findings(out: &mut [Finding]) {
    out.sort_by(|x, y| (x.kind, x.layer, &x.objs).cmp(&(y.kind, y.layer, &y.objs)));
}

/// Identity of a finding: (kind, layer, objs) – unique within a report and
/// the report's sort order.
pub type FindingKey = (FindingKind, Option<LayerId>, Vec<ObjId>);

impl Finding {
    pub fn key(&self) -> FindingKey {
        (self.kind, self.layer, self.objs.clone())
    }
}

/// What one [`OnlineCheck::update`] changed: findings that disappeared (by
/// key) and findings that are new or changed (location, distance, nets).
/// Both sorted by key. Applying it to the previous report gives the new one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FindingDelta {
    pub removed: Vec<FindingKey>,
    pub upserted: Vec<Finding>,
}

impl FindingDelta {
    pub fn is_empty(&self) -> bool {
        self.removed.is_empty() && self.upserted.is_empty()
    }
}

/// [`check_all`] kept current per edit (the editor's live DRC panel): every
/// finding kind of [`check_all`], updated from what [`PourCache::apply`]
/// reports – clearance through [`OnlineDrc`] (pours in their dirty tiles
/// only), shorts / opens through [`OnlineConn`], board edge per changed
/// object, hole-to-hole / annular ring re-run when a pad or via changed,
/// thermals only near changed copper. [`OnlineCheck::findings`] equals
/// [`check_all`] after any edit sequence, and each update returns the
/// [`FindingDelta`] so a panel patches its list instead of re-reading tens of
/// thousands of findings (tests). A rule or net-context change rebuilds
/// everything – the caller rebuilds `rule` and re-pours first when
/// [`Applied::needs_rebuild`]. Cut-out edits are handled (journaled); after
/// an outline edit (not journaled) or any `pour_all` the caller calls
/// [`OnlineCheck::rebuild`].
pub struct OnlineCheck {
    opts: CheckOpts,
    drc: Option<OnlineDrc>,
    conn: Option<OnlineConn>,
    edge: Option<EdgeChecker>,
    edge_v: BTreeMap<ObjId, Vec<Violation>>,
    /// keep-out primitives and the keep-out violations per copper object
    ko: Option<KeepoutChecker>,
    ko_v: BTreeMap<ObjId, Vec<Violation>>,
    drills: BTreeSet<ObjId>,
    holes: Vec<Finding>,
    /// starved thermals per polygon, per pad / via
    thermal: BTreeMap<u64, BTreeMap<ObjId, Finding>>,
    /// starved plane reliefs per (drill, plane layer)
    plane_thermal: BTreeMap<(ObjId, LayerId), Finding>,
    /// the report, by key
    index: BTreeMap<FindingKey, Finding>,
    /// open net → its finding's objs (key)
    open_key: BTreeMap<NetId, Vec<ObjId>>,
    /// board cut-out ids at the last edge check
    cutouts: BTreeSet<ObjId>,
    /// width findings per track / arc
    widths: BTreeMap<ObjId, Finding>,
    /// neck finding per polygon (geometry id)
    necks: BTreeMap<ObjId, Finding>,
    /// all neck sites per checked polygon (updated locally after a re-pour)
    neck_states: BTreeMap<ObjId, NeckState>,
    /// neck finding / sites per plane layer
    plane_necks: BTreeMap<LayerId, Finding>,
    plane_neck_states: BTreeMap<LayerId, NeckState>,
    /// wall time per phase of the last [`OnlineCheck::update`]
    times: UpdateTimes,
}

/// Wall time (µs) per phase of the last [`OnlineCheck::update`] – for budget
/// tests and profiling without an external profiler. Zero for phases that did
/// not run; `rebuild` is set instead of the others when the update rebuilt.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UpdateTimes {
    pub clearance: f64,
    pub conn: f64,
    pub edge: f64,
    pub keepouts: f64,
    pub holes: f64,
    pub thermals: f64,
    pub widths: f64,
    pub necks: f64,
    pub plane_necks: f64,
    pub merge: f64,
    pub rebuild: f64,
}

fn keepout_finding(g: &GeomBoard, v: &Violation) -> Finding {
    let mut f = from_violation(g, FindingKind::Keepout, v.clone());
    f.nets = nets_of(g, &f.objs[..1]);
    f
}

fn edge_finding(g: &GeomBoard, v: &Violation) -> Finding {
    let mut f = from_violation(g, FindingKind::BoardEdge, v.clone());
    f.nets = nets_of(g, &f.objs[..1]);
    f
}

impl OnlineCheck {
    /// Everything from scratch. `rule` must be built from `b`.
    pub fn full(
        g: &GeomBoard,
        b: &Board,
        rule: &ModelClearance,
        pours: Option<&PourCache>,
        opts: &CheckOpts,
    ) -> Self {
        Self::full_owned(g, b, rule, pours, opts, Default::default())
    }

    /// [`OnlineCheck::full`] of a view whose pieces of poured copper ([`CheckOpts::pour_from`]) came from the
    /// polygons `owners` (the board-edge check asks of them what their pour kept).
    pub fn full_owned(
        g: &GeomBoard,
        b: &Board,
        rule: &ModelClearance,
        pours: Option<&PourCache>,
        opts: &CheckOpts,
        owners: crate::model::PourOwners,
    ) -> Self {
        let mut s = OnlineCheck {
            opts: *opts,
            drc: opts.clearance.then(|| OnlineDrc::full(g, rule)),
            conn: (opts.shorts || opts.opens).then(|| OnlineConn::full(g)),
            edge: opts.board_edge.then(|| {
                EdgeChecker::new(b)
                    .pour_pieces_from(opts.pour_from)
                    .pour_owners(owners)
            }),
            edge_v: BTreeMap::new(),
            ko: opts.keepouts.then(|| KeepoutChecker::new(b)),
            ko_v: BTreeMap::new(),
            drills: BTreeSet::new(),
            holes: Vec::new(),
            thermal: BTreeMap::new(),
            plane_thermal: BTreeMap::new(),
            index: BTreeMap::new(),
            open_key: BTreeMap::new(),
            cutouts: b.board_cutouts().map(|(c, _)| c.0).collect(),
            widths: BTreeMap::new(),
            necks: BTreeMap::new(),
            neck_states: BTreeMap::new(),
            plane_necks: BTreeMap::new(),
            plane_neck_states: BTreeMap::new(),
            times: UpdateTimes::default(),
        };
        if opts.widths {
            s.widths = width_findings(b)
                .into_iter()
                .map(|f| (f.objs[0], f))
                .collect();
        }
        if opts.necks {
            let ids = neck_polygons(b, opts.neck_width);
            let states =
                crate::tiled::par_map(ids.len(), |k| neck_state(b, pours, ids[k], opts.neck_width));
            for (id, st) in ids.into_iter().zip(states) {
                let Some(st) = st else { continue };
                if let Some(f) = neck_of(b, id, &st) {
                    s.necks.insert(gid(id), f);
                }
                s.neck_states.insert(gid(id), st);
            }
        }
        if let (Some(planes), w) = (pours.and_then(|c| c.planes()), opts.plane_neck_width) {
            for pl in planes.layers.iter() {
                let Some(st) = plane_neck_state(planes, pl.layer, w) else {
                    continue;
                };
                if let Some(f) = plane_neck_of(g, pl.layer, &st) {
                    s.plane_necks.insert(pl.layer, f);
                }
                s.plane_neck_states.insert(pl.layer, st);
            }
        }
        if let Some(d) = s.drc.as_mut() {
            d.enable_log();
        }
        if let Some(c) = s.conn.as_mut() {
            c.enable_log();
        }
        if let Some(ec) = s.edge.as_mut() {
            let mut v = Vec::new();
            for o in g.iter() {
                v.clear();
                ec.check_obj(b, g.n_layers, o, &mut v);
                if !v.is_empty() {
                    s.edge_v.insert(o.id, v.clone());
                }
            }
        }
        if let Some(kc) = s.ko.as_mut() {
            let mut v = Vec::new();
            for o in g.iter() {
                v.clear();
                kc.check_obj(b, g.n_layers, o, &mut v);
                if !v.is_empty() {
                    s.ko_v.insert(o.id, v.clone());
                }
            }
        }
        s.rerun_holes(g, b);
        if let (true, Some(c)) = (opts.thermals, pours) {
            for p in b.polygons().iter() {
                if let tr_model::Layer::Copper(l) = p.layer {
                    let f = thermal_of(g, c, p.id, l);
                    if !f.is_empty() {
                        s.thermal
                            .insert(p.id.0, f.into_iter().map(|x| (x.objs[0], x)).collect());
                    }
                }
            }
            if let Some(pc) = c.planes() {
                for r in pc.relief_report().iter().filter(|r| r.starved()) {
                    s.plane_thermal
                        .insert((r.id, r.layer), plane_relief_finding(g, r));
                }
            }
        }
        s.index = s.build_all(g).into_iter().map(|f| (f.key(), f)).collect();
        if let Some(c) = &s.conn {
            s.open_key = c.open_islands().map(|(n, o)| (n, o.to_vec())).collect();
        }
        s
    }

    fn rerun_holes(&mut self, g: &GeomBoard, b: &Board) {
        self.drills = crate::holes::drills_of(b).iter().map(|d| d.id).collect();
        self.holes.clear();
        if self.opts.hole_to_hole {
            self.holes.extend(
                crate::holes::check_hole_to_hole(b)
                    .into_iter()
                    .map(|v| from_violation(g, FindingKind::HoleToHole, v)),
            );
        }
        if self.opts.annular_ring {
            self.holes.extend(
                crate::holes::check_annular_ring(b)
                    .into_iter()
                    .map(|v| from_violation(g, FindingKind::AnnularRing, v)),
            );
        }
    }

    /// The incremental connectivity graph (when shorts / opens are checked).
    pub fn conn(&self) -> Option<&OnlineConn> {
        self.conn.as_ref()
    }

    /// Phase timings of the last [`OnlineCheck::update`].
    pub fn last_times(&self) -> UpdateTimes {
        self.times
    }

    /// Bring the findings in line after `pours.apply(..)` returned `applied`
    /// (`g`, `b` already updated; `rule` rebuilt by the caller when
    /// [`Applied::needs_rebuild`]). Returns what changed in the report.
    pub fn update(
        &mut self,
        g: &GeomBoard,
        b: &Board,
        rule: &ModelClearance,
        pours: Option<&PourCache>,
        applied: &Applied,
    ) -> FindingDelta {
        // net-level contexts also feed the board-edge / hole / ring rules
        let t0 = std::time::Instant::now();
        let mut times = UpdateTimes::default();
        let mut lap = {
            let mut t = t0;
            move || {
                let n = std::time::Instant::now();
                let d = (n - t).as_secs_f64() * 1e6;
                t = n;
                d
            }
        };
        if applied.rules_changed || applied.nets_changed() {
            let d = self.rebuild(g, b, rule, pours);
            self.times = UpdateTimes {
                rebuild: lap(),
                ..UpdateTimes::default()
            };
            return d;
        }
        let mut ch: BTreeMap<FindingKey, Option<Finding>> = BTreeMap::new();
        let mut regions: Vec<(ObjId, Vec<crate::shape::BBox>)> = pours
            .map(|c| {
                c.dirty()
                    .iter()
                    .map(|(p, r)| (gid(*p), r.clone()))
                    .collect()
            })
            .unwrap_or_default();
        // plane pieces: changed in place → regions, added / removed / split → like edited objects
        let pc = pours.map(|c| c.plane_changes()).unwrap_or_default();
        regions.extend(pc.regions.iter().cloned());
        let mut synced = applied.synced.clone();
        synced.extend(pc.replaced.iter().copied());
        if let Some(d) = self.drc.as_mut() {
            d.update(g, rule, &synced);
            for (id, r) in &regions {
                d.update_region(g, rule, *id, r);
            }
            for k in d.take_log() {
                let key = (FindingKind::Clearance, Some(k.2), vec![k.0, k.1]);
                ch.insert(
                    key,
                    d.get(&k)
                        .map(|v| from_violation(g, FindingKind::Clearance, v.clone())),
                );
            }
        }
        times.clearance = lap();
        if let Some(c) = self.conn.as_mut() {
            c.update_with_regions(g, &synced, &regions);
            let (sk, mut nets) = c.take_log();
            if self.opts.shorts {
                for (l, a, b) in sk {
                    let f = c
                        .is_short(l, a, b)
                        .then(|| shorts(g, &[(l, a, b)]).remove(0));
                    ch.insert((FindingKind::Short, Some(l), vec![a, b]), f);
                }
            }
            if self.opts.opens {
                // an open's marker sits on its second island: moved objects
                // refresh their net's finding even when the pieces did not change
                nets.extend(
                    applied
                        .synced
                        .iter()
                        .filter_map(|id| g.get(*id).and_then(|o| o.net)),
                );
                nets.sort_unstable();
                nets.dedup();
                for n in nets {
                    if let Some(old) = self.open_key.remove(&n) {
                        ch.insert((FindingKind::Open, None, old), None);
                    }
                    if let Some(objs) = c.islands(n).filter(|v| v.len() > 1) {
                        let f = open_finding(g, n, objs.to_vec());
                        self.open_key.insert(n, f.objs.clone());
                        ch.insert(f.key(), Some(f));
                    }
                }
            }
        }
        times.conn = lap();
        let cut_now: BTreeSet<ObjId> = b.board_cutouts().map(|(c, _)| c.0).collect();
        let cut_changed = applied.outline_changed
            || cut_now != self.cutouts
            || applied.synced.iter().any(|id| cut_now.contains(id));
        if cut_changed && self.edge.is_some() {
            self.recheck_edges(g, b, &mut ch);
        } else if let Some(ec) = self.edge.as_mut() {
            let mut v = Vec::new();
            let plane_ids = pc.regions.iter().map(|r| r.0);
            for id in synced
                .iter()
                .copied()
                .chain(applied.repoured.iter().map(|p| gid(*p)))
                .chain(plane_ids)
            {
                for old in self.edge_v.remove(&id).unwrap_or_default() {
                    ch.insert(
                        (FindingKind::BoardEdge, Some(old.layer), vec![old.a, old.b]),
                        None,
                    );
                }
                if let Some(o) = g.get(id) {
                    v.clear();
                    ec.check_obj(b, g.n_layers, o, &mut v);
                    for x in &v {
                        let f = edge_finding(g, x);
                        ch.insert(f.key(), Some(f));
                    }
                    if !v.is_empty() {
                        self.edge_v.insert(id, v.clone());
                    }
                }
            }
        }
        times.edge = lap();
        if applied.keepouts_changed && self.ko.is_some() {
            self.recheck_keepouts(g, b, &mut ch);
        } else if let Some(kc) = self.ko.as_mut().filter(|k| !k.is_empty()) {
            let mut v = Vec::new();
            let plane_ids = pc.regions.iter().map(|r| r.0);
            for id in synced
                .iter()
                .copied()
                .chain(applied.repoured.iter().map(|p| gid(*p)))
                .chain(plane_ids)
            {
                for old in self.ko_v.remove(&id).unwrap_or_default() {
                    ch.insert(
                        (FindingKind::Keepout, Some(old.layer), vec![old.a, old.b]),
                        None,
                    );
                }
                if let Some(o) = g.get(id) {
                    v.clear();
                    kc.check_obj(b, g.n_layers, o, &mut v);
                    for x in &v {
                        let f = keepout_finding(g, x);
                        ch.insert(f.key(), Some(f));
                    }
                    if !v.is_empty() {
                        self.ko_v.insert(id, v.clone());
                    }
                }
            }
        }
        times.keepouts = lap();
        let drill_changed = applied.synced.iter().any(|id| {
            self.drills.contains(id)
                || g.get(*id).is_some_and(|o| {
                    matches!(o.kind, crate::board::Kind::Pad | crate::board::Kind::Via)
                })
        });
        if drill_changed && (self.opts.hole_to_hole || self.opts.annular_ring) {
            // only the findings of edited drills (run 33: the full re-run was
            // ~20 % of a component flip's live update)
            let drills = crate::holes::drills_of(b);
            let mut ids: Vec<ObjId> = synced.to_vec();
            ids.sort_unstable();
            ids.dedup();
            let hit = |f: &Finding| f.objs.iter().any(|o| ids.binary_search(o).is_ok());
            for f in self.holes.iter().filter(|f| hit(f)) {
                ch.insert(f.key(), None);
            }
            self.holes.retain(|f| !hit(f));
            let mut fresh = Vec::new();
            if self.opts.hole_to_hole {
                fresh.extend(
                    crate::holes::check_hole_to_hole_of(b, &drills, &ids)
                        .into_iter()
                        .map(|v| from_violation(g, FindingKind::HoleToHole, v)),
                );
            }
            if self.opts.annular_ring {
                fresh.extend(
                    crate::holes::check_annular_ring_of(b, &drills, &ids)
                        .into_iter()
                        .map(|v| from_violation(g, FindingKind::AnnularRing, v)),
                );
            }
            for f in &fresh {
                ch.insert(f.key(), Some(f.clone()));
            }
            self.holes.extend(fresh);
            self.drills = drills.iter().map(|d| d.id).collect();
        }
        times.holes = lap();
        if let (true, Some(c)) = (self.opts.thermals, pours) {
            let gone = |f: Finding, ch: &mut BTreeMap<FindingKey, Option<Finding>>| {
                ch.entry(f.key()).or_insert(None);
            };
            let dead: Vec<u64> = self
                .thermal
                .keys()
                .copied()
                .filter(|p| b.polygon(tr_model::PolygonId(*p)).is_none())
                .collect();
            for p in dead {
                for f in self.thermal.remove(&p).unwrap_or_default().into_values() {
                    gone(f, &mut ch);
                }
            }
            // re-evaluate only the pads / vias that changed or sit where the
            // kept copper changed (dirty regions); the rest keep their result
            let mut ids = applied.synced.clone();
            ids.sort_unstable();
            ids.dedup();
            // pours whose copper did not change still owe a verdict for edited
            // pads / vias (a re-netted via inside an already cleared area)
            let pv = ids.iter().any(|id| {
                g.get(*id).is_some_and(|o| {
                    matches!(o.kind, crate::board::Kind::Pad | crate::board::Kind::Via)
                })
            });
            let mut todo: Vec<(tr_model::PolygonId, Vec<crate::shape::BBox>)> = c.dirty().to_vec();
            if pv {
                for p in c.cached() {
                    if !todo.iter().any(|(q, _)| *q == p) {
                        todo.push((p, Vec::new()));
                    }
                }
            }
            for (p, boxes) in &todo {
                let Some(tr_model::Layer::Copper(l)) = b.polygon(*p).map(|x| x.layer) else {
                    for f in self.thermal.remove(&p.0).unwrap_or_default().into_values() {
                        gone(f, &mut ch);
                    }
                    continue;
                };
                // where the copper changed, the pads with a finding are
                // re-evaluated too: a pad the pour no longer reaches (outline
                // edit, priority change) is no candidate any more and would
                // otherwise keep its stale finding
                let m = self.thermal.entry(p.0).or_default();
                let mut eval = ids.clone();
                if !boxes.is_empty() {
                    let reach = c.reach(*p).unwrap_or(0) + 10 * crate::shape::UM;
                    eval.extend(m.keys().copied().filter(|id| {
                        g.get(*id).is_none_or(|o| {
                            boxes.iter().any(|b| b.inflate(reach).intersects(&o.bbox()))
                        })
                    }));
                    eval.sort_unstable();
                    eval.dedup();
                }
                let rep = c.thermal_report_in(g, *p, boxes, &eval);
                for id in &eval {
                    if let Some(f) = m.remove(id) {
                        gone(f, &mut ch);
                    }
                }
                for t in rep {
                    if let Some(f) = m.remove(&t.id) {
                        gone(f, &mut ch);
                    }
                    if t.starved() {
                        let f = thermal_finding(g, *p, l, &t);
                        ch.insert(f.key(), Some(f.clone()));
                        m.insert(t.id, f);
                    }
                }
            }
            // pads / vias that changed near a pour that was not re-poured
            // cannot change its fill; removed ones lose their entries
            for m in self.thermal.values_mut() {
                let rm: Vec<ObjId> = m
                    .keys()
                    .copied()
                    .filter(|id| g.get(*id).is_none())
                    .collect();
                for id in rm {
                    if let Some(f) = m.remove(&id) {
                        gone(f, &mut ch);
                    }
                }
            }
            self.thermal.retain(|_, m| !m.is_empty());
            // plane reliefs: all after a plane rebuild, else edited drills and
            // reliefs where plane tiles were recomputed
            if let Some(planes) = c.planes() {
                let pch = c.plane_changes();
                let reps: Vec<crate::plane::PlaneRelief> = match &pch.boxes {
                    None => {
                        for f in std::mem::take(&mut self.plane_thermal).into_values() {
                            gone(f, &mut ch);
                        }
                        planes.relief_report()
                    }
                    Some(_) => {
                        let rm: Vec<(ObjId, LayerId)> = self
                            .plane_thermal
                            .keys()
                            .copied()
                            .filter(|(id, _)| ids.binary_search(id).is_ok() || g.get(*id).is_none())
                            .collect();
                        for k in rm {
                            if let Some(f) = self.plane_thermal.remove(&k) {
                                gone(f, &mut ch);
                            }
                        }
                        planes
                            .layers
                            .iter()
                            .flat_map(|pl| {
                                // exact changed-copper boxes (run 19), not the recomputed tiles
                                let boxes: &[crate::shape::BBox] = pch
                                    .copper
                                    .iter()
                                    .find(|(l, _)| *l == pl.layer)
                                    .map_or(&[], |(_, b)| b.as_slice());
                                pl.relief_report(planes.opts.tile, Some((boxes, &ids)))
                            })
                            .collect()
                    }
                };
                for r in reps {
                    if let Some(f) = self.plane_thermal.remove(&(r.id, r.layer)) {
                        gone(f, &mut ch);
                    }
                    if r.starved() {
                        let f = plane_relief_finding(g, &r);
                        ch.insert(f.key(), Some(f.clone()));
                        self.plane_thermal.insert((r.id, r.layer), f);
                    }
                }
            }
        }
        times.thermals = lap();
        if self.opts.widths {
            for &id in &applied.synced {
                if let Some(old) = self.widths.remove(&id) {
                    ch.insert(old.key(), None);
                }
                if let Some(f) = width_finding(b, tr_model::ObjectId(id)) {
                    ch.insert(f.key(), Some(f.clone()));
                    self.widths.insert(id, f);
                }
            }
        }
        times.widths = lap();
        if self.opts.necks {
            // re-poured polygons and edited ones (settings, removal)
            let mut ps: Vec<ObjId> = applied.repoured.iter().map(|p| gid(*p)).collect();
            ps.extend(applied.synced.iter().copied().filter(|id| {
                self.necks.contains_key(id) || b.polygon(tr_model::PolygonId(*id)).is_some()
            }));
            ps.sort_unstable();
            ps.dedup();
            // re-poured with known dirty regions: sites updated there only
            let dirty: BTreeMap<u64, &[crate::shape::BBox]> = pours
                .map(|c| {
                    c.dirty()
                        .iter()
                        .map(|(id, v)| (id.0, v.as_slice()))
                        .collect()
                })
                .unwrap_or_default();
            let w = self.opts.neck_width;
            let states = crate::tiled::par_map(ps.len(), |k| {
                let id = tr_model::PolygonId(ps[k]);
                match (self.neck_states.get(&ps[k]), dirty.get(&ps[k])) {
                    (Some(old), Some(d)) => neck_state_update(b, pours, id, w, old, d),
                    _ => neck_state(b, pours, id, w),
                }
            });
            for (id, st) in ps.into_iter().zip(states) {
                if let Some(old) = self.necks.remove(&id) {
                    ch.insert(old.key(), None);
                }
                self.neck_states.remove(&id);
                let Some(st) = st else { continue };
                if let Some(f) = neck_of(b, tr_model::PolygonId(id), &st) {
                    ch.insert(f.key(), Some(f.clone()));
                    self.necks.insert(id, f);
                }
                self.neck_states.insert(id, st);
            }
        }
        times.necks = lap();
        if self.opts.plane_neck_width > 0 {
            self.update_plane_necks(g, pours, &mut ch);
        }
        times.plane_necks = lap();
        let d = self.apply_changes(ch);
        times.merge = lap();
        self.times = times;
        d
    }

    /// Plane neck sites after a plane update: layers whose tiles were
    /// recomputed are updated block-wise there, all layers after a plane
    /// rebuild (`boxes` = `None`).
    fn update_plane_necks(
        &mut self,
        g: &GeomBoard,
        pours: Option<&PourCache>,
        ch: &mut BTreeMap<FindingKey, Option<Finding>>,
    ) {
        let w = self.opts.plane_neck_width;
        let planes = pours.and_then(|c| c.planes());
        let pch = pours.map(|c| c.plane_changes()).unwrap_or_default();
        // exact changed-copper boxes (not the recomputed tiles)
        let boxes = pch.boxes.map(|_| pch.copper);
        let layers: Vec<LayerId> = match (&boxes, planes) {
            (_, None) => self
                .plane_neck_states
                .keys()
                .chain(self.plane_necks.keys())
                .copied()
                .collect(),
            (None, Some(p)) => p
                .layers
                .iter()
                .map(|l| l.layer)
                .chain(self.plane_neck_states.keys().copied())
                .collect(),
            (Some(bx), Some(_)) => bx
                .iter()
                .filter(|(_, b)| !b.is_empty())
                .map(|(l, _)| *l)
                .collect(),
        };
        let layers: BTreeSet<LayerId> = layers.into_iter().collect();
        for l in layers {
            if let Some(old) = self.plane_necks.remove(&l) {
                ch.insert(old.key(), None);
            }
            let old = self.plane_neck_states.remove(&l);
            let Some(planes) = planes else { continue };
            let changed = boxes
                .as_ref()
                .and_then(|bx| bx.iter().find(|(x, _)| *x == l))
                .map(|(_, b)| b.as_slice());
            let st = match (old, changed) {
                (Some(old), Some(c)) if old.width == w => {
                    plane_neck_state_update(planes, l, &old, c)
                }
                _ => plane_neck_state(planes, l, w),
            };
            let Some(st) = st else { continue };
            if let Some(f) = plane_neck_of(g, l, &st) {
                ch.insert(f.key(), Some(f.clone()));
                self.plane_necks.insert(l, f);
            }
            self.plane_neck_states.insert(l, st);
        }
    }

    /// Rebuild everything (after `pour_all`, an outline edit – tr-model does
    /// not journal outline edits yet, MODEL_REQUESTS #15 – or a rule rebuild)
    /// and return the difference to the previous report.
    pub fn rebuild(
        &mut self,
        g: &GeomBoard,
        b: &Board,
        rule: &ModelClearance,
        pours: Option<&PourCache>,
    ) -> FindingDelta {
        let old = std::mem::take(&mut self.index);
        let owners = self.edge.as_ref().map(|ec| ec.owners.clone());
        *self = OnlineCheck::full_owned(g, b, rule, pours, &self.opts, owners.unwrap_or_default());
        let mut d = FindingDelta::default();
        d.removed
            .extend(old.keys().filter(|k| !self.index.contains_key(*k)).cloned());
        d.upserted.extend(
            self.index
                .iter()
                .filter(|(k, f)| old.get(*k) != Some(*f))
                .map(|(_, f)| f.clone()),
        );
        d
    }

    /// New outline / cut-outs: rebuild the edge checker and re-check every
    /// object, recording old findings as gone and the new ones.
    fn recheck_edges(
        &mut self,
        g: &GeomBoard,
        b: &Board,
        ch: &mut BTreeMap<FindingKey, Option<Finding>>,
    ) {
        for v in std::mem::take(&mut self.edge_v).into_values().flatten() {
            ch.entry((FindingKind::BoardEdge, Some(v.layer), vec![v.a, v.b]))
                .or_insert(None);
        }
        let from = self.edge.as_ref().map_or(ObjId::MAX, |ec| ec.pour_from);
        let owners = self.edge.as_ref().map(|ec| ec.owners.clone());
        let mut ec = EdgeChecker::new(b)
            .pour_pieces_from(from)
            .pour_owners(owners.unwrap_or_default());
        let mut v = Vec::new();
        for o in g.iter() {
            v.clear();
            ec.check_obj(b, g.n_layers, o, &mut v);
            for x in &v {
                let f = edge_finding(g, x);
                ch.insert(f.key(), Some(f));
            }
            if !v.is_empty() {
                self.edge_v.insert(o.id, v.clone());
            }
        }
        self.edge = Some(ec);
        self.cutouts = b.board_cutouts().map(|(c, _)| c.0).collect();
    }

    /// A keep-out primitive changed: rebuild the keep-out checker and re-check
    /// every object, recording old findings as gone and the new ones.
    fn recheck_keepouts(
        &mut self,
        g: &GeomBoard,
        b: &Board,
        ch: &mut BTreeMap<FindingKey, Option<Finding>>,
    ) {
        for v in std::mem::take(&mut self.ko_v).into_values().flatten() {
            ch.entry((FindingKind::Keepout, Some(v.layer), vec![v.a, v.b]))
                .or_insert(None);
        }
        let mut kc = KeepoutChecker::new(b);
        let mut v = Vec::new();
        for o in g.iter() {
            v.clear();
            kc.check_obj(b, g.n_layers, o, &mut v);
            for x in &v {
                let f = keepout_finding(g, x);
                ch.insert(f.key(), Some(f));
            }
            if !v.is_empty() {
                self.ko_v.insert(o.id, v.clone());
            }
        }
        self.ko = Some(kc);
    }

    /// Apply recorded changes to the report; returns the delta.
    fn apply_changes(&mut self, ch: BTreeMap<FindingKey, Option<Finding>>) -> FindingDelta {
        let mut d = FindingDelta::default();
        for (k, v) in ch {
            match v {
                Some(f) => {
                    if self.index.get(&k) != Some(&f) {
                        self.index.insert(k, f.clone());
                        d.upserted.push(f);
                    }
                }
                None => {
                    if self.index.remove(&k).is_some() {
                        d.removed.push(k);
                    }
                }
            }
        }
        d
    }

    /// Number of findings (the panel's badge).
    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    pub fn get(&self, key: &FindingKey) -> Option<&Finding> {
        self.index.get(key)
    }

    /// All findings, sorted like [`check_all`].
    pub fn findings(&self) -> Vec<Finding> {
        self.index.values().cloned().collect()
    }

    /// The report rebuilt from the sub-checks (consistency reference for
    /// [`OnlineCheck::findings`]).
    fn build_all(&self, g: &GeomBoard) -> Vec<Finding> {
        let mut out = Vec::new();
        if let Some(d) = &self.drc {
            out.extend(
                d.violations()
                    .map(|v| from_violation(g, FindingKind::Clearance, v.clone())),
            );
        }
        out.extend(self.edge_v.values().flatten().map(|v| edge_finding(g, v)));
        out.extend(self.ko_v.values().flatten().map(|v| keepout_finding(g, v)));
        out.extend(self.holes.iter().cloned());
        if let Some(c) = &self.conn {
            if self.opts.shorts {
                out.extend(shorts(g, &c.short_pairs()));
            }
            if self.opts.opens {
                out.extend(
                    c.open_islands()
                        .map(|(n, objs)| open_finding(g, n, objs.to_vec())),
                );
            }
        }
        out.extend(self.thermal.values().flat_map(|m| m.values()).cloned());
        out.extend(self.plane_thermal.values().cloned());
        out.extend(self.widths.values().cloned());
        out.extend(self.necks.values().cloned());
        out.extend(self.plane_necks.values().cloned());
        sort_findings(&mut out);
        out
    }
}
