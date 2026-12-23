//! Gloss and retrace of a differential pair whose two members are both given (DESIGN.md §3.104, Q-102).
//!
//! A pair is handled as its centre line: the centre ends are the midpoints of the members' fixed ends, a new centre
//! line is searched between them (the direct 45° shapes and a walk around with the pair's fat width) and the members
//! are the centre line offset by ± the member offset, joined to their fixed ends by a straight piece where the offset
//! end is not the fixed end. Retrace keeps the centre line (the pointwise midpoints of the members, which therefore
//! must have the same corner count – a zipped pair) and offsets it with the new width / gap.
//!
//! Staggered ends (Q-142, RefEDA Item 6g): when the members differ by more than one 45° bend-pair residue
//! (4·off·tan 22.5°), Gloss also tries the centre line with a 45° sideways jog in the middle and joins every member to its
//! fixed ends with a miter of 2·tan 22.5°·width plus a straight stub – only 45° corners, no hairpin, no arc, the gap kept.
//! When the stagger is larger than one end's pad offset can take (sample board: pads 1.6 mm apart, stagger 1.5 mm), the
//! centre line moved sideways as a whole is tried too, so both ends' offsets pull the same way – it wins only a lower
//! bucket than the jog shapes (not measured in RefEDA; UNVERIFIED there). A straight piece shorter than the miter is
//! replaced by one diagonal into the pad.
//! The result with the mismatch in the lowest residue bucket wins, then the shortest; it may be longer than before (as in
//! RefEDA: 60 → 16.568 mil there, 13.6 mil here), and a second Gloss keeps it.
//!
//! Pure and deterministic; the caller (`gloss::gloss_with` / `gloss::retrace_with`) hides the members' old copper.

use crate::diffpair::{offset_path, PairStyle, Without};
use crate::geom::{path_length, simplify, Coord, Pt, PtExt};
use crate::item::{ClearanceProvider, Item, NetId, Shape};
use crate::line::{shape, CornerMode};
use crate::walkaround::{walkaround, TrackStyle, WalkPolicy, WalkStatus};
use crate::world::Obstacles;

/// `b` oriented like `a` (reversed when that brings its ends nearer to `a`'s), or None when an end of the two paths is
/// more than 8 pitches from its counterpart – not two members of one coupled run. The members of a pair may fan out to
/// pads far wider apart than their pitch (Q-142, RefEDA Item 6g: pads 100 mil apart, far end staggered 60 mil, pitch
/// 20).
pub fn match_ends(a: &[Pt], b: &[Pt], pitch: Coord) -> Option<Vec<Pt>> {
    let (a0, a1) = (*a.first()?, *a.last()?);
    let (b0, b1) = (*b.first()?, *b.last()?);
    let lim = 8.0 * pitch as f64;
    let (same, rev) = ((a0.dist(b0), a1.dist(b1)), (a0.dist(b1), a1.dist(b0)));
    let ok = |d: (f64, f64)| d.0 <= lim && d.1 <= lim;
    if ok(same) && (!ok(rev) || same.0 + same.1 <= rev.0 + rev.1) {
        Some(b.to_vec())
    } else if ok(rev) {
        let mut r = b.to_vec();
        r.reverse();
        Some(r)
    } else {
        None
    }
}

fn mid(a: Pt, b: Pt) -> Pt {
    Pt::new((a.x + b.x).div_euclid(2), (a.y + b.y).div_euclid(2))
}

/// The two members of centre line `centre` at offset `off`, joined to the fixed ends `p` (first / last point of the
/// positive member) and `n`. Which side is positive follows the fixed start points.
pub fn members(centre: &[Pt], off: f64, p: (Pt, Pt), n: (Pt, Pt)) -> Option<(Vec<Pt>, Vec<Pt>)> {
    if centre.len() < 2 {
        return None;
    }
    let left = offset_path(centre, off);
    let right = offset_path(centre, -off);
    if left.len() < 2 || right.len() < 2 {
        return None;
    }
    let p_left =
        left[0].dist(p.0) + left.last()?.dist(p.1) <= left[0].dist(n.0) + left.last()?.dist(n.1);
    let (mut mp, mut mn) = if p_left { (left, right) } else { (right, left) };
    for (m, (s, e)) in [(&mut mp, p), (&mut mn, n)] {
        if m[0] != s {
            m.insert(0, s);
        }
        if *m.last().unwrap() != e {
            m.push(e);
        }
        simplify(m);
    }
    Some((mp, mn))
}

