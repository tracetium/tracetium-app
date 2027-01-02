//! Rule fallback cases with gaps calculated directly from the synthetic geometry.
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions, OnlineState, ViolationKind};
use tr_model::{Board, Layer, NetScope, PadShape, Point, Rect, RuleKind, RuleType, Scope, Side};

const UM: i64 = tr_model::units::UNITS_PER_UM;

fn p(x_um: i64, y_um: i64) -> Point {
    Point::new(x_um * UM, y_um * UM)
}

#[test]
fn same_net_clearance_rule_does_not_hide_general_rule_for_keepouts() {
    let mut b = Board::builder(2, 1600 * UM);
    b.outline_rect(Rect::new(p(-50_000, -50_000), p(50_000, 50_000)));
    let a = b.net("A");
    b.add_track(
        Layer::Copper(0),
        p(10_000, 10_000),
        p(20_000, 10_000),
        200 * UM,
        Some(a),
    );
    let ko_id = b.add_track(
        Layer::Copper(0),
        p(10_000, 10_400),
        p(20_000, 10_400),
        200 * UM,
        None,
    );
    b.track_mut(ko_id).expect("ko track").flags.keepout = true;

    // The edges are 400 - 100 - 100 = 200 um apart.
    let same = b.add_rule(
        "Same net",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 50 * UM },
    );
    b.rule_mut(same).expect("same rule").net_scope = NetScope::SameNet;
    b.add_rule(
        "General",
        2,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 500 * UM },
    );
    let board = b.build();

    let gap = tr_geom::model::keepout_gap_for(
        &board,
        Some(a),
        Some("Track"),
        None,
        Layer::Copper(0),
        "Track",
        None,
    );
    let opts = BatchOptions {
        types: [RuleType::Clearance].into_iter().collect(),
        ..BatchOptions::default()
    };
    let res = run_batch(&board, &opts, &AtomicBool::new(false), &mut |_| {});
    let ko_viols: Vec<_> = res
        .violations
        .iter()
        .filter(|v| v.detail == ViolationKind::Keepout)
        .collect();

    assert_eq!(
        gap,
        500 * UM,
        "SameNet clearance rule hid General rule in keepout_gap_for"
    );
    assert_eq!(
        ko_viols.len(),
        1,
        "expected 1 keepout violation (200 um gap < 500 um)"
    );
}

#[test]
fn footprint_clearance_with_shared_designator_is_reported() {
    let mut b = Board::builder(2, 1600 * UM);
    b.outline_rect(Rect::new(p(-50_000, -50_000), p(50_000, 50_000)));
    let a = b.net("A");
    let net_b = b.net("B");
    // The pad/track gap is 700 - 400 - 100 = 200 um.
    let c1 = b.add_component("U?", "QFN", p(0, 0), 0.0, Side::Top);
    let c2 = b.add_component("U?", "SOT", p(30_000, 30_000), 0.0, Side::Top);
    let pad = b.add_smd_pad(
        Some(c1),
        "1",
        p(10_000, 10_000),
        Layer::Copper(0),
        PadShape::round(800 * UM),
        Some(a),
    );
    let track = b.add_track(
        Layer::Copper(0),
        p(10_700, 5_000),
        p(10_700, 15_000),
        200 * UM,
        Some(net_b),
    );

    let other_pad = b.add_smd_pad(
        Some(c2),
        "1",
        p(30000, 30000),
        Layer::Copper(0),
        PadShape::round(800 * UM),
        Some(a),
    );
    let other_track = b.add_track(
        Layer::Copper(0),
        p(30700, 25000),
        p(30700, 35000),
        200 * UM,
        Some(net_b),
    );

    b.add_rule(
        "QFN",
        1,
        Scope::Query("HasFootprint('QFN')".into()),
        Scope::All,
        RuleKind::Clearance { gap: 500 * UM },
    );
    b.add_rule(
        "General",
        2,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 100 * UM },
    );
    let board = b.build();

    assert_eq!(
        board.clearance_between(other_pad.into(), other_track.into(), Layer::Copper(0)),
        100 * UM
    );
    let model_gap = board.clearance_between(pad.into(), track.into(), Layer::Copper(0));
    let g = tr_geom::model::from_model(&board);
    let mc = tr_geom::model::ModelClearance::new(&board);
    let geom_viols = tr_geom::drc::check_board(&g, &mc);
    assert_eq!(geom_viols.len(), 1);
    assert_eq!(geom_viols[0].required, 500 * UM);
    assert_eq!(
        board.clearance_between(track.into(), pad.into(), Layer::Copper(0)),
        500 * UM
    );

    let types: std::collections::BTreeSet<_> = [RuleType::Clearance].into_iter().collect();
    let opts = BatchOptions {
        types: types.clone(),
        ..BatchOptions::default()
    };
    let batch = run_batch(&board, &opts, &AtomicBool::new(false), &mut |_| {});
    let batch_clr: Vec<_> = batch
        .violations
        .iter()
        .filter(|v| v.detail == ViolationKind::Clearance)
        .collect();
    let online_clr: Vec<_> = OnlineState::new(&board, &types)
        .violations()
        .into_iter()
        .filter(|v| v.detail == ViolationKind::Clearance)
        .collect();

    assert_eq!(
        model_gap,
        500 * UM,
        "board.clearance_between fell through on shared designator"
    );
    assert_eq!(batch_clr.len(), 1, "batch dropped clearance violation");
    assert_eq!(online_clr.len(), 1, "online dropped clearance violation");
}

