//! QUEUE Q-122: the router's exit stubs at SMD pads (tr_check::padexit) comply with the batch SMD To Corner and SMD
//! Entry checks – the route stub + a bend + a far pad is checked by `run_batch`.
use crate::common;

use common::*;
use std::sync::atomic::AtomicBool;
use tr_check::padexit::{exit_rules, exit_stubs};
use tr_check::{run_batch, BatchOptions, Violation};
use tr_model::{
    Board, BoardBuilder, Layer, PadShape, PadShapeKind, Point, RuleKind, RuleType, Scope,
};

const TOP: Layer = Layer::Copper(0);
const W: i64 = 200 * UM;

/// Within 2 units of (x, y) µm?
fn near(a: Point, x_um: i64, y_um: i64) -> bool {
    (a.x - x_um * UM).abs() <= 2 && (a.y - y_um * UM).abs() <= 2
}

fn smd_rows(b: &Board) -> Vec<Violation> {
    let o = BatchOptions {
        types: [RuleType::SmdToCorner, RuleType::SmdEntry].into(),
        polygon_necks: false,
        ..BatchOptions::default()
    };
    let r = run_batch(b, &o, &AtomicBool::new(false), &mut |_| {});
    for v in &r.violations {
        println!("{:?} | {}", v.detail, v.message);
    }
    r.violations
}

fn simple(kind: PadShapeKind, x: i64, y: i64) -> PadShape {
    PadShape::Simple {
        kind,
        size_x: x,
        size_y: y,
        offset: p(0, 0),
    }
}

/// A 2.2 × 1 mm pad of net A at (10, 10) mm turned by `rot`, the two rules (`distance`, SMD Entry ticks).
fn board(
    rot: f64,
    distance: Option<i64>,
    entry: Option<(bool, bool, bool)>,
) -> (BoardBuilder, tr_model::PadId) {
    let mut b = empty_board();
    if let Some(distance) = distance {
        b.add_rule(
            "Corner",
            1,
            Scope::All,
            Scope::All,
            RuleKind::SmdToCorner { distance },
        );
    }
    if let Some((any_angle, corner, side)) = entry {
        b.add_rule(
            "Entry",
            1,
            Scope::All,
            Scope::All,
            RuleKind::SmdEntry {
                any_angle,
                corner,
                side,
            },
        );
    }
    let a = b.net("A");
    let id = b.add_smd_pad(
        None,
        "1",
        p(10_000, 10_000),
        TOP,
        simple(PadShapeKind::Rect, 2_200 * UM, MM),
        Some(a),
    );
    b.pad_mut(id).unwrap().rotation = rot;
    (b, id)
}

/// The stub, then a 90° bend to `goal`, then a pad there: what the router would place.
fn route(mut b: BoardBuilder, stub: tr_check::padexit::Stub, goal: Point) -> Board {
    let a = b.board().nets().iter().next().unwrap().id;
    b.add_track(TOP, stub.centre, stub.end, W, Some(a));
    // the bend: first along the other axis of the board, then to the goal
    let mid = if (stub.end.x - stub.centre.x).abs() > (stub.end.y - stub.centre.y).abs() {
        Point::new(stub.end.x, goal.y)
    } else {
        Point::new(goal.x, stub.end.y)
    };
    b.add_track(TOP, stub.end, mid, W, Some(a));
    b.add_track(TOP, mid, goal, W, Some(a));
    b.add_smd_pad(None, "2", goal, TOP, PadShape::rect(MM, MM), Some(a));
    b.build()
}

#[test]
fn no_rule_no_stub_and_the_rules_are_named() {
    let (b, id) = board(0.0, None, None);
    let board = b.build();
    assert_eq!(exit_rules(&board, board.pad(id).unwrap()), None);
    let (b, id) = board_with(Some(500 * UM), Some((false, false, false)));
    let board = b.build();
    let r = exit_rules(&board, board.pad(id).unwrap()).unwrap();
    assert_eq!(r.distance, 500 * UM);
    assert_eq!(r.corner_rule.as_deref(), Some("Corner"));
    assert_eq!(r.entry_rule.as_deref(), Some("Entry"));
    assert!(!r.allow.side && !r.allow.corner && !r.allow.any_angle);
}

fn board_with(
    distance: Option<i64>,
    entry: Option<(bool, bool, bool)>,
) -> (BoardBuilder, tr_model::PadId) {
    board(0.0, distance, entry)
}

#[test]
fn a_stub_leaves_through_an_end_when_sides_are_not_allowed_and_keeps_the_distance() {
    for rot in [0.0, 90.0, 30.0] {
        let (b, id) = board(rot, Some(500 * UM), Some((false, false, false)));
        let bb = b.board().clone();
        let pad = bb.pad(id).unwrap();
        let rules = exit_rules(&bb, pad).unwrap();
        // the cursor straight "above" the pad in its own frame = through the long side
        let toward = p(10_000, 14_000).rotated(p(10_000, 10_000), rot);
        let stubs = exit_stubs(&bb, pad, &rules, toward, W);
        // only the two ends comply (the long sides are sides: 2.2 > 2 × 1; no corners, no any angle)
        assert_eq!(stubs.len(), 2, "rot {rot}: {stubs:?}");
        for s in &stubs {
            let d = (((s.end.x - s.edge.x) as f64).powi(2) + ((s.end.y - s.edge.y) as f64).powi(2))
                .sqrt();
            assert!(
                (d - (500 * UM) as f64).abs() <= 2.0,
                "rot {rot}: stub beyond the edge {d}"
            );
            // the edge point is on the short edge: 1.1 mm from the centre
            let e = (((s.edge.x - s.centre.x) as f64).powi(2)
                + ((s.edge.y - s.centre.y) as f64).powi(2))
            .sqrt();
            assert!((e - (1_100 * UM) as f64).abs() <= 2.0, "rot {rot}: {e}");
        }
        // the routed result is clean for both batch checks
        let v = smd_rows(&route(b, stubs[0], toward));
        assert!(v.is_empty(), "rot {rot}: {v:?}");
    }
    // without the stub the straight track through the long side breaks SMD Entry
    let (mut b, _) = board(0.0, Some(500 * UM), Some((false, false, false)));
    let a = b.board().nets().iter().next().unwrap().id;
    b.add_track(TOP, p(10_000, 10_000), p(10_000, 14_000), W, Some(a));
    b.add_smd_pad(
        None,
        "2",
        p(10_000, 14_000),
        TOP,
        PadShape::rect(MM, MM),
        Some(a),
    );
    assert_eq!(smd_rows(&b.build()).len(), 1);
}

