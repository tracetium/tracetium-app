//! Arc corners for differential pairs (DESIGN.md §3.12).
//!
//! The coupled part of a pair is a centreline offset by `±d` (`d` = [`PairStyle::member_offset`]).
//! With arc corners, every corner of the centreline whose arc is large enough becomes a tangent
//! arc of radius `r` (centre `c`), and the members get the **concentric** arcs `r ∓ d` around the
//! same `c` – the exported member arcs are exactly `2d` apart, like the straight legs. Corners
//! too tight for an inner member radius of at least one track width stay mitred.
//!
//! Chord representation (the router's collision tests stay polyline tests): the member on the
//! **inside** of a turn carries the usual inscribed chords (between the arc and its centre);
//! the member on the **outside** carries a circumscribed polygon (outside its arc, tangent to it).
//! So both chord paths are conservative against foreign copper on their own side, and the chord
//! distance between the members is never below the arc distance `2d` – the existing
//! [`members_clean`] check is valid for the exported arcs without widening the tracks.

use crate::diffpair::{members_clean, PairRoute, PairStyle};
use crate::geom::{path_length, simplify, Coord, Pt, PtExt};
use crate::item::ClearanceProvider;
use crate::line::{shape, ArcCorner, CornerMode};
use crate::world::Obstacles;

type F = (f64, f64);

/// A rounded centreline corner (f64, unrounded).
#[derive(Clone, Copy, Debug)]
pub(crate) struct CentreArc {
    pub(crate) c: F,
    pub(crate) r: f64,
    pub(crate) t1: F,
    pub(crate) t2: F,
    pub(crate) ccw: bool,
}

fn unit(a: Pt, b: Pt) -> Option<F> {
    let l = a.dist(b);
    (l >= 1.0).then(|| ((b.x - a.x) as f64 / l, (b.y - a.y) as f64 / l))
}

fn left(u: F) -> F {
    (-u.1, u.0)
}

fn rp(q: F) -> Pt {
    Pt::new(q.0.round() as Coord, q.1.round() as Coord)
}

/// Tangent arcs for the interior corners of `centre` (radius ≤ `radius`, tangent points within
/// half of each interior leg; the first and the last leg belong to one corner each and may be
/// used fully – the first leg is the ~one-pitch lead-in of the start gateway, DESIGN §3.15);
/// `None` where the arc would be smaller than `min_r`.
///
/// (A split of interior legs in proportion to the corners' needs `tan(θ/2)` was tried in run
/// 15: it detuned the arc meanders – their length correction expects symmetric corners.)
pub(crate) fn centre_arcs(
    centre: &[Pt],
    radius: f64,
    min_r: f64,
    skip: &dyn Fn(Pt) -> bool,
    full_ends: bool,
) -> Vec<Option<CentreArc>> {
    let n = centre.len();
    let mut out = vec![None; n];
    for k in 1..n.saturating_sub(1) {
        let (p, v, q) = (centre[k - 1], centre[k], centre[k + 1]);
        if skip(v) {
            continue;
        }
        let (Some(u1), Some(u2)) = (unit(p, v), unit(v, q)) else {
            continue;
        };
        let cross = u1.0 * u2.1 - u1.1 * u2.0;
        let theta = (u1.0 * u2.0 + u1.1 * u2.1).clamp(-1.0, 1.0).acos();
        if !(1e-6..=std::f64::consts::PI * 0.75).contains(&theta) {
            continue; // straight, or sharper than 135° (no tangent arc worth having)
        }
        let ht = (theta / 2.0).tan();
        let lim1 = if k == 1 && full_ends {
            p.dist(v)
        } else {
            p.dist(v) / 2.0
        };
        let lim2 = if k + 2 == n && full_ends {
            v.dist(q)
        } else {
            v.dist(q) / 2.0
        };
        let t = (radius * ht).min(lim1).min(lim2);
        let r = t / ht;
        if r < min_r {
            continue;
        }
        let ccw = cross > 0.0;
        let s = if ccw { 1.0 } else { -1.0 };
        let (vx, vy) = (v.x as f64, v.y as f64);
        let t1 = (vx - u1.0 * t, vy - u1.1 * t);
        let t2 = (vx + u2.0 * t, vy + u2.1 * t);
        let nl = left(u1);
        let c = (t1.0 + nl.0 * r * s, t1.1 + nl.1 * r * s);
        out[k] = Some(CentreArc { c, r, t1, t2, ccw });
    }
    out
}