#[test]
fn blind_via_fallback_violation_names_applied_rule() {
    let mut b = Board::builder(4, 1600 * UM);
    b.outline_rect(Rect::new(p(0, 0), p(50_000, 50_000)));
    let a = b.net("A");
    let net_b = b.net("B");
    // Ring = (800 - 400) / 2 = 200 um; track/via gap = 700 - 400 - 100 = 200 um.
    let _v1 = b.add_via_span(p(10_000, 10_000), 800 * UM, 400 * UM, 0, 3, Some(a));
    let _v_blind = b.add_via_span(p(40_000, 40_000), 1000 * UM, 200 * UM, 0, 1, Some(a));
    let _t1 = b.add_track(
        Layer::Copper(0),
        p(10_700, 5_000),
        p(10_700, 15_000),
        200 * UM,
        Some(net_b),
    );

    b.add_rule(
        "ViaTop",
        1,
        Scope::Query("IsVia And ExistsOnLayer('Top Layer')".into()),
        Scope::All,
        RuleKind::Clearance { gap: 50 * UM },
    );
    let clearance_rule = b.add_rule(
        "GeneralClr",
        2,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 500 * UM },
    );
    b.add_rule(
        "RingTop",
        1,
        Scope::Query("IsVia And ExistsOnLayer('Top Layer')".into()),
        Scope::All,
        RuleKind::MinAnnularRing { ring: 50 * UM },
    );
    let ring_rule = b.add_rule(
        "GeneralRing",
        2,
        Scope::All,
        Scope::All,
        RuleKind::MinAnnularRing { ring: 300 * UM },
    );
    let board = b.build();
    assert!(!board.vias_span_all());

    let types: std::collections::BTreeSet<_> = [RuleType::Clearance, RuleType::MinimumAnnularRing]
        .into_iter()
        .collect();
    let opts = BatchOptions {
        types: types.clone(),
        ..BatchOptions::default()
    };
    let batch = run_batch(&board, &opts, &AtomicBool::new(false), &mut |_| {});
    let online = OnlineState::new(&board, &types).violations();

    for violations in [&batch.violations, &online] {
        let clearance: Vec<_> = violations
            .iter()
            .filter(|v| v.detail == ViolationKind::Clearance)
            .collect();
        let rings: Vec<_> = violations
            .iter()
            .filter(|v| v.detail == ViolationKind::AnnularRing)
            .collect();
        assert_eq!(clearance.len(), 1, "expected clearance violation");
        assert_eq!(
            rings.len(),
            4,
            "expected one annular ring violation per layer"
        );
        for v in clearance {
            assert_eq!(v.required, Some(500 * UM));
            assert_eq!(v.actual, Some(200 * UM));
            assert_eq!(v.rule_name, "GeneralClr");
            assert_eq!(v.rule, Some(clearance_rule));
        }
        for v in rings {
            assert_eq!(v.required, Some(300 * UM));
            assert_eq!(v.actual, Some(200 * UM));
            assert_eq!(v.rule_name, "GeneralRing");
            assert_eq!(v.rule, Some(ring_rule));
        }
    }
}

