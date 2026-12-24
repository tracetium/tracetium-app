//! Acute Angle and SMD Neck-Down against values measured in RefEDA 26.10.1 (QUEUE Q-431: batch check of two own
//! boards, each case on a net of its own). Lengths in mil. Where the reference gives a value of its own for circles and
//! arcs, the test states how far this check may be from it.
use crate::common;

use common::*;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions, Violation};
use tr_model::units::UNITS_PER_MIL;
use tr_model::{
    Board, BoardBuilder, Hole, Layer, NetId, PadShape, PadShapeKind, Point, RuleKind, RuleType,
    Scope,
};

const TOP: Layer = Layer::Copper(0);
const SIDE: f64 = 4_000.0;

fn mil(v: f64) -> i64 {
    (v * UNITS_PER_MIL as f64).round() as i64
}
/// A point relative to the middle of the board.
fn at(x: f64, y: f64) -> Point {
    Point::new(mil(SIDE / 2.0 + x), mil(SIDE / 2.0 + y))
}
/// The point `len` away from `from` in the direction `deg`.
fn polar(from: (f64, f64), len: f64, deg: f64) -> Point {
    let (s, c) = deg.to_radians().sin_cos();
    at(from.0 + len * c, from.1 + len * s)
}

/// The violations of a board with the one rule `kind` and what `draw` puts on it.
fn run(kind: RuleKind, draw: impl Fn(&mut BoardBuilder, NetId)) -> Vec<Violation> {
    let ty = match kind {
        RuleKind::AcuteAngle { .. } => RuleType::AcuteAngle,
        _ => RuleType::SmdNeckDown,
    };
    let mut b = empty_board();
    b.add_rule("R", 1, Scope::All, Scope::All, kind);
    let net = b.net("A");
    draw(&mut b, net);
    let board: Board = b.build();
    let o = BatchOptions {
        types: [ty].into(),
        polygon_necks: false,
        ..BatchOptions::default()
    };
    run_batch(&board, &o, &AtomicBool::new(false), &mut |_| {}).violations
}

fn angle(min: f64) -> RuleKind {
    RuleKind::AcuteAngle {
        min_angle_deg: min,
        tracks_only: false,
    }
}
fn tracks_only(min: f64) -> RuleKind {
    RuleKind::AcuteAngle {
        min_angle_deg: min,
        tracks_only: true,
    }
}

/// The angle a message shows.
fn shown(v: &Violation) -> f64 {
    let (left, _) = v.message.split_once("° < ").expect("angle < limit");
    left.rsplit(' ').next().unwrap().parse().unwrap()
}

/// Two tracks from one point, the second turned by `deg`.
fn pair(deg: f64, width: f64, len: f64) -> impl Fn(&mut BoardBuilder, NetId) {
    move |b, n| {
        b.add_track(TOP, at(0.0, 0.0), at(len, 0.0), mil(width), Some(n));
        let to = polar((0.0, 0.0), len, deg);
        // the exact limits are kept from falling under themselves by the rounded coordinate
        let up = Point::new(to.x, to.y + 1);
        b.add_track(TOP, at(0.0, 0.0), up, mil(width), Some(n));
    }
}

#[test]
fn two_tracks_break_the_rule_below_the_limit_without_a_tolerance() {
    for width in [10.0, 30.0] {
        for deg in [59.0, 59.9, 59.99, 59.999] {
            assert_eq!(run(angle(60.0), pair(deg, width, 500.0)).len(), 1, "{deg}");
            assert_eq!(run(angle(90.0), pair(deg, width, 500.0)).len(), 1, "{deg}");
        }
        for deg in [60.0, 60.1, 61.0, 89.0, 89.9, 89.999] {
            assert!(
                run(angle(60.0), pair(deg, width, 500.0)).is_empty(),
                "{deg}"
            );
            assert_eq!(run(angle(90.0), pair(deg, width, 500.0)).len(), 1, "{deg}");
        }
        for deg in [90.0, 90.1, 91.0] {
            assert!(
                run(angle(90.0), pair(deg, width, 500.0)).is_empty(),
                "{deg}"
            );
        }
    }
    // the value is the angle of the axes, whatever the two widths
    let v = run(angle(60.0), |b, n| {
        b.add_track(TOP, at(0.0, 0.0), at(500.0, 0.0), mil(10.0), Some(n));
        let to = polar((0.0, 0.0), 500.0, 40.0);
        b.add_track(TOP, at(0.0, 0.0), to, mil(30.0), Some(n));
    });
    assert_eq!(v.len(), 1);
    assert!((shown(&v[0]) - 40.0).abs() < 0.05, "{}", v[0].message);
}

