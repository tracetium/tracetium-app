//! Q-284 – the checks around a solder mask "From Hole Edge": what counts is the hole and the value, not the pad.
use crate::common;

use common::{empty_board, p, MM, UM};
use std::sync::atomic::AtomicBool;
use tr_check::dfm::{run, DfmCheck, Limit, Limits, Profile};
use tr_check::{run_batch, BatchOptions, ViolationKind};
use tr_geom::dist::{core_of, CoreKind};
use tr_model::shape::{ArcEdge, Vertex};
use tr_model::{
    Board, BoardBuilder, Contour, Expansion, Hole, HoleKind, Layer, Pad, PadShape, PadShapeKind,
    Point, RuleKind, RuleType, Scope, Shape, Side,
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
    // a corner of the pad is 1.414 mm from the middle
    assert_eq!(growth(HoleKind::Round, 100), -814);
    // as wide as the pad: its sides are open, its corners are not
    assert_eq!(growth(HoleKind::Round, 500), -414);
    assert_eq!(growth(HoleKind::Round, 1_000), 85);
    // the opening of a square hole keeps its corners
    assert_eq!(growth(HoleKind::Square, 600), 100);
    // the corner (1, -1) mm is 1.366 mm from the middle line of the slot
    assert_eq!(growth(slot, 300), -566);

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
    assert!(found(100)[0].contains("grows the pad by -0.814 mm"));
    assert!(found(500)[0].contains("grows the pad by -0.414 mm"));
    assert!(found(1_000).is_empty());
}

/// Silk over a corner that the mask covers is measured to the opening, not to the copper under it.
#[test]
fn silk_over_a_covered_corner_is_not_on_exposed_copper() {
    let mut b = BoardBuilder::from_board(board(HoleKind::Round, 500, 5_000, true));
    let old = b.board().tracks().iter().next().unwrap().id;
    b.remove(old);
    let (l, r) = (p(10_900, 10_900), p(10_950, 10_900));
    b.add_track(Layer::Overlay(Side::Top), l, r, 100 * UM, None);
    let o = BatchOptions {
        types: [RuleType::SilkToSolderMaskClearance].into(),
        polygon_necks: false,
        ..BatchOptions::default()
    };
    let found = run_batch(&b.build(), &o, &AtomicBool::new(false), &mut |_| {}).violations;
    assert_eq!(found.len(), 1);
    // 0.9 mm in both directions is 1.2728 mm from the middle, less 1 mm of the opening and half the line
    let gap = found[0].actual.unwrap();
    assert!((gap - 222_792 * UM / 1_000).abs() <= UM, "{gap}");
}

/// How far `at` (mm from the pad centre, before its turn) is past the outline of the hole, counted here.
fn past(hole: &Hole, at: (f64, f64)) -> f64 {
    let mm = |v: i64| v as f64 / MM as f64;
    let (x, y) = (at.0 - mm(hole.offset.x), at.1 - mm(hole.offset.y));
    let r = mm(hole.diameter) / 2.0;
    match hole.kind {
        HoleKind::Round => x.hypot(y) - r,
        HoleKind::Square => x.abs().max(y.abs()) - r,
        HoleKind::Slot { length, rotation } => {
            // along and across the slot
            let (s, c) = rotation.to_radians().sin_cos();
            let (u, v) = ((x * c + y * s).abs(), y * c - x * s);
            (u - (mm(length) / 2.0 - r)).max(0.0).hypot(v) - r
        }
    }
}

/// Every shape of a pad with every hole against points all along the outline of the drawn pad.
#[test]
fn the_farthest_copper_decides_for_every_shape() {
    let simple = |kind, x: i64, y: i64, off: Point| PadShape::Simple {
        kind,
        size_x: x * UM,
        size_y: y * UM,
        offset: off,
    };
    let chamfered = |chamfer_pct, corners| PadShapeKind::Chamfered {
        chamfer_pct,
        corners,
    };
    let rounded = PadShapeKind::RoundedRect { radius_pct: 60 };
    let beside = p(150, -250);
    // a D: straight on the left, half a circle on the right
    let half = Some(ArcEdge {
        center: p(100, 0),
        ccw: true,
    });
    let d = Contour {
        vertices: vec![
            Vertex {
                p: p(100, -900),
                arc: half,
            },
            Vertex::line(p(100, 900)),
            Vertex::line(p(-700, 900)),
            Vertex::line(p(-700, -900)),
        ],
    };
    let custom = |outer| PadShape::Custom {
        shape: Shape {
            outer,
            holes: vec![],
        },
    };
    let shapes = [
        simple(PadShapeKind::Round, 2_000, 2_000, Point::ORIGIN),
        simple(PadShapeKind::Round, 3_000, 1_600, beside),
        simple(PadShapeKind::Rect, 2_400, 1_800, beside),
        simple(rounded, 2_400, 1_800, Point::ORIGIN),
        simple(PadShapeKind::Octagon, 2_000, 2_600, Point::ORIGIN),
        simple(chamfered(80, 0xF), 2_000, 2_600, Point::ORIGIN),
        simple(chamfered(80, 0b0001), 2_000, 2_600, beside),
        simple(chamfered(80, 0b1010), 2_600, 2_000, Point::ORIGIN),
        simple(chamfered(80, 0b1011), 2_600, 2_000, beside),
        custom(d),
        custom(Contour::circle(p(80, 60), 900 * UM)),
    ];
    let slot = |rotation| HoleKind::Slot {
        length: 1_500 * UM,
        rotation,
    };
    let kinds = [
        HoleKind::Round,
        HoleKind::Square,
        slot(0.0),
        slot(90.0),
        slot(30.0),
        slot(-65.0),
    ];
    for shape in &shapes {
        for kind in kinds {
            for offset in [Point::ORIGIN, p(200, 100)] {
                let mut b = BoardBuilder::from_board(board(kind, 400, 5_000, false));
                let id = b.board().pads().iter().next().unwrap().id;
                let hole = Hole {
                    kind,
                    offset,
                    ..Hole::round(800 * UM, true)
                };
                b.remove(id);
                let id = b.add_th_pad(None, "1", Point::ORIGIN, shape.clone(), hole, None);
                b.pad_mut(id).unwrap().solder_mask = Expansion::FromHole(400 * UM);
                b.pad_mut(id).unwrap().rotation = 25.0;
                let board = b.build();
                let pad: &Pad = board.pad(id).unwrap();
                let core = core_of(&tr_geom::model::pad_shape(shape, Point::ORIGIN, 0.0), 1);
                let mut most = f64::NEG_INFINITY;
                let points: Vec<Point> = match &core.kind {
                    CoreKind::Point(q) => vec![*q],
                    CoreKind::Seg(a, b) => vec![*a, *b],
                    CoreKind::Polyline(line) => line.clone(),
                    CoreKind::Arc(_) => unreachable!("no pad is an arc"),
                    CoreKind::Area(rings) => rings.concat(),
                };
                for q in points {
                    for step in 0..720 {
                        let (s, c) = (f64::from(step) / 2.0).to_radians().sin_cos();
                        let at = |v: i64, d: f64| (v as f64 + core.r * d) / MM as f64;
                        most = most.max(past(&hole, (at(q.x, c), at(q.y, s))));
                    }
                }
                let got = board.least_mask_growth(pad, Side::Top).unwrap() as f64 / MM as f64;
                let want = 0.4 - most;
                assert!(
                    (got - want).abs() < 2e-4,
                    "{shape:?} {hole:?}: {got} {want}"
                );
            }
        }
    }
}
