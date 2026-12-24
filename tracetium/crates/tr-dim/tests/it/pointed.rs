//! Radial, radial diameter, leader and datum.

use crate::*;
use tr_dim::{
    Datum, DatumItem, DimError, Finding, Leader, Radial, RadialDiameter, Reference, StoredText,
};
use TextPosition as P;

/// Radius 100 about the origin; the knee lies 500 away along (3, 4)/5.
fn radial(text_at: (f64, f64), style: Style) -> Radial {
    Radial {
        center: Point::mil(0.0, 0.0),
        radius: mil(100.0),
        knee: Point::mil(300.0, 400.0),
        text_at: Point::mil(text_at.0, text_at.1),
        angle_step: 0.0,
        stored_text: None,
        style,
    }
}

fn draw(r: &Radial) -> Drawing {
    r.draw(&hundred_by_thirty).expect("a valid dimension")
}

#[test]
fn an_outside_radial_head_points_at_the_arc_from_outside() {
    let d = draw(&radial((400.0, 400.0), outside(P::UniDirectional)));
    assert_eq!(d.texts[0].words, "100");
    assert_eq!(d.heads.len(), 1);
    assert_point(d.heads[0].tip, (60.0, 80.0));
    // 30 outwards is (78, 104), a third of it to either side is (-8, 6)
    assert_point(d.heads[0].wings[0], (70.0, 110.0));
    assert_point(d.heads[0].wings[1], (86.0, 98.0));
    assert_line(&d.lines[0], (60.0, 80.0), (300.0, 400.0));
    assert_line(&d.lines[1], (300.0, 400.0), (400.0, 400.0));
    assert_eq!(d.lines.len(), 2);
    for (p, h) in d
        .handles
        .iter()
        .zip([(60.0, 80.0), (300.0, 400.0), (400.0, 400.0)])
    {
        assert_point(*p, h);
    }
}

#[test]
fn an_inside_radial_head_points_at_the_arc_from_the_centre() {
    let d = draw(&radial((400.0, 400.0), style(P::UniDirectional)));
    assert_point(d.heads[0].tip, (60.0, 80.0));
    // (60 - 18, 80 - 24) and (8, -6) to one side
    assert_point(d.heads[0].wings[0], (50.0, 50.0));
    assert_point(d.heads[0].wings[1], (34.0, 62.0));
    assert_line(&d.lines[0], (0.0, 0.0), (300.0, 400.0));
}

#[test]
fn a_level_radial_text_goes_on_in_the_direction_of_the_line() {
    let right = draw(&radial((400.0, 400.0), outside(P::UniDirectional)));
    assert_text(&right, (410.0, 380.0), 0.0);
    // 200 - 10 - 110
    let left = draw(&radial((200.0, 400.0), outside(P::UniDirectional)));
    assert_text(&left, (80.0, 380.0), 0.0);
    // straight up has no part to the right: left as well, 300 - 120
    let up = draw(&radial((300.0, 500.0), outside(P::UniDirectional)));
    assert_text(&up, (180.0, 480.0), 0.0);
}

#[test]
fn every_other_word_puts_the_radial_text_along_the_line() {
    for position in [
        P::Auto,
        P::Center,
        P::Top,
        P::Bottom,
        P::Right,
        P::Left,
        P::InsideRight,
        P::InsideLeft,
    ] {
        let up = radial((300.0, 500.0), outside(position));
        assert_text(&draw(&up), (320.0, 510.0), 90.0);
        // downwards it still reads from below: 300 - 10 - 110
        let down = radial((300.0, 300.0), outside(position));
        assert_text(&draw(&down), (320.0, 180.0), 90.0);
        let both = RadialDiameter(up).draw(&hundred_by_thirty).expect("valid");
        assert_text(&both, (320.0, 510.0), 90.0);
    }
}

#[test]
fn a_manual_radial_text_is_drawn_where_stored_and_named() {
    let mut r = radial((400.0, 400.0), outside(P::Manual));
    r.stored_text = Some(StoredText {
        corner: Point::mil(1.0, 2.0),
        angle: 30.0,
    });
    let d = draw(&r);
    assert_text(&d, (1.0, 2.0), 30.0);
    assert_eq!(d.findings, [Finding::ManualText]);
}