#[test]
fn the_notch_between_the_copper_edges_counts() {
    // under 5° and 110 long: the edges would meet at 114.6, beyond the ends; on longer tracks they do meet
    assert!(run(angle(60.0), pair(4.99, 10.0, 110.0)).is_empty());
    assert_eq!(run(angle(60.0), pair(4.99, 10.0, 130.0)).len(), 1);
    // joined in the middle of a track: one; a crossing: two; on another layer: none
    let second = |layer: Layer, from: f64| {
        move |b: &mut BoardBuilder, n: NetId| {
            b.add_track(TOP, at(-300.0, 0.0), at(300.0, 0.0), mil(10.0), Some(n));
            let a = polar((0.0, 0.0), from, 225.0);
            b.add_track(layer, a, polar((0.0, 0.0), 300.0, 45.0), mil(10.0), Some(n));
        }
    };
    assert_eq!(run(angle(60.0), second(TOP, 0.0)).len(), 1);
    assert_eq!(run(angle(60.0), second(TOP, 300.0)).len(), 2);
    assert!(run(angle(60.0), second(Layer::Copper(1), 300.0)).is_empty());
}

#[test]
fn a_via_or_pad_over_the_notch_hides_it_unless_only_tracks_are_checked() {
    let via = |b: &mut BoardBuilder, n: NetId| {
        pair(30.0, 10.0, 300.0)(b, n);
        b.add_via(at(0.0, 0.0), mil(60.0), mil(30.0), Some(n));
    };
    let pad = |b: &mut BoardBuilder, n: NetId| {
        pair(30.0, 10.0, 300.0)(b, n);
        let shape = PadShape::round(mil(60.0));
        b.add_smd_pad(None, "1", at(0.0, 0.0), TOP, shape, Some(n));
    };
    assert!(run(angle(60.0), via).is_empty());
    assert!(run(angle(60.0), pad).is_empty());
    assert_eq!(run(tracks_only(60.0), via).len(), 1);
    assert_eq!(run(tracks_only(60.0), pad).len(), 1);
}

/// A 100 × 60 pad turned by `turn` with a track from `from` (pad frame) in the direction `deg`.
fn from_pad(
    kind: PadShapeKind,
    hole: bool,
    turn: f64,
    from: (f64, f64),
    deg: f64,
    width: f64,
) -> impl Fn(&mut BoardBuilder, NetId) {
    move |b, n| {
        let shape = PadShape::Simple {
            kind,
            size_x: mil(100.0),
            size_y: mil(60.0),
            offset: Point::ORIGIN,
        };
        let id = if hole {
            let hole = Hole::round(mil(20.0), true);
            b.add_th_pad(None, "1", at(0.0, 0.0), shape, hole, Some(n))
        } else {
            b.add_smd_pad(None, "1", at(0.0, 0.0), TOP, shape, Some(n))
        };
        b.pad_mut(id).unwrap().rotation = turn;
        let (s, c) = turn.to_radians().sin_cos();
        let f = (from.0 * c - from.1 * s, from.0 * s + from.1 * c);
        b.add_track(
            TOP,
            at(f.0, f.1),
            polar(f, 300.0, deg + turn),
            mil(width),
            Some(n),
        );
    }
}

