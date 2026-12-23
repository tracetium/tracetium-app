//! Router geometry kernel on tr-model coordinates (`Coord` = i64, 1 unit = 10 pm; exact i128
//! predicates). Polygon booleans / offsets move to `tr-geom` once it is on main.

pub use tr_model::units::{Coord, Point as Pt};

/// Extension methods on [`Pt`] used by the router.
pub trait PtExt {
    fn dist(self, o: Pt) -> f64;
}

impl PtExt for Pt {
    fn dist(self, o: Pt) -> f64 {
        let dx = (self.x - o.x) as f64;
        let dy = (self.y - o.y) as f64;
        (dx * dx + dy * dy).sqrt()
    }
}

/// Axis-aligned box, inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BBox {
    pub min: Pt,
    pub max: Pt,
}

impl BBox {
    pub fn of_points(a: Pt, b: Pt) -> Self {
        BBox {
            min: Pt::new(a.x.min(b.x), a.y.min(b.y)),
            max: Pt::new(a.x.max(b.x), a.y.max(b.y)),
        }
    }
    /// Bounding box of a non-empty point set.
    pub fn of_all(pts: &[Pt]) -> Self {
        let mut b = BBox::of_points(pts[0], pts[0]);
        for p in &pts[1..] {
            b.min.x = b.min.x.min(p.x);
            b.min.y = b.min.y.min(p.y);
            b.max.x = b.max.x.max(p.x);
            b.max.y = b.max.y.max(p.y);
        }
        b
    }

    pub fn inflate(self, r: Coord) -> Self {
        BBox {
            min: Pt::new(self.min.x - r, self.min.y - r),
            max: Pt::new(self.max.x + r, self.max.y + r),
        }
    }
    pub fn intersects(&self, o: &BBox) -> bool {
        self.min.x <= o.max.x
            && o.min.x <= self.max.x
            && self.min.y <= o.max.y
            && o.min.y <= self.max.y
    }
}

/// Exact orientation: >0 ccw, <0 cw, 0 collinear.
pub fn orient(a: Pt, b: Pt, c: Pt) -> i128 {
    let abx = (b.x - a.x) as i128;
    let aby = (b.y - a.y) as i128;
    let acx = (c.x - a.x) as i128;
    let acy = (c.y - a.y) as i128;
    abx * acy - aby * acx
}

fn on_segment(a: Pt, b: Pt, p: Pt) -> bool {
    p.x >= a.x.min(b.x) && p.x <= a.x.max(b.x) && p.y >= a.y.min(b.y) && p.y <= a.y.max(b.y)
}

/// Exact closed-segment intersection test.
pub fn segments_intersect(a: Pt, b: Pt, c: Pt, d: Pt) -> bool {
    // run 61: disjoint bounding boxes – no common point (exact; skips four i128 products)
    if a.x.max(b.x) < c.x.min(d.x)
        || c.x.max(d.x) < a.x.min(b.x)
        || a.y.max(b.y) < c.y.min(d.y)
        || c.y.max(d.y) < a.y.min(b.y)
    {
        return false;
    }
    let o1 = orient(a, b, c).signum();
    let o2 = orient(a, b, d).signum();
    let o3 = orient(c, d, a).signum();
    let o4 = orient(c, d, b).signum();
    if o1 != o2 && o3 != o4 && o1 * o2 <= 0 && o3 * o4 <= 0 {
        return true;
    }
    (o1 == 0 && on_segment(a, b, c))
        || (o2 == 0 && on_segment(a, b, d))
        || (o3 == 0 && on_segment(c, d, a))
        || (o4 == 0 && on_segment(c, d, b))
}

/// Distance from point p to closed segment ab.
pub fn dist_point_seg(p: Pt, a: Pt, b: Pt) -> f64 {
    dist2_point_seg(p, a, b).sqrt()
}

