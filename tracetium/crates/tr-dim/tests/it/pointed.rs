//! Radial, radial diameter, leader and datum.

use crate::*;
use tr_dim::{
    Datum, DatumItem, DimError, Finding, Leader, LeaderShape, Radial, RadialDiameter, Reference,
    StoredText,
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
        stored_text: None,
        shape: None,
        shape_size: mil(120.0),
        dot: None,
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
    // to the left: 100 - 10 - 110
    let l = leader(&[(0.0, 0.0), (300.0, 400.0), (100.0, 400.0)]);
    let d = l.draw(&hundred_by_thirty).expect("a valid dimension");
    assert_text(&d, (-20.0, 380.0), 0.0);
    assert_point(d.heads[0].tip, (0.0, 0.0));
}

#[test]
fn a_leader_text_runs_along_the_last_line_unless_it_is_unidirectional() {
    // measured: "Fiducial" with a height of 50 and a stroke of 5 has a box of 359.887 by 59.984, the gap is 12;
    // end of the line, level corner, turned corner and angle
    let words = |_: &str| TextBox {
        width: mil(349.887),
        height: mil(49.984),
    };
    for (end, level, turned, angle) in [
        (
            (400.0, 1800.0),
            (412.0, 1770.008),
            (429.693, 1787.278),
            45.0,
        ),
        (
            (200.0, 1800.0),
            (-171.887, 1770.008),
            (-84.171, 2041.756),
            -45.0,
        ),
        (
            (300.0, 1550.0),
            (-71.887, 1520.008),
            (329.992, 1178.113),
            90.0,
        ),
    ] {
        let mut l = leader(&[(300.0, 1400.0), (300.0, 1700.0), end]);
        l.style.text_gap = mil(12.0);
        l.style.text_stroke = mil(5.0);
        assert_text(&l.draw(&words).expect("a valid dimension"), level, 0.0);
        for position in [P::Auto, P::Center, P::Top, P::Left, P::InsideRight] {
            l.style.text_position = position;
            assert_text(&l.draw(&words).expect("a valid dimension"), turned, angle);
        }
        l.style.text_position = P::Manual;
        l.stored_text = Some(StoredText {
            corner: Point::mil(7.0, 8.0),
            angle: 30.0,
        });
        let d = l.draw(&words).expect("a valid dimension");
        assert_text(&d, (7.0, 8.0), 30.0);
        assert_eq!(d.findings, []);
        l.stored_text = None;
        let d = l.draw(&words).expect("a valid dimension");
        assert_eq!(d.findings, [Finding::ManualTextMissing]);
    }
}

#[test]
fn a_unidirectional_leader_has_its_shape_level_beside_the_end() {
    // measured with a square of 40
    for (end, middle) in [
        ((400.0, 1800.0), (420.0, 1800.0)),
        ((200.0, 1800.0), (180.0, 1800.0)),
        ((300.0, 1550.0), (280.0, 1550.0)),
    ] {
        let mut l = leader(&[(300.0, 1400.0), (300.0, 1700.0), end]);
        l.shape = Some(LeaderShape::Square);
        l.shape_size = mil(40.0);
        let d = l.draw(&hundred_by_thirty).expect("a valid dimension");
        assert_text(&d, (middle.0 - 65.0, middle.1 - 20.0), 0.0);
        let (mut low, mut high) = (d.lines[2].start, d.lines[2].start);
        for line in &d.lines[2..] {
            low = Point::new(low.x.min(line.start.x), low.y.min(line.start.y));
            high = Point::new(high.x.max(line.start.x), high.y.max(line.start.y));
        }
        assert_point(low, (middle.0 - 20.0, middle.1 - 20.0));
        assert_point(high, (middle.0 + 20.0, middle.1 + 20.0));
    }
}

#[test]
fn a_leader_shape_starts_at_the_end_of_the_line_around_the_middle_of_the_text() {
    let mut l = leader(&[(0.0, 0.0), (300.0, 400.0), (500.0, 400.0)]);
    let plain = l.draw(&hundred_by_thirty).expect("a valid dimension");
    l.shape = Some(LeaderShape::Circle);
    let d = l.draw(&hundred_by_thirty).expect("a valid dimension");
    // 120 wide from (500, 400) on
    assert_eq!(d.arcs.len(), 1);
    assert_point(d.arcs[0].center, (560.0, 400.0));
    assert_eq!((d.arcs[0].radius, d.arcs[0].sweep), (mil(60.0), 360.0));
    assert_eq!(d.lines, plain.lines);
    // the box of the text is 110 by 40, the gap of 10 stands in front of the middle
    assert_text(&d, (495.0, 380.0), 0.0);
    assert_eq!(d.findings, []);

    l.shape = Some(LeaderShape::Square);
    let d = l.draw(&hundred_by_thirty).expect("a valid dimension");
    assert_eq!(d.lines.len(), plain.lines.len() + 4);
    assert_line(&d.lines[2], (500.0, 340.0), (620.0, 340.0));
    assert_line(&d.lines[3], (620.0, 340.0), (620.0, 460.0));
    assert_line(&d.lines[4], (620.0, 460.0), (500.0, 460.0));
    assert_line(&d.lines[5], (500.0, 460.0), (500.0, 340.0));
    assert_eq!(d.texts.len(), 1);
}

