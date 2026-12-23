//! Property tests of `walkaround` and `shove` on 128 seeded small single-layer worlds (Q-189,
//! X1-ext-rows-2026-11-19.md §5).
//!
//! Entry points covered:
//! - `walkaround::walkaround` (`WalkPolicy::{Shortest, Ccw, Cw}`)
//! - `search::walk_or_search`
//! - `router::Router` (`RouteMode::Walkaround`, `start`, `update`, `commit`)
//! - `shove::shove`
//! - `shove::shove_head` (`Head`, `ViaSpec`)
//! - `shove::shove_heads`
//! - `router::Router` (`RouteMode::{Shove, HugAndPush}`, `ShoveFallback::{Walkaround, Limit}`,
//!   `start`, `update`, `commit`)
//!
//! Clearance verification uses a standalone Euclidean geometry implementation written directly in
//! this test file (`i128` orientation / bounding-box checks + `f64` segment/polygon distance) that
//! does not call `tr_route::item::collides`, `Item::gap_to`, `tr_route::geom::dist_*`, or
//! `tr_route::walkaround::path_collisions`, plus a second independent check via
//! `tr_geom::drc::check_board(&from_model(&board), &ModelClearance::new(&board))` on exported
//! `tr_model::Board` commits.

use crate::perf;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use tr_geom::drc::check_board;
use tr_geom::model::{from_model, ModelClearance};
use tr_model::{Board, Defaults, Layer, PadShape, Range3, Rect};
use tr_route::gen::{Rng, MM};
use tr_route::geom::{Coord, Pt};
use tr_route::item::{
    is_wall_net, ClearanceProvider, ConstClearance, Item, ItemId, LayerId, NetId, Shape,
    KEEPOUT_TRACKS, KEEPOUT_VIAS, NO_NET,
};
use tr_route::line::{shape, CornerMode};
use tr_route::model::{apply, arc_tolerance, import, to_model_edit, BoardRules};
use tr_route::router::{
    NewArc, Preview, RouteMode, RouteSettings, Router, ShoveFallback, Transaction,
};
use tr_route::search::{walk_or_search, SearchSettings};
use tr_route::shove::{
    chain_of, shove, shove_head, shove_heads, Head, Overlay, ShoveResult, ShoveSettings, ViaSpec,
};
use tr_route::walkaround::{walkaround, TrackStyle, WalkPolicy, WalkResult, WalkStatus};
use tr_route::world::World;

const CLEARANCE: Coord = MM / 8;
const TRACK_WIDTH: Coord = MM / 5;
const VIA_DIA: Coord = MM * 3 / 5;
const FIELD_SIZE: Coord = 20 * MM;
const ROUTE_NET: NetId = NetId(1);
const ROUTE_NET_B: NetId = NetId(2);

// ---------------------------------------------------------------------------
// Standalone independent Euclidean distance and clearance oracle
// ---------------------------------------------------------------------------

fn ind_orient(a: Pt, b: Pt, c: Pt) -> i128 {
    let ux = b.x as i128 - a.x as i128;
    let uy = b.y as i128 - a.y as i128;
    let vx = c.x as i128 - a.x as i128;
    let vy = c.y as i128 - a.y as i128;
    ux * vy - uy * vx
}

fn ind_on_segment(a: Pt, b: Pt, p: Pt) -> bool {
    ind_orient(a, b, p) == 0
        && p.x >= a.x.min(b.x)
        && p.x <= a.x.max(b.x)
        && p.y >= a.y.min(b.y)
        && p.y <= a.y.max(b.y)
}

fn ind_segments_intersect(a: Pt, b: Pt, c: Pt, d: Pt) -> bool {
    let o1 = ind_orient(a, b, c);
    let o2 = ind_orient(a, b, d);
    let o3 = ind_orient(c, d, a);
    let o4 = ind_orient(c, d, b);

    if ((o1 > 0 && o2 < 0) || (o1 < 0 && o2 > 0)) && ((o3 > 0 && o4 < 0) || (o3 < 0 && o4 > 0)) {
        return true;
    }
    ind_on_segment(a, b, c)
        || ind_on_segment(a, b, d)
        || ind_on_segment(c, d, a)
        || ind_on_segment(c, d, b)
}

fn ind_point_dist(a: Pt, b: Pt) -> f64 {
    let dx = (a.x as f64) - (b.x as f64);
    let dy = (a.y as f64) - (b.y as f64);
    dx.hypot(dy)
}

fn ind_point_to_seg_dist(p: Pt, a: Pt, b: Pt) -> f64 {
    let vx = (b.x as f64) - (a.x as f64);
    let vy = (b.y as f64) - (a.y as f64);
    let len2 = vx * vx + vy * vy;
    if len2 <= 0.0 {
        return ind_point_dist(p, a);
    }
    let wx = (p.x as f64) - (a.x as f64);
    let wy = (p.y as f64) - (a.y as f64);
    let t = ((wx * vx + wy * vy) / len2).clamp(0.0, 1.0);
    let proj_x = (a.x as f64) + t * vx;
    let proj_y = (a.y as f64) + t * vy;
    ((p.x as f64) - proj_x).hypot((p.y as f64) - proj_y)
}

fn ind_seg_to_seg_dist(a: Pt, b: Pt, c: Pt, d: Pt) -> f64 {
    if ind_segments_intersect(a, b, c, d) {
        return 0.0;
    }
    ind_point_to_seg_dist(a, c, d)
        .min(ind_point_to_seg_dist(b, c, d))
        .min(ind_point_to_seg_dist(c, a, b))
        .min(ind_point_to_seg_dist(d, a, b))
}

fn ind_point_in_convex_poly(p: Pt, pts: &[Pt]) -> bool {
    assert!(pts.len() >= 3);
    let mut has_pos = false;
    let mut has_neg = false;
    for i in 0..pts.len() {
        let o = ind_orient(pts[i], pts[(i + 1) % pts.len()], p);
        if o > 0 {
            has_pos = true;
        } else if o < 0 {
            has_neg = true;
        }
        if has_pos && has_neg {
            return false;
        }
    }
    true
}

fn ind_seg_to_convex_poly_dist(a: Pt, b: Pt, pts: &[Pt]) -> f64 {
    if ind_point_in_convex_poly(a, pts) || ind_point_in_convex_poly(b, pts) {
        return 0.0;
    }
    let mut best = f64::MAX;
    for i in 0..pts.len() {
        let e0 = pts[i];
        let e1 = pts[(i + 1) % pts.len()];
        best = best.min(ind_seg_to_seg_dist(a, b, e0, e1));
    }
    best
}

fn ind_poly_to_poly_dist(p: &[Pt], q: &[Pt]) -> f64 {
    if p.iter().any(|&pt| ind_point_in_convex_poly(pt, q))
        || q.iter().any(|&pt| ind_point_in_convex_poly(pt, p))
    {
        return 0.0;
    }
    let mut best = f64::MAX;
    for i in 0..p.len() {
        best = best.min(ind_seg_to_convex_poly_dist(p[i], p[(i + 1) % p.len()], q));
    }
    for j in 0..q.len() {
        best = best.min(ind_seg_to_convex_poly_dist(q[j], q[(j + 1) % q.len()], p));
    }
    best
}

fn ind_half_width(shape: &Shape) -> Coord {
    match *shape {
        Shape::Track { width, .. } => width / 2,
        Shape::Via { diameter, .. } => diameter / 2,
        Shape::Poly { r, .. } => r,
    }
}

fn ind_on_layer(shape: &Shape, l: LayerId) -> bool {
    match *shape {
        Shape::Track { layer, .. } | Shape::Poly { layer, .. } => layer == l,
        Shape::Via { layers: (a, b), .. } => a <= l && l <= b,
    }
}

fn ind_shares_layer(a: &Item, b: &Item) -> bool {
    if a.net.0 >= KEEPOUT_VIAS.0 || b.net.0 >= KEEPOUT_VIAS.0 {
        let is_via = |it: &Item| matches!(it.shape, Shape::Via { .. });
        let skip = |w: &Item, x: &Item| {
            (w.net == KEEPOUT_TRACKS && is_via(x)) || (w.net == KEEPOUT_VIAS && !is_via(x))
        };
        if skip(a, b) || skip(b, a) {
            return false;
        }
    }
    match (&a.shape, &b.shape) {
        (Shape::Track { layer, .. } | Shape::Poly { layer, .. }, _) => {
            ind_on_layer(&b.shape, *layer)
        }
        (_, Shape::Track { layer, .. } | Shape::Poly { layer, .. }) => {
            ind_on_layer(&a.shape, *layer)
        }
        (
            Shape::Via {
                layers: (a0, a1), ..
            },
            Shape::Via {
                layers: (b0, b1), ..
            },
        ) => a0 <= b1 && b0 <= a1,
    }
}

