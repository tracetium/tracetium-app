//! Vectors and local frames in `f64` internal units, and the range checks that keep them exact.

use crate::{Arc, DimError, Drawing, Head, Line, StoredText, Style, MAX_COORD};
use tr_model::units::{Angle, Coord, Point};

/// Cosines below this count as zero: a direction of 90 degrees has no part along x.
const FLAT: f64 = 1e-9;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct V {
    pub x: f64,
    pub y: f64,
}

impl V {
    pub fn of(p: Point) -> Self {
        Self {
            x: p.x as f64,
            y: p.y as f64,
        }
    }
    pub fn point(self) -> Point {
        Point::new(self.x.round() as Coord, self.y.round() as Coord)
    }
    /// Unit vector of an angle in degrees; exact on the axes.
    pub fn unit(deg: Angle) -> Self {
        let (s, c) = deg.to_radians().sin_cos();
        let clean = |v: f64| if v.abs() < FLAT { 0.0 } else { v };
        Self {
            x: clean(c),
            y: clean(s),
        }
    }
    pub fn dot(self, o: V) -> f64 {
        self.x * o.x + self.y * o.y
    }
    pub fn cross(self, o: V) -> f64 {
        self.x * o.y - self.y * o.x
    }
    pub fn len(self) -> f64 {
        self.x.hypot(self.y)
    }
    /// Turned by 90 degrees counter-clockwise.
    pub fn left(self) -> Self {
        Self {
            x: -self.y,
            y: self.x,
        }
    }
    pub fn deg(self) -> Angle {
        self.y.atan2(self.x).to_degrees()
    }
}

impl std::ops::Add for V {
    type Output = V;
    fn add(self, o: V) -> V {
        V {
            x: self.x + o.x,
            y: self.y + o.y,
        }
    }
}
impl std::ops::Sub for V {
    type Output = V;
    fn sub(self, o: V) -> V {
        V {
            x: self.x - o.x,
            y: self.y - o.y,
        }
    }
}
impl std::ops::Mul<f64> for V {
    type Output = V;
    fn mul(self, k: f64) -> V {
        V {
            x: self.x * k,
            y: self.y * k,
        }
    }
}

/// An origin with a direction: `u` along it, `v` to its left.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Frame {
    pub origin: V,
    pub angle: Angle,
    pub u: V,
    pub v: V,
}

impl Frame {
    pub fn new(origin: V, angle: Angle) -> Self {
        let u = V::unit(angle);
        Self {
            origin,
            angle,
            u,
            v: u.left(),
        }
    }
    pub fn at(&self, u: f64, v: f64) -> V {
        self.origin + self.u * u + self.v * v
    }
    /// `p` in this frame.
    pub fn local(&self, p: V) -> (f64, f64) {
        let d = p - self.origin;
        (d.dot(self.u), d.dot(self.v))
    }
}

/// The reading direction of a line: its angle turned into (-90, 90].
pub(crate) fn reading(deg: Angle) -> Angle {
    let a = deg.rem_euclid(180.0);
    if a > 90.0 + FLAT {
        a - 180.0
    } else {
        a
    }
}

/// `deg` rounded to a multiple of `step`; unchanged for a step of zero.
pub(crate) fn snap(deg: Angle, step: Angle) -> Angle {
    if step > 0.0 {
        (deg / step).round() * step
    } else {
        deg
    }
}

pub(crate) fn check_points(points: &[Point]) -> Result<(), DimError> {
    let ok = |v: Coord| (-MAX_COORD..=MAX_COORD).contains(&v);
    if points.iter().all(|p| ok(p.x) && ok(p.y)) {
        Ok(())
    } else {
        Err(DimError::OutOfRange)
    }
}

pub(crate) fn check_sizes(sizes: &[Coord]) -> Result<(), DimError> {
    if sizes.iter().all(|v| (0..=MAX_COORD).contains(v)) {
        Ok(())
    } else {
        Err(DimError::OutOfRange)
    }
}

pub(crate) fn check_angles(angles: &[Angle]) -> Result<(), DimError> {
    if angles.iter().all(|a| a.is_finite() && a.abs() <= 1e6) {
        Ok(())
    } else {
        Err(DimError::OutOfRange)
    }
}

/// A stored text place is used as it stands, so it has to be a place.
pub(crate) fn check_stored(stored: Option<StoredText>) -> Result<(), DimError> {
    stored.map_or(Ok(()), |s| {
        check_points(&[s.corner])?;
        check_angles(&[s.angle])
    })
}

impl Drawing {
    /// Adds a line; one without length after rounding is left out.
    pub(crate) fn line(&mut self, start: V, end: V, width: Coord) {
        let (start, end) = (start.point(), end.point());
        if start != end {
            self.lines.push(Line { start, end, width });
        }
    }

    /// Adds a head with its tip at `tip` that opens towards `dir` (a unit vector).
    pub(crate) fn head(&mut self, tip: V, dir: V, size: f64, width: Coord) {
        let back = tip + dir * size;
        let side = dir.left() * (size / 3.0);
        self.heads.push(Head {
            tip: tip.point(),
            wings: [(back + side).point(), (back - side).point()],
            width,
        });
    }

    /// Adds a full circle; one without a radius is left out.
    pub(crate) fn circle(&mut self, center: V, radius: Coord, width: Coord) {
        if radius > 0 {
            self.arcs.push(Arc {
                center: center.point(),
                radius,
                start: 0.0,
                sweep: 360.0,
                width,
            });
        }
    }

    pub(crate) fn style_head(&mut self, tip: V, dir: V, style: &Style) {
        self.head(tip, dir, style.arrow_size as f64, style.arrow_line_width);
    }
}
