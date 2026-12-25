//! The direction symbols of a pin by its electrical type (record 2 `Electrical`; QUEUE Q-228, owner click-through
//! 2026-11-21: sheet objects must look like the reference).
//!
//! Measured in the reference (scratch sheet of four parts with one pin of each of the eight types on every side, read
//! from its vector export ±0.3 mil; the screen captures at three zoom levels agree and all four orientations turn the
//! same way). Distances from the body end of the pin (its `Location`) outward along the pin, mil:
//! - ONLY Input (0), I/O (1) and Output (2) get a symbol; Open Collector, Passive, HiZ, Open Emitter and Power are the
//!   plain pin line.
//! - The symbol is an isosceles triangle 60 long with a 40 wide base, on the pin line outside the body, filled
//!   #F8FCFF and outlined with the hairline pen in black (fill first, then the outline), on top of the pin line.
//! - Input: base at 60, tip at 0 (on the body edge, pointing into the body).
//! - Output: base at 0, tip at 60 (pointing away from the body).
//! - I/O: the Input triangle plus a second one pointing outward, base at 70, tip at 130 (a 10 mil gap).
//!
//!
//! Pin line and texts (same sheet, Times New Roman 10): the pin line is black (10 mil pen) and both texts are black.
//! The designator lies outside the body, its text start 80 mil from the body edge running away from the body, baseline
//! 19 mil above the pin line; the name lies inside the body, 69.5 mil from the edge running into the body, baseline 31
//! mil below the line. Pins on the top / bottom side turn both texts by 90° (read bottom → top): designator 19 mil
//! left of the line, name 31 mil right of it ([`labels`]).
//!
//! The IEEE symbols of a pin (Inside / Inside Edge / Outside Edge / Outside) are in [`crate::pin_ieee`]; they move or
//! replace the direction symbol and move the name.
//!
//! UNVERIFIED (not measured): the preference that switches the symbols off, glyphs of the other types in other contexts (the library editor), pin colours other than the default, custom name / designator
//! positions, the text offsets for a system font other than Times New Roman 10.
use tr_model::sch::{PinElectrical, SchObject};
use tr_model::units::{mil, Point};

/// Length of a direction triangle along the pin (mil).
pub const LENGTH_MIL: f64 = 60.0;
/// Half the base of a direction triangle across the pin (mil).
pub const HALF_BASE_MIL: f64 = 20.0;
/// Where the outer triangle of an I/O pin starts (its base), mil from the body edge.
pub const IO_OUTER_BASE_MIL: f64 = 70.0;

/// The kinds of pin that carry a direction symbol, in the order of their stored ordinal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinDirection {
    Input,
    Io,
    Output,
}

impl PinDirection {
    pub fn of(o: &SchObject) -> Option<PinDirection> {
        match o.electrical? {
            PinElectrical::Input => Some(PinDirection::Input),
            PinElectrical::Io => Some(PinDirection::Io),
            PinElectrical::Output => Some(PinDirection::Output),
            _ => None,
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }
}

/// One triangle as (tip, base corner, base corner) in sheet coordinates.
pub type Triangle = [Point; 3];

/// The direction triangles of a pin (none for the types without a symbol, and none beside an outer IEEE symbol).
pub fn triangles(o: &SchObject) -> Vec<Triangle> {
    let Some(d) = PinDirection::of(o) else {
        return Vec::new();
    };
    let Some(shift) = crate::pin_ieee::arrow_shift(o) else {
        return Vec::new();
    };
    // outward unit along the pin and the normal across it
    let (ux, uy) = match o.orientation & 3 {
        0 => (1.0, 0.0),
        1 => (0.0, 1.0),
        2 => (-1.0, 0.0),
        _ => (0.0, -1.0),
    };
    let at = |along: f64, across: f64| {
        Point::new(
            o.location.x + mil(along * ux - across * uy),
            o.location.y + mil(along * uy + across * ux),
        )
    };
    // a triangle with its tip at `tip` and its base at `base` (mil along the pin)
    let tri = |tip: f64, base: f64| {
        let (tip, base) = (tip + shift, base + shift);
        [
            at(tip, 0.0),
            at(base, HALF_BASE_MIL),
            at(base, -HALF_BASE_MIL),
        ]
    };
    match d {
        PinDirection::Input => vec![tri(0.0, LENGTH_MIL)],
        PinDirection::Output => vec![tri(LENGTH_MIL, 0.0)],
        PinDirection::Io => vec![
            tri(0.0, LENGTH_MIL),
            tri(IO_OUTER_BASE_MIL + LENGTH_MIL, IO_OUTER_BASE_MIL),
        ],
    }
}

/// Designator start: mil from the body edge, outward along the pin.
pub const DESIGNATOR_ALONG_MIL: f64 = 80.0;
/// Designator baseline: mil above the pin line (in the text's own up direction).
pub const DESIGNATOR_ABOVE_MIL: f64 = 19.0;
/// Name start: mil from the body edge, into the body (further in behind an inner IEEE symbol).
pub const NAME_ALONG_MIL: f64 = 69.5;
/// Name baseline: mil below the pin line (against the text's own up direction).
pub const NAME_BELOW_MIL: f64 = 31.0;

/// Where one pin text sits: the point on its baseline where the text starts (`right_aligned` false) or ends
/// (`right_aligned` true), and its turn in quarter turns (0 = left → right, 1 = bottom → top).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinLabel {
    pub baseline: Point,
    pub orient: u8,
    pub right_aligned: bool,
}

