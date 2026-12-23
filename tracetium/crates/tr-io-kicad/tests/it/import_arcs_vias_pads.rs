//! A board file read, edited, saved and read again keeps what users rely on after an import:
//! track arcs keep their start, middle and end point and so their turning direction (never the other, inverted
//! part of the circle), stacked micro-vias stay micro-vias with their own spans, and every pad keeps its net.
//!
//! The board is the committed synthetic fixture with two inner copper layers and a few extra items added here in
//! the file's documented syntax (three-point `arc`, `via micro` with a two-layer `layers` list).

use tr_edit::BoardEditor;
use tr_io_kicad::pcb_read::{read_pcb_bytes, BoardFile};
use tr_io_kicad::pcb_write::patch;
use tr_model::units::{mm, Point};
use tr_model::{Layer, ObjectId};

/// Four arcs on the circle of centre (115, 55) and radius 5 (file coordinates, mm, Y down) and two stacked
/// micro-vias at (105, 65).
const EXTRA: &str = r#"
  (arc (start 120 55) (mid 118 59) (end 115 60) (width 0.2) (layer "F.Cu") (net 3) (tstamp 30000000-0000-4000-8000-000000000101))
  (arc (start 115 60) (mid 118 59) (end 120 55) (width 0.2) (layer "In1.Cu") (net 2) (tstamp 30000000-0000-4000-8000-000000000102))
  (arc (start 120 55) (mid 110 55) (end 118 59) (width 0.2) (layer "In2.Cu") (net 1) (tstamp 30000000-0000-4000-8000-000000000103))
  (arc (start 118 59) (mid 110 55) (end 120 55) (width 0.2) (layer "B.Cu") (net 3) (tstamp 30000000-0000-4000-8000-000000000104))
  (via micro (at 105 65) (size 0.3) (drill 0.1) (layers "F.Cu" "In1.Cu") (net 2) (tstamp 30000000-0000-4000-8000-000000000105))
  (via micro (at 105 65) (size 0.3) (drill 0.1) (layers "In1.Cu" "In2.Cu") (net 2) (tstamp 30000000-0000-4000-8000-000000000106))
"#;

/// A file point (mm, Y down).
type FilePoint = (f64, f64);
/// Start, middle and end point of an arc in the file, and the angle it sweeps (degrees).
type FileArc = (FilePoint, FilePoint, FilePoint, f64);

/// The four arcs as written in [`EXTRA`].
const ARCS: [FileArc; 4] = [
    ((120.0, 55.0), (118.0, 59.0), (115.0, 60.0), 90.0),
    ((115.0, 60.0), (118.0, 59.0), (120.0, 55.0), 90.0),
    (
        (120.0, 55.0),
        (110.0, 55.0),
        (118.0, 59.0),
        306.869_897_645_844,
    ),
    (
        (118.0, 59.0),
        (110.0, 55.0),
        (120.0, 55.0),
        306.869_897_645_844,
    ),
];

fn text() -> String {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/board7/board.kicad_pcb");
    let t = std::fs::read_to_string(p).unwrap().replace("\r\n", "\n");
    let t = t.replacen(
        "    (0 \"F.Cu\" signal)\n",
        "    (0 \"F.Cu\" signal)\n    (1 \"In1.Cu\" signal)\n    (2 \"In2.Cu\" signal)\n",
        1,
    );
    let at = t.find("\n  (zone ").expect("the fixture has a zone");
    let mut t = t;
    t.insert_str(at, EXTRA);
    t
}

fn read(text: &str) -> BoardFile {
    read_pcb_bytes("board", text.as_bytes().to_vec()).unwrap()
}

/// A file point (mm, Y down) as a model point (Y up).
fn model(p: FilePoint) -> Point {
    Point::new(mm(p.0), -mm(p.1))
}

fn angle(c: Point, p: Point) -> f64 {
    ((p.y - c.y) as f64)
        .atan2((p.x - c.x) as f64)
        .to_degrees()
        .rem_euclid(360.0)
}

