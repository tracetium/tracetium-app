//! Editing a closed outline (QUEUE Q-043, spec §2.1): the geometry behind the vertex / edge handles of polygon pours
//! and the board shape. Everything here is pure geometry on a [`Contour`]; it knows nothing about copper or layers.
//!
//! Vocabulary: edge `i` runs from vertex `i` to vertex `i + 1` (wrapping). An arc edge is stored on its start vertex
//! as centre + direction; when one of its ends moves the arc keeps its SWEEP ANGLE (the bulge the user drew) and the
//! centre follows. No helper leaves the contour half-changed: a refused edit returns `false` / `None` and the contour
//! is exactly as before. None of them checks for self-intersection – the caller asks [`Contour::is_simple`] on the
//! result (and normally stores [`Contour::normalised`]).

use crate::shape::{arc_sweep, ArcEdge, Contour, Vertex};
use crate::units::{cross, dot, Coord, Point};

fn f(p: Point) -> (f64, f64) {
    (p.x as f64, p.y as f64)
}
fn r(x: f64, y: f64) -> Point {
    Point::new(x.round() as Coord, y.round() as Coord)
}

/// Centre of the arc from `a` to `b` that sweeps `sweep` radians (positive = counter-clockwise, |sweep| < 2π).
/// `None` for a zero chord or a sweep too small to be an arc (the edge is then a straight line).
pub fn arc_center_for_sweep(a: Point, b: Point, sweep: f64) -> Option<Point> {
    let (ax, ay) = f(a);
    let (bx, by) = f(b);
    let (dx, dy) = (bx - ax, by - ay);
    let chord = dx.hypot(dy);
    let half = sweep.abs() / 2.0;
    if chord < 1.0 || !(1e-9..std::f64::consts::PI - 1e-12).contains(&half) {
        return None;
    }
    // distance from the chord's midpoint to the centre, along the LEFT normal of a→b for a ccw arc
    let h = chord / 2.0 / half.tan();
    let (nx, ny) = (-dy / chord, dx / chord);
    let s = if sweep > 0.0 { 1.0 } else { -1.0 };
    Some(r(
        (ax + bx) / 2.0 + s * h * nx,
        (ay + by) / 2.0 + s * h * ny,
    ))
}

/// The arc edge from `a` to `b` that passes through `m`; `None` when the three points are (nearly) collinear or two
/// of them coincide – the edge is then a straight line.
pub fn arc_through(a: Point, m: Point, b: Point) -> Option<ArcEdge> {
    let c = cross(b - a, m - a);
    if a == b || m == a || m == b || c == 0 {
        return None;
    }
    let (ax, ay) = f(a);
    let (bx, by) = f(b);
    let (mx, my) = f(m);
    let d = 2.0 * (ax * (my - by) + mx * (by - ay) + bx * (ay - my));
    // sagitta below a tenth of an internal unit: a line for every purpose
    let chord = (bx - ax).hypot(by - ay);
    if d.abs() < 1e-9 || (c as f64).abs() / chord < 0.1 {
        return None;
    }
    let (a2, m2, b2) = (ax * ax + ay * ay, mx * mx + my * my, bx * bx + by * by);
    let ux = (a2 * (my - by) + m2 * (by - ay) + b2 * (ay - my)) / d;
    let uy = (a2 * (bx - mx) + m2 * (ax - bx) + b2 * (mx - ax)) / d;
    if !ux.is_finite() || !uy.is_finite() || ux.abs() > 1e17 || uy.abs() > 1e17 {
        return None;
    }
    // `m` right of a→b: the path a → m → b turns left = counter-clockwise
    Some(ArcEdge {
        center: r(ux, uy),
        ccw: c < 0,
    })
}

/// Do the closed segments `p1 p2` and `p3 p4` share a point (touching counts)? Exact.
pub fn segments_touch(p1: Point, p2: Point, p3: Point, p4: Point) -> bool {
    fn sgn(v: i128) -> i8 {
        (v > 0) as i8 - (v < 0) as i8
    }
    fn on(a: Point, b: Point, p: Point) -> bool {
        p.x >= a.x.min(b.x) && p.x <= a.x.max(b.x) && p.y >= a.y.min(b.y) && p.y <= a.y.max(b.y)
    }
    let d1 = sgn(cross(p4 - p3, p1 - p3));
    let d2 = sgn(cross(p4 - p3, p2 - p3));
    let d3 = sgn(cross(p2 - p1, p3 - p1));
    let d4 = sgn(cross(p2 - p1, p4 - p1));
    if d1 * d2 < 0 && d3 * d4 < 0 {
        return true;
    }
    (d1 == 0 && on(p3, p4, p1))
        || (d2 == 0 && on(p3, p4, p2))
        || (d3 == 0 && on(p1, p2, p3))
        || (d4 == 0 && on(p1, p2, p4))
}

/// Intersection of the infinite lines `a1 a2` and `b1 b2` (rounded); `None` when (nearly) parallel.
fn line_x(a1: Point, a2: Point, b1: Point, b2: Point) -> Option<Point> {
    let da = a2 - a1;
    let db = b2 - b1;
    let den = cross(da, db);
    if den == 0 {
        return None;
    }
    let t = cross(b1 - a1, db) as f64 / den as f64;
    if !t.is_finite() || t.abs() > 1e6 {
        return None;
    }
    let (x, y) = f(a1);
    Some(r(x + t * da.x as f64, y + t * da.y as f64))
}

