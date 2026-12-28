//! Geometry of the dimension kinds against numbers worked out by hand from the measured rules.

mod angular;
mod fixed;
mod inputs;
mod linear;
mod pointed;
mod present_linear;
mod words;

use tr_dim::{
    ArrowPosition, Drawing, Line, Reference, Style, Text, TextBox, TextPosition, Unit, ValueFormat,
};
use tr_model::units::{mil, to_mil, Point};

/// Words 100 by 30 mil. With the 5 mil stroke of [`style`] the text box is 110 by 40.
pub fn hundred_by_thirty(_: &str) -> TextBox {
    TextBox {
        width: mil(100.0),
        height: mil(30.0),
    }
}

/// Text gap 10, head 30 by 20, line behind an outside head 50, extension lines 12 beyond the line, 8 off an object.
pub fn style(text_position: TextPosition) -> Style {
    Style {
        text_position,
        text_height: mil(30.0),
        text_gap: mil(10.0),
        text_stroke: mil(5.0),
        arrow_position: ArrowPosition::Inside,
        arrow_size: mil(30.0),
        arrow_length: mil(50.0),
        arrow_line_width: mil(6.0),
        extension_offset: mil(12.0),
        extension_line_width: mil(6.0),
        extension_pick_gap: mil(8.0),
        format: ValueFormat {
            unit: Unit::Mils,
            ..ValueFormat::default()
        },
    }
}

pub fn outside(text_position: TextPosition) -> Style {
    Style {
        arrow_position: ArrowPosition::Outside,
        ..style(text_position)
    }
}

pub fn free(x: f64, y: f64) -> Reference {
    Reference::free(Point::mil(x, y))
}

/// Within a thousandth of a mil.
pub fn near(p: Point, x: f64, y: f64) -> bool {
    (to_mil(p.x) - x).abs() < 0.001 && (to_mil(p.y) - y).abs() < 0.001
}

#[track_caller]
pub fn assert_point(p: Point, (x, y): (f64, f64)) {
    assert!(
        near(p, x, y),
        "({}, {}) is not ({x}, {y})",
        to_mil(p.x),
        to_mil(p.y)
    );
}

/// The only text stands with its corner at `corner` and runs at `angle`.
#[track_caller]
pub fn assert_text(d: &Drawing, corner: (f64, f64), angle: f64) {
    let [t] = &d.texts[..] else {
        panic!("one text expected: {:?}", d.texts)
    };
    assert_text_at(t, corner, angle);
}

#[track_caller]
pub fn assert_text_at(t: &Text, corner: (f64, f64), angle: f64) {
    assert_point(t.corner, corner);
    assert!((t.angle - angle).abs() < 1e-6, "angle {}", t.angle);
}

/// A line from `a` to `b` in this direction.
#[track_caller]
pub fn assert_line(l: &Line, a: (f64, f64), b: (f64, f64)) {
    assert_point(l.start, a);
    assert_point(l.end, b);
}

/// The lines of the dimension line itself: a linear dimension has two extension lines before them.
#[track_caller]
pub fn assert_pieces(
    d: &Drawing,
    first: ((f64, f64), (f64, f64)),
    second: ((f64, f64), (f64, f64)),
) {
    assert_eq!(d.lines.len(), 4, "{:?}", d.lines);
    assert_line(&d.lines[2], first.0, first.1);
    assert_line(&d.lines[3], second.0, second.1);
}
