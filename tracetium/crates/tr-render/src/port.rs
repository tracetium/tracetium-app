//! The look of a sheet port (record 18; QUEUE Q-228 phase 2, owner click-through 2026-11-21: "direction not kept,
//! width wrong, text alignment wrong").
//!
//! Measured in the reference (scratch sheet of 44 ports: Style 0…6 × I/O type 0…3, widths 500…2000 mil, the three
//! alignments, four ports with one wire on one end; vector export + captures agree, ±3 mil):
//! - `Style` does not shape the port. 0…3 = horizontal (the body runs from Location to the right), 4…6 = vertical
//!   (Location is the bottom end, the body runs up). The body is `Height` high (100 mil) around the line through
//!   Location and `Width` long over all – an arrow tip lies inside the width and is half the height long.
//! - The shape follows the I/O type and the end a wire touches:
//!   no wire: Unspecified / Output / Input have one tip – on the far (right) end of a horizontal port, on the
//!   Location (bottom) end of a vertical one; Bidirectional has a tip on both ends.
//!   one wire: Input points at the wire (tip on the wired end), Output points away from it (tip on the other end),
//!   Unspecified is a plain rectangle.
//!   wires on both ends: Input has both tips, Output and Unspecified are plain rectangles.
//!   The same by end on a vertical port; a bus acts like a wire.
//! - `Height` 50 is drawn 100 mil high; 100, 200 and 300 as stored (tip 50 / 100 / 150 long).
//! - Name: the port's font and TextColor, vertically centred in the body (baseline 31 mil below the centre line for
//!   the 10-point serif default). `Alignment` 1 = starts 98 mil from the Location end, 0 = centred on the whole
//!   length, 2 = ends 98 mil before the far end. Vertical port: the name reads bottom → top; Alignment 1 = ends
//!   98 mil below the top end, 0 = centred, 2 = starts 98 mil above the bottom end.
//!
//! UNVERIFIED (not measured; the nearest measured rule is applied): a bus on a vertical port or on both ends (counts
//! as a wire), a `Height` below 100 mil other than 50 (drawn 100 mil high like 50). The reference draws an
//! `AutoSize` port as long as its name needs; what it stores as `Width` then is not measured, so the stored `Width`
//! is drawn.
use tr_model::sch::{SchKind, SchObject, Sheet};
use tr_model::units::{mil, Coord, Point};

/// Distance of an aligned name from the end it is aligned to (measured: 98 mil).
pub const TEXT_INSET_MIL: f64 = 98.0;
/// Width of a port record without a `Width` (not seen in a reference file; the painter's old value).
const DEFAULT_WIDTH_MIL: f64 = 500.0;
/// Drawn height of a port record without a `Height`, and the least drawn height (measured: 50 is drawn as 100).
const MIN_HEIGHT_MIL: f64 = 100.0;

/// What is drawn for a port.
#[derive(Debug, Clone, PartialEq)]
pub struct PortLook {
    /// The closed body outline (4 to 6 corners, convex).
    pub outline: Vec<Point>,
    /// An arrow tip on the Location end / on the far end.
    pub tips: (bool, bool),
    /// Anchor of the name, its orientation (0 along X, 1 upwards) and justification (3 left, 4 centre, 5 right of
    /// the text's own reading direction; always the vertical middle).
    pub text_at: Point,
    pub text_orient: u8,
    pub text_just: u8,
}

/// Does the port stand upright (stored `Style` 4 and above)?
pub fn vertical(o: &SchObject) -> bool {
    o.style >= 4
}

/// The port's two ends: Location and the far end (`Width` to the right, or up for a vertical port).
pub fn ends(o: &SchObject) -> (Point, Point) {
    let w = if o.radius > 0 {
        o.radius
    } else {
        mil(DEFAULT_WIDTH_MIL)
    };
    let a = o.location;
    let b = if vertical(o) {
        a + Point::new(0, w)
    } else {
        a + Point::new(w, 0)
    };
    (a, b)
}

/// The height a port's body is drawn with (at least 100 mil).
pub fn height(o: &SchObject) -> Coord {
    o.radius2.max(mil(MIN_HEIGHT_MIL))
}

