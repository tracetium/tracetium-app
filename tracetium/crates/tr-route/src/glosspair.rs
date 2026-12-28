//! Gloss and retrace of a differential pair whose two members are both given (DESIGN.md §3.104, Q-102).
//!
//! A pair is handled as its centre line: the centre ends are the midpoints of the members' fixed ends, a new centre
//! line is searched between them (the direct 45° shapes and a walk around with the pair's fat width) and the members
//! are the centre line offset by ± the member offset. Retrace keeps the centre line (the pointwise midpoints of the
//! members, which therefore must have the same corner count – a zipped pair) and offsets it with the new width / gap.
//!
//! Every member is joined to its fixed ends at 45°: a miter of 2·tan 22.5°·width plus a straight stub, one diagonal into
//! the pad where the stub would be shorter than that, or straight in where the end already lies on the member's line. An
//! end nearer to that line than a full miter gets one short diagonal (our choice, not measured in RefEDA). A straight join
//! at any angle, as before Q-142, is only used where the pair had such tracks or turns above 45° already.
//!
//! Staggered ends (Q-142, RefEDA Item 6g): Gloss also tries the centre line with a 45° sideways jog in the middle – only
//! 45° corners, no hairpin, no arc, the gap kept. When the stagger is larger than one end's pad offset can take (sample
//! board: pads 1.6 mm apart, stagger 1.5 mm), the centre line moved sideways as a whole is tried too, so both ends'
//! offsets pull the same way – it wins only a lower bucket than the jog shapes (not measured in RefEDA; UNVERIFIED there).
//! The result with the mismatch in the lowest residue bucket wins, then the shortest; it may be longer than before (as in
//! RefEDA: 60 → 16.568 mil there, 13.6 mil here). A second Gloss tries the same candidates in the same order and so
//! keeps the result.
//!
//! Pure and deterministic; the caller (`gloss::gloss_with` / `gloss::retrace_with`) hides the members' old copper.

use crate::diffpair::{offset_path, PairStyle, Without};
use crate::geom::{path_length, simplify, Coord, Pt, PtExt};
use crate::gloss::{octilinear, OCT_TOL};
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

/// The best Gloss result so far.
struct Offer {
    /// Mismatch in bend-pair residues.
    bucket: u32,
    /// Tracks off 45°, turns above 45°.
    look: (bool, bool),
    /// The pair moved sideways as a whole.
    moved: bool,
    /// Both members together.
    length: f64,
    members: (Vec<Pt>, Vec<Pt>),
}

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
    // always the same way round: the walk around depends on its direction, and a second Gloss has to try the same
    // candidates as the first
    if (p1.x, p1.y) < (p0.x, p0.y) {
        let back = |m: &[Pt]| m.iter().rev().copied().collect::<Vec<Pt>>();
        let (p, n) = (back(p), back(n));
        let (p, n) = gloss_pair(obs, cp, st, &p, &n, strong, max_walk_iterations)?;
        return Some((back(&p), back(&n)));
    }
    let (n0, n1) = (*n.first()?, *n.last()?);
    let (c0, c1) = (mid(p0, n0), mid(p1, n1));
    if c0 == c1 {
        return None;
    }
    let before = path_length(p) + path_length(n);
    let off = st.member_offset();
    // Q-142: the mismatch is counted in bend-pair residues (one 45° bend pair = the difference RefEDA leaves); a result
    // may be longer than before when it brings the mismatch into a lower bucket, never shorter at a worse one
    let residue = bend_pair_residue(off);
    let bucket = |a: &[Pt], b: &[Pt]| {
        (((path_length(a) - path_length(b)).abs() - um) / residue)
            .max(0.0)
            .floor() as u32
    };
    let before_bucket = bucket(p, n);
    let looks = |a: &[Pt], b: &[Pt]| (off_45(a) || off_45(b), sharp(a) || sharp(b));
    let before_look = looks(p, n);
    // What improves on the present copper and what wins among the candidates follow ONE order – a lower bucket, then
    // the shorter pair – so a second Gloss finds nothing better than the first one's result. A pair moved sideways as a
    // whole (not the shape measured in Item 6g) needs a lower bucket. Tracks off 45° and turns above 45° only stay
    // possible where the pair had them already.
    let mut best: Option<Offer> = None;
    let mut offer = |moved: bool, mp: Vec<Pt>, mn: Vec<Pt>| {
        let (k, l, look) = (
            bucket(&mp, &mn),
            path_length(&mp) + path_length(&mn),
            looks(&mp, &mn),
        );
        let better = k < before_bucket || (k == before_bucket && !moved && l + um < before);
        if !better || (look.0 && !before_look.0) || (look.1 && !before_look.1) {
            return;
        }
        let key = (k, look, moved);
        // half the margin of `better`: rounding cannot turn a tie of this pass into an improvement of the next
        let wins = best.as_ref().is_none_or(|b| {
            key < (b.bucket, b.look, b.moved)
                || (key == (b.bucket, b.look, b.moved) && l < b.length - um / 2.0)
        });
        if wins && members_fit(obs, cp, st, &mp, &mn) {
            best = Some(Offer {
                bucket: k,
                look,
                moved,
                length: l,
                members: (mp, mn),
            });
        }
    };
    let ends = ((p0, p1), (n0, n1));
    for (mp, mn, moved) in mitred_candidates(st, ends.0, ends.1) {
        offer(moved, mp, mn);
    }
    let mut centres: Vec<Vec<Pt>> = [false, true]
        .map(|diagonal_first| shape(c0, c1, CornerMode::Mitred45 { diagonal_first }))
        .into();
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
        for direct in walk_starts(st, ends.0, ends.1) {
            let (a, b) = (direct[0], *direct.last()?);
            let w = walkaround(
                &view,
                cp,
                &style,
                direct,
                WalkPolicy::Shortest,
                max_walk_iterations,
            );
            if w.status == WalkStatus::Done
                && w.path.first() == Some(&a)
                && w.path.last() == Some(&b)
            {
                for c in [
                    w.path.clone(),
                    chamfered(&w.path, 1.0),
                    chamfered(&w.path, 0.5),
                ] {
                    if let Some((mp, mn)) = mitred_members(st, &c, ends.0, ends.1) {
                        offer(false, mp, mn);
                    }
                }
                if a == c0 && b == c1 {
                    centres.push(w.path);
                }
            }
        }
    }
    for c in centres {
        if let Some((mp, mn)) = members(&c, off, ends.0, ends.1) {
            offer(false, mp, mn);
        }
    }
    best.map(|b| b.members)
}

