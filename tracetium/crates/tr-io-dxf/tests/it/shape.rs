//! Closed outlines as the board shape.
use super::*;
use tr_io_dxf::{BoardShape, ShapeProblem};

fn shape(entities: &[&str]) -> Result<Option<BoardShape>, ShapeProblem> {
    let d = drawing(entities);
    let p = plan(&d, &options(&d, Target::BoardShape), &measure);
    assert_eq!(
        p.objects(),
        0,
        "a layer for the board shape gives no tracks"
    );
    p.shape
}

const SQUARE: &str = "0 LWPOLYLINE|8 E|70 1|10 0|20 0|10 40|20 0|10 40|20 30|10 0|20 30";

fn mm2(units2: f64) -> f64 {
    units2 / 1e16
}

#[test]
fn the_largest_outline_is_the_board_and_those_inside_are_cutouts() {
    let s = shape(&[
        "0 CIRCLE|8 E|10 10|20 10|40 2",
        SQUARE,
        "0 LWPOLYLINE|8 E|70 1|10 20|20 20|10 25|20 20|10 25|20 25",
    ])
    .unwrap()
    .unwrap();
    assert!((mm2(s.outline.signed_area()) - 1200.0).abs() < 1e-3);
    let areas: Vec<f64> = s.cutouts.iter().map(|c| mm2(c.signed_area())).collect();
    assert!((areas[0] - std::f64::consts::PI * 4.0).abs() < 1e-3 && s.cutouts[0].has_arcs());
    assert!((areas[1] - 12.5).abs() < 1e-3);
}

#[test]
fn loose_lines_and_arcs_are_joined_over_small_gaps() {
    // a rounded corner; the ends miss each other by up to 3 µm, as in a file with few decimals
    let s = shape(&[
        "0 LINE|8 E|10 0|20 0|11 40|21 0",
        "0 LINE|8 E|10 40.003|20 30|11 40.002|21 0.001",
        "0 LINE|8 E|10 40|20 30.002|11 5|21 30",
        "0 ARC|8 E|10 5|20 25|40 5|50 90|51 180",
        "0 LINE|8 E|10 -0.002|20 25|11 0|21 0",
    ])
    .unwrap()
    .unwrap();
    let want = 1200.0 - (25.0 - std::f64::consts::PI * 25.0 / 4.0);
    assert!((mm2(s.outline.signed_area()) - want).abs() < 0.2);
    // the arc fits both of its corners
    let c = &s.outline;
    let i = c.vertices.iter().position(|v| v.arc.is_some()).unwrap();
    let e = c.vertices[i].arc.unwrap().center;
    let (a, b) = (c.vertices[i].p, c.vertices[(i + 1) % c.len()].p);
    assert!(((a - e).len() - (b - e).len()).abs() < 1000.0);
}

#[test]
fn an_outline_drawn_twice_counts_once() {
    let s = shape(&[SQUARE, SQUARE]).unwrap().unwrap();
    assert!(s.cutouts.is_empty());
}

#[test]
fn what_is_no_board_shape_is_refused_with_the_place() {
    let refused = |e: &[&str]| shape(e).unwrap_err();
    let p = refused(&[
        "0 LINE|8 E|10 0|20 0|11 40|21 0",
        "0 LINE|8 E|10 40|20 0|11 40|21 30",
    ]);
    assert!(p.text.contains("open") && p.at.is_some_and(|a| is_at(a, 0.0, 0.0)));
    // crossing itself
    let p = refused(&["0 LWPOLYLINE|8 E|70 1|10 0|20 0|10 9|20 9|10 9|20 0|10 0|20 9"]);
    assert!(p.text.contains("crosses itself") && p.at.is_some());
    // beside the largest one, over its edge, in another cutout
    for (other, text) in [
        ("0 CIRCLE|8 E|10 60|20 10|40 2", "not inside the largest"),
        ("0 CIRCLE|8 E|10 40|20 10|40 2", "not inside the largest"),
        ("0 CIRCLE|8 E|10 10|20 10|40 1", "Two cutouts"),
        ("0 CIRCLE|8 E|10 12|20 10|40 1", "Two cutouts"),
    ] {
        let p = refused(&[SQUARE, "0 CIRCLE|8 E|10 10|20 10|40 2", other]);
        assert!(p.text.contains(text), "{other}: {}", p.text);
    }
    // a piece that is too far away must not disappear from an outline
    let p = refused(&[SQUARE, "0 LINE|8 E|10 0|20 0|11 9000|21 0"]);
    assert!(p.text.contains("too large"));
    let p = refused(&["0 TEXT|8 E|10 0|20 0|40 1|1 edge"]);
    assert!(p.text.contains("no lines"));
}

#[test]
fn a_shape_with_too_many_pieces_is_refused_at_once() {
    let lines: Vec<String> = (0..6000)
        .map(|i| {
            format!(
                "0 LINE|8 E|10 {i}|20 0|11 {i}|21 1",
                i = f64::from(i) / 10.0
            )
        })
        .collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let t = std::time::Instant::now();
    assert!(shape(&lines).unwrap_err().text.contains("6000 loose lines"));
    assert!(t.elapsed().as_secs() < 5);
}

#[test]
fn an_outline_with_too_many_corners_on_a_straight_edge_is_refused_at_once() {
    // review PR 209 r1-3: corners on one straight edge were dropped one by one before they were counted
    let mut corners: String = (0..120_000)
        .map(|i| format!("|10 {}|20 0", f64::from(i) / 1000.0))
        .collect();
    corners += "|10 130|20 30|10 0|20 30";
    let outline = format!("0 LWPOLYLINE|8 E|70 1{corners}");
    let t = std::time::Instant::now();
    let e = shape(&[&outline]).unwrap_err();
    assert!(e.text.contains("too many corners"), "{}", e.text);
    assert!(t.elapsed().as_secs() < 3, "{:?}", t.elapsed());
    // below the limit the same edge still becomes one
    let mut corners: String = (0..9_000)
        .map(|i| format!("|10 {}|20 0", f64::from(i) / 100.0))
        .collect();
    corners += "|10 100|20 30|10 0|20 30";
    let outline = format!("0 LWPOLYLINE|8 E|70 1{corners}");
    let t = std::time::Instant::now();
    let s = shape(&[&outline]).unwrap().unwrap();
    assert_eq!(s.outline.vertices.len(), 4);
    assert!(t.elapsed().as_secs() < 3, "{:?}", t.elapsed());
}
