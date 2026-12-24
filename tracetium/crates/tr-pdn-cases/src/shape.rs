//! Shapes of the case files and their polygons.

use serde::{Deserialize, Serialize};
use tr_pdn::{Point, Poly};

/// Corners of the polygon that stands for a full circle; a quarter circle gets a quarter of them.
pub const ARC_CORNERS: usize = 360;

/// A copper or contact shape, in metres.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Shape {
    /// x0, y0, x1, y1 with x0 < x1 and y0 < y1.
    Rect([f64; 4]),
    /// Corners, counter-clockwise.
    Polygon(Vec<[f64; 2]>),
    /// Full circle.
    Circle {
        /// Centre.
        center: [f64; 2],
        /// Radius.
        r: f64,
    },
    /// Area between two circles.
    Ring {
        /// Centre.
        center: [f64; 2],
        /// Inner radius.
        r_in: f64,
        /// Outer radius.
        r_out: f64,
    },
    /// Rectangular land with a round hole.
    DrilledRect {
        /// Outline as x0, y0, x1, y1.
        rect: [f64; 4],
        /// Centre of the hole.
        at: [f64; 2],
        /// Diameter of the hole.
        drill_m: f64,
    },
    /// Rectangle with a rectangular opening, both as x0, y0, x1, y1.
    Frame {
        /// Outline.
        outer: [f64; 4],
        /// Opening.
        inner: [f64; 4],
    },
    /// 90° ring sector from +x to +y with a straight piece at both ends.
    ArcTrack {
        /// Centre of the arc.
        center: [f64; 2],
        /// Inner radius.
        r_in: f64,
        /// Outer radius.
        r_out: f64,
        /// Length of each straight end.
        end_length: f64,
    },
}

/// Corners of a regular polygon with `n` corners on a circle.
pub(crate) fn circle(c: [f64; 2], r: f64, n: usize) -> Vec<Point> {
    (0..n)
        .map(|k| {
            let a = std::f64::consts::TAU * k as f64 / n as f64;
            Point::new(c[0] + r * a.cos(), c[1] + r * a.sin())
        })
        .collect()
}

/// The first `count` corners, from angle 0, of the polygon that stands for a circle.
fn arc(c: [f64; 2], r: f64, count: usize) -> Vec<Point> {
    let mut points = circle(c, r, ARC_CORNERS);
    points.truncate(count);
    points
}

impl Shape {
    /// The shape as a polygon: outer ring counter-clockwise, hole clockwise.
    pub fn poly(&self) -> Poly {
        match self {
            Self::Rect([x0, y0, x1, y1]) => Poly::rect(Point::new(*x0, *y0), Point::new(*x1, *y1)),
            Self::Polygon(points) => {
                Poly::new(points.iter().map(|p| Point::new(p[0], p[1])).collect())
            }
            Self::Circle { center, r } => Poly::new(arc(*center, *r, ARC_CORNERS)),
            Self::Ring {
                center,
                r_in,
                r_out,
            } => {
                let mut hole = arc(*center, *r_in, ARC_CORNERS);
                hole.reverse();
                Poly {
                    outer: arc(*center, *r_out, ARC_CORNERS),
                    holes: vec![hole],
                }
            }
            Self::DrilledRect { rect, at, drill_m } => {
                let mut hole = circle(*at, drill_m / 2.0, ARC_CORNERS);
                hole.reverse();
                Poly {
                    outer: Self::Rect(*rect).poly().outer,
                    holes: vec![hole],
                }
            }
            Self::Frame { outer, inner } => {
                let mut hole = Self::Rect(*inner).poly().outer;
                hole.reverse();
                Poly {
                    outer: Self::Rect(*outer).poly().outer,
                    holes: vec![hole],
                }
            }
            Self::ArcTrack {
                center: [cx, cy],
                r_in,
                r_out,
                end_length,
            } => {
                let quarter = ARC_CORNERS / 4 + 1;
                let mut outer = vec![Point::new(cx + r_out, cy - end_length)];
                outer.extend(arc([*cx, *cy], *r_out, quarter));
                outer.push(Point::new(cx - end_length, cy + r_out));
                outer.push(Point::new(cx - end_length, cy + r_in));
                outer.extend(arc([*cx, *cy], *r_in, quarter).into_iter().rev());
                outer.push(Point::new(cx + r_in, cy - end_length));
                Poly::new(outer)
            }
        }
    }
}