/// Squared [`dist_point_seg`] (the same arithmetic without the root: run 61, one root per
/// [`dist_seg_seg`] – `sqrt` is monotone and correctly rounded, so the minimum is the same).
pub fn dist2_point_seg(p: Pt, a: Pt, b: Pt) -> f64 {
    let abx = (b.x - a.x) as f64;
    let aby = (b.y - a.y) as f64;
    let l2 = abx * abx + aby * aby;
    if l2 == 0.0 {
        let dx = (p.x - a.x) as f64;
        let dy = (p.y - a.y) as f64;
        return dx * dx + dy * dy;
    }
    let t = (((p.x - a.x) as f64) * abx + ((p.y - a.y) as f64) * aby) / l2;
    let t = t.clamp(0.0, 1.0);
    let qx = a.x as f64 + t * abx;
    let qy = a.y as f64 + t * aby;
    let dx = p.x as f64 - qx;
    let dy = p.y as f64 - qy;
    dx * dx + dy * dy
}

/// Distance between two closed segments.
pub fn dist_seg_seg(a: Pt, b: Pt, c: Pt, d: Pt) -> f64 {
    if segments_intersect(a, b, c, d) {
        return 0.0;
    }
    dist2_point_seg(a, c, d)
        .min(dist2_point_seg(b, c, d))
        .min(dist2_point_seg(c, a, b))
        .min(dist2_point_seg(d, a, b))
        .sqrt()
}

/// `dist_seg_seg(a, b, c, d) >= r` (run 60): the gap between the two segments' bounding boxes
/// is a lower bound of the distance, so far-apart pairs skip the exact test – same booleans.
#[inline]
pub fn seg_seg_dist_ge(a: Pt, b: Pt, c: Pt, d: Pt, r: f64) -> bool {
    let gx = (c.x.min(d.x) - a.x.max(b.x))
        .max(a.x.min(b.x) - c.x.max(d.x))
        .max(0) as f64;
    let gy = (c.y.min(d.y) - a.y.max(b.y))
        .max(a.y.min(b.y) - c.y.max(d.y))
        .max(0) as f64;
    // (+1 nm margin: float rounding of the exact distance cannot matter)
    if r >= 0.0 && gx * gx + gy * gy >= (r + 1.0) * (r + 1.0) {
        return true;
    }
    dist_seg_seg(a, b, c, d) >= r
}

/// Intersection parameter `t` along ab with segment cd (None if parallel / no hit).
pub fn seg_intersection_t(a: Pt, b: Pt, c: Pt, d: Pt) -> Option<(f64, f64)> {
    let rx = (b.x - a.x) as f64;
    let ry = (b.y - a.y) as f64;
    let sx = (d.x - c.x) as f64;
    let sy = (d.y - c.y) as f64;
    let den = rx * sy - ry * sx;
    if den == 0.0 {
        return None;
    }
    let qpx = (c.x - a.x) as f64;
    let qpy = (c.y - a.y) as f64;
    let t = (qpx * sy - qpy * sx) / den;
    let u = (qpx * ry - qpy * rx) / den;
    if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
        Some((t, u))
    } else {
        None
    }
}

pub fn lerp(a: Pt, b: Pt, t: f64) -> Pt {
    Pt::new(
        (a.x as f64 + t * (b.x - a.x) as f64).round() as Coord,
        (a.y as f64 + t * (b.y - a.y) as f64).round() as Coord,
    )
}

/// Ceil(r * sqrt(2)) without float surprises for reasonable r.
pub fn mul_sqrt2_ceil(r: Coord) -> Coord {
    ((r as f64) * std::f64::consts::SQRT_2).ceil() as Coord
}

/// Convex octagon given by its eight supporting half-planes
/// (x, y, s = x + y, d = x - y). Vertices are CCW; degenerate edges are removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Octagon {
    pub pts: Vec<Pt>,
}

