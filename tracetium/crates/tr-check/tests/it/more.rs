//! The Q-052 connectivity checks on small synthetic boards: Net Antennae, SMD To Corner, SMD Entry, SMD To Plane
//! (spec Q-052 §8): the violating case, the case just inside the limit and the fixed case.
use crate::common;

use common::*;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions, Violation, ViolationKind};
use tr_model::{
    Board, BoardBuilder, Contour, Hole, Layer, PadShape, PadShapeKind, PourSettings, Range3, Rect,
    RuleKind, RuleType, Scope, Shape, StackEntry, Stackup,
};

const TOP: Layer = Layer::Copper(0);

/// The violations of one kind, with only the type of that kind ticked.
fn check(b: &Board, ty: RuleType, kind: ViolationKind) -> Vec<Violation> {
    let o = BatchOptions {
        types: [ty].into(),
        polygon_necks: false,
        ..BatchOptions::default()
    };
    let r = run_batch(b, &o, &AtomicBool::new(false), &mut |_| {});
    for v in &r.violations {
        println!("{:?} | {}", v.detail, v.message);
    }
    assert!(r.violations.iter().all(|v| v.detail == kind));
    r.violations
}

fn rule(b: &mut BoardBuilder, kind: RuleKind) {
    b.add_rule("R", 1, Scope::All, Scope::All, kind);
}

fn pad(b: &mut BoardBuilder, x: i64, y: i64, net: tr_model::NetId) -> tr_model::PadId {
    b.add_smd_pad(None, "P", p(x, y), TOP, PadShape::rect(MM, MM), Some(net))
}

// ---------------------------------------------------------------- Net Antennae

fn antennae(b: &Board) -> Vec<Violation> {
    check(b, RuleType::NetAntennae, ViolationKind::NetAntenna)
}

/// Two pads joined by two tracks that meet at (10, 5) mm, and a 3 mm stub from that point.
fn stub_board(tolerance: i64, stub: bool) -> BoardBuilder {
    let mut b = empty_board();
    rule(&mut b, RuleKind::NetAntennae { tolerance });
    let a = b.net("A");
    pad(&mut b, 5_000, 5_000, a);
    pad(&mut b, 15_000, 5_000, a);
    b.add_track(TOP, p(5_000, 5_000), p(10_000, 5_000), 200 * UM, Some(a));
    b.add_track(TOP, p(10_000, 5_000), p(15_000, 5_000), 200 * UM, Some(a));
    if stub {
        b.add_track(TOP, p(10_000, 5_000), p(10_000, 8_000), 200 * UM, Some(a));
    }
    b
}

/// A track counts from the edge of the copper it leaves to half its width before its end: 3 mm less 0.1 and 0.1.
#[test]
fn a_stub_from_a_junction_is_an_antenna_and_the_tolerance_is_its_length() {
    let v = antennae(&stub_board(0, true).build());
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].actual, Some(2_800 * UM));
    assert_eq!(v[0].required, Some(0));
    assert_eq!(v[0].at, p(10_000, 8_000));
    assert_eq!(v[0].rule_name, "R");
    assert_eq!(v[0].nets, ["A"]);
    assert!(v[0].message.contains("2.800 mm"), "{}", v[0].message);
    // 2 µm under the stub length: still a violation; the stub length itself: inside the tolerance
    assert_eq!(antennae(&stub_board(2_798 * UM, true).build()).len(), 1);
    assert!(antennae(&stub_board(2_800 * UM, true).build()).is_empty());
    // fixed: no stub
    assert!(antennae(&stub_board(0, false).build()).is_empty());
}

const MIL: i64 = tr_model::units::UNITS_PER_MIL;

fn m(x: i64, y: i64) -> tr_model::Point {
    tr_model::Point::new(x * MIL, y * MIL)
}

/// A track of `w` mil between two pads of 30 mil at (200, 200) and (800, 200), the tolerance in mil.
fn held_track(tolerance: i64, w: i64) -> (BoardBuilder, tr_model::NetId) {
    let mut b = empty_board();
    let tolerance = tolerance * MIL;
    rule(&mut b, RuleKind::NetAntennae { tolerance });
    let a = b.net("A");
    for (n, x) in [("1", 200), ("2", 800)] {
        let shape = PadShape::rect(30 * MIL, 30 * MIL);
        b.add_smd_pad(None, n, m(x, 200), TOP, shape, Some(a));
    }
    b.add_track(TOP, m(200, 200), m(800, 200), w * MIL, Some(a));
    (b, a)
}

/// Measured in RefEDA, mil, tolerance 40: the longest stub that passes and the shortest one reported.
#[test]
fn a_stub_counts_its_last_piece_from_the_edge_of_the_copper_it_leaves() {
    let branch = |held: i64, own: i64, len: i64| {
        let (mut b, a) = held_track(40, held);
        b.add_track(TOP, m(500, 200), m(500, 200 + len), own * MIL, Some(a));
        antennae(&b.build()).len()
    };
    for (held, own, pass, row) in [(10, 10, 50, 52), (30, 10, 60, 62), (10, 20, 54, 56)] {
        assert_eq!(branch(held, own, pass), 0, "{own} from {held}: {pass}");
        assert_eq!(branch(held, own, row), 1, "{own} from {held}: {row}");
    }
    // a via of 24 and 50 in the held track, the stub on the other layer
    let from_via = |d: i64, len: i64| {
        let (mut b, a) = held_track(40, 10);
        b.add_via(m(500, 200), d * MIL, 10 * MIL, Some(a));
        let bottom = Layer::Copper(1);
        b.add_track(bottom, m(500, 200), m(500, 200 + len), 10 * MIL, Some(a));
        antennae(&b.build()).len()
    };
    for (d, pass, row) in [(24, 56, 58), (50, 70, 72)] {
        assert_eq!((from_via(d, pass), from_via(d, row)), (0, 1), "via {d}");
    }
    // behind a corner and behind a joint: the piece before it is not added
    for (x, y) in [(1, 0), (0, 1)] {
        let bent = |len: i64| {
            let (mut b, a) = held_track(40, 10);
            b.add_track(TOP, m(500, 200), m(500, 300), 10 * MIL, Some(a));
            let end = m(500 + x * len, 300 + y * len);
            b.add_track(TOP, m(500, 300), end, 10 * MIL, Some(a));
            antennae(&b.build()).len()
        };
        assert_eq!((bent(50), bent(52)), (0, 1), "direction {x} {y}");
    }
}

/// Measured in RefEDA, mil: pad 30, track 10, tolerance 35: a stub of 55 passes, 60 is reported.
#[test]
fn a_stub_from_a_pad_counts_from_the_edge_of_the_pad() {
    let at = |len: i64| {
        let mut b = empty_board();
        let tolerance = 35 * MIL;
        rule(&mut b, RuleKind::NetAntennae { tolerance });
        let a = b.net("A");
        let shape = PadShape::rect(30 * MIL, 30 * MIL);
        b.add_smd_pad(None, "1", m(200, 200), TOP, shape, Some(a));
        let end = tr_model::Point::new(200 * MIL + len, 200 * MIL);
        b.add_track(TOP, m(200, 200), end, 10 * MIL, Some(a));
        antennae(&b.build())
    };
    assert!(at(55 * MIL).is_empty());
    let v = at(60 * MIL);
    assert_eq!(v.len(), 1);
    assert!((v[0].actual.unwrap() - 40 * MIL).abs() < UM);
    assert_eq!(at(55 * MIL + 2 * UM).len(), 1);
}

/// Measured in RefEDA, mil: an arc of radius 20 is not reported at tolerance 40 even with a length of 112, at 35 it
/// is from a length of 56 on.
#[test]
fn an_arc_counts_the_largest_straight_distance() {
    let arc = |tolerance: i64, len: f64| {
        let (mut b, a) = held_track(tolerance, 10);
        // it leaves the top of a branch at (500, 230) and turns around a centre above it
        b.add_track(TOP, m(500, 200), m(500, 230), 10 * MIL, Some(a));
        let end = (270.0 + (len / 20.0).to_degrees()) % 360.0;
        b.add_arc(TOP, m(500, 250), 20 * MIL, 270.0, end, 10 * MIL, Some(a));
        antennae(&b.build()).len()
    };
    assert_eq!(arc(35, 56.0), 1);
    assert_eq!(arc(35, 40.0), 0);
    for len in [56.0, 80.0, 112.0] {
        assert_eq!(arc(40, len), 0, "{len}");
    }
}

