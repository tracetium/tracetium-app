//! A violation message never prints `a < b` where both sides round to the same text:
//! the shown digits grow until the two values differ.
use crate::common;

use common::*;
use std::sync::atomic::AtomicBool;
use tr_check::dfm::{run as run_dfm, DfmCheck, Limit, Limits, Number, Profile};
use tr_check::{run_batch, BatchOptions, Severity, ViolationKind};
use tr_model::units::{mil, mm};
use tr_model::{
    BoardBuilder, Contour, Expansion, Hole, Layer, PadShape, PourSettings, Range3, Rect, RuleKind,
    RuleType, Scope, Shape, Side,
};

#[test]
fn a_violation_message_shows_enough_digits_that_the_two_sides_differ() {
    // a hole of 1.6 mm under a rule minimum of 63 mil (1.6002 mm): both values round
    // to "1.600 mm", so the message must not print "1.600 mm < 1.600 mm" but grow
    // the shown digits until the two sides differ.
    let mut b = empty_board();
    b.add_rule(
        "HoleSize",
        1,
        Scope::All,
        Scope::All,
        RuleKind::HoleSize {
            min: mil(63.0),
            max: mm(3.0),
        },
    );
    let net = b.net("A");
    b.add_via(p(5_000, 5_000), mm(2.0), mm(1.6), Some(net));
    let board = b.build();
    let o = BatchOptions {
        types: [RuleType::HoleSize].into(),
        ..BatchOptions::default()
    };
    let r = run_batch(&board, &o, &AtomicBool::new(false), &mut |_| {});
    let v = r
        .violations
        .iter()
        .find(|v| v.detail == ViolationKind::HoleSize)
        .expect("the hole below the rule minimum is a violation");
    // the two printed sides of `a < b`, whatever the message around them
    let (left, right) = v
        .message
        .split_once(" < ")
        .expect("the message compares the hole with the rule minimum");
    let shown_hole = left.rsplit(": ").next().unwrap_or(left).trim();
    let shown_limit = right.split(" at ").next().unwrap_or(right).trim();
    assert_ne!(
        shown_hole, shown_limit,
        "both sides of the comparison print the same text: {}",
        v.message
    );
}

#[test]
fn clearance_pair_messages_grow_decimals_when_sides_round_alike() {
    let mut b = empty_board();
    b.add_rule(
        "HoleToHole",
        1,
        Scope::All,
        Scope::All,
        RuleKind::HoleToHoleClearance {
            gap: 200 * UM + 20_000,
        },
    );
    b.add_rule(
        "Clearance",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 200 * UM },
    );
    let net_a = b.net("A");
    let net_b = b.net("B");
    // two vias with 0.400 mm holes and 0.600 mm centre spacing => 0.200 mm hole-to-hole gap
    b.add_via(p(5_000, 5_000), 500 * UM, 400 * UM, Some(net_a));
    b.add_via(p(5_600, 5_000), 500 * UM, 400 * UM, Some(net_b));
    let board = b.build();
    let o = BatchOptions {
        types: [RuleType::HoleToHoleClearance, RuleType::Clearance].into(),
        ..BatchOptions::default()
    };
    let r = run_batch(&board, &o, &AtomicBool::new(false), &mut |_| {});
    let h2h = r
        .violations
        .iter()
        .find(|v| v.detail == ViolationKind::HoleToHole)
        .expect("hole-to-hole clearance violation expected");
    assert!(
        h2h.message
            .starts_with("Hole To Hole Clearance: 0.2000 mm < 0.2002 mm"),
        "{}",
        h2h.message
    );
    let clr = r
        .violations
        .iter()
        .find(|v| v.detail == ViolationKind::Clearance)
        .expect("copper clearance violation expected");
    assert!(
        clr.message.starts_with("Clearance: 0.100 mm < 0.200 mm"),
        "{}",
        clr.message
    );
}

#[test]
fn width_violation_grows_decimals_when_width_and_limit_round_alike() {
    let mut b = empty_board();
    b.add_rule(
        "Width",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Width {
            width: Range3 {
                min: 200 * UM + 20_000,
                preferred: 250 * UM,
                max: 2 * MM,
            },
        },
    );
    let net = b.net("A");
    b.add_track(
        Layer::Copper(0),
        p(5_000, 5_000),
        p(10_000, 5_000),
        200 * UM,
        Some(net),
    );
    let board = b.build();
    let o = BatchOptions {
        types: [RuleType::Width].into(),
        ..BatchOptions::default()
    };
    let r = run_batch(&board, &o, &AtomicBool::new(false), &mut |_| {});
    let v = r
        .violations
        .iter()
        .find(|v| v.detail == ViolationKind::Width)
        .expect("width violation expected");
    assert!(
        v.message.starts_with("Width: 0.2000 mm < 0.2002 mm"),
        "{}",
        v.message
    );
}

