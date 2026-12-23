//! Polygon pours in the Gerber copper files like RefEDA's released Gerber X2 (corpus check in tr-ui
//! a local reference test): per net the union of its pours and free copper regions; every holed piece dark
//! (outer contour only), then its holes in one clear block, pieces without holes after the clear blocks, all before
//! tracks / pads; a hole that would erase copper written before it keeps the cut-in form. Contours come from the
//! union (start vertex not fixed), so the checks look for corner coordinates, not for the first vertex.
use tr_model::shape::{Contour, Shape};
use tr_model::{units::mm, Board, Layer, Point, PourSettings, Rect};
use tr_out::gerber::GerberOptions;

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Contour {
    Contour::rect(Rect::new(Point::mm(x0, y0), Point::mm(x1, y1)))
}

fn copper_l2(board: &Board) -> String {
    let set = tr_out::fabrication_set(board, &GerberOptions::default());
    let f = set
        .iter()
        .find(|f| String::from_utf8_lossy(&f.bytes).contains("%TF.FileFunction,Copper,L2,Bot"))
        .expect("bottom copper");
    String::from_utf8_lossy(&f.bytes).to_string()
}

#[test]
fn pour_holes_are_a_clear_block_after_the_islands_and_before_the_tracks() {
    let mut b = Board::builder(2, mm(1.6));
    let gnd = b.net("GND");
    let p = b.add_polygon(
        "GP",
        Layer::Copper(1),
        rect(0.0, 0.0, 20.0, 20.0),
        Some(gnd),
        PourSettings::default(),
    );
    let mut island = Shape::new(rect(1.0, 1.0, 19.0, 19.0));
    island.holes = vec![rect(5.0, 5.0, 7.0, 7.0), rect(12.0, 12.0, 14.0, 15.0)];
    b.polygon_mut(p).unwrap().fill = Some(vec![island, Shape::new(rect(30.0, 1.0, 32.0, 3.0))]);
    b.add_track(
        Layer::Copper(1),
        Point::mm(6.0, 6.0),
        Point::mm(25.0, 6.0),
        mm(0.2),
        Some(gnd),
    );
    let cu = copper_l2(&b.build());
    let (lpc, lpd) = (
        cu.find("%LPC*%").expect(&cu),
        cu.rfind("%LPD*%").expect(&cu),
    );
    // the holed island dark (outer only), its two holes clear, then the island without holes, then the track
    assert_eq!(cu[..lpc].matches("G36*").count(), 1, "{cu}");
    assert_eq!(cu[lpc..lpd].matches("G36*").count(), 2, "{cu}");
    assert!(cu[lpc..lpd].contains("X5000000Y5000000D0"), "{cu}");
    assert!(cu[lpc..lpd].contains("X12000000Y12000000D0"), "{cu}");
    assert_eq!(cu[lpd..].matches("G36*").count(), 1, "{cu}");
    assert!(
        cu[lpd..].find("X30000000Y1000000D0").unwrap()
            < cu[lpd..].find("X25000000Y6000000D01*").unwrap(),
        "island without holes before the track: {cu}"
    );
    assert!(
        cu[lpd..].contains("X25000000Y6000000D01*"),
        "track after the clear block: {cu}"
    );
    // the dark island has no cut-in to a hole
    assert!(!cu[..lpc].contains("X5000000Y5000000"), "{cu}");
}

#[test]
fn a_hole_over_earlier_copper_keeps_the_cut_in_form() {
    let mut b = Board::builder(2, mm(1.6));
    let (gnd, vcc) = (b.net("GND"), b.net("VCC"));
    // polygon A (written first, same level): an island reaching into the hole of polygon B
    let a = b.add_polygon(
        "A",
        Layer::Copper(1),
        rect(4.0, 4.0, 6.0, 6.0),
        Some(vcc),
        PourSettings::default(),
    );
    let mut ai = Shape::new(rect(4.0, 4.0, 6.0, 6.0));
    ai.holes = vec![rect(4.5, 4.5, 4.6, 4.6)];
    b.polygon_mut(a).unwrap().fill = Some(vec![ai]);
    // polygon B: its hole box touches A's copper → clearing it would erase A
    let p = b.add_polygon(
        "B",
        Layer::Copper(1),
        rect(0.0, 0.0, 20.0, 20.0),
        Some(gnd),
        PourSettings::default(),
    );
    let mut island = Shape::new(rect(1.0, 1.0, 19.0, 19.0));
    island.holes = vec![rect(5.0, 5.0, 8.0, 8.0)];
    b.polygon_mut(p).unwrap().fill = Some(vec![island]);
    let cu = copper_l2(&b.build());
    // A's copper must survive: either B's hole is cleared BEFORE A is written, or B keeps the cut-in form
    let blocks: Vec<&str> = cu.split("%LP").collect();
    let a_at = blocks
        .iter()
        .position(|b| b.starts_with("D*%") && b.contains("X6000000Y6000000D0"))
        .expect(&cu);
    match blocks
        .iter()
        .position(|b| b.starts_with("C*%") && b.contains("X8000000Y8000000D0"))
    {
        Some(c) => assert!(c < a_at, "B's hole cleared after A was written: {cu}"),
        None => assert!(
            blocks.iter().any(|b| b.starts_with("D*%")
                && b.contains("X1000000Y1000000D0")
                && b.contains("X8000000Y8000000D0")),
            "B's cut-in reaches its hole: {cu}"
        ),
    }
    // A's own hole: cleared after A, or cut into A (B's copper lies under it – overlapping nets)
    assert!(
        blocks[a_at..]
            .iter()
            .any(|b| b.contains("X4500000Y4500000D0")),
        "{cu}"
    );
}

#[test]
fn an_island_inside_a_hole_comes_in_the_next_dark_block() {
    let mut b = Board::builder(2, mm(1.6));
    let gnd = b.net("GND");
    let p = b.add_polygon(
        "GP",
        Layer::Copper(1),
        rect(0.0, 0.0, 20.0, 20.0),
        Some(gnd),
        PourSettings::default(),
    );
    let mut main = Shape::new(rect(1.0, 1.0, 19.0, 19.0));
    main.holes = vec![rect(4.0, 4.0, 10.0, 10.0)];
    let mut inner = Shape::new(rect(5.0, 5.0, 9.0, 9.0));
    inner.holes = vec![rect(6.0, 6.0, 8.0, 8.0)];
    // the nested island first in the file order – the level still puts it after the main island's hole
    b.polygon_mut(p).unwrap().fill = Some(vec![inner, main]);
    let cu = copper_l2(&b.build());
    let blocks: Vec<&str> = cu.split("%LP").collect();
    // header LPD, [D main][C hole][D inner][C inner hole][D rest]
    assert_eq!(cu.matches("%LPC*%").count(), 2, "{cu}");
    let c1 = blocks.iter().position(|b| b.starts_with("C*%")).expect(&cu);
    assert!(
        blocks[c1 - 1].contains("X1000000Y1000000D0"),
        "main island dark first: {cu}"
    );
    assert!(
        blocks[c1].contains("X4000000Y4000000D0"),
        "its hole clear: {cu}"
    );
    assert!(
        blocks[c1 + 1].contains("X5000000Y5000000D0"),
        "nested island after: {cu}"
    );
    assert!(
        blocks[c1 + 2].contains("X6000000Y6000000D0"),
        "its hole clear: {cu}"
    );
}