/// Measured in RefEDA: a pad, a track and a lone via: only the via is reported, at every tolerance; a free stub on the
/// other side of the via is reported instead of it above the tolerance.
#[test]
fn a_lone_via_is_the_row_and_not_its_track() {
    let rows = |tolerance: i64, len: i64, stub: i64| {
        let mut b = empty_board();
        let tolerance = tolerance * MIL;
        rule(&mut b, RuleKind::NetAntennae { tolerance });
        let a = b.net("A");
        let shape = PadShape::rect(30 * MIL, 30 * MIL);
        b.add_smd_pad(None, "1", m(200, 200), TOP, shape, Some(a));
        b.add_track(TOP, m(200, 200), m(200 + len, 200), 10 * MIL, Some(a));
        let via = b.add_via(m(200 + len, 200), 24 * MIL, 10 * MIL, Some(a));
        let mut other = 0;
        if stub > 0 {
            let (from, to) = (m(200 + len, 200), m(200 + len, 200 + stub));
            let t = b.add_track(Layer::Copper(1), from, to, 10 * MIL, Some(a));
            other = t.0;
        }
        let rows = antennae(&b.build()).into_iter().map(|v| v.objects);
        let ids: Vec<Vec<u64>> = rows.map(|o| o.iter().map(|o| o.0).collect()).collect();
        (ids, via.0, other)
    };
    for tolerance in [0, 40] {
        for len in [40, 60, 80] {
            let (ids, via, _) = rows(tolerance, len, 0);
            assert_eq!(ids, [[via]], "{tolerance} {len}");
        }
    }
    let (ids, via, _) = rows(40, 60, 56);
    assert_eq!(ids, [[via]]);
    let (ids, _, stub) = rows(40, 60, 58);
    assert_eq!(ids, [[stub]]);
}

#[test]
fn a_stub_on_the_body_of_a_track_and_a_stub_of_two_segments() {
    let mut b = stub_board(0, false);
    let a = b.net("A");
    // T on the body of the first track, then a bend: one row for the last piece alone, 1 mm less 0.1 and 0.1
    b.add_track(TOP, p(7_000, 5_000), p(7_000, 7_000), 200 * UM, Some(a));
    let t2 = b.add_track(TOP, p(7_000, 7_000), p(8_000, 7_000), 200 * UM, Some(a));
    let v = antennae(&b.build());
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].actual, Some(800 * UM));
    assert_eq!(v[0].at, p(8_000, 7_000));
    let ids: Vec<u64> = v[0].objects.iter().map(|o| o.0).collect();
    assert_eq!(ids, [t2.0]);
}

#[test]
fn a_track_that_ends_on_a_lone_via_is_an_antenna_until_the_via_connects() {
    let mut b = stub_board(0, true);
    let a = b.net("A");
    let via = b.add_via(p(10_000, 8_000), 600 * UM, 300 * UM, Some(a));
    let v = antennae(&b.board().clone());
    assert_eq!(v.len(), 1);
    assert!(v[0].message.contains("connects nothing else"));
    assert!(v[0].objects.iter().any(|o| o.0 == via.0));
    // a bottom-layer track from the via to a through pad: connected
    b.add_track(
        Layer::Copper(1),
        p(10_000, 8_000),
        p(10_000, 12_000),
        200 * UM,
        Some(a),
    );
    b.add_th_pad(
        None,
        "T",
        p(10_000, 12_000),
        PadShape::round(2 * MM),
        Hole::round(MM, true),
        Some(a),
    );
    assert!(antennae(&b.build()).is_empty());
}

#[test]
fn a_via_inside_a_pad_of_its_net_is_connected() {
    // KB-0200 a: the stub ends on a via that sits inside a pad of the same net
    let mut b = stub_board(0, true);
    let a = b.net("A");
    b.add_via(p(10_000, 8_000), 600 * UM, 300 * UM, Some(a));
    b.add_th_pad(
        None,
        "M",
        p(10_200, 8_000),
        PadShape::round(3 * MM),
        Hole::round(MM, true),
        Some(a),
    );
    assert!(antennae(&b.build()).is_empty());
}

/// Review 302 r1-1: a free end within the tolerance does not hold the via also when it leaves the via on the layer of
/// the track that ends there, or when two of them leave it.
#[test]
fn short_stubs_on_a_lone_via_leave_the_via_a_row() {
    let via_rows = |stubs: &[(Layer, tr_model::Point)]| {
        let mut b = stub_board(MM, true);
        let a = b.net("A");
        b.add_via(p(10_000, 8_000), 600 * UM, 300 * UM, Some(a));
        for (layer, end) in stubs {
            b.add_track(*layer, p(10_000, 8_000), *end, 200 * UM, Some(a));
        }
        let v = antennae(&b.build());
        assert!(v
            .iter()
            .all(|v| v.message.contains("connects nothing else")));
        v.len()
    };
    let bottom = Layer::Copper(1);
    assert_eq!(via_rows(&[]), 1);
    assert_eq!(via_rows(&[(TOP, p(10_500, 8_000))]), 1);
    assert_eq!(via_rows(&[(bottom, p(10_500, 8_000))]), 1);
    assert_eq!(
        via_rows(&[(bottom, p(10_500, 8_000)), (bottom, p(9_500, 8_000))]),
        1
    );
}

/// Review 302 r1-2: a track across a corner of a wide pad leaves it twice; neither its start nor the point nearest the
/// pad's centre lies in the copper.
#[test]
fn a_track_across_a_pad_corner_has_two_stubs() {
    let mut b = empty_board();
    rule(&mut b, RuleKind::NetAntennae { tolerance: 0 });
    let a = b.net("A");
    let shape = PadShape::rect(100 * MIL, 20 * MIL);
    b.add_smd_pad(None, "P", m(200, 200), TOP, shape, Some(a));
    b.add_track(TOP, m(140, 195), m(160, 220), 10 * MIL, Some(a));
    let mut lengths: Vec<i64> = antennae(&b.build())
        .iter()
        .filter_map(|v| v.actual)
        .collect();
    lengths.sort();
    assert_eq!(lengths.len(), 2, "{lengths:?}");
    // centre line (140, 195)..(160, 220) mil enters the pad at x = 150 (t 0.5) and leaves it at y = 210 (t 0.6);
    // the width touches it a little longer, half a width less at the end
    assert!(lengths.iter().all(|l| *l < 13 * MIL), "{lengths:?}");
}

#[test]
fn a_loop_is_no_antenna_and_a_floating_track_is_listed_once() {
    let mut b = empty_board();
    rule(&mut b, RuleKind::NetAntennae { tolerance: 0 });
    let (a, f) = (b.net("A"), b.net("F"));
    let sq = [
        p(5_000, 5_000),
        p(9_000, 5_000),
        p(9_000, 9_000),
        p(5_000, 9_000),
    ];
    for i in 0..4 {
        b.add_track(TOP, sq[i], sq[(i + 1) % 4], 200 * UM, Some(a));
    }
    assert!(antennae(&b.board().clone()).is_empty());
    // a track that touches nothing: open at both ends, one row with its whole length
    b.add_track(TOP, p(30_000, 5_000), p(32_000, 5_000), 200 * UM, Some(f));
    let v = antennae(&b.board().clone());
    assert_eq!((v.len(), v[0].actual), (1, Some(2 * MM)));
    // two joined tracks that touch nothing else: each has a free end and is a stub of the other
    b.add_track(TOP, p(20_000, 5_000), p(22_000, 5_000), 200 * UM, Some(f));
    b.add_track(TOP, p(22_000, 5_000), p(22_000, 6_000), 200 * UM, Some(f));
    let v = antennae(&b.build());
    let mut lengths: Vec<_> = v.iter().map(|v| v.actual).collect();
    lengths.sort();
    assert_eq!(lengths, [Some(800 * UM), Some(1_800 * UM), Some(2 * MM)]);
}

