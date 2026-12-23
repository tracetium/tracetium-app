//! Output-side geometry: integer **nanometres** (the Gerber `%FSLAX46Y46*%` + mm resolution) and the conversions
//! from tr-model units (`Coord`, 1 unit = 10 pm; angles f64 degrees).
//!
//! Every model coordinate is rounded once, half away from zero, to the nearest nm (`nm`). Sub-nm detail is below
//! anything the formats can carry (Gerber max. 6 decimals in mm, Excellon the same), so this is the only lossy step.

use tr_model::{units::UNITS_PER_NM, Angle, Coord, Point};

/// Integer nanometres.
pub type Nm = i64;

/// A point in nm.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Pt {
    pub x: Nm,
    pub y: Nm,
}

impl Pt {
    pub const fn new(x: Nm, y: Nm) -> Self {
        Pt { x, y }
    }
}

impl std::ops::Add for Pt {
    type Output = Pt;
    fn add(self, o: Pt) -> Pt {
        Pt::new(self.x + o.x, self.y + o.y)
    }
}

impl std::ops::Sub for Pt {
    type Output = Pt;
    fn sub(self, o: Pt) -> Pt {
        Pt::new(self.x - o.x, self.y - o.y)
    }
}

/// Model length → nm, rounding half away from zero.
#[inline]
pub fn nm(c: Coord) -> Nm {
    let h = UNITS_PER_NM / 2;
    if c >= 0 {
        (c + h) / UNITS_PER_NM
    } else {
        -((-c + h) / UNITS_PER_NM)
    }
}

/// Model point → nm point.
#[inline]
pub fn pt(p: Point) -> Pt {
    Pt::new(nm(p.x), nm(p.y))
}

/// nm → model length (exact).
#[inline]
pub fn coord(n: Nm) -> Coord {
    n * UNITS_PER_NM
}

/// Degrees → millidegrees in [0, 360 000), rounded to the nearest 0.001°.
#[inline]
pub fn mdeg(a: Angle) -> i32 {
    ((a * 1000.0).round() as i64).rem_euclid(360_000) as i32
}

/// Rotate a model-unit vector by `deg` (CCW) – exact for multiples of 90° (delegates to tr-model).
#[inline]
pub fn rot(p: Point, deg: Angle) -> Point {
    p.rotated(Point::ORIGIN, deg)
}

#[cfg(test)]
mod t {
    use super::*;

    #[test]
    fn rounding() {
        assert_eq!(nm(0), 0);
        assert_eq!(nm(149), 1);
        assert_eq!(nm(150), 2);
        assert_eq!(nm(-150), -2);
        assert_eq!(nm(-149), -1);
        assert_eq!(nm(tr_model::mm(1.0)), 1_000_000);
        assert_eq!(nm(tr_model::mil(1.0)), 25_400);
        assert_eq!(coord(1), 100);
    }

    #[test]
    fn angles() {
        assert_eq!(mdeg(0.0), 0);
        assert_eq!(mdeg(-90.0), 270_000);
        assert_eq!(mdeg(360.0), 0);
        assert_eq!(mdeg(45.0004), 45_000);
        assert_eq!(mdeg(359.9996), 0);
    }
}
