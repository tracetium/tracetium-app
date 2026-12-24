//! Angle between two lines. The box, gap and arrow values are those of the linear tests.

use crate::*;
use tr_dim::{Angular, Arc, DimError, Finding, StoredText};
use TextPosition as P;

/// The right angle at the origin with an arc of `radius`: ends at (radius, 0) and (0, radius).
fn right_angle(radius: f64, style: Style) -> Angular {
    Angular {
        references: [
            Point::mil(100.0, 0.0),
            Point::mil(400.0, 0.0),
            Point::mil(0.0, 100.0),
            Point::mil(0.0, 400.0),
        ],
        radius: mil(radius),
        sector: 1,
        stored_text: None,
        style,
    }
}

fn draw(a: &Angular) -> Drawing {
    a.draw(&hundred_by_thirty).expect("a valid dimension")
}

#[track_caller]
fn assert_arc(a: &Arc, start: f64, sweep: f64) {
    assert!(
        (a.start - start).abs() < 1e-4 && (a.sweep - sweep).abs() < 1e-4,
        "{a:?}"
    );
    assert_eq!(a.center, Point::ORIGIN);
}

#[test]
fn an_angle_text_on_the_arc_runs_along_the_tangent_and_breaks_the_arc() {
    for position in [P::Auto, P::Center] {
        let d = draw(&right_angle(500.0, style(position)));
        assert_eq!(d.texts[0].words, "90");
        // middle (353.553391, 353.553391); -65 along and -20 across the falling tangent:
        // (-85, 45) / sqrt(2) = (-60.104076, 31.819805)
        assert_text(&d, (293.449_315, 385.373_196), -45.0);
        // the box reaches from 80 before to 50 after the middle: asin(80/500) and asin(50/500)
        assert_eq!(d.arcs.len(), 2);
        assert_arc(&d.arcs[0], 0.0, 45.0 - 5.739_170);
        assert_arc(&d.arcs[1], 45.0 + 9.206_896, 45.0 - 9.206_896);
        assert_eq!(d.findings, [Finding::AngularExtensionLines]);
    }
}

#[test]
fn an_angle_text_above_the_arc_is_away_from_the_vertex() {
    // 1.5 boxes further out: (-25, 105) / sqrt(2)
    let d = draw(&right_angle(500.0, style(P::Top)));
    assert_text(&d, (335.875_721, 427.799_603), -45.0);
    // 1.5 boxes further in: (-145, -15) / sqrt(2)
    let d = draw(&right_angle(500.0, style(P::Bottom)));
    assert_text(&d, (251.022_908, 342.946_789), -45.0);
    // below the vertex the same words change sides on the page
    let mut under = right_angle(500.0, style(P::Top));
    under.references = under.references.map(|p| Point::new(p.x, -p.y));
    let d = draw(&under);
    // middle (353.553391, -353.553391), tangent at 45 degrees, 80 across: (15, -145) / sqrt(2)
    assert_text(
        &d,
        (353.553_391 + 10.606_602, -353.553_391 - 102.530_483),
        45.0,
    );
}

#[test]
fn angle_texts_at_the_ends_follow_the_tangent_there() {
    for (position, corner, angle) in [
        (P::Right, (520.0, -120.0), 90.0),
        (P::Left, (-120.0, 480.0), 0.0),
        (P::InsideRight, (520.0, 60.0), 90.0),
        (P::InsideLeft, (60.0, 480.0), 0.0),
    ] {
        let d = draw(&right_angle(500.0, style(position)));
        assert_text(&d, corner, angle);
    }
    for (position, corner, angle) in [
        (P::Right, (520.0, -170.0), 90.0),
        (P::Left, (-170.0, 480.0), 0.0),
        (P::InsideRight, (520.0, 10.0), 90.0),
        (P::InsideLeft, (10.0, 480.0), 0.0),
    ] {
        let d = draw(&right_angle(500.0, outside(position)));
        assert_text(&d, corner, angle);
    }
    // beyond the end the text leaves the arc whole
    let d = draw(&right_angle(500.0, style(P::Right)));
    assert_eq!(d.arcs.len(), 1);
    assert_arc(&d.arcs[0], 0.0, 90.0);
}