/// Circumscribed polygon of the arc `c, r` from `a` to `b` (exclusive of both ends): vertices
/// outside the arc by at most `tol`, every edge tangent to the arc (or outside it).
fn outer_points(c: Pt, r: f64, a: Pt, b: Pt, ccw: bool, tol: f64) -> Vec<Pt> {
    let sweep = tr_model::shape::arc_sweep(c, a, b, ccw);
    let a0 = ((a.y - c.y) as f64).atan2((a.x - c.x) as f64);
    let half = (r / (r + tol)).acos().max(1e-3); // max half-angle per edge
    let n = ((sweep.abs() / (2.0 * half)).ceil() as usize).max(1);
    let h = sweep / (2.0 * n as f64);
    // one unit more so the rounded polygon stays outside the arc
    let rv = (r + 1.0) / h.cos();
    (0..n)
        .map(|k| {
            let t = a0 + h * (2 * k + 1) as f64;
            Pt::new(
                c.x + (rv * t.cos()).round() as Coord,
                c.y + (rv * t.sin()).round() as Coord,
            )
        })
        .collect()
}

/// The member offset `s` (left positive) from `centre` with the concentric arcs of `arcs`
/// (mitred joins elsewhere). `None` if a leg of the member turns around (inner side of a short
/// leg) or an arc radius would fall below `min_r`.
pub(crate) fn member(
    centre: &[Pt],
    arcs: &[Option<CentreArc>],
    s: f64,
    min_r: f64,
    tol: Coord,
) -> Option<(Vec<Pt>, Vec<ArcCorner>)> {
    let n = centre.len();
    let units: Vec<F> = centre
        .windows(2)
        .map(|w| unit(w[0], w[1]))
        .collect::<Option<_>>()?;
    let off = |p: F, nrm: F| (p.0 + nrm.0 * s, p.1 + nrm.1 * s);
    let f = |p: Pt| (p.x as f64, p.y as f64);
    let mut pts: Vec<Pt> = Vec::new();
    let mut out_arcs = Vec::new();
    // member leg i runs from `leg_start[i]` to `leg_end[i]`
    let mut leg_start: Vec<F> = vec![(0.0, 0.0); n - 1];
    let mut leg_end: Vec<F> = vec![(0.0, 0.0); n - 1];
    for k in 0..n {
        if k == 0 {
            let q = off(f(centre[0]), left(units[0]));
            leg_start[0] = q;
            pts.push(rp(q));
        } else if k == n - 1 {
            let q = off(f(centre[k]), left(units[k - 1]));
            leg_end[k - 1] = q;
            pts.push(rp(q));
        } else if let Some(a) = arcs[k] {
            let (n1, n2) = (left(units[k - 1]), left(units[k]));
            let (st, en) = (off(a.t1, n1), off(a.t2, n2));
            let sig = if a.ccw { 1.0 } else { -1.0 };
            let r = a.r - s * sig;
            if r < min_r {
                return None;
            }
            leg_end[k - 1] = st;
            leg_start[k] = en;
            let (c, sp, ep) = (rp(a.c), rp(st), rp(en));
            pts.push(sp);
            if r > a.r {
                pts.extend(outer_points(c, r, sp, ep, a.ccw, tol as f64));
            } else {
                pts.extend(tr_model::shape::arc_points(c, sp, ep, a.ccw, tol));
            }
            pts.push(ep);
            out_arcs.push(ArcCorner {
                center: c,
                radius: r.round() as Coord,
                start: sp,
                end: ep,
                ccw: a.ccw,
            });
        } else {
            // mitred join (as `offset_path`)
            let (a, b) = (left(units[k - 1]), left(units[k]));
            let (mx, my) = (a.0 + b.0, a.1 + b.1);
            let ml = mx.hypot(my);
            let nrm = if ml < 1e-9 {
                a
            } else {
                let (ux, uy) = (mx / ml, my / ml);
                let ch = ux * a.0 + uy * a.1;
                (ux / ch, uy / ch)
            };
            let q = off(f(centre[k]), nrm);
            leg_end[k - 1] = q;
            leg_start[k] = q;
            pts.push(rp(q));
        }
    }
    // no member leg may run against its centre leg
    for i in 0..n - 1 {
        let (a, b) = (leg_start[i], leg_end[i]);
        let d = (b.0 - a.0) * units[i].0 + (b.1 - a.1) * units[i].1;
        if d < 0.0 {
            return None;
        }
    }
    pts.dedup();
    Some((pts, out_arcs))
}

