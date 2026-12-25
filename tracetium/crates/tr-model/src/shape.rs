//! Outlines: closed contours made of line and arc edges.
//!
//! A [`Contour`] is a closed loop of [`Vertex`]es; the edge from vertex `i` to vertex `i+1` (wrapping) is a straight
//! line, or a circular arc when `vertex[i].arc` is set. Orientation is not normalised by the model (RefEDA files keep
//! both); [`Contour::signed_area2`] tells it. Polygon booleans / offsets live in `tr-geom`, not here.

use crate::units::{cross, Angle, Coord, Point, Rect};
use serde::{Deserialize, Serialize};

/// Arc edge leaving a vertex: circle `center`, direction. The arc ends at the next vertex.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ArcEdge {
    pub center: Point,
    /// true = counter-clockwise from this vertex to the next.
    pub ccw: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Vertex {
    pub p: Point,
    /// `None` = straight edge to the next vertex.
    pub arc: Option<ArcEdge>,
}

impl Vertex {
    pub fn line(p: Point) -> Vertex {
        Vertex { p, arc: None }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Contour {
    pub vertices: Vec<Vertex>,
}

impl Contour {
    /// Straight-edged contour from points.
    pub fn from_points(pts: impl IntoIterator<Item = Point>) -> Contour {
        Contour {
            vertices: pts.into_iter().map(Vertex::line).collect(),
        }
    }
    /// Axis-aligned rectangle (CCW).
    pub fn rect(r: Rect) -> Contour {
        Contour::from_points([
            r.min,
            Point::new(r.max.x, r.min.y),
            r.max,
            Point::new(r.min.x, r.max.y),
        ])
    }
    /// Full circle as two arc edges (CCW).
    pub fn circle(center: Point, radius: Coord) -> Contour {
        let a = Point::new(center.x + radius, center.y);
        let b = Point::new(center.x - radius, center.y);
        let e = Some(ArcEdge { center, ccw: true });
        Contour {
            vertices: vec![Vertex { p: a, arc: e }, Vertex { p: b, arc: e }],
        }
    }
    pub fn len(&self) -> usize {
        self.vertices.len()
    }
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty()
    }
    pub fn has_arcs(&self) -> bool {
        self.vertices.iter().any(|v| v.arc.is_some())
    }
    /// Approximate the contour by points; arcs are split so that the chord error is ≤ `tol` (internal units).
    /// The polyline is closed implicitly (last point ≠ first).
    pub fn flatten(&self, tol: Coord) -> Vec<Point> {
        let n = self.vertices.len();
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let v = self.vertices[i];
            out.push(v.p);
            if let Some(a) = v.arc {
                let next = self.vertices[(i + 1) % n].p;
                out.extend(arc_points(a.center, v.p, next, a.ccw, tol));
            }
        }
        out
    }
    /// [`Contour::flatten`] with no point inside the area lost: an arc that bulges outwards becomes a polyline around
    /// it (tangents, at most `tol` away), one that bulges inwards keeps its chords.
    pub fn flatten_outside(&self, tol: Coord) -> Vec<Point> {
        let n = self.vertices.len();
        let outwards = self.signed_area() > 0.0;
        let mut out = Vec::with_capacity(n);
        for (i, v) in self.vertices.iter().enumerate() {
            out.push(v.p);
            if let Some(a) = v.arc {
                let next = self.vertices[(i + 1) % n].p;
                let points = if a.ccw == outwards {
                    arc_tangent_points
                } else {
                    arc_points
                };
                out.extend(points(a.center, v.p, next, a.ccw, tol));
            }
        }
        out
    }
    /// Signed area (positive = CCW) in internal units², arcs exact (circular segments), as f64.
    pub fn signed_area(&self) -> f64 {
        let n = self.vertices.len();
        let mut a2 = 0.0f64;
        for i in 0..n {
            let v = self.vertices[i];
            let nx = self.vertices[(i + 1) % n].p;
            a2 += cross(v.p, nx) as f64;
            if let Some(arc) = v.arc {
                let r = (v.p - arc.center).len();
                let sweep = arc_sweep(arc.center, v.p, nx, arc.ccw);
                a2 += r * r * (sweep - sweep.sin());
            }
        }
        a2 / 2.0
    }
    /// Twice the signed area (positive = CCW); exact for straight edges, arcs rounded to the nearest unit².
    pub fn signed_area2(&self) -> i128 {
        if self.has_arcs() {
            (self.signed_area() * 2.0).round() as i128
        } else {
            let n = self.vertices.len();
            (0..n)
                .map(|i| cross(self.vertices[i].p, self.vertices[(i + 1) % n].p))
                .sum()
        }
    }
    /// Bounding box (arcs via their flattened points, ±1 µm).
    pub fn bbox(&self) -> Rect {
        let mut r = Rect::EMPTY;
        for p in self.flatten(crate::units::UNITS_PER_UM) {
            r.include(p);
        }
        r
    }
    pub fn translated(&self, d: Point) -> Contour {
        Contour {
            vertices: self
                .vertices
                .iter()
                .map(|v| Vertex {
                    p: v.p + d,
                    arc: v.arc.map(|a| ArcEdge {
                        center: a.center + d,
                        ccw: a.ccw,
                    }),
                })
                .collect(),
        }
    }
    pub fn rotated(&self, c: Point, deg: Angle) -> Contour {
        Contour {
            vertices: self
                .vertices
                .iter()
                .map(|v| Vertex {
                    p: v.p.rotated(c, deg),
                    arc: v.arc.map(|a| ArcEdge {
                        center: a.center.rotated(c, deg),
                        ccw: a.ccw,
                    }),
                })
                .collect(),
        }
    }
    /// Mirror in X around `axis_x` (arc directions flip).
    pub fn mirrored_x(&self, axis_x: Coord) -> Contour {
        Contour {
            vertices: self
                .vertices
                .iter()
                .map(|v| Vertex {
                    p: v.p.mirrored_x(axis_x),
                    arc: v.arc.map(|a| ArcEdge {
                        center: a.center.mirrored_x(axis_x),
                        ccw: !a.ccw,
                    }),
                })
                .collect(),
        }
    }
}