/// The straight pieces of the sheet's wires and buses – what [`wired_ends`] tests a port against.
pub fn wire_segments(sheet: &Sheet) -> Vec<(Point, Point)> {
    let mut out = Vec::new();
    for o in &sheet.objects {
        if o.deleted || !matches!(o.kind, SchKind::Wire | SchKind::Bus) {
            continue;
        }
        out.extend(o.points.windows(2).map(|w| (w[0], w[1])));
    }
    out
}

fn on_segment(p: Point, a: Point, b: Point) -> bool {
    if p.x < a.x.min(b.x) || p.x > a.x.max(b.x) || p.y < a.y.min(b.y) || p.y > a.y.max(b.y) {
        return false;
    }
    (b.x - a.x) as i128 * (p.y - a.y) as i128 == (b.y - a.y) as i128 * (p.x - a.x) as i128
}

/// Does a wire (or bus) touch the port's Location end / its far end?
pub fn wired_ends(o: &SchObject, segments: &[(Point, Point)]) -> (bool, bool) {
    let (a, b) = ends(o);
    let touches = |p: Point| segments.iter().any(|(s, e)| on_segment(p, *s, *e));
    (touches(a), touches(b))
}

/// Which ends carry an arrow tip (Location end, far end) for the port's I/O type and wired ends.
pub fn tips(io_type: i64, vertical: bool, wired: (bool, bool)) -> (bool, bool) {
    if io_type == 3 {
        return (true, true);
    }
    match wired {
        (false, false) => (vertical, !vertical),
        // wired on both ends: Input points at both wires, Output and Unspecified are plain rectangles
        (true, true) => (io_type == 2, io_type == 2),
        (at_location, _) => match io_type {
            // Input points at the wire
            2 => (at_location, !at_location),
            // Output points away from it
            1 => (!at_location, at_location),
            // Unspecified with a wire: a plain rectangle
            _ => (false, false),
        },
    }
}

