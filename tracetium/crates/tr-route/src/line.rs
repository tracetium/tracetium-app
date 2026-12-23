//! Track-shape generation between the routing head and the cursor.

use crate::geom::{Coord, Pt};

/// How the trace bends between head and cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CornerMode {
    /// One diagonal + one axis-parallel segment; `diagonal_first` picks the order.
    Mitred45 { diagonal_first: bool },
    /// One horizontal + one vertical segment.
    Ortho90 { x_first: bool },
    /// Direct segment, any angle.
    AnyAngle,
}

/// Path from `a` to `b` (inclusive endpoints, no repeated points).
pub fn shape(a: Pt, b: Pt, mode: CornerMode) -> Vec<Pt> {
    if a == b {
        return vec![a];
    }
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    match mode {
        CornerMode::AnyAngle => vec![a, b],
        CornerMode::Ortho90 { x_first } => {
            if dx == 0 || dy == 0 {
                vec![a, b]
            } else if x_first {
                vec![a, Pt::new(b.x, a.y), b]
            } else {
                vec![a, Pt::new(a.x, b.y), b]
            }
        }
        CornerMode::Mitred45 { diagonal_first } => {
            let (adx, ady) = (dx.abs(), dy.abs());
            if adx == 0 || ady == 0 || adx == ady {
                return vec![a, b];
            }
            let diag: Coord = adx.min(ady);
            let dvec = Pt::new(dx.signum() * diag, dy.signum() * diag);
            let mid = if diagonal_first { a + dvec } else { b - dvec };
            vec![a, mid, b]
        }
    }
}

/// Lateral jogs below this (10 nm) are dropped by [`head_shape`].
pub const MIN_JOG: Coord = 10 * tr_model::units::UNITS_PER_NM;

/// [`shape`] for an interactive head towards the cursor (run 23): in the 45° mode a lateral jog
/// below [`MIN_JOG`] – the cursor on a mm grid next to copper placed in mil – is dropped, the
/// head runs straight to the cursor's projection (at most `MIN_JOG` off the cursor) instead of
/// ending in a micro-segment that the file grid would collapse. Connectors that must end on a
/// given point (stubs into vias, drag connectors) keep [`shape`].
pub fn head_shape(a: Pt, b: Pt, mode: CornerMode) -> Vec<Pt> {
    if let CornerMode::Mitred45 { .. } = mode {
        let (adx, ady) = ((b.x - a.x).abs(), (b.y - a.y).abs());
        let diag = adx.min(ady);
        if diag > 0 && diag < MIN_JOG && adx.max(ady) > 2 * MIN_JOG {
            return if adx < ady {
                vec![a, Pt::new(a.x, b.y)]
            } else {
                vec![a, Pt::new(b.x, a.y)]
            };
        }
    }
    shape(a, b, mode)
}

/// True if every segment is a multiple of 45°.
pub fn is_octilinear(path: &[Pt]) -> bool {
    path.windows(2).all(|w| {
        let d = w[1] - w[0];
        d.x == 0 || d.y == 0 || d.x.abs() == d.y.abs()
    })
}

/// A tangent arc that replaced a corner of a path (for export as an tr-model arc). The path
/// itself carries the arc as chords (tolerance-bounded), so collision tests stay polyline tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArcCorner {
    pub center: Pt,
    pub radius: Coord,
    /// Tangent points (arc start / end in path direction).
    pub start: Pt,
    pub end: Pt,
    /// Counter-clockwise from start to end.
    pub ccw: bool,
}

impl ArcCorner {
    /// Start / end angles in degrees for an tr-model `Arc` (which always runs CCW).
    pub fn model_angles(&self) -> (f64, f64) {
        let ang = |p: Pt| {
            ((p.y - self.center.y) as f64)
                .atan2((p.x - self.center.x) as f64)
                .to_degrees()
        };
        let (a, b) = (ang(self.start), ang(self.end));
        if self.ccw {
            (tr_model::units::norm_deg(a), tr_model::units::norm_deg(b))
        } else {
            (tr_model::units::norm_deg(b), tr_model::units::norm_deg(a))
        }
    }
}

/// Replace corner `k` (interior vertex) of `path` by a tangent arc of radius ≤ `radius`
/// (limited so the tangent points stay within half of each adjacent leg). Returns the new path
/// (arc as chords with sagitta ≤ `tol`) and the arc, or `None` for a straight / degenerate
/// corner.
pub fn round_corner(
    path: &[Pt],
    k: usize,
    radius: Coord,
    tol: Coord,
) -> Option<(Vec<Pt>, ArcCorner)> {
    round_corner_in(path, k, radius, tol, false)
}

/// [`round_corner`]; `next_free` = the leg after the corner may be used fully (the next vertex is the start of an arc
/// already put on the next corner, so that corner needs no room of the leg any more).
pub fn round_corner_in(
    path: &[Pt],
    k: usize,
    radius: Coord,
    tol: Coord,
    next_free: bool,
) -> Option<(Vec<Pt>, ArcCorner)> {
    round_corner_free(path, k, radius, tol, false, next_free)
}