/// One member (chord path, arcs).
pub type Member = (Vec<Pt>, Vec<ArcCorner>);

/// Both members of `centre` (left `+d`, right `-d`) with concentric arc corners of radius
/// ≤ `radius` where the inner member keeps a radius of at least `min_inner` (mitred joins
/// elsewhere). `None` if no corner takes an arc or a member leg would turn around. Unverified:
/// the caller checks clearance.
pub fn offset_members(
    centre: &[Pt],
    d: f64,
    radius: f64,
    min_inner: f64,
) -> Option<(Member, Member)> {
    offset_members_except(centre, d, radius, min_inner, &|_| false)
}

/// [`offset_members`] without arcs at the centre corners `skip` returns true for (run 32: the
/// chord corners of a spanned imported arc stay mitred – the arc itself is given back).
pub fn offset_members_except(
    centre: &[Pt],
    d: f64,
    radius: f64,
    min_inner: f64,
    skip: &dyn Fn(Pt) -> bool,
) -> Option<(Member, Member)> {
    offset_members_ends(centre, d, radius, min_inner, skip, true)
}

/// [`offset_members_except`] with the first and last leg's use selectable (run 70): with
/// `full_ends` off, the corners next to the stretch ends take at most half of their end leg
/// too – the rest stays straight for the skew meanders of the shorter member (a short pair's
/// end legs were eaten by the arcs, the skew stayed).
pub fn offset_members_ends(
    centre: &[Pt],
    d: f64,
    radius: f64,
    min_inner: f64,
    skip: &dyn Fn(Pt) -> bool,
    full_ends: bool,
) -> Option<(Member, Member)> {
    let mut c = centre.to_vec();
    simplify(&mut c);
    if c.len() < 3 {
        return None;
    }
    let arcs = centre_arcs(&c, radius, d + min_inner, skip, full_ends);
    if arcs.iter().all(Option::is_none) {
        return None;
    }
    let tol = crate::model::arc_tolerance();
    Some((
        member(&c, &arcs, d, min_inner, tol)?,
        member(&c, &arcs, -d, min_inner, tol)?,
    ))
}

/// Index range `[i, j]` of the chords of `arc` in `path` (`path[i] == start`, `path[j] == end`,
/// every point between within `tol` of the arc's circle).
fn arc_span(path: &[Pt], arc: &ArcCorner, tol: f64) -> Option<(usize, usize)> {
    let i = path.iter().position(|p| *p == arc.start)?;
    let j = i + path[i..].iter().position(|p| *p == arc.end)?;
    let ok = path[i..=j]
        .iter()
        .all(|p| (p.dist(arc.center) - arc.radius as f64).abs() <= tol + 4.0);
    ok.then_some((i, j))
}

/// Length of the arc itself.
pub fn arc_length(a: &ArcCorner) -> f64 {
    tr_model::shape::arc_sweep(a.center, a.start, a.end, a.ccw).abs() * a.radius as f64
}