/// The added arc on `layer` (radius 5 mm; the fixture's own arc on the top layer has radius 2 mm).
fn arc_on(b: &tr_model::Board, layer: Layer) -> tr_model::Arc {
    let found: Vec<_> = b
        .arcs()
        .iter()
        .filter(|a| a.layer == layer && (a.radius - mm(5.0)).abs() <= 500)
        .collect();
    assert_eq!(found.len(), 1, "one arc on {layer:?}: {found:?}");
    found[0].clone()
}

const LAYERS: [Layer; 4] = [
    Layer::Copper(0),
    Layer::Copper(1),
    Layer::Copper(2),
    Layer::Copper(3),
];

/// The model arc covers exactly the part of the circle that runs from the file's start through its middle point to
/// its end: both ends sit on the arc's end angles, the middle point lies inside the swept range, the sweep is right.
fn assert_same_arc(a: &tr_model::Arc, (s, m, e, sweep): FileArc, d: Point) {
    let (s, m, e) = (model(s) + d, model(m) + d, model(e) + d);
    let c = model((115.0, 55.0)) + d;
    let within = |x: tr_model::Coord, y: tr_model::Coord| (x - y).abs() <= 500;
    assert!(
        within(a.center.x, c.x) && within(a.center.y, c.y) && within(a.radius, mm(5.0)),
        "centre / radius {a:?}"
    );
    let span = (a.end_angle - a.start_angle).rem_euclid(360.0);
    assert!(
        (span - sweep).abs() < 1e-3,
        "sweep {span} want {sweep}: {a:?}"
    );
    let ends = [angle(c, s), angle(c, e)];
    let close = |x: f64, y: f64| {
        let d = (x - y).rem_euclid(360.0);
        d.min(360.0 - d) < 1e-3
    };
    assert!(
        (close(a.start_angle, ends[0]) && close(a.end_angle, ends[1]))
            || (close(a.start_angle, ends[1]) && close(a.end_angle, ends[0])),
        "ends {ends:?}: {a:?}"
    );
    let into = (angle(c, m) - a.start_angle).rem_euclid(360.0);
    assert!(
        into > 0.0 && into < span,
        "middle point outside the arc: {into} of {span}: {a:?}"
    );
}

#[test]
fn track_arcs_keep_their_turning_direction_on_read_and_after_a_move_and_save() {
    let f = read(&text());
    for (layer, want) in LAYERS.iter().zip(ARCS) {
        assert_same_arc(&arc_on(&f.board, *layer), want, Point::ORIGIN);
    }
    // move all four by 1 mm right and 0.5 mm up: the saved file holds the same three points, shifted, in the same
    // order (start stays start), and reading it again gives the same arcs
    let d = Point::new(mm(1.0), mm(0.5));
    let mut ed = BoardEditor::new(f.board.clone());
    let ids: Vec<ObjectId> = LAYERS
        .iter()
        .map(|l| ObjectId::from(arc_on(&ed.board, *l).id))
        .collect();
    ed.move_by(&ids, d, "Move");
    let p = patch(&f, &ed.board).unwrap();
    for want in [
        "(arc (start 121 54.5) (mid 119 58.5) (end 116 59.5) (width 0.2) (layer \"F.Cu\")",
        "(arc (start 116 59.5) (mid 119 58.5) (end 121 54.5) (width 0.2) (layer \"In1.Cu\")",
        "(arc (start 121 54.5) (mid 111 54.5) (end 119 58.5) (width 0.2) (layer \"In2.Cu\")",
        "(arc (start 119 58.5) (mid 111 54.5) (end 121 54.5) (width 0.2) (layer \"B.Cu\")",
    ] {
        assert!(p.text.contains(want), "missing {want}");
    }
    let again = read(&p.text);
    for (layer, want) in LAYERS.iter().zip(ARCS) {
        assert_same_arc(&arc_on(&again.board, *layer), want, d);
    }
}

