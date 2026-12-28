//! The columns Center, Ref and Pad of the pick-and-place report against the values and rules measured in the reference
//! tool: which pad Pad-X/Y tells, and where pads with copper beside their hole and parts without pads stand.

use tr_model::{mm, Board, BoardBuilder, Hole, Layer, PadShape, Point, Rect, Side};
use tr_out::assembly::Variant;
use tr_out::pnp_report::{pick_and_place_report_csv, PnpHeader, PnpReportColumn, PnpReportFormat};

fn builder() -> BoardBuilder {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::ORIGIN, Point::mm(100.0, 100.0)));
    b
}

/// Center-X, Center-Y, Ref-X, Ref-Y, Pad-X, Pad-Y in mm of every part, in the order of the board.
fn rows(board: &Board) -> Vec<[f64; 6]> {
    rows_with(board, false)
}

fn rows_with(board: &Board, y_flip: bool) -> Vec<[f64; 6]> {
    let names = ["Center-X", "Center-Y", "Ref-X", "Ref-Y", "Pad-X", "Pad-Y"];
    let column = |n: &str| PnpReportColumn {
        name: n.into(),
        fixed: true,
        metric: true,
    };
    let format = PnpReportFormat {
        show_units: false,
        y_flip,
        columns: names.into_iter().map(column).collect(),
        ..Default::default()
    };
    let header = PnpHeader::default();
    let bytes = pick_and_place_report_csv(board, &Variant::default(), &format, &header);
    let text = String::from_utf8(bytes).unwrap();
    let table = text.lines().skip_while(|l| !l.contains("Center-X")).skip(1);
    table
        .map(|l| {
            let v = l.split(',').map(|t| t.trim_matches('"').parse().unwrap());
            v.collect::<Vec<f64>>().try_into().unwrap()
        })
        .collect()
}

/// Pad-X of a part whose pads, in the order of the file, have these names; pad k stands at x = k + 1.
fn told(names: &[&str]) -> f64 {
    let mut b = builder();
    let c = b.add_component("U1", "X", Point::mm(50.0, 50.0), 0.0, Side::Top);
    for (k, name) in names.iter().enumerate() {
        let at = Point::mm(k as f64 + 1.0, 5.0);
        let land = PadShape::rect(mm(0.5), mm(0.5));
        b.add_smd_pad(Some(c), name, at, Layer::Copper(0), land, None);
    }
    let row = rows(&b.build())[0];
    assert_eq!(row[5], 5.0);
    row[4]
}

#[test]
fn the_pad_columns_tell_the_pad_the_reference_tells() {
    for (names, pad) in [
        // one of the three names, wherever it stands
        (&["2", "1", "3"][..], 2.0),
        (&["K", "A"], 2.0),
        (&["B1", "A1", "A2"], 2.0),
        // several: the last one, no name goes first
        (&["1", "A", "A1", "2"], 3.0),
        (&["A1", "A", "1"], 3.0),
        (&["A", "1", "A1"], 3.0),
        (&["1", "2", "1"], 3.0),
        // none: the first pad, whatever it is called
        (&["3", "2", "4"], 1.0),
        (
            &[
                "2", "a", "a1", "01", "1A", "B1", "K", "P1", "PIN1", "EP", "+", "0", "",
            ],
            1.0,
        ),
    ] {
        assert_eq!(told(names), pad, "{names:?}");
    }
}