/// Arcs of `arcs` whose chords are still in `path` (after a member was tuned on its own).
pub fn retain_arcs(path: &[Pt], arcs: &mut Vec<ArcCorner>) {
    let tol = crate::model::arc_tolerance() as f64;
    arcs.retain(|a| arc_span(path, a, tol).is_some());
}

/// Exact length of a member: its chord path with every arc's chords replaced by the arc.
pub fn member_length(path: &[Pt], arcs: &[ArcCorner]) -> f64 {
    let tol = crate::model::arc_tolerance() as f64;
    let mut l = path_length(path);
    for a in arcs {
        if let Some((i, j)) = arc_span(path, a, tol) {
            l += arc_length(a) - path_length(&path[i..=j]);
        }
    }
    l
}

/// Stub from `start` + the coupled part; only the junction is simplified (a tangent point of
/// an arc may be collinear with its circumscribed polygon edge and the next leg – it must stay).
fn with_stub(start: Pt, coupled: &[Pt], corner: CornerMode) -> Vec<Pt> {
    let mut v = shape(start, coupled[0], corner);
    if let Some(c1) = coupled.get(1) {
        v.push(*c1);
    }
    simplify(&mut v);
    v.extend_from_slice(coupled.get(2..).unwrap_or(&[]));
    v.dedup();
    v
}

/// Append `ext` (starting at the last point of `path`) to `path`, simplifying only the
/// junction (keeps the chord points of arcs).
pub fn extend_path(path: &mut Vec<Pt>, ext: &[Pt]) {
    let k = path.len().saturating_sub(2);
    let mut tail: Vec<Pt> = path.split_off(k);
    tail.extend_from_slice(ext.get(1..).unwrap_or(&[]));
    // the junction: last point before `ext`, its predecessor and the first new point
    let keep = tail.len().min(3);
    let mut head: Vec<Pt> = tail[..keep].to_vec();
    simplify(&mut head);
    path.extend(head);
    path.extend_from_slice(&tail[keep..]);
    path.dedup();
}

/// `route` (members built from its centreline, see [`crate::diffpair::route_pair`]) with arc
/// corners of radius ≤ `radius` on its centreline and concentric member arcs, verified against
/// `obs` (members clear of foreign copper, gap kept; tried at `radius`, ½, ¼). `None` if no
/// corner takes an arc or no radius gives a clean pair.
///
/// `gateway_swap` (the interactive router): when the corner behind the lead-in gets no arc
/// because the next leg is short (two corners within two pitches – a straight-first 45° shape
/// right behind the lead-in), the two legs after the lead-in are also tried swapped
/// (parallelogram: same directions and lengths, so the same centre length) and the swapped
/// centre wins if it rounds the gateway corner, verifies and has no fewer arcs (DESIGN §3.15).
pub fn round_route(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &PairStyle,
    route: &PairRoute,
    radius: Coord,
    corner: CornerMode,
    gateway_swap: bool,
) -> Option<PairRoute> {
    if radius <= 0 || route.centre.len() < 3 || route.p.is_empty() || route.n.is_empty() {
        return None;
    }
    let mut centre = route.centre.clone();
    simplify(&mut centre);
    if centre.len() < 3 {
        return None;
    }
    let plain = round_centre(obs, cp, st, route, &centre, radius, corner);
    if !gateway_swap
        || centre.len() < 4
        || plain.as_ref().is_some_and(|x| x.1)
        || centre[1].dist(centre[2]) >= 2.0 * st.pitch() as f64
    {
        return plain.map(|x| x.0);
    }
    let mut sw = centre.clone();
    sw[2] = centre[1] + (centre[3] - centre[2]);
    simplify(&mut sw);
    if sw.len() < 3 {
        return plain.map(|x| x.0);
    }
    let n_arcs = |r: &PairRoute| r.arcs_p.len() + r.arcs_n.len();
    match round_centre(obs, cp, st, route, &sw, radius, corner) {
        Some((mut r, true)) if plain.as_ref().is_none_or(|x| n_arcs(&r) >= n_arcs(&x.0)) => {
            r.centre = sw;
            Some(r)
        }
        _ => plain.map(|x| x.0),
    }
}

