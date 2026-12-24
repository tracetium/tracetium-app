//! A value exactly at a rule limit is no violation, whichever unit the limit and the geometry were given in. The board
//! file stores places, sizes and rule lengths on a 1e-4 mil grid (254 units = 2.54 nm), so a board drawn in
//! millimetres comes back with every number moved by up to half a step. How far short of a limit a value may be before
//! it is reported is measured in RefEDA for five rules; gaps have room for the rounding, holes and rings have not.
use crate::common;

use common::*;
use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions, OnlineState, Violation};
use tr_model::rule_record::{length_text, parse_length};
use tr_model::units::{from_refeda, to_refeda};
use tr_model::{
    Board, BoardBuilder, Contour, Coord, Hole, Layer, PadShape, Point, Rect, RegionKind, RuleKind,
    RuleType, Scope, Shape,
};

/// The limits as a user types them: whole and odd values of both units. The grid of the file rounds 0.175 mm and
/// 0.7 mm up, the other millimetre values down.
const LIMITS: [&str; 14] = [
    "0.15mm",
    "0.175mm",
    "0.2mm",
    "0.254mm",
    "0.333mm",
    "0.5mm",
    "0.7mm",
    "1.6mm",
    "5mil",
    "6mil",
    "7.874mil",
    "10mil",
    "19.685mil",
    "63mil",
];

/// What is measured against the limit; every case has one lower limit.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Case {
    Clearance,
    KeepOut,
    HoleToHole,
    BoardOutline,
    HoleSize,
    Ring,
}

const CASES: [Case; 6] = [
    Case::Clearance,
    Case::KeepOut,
    Case::HoleToHole,
    Case::BoardOutline,
    Case::HoleSize,
    Case::Ring,
];

fn rule(case: Case, limit: Coord) -> (RuleType, RuleKind) {
    match case {
        Case::Clearance | Case::KeepOut => {
            (RuleType::Clearance, RuleKind::Clearance { gap: limit })
        }
        Case::HoleToHole => (
            RuleType::HoleToHoleClearance,
            RuleKind::HoleToHoleClearance { gap: limit },
        ),
        Case::BoardOutline => (
            RuleType::BoardOutlineClearance,
            RuleKind::BoardOutlineClearance { gap: limit },
        ),
        Case::HoleSize => (
            RuleType::HoleSize,
            RuleKind::HoleSize {
                min: limit,
                max: 10 * MM,
            },
        ),
        Case::Ring => (
            RuleType::MinimumAnnularRing,
            RuleKind::MinAnnularRing { ring: limit },
        ),
    }
}

/// One object or pair whose value of `case` is `value`, under a rule of `limit`. `on` is applied to every length and
/// place the board gets (the identity, or the grid of the file); `shift` moves and widens the objects, so that the
/// numbers are rounded up in one board and down in the next.
fn board(case: Case, limit: Coord, value: Coord, shift: Coord, on: fn(Coord) -> Coord) -> Board {
    let mut b = empty_board();
    b.add_rule("Limit", 1, Scope::All, Scope::All, rule(case, on(limit)).1);
    let at = |x: Coord, y: Coord| Point::new(on(x), on(y));
    let (a, other) = (b.net("A"), b.net("B"));
    let (x, y, w) = (7_777 * UM + shift, 9_999 * UM + shift, 500 * UM + shift);
    let hole = |b: &mut BoardBuilder, x: Coord, size: Coord, hole: Coord| {
        b.add_th_pad(
            None,
            "1",
            at(x, y),
            PadShape::round(on(size)),
            Hole::round(on(hole), true),
            Some(a),
        );
    };
    let top = Layer::Copper(0);
    let mut track = |y: Coord, net| {
        b.add_track(top, at(x, y), at(x + 5 * MM, y), on(w), Some(net));
    };
    match case {
        Case::Clearance => {
            track(y, a);
            track(y + w + value, other);
        }
        Case::KeepOut => {
            track(y, a);
            let low = y + w / 2 + value;
            let area = Contour::rect(Rect::new(at(x, low), at(x + MM, low + MM)));
            b.add_region(Layer::KeepOut, Shape::new(area), RegionKind::Copper, None);
        }
        // the outline of the board starts at 0
        Case::BoardOutline => track(value + w / 2, a),
        Case::HoleToHole => {
            hole(&mut b, x, MM, w);
            hole(&mut b, x + w + value, MM, w);
        }
        Case::HoleSize => hole(&mut b, x, value + MM, value),
        Case::Ring => hole(&mut b, x, w + 2 * value, w),
    }
    b.build()
}

