//! Unused inner pad shapes (`PadStack::Through { remove_unused_inner: true }`, MODEL_REQUESTS #14).
//!
//! A through-hole pad flagged "remove unused" keeps its copper on an inner **signal** layer only where something on
//! that layer connects to it; elsewhere the barrel passes the layer with no land. Until tr-model / tr-conn offer a
//! resolved per-layer presence query, tr-out decides it geometrically, lane-locally:
//!
//! * connected = the pad's copper on layer `i` touches (distance ≤ 1 nm) copper **of the same net** on layer `i`:
//!   tracks and arcs (incl. pour pieces flagged `polygon_fill`; arcs as chords of ≤ 0.5 µm sag), fills, copper
//!   regions, computed pour fills, and lands of vias spanning `i`. Keepouts, text and other pads do not count (pad
//!   to pad contact on an inner layer is not a routed connection – lane assumption).
//! * "same net" compares `Option<NetId>`: a pad without a net is connected by unnetted copper only.
//! * plane layers are untouched – `plane.rs` decides relief / clearance there; outer layers always keep the pad.
//!
//! Geometry is exact for the pad shapes as flashed (the same `pad_geom` the Gerber writer uses): every pad and
//! every copper item is a *core* (point, segment or polygon set) dilated by a radius, so "touch" is
//! `dist(core_a, core_b) ≤ r_a + r_b`. A uniform grid over the layer keeps it linear in practice.

use std::collections::{HashMap, HashSet};

use tr_model::{Board, Layer, NetId, Pad, PadId, PadStack, RegionKind};

use crate::geom::{nm, pt, Nm, Pt};
use crate::gerber::ApShape;
use crate::pads::{pad_geom, PadAp, ARC_TOL};

/// Touch tolerance in nm (absorbs the single nm rounding of every coordinate).
const TOUCH_EPS: f64 = 1.0;
/// Grid cell (nm).
const CELL: Nm = 1_000_000;

type P = (f64, f64);

/// A core shape; the item is the core dilated by a radius.
#[derive(Clone, Debug)]
enum Core {
    Point(P),
    Seg(P, P),
    /// Filled by the even-odd rule (first contour outer, others holes).
    Poly(Vec<Vec<P>>),
}

#[derive(Clone, Debug)]
struct Item {
    core: Core,
    r: f64,
    net: Option<NetId>,
}

fn fp(p: Pt) -> P {
    (p.x as f64, p.y as f64)
}

fn rotp(x: f64, y: f64, mdeg: i32) -> P {
    if mdeg % 360_000 == 0 {
        return (x, y);
    }
    let (s, c) = (mdeg as f64 / 1000.0).to_radians().sin_cos();
    (x * c - y * s, x * s + y * c)
}

fn add(a: P, b: P) -> P {
    (a.0 + b.0, a.1 + b.1)
}

fn rect_core(at: P, w: f64, h: f64, rot: i32) -> Core {
    let (x, y) = (w / 2.0, h / 2.0);
    Core::Poly(vec![[(-x, -y), (x, -y), (x, y), (-x, y)]
        .iter()
        .map(|&(px, py)| add(at, rotp(px, py, rot)))
        .collect()])
}

/// Obround w × h (either orientation) at `rot` as a segment core + radius.
fn obround_core(at: P, w: f64, h: f64, rot: i32) -> (Core, f64) {
    if w >= h {
        let d = (w - h) / 2.0;
        (
            Core::Seg(add(at, rotp(-d, 0.0, rot)), add(at, rotp(d, 0.0, rot))),
            h / 2.0,
        )
    } else {
        let d = (h - w) / 2.0;
        (
            Core::Seg(add(at, rotp(0.0, -d, rot)), add(at, rotp(0.0, d, rot))),
            w / 2.0,
        )
    }
}