#[test]
fn a_track_and_a_pad_give_the_angle_to_the_edge_it_leaves_through() {
    let rounded = PadShapeKind::RoundedRect { radius_pct: 50 };
    let o = (0.0, 0.0);
    for kind in [PadShapeKind::Rect, rounded] {
        for (hole, turn) in [(false, 0.0), (false, 30.0), (true, 0.0)] {
            for (deg, value) in [(45.0, 45.0), (59.0, 59.0), (15.0, 75.0)] {
                let v = run(angle(89.5), from_pad(kind, hole, turn, o, deg, 10.0));
                assert_eq!(v.len(), 1, "{kind:?} {hole} {turn} {deg}");
                assert!((shown(&v[0]) - value).abs() < 0.051, "{}", v[0].message);
                let below = run(angle(value - 0.1), from_pad(kind, hole, turn, o, deg, 10.0));
                assert!(below.is_empty(), "{deg}");
            }
        }
    }
    // the same off centre
    let off = from_pad(PadShapeKind::Rect, false, 0.0, (-20.0, 10.0), 45.0, 10.0);
    assert!((shown(&run(angle(60.0), off)[0]) - 45.0).abs() < 0.051);
    // the copper of the track covers the corner of the pad: nothing
    for (deg, width) in [
        (28.0, 10.0),
        (29.0, 10.0),
        (30.0, 10.0),
        (31.0, 10.0),
        (45.0, 30.0),
    ] {
        let v = run(
            angle(89.5),
            from_pad(PadShapeKind::Rect, false, 0.0, o, deg, width),
        );
        assert!(v.is_empty(), "{deg} {width}");
    }
    // Check Tracks Only: pads are not looked at
    let pad = from_pad(PadShapeKind::Rect, false, 0.0, o, 45.0, 10.0);
    assert!(run(tracks_only(60.0), pad).is_empty());
}

#[test]
fn a_round_pad_is_only_reported_for_a_track_off_its_centre() {
    let board = |dy: f64| {
        move |b: &mut BoardBuilder, n: NetId| {
            let shape = PadShape::round(mil(60.0));
            b.add_smd_pad(None, "1", at(0.0, 0.0), TOP, shape, Some(n));
            b.add_track(TOP, at(0.0, dy), at(300.0, dy), mil(10.0), Some(n));
        }
    };
    assert!(run(angle(89.5), board(0.0)).is_empty());
    // the edge nearer to the centre is 20 - 5 = 15 from it: acos(15 / 30) = 60°; the reference comes close to it and shows up to 21° more on small pads
    let v = run(angle(89.5), board(20.0));
    assert_eq!(v.len(), 1);
    assert!((shown(&v[0]) - 60.0).abs() < 0.051, "{}", v[0].message);
}

/// The angle at a circle does not depend on the direction the track leaves in, also where the angles of the circle
/// start (0°): the edge of the track passes the circle exactly there.
#[test]
fn a_round_pad_and_a_via_are_checked_in_every_direction() {
    for deg in 0..360 {
        for via in [false, true] {
            // the notch itself lies at the angle `deg`
            let tip = polar((0.0, 0.0), 25.0, f64::from(deg));
            let v = run(angle(30.0), |b, n| {
                let c = at(0.0, 0.0);
                if via {
                    b.add_via(c, mil(50.0), mil(20.0), Some(n));
                } else {
                    let p = PadShape::round(mil(50.0));
                    b.add_smd_pad(None, "1", c, TOP, p, Some(n));
                }
                // its inner edge crosses the circle at the tip, 20° off the tangent
                let dir = f64::from(deg) + 90.0 - 20.0;
                let (s, c) = (dir - 90.0).to_radians().sin_cos();
                let half = 5.0;
                let on = |l: f64| {
                    let (ds, dc) = dir.to_radians().sin_cos();
                    let m = UNITS_PER_MIL as f64;
                    let x = tip.x as f64 + (l * dc + half * c) * m;
                    let y = tip.y as f64 + (l * ds + half * s) * m;
                    Point::new(x.round() as i64, y.round() as i64)
                };
                b.add_track(TOP, on(-15.0), on(300.0), mil(10.0), Some(n));
            });
            assert_eq!(v.len(), 1, "{deg}°, via {via}: {v:?}");
            assert!((shown(&v[0]) - 20.0).abs() < 0.1, "{}", v[0].message);
        }
    }
}

