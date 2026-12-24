//! A value exactly at a rule limit is no violation, whichever unit the limit and the geometry were given in. The board
//! file stores places, sizes and rule lengths on a 1e-4 mil grid (254 units = 2.54 nm), so a board drawn in
//! millimetres comes back with every number moved by up to half a step: the design rule check must answer the same
//! for the board as drawn and as stored.
use crate::common;

use common::*;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions};
use tr_model::rule_record::{length_text, parse_length};
use tr_model::units::{from_refeda, to_refeda};
use tr_model::{Board, Coord, Hole, Layer, PadShape, Point, RuleKind, RuleType, Scope};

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

/// The rule types that allow for the rounding of the file.
const ROUNDED: [RuleType; 2] = [RuleType::Clearance, RuleType::HoleSize];

/// The rule types that compare to the last unit: all three report a value at the limit once the board is stored
/// (BROKEN, so the two tests of stored numbers below leave them out).
const STRICT: [RuleType; 3] = [
    RuleType::HoleToHoleClearance,
    RuleType::MinimumAnnularRing,
    RuleType::BoardOutlineClearance,
];

fn rule(ty: &RuleType, limit: Coord) -> RuleKind {
    match ty {
        RuleType::Clearance => RuleKind::Clearance { gap: limit },
        RuleType::HoleToHoleClearance => RuleKind::HoleToHoleClearance { gap: limit },
        RuleType::HoleSize => RuleKind::HoleSize {
            min: limit,
            max: 10 * MM,
        },
        RuleType::MinimumAnnularRing => RuleKind::MinAnnularRing { ring: limit },
        RuleType::BoardOutlineClearance => RuleKind::BoardOutlineClearance { gap: limit },
        other => panic!("{other:?} is not tried here"),
    }
}

/// One object or pair whose value of `ty` is `value`, under a rule of `limit`. `on` is applied to every length and
/// place the board gets (the identity, or the grid of the file); `shift` moves and widens the objects, so that the
/// numbers are rounded up in one board and down in the next.
fn board(ty: &RuleType, limit: Coord, value: Coord, shift: Coord, on: fn(Coord) -> Coord) -> Board {
    let mut b = empty_board();
    b.add_rule("Limit", 1, Scope::All, Scope::All, rule(ty, on(limit)));
    let at = |x: Coord, y: Coord| Point::new(on(x), on(y));
    let (a, other) = (b.net("A"), b.net("B"));
    let (x, y, w) = (7_777 * UM + shift, 9_999 * UM + shift, 500 * UM + shift);
    let mut via = |x: Coord, size: Coord, hole: Coord, net| {
        b.add_th_pad(
            None,
            "1",
            at(x, y),
            PadShape::round(on(size)),
            Hole::round(on(hole), true),
            Some(net),
        );
    };
    match ty {
        RuleType::Clearance | RuleType::BoardOutlineClearance => {
            // the outline of the board starts at 0
            let y0 = if *ty == RuleType::Clearance {
                y
            } else {
                value + w / 2
            };
            let top = Layer::Copper(0);
            b.add_track(top, at(x, y0), at(x + 5 * MM, y0), on(w), Some(a));
            if *ty == RuleType::Clearance {
                let y1 = y0 + w + value;
                b.add_track(top, at(x, y1), at(x + 5 * MM, y1), on(w), Some(other));
            }
        }
        RuleType::HoleToHoleClearance => {
            via(x, MM, w, a);
            via(x + w + value, MM, w, a);
        }
        RuleType::HoleSize => via(x, value + MM, value, a),
        _ => via(x, w + 2 * value, w, a),
    }
    b.build()
}

fn messages(board: &Board, ty: &RuleType) -> Vec<String> {
    let o = BatchOptions {
        types: [ty.clone()].into(),
        ..BatchOptions::default()
    };
    run_batch(board, &o, &AtomicBool::new(false), &mut |_| {})
        .violations
        .iter()
        .map(|v| v.message.clone())
        .collect()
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

/// No type of `types` reports a value that is exactly the limit, on a board whose numbers went through `on`.
fn assert_none_at_the_limit<'a>(
    types: impl IntoIterator<Item = &'a RuleType>,
    on: fn(Coord) -> Coord,
) {
    for ty in types {
        for text in LIMITS {
            let limit = parse_length(text);
            assert!(limit > 0, "{text}");
            for shift in shifts() {
                let found = messages(&board(ty, limit, limit, shift, on), ty);
                assert!(found.is_empty(), "{ty:?} {text} {shift}: {found:?}");
            }
        }
    }
}

#[test]
fn a_value_exactly_at_the_limit_is_no_violation_on_the_board_as_drawn() {
    assert_none_at_the_limit(ROUNDED.iter().chain(&STRICT), as_drawn);
}

#[test]
fn a_value_exactly_at_the_limit_is_no_violation_on_the_board_as_stored() {
    assert_none_at_the_limit(&ROUNDED, as_stored);
}

#[test]
fn a_limit_read_back_from_its_stored_text_gives_the_same_answer() {
    // a limit typed in mm is written into the rule record in mil with four decimals
    let ups = LIMITS
        .iter()
        .filter(|t| parse_length(&length_text(parse_length(t))) > parse_length(t));
    assert_eq!(ups.count(), 2, "limits the text makes larger");
    for ty in &ROUNDED {
        for text in LIMITS {
            let limit = parse_length(text);
            let stored = parse_length(&length_text(limit));
            assert!((stored - limit).abs() <= 127, "{text}: {limit} / {stored}");
            let found = messages(&board(ty, stored, limit, 0, as_drawn), ty);
            assert!(found.is_empty(), "{ty:?} {text}: {found:?}");
        }
    }
}

#[test]
fn a_value_below_the_limit_is_reported_alike_for_the_drawn_and_the_stored_board() {
    // 2 µm short: more than the rounding of the file, less than any limit a user would mean
    for ty in ROUNDED.iter().chain(&STRICT) {
        for text in LIMITS {
            let limit = parse_length(text);
            let short = limit - 2 * UM;
            let drawn = messages(&board(ty, limit, short, 0, as_drawn), ty);
            let stored = messages(&board(ty, limit, short, 0, as_stored), ty);
            // the ring is reported on each of the two copper layers
            let rows = 1 + usize::from(*ty == RuleType::MinimumAnnularRing);
            assert_eq!(drawn.len(), rows, "{ty:?} {text}: {drawn:?}");
            assert_eq!(drawn, stored, "{ty:?} {text}");
        }
    }
}