/// [`round_corner_in`]; `prev_free` = the leg before the corner may be used fully as well (the corner before it
/// stays sharp whatever happens – e.g. a 45° corner that Mixed hugging never rounds – so it needs none of the leg).
pub fn round_corner_free(
    path: &[Pt],
    k: usize,
    radius: Coord,
    tol: Coord,
    prev_free: bool,
    next_free: bool,
) -> Option<(Vec<Pt>, ArcCorner)> {
    if k == 0 || k + 1 >= path.len() || radius <= 0 {
        return None;
    }
    let (p, v, n) = (path[k - 1], path[k], path[k + 1]);
    let (l1, l2) = (dist(p, v), dist(v, n));
    if l1 < 1.0 || l2 < 1.0 {
        return None;
    }
    let u1 = ((v.x - p.x) as f64 / l1, (v.y - p.y) as f64 / l1);
    let u2 = ((n.x - v.x) as f64 / l2, (n.y - v.y) as f64 / l2);
    let cross = u1.0 * u2.1 - u1.1 * u2.0;
    let dot = (u1.0 * u2.0 + u1.1 * u2.1).clamp(-1.0, 1.0);
    let theta = dot.acos(); // turn angle
    if !(1e-6..=std::f64::consts::PI - 1e-6).contains(&theta) {
        return None;
    }
    let half_tan = (theta / 2.0).tan();
    // leave half of each interior leg for the neighbouring corner; end legs may be used fully
    let lim1 = if k == 1 || prev_free { l1 } else { l1 / 2.0 };
    let lim2 = if next_free || k + 2 == path.len() {
        l2
    } else {
        l2 / 2.0
    };
    let t = (radius as f64 * half_tan).min(lim1).min(lim2);
    let r = t / half_tan;
    if r < 2.0 * tol as f64 {
        return None;
    }
    let ccw = cross > 0.0;
    let side = if ccw { 1.0 } else { -1.0 };
    let t1 = (v.x as f64 - u1.0 * t, v.y as f64 - u1.1 * t);
    let t2 = (v.x as f64 + u2.0 * t, v.y as f64 + u2.1 * t);
    // centre: from t1 along the left (ccw) / right normal of the incoming leg
    let c = (t1.0 - u1.1 * r * side, t1.1 + u1.0 * r * side);
    let rp = |q: (f64, f64)| Pt::new(q.0.round() as Coord, q.1.round() as Coord);
    let (t1, t2, c) = (rp(t1), rp(t2), rp(c));
    let arc = ArcCorner {
        center: c,
        radius: r.round() as Coord,
        start: t1,
        end: t2,
        ccw,
    };
    let mut out = path[..k].to_vec();
    out.push(t1);
    out.extend(tr_model::shape::arc_points(c, t1, t2, ccw, tol));
    out.push(t2);
    out.extend_from_slice(&path[k + 1..]);
    out.dedup();
    Some((out, arc))
}

fn dist(a: Pt, b: Pt) -> f64 {
    ((b.x - a.x) as f64).hypot((b.y - a.y) as f64)
}

/// Round every corner of `path` whose rounded version passes `ok` (e.g. a collision check of
/// the new chords); radius tries `radius`, ½, ¼. Corners are processed from the end of the path
/// backwards so indices of unprocessed corners stay valid.
pub fn round_corners(
    path: &[Pt],
    radius: Coord,
    tol: Coord,
    ok: &dyn Fn(&[Pt]) -> bool,
) -> (Vec<Pt>, Vec<ArcCorner>) {
    let mut cur = path.to_vec();
    let mut arcs = Vec::new();
    let mut k = cur.len().saturating_sub(2);
    while k >= 1 {
        for r in [radius, radius / 2, radius / 4] {
            if let Some((p, a)) = round_corner(&cur, k, r, tol) {
                if ok(&p) {
                    cur = p;
                    arcs.push(a);
                    break;
                }
            }
        }
        k -= 1;
    }
    arcs.reverse();
    (cur, arcs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_corner_is_tangent_and_inside_the_corner() {
        let m = 100_000_000; // 1 mm
        let path = [Pt::new(0, 0), Pt::new(10 * m, 0), Pt::new(20 * m, 10 * m)];
        let (p, a) = round_corner(&path, 1, 2 * m, 100_000).unwrap();
        assert!(a.ccw);
        assert_eq!(p[0], path[0]);
        assert_eq!(*p.last().unwrap(), path[2]);
        // all arc points at distance r from the centre (± rounding), tangent points on the legs
        for q in &p[1..p.len() - 1] {
            assert!((dist(*q, a.center) - a.radius as f64).abs() < 3.0);
        }
        assert_eq!(a.start.y, 0);
        assert!((a.end.x - a.end.y - 10 * m).abs() <= 2);
        assert!(p.len() > 4);
        let (s, e) = a.model_angles();
        assert!(
            (s - 270.0).abs() < 1e-6 && (e - 315.0).abs() < 1e-3,
            "{s} {e}"
        );
    }

    #[test]
    fn mitred_both_orders() {
        let a = Pt::new(0, 0);
        let b = Pt::new(10, 3);
        assert_eq!(
            shape(
                a,
                b,
                CornerMode::Mitred45 {
                    diagonal_first: true
                }
            ),
            vec![a, Pt::new(3, 3), b]
        );
        assert_eq!(
            shape(
                a,
                b,
                CornerMode::Mitred45 {
                    diagonal_first: false
                }
            ),
            vec![a, Pt::new(7, 0), b]
        );
        let b2 = Pt::new(-4, -9);
        let p = shape(
            a,
            b2,
            CornerMode::Mitred45 {
                diagonal_first: true,
            },
        );
        assert!(is_octilinear(&p));
        assert_eq!(p, vec![a, Pt::new(-4, -4), b2]);
    }

    #[test]
    fn ortho_and_any() {
        let a = Pt::new(0, 0);
        let b = Pt::new(5, 7);
        assert_eq!(
            shape(a, b, CornerMode::Ortho90 { x_first: true }),
            vec![a, Pt::new(5, 0), b]
        );
        assert_eq!(shape(a, b, CornerMode::AnyAngle), vec![a, b]);
    }
}