/// The measured places of a pin's (designator, name).
pub fn labels(o: &SchObject) -> (PinLabel, PinLabel) {
    let (ux, uy): (f64, f64) = match o.orientation & 3 {
        0 => (1.0, 0.0),
        1 => (0.0, 1.0),
        2 => (-1.0, 0.0),
        _ => (0.0, -1.0),
    };
    // texts of left / right pins read left → right, of top / bottom pins bottom → top
    let vertical = uy != 0.0;
    let orient = vertical as u8;
    // reading direction and the text's own up direction
    let (rx, ry, upx, upy) = if vertical {
        (0.0, 1.0, -1.0, 0.0)
    } else {
        (1.0, 0.0, 0.0, 1.0)
    };
    let at = |along: f64, up: f64| {
        Point::new(
            o.location.x + mil(along * ux + up * upx),
            o.location.y + mil(along * uy + up * upy),
        )
    };
    let outward_reads_forward = ux * rx + uy * ry > 0.0;
    let designator = PinLabel {
        baseline: at(DESIGNATOR_ALONG_MIL, DESIGNATOR_ABOVE_MIL),
        orient,
        right_aligned: !outward_reads_forward,
    };
    let name = PinLabel {
        baseline: at(
            -crate::pin_ieee::name_along(o, NAME_ALONG_MIL),
            -NAME_BELOW_MIL,
        ),
        orient,
        right_aligned: outward_reads_forward,
    };
    (designator, name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::sch::{SchId, SchKind};

    fn pin(e: PinElectrical, orientation: u8) -> SchObject {
        let mut o = SchObject::new(SchId(1), SchKind::Pin);
        o.location = Point::new(mil(2000.0), mil(1000.0));
        o.pin_length = mil(300.0);
        o.orientation = orientation;
        o.electrical = Some(e);
        o
    }

    fn mils(t: &Triangle) -> Vec<(i64, i64)> {
        t.iter()
            .map(|p| {
                (
                    (p.x as f64 / mil(1.0) as f64).round() as i64,
                    (p.y as f64 / mil(1.0) as f64).round() as i64,
                )
            })
            .collect()
    }

    #[test]
    fn only_input_io_and_output_get_a_symbol() {
        for e in [
            PinElectrical::OpenCollector,
            PinElectrical::Passive,
            PinElectrical::HiZ,
            PinElectrical::OpenEmitter,
            PinElectrical::Power,
        ] {
            assert!(triangles(&pin(e, 0)).is_empty(), "{e:?}");
        }
        let mut none = pin(PinElectrical::Input, 0);
        none.electrical = None;
        assert!(triangles(&none).is_empty());
        assert_eq!(triangles(&pin(PinElectrical::Input, 0)).len(), 1);
        assert_eq!(triangles(&pin(PinElectrical::Output, 0)).len(), 1);
        assert_eq!(triangles(&pin(PinElectrical::Io, 0)).len(), 2);
    }

    #[test]
    fn input_points_into_the_body_output_away() {
        // orientation 0: the pin runs to +x from the body edge at x 2000
        let i = triangles(&pin(PinElectrical::Input, 0));
        assert_eq!(mils(&i[0]), vec![(2000, 1000), (2060, 1020), (2060, 980)]);
        let o = triangles(&pin(PinElectrical::Output, 0));
        assert_eq!(mils(&o[0]), vec![(2060, 1000), (2000, 1020), (2000, 980)]);
    }

    #[test]
    fn io_has_a_second_triangle_after_a_10_mil_gap() {
        let t = triangles(&pin(PinElectrical::Io, 2));
        // orientation 2: outward is -x
        assert_eq!(mils(&t[0]), vec![(2000, 1000), (1940, 980), (1940, 1020)]);
        assert_eq!(mils(&t[1]), vec![(1870, 1000), (1930, 980), (1930, 1020)]);
    }

    #[test]
    fn every_orientation_turns_the_same_way() {
        let up = triangles(&pin(PinElectrical::Output, 1));
        assert_eq!(mils(&up[0]), vec![(2000, 1060), (1980, 1000), (2020, 1000)]);
        let down = triangles(&pin(PinElectrical::Output, 3));
        assert_eq!(
            mils(&down[0]),
            vec![(2000, 940), (2020, 1000), (1980, 1000)]
        );
    }

    fn m(p: Point) -> (i64, i64) {
        mils(&[p, p, p])[0]
    }

    #[test]
    fn texts_sit_where_the_reference_puts_them_on_every_side() {
        // body edge at (2000, 1000); left pin (2): designator ends 80 out, name starts 69.5 in
        let (d, n) = labels(&pin(PinElectrical::Passive, 2));
        assert_eq!(
            (m(d.baseline), d.orient, d.right_aligned),
            ((1920, 1019), 0, true)
        );
        assert_eq!(m(n.baseline).1, 969);
        assert!((n.baseline.x as f64 / mil(1.0) as f64 - 2069.5).abs() < 0.01);
        assert!(!n.right_aligned);
        // right pin (0): designator starts 80 out, name ends 69.5 in
        let (d, n) = labels(&pin(PinElectrical::Passive, 0));
        assert_eq!((m(d.baseline), d.right_aligned), ((2080, 1019), false));
        assert!(n.right_aligned && m(n.baseline).1 == 969);
        // top pin (1): both turned, designator 19 left of the line, name 31 right of it
        let (d, n) = labels(&pin(PinElectrical::Passive, 1));
        assert_eq!(
            (m(d.baseline), d.orient, d.right_aligned),
            ((1981, 1080), 1, false)
        );
        assert_eq!(
            (m(n.baseline).0, n.orient, n.right_aligned),
            (2031, 1, true)
        );
        // bottom pin (3): designator ends 80 below the edge, name starts 69.5 above it
        let (d, n) = labels(&pin(PinElectrical::Passive, 3));
        assert_eq!((m(d.baseline), d.right_aligned), ((1981, 920), true));
        assert_eq!((m(n.baseline).0, n.right_aligned), (2031, false));
    }
}