/// Rounded corner at `v` between the straight edges towards `p` and `n`: the two points `d` away from `v` on them and
/// the arc edge (leaving the first point) that is tangent to both edges. `None` for a straight or folded corner, a
/// `d` below one unit or an edge shorter than `d`.
pub fn fillet(p: Point, v: Point, n: Point, d: f64) -> Option<(Point, Point, ArcEdge)> {
    let (dp, dn) = (p - v, n - v);
    let (lp, ln) = (dp.len(), dn.len());
    let turn = cross(-dp, dn);
    if turn == 0 || d < 1.0 || lp + 0.5 < d || ln + 0.5 < d {
        return None;
    }
    let (u1, u2) = (
        (dp.x as f64 / lp, dp.y as f64 / lp),
        (dn.x as f64 / ln, dn.y as f64 / ln),
    );
    let (vx, vy) = f(v);
    let a = r(vx + u1.0 * d, vy + u1.1 * d);
    let b = r(vx + u2.0 * d, vy + u2.1 * d);
    let (bx, by) = (u1.0 + u2.0, u1.1 + u2.1);
    let bl = bx.hypot(by);
    if a == b || bl < 1e-9 {
        return None;
    }
    let cosa = (bx * u1.0 + by * u1.1) / bl;
    if cosa < 1e-6 {
        return None;
    }
    let dist = d / cosa;
    Some((
        a,
        b,
        ArcEdge {
            center: r(vx + bx / bl * dist, vy + by / bl * dist),
            ccw: turn > 0,
        },
    ))
}

impl Contour {
    fn nx(&self, i: usize) -> usize {
        (i + 1) % self.vertices.len()
    }
    fn pv(&self, i: usize) -> usize {
        (i + self.vertices.len() - 1) % self.vertices.len()
    }
    /// End point of edge `i` (= the next vertex).
    pub fn edge_end(&self, i: usize) -> Point {
        self.vertices[self.nx(i)].p
    }
    /// Signed sweep of edge `i` in radians when it is an arc.
    pub fn edge_sweep(&self, i: usize) -> Option<f64> {
        let v = self.vertices[i];
        v.arc
            .map(|a| arc_sweep(a.center, v.p, self.edge_end(i), a.ccw))
    }
    /// Length of edge `i` (arc length for an arc), internal units.
    pub fn edge_len(&self, i: usize) -> f64 {
        let v = self.vertices[i];
        match v.arc {
            None => (self.edge_end(i) - v.p).len(),
            Some(a) => {
                (v.p - a.center).len() * arc_sweep(a.center, v.p, self.edge_end(i), a.ccw).abs()
            }
        }
    }
    /// Middle of edge `i` – on the arc for an arc edge (where the edge handle sits).
    pub fn edge_mid(&self, i: usize) -> Point {
        let v = self.vertices[i];
        let e = self.edge_end(i);
        match v.arc {
            None => r(
                (v.p.x as f64 + e.x as f64) / 2.0,
                (v.p.y as f64 + e.y as f64) / 2.0,
            ),
            Some(a) => {
                let rad = (v.p - a.center).len();
                let a0 = ((v.p.y - a.center.y) as f64).atan2((v.p.x - a.center.x) as f64);
                let t = a0 + arc_sweep(a.center, v.p, e, a.ccw) / 2.0;
                r(
                    a.center.x as f64 + rad * t.cos(),
                    a.center.y as f64 + rad * t.sin(),
                )
            }
        }
    }
    /// The point of edge `i` nearest to `p` and its distance. For an arc: the radial projection when it falls inside
    /// the sweep, else the nearer end.
    pub fn edge_nearest(&self, i: usize, p: Point) -> (Point, f64) {
        let v = self.vertices[i];
        let e = self.edge_end(i);
        let q = match v.arc {
            None => {
                let d = e - v.p;
                let l2 = dot(d, d);
                if l2 == 0 {
                    v.p
                } else {
                    let t = (dot(p - v.p, d) as f64 / l2 as f64).clamp(0.0, 1.0);
                    r(v.p.x as f64 + t * d.x as f64, v.p.y as f64 + t * d.y as f64)
                }
            }
            Some(a) => self.on_arc(i, a, p).unwrap_or_else(|| {
                if (p - v.p).len() <= (p - e).len() {
                    v.p
                } else {
                    e
                }
            }),
        };
        (q, (p - q).len())
    }
    /// Edge nearest to `p`: (edge index, point on it, distance). `None` for an empty contour.
    pub fn nearest_edge(&self, p: Point) -> Option<(usize, Point, f64)> {
        (0..self.vertices.len())
            .map(|i| {
                let (q, d) = self.edge_nearest(i, p);
                (i, q, d)
            })
            .min_by(|x, y| x.2.total_cmp(&y.2))
    }
    /// Radial projection of `p` onto arc edge `i` when it lies strictly inside the sweep.
    fn on_arc(&self, i: usize, a: ArcEdge, p: Point) -> Option<Point> {
        let v = self.vertices[i];
        let e = self.edge_end(i);
        let rad = (v.p - a.center).len();
        let dp = p - a.center;
        let l = dp.len();
        if l < 1.0 || rad < 1.0 {
            return None;
        }
        let q = r(
            a.center.x as f64 + dp.x as f64 * rad / l,
            a.center.y as f64 + dp.y as f64 * rad / l,
        );
        if q == v.p || q == e {
            return None;
        }
        let whole = arc_sweep(a.center, v.p, e, a.ccw).abs();
        let part = arc_sweep(a.center, v.p, q, a.ccw).abs();
        (part < whole).then_some(q)
    }

    /// New vertex on edge `edge` at (the edge's point nearest to) `p`; returns its index (`edge + 1`). On an arc the
    /// vertex is put ON the arc and both halves stay arcs of the same circle. `None` when the point would coincide
    /// with an end of the edge.
    pub fn insert_vertex(&mut self, edge: usize, p: Point) -> Option<usize> {
        if edge >= self.vertices.len() {
            return None;
        }
        let v = self.vertices[edge];
        let e = self.edge_end(edge);
        let nv = match v.arc {
            None => {
                if p == v.p || p == e {
                    return None;
                }
                Vertex::line(p)
            }
            Some(a) => Vertex {
                p: self.on_arc(edge, a, p)?,
                arc: Some(a),
            },
        };
        self.vertices.insert(edge + 1, nv);
        Some(edge + 1)
    }