#[test]
fn a_track_that_ends_in_poured_copper_or_on_an_arc_is_connected() {
    let mut b = empty_board();
    rule(&mut b, RuleKind::NetAntennae { tolerance: 0 });
    let a = b.net("A");
    pad(&mut b, 5_000, 5_000, a);
    b.add_track(TOP, p(5_000, 5_000), p(10_000, 5_000), 200 * UM, Some(a));
    assert_eq!(antennae(&b.board().clone()).len(), 1);
    let zone = Contour::rect(Rect::new(p(9_000, 4_000), p(14_000, 6_000)));
    let poly = b.add_polygon("A_TOP", TOP, zone.clone(), Some(a), PourSettings::default());
    b.polygon_mut(poly).unwrap().fill = Some(vec![Shape::new(zone)]);
    assert!(antennae(&b.board().clone()).is_empty());
    // an arc from a second pad that ends open: the arc is the antenna (quarter circle r = 2 mm)
    pad(&mut b, 20_000, 20_000, a);
    b.add_arc(
        TOP,
        p(20_000, 22_000),
        2 * MM,
        270.0,
        0.0,
        200 * UM,
        Some(a),
    );
    let v = antennae(&b.build());
    assert_eq!(v.len(), 1);
    let len = v[0].actual.unwrap();
    // straight from where it leaves the pad (0.5 mm beside the centre) to 0.1 mm of arc before its end
    let from = (0.5, 2.0 - (4.0f64 - 0.25).sqrt());
    let to = (2.0 * 0.05f64.cos(), 2.0 - 2.0 * 0.05f64.sin());
    let want = (to.0 - from.0).hypot(to.1 - from.1) * MM as f64;
    assert!((len as f64 - want).abs() < 2.0 * UM as f64, "{len} {want}");
}

// ---------------------------------------------------------------- SMD To Corner

/// A 1 mm pad at (5, 5) mm; a track from its centre 1 mm to the right (0.5 mm outside the pad), then up to a pad.
fn corner_board(distance: i64, bend: bool) -> Board {
    let mut b = empty_board();
    rule(&mut b, RuleKind::SmdToCorner { distance });
    let a = b.net("A");
    pad(&mut b, 5_000, 5_000, a);
    if bend {
        b.add_track(TOP, p(5_000, 5_000), p(6_000, 5_000), 200 * UM, Some(a));
        b.add_track(TOP, p(6_000, 5_000), p(6_000, 9_000), 200 * UM, Some(a));
        pad(&mut b, 6_000, 9_000, a);
    } else {
        // straight, in two collinear pieces
        b.add_track(TOP, p(5_000, 5_000), p(6_000, 5_000), 200 * UM, Some(a));
        b.add_track(TOP, p(6_000, 5_000), p(9_000, 5_000), 200 * UM, Some(a));
        pad(&mut b, 9_000, 5_000, a);
    }
    b.build()
}

#[test]
fn smd_to_corner_measures_from_the_pad_edge_to_the_first_bend() {
    let c = |b: &Board| check(b, RuleType::SmdToCorner, ViolationKind::SmdToCorner);
    let v = c(&corner_board(600 * UM, true));
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].actual, Some(500 * UM));
    assert_eq!(v[0].required, Some(600 * UM));
    assert_eq!(v[0].at, p(6_000, 5_000));
    assert_eq!(
        v[0].objects.len(),
        3,
        "pad, track, the track after the corner"
    );
    assert!(
        v[0].message.contains("0.500 mm < 0.600 mm"),
        "{}",
        v[0].message
    );
    // measured in RefEDA: only what is more than 1 mil short is reported
    let mil = tr_model::units::mil(1.0);
    assert!(c(&corner_board(500 * UM + mil, true)).is_empty());
    assert_eq!(c(&corner_board(500 * UM + mil + 1, true)).len(), 1);
    // measured in RefEDA: the joint of two tracks in one line is a corner too
    let v = c(&corner_board(600 * UM, false));
    assert_eq!((v.len(), v[0].actual), (1, Some(500 * UM)));
    // 0 checks nothing
    assert!(c(&corner_board(0, true)).is_empty());
}

/// Measured in RefEDA: the end of the first track counts whatever is there, and a pad with a hole is checked like an
/// SMD pad.
#[test]
fn smd_to_corner_ends_at_every_joint_and_checks_pads_with_a_hole() {
    let c = |b: BoardBuilder| {
        check(
            &b.build(),
            RuleType::SmdToCorner,
            ViolationKind::SmdToCorner,
        )
    };
    let board = |hole: bool| {
        let mut b = empty_board();
        rule(&mut b, RuleKind::SmdToCorner { distance: 600 * UM });
        let a = b.net("A");
        if hole {
            let (land, hole) = (PadShape::rect(MM, MM), Hole::round(500 * UM, true));
            b.add_th_pad(None, "P", p(5_000, 5_000), land, hole, Some(a));
        } else {
            pad(&mut b, 5_000, 5_000, a);
        }
        b.add_track(TOP, p(5_000, 5_000), p(6_000, 5_000), 200 * UM, Some(a));
        (b, a)
    };
    for hole in [false, true] {
        let (mut b, a) = board(hole);
        b.add_track(TOP, p(6_000, 5_000), p(9_000, 5_000), 400 * UM, Some(a));
        assert_eq!(c(b)[0].actual, Some(500 * UM), "width, hole {hole}");
        let (mut b, a) = board(hole);
        let via = b.add_via(p(6_000, 5_000), 600 * UM, 300 * UM, Some(a));
        let v = c(b);
        assert_eq!((v.len(), v[0].actual), (1, Some(500 * UM)));
        assert_eq!(v[0].objects[2], via.into());
        let v = c(board(hole).0);
        assert_eq!((v.len(), v[0].actual), (1, Some(500 * UM)), "open end");
        assert_eq!(v[0].objects.len(), 2);
        // in the middle of another pad, of 0.9 mm: a row for each pad
        let (mut b, a) = board(hole);
        let size = PadShape::rect(900 * UM, 900 * UM);
        b.add_smd_pad(None, "Q", p(6_000, 5_000), TOP, size, Some(a));
        let mut gaps: Vec<_> = c(b).iter().map(|v| v.actual.unwrap() / UM).collect();
        gaps.sort();
        assert_eq!(gaps, [500, 550], "hole {hole}");
        // a track that runs through another pad and ends far behind it passes
        let mut b = empty_board();
        rule(&mut b, RuleKind::SmdToCorner { distance: 600 * UM });
        let a = b.net("A");
        pad(&mut b, 5_000, 5_000, a);
        pad(&mut b, 6_500, 5_000, a);
        b.add_track(TOP, p(5_000, 5_000), p(9_000, 5_000), 200 * UM, Some(a));
        assert!(c(b).is_empty());
    }
}

// ---------------------------------------------------------------- SMD Entry

/// A pad `w` × 1 mm at (10, 10) mm and a 0.2 mm track from its centre to `to` (µm).
fn entry_board(w: i64, to: (i64, i64), any_angle: bool, corner: bool, side: bool) -> Board {
    let mut b = empty_board();
    rule(
        &mut b,
        RuleKind::SmdEntry {
            any_angle,
            corner,
            side,
        },
    );
    let a = b.net("A");
    b.add_smd_pad(
        None,
        "P",
        p(10_000, 10_000),
        TOP,
        PadShape::rect(w, MM),
        Some(a),
    );
    b.add_track(TOP, p(10_000, 10_000), p(to.0, to.1), 200 * UM, Some(a));
    // the far end sits on a round pad (no edges: not checked)
    b.add_smd_pad(None, "O", p(to.0, to.1), TOP, PadShape::round(MM), Some(a));
    b.build()
}

#[test]
fn smd_entry_through_the_end_the_side_and_the_corner() {
    let e = |b: &Board| check(b, RuleType::SmdEntry, ViolationKind::SmdEntry);
    let up = (10_000, 14_000);
    // the reference's own example: a 2 × 1 pad has no sides, a 2.1 × 1 pad has
    assert!(e(&entry_board(2 * MM, up, false, false, false)).is_empty());
    let v = e(&entry_board(2100 * UM, up, false, false, false));
    assert_eq!(v.len(), 1);
    assert!(v[0].message.contains("long side"), "{}", v[0].message);
    assert_eq!(v[0].at, p(10_000, 10_500));
    assert_eq!(v[0].objects.len(), 2);
    assert!(e(&entry_board(2100 * UM, up, false, false, true)).is_empty());
    // through the end, straight
    assert!(e(&entry_board(
        2100 * UM,
        (15_000, 10_000),
        false,
        false,
        false
    ))
    .is_empty());
    // through the end at about 16°: only with Any Angle
    let slant = (17_000, 12_000);
    let v = e(&entry_board(2 * MM, slant, false, false, false));
    assert_eq!(v.len(), 1);
    assert!(v[0].message.contains("at an angle"), "{}", v[0].message);
    assert!(e(&entry_board(2 * MM, slant, true, false, false)).is_empty());
    // through the corner (45° on a 1 × 1 pad): only with Corner
    let diag = (14_000, 14_000);
    let v = e(&entry_board(MM, diag, true, false, true));
    assert_eq!(v.len(), 1);
    assert!(v[0].message.contains("corner"), "{}", v[0].message);
    assert!(e(&entry_board(MM, diag, false, true, false)).is_empty());
}