/// The gap the members must keep: the pair's gap, or less where the fixed ends themselves are closer (the joins to
/// them cannot be farther apart than the ends).
fn min_gap(st: &PairStyle, p: &[Pt], n: &[Pt]) -> f64 {
    let mut g = st.gap as f64;
    for (a, b) in [(p.first(), n.first()), (p.last(), n.last())] {
        if let (Some(a), Some(b)) = (a, b) {
            g = g.min(a.dist(*b) - st.width as f64);
        }
    }
    g
}

fn seg(net: NetId, a: Pt, b: Pt, width: Coord, layer: crate::item::LayerId) -> Item {
    Item {
        id: 0,
        net,
        shape: Shape::Track { a, b, width, layer },
        locked: false,
    }
}

/// Both members clean against `obs` (their old copper already hidden) and at least the pair's gap apart (the pair's
/// own gap, not the board's clearance between the two nets – a Differential Pairs Routing gap may be smaller).
pub fn members_fit(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &PairStyle,
    p: &[Pt],
    n: &[Pt],
) -> bool {
    let ip: Vec<Item> = p
        .windows(2)
        .filter(|w| w[0] != w[1])
        .map(|w| seg(st.net_p, w[0], w[1], st.width, st.layer))
        .collect();
    let inn: Vec<Item> = n
        .windows(2)
        .filter(|w| w[0] != w[1])
        .map(|w| seg(st.net_n, w[0], w[1], st.width, st.layer))
        .collect();
    !ip.is_empty()
        && !inn.is_empty()
        && ip.iter().chain(inn.iter()).all(|it| obs.is_clear(it, cp))
        && ip
            .iter()
            .all(|a| inn.iter().all(|b| a.gap_to(b) >= min_gap(st, p, n) - 2.0))
}

/// A Gloss result offered: (residue bucket, pair moved sideways, both members' length, members).
type Offer = (u32, bool, f64, Vec<Pt>, Vec<Pt>);