fn assert_fallback_rule(
    board: &Board,
    ty: RuleType,
    detail: ViolationKind,
    count: usize,
    actual: i64,
    rule: tr_model::RuleId,
    name: &str,
) {
    let types = [ty].into_iter().collect();
    let opts = BatchOptions {
        types,
        ..BatchOptions::default()
    };
    let batch = run_batch(board, &opts, &AtomicBool::new(false), &mut |_| {});
    let online = OnlineState::new(board, &opts.types).violations();
    for (mode, violations) in [("batch", &batch.violations), ("online", &online)] {
        let rows: Vec<_> = violations.iter().filter(|v| v.detail == detail).collect();
        assert_eq!(rows.len(), count, "{mode}: {detail:?}");
        for v in rows {
            assert_eq!(v.actual, Some(actual * UM), "{mode}");
            assert_eq!(v.required, Some(500 * UM), "{mode}");
            assert_eq!(v.rule_name, name, "{mode}");
            assert_eq!(v.rule, Some(rule), "{mode}");
        }
    }
}

#[test]
fn blind_via_board_edge_fallback_names_applied_rule() {
    let mut b = Board::builder(4, 1600 * UM);
    b.outline_rect(Rect::new(p(0, 0), p(50_000, 50_000)));
    let net = b.net("A");
    // Outline gap = 600 - 800/2 = 200 um on each of the four copper layers.
    b.add_via_span(p(600, 10_000), 800 * UM, 400 * UM, 0, 3, Some(net));
    b.add_via_span(p(40_000, 40_000), 1000 * UM, 200 * UM, 0, 1, Some(net));
    b.add_rule(
        "EdgeTop",
        1,
        Scope::Query("IsVia And ExistsOnLayer('Top Layer')".into()),
        Scope::All,
        RuleKind::BoardOutlineClearance { gap: 50 * UM },
    );
    let rule = b.add_rule(
        "GeneralEdge",
        2,
        Scope::All,
        Scope::All,
        RuleKind::BoardOutlineClearance { gap: 500 * UM },
    );
    assert_fallback_rule(
        &b.build(),
        RuleType::BoardOutlineClearance,
        ViolationKind::BoardEdge,
        4,
        200,
        rule,
        "GeneralEdge",
    );
}

#[test]
fn blind_via_hole_to_hole_fallback_names_applied_rule() {
    let mut b = Board::builder(4, 1600 * UM);
    b.outline_rect(Rect::new(p(0, 0), p(50_000, 50_000)));
    let net = b.net("A");
    // Drill gap = 700 - 400/2 - 400/2 = 300 um, reported on the first shared layer.
    b.add_via_span(p(10_000, 10_000), 800 * UM, 400 * UM, 0, 3, Some(net));
    b.add_via_span(p(10_700, 10_000), 800 * UM, 400 * UM, 0, 3, Some(net));
    b.add_via_span(p(40_000, 40_000), 1000 * UM, 200 * UM, 0, 1, Some(net));
    b.add_rule(
        "HoleTop",
        1,
        Scope::Query("IsVia And ExistsOnLayer('Top Layer')".into()),
        Scope::All,
        RuleKind::HoleToHoleClearance { gap: 50 * UM },
    );
    let rule = b.add_rule(
        "GeneralHole",
        2,
        Scope::All,
        Scope::All,
        RuleKind::HoleToHoleClearance { gap: 500 * UM },
    );
    assert_fallback_rule(
        &b.build(),
        RuleType::HoleToHoleClearance,
        ViolationKind::HoleToHole,
        1,
        300,
        rule,
        "GeneralHole",
    );
}

#[test]
fn blind_via_keepout_fallback_names_applied_pair_rule() {
    let mut b = Board::builder(4, 1600 * UM);
    b.outline_rect(Rect::new(p(0, 0), p(50_000, 50_000)));
    let net = b.net("A");
    // Copper gap = 700 - 800/2 - 200/2 = 200 um on the keep-out track's layer.
    b.add_via_span(p(10_000, 10_000), 800 * UM, 400 * UM, 0, 3, Some(net));
    b.add_via_span(p(40_000, 40_000), 1000 * UM, 200 * UM, 0, 1, Some(net));
    let keepout = b.add_track(
        Layer::Copper(0),
        p(10_700, 5_000),
        p(10_700, 15_000),
        200 * UM,
        None,
    );
    b.track_mut(keepout).expect("keep-out track").flags.keepout = true;
    b.add_rule(
        "ViaTop",
        1,
        Scope::Query("IsVia And ExistsOnLayer('Top Layer')".into()),
        Scope::All,
        RuleKind::Clearance { gap: 50 * UM },
    );
    let same_net = b.add_rule(
        "SameNet",
        2,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 50 * UM },
    );
    b.rule_mut(same_net).expect("same-net rule").net_scope = NetScope::SameNet;
    let rule = b.add_rule(
        "ViaToTrack",
        3,
        Scope::Query("IsTrack".into()),
        Scope::Query("IsVia".into()),
        RuleKind::Clearance { gap: 500 * UM },
    );
    assert_fallback_rule(
        &b.build(),
        RuleType::Clearance,
        ViolationKind::Keepout,
        1,
        200,
        rule,
        "ViaToTrack",
    );
}