/// A board with one track across the edge of a pad of U1 on net A (60° there; the track 25 % of the pad), the rules
/// (scope, kind) in priority order, checked for the type of the first.
fn scoped(rules: &[(&str, RuleKind)], nets: (Option<&str>, Option<&str>)) -> tr_check::BatchResult {
    let mut b = empty_board();
    for (i, (scope, kind)) in rules.iter().enumerate() {
        let scope = Scope::Query((*scope).into());
        b.add_rule(
            &format!("R{i}"),
            i as u32 + 1,
            scope,
            Scope::All,
            kind.clone(),
        );
    }
    for n in ["A", "B"] {
        b.net(n);
    }
    let (pad_net, track_net) = (nets.0.map(|n| b.net(n)), nets.1.map(|n| b.net(n)));
    let c = at(0.0, 0.0);
    let u = b.add_component("U1", "X", c, 0.0, tr_model::Side::Top);
    let side = PadShape::rect(mil(60.0), mil(60.0));
    b.add_smd_pad(Some(u), "1", c, TOP, side, pad_net);
    b.add_track(TOP, c, polar((0.0, 0.0), 300.0, 30.0), mil(15.0), track_net);
    let ty = match rules[0].1 {
        RuleKind::AcuteAngle { .. } => RuleType::AcuteAngle,
        _ => RuleType::SmdNeckDown,
    };
    let o = BatchOptions {
        types: [ty].into(),
        polygon_necks: false,
        ..BatchOptions::default()
    };
    run_batch(&b.build(), &o, &AtomicBool::new(false), &mut |_| {})
}

fn rule_names(r: &tr_check::BatchResult) -> Vec<&str> {
    let mut names: Vec<_> = r.violations.iter().map(|v| v.rule_name.as_str()).collect();
    names.sort_unstable();
    names
}

/// Measured: Acute Angle takes its rule by net. Scopes for objects select nothing, also together with a net.
#[test]
fn an_acute_angle_rule_is_chosen_by_net() {
    let same = (Some("A"), Some("A"));
    let used = [
        "All",
        "InNet('A')",
        "NOT InNet('B')",
        "NOT IsTrack",
        "InNet('A') OR IsPad",
    ];
    for scope in used {
        let r = scoped(&[(scope, angle(70.0))], same);
        assert_eq!(rule_names(&r), ["R0"], "{scope}");
        assert!(
            r.warnings.iter().all(|w| !w.contains("is not used")),
            "{scope}"
        );
    }
    let unused = [
        "InNet('Z')",
        "IsPad",
        "IsTrack",
        "InComponent('U1')",
        "HasPad('U1-1')",
        "OnLayer('Top Layer')",
        "AsMils(Width) > 5",
        "InNet('A') AND IsTrack",
    ];
    for scope in unused {
        let r = scoped(&[(scope, angle(70.0))], same);
        assert!(r.violations.is_empty(), "{scope}");
        assert!(
            r.warnings
                .iter()
                // or a part of the scope is not evaluated for every object, which is said for every rule type
                .any(|w| w.starts_with("Acute Angle: rule R0 is not used")
                    || w.starts_with("Rule \"R0\", scope 1: not evaluated")),
            "{scope}: {:?}",
            r.warnings
        );
        // the next rule is used instead
        let r = scoped(&[(scope, angle(70.0)), ("All", angle(65.0))], same);
        assert_eq!(rule_names(&r), ["R1"], "{scope}");
    }
    // the reference tool uses this one; it is not evaluated here, and that is said
    let r = scoped(&[("ObjectKind = 'Net'", angle(70.0))], same);
    assert!(r.violations.is_empty());
    assert!(
        r.warnings.iter().any(|w| w.contains("ObjectKind")),
        "{:?}",
        r.warnings
    );
    // the first rule that selects the net counts, not the stricter one
    let r = scoped(&[("InNet('A')", angle(10.0)), ("All", angle(70.0))], same);
    assert!(r.violations.is_empty());
    // copper without a net and pairs of two nets are not checked
    for nets in [(None, None), (Some("A"), None), (Some("A"), Some("B"))] {
        assert!(scoped(&[("All", angle(70.0))], nets).violations.is_empty());
    }
}