/// Gloss of a pair: the shortest clean pair of members between the fixed ends that is shorter (both members together)
/// than `before` by more than 1 µm. `p` / `n` are the members' present paths (`n` oriented like `p`).
#[allow(clippy::too_many_arguments)]
pub fn gloss_pair(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &PairStyle,
    p: &[Pt],
    n: &[Pt],
    strong: bool,
    max_walk_iterations: u32,
) -> Option<(Vec<Pt>, Vec<Pt>)> {
    let um = tr_model::units::UNITS_PER_NM as f64 * 1000.0;
    let (p0, p1) = (*p.first()?, *p.last()?);
    let (n0, n1) = (*n.first()?, *n.last()?);
    let (c0, c1) = (mid(p0, n0), mid(p1, n1));
    if c0 == c1 {
        return None;
    }
    let before = path_length(p) + path_length(n);
    let off = st.member_offset();
    let mut cands: Vec<Vec<Pt>> = Vec::new();
    for diagonal_first in [false, true] {
        let direct = shape(c0, c1, CornerMode::Mitred45 { diagonal_first });
        cands.push(direct.clone());
        if strong {
            let view = Without {
                inner: obs,
                nets: [st.net_p, st.net_n],
            };
            let style = TrackStyle {
                width: st.fat_width(),
                layer: st.layer,
                net: st.net_p,
            };
            let w = walkaround(
                &view,
                cp,
                &style,
                direct,
                WalkPolicy::Shortest,
                max_walk_iterations,
            );
            if w.status == WalkStatus::Done
                && w.path.first() == Some(&c0)
                && w.path.last() == Some(&c1)
            {
                cands.push(w.path);
            }
        }
    }
    // Q-142: the mismatch is counted in bend-pair residues (one 45° bend pair = the difference RefEDA leaves); a result
    // may be longer than before when it brings the mismatch into a lower bucket, never shorter at a worse one
    let residue = bend_pair_residue(off);
    let bucket = |a: &[Pt], b: &[Pt]| {
        (((path_length(a) - path_length(b)).abs() - um) / residue)
            .max(0.0)
            .floor() as u32
    };
    let before_bucket = bucket(p, n);
    // a pair moved sideways as a whole (not the shape measured in Item 6g) wins only a lower bucket, not a tie
    let mut best: Option<Offer> = None;
    let mut offer = |k: u32, moved: bool, l: f64, mp: Vec<Pt>, mn: Vec<Pt>| {
        if best
            .as_ref()
            .is_none_or(|b| (k, moved) < (b.0, b.1) || ((k, moved) == (b.0, b.1) && l < b.2 - um))
        {
            best = Some((k, moved, l, mp, mn));
        }
    };
    for c in cands {
        let Some((mp, mn)) = members(&c, off, (p0, p1), (n0, n1)) else {
            continue;
        };
        let (k, l) = (bucket(&mp, &mn), path_length(&mp) + path_length(&mn));
        if k <= before_bucket && l + um < before && members_fit(obs, cp, st, &mp, &mn) {
            offer(k, false, l, mp, mn);
        }
    }
    if before_bucket > 0 {
        for (mp, mn, moved) in mitred_candidates(st, (p0, p1), (n0, n1)) {
            let (k, l) = (bucket(&mp, &mn), path_length(&mp) + path_length(&mn));
            if (k < before_bucket || l + um < before) && members_fit(obs, cp, st, &mp, &mn) {
                offer(k, moved, l, mp, mn);
            }
        }
    }
    best.map(|(_, _, _, a, b)| (a, b))
}

/// The length difference one 45° bend pair leaves between the two members (inner / outer: 2·off·tan 22.5° each).
fn bend_pair_residue(off: f64) -> f64 {
    4.0 * off * (std::f64::consts::PI / 8.0).tan()
}

/// The shortest 45° miter segment: 2·tan 22.5°·width (RefEDA Item 6g: 8.284 mil at width 10).
fn miter_len(width: Coord) -> f64 {
    2.0 * (std::f64::consts::PI / 8.0).tan() * width as f64
}

/// Unit vector of `a`→`b` snapped to the nearest of the eight 45° directions.
fn octant(a: Pt, b: Pt) -> Option<(f64, f64)> {
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    if dx == 0.0 && dy == 0.0 {
        return None;
    }
    let k = (dy.atan2(dx) / (std::f64::consts::PI / 4.0)).round();
    let ang = k * std::f64::consts::PI / 4.0;
    Some((ang.cos(), ang.sin()))
}

fn at(p: Pt, d: (f64, f64), t: f64) -> Pt {
    Pt::new(
        (p.x as f64 + d.0 * t).round() as Coord,
        (p.y as f64 + d.1 * t).round() as Coord,
    )
}