#[test]
fn routing_via_style_violation_grows_decimals_when_sides_round_alike() {
    let mut b = empty_board();
    b.add_rule(
        "ViaStyle",
        1,
        Scope::All,
        Scope::All,
        RuleKind::ViaStyle {
            diameter: Range3 {
                min: 600 * UM + 20_000,
                preferred: 700 * UM,
                max: 1200 * UM,
            },
            hole: Range3 {
                min: 200 * UM,
                preferred: 300 * UM,
                max: 700 * UM,
            },
        },
    );
    let net = b.net("A");
    b.add_via(p(5_000, 5_000), 600 * UM, 300 * UM, Some(net));
    let board = b.build();
    let o = BatchOptions {
        types: [RuleType::RoutingVias].into(),
        ..BatchOptions::default()
    };
    let r = run_batch(&board, &o, &AtomicBool::new(false), &mut |_| {});
    let v = r
        .violations
        .iter()
        .find(|v| v.detail == ViolationKind::ViaStyle)
        .expect("via style violation expected");
    assert!(
        v.message
            .starts_with("Routing Via Style: diameter 0.6000 mm < 0.6002 mm"),
        "{}",
        v.message
    );
}

#[test]
fn height_violation_grows_decimals_when_height_and_limit_round_alike() {
    let mut b = empty_board();
    b.add_rule(
        "Height",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Height {
            height: Range3 {
                min: 0,
                preferred: 2 * MM,
                max: 5 * MM,
            },
        },
    );
    let c = b.add_component("U1", "QFN", p(10_000, 10_000), 0.0, tr_model::Side::Top);
    b.component_mut(c).expect("component exists").height = 5 * MM + 20_000;
    let board = b.build();
    let o = BatchOptions {
        types: [RuleType::Height].into(),
        ..BatchOptions::default()
    };
    let r = run_batch(&board, &o, &AtomicBool::new(false), &mut |_| {});
    let v = r
        .violations
        .iter()
        .find(|v| v.detail == ViolationKind::Height)
        .expect("height violation expected");
    assert!(
        v.message.starts_with("Height: 5.0002 mm > 5.0000 mm"),
        "{}",
        v.message
    );
}

#[test]
fn acute_angle_violation_grows_decimals_when_angle_and_limit_round_alike() {
    let mut b = empty_board();
    b.add_rule(
        "AcuteAngle",
        1,
        Scope::All,
        Scope::All,
        RuleKind::AcuteAngle {
            min_angle_deg: 90.0,
            tracks_only: true,
        },
    );
    let net = b.net("A");
    b.add_track(
        Layer::Copper(0),
        p(10_000, 10_000),
        p(20_000, 10_000),
        200 * UM,
        Some(net),
    );
    b.add_track(
        Layer::Copper(0),
        p(10_000, 10_000),
        p(10_007, 20_000),
        200 * UM,
        Some(net),
    );
    let board = b.build();
    let o = BatchOptions {
        types: [RuleType::AcuteAngle].into(),
        ..BatchOptions::default()
    };
    let r = run_batch(&board, &o, &AtomicBool::new(false), &mut |_| {});
    let v = r
        .violations
        .iter()
        .find(|v| v.detail == ViolationKind::AcuteAngle)
        .expect("acute angle violation expected");
    let (left, right) = v
        .message
        .split_once(" < ")
        .expect("acute angle message compares two sides");
    let shown_angle = left
        .rsplit(" at ")
        .next()
        .unwrap_or(left)
        .split('°')
        .next()
        .unwrap_or("")
        .trim();
    let shown_limit = right.split('°').next().unwrap_or("").trim();
    assert_ne!(shown_angle, shown_limit, "{}", v.message);
    assert_eq!(shown_limit, "90.00", "{}", v.message);
    assert_eq!(
        shown_angle.split_once('.').map(|(_, frac)| frac.len()),
        Some(2),
        "{}",
        v.message
    );
}