/// Signed sweep in radians of the arc from `a` to `b` around `c` (CCW positive); a == b gives a full turn.
pub fn arc_sweep(c: Point, a: Point, b: Point, ccw: bool) -> f64 {
    let a0 = ((a.y - c.y) as f64).atan2((a.x - c.x) as f64);
    let a1 = ((b.y - c.y) as f64).atan2((b.x - c.x) as f64);
    let tau = std::f64::consts::TAU;
    let mut sweep = if ccw {
        (a1 - a0).rem_euclid(tau)
    } else {
        -(a0 - a1).rem_euclid(tau)
    };
    if sweep == 0.0 {
        sweep = if ccw { tau } else { -tau };
    }
    sweep
}

/// Intermediate points of an arc from `a` to `b` around `c` (exclusive of both ends). A zero-length arc (a == b) is a
/// full circle.
pub fn arc_points(c: Point, a: Point, b: Point, ccw: bool, tol: Coord) -> Vec<Point> {
    let r = (a - c).len();
    if r < 1.0 {
        return vec![];
    }
    let a0 = ((a.y - c.y) as f64).atan2((a.x - c.x) as f64);
    let sweep = arc_sweep(c, a, b, ccw);
    let tol = (tol.max(1)) as f64;
    let step = if tol >= r {
        std::f64::consts::FRAC_PI_2
    } else {
        2.0 * (1.0 - tol / r).acos()
    };
    let n = ((sweep.abs() / step).ceil() as usize).max(1);
    (1..n)
        .map(|k| {
            let t = a0 + sweep * k as f64 / n as f64;
            Point::new(
                c.x + (r * t.cos()).round() as Coord,
                c.y + (r * t.sin()).round() as Coord,
            )
        })
        .collect()
}

/// Like [`arc_points`], around the arc: the corners where the tangents of its parts meet, at most `tol` outside it.
fn arc_tangent_points(c: Point, a: Point, b: Point, ccw: bool, tol: Coord) -> Vec<Point> {
    let r = (a - c).len();
    if r < 1.0 {
        return vec![];
    }
    let from = ((a.y - c.y) as f64).atan2((a.x - c.x) as f64);
    let sweep = arc_sweep(c, a, b, ccw);
    let step = (2.0 * (r / (r + tol.max(1) as f64)).acos()).min(std::f64::consts::FRAC_PI_2);
    let n = ((sweep.abs() / step).ceil() as usize).max(1);
    let half = sweep / (2 * n) as f64;
    let corner = r / half.cos();
    (0..n)
        .map(|k| {
            let t = from + half * (2 * k + 1) as f64;
            Point::new(
                c.x + (corner * t.cos()).round() as Coord,
                c.y + (corner * t.sin()).round() as Coord,
            )
        })
        .collect()
}

/// An area: one outer contour plus holes.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct Shape {
    pub outer: Contour,
    pub holes: Vec<Contour>,
}

impl Shape {
    pub fn new(outer: Contour) -> Shape {
        Shape {
            outer,
            holes: vec![],
        }
    }
    pub fn bbox(&self) -> Rect {
        self.outer.bbox()
    }
    /// The box of the outline and of every hole: in a damaged file a hole may lie outside the outline.
    pub fn bbox_with_holes(&self) -> Rect {
        self.holes
            .iter()
            .fold(self.bbox(), |r, h| r.union(h.bbox()))
    }
    pub fn translated(&self, d: Point) -> Shape {
        Shape {
            outer: self.outer.translated(d),
            holes: self.holes.iter().map(|h| h.translated(d)).collect(),
        }
    }
}