/// Pad copper on one layer as core + radius (absolute, nm). `None` for a degenerate shape.
fn pad_item(p: &Pad, shape: &tr_model::PadShape) -> Option<(Core, f64)> {
    let g = pad_geom(shape, p.rotation, 0);
    let at = fp(pt(p.position) + g.offset);
    Some(match g.ap {
        PadAp::Std(s) => match s {
            ApShape::Circle(d) => (Core::Point(at), d as f64 / 2.0),
            ApShape::Rect(w, h) => (rect_core(at, w as f64, h as f64, 0), 0.0),
            ApShape::RotRect { w, h, rot } => (rect_core(at, w as f64, h as f64, rot), 0.0),
            ApShape::Obround(w, h) => obround_core(at, w as f64, h as f64, 0),
            ApShape::RotObround { w, h, rot } => obround_core(at, w as f64, h as f64, rot),
            ApShape::RoundRect { w, h, r, rot } => (
                rect_core(at, (w - 2 * r) as f64, (h - 2 * r) as f64, rot),
                r as f64,
            ),
            ApShape::Donut { outer, .. } => (Core::Point(at), outer as f64 / 2.0),
            ApShape::Outline(_) => return None,
        },
        PadAp::Outline(cs) => {
            if cs.is_empty() {
                return None;
            }
            (
                Core::Poly(
                    cs.iter()
                        .map(|c| c.iter().map(|&q| add(at, fp(q))).collect())
                        .collect(),
                ),
                0.0,
            )
        }
    })
}

fn bbox(it: &Item) -> (f64, f64, f64, f64) {
    let mut b = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    let mut grow = |p: P| {
        b.0 = b.0.min(p.0);
        b.1 = b.1.min(p.1);
        b.2 = b.2.max(p.0);
        b.3 = b.3.max(p.1);
    };
    match &it.core {
        Core::Point(p) => grow(*p),
        Core::Seg(a, c) => {
            grow(*a);
            grow(*c);
        }
        Core::Poly(cs) => cs.iter().flatten().for_each(|&p| grow(p)),
    }
    (b.0 - it.r, b.1 - it.r, b.2 + it.r, b.3 + it.r)
}

fn pt_seg(p: P, a: P, b: P) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (qx, qy) = (a.0 + t * dx - p.0, a.1 + t * dy - p.1);
    (qx * qx + qy * qy).sqrt()
}

fn orient(a: P, b: P, c: P) -> f64 {
    (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0)
}

fn seg_seg(a: P, b: P, c: P, d: P) -> f64 {
    let (o1, o2, o3, o4) = (
        orient(a, b, c),
        orient(a, b, d),
        orient(c, d, a),
        orient(c, d, b),
    );
    if ((o1 > 0.0 && o2 < 0.0) || (o1 < 0.0 && o2 > 0.0))
        && ((o3 > 0.0 && o4 < 0.0) || (o3 < 0.0 && o4 > 0.0))
    {
        return 0.0;
    }
    pt_seg(a, c, d)
        .min(pt_seg(b, c, d))
        .min(pt_seg(c, a, b))
        .min(pt_seg(d, a, b))
}

/// Even-odd point in polygon set.
fn inside(cs: &[Vec<P>], p: P) -> bool {
    let mut odd = false;
    for c in cs {
        let n = c.len();
        for k in 0..n {
            let (a, b) = (c[k], c[(k + 1) % n]);
            if (a.1 > p.1) != (b.1 > p.1) {
                let x = a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0);
                if x > p.0 {
                    odd = !odd;
                }
            }
        }
    }
    odd
}

fn edges(c: &Core) -> Vec<(P, P)> {
    match c {
        Core::Point(p) => vec![(*p, *p)],
        Core::Seg(a, b) => vec![(*a, *b)],
        Core::Poly(cs) => cs
            .iter()
            .flat_map(|c| (0..c.len()).map(move |k| (c[k], c[(k + 1) % c.len()])))
            .collect(),
    }
}

fn some_point(c: &Core) -> P {
    match c {
        Core::Point(p) | Core::Seg(p, _) => *p,
        Core::Poly(cs) => cs[0][0],
    }
}

/// Distance between two cores (0 when they overlap).
fn core_dist(a: &Core, b: &Core) -> f64 {
    if let Core::Poly(cs) = a {
        if inside(cs, some_point(b)) {
            return 0.0;
        }
    }
    if let Core::Poly(cs) = b {
        if inside(cs, some_point(a)) {
            return 0.0;
        }
    }
    let (ea, eb) = (edges(a), edges(b));
    let mut d = f64::MAX;
    for &(p, q) in &ea {
        for &(r, s) in &eb {
            d = d.min(seg_seg(p, q, r, s));
            if d == 0.0 {
                return 0.0;
            }
        }
    }
    d
}

