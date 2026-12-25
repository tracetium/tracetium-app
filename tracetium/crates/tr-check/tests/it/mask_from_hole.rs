//! Q-284 – the checks around a solder mask "From Hole Edge": what counts is the hole and the value, not the pad.
use crate::common;

use common::{empty_board, p, MM, UM};
use std::sync::atomic::AtomicBool;
use tr_check::dfm::{run, DfmCheck, Limit, Limits, Profile};
use tr_check::{run_batch, BatchOptions, ViolationKind};
use tr_model::{
    Board, BoardBuilder, Expansion, Hole, HoleKind, Layer, PadShape, RuleKind, RuleType, Scope,
    Side,
};

/// A 2 mm square pad with a 1 mm hole at (10, 10) mm and a 0.1 mm silk line `y` µm above its middle.
fn board(kind: HoleKind, value: i64, y: i64, exposed: bool) -> Board {
    let mut b = empty_board();
    let gap = RuleKind::SilkToSolderMask { gap: 2 * MM };
    let id = b.add_rule("R", 1, Scope::All, Scope::All, gap);
    if exposed {
        let on = ("CLEARANCETOEXPOSEDCOPPER".into(), "TRUE".into());
        b.rule_mut(id).unwrap().raw.push(on);
    }
    let hole = Hole {
        kind,
        ..Hole::round(MM, true)
    };
    let land = PadShape::rect(2 * MM, 2 * MM);
    let id = b.add_th_pad(None, "1", p(10_000, 10_000), land, hole, None);
    b.pad_mut(id).unwrap().solder_mask = Expansion::FromHole(value * UM);
    let (l, r) = (p(8_000, 10_000 + y), p(12_000, 10_000 + y));
    b.add_track(Layer::Overlay(Side::Top), l, r, 100 * UM, None);
    b.build()
}

/// Distance of the silk line in µm; `None` = nothing to measure to.
fn silk_of(b: &Board) -> Option<i64> {
    let o = BatchOptions {
        types: [RuleType::SilkToSolderMaskClearance].into(),
        polygon_necks: false,
        ..BatchOptions::default()
    };
    let r = run_batch(b, &o, &AtomicBool::new(false), &mut |_| {});
    let v = r.violations.first()?;
    assert_eq!(
        (r.violations.len(), v.detail),
        (1, ViolationKind::SilkToMask)
    );
    Some((v.actual.unwrap() + UM / 2) / UM)
}

fn silk(value: i64, y: i64, exposed: bool) -> i64 {
    silk_of(&board(HoleKind::Round, value, y, exposed)).unwrap()
}

/// [`board`] with a 2 mm via with a 1 mm hole in place of the pad.
fn via_board(value: i64, y: i64, exposed: bool) -> Board {
    let mut b = BoardBuilder::from_board(board(HoleKind::Round, 0, y, exposed));
    let pad = b.board().pads().iter().next().unwrap().id;
    b.remove(pad);
    let id = b.add_via(p(10_000, 10_000), 2 * MM, MM, None);
    b.via_mut(id).unwrap().solder_mask = Expansion::FromHole(value * UM);
    b.build()
}

#[test]
fn silk_is_measured_to_the_opening_around_the_hole() {
    // radius 0.6 mm, the silk edge 0.75 mm from the middle: over the pad, beside the opening
    assert_eq!(silk(100, 800, false), 150);
    // only the copper in the opening is exposed
    assert_eq!(silk(100, 800, true), 150);
    // radius 1.5 mm: the opening is larger than the pad, all of its copper is exposed
    assert_eq!(silk(1_000, 1_800, false), 250);
    assert_eq!(silk(1_000, 1_800, true), 750);
}

#[test]
fn a_via_opens_around_its_hole() {
    let silk = |value, y, exposed| silk_of(&via_board(value, y, exposed));
    assert_eq!(silk(100, 800, false), Some(150));
    assert_eq!(silk(100, 800, true), Some(150));
    // as wide as the via and wider: all of its copper is exposed
    assert_eq!(silk(500, 1_800, true), Some(750));
    assert_eq!(silk(1_000, 1_800, false), Some(250));
    assert_eq!(silk(1_000, 1_800, true), Some(750));
}

/// A value that takes away the whole hole leaves no opening, so nothing to measure to.
#[test]
fn a_closed_opening_is_none() {
    for value in [-500, -600] {
        for kind in [HoleKind::Round, HoleKind::Square] {
            assert_eq!(silk_of(&board(kind, value, 800, false)), None, "{kind:?}");
        }
        assert_eq!(silk_of(&via_board(value, 800, false)), None);
    }
    assert_eq!(silk(-490, 800, false), 740);
}

#[test]
fn a_negative_value_makes_a_square_opening_smaller() {
    // half of 1 mm less 0.2 mm; the silk edge is 0.75 mm from the middle
    let b = board(HoleKind::Square, -200, 800, false);
    assert_eq!(silk_of(&b), Some(450));
    // the same from the edge of the square pad of 2 mm: 1 mm less 0.2 mm, the silk edge at 1.25 mm
    let mut b = BoardBuilder::from_board(board(HoleKind::Round, 0, 1_300, false));
    let pad = b.board().pads().iter().next().unwrap().id;
    b.pad_mut(pad).unwrap().solder_mask = Expansion::Manual(-200 * UM);
    assert_eq!(silk_of(&b.build()), Some(450));
}

#[test]
fn the_opening_is_compared_with_the_pad() {
    let growth = |kind, value| {
        let b = board(kind, value, 5_000, false);
        let pad = b.pads().iter().next().unwrap();
        b.least_mask_growth(pad, Side::Top).unwrap() / UM
    };
    let slot = HoleKind::Slot {
        length: 2 * MM,
        rotation: 30.0,
    };
    assert_eq!(growth(HoleKind::Round, 100), -400);
    assert_eq!(growth(HoleKind::Square, 600), 100);
    // half a slot of 2 x 1 mm by 30 degrees is 0.933 x 0.75 mm
    assert_eq!(growth(slot, 300), 50);

    let limits = Limits {
        mask_expansion: Some(Limit {
            min: 0,
            recommended: None,
            unverified: false,
        }),
        ..Default::default()
    };
    let profile = Profile {
        id: "test".into(),
        name: "Test maker".into(),
        process: "standard 2-layer".into(),
        copper_layers: vec![2],
        thickness_mm: vec![1.6],
        verified: None,
        capability_page: None,
        note: String::new(),
        limits,
        user: false,
    };
    let found = |value| {
        let b = board(HoleKind::Round, value, 5_000, false);
        let r = run(&b, &profile, &AtomicBool::new(false), &mut |_| {});
        let r: Vec<String> = (r.findings.iter())
            .filter(|f| f.check == DfmCheck::MaskOpening)
            .map(|f| f.violation.message.clone())
            .collect();
        r
    };
    assert_eq!(found(100).len(), 2, "one on each side");
    assert!(found(100)[0].contains("grows the pad by -0.400 mm"));
    assert!(found(500).is_empty());
}
