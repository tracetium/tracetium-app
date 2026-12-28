//! Linear, baseline and linear diameter.

use crate::*;
use tr_dim::{
    Baseline, BaselineLine, DimError, Finding, Linear, LinearDiameter, Reference, StoredText,
};
use TextPosition as P;

/// From (0, 0) to (`len`, 0) with the dimension line at y = 200.
fn flat(len: f64, style: Style) -> Linear {
    Linear {
        references: [free(0.0, 0.0), free(len, 0.0)],
        at: Point::mil(0.0, 200.0),
        angle: 0.0,
        stored_text: None,
        style,
    }
}

fn draw(d: &Linear) -> Drawing {
    d.draw(&hundred_by_thirty).expect("a valid dimension")
}

/// Both halves of an unbroken line of 500.
const WHOLE: [((f64, f64), (f64, f64)); 2] = [
    ((0.0, 200.0), (250.0, 200.0)),
    ((250.0, 200.0), (500.0, 200.0)),
];

#[test]
fn a_centred_text_stands_one_gap_left_of_the_middle_and_breaks_the_line() {
    let d = draw(&flat(500.0, style(P::Center)));
    // 500/2 - 110/2 - 10 = 185; 200 - 40/2 = 180
    assert_text(&d, (185.0, 180.0), 0.0);
    assert_eq!(d.texts[0].words, "500");
    // 185 - 10 - 5 = 170; 170 + 110 + 2 * 10 = 300
    assert_pieces(
        &d,
        ((0.0, 200.0), (170.0, 200.0)),
        ((300.0, 200.0), (500.0, 200.0)),
    );
    assert_eq!(d.findings, []);
}

#[test]
fn no_words_leave_two_gaps_before_the_middle_of_the_line() {
    let mut empty = style(P::Center);
    empty.format.no_value = true;
    let d = draw(&flat(500.0, empty));
    assert_eq!(d.texts[0].words, "");
    // 500/2 - 2 * 10 = 230
    assert_pieces(
        &d,
        ((0.0, 200.0), (230.0, 200.0)),
        ((250.0, 200.0), (500.0, 200.0)),
    );
}

#[test]
fn a_text_beside_the_line_leaves_the_line_whole() {
    // Top one box above, Bottom two boxes below; Right 500 + 10, Left -10 - 110
    for (position, corner) in [
        (P::Top, (185.0, 240.0)),
        (P::Bottom, (185.0, 120.0)),
        (P::Right, (510.0, 180.0)),
        (P::Left, (-120.0, 180.0)),
    ] {
        let d = draw(&flat(500.0, style(position)));
        assert_text(&d, corner, 0.0);
        assert_pieces(&d, WHOLE[0], WHOLE[1]);
        assert_eq!(d.findings, []);
    }
}

#[test]
fn a_text_inside_at_one_end_keeps_the_arrow_length_free() {
    // 500 - 50 - 10 - 110 = 330; gap from 330 - 15 = 315 to 315 + 130 = 445
    let d = draw(&flat(500.0, style(P::InsideRight)));
    assert_text(&d, (330.0, 180.0), 0.0);
    assert_pieces(
        &d,
        ((0.0, 200.0), (315.0, 200.0)),
        ((445.0, 200.0), (500.0, 200.0)),
    );
    // 50 + 10 = 60; gap from 45 to 175
    let d = draw(&flat(500.0, style(P::InsideLeft)));
    assert_text(&d, (60.0, 180.0), 0.0);
    assert_pieces(
        &d,
        ((0.0, 200.0), (45.0, 200.0)),
        ((175.0, 200.0), (500.0, 200.0)),
    );
}

#[test]
fn outside_arrows_leave_two_tails_and_move_the_texts_at_the_ends() {
    for (position, corner) in [
        (P::Auto, (185.0, 180.0)),
        (P::Center, (185.0, 180.0)),
        (P::Top, (185.0, 240.0)),
        (P::Bottom, (185.0, 120.0)),
        // 500 + 50 + 10 and -50 - 10 - 110
        (P::Right, (560.0, 180.0)),
        (P::Left, (-170.0, 180.0)),
        // 500 - 10 - 110 and 10: no arrow length inside
        (P::InsideRight, (380.0, 180.0)),
        (P::InsideLeft, (10.0, 180.0)),
        (P::UniDirectional, (195.0, 180.0)),
    ] {
        let d = draw(&flat(500.0, outside(position)));
        assert_text(&d, corner, 0.0);
        assert_pieces(
            &d,
            ((-50.0, 200.0), (0.0, 200.0)),
            ((500.0, 200.0), (550.0, 200.0)),
        );
        // tips at the ends, wings away from the measured length
        assert_point(d.heads[0].tip, (0.0, 200.0));
        assert_point(d.heads[0].wings[0], (-30.0, 190.0));
        assert_point(d.heads[0].wings[1], (-30.0, 210.0));
        assert_point(d.heads[1].tip, (500.0, 200.0));
        assert_point(d.heads[1].wings[0], (530.0, 210.0));
    }
}