/// Measured: SMD Neck-Down looks up a rule for the pad and one for the track and checks both, one message each.
#[test]
fn neck_down_checks_the_rule_of_the_pad_and_the_rule_of_the_track() {
    let same = (Some("A"), Some("A"));
    let neck = |percent| RuleKind::SmdNeckDown { percent };
    // the track is 25 % of the pad
    for scope in ["IsPad", "InComponent('U1')", "HasPad('U1-1')", "IsTrack"] {
        let r = scoped(&[(scope, neck(20.0))], same);
        assert_eq!(rule_names(&r), ["R0"], "{scope}");
        // both limits broken: two messages, whichever is stricter or comes first
        for (one, two) in [(20.0, 10.0), (10.0, 20.0)] {
            let r = scoped(&[(scope, neck(one)), ("All", neck(two))], same);
            assert_eq!(rule_names(&r), ["R0", "R1"], "{scope}");
        }
        // only one of them broken
        let r = scoped(&[(scope, neck(20.0)), ("All", neck(30.0))], same);
        assert_eq!(rule_names(&r), ["R0"], "{scope}");
        let r = scoped(&[(scope, neck(30.0)), ("All", neck(20.0))], same);
        assert_eq!(rule_names(&r), ["R1"], "{scope}");
    }
    // one rule for both objects: one message
    let r = scoped(&[("All", neck(20.0))], same);
    assert_eq!(rule_names(&r), ["R0"]);
    // copper without a net and two nets; a net scope goes by the net of each object
    for nets in [(None, None), (Some("A"), None), (Some("A"), Some("B"))] {
        assert_eq!(rule_names(&scoped(&[("All", neck(20.0))], nets)), ["R0"]);
    }
    for net in ["A", "B"] {
        let scope = format!("InNet('{net}')");
        let r = scoped(&[(&scope, neck(20.0))], (Some("A"), Some("B")));
        assert_eq!(rule_names(&r), ["R0"], "{net}");
    }
}

/// A share just above the limit reads as such.
#[test]
fn a_neck_message_never_shows_two_equal_numbers() {
    let v = run(
        RuleKind::SmdNeckDown {
            percent: 33.333_333_6,
        },
        neck(PadShapeKind::Rect, 0.0, 0.0, 40.0 / 3.0),
    );
    assert_eq!(v.len(), 1);
    assert!(
        v[0].message.contains("33.3333337 % > 33.3333336 %"),
        "{}",
        v[0].message
    );
}

#[test]
fn a_track_and_an_arc_give_the_angle_of_their_edges() {
    // radius 80, the track 30° off the tangent at the arc's end: 42.5° measured (in steps), 40.9° between the edges
    let board = |b: &mut BoardBuilder, n: NetId| {
        let r = mil(80.0);
        b.add_arc(TOP, at(-80.0, 0.0), r, 0.0, 120.0, mil(10.0), Some(n));
        let to = polar((0.0, 0.0), 300.0, 60.0);
        b.add_track(TOP, at(0.0, 0.0), to, mil(10.0), Some(n));
    };
    let v = run(angle(60.0), board);
    assert_eq!(v.len(), 1);
    assert!((shown(&v[0]) - 42.5).abs() < 2.0, "{}", v[0].message);
    assert!(run(tracks_only(60.0), board).is_empty());
}