fn ind_core_dist(a: &Shape, b: &Shape) -> f64 {
    match (a, b) {
        (Shape::Track { a: a0, b: a1, .. }, Shape::Track { a: b0, b: b1, .. }) => {
            ind_seg_to_seg_dist(*a0, *a1, *b0, *b1)
        }
        (Shape::Track { a: a0, b: a1, .. }, Shape::Via { p, .. })
        | (Shape::Via { p, .. }, Shape::Track { a: a0, b: a1, .. }) => {
            ind_point_to_seg_dist(*p, *a0, *a1)
        }
        (Shape::Via { p: p0, .. }, Shape::Via { p: p1, .. }) => ind_point_dist(*p0, *p1),
        (Shape::Poly { pts, .. }, Shape::Track { a: a0, b: a1, .. })
        | (Shape::Track { a: a0, b: a1, .. }, Shape::Poly { pts, .. }) => {
            ind_seg_to_convex_poly_dist(*a0, *a1, pts)
        }
        (Shape::Poly { pts, .. }, Shape::Via { p, .. })
        | (Shape::Via { p, .. }, Shape::Poly { pts, .. }) => {
            ind_seg_to_convex_poly_dist(*p, *p, pts)
        }
        (Shape::Poly { pts: p0, .. }, Shape::Poly { pts: p1, .. }) => ind_poly_to_poly_dist(p0, p1),
    }
}

fn ind_copper_gap(a: &Item, b: &Item) -> f64 {
    ind_core_dist(&a.shape, &b.shape)
        - ((ind_half_width(&a.shape) + ind_half_width(&b.shape)) as f64)
}

/// Independently verify that all live items on the resulting board satisfy the clearance rules.
fn assert_independent_clearance(items: &[Item], cp: &dyn ClearanceProvider, context: &str) {
    for i in 0..items.len() {
        for j in (i + 1)..items.len() {
            let a = &items[i];
            let b = &items[j];
            if !ind_shares_layer(a, b) {
                continue;
            }
            if is_wall_net(a.net) && is_wall_net(b.net) {
                continue;
            }
            if a.net == b.net && a.net != NO_NET {
                continue;
            }
            let req = cp.clearance(a, b);
            if req <= 0 {
                continue;
            }
            let gap = ind_copper_gap(a, b);
            assert!(
                gap + 1e-6 >= req as f64,
                "{context}: clearance violation between item[{i}] ({a:?}) and item[{j}] ({b:?}): \
                 independent gap = {gap:.3} < required = {req}"
            );
        }
    }
}

/// Apply `removed` and `added` to a base `World` and return the live items list.
fn live_items_after(base: &World, removed: &[ItemId], added: &[Item]) -> Vec<Item> {
    let rem: BTreeSet<ItemId> = removed.iter().copied().collect();
    let mut out: Vec<Item> = base
        .iter()
        .filter(|it| !rem.contains(&it.id))
        .cloned()
        .collect();
    out.extend(added.iter().cloned());
    out
}

/// Verify polyline connectivity, exact start/end, and absence of zero-length segments.
fn assert_polyline_valid(path: &[Pt], start: Pt, expected_end: Option<Pt>, context: &str) {
    assert!(!path.is_empty(), "{context}: routed path is empty");
    assert_eq!(
        path[0], start,
        "{context}: path start {:?} != expected {start:?}",
        path[0]
    );
    for (idx, w) in path.windows(2).enumerate() {
        assert_ne!(
            w[0], w[1],
            "{context}: zero-length segment at index {idx}: {:?}",
            w[0]
        );
    }
    if let Some(end) = expected_end {
        assert_eq!(
            *path.last().unwrap(),
            end,
            "{context}: path end {:?} != expected {end:?}",
            path.last()
        );
    }
}

/// Verify segment items form a non-empty, contiguous, non-degenerate chain from `start` (and to
/// `expected_end` when `Some`).
fn assert_track_items_connected(
    items: &[Item],
    start: Pt,
    expected_end: Option<Pt>,
    context: &str,
) {
    let tracks: Vec<(Pt, Pt)> = items
        .iter()
        .filter_map(|it| match it.shape {
            Shape::Track { a, b, .. } => Some((a, b)),
            _ => None,
        })
        .collect();
    assert!(
        !tracks.is_empty(),
        "{context}: track list is empty (start={start:?}, expected_end={expected_end:?})"
    );
    assert_eq!(
        tracks[0].0, start,
        "{context}: first track starts at {:?}, expected {start:?}",
        tracks[0].0
    );
    for (i, &(a, b)) in tracks.iter().enumerate() {
        assert_ne!(a, b, "{context}: zero-length track segment at {i}: {a:?}");
        if i > 0 {
            assert_eq!(
                tracks[i - 1].1,
                a,
                "{context}: track discontinuity between seg {} ({:?}) and seg {i} ({:?})",
                i - 1,
                tracks[i - 1],
                (a, b)
            );
        }
    }
    if let Some(end) = expected_end {
        assert_eq!(
            tracks.last().unwrap().1,
            end,
            "{context}: last track ends at {:?}, expected {end:?}",
            tracks.last().unwrap().1
        );
    }
}