#[test]
fn inside_heads_open_towards_each_other() {
    let d = draw(&flat(500.0, style(P::Center)));
    assert_point(d.heads[0].tip, (0.0, 200.0));
    assert_point(d.heads[0].wings[0], (30.0, 210.0));
    assert_point(d.heads[0].wings[1], (30.0, 190.0));
    assert_point(d.heads[1].tip, (500.0, 200.0));
    assert_point(d.heads[1].wings[0], (470.0, 190.0));
    assert_eq!(d.heads[0].width, mil(6.0));
    // four lines and two for each head
    assert_eq!(d.strokes().count(), 8);
}

#[test]
fn an_auto_text_leaves_a_line_that_is_too_short_away_from_the_points() {
    // needs 110 + 2 * 10 + 80 = 210
    let d = draw(&flat(212.0, style(P::Auto)));
    assert_text(&d, (212.0 / 2.0 - 65.0, 180.0), 0.0);
    // points below the line: above it, and the arrows go outside by themselves
    let short = flat(200.0, style(P::Auto));
    let d = draw(&short);
    assert_text(&d, (35.0, 240.0), 0.0);
    assert_line(&d.lines[2], (-50.0, 200.0), (0.0, 200.0));
    // points above the line: below it
    let mut above = short.clone();
    above.at = Point::mil(0.0, -200.0);
    assert_text(&draw(&above), (35.0, -280.0), 0.0);
    // one on either side: behind the right arrow, 200 + 50 + 10
    let mut both = short;
    both.references[1] = free(200.0, 400.0);
    assert_text(&draw(&both), (260.0, 180.0), 0.0);
}

#[test]
fn an_auto_text_close_to_the_measured_limit_is_named() {
    // free room 79 of 80: outside, but between the two measured values
    let d = draw(&flat(209.0, style(P::Auto)));
    assert_eq!(d.texts[0].corner.y, mil(240.0));
    assert_eq!(d.findings, [Finding::FitNearLimit]);
    assert_eq!(draw(&flat(207.0, style(P::Auto))).findings, []);
}

#[test]
fn a_unidirectional_text_is_centred_exactly_and_stays_level() {
    let d = draw(&flat(500.0, style(P::UniDirectional)));
    assert_text(&d, (195.0, 180.0), 0.0);
    // the rule of every text on the line: 195 - 10 - 5 = 180; 180 + 110 + 2 * 10 = 310
    assert_pieces(
        &d,
        ((0.0, 200.0), (180.0, 200.0)),
        ((310.0, 200.0), (500.0, 200.0)),
    );
    let mut up = flat(500.0, style(P::UniDirectional));
    up.references[1] = free(0.0, 500.0);
    up.at = Point::mil(100.0, 0.0);
    up.angle = 90.0;
    let d = draw(&up);
    assert_text(&d, (45.0, 230.0), 0.0);
    // the same free box crossed upwards: 230 - 15 = 215; 215 + 40 + 20 = 275
    assert_pieces(
        &d,
        ((100.0, 0.0), (100.0, 215.0)),
        ((100.0, 275.0), (100.0, 500.0)),
    );
    assert_eq!(d.findings, []);
}