/// A 100 × 40 pad and a track of `width` from its middle in the direction `deg`.
fn neck(kind: PadShapeKind, turn: f64, deg: f64, width: f64) -> impl Fn(&mut BoardBuilder, NetId) {
    move |b, n| {
        let shape = PadShape::Simple {
            kind,
            size_x: mil(100.0),
            size_y: mil(40.0),
            offset: Point::ORIGIN,
        };
        let id = b.add_smd_pad(None, "1", at(0.0, 0.0), TOP, shape, Some(n));
        b.pad_mut(id).unwrap().rotation = turn;
        let to = polar((0.0, 0.0), 300.0, deg);
        b.add_track(TOP, at(0.0, 0.0), to, mil(width), Some(n));
    }
}

#[test]
fn neck_down_is_the_share_of_the_shorter_side_in_every_direction() {
    let at_most = |percent: f64| RuleKind::SmdNeckDown { percent };
    let shapes = [
        PadShapeKind::Rect,
        PadShapeKind::Round,
        PadShapeKind::RoundedRect { radius_pct: 50 },
    ];
    for kind in shapes {
        for turn in [0.0, 30.0, 45.0] {
            for deg in [0.0, 30.0, 45.0, 90.0] {
                let count = |w: f64| run(at_most(50.0), neck(kind, turn, deg, w)).len();
                // 49.75 %, 50.00 %, 50.01 %, 50.25 %
                assert_eq!([19.9, 20.0, 20.004, 20.1].map(count), [0, 0, 1, 1]);
            }
        }
    }
    for (percent, limit) in [(20.0, 8.0), (80.0, 32.0)] {
        let count = |w: f64| run(at_most(percent), neck(PadShapeKind::Rect, 0.0, 0.0, w)).len();
        assert_eq!([limit, limit + 0.1].map(count), [0, 1], "{percent}");
    }
}

#[test]
fn neck_down_checks_tracks_that_touch_a_smd_pad_and_names_one_per_pad() {
    let rule = RuleKind::SmdNeckDown { percent: 20.0 };
    let shape = || PadShape::rect(mil(100.0), mil(40.0));
    let smd = move |b: &mut BoardBuilder, n: NetId| {
        b.add_smd_pad(None, "1", at(0.0, 0.0), TOP, shape(), Some(n));
    };
    // two tracks that both break the rule: one message, the narrower track
    let v = run(rule.clone(), |b, n| {
        smd(b, n);
        b.add_track(TOP, at(0.0, 0.0), at(300.0, 0.0), mil(30.0), Some(n));
        b.add_track(TOP, at(0.0, 0.0), at(-300.0, 0.0), mil(15.0), Some(n));
    });
    assert_eq!(v.len(), 1);
    assert!(v[0].message.contains("37.5 % > 20.0 %"), "{}", v[0].message);
    // a track that only crosses the pad, and one that touches it with its round end only
    let crossing = |b: &mut BoardBuilder, n: NetId| {
        smd(b, n);
        b.add_track(TOP, at(0.0, -200.0), at(0.0, 200.0), mil(10.0), Some(n));
    };
    let end = |b: &mut BoardBuilder, n: NetId| {
        smd(b, n);
        b.add_track(TOP, at(54.0, 0.0), at(300.0, 0.0), mil(10.0), Some(n));
    };
    assert_eq!(run(rule.clone(), crossing).len(), 1);
    assert_eq!(run(rule.clone(), end).len(), 1);
    // arcs and through-hole pads are not checked
    let arc = |b: &mut BoardBuilder, n: NetId| {
        smd(b, n);
        let r = mil(200.0);
        b.add_arc(TOP, at(0.0, 200.0), r, 270.0, 0.0, mil(30.0), Some(n));
    };
    let hole = |b: &mut BoardBuilder, n: NetId| {
        let hole = Hole::round(mil(20.0), true);
        b.add_th_pad(None, "1", at(0.0, 0.0), shape(), hole, Some(n));
        b.add_track(TOP, at(0.0, 0.0), at(300.0, 0.0), mil(30.0), Some(n));
    };
    assert!(run(rule.clone(), arc).is_empty());
    assert!(run(rule, hole).is_empty());
}