#[test]
fn mask_expansion_exists_on_layer_evaluates_for_through_vias() {
    let mut b = Board::builder(4, 1600 * UM);
    b.outline_rect(Rect::new(p(0, 0), p(50_000, 50_000)));
    let a = b.net("A");
    // Opening gap = 1500 - 400 - 400 - 2*300 = 100 um, below the 200 um sliver limit.
    let v1 = b.add_via_span(p(10_000, 10_000), 800 * UM, 400 * UM, 0, 3, Some(a));
    let _v2 = b.add_via_span(p(11_500, 10_000), 800 * UM, 400 * UM, 0, 3, Some(a));

    b.add_rule(
        "MaskBottom",
        1,
        Scope::Query("ExistsOnLayer('Bottom Layer')".into()),
        Scope::All,
        RuleKind::SolderMaskExpansion {
            expansion: 300 * UM,
        },
    );
    b.add_rule(
        "MaskDefault",
        2,
        Scope::All,
        Scope::All,
        RuleKind::SolderMaskExpansion { expansion: 50 * UM },
    );
    b.add_rule(
        "Sliver",
        1,
        Scope::All,
        Scope::All,
        RuleKind::MinSolderMaskSliver { width: 200 * UM },
    );
    let board = b.build();
    let via = board.via(v1).expect("v1");
    assert!(board.vias_span_all());
    let exp = board.via_mask_expansion_on(via, Side::Bottom);
    let opts = BatchOptions {
        types: [RuleType::MinimumSolderMaskSliver].into_iter().collect(),
        ..BatchOptions::default()
    };
    let batch = run_batch(&board, &opts, &AtomicBool::new(false), &mut |_| {});

    assert_eq!(
        exp,
        Some(300 * UM),
        "via_mask_expansion_on skipped ExistsOnLayer('Bottom Layer')"
    );
    assert!(batch.warnings.is_empty(), "{:?}", batch.warnings);
    let bottom: Vec<_> = batch
        .violations
        .iter()
        .filter(|v| v.layer == Some(Layer::SolderMask(Side::Bottom)))
        .collect();
    assert_eq!(
        bottom.len(),
        1,
        "expected bottom solder-mask sliver violation"
    );
    assert_eq!(bottom[0].actual, Some(100 * UM));
    assert_eq!(bottom[0].required, Some(200 * UM));
}

#[test]
fn mask_and_paste_layer_scopes_keep_the_requested_opening_side() {
    let mut b = Board::builder(4, 1600 * UM);
    let via = b.add_via_span(p(10000, 10000), 800 * UM, 400 * UM, 0, 3, None);
    let pad = b.add_smd_pad(
        None,
        "1",
        p(20000, 10000),
        Layer::Copper(0),
        PadShape::round(800 * UM),
        None,
    );
    b.add_rule(
        "Bottom mask",
        1,
        Scope::Layer(Layer::SolderMask(Side::Bottom)),
        Scope::All,
        RuleKind::SolderMaskExpansion {
            expansion: 300 * UM,
        },
    );
    b.add_rule(
        "Mask default",
        2,
        Scope::All,
        Scope::All,
        RuleKind::SolderMaskExpansion { expansion: 50 * UM },
    );
    b.add_rule(
        "Top paste",
        1,
        Scope::Layer(Layer::Copper(0)),
        Scope::All,
        RuleKind::PasteMaskExpansion {
            expansion: -20 * UM,
        },
    );
    let board = b.build();
    let via = board.via(via).expect("added via");
    let pad = board.pad(pad).expect("added pad");
    assert_eq!(
        board.via_mask_expansion_on(via, Side::Bottom),
        Some(300 * UM)
    );
    assert_eq!(board.via_mask_expansion_on(via, Side::Top), Some(50 * UM));
    assert_eq!(board.mask_expansion_on(pad, Side::Bottom), Some(300 * UM));
    assert_eq!(board.mask_expansion_on(pad, Side::Top), Some(50 * UM));
    assert_eq!(board.paste_expansion_on(pad, Side::Top), Some(-20 * UM));
    assert_eq!(board.paste_expansion_on(pad, Side::Bottom), Some(0));
}