/// The messages of the batch check; the check while editing must list the same.
fn messages(board: &Board, case: Case) -> Vec<String> {
    let types: BTreeSet<RuleType> = [rule(case, 0).0].into();
    let online = OnlineState::new(board, &types).violations();
    let o = BatchOptions {
        types,
        ..BatchOptions::default()
    };
    let batch = run_batch(board, &o, &AtomicBool::new(false), &mut |_| {}).violations;
    let texts = |v: &[Violation]| v.iter().map(|x| x.message.clone()).collect::<Vec<_>>();
    assert_eq!(texts(&online), texts(&batch), "{case:?}");
    texts(&batch)
}

/// 0, 7 … 133 µm: every one is rounded by another part of a step.
fn shifts() -> impl Iterator<Item = Coord> {
    (0..20).map(|i| i * 7 * UM)
}

fn as_drawn(v: Coord) -> Coord {
    v
}

fn as_stored(v: Coord) -> Coord {
    from_refeda(to_refeda(v))
}

/// By how many file units the value of the stored board is short of the stored limit – worked out here from the
/// numbers in the file alone (doubled, because a radius can be half a unit).
fn stored_short_x2(case: Case, limit: Coord, shift: Coord) -> i64 {
    let u = to_refeda;
    let (x, w) = (7_777 * UM + shift, 500 * UM + shift);
    match case {
        Case::HoleToHole => 2 * (u(limit) - (u(x + w + limit) - u(x) - u(w))),
        Case::Ring => 2 * u(limit) - (u(w + 2 * limit) - u(w)),
        other => panic!("{other:?} has a tolerance wider than the rounding"),
    }
}

#[test]
fn a_value_exactly_at_the_limit_is_no_violation_on_the_board_as_drawn() {
    for case in CASES {
        for text in LIMITS {
            let limit = parse_length(text);
            assert!(limit > 0, "{text}");
            for shift in shifts() {
                let found = messages(&board(case, limit, limit, shift, as_drawn), case);
                assert!(found.is_empty(), "{case:?} {text} {shift}: {found:?}");
            }
        }
    }
}

#[test]
fn a_value_exactly_at_the_limit_is_no_violation_on_the_board_as_stored() {
    let mut short = 0;
    for case in CASES {
        for text in LIMITS {
            let limit = parse_length(text);
            for shift in shifts() {
                let found = messages(&board(case, limit, limit, shift, as_stored), case);
                // holes and rings have no room for the rounding (measured): when the stored numbers ARE short by a
                // unit (a ring: by half a unit), RefEDA reports them and so do we
                let reported = match case {
                    Case::HoleToHole => stored_short_x2(case, limit, shift) >= 2,
                    Case::Ring => stored_short_x2(case, limit, shift) >= 1,
                    _ => false,
                };
                short += usize::from(reported);
                assert_eq!(
                    !found.is_empty(),
                    reported,
                    "{case:?} {text} {shift}: {found:?}"
                );
            }
        }
    }
    assert!(
        short > 0,
        "no stored hole or ring is short: the test shows nothing"
    );
}

/// The batch check of RefEDA 26.10.1 on synthetic boards, limits 10 mil and 0.175 mm (stored as 6.8898 mil): how many
/// file units short of the limit are still passed.
#[test]
fn the_check_reports_from_the_same_file_unit_on_as_measured() {
    for (case, passed) in [
        (Case::Clearance, 19),
        (Case::KeepOut, 19),
        (Case::BoardOutline, 20),
        (Case::HoleToHole, 0),
        (Case::Ring, 0),
    ] {
        for text in ["10mil", "6.8898mil"] {
            let limit = parse_length(text);
            let found = |units: i64| {
                let value = limit - from_refeda(units);
                messages(&board(case, limit, value, 0, as_drawn), case)
            };
            for units in [0, 1, 2, 4, 10, 19, 20, 21, 40, 200] {
                let what = format!("{case:?} {text} short by {units}: {:?}", found(units));
                assert_eq!(found(units).is_empty(), units <= passed, "{what}");
            }
        }
    }
}

#[test]
fn a_value_below_the_limit_is_reported_alike_for_the_drawn_and_the_stored_board() {
    // 2 µm short: more than the rounding of the file, less than any limit a user would mean
    for case in CASES {
        for text in LIMITS {
            let limit = parse_length(text);
            let short = limit - 2 * UM;
            let drawn = messages(&board(case, limit, short, 0, as_drawn), case);
            let stored = messages(&board(case, limit, short, 0, as_stored), case);
            // the ring is reported on each of the two copper layers
            let rows = 1 + usize::from(case == Case::Ring);
            assert_eq!(drawn.len(), rows, "{case:?} {text}: {drawn:?}");
            assert_eq!(drawn, stored, "{case:?} {text}");
        }
    }
}