    /// Remove vertex `i`; its two edges become one. Refused when fewer than 3 vertices would stay. The joined edge
    /// is straight unless both edges were arcs of one circle.
    pub fn remove_vertex(&mut self, i: usize) -> bool {
        let n = self.vertices.len();
        if i >= n || n <= 3 {
            return false;
        }
        let p = self.pv(i);
        let same_circle = match (self.vertices[p].arc, self.vertices[i].arc) {
            (Some(a), Some(b)) => a.ccw == b.ccw && (a.center - b.center).len() <= 2.0,
            _ => false,
        };
        if !same_circle {
            self.vertices[p].arc = None;
        }
        self.vertices.remove(i);
        true
    }

    /// Sweeps of the arc edges that end / start at vertex `i` (to refit them after the vertex moved).
    fn sweeps_at(&self, i: usize) -> (Option<f64>, Option<f64>) {
        (self.edge_sweep(self.pv(i)), self.edge_sweep(i))
    }
    /// Refit edge `i` to `sweep` after an end moved (an arc that cannot be kept becomes a line).
    fn refit(&mut self, i: usize, sweep: Option<f64>) {
        if let Some(s) = sweep {
            let a = self.vertices[i].p;
            let b = self.edge_end(i);
            self.vertices[i].arc = arc_center_for_sweep(a, b, s).map(|center| ArcEdge {
                center,
                ccw: s > 0.0,
            });
        }
    }

    /// Move vertex `i` to `p`. Arc edges at the vertex keep their sweep angle.
    pub fn move_vertex(&mut self, i: usize, p: Point) -> bool {
        if i >= self.vertices.len() {
            return false;
        }
        let (sp, sn) = self.sweeps_at(i);
        self.vertices[i].p = p;
        let pv = self.pv(i);
        self.refit(pv, sp);
        self.refit(i, sn);
        true
    }

    /// Slide edge `i` by the part of `delta` that is perpendicular to it. The neighbouring straight edges keep
    /// their DIRECTION (their lengths change); a neighbour that is an arc or parallel to the edge follows with its
    /// end instead. An arc edge is translated by the whole `delta`. Refused (contour untouched) when the edge
    /// would collapse or turn round.
    pub fn move_edge(&mut self, i: usize, delta: Point) -> bool {
        let n = self.vertices.len();
        if i >= n || n < 2 {
            return false;
        }
        let j = self.nx(i);
        let (a, b) = (self.vertices[i].p, self.vertices[j].p);
        let before = self.clone();
        let (sp, _) = self.sweeps_at(i);
        let (_, sn) = self.sweeps_at(j);
        if let Some(arc) = self.vertices[i].arc {
            self.vertices[i].p = a + delta;
            self.vertices[j].p = b + delta;
            self.vertices[i].arc = Some(ArcEdge {
                center: arc.center + delta,
                ccw: arc.ccw,
            });
        } else {
            let d = b - a;
            let l2 = dot(d, d);
            if l2 == 0 {
                return false;
            }
            let nrm = Point::new(-d.y, d.x);
            let t = dot(delta, nrm) as f64 / l2 as f64;
            let shift = r(t * nrm.x as f64, t * nrm.y as f64);
            if shift == Point::ORIGIN {
                return true;
            }
            let (a1, b1) = (a + shift, b + shift);
            let p = self.pv(i);
            let k = self.nx(j);
            let na = match self.vertices[p].arc {
                None if p != i && p != j => line_x(self.vertices[p].p, a, a1, b1).unwrap_or(a1),
                _ => a1,
            };
            let nb = match self.vertices[j].arc {
                None if k != i && k != j => line_x(b, self.vertices[k].p, a1, b1).unwrap_or(b1),
                _ => b1,
            };
            if dot(nb - na, d) <= 0 {
                return false;
            }
            self.vertices[i].p = na;
            self.vertices[j].p = nb;
        }
        let p = self.pv(i);
        if p != i && p != j {
            self.refit(p, sp);
        }
        if j != i && self.nx(j) != j {
            self.refit(j, sn);
        }
        if self.vertices[i].p == self.vertices[j].p {
            *self = before;
            return false;
        }
        true
    }

    /// Bend edge `i` into the arc through `through` (the reference's "Incurvate"); a point on the chord makes the
    /// edge straight again.
    pub fn set_edge_arc(&mut self, i: usize, through: Point) -> bool {
        if i >= self.vertices.len() {
            return false;
        }
        let a = self.vertices[i].p;
        let b = self.edge_end(i);
        if a == b {
            return false;
        }
        self.vertices[i].arc = arc_through(a, through, b);
        true
    }

    /// Make edge `i` the arc that sweeps `deg` degrees from its start to its end (counter-clockwise positive, as
    /// [`Contour::edge_sweep`] reports it); 0 makes the edge straight. Refused for |deg| ≥ 360 (no such arc between
    /// two different points) and for an edge without length. The vertices stay where they are.
    pub fn set_edge_sweep(&mut self, i: usize, deg: f64) -> bool {
        if i >= self.vertices.len() || !deg.is_finite() || deg.abs() >= 360.0 {
            return false;
        }
        if deg.abs() < 1e-6 {
            return self.set_edge_line(i);
        }
        let a = self.vertices[i].p;
        let b = self.edge_end(i);
        if a == b {
            return false;
        }
        self.vertices[i].arc = arc_center_for_sweep(a, b, deg.to_radians()).map(|center| ArcEdge {
            center,
            ccw: deg > 0.0,
        });
        true
    }

    /// Make edge `i` a straight line.
    pub fn set_edge_line(&mut self, i: usize) -> bool {
        if i >= self.vertices.len() {
            return false;
        }
        self.vertices[i].arc = None;
        true
    }