/// Digits 60 high with a stroke of 6: the box reaches 36 up and down from the line's middle, then the free space.
#[test]
fn a_level_text_on_a_steep_line_leaves_the_same_height_free_at_every_slope() {
    let digits = |_: &str| TextBox {
        width: mil(300.0),
        height: mil(60.0),
    };
    // below 36 + gap + 6, above 36 + gap - 6
    for (slope, gap, low, high) in [
        (90.0f64, 10.0, -52.0, 40.0),
        (90.0, 30.0, -72.0, 60.0),
        (60.0, 10.0, -52.0, 40.0),
        (45.0, 10.0, -52.0, 40.0),
        (30.0, 10.0, -52.0, 40.0),
        (-45.0, 10.0, -52.0, 40.0),
    ] {
        let (y, x) = slope.to_radians().sin_cos();
        let mut s = style(P::UniDirectional);
        s.text_stroke = mil(6.0);
        s.text_gap = mil(gap);
        let d = Linear {
            references: [free(-500.0 * x, -500.0 * y), free(500.0 * x, 500.0 * y)],
            at: Point::ORIGIN,
            angle: slope,
            stored_text: None,
            style: s,
        };
        let g = d.draw(&digits).expect("a valid dimension");
        let mut ends = [g.lines[2].end.y, g.lines[3].start.y].map(tr_model::units::to_mil);
        ends.sort_by(f64::total_cmp);
        assert!((ends[0] - low).abs() < 0.002, "{slope}: {ends:?}");
        assert!((ends[1] - high).abs() < 0.002, "{slope}: {ends:?}");
        assert_eq!(g.findings, [], "{slope}");
    }
}

#[test]
fn a_level_text_on_a_slope_that_was_not_measured_is_named() {
    // a flat slope, and a box so narrow that the line leaves it sideways
    for (slope, width) in [(20.0f64, 300.0), (30.0, 20.0)] {
        let (y, x) = slope.to_radians().sin_cos();
        let d = Linear {
            references: [free(0.0, 0.0), free(500.0 * x, 500.0 * y)],
            at: Point::ORIGIN,
            angle: slope,
            stored_text: None,
            style: style(P::UniDirectional),
        };
        let narrow = |_: &str| TextBox {
            width: mil(width),
            height: mil(30.0),
        };
        let g = d.draw(&narrow).expect("a valid dimension");
        assert_eq!(g.findings, [Finding::HorizontalTextOnTiltedLine]);
    }
}

#[test]
fn a_manual_text_stands_where_the_record_says() {
    let mut d = flat(500.0, style(P::Manual));
    d.stored_text = Some(StoredText {
        corner: Point::mil(77.0, 333.0),
        angle: 90.0,
    });
    let g = draw(&d);
    assert_text(&g, (77.0, 333.0), 90.0);
    assert_pieces(&g, WHOLE[0], WHOLE[1]);
    d.stored_text = None;
    let g = draw(&d);
    assert!(g.texts.is_empty());
    assert_eq!(g.findings, [Finding::ManualTextMissing]);
}

#[test]
fn a_vertical_dimension_reads_from_below_whichever_way_it_was_measured() {
    for angle in [90.0, 270.0] {
        let mut d = flat(500.0, style(P::Center));
        d.references = [free(0.0, 500.0), free(0.0, 0.0)];
        d.at = Point::mil(100.0, 0.0);
        d.angle = angle;
        let g = draw(&d);
        // 185 up from the lower end, 20 to the right of the line
        assert_text(&g, (120.0, 185.0), 90.0);
        assert_pieces(
            &g,
            ((100.0, 0.0), (100.0, 170.0)),
            ((100.0, 300.0), (100.0, 500.0)),
        );
    }
}

#[test]
fn a_falling_dimension_reads_downwards() {
    // 3-4-5 triangle: 500 along the direction (4, -3)/5
    let mut d = flat(500.0, style(P::Center));
    d.references = [free(0.0, 0.0), free(400.0, -300.0)];
    d.at = Point::mil(0.0, 0.0);
    d.angle = (3.0f64).atan2(-4.0).to_degrees();
    let g = draw(&d);
    // 185 along (0.8, -0.6) and -20 along (0.6, 0.8)
    assert_text(&g, (136.0, -127.0), -(0.75f64).atan().to_degrees());
}

#[test]
fn extension_lines_start_at_a_free_point_and_a_gap_off_an_object() {
    let mut d = flat(500.0, style(P::Center));
    d.references[1].edge = Some(mil(25.0));
    let g = draw(&d);
    assert_line(&g.lines[0], (0.0, 0.0), (0.0, 212.0));
    assert_line(&g.lines[1], (500.0, 33.0), (500.0, 212.0));
    let handles = [(0.0, 200.0), (500.0, 200.0), (0.0, 0.0), (500.0, 33.0)];
    for (p, h) in g.handles.iter().zip(handles) {
        assert_point(*p, h);
    }
    assert_eq!(g.handles.len(), 4);
}