#[test]
fn a_leader_shape_is_turned_with_the_line_and_its_text_stays_readable() {
    // measured with a size of 40: end of the line, middle of the shape, angle of the text
    let from = (300.0, 1700.0);
    for (end, middle, angle) in [
        ((400.0, 1700.0), (420.0, 1700.0), 0.0),
        ((300.0, 1850.0), (300.0, 1870.0), 90.0),
        ((200.0, 1700.0), (180.0, 1700.0), 0.0),
        ((400.0, 1800.0), (414.142, 1814.142), 45.0),
        ((200.0, 1600.0), (185.857, 1585.857), 45.0),
        ((200.0, 1800.0), (185.857, 1814.142), -45.0),
        ((300.0, 1550.0), (300.0, 1530.0), 90.0),
    ] {
        let mut l = leader(&[(300.0, 1400.0), from, end]);
        l.style.text_position = P::Auto;
        l.shape = Some(LeaderShape::Circle);
        l.shape_size = mil(40.0);
        let d = l.draw(&hundred_by_thirty).expect("a valid dimension");
        assert_point(d.arcs[0].center, middle);
        // half of 110 and the gap of 10 back and half of 40 to the right of the reading direction
        let (s, c) = f64::to_radians(angle).sin_cos();
        let corner = (
            middle.0 - 65.0 * c + 20.0 * s,
            middle.1 - 65.0 * s - 20.0 * c,
        );
        assert_text(&d, corner, angle);
        assert_eq!(d.findings, [], "{end:?}");
    }
    let mut l = leader(&[(300.0, 1400.0), from, (400.0, 1800.0)]);
    l.style.text_position = P::Auto;
    l.shape = Some(LeaderShape::Square);
    l.shape_size = mil(40.0);
    let d = l.draw(&hundred_by_thirty).expect("a valid dimension");
    let corners = [
        (414.142, 1785.857),
        (442.426, 1814.142),
        (414.142, 1842.426),
        (385.857, 1814.142),
    ];
    for k in 0..4 {
        assert_line(&d.lines[2 + k], corners[k], corners[(k + 1) % 4]);
    }
}

#[test]
fn a_leader_dot_is_a_full_disc_on_the_tip() {
    let mut l = leader(&[(0.0, 0.0), (300.0, 0.0)]);
    l.dot = Some(mil(40.0));
    let d = l.draw(&hundred_by_thirty).expect("a valid dimension");
    assert!(d.heads.is_empty());
    assert_eq!(d.arcs.len(), 1);
    let dot = &d.arcs[0];
    assert_point(dot.center, (0.0, 0.0));
    // from the middle out to half of 40
    assert_eq!(dot.radius - dot.width / 2, 0);
    assert_eq!(dot.radius + dot.width / 2, mil(20.0));
}

#[test]
fn an_attached_leader_whose_head_reaches_its_end_keeps_the_way_of_its_line() {
    // the pick gap is 8: the head ends on the second point or beyond it
    for end in [(0.0, 8.0), (0.0, 5.0)] {
        let mut l = leader(&[(0.0, 0.0), end]);
        l.shape = Some(LeaderShape::Square);
        for position in [P::Auto, P::Center, P::UniDirectional] {
            l.style.text_position = position;
            l.attached = false;
            let free = l.draw(&hundred_by_thirty).expect("a valid dimension");
            l.attached = true;
            let d = l.draw(&hundred_by_thirty).expect("a valid dimension");
            assert_eq!(
                d.findings,
                [Finding::LeaderTipAtEnd],
                "{end:?} {position:?}"
            );
            assert!(d.texts[0].angle.is_finite(), "{end:?} {position:?}");
            // text and shape stand as for the same line without the pick gap
            assert_eq!(d.texts, free.texts, "{end:?} {position:?}");
            // the four sides of the square come last; a line of no length is not drawn
            let square = |lines: &[tr_dim::Line]| lines[lines.len() - 4..].to_vec();
            assert_eq!(
                square(&d.lines),
                square(&free.lines),
                "{end:?} {position:?}"
            );
            assert!(
                square(&d.lines).iter().all(|s| s.start != s.end),
                "{:?}",
                d.lines
            );
        }
    }
}

#[test]
fn a_leader_without_a_direction_is_an_error() {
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