#[test]
fn smd_neck_down_violation_grows_decimals_when_share_and_limit_round_alike() {
    let mut b = empty_board();
    b.add_rule(
        "SmdNeckDown",
        1,
        Scope::All,
        Scope::All,
        RuleKind::SmdNeckDown { percent: 50.0 },
    );
    let net = b.net("A");
    b.add_smd_pad(
        None,
        "1",
        p(10_000, 10_000),
        Layer::Copper(0),
        PadShape::rect(1_000 * UM, 1_000 * UM),
        Some(net),
    );
    b.add_track(
        Layer::Copper(0),
        p(10_000, 10_000),
        p(15_000, 10_000),
        500 * UM + 20_000,
        Some(net),
    );
    let board = b.build();
    let o = BatchOptions {
        types: [RuleType::SmdNeckDown].into(),
        ..BatchOptions::default()
    };
    let r = run_batch(&board, &o, &AtomicBool::new(false), &mut |_| {});
    let v = r
        .violations
        .iter()
        .find(|v| v.detail == ViolationKind::SmdNeckDown)
        .expect("smd neck-down violation expected");
    assert!(v.message.contains("50.02 % > 50.00 %"), "{}", v.message);
}

#[test]
fn hole_size_percent_violation_grows_decimals_on_one_dp_collision() {
    let mut b = empty_board();
    b.add_rule(
        "HolePct",
        1,
        Scope::All,
        Scope::All,
        RuleKind::HoleSizePercent {
            min: 30.0,
            max: 45.0,
        },
    );
    let net = b.net("A");
    b.add_via(p(5_000, 5_000), 2_000 * UM, 900 * UM + 40_000, Some(net));
    let board = b.build();
    let o = BatchOptions {
        types: [RuleType::HoleSize].into(),
        ..BatchOptions::default()
    };
    let r = run_batch(&board, &o, &AtomicBool::new(false), &mut |_| {});
    let v = r
        .violations
        .iter()
        .find(|v| v.detail == ViolationKind::HoleSize)
        .expect("hole size percent violation expected");
    assert!(
        v.message.contains("45.02 % of the land 2.000 mm > 45 %"),
        "{}",
        v.message
    );
}

#[test]
fn aspect_ratio_violation_grows_decimals_on_one_dp_collision() {
    let mut b = empty_board();
    b.add_via(p(5_000, 5_000), 500 * UM, 159 * UM + 40_000, None);
    let board = b.build();
    let profile = Profile {
        id: "test".into(),
        name: "Test maker".into(),
        process: "standard 2-layer".into(),
        copper_layers: vec![2],
        thickness_mm: vec![1.6],
        verified: Some("2026-11-17".into()),
        capability_page: None,
        note: String::new(),
        limits: Limits {
            aspect_ratio: Some(Number {
                value: 10.0,
                unverified: false,
            }),
            ..Limits::default()
        },
        user: false,
    };
    let r = run_dfm(&board, &profile, &AtomicBool::new(false), &mut |_| {});
    let v = r
        .findings
        .iter()
        .find(|f| f.check == DfmCheck::AspectRatio)
        .map(|f| &f.violation)
        .expect("aspect ratio finding expected");
    assert!(
        v.message
            .contains("10.04 : 1 (1.600 mm board ÷ 0.159 mm hole) > 10 : 1"),
        "{}",
        v.message
    );
}

#[test]
fn dfm_finish_rewrites_recommended_to_minimum_with_distinct_decimals() {
    let mut b = empty_board();
    b.add_via(p(5_000, 5_000), mm(2.4), mm(1.6), None);
    let board = b.build();
    let profile = Profile {
        id: "test".into(),
        name: "Test maker".into(),
        process: "standard 2-layer".into(),
        copper_layers: vec![2],
        thickness_mm: vec![1.6],
        verified: Some("2026-11-17".into()),
        capability_page: None,
        note: String::new(),
        limits: Limits {
            drill: Some(Limit {
                min: mil(63.0),
                recommended: Some(mm(2.0)),
                unverified: false,
            }),
            ..Limits::default()
        },
        user: false,
    };
    let r = run_dfm(&board, &profile, &AtomicBool::new(false), &mut |_| {});
    let v = r
        .findings
        .iter()
        .find(|f| f.check == DfmCheck::Drill)
        .map(|f| &f.violation)
        .expect("drill finding expected");
    assert_eq!(v.severity, Severity::Error);
    assert_eq!(v.required, Some(mil(63.0)));
    assert!(
        v.message.starts_with("Drill size: 1.6000 mm < 1.6002 mm"),
        "{}",
        v.message
    );
}