impl Octagon {
    /// Octagonal hull of a set of points inflated by `r` (axis) / `r*sqrt2` (diagonal).
    /// Contains the Minkowski sum of the points' convex hull with a disc of radius r.
    pub fn around(points: &[Pt], r: Coord) -> Octagon {
        let rd = mul_sqrt2_ceil(r);
        let (mut xmin, mut xmax, mut ymin, mut ymax) =
            (Coord::MAX, Coord::MIN, Coord::MAX, Coord::MIN);
        let (mut smin, mut smax, mut dmin, mut dmax) =
            (Coord::MAX, Coord::MIN, Coord::MAX, Coord::MIN);
        for p in points {
            xmin = xmin.min(p.x);
            xmax = xmax.max(p.x);
            ymin = ymin.min(p.y);
            ymax = ymax.max(p.y);
            smin = smin.min(p.x + p.y);
            smax = smax.max(p.x + p.y);
            dmin = dmin.min(p.x - p.y);
            dmax = dmax.max(p.x - p.y);
        }
        let (xmin, xmax, ymin, ymax) = (xmin - r, xmax + r, ymin - r, ymax + r);
        let (smin, smax, dmin, dmax) = (smin - rd, smax + rd, dmin - rd, dmax + rd);
        let raw = [
            Pt::new(smin - ymin, ymin),
            Pt::new(dmax + ymin, ymin),
            Pt::new(xmax, xmax - dmax),
            Pt::new(xmax, smax - xmax),
            Pt::new(smax - ymax, ymax),
            Pt::new(dmin + ymax, ymax),
            Pt::new(xmin, xmin - dmin),
            Pt::new(xmin, smin - xmin),
        ];
        let mut pts: Vec<Pt> = Vec::with_capacity(8);
        for p in raw {
            if pts.last() != Some(&p) {
                pts.push(p);
            }
        }
        if pts.len() > 1 && pts.first() == pts.last() {
            pts.pop();
        }
        Octagon { pts }
    }

    pub fn edge(&self, i: usize) -> (Pt, Pt) {
        (self.pts[i], self.pts[(i + 1) % self.pts.len()])
    }

    /// Strictly inside (boundary counts as outside).
    pub fn contains_strict(&self, p: Pt) -> bool {
        (0..self.pts.len()).all(|i| {
            let (a, b) = self.edge(i);
            orient(a, b, p) > 0
        })
    }
}

/// Remove zero-length segments and collinear interior points.
pub fn simplify(path: &mut Vec<Pt>) {
    path.dedup();
    let mut i = 1;
    while path.len() > 2 && i + 1 < path.len() {
        let (a, b, c) = (path[i - 1], path[i], path[i + 1]);
        let same_dir = orient(a, b, c) == 0
            && ((b.x - a.x) as i128 * (c.x - b.x) as i128
                + (b.y - a.y) as i128 * (c.y - b.y) as i128)
                >= 0;
        if same_dir {
            path.remove(i);
        } else {
            i += 1;
        }
    }
}

pub fn path_length(path: &[Pt]) -> f64 {
    path.windows(2).map(|w| w[0].dist(w[1])).sum()
}

/// Along-path length of the point of `path` nearest to `q`.
pub fn along_path(path: &[Pt], q: Pt) -> f64 {
    let (mut acc, mut best) = (0.0, (f64::MAX, 0.0));
    for w in path.windows(2) {
        let l = w[0].dist(w[1]);
        let d = dist_point_seg(q, w[0], w[1]);
        if d < best.0 {
            let t = if l > 0.0 {
                (((q.x - w[0].x) as f64 * (w[1].x - w[0].x) as f64
                    + (q.y - w[0].y) as f64 * (w[1].y - w[0].y) as f64)
                    / (l * l))
                    .clamp(0.0, 1.0)
            } else {
                0.0
            };
            best = (d, acc + t * l);
        }
        acc += l;
    }
    best.1
}