#[test]
fn both_parts_of_a_radial_line_keep_to_the_angle_step() {
    let mut r = radial((0.0, 0.0), outside(P::UniDirectional));
    r.angle_step = 45.0;
    // 300 away at 21 degrees, which rounds to 0...
    r.knee = Point::mil(280.0, 107.703_296);
    // ...then 100 to the right and 90 up: 45 degrees and hypot(100, 90) long
    r.text_at = Point::mil(400.0, 90.0);
    let d = draw(&r);
    assert_point(d.handles[1], (300.0, 0.0));
    // 134.536240 / sqrt(2) = 95.131488
    assert_point(d.handles[2], (395.131_488, 95.131_488));
}

#[test]
fn a_radial_diameter_has_a_second_head_opposite() {
    let r = RadialDiameter(radial((400.0, 400.0), outside(P::UniDirectional)));
    let d = r.draw(&hundred_by_thirty).expect("a valid dimension");
    assert_eq!(d.texts[0].words, "200");
    assert_text(&d, (410.0, 380.0), 0.0);
    assert_point(d.heads[1].tip, (-60.0, -80.0));
    assert_point(d.heads[1].wings[0], (-70.0, -110.0));
    // 50 long, away from the circle
    assert_line(&d.lines[1], (-60.0, -80.0), (-90.0, -120.0));
    let r = RadialDiameter(radial((400.0, 400.0), style(P::UniDirectional)));
    let d = r.draw(&hundred_by_thirty).expect("a valid dimension");
    assert_point(d.heads[1].wings[0], (-50.0, -50.0));
    assert_line(&d.lines[1], (0.0, 0.0), (-60.0, -80.0));
    assert_eq!(d.handles.len(), 3);
}

fn leader(points: &[(f64, f64)]) -> Leader {
    Leader {
        points: points.iter().map(|(x, y)| Point::mil(*x, *y)).collect(),
        attached: false,
        words: "String".into(),
        shape: false,
        dot: false,
        style: style(P::UniDirectional),
    }
}

#[test]
fn a_leader_text_stands_level_behind_the_last_point() {
    let mut l = leader(&[(0.0, 0.0), (300.0, 400.0), (500.0, 400.0)]);
    l.attached = true;
    let d = l.draw(&hundred_by_thirty).expect("a valid dimension");
    // 8 off the object along (3, 4)/5
    assert_point(d.heads[0].tip, (4.8, 6.4));
    assert_point(d.heads[0].wings[0], (14.8, 36.4));
    assert_line(&d.lines[0], (4.8, 6.4), (300.0, 400.0));
    assert_line(&d.lines[1], (300.0, 400.0), (500.0, 400.0));
    assert_text(&d, (510.0, 380.0), 0.0);
    assert_eq!(d.texts[0].words, "String");
    assert_eq!(d.handles.len(), 3);
    assert_eq!(d.findings, []);
    // the text position has no effect; to the left: 100 - 10 - 110
    for position in [P::Auto, P::Top, P::Manual] {
        let mut l = leader(&[(0.0, 0.0), (300.0, 400.0), (100.0, 400.0)]);
        l.style.text_position = position;
        let d = l.draw(&hundred_by_thirty).expect("a valid dimension");
        assert_text(&d, (-20.0, 380.0), 0.0);
        assert_point(d.heads[0].tip, (0.0, 0.0));
    }
}

#[test]
fn leader_shape_and_dot_are_named() {
    let mut l = leader(&[(0.0, 0.0), (300.0, 400.0)]);
    l.shape = true;
    l.dot = true;
    let d = l.draw(&hundred_by_thirty).expect("a valid dimension");
    assert_eq!(d.findings, [Finding::LeaderShape, Finding::LeaderDot]);
    let same = leader(&[(1.0, 1.0), (1.0, 1.0)]);
    assert_eq!(same.draw(&hundred_by_thirty), Err(DimError::NoDirection));
    let one = leader(&[(1.0, 1.0)]);
    assert_eq!(one.draw(&hundred_by_thirty), Err(DimError::TooFewPoints));
}

