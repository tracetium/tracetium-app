//! Primitive shapes in tr-model internal units (`tr_model::Coord`, 1 unit = 10 pm).
//!
//! `Pt` is `tr_model::Point`; coordinates are the model's absolute board
//! coordinates (Y up). The shapes here are the geometry core's normalized
//! form (core + radius decomposition, see `dist`); `model` converts tr-model
//! objects into them.

pub use tr_model::units::Coord;
pub use tr_model::units::Point as Pt;

pub const NM: Coord = tr_model::units::UNITS_PER_NM;
pub const UM: Coord = tr_model::units::UNITS_PER_UM;
pub const MM: Coord = tr_model::units::UNITS_PER_MM;

/// Default chord tolerance used when arcs/circles must become polygons (100 nm).
pub const DEFAULT_CHORD_TOL: Coord = 100 * NM;

/// f64 view of a point.
pub trait PtF {
    fn f(self) -> (f64, f64);
}
impl PtF for Pt {
    #[inline]
    fn f(self) -> (f64, f64) {
        (self.x as f64, self.y as f64)
    }
}

/// Axis-aligned bounding box, inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BBox {
    pub min: Pt,
    pub max: Pt,
}

impl From<tr_model::units::Rect> for BBox {
    fn from(r: tr_model::units::Rect) -> Self {
        BBox {
            min: r.min,
            max: r.max,
        }
    }
}

/// The boxes end at the ends of the coordinate range: a box that would reach past them (a damaged file) stops there.
impl BBox {
    pub fn around(c: Pt, rx: Coord, ry: Coord) -> Self {
        Self {
            min: Pt::new(c.x.saturating_sub(rx), c.y.saturating_sub(ry)),
            max: Pt::new(c.x.saturating_add(rx), c.y.saturating_add(ry)),
        }
    }
    /// No point at all (a damaged file) gives the empty box at the origin.
    pub fn of_points(pts: &[Pt]) -> Self {
        let first = pts.first().copied().unwrap_or(Pt::ORIGIN);
        let mut b = BBox {
            min: first,
            max: first,
        };
        for p in pts {
            b.min.x = b.min.x.min(p.x);
            b.min.y = b.min.y.min(p.y);
            b.max.x = b.max.x.max(p.x);
            b.max.y = b.max.y.max(p.y);
        }
        b
    }
    /// Box of the rings that have a corner.
    pub(crate) fn of_rings<'a>(rings: impl IntoIterator<Item = &'a Vec<Pt>>) -> Self {
        rings
            .into_iter()
            .filter(|r| !r.is_empty())
            .map(|r| BBox::of_points(r))
            .reduce(BBox::union)
            .unwrap_or(BBox::of_points(&[]))
    }
    pub fn inflate(self, d: Coord) -> Self {
        Self {
            min: Pt::new(self.min.x.saturating_sub(d), self.min.y.saturating_sub(d)),
            max: Pt::new(self.max.x.saturating_add(d), self.max.y.saturating_add(d)),
        }
    }
    pub fn union(self, o: BBox) -> Self {
        Self {
            min: Pt::new(self.min.x.min(o.min.x), self.min.y.min(o.min.y)),
            max: Pt::new(self.max.x.max(o.max.x), self.max.y.max(o.max.y)),
        }
    }
    pub fn intersects(&self, o: &BBox) -> bool {
        self.min.x <= o.max.x
            && o.min.x <= self.max.x
            && self.min.y <= o.max.y
            && o.min.y <= self.max.y
    }
}

/// Corner treatment of a rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Corner {
    Sharp,
    /// Corner radius (clamped to min half-extent).
    Round(Coord),
    /// Chamfer leg length (clamped to min half-extent).
    Chamfer(Coord),
}

/// A polygon with holes. Outer ring CCW, holes CW is *preferred* but not
/// required; algorithms use even-odd semantics.
#[derive(Clone, Debug, PartialEq)]
pub struct Poly {
    pub outer: Vec<Pt>,
    pub holes: Vec<Vec<Pt>>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Circle {
        c: Pt,
        r: Coord,
    },
    /// Track segment with round caps; `hw` = half width.
    Capsule {
        a: Pt,
        b: Pt,
        hw: Coord,
    },
    /// Arc track: centre, radius of the centreline, start angle and sweep in
    /// degrees (CCW positive), half width. Round caps.
    Arc {
        c: Pt,
        radius: Coord,
        start_deg: f64,
        sweep_deg: f64,
        hw: Coord,
    },
    /// Rectangle centred at `c`, half extents, rotation in degrees.
    Rect {
        c: Pt,
        hx: Coord,
        hy: Coord,
        rot_deg: f64,
        corner: Corner,
    },
    /// Regular-ish PCB octagon = rectangle with 45° chamfers of
    /// `min(hx,hy) * (1 - 1/(1+sqrt2))`-style legs; stored as chamfered rect.
    Octagon {
        c: Pt,
        hx: Coord,
        hy: Coord,
        rot_deg: f64,
    },
    Polygon(Poly),
}