/// `route` with the coupled members (left, right of the centreline) `sides`, joined to its start points; `None` when that
/// is not clean or no arc is left.
pub(crate) fn joined_route(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &PairStyle,
    route: &PairRoute,
    sides: (Member, Member),
    corner: CornerMode,
) -> Option<PairRoute> {
    let (sp, sn) = (route.p[0], route.n[0]);
    let (l, rt) = sides;
    // positive member on the side nearer its start point (as `members_from_centre`)
    let ((pc, mut pa), (nc, mut na)) =
        if sp.dist(l.0[0]) + sn.dist(rt.0[0]) <= sp.dist(rt.0[0]) + sn.dist(l.0[0]) {
            (l, rt)
        } else {
            (rt, l)
        };
    let p = with_stub(sp, &pc, corner);
    let n = with_stub(sn, &nc, corner);
    if !members_clean(obs, cp, st, &p, &n)
        || !crate::diffpair::partner_clear(obs, cp, st, sp, sn, &pc, &nc)
    {
        return None;
    }
    retain_arcs(&p, &mut pa);
    retain_arcs(&n, &mut na);
    if pa.is_empty() && na.is_empty() {
        return None;
    }
    let uncoupled = (sp.dist(pc[0]), sn.dist(nc[0]));
    let lim = st.max_uncoupled as f64;
    Some(PairRoute {
        p,
        n,
        centre: route.centre.clone(),
        reached: route.reached,
        uncoupled,
        coupled: route.coupled,
        clean: true,
        uncoupled_ok: st.max_uncoupled == 0 || (uncoupled.0 <= lim && uncoupled.1 <= lim),
        arcs_p: pa,
        arcs_n: na,
    })
}

/// [`round_route`] on one (simplified) centreline; `true` if the corner behind the lead-in
/// (`centre[1]`) got an arc.
fn round_centre(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &PairStyle,
    route: &PairRoute,
    centre: &[Pt],
    radius: Coord,
    corner: CornerMode,
) -> Option<(PairRoute, bool)> {
    let d = st.member_offset();
    // the inner member keeps a radius of at least one track width
    let min_inner = st.width as f64;
    let min_r = d + min_inner;
    let tol = crate::model::arc_tolerance();
    for r in [radius, radius / 2, radius / 4] {
        let arcs = centre_arcs(centre, r as f64, min_r, &|_| false, true);
        if arcs.iter().all(Option::is_none) {
            continue;
        }
        let (Some(l), Some(rt)) = (
            member(centre, &arcs, d, min_inner, tol),
            member(centre, &arcs, -d, min_inner, tol),
        ) else {
            continue;
        };
        let Some(joined) = joined_route(obs, cp, st, route, (l, rt), corner) else {
            continue;
        };
        // the gateway arc: the first member arc starts on the member's first leg
        let gateway = arcs[1].is_some()
            && [(&joined.p, &joined.arcs_p), (&joined.n, &joined.arcs_n)]
                .iter()
                .all(|(m, a)| {
                    a.first()
                        .is_some_and(|a0| m.iter().take(4).any(|q| *q == a0.start))
                });
        return Some((joined, gateway));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outer_polygon_stays_outside_within_tol() {
        let c = Pt::new(0, 0);
        let r = 1_000_000.0;
        let a = Pt::new(1_000_000, 0);
        let b = Pt::new(0, 1_000_000);
        let pts = outer_points(c, r, a, b, true, 100_000.0);
        let mut all = vec![a];
        all.extend(pts);
        all.push(b);
        for p in &all {
            let d = p.dist(c);
            assert!(d >= r - 0.5 && d <= r + 100_002.0, "{d}");
        }
        // every edge at least r from the centre
        for w in all.windows(2) {
            let d = crate::geom::dist_seg_seg(c, c, w[0], w[1]);
            assert!(d >= r - 0.5, "{d}");
        }
    }
}