/// Q-142 (RefEDA Item 6g): the 45° join of a member whose run ends at `e` going along `w` into its fixed end `f`. The
/// run is cut back by `t` and a miter of at least `miter` leaves it towards `f`, then a straight piece runs into `f`
/// (across the run – the pad stub – or along it, whichever is shorter). Returns (t, the points after the cut point,
/// ending at `f`).
fn end_join(e: Pt, w: (f64, f64), f: Pt, miter: f64) -> Option<(f64, Vec<Pt>)> {
    let nrm = (-w.1, w.0);
    let (dx, dy) = ((f.x - e.x) as f64, (f.y - e.y) as f64);
    let a0 = dx * w.0 + dy * w.1;
    let l = dx * nrm.0 + dy * nrm.1;
    let side = if l >= 0.0 { 1.0 } else { -1.0 };
    let la = l.abs();
    let dmin = miter / std::f64::consts::SQRT_2;
    if la < dmin - 1.0 {
        return None;
    }
    let diag = (w.0 + nrm.0 * side, w.1 + nrm.1 * side);
    let mut opts: Vec<(f64, f64, f64)> = Vec::new(); // (length, t, diagonal run d)
                                                     // stub across the run: diagonal d along, then straight |l| - d into f
                                                     // a straight piece shorter than the miter is not a 45° look (Item 6g) - then the other option, e.g. one diagonal
                                                     // straight into the pad (sample board: pair moved sideways, 0.1 mm pad stub)
    let short = |s: f64| s > 1.0 && s < miter - 2.0;
    let t_b = (dmin - a0).max(0.0);
    if a0 + t_b <= la + 1.0 && !short(la - (a0 + t_b)) {
        let d = a0 + t_b;
        opts.push((d * std::f64::consts::SQRT_2 + (la - d).max(0.0), t_b, d));
    }
    // straight along the run after a diagonal of |l|
    let t_a = (la - a0).max(0.0);
    if !short(a0 + t_a - la) {
        opts.push((
            la * std::f64::consts::SQRT_2 + (a0 + t_a - la).max(0.0),
            t_a,
            la,
        ));
    }
    let (_, t, d) = opts.into_iter().min_by(|x, y| x.0.total_cmp(&y.0))?;
    let cut = at(e, (-w.0, -w.1), t);
    let corner = at(cut, diag, d);
    let mut v = vec![corner, f];
    v.dedup();
    Some((t, v))
}

/// Both ends of member `m` (run polyline) cut back and joined at 45° to its fixed ends; None when a cut would eat more
/// than the end segment.
fn mitre_member(m: &[Pt], s: Pt, e: Pt, miter: f64) -> Option<Vec<Pt>> {
    let n = m.len();
    if n < 2 {
        return None;
    }
    let w1 = octant(m[n - 2], m[n - 1])?;
    let w0 = octant(m[1], m[0])?;
    let (t1, j1) = end_join(m[n - 1], w1, e, miter)?;
    let (t0, j0) = end_join(m[0], w0, s, miter)?;
    let (l0, l1) = (m[0].dist(m[1]), m[n - 2].dist(m[n - 1]));
    if (n == 2 && t0 + t1 >= l0) || (n > 2 && (t0 >= l0 || t1 >= l1)) {
        return None;
    }
    let mut v: Vec<Pt> = j0.into_iter().rev().collect();
    v.push(at(m[0], (-w0.0, -w0.1), t0));
    v.extend_from_slice(&m[1..n - 1]);
    v.push(at(m[n - 1], (-w1.0, -w1.1), t1));
    v.extend(j1);
    v.dedup();
    Some(v)
}

/// Every turn at most 45° and every segment at least `min_seg` long (the RoutingCorners 45-Degree look of Item 6g).
fn mitred_ok(m: &[Pt], min_seg: f64) -> bool {
    m.windows(2).all(|w| w[0].dist(w[1]) >= min_seg)
        && m.windows(3).all(|w| {
            let (ax, ay) = ((w[1].x - w[0].x) as f64, (w[1].y - w[0].y) as f64);
            let (bx, by) = ((w[2].x - w[1].x) as f64, (w[2].y - w[1].y) as f64);
            (ax * bx + ay * by) / (ax.hypot(ay) * bx.hypot(by))
                >= std::f64::consts::FRAC_1_SQRT_2 - 1e-6
        })
}