#[test]
fn a_quoted_layer_function_name_does_not_change_mask_scope_semantics() {
    let mut b = Board::builder(4, 1600 * UM);
    let net = b.net("ExistsOnLayer");
    let via = b.add_via_span(p(10000, 10000), 800 * UM, 400 * UM, 0, 3, Some(net));
    b.add_rule(
        "Top mask",
        1,
        Scope::Query("InNet('ExistsOnLayer') And OnTopLayer".into()),
        Scope::All,
        RuleKind::SolderMaskExpansion {
            expansion: 300 * UM,
        },
    );
    b.add_rule(
        "Mask default",
        2,
        Scope::All,
        Scope::All,
        RuleKind::SolderMaskExpansion { expansion: 50 * UM },
    );
    let board = b.build();
    let via = board.via(via).expect("added via");
    assert_eq!(board.via_mask_expansion_on(via, Side::Top), Some(300 * UM));
    assert_eq!(
        board.via_mask_expansion_on(via, Side::Bottom),
        Some(50 * UM)
    );
}

#[test]
fn mask_layer_existence_uses_the_surface_mount_pads_own_copper_layer() {
    let mut b = Board::builder(4, 1600 * UM);
    let top = b.add_smd_pad(
        None,
        "1",
        p(10000, 10000),
        Layer::Copper(0),
        PadShape::round(800 * UM),
        None,
    );
    let bottom = b.add_smd_pad(
        None,
        "2",
        p(30000, 10000),
        Layer::Copper(3),
        PadShape::round(800 * UM),
        None,
    );
    let through = b.add_th_pad(
        None,
        "3",
        p(50000, 10000),
        PadShape::round(800 * UM),
        tr_model::Hole::round(400 * UM, true),
        None,
    );
    let bottom_rule = b.add_rule(
        "Bottom copper",
        1,
        Scope::Query("ExistsOnLayer('Bottom Layer')".into()),
        Scope::All,
        RuleKind::SolderMaskExpansion {
            expansion: 300 * UM,
        },
    );
    let default_rule = b.add_rule(
        "Mask default",
        2,
        Scope::All,
        Scope::All,
        RuleKind::SolderMaskExpansion { expansion: 50 * UM },
    );
    b.add_rule(
        "Bottom paste",
        1,
        Scope::Query("ExistsOnLayer('Bottom Layer')".into()),
        Scope::All,
        RuleKind::PasteMaskExpansion { expansion: 20 * UM },
    );
    let board = b.build();
    assert_eq!(
        board.mask_expansion_on(board.pad(top).expect("top pad"), Side::Top),
        Some(50 * UM)
    );
    assert_eq!(
        board.mask_expansion_on(board.pad(bottom).expect("bottom pad"), Side::Bottom),
        Some(300 * UM)
    );
    let top = board.pad(top).expect("top pad");
    let bottom = board.pad(bottom).expect("bottom pad");
    let through = board.pad(through).expect("through pad");
    assert_eq!(board.paste_expansion_on(top, Side::Top), Some(0));
    assert_eq!(
        board.paste_expansion_on(bottom, Side::Bottom),
        Some(20 * UM)
    );
    assert_eq!(board.mask_expansion_on(through, Side::Top), Some(300 * UM));
    assert_eq!(
        board.mask_expansion_on(through, Side::Bottom),
        Some(300 * UM)
    );
    assert_eq!(
        board.pad_mask_rule_on(top, Side::Top).map(|r| r.id),
        Some(default_rule)
    );
    assert_eq!(
        board.pad_mask_rule_on(bottom, Side::Bottom).map(|r| r.id),
        Some(bottom_rule)
    );
    assert_eq!(
        board.pad_mask_rule_on(through, Side::Top).map(|r| r.id),
        Some(bottom_rule)
    );
}