#[test]
fn smd_entry_is_measured_in_the_frame_of_a_turned_pad_and_a_track_from_a_round_pad_centre_passes() {
    let e = |b: &Board| check(b, RuleType::SmdEntry, ViolationKind::SmdEntry);
    let mut b = empty_board();
    rule(
        &mut b,
        RuleKind::SmdEntry {
            any_angle: false,
            corner: false,
            side: false,
        },
    );
    let a = b.net("A");
    // a 3 × 1 pad turned by 90°: its long sides are now left and right
    let id = b.add_smd_pad(
        None,
        "P",
        p(10_000, 10_000),
        TOP,
        PadShape::rect(3 * MM, MM),
        Some(a),
    );
    b.pad_mut(id).unwrap().rotation = 90.0;
    b.add_track(TOP, p(10_000, 10_000), p(14_000, 10_000), 200 * UM, Some(a));
    pad(&mut b, 14_000, 10_000, a);
    // a slanted track from the centre of a round pad to the centre of another: 90° to both edges (Q-107)
    b.add_smd_pad(
        None,
        "O",
        p(30_000, 10_000),
        TOP,
        PadShape::round(MM),
        Some(a),
    );
    b.add_track(TOP, p(30_000, 10_000), p(33_000, 11_000), 200 * UM, Some(a));
    b.add_smd_pad(
        None,
        "O",
        p(33_000, 11_000),
        TOP,
        PadShape::round(MM),
        Some(a),
    );
    let v = e(&b.build());
    assert_eq!(v.len(), 1);
    assert!(v[0].message.contains("long side"), "{}", v[0].message);
    assert_eq!(v[0].at, p(10_500, 10_000));
}

// ---------------------------------------------------------------- SMD To Plane

/// Four copper layers, layer 1 a GND plane. A GND pad at (10, 10) mm with a 2 mm track to (12, 10) and, with `via`,
/// a through via there.
fn plane_board(distance: i64, via: bool) -> BoardBuilder {
    let mut b = Board::builder(4, 1600 * UM);
    b.outline_rect(Rect::new(p(0, 0), p(60_000, 40_000)));
    let mut s = Stackup::simple(4, 1600 * UM);
    for e in &mut s.entries {
        if let StackEntry::Copper {
            index: 1,
            kind,
            plane_net,
            ..
        } = e
        {
            *kind = tr_model::CopperKind::Plane;
            *plane_net = Some("GND".into());
        }
    }
    b.stackup(s);
    rule(&mut b, RuleKind::SmdToPlane { distance });
    let g = b.net("GND");
    pad(&mut b, 10_000, 10_000, g);
    b.add_track(TOP, p(10_000, 10_000), p(12_000, 10_000), 200 * UM, Some(g));
    if via {
        b.add_via(p(12_000, 10_000), 600 * UM, 300 * UM, Some(g));
    }
    b
}

#[test]
fn smd_to_plane_is_the_track_length_to_the_via_that_reaches_the_plane() {
    let c = |b: &Board| check(b, RuleType::SmdToPlane, ViolationKind::SmdToPlane);
    let v = c(&plane_board(MM, true).build());
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].actual, Some(2 * MM));
    assert_eq!(v[0].required, Some(MM));
    assert_eq!(v[0].objects.len(), 2, "pad and via");
    assert!(c(&plane_board(2 * MM, true).build()).is_empty());
    assert_eq!(c(&plane_board(2 * MM - 2 * UM, true).build()).len(), 1);
    // no via at all
    let v = c(&plane_board(10 * MM, false).build());
    assert_eq!(v.len(), 1);
    assert!(
        v[0].message.contains("no track to a via"),
        "{}",
        v[0].message
    );
    assert_eq!(v[0].actual, None);
    // 0 stays switched on: only a via in the pad or touching it passes
    let v = c(&plane_board(0, true).build());
    assert_eq!((v.len(), v[0].required), (1, Some(0)));
    // a via on the pad itself or touching it passes
    let mut b = plane_board(0, false);
    let g = b.net("GND");
    b.add_via(p(10_200, 10_000), 600 * UM, 300 * UM, Some(g));
    assert!(c(&b.build()).is_empty());
    let mut b = plane_board(0, false);
    b.add_via(p(10_000, 10_790), 600 * UM, 300 * UM, Some(g));
    assert!(c(&b.build()).is_empty(), "touches with 10 µm");
    let mut b = plane_board(0, false);
    b.add_via(p(10_000, 10_810), 600 * UM, 300 * UM, Some(g));
    assert_eq!(c(&b.build()).len(), 1, "10 µm beside the pad");
    // a blind via that does not reach the plane layer does not count; a pad of a net without a plane is not checked
    let mut b = plane_board(10 * MM, false);
    let (g, s) = (b.net("GND"), b.net("SIG"));
    b.add_via_span(p(12_000, 10_000), 600 * UM, 300 * UM, 0, 0, Some(g));
    pad(&mut b, 30_000, 10_000, s);
    assert_eq!(c(&b.build()).len(), 1);
}

/// Measured in RefEDA, mil, with pads of 40: whole tracks are summed, wherever the next one branches off.
#[test]
fn smd_to_plane_sums_whole_tracks() {
    // SMD pads at (x, 0), tracks as x1, y1, x2, y2, a via that reaches the plane; the length of each pad's way
    let ways = |pads: &[i64], tracks: &[[i64; 4]], via: (i64, i64)| {
        let mut b = plane_board(0, false);
        let g = b.net("GND");
        let at = |x: i64, y: i64| m(1000 + x, 1000 + y);
        let mut ids = Vec::new();
        for x in pads {
            let shape = PadShape::rect(40 * MIL, 40 * MIL);
            ids.push(b.add_smd_pad(None, "S", at(*x, 0), TOP, shape, Some(g)).0);
        }
        for [x1, y1, x2, y2] in tracks {
            b.add_track(TOP, at(*x1, *y1), at(*x2, *y2), 10 * MIL, Some(g));
        }
        b.add_via(at(via.0, via.1), 24 * MIL, 10 * MIL, Some(g));
        let v = check(&b.build(), RuleType::SmdToPlane, ViolationKind::SmdToPlane);
        let of = |id: &u64| v.iter().find(|v| v.objects[0].0 == *id).unwrap().actual;
        let mils = |l: i64| (l as f64 / MIL as f64).round() as i64;
        ids.iter().map(|id| of(id).map(mils)).collect::<Vec<_>>()
    };
    // a track of 150 with a branch of 50 at 80 without a vertex; the same with the track split there
    let branch = [80, 0, 80, 50];
    let v = (80, 50);
    assert_eq!(ways(&[0], &[[0, 0, 150, 0], branch], v), [Some(200)]);
    let split = [[0, 0, 80, 0], [80, 0, 150, 0], branch];
    assert_eq!(ways(&[0], &split, v), [Some(130)]);
    // the pad in the middle of a track of 160, the via at its end; the track split at the pad's centre
    let v = (100, 0);
    assert_eq!(ways(&[0], &[[-60, 0, 100, 0]], v), [Some(160)]);
    let split = [[-60, 0, 0, 0], [0, 0, 100, 0]];
    assert_eq!(ways(&[0], &split, v), [Some(100)]);
    // across a second pad: without an end in it the way goes on, for both pads; an end in it breaks it
    let v = (160, 0);
    let through = [[0, 0, 160, 0]];
    assert_eq!(ways(&[0, 100], &through, v), [Some(160), Some(160)]);
    for (x, rest) in [(100, 60), (90, 70)] {
        let broken = [[0, 0, x, 0], [x, 0, 160, 0]];
        assert_eq!(ways(&[0, 100], &broken, v), [None, Some(rest)], "{x}");
    }
    let before = [[0, 0, 50, 0], [50, 0, 160, 0]];
    assert_eq!(ways(&[0, 100], &before, v)[0], Some(160));
    // two tracks that cross without a vertex are joined
    let cross = [[0, 0, 150, 0], [80, -30, 80, 50]];
    assert_eq!(ways(&[0], &cross, (80, 50)), [Some(230)]);
    // from the end of the track: 15 beside the centre and on the pad's edge
    assert_eq!(ways(&[0], &[[15, 0, 100, 0]], (100, 0)), [Some(85)]);
    assert_eq!(ways(&[0], &[[20, 0, 100, 0]], (100, 0)), [Some(80)]);
    // a via in the middle of the first track counts where it is
    assert_eq!(ways(&[0], &[[0, 0, 150, 0]], (80, 0)), [Some(80)]);
}