/// Q-142 candidates: the centre line between the end midpoints, shifted sideways at one end by a 45° jog in the
/// middle or moved sideways as a whole, offset to the two members, each joined to its fixed ends with RefEDA's 45° miters. The shift lets the
/// member with the nearer fixed end take the longer way round (RefEDA: the pair jogs so the total mismatch drops to
/// one bend-pair residue; no hairpin, no arcs, gap kept).
fn mitred_candidates(st: &PairStyle, p: (Pt, Pt), n: (Pt, Pt)) -> Vec<(Vec<Pt>, Vec<Pt>, bool)> {
    let (c0, c1) = (mid(p.0, n.0), mid(p.1, n.1));
    let Some(u) = octant(c0, c1) else {
        return Vec::new();
    };
    let v = (-u.1, u.0);
    let off = st.member_offset();
    let miter = miter_len(st.width);
    let stagger = p.1.dist(n.1).max(p.0.dist(n.0));
    let step = miter / 8.0;
    let kmax = ((2.0 * stagger) / step).ceil().min(400.0) as i64;
    let len = c0.dist(c1);
    let mut out = Vec::new();
    for k in -kmax..=kmax {
        let b = k as f64 * step;
        // 0: jog towards the far end's shift, 1: towards the start's, 2: the whole centre line moved sideways by `b`
        // (no jog) - both ends' pad offsets then pull the same way (sample board: pads 1.6 mm apart, stagger 1.5 mm)
        for mode in 0..3 {
            if k == 0 && mode > 0 {
                continue;
            }
            let centre = if k == 0 {
                vec![c0, c1]
            } else if mode == 2 {
                vec![at(c0, v, b), at(c1, v, b)]
            } else {
                let jog = b.abs();
                if jog > len / 2.0 {
                    continue;
                }
                let (s0, s1) = if mode == 0 { (0.0, b) } else { (b, 0.0) };
                let a0 = at(c0, v, s0);
                let a1 = at(c1, v, s1);
                let half = at(at(c0, u, len / 2.0 - jog / 2.0), v, s0);
                let z = at(at(half, u, jog), v, s1 - s0);
                vec![a0, half, z, a1]
            };
            let (left, right) = (offset_path(&centre, off), offset_path(&centre, -off));
            if left.len() < 2 || right.len() < 2 {
                continue;
            }
            let (mp, mn) = if left[0].dist(p.0) <= left[0].dist(n.0) {
                (left, right)
            } else {
                (right, left)
            };
            let (Some(mp), Some(mn)) = (
                mitre_member(&mp[..], p.0, p.1, miter),
                mitre_member(&mn[..], n.0, n.1, miter),
            ) else {
                continue;
            };
            if mitred_ok(&mp, miter - 2.0) && mitred_ok(&mn, miter - 2.0) {
                out.push((mp, mn, mode == 2));
            }
        }
    }
    out
}

/// Retrace of a pair: the centre line kept (pointwise midpoints – `p` and `n` must have the same number of points),
/// the members offset again for `st`'s width and gap. None when the members are not zipped or the result does not
/// fit.
pub fn retrace_pair(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &PairStyle,
    p: &[Pt],
    n: &[Pt],
) -> Option<(Vec<Pt>, Vec<Pt>)> {
    // corners that are no corners (a point within 10 nm of the line through its neighbours – file-grid snap) do not
    // count
    let (p, n) = (&straighten(p), &straighten(n));
    if p.len() != n.len() || p.len() < 2 {
        return None;
    }
    let mut centre: Vec<Pt> = p.iter().zip(n).map(|(a, b)| mid(*a, *b)).collect();
    simplify(&mut centre);
    let (p0, p1) = (p[0], *p.last()?);
    let (n0, n1) = (n[0], *n.last()?);
    let (mp, mn) = members(&centre, st.member_offset(), (p0, p1), (n0, n1))?;
    members_fit(obs, cp, st, &mp, &mn).then_some((mp, mn))
}

/// `path` without inner points closer than 10 nm to the segment between their neighbours.
fn straighten(path: &[Pt]) -> Vec<Pt> {
    let tol = 10.0 * tr_model::units::UNITS_PER_NM as f64;
    let mut v = path.to_vec();
    simplify(&mut v);
    let mut i = 1;
    while i + 1 < v.len() {
        let (a, b, c) = (v[i - 1], v[i], v[i + 1]);
        let (dx, dy) = ((c.x - a.x) as f64, (c.y - a.y) as f64);
        let l = dx.hypot(dy);
        let d = if l == 0.0 {
            a.dist(b)
        } else {
            (((b.x - a.x) as f64) * dy - ((b.y - a.y) as f64) * dx).abs() / l
        };
        if d < tol {
            v.remove(i);
        } else {
            i += 1;
        }
    }
    v
}