#[test]
fn sides_corners_and_any_angle_widen_the_choice_best_first() {
    // Side allowed: the long side faces the cursor and comes first
    let (b, id) = board(0.0, Some(300 * UM), Some((false, false, true)));
    let bb = b.board().clone();
    let pad = bb.pad(id).unwrap();
    let rules = exit_rules(&bb, pad).unwrap();
    let toward = p(10_300, 14_000);
    let s = exit_stubs(&bb, pad, &rules, toward, W);
    assert_eq!(s.len(), 4);
    assert!(near(s[0].edge, 10_000, 10_500), "{s:?}");
    assert!(smd_rows(&route(b, s[0], toward)).is_empty());
    // Corner allowed: the stub through the corner nearest the cursor
    let (b, id) = board(0.0, Some(300 * UM), Some((false, true, false)));
    let bb = b.board().clone();
    let pad = bb.pad(id).unwrap();
    let rules = exit_rules(&bb, pad).unwrap();
    let toward = p(13_000, 13_000);
    let s = exit_stubs(&bb, pad, &rules, toward, W);
    assert_eq!(s.len(), 6, "{s:?}");
    assert!(
        s[0].edge.x > 11_000 * UM - 2 && s[0].edge.y > 10_500 * UM - 2,
        "{s:?}"
    );
    assert!(smd_rows(&route(b, s[0], toward)).is_empty());
    // Any Angle (sides allowed): straight at the cursor
    let (b, id) = board(0.0, Some(300 * UM), Some((true, false, true)));
    let bb = b.board().clone();
    let pad = bb.pad(id).unwrap();
    let rules = exit_rules(&bb, pad).unwrap();
    let toward = p(10_600, 14_000);
    let s = exit_stubs(&bb, pad, &rules, toward, W);
    let (dx, dy) = (
        (s[0].end.x - s[0].centre.x) as f64,
        (s[0].end.y - s[0].centre.y) as f64,
    );
    assert!((dx / dy - 600.0 / 4_000.0).abs() < 1e-3, "{s:?}");
    let v = smd_rows(&route(b, s[0], toward));
    assert!(v.is_empty(), "{v:?}");
    // only SMD To Corner: any direction goes, the stub keeps the distance
    let (b, id) = board(0.0, Some(400 * UM), None);
    let bb = b.board().clone();
    let pad = bb.pad(id).unwrap();
    let rules = exit_rules(&bb, pad).unwrap();
    assert!(rules.entry_rule.is_none() && rules.allow.any_angle);
    let s = exit_stubs(&bb, pad, &rules, p(10_000, 14_000), W);
    assert!(near(s[0].edge, 10_000, 10_500), "{s:?}");
    assert!(near(s[0].end, 10_000, 10_900), "{s:?}");
}

#[test]
fn round_pads_leave_along_the_radius_or_the_axis() {
    let mut b = empty_board();
    b.add_rule(
        "Corner",
        1,
        Scope::All,
        Scope::All,
        RuleKind::SmdToCorner { distance: 300 * UM },
    );
    b.add_rule(
        "Entry",
        1,
        Scope::All,
        Scope::All,
        RuleKind::SmdEntry {
            any_angle: false,
            corner: false,
            side: false,
        },
    );
    let a = b.net("A");
    let circle = b.add_smd_pad(
        None,
        "1",
        p(10_000, 10_000),
        TOP,
        simple(PadShapeKind::Round, MM, MM),
        Some(a),
    );
    let obround = b.add_smd_pad(
        None,
        "2",
        p(20_000, 10_000),
        TOP,
        simple(PadShapeKind::Round, 2_400 * UM, MM),
        Some(a),
    );
    let bb = b.board().clone();
    // circle: straight at the cursor (a radius is always 90° to the edge)
    let pc = bb.pad(circle).unwrap();
    let s = exit_stubs(&bb, pc, &exit_rules(&bb, pc).unwrap(), p(13_000, 14_000), W);
    assert_eq!(s.len(), 1);
    let r = ((s[0].edge.x - 10_000 * UM) as f64).hypot((s[0].edge.y - 10_000 * UM) as f64);
    assert!((r - (500 * UM) as f64).abs() < 3.0, "{r}");
    // obround: the two round ends along the axis (its long edges are sides: 2.4 > 2 × 1)
    let po = bb.pad(obround).unwrap();
    let s = exit_stubs(&bb, po, &exit_rules(&bb, po).unwrap(), p(20_500, 14_000), W);
    assert_eq!(s.len(), 2, "{s:?}");
    assert!(
        s.iter().all(|x| (x.edge.y - 10_000 * UM).abs() <= 2),
        "{s:?}"
    );
    let v = smd_rows(&route(b, s[0], p(20_500, 14_000)));
    assert!(v.is_empty(), "{v:?}");
}
