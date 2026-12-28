//! Units and basic geometry values.
//!
//! **Internal unit:** one [`Coord`] = **10 picometres** (0.01 nm), stored as `i64`.
//! Chosen so that both metric and imperial grids are exact integers:
//! * 1 nm = 100 units, 1 µm = 100 000 units, 1 mm = 100 000 000 units
//! * 1 mil = 2 540 000 units, 0.0001 mil (RefEDA's binary resolution) = 254 units
//! * 1 inch = 2 540 000 000 units, 1e-6 inch (Gerber 2.6 inch) = 2 540 units
//!
//! Range: ±9.2e18 units = ±92 000 km – coordinates never overflow. **Products of two coordinates do**
//! (1 m² = 1e22 units²): use [`Coord`] → `i128` (see [`cross`], [`dist2`]) or `f64` for areas / squared distances.
//!
//! Axes: X to the right, **Y up** (mathematical, like RefEDA and Gerber). Angles in degrees, counter-clockwise
//! positive, 0° = +X, as `f64` ([`Angle`]); normalised to [0, 360) by [`norm_deg`].

use serde::{Deserialize, Serialize};

/// Signed coordinate / length in internal units (10 pm).
pub type Coord = i64;

pub const UNITS_PER_NM: Coord = 100;
pub const UNITS_PER_UM: Coord = 100_000;
pub const UNITS_PER_MM: Coord = 100_000_000;
pub const UNITS_PER_MIL: Coord = 2_540_000;
pub const UNITS_PER_INCH: Coord = 2_540_000_000;

/// Millimetres → internal units (rounded to the nearest unit).
pub fn mm(v: f64) -> Coord {
    (v * UNITS_PER_MM as f64).round() as Coord
}
/// Mils (1/1000 inch) → internal units (rounded to the nearest unit).
pub fn mil(v: f64) -> Coord {
    (v * UNITS_PER_MIL as f64).round() as Coord
}
/// Micrometres → internal units.
pub fn um(v: f64) -> Coord {
    (v * UNITS_PER_UM as f64).round() as Coord
}
/// Inches → internal units.
pub fn inch(v: f64) -> Coord {
    (v * UNITS_PER_INCH as f64).round() as Coord
}
/// RefEDA binary length (1/10000 mil) → internal units, exact.
pub const fn from_refeda(v: i64) -> Coord {
    v * 254
}
/// The largest length a reference file can hold: 32 bits of 1/10000 mil (about 5.4 m).
pub const MAX_REFEDA: Coord = from_refeda(i32::MAX as i64);
/// A length read from text in 1/10000 mil: `None` when it is not a number or outside [`MAX_REFEDA`] (a damaged file).
pub fn read_refeda(v: f64) -> Option<Coord> {
    let r = v.round();
    (r.abs() <= i32::MAX as f64).then(|| from_refeda(r as i64))
}
pub fn to_mm(c: Coord) -> f64 {
    c as f64 / UNITS_PER_MM as f64
}
pub fn to_mil(c: Coord) -> f64 {
    c as f64 / UNITS_PER_MIL as f64
}
thread_local! {
    /// Length step of the file the thread is working on, in internal units ([`set_file_unit`]).
    static FILE_UNIT: std::cell::Cell<Coord> = const { std::cell::Cell::new(FILE_UNIT_REFEDA) };
}

/// The length step of a PcbDoc: 1e-4 mil (2.54 nm).
pub const FILE_UNIT_REFEDA: Coord = 254;
/// The length step of a KiCad board file: 1 nm.
pub const FILE_UNIT_KICAD: Coord = UNITS_PER_NM;

/// Tell [`file_len`] which length grid the file being edited on this thread has (Q-115): [`FILE_UNIT_REFEDA`] (the
/// default) or [`FILE_UNIT_KICAD`]. The window sets it for the document it works on at the start of every frame and
/// around every document it draws; the MCP session at the start of every tool call. Worker threads start with the
/// PcbDoc step – they place nothing.
pub fn set_file_unit(unit: Coord) {
    FILE_UNIT.with(|u| u.set(unit.max(1)));
}