fn datum(points: &[(f64, f64)], position: TextPosition) -> Datum {
    Datum {
        items: points
            .iter()
            .map(|(x, y)| DatumItem {
                reference: free(*x, *y),
                stored_text: None,
            })
            .collect(),
        row: Point::mil(0.0, 300.0),
        angle: 0.0,
        style: style(position),
    }
}

#[test]
fn datum_lines_end_on_one_row_with_the_distance_from_the_first_point() {
    let points = [(0.0, 0.0), (200.0, 50.0), (500.0, 400.0)];
    let d = datum(&points, P::UniDirectional)
        .draw(&hundred_by_thirty)
        .expect("a valid dimension");
    let words: Vec<&str> = d.texts.iter().map(|t| t.words.as_str()).collect();
    assert_eq!(words, ["0", "200", "500"]);
    assert_line(&d.lines[1], (200.0, 50.0), (200.0, 300.0));
    assert_line(&d.lines[2], (500.0, 400.0), (500.0, 300.0));
    // half a box to the left of the line, one gap above the row, or a gap and a box below it
    assert_text_at(&d.texts[1], (145.0, 310.0), 0.0);
    assert_text_at(&d.texts[2], (445.0, 250.0), 0.0);
    assert!(d.heads.is_empty());
    assert_eq!(d.handles.len(), 6);
    assert_eq!(d.findings, []);
}

#[test]
fn a_datum_distance_has_no_sign_on_either_side() {
    let mut t = datum(
        &[(0.0, 0.0), (-400.0, 0.0), (400.0, 0.0)],
        P::UniDirectional,
    );
    t.style.format.precision = 2;
    t.style.extension_line_width = mil(16.0);
    let d = t.draw(&hundred_by_thirty).expect("a valid dimension");
    let words: Vec<&str> = d.texts.iter().map(|t| t.words.as_str()).collect();
    assert_eq!(words, ["0.00", "400.00", "400.00"]);
    assert!(d.lines.iter().all(|l| l.width == mil(16.0)));
    assert_eq!(d.findings, []);
}

#[test]
fn a_datum_text_with_another_word_runs_along_its_line() {
    for position in [
        P::Auto,
        P::Center,
        P::Top,
        P::Bottom,
        P::Right,
        P::Left,
        P::InsideRight,
        P::InsideLeft,
    ] {
        let d = datum(&[(0.0, 0.0), (500.0, 400.0)], position)
            .draw(&hundred_by_thirty)
            .expect("a valid dimension");
        assert_text_at(&d.texts[0], (20.0, 310.0), 90.0);
        assert_text_at(&d.texts[1], (520.0, 180.0), 90.0);
    }
}

#[test]
fn a_level_datum_text_on_a_tilted_line_touches_it_with_its_box() {
    let mut t = datum(&[(0.0, 0.0)], P::UniDirectional);
    t.angle = 45.0;
    t.row = Point::mil(0.0, 200.0);
    let d = t.draw(&hundred_by_thirty).expect("a valid dimension");
    assert_line(&d.lines[0], (0.0, 0.0), (-100.0, 100.0));
    // 10 + 20 * sqrt(2) = 38.284271 along (-1, 1)/sqrt(2) moves the middle by 27.071068
    assert_text(&d, (-182.071_068, 107.071_068), 0.0);
}

#[test]
fn datum_cases_without_a_measured_rule_are_named() {
    let d = datum(&[(0.0, 0.0), (-200.0, 0.0), (90.0, 300.0)], P::Manual)
        .draw(&hundred_by_thirty)
        .expect("a valid dimension");
    for f in [
        Finding::DatumPointOnRow,
        Finding::ManualText,
        Finding::ManualTextMissing,
    ] {
        assert!(d.findings.contains(&f), "{f:?}");
    }
    assert_eq!(d.lines.len(), 2);
}

#[test]
fn a_datum_line_starts_off_an_attached_object() {
    let mut t = datum(&[(0.0, 0.0)], P::UniDirectional);
    t.items[0].reference = Reference {
        point: Point::mil(0.0, 0.0),
        edge: Some(mil(25.0)),
    };
    let d = t.draw(&hundred_by_thirty).expect("a valid dimension");
    assert_line(&d.lines[0], (0.0, 33.0), (0.0, 300.0));
}