/// Copper items of signal layer `i` that can connect a pad.
fn layer_items(board: &Board, i: u8) -> Vec<Item> {
    let l = Layer::Copper(i);
    let mut v = Vec::new();
    for t in board
        .tracks()
        .iter()
        .filter(|t| t.layer == l && !t.flags.keepout)
    {
        v.push(Item {
            core: Core::Seg(fp(pt(t.start)), fp(pt(t.end))),
            r: nm(t.width) as f64 / 2.0,
            net: t.net,
        });
    }
    for a in board
        .arcs()
        .iter()
        .filter(|a| a.layer == l && !a.flags.keepout && a.radius > 0)
    {
        let full = tr_model::units::norm_deg(a.end_angle - a.start_angle) == 0.0;
        let sweep = if full {
            360.0
        } else {
            tr_model::units::norm_deg(a.end_angle - a.start_angle)
        };
        // chord count for ≤ ARC_TOL sag
        let r = a.radius as f64;
        let step = 2.0 * (1.0 - (ARC_TOL as f64 / r).min(1.0)).acos().to_degrees();
        let n = ((sweep / step.max(0.1)).ceil() as usize).clamp(1, 4096);
        let pts: Vec<P> = (0..=n)
            .map(|k| fp(pt(a.point_at(a.start_angle + sweep * k as f64 / n as f64))))
            .collect();
        for w in pts.windows(2) {
            v.push(Item {
                core: Core::Seg(w[0], w[1]),
                r: nm(a.width) as f64 / 2.0,
                net: a.net,
            });
        }
    }
    let poly = |c: &tr_model::Contour| -> Vec<P> {
        c.flatten(ARC_TOL).into_iter().map(|p| fp(pt(p))).collect()
    };
    for f in board
        .fills()
        .iter()
        .filter(|f| f.layer == l && !f.flags.keepout)
    {
        v.push(Item {
            core: Core::Poly(vec![poly(&f.contour())]),
            r: 0.0,
            net: f.net,
        });
    }
    let shape_item = |s: &tr_model::Shape, net| Item {
        core: Core::Poly(
            std::iter::once(&s.outer)
                .chain(s.holes.iter())
                .map(poly)
                .filter(|c| c.len() >= 3)
                .collect(),
        ),
        r: 0.0,
        net,
    };
    for r in board
        .regions()
        .iter()
        .filter(|r| r.layer == l && r.kind == RegionKind::Copper && !r.flags.keepout)
    {
        v.push(shape_item(&r.shape, r.net));
    }
    for p in board.polygons().iter().filter(|p| p.layer == l) {
        for s in p.fill.iter().flatten() {
            v.push(shape_item(s, p.net));
        }
    }
    for via in board.vias().iter() {
        if let Some(d) = via.diameter_on(i) {
            v.push(Item {
                core: Core::Point(fp(pt(via.position))),
                r: nm(d) as f64 / 2.0,
                net: via.net,
            });
        }
    }
    v.retain(|it| !matches!(&it.core, Core::Poly(cs) if cs.is_empty()));
    v
}

fn cells(b: (f64, f64, f64, f64)) -> impl Iterator<Item = (i64, i64)> {
    let c = |x: f64| (x / CELL as f64).floor() as i64;
    let (x0, y0, x1, y1) = (c(b.0), c(b.1), c(b.2), c(b.3));
    (x0..=x1).flat_map(move |x| (y0..=y1).map(move |y| (x, y)))
}

fn flagged(p: &Pad) -> bool {
    matches!(
        p.stack,
        PadStack::Through {
            remove_unused_inner: true,
            ..
        }
    )
}

/// Pads whose copper is dropped on copper layer `i` (empty for outer and plane layers and when no pad is flagged).
pub fn removed_on_layer(board: &Board, i: u8) -> HashSet<PadId> {
    let n = board.copper_count();
    let mut out = HashSet::new();
    if i == 0 || i + 1 >= n || board.stackup().copper_kind(i) == Some(tr_model::CopperKind::Plane) {
        return out;
    }
    let cand: Vec<&Pad> = board
        .pads()
        .iter()
        .filter(|p| flagged(p) && p.shape_on(i, n).is_some())
        .collect();
    if cand.is_empty() {
        return out;
    }
    let items = layer_items(board, i);
    let mut grid: HashMap<(i64, i64), Vec<u32>> = HashMap::new();
    for (k, it) in items.iter().enumerate() {
        for c in cells(bbox(it)) {
            grid.entry(c).or_default().push(k as u32);
        }
    }
    let mut seen = vec![u32::MAX; items.len()];
    for (pi, p) in cand.iter().enumerate() {
        let Some((core, r)) = pad_item(p, p.shape_on(i, n).expect("filtered")) else {
            continue;
        };
        let me = Item {
            core,
            r,
            net: p.net,
        };
        let mut hit = false;
        'cells: for c in cells(bbox(&me)) {
            for &k in grid.get(&c).map(Vec::as_slice).unwrap_or(&[]) {
                if seen[k as usize] == pi as u32 {
                    continue;
                }
                seen[k as usize] = pi as u32;
                let it = &items[k as usize];
                if it.net == me.net && core_dist(&me.core, &it.core) <= me.r + it.r + TOUCH_EPS {
                    hit = true;
                    break 'cells;
                }
            }
        }
        if !hit {
            out.insert(p.id);
        }
    }
    out
}