/// Validate the committed `Transaction` for `net` (excluding shoved victim nets):
/// - non-empty routed-net copper in `tx.added` (and none hidden in `tx.modified`),
/// - every routed item is a non-degenerate `Shape::Track` on layer 0 with `TRACK_WIDTH`,
/// - contiguous from `start` to `expected_end` (`target_end` when `pv.reached`, else the
///   non-empty preview tip, matching `committed_end`),
/// - any `NewArc` in `tx.arcs` on `net` spans a valid chord chain along the routed vertices.
fn assert_committed_route_connected(
    tx: &Transaction,
    pv: &Preview,
    committed_end: Option<Pt>,
    net: NetId,
    start: Pt,
    target_end: Pt,
    context: &str,
) -> Pt {
    assert!(
        tx.modified.iter().all(|it| it.net != net),
        "{context}: unexpected routed-net item in tx.modified"
    );
    let routed_items: Vec<Item> = tx
        .added
        .iter()
        .filter(|it| it.net == net)
        .cloned()
        .collect();
    assert!(
        !routed_items.is_empty(),
        "{context}: committed transaction has no copper on routed net {net:?}"
    );
    for (i, it) in routed_items.iter().enumerate() {
        match it.shape {
            Shape::Track { a, b, width, layer } => {
                assert_ne!(
                    a, b,
                    "{context}: degenerate committed segment at {i}: {a:?}"
                );
                assert_eq!(
                    width, TRACK_WIDTH,
                    "{context}: committed track[{i}] width {width} != {TRACK_WIDTH}"
                );
                assert_eq!(
                    layer, 0,
                    "{context}: committed track[{i}] layer {layer} != 0"
                );
            }
            ref other => {
                panic!("{context}: unexpected non-track shape on single-layer route: {other:?}")
            }
        }
    }

    let expected_end = if pv.reached {
        target_end
    } else {
        let pv_end = pv
            .items
            .iter()
            .rev()
            .find_map(|it| match it.shape {
                Shape::Track { b, .. } => Some(b),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{context}: preview has no track segments"));
        assert_ne!(
            pv_end, start,
            "{context}: unreached preview did not advance from start {start:?}"
        );
        pv_end
    };
    assert_eq!(
        committed_end,
        Some(expected_end),
        "{context}: router.committed_end() {committed_end:?} != Some({expected_end:?})"
    );
    assert_track_items_connected(
        &routed_items,
        start,
        Some(expected_end),
        &format!("{context} [committed tx]"),
    );
    assert_eq!(
        routed_items, pv.items,
        "{context}: committed routed-net items differ from settled preview items"
    );

    // Validate chord/arc correspondence for any routed-net arcs in `tx.arcs`.
    let mut vertices = Vec::with_capacity(routed_items.len() + 1);
    for (i, it) in routed_items.iter().enumerate() {
        if let Shape::Track { a, b, .. } = it.shape {
            if i == 0 {
                vertices.push(a);
            }
            vertices.push(b);
        }
    }
    let tol = arc_tolerance() as f64 + 4.0;
    let mut prev_end_idx = 0usize;
    for (ai, na) in tx.arcs.iter().filter(|na| na.net == net).enumerate() {
        assert_eq!(na.layer, 0, "{context}: tx.arcs[{ai}] layer != 0");
        assert_eq!(
            na.width, TRACK_WIDTH,
            "{context}: tx.arcs[{ai}] width != {TRACK_WIDTH}"
        );
        assert!(na.arc.radius > 0, "{context}: tx.arcs[{ai}] radius <= 0");
        assert_ne!(
            na.arc.start, na.arc.end,
            "{context}: degenerate tx.arcs[{ai}] start == end"
        );
        let s_idx = vertices[prev_end_idx..]
            .iter()
            .position(|&p| p == na.arc.start)
            .map(|off| prev_end_idx + off)
            .unwrap_or_else(|| {
                panic!(
                    "{context}: tx.arcs[{ai}] start {:?} not found in committed chord vertices",
                    na.arc.start
                )
            });
        let e_idx = vertices[(s_idx + 1)..]
            .iter()
            .position(|&p| p == na.arc.end)
            .map(|off| s_idx + 1 + off)
            .unwrap_or_else(|| {
                panic!(
                    "{context}: tx.arcs[{ai}] end {:?} not found after start in committed chord vertices",
                    na.arc.end
                )
            });
        for &v in &vertices[s_idx..=e_idx] {
            let radial_err = (ind_point_dist(v, na.arc.center) - na.arc.radius as f64).abs();
            assert!(
                radial_err <= tol,
                "{context}: chord vertex {v:?} off arc circle by {radial_err:.2} > {tol:.2}"
            );
        }
        prev_end_idx = e_idx;
    }

    expected_end
}

/// Validate the routed-net copper on an exported `tr_model::Board` after applying `to_model_edit`:
/// non-empty, excludes shoved victim nets, no degenerate tracks or arcs, and forms a single
/// connected end-to-end chain from `start` to `expected_end` (accounting for both straight
/// `tr_model::Track` segments and `tr_model::Arc` corners that replaced chord chains).
fn assert_exported_board_route_connected(
    board: &Board,
    tx: &Transaction,
    net: NetId,
    start: Pt,
    expected_end: Pt,
    context: &str,
) {
    assert!(
        board.vias().iter().all(|v| v.net != Some(net)),
        "{context}: unexpected via on single-layer exported route for {net:?}"
    );
    let net_tracks: Vec<&tr_model::Track> = board
        .tracks()
        .iter()
        .filter(|t| t.net == Some(net))
        .collect();
    let net_arcs: Vec<&tr_model::Arc> =
        board.arcs().iter().filter(|a| a.net == Some(net)).collect();
    let tx_net_arcs: Vec<&NewArc> = tx.arcs.iter().filter(|na| na.net == net).collect();
    assert_eq!(
        net_arcs.len(),
        tx_net_arcs.len(),
        "{context}: exported arc count {} != tx.arcs count {} for {net:?}",
        net_arcs.len(),
        tx_net_arcs.len()
    );
    assert!(
        !net_tracks.is_empty() || !net_arcs.is_empty(),
        "{context}: exported board has no copper on routed net {net:?}"
    );

    let mut pieces: Vec<(Pt, Pt)> = Vec::with_capacity(net_tracks.len() + net_arcs.len());
    for (i, t) in net_tracks.iter().enumerate() {
        assert_eq!(
            t.layer,
            Layer::Copper(0),
            "{context}: exported track[{i}] layer {:?} != Copper(0)",
            t.layer
        );
        assert_eq!(
            t.width, TRACK_WIDTH,
            "{context}: exported track[{i}] width {} != {TRACK_WIDTH}",
            t.width
        );
        assert_ne!(
            t.start, t.end,
            "{context}: degenerate exported track[{i}] at {:?}",
            t.start
        );
        pieces.push((t.start, t.end));
    }
    for (i, (a, na)) in net_arcs.iter().zip(tx_net_arcs.iter()).enumerate() {
        assert_eq!(
            a.layer,
            Layer::Copper(0),
            "{context}: exported arc[{i}] layer {:?} != Copper(0)",
            a.layer
        );
        assert_eq!(
            a.width, TRACK_WIDTH,
            "{context}: exported arc[{i}] width {} != {TRACK_WIDTH}",
            a.width
        );
        assert!(
            a.radius > 0 && a.radius == na.arc.radius && a.center == na.arc.center,
            "{context}: exported arc[{i}] center/radius mismatch"
        );
        let (geom_s, geom_e) = (a.start_point(), a.end_point());
        assert_ne!(
            geom_s, geom_e,
            "{context}: degenerate exported arc[{i}] at {geom_s:?}"
        );
        let (exp_s, exp_e) = if na.arc.ccw {
            (na.arc.start, na.arc.end)
        } else {
            (na.arc.end, na.arc.start)
        };
        assert!(
            ind_point_dist(geom_s, exp_s) <= 2.0 && ind_point_dist(geom_e, exp_e) <= 2.0,
            "{context}: exported arc[{i}] endpoints ({geom_s:?}, {geom_e:?}) too far from \
             tangent endpoints ({exp_s:?}, {exp_e:?})"
        );
        assert_ne!(
            na.arc.start, na.arc.end,
            "{context}: degenerate arc corner[{i}] in tx.arcs"
        );
        pieces.push((na.arc.start, na.arc.end));
    }

    let mut used = vec![false; pieces.len()];
    let mut cur = start;
    for step in 0..pieces.len() {
        let matches: Vec<usize> = pieces
            .iter()
            .enumerate()
            .filter_map(|(idx, &(a, _))| (!used[idx] && a == cur).then_some(idx))
            .collect();
        assert_eq!(
            matches.len(),
            1,
            "{context}: exported route connectivity broken at step {step} (point {cur:?}): \
             found {} outgoing pieces among {pieces:?}",
            matches.len()
        );
        let idx = matches[0];
        used[idx] = true;
        cur = pieces[idx].1;
    }
    assert!(
        used.into_iter().all(|u| u),
        "{context}: exported board has disconnected extra pieces on {net:?}"
    );
    assert_eq!(
        cur, expected_end,
        "{context}: exported route ends at {cur:?}, expected {expected_end:?}"
    );
}

// ---------------------------------------------------------------------------
// Seeded small single-layer world generator (2–6 obstacles)
// ---------------------------------------------------------------------------

struct SeededSmallWorld {
    board: Board,
    world: World,
    start: Pt,
    end: Pt,
    blocked_end: Pt,
    /// Chains whose endpoints are anchored far from the route corridor so shove preserves
    /// their endpoints, net, width, and layer.
    anchored_chains: BTreeMap<NetId, (Pt, Pt, Coord, LayerId)>,
    /// Free-end movable track net (if placed in this seed).
    free_end_net: Option<NetId>,
}

fn build_seeded_small_world(seed: u64) -> SeededSmallWorld {
    let mut rng = Rng::new(seed);
    let mut b = Board::builder(2, tr_model::mm(1.6));
    b.outline_rect(Rect::new(
        Pt::new(-2 * MM, -2 * MM),
        Pt::new(FIELD_SIZE + 2 * MM, FIELD_SIZE + 2 * MM),
    ));
    b.defaults(Defaults {
        clearance: CLEARANCE,
        width: Range3::fixed(TRACK_WIDTH),
        via_diameter: VIA_DIA,
        via_hole: VIA_DIA / 2,
    });

    let cp = ConstClearance(CLEARANCE);
    let mut scratch = World::new(MM);
    let mut anchored_chains = BTreeMap::new();
    let mut free_end_net = None;

    // Pre-register the routed nets (NetId(1), NetId(2)) and reserve NetId(3..=9) so every
    // obstacle net allocated below receives a distinct NetId in NetId(10..).
    assert_eq!(b.net("ROUTE_A"), ROUTE_NET);
    assert_eq!(b.net("ROUTE_B"), ROUTE_NET_B);
    for rsv in 3..10 {
        b.net(&format!("RSV_{rsv}"));
    }

    // Route start and end on layer 0 across the 20 mm x 20 mm field.
    let y_mid = rng.range(8 * MM, 12 * MM);
    let start = Pt::new(2 * MM, y_mid);
    let end = Pt::new(18 * MM, y_mid + rng.range(-2 * MM, 2 * MM));

    let num_obstacles = rng.range(2, 7) as usize; // 2..=6 obstacles
    let mut next_net_idx = 10u64;

    // Obstacle 1: always a 3-segment movable track chain protruding into the route corridor
    // with both endpoints anchored to locked pads on the same side of the corridor (4 mm away
    // from y_mid, well outside the head outline) so both walkaround and shove are exercised.
    {
        let net_name = format!("N{next_net_idx}");
        next_net_idx += 1;
        let net = b.net(&net_name);
        assert!(net.0 >= 10);
        let side: Coord = if seed.is_multiple_of(2) { 1 } else { -1 };
        let x0 = rng.range(5 * MM, 7 * MM);
        let x1 = rng.range(9 * MM, 11 * MM);
        let y_anchor = y_mid + side * 4 * MM;
        let y_intrude = y_mid + side * (MM / 10);
        let p0 = Pt::new(x0, y_anchor);
        let p1 = Pt::new(x0 + MM / 2, y_intrude);
        let p2 = Pt::new(x1 - MM / 2, y_intrude);
        let p3 = Pt::new(x1, y_anchor);
        let pts = [p0, p1, p2, p3];
        for w in pts.windows(2) {
            if w[0] != w[1] {
                b.add_track(Layer::Copper(0), w[0], w[1], TRACK_WIDTH, Some(net));
                scratch.insert(Item {
                    id: 0,
                    net,
                    shape: Shape::Track {
                        a: w[0],
                        b: w[1],
                        width: TRACK_WIDTH,
                        layer: 0,
                    },
                    locked: false,
                });
            }
        }
        // Anchor both ends with locked SMD pads on the same net so the endpoints are strictly fixed.
        for &ep in &[p0, p3] {
            b.add_smd_pad(
                None,
                "1",
                ep,
                Layer::Copper(0),
                PadShape::rect(TRACK_WIDTH, TRACK_WIDTH),
                Some(net),
            );
            scratch.insert(Item {
                id: 0,
                net,
                shape: Shape::Poly {
                    pts: vec![
                        Pt::new(ep.x - TRACK_WIDTH / 2, ep.y - TRACK_WIDTH / 2),
                        Pt::new(ep.x + TRACK_WIDTH / 2, ep.y - TRACK_WIDTH / 2),
                        Pt::new(ep.x + TRACK_WIDTH / 2, ep.y + TRACK_WIDTH / 2),
                        Pt::new(ep.x - TRACK_WIDTH / 2, ep.y + TRACK_WIDTH / 2),
                    ],
                    r: 0,
                    layer: 0,
                },
                locked: true,
            });
        }
        anchored_chains.insert(net, (p0, p3, TRACK_WIDTH, 0));
    }

    // Center of a guaranteed locked obstacle for testing target-inside-obstacle partial behavior.
    let mut blocked_end = Pt::new(14 * MM, y_mid);

    // Remaining 1..=5 obstacles: deterministic mix of locked/unlocked tracks, vias, and convex pads.
    for slot in 1..num_obstacles {
        let kind = (seed as usize + slot) % 5;
        let x_slot = (10 * MM) + (slot as Coord) * (7 * MM / 5);
        let y_off = rng.range(-2 * MM, 2 * MM);
        let center = Pt::new(
            x_slot.clamp(4 * MM, 16 * MM),
            (y_mid + y_off).clamp(5 * MM, 15 * MM),
        );

        // Keep clear of start and end points.
        if ind_point_dist(center, start) < 2.0 * (MM as f64)
            || ind_point_dist(center, end) < 2.0 * (MM as f64)
        {
            continue;
        }

        let net_name = format!("N{next_net_idx}");
        next_net_idx += 1;
        let net = b.net(&net_name);

        match kind {
            0 => {
                // Locked convex rectangular SMD pad (`Shape::Poly`)
                let sx = rng.range(MM / 2, MM);
                let sy = rng.range(MM / 2, MM);
                let hx = (sx + 1) / 2;
                let hy = (sy + 1) / 2;
                let poly_item = Item {
                    id: 0,
                    net,
                    shape: Shape::Poly {
                        pts: vec![
                            Pt::new(center.x - hx, center.y - hy),
                            Pt::new(center.x + hx, center.y - hy),
                            Pt::new(center.x + hx, center.y + hy),
                            Pt::new(center.x - hx, center.y + hy),
                        ],
                        r: 0,
                        layer: 0,
                    },
                    locked: true,
                };
                if scratch.is_clear(&poly_item, &cp) {
                    scratch.insert(poly_item);
                    b.add_smd_pad(
                        None,
                        "1",
                        center,
                        Layer::Copper(0),
                        PadShape::rect(sx, sy),
                        Some(net),
                    );
                    blocked_end = center;
                }
            }
            1 => {
                // Free or locked via (`Shape::Via`)
                let locked = !slot.is_multiple_of(2);
                let via_item = Item {
                    id: 0,
                    net,
                    shape: Shape::Via {
                        p: center,
                        diameter: VIA_DIA,
                        layers: (0, 1),
                    },
                    locked,
                };
                if scratch.is_clear(&via_item, &cp) {
                    scratch.insert(via_item);
                    let vid = b.add_via(center, VIA_DIA, VIA_DIA / 2, Some(net));
                    if locked {
                        b.via_mut(vid).unwrap().flags.locked = true;
                        blocked_end = center;
                    }
                }
            }
            2 => {
                // Second anchored movable 2-segment track chain with both anchored pads on the same side
                let side2: Coord = if slot.is_multiple_of(2) { 1 } else { -1 };
                let y_anchor2 = (center.y + side2 * 4 * MM).clamp(2 * MM, 18 * MM);
                let p0 = Pt::new(center.x - MM, y_anchor2);
                let p1 = Pt::new(center.x, center.y);
                let p2 = Pt::new(center.x + MM, y_anchor2);
                let seg1 = Item {
                    id: 0,
                    net,
                    shape: Shape::Track {
                        a: p0,
                        b: p1,
                        width: TRACK_WIDTH,
                        layer: 0,
                    },
                    locked: false,
                };
                let seg2 = Item {
                    id: 0,
                    net,
                    shape: Shape::Track {
                        a: p1,
                        b: p2,
                        width: TRACK_WIDTH,
                        layer: 0,
                    },
                    locked: false,
                };
                if scratch.is_clear(&seg1, &cp) && scratch.is_clear(&seg2, &cp) {
                    scratch.insert(seg1);
                    scratch.insert(seg2);
                    b.add_track(Layer::Copper(0), p0, p1, TRACK_WIDTH, Some(net));
                    b.add_track(Layer::Copper(0), p1, p2, TRACK_WIDTH, Some(net));
                    for &ep in &[p0, p2] {
                        b.add_smd_pad(
                            None,
                            "1",
                            ep,
                            Layer::Copper(0),
                            PadShape::rect(TRACK_WIDTH, TRACK_WIDTH),
                            Some(net),
                        );
                        scratch.insert(Item {
                            id: 0,
                            net,
                            shape: Shape::Poly {
                                pts: vec![
                                    Pt::new(ep.x - TRACK_WIDTH / 2, ep.y - TRACK_WIDTH / 2),
                                    Pt::new(ep.x + TRACK_WIDTH / 2, ep.y - TRACK_WIDTH / 2),
                                    Pt::new(ep.x + TRACK_WIDTH / 2, ep.y + TRACK_WIDTH / 2),
                                    Pt::new(ep.x - TRACK_WIDTH / 2, ep.y + TRACK_WIDTH / 2),
                                ],
                                r: 0,
                                layer: 0,
                            },
                            locked: true,
                        });
                    }
                    anchored_chains.insert(net, (p0, p2, TRACK_WIDTH, 0));
                }
            }
            3 => {
                // Locked short wall track obstacle
                let a = Pt::new(center.x, center.y - MM);
                let b_pt = Pt::new(center.x, center.y + MM);
                let tr_item = Item {
                    id: 0,
                    net,
                    shape: Shape::Track {
                        a,
                        b: b_pt,
                        width: TRACK_WIDTH,
                        layer: 0,
                    },
                    locked: true,
                };
                if scratch.is_clear(&tr_item, &cp) {
                    scratch.insert(tr_item);
                    let tid = b.add_track(Layer::Copper(0), a, b_pt, TRACK_WIDTH, Some(net));
                    b.track_mut(tid).unwrap().flags.locked = true;
                    blocked_end = center;
                }
            }
            _ => {
                // Free-end movable track chain (one tip near the route corridor so end_move can
                // displace the free tip while keeping clearance and non-emptiness).
                let a = Pt::new(center.x, center.y);
                let b_pt = Pt::new(center.x, (center.y + 4 * MM).min(18 * MM));
                if a != b_pt {
                    let tr_item = Item {
                        id: 0,
                        net,
                        shape: Shape::Track {
                            a,
                            b: b_pt,
                            width: TRACK_WIDTH,
                            layer: 0,
                        },
                        locked: false,
                    };
                    if scratch.is_clear(&tr_item, &cp) {
                        scratch.insert(tr_item);
                        b.add_track(Layer::Copper(0), a, b_pt, TRACK_WIDTH, Some(net));
                        if free_end_net.is_none() {
                            free_end_net = Some(net);
                        }
                    }
                }
            }
        }
    }

    // Ensure at least 2 distinct obstacle nets exist even if random slots collided.
    if next_net_idx < 12 {
        let net = b.net("N_FALLBACK");
        let p = Pt::new(14 * MM, y_mid);
        let pad_item = Item {
            id: 0,
            net,
            shape: Shape::Poly {
                pts: vec![
                    Pt::new(p.x - MM / 3, p.y - MM / 3),
                    Pt::new(p.x + MM / 3, p.y - MM / 3),
                    Pt::new(p.x + MM / 3, p.y + MM / 3),
                    Pt::new(p.x - MM / 3, p.y + MM / 3),
                ],
                r: 0,
                layer: 0,
            },
            locked: true,
        };
        if scratch.is_clear(&pad_item, &cp) {
            b.add_smd_pad(
                None,
                "1",
                p,
                Layer::Copper(0),
                PadShape::rect(2 * MM / 3, 2 * MM / 3),
                Some(net),
            );
            blocked_end = p;
        }
    }

    let board = b.build();
    let world = import(&board);
    let live: Vec<Item> = world.iter().cloned().collect();
    assert_independent_clearance(&live, &cp, &format!("seed {seed} initial world"));
    assert_eq!(
        check_board(&from_model(&board), &ModelClearance::new(&board)).len(),
        0,
        "seed {seed}: initial board has tr-geom DRC violations"
    );

    SeededSmallWorld {
        board,
        world,
        start,
        end,
        blocked_end,
        anchored_chains,
        free_end_net,
    }
}

/// Check that all moved victim chains in a shove result preserve net, width, layer, connectivity,
/// and (for anchored chains) fixed start/end points, and that no locked obstacle or pad is in
/// `removed`.
fn verify_shoved_chains(sw: &SeededSmallWorld, removed: &[ItemId], added: &[Item], context: &str) {
    // 1. Locked items and pads are never in `removed`.
    for &id in removed {
        let base_item = sw
            .world
            .get(id)
            .unwrap_or_else(|| panic!("{context}: removed id {id} not in base world"));
        assert!(
            !base_item.locked,
            "{context}: locked obstacle id {id} ({base_item:?}) was removed by shove"
        );
        assert!(
            !matches!(base_item.shape, Shape::Poly { .. }),
            "{context}: polygon pad id {id} ({base_item:?}) was removed by shove"
        );
    }

    if removed.is_empty() {
        return;
    }

    // Build post-shove world (without routed head) to inspect victim chains via `chain_of` and
    // direct segment adjacency.
    let mut post = sw.world.clone();
    for &id in removed {
        post.remove(id);
    }
    let mut added_ids = Vec::new();
    for it in added {
        // Skip the routed nets themselves if `added` comes from a Transaction that includes head items.
        if it.net == ROUTE_NET || it.net == ROUTE_NET_B {
            continue;
        }
        added_ids.push(post.insert(it.clone()));
    }

    // Verify anchored chains whose segments were displaced.
    let ov = Overlay::new(&post);
    for (&net, &(exp_a, exp_b, exp_w, exp_layer)) in &sw.anchored_chains {
        let net_tracks: Vec<&Item> = post
            .iter()
            .filter(|it| it.net == net && matches!(it.shape, Shape::Track { .. }))
            .collect();
        assert!(
            !net_tracks.is_empty(),
            "{context}: anchored chain for net {net:?} vanished"
        );
        for it in &net_tracks {
            let Shape::Track { a, b, width, layer } = it.shape else {
                unreachable!()
            };
            assert_ne!(a, b, "{context}: zero-length victim segment on {net:?}");
            assert_eq!(width, exp_w, "{context}: victim width changed on {net:?}");
            assert_eq!(
                layer, exp_layer,
                "{context}: victim layer changed on {net:?}"
            );
        }
        let first_id = net_tracks[0].id;
        let chain = chain_of(&ov, first_id)
            .unwrap_or_else(|| panic!("{context}: chain_of failed on victim net {net:?}"));
        assert_eq!(
            chain.ids.len(),
            net_tracks.len(),
            "{context}: victim chain on {net:?} split into disconnected pieces"
        );
        let c_start = chain.path[0];
        let c_end = *chain.path.last().unwrap();
        assert!(
            (c_start == exp_a && c_end == exp_b) || (c_start == exp_b && c_end == exp_a),
            "{context}: anchored victim chain endpoints changed: got ({c_start:?}, {c_end:?}), \
             expected ({exp_a:?}, {exp_b:?})"
        );
    }

    // If a free-end chain exists on this board, verify its tracks remain non-empty and valid.
    if let Some(fnet) = sw.free_end_net {
        let ftracks: Vec<&Item> = post
            .iter()
            .filter(|it| it.net == fnet && matches!(it.shape, Shape::Track { .. }))
            .collect();
        assert!(
            !ftracks.is_empty(),
            "{context}: free-end chain {fnet:?} became empty"
        );
        for it in ftracks {
            if let Shape::Track { a, b, width, layer } = it.shape {
                assert_ne!(a, b, "{context}: free-end track segment is zero-length");
                assert_eq!(width, TRACK_WIDTH);
                assert_eq!(layer, 0);
            }
        }
    }
}

fn assert_walk_result_eq(a: &WalkResult, b: &WalkResult, context: &str) {
    assert_eq!(
        a.path, b.path,
        "{context}: walkaround path not deterministic"
    );
    assert_eq!(
        a.status, b.status,
        "{context}: walkaround status not deterministic"
    );
    assert_eq!(
        a.iterations, b.iterations,
        "{context}: walkaround iterations not deterministic"
    );
}

#[test]
fn timing_walkaround_and_shove_properties_on_128_seeded_small_worlds() {
    let t0 = Instant::now();
    let cp = ConstClearance(CLEARANCE);
    let style = TrackStyle {
        width: TRACK_WIDTH,
        net: ROUTE_NET,
        layer: 0,
    };
    let search_settings = SearchSettings::default();
    let shove_settings = ShoveSettings::default();

    let mut walk_calls = 0usize;
    let mut walk_detours = 0usize;
    let mut search_calls = 0usize;
    let mut router_walk_commits = 0usize;
    let mut shove_calls = 0usize;
    let mut shove_displaced = 0usize;
    let mut shove_blocked = 0usize;
    let mut shove_head_calls = 0usize;
    let mut shove_head_displaced = 0usize;
    let mut shove_heads_calls = 0usize;
    let mut shove_heads_displaced = 0usize;
    let mut router_shove_commits = 0usize;
    let mut router_shove_displaced = 0usize;
    let mut tr_geom_checks = 0usize;

    for seed in 1..=128u64 {
        let sw = build_seeded_small_world(seed);
        let proposal = shape(
            sw.start,
            sw.end,
            CornerMode::Mitred45 {
                diagonal_first: seed.is_multiple_of(2),
            },
        );

        // -------------------------------------------------------------------
        // 1. Direct `walkaround::walkaround` across all 3 policies + blocked target
        // -------------------------------------------------------------------
        for policy in [WalkPolicy::Shortest, WalkPolicy::Ccw, WalkPolicy::Cw] {
            let r1 = walkaround(&sw.world.clone(), &cp, &style, proposal.clone(), policy, 64);
            let r2 = walkaround(&sw.world.clone(), &cp, &style, proposal.clone(), policy, 64);
            walk_calls += 1;
            let ctx = format!("seed {seed} walkaround({policy:?})");
            assert_walk_result_eq(&r1, &r2, &ctx);

            let exp_end = (r1.status == WalkStatus::Done).then_some(sw.end);
            assert_polyline_valid(&r1.path, sw.start, exp_end, &ctx);
            if r1.path.len() > 2 {
                walk_detours += 1;
            }
            let segs: Vec<Item> = r1
                .path
                .windows(2)
                .map(|w| style.segment(w[0], w[1]))
                .collect();
            let live = live_items_after(&sw.world, &[], &segs);
            assert_independent_clearance(&live, &cp, &ctx);
        }

        // Target inside a locked obstacle -> Partial, clean, deterministic.
        {
            let blocked_prop = vec![sw.start, sw.blocked_end];
            let b1 = walkaround(
                &sw.world.clone(),
                &cp,
                &style,
                blocked_prop.clone(),
                WalkPolicy::Shortest,
                64,
            );
            let b2 = walkaround(
                &sw.world.clone(),
                &cp,
                &style,
                blocked_prop,
                WalkPolicy::Shortest,
                64,
            );
            walk_calls += 1;
            let ctx = format!("seed {seed} walkaround(blocked target)");
            assert_walk_result_eq(&b1, &b2, &ctx);
            assert_polyline_valid(&b1.path, sw.start, None, &ctx);
            let segs: Vec<Item> = b1
                .path
                .windows(2)
                .map(|w| style.segment(w[0], w[1]))
                .collect();
            let live = live_items_after(&sw.world, &[], &segs);
            assert_independent_clearance(&live, &cp, &ctx);
        }

        // -------------------------------------------------------------------
        // 2. `search::walk_or_search`
        // -------------------------------------------------------------------
        {
            let s1 = walk_or_search(
                &sw.world.clone(),
                &cp,
                &style,
                proposal.clone(),
                WalkPolicy::Shortest,
                64,
                &search_settings,
            );
            let s2 = walk_or_search(
                &sw.world.clone(),
                &cp,
                &style,
                proposal.clone(),
                WalkPolicy::Shortest,
                64,
                &search_settings,
            );
            search_calls += 1;
            let ctx = format!("seed {seed} walk_or_search");
            assert_walk_result_eq(&s1, &s2, &ctx);
            let exp_end = (s1.status == WalkStatus::Done).then_some(sw.end);
            assert_polyline_valid(&s1.path, sw.start, exp_end, &ctx);
            let segs: Vec<Item> = s1
                .path
                .windows(2)
                .map(|w| style.segment(w[0], w[1]))
                .collect();
            let live = live_items_after(&sw.world, &[], &segs);
            assert_independent_clearance(&live, &cp, &ctx);
        }

        // -------------------------------------------------------------------
        // 3. `router::Router` in `RouteMode::Walkaround` (`start`, `update`, `commit`)
        //    + `tr-geom` DRC second oracle
        // -------------------------------------------------------------------
        {
            let run_walk_router =
                |w: &World, rules: &BoardRules| -> (Preview, Transaction, Option<Pt>) {
                    let settings = RouteSettings {
                        mode: RouteMode::Walkaround,
                        width: TRACK_WIDTH,
                        ..RouteSettings::default()
                    };
                    let mut router = Router::new(w, rules, settings);
                    router.start(sw.start, 0, ROUTE_NET).unwrap();
                    let pv = router.update(sw.end).unwrap();
                    let tx = router.commit().unwrap();
                    (pv, tx, router.committed_end())
                };
            let rules1 = BoardRules::new(&sw.board);
            let rules2 = BoardRules::new(&sw.board);
            let (pv1, tx1, cend1) = run_walk_router(&sw.world.clone(), &rules1);
            let (pv2, tx2, cend2) = run_walk_router(&sw.world.clone(), &rules2);
            let ctx = format!("seed {seed} Router(Walkaround)");
            assert_eq!(pv1, pv2, "{ctx}: Preview not deterministic");
            assert_eq!(tx1, tx2, "{ctx}: Transaction not deterministic");
            assert_eq!(cend1, cend2, "{ctx}: committed_end not deterministic");
            assert!(pv1.removed.is_empty() && tx1.removed.is_empty());
            assert_track_items_connected(&pv1.items, sw.start, pv1.reached.then_some(sw.end), &ctx);
            let committed_end = assert_committed_route_connected(
                &tx1, &pv1, cend1, ROUTE_NET, sw.start, sw.end, &ctx,
            );
            let live = live_items_after(&sw.world, &tx1.removed, &tx1.added);
            assert_independent_clearance(&live, &cp, &ctx);

            // Second independent oracle: export to tr-model Board, verify exported routed-net
            // connectivity, and run tr-geom check_board.
            let edit = to_model_edit(&tx1, &sw.world, VIA_DIA / 2);
            let mut bb = tr_model::BoardBuilder::from_board(sw.board.clone());
            apply(&edit, &mut bb);
            let after_board = bb.build();
            assert_exported_board_route_connected(
                &after_board,
                &tx1,
                ROUTE_NET,
                sw.start,
                committed_end,
                &ctx,
            );
            let violations = check_board(
                &from_model(&after_board),
                &ModelClearance::new(&after_board),
            );
            assert!(
                violations.is_empty(),
                "{ctx}: tr-geom check_board found violations: {violations:?}"
            );
            router_walk_commits += 1;
            tr_geom_checks += 1;
        }

        // -------------------------------------------------------------------
        // 4. Direct `shove::shove`
        // -------------------------------------------------------------------
        {
            let res1 = shove(
                &sw.world.clone(),
                &cp,
                &proposal,
                TRACK_WIDTH,
                ROUTE_NET,
                0,
                shove_settings,
            );
            let res2 = shove(
                &sw.world.clone(),
                &cp,
                &proposal,
                TRACK_WIDTH,
                ROUTE_NET,
                0,
                shove_settings,
            );
            shove_calls += 1;
            let ctx = format!("seed {seed} shove::shove");
            assert_eq!(
                res1, res2,
                "{ctx}: ShoveResult / ShoveError not deterministic"
            );
            assert_polyline_valid(&proposal, sw.start, Some(sw.end), &ctx);

            if let Ok(ShoveResult {
                ref removed,
                ref added,
                moved_chains,
                ..
            }) = res1
            {
                if moved_chains > 0 || !removed.is_empty() {
                    shove_displaced += 1;
                }
                verify_shoved_chains(&sw, removed, added, &ctx);
                let mut all_added = added.clone();
                all_added.extend(proposal.windows(2).map(|w| style.segment(w[0], w[1])));
                let live = live_items_after(&sw.world, removed, &all_added);
                assert_independent_clearance(&live, &cp, &ctx);
            } else {
                shove_blocked += 1;
            }
        }

        // -------------------------------------------------------------------
        // 5. `shove::shove_head` with `ViaSpec` at the head tip
        // -------------------------------------------------------------------
        {
            let head_end = Pt::new(10 * MM, sw.start.y);
            let head_path = [sw.start, head_end];
            let via_spec = ViaSpec {
                at: head_end,
                diameter: VIA_DIA,
                layers: (0, 1),
            };
            let head = Head {
                path: &head_path,
                width: TRACK_WIDTH,
                net: ROUTE_NET,
                layer: 0,
                via: Some(via_spec),
                exclude: &[],
                anchored_end: false,
                free_ends: false,
                friendly: &[],
                discs: &[],
            };
            let h1 = shove_head(&sw.world.clone(), &cp, &head, shove_settings);
            let h2 = shove_head(&sw.world.clone(), &cp, &head, shove_settings);
            shove_head_calls += 1;
            let ctx = format!("seed {seed} shove::shove_head(with ViaSpec)");
            assert_eq!(h1, h2, "{ctx}: shove_head not deterministic");
            if let Ok(ref r) = h1 {
                if r.moved_chains > 0 || !r.removed.is_empty() {
                    shove_head_displaced += 1;
                }
                verify_shoved_chains(&sw, &r.removed, &r.added, &ctx);
                let mut all_added = r.added.clone();
                all_added.push(style.segment(sw.start, head_end));
                all_added.push(Item {
                    id: 0,
                    net: ROUTE_NET,
                    shape: Shape::Via {
                        p: via_spec.at,
                        diameter: via_spec.diameter,
                        layers: via_spec.layers,
                    },
                    locked: false,
                });
                let live = live_items_after(&sw.world, &r.removed, &all_added);
                assert_independent_clearance(&live, &cp, &ctx);
            }
        }

        // -------------------------------------------------------------------
        // 6. `shove::shove_heads` with two simultaneous heads
        // -------------------------------------------------------------------
        {
            let side: Coord = if seed.is_multiple_of(2) { 1 } else { -1 };
            let y_a = sw.start.y;
            let y_b = (sw.start.y - side * (MM / 2)).clamp(3 * MM, 17 * MM);
            let path_a = [Pt::new(2 * MM, y_a), Pt::new(10 * MM, y_a)];
            let path_b = [Pt::new(2 * MM, y_b), Pt::new(10 * MM, y_b)];
            let heads = [
                Head {
                    path: &path_a,
                    width: TRACK_WIDTH,
                    net: ROUTE_NET,
                    layer: 0,
                    via: None,
                    exclude: &[],
                    anchored_end: false,
                    free_ends: false,
                    friendly: &[],
                    discs: &[],
                },
                Head {
                    path: &path_b,
                    width: TRACK_WIDTH,
                    net: ROUTE_NET_B,
                    layer: 0,
                    via: None,
                    exclude: &[],
                    anchored_end: false,
                    free_ends: false,
                    friendly: &[],
                    discs: &[],
                },
            ];
            let m1 = shove_heads(&sw.world.clone(), &cp, &heads, shove_settings);
            let m2 = shove_heads(&sw.world.clone(), &cp, &heads, shove_settings);
            shove_heads_calls += 1;
            let ctx = format!("seed {seed} shove::shove_heads");
            assert_eq!(m1, m2, "{ctx}: shove_heads not deterministic");
            if let Ok(ref r) = m1 {
                if r.moved_chains > 0 || !r.removed.is_empty() {
                    shove_heads_displaced += 1;
                }
                verify_shoved_chains(&sw, &r.removed, &r.added, &ctx);
                let mut all_added = r.added.clone();
                all_added.push(style.segment(path_a[0], path_a[1]));
                all_added.push(
                    TrackStyle {
                        net: ROUTE_NET_B,
                        ..style
                    }
                    .segment(path_b[0], path_b[1]),
                );
                let live = live_items_after(&sw.world, &r.removed, &all_added);
                assert_independent_clearance(&live, &cp, &ctx);
            }
        }

        // -------------------------------------------------------------------
        // 7. `router::Router` in `RouteMode::{Shove, HugAndPush}` and
        //    `ShoveFallback::{Walkaround, Limit}` + `tr-geom` DRC second oracle
        // -------------------------------------------------------------------
        let mode = if seed.is_multiple_of(3) {
            RouteMode::HugAndPush
        } else {
            RouteMode::Shove
        };
        for fallback in [ShoveFallback::Walkaround, ShoveFallback::Limit] {
            let run_shove_router =
                |w: &World, rules: &BoardRules| -> (Preview, Transaction, Option<Pt>) {
                    let settings = RouteSettings {
                        mode,
                        shove_fallback: fallback,
                        width: TRACK_WIDTH,
                        ..RouteSettings::default()
                    };
                    let mut router = Router::new(w, rules, settings);
                    router.start(sw.start, 0, ROUTE_NET).unwrap();
                    let pv = router.update(sw.end).unwrap();
                    let tx = router.commit().unwrap();
                    (pv, tx, router.committed_end())
                };
            let rules1 = BoardRules::new(&sw.board);
            let rules2 = BoardRules::new(&sw.board);
            let (pv1, tx1, cend1) = run_shove_router(&sw.world.clone(), &rules1);
            let (pv2, tx2, cend2) = run_shove_router(&sw.world.clone(), &rules2);
            let ctx = format!("seed {seed} Router({mode:?}, {fallback:?})");
            assert_eq!(pv1, pv2, "{ctx}: Preview not deterministic");
            assert_eq!(tx1, tx2, "{ctx}: Transaction not deterministic");
            assert_eq!(cend1, cend2, "{ctx}: committed_end not deterministic");
            if !tx1.removed.is_empty() {
                router_shove_displaced += 1;
            }

            assert_track_items_connected(&pv1.items, sw.start, pv1.reached.then_some(sw.end), &ctx);
            let committed_end = assert_committed_route_connected(
                &tx1, &pv1, cend1, ROUTE_NET, sw.start, sw.end, &ctx,
            );
            verify_shoved_chains(&sw, &tx1.removed, &tx1.added, &ctx);

            let live = live_items_after(&sw.world, &tx1.removed, &tx1.added);
            assert_independent_clearance(&live, &cp, &ctx);

            // Second independent oracle: export to tr-model Board, verify exported routed-net
            // connectivity, and check with tr-geom DRC.
            let edit = to_model_edit(&tx1, &sw.world, VIA_DIA / 2);
            let mut bb = tr_model::BoardBuilder::from_board(sw.board.clone());
            apply(&edit, &mut bb);
            let after_board = bb.build();
            assert_exported_board_route_connected(
                &after_board,
                &tx1,
                ROUTE_NET,
                sw.start,
                committed_end,
                &ctx,
            );
            let violations = check_board(
                &from_model(&after_board),
                &ModelClearance::new(&after_board),
            );
            assert!(
                violations.is_empty(),
                "{ctx}: tr-geom check_board found violations: {violations:?}"
            );
            router_shove_commits += 1;
            tr_geom_checks += 1;
        }
    }

    let elapsed = t0.elapsed().as_secs_f64();
    eprintln!(
        "walkaround_shove_properties: 128 seeds in {elapsed:.2} s \
         (walk_calls={walk_calls}, walk_detours={walk_detours}, search_calls={search_calls}, \
          router_walk_commits={router_walk_commits}, shove_calls={shove_calls}, \
          shove_displaced={shove_displaced}, shove_blocked={shove_blocked}, \
          shove_head_calls={shove_head_calls}, shove_head_displaced={shove_head_displaced}, \
          shove_heads_calls={shove_heads_calls}, shove_heads_displaced={shove_heads_displaced}, \
          router_shove_commits={router_shove_commits}, \
          router_shove_displaced={router_shove_displaced}, tr_geom_checks={tr_geom_checks})"
    );

    assert!(
        walk_detours >= 64,
        "too few walkaround detours: {walk_detours}"
    );
    assert!(
        shove_displaced >= 32,
        "too few shoves displacing obstacles: {shove_displaced}"
    );
    assert!(
        shove_blocked >= 16,
        "too few blocked shove cases: {shove_blocked}"
    );
    assert!(
        shove_head_displaced >= 64,
        "too few shove_head displacements: {shove_head_displaced}"
    );
    assert!(
        shove_heads_displaced >= 64,
        "too few shove_heads displacements: {shove_heads_displaced}"
    );
    assert!(
        router_shove_displaced >= 64,
        "too few Router shove displacements: {router_shove_displaced}"
    );
    assert!(
        elapsed < perf::slacked(60.0),
        "walkaround_shove_properties took {elapsed:.2} s, exceeding 60.0 s debug budget"
    );
}

#[test]
fn committed_route_validators_reject_dropped_truncated_and_gapped_routes() {
    use std::panic::{catch_unwind, AssertUnwindSafe};

    let sw = build_seeded_small_world(1);
    let rules = BoardRules::new(&sw.board);

    // 1. Valid Shove commit (with displaced victim copper) and Walkaround commit with arc corners.
    let mut router = Router::new(
        &sw.world,
        &rules,
        RouteSettings {
            mode: RouteMode::Shove,
            width: TRACK_WIDTH,
            ..RouteSettings::default()
        },
    );
    router.start(sw.start, 0, ROUTE_NET).unwrap();
    let pv = router.update(sw.end).unwrap();
    let tx = router.commit().unwrap();
    let cend = router.committed_end();
    let exp_end =
        assert_committed_route_connected(&tx, &pv, cend, ROUTE_NET, sw.start, sw.end, "valid");
    let edit = to_model_edit(&tx, &sw.world, VIA_DIA / 2);
    let mut bb = tr_model::BoardBuilder::from_board(sw.board.clone());
    apply(&edit, &mut bb);
    let after_board = bb.build();
    assert_exported_board_route_connected(&after_board, &tx, ROUTE_NET, sw.start, exp_end, "valid");

    // 2. Counterexample from review: dropped committed route (`Transaction::default()`).
    let empty_tx = Transaction::default();
    assert!(
        catch_unwind(AssertUnwindSafe(|| {
            assert_committed_route_connected(
                &empty_tx,
                &pv,
                cend,
                ROUTE_NET,
                sw.start,
                sw.end,
                "dropped tx",
            );
        }))
        .is_err(),
        "validator must reject Transaction::default()"
    );
    assert!(
        catch_unwind(AssertUnwindSafe(|| {
            assert_exported_board_route_connected(
                &sw.board,
                &empty_tx,
                ROUTE_NET,
                sw.start,
                exp_end,
                "dropped board",
            );
        }))
        .is_err(),
        "exported-board validator must reject board without routed net copper"
    );

    // 3. Transaction retaining only shoved victim copper and dropping ROUTE_NET segments.
    let mut victim_only_tx = tx.clone();
    victim_only_tx.added.retain(|it| it.net != ROUTE_NET);
    assert!(
        catch_unwind(AssertUnwindSafe(|| {
            assert_committed_route_connected(
                &victim_only_tx,
                &pv,
                cend,
                ROUTE_NET,
                sw.start,
                sw.end,
                "victim-only tx",
            );
        }))
        .is_err(),
        "validator must reject commit containing only shoved victim nets"
    );

    // 4. Truncated committed route (last routed-net segment dropped) on both tx and exported board.
    let mut truncated_tx = tx.clone();
    let last_routed_pos = truncated_tx
        .added
        .iter()
        .rposition(|it| it.net == ROUTE_NET)
        .unwrap();
    truncated_tx.added.remove(last_routed_pos);
    assert!(
        catch_unwind(AssertUnwindSafe(|| {
            assert_committed_route_connected(
                &truncated_tx,
                &pv,
                cend,
                ROUTE_NET,
                sw.start,
                sw.end,
                "truncated tx",
            );
        }))
        .is_err(),
        "validator must reject truncated committed transaction"
    );
    let trunc_edit = to_model_edit(&truncated_tx, &sw.world, VIA_DIA / 2);
    let mut trunc_bb = tr_model::BoardBuilder::from_board(sw.board.clone());
    apply(&trunc_edit, &mut trunc_bb);
    let trunc_board = trunc_bb.build();
    assert!(
        catch_unwind(AssertUnwindSafe(|| {
            assert_exported_board_route_connected(
                &trunc_board,
                &truncated_tx,
                ROUTE_NET,
                sw.start,
                exp_end,
                "truncated board",
            );
        }))
        .is_err(),
        "exported-board validator must reject truncated route"
    );

    // 5. Degenerate zero-length segment inserted into committed transaction.
    let mut degen_tx = tx.clone();
    degen_tx.added.insert(
        0,
        Item {
            id: 0,
            net: ROUTE_NET,
            shape: Shape::Track {
                a: sw.start,
                b: sw.start,
                width: TRACK_WIDTH,
                layer: 0,
            },
            locked: false,
        },
    );
    assert!(
        catch_unwind(AssertUnwindSafe(|| {
            assert_committed_route_connected(
                &degen_tx,
                &pv,
                cend,
                ROUTE_NET,
                sw.start,
                sw.end,
                "degenerate tx",
            );
        }))
        .is_err(),
        "validator must reject zero-length segment in committed route"
    );

    // 6. Arc-rounded commit (`arc_radius > 0`): chord segments in `tx.added` + `NewArc` in
    //    `tx.arcs`, exported as `tr_model::Arc` + `tr_model::Track` on `after_board`.
    let mut arc_router = Router::new(
        &sw.world,
        &rules,
        RouteSettings {
            mode: RouteMode::Shove,
            width: TRACK_WIDTH,
            arc_radius: MM / 2,
            ..RouteSettings::default()
        },
    );
    arc_router.start(sw.start, 0, ROUTE_NET).unwrap();
    let arc_pv = arc_router.update(sw.end).unwrap();
    let arc_tx = arc_router.commit().unwrap();
    let arc_cend = arc_router.committed_end();
    assert!(
        arc_tx.arcs.iter().any(|na| na.net == ROUTE_NET),
        "expected arc-rounded Walkaround commit to contain at least one routed-net arc"
    );
    let arc_exp_end = assert_committed_route_connected(
        &arc_tx, &arc_pv, arc_cend, ROUTE_NET, sw.start, sw.end, "arc tx",
    );
    let arc_edit = to_model_edit(&arc_tx, &sw.world, VIA_DIA / 2);
    let mut arc_bb = tr_model::BoardBuilder::from_board(sw.board.clone());
    apply(&arc_edit, &mut arc_bb);
    let arc_board = arc_bb.build();
    assert!(
        arc_board.arcs().iter().any(|a| a.net == Some(ROUTE_NET)),
        "expected exported board to contain at least one routed-net Arc"
    );
    assert_exported_board_route_connected(
        &arc_board,
        &arc_tx,
        ROUTE_NET,
        sw.start,
        arc_exp_end,
        "arc board",
    );

    // Dropping an interior chord segment from `arc_tx.added` creates a gap and is rejected.
    let mut gapped_arc_tx = arc_tx.clone();
    let mid_routed_pos = gapped_arc_tx
        .added
        .iter()
        .enumerate()
        .filter(|(_, it)| it.net == ROUTE_NET)
        .nth(1)
        .map(|(i, _)| i)
        .unwrap();
    gapped_arc_tx.added.remove(mid_routed_pos);
    assert!(
        catch_unwind(AssertUnwindSafe(|| {
            assert_committed_route_connected(
                &gapped_arc_tx,
                &arc_pv,
                arc_cend,
                ROUTE_NET,
                sw.start,
                sw.end,
                "gapped arc tx",
            );
        }))
        .is_err(),
        "validator must reject committed transaction with an interior gap"
    );

    // Dropping the exported Arc from the arc+track board creates an interior gap and is rejected.
    let mut missing_arc_edit = arc_edit.clone();
    let arc_pos = missing_arc_edit
        .added
        .iter()
        .position(|c| {
            matches!(
                c,
                tr_route::model::NewCopper::Arc {
                    net: Some(n),
                    ..
                } if *n == ROUTE_NET
            )
        })
        .unwrap();
    missing_arc_edit.added.remove(arc_pos);
    let mut missing_arc_bb = tr_model::BoardBuilder::from_board(sw.board.clone());
    apply(&missing_arc_edit, &mut missing_arc_bb);
    let missing_arc_board = missing_arc_bb.build();
    assert!(
        catch_unwind(AssertUnwindSafe(|| {
            assert_exported_board_route_connected(
                &missing_arc_board,
                &arc_tx,
                ROUTE_NET,
                sw.start,
                arc_exp_end,
                "missing arc board",
            );
        }))
        .is_err(),
        "exported-board validator must reject arc+track route missing its exported Arc"
    );

    // Dropping a non-chord track from the exported arc+track board breaks connectivity and is rejected.
    let mut broken_arc_edit = arc_edit.clone();
    let track_pos = broken_arc_edit
        .added
        .iter()
        .rposition(|c| {
            matches!(
                c,
                tr_route::model::NewCopper::Track {
                    net: Some(n),
                    ..
                } if *n == ROUTE_NET
            )
        })
        .unwrap();
    broken_arc_edit.added.remove(track_pos);
    let mut broken_arc_bb = tr_model::BoardBuilder::from_board(sw.board.clone());
    apply(&broken_arc_edit, &mut broken_arc_bb);
    let broken_arc_board = broken_arc_bb.build();
    assert!(
        catch_unwind(AssertUnwindSafe(|| {
            assert_exported_board_route_connected(
                &broken_arc_board,
                &arc_tx,
                ROUTE_NET,
                sw.start,
                arc_exp_end,
                "broken arc board",
            );
        }))
        .is_err(),
        "exported-board validator must reject arc+track route missing a segment"
    );
}