/// A limit typed in mm is written into the rule record in mil with four decimals. Where that makes it larger, the value
/// drawn at the typed limit is short of it by less than half a unit: no violation for the rules with a slack.
#[test]
fn a_limit_read_back_from_its_stored_text_is_kept_by_the_value_it_was_typed_for() {
    let mut larger = 0;
    for text in LIMITS {
        let limit = parse_length(text);
        let stored = parse_length(&length_text(limit));
        assert!((stored - limit).abs() <= 127, "{text}: {limit} / {stored}");
        larger += usize::from(stored > limit);
        for case in CASES.into_iter().filter(|c| *c != Case::Ring) {
            let found = messages(&board(case, stored, limit, 0, as_drawn), case);
            assert!(found.is_empty(), "{case:?} {text}: {found:?}");
        }
    }
    assert_eq!(larger, 2, "limits the text makes larger");
}

/// Measured in RefEDA: an odd hole diameter makes the gap of two holes half a file unit short, which is passed.
#[test]
fn a_hole_gap_half_a_file_unit_short_is_no_violation() {
    let limit = parse_length("10mil");
    let size = parse_length("20mil");
    for (odd, rows) in [(0, 0), (1, 0), (2, 1)] {
        let mut b = empty_board();
        let (_, kind) = rule(Case::HoleToHole, limit);
        b.add_rule("Limit", 1, Scope::All, Scope::All, kind);
        let net = b.net("A");
        for (x, hole) in [(0, size), (size + limit, size + from_refeda(odd))] {
            b.add_via(Point::new(10 * MM + x, 10 * MM), 2 * size, hole, Some(net));
        }
        let found = messages(&b.build(), Case::HoleToHole);
        assert_eq!(found.len(), rows, "{odd}: {found:?}");
    }
}

/// Arcs are flattened with an error of up to 100 nm, more than the 50 nm the check allows: a round opening in copper
/// and a round board edge exactly at the limit must still pass, 2 µm short must not.
#[test]
fn flattened_arcs_at_the_limit_are_no_violation() {
    let limit = parse_length("0.2mm");
    let r = 9_876 * UM;
    // every 5 degrees: the neighbour stands at a vertex of the flattened circle or between two of them
    for deg in (0..360).step_by(5) {
        let dir = |c: Point, d: Coord| {
            let (sin, cos) = (deg as f64 + 0.7).to_radians().sin_cos();
            let along = |v: f64| (v * d as f64).round() as Coord;
            Point::new(c.x + along(cos), c.y + along(sin))
        };
        for (short, rows) in [(0, 0), (2 * UM, 1)] {
            let centre = Point::new(20 * MM, 20 * MM);
            // a via in the round opening of a pad with a free shape: the chords of the opening lie nearer to the via
            // than its arc (those of a round outside lie farther away, which never makes a violation)
            let mut b = empty_board();
            let (_, kind) = rule(Case::Clearance, limit);
            b.add_rule("Limit", 1, Scope::All, Scope::All, kind);
            let (a, other) = (b.net("A"), b.net("B"));
            let mut shape = Shape::new(Contour::circle(Point::ORIGIN, r + MM));
            shape.holes.push(Contour::circle(Point::ORIGIN, r));
            let pad = PadShape::Custom { shape };
            b.add_smd_pad(None, "1", centre, Layer::Copper(0), pad, Some(a));
            let at = dir(centre, r - limit - 300 * UM + short);
            b.add_via(at, 600 * UM, 300 * UM, Some(other));
            let found = messages(&b.build(), Case::Clearance);
            assert_eq!(found.len(), rows, "pad, {deg} degrees, {short}: {found:?}");
            // a via inside a round board
            let mut b = Board::builder(2, 1600 * UM);
            b.outline(Contour::circle(centre, 10 * MM));
            let (_, kind) = rule(Case::BoardOutline, limit);
            b.add_rule("Limit", 1, Scope::All, Scope::All, kind);
            let a = b.net("A");
            let at = dir(centre, 10 * MM - limit - 300 * UM + short);
            b.add_via(at, 600 * UM, 300 * UM, Some(a));
            let found = messages(&b.build(), Case::BoardOutline);
            assert_eq!(
                found.is_empty(),
                rows == 0,
                "edge, {deg} degrees, {short}: {found:?}"
            );
        }
    }
}