#[test]
fn a_level_angle_text_is_centred_on_the_arc() {
    let d = draw(&right_angle(500.0, style(P::UniDirectional)));
    assert_text(&d, (298.553_391, 333.553_391), 0.0);
    // The box from (283.553391, 318.553391), 130 by 60: the arc enters it through the lower edge at
    // asin(318.553391/500) and leaves it through the upper edge at asin(378.553391/500).
    assert_arc(&d.arcs[0], 0.0, 39.576_416);
    assert_arc(&d.arcs[1], 49.209_798, 90.0 - 49.209_798);
}

#[test]
fn a_manual_angle_text_leaves_the_arc_whole_and_is_named() {
    let mut a = right_angle(500.0, style(P::Manual));
    a.stored_text = Some(StoredText {
        corner: Point::mil(1.0, 2.0),
        angle: 30.0,
    });
    let d = draw(&a);
    assert_text(&d, (1.0, 2.0), 30.0);
    assert_eq!(d.arcs.len(), 1);
    assert!(d.findings.contains(&Finding::ManualText));
}

#[test]
fn outside_angle_heads_have_a_tail_with_the_arrow_length_as_chord() {
    let d = draw(&right_angle(500.0, outside(P::Center)));
    // 2 asin(25/500) = 5.731968
    assert_arc(&d.arcs[0], 360.0 - 5.731_968, 5.731_968);
    assert_arc(&d.arcs[1], 90.0, 5.731_968);
    assert_eq!(d.arcs.len(), 2);
    assert_point(d.heads[0].tip, (500.0, 0.0));
    assert_point(d.heads[0].wings[0], (510.0, -30.0));
    assert_point(d.heads[1].tip, (0.0, 500.0));
    assert_point(d.heads[1].wings[0], (-30.0, 490.0));
    // an Auto text ignores the outside setting
    let d = draw(&right_angle(500.0, outside(P::Auto)));
    assert_point(d.heads[0].wings[0], (490.0, 30.0));
}

#[test]
fn a_text_as_long_as_the_arc_leaves_one_degree_at_the_end() {
    let d = draw(&right_angle(100.0, style(P::Center)));
    // asin(50/100) = 30 on one side, on the other the box covers the rest
    assert_arc(&d.arcs[0], 0.0, 15.0);
    assert_arc(&d.arcs[1], 89.0, 1.0);
    assert!(d.findings.contains(&Finding::SmallRadius));
}

#[test]
fn the_sector_picks_one_of_four_angles() {
    let mut a = right_angle(500.0, style(P::Center));
    // the second line at 60 degrees
    a.references[2] = Point::mil(0.0, 0.0);
    a.references[3] = Point::mil(100.0, 100.0 * 3f64.sqrt());
    for (sector, start, words) in [(1, 0.0, "60"), (2, 60.0, "120"), (3, 180.0, "60")] {
        a.sector = sector;
        // on the axes and at 60 degrees the value may be cut just below: see the test on cut values
        let d = draw(&a);
        assert!((d.arcs[0].start - start).abs() < 1e-4, "{:?}", d.arcs);
        let shown: i32 = d.texts[0].words.parse().expect("a number");
        let full: i32 = words.parse().expect("a number");
        assert!(shown == full || shown == full - 1);
        assert_eq!(d.findings.contains(&Finding::SectorNumbering), sector != 1);
    }
    a.sector = 0;
    assert_eq!(a.draw(&hundred_by_thirty), Err(DimError::UnknownSector));
}

#[test]
fn an_angle_is_cut_not_rounded() {
    let mut a = right_angle(500.0, style(P::Center));
    // 89.99 degrees
    a.references[3] = Point::mil(300.0 * (0.01f64).to_radians().tan(), 400.0);
    assert_eq!(draw(&a).texts[0].words, "89");
    a.style.format.precision = 1;
    assert_eq!(draw(&a).texts[0].words, "89.9");
}

#[test]
fn parallel_lines_have_no_angle() {
    let mut a = right_angle(500.0, style(P::Center));
    a.references[2] = Point::mil(100.0, 50.0);
    a.references[3] = Point::mil(400.0, 50.0);
    assert_eq!(a.draw(&hundred_by_thirty), Err(DimError::NoDirection));
}
