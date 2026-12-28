//! Angle between two lines. The box, gap and arrow values are those of the linear tests.

use crate::*;
use tr_dim::{Angular, Arc, DimError, Finding, StoredText};
use TextPosition as P;

/// The right angle at the origin with an arc of `radius`: ends at (radius, 0) and (0, radius).
fn right_angle(radius: f64, style: Style) -> Angular {
    Angular {
        references: [
            free(400.0, 0.0),
            free(100.0, 0.0),
            free(0.0, 400.0),
            free(0.0, 100.0),
        ],
        radius: mil(radius),
        sector: 3,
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
        assert_eq!(d.findings, []);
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
    under.references = under
        .references
        .map(|r| Reference::free(Point::new(r.point.x, -r.point.y)));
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

/// The first line at 0 degrees, the second at 40, both points 240 from the vertex.
fn forty(sector: u8, radius: f64) -> Angular {
    let on = |deg: f64, r: f64| {
        let (y, x) = deg.to_radians().sin_cos();
        free(r * x, r * y)
    };
    let mut style = style(P::Center);
    style.extension_offset = mil(20.0);
    Angular {
        references: [
            on(0.0, 900.0),
            on(0.0, 240.0),
            on(40.0, 900.0),
            on(40.0, 240.0),
        ],
        radius: mil(radius),
        sector,
        stored_text: None,
        style,
    }
}

/// From the start of the first piece to the end of the last.
#[track_caller]
fn assert_span(d: &Drawing, start: f64, end: f64) {
    let last = d.arcs.last().expect("an arc");
    let stop = (last.start + last.sweep).rem_euclid(360.0);
    let stop = if stop < start { stop + 360.0 } else { stop };
    assert!((d.arcs[0].start - start).abs() < 1e-4, "{:?}", d.arcs);
    assert!((stop - end).abs() < 1e-4, "{:?}", d.arcs);
}

#[test]
fn the_sector_picks_the_measured_one_of_four_angles() {
    for (sector, start, end) in [
        (1, 180.0, 220.0),
        (2, 220.0, 360.0),
        (3, 0.0, 40.0),
        (4, 40.0, 180.0),
    ] {
        let mut a = forty(sector, 500.0);
        let d = draw(&a);
        assert_span(&d, start, end);
        assert_eq!(d.findings, []);
        // the order of the two lines does not matter
        a.references.rotate_left(2);
        assert_span(&draw(&a), start, end);
    }
    // the points of the first line changed over: it now runs towards 180 degrees, 140 from the second
    let mut a = forty(3, 500.0);
    a.references.swap(0, 1);
    assert_span(&draw(&a), 40.0, 180.0);
    a.sector = 0;
    assert_eq!(a.draw(&hundred_by_thirty), Err(DimError::UnknownSector));
}

#[test]
fn angle_extension_lines_run_from_the_measured_point_to_beyond_the_arc() {
    // outwards to a larger radius, inwards to a smaller one
    for (radius, end) in [(500.0, 520.0), (100.0, 80.0)] {
        let mut a = forty(3, radius);
        a.style.extension_line_width = mil(16.0);
        a.style.arrow_line_width = mil(14.0);
        let d = draw(&a);
        assert_eq!(d.lines.len(), 2);
        assert_line(&d.lines[0], (240.0, 0.0), (end, 0.0));
        // cos 40 = 0.7660444, sin 40 = 0.6427876
        assert_line(
            &d.lines[1],
            (183.850_666, 154.269_026),
            (0.766_044_44 * end, 0.642_787_61 * end),
        );
        assert!(d.lines.iter().all(|l| l.width == mil(16.0)));
        assert!(d.arcs.iter().all(|x| x.width == mil(14.0)));
        assert!(d.heads.iter().all(|h| h.width == mil(14.0)));
    }
}

#[test]
fn an_angle_has_no_extension_line_beyond_the_vertex() {
    // sector 1 is opposite both points, sector 4 has the second line on its own side
    assert!(draw(&forty(1, 500.0)).lines.is_empty());
    let d = draw(&forty(4, 500.0));
    assert_eq!(d.lines.len(), 1);
    assert_point(d.lines[0].start, (183.850_666, 154.269_026));
    // from the vertex itself both are drawn, on whichever side the arc is
    let mut a = forty(1, 500.0);
    a.references[1] = free(0.0, 0.0);
    a.references[3] = free(0.0, 0.0);
    let d = draw(&a);
    assert_eq!(d.lines.len(), 2);
    assert_line(&d.lines[0], (0.0, 0.0), (-520.0, 0.0));
}

#[test]
fn an_angle_extension_line_starts_a_gap_off_an_attached_track() {
    // a track 50 wide and a pick gap of 8, towards the arc on either side
    for (radius, start) in [(500.0, 273.0), (100.0, 207.0)] {
        let mut a = forty(3, radius);
        a.references[1].edge = Some(mil(25.0));
        let d = draw(&a);
        assert_point(d.lines[0].start, (start, 0.0));
        assert_point(d.lines[1].start, (183.850_666, 154.269_026));
    }
}

#[test]
fn an_arc_through_the_measured_points_is_named() {
    for radius in [230.0, 240.0, 250.0] {
        assert!(draw(&forty(3, radius))
            .findings
            .contains(&Finding::ArcNearPoint));
    }
    // the gap reaches past the arc and its offset: no line is made up
    let mut a = forty(3, 250.0);
    a.references[1].edge = Some(mil(100.0));
    assert_eq!(draw(&a).lines.len(), 1);
}

#[test]
fn an_angle_is_cut_not_rounded() {
    let mut a = right_angle(500.0, style(P::Center));
    // 89.99 degrees
    a.references[2] = free(300.0 * (0.01f64).to_radians().tan(), 400.0);
    assert_eq!(draw(&a).texts[0].words, "89");
    a.style.format.precision = 1;
    assert_eq!(draw(&a).texts[0].words, "89.9");
}

#[test]
fn parallel_lines_in_opposite_directions_have_no_angle() {
    let mut a = right_angle(500.0, style(P::Center));
    a.references[2] = free(100.0, 50.0);
    a.references[3] = free(400.0, 50.0);
    assert_eq!(a.draw(&hundred_by_thirty), Err(DimError::NoDirection));
}

#[test]
fn an_angle_between_parallel_lines_is_zero_at_the_first_point() {
    // measured: tracks 10 wide, pick gap 11, extension offset 15, arrow length 90, text gap 12
    let on_track = |x: f64, y: f64| Reference {
        point: Point::mil(x, y),
        edge: Some(mil(5.0)),
    };
    let mut a = right_angle(350.0, style(P::Auto));
    a.references = [
        on_track(800.0, 900.0),
        on_track(800.0, 400.0),
        on_track(400.0, 900.0),
        on_track(400.0, 400.0),
    ];
    a.style.extension_pick_gap = mil(11.0);
    a.style.extension_offset = mil(15.0);
    a.style.arrow_length = mil(90.0);
    a.style.text_gap = mil(12.0);
    let d = draw(&a);
    assert_eq!(d.texts[0].words, "0");
    // half of the 40 high box below the point
    assert_text(&d, (902.0, 1230.0), 0.0);
    assert_line(&d.lines[0], (800.0, 416.0), (800.0, 1265.0));
    assert_line(&d.lines[1], (406.8128, 414.4771), (806.387, 1263.5723));
    let tips: Vec<Point> = d.heads.iter().map(|h| h.tip).collect();
    assert_eq!(tips, [Point::mil(800.0, 1250.0); 2]);
    assert!(d.heads[0].wings[0].x > mil(800.0) && d.heads[1].wings[0].x < mil(800.0));
    assert_eq!(d.findings, [Finding::ParallelLines]);

    // opposite directions were not measured
    a.references.swap(2, 3);
    assert_eq!(a.draw(&hundred_by_thirty), Err(DimError::NoDirection));
}