    /// Cut corner `i`: the vertex is replaced by two vertices `d` away from it along its two (straight) edges,
    /// joined by a straight edge (`arc == false`) or by the arc tangent to both edges (`arc == true`). Refused when
    /// an edge at the corner is an arc, is not longer than `d`, or the corner is straight.
    pub fn mitre_vertex(&mut self, i: usize, d: Coord, arc: bool) -> bool {
        let n = self.vertices.len();
        if i >= n || n < 3 || d <= 0 {
            return false;
        }
        let p = self.pv(i);
        let k = self.nx(i);
        if self.vertices[p].arc.is_some() || self.vertices[i].arc.is_some() {
            return false;
        }
        let v = self.vertices[i].p;
        let (dp, dn) = (self.vertices[p].p - v, self.vertices[k].p - v);
        let (lp, ln) = (dp.len(), dn.len());
        let turn = cross(-dp, dn);
        let df = d as f64;
        if turn == 0 || lp <= df + 0.5 || ln <= df + 0.5 {
            return false;
        }
        let (u1, u2) = (
            (dp.x as f64 / lp, dp.y as f64 / lp),
            (dn.x as f64 / ln, dn.y as f64 / ln),
        );
        let (vx, vy) = f(v);
        let a = r(vx + u1.0 * df, vy + u1.1 * df);
        let b = r(vx + u2.0 * df, vy + u2.1 * df);
        if a == b || a == self.vertices[p].p || b == self.vertices[k].p {
            return false;
        }
        let edge = if arc {
            match fillet(self.vertices[p].p, v, self.vertices[k].p, df) {
                Some((_, _, e)) => Some(e),
                None => return false,
            }
        } else {
            None
        };
        self.vertices[i] = Vertex { p: a, arc: edge };
        self.vertices.insert(i + 1, Vertex::line(b));
        true
    }

    /// The contour without zero-length straight edges and without the middle vertex of two straight edges that lie
    /// on one line (a spike that folds back onto itself goes too). Arcs are kept as they are.
    pub fn normalised(&self) -> Contour {
        let mut v = self.vertices.clone();
        loop {
            let n = v.len();
            if n < 2 {
                break;
            }
            let mut drop = None;
            for i in 0..n {
                let (p, k) = ((i + n - 1) % n, (i + 1) % n);
                if v[i].arc.is_none() && v[i].p == v[k].p {
                    // zero-length straight edge i → k: vertex i goes, the edge that ended in it now ends in k
                    drop = Some(i);
                    break;
                }
                if n > 2
                    && v[p].arc.is_none()
                    && v[i].arc.is_none()
                    && cross(v[i].p - v[p].p, v[k].p - v[i].p) == 0
                {
                    drop = Some(i);
                    break;
                }
            }
            match drop {
                Some(i) => {
                    v.remove(i);
                }
                None => break,
            }
        }
        Contour { vertices: v }
    }

    /// The outline as points with the index of the edge each point starts (arcs split within `tol`), doubled points
    /// dropped.
    fn flat_indexed(&self, tol: Coord) -> Vec<(Point, usize)> {
        let n = self.vertices.len();
        let mut out: Vec<(Point, usize)> = Vec::with_capacity(n);
        for i in 0..n {
            let v = self.vertices[i];
            out.push((v.p, i));
            if let Some(a) = v.arc {
                let e = self.vertices[(i + 1) % n].p;
                out.extend(
                    crate::shape::arc_points(a.center, v.p, e, a.ccw, tol)
                        .into_iter()
                        .map(|q| (q, i)),
                );
            }
        }
        out.dedup_by(|b, a| a.0 == b.0);
        while out.len() > 1 && out.first().map(|x| x.0) == out.last().map(|x| x.0) {
            out.pop();
        }
        out
    }

    /// Edges (indices, ascending) that make the outline NOT simple: two edges that cross or touch outside a shared
    /// corner, and neighbours that fold back onto each other. Empty for a simple outline – and for one with fewer
    /// than three corners, which [`Contour::is_simple`] refuses separately.
    pub fn bad_edges(&self, tol: Coord) -> Vec<usize> {
        let pts = self.flat_indexed(tol);
        let n = pts.len();
        let mut bad = std::collections::BTreeSet::new();
        if n < 3 {
            return Vec::new();
        }
        let seg = |i: usize| (pts[i].0, pts[(i + 1) % n].0);
        for i in 0..n {
            let (a, b) = seg(i);
            for j in i + 1..n {
                let (c, d) = seg(j);
                let adjacent = j == i + 1 || (i == 0 && j == n - 1);
                let hit = if adjacent {
                    // (first, second) in path order; they share first's end
                    let (f1, f2, s2) = if j == i + 1 { (a, b, d) } else { (c, d, b) };
                    let (d1, d2) = (f2 - f1, s2 - f2);
                    cross(d1, d2) == 0 && dot(d1, d2) < 0
                } else {
                    segments_touch(a, b, c, d)
                };
                if hit {
                    bad.insert(pts[i].1);
                    bad.insert(pts[j].1);
                }
            }
        }
        bad.into_iter().collect()
    }