#[test]
fn dfm_finish_rewrites_recommended_to_minimum_across_all_limit_backed_checks() {
    let top = Layer::Copper(0);
    let silk = Layer::Overlay(Side::Top);
    let band = |min_um: i64, rec_um: i64| {
        Some(Limit {
            min: min_um * UM,
            recommended: Some(rec_um * UM),
            unverified: false,
        })
    };
    let check_one = |b: &tr_model::Board,
                     limits: Limits,
                     check: DfmCheck,
                     expected_min_um: i64,
                     expected_pair: &str,
                     forbidden_rec: &str| {
        let profile = Profile {
            id: "test".into(),
            name: "Test maker".into(),
            process: "standard 2-layer".into(),
            copper_layers: vec![2],
            thickness_mm: vec![1.6],
            verified: Some("2026-11-17".into()),
            capability_page: None,
            note: String::new(),
            limits,
            user: false,
        };
        let r = run_dfm(b, &profile, &AtomicBool::new(false), &mut |_| {});
        let v = r
            .findings
            .iter()
            .filter(|f| f.check == check)
            .map(|f| &f.violation)
            .collect::<Vec<_>>();
        assert!(!v.is_empty(), "{check:?}: expected finding, got none");
        for item in v {
            assert_eq!(
                item.severity,
                Severity::Error,
                "{check:?}: {}",
                item.message
            );
            assert_eq!(
                item.required,
                Some(expected_min_um * UM),
                "{check:?}: {}",
                item.message
            );
            assert!(
                item.message.contains(expected_pair),
                "{check:?}: expected {expected_pair:?} in {}",
                item.message
            );
            assert!(
                !item.message.contains(forbidden_rec),
                "{check:?}: unexpected {forbidden_rec:?} in {}",
                item.message
            );
        }
    };

    // 1. TrackWidth: 0.100 mm < min 0.150 mm (rec 0.250 mm)
    let mut b = empty_board();
    b.add_track(top, p(5_000, 5_000), p(10_000, 5_000), 100 * UM, None);
    check_one(
        &b.build(),
        Limits {
            track_width: band(150, 250),
            ..Limits::default()
        },
        DfmCheck::TrackWidth,
        150,
        "0.100 mm < 0.150 mm",
        "< 0.250 mm",
    );

    // 2. Clearance: 0.100 mm < min 0.150 mm (rec 0.250 mm)
    let mut b = empty_board();
    let (na, nb) = (b.net("A"), b.net("B"));
    b.add_track(top, p(5_000, 5_000), p(10_000, 5_000), 200 * UM, Some(na));
    b.add_track(top, p(5_000, 5_300), p(10_000, 5_300), 200 * UM, Some(nb));
    check_one(
        &b.build(),
        Limits {
            clearance: band(150, 250),
            ..Limits::default()
        },
        DfmCheck::Clearance,
        150,
        "0.100 mm < 0.150 mm",
        "< 0.250 mm",
    );

    // 3a. AnnularRing (pad): 0.050 mm < min 0.130 mm (rec 0.250 mm)
    let mut b = empty_board();
    b.add_th_pad(
        None,
        "1",
        p(10_000, 10_000),
        PadShape::round(1_000 * UM),
        Hole::round(900 * UM, true),
        None,
    );
    check_one(
        &b.build(),
        Limits {
            annular_ring: band(130, 250),
            ..Limits::default()
        },
        DfmCheck::AnnularRing,
        130,
        "0.050 mm < 0.130 mm",
        "< 0.250 mm",
    );

    // 3b. AnnularRing (via): 0.100 mm < min 0.150 mm (rec 0.250 mm)
    let mut b = empty_board();
    b.add_via(p(10_000, 10_000), 500 * UM, 300 * UM, None);
    check_one(
        &b.build(),
        Limits {
            via_annular_ring: band(150, 250),
            ..Limits::default()
        },
        DfmCheck::AnnularRing,
        150,
        "0.100 mm < 0.150 mm",
        "< 0.250 mm",
    );

    // 4. Drill: 0.200 mm < min 0.300 mm (rec 0.450 mm)
    let mut b = empty_board();
    b.add_via(p(10_000, 10_000), 800 * UM, 200 * UM, None);
    check_one(
        &b.build(),
        Limits {
            drill: band(300, 450),
            ..Limits::default()
        },
        DfmCheck::Drill,
        300,
        "0.200 mm < 0.300 mm",
        "< 0.450 mm",
    );

    // 5. HoleToHole: 0.100 mm < min 0.250 mm (rec 0.350 mm)
    let mut b = empty_board();
    let na = b.net("A");
    b.add_via(p(10_000, 10_000), 600 * UM, 300 * UM, Some(na));
    b.add_via(p(10_400, 10_000), 600 * UM, 300 * UM, Some(na));
    check_one(
        &b.build(),
        Limits {
            hole_to_hole: band(250, 350),
            ..Limits::default()
        },
        DfmCheck::HoleToHole,
        250,
        "0.100 mm < 0.250 mm",
        "< 0.350 mm",
    );

    // 6. CopperToEdge: 0.100 mm < min 0.200 mm (rec 0.300 mm)
    let mut b = empty_board();
    b.add_track(top, p(25_000, 200), p(30_000, 200), 200 * UM, None);
    check_one(
        &b.build(),
        Limits {
            copper_to_edge: band(200, 300),
            ..Limits::default()
        },
        DfmCheck::CopperToEdge,
        200,
        "0.100 mm < 0.200 mm",
        "< 0.300 mm",
    );

    // 7. CopperSliver: 0.050 mm bridge < min 0.150 mm (rec 0.250 mm)
    let mut b = empty_board();
    let gnd = b.net("GND");
    let outline = Contour::rect(Rect::new(p(1_000, 1_000), p(30_000, 20_000)));
    let poly = b.add_polygon("GND_TOP", top, outline, Some(gnd), PourSettings::default());
    let bridge = Contour::from_points([
        p(1_000, 1_000),
        p(5_000, 1_000),
        p(5_000, 3_000),
        p(7_000, 3_000),
        p(7_000, 1_000),
        p(11_000, 1_000),
        p(11_000, 6_000),
        p(7_000, 6_000),
        p(7_000, 3_050),
        p(5_000, 3_050),
        p(5_000, 6_000),
        p(1_000, 6_000),
    ]);
    b.polygon_mut(poly).expect("polygon exists").fill = Some(vec![Shape::new(bridge)]);
    check_one(
        &b.build(),
        Limits {
            copper_sliver: band(150, 250),
            ..Limits::default()
        },
        DfmCheck::CopperSliver,
        150,
        "wide, minimum 0.150 mm",
        "minimum 0.250 mm",
    );

    // 8. MaskBridge: 0.150 mm web < min 0.200 mm (rec 0.300 mm), with object description holding "0.300 mm"
    let mut b = empty_board();
    b.add_rule(
        "Mask",
        1,
        Scope::All,
        Scope::All,
        RuleKind::SolderMaskExpansion { expansion: 50 * UM },
    );
    let (n_rec, n_other) = (b.net("0.300 mm"), b.net("B"));
    let one = b.add_smd_pad(
        None,
        "1",
        p(10_000, 10_000),
        top,
        PadShape::rect(MM, MM),
        Some(n_rec),
    );
    b.pad_mut(one).expect("pad exists").solder_mask = Expansion::FromRules;
    b.add_smd_pad(
        None,
        "2",
        p(11_250, 10_000),
        top,
        PadShape::rect(MM, MM),
        Some(n_other),
    );
    let mask_board = b.build();
    let mask_profile = Profile {
        id: "test".into(),
        name: "Test maker".into(),
        process: "standard 2-layer".into(),
        copper_layers: vec![2],
        thickness_mm: vec![1.6],
        verified: Some("2026-11-17".into()),
        capability_page: None,
        note: String::new(),
        limits: Limits {
            mask_bridge: band(200, 300),
            ..Limits::default()
        },
        user: false,
    };
    let mask_res = run_dfm(
        &mask_board,
        &mask_profile,
        &AtomicBool::new(false),
        &mut |_| {},
    );
    let mask_findings: Vec<_> = mask_res
        .findings
        .iter()
        .filter(|f| f.check == DfmCheck::MaskBridge)
        .map(|f| &f.violation)
        .collect();
    assert_eq!(mask_findings.len(), 1, "{:?}", mask_res.findings);
    let mv = mask_findings[0];
    assert_eq!(mv.severity, Severity::Error);
    assert_eq!(mv.required, Some(200 * UM));
    assert!(mv.message.contains("(0.300 mm)"), "{}", mv.message);
    assert!(mv.message.contains("0.150 mm < 0.200 mm"), "{}", mv.message);
    assert!(!mv.message.contains("< 0.300 mm"), "{}", mv.message);

    // 9. SilkOverPad: 0.100 mm < min 0.150 mm (rec 0.250 mm)
    let mut b = BoardBuilder::from_board(mask_board);
    b.add_track(silk, p(9_000, 10_700), p(11_000, 10_700), 100 * UM, None);
    check_one(
        &b.build(),
        Limits {
            silk_to_pad: band(150, 250),
            ..Limits::default()
        },
        DfmCheck::SilkOverPad,
        150,
        "0.100 mm < 0.150 mm",
        "< 0.250 mm",
    );
}