/// The look of port `o` whose ends are wired as `wired` (Location end, far end).
pub fn look(o: &SchObject, wired: (bool, bool)) -> PortLook {
    let up = vertical(o);
    let (a, b) = ends(o);
    let len = (b.x - a.x) + (b.y - a.y);
    let h = height(o) / 2;
    let tips = tips(o.props.get_i64("IOType").unwrap_or(0), up, wired);
    // a tip is half the height long; on a port shorter than its two tips they meet in the middle
    let t: Coord = h.min(len / 2);
    // along the body / across it (to the left of the direction)
    let u = |d: Coord| {
        if up {
            Point::new(0, d)
        } else {
            Point::new(d, 0)
        }
    };
    let n = |d: Coord| {
        if up {
            Point::new(-d, 0)
        } else {
            Point::new(0, d)
        }
    };
    let (ta, tb) = (if tips.0 { t } else { 0 }, if tips.1 { t } else { 0 });
    let mut outline = vec![a + u(ta) + n(h), b - u(tb) + n(h)];
    if tips.1 {
        outline.push(b);
    }
    outline.push(b - u(tb) - n(h));
    outline.push(a + u(ta) - n(h));
    if tips.0 {
        outline.push(a);
    }
    let inset = mil(TEXT_INSET_MIL).min(len / 2);
    let mid = Point::new((a.x + b.x) / 2, (a.y + b.y) / 2);
    // (anchor, justification) for a name at the Location end / at the far end
    let near = (a + u(inset), 3);
    let far = (b - u(inset), 5);
    let (text_at, text_just) = match (o.justification, up) {
        (1, false) | (2, true) => near,
        (2, false) | (1, true) => far,
        _ => (mid, 4),
    };
    PortLook {
        outline,
        tips,
        text_at,
        text_orient: up as u8,
        text_just,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::sch::SchId;

    fn port(style: i32, io: i64, width: f64, alignment: u8) -> SchObject {
        let mut o = SchObject::new(SchId(1), SchKind::Port);
        o.location = Point::new(mil(500.0), mil(7000.0));
        o.radius = mil(width);
        o.radius2 = mil(100.0);
        o.style = style;
        o.justification = alignment;
        if io != 0 {
            o.props.set("IOType", io.to_string());
        }
        o
    }

    fn mils(pts: &[Point]) -> Vec<(i64, i64)> {
        pts.iter()
            .map(|p| (p.x / mil(1.0), p.y / mil(1.0)))
            .collect()
    }

    /// Row "Style 0" of the measured sheet: Unspecified, Output and Input have the tip on the right end, 50 mil
    /// long inside the 1000 mil width; Bidirectional has both. Styles 1…3 draw the same.
    #[test]
    fn unconnected_horizontal_ports_have_the_measured_outline() {
        let one_tip = vec![
            (500, 7050),
            (1450, 7050),
            (1500, 7000),
            (1450, 6950),
            (500, 6950),
        ];
        for style in 0..4 {
            for io in 0..3 {
                let l = look(&port(style, io, 1000.0, 1), (false, false));
                assert_eq!(mils(&l.outline), one_tip, "style {style} io {io}");
                assert_eq!(l.tips, (false, true));
            }
            let l = look(&port(style, 3, 1000.0, 1), (false, false));
            assert_eq!(
                mils(&l.outline),
                vec![
                    (550, 7050),
                    (1450, 7050),
                    (1500, 7000),
                    (1450, 6950),
                    (550, 6950),
                    (500, 7000),
                ]
            );
        }
    }

    /// Rows "Style 4…6": the body goes up from Location; one tip = on the Location (bottom) end.
    #[test]
    fn unconnected_vertical_ports_point_down() {
        for style in 4..7 {
            for io in 0..3 {
                let l = look(&port(style, io, 1000.0, 1), (false, false));
                assert_eq!(
                    mils(&l.outline),
                    vec![
                        (450, 7050),
                        (450, 8000),
                        (550, 8000),
                        (550, 7050),
                        (500, 7000),
                    ],
                    "style {style} io {io}"
                );
            }
            let l = look(&port(style, 3, 1000.0, 1), (false, false));
            assert_eq!(l.tips, (true, true));
            assert_eq!(l.outline.len(), 6);
            assert!(mils(&l.outline).contains(&(500, 8000)));
        }
    }

    /// Row C: input + wire on the right → tip right; input + wire on the left → tip left; output + wire on the right
    /// → tip left; unspecified + wire → rectangle.
    #[test]
    fn a_wire_turns_the_tip() {
        assert_eq!(tips(2, false, (false, true)), (false, true));
        assert_eq!(tips(2, false, (true, false)), (true, false));
        assert_eq!(tips(1, false, (false, true)), (true, false));
        assert_eq!(tips(1, false, (true, false)), (false, true));
        assert_eq!(tips(0, false, (false, true)), (false, false));
        assert_eq!(tips(3, false, (false, true)), (true, true));
        let l = look(&port(0, 2, 1000.0, 1), (true, false));
        assert_eq!(
            mils(&l.outline),
            vec![
                (550, 7050),
                (1500, 7050),
                (1500, 6950),
                (550, 6950),
                (500, 7000),
            ]
        );
        let l = look(&port(0, 0, 1000.0, 1), (false, true));
        assert_eq!(
            mils(&l.outline),
            vec![(500, 7050), (1500, 7050), (1500, 6950), (500, 6950)]
        );
    }

    /// Wires on both ends, horizontal and vertical alike: Unspecified and Output are the plain rectangle, Input and
    /// Bidirectional have both tips. One wire on a vertical port: the same rule by end as on a horizontal one.
    #[test]
    fn wires_on_both_ends_and_on_a_vertical_port() {
        for vertical in [false, true] {
            let at = |wired| [0, 1, 2, 3].map(|io| tips(io, vertical, wired));
            let (none, start, far, both) =
                ((false, false), (true, false), (false, true), (true, true));
            assert_eq!(at(both), [none, none, both, both], "{vertical}");
            assert_eq!(at(start), [none, far, start, both], "{vertical}");
            assert_eq!(at(far), [none, start, far, both], "{vertical}");
        }
        let l = look(&port(0, 1, 1000.0, 1), (true, true));
        assert_eq!(
            mils(&l.outline),
            vec![(500, 7050), (1500, 7050), (1500, 6950), (500, 6950)]
        );
        let l = look(&port(4, 2, 1000.0, 1), (true, true));
        assert_eq!(
            mils(&l.outline),
            vec![
                (450, 7050),
                (450, 7950),
                (500, 8000),
                (550, 7950),
                (550, 7050),
                (500, 7000),
            ]
        );
    }

    /// (stored Height, drawn height, tip length) as measured; the name stays on the centre line.
    #[test]
    fn the_height_is_drawn_as_measured() {
        for (stored, drawn, tip) in [
            (50.0, 100, 50),
            (100.0, 100, 50),
            (200.0, 200, 100),
            (300.0, 300, 150),
        ] {
            let mut o = port(0, 0, 1000.0, 1);
            o.radius2 = mil(stored);
            let l = look(&o, (false, false));
            let (top, bottom) = (7000 + drawn / 2, 7000 - drawn / 2);
            assert_eq!(
                mils(&l.outline),
                vec![
                    (500, top),
                    (1500 - tip, top),
                    (1500, 7000),
                    (1500 - tip, bottom),
                    (500, bottom),
                ],
                "Height {stored}"
            );
            assert_eq!(mils(&[l.text_at]), vec![(598, 7000)]);
        }
    }

    /// Alignment row (width 2000): 1 starts 98 mil from Location, 0 is centred on the whole length, 2 ends 98 mil
    /// before the far end; a vertical port's name (Alignment 1) reads upwards and ends 98 mil below the top.
    #[test]
    fn the_name_sits_where_the_alignment_says() {
        let at = |alignment: u8, style: i32| {
            let l = look(&port(style, 0, 2000.0, alignment), (false, false));
            (
                l.text_at.x / mil(1.0),
                l.text_at.y / mil(1.0),
                l.text_orient,
                l.text_just,
            )
        };
        assert_eq!(at(1, 3), (598, 7000, 0, 3));
        assert_eq!(at(0, 3), (1500, 7000, 0, 4));
        assert_eq!(at(2, 3), (2402, 7000, 0, 5));
        assert_eq!(at(1, 4), (500, 8902, 1, 5));
        assert_eq!(at(0, 4), (500, 8000, 1, 4));
        assert_eq!(at(2, 4), (500, 7098, 1, 3));
        // the tip on the Location end does not move the name (measured: wired input and output ports)
        let l = look(&port(0, 2, 1000.0, 1), (true, false));
        assert_eq!(l.text_at.x / mil(1.0), 598);
    }

    #[test]
    fn wires_and_buses_touching_an_end_are_found() {
        let p = port(0, 2, 1000.0, 1);
        let seg = |x0: f64, y0: f64, x1: f64, y1: f64| {
            (Point::new(mil(x0), mil(y0)), Point::new(mil(x1), mil(y1)))
        };
        assert_eq!(wired_ends(&p, &[]), (false, false));
        assert_eq!(
            wired_ends(&p, &[seg(1500.0, 7000.0, 2000.0, 7000.0)]),
            (false, true)
        );
        assert_eq!(
            wired_ends(&p, &[seg(0.0, 7000.0, 500.0, 7000.0)]),
            (true, false)
        );
        // a wire passing through the end, and one that only comes near
        assert_eq!(
            wired_ends(&p, &[seg(500.0, 6000.0, 500.0, 8000.0)]),
            (true, false)
        );
        assert_eq!(
            wired_ends(&p, &[seg(1510.0, 7000.0, 2000.0, 7000.0)]),
            (false, false)
        );
    }

    /// A port shorter than two tips: the outline stays inside its width.
    #[test]
    fn a_short_port_keeps_its_width() {
        let l = look(&port(0, 3, 60.0, 0), (false, false));
        let xs: Vec<i64> = l.outline.iter().map(|p| p.x / mil(1.0)).collect();
        assert_eq!((xs.iter().min(), xs.iter().max()), (Some(&500), Some(&560)));
    }
}