    /// Is the outline a simple closed curve: at least three corners after flattening (arcs within `tol`), no two
    /// edges touching except neighbours in their shared corner, no fold-back?
    pub fn is_simple(&self, tol: Coord) -> bool {
        self.flat_indexed(tol).len() >= 3 && self.bad_edges(tol).is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::{mm, Rect};

    fn sq() -> Contour {
        Contour::rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(10.0, 10.0)))
    }
    fn pts(c: &Contour) -> Vec<(f64, f64)> {
        c.vertices
            .iter()
            .map(|v| (crate::units::to_mm(v.p.x), crate::units::to_mm(v.p.y)))
            .collect()
    }
    fn near(a: Point, b: Point, tol: Coord) -> bool {
        (a - b).len() <= tol as f64
    }

    /// A typed sweep angle (the Outline Vertices grid): the edge becomes the arc of that sweep between the same
    /// two corners, 0 makes it straight, a full turn is refused.
    #[test]
    fn set_edge_sweep_by_angle() {
        let mut c = sq();
        assert!(c.set_edge_sweep(0, 90.0));
        let s = c.edge_sweep(0).expect("an arc");
        assert!((s.to_degrees() - 90.0).abs() < 1e-3, "{}", s.to_degrees());
        // counter-clockwise from (0,0) to (10,0): the arc bulges below the bottom edge
        assert!(c.edge_mid(0).y < 0, "{:?}", c.edge_mid(0));
        assert_eq!(pts(&c), pts(&sq()), "the corners stay");
        assert!(c.set_edge_sweep(0, -180.0));
        assert!((c.edge_sweep(0).unwrap().to_degrees() + 180.0).abs() < 1e-3);
        assert!(near(c.edge_mid(0), Point::mm(5.0, 5.0), mm(0.001)));
        assert!(c.set_edge_sweep(0, 0.0));
        assert_eq!(c, sq());
        assert!(!c.set_edge_sweep(0, 360.0) && !c.set_edge_sweep(9, 10.0));
        assert!(!c.set_edge_sweep(0, f64::NAN));
        assert_eq!(c, sq());
    }

    #[test]
    fn insert_and_remove_vertex_on_lines() {
        let mut c = sq();
        assert_eq!(c.insert_vertex(0, Point::mm(5.0, 0.0)), Some(1));
        assert_eq!(c.len(), 5);
        assert_eq!(c.vertices[1].p, Point::mm(5.0, 0.0));
        // an end of the edge is not a new vertex
        assert_eq!(c.insert_vertex(0, Point::mm(0.0, 0.0)), None);
        assert_eq!(c.insert_vertex(9, Point::mm(1.0, 1.0)), None);
        assert!(c.remove_vertex(1));
        assert_eq!(c, sq());
        // a square keeps 4 → 3, a triangle refuses
        assert!(c.remove_vertex(0));
        assert_eq!(c.len(), 3);
        assert!(!c.remove_vertex(0));
        assert_eq!(c.len(), 3);
    }

    #[test]
    fn insert_vertex_on_an_arc_keeps_the_circle() {
        let mut c = Contour::circle(Point::mm(0.0, 0.0), mm(5.0));
        // a point off the circle is projected onto the upper half (edge 0 runs ccw from +x to −x)
        let i = c.insert_vertex(0, Point::mm(0.0, 9.0)).unwrap();
        assert_eq!(i, 1);
        assert!(near(c.vertices[1].p, Point::mm(0.0, 5.0), 2));
        assert_eq!(c.vertices[0].arc, c.vertices[1].arc);
        assert!((c.signed_area() - std::f64::consts::PI * (mm(5.0) as f64).powi(2)).abs() < 1e9);
        // a point under the centre is not on edge 0
        assert_eq!(c.insert_vertex(0, Point::mm(0.0, -3.0)), None);
        // removing it again joins the two arcs of one circle into an arc
        let mut d = c.clone();
        d.vertices.push(Vertex::line(Point::mm(6.0, -6.0)));
        assert!(d.remove_vertex(1));
        assert!(d.vertices[0].arc.is_some());
    }

    #[test]
    fn move_vertex_keeps_the_sweep_of_arcs() {
        // quarter circle (90° ccw) from (10, 0) to (0, 10) around the origin, closed over the origin
        let mut c = Contour {
            vertices: vec![
                Vertex {
                    p: Point::mm(10.0, 0.0),
                    arc: Some(ArcEdge {
                        center: Point::ORIGIN,
                        ccw: true,
                    }),
                },
                Vertex::line(Point::mm(0.0, 10.0)),
                Vertex::line(Point::ORIGIN),
            ],
        };
        let s0 = c.edge_sweep(0).unwrap();
        assert!((s0 - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
        assert!(c.move_vertex(1, Point::mm(0.0, 20.0)));
        let s1 = c.edge_sweep(0).unwrap();
        assert!((s1 - s0).abs() < 1e-6, "{s1}");
        let a = c.vertices[0].arc.unwrap();
        let (r0, r1) = (
            (c.vertices[0].p - a.center).len(),
            (c.vertices[1].p - a.center).len(),
        );
        assert!((r0 - r1).abs() < 4.0);
        // straight edges just follow
        let mut q = sq();
        q.move_vertex(2, Point::mm(12.0, 13.0));
        assert_eq!(pts(&q)[2], (12.0, 13.0));
        assert!(!q.move_vertex(7, Point::ORIGIN));
    }

    #[test]
    fn move_edge_keeps_the_neighbour_directions() {
        // trapezium: bottom 0..10, top 3..7 at y = 4 → sliding the top edge up runs along the slanted sides
        let mut c = Contour::from_points([
            Point::mm(0.0, 0.0),
            Point::mm(10.0, 0.0),
            Point::mm(7.0, 4.0),
            Point::mm(3.0, 4.0),
        ]);
        // the x part of the drag is along the edge and is ignored
        assert!(c.move_edge(2, Point::mm(5.0, 1.0)));
        assert_eq!(
            pts(&c),
            vec![(0.0, 0.0), (10.0, 0.0), (6.25, 5.0), (3.75, 5.0)]
        );
        // sliding it past the apex of the two sides (y = 6.67) would turn the edge round: refused, nothing changed
        let before = c.clone();
        assert!(!c.move_edge(2, Point::mm(0.0, 4.0)));
        assert_eq!(c, before);
        // a square: the edge slides, the neighbours stretch
        let mut s = sq();
        assert!(s.move_edge(1, Point::mm(2.0, 7.0)));
        assert_eq!(
            pts(&s),
            vec![(0.0, 0.0), (12.0, 0.0), (12.0, 10.0), (0.0, 10.0)]
        );
        // a drag along the edge only: nothing to do, still fine
        assert!(s.move_edge(1, Point::mm(0.0, 3.0)));
        assert_eq!(pts(&s)[1], (12.0, 0.0));
    }

    #[test]
    fn move_edge_of_an_arc_translates_it() {
        let mut c = Contour {
            vertices: vec![
                Vertex::line(Point::mm(0.0, 0.0)),
                Vertex {
                    p: Point::mm(10.0, 0.0),
                    arc: Some(ArcEdge {
                        center: Point::mm(10.0, 5.0),
                        ccw: true,
                    }),
                },
                Vertex::line(Point::mm(10.0, 10.0)),
                Vertex::line(Point::mm(0.0, 10.0)),
            ],
        };
        assert!(c.move_edge(1, Point::mm(1.0, 2.0)));
        assert_eq!(c.vertices[1].p, Point::mm(11.0, 2.0));
        assert_eq!(c.vertices[2].p, Point::mm(11.0, 12.0));
        assert_eq!(c.vertices[1].arc.unwrap().center, Point::mm(11.0, 7.0));
        // a straight edge next to an arc: the far end slides along its own neighbour, the arc end follows the
        // shifted line and the arc keeps its half turn (its centre moves with the ends)
        let mut d = Contour {
            vertices: vec![
                Vertex::line(Point::mm(0.0, 0.0)),
                Vertex {
                    p: Point::mm(10.0, 0.0),
                    arc: Some(ArcEdge {
                        center: Point::mm(10.0, 5.0),
                        ccw: true,
                    }),
                },
                Vertex::line(Point::mm(10.0, 10.0)),
                Vertex::line(Point::mm(0.0, 10.0)),
            ],
        };
        assert!(d.move_edge(0, Point::mm(3.0, -1.0)));
        assert_eq!(
            pts(&d),
            vec![(0.0, -1.0), (10.0, -1.0), (10.0, 10.0), (0.0, 10.0)]
        );
        assert_eq!(d.vertices[1].arc.unwrap().center, Point::mm(10.0, 4.5));
        assert!((d.edge_sweep(1).unwrap() - std::f64::consts::PI).abs() < 1e-6);
    }

    #[test]
    fn incurvate_and_back() {
        let mut c = sq();
        // bottom edge bulged downwards through (5, −2): outside the square = area grows
        assert!(c.set_edge_arc(0, Point::mm(5.0, -2.0)));
        let a = c.vertices[0].arc.unwrap();
        assert!(a.ccw);
        // circle through (0,0), (10,0), (5,−2): centre (5, 5.25)
        assert!(near(a.center, Point::mm(5.0, 5.25), 2));
        assert!(c.signed_area() > sq().signed_area());
        assert!(near(c.edge_mid(0), Point::mm(5.0, -2.0), 4));
        assert!(c.is_simple(mm(0.01)));
        // bulged inwards: clockwise, area shrinks
        assert!(c.set_edge_arc(0, Point::mm(5.0, 2.0)));
        assert!(!c.vertices[0].arc.unwrap().ccw);
        assert!(c.signed_area() < sq().signed_area());
        // through a point of the chord: a line again
        assert!(c.set_edge_arc(0, Point::mm(4.0, 0.0)));
        assert_eq!(c, sq());
        assert!(c.set_edge_arc(1, Point::mm(12.0, 5.0)));
        assert!(c.set_edge_line(1));
        assert_eq!(c, sq());
    }

    #[test]
    fn mitre_with_a_line_and_with_an_arc() {
        let mut c = sq();
        assert!(c.mitre_vertex(1, mm(2.0), false));
        assert_eq!(
            pts(&c),
            vec![
                (0.0, 0.0),
                (8.0, 0.0),
                (10.0, 2.0),
                (10.0, 10.0),
                (0.0, 10.0)
            ]
        );
        assert!(
            (c.signed_area() - (mm(10.0) as f64).powi(2) + (mm(2.0) as f64).powi(2) / 2.0).abs()
                < 1e6
        );
        let mut a = sq();
        assert!(a.mitre_vertex(1, mm(2.0), true));
        let e = a.vertices[1].arc.unwrap();
        assert_eq!(e.center, Point::mm(8.0, 2.0));
        assert!(e.ccw);
        assert!((a.edge_sweep(1).unwrap() - std::f64::consts::FRAC_PI_2).abs() < 1e-9);
        // the rounded corner removes r² (1 − π / 4)
        let want = (mm(10.0) as f64).powi(2)
            - (mm(2.0) as f64).powi(2) * (1.0 - std::f64::consts::FRAC_PI_4);
        assert!((a.signed_area() - want).abs() < 1e9);
        assert!(a.is_simple(mm(0.01)));
        // a clockwise outline rounds the other way
        let mut cw = Contour::from_points(sq().vertices.iter().rev().map(|v| v.p));
        assert!(cw.mitre_vertex(1, mm(2.0), true));
        assert!(!cw.vertices[1].arc.unwrap().ccw);
        // refused: as long as an edge, a straight corner, a corner at an arc
        let mut s = sq();
        assert!(!s.mitre_vertex(0, mm(10.0), false));
        assert!(!s.mitre_vertex(0, 0, false));
        s.insert_vertex(0, Point::mm(5.0, 0.0));
        assert!(!s.mitre_vertex(1, mm(1.0), true));
        assert!(!a.mitre_vertex(1, mm(0.5), false));
        assert!(!a.mitre_vertex(2, mm(0.5), false));
    }

    #[test]
    fn normalised_drops_what_is_not_a_corner() {
        let c = Contour::from_points([
            Point::mm(0.0, 0.0),
            Point::mm(5.0, 0.0), // on the bottom edge
            Point::mm(10.0, 0.0),
            Point::mm(10.0, 0.0), // twice
            Point::mm(10.0, 10.0),
            Point::mm(10.0, 14.0), // a spike up and back
            Point::mm(10.0, 10.0),
            Point::mm(0.0, 10.0),
        ]);
        assert_eq!(c.normalised(), sq());
        assert_eq!(sq().normalised(), sq());
        // arcs stay: a full circle of two half arcs has no corner to drop
        let k = Contour::circle(Point::ORIGIN, mm(1.0));
        assert_eq!(k.normalised(), k);
        // a flat outline shrinks to nothing a pour could use
        let flat = Contour::from_points([
            Point::mm(0.0, 0.0),
            Point::mm(5.0, 0.0),
            Point::mm(9.0, 0.0),
        ]);
        assert!(flat.normalised().len() < 3);
    }

    #[test]
    fn simple_or_not() {
        let t = mm(0.01);
        assert!(sq().is_simple(t));
        assert!(Contour::circle(Point::ORIGIN, mm(3.0)).is_simple(t));
        assert!(Contour::from_points([
            Point::mm(0.0, 0.0),
            Point::mm(4.0, 0.0),
            Point::mm(0.0, 3.0)
        ])
        .is_simple(t));
        // bow tie: two edges cross
        let bow = Contour::from_points([
            Point::mm(0.0, 0.0),
            Point::mm(10.0, 10.0),
            Point::mm(10.0, 0.0),
            Point::mm(0.0, 10.0),
        ]);
        assert!(!bow.is_simple(t));
        // a corner touching another edge
        let touch = Contour::from_points([
            Point::mm(0.0, 0.0),
            Point::mm(10.0, 0.0),
            Point::mm(10.0, 10.0),
            Point::mm(5.0, 0.0),
            Point::mm(0.0, 10.0),
        ]);
        assert!(!touch.is_simple(t));
        // collinear overlap of two edges that are not neighbours
        let over = Contour::from_points([
            Point::mm(0.0, 0.0),
            Point::mm(10.0, 0.0),
            Point::mm(10.0, 5.0),
            Point::mm(8.0, 0.0),
            Point::mm(2.0, 0.0),
            Point::mm(0.0, 5.0),
        ]);
        assert!(!over.is_simple(t));
        // fold-back, too few corners, all on one line, a doubled point alone is tolerated
        assert!(!Contour::from_points([
            Point::mm(0.0, 0.0),
            Point::mm(10.0, 0.0),
            Point::mm(10.0, 10.0),
            Point::mm(10.0, 0.0)
        ])
        .is_simple(t));
        assert!(!Contour::from_points([Point::mm(0.0, 0.0), Point::mm(10.0, 0.0)]).is_simple(t));
        assert!(!Contour::from_points([
            Point::mm(0.0, 0.0),
            Point::mm(5.0, 0.0),
            Point::mm(10.0, 0.0)
        ])
        .is_simple(t));
        assert!(!Contour::default().is_simple(t));
        let mut dbl = sq();
        dbl.vertices.insert(1, dbl.vertices[1]);
        assert!(dbl.is_simple(t));
        // an arc bulged across the opposite edge
        let mut c = sq();
        c.set_edge_arc(0, Point::mm(5.0, 12.0));
        assert!(!c.is_simple(t));
    }

    #[test]
    fn bad_edges_name_the_culprits() {
        let t = mm(0.01);
        assert!(sq().bad_edges(t).is_empty());
        let bow = Contour::from_points([
            Point::mm(0.0, 0.0),
            Point::mm(10.0, 10.0),
            Point::mm(10.0, 0.0),
            Point::mm(0.0, 10.0),
        ]);
        assert_eq!(bow.bad_edges(t), vec![0, 2]);
        // the bulged bottom edge leaves the square on every side: the arc and the three edges it crosses
        let mut c = sq();
        c.set_edge_arc(0, Point::mm(5.0, 12.0));
        assert_eq!(c.bad_edges(t), vec![0, 1, 2, 3]);
        // a bulge that stays inside the square is fine (its deepest point is a semicircle's)
        let mut c = sq();
        c.set_edge_arc(0, Point::mm(5.0, 4.0));
        assert!(c.bad_edges(t).is_empty());
        // a spike: the two edges of the fold
        let spike = Contour::from_points([
            Point::mm(0.0, 0.0),
            Point::mm(10.0, 0.0),
            Point::mm(10.0, 10.0),
            Point::mm(10.0, 0.0),
        ]);
        assert!(!spike.bad_edges(t).is_empty());
        let f = fillet(
            Point::mm(0.0, 0.0),
            Point::mm(10.0, 0.0),
            Point::mm(10.0, 10.0),
            mm(3.0) as f64,
        )
        .unwrap();
        assert_eq!(
            (f.0, f.1, f.2.center, f.2.ccw),
            (
                Point::mm(7.0, 0.0),
                Point::mm(10.0, 3.0),
                Point::mm(7.0, 3.0),
                true
            )
        );
        // the whole of a leg may be used, more may not
        assert!(fillet(
            Point::mm(0.0, 0.0),
            Point::mm(10.0, 0.0),
            Point::mm(10.0, 10.0),
            mm(10.0) as f64
        )
        .is_some());
        assert!(fillet(
            Point::mm(0.0, 0.0),
            Point::mm(10.0, 0.0),
            Point::mm(10.0, 10.0),
            mm(10.1) as f64
        )
        .is_none());
        assert!(fillet(
            Point::mm(0.0, 0.0),
            Point::mm(10.0, 0.0),
            Point::mm(20.0, 0.0),
            mm(1.0) as f64
        )
        .is_none());
    }

    #[test]
    fn nearest_edge_and_lengths() {
        let c = sq();
        let (i, q, d) = c.nearest_edge(Point::mm(4.0, -1.0)).unwrap();
        assert_eq!((i, q), (0, Point::mm(4.0, 0.0)));
        assert!((d - mm(1.0) as f64).abs() < 1.0);
        assert_eq!(
            c.nearest_edge(Point::mm(11.0, 12.0)).unwrap().1,
            Point::mm(10.0, 10.0)
        );
        assert!((c.edge_len(0) - mm(10.0) as f64).abs() < 1.0);
        assert_eq!(c.edge_mid(3), Point::mm(0.0, 5.0));
        let k = Contour::circle(Point::ORIGIN, mm(2.0));
        assert!((k.edge_len(0) - std::f64::consts::PI * mm(2.0) as f64).abs() < 10.0);
        assert!(near(k.edge_mid(0), Point::mm(0.0, 2.0), 2));
        assert!(near(k.edge_mid(1), Point::mm(0.0, -2.0), 2));
        let (i, q, _) = k.nearest_edge(Point::mm(0.0, -7.0)).unwrap();
        assert_eq!(i, 1);
        assert!(near(q, Point::mm(0.0, -2.0), 2));
        assert!(Contour::default().nearest_edge(Point::ORIGIN).is_none());
    }

    #[test]
    fn arc_helpers() {
        // half turn: the centre is the middle of the chord; a full turn (and more) has no centre
        assert_eq!(
            arc_center_for_sweep(
                Point::mm(0.0, 0.0),
                Point::mm(2.0, 0.0),
                std::f64::consts::PI
            ),
            Some(Point::mm(1.0, 0.0))
        );
        assert_eq!(
            arc_center_for_sweep(
                Point::mm(0.0, 0.0),
                Point::mm(2.0, 0.0),
                std::f64::consts::TAU
            ),
            None
        );
        // 90° ccw from (1, 0) to (0, 1): centre at the origin; cw: mirrored over the chord
        let c = arc_center_for_sweep(
            Point::mm(1.0, 0.0),
            Point::mm(0.0, 1.0),
            std::f64::consts::FRAC_PI_2,
        )
        .unwrap();
        assert!(near(c, Point::ORIGIN, 2));
        let c = arc_center_for_sweep(
            Point::mm(1.0, 0.0),
            Point::mm(0.0, 1.0),
            -std::f64::consts::FRAC_PI_2,
        )
        .unwrap();
        assert!(near(c, Point::mm(1.0, 1.0), 2));
        // 270° ccw: the centre is on the other side of the chord
        let c = arc_center_for_sweep(
            Point::mm(1.0, 0.0),
            Point::mm(0.0, -1.0),
            1.5 * std::f64::consts::PI,
        )
        .unwrap();
        assert!(near(c, Point::ORIGIN, 2));
        assert_eq!(
            arc_center_for_sweep(Point::ORIGIN, Point::ORIGIN, 1.0),
            None
        );
        assert_eq!(
            arc_center_for_sweep(Point::ORIGIN, Point::mm(1.0, 0.0), 0.0),
            None
        );
        assert_eq!(
            arc_through(Point::ORIGIN, Point::mm(1.0, 0.0), Point::mm(2.0, 0.0)),
            None
        );
        assert_eq!(
            arc_through(Point::ORIGIN, Point::ORIGIN, Point::mm(2.0, 0.0)),
            None
        );
        assert!(segments_touch(
            Point::mm(0.0, 0.0),
            Point::mm(2.0, 2.0),
            Point::mm(0.0, 2.0),
            Point::mm(2.0, 0.0)
        ));
        assert!(segments_touch(
            Point::mm(0.0, 0.0),
            Point::mm(2.0, 0.0),
            Point::mm(2.0, 0.0),
            Point::mm(3.0, 5.0)
        ));
        assert!(!segments_touch(
            Point::mm(0.0, 0.0),
            Point::mm(2.0, 0.0),
            Point::mm(0.0, 1.0),
            Point::mm(2.0, 1.0)
        ));
        assert!(!segments_touch(
            Point::mm(0.0, 0.0),
            Point::mm(2.0, 0.0),
            Point::mm(3.0, 0.0),
            Point::mm(4.0, 0.0)
        ));
    }

    /// Spec §9: 1 000 seeded random edits; whatever `is_simple` accepts after `normalised` has an area and no
    /// zero-length edge (guards the micro-segment and zero-area cases of the knowledge base).
    #[test]
    fn fuzz_edits_keep_simple_outlines_sound() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut rnd = move |m: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % m
        };
        let t = mm(0.005);
        let mut c = sq();
        let (mut accepted, mut kinds) = (0, [0usize; 7]);
        for _ in 0..1000 {
            let mut d = c.clone();
            let n = d.len();
            let i = rnd(n as u64) as usize;
            let dv = Point::new(
                rnd(mm(6.0) as u64) as Coord - mm(3.0),
                rnd(mm(6.0) as u64) as Coord - mm(3.0),
            );
            let kind = rnd(7) as usize;
            let done = match kind {
                0 => d.move_vertex(i, d.vertices[i].p + dv),
                1 => d.move_edge(i, dv),
                2 => {
                    let m = d.edge_mid(i);
                    d.insert_vertex(i, m).is_some()
                }
                3 => d.remove_vertex(i),
                4 => d.mitre_vertex(i, mm(0.1) + rnd(mm(2.0) as u64) as Coord, false),
                5 => d.mitre_vertex(i, mm(0.1) + rnd(mm(2.0) as u64) as Coord, true),
                _ => {
                    let m = d.edge_mid(i);
                    d.set_edge_arc(i, m + Point::new(dv.x / 4, dv.y / 4))
                }
            };
            if !done {
                continue;
            }
            let d = d.normalised();
            if !d.is_simple(t) {
                continue;
            }
            assert!(d.signed_area().abs() > 1.0, "zero area after {kind}: {d:?}");
            for k in 0..d.len() {
                assert!(
                    d.vertices[k].p != d.edge_end(k) || d.len() == 1,
                    "zero-length edge after {kind}: {d:?}"
                );
                if let Some(a) = d.vertices[k].arc {
                    let (r0, r1) = (
                        (d.vertices[k].p - a.center).len(),
                        (d.edge_end(k) - a.center).len(),
                    );
                    assert!(
                        (r0 - r1).abs() <= 8.0 + r0 * 1e-9,
                        "arc ends off the circle after {kind}: {r0} {r1}"
                    );
                }
            }
            // keep the outline of a workable size so the walk does not die out
            if d.len() <= 40 && d.bbox().width() < mm(200.0) && d.bbox().height() < mm(200.0) {
                c = d;
                accepted += 1;
                kinds[kind] += 1;
            }
        }
        assert!(accepted > 300, "only {accepted} edits accepted");
        assert!(kinds.iter().all(|&k| k > 5), "{kinds:?}");
    }
}