#[test]
fn a_zero_length_is_level_with_outside_arrows_and_named() {
    let mut d = flat(0.0, style(P::Auto));
    d.angle = 90.0;
    d.references = [free(0.0, 0.0), free(40.0, 0.0)];
    d.at = Point::mil(100.0, 0.0);
    let g = draw(&d);
    assert_eq!(g.texts[0].angle, 0.0);
    assert_eq!(g.texts[0].words, "0");
    assert_line(&g.lines[2], (50.0, 0.0), (100.0, 0.0));
    assert_line(&g.lines[3], (100.0, 0.0), (150.0, 0.0));
    assert!(g.findings.contains(&Finding::ZeroLength));
}

#[test]
fn cases_the_measured_rules_missed_are_named() {
    let d = draw(&flat(100.0, style(P::InsideRight)));
    assert_eq!(d.findings, [Finding::TextWiderThanSpace]);
    // 45 + 130 runs over the right end
    let d = draw(&flat(150.0, style(P::InsideLeft)));
    assert_eq!(d.findings, [Finding::TextWiderThanSpace]);
    let d = draw(&flat(100.0, style(P::UniDirectional)));
    assert_eq!(d.findings, [Finding::TextWiderThanSpace]);
    let mut truetype = style(P::Center);
    truetype.text_stroke = 0;
    let d = draw(&flat(150.0, truetype));
    assert_eq!(d.findings, [Finding::ShortLineWithTrueType]);
}

#[test]
fn arrow_and_extension_lines_have_their_own_widths() {
    let mut s = style(P::Center);
    s.arrow_line_width = mil(14.0);
    s.extension_line_width = mil(16.0);
    let d = draw(&flat(500.0, s));
    let widths: Vec<_> = d.lines.iter().map(|l| l.width).collect();
    assert_eq!(widths, [16.0, 16.0, 14.0, 14.0].map(mil));
    assert!(d.heads.iter().all(|h| h.width == mil(14.0)));
    assert_eq!(d.findings, []);
}

#[test]
fn every_baseline_distance_starts_at_the_first_point() {
    let line = |y: f64| BaselineLine {
        at: Point::mil(0.0, y),
        stored_text: None,
    };
    let b = Baseline {
        references: vec![free(0.0, 0.0), free(500.0, 0.0), free(800.0, 0.0)],
        lines: vec![line(200.0), line(300.0)],
        angle: 0.0,
        style: style(P::Center),
    };
    let d = b.draw(&hundred_by_thirty).expect("a valid dimension");
    let words: Vec<&str> = d.texts.iter().map(|t| t.words.as_str()).collect();
    assert_eq!(words, ["500", "800"]);
    assert_text_at(&d.texts[0], (185.0, 180.0), 0.0);
    // 800/2 - 65 = 335
    assert_text_at(&d.texts[1], (335.0, 280.0), 0.0);
    // three starts of extension lines, two ends of each line
    assert_eq!(d.handles.len(), 7);
    assert_point(d.handles[2], (800.0, 0.0));
    assert_point(d.handles[6], (800.0, 300.0));

    let short = Baseline {
        lines: vec![line(200.0)],
        ..b
    };
    assert_eq!(short.draw(&hundred_by_thirty), Err(DimError::TooFewPoints));
}

#[test]
fn a_linear_diameter_measures_across_the_circle() {
    let mut l = LinearDiameter {
        center: Point::mil(1000.0, 0.0),
        radius: mil(250.0),
        edge: None,
        at: Point::mil(0.0, 200.0),
        angle: 0.0,
        stored_text: None,
        style: style(P::Center),
    };
    let d = l.draw(&hundred_by_thirty).expect("a valid dimension");
    assert_eq!(d.texts[0].words, "500");
    assert_text(&d, (750.0 + 185.0, 180.0), 0.0);
    assert_line(&d.lines[0], (750.0, 0.0), (750.0, 212.0));
    assert_eq!(d.handles.len(), 4);
    // on the centre each extension line starts at an end of the dimension line
    l.at = l.center;
    let d = l.draw(&hundred_by_thirty).expect("a valid dimension");
    assert_eq!(d.handles.len(), 2);
}

#[test]
fn a_line_inside_the_gap_is_crossed_backwards() {
    let mut d = flat(500.0, style(P::Center));
    d.references[0] = Reference {
        point: Point::mil(0.0, 0.0),
        edge: Some(mil(300.0)),
    };
    // from 308 back over the line at 200 to 188
    assert_line(&draw(&d).lines[0], (0.0, 308.0), (0.0, 188.0));
}