/// The length step set by [`set_file_unit`].
pub fn file_unit() -> Coord {
    FILE_UNIT.with(std::cell::Cell::get)
}

/// Where an arc of an ellipse with the radii `rx` and `ry` starts and how far it goes, as the angle the ellipse is
/// drawn by (x = rx cos, y = ry sin). `start` and `end` are the directions of its two ends from the centre. Equal
/// directions are the whole ellipse.
pub fn ellipse_sweep(rx: Coord, ry: Coord, start: Angle, end: Angle) -> (Angle, Angle) {
    let drawn = |deg: Angle| {
        if rx == ry {
            return deg;
        }
        let (sin, cos) = deg.to_radians().sin_cos();
        (rx as f64 * sin).atan2(ry as f64 * cos).to_degrees()
    };
    let from = drawn(start);
    if norm_deg(end - start) == 0.0 {
        return (from, 360.0);
    }
    (from, norm_deg(drawn(end) - from))
}

/// A length (or one coordinate) on the length grid of the file being edited ([`set_file_unit`]) – the ONE function
/// for "onto the file grid": 1e-4 mil for a PcbDoc, whose writer refuses a value it cannot store exactly (except for
/// free tracks and new clearance rules, which it rounds the same way, Q-281); 1 nm for a KiCad board, where 105.1 mm stays 105.1 mm instead of the nearest 1e-4 mil (105.100001 in the file).
pub fn file_len(v: Coord) -> Coord {
    let unit = file_unit();
    if unit == FILE_UNIT_REFEDA {
        from_refeda(to_refeda(v))
    } else {
        (v + unit / 2).div_euclid(unit) * unit
    }
}

/// Internal units → RefEDA 1/10000 mil (exact when `c` is a multiple of 254, else rounded half away from zero).
pub fn to_refeda(c: Coord) -> i64 {
    let q = c / 254;
    let r = c % 254;
    if r.abs() * 2 >= 254 {
        q + r.signum()
    } else {
        q
    }
}

/// Angle in degrees, CCW positive.
pub type Angle = f64;

/// Normalise to [0, 360).
pub fn norm_deg(a: Angle) -> Angle {
    let r = a.rem_euclid(360.0);
    if r >= 360.0 {
        0.0
    } else {
        // + 0.0 turns -0.0 (e.g. the mirror of 0°) into 0.0
        r + 0.0
    }
}

/// Start and end of an arc turned by `deg`. Both ends of a full circle are the same point wherever it is, so it keeps
/// its angles: 0° to 360° would come out as 0° to 0°, another arc for whoever compares the two.
pub fn turned_arc(start: Angle, end: Angle, deg: Angle) -> (Angle, Angle) {
    if norm_deg(end - start) == 0.0 {
        return (start, end);
    }
    (norm_deg(start + deg), norm_deg(end + deg))
}

/// Start and end of an arc mirrored in X. It runs the other way, so the two ends change places; a full circle keeps
/// its angles as in [`turned_arc`].
pub fn mirrored_arc(start: Angle, end: Angle) -> (Angle, Angle) {
    if norm_deg(end - start) == 0.0 {
        return (start, end);
    }
    (norm_deg(180.0 - end), norm_deg(180.0 - start))
}

/// A point / vector in internal units.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord, Serialize, Deserialize,
)]
pub struct Point {
    pub x: Coord,
    pub y: Coord,
}

impl Point {
    pub const ORIGIN: Point = Point { x: 0, y: 0 };
    pub const fn new(x: Coord, y: Coord) -> Self {
        Point { x, y }
    }
    pub fn mm(x: f64, y: f64) -> Self {
        Point { x: mm(x), y: mm(y) }
    }
    pub fn mil(x: f64, y: f64) -> Self {
        Point {
            x: mil(x),
            y: mil(y),
        }
    }
    /// Euclidean length as f64 (internal units).
    pub fn len(self) -> f64 {
        (self.x as f64).hypot(self.y as f64)
    }
    /// Rotate by `deg` around `center` (rounded to the nearest unit; exact for multiples of 90°).
    pub fn rotated(self, center: Point, deg: Angle) -> Point {
        let d = self - center;
        let a = norm_deg(deg);
        let (x, y) = if a == 0.0 {
            (d.x, d.y)
        } else if a == 90.0 {
            (-d.y, d.x)
        } else if a == 180.0 {
            (-d.x, -d.y)
        } else if a == 270.0 {
            (d.y, -d.x)
        } else {
            let (s, c) = a.to_radians().sin_cos();
            let (fx, fy) = (d.x as f64, d.y as f64);
            (
                (fx * c - fy * s).round() as Coord,
                (fx * s + fy * c).round() as Coord,
            )
        };
        center + Point::new(x, y)
    }
    /// Mirror in X (x → -x) around `axis_x` – the bottom-side flip.
    pub fn mirrored_x(self, axis_x: Coord) -> Point {
        Point::new(2 * axis_x - self.x, self.y)
    }
}