impl Shape {
    pub fn bbox(&self) -> BBox {
        match self {
            Shape::Circle { c, r } => BBox::around(*c, (*r).max(0), (*r).max(0)),
            Shape::Capsule { a, b, hw } => BBox::of_points(&[*a, *b]).inflate((*hw).max(0)),
            Shape::Arc { .. } | Shape::Rect { .. } | Shape::Octagon { .. } => {
                // Conservative: bbox of the core polyline inflated by radius.
                let core = crate::dist::core_of(self, DEFAULT_CHORD_TOL);
                core.bbox()
            }
            Shape::Polygon(p) => BBox::of_rings(std::iter::once(&p.outer).chain(&p.holes)),
        }
    }

    /// Octagon chamfer leg for a given half extent pair (regular octagon when square).
    pub fn octagon_leg(hx: Coord, hy: Coord) -> Coord {
        let m = hx.min(hy) as f64;
        // side of regular octagon with inradius m: s = 2m(sqrt2-1); leg = (2m - s)/2
        let s = 2.0 * m * (std::f64::consts::SQRT_2 - 1.0);
        ((2.0 * m - s) / 2.0).round() as Coord
    }
}

/// Most segments of one circle or arc.
const MAX_SEGMENTS: usize = 1 << 16;

/// Number of segments so that sagitta <= tol for a full circle of radius r, at most 65,536 (enough for a radius of
/// 87 m at 100 nm).
pub fn segments_for(r: f64, tol: f64, sweep_rad: f64) -> usize {
    if r <= tol {
        let quarters = (sweep_rad / (std::f64::consts::PI / 2.0)).ceil() as usize;
        return quarters.clamp(4, MAX_SEGMENTS);
    }
    let half = (1.0 - tol / r).clamp(-1.0, 1.0).acos(); // half angle per segment
    let n = (sweep_rad.abs() / (2.0 * half)).ceil() as usize;
    n.clamp(1, MAX_SEGMENTS)
}

/// Vertex count of a circumscribed full circle of radius `r`: the smallest
/// multiple of 8 with `r (1/cos(π/N) − 1) <= tol` (outward error of the
/// circumscribed N-gon). Main's R3 corpus comparison (2026-10-31, black-box
/// against RefEDA's stored pour fills) found RefEDA grows round obstacles and
/// the board outline with exactly this N-gon, vertex at 0°; tr-geom uses the
/// same polygon for round obstacles so pours agree vertex for vertex.
pub fn ngon_count(r: f64, tol: f64) -> usize {
    let mut n = 8usize;
    if r <= 0.0 || tol <= 0.0 {
        return n;
    }
    while r * (1.0 / (std::f64::consts::PI / n as f64).cos() - 1.0) > tol && n < MAX_SEGMENTS {
        n += 8;
    }
    n
}

/// Polygonize a full circle so that the polygon *contains* the circle
/// (circumscribed: vertices at r / cos(half), N = [`ngon_count`], vertex at
/// 0°), error <= tol outward; inscribed: vertices on the circle.
pub fn circle_poly(c: Pt, r: Coord, tol: Coord, circumscribe: bool) -> Vec<Pt> {
    let n = if circumscribe {
        ngon_count(r as f64, tol as f64)
    } else {
        segments_for(r as f64, tol as f64, std::f64::consts::TAU).max(8)
    };
    let half = std::f64::consts::PI / n as f64;
    let rr = if circumscribe {
        r as f64 / half.cos()
    } else {
        r as f64
    };
    (0..n)
        .map(|i| {
            let a = i as f64 * std::f64::consts::TAU / n as f64;
            Pt::new(
                c.x.saturating_add((rr * a.cos()).round() as Coord),
                c.y.saturating_add((rr * a.sin()).round() as Coord),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ngon_count_is_the_smallest_multiple_of_8_within_tolerance() {
        let tol = 1_270_000.0; // 0.5 mil
        assert_eq!(ngon_count(50_000_000.0, tol), 16); // r = 0.5 mm
        assert_eq!(ngon_count(1_000.0, tol), 8);
        for r in [1e6, 3.3e7, 1.27e8, 5e8, 2e9] {
            let n = ngon_count(r, tol);
            assert_eq!(n % 8, 0);
            let err = |n: usize| r * (1.0 / (std::f64::consts::PI / n as f64).cos() - 1.0);
            assert!(err(n) <= tol);
            assert!(n == 8 || err(n - 8) > tol, "r {r}: {n} not minimal");
        }
        // circumscribed circle: vertex at 0°, at r / cos(π/N)
        let r = 50_000_000;
        let p = circle_poly(Pt::new(0, 0), r, tol as Coord, true);
        assert_eq!(p.len(), 16);
        assert_eq!(p[0].y, 0);
        assert_eq!(
            p[0].x,
            (r as f64 / (std::f64::consts::PI / 16.0).cos()).round() as Coord
        );
    }
}
