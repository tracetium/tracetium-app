//! Q-439: the clearance matrix as the file stores it reaches the rule check – for every kind pair whose text was
//! measured in RefEDA, two objects 2 µm short of the pair's own clearance are a violation and 1 µm beyond are not (the
//! check lets a gap pass that is short by 1 µm or less, for a pour by its arc resolution). The distances are laid out here from the objects' sizes, with no code shared with the check.

use crate::common::*;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions, OnlineState};
use tr_model::rule_fields::set_clearance_cell;
use tr_model::rule_record::{extras_of, kind_of};
use tr_model::units::mil;
use tr_model::{
    Board, BoardBuilder, Contour, Coord, Hole, Layer, NetId, PadShape, Point, PourSettings, Rect,
    RuleType, Scope, Shape,
};

const TOP: Layer = Layer::Copper(0);
/// The measured pairs, each with a value of its own (mil); the base clearance is 10 mil.
const PAIRS: [(&str, &str, i64); 6] = [
    ("Track", "Track", 11),
    ("Track", "Via", 14),
    ("SMDPad", "Via", 15),
    ("THPad", "Poly", 16),
    ("Arc", "Arc", 12),
    ("Arc", "Track", 13),
];

/// The clearance record of a file with `PAIRS` typed into the matrix.
fn record() -> Vec<(String, String)> {
    let kv = |k: &str, v: &str| (k.to_string(), v.to_string());
    let mut raw = vec![
        kv("RULEKIND", "Clearance"),
        kv("GAP", "10mil"),
        kv("GENERICCLEARANCE", "10mil"),
        kv("OBJECTCLEARANCES", " "),
    ];
    for (a, b, v) in PAIRS {
        assert!(set_clearance_cell(&mut raw, a, b, mil(v as f64)));
    }
    raw
}

/// Half the height of the object `kind`, from its middle to its copper edge.
fn half(kind: &str) -> Coord {
    match kind {
        "Track" => 100 * UM,
        "Via" => 300 * UM,
        "SMDPad" => 500 * UM,
        "THPad" => 800 * UM,
        "Poly" => 1000 * UM,
        "Arc" => 2100 * UM,
        k => panic!("no object for {k}"),
    }
}

/// One object of `kind` with its middle at (10 mm, `y`); an arc is the half circle towards the other object.
fn add(b: &mut BoardBuilder, kind: &str, y: Coord, lower: bool, net: NetId) {
    let (at, net) = (Point::new(10 * MM, y), Some(net));
    match kind {
        "Track" => {
            let (p, q) = (Point::new(8 * MM, y), Point::new(12 * MM, y));
            b.add_track(TOP, p, q, 200 * UM, net);
        }
        "Via" => {
            b.add_via(at, 600 * UM, 300 * UM, net);
        }
        "SMDPad" => {
            b.add_smd_pad(None, "1", at, TOP, PadShape::rect(MM, MM), net);
        }
        "THPad" => {
            let hole = Hole::round(800 * UM, true);
            b.add_th_pad(None, "1", at, PadShape::round(1600 * UM), hole, net);
        }
        "Arc" => {
            let (s, e) = if lower { (0.0, 180.0) } else { (180.0, 360.0) };
            b.add_arc(TOP, at, 2 * MM, s, e, 200 * UM, net);
        }
        "Poly" => {
            let d = half(kind);
            let ring = Contour::rect(Rect::new(
                Point::new(at.x - d, y - d),
                Point::new(at.x + d, y + d),
            ));
            let settings = PourSettings {
                arc_tolerance: UM,
                ..PourSettings::default()
            };
            let id = b.add_polygon("P", TOP, ring.clone(), net, settings);
            b.polygon_mut(id).unwrap().fill = Some(vec![Shape::new(ring)]);
        }
        k => panic!("no object for {k}"),
    }
}

fn violations(raw: &[(String, String)], a: &str, b: &str, gap: Coord) -> Vec<String> {
    let mut brd = empty_board();
    for kind in std::iter::once(kind_of(raw, &[])).chain(extras_of(raw)) {
        brd.add_rule("Clearance", 1, Scope::All, Scope::All, kind);
    }
    let (na, nb) = (brd.net("A"), brd.net("B"));
    let y = 10 * MM;
    add(&mut brd, a, y, true, na);
    add(&mut brd, b, y + half(a) + gap + half(b), false, nb);
    let board: Board = brd.build();
    let o = BatchOptions {
        types: [RuleType::Clearance].into(),
        ..BatchOptions::default()
    };
    let found: Vec<String> = run_batch(&board, &o, &AtomicBool::new(false), &mut |_| {})
        .violations
        .iter()
        .map(|v| v.message.clone())
        .collect();
    let online = OnlineState::new(&board, &o.types);
    let online: Vec<String> = online
        .violations()
        .iter()
        .map(|v| v.message.clone())
        .collect();
    assert_eq!(found, online, "{a}-{b}: batch and online check agree");
    found
}

#[test]
fn each_measured_kind_pair_is_checked_against_its_own_clearance() {
    let raw = record();
    for (a, b, v) in PAIRS {
        let limit = v * 25_400 * UM / 1000; // 1 mil = 25.4 µm
        for (x, y) in [(a, b), (b, a)] {
            let short = violations(&raw, x, y, limit - 2 * UM);
            assert_eq!(short.len(), 1, "{x}-{y} 2 µm short of {v} mil: {short:?}");
            let clear = violations(&raw, x, y, limit + UM);
            assert!(clear.is_empty(), "{x}-{y} 1 µm beyond {v} mil: {clear:?}");
        }
    }
}
