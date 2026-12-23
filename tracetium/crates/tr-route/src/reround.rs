//! Re-rounding of shoved arcs.
//!
//! Imported arcs are movable chord polylines (see [`crate::model`]); a shove replaces such a
//! chain by a new polyline (ends fixed). [`reround_arcs`] turns that polyline back into arcs:
//! runs of the polyline that are still the arc's own chords become a sub-arc of the original
//! circle, every other interior corner gets a tangent arc of the original radius (½, ¼ as
//! fall-backs, or stays sharp), each one checked against the final board state. The result is a
//! transaction whose `arcs` the export ([`crate::model::to_model_edit`]) emits as tr-model arcs
//! at the arc's own width.

use std::collections::{BTreeMap, BTreeSet};

use crate::geom::{Coord, Pt};
use crate::item::{ClearanceProvider, Item, LayerId, NetId, Shape};
use crate::line::{round_corner, ArcCorner};
use crate::model::arc_tolerance;
use crate::router::{NewArc, Transaction};
use crate::shove::Overlay;
use crate::world::World;

/// Signature of a chord item: (net, layer, width).
type Sig = (NetId, LayerId, Coord);

/// One original arc (its removed chord items): circle and vertex set.
struct OrigArc {
    center: (f64, f64),
    radius: f64,
    /// Original chords (endpoint pairs, smaller first).
    chords: BTreeSet<((Coord, Coord), (Coord, Coord))>,
}

/// Direction-free key of a chord (endpoint pairs, smaller first).
pub type ChordKey = ((Coord, Coord), (Coord, Coord));