/// Has the path a track off the eight 45° directions?
fn off_45(m: &[Pt]) -> bool {
    m.windows(2).any(|w| !octilinear(w[0], w[1]))
}

/// Has the path a turn above 45°? Pieces shorter than 1 µm (grid snap) do not count.
fn sharp(m: &[Pt]) -> bool {
    let um = tr_model::units::UNITS_PER_NM as f64 * 1000.0;
    let legs: Vec<(f64, f64)> = m
        .windows(2)
        .filter(|w| w[0].dist(w[1]) >= um)
        .map(|w| ((w[1].x - w[0].x) as f64, (w[1].y - w[0].y) as f64))
        .collect();
    // 0.7: a hair above 45°, for legs a few nanometres off their direction
    legs.windows(2).any(|w| {
        let ((ax, ay), (bx, by)) = (w[0], w[1]);
        (ax * bx + ay * by) / (ax.hypot(ay) * bx.hypot(by)) < 0.7
    })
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
/// ending at `f`); a single point = no corner, the run goes straight into `f` and the cut point falls away.
fn end_join(e: Pt, w: (f64, f64), f: Pt, miter: f64) -> Option<(f64, Vec<Pt>)> {
    let nrm = (-w.1, w.0);
    let (dx, dy) = ((f.x - e.x) as f64, (f.y - e.y) as f64);
    let a0 = dx * w.0 + dy * w.1;
    let l = dx * nrm.0 + dy * nrm.1;
    let side = if l >= 0.0 { 1.0 } else { -1.0 };
    let la = l.abs();
    let dmin = miter / std::f64::consts::SQRT_2;
    if la <= OCT_TOL as f64 / 2.0 {
        // the run already ends on the line of `f` (the pair has its final spacing here): straight into it
        return Some(((-a0).max(0.0), vec![f]));
    }
    let diag = (w.0 + nrm.0 * side, w.1 + nrm.1 * side);
    if la < dmin - 1.0 {
        // too close to the line of `f` for a full miter: one short diagonal, then straight into `f`
        let t = (la - a0).max(0.0);
        return Some((t, vec![at(at(e, (-w.0, -w.1), t), diag, la), f]));
    }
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
    // (corner == f, one diagonal into the pad, stays two points: one point would mean "no corner")
    Some((t, vec![corner, f]))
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
    let (straight0, straight1) = (j0.len() == 1, j1.len() == 1);
    let mut v: Vec<Pt> = j0.into_iter().rev().collect();
    if !straight0 {
        v.push(at(m[0], (-w0.0, -w0.1), t0));
    }
    v.extend_from_slice(&m[1..n - 1]);
    if !straight1 {
        v.push(at(m[n - 1], (-w1.0, -w1.1), t1));
    }
    v.extend(j1);
    v.dedup();
    Some(v)
}

/// Every segment along a 45° direction, every turn at most 45° and every segment at least `min_seg` long (the
/// RoutingCorners 45-Degree look of Item 6g) – but for the pieces at an end that lies nearly on the member's line.
fn mitred_ok(m: &[Pt], min_seg: f64, near: (bool, bool)) -> bool {
    let k = m.len() - 1;
    m.windows(2).enumerate().all(|(i, w)| {
        let at_near_end = (near.0 && i < 2) || (near.1 && i + 2 >= k);
        (at_near_end || w[0].dist(w[1]) >= min_seg) && octilinear(w[0], w[1])
    }) && m.windows(3).all(|w| {
        let (ax, ay) = ((w[1].x - w[0].x) as f64, (w[1].y - w[0].y) as f64);
        let (bx, by) = ((w[2].x - w[1].x) as f64, (w[2].y - w[1].y) as f64);
        (ax * bx + ay * by) / (ax.hypot(ay) * bx.hypot(by))
            >= std::f64::consts::FRAC_1_SQRT_2 - 1e-6
    })
}

/// The members of centre line `centre`, each joined to its fixed ends with 45° miters; None when that is not possible.
fn mitred_members(
    st: &PairStyle,
    centre: &[Pt],
    p: (Pt, Pt),
    n: (Pt, Pt),
) -> Option<(Vec<Pt>, Vec<Pt>)> {
    let (off, miter) = (st.member_offset(), miter_len(st.width));
    let (left, right) = (offset_path(centre, off), offset_path(centre, -off));
    if left.len() < 2 || right.len() < 2 {
        return None;
    }
    let (mp, mn) = if left[0].dist(p.0) <= left[0].dist(n.0) {
        (left, right)
    } else {
        (right, left)
    };
    let join = |m: &[Pt], (s, e): (Pt, Pt)| {
        let k = m.len();
        let near = |a: Pt, b: Pt, f: Pt| {
            let u = octant(a, b)?;
            let across = (f.y - b.y) as f64 * u.0 - (f.x - b.x) as f64 * u.1;
            Some(across.abs() < miter / std::f64::consts::SQRT_2 - 1.0)
        };
        let near = (near(m[1], m[0], s)?, near(m[k - 2], m[k - 1], e)?);
        mitre_member(m, s, e, miter).filter(|m| mitred_ok(m, miter - 2.0, near))
    };
    Some((join(&mp, p)?, join(&mn, n)?))
}

/// The 45° centre lines between the end midpoints: the straight one, or both two-leg shapes when the midpoints are not
/// on a common 45° line.
fn base_centres(c0: Pt, c1: Pt) -> Vec<Vec<Pt>> {
    if octilinear(c0, c1) {
        return vec![vec![c0, c1]];
    }
    [false, true]
        .map(|diagonal_first| shape(c0, c1, CornerMode::Mitred45 { diagonal_first }))
        .into()
}

/// Left normals of the first and the last leg of `base`.
fn end_normals(base: &[Pt]) -> Option<((f64, f64), (f64, f64))> {
    let k = base.len();
    let (a, b) = (octant(base[0], base[1])?, octant(base[k - 2], base[k - 1])?);
    Some(((-a.1, a.0), (-b.1, b.0)))
}

/// How far a member lies beside its fixed end when the centre line starts at the midpoint of the ends `a` and `b`:
/// their distance across the run and the pair's differ by twice this.
fn end_excess(st: &PairStyle, a: Pt, b: Pt, normal: (f64, f64)) -> f64 {
    let across = ((a.x - b.x) as f64 * normal.0 + (a.y - b.y) as f64 * normal.1).abs();
    across / 2.0 - st.member_offset()
}

/// The centre line `base` with its start moved sideways by `s0` and its end by `s1`: a straight one gets a 45° jog in
/// the middle, a two-leg one keeps its shape.
fn shifted(base: &[Pt], s0: f64, s1: f64, diagonal_first: bool) -> Option<Vec<Pt>> {
    let (v0, v1) = end_normals(base)?;
    let (c0, c1) = (base[0], *base.last()?);
    let (a0, a1) = (at(c0, v0, s0), at(c1, v1, s1));
    if base.len() > 2 {
        return Some(shape(a0, a1, CornerMode::Mitred45 { diagonal_first }));
    }
    let jog = (s1 - s0).abs();
    if jog == 0.0 {
        return Some(vec![a0, a1]);
    }
    let len = c0.dist(c1);
    if jog > len / 2.0 {
        return None;
    }
    let u = octant(c0, c1)?;
    let half = at(at(c0, u, len / 2.0 - jog / 2.0), v0, s0);
    let z = at(at(half, u, jog), v0, s1 - s0);
    Some(vec![a0, half, z, a1])
}

/// Centre lines the walk around starts from: the direct ones, and where the ends are a little wider or narrower than
/// the pair – too little for a 45° miter – the ones moved so that one member runs straight into its end or both have
/// room for a miter.
fn walk_starts(st: &PairStyle, p: (Pt, Pt), n: (Pt, Pt)) -> Vec<Vec<Pt>> {
    let dmin = miter_len(st.width) / std::f64::consts::SQRT_2;
    let mut out = Vec::new();
    for (i, base) in base_centres(mid(p.0, n.0), mid(p.1, n.1))
        .iter()
        .enumerate()
    {
        let Some((v0, v1)) = end_normals(base) else {
            continue;
        };
        let moves = |x: f64| {
            if x.abs() <= OCT_TOL as f64 / 2.0 || x.abs() >= dmin {
                vec![0.0]
            } else {
                vec![0.0, x, -x, x.abs() + dmin, -x.abs() - dmin]
            }
        };
        for s0 in moves(end_excess(st, p.0, n.0, v0)) {
            for s1 in moves(end_excess(st, p.1, n.1, v1)) {
                out.extend(shifted(base, s0, s1, i == 1));
            }
        }
    }
    out
}

/// `path` with every right-angle corner replaced by a 45° piece – the walk around hugs an obstacle with right angles.
/// The piece takes the share `part` of the shorter leg, of half the leg where both its ends are such corners.
fn chamfered(path: &[Pt], part: f64) -> Vec<Pt> {
    let k = path.len();
    let right_angle = |i: usize| {
        i > 0 && i + 1 < k && {
            let (a, b, c) = (path[i - 1], path[i], path[i + 1]);
            let (ax, ay) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
            let (bx, by) = ((c.x - b.x) as f64, (c.y - b.y) as f64);
            (ax * bx + ay * by).abs() <= 1e-3 * ax.hypot(ay) * bx.hypot(by)
        }
    };
    let mut out = Vec::with_capacity(2 * k);
    for i in 0..k {
        if !right_angle(i) {
            out.push(path[i]);
            continue;
        }
        let room = |j: usize| path[i].dist(path[j]) / if right_angle(j) { 2.0 } else { 1.0 };
        let cut = part * room(i - 1).min(room(i + 1));
        for j in [i - 1, i + 1] {
            let share = cut / path[i].dist(path[j]);
            let part_of = |a: Coord, b: Coord| a + ((b - a) as f64 * share).round() as Coord;
            out.push(Pt::new(
                part_of(path[i].x, path[j].x),
                part_of(path[i].y, path[j].y),
            ));
        }
    }
    out.dedup();
    simplify(&mut out);
    out
}

/// Q-142 candidates: the centre line between the end midpoints (its two-leg 45° shapes when they are not on a common
/// 45° line), shifted sideways at one end by a 45° jog in the middle or moved sideways as a whole, offset to the two
/// members, each joined to its fixed ends with RefEDA's 45° miters. The shift lets the member with the nearer fixed end
/// take the longer way round (RefEDA: the pair jogs so the total mismatch drops to one bend-pair residue; no hairpin,
/// no arcs, gap kept). The third value: moved as a whole.
fn mitred_candidates(st: &PairStyle, p: (Pt, Pt), n: (Pt, Pt)) -> Vec<(Vec<Pt>, Vec<Pt>, bool)> {
    let (c0, c1) = (mid(p.0, n.0), mid(p.1, n.1));
    let stagger = p.1.dist(n.1).max(p.0.dist(n.0));
    let step = miter_len(st.width) / 8.0;
    let kmax = ((2.0 * stagger) / step).ceil().min(400.0) as i64;
    let mut out = Vec::new();
    for (i, base) in base_centres(c0, c1).iter().enumerate() {
        let Some((v0, v1)) = end_normals(base) else {
            continue;
        };
        let mut add = |s0: f64, s1: f64, moved: bool| {
            if let Some((mp, mn)) =
                shifted(base, s0, s1, i == 1).and_then(|c| mitred_members(st, &c, p, n))
            {
                out.push((mp, mn, moved));
            }
        };
        add(0.0, 0.0, false);
        // ends a little wider or narrower than the pair: one member straight into its end
        let (x0, x1) = (end_excess(st, p.0, n.0, v0), end_excess(st, p.1, n.1, v1));
        for s0 in [0.0, x0, -x0] {
            for s1 in [0.0, x1, -x1] {
                if (s0, s1) != (0.0, 0.0) {
                    add(s0, s1, false);
                }
            }
        }
        for k in (-kmax..=kmax).filter(|k| *k != 0) {
            let b = k as f64 * step;
            // jog towards the far end's shift, towards the start's, the whole centre line moved sideways by `b` (no
            // jog) - both ends' pad offsets then pull the same way (sample board: pads 1.6 mm apart, stagger 1.5 mm)
            add(0.0, b, false);
            add(b, 0.0, false);
            add(b, b, true);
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