/// Measured in RefEDA: the way counts from the end of the track in the pad, not from the pad's centre; another SMD pad,
/// an arc and a fill on the way end the search.
#[test]
fn smd_to_plane_counts_from_the_end_of_the_track_along_tracks_only() {
    let c = |b: BoardBuilder| check(&b.build(), RuleType::SmdToPlane, ViolationKind::SmdToPlane);
    let board = || {
        let mut b = plane_board(0, false);
        let g = b.net("GND");
        (b, g)
    };
    // the track starts 0.3 mm beside the centre and ends in a via 1 mm further
    let (mut b, g) = board();
    pad(&mut b, 30_000, 10_000, g);
    b.add_track(TOP, p(30_300, 10_000), p(31_300, 10_000), 200 * UM, Some(g));
    b.add_via(p(31_300, 10_000), 600 * UM, 300 * UM, Some(g));
    let lengths: Vec<_> = c(b).iter().map(|v| v.actual).collect();
    assert_eq!(lengths, [None, Some(MM)]);
    // two ways to a via: the shorter one
    let (mut b, g) = board();
    b.add_track(TOP, p(12_000, 10_000), p(12_000, 14_000), 200 * UM, Some(g));
    b.add_track(TOP, p(12_000, 10_000), p(12_000, 9_000), 200 * UM, Some(g));
    b.add_via(p(12_000, 14_000), 600 * UM, 300 * UM, Some(g));
    b.add_via(p(12_000, 9_000), 600 * UM, 300 * UM, Some(g));
    assert_eq!(c(b)[0].actual, Some(3 * MM));
    // pad – 2 mm – second pad – 1 mm – via: only the second pad has a path
    let (mut b, g) = board();
    pad(&mut b, 12_000, 10_000, g);
    b.add_track(TOP, p(12_000, 10_000), p(12_000, 11_000), 200 * UM, Some(g));
    b.add_via(p(12_000, 11_000), 600 * UM, 300 * UM, Some(g));
    let lengths: Vec<_> = c(b).iter().map(|v| v.actual).collect();
    assert_eq!(lengths, [None, Some(MM)]);
    // the track goes on as an arc, or through a fill
    let (mut b, g) = board();
    b.add_arc(TOP, p(12_000, 11_000), MM, 270.0, 360.0, 200 * UM, Some(g));
    b.add_via(p(13_000, 11_000), 600 * UM, 300 * UM, Some(g));
    assert_eq!(c(b)[0].actual, None);
    let (mut b, g) = board();
    b.add_fill(TOP, p(11_900, 9_500), p(14_000, 10_500), 0.0, Some(g));
    b.add_via(p(14_000, 10_000), 600 * UM, 300 * UM, Some(g));
    assert_eq!(c(b)[0].actual, None);
}

/// One SMD pad of `shape` at (10, 10) mm and one 0.2 mm track from `from` to `to` that leaves it (the far end on
/// a pad with the track at its centre).
fn shaped_entry(
    shape: PadShape,
    from: (i64, i64),
    to: (i64, i64),
    any_angle: bool,
    corner: bool,
    side: bool,
) -> Vec<Violation> {
    let mut b = empty_board();
    rule(
        &mut b,
        RuleKind::SmdEntry {
            any_angle,
            corner,
            side,
        },
    );
    let a = b.net("A");
    b.add_smd_pad(None, "P", p(10_000, 10_000), TOP, shape, Some(a));
    b.add_track(TOP, p(from.0, from.1), p(to.0, to.1), 200 * UM, Some(a));
    b.add_smd_pad(None, "O", p(to.0, to.1), TOP, PadShape::round(MM), Some(a));
    check(&b.build(), RuleType::SmdEntry, ViolationKind::SmdEntry)
}

fn simple(kind: PadShapeKind, x: i64, y: i64) -> PadShape {
    PadShape::Simple {
        kind,
        size_x: x,
        size_y: y,
        offset: p(0, 0),
    }
}

#[test]
fn smd_entry_of_round_obround_and_octagonal_pads() {
    let round = || PadShape::round(MM);
    // circle: towards the centre = 90° to the edge; beside the centre = at an angle (Any Angle allows it)
    assert!(shaped_entry(
        round(),
        (10_000, 10_000),
        (10_000, 14_000),
        false,
        false,
        false
    )
    .is_empty());
    let v = shaped_entry(
        round(),
        (10_200, 10_000),
        (10_200, 14_000),
        false,
        false,
        false,
    );
    assert_eq!(v.len(), 1, "{v:?}");
    assert!(v[0].message.contains("at an angle"), "{}", v[0].message);
    assert!(shaped_entry(
        round(),
        (10_200, 10_000),
        (10_200, 14_000),
        true,
        false,
        false
    )
    .is_empty());
    // obround 3 × 1 mm: the straight long edge is a side (3 > 2 × 1)
    let ob = || simple(PadShapeKind::Round, 3 * MM, MM);
    let v = shaped_entry(
        ob(),
        (11_000, 10_000),
        (11_000, 14_000),
        false,
        false,
        false,
    );
    assert_eq!(v.len(), 1, "{v:?}");
    assert!(v[0].message.contains("long side"), "{}", v[0].message);
    assert!(shaped_entry(ob(), (11_000, 10_000), (11_000, 14_000), false, false, true).is_empty());
    // its round end: along the radius of the end's half circle passes, beside it not
    assert!(shaped_entry(
        ob(),
        (11_000, 10_000),
        (15_000, 10_000),
        false,
        false,
        false
    )
    .is_empty());
    let v = shaped_entry(
        ob(),
        (11_000, 10_200),
        (15_000, 10_200),
        false,
        false,
        false,
    );
    assert_eq!(v.len(), 1, "{v:?}");
    assert!(v[0].message.contains("at an angle"), "{}", v[0].message);
    // octagon 1 × 1 mm: out through a cut corner edge = a corner exit
    let oct = || simple(PadShapeKind::Octagon, MM, MM);
    let v = shaped_entry(
        oct(),
        (10_000, 10_000),
        (13_000, 13_000),
        false,
        false,
        false,
    );
    assert_eq!(v.len(), 1, "{v:?}");
    assert!(v[0].message.contains("at a corner"), "{}", v[0].message);
    assert!(shaped_entry(
        oct(),
        (10_000, 10_000),
        (13_000, 13_000),
        false,
        true,
        false
    )
    .is_empty());
    // … and straight out through a flat edge: an end
    assert!(shaped_entry(
        oct(),
        (10_000, 10_000),
        (14_000, 10_000),
        false,
        false,
        false
    )
    .is_empty());
    // chamfered: only the cut corners are corners (bit 1 = top-right)
    let ch = |corners| {
        simple(
            PadShapeKind::Chamfered {
                chamfer_pct: 50,
                corners,
            },
            MM,
            MM,
        )
    };
    assert_eq!(
        shaped_entry(
            ch(2),
            (10_000, 10_000),
            (13_000, 13_000),
            true,
            false,
            false
        )
        .len(),
        1
    );
    // the bottom-left corner of the same pad is sharp: a diagonal exit there is a corner exit only within the
    // track's half width of the corner point – the centre line through the corner point is one
    assert_eq!(
        shaped_entry(ch(2), (10_000, 10_000), (7_000, 7_000), true, false, false).len(),
        1
    );
    assert!(shaped_entry(ch(2), (10_000, 10_000), (7_000, 7_000), true, true, false).is_empty());
}

// ---------------------------------------------------------------- Max Uncoupled Length

/// Pair D: D_P runs 10 mm, D_N runs beside it (0.15 mm between the copper) for the first `beside` mm.
fn pair_board(max_uncoupled: i64, beside: i64) -> Board {
    let mut b = empty_board();
    rule(
        &mut b,
        RuleKind::DiffPair {
            width: Range3::fixed(150 * UM),
            gap: Range3 {
                min: 100 * UM,
                preferred: 150 * UM,
                max: 200 * UM,
            },
            max_uncoupled,
        },
    );
    let (dp, dn) = (b.net("D_P"), b.net("D_N"));
    b.add_diff_pair("D", dp, dn);
    b.add_track(
        TOP,
        p(10_000, 10_000),
        p(20_000, 10_000),
        150 * UM,
        Some(dp),
    );
    if beside > 0 {
        b.add_track(
            TOP,
            p(10_000, 10_300),
            p(10_000 + beside * 1000, 10_300),
            150 * UM,
            Some(dn),
        );
    }
    b.build()
}