impl std::ops::Add for Point {
    type Output = Point;
    fn add(self, o: Point) -> Point {
        Point::new(self.x + o.x, self.y + o.y)
    }
}
impl std::ops::Sub for Point {
    type Output = Point;
    fn sub(self, o: Point) -> Point {
        Point::new(self.x - o.x, self.y - o.y)
    }
}
impl std::ops::Neg for Point {
    type Output = Point;
    fn neg(self) -> Point {
        Point::new(-self.x, -self.y)
    }
}

/// Cross product of two vectors, exact (i128).
pub fn cross(a: Point, b: Point) -> i128 {
    a.x as i128 * b.y as i128 - a.y as i128 * b.x as i128
}
/// Dot product, exact (i128).
pub fn dot(a: Point, b: Point) -> i128 {
    a.x as i128 * b.x as i128 + a.y as i128 * b.y as i128
}
/// Squared distance, exact (i128).
pub fn dist2(a: Point, b: Point) -> i128 {
    let d = a - b;
    dot(d, d)
}

/// Axis-aligned bounding box (inclusive). `Rect::EMPTY` has min > max.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rect {
    pub min: Point,
    pub max: Point,
}

impl Rect {
    pub const EMPTY: Rect = Rect {
        min: Point {
            x: Coord::MAX,
            y: Coord::MAX,
        },
        max: Point {
            x: Coord::MIN,
            y: Coord::MIN,
        },
    };
    pub fn new(a: Point, b: Point) -> Rect {
        Rect {
            min: Point::new(a.x.min(b.x), a.y.min(b.y)),
            max: Point::new(a.x.max(b.x), a.y.max(b.y)),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.min.x > self.max.x || self.min.y > self.max.y
    }
    pub fn include(&mut self, p: Point) {
        self.min.x = self.min.x.min(p.x);
        self.min.y = self.min.y.min(p.y);
        self.max.x = self.max.x.max(p.x);
        self.max.y = self.max.y.max(p.y);
    }
    pub fn union(mut self, o: Rect) -> Rect {
        if !o.is_empty() {
            self.include(o.min);
            self.include(o.max);
        }
        self
    }
    /// Grow by `d` on every side; held at the ends of `i64`.
    pub fn inflate(self, d: Coord) -> Rect {
        if self.is_empty() {
            return self;
        }
        Rect {
            min: Point::new(self.min.x.saturating_sub(d), self.min.y.saturating_sub(d)),
            max: Point::new(self.max.x.saturating_add(d), self.max.y.saturating_add(d)),
        }
    }
    pub fn width(&self) -> Coord {
        self.max.x - self.min.x
    }
    pub fn height(&self) -> Coord {
        self.max.y - self.min.y
    }
    pub fn center(&self) -> Point {
        Point::new(
            self.min.x + self.width() / 2,
            self.min.y + self.height() / 2,
        )
    }
    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.min.x && p.x <= self.max.x && p.y >= self.min.y && p.y <= self.max.y
    }
    pub fn intersects(&self, o: &Rect) -> bool {
        !(self.is_empty() || o.is_empty())
            && self.min.x <= o.max.x
            && o.min.x <= self.max.x
            && self.min.y <= o.max.y
            && o.min.y <= self.max.y
    }
}

impl Default for Rect {
    fn default() -> Self {
        Rect::EMPTY
    }
}