#[test]
fn stacked_micro_vias_stay_micro_vias_with_their_own_spans_and_net() {
    let f = read(&text());
    let b = &f.board;
    assert_eq!(b.copper_count(), 4);
    let at = model((105.0, 65.0));
    let mut spans: Vec<(u8, u8)> = b
        .vias()
        .iter()
        .filter(|v| v.position == at)
        .map(|v| {
            assert_eq!(b.net_name(v.net), Some("VIN"));
            assert_eq!((v.diameter, v.hole), (mm(0.3), mm(0.1)));
            assert!(!v.is_through(4), "{v:?}");
            (v.from.min(v.to), v.from.max(v.to))
        })
        .collect();
    spans.sort();
    assert_eq!(spans, [(0, 1), (1, 2)]);
    // the through via of the fixture is still a through via
    let thru = b
        .vias()
        .iter()
        .find(|v| v.position == model((118.0, 64.0)))
        .unwrap();
    assert!(thru.is_through(4));

    // moved together and saved: both stay `via micro` on their own two layers, read back with the same spans
    let d = Point::new(mm(-2.0), mm(1.0));
    let mut ed = BoardEditor::new(f.board.clone());
    let ids: Vec<ObjectId> = ed
        .board
        .vias()
        .iter()
        .filter(|v| v.position == at)
        .map(|v| ObjectId::from(v.id))
        .collect();
    assert_eq!(ids.len(), 2);
    ed.move_by(&ids, d, "Move");
    let p = patch(&f, &ed.board).unwrap();
    for want in [
        "(via micro (at 103 64) (size 0.3) (drill 0.1) (layers \"F.Cu\" \"In1.Cu\") (net 2)",
        "(via micro (at 103 64) (size 0.3) (drill 0.1) (layers \"In1.Cu\" \"In2.Cu\") (net 2)",
    ] {
        assert!(p.text.contains(want), "missing {want}");
    }
    let again = read(&p.text);
    let mut spans_again: Vec<(u8, u8)> = again
        .board
        .vias()
        .iter()
        .filter(|v| v.position == at + d)
        .map(|v| {
            assert_eq!(again.board.net_name(v.net), Some("VIN"));
            (v.from.min(v.to), v.from.max(v.to))
        })
        .collect();
    spans_again.sort();
    assert_eq!(spans_again, [(0, 1), (1, 2)]);
}

#[test]
fn every_pad_keeps_its_net_after_parts_are_moved_turned_and_saved() {
    let f = read(&text());
    let nets = |b: &tr_model::Board| -> Vec<(String, String, String)> {
        let mut v: Vec<_> = b
            .components()
            .iter()
            .flat_map(|c| {
                b.pads_of(c.id).map(move |p| {
                    (
                        c.designator.clone(),
                        p.name.clone(),
                        b.net_name(p.net).unwrap_or("").to_string(),
                    )
                })
            })
            .collect();
        v.sort();
        v
    };
    let before = nets(&f.board);
    let want: Vec<(String, String, String)> = [
        ("H1", "", ""),
        ("H1", "1", "GND"),
        ("J1", "1", "VIN"),
        ("J1", "2", "GND"),
        ("R1", "1", "VIN"),
        ("R1", "2", "/VOUT"),
        ("R2", "1", "/VOUT"),
        ("R2", "2", "GND"),
    ]
    .iter()
    .map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string()))
    .collect();
    assert_eq!(before, want);

    let mut ed = BoardEditor::new(f.board.clone());
    for (r, turn) in [("R1", 90.0), ("R2", 180.0), ("J1", 90.0), ("H1", 270.0)] {
        let id = ObjectId::from(ed.board.component_by_designator(r).unwrap().id);
        ed.move_by(&[id], Point::new(mm(0.5), mm(-0.5)), "Move");
        assert!(ed.rotate_by(&[id], turn, "Rotate"), "{r} turns");
    }
    assert_eq!(nets(&ed.board), want);
    let p = patch(&f, &ed.board).unwrap();
    let again = read(&p.text);
    assert_eq!(nets(&again.board), want);
}