/// The [`ChordKey`] of the segment `a`–`b`.
pub fn chord_key(a: Pt, b: Pt) -> ChordKey {
    let (a, b) = ((a.x, a.y), (b.x, b.y));
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

fn track(it: &Item) -> Option<(Pt, Pt, Coord, LayerId)> {
    match it.shape {
        Shape::Track { a, b, width, layer } => Some((a, b, width, layer)),
        _ => None,
    }
}

/// Order unordered segments into maximal polylines (a vertex of degree ≠ 2 ends a polyline).
/// Returns (polyline, indices of the segments in path order). Deterministic: starts from the
/// smallest end vertex.
fn polylines(segs: &[(Pt, Pt)]) -> Vec<(Vec<Pt>, Vec<usize>)> {
    let key = |p: Pt| (p.x, p.y);
    let mut at: BTreeMap<(Coord, Coord), Vec<usize>> = BTreeMap::new();
    for (i, (a, b)) in segs.iter().enumerate() {
        at.entry(key(*a)).or_default().push(i);
        at.entry(key(*b)).or_default().push(i);
    }
    let mut used = vec![false; segs.len()];
    let mut out = Vec::new();
    // ends first (degree ≠ 2), then closed loops
    let starts: Vec<(Coord, Coord)> = at
        .iter()
        .filter(|(_, v)| v.len() != 2)
        .map(|(k, _)| *k)
        .chain(at.keys().copied())
        .collect();
    for s in starts {
        while let Some(&first) = at[&s].iter().find(|i| !used[**i]) {
            let mut cur = Pt::new(s.0, s.1);
            let mut path = vec![cur];
            let mut idx = Vec::new();
            let mut next = Some(first);
            while let Some(i) = next {
                used[i] = true;
                idx.push(i);
                let (a, b) = segs[i];
                cur = if key(a) == key(cur) { b } else { a };
                path.push(cur);
                let here = &at[&key(cur)];
                next = if here.len() == 2 {
                    here.iter().copied().find(|j| !used[*j])
                } else {
                    None
                };
            }
            out.push((path, idx));
        }
    }
    out
}

/// Radius of the circle through three points (`None` if collinear).
pub fn circumradius(a: Pt, b: Pt, c: Pt) -> Option<f64> {
    circumcircle(a, b, c).map(|(_, r)| r)
}

/// Centre and radius of the circle through three points (`None` if collinear).
pub fn circumcircle_of(a: Pt, b: Pt, c: Pt) -> Option<((f64, f64), f64)> {
    circumcircle(a, b, c)
}

/// Circle through three points (`None` if collinear).
fn circumcircle(a: Pt, b: Pt, c: Pt) -> Option<((f64, f64), f64)> {
    let (ax, ay) = (a.x as f64, a.y as f64);
    let (bx, by) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let (cx, cy) = ((c.x - a.x) as f64, (c.y - a.y) as f64);
    let d = 2.0 * (bx * cy - by * cx);
    if d.abs() < 1e-9 {
        return None;
    }
    let (b2, c2) = (bx * bx + by * by, cx * cx + cy * cy);
    let ux = (cy * b2 - by * c2) / d;
    let uy = (bx * c2 - cx * b2) / d;
    Some(((ax + ux, ay + uy), ux.hypot(uy)))
}

/// Signed turn at vertex `k` of `p` (radians, CCW positive).
fn turn(p: &[Pt], k: usize) -> f64 {
    let (a, b, c) = (p[k - 1], p[k], p[k + 1]);
    let (ux, uy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let (vx, vy) = ((c.x - b.x) as f64, (c.y - b.y) as f64);
    (ux * vy - uy * vx).atan2(ux * vx + uy * vy)
}

/// Merge the corners `s..=k` (s < k, maximal backwards from `k`, same turn direction, not
/// `blocked`, total turn < 170°) into one tangent arc on the intersection of the run's outer
/// legs. Radius from the mean distance of the run's end vertices to that virtual corner (±25 %
/// tried, then smaller: a smaller arc stays nearer the virtual corner, away from the pusher
/// the run wraps). When no radius is clean, shorter runs ending at `k` (halved down to two
/// corners). Returns (s, new path, arc) for the first clean candidate.
fn merge_run(
    cur: &[Pt],
    k: usize,
    blocked: &dyn Fn(usize) -> bool,
    tol: Coord,
    clean: &dyn Fn(&[Pt]) -> bool,
) -> Option<(usize, Vec<Pt>, ArcCorner)> {
    let tk = turn(cur, k);
    if tk.abs() < 1e-9 {
        return None;
    }
    let mut s = k;
    let mut total = tk;
    while s > 1 && !blocked(s - 1) {
        let t = turn(cur, s - 1);
        if t * tk <= 0.0 || (total + t).abs() >= 170f64.to_radians() {
            break;
        }
        total += t;
        s -= 1;
    }
    let mut len = k - s; // corners in the run - 1
    while len >= 1 {
        let s = k - len;
        let total: f64 = (s..=k).map(|c| turn(cur, c)).sum();
        if let Some(r) = merge_exact(cur, s, k, total, tol, clean) {
            return Some(r);
        }
        len /= 2;
    }
    None
}

/// One arc for the corners `s..=k` (see [`merge_run`]).
fn merge_exact(
    cur: &[Pt],
    s: usize,
    k: usize,
    total: f64,
    tol: Coord,
    clean: &dyn Fn(&[Pt]) -> bool,
) -> Option<(usize, Vec<Pt>, ArcCorner)> {
    // virtual corner: incoming line cur[s-1] → cur[s], outgoing line cur[k] → cur[k+1]
    let (p0, p1, q0, q1) = (cur[s - 1], cur[s], cur[k], cur[k + 1]);
    let (ux, uy) = ((p1.x - p0.x) as f64, (p1.y - p0.y) as f64);
    let (vx, vy) = ((q1.x - q0.x) as f64, (q1.y - q0.y) as f64);
    let den = ux * vy - uy * vx;
    if den.abs() < 1e-9 {
        return None;
    }
    let (wx, wy) = ((q0.x - p0.x) as f64, (q0.y - p0.y) as f64);
    let t = (wx * vy - wy * vx) / den; // along the incoming leg from p0
    let u = (wx * uy - wy * ux) / den; // along the outgoing leg from q0 (negative = before q0)
    if t <= 0.0 || u >= 1.0 {
        return None;
    }
    let v = Pt::new(
        (p0.x as f64 + ux * t).round() as Coord,
        (p0.y as f64 + uy * t).round() as Coord,
    );
    let mut cand = cur[..s].to_vec();
    cand.push(v);
    cand.extend_from_slice(&cur[k + 1..]);
    let d = |a: Pt, b: Pt| ((a.x - b.x) as f64).hypot((a.y - b.y) as f64);
    let te = (d(v, p1) + d(v, q0)) / 2.0;
    let r_est = te / (total.abs() / 2.0).tan();
    for f in [1.0, 0.8, 1.25, 0.6, 0.45] {
        let r = (r_est * f).round() as Coord;
        if let Some((p, a)) = round_corner(&cand, s, r, tol) {
            if clean(&p) {
                return Some((s, p, a));
            }
        }
    }
    None
}

/// Rebuild arcs in the moved chord polylines of imported arcs (see the module docs). `world`
/// is the world the transaction was made on; `cp` the clearance rules of the router. Items
/// that are not moved arc chords and the transaction's own `arcs` are kept unchanged;
/// idempotent (a chord polyline that already carries an arc of `tx.arcs` is left alone).
pub fn reround_arcs(tx: &Transaction, world: &World, cp: &dyn ClearanceProvider) -> Transaction {
    // removed chord items of imported arcs, grouped by their arc
    let mut groups: BTreeMap<tr_model::ObjectId, (Sig, Vec<(Pt, Pt)>)> = BTreeMap::new();
    for id in &tx.removed {
        let (Some(it), Some(o)) = (world.get(*id), world.origin(*id)) else {
            continue;
        };
        if o.0 == *id {
            continue;
        }
        let Some((a, b, width, layer)) = track(it) else {
            continue;
        };
        groups
            .entry(o)
            .or_insert(((it.net, layer, width), Vec::new()))
            .1
            .push((a, b));
    }
    if groups.is_empty() {
        return tx.clone();
    }
    let mut origs: BTreeMap<Sig, Vec<OrigArc>> = BTreeMap::new();
    for (sig, segs) in groups.values() {
        for (path, _) in polylines(segs) {
            if path.len() < 3 {
                continue; // a single chord: nothing to fit
            }
            let Some((center, radius)) =
                circumcircle(path[0], path[path.len() / 2], *path.last().unwrap())
            else {
                continue;
            };
            origs.entry(*sig).or_default().push(OrigArc {
                center,
                radius,
                chords: path.windows(2).map(|w| chord_key(w[0], w[1])).collect(),
            });
        }
    }
    // new items with a chord signature (moved arc chains), per signature
    let all: Vec<(bool, usize, &Item)> = tx
        .added
        .iter()
        .enumerate()
        .map(|(i, it)| (true, i, it))
        .chain(tx.modified.iter().enumerate().map(|(i, it)| (false, i, it)))
        .collect();
    let mut cand: BTreeMap<Sig, Vec<usize>> = BTreeMap::new();
    for (k, (_, _, it)) in all.iter().enumerate() {
        if let Some((_, _, width, layer)) = track(it) {
            let sig = (it.net, layer, width);
            if origs.contains_key(&sig) {
                cand.entry(sig).or_default().push(k);
            }
        }
    }
    if cand.is_empty() {
        return tx.clone();
    }
    // final board state; each candidate chain is swapped for its re-rounded version in turn
    let mut ov = Overlay::new(world);
    let mut ov_id: BTreeMap<usize, crate::item::ItemId> = BTreeMap::new();
    for id in &tx.removed {
        ov.remove(*id);
    }
    // copper of the transaction's own arcs is exported as true arcs (bulging ≤ tol outside
    // the chords, imported widened): seen fatter here, like the router's head check
    let arc_sigs: BTreeSet<Sig> = tx.arcs.iter().map(|a| (a.net, a.layer, a.width)).collect();
    let grow = 2 * arc_tolerance();
    for (k, (_, _, it)) in all.iter().enumerate() {
        let mut it = (*it).clone();
        if let Shape::Track { width, layer, .. } = &mut it.shape {
            if arc_sigs.contains(&(it.net, *layer, *width)) {
                *width += grow;
            }
        }
        ov_id.insert(k, ov.add(it));
    }
    let tol = arc_tolerance();
    let mut drop: BTreeSet<usize> = BTreeSet::new();
    let mut new_added: Vec<Item> = Vec::new();
    let mut new_arcs: Vec<NewArc> = Vec::new();
    for (sig, ks) in &cand {
        let (net, layer, width) = *sig;
        let arcs_of_sig = &origs[sig];
        let segs: Vec<(Pt, Pt)> = ks
            .iter()
            .map(|k| {
                let (a, b, _, _) = track(all[*k].2).unwrap();
                (a, b)
            })
            .collect();
        let seg_item = |a: Pt, b: Pt| Item {
            id: 0,
            net,
            shape: Shape::Track { a, b, width, layer },
            locked: false,
        };
        for (path, idx) in polylines(&segs) {
            // already re-rounded (an arc of this signature starts on it): keep as it is
            let done = tx.arcs.iter().any(|na| {
                (na.net, na.layer, na.width) == *sig
                    && path.iter().any(|p| *p == na.arc.start || *p == na.arc.end)
            });
            if done {
                continue;
            }
            for q in &idx {
                ov.remove(ov_id[&ks[*q]]);
            }
            // which original arc a segment is a chord of (unmoved arc pieces)
            let owner = |a: Pt, b: Pt| {
                let k = chord_key(a, b);
                arcs_of_sig.iter().position(|o| o.chords.contains(&k))
            };
            // kept runs: maximal index ranges [i, j] (j ≥ i + 2) whose segments are all original
            // chords of one arc – they become sub-arcs of that circle
            let n = path.len();
            let mut kept: Vec<(usize, usize, usize)> = Vec::new();
            let mut i = 0;
            while i + 1 < n {
                let Some(o) = owner(path[i], path[i + 1]) else {
                    i += 1;
                    continue;
                };
                let mut j = i + 1;
                while j + 1 < n && owner(path[j], path[j + 1]) == Some(o) {
                    j += 1;
                }
                if j >= i + 2 {
                    kept.push((i, j, o));
                }
                i = j;
            }
            let in_kept = |v: usize| kept.iter().any(|&(i, j, _)| v > i && v < j);
            // tangent arcs at the other interior corners, from the end backwards
            let mut cur = path.clone();
            let mut corner_arcs: Vec<ArcCorner> = Vec::new();
            let r0 = arcs_of_sig
                .iter()
                .map(|o| o.radius)
                .fold(0.0_f64, f64::max)
                .round() as Coord;
            let clean = |p: &[Pt], ov: &Overlay, ob: Option<&Item>| {
                p.windows(2).all(|w| {
                    let it = seg_item(w[0], w[1]);
                    match ob {
                        None => !ov.any_collision(&it, cp),
                        Some(o) => crate::world::Obstacles::colliding(ov, &it, cp)
                            .into_iter()
                            .all(|id| {
                                id == o.id
                                    && it.gap_to(o) >= (cp.clearance(&it, o) - tol) as f64 - 2.0
                            }),
                    }
                })
            };
            let blocked = |k: usize| in_kept(k) || kept.iter().any(|&(i, j, _)| k == i || k == j);
            let mut k = n.saturating_sub(2);
            while k >= 1 {
                if blocked(k) {
                    k -= 1;
                    continue;
                }
                // a run of corners turning the same way (a victim wrapped round a curved
                // pusher): one arc on the virtual corner of its outer legs
                if let Some((s, p, a)) = merge_run(&cur, k, &blocked, tol, &|p| clean(p, &ov, None))
                {
                    crate::prof::count("rr.merged", (k - s + 1) as f64);
                    cur = p;
                    corner_arcs.push(a);
                    k = s.saturating_sub(1);
                    continue;
                }
                crate::prof::count("rr.single", 1.0);
                if k >= 2 && !blocked(k - 1) && turn(&cur, k) * turn(&cur, k - 1) > 0.0 {
                    crate::prof::count("rr.run_failed", 1.0);
                }
                let mut rounded = false;
                for r in [r0, r0 / 2, r0 / 4] {
                    if let Some((p, a)) = round_corner(&cur, k, r, tol) {
                        if clean(&p, &ov, None) {
                            cur = p;
                            corner_arcs.push(a);
                            rounded = true;
                            break;
                        }
                    }
                }
                // run 90 (arc-board session seed 4535): a corner next to a leg shorter than the
                // chord tolerance (a shove's sub-micron jog) takes no arc (half the leg is the
                // tangent length) – the vertex is dropped when the straightened path is clean
                if !rounded && cur.len() > 2 && k + 1 < cur.len() {
                    let short =
                        |a: Pt, b: Pt| ((b.x - a.x) as f64).hypot((b.y - a.y) as f64) < tol as f64;
                    if short(cur[k - 1], cur[k]) || short(cur[k], cur[k + 1]) {
                        let p: Vec<Pt> = cur[..k].iter().chain(&cur[k + 1..]).copied().collect();
                        if clean(&p, &ov, None) {
                            crate::prof::count("rr.jog_dropped", 1.0);
                            cur = p;
                        }
                    }
                }
                k -= 1;
            }
            corner_arcs.reverse();
            crate::prof::count("rr.kept", kept.len() as f64);
            for &(i, j, o) in &kept {
                let oa = &arcs_of_sig[o];
                let (s, m, e) = (path[i], path[(i + j) / 2], path[j]);
                let cross = (m.x - s.x) as f64 * (e.y - m.y) as f64
                    - (m.y - s.y) as f64 * (e.x - m.x) as f64;
                new_arcs.push(NewArc {
                    arc: ArcCorner {
                        center: Pt::new(oa.center.0.round() as Coord, oa.center.1.round() as Coord),
                        radius: oa.radius.round() as Coord,
                        start: s,
                        end: e,
                        ccw: cross > 0.0,
                    },
                    layer,
                    width,
                    net,
                });
            }
            for a in corner_arcs {
                new_arcs.push(NewArc {
                    arc: a,
                    layer,
                    width,
                    net,
                });
            }
            for w in cur.windows(2) {
                let it = seg_item(w[0], w[1]);
                ov.add(it.clone());
                new_added.push(it);
            }
            drop.extend(idx.iter().map(|q| ks[*q]));
        }
    }
    let mut out = Transaction {
        added: Vec::new(),
        removed: tx.removed.clone(),
        modified: Vec::new(),
        arcs: tx.arcs.clone(),
    };
    for (k, (is_added, _, it)) in all.iter().enumerate() {
        if drop.contains(&k) {
            continue;
        }
        if *is_added {
            out.added.push((*it).clone());
        } else {
            out.modified.push((*it).clone());
        }
    }
    out.added.extend(new_added);
    out.arcs.extend(new_arcs);
    out
}

/// Vertex Action Smooth of a corner drag (Q-125, "insert arcs"): tangent arcs at the interior
/// corners of the new polylines of `nets` in `tx` (the dragged chain as the drag re-shaped it).
/// Each corner tries `radius`, ½, ¼ (limited to the legs by [`round_corner`]) and keeps the first
/// one whose chords are clean against the final board state; a corner that fits none stays sharp.
/// Polylines of other nets (shoved copper) and polylines that already carry an arc of `tx.arcs`
/// are left as they are. The arcs go to `arcs` (their chords to `added`), like [`reround_arcs`].
pub fn smooth_corners(
    tx: &Transaction,
    world: &World,
    cp: &dyn ClearanceProvider,
    nets: &[NetId],
    radius: Coord,
) -> Transaction {
    if radius <= 0 {
        return tx.clone();
    }
    smooth_by(tx, world, cp, &|n| nets.contains(&n), &|_, _, _, _| {
        [radius, radius / 2, radius / 4]
            .into_iter()
            .map(|r| (r, Vec::new()))
            .collect()
    })
}

/// Hugging Style of a drag (Q-129, Shift+Space while sliding): the interior corners of every new polyline of `tx`
/// (the dragged copper and the copper it pushed). `rounded` = Rounded: each corner gets a tangent arc of twice its
/// width (one width, ½ width as fall-backs). Otherwise Mixed: only a corner that wraps a ROUND obstacle – a via, the
/// round end of a track or of a round / oval pad, a rounded corner of a rounded-rectangle pad – gets an arc, centred
/// on that obstacle (radius = the corner legs' distance from its centre); corners at straight obstacle edges stay
/// 45°. Every arc is checked against the final board state; a corner that fits none stays sharp; polylines that
/// already carry an arc of `tx.arcs` are left as they are.
pub fn hug_corners(
    tx: &Transaction,
    world: &World,
    cp: &dyn ClearanceProvider,
    rounded: bool,
) -> Transaction {
    if rounded {
        return smooth_by(tx, world, cp, &|_| true, &|_, _, _, it| match it.shape {
            Shape::Track { width, .. } => [width.saturating_mul(2), width, width / 2]
                .into_iter()
                .map(|r| (r, Vec::new()))
                .collect(),
            _ => Vec::new(),
        });
    }
    smooth_by(tx, world, cp, &|_| true, &|ov, path, k, it| {
        wrap_radius(ov, cp, path, k, it)
            .map(|(r, obs)| {
                [r, r * 19 / 20, r * 17 / 20]
                    .into_iter()
                    .map(|q| (q, obs.clone()))
                    .collect()
            })
            .unwrap_or_default()
    })
}

/// Round features of an obstacle on `layer`: (centre, radius) of every circular piece of its outline.
fn round_features(o: &Item, layer: LayerId) -> Vec<((f64, f64), f64)> {
    if !o.on_layer(layer) {
        return Vec::new();
    }
    let f = |p: Pt| (p.x as f64, p.y as f64);
    match &o.shape {
        Shape::Via { p, diameter, .. } => vec![(f(*p), *diameter as f64 / 2.0)],
        Shape::Track { a, b, width, .. } => {
            let r = *width as f64 / 2.0;
            if a == b {
                vec![(f(*a), r)]
            } else {
                vec![(f(*a), r), (f(*b), r)]
            }
        }
        Shape::Poly { pts, r, .. } if *r > 0 => pts.iter().map(|p| (f(*p), *r as f64)).collect(),
        Shape::Poly { .. } => Vec::new(),
    }
}

/// Mixed hugging: the radius of an arc at corner `k` of `path` (a polyline of segments like `seg`) centred on a
/// round obstacle feature that the corner wraps – the feature's centre lies inside the turn and both legs pass it
/// at its hug distance (feature radius + clearance + half width, up to a quarter width / 5 µm more); the radius is
/// the smaller of the two leg distances. The items returned are every obstacle with that round feature (R-Q-129:
/// the bend where two tracks of another net meet is the round end of both). None: no round obstacle is wrapped.
fn wrap_radius(
    ov: &Overlay,
    cp: &dyn ClearanceProvider,
    path: &[Pt],
    k: usize,
    seg: &Item,
) -> Option<(Coord, Vec<Item>)> {
    let Shape::Track { width, layer, .. } = seg.shape else {
        return None;
    };
    if k == 0 || k + 1 >= path.len() {
        return None;
    }
    let (p, v, n) = (path[k - 1], path[k], path[k + 1]);
    let fl = |q: Pt| (q.x as f64, q.y as f64);
    let (pf, vf, nf) = (fl(p), fl(v), fl(n));
    let (l1, l2) = (
        (vf.0 - pf.0).hypot(vf.1 - pf.1),
        (nf.0 - vf.0).hypot(nf.1 - vf.1),
    );
    if l1 < 1.0 || l2 < 1.0 {
        return None;
    }
    let u1 = ((vf.0 - pf.0) / l1, (vf.1 - pf.1) / l1);
    let u2 = ((nf.0 - vf.0) / l2, (nf.1 - vf.1) / l2);
    let turn = u1.0 * u2.1 - u1.1 * u2.0;
    if turn.abs() < 1e-6 {
        return None;
    }
    let um = tr_model::units::UNITS_PER_NM as f64 * 1000.0;
    let tol = (width as f64 / 4.0).max(5.0 * um);
    // candidates: everything of another net near the two legs
    let probe = |a: Pt, b: Pt| Item {
        id: 0,
        net: seg.net,
        shape: Shape::Track {
            a,
            b,
            width: width + 2 * (tol.ceil() as Coord) + 2,
            layer,
        },
        locked: false,
    };
    let found: std::cell::RefCell<Vec<Item>> = Default::default();
    for (a, b) in [(p, v), (v, n)] {
        crate::world::Obstacles::colliding_kept(ov, &probe(a, b), cp, &|o| {
            if o.net != seg.net {
                found.borrow_mut().push(o.clone());
            }
            false
        });
    }
    let found = found.into_inner();
    let mut best: Option<(f64, f64, (f64, f64), f64)> = None; // (badness, radius, feature centre, feature radius)
    for o in &found {
        let h0 = cp.clearance(seg, o) as f64 + width as f64 / 2.0;
        for (c, rad) in round_features(o, layer) {
            let h = rad + h0;
            let (w1, w2) = ((c.0 - pf.0, c.1 - pf.1), (c.0 - vf.0, c.1 - vf.1));
            let (x1, x2) = (u1.0 * w1.1 - u1.1 * w1.0, u2.0 * w2.1 - u2.1 * w2.0);
            // inside the turn, on both legs' inner side
            if x1 * turn <= 0.0 || x2 * turn <= 0.0 {
                continue;
            }
            let (d1, d2) = (x1.abs(), x2.abs());
            // the feature lies beside both legs (its foot points within the legs, give or take its hug distance)
            let (t1, t2) = (u1.0 * w1.0 + u1.1 * w1.1, u2.0 * w2.0 + u2.1 * w2.1);
            if t1 < -h || t1 > l1 + h || t2 < -h || t2 > l2 + h {
                continue;
            }
            let near = |d: f64| d >= h - 0.02 * h - um && d <= h + tol;
            if !(near(d1) && near(d2)) {
                continue;
            }
            let bad = (d1 - h).abs() + (d2 - h).abs();
            if best.is_none_or(|b| bad < b.0) {
                best = Some((bad, d1.min(d2), c, rad));
            }
        }
    }
    let (_, r, c, rad) = best?;
    let r = r.floor() as Coord;
    if r <= 0 {
        return None;
    }
    let same = |o: &&Item| {
        round_features(o, layer)
            .into_iter()
            .any(|(q, qr)| (q.0 - c.0).hypot(q.1 - c.1) <= 1.0 && (qr - rad).abs() <= 1.0)
    };
    Some((r, found.iter().filter(same).cloned().collect()))
}

/// Tangent arcs at the interior corners of the new polylines of `tx` whose net passes `keep_net`: corner `k` of a
/// polyline (its segments like the given template item) tries the radii `radii(board, path, k, template)` in order
/// (limited to the legs by [`round_corner`]) and keeps the first one whose chords are clean against the final board
/// state (`board` is that state without the polyline itself). A radius given with an obstacle (an arc centred on
/// that round obstacle, Mixed hugging) lets the chords come closer to that obstacle by the chord tolerance: the arc
/// itself bulges away from it by up to that much, so the copper keeps the clearance. Polylines that already carry an
/// arc of `tx.arcs` stay.
#[allow(clippy::type_complexity)]
fn smooth_by(
    tx: &Transaction,
    world: &World,
    cp: &dyn ClearanceProvider,
    keep_net: &dyn Fn(NetId) -> bool,
    radii: &dyn Fn(&Overlay, &[Pt], usize, &Item) -> Vec<(Coord, Vec<Item>)>,
) -> Transaction {
    let mut by_sig: BTreeMap<Sig, Vec<usize>> = BTreeMap::new();
    for (i, it) in tx.added.iter().enumerate() {
        if let Some((_, _, width, layer)) = track(it) {
            if keep_net(it.net) {
                by_sig.entry((it.net, layer, width)).or_default().push(i);
            }
        }
    }
    if by_sig.is_empty() {
        return tx.clone();
    }
    let mut ov = Overlay::new(world);
    for id in &tx.removed {
        ov.remove(*id);
    }
    let ov_id: Vec<crate::item::ItemId> = tx
        .added
        .iter()
        .chain(tx.modified.iter())
        .map(|it| ov.add(it.clone()))
        .collect();
    let tol = arc_tolerance();
    let mut drop: BTreeSet<usize> = BTreeSet::new();
    let mut new_added: Vec<Item> = Vec::new();
    let mut new_arcs: Vec<NewArc> = Vec::new();
    for (sig, ks) in &by_sig {
        let (net, layer, width) = *sig;
        let segs: Vec<(Pt, Pt)> = ks
            .iter()
            .map(|k| {
                let (a, b, _, _) = track(&tx.added[*k]).unwrap();
                (a, b)
            })
            .collect();
        let seg_item = |a: Pt, b: Pt| Item {
            id: 0,
            net,
            shape: Shape::Track { a, b, width, layer },
            locked: false,
        };
        for (path, idx) in polylines(&segs) {
            if path.len() < 3 {
                continue;
            }
            let has_arc = tx.arcs.iter().any(|na| {
                (na.net, na.layer, na.width) == *sig
                    && path.iter().any(|p| *p == na.arc.start || *p == na.arc.end)
            });
            if has_arc {
                continue;
            }
            for q in &idx {
                ov.remove(ov_id[ks[*q]]);
            }
            let tmpl = seg_item(path[0], path[1]);
            // R-Q-129: what the polyline already comes close to before any rounding (its least gap to each such
            // obstacle) – rounding may not make that worse by more than the chord tolerance
            let mut base_gap: BTreeMap<crate::item::ItemId, f64> = BTreeMap::new();
            for w in path.windows(2) {
                let it = seg_item(w[0], w[1]);
                for id in crate::world::Obstacles::colliding(&ov, &it, cp) {
                    if let Some(o) = crate::world::Obstacles::get(&ov, id) {
                        let g = it.gap_to(o);
                        let e = base_gap.entry(id).or_insert(g);
                        *e = e.min(g);
                    }
                }
            }
            // R-Q-129: the segments of `p` that rounding corner `k` of `cur` changed (the shortened legs and the
            // chords) are clean: no new collision, except with the obstacles the arc is centred on (`obs`, Mixed
            // hugging) – the arc bulges away from them by up to the chord tolerance, so its chords may come that
            // much closer. Segments of corners rounded before were checked when they were made, each against its
            // own obstacles.
            let clean = |p: &[Pt], cur: &[Pt], k: usize, ov: &Overlay, obs: &[Item]| {
                let tail = cur.len() - k - 1;
                let (from, to) = (k - 1, p.len().saturating_sub(tail));
                if to <= from || to >= p.len() {
                    return false;
                }
                p[from..=to].windows(2).all(|w| {
                    let it = seg_item(w[0], w[1]);
                    crate::world::Obstacles::colliding(ov, &it, cp)
                        .into_iter()
                        .all(|id| {
                            if let Some(o) = obs.iter().find(|o| o.id == id) {
                                return it.gap_to(o) >= (cp.clearance(&it, o) - tol) as f64 - 2.0;
                            }
                            match (base_gap.get(&id), crate::world::Obstacles::get(ov, id)) {
                                (Some(g), Some(o)) => it.gap_to(o) >= g - tol as f64 - 2.0,
                                _ => false,
                            }
                        })
                })
            };
            let mut cur = path.clone();
            let mut arcs: Vec<ArcCorner> = Vec::new();
            let mut k = cur.len() - 2;
            // the corner after this one got its arc, or needs none (no candidate radius: it stays sharp whatever
            // happens): the leg up to it is free
            let mut next_free = false;
            while k >= 1 {
                let mut done = false;
                let cands = radii(&ov, &cur, k, &tmpl);
                // R-Q-129: the corner before has no candidate radius (a 45° corner Mixed never rounds): this corner
                // may use the whole leg before it, so its arc does not shrink and move off its obstacle for a
                // corner that stays sharp anyway
                let prev_free =
                    k > 1 && !cands.is_empty() && radii(&ov, &cur, k - 1, &tmpl).is_empty();
                for (r, obs) in &cands {
                    if let Some((p, a)) =
                        crate::line::round_corner_free(&cur, k, *r, tol, prev_free, next_free)
                    {
                        if clean(&p, &cur, k, &ov, obs) {
                            cur = p;
                            arcs.push(a);
                            done = true;
                            break;
                        }
                    }
                }
                next_free = done || cands.is_empty();
                k -= 1;
            }
            if arcs.is_empty() {
                // nothing rounded: the original segments stay (back into the overlay)
                for q in &idx {
                    let (a, b) = segs[*q];
                    ov.add(seg_item(a, b));
                }
                continue;
            }
            arcs.reverse();
            new_arcs.extend(arcs.into_iter().map(|arc| NewArc {
                arc,
                layer,
                width,
                net,
            }));
            for w in cur.windows(2) {
                let it = seg_item(w[0], w[1]);
                ov.add(it.clone());
                new_added.push(it);
            }
            drop.extend(idx.iter().map(|q| ks[*q]));
        }
    }
    let mut out = Transaction {
        added: tx
            .added
            .iter()
            .enumerate()
            .filter(|(i, _)| !drop.contains(i))
            .map(|(_, it)| it.clone())
            .collect(),
        removed: tx.removed.clone(),
        modified: tx.modified.clone(),
        arcs: tx.arcs.clone(),
    };
    out.added.extend(new_added);
    out.arcs.extend(new_arcs);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polylines_orders_segments() {
        let p = |x, y| Pt::new(x, y);
        let segs = [(p(2, 0), p(1, 0)), (p(0, 0), p(1, 0)), (p(2, 0), p(3, 1))];
        let pl = polylines(&segs);
        assert_eq!(pl.len(), 1);
        assert_eq!(pl[0].0, vec![p(0, 0), p(1, 0), p(2, 0), p(3, 1)]);
        assert_eq!(pl[0].1, vec![1, 0, 2]);
    }

    #[test]
    fn merge_run_falls_back_to_shorter_runs() {
        // four left turns of 22.5° each (a victim wrapped round a curved pusher)
        let mut p = vec![Pt::new(0, 0)];
        let mut dir = 0.0_f64;
        let mut at = (0.0_f64, 0.0_f64);
        for _ in 0..5 {
            at = (at.0 + 1e6 * dir.cos(), at.1 + 1e6 * dir.sin());
            p.push(Pt::new(at.0.round() as Coord, at.1.round() as Coord));
            dir += 22.5_f64.to_radians();
        }
        at = (at.0 + 1e6 * dir.cos(), at.1 + 1e6 * dir.sin());
        p.push(Pt::new(at.0.round() as Coord, at.1.round() as Coord));
        let n = p.len();
        let k = n - 2;
        let free = |_: usize| false;
        // everything clean: one arc for the whole run
        let (s, _, _) = merge_run(&p, k, &free, 100, &|_| true).unwrap();
        assert_eq!(s, 1);
        // the long arc "cuts into the pusher" (rejected): a shorter run still merges
        let keeps_first = |q: &[Pt]| q.contains(&p[1]);
        let (s, q, _) = merge_run(&p, k, &free, 100, &keeps_first).unwrap();
        assert!(s > 1 && s < k, "s = {s}");
        assert!(q.contains(&p[1]));
        // nothing clean: no merge
        assert!(merge_run(&p, k, &free, 100, &|_| false).is_none());
    }

    #[test]
    fn circumcircle_of_square_corners() {
        let ((cx, cy), r) = circumcircle(Pt::new(10, 0), Pt::new(0, 10), Pt::new(-10, 0)).unwrap();
        assert!(cx.abs() < 1e-9 && cy.abs() < 1e-9 && (r - 10.0).abs() < 1e-9);
    }

    #[test]
    fn smooth_corners_puts_arcs_on_the_dragged_net_only() {
        use crate::item::{ClearanceProvider, Item, Shape};
        struct Cp;
        impl ClearanceProvider for Cp {
            fn clearance(&self, a: &Item, b: &Item) -> Coord {
                if a.net == b.net {
                    0
                } else {
                    UM * 100
                }
            }
            fn max_clearance(&self) -> Coord {
                UM * 100
            }
        }
        const UM: Coord = tr_model::units::UNITS_PER_UM;
        let p = |x: Coord, y: Coord| Pt::new(x * UM, y * UM);
        let (n1, n2) = (crate::item::NetId(1), crate::item::NetId(2));
        let seg = |net, a, b| Item {
            id: 0,
            net,
            shape: Shape::Track {
                a,
                b,
                width: 200 * UM,
                layer: 0,
            },
            locked: false,
        };
        let world = World::new(1000 * UM);
        let tx = Transaction {
            added: vec![
                seg(n1, p(0, 0), p(10_000, 0)),
                seg(n1, p(10_000, 0), p(20_000, 10_000)),
                seg(n1, p(20_000, 10_000), p(30_000, 10_000)),
                // shoved copper of another net keeps its corner
                seg(n2, p(0, 50_000), p(10_000, 50_000)),
                seg(n2, p(10_000, 50_000), p(20_000, 60_000)),
            ],
            ..Default::default()
        };
        let out = smooth_corners(&tx, &world, &Cp, &[n1], 2_000 * UM);
        assert_eq!(out.arcs.len(), 2, "both 45° corners of net 1");
        assert!(out
            .arcs
            .iter()
            .all(|a| a.net == n1 && a.arc.radius == 2_000 * UM));
        // the ends stay where they were
        let ends: Vec<Pt> = out
            .added
            .iter()
            .filter(|it| it.net == n1)
            .flat_map(|it| match it.shape {
                Shape::Track { a, b, .. } => vec![a, b],
                _ => vec![],
            })
            .collect();
        assert!(ends.contains(&p(0, 0)) && ends.contains(&p(30_000, 10_000)));
        assert!(!ends.contains(&p(10_000, 0)), "the sharp vertex is gone");
        assert_eq!(out.added.iter().filter(|it| it.net == n2).count(), 2);
        // idempotent: an arc already on the polyline leaves it alone
        let again = smooth_corners(&out, &world, &Cp, &[n1], 2_000 * UM);
        assert_eq!(again.arcs.len(), 2);
        // radius 0 = off
        assert_eq!(smooth_corners(&tx, &world, &Cp, &[n1], 0), tx);
    }
}