#[test]
fn uncoupled_length_is_the_track_without_the_partner_within_the_gap() {
    let run = |b: &Board| {
        let o = BatchOptions {
            types: [RuleType::DiffPairsRouting].into(),
            polygon_necks: false,
            ..BatchOptions::default()
        };
        run_batch(b, &o, &AtomicBool::new(false), &mut |_| {})
    };
    // D_N stops after 5 mm: D_P is alone from 0.18 mm past that point (the partner's end is still within the largest
    // gap there) to its end = 4.82 mm
    let r = run(&pair_board(4 * MM, 5));
    assert_eq!(r.violations.len(), 1, "{:?}", r.violations);
    let v = &r.violations[0];
    assert_eq!(v.detail, ViolationKind::UncoupledLength);
    let len = v.actual.unwrap();
    assert!((len - 4820 * UM).abs() <= 60 * UM, "{len}");
    assert_eq!(v.required, Some(4 * MM));
    assert_eq!(v.nets, ["D_P"]);
    assert!(
        v.message.contains("net D_P of pair D runs"),
        "{}",
        v.message
    );
    // width and gap are checked now (Q-107): no warning about them
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    // inside the limit; coupled over the whole length
    assert!(run(&pair_board(5 * MM, 5)).violations.is_empty());
    assert!(run(&pair_board(0, 10)).violations.is_empty());
    // the partner is not routed at all: one row that says so
    let r = run(&pair_board(4 * MM, 0));
    assert_eq!(r.violations.len(), 1);
    assert!(r.violations[0].message.contains("its partner net is not"));
    assert_eq!(r.violations[0].actual, None);
}

/// Pair D with D_P from 0 to 20 mm; D_N beside it only from 6 to 14 mm: two uncoupled stretches of ~6 mm each.
/// `dn_width` = width of D_N, `dn_y` = its centre line (D_P at y 10 mm, both 0.15 mm wide unless said).
fn split_pair(max_uncoupled: i64, dn_width: i64, dn_y: i64) -> Board {
    let mut b = empty_board();
    rule(
        &mut b,
        RuleKind::DiffPair {
            width: Range3 {
                min: 140 * UM,
                preferred: 150 * UM,
                max: 160 * UM,
            },
            gap: Range3 {
                min: 100 * UM,
                preferred: 150 * UM,
                max: 200 * UM,
            },
            max_uncoupled,
        },
    );
    let (dp, dn) = (b.net("D_P"), b.net("D_N"));
    b.add_diff_pair("D", dp, dn);
    // D_P in two pieces that meet end to end at 3 mm (one contiguous run over the joint)
    b.add_track(TOP, p(0, 10_000), p(3_000, 10_000), 150 * UM, Some(dp));
    b.add_track(TOP, p(3_000, 10_000), p(20_000, 10_000), 150 * UM, Some(dp));
    b.add_track(TOP, p(6_000, dn_y), p(14_000, dn_y), dn_width, Some(dn));
    b.build()
}

fn pair_rows(b: &Board) -> Vec<Violation> {
    let o = BatchOptions {
        types: [RuleType::DiffPairsRouting].into(),
        polygon_necks: false,
        ..BatchOptions::default()
    };
    run_batch(b, &o, &AtomicBool::new(false), &mut |_| {}).violations
}

#[test]
fn uncoupled_length_is_the_longest_contiguous_run_not_the_total() {
    // D_P: uncoupled 0 … ~5.8 mm (over the joint at 3 mm) and ~14.2 … 20 mm; total ~11.6 mm, longest ~5.8 mm
    let rows = |limit| -> Vec<Violation> {
        pair_rows(&split_pair(limit, 150 * UM, 10_300))
            .into_iter()
            .filter(|v| v.detail == ViolationKind::UncoupledLength)
            .collect()
    };
    let over = rows(5 * MM);
    // D_P has two runs over 5 mm (one row: the longest); D_N is coupled over its whole length
    assert_eq!(over.len(), 1, "{over:?}");
    assert_eq!(over[0].nets, ["D_P"]);
    let len = over[0].actual.unwrap();
    assert!((len - 5820 * UM).abs() <= 60 * UM, "{len}");
    // the total (11.6 mm) is over 6 mm, but no single run is
    assert!(rows(6 * MM).is_empty());
}

#[test]
fn pair_width_and_gap_are_checked() {
    let of = |b: &Board, k: ViolationKind| -> Vec<Violation> {
        pair_rows(b).into_iter().filter(|v| v.detail == k).collect()
    };
    // in range: no width row, no gap row (copper 0.15 mm apart, minimum 0.1 mm)
    let ok = split_pair(MM * 100, 150 * UM, 10_300);
    assert!(of(&ok, ViolationKind::PairWidth).is_empty());
    assert!(of(&ok, ViolationKind::PairGap).is_empty());
    // D_N 0.2 mm wide: one width row, and its copper is 0.125 mm from D_P – still over the gap minimum
    let wide = split_pair(MM * 100, 200 * UM, 10_300);
    let w = of(&wide, ViolationKind::PairWidth);
    assert_eq!(w.len(), 1, "{w:?}");
    assert_eq!(w[0].nets, ["D_N"]);
    assert_eq!(w[0].actual, Some(200 * UM));
    assert_eq!(w[0].required, Some(160 * UM));
    assert!(
        w[0].message.contains("wider than 0.160 mm (pair width)"),
        "{}",
        w[0].message
    );
    assert!(of(&wide, ViolationKind::PairGap).is_empty());
    // D_N 0.1 mm wide: narrower than the minimum
    let narrow = of(
        &split_pair(MM * 100, 100 * UM, 10_300),
        ViolationKind::PairWidth,
    );
    assert_eq!(narrow.len(), 1);
    assert!(
        narrow[0].message.contains("narrower than 0.140 mm"),
        "{}",
        narrow[0].message
    );
    // D_N moved to 0.23 mm from D_P (centre): copper 0.08 mm apart < 0.1 mm – one row per pair of tracks (the
    // second D_P piece only; the first one ends at 3 mm)
    let g = of(
        &split_pair(MM * 100, 150 * UM, 10_230),
        ViolationKind::PairGap,
    );
    assert_eq!(g.len(), 1, "{g:?}");
    assert_eq!(g[0].actual, Some(80 * UM));
    assert_eq!(g[0].required, Some(100 * UM));
    assert_eq!(g[0].objects.len(), 2);
    assert!(
        g[0].message
            .contains("0.080 mm apart < 0.100 mm (pair gap)"),
        "{}",
        g[0].message
    );
    // exactly at the minimum passes
    assert!(of(
        &split_pair(MM * 100, 150 * UM, 10_250),
        ViolationKind::PairGap
    )
    .is_empty());
}

// ---------------------------------------------------------------- Acute Angle, SMD Neck-Down

/// A track from (5, 5) to (10, 5) mm and a second one from (10, 5) to `to`.
fn angle_board(min_angle_deg: f64, to: (i64, i64)) -> BoardBuilder {
    let mut b = empty_board();
    rule(
        &mut b,
        RuleKind::AcuteAngle {
            min_angle_deg,
            tracks_only: true,
        },
    );
    let a = b.net("A");
    b.add_track(TOP, p(5_000, 5_000), p(10_000, 5_000), 200 * UM, Some(a));
    b.add_track(TOP, p(10_000, 5_000), p(to.0, to.1), 200 * UM, Some(a));
    b
}

#[test]
fn acute_angle_is_the_angle_between_two_tracks_at_their_corner() {
    let c = |b: &Board| check(b, RuleType::AcuteAngle, ViolationKind::AcuteAngle);
    // the second track turns back at 45° to the first
    let v = c(&angle_board(60.0, (7_000, 8_000)).build());
    assert_eq!(v.len(), 1);
    // the marker is the tip of the notch: the copper edges cross 0.1 mm / tan 22.5° before the corner
    assert_eq!(v[0].at, tr_model::Point::new(975_857_864, 510_000_000));
    assert_eq!(v[0].objects.len(), 2);
    assert_eq!(v[0].rule_name, "R");
    assert!(v[0].message.contains("45.0° < 60.0°"), "{}", v[0].message);
    // the limit itself passes, a little over it does not
    assert!(c(&angle_board(45.0, (7_000, 8_000)).build()).is_empty());
    assert_eq!(c(&angle_board(45.1, (7_000, 8_000)).build()).len(), 1);
    // a right angle and a straight continuation under a 90° rule; fixed corner
    assert!(c(&angle_board(90.0, (10_000, 8_000)).build()).is_empty());
    assert!(c(&angle_board(90.0, (15_000, 5_000)).build()).is_empty());
    // a track laid back over the first one is the same copper, not a corner
    assert!(c(&angle_board(90.0, (7_000, 5_000)).build()).is_empty());
}