/// The part of `path` between along-path lengths `s0 ≤ s1` (cut points interpolated).
pub fn sub_path(path: &[Pt], s0: f64, s1: f64) -> Vec<Pt> {
    let mut out = Vec::new();
    let mut acc = 0.0;
    for w in path.windows(2) {
        let l = w[0].dist(w[1]);
        let (a, b) = (acc, acc + l);
        if b >= s0 && a <= s1 && l > 0.0 {
            let t0 = ((s0 - a) / l).clamp(0.0, 1.0);
            let t1 = ((s1 - a) / l).clamp(0.0, 1.0);
            let p0 = lerp(w[0], w[1], t0);
            if out.last() != Some(&p0) {
                out.push(p0);
            }
            out.push(lerp(w[0], w[1], t1));
        }
        acc = b;
    }
    simplify(&mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seg_distance_basic() {
        let d = dist_seg_seg(Pt::new(0, 0), Pt::new(10, 0), Pt::new(0, 5), Pt::new(10, 5));
        assert!((d - 5.0).abs() < 1e-9);
        assert_eq!(
            dist_seg_seg(
                Pt::new(0, 0),
                Pt::new(10, 10),
                Pt::new(0, 10),
                Pt::new(10, 0)
            ),
            0.0
        );
    }

    #[test]
    fn octagon_of_point_is_regularish_and_contains_disc() {
        let o = Octagon::around(&[Pt::new(0, 0)], 1000);
        assert_eq!(o.pts.len(), 8);
        for k in 0..64 {
            let a = k as f64 * std::f64::consts::TAU / 64.0;
            let p = Pt::new((999.0 * a.cos()) as i64, (999.0 * a.sin()) as i64);
            assert!(o.contains_strict(p), "{p:?}");
        }
        assert!(!o.contains_strict(Pt::new(1001, 0)));
    }

    #[test]
    fn octagon_is_ccw_and_convex() {
        let o = Octagon::around(&[Pt::new(0, 0), Pt::new(5000, 3000)], 200);
        let n = o.pts.len();
        for i in 0..n {
            assert!(orient(o.pts[i], o.pts[(i + 1) % n], o.pts[(i + 2) % n]) > 0);
        }
    }

    #[test]
    fn simplify_removes_collinear() {
        let mut p = vec![
            Pt::new(0, 0),
            Pt::new(5, 0),
            Pt::new(10, 0),
            Pt::new(10, 0),
            Pt::new(15, 5),
        ];
        simplify(&mut p);
        assert_eq!(p, vec![Pt::new(0, 0), Pt::new(10, 0), Pt::new(15, 5)]);
    }
}

/// Round half away from zero to an integer coordinate, as `x.round() as i64` for every finite
/// `x` in the i64 range (run 64: `f64::round` is a libm call on the baseline x86-64 target –
/// 2.2 % of the tuning instructions; the truncating conversion is one instruction and
/// `x - trunc(x)` is exact).
pub trait Rnd {
    fn rnd(self) -> i64;
}

impl Rnd for f64 {
    #[inline]
    fn rnd(self) -> i64 {
        let t = self as i64;
        let f = self - t as f64;
        if f >= 0.5 {
            t + 1
        } else if f <= -0.5 {
            t - 1
        } else {
            t
        }
    }
}

#[cfg(test)]
mod rnd_tests {
    use super::Rnd;
    #[test]
    fn rnd_equals_round() {
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        let mut vals = vec![
            0.5,
            -0.5,
            1.5,
            -1.5,
            2.5,
            -2.5,
            0.49999999999999994,
            -0.49999999999999994,
            4503599627370495.5,
            -4503599627370495.5,
            4503599627370497.0,
            1e15 + 0.5,
            -0.0,
            0.0,
        ];
        for _ in 0..200_000 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let v = (x >> 11) as f64 / (1u64 << 53) as f64;
            let e = (x % 40) as i32;
            vals.push((v - 0.5) * 2f64.powi(e));
            vals.push(((x % 2_000_000) as f64 - 1e6) / 2.0);
        }
        for v in vals {
            assert_eq!(v.rnd(), v.round() as i64, "{v}");
        }
    }
}
