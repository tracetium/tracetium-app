//! Centre cross and standard dimension.

use crate::*;
use tr_dim::{Center, Finding, Standard, StandardStyle};

#[test]
fn a_centre_cross_is_two_lines_turned_by_its_angle() {
    let mut c = Center {
        center: Point::mil(10.0, 20.0),
        size: mil(200.0),
        angle: 0.0,
        line_width: mil(7.0),
    };
    let d = c.draw().expect("a valid dimension");
    assert_line(&d.lines[0], (-90.0, 20.0), (110.0, 20.0));
    assert_line(&d.lines[1], (10.0, -80.0), (10.0, 120.0));
    assert_eq!(d.lines[0].width, mil(7.0));
    assert_eq!(d.lines.len(), 2);
    assert_eq!(d.handles.len(), 5);
    // cos 30 = 0.8660254
    c.angle = 30.0;
    let d = c.draw().expect("a valid dimension");
    assert_point(d.lines[0].end, (96.602_540, 70.0));
}

fn standard(len: f64) -> Standard {
    Standard {
        start: Point::mil(0.0, 0.0),
        end: Point::mil(len, 0.0),
        tick: mil(40.0),
        line_width: mil(7.0),
        text_height: mil(60.0),
        text_stroke: mil(5.0),
        style: StandardStyle::None,
    }
}

#[test]
fn a_standard_text_is_centred_exactly_with_a_fixed_gap() {
    let d = standard(795.0)
        .draw(&hundred_by_thirty)
        .expect("a valid dimension");
    // (795 - 110) / 2 = 342.5; the line stops 10 before and after the box
    assert_text(&d, (342.5, -20.0), 0.0);
    assert_eq!(d.lines.len(), 4);
    assert_line(&d.lines[0], (0.0, -40.0), (0.0, 40.0));
    assert_line(&d.lines[1], (795.0, -40.0), (795.0, 40.0));
    assert_line(&d.lines[2], (0.0, 0.0), (332.5, 0.0));
    assert_line(&d.lines[3], (462.5, 0.0), (795.0, 0.0));
    // a head is as long as the text is high
    assert_point(d.heads[0].wings[0], (60.0, 20.0));
    assert_eq!(d.heads[0].width, mil(7.0));
    assert_eq!(d.findings, []);
    assert_eq!(d.handles.len(), 2);
}

#[test]
fn a_short_standard_dimension_has_its_heads_outside_and_the_text_below() {
    let d = standard(150.0)
        .draw(&hundred_by_thirty)
        .expect("a valid dimension");
    assert_text(&d, (20.0, -80.0), 0.0);
    assert_line(&d.lines[2], (-100.0, 0.0), (0.0, 0.0));
    assert_line(&d.lines[3], (150.0, 0.0), (250.0, 0.0));
    assert_point(d.heads[1].wings[0], (210.0, 20.0));
    // room 90: the limit lies somewhere between 73 and 113
    let d = standard(200.0)
        .draw(&hundred_by_thirty)
        .expect("a valid dimension");
    assert_eq!(d.findings, [Finding::FitNearLimit]);
}

#[test]
fn the_style_of_a_standard_dimension_decides_how_the_unit_is_written() {
    for (style, words) in [
        (StandardStyle::None, "795"),
        (StandardStyle::Normal, "795mil"),
        (StandardStyle::Brackets, "795 (mil)"),
        (StandardStyle::Inches, "795"),
    ] {
        let mut s = standard(795.0);
        s.style = style;
        let d = s.draw(&hundred_by_thirty).expect("a valid dimension");
        assert_eq!(d.texts[0].words, words);
    }
}

#[test]
fn a_standard_dimension_placed_backwards_still_reads_forwards() {
    let mut s = standard(795.0);
    std::mem::swap(&mut s.start, &mut s.end);
    let d = s.draw(&hundred_by_thirty).expect("a valid dimension");
    assert_text(&d, (342.5, -20.0), 0.0);
}