#[test]
fn acute_angle_at_a_t_junction_and_at_an_arc() {
    let c = |b: &Board| check(b, RuleType::AcuteAngle, ViolationKind::AcuteAngle);
    // a T: a track from the body of the first one at 45° – the smaller of its two angles counts
    let mut b = angle_board(60.0, (15_000, 5_000));
    let a = b.net("A");
    b.add_track(TOP, p(7_000, 5_000), p(9_000, 7_000), 200 * UM, Some(a));
    let v = c(&b.build());
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].at, tr_model::Point::new(724_142_136, 510_000_000));
    // a square T passes
    let mut b = angle_board(60.0, (15_000, 5_000));
    let a = b.net("A");
    b.add_track(TOP, p(7_000, 5_000), p(7_000, 7_000), 200 * UM, Some(a));
    assert!(c(&b.build()).is_empty());
    // an arc that goes on tangent to the track is straight (180°); the same arc met head-on by a track along its
    // chord direction at the far end is not. With Check Tracks Only arcs are not looked at (measured, Q-431).
    let board = |tracks_only: bool, back: bool| {
        let mut b = empty_board();
        rule(
            &mut b,
            RuleKind::AcuteAngle {
                min_angle_deg: 60.0,
                tracks_only,
            },
        );
        let a = b.net("A");
        b.add_track(TOP, p(5_000, 5_000), p(10_000, 5_000), 200 * UM, Some(a));
        // centre (10, 7), radius 2: from 270° (the point (10, 5), tangent +x) to 0° (the point (12, 7), tangent +y)
        b.add_arc(TOP, p(10_000, 7_000), 2 * MM, 270.0, 0.0, 200 * UM, Some(a));
        if back {
            // from the arc's end at (12, 7) a track that comes back down-left: 45° to the arc's tangent there
            b.add_track(TOP, p(12_000, 7_000), p(11_000, 6_000), 200 * UM, Some(a));
        }
        b.build()
    };
    assert!(c(&board(false, false)).is_empty());
    assert!(c(&board(true, true)).is_empty());
    let v = c(&board(false, true));
    assert_eq!(v.len(), 1, "{v:?}");
    let off = |at: tr_model::Point| (at.x - 12 * MM).abs().max((at.y - 7 * MM).abs());
    assert!(off(v[0].at) < MM, "{:?}", v[0].at);
}

#[test]
fn acute_angle_to_a_pad_edge_only_without_tracks_only() {
    let c = |b: &Board| check(b, RuleType::AcuteAngle, ViolationKind::AcuteAngle);
    let board = |tracks_only: bool| {
        let mut b = empty_board();
        rule(
            &mut b,
            RuleKind::AcuteAngle {
                min_angle_deg: 60.0,
                tracks_only,
            },
        );
        let a = b.net("A");
        // a 2 × 1 mm pad; the track leaves through its right end at 45° to that edge
        b.add_smd_pad(
            None,
            "P",
            p(10_000, 10_000),
            TOP,
            PadShape::rect(2 * MM, MM),
            Some(a),
        );
        b.add_track(TOP, p(10_800, 10_000), p(12_800, 12_000), 200 * UM, Some(a));
        b.build()
    };
    assert!(c(&board(true)).is_empty());
    let v = c(&board(false));
    assert_eq!(v.len(), 1);
    assert!(
        v[0].message.contains("leaves the edge of") && v[0].message.contains("45.0° < 60.0°"),
        "{}",
        v[0].message
    );
}

#[test]
fn smd_neck_down_is_the_track_width_in_percent_of_the_shorter_pad_side() {
    let c = |b: &Board| check(b, RuleType::SmdNeckDown, ViolationKind::SmdNeckDown);
    let board = |percent: f64, width: i64, shape: PadShape, up: bool| {
        let mut b = empty_board();
        rule(&mut b, RuleKind::SmdNeckDown { percent });
        let a = b.net("A");
        b.add_smd_pad(None, "P", p(10_000, 10_000), TOP, shape, Some(a));
        let to = if up {
            p(10_000, 14_000)
        } else {
            p(14_000, 10_000)
        };
        b.add_track(TOP, p(10_000, 10_000), to, width, Some(a));
        b.build()
    };
    // 0.6 mm track on a pad 1 mm across: 60 %
    let v = c(&board(50.0, 600 * UM, PadShape::rect(2 * MM, MM), false));
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].actual, Some(600 * UM));
    assert_eq!(v[0].required, Some(500 * UM));
    assert!(v[0].message.contains("60.0 % > 50.0 %"), "{}", v[0].message);
    assert!(c(&board(60.0, 600 * UM, PadShape::rect(2 * MM, MM), false)).is_empty());
    assert_eq!(
        c(&board(59.9, 600 * UM, PadShape::rect(2 * MM, MM), false)).len(),
        1
    );
    // the shorter side counts whatever side the track leaves through (measured, Q-431)
    assert_eq!(
        c(&board(50.0, 600 * UM, PadShape::rect(2 * MM, MM), true)).len(),
        1
    );
    // a round pad is as wide as its diameter in every direction
    assert_eq!(
        c(&board(50.0, 600 * UM, PadShape::round(MM), true)).len(),
        1
    );
    // fixed: a narrower track
    assert!(c(&board(50.0, 500 * UM, PadShape::rect(2 * MM, MM), false)).is_empty());
}

/// A board saved with one Acute Angle and one SMD Neck-Down rule record (`angle` / `neck` = the kind's own keys) and
/// read back; then a 45° corner and a 0.6 mm track on a pad 1 mm across are added.
fn angle_and_neck_file(tag: &str, angle: &str, neck: &str) -> Board {
    let dir = std::env::temp_dir().join(format!("tr_check_q431_{}_{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let head = |kind: &str, own: &str| {
        format!("SELECTION=FALSE|LAYER=UNKNOWN|LOCKED=FALSE|POLYGONOUTLINE=FALSE|USERROUTED=TRUE|KEEPOUT=FALSE|UNIONINDEX=0|RULEKIND={kind}|NETSCOPE=AnyNet|LAYERKIND=SameLayer|SCOPE1EXPRESSION=All|SCOPE2EXPRESSION=All|NAME={kind}|ENABLED=TRUE|PRIORITY=1|COMMENT=|UNIQUEID=Q431{}|DEFINEDBYLOGICALDOCUMENT=FALSE|{own}", &kind[..4])
    };
    let recs = [
        (21, head("AcuteAngle", angle)),
        (47, head("SMDNeckDown", neck)),
    ];
    let path = dir.join("q431.PcbDoc");
    tr_io_refeda::sample::write_probe_p1_rules(&path, false, true, &recs).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("q431", &bytes).unwrap();
    let out = dir.join("q431_saved.PcbDoc");
    tr_io_refeda::pcbwrite::write_pcbdoc(&board, &bytes, &out).unwrap();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&out).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let mut b = BoardBuilder::from_board(back);
    let n = b.net("Q431");
    b.add_track(TOP, p(5_000, 5_000), p(10_000, 5_000), 200 * UM, Some(n));
    b.add_track(TOP, p(10_000, 5_000), p(7_000, 8_000), 200 * UM, Some(n));
    let shape = PadShape::rect(2 * MM, MM);
    b.add_smd_pad(None, "P", p(10_000, 15_000), TOP, shape, Some(n));
    b.add_track(TOP, p(10_000, 15_000), p(14_000, 15_000), 600 * UM, Some(n));
    b.build()
}