/// ODB++ only (oracle R20261103T2107, RefEDA's own ODB++ export vs its Gerber of the same board): on an inner signal
/// layer RefEDA's ODB++ leaves out EVERY through-pad and via land that touches no copper of the same net on that layer
/// (tracks, arcs, fills, copper regions, pour fills – other pads and vias do not count), whatever the pad's
/// "remove unused" flag; its Gerber keeps them. Returns the flash positions (pad centre + shape offset, via centre)
/// that are left out, as (position, is a via). Empty for outer and plane layers.
pub fn odb_unconnected_on_layer(board: &Board, i: u8) -> HashSet<(Pt, bool)> {
    let n = board.copper_count();
    let mut out = HashSet::new();
    if i == 0 || i + 1 >= n || board.stackup().copper_kind(i) == Some(tr_model::CopperKind::Plane) {
        return out;
    }
    let mut items = layer_items(board, i);
    items.retain(|it| !matches!(it.core, Core::Point(_)));
    let mut grid: HashMap<(i64, i64), Vec<u32>> = HashMap::new();
    for (k, it) in items.iter().enumerate() {
        for c in cells(bbox(it)) {
            grid.entry(c).or_default().push(k as u32);
        }
    }
    let touches = |me: &Item| -> bool {
        for c in cells(bbox(me)) {
            for &k in grid.get(&c).map(Vec::as_slice).unwrap_or(&[]) {
                let it = &items[k as usize];
                if it.net == me.net && core_dist(&me.core, &it.core) <= me.r + it.r + TOUCH_EPS {
                    return true;
                }
            }
        }
        false
    };
    for p in board.pads().iter() {
        if !matches!(p.stack, PadStack::Through { .. }) {
            continue;
        }
        let Some(shape) = p.shape_on(i, n) else {
            continue;
        };
        let Some((core, r)) = pad_item(p, shape) else {
            continue;
        };
        if !touches(&Item {
            core,
            r,
            net: p.net,
        }) {
            out.insert((
                pt(p.position) + pad_geom(shape, p.rotation, 0).offset,
                false,
            ));
        }
    }
    for v in board.vias().iter() {
        let Some(d) = v.diameter_on(i) else {
            continue;
        };
        let me = Item {
            core: Core::Point(fp(pt(v.position))),
            r: nm(d) as f64 / 2.0,
            net: v.net,
        };
        if !touches(&me) {
            out.insert((pt(v.position), true));
        }
    }
    out
}

#[cfg(test)]
mod t {
    use super::*;

    #[test]
    fn distances() {
        let sq = Core::Poly(vec![vec![
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 10.0),
            (0.0, 10.0),
        ]]);
        assert_eq!(core_dist(&sq, &Core::Point((5.0, 5.0))), 0.0);
        assert!((core_dist(&sq, &Core::Point((13.0, 14.0))) - 5.0).abs() < 1e-9);
        assert_eq!(core_dist(&sq, &Core::Seg((-5.0, 5.0), (15.0, 5.0))), 0.0);
        assert!(
            (core_dist(
                &Core::Seg((0.0, 0.0), (10.0, 0.0)),
                &Core::Seg((5.0, 3.0), (5.0, 9.0))
            ) - 3.0)
                .abs()
                < 1e-9
        );
        // inside a hole: not inside the shape
        let ring = Core::Poly(vec![
            vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)],
            vec![(3.0, 3.0), (7.0, 3.0), (7.0, 7.0), (3.0, 7.0)],
        ]);
        assert!((core_dist(&ring, &Core::Point((5.0, 5.0))) - 2.0).abs() < 1e-9);
    }
}