/// Part A of the measurement (pads at -0.95/-1, 0.95/-1 and 0/1, the reference point between them) on both sides, also
/// with the origin of the board moved: it is taken from all three points.
#[test]
fn a_turned_part_gives_the_measured_columns() {
    let (top, bottom) = (Side::Top, Side::Bottom);
    let measured = [
        (top, 0.0, [40.0, 40.0, 40.0, 40.0, 39.05, 39.0]),
        (top, 30.0, [55.4114, 39.7625, 55.0, 40.0, 54.6773, 38.6590]),
        (top, 45.0, [70.3359, 39.6641, 70.0, 40.0, 70.0354, 38.6211]),
        (top, 90.0, [85.0, 40.0, 85.0, 40.0, 86.0, 39.05]),
        (bottom, 0.0, [40.0, 55.0, 40.0, 55.0, 39.05, 56.0]),
        (
            bottom,
            30.0,
            [54.5886, 55.2375, 55.0, 55.0, 53.6773, 55.3910],
        ),
        (
            bottom,
            45.0,
            [69.6641, 55.3359, 70.0, 55.0, 68.6211, 55.0354],
        ),
        (bottom, 90.0, [85.0, 55.0, 85.0, 55.0, 84.0, 54.05]),
    ];
    let mut b = builder();
    for (i, (side, angle, want)) in measured.iter().enumerate() {
        let at = Point::mm(want[2], want[3]);
        let c = b.add_component(&format!("Q{i}"), "SOT-23", at, *angle, *side);
        let (sin, cos) = f64::to_radians(*angle).sin_cos();
        let (layer, down) = match side {
            Side::Top => (Layer::Copper(0), 1.0),
            _ => (Layer::Copper(1), -1.0),
        };
        for (name, x, y) in [("3", 0.0, down), ("2", 0.95, -down), ("1", -0.95, -down)] {
            let pad = Point::mm(want[2] + x * cos - y * sin, want[3] + x * sin + y * cos);
            let land = PadShape::rect(mm(0.6), mm(0.7));
            b.add_smd_pad(Some(c), name, pad, layer, land, None);
        }
    }
    let board = b.build();
    let mut b = BoardBuilder::from_board(board.clone());
    b.origin(Point::mm(50.0, 45.0));
    let moved = b.build();
    let check = |rows: Vec<[f64; 6]>, from: [f64; 2], flip: bool| {
        assert_eq!(rows.len(), measured.len());
        for (row, (side, angle, want)) in rows.iter().zip(&measured) {
            for (k, (got, want)) in row.iter().zip(want).enumerate() {
                // Y-Flip turns the sign of Ref-Y and Pad-Y on the bottom, Center-Y stays
                let turned = flip && *side == bottom && (k == 3 || k == 5);
                let want = (want - from[k % 2]) * if turned { -1.0 } else { 1.0 };
                // four decimals in both files
                assert!((got - want).abs() < 1.5e-4, "{side:?} {angle}°: {row:?}");
            }
        }
    };
    check(rows(&board), [0.0, 0.0], false);
    check(rows(&moved), [50.0, 45.0], false);
    check(rows_with(&board, true), [0.0, 0.0], true);
}

/// The name of a footprint has underscores for its spaces, designator and comment keep them.
#[test]
fn only_the_footprint_loses_its_spaces() {
    let mut b = builder();
    let c = b.add_component("R 1", "SOT 23 x", Point::mm(5.0, 5.0), 0.0, Side::Top);
    b.component_mut(c).unwrap().comment = "10 k".into();
    let format = PnpReportFormat {
        columns: ["Designator", "Comment", "Footprint"]
            .map(|n| PnpReportColumn {
                name: n.into(),
                fixed: true,
                metric: false,
            })
            .to_vec(),
        ..Default::default()
    };
    let header = PnpHeader::default();
    let bytes = pick_and_place_report_csv(&b.build(), &Variant::default(), &format, &header);
    let text = String::from_utf8(bytes).unwrap();
    let last = text.lines().last().unwrap();
    assert_eq!(last, r#""R 1","10 k","SOT_23_x""#);
}

/// Copper beside the hole does not move the pad, neither for Center nor for Pad; a part without pads has 0 / 0 for both
/// and keeps its reference point.
#[test]
fn a_pad_stands_at_its_hole_and_a_part_without_pads_at_zero() {
    let mut b = builder();
    let c = b.add_component("J1", "X", Point::mm(10.0, 20.0), 0.0, Side::Top);
    let mut land = PadShape::rect(mm(3.0), mm(1.5));
    let PadShape::Simple { offset, .. } = &mut land else {
        panic!("a simple shape")
    };
    *offset = Point::mm(0.75, 0.25);
    let hole = Hole::round(mm(0.8), true);
    b.add_th_pad(Some(c), "A1", Point::mm(12.0, 21.0), land, hole, None);
    b.add_component("FID1", "X", Point::mm(30.0, 40.0), 0.0, Side::Top);
    let rows = rows(&b.build());
    assert_eq!(rows[0], [12.0, 21.0, 10.0, 20.0, 12.0, 21.0]);
    assert_eq!(rows[1], [0.0, 0.0, 30.0, 40.0, 0.0, 0.0]);
}