#[test]
fn acute_angle_and_smd_neck_down_rules_of_a_saved_board_find_their_violations() {
    let types = [RuleType::AcuteAngle, RuleType::SmdNeckDown];
    let run = |b: &Board| {
        let o = BatchOptions {
            types: types.clone().into(),
            polygon_necks: false,
            ..BatchOptions::default()
        };
        run_batch(b, &o, &AtomicBool::new(false), &mut |_| {})
    };
    for t in &types {
        assert!(tr_check::checked_types().any(|c| c == *t), "{t:?}");
    }
    // the values of the factory records, in the file's own spelling
    let b = angle_and_neck_file(
        "ok",
        "MINIMUM= 6.00000000000000E+0001|CHECKTRACKSONLY=TRUE",
        "PERCENT=50.000",
    );
    let r = run(&b);
    let of = |k: ViolationKind| -> Vec<&str> {
        r.violations
            .iter()
            .filter(|v| v.detail == k)
            .map(|v| v.message.as_str())
            .collect()
    };
    let (angle, neck) = (
        of(ViolationKind::AcuteAngle),
        of(ViolationKind::SmdNeckDown),
    );
    assert!(
        angle.iter().any(|m| m.contains("45.0° < 60.0°")),
        "{angle:#?}"
    );
    assert!(
        neck.iter().any(|m| m.contains("60.0 % > 50.0 %")),
        "{neck:#?}"
    );
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    // the limits of the file are the ones used: 30° and 70 % let both pass
    let b = angle_and_neck_file(
        "loose",
        "MINIMUM= 3.00000000000000E+0001|CHECKTRACKSONLY=TRUE",
        "PERCENT=70.000",
    );
    let r = run(&b);
    assert!(
        !r.violations
            .iter()
            .any(|v| v.message.contains("45.0°") || v.message.contains("60.0 %")),
        "{:#?}",
        r.violations
    );
    // a limit that cannot be read: nothing is found and the run says that the rule was not checked
    let b = angle_and_neck_file("damaged", "MINIMUM=NaN|CHECKTRACKSONLY=TRUE", "PERCENT=");
    let r = run(&b);
    assert!(r.violations.is_empty(), "{:#?}", r.violations);
    assert_eq!(
        r.warnings,
        [
            "Acute Angle: rule AcuteAngle not checked – its limit is missing or cannot be read",
            "SMD Neck-Down: rule SMDNeckDown not checked – its limit is missing or cannot be read",
        ]
    );
}

// ---------------------------------------------------------------- the sample board of the nine checks

fn more_board(fixed: bool) -> Board {
    let dir = std::env::temp_dir().join(format!(
        "tr_check_more_violations_{}_{fixed}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("MoreViolations.PcbDoc");
    tr_io_refeda::sample::write_more_violations_pcbdoc(&path, fixed).unwrap();
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    b
}

/// Spec Q-052 acceptance 1, 2 and 4: the sample board `MoreViolations.PcbDoc`, read from its file and checked
/// with its own options, lists exactly one violation under each of the nine types – with both objects, the
/// measured value and the limit – and nothing else; an unticked type lists nothing and the summary says so; the
/// repaired board lists nothing at all.
#[test]
fn the_sample_board_has_one_violation_of_each_of_the_nine_checks() {
    use ViolationKind::*;
    let b = more_board(false);
    let o = BatchOptions::for_board(&b);
    let r = run_batch(&b, &o, &AtomicBool::new(false), &mut |_| {});
    for v in &r.violations {
        println!("{:?} | {} | rule {:?}", v.detail, v.message, v.rule_name);
    }
    for w in &r.warnings {
        println!("warning: {w}");
    }
    let nine = [
        (NetAntenna, RuleType::NetAntennae, "Net Antennae: Track (ANT) ends open, stub 3.302 mm > 0.000 mm on Top Layer"),
        (SmdToCorner, RuleType::SmdToCorner, "SMD To Corner: 0.254 mm < 0.508 mm from the edge of Pad C1 (CORN) to the end of Track (CORN) on Top Layer"),
        (SmdEntry, RuleType::SmdEntry, "SMD Entry: Track (ENTRY) leaves Pad E1 (ENTRY) through a long side of the pad, which the rule does not allow on Top Layer"),
        (SmdToPlane, RuleType::SmdToPlane, "SMD To Plane: 5.080 mm > 2.540 mm of track from Pad S1 (PLN) to Via (PLN), which reaches the plane on Top Layer"),
        (UncoupledLength, RuleType::DiffPairsRouting, "Differential Pairs Routing: net D_P of pair D runs"),
        (MaskSliver, RuleType::MinimumSolderMaskSliver, "Minimum Solder Mask Sliver: Pad M1 to Pad M2 0.051 mm < 0.203 mm on Top Solder"),
        (SilkToMask, RuleType::SilkToSolderMaskClearance, "Silk To Solder Mask Clearance: Track to Pad K1 0.025 mm < 0.102 mm on Top Overlay"),
        (SilkToSilk, RuleType::SilkToSilkClearance, "Silk To Silk Clearance: Text \"T1\" to Track 0.000 mm < 0.127 mm on Top Overlay"),
        (ComponentClearance, RuleType::ComponentClearance, "Component Clearance: Component R1 to Component R2 0.152 mm < 0.254 mm"),
    ];
    assert_eq!(r.violations.len(), 9, "nothing besides the nine");
    for (kind, ty, text) in &nine {
        let rows: Vec<&Violation> = r.violations.iter().filter(|v| v.detail == *kind).collect();
        assert_eq!(rows.len(), 1, "{kind:?}");
        let v = rows[0];
        assert_eq!(v.rule_type.as_ref(), Some(ty));
        assert!(v.message.starts_with(text), "{}", v.message);
        assert!(!v.rule_name.is_empty() && !v.objects.is_empty(), "{v:?}");
        let row = r.summary.iter().find(|s| s.ty == *ty).unwrap();
        assert_eq!(
            (row.state, row.count),
            (tr_check::TypeState::Checked, 1),
            "{ty:?}"
        );
    }
    // one type unticked: its row is gone and the summary says "not ticked"
    let mut fewer = o.clone();
    fewer.types.remove(&RuleType::NetAntennae);
    let r2 = run_batch(&b, &fewer, &AtomicBool::new(false), &mut |_| {});
    assert_eq!(r2.violations.len(), 8);
    assert!(r2.violations.iter().all(|v| v.detail != NetAntenna));
    let row = r2
        .summary
        .iter()
        .find(|s| s.ty == RuleType::NetAntennae)
        .unwrap();
    assert_eq!(row.state, tr_check::TypeState::NotTicked);
    // the listing limit: all nine are counted, two are listed
    let mut two = o.clone();
    two.stop_after = 2;
    let r3 = run_batch(&b, &two, &AtomicBool::new(false), &mut |_| {});
    assert_eq!((r3.violations.len(), r3.total), (2, 9));
    // cancelled before it starts: nothing is shown as a result
    let r4 = run_batch(&b, &o, &AtomicBool::new(true), &mut |_| {});
    assert!(r4.cancelled && r4.violations.is_empty());

    // every violation repaired: zero for the nine types, and nothing else either
    let good = more_board(true);
    let r = run_batch(
        &good,
        &BatchOptions::for_board(&good),
        &AtomicBool::new(false),
        &mut |_| {},
    );
    for v in &r.violations {
        println!("fixed board: {:?} | {}", v.detail, v.message);
    }
    assert!(r.violations.is_empty());
    for (_, ty, _) in &nine {
        let row = r.summary.iter().find(|s| s.ty == *ty).unwrap();
        assert_eq!(
            (row.state, row.count),
            (tr_check::TypeState::Checked, 0),
            "{ty:?}"
        );
    }
}

/// QUEUE Q-122: the Courtyard sample = the repaired board + courtyards on a `CourtyardTop` layer (R1 / R2 pads
/// 30 mil apart, courtyards 4 mil apart) + the unrouted pads F1 / F2 of net STUB: exactly one row, the courtyard
/// distance – the layer type is read from the file.
#[test]
fn the_courtyard_sample_has_one_component_clearance_row_by_its_courtyards() {
    let dir = std::env::temp_dir().join(format!("tr_check_courtyard_{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_courtyard_project(&dir).unwrap();
    let (b, _) =
        tr_io_refeda::pcbdoc::read_pcbdoc(&prj.with_file_name("Courtyard.PcbDoc")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(b.stackup().courtyard_layer(tr_model::Side::Top), Some(15));
    let o = BatchOptions::for_board(&b);
    let r = run_batch(&b, &o, &AtomicBool::new(false), &mut |_| {});
    for v in &r.violations {
        println!("{:?} | {}", v.detail, v.message);
    }
    let rows: Vec<&Violation> = r
        .violations
        .iter()
        .filter(|v| v.detail != ViolationKind::UnroutedNet)
        .collect();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].detail, ViolationKind::ComponentClearance);
    assert!(
        rows[0]
            .message
            .starts_with("Component Clearance: Component R1 to Component R2 0.102 mm < 0.254 mm"),
        "{}",
        rows[0].message
    );
}
