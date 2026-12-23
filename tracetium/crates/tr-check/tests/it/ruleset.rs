//! Rule resolution on the compiled rule set (spec Q-041 §3.3, §9).
use crate::common;

use common::*;
use tr_check::{BoardFacts, RuleSet};
use tr_model::{Hole, Layer, PadShape, Range3, RuleKind, RuleType, Scope};

fn width(um: i64) -> RuleKind {
    RuleKind::Width {
        width: Range3::fixed(um * UM),
    }
}
fn q(s: &str) -> Scope {
    Scope::Query(s.into())
}

#[test]
fn priority_order_first_matching_rule_wins_and_disabled_rules_are_passed() {
    let mut b = empty_board();
    let top = Layer::Copper(0);
    let (pwr, sig) = (b.net("VCC"), b.net("SIG"));
    b.add_net_class("Power", vec![pwr]);
    let narrow = b.add_rule(
        "W_power",
        1,
        Scope::NetClass("Power".into()),
        Scope::All,
        width(500),
    );
    let all = b.add_rule("W_all", 2, Scope::All, Scope::All, width(200));
    let t_pwr = b.add_track(top, p(1_000, 1_000), p(5_000, 1_000), 500 * UM, Some(pwr));
    let t_sig = b.add_track(top, p(1_000, 3_000), p(5_000, 3_000), 200 * UM, Some(sig));
    let board = b.board().clone();
    let f = BoardFacts::build(&board);
    let rs = RuleSet::compile(&f);
    let (ip, is) = (f.index_of(t_pwr).unwrap(), f.index_of(t_sig).unwrap());
    assert_eq!(rs.rule_for(&RuleType::Width, ip).rule.unwrap().id, narrow);
    assert_eq!(rs.rule_for(&RuleType::Width, is).rule.unwrap().id, all);
    assert!(rs.issues().is_empty());
    assert!(rs.shadowed().is_empty());
    // scope counts (Test Queries): the class scope selects the one power track
    let r = rs.rule(narrow).unwrap();
    assert_eq!((r.scope1.bits.count(), r.scope1.bits.unknown()), (1, 0));
    assert_eq!(rs.rule(all).unwrap().scope1.bits.count(), 2);
    // KB-0332: a disabled rule is passed over – the next rule applies
    b.rule_mut(narrow).unwrap().enabled = false;
    let board = b.board().clone();
    let f = BoardFacts::build(&board);
    let rs = RuleSet::compile(&f);
    assert_eq!(
        rs.rule_for(&RuleType::Width, f.index_of(t_pwr).unwrap())
            .rule
            .unwrap()
            .id,
        all
    );
    // no rule of a type: nothing applies
    assert!(rs.rule_for(&RuleType::Height, 0).rule.is_none());
}

#[test]
fn a_broad_rule_above_a_narrow_one_shadows_it() {
    // KB-0253: W_all (priority 1) takes every object of W_power (priority 2) – reported, not silent
    let mut b = empty_board();
    let pwr = b.net("VCC");
    let all = b.add_rule("W_all", 1, Scope::All, Scope::All, width(200));
    let narrow = b.add_rule(
        "W_power",
        2,
        Scope::Net("VCC".into()),
        Scope::All,
        width(500),
    );
    // a rule whose scope selects nothing is not "shadowed"
    b.add_rule(
        "W_none",
        3,
        Scope::Net("NOPE".into()),
        Scope::All,
        width(300),
    );
    b.add_track(
        Layer::Copper(0),
        p(1_000, 1_000),
        p(5_000, 1_000),
        500 * UM,
        Some(pwr),
    );
    let board = b.build();
    let f = BoardFacts::build(&board);
    let rs = RuleSet::compile(&f);
    assert_eq!(rs.shadowed(), vec![(narrow, all)]);
}

#[test]
fn pair_lookup_matches_in_either_order() {
    let mut b = empty_board();
    let top = Layer::Copper(0);
    let (hv, sig, gnd) = (b.net("HV"), b.net("SIG"), b.net("GND"));
    let hv_rule = b.add_rule(
        "HV_to_others",
        1,
        Scope::Net("HV".into()),
        Scope::All,
        RuleKind::Clearance { gap: 2000 * UM },
    );
    let base = b.add_rule(
        "Base",
        2,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 200 * UM },
    );
    let t_hv = b.add_track(top, p(1_000, 1_000), p(5_000, 1_000), 200 * UM, Some(hv));
    let t_sig = b.add_track(top, p(1_000, 3_000), p(5_000, 3_000), 200 * UM, Some(sig));
    let t_gnd = b.add_track(top, p(1_000, 5_000), p(5_000, 5_000), 200 * UM, Some(gnd));
    let board = b.build();
    let f = BoardFacts::build(&board);
    let rs = RuleSet::compile(&f);
    let i = |id: tr_model::ObjectId| f.index_of(id).unwrap();
    let ty = RuleType::Clearance;
    assert_eq!(
        rs.rule_for_pair(&ty, i(t_hv.into()), i(t_sig.into()))
            .rule
            .unwrap()
            .id,
        hv_rule
    );
    assert_eq!(
        rs.rule_for_pair(&ty, i(t_sig.into()), i(t_hv.into()))
            .rule
            .unwrap()
            .id,
        hv_rule
    );
    assert_eq!(
        rs.rule_for_pair(&ty, i(t_sig.into()), i(t_gnd.into()))
            .rule
            .unwrap()
            .id,
        base
    );
}

#[test]
fn a_scope_that_cannot_be_evaluated_is_skipped_and_counted_never_a_silent_false() {
    // KB-0028 / KB-0170: WithinRoom is in the catalogue but not evaluated in this version
    let mut b = empty_board();
    let n = b.net("A");
    let room = b.add_rule("W_room", 1, q("WithinRoom('R1')"), Scope::All, width(500));
    let all = b.add_rule("W_all", 2, Scope::All, Scope::All, width(200));
    let t = b.add_track(
        Layer::Copper(0),
        p(1_000, 1_000),
        p(5_000, 1_000),
        200 * UM,
        Some(n),
    );
    let board = b.build();
    let f = BoardFacts::build(&board);
    let rs = RuleSet::compile(&f);
    let l = rs.rule_for(&RuleType::Width, f.index_of(t).unwrap());
    assert_eq!((l.rule.unwrap().id, l.skipped), (all, 1));
    let s = &rs.rule(room).unwrap().scope1;
    assert_eq!((s.bits.count(), s.bits.unknown()), (0, 1));
    assert_eq!(rs.issues().len(), 1);
    assert_eq!(
        rs.issues()[0].message,
        "Rule \"W_room\", scope 1: not evaluated for 1 of 1 objects (WithinRoom('R1'))"
    );
}

#[test]
fn onlayer_and_existsonlayer_differ_for_through_hole_pads_and_vias() {
    // KB-0203: a multi-layer pad / via is OnLayer('Multi-Layer') only, but ExistsOnLayer every copper layer it spans
    let mut b = tr_model::Board::builder(4, 1600 * UM);
    let n = b.net("A");
    let on = b.add_rule(
        "on_top",
        1,
        q("OnLayer('Top Layer')"),
        Scope::All,
        width(100),
    );
    let ex = b.add_rule(
        "exists_top",
        2,
        q("ExistsOnLayer('Top Layer')"),
        Scope::All,
        width(100),
    );
    let multi = b.add_rule(
        "on_multi",
        3,
        q("OnLayer('Multi-Layer')"),
        Scope::All,
        width(100),
    );
    let pad = b.add_th_pad(
        None,
        "1",
        p(1_000, 1_000),
        PadShape::round(1500 * UM),
        Hole::round(800 * UM, true),
        Some(n),
    );
    let via = b.add_via(p(5_000, 1_000), 600 * UM, 300 * UM, Some(n));
    let buried = b.add_via_span(p(8_000, 1_000), 600 * UM, 300 * UM, 1, 2, Some(n));
    let track = b.add_track(
        Layer::Copper(0),
        p(1_000, 5_000),
        p(5_000, 5_000),
        200 * UM,
        Some(n),
    );
    let board = b.build();
    let f = BoardFacts::build(&board);
    let rs = RuleSet::compile(&f);
    assert!(rs.issues().is_empty(), "{:?}", rs.issues());
    let get = |rule, id: tr_model::ObjectId| {
        rs.rule(rule)
            .unwrap()
            .scope1
            .bits
            .get(f.index_of(id).unwrap())
    };
    for id in [pad.into(), via.into()] {
        assert_eq!(get(on, id), Some(false));
        assert_eq!(get(ex, id), Some(true));
        assert_eq!(get(multi, id), Some(true));
    }
    assert_eq!(get(ex, buried.into()), Some(false));
    assert_eq!(get(on, track.into()), Some(true));
    assert_eq!(get(ex, track.into()), Some(true));
    assert_eq!(get(multi, track.into()), Some(false));
}

#[test]
fn facts_cover_components_pads_and_polygons() {
    let board = common::zoo_board();
    let f = BoardFacts::build(&board);
    let mut b = tr_model::BoardBuilder::from_board(board.clone());
    let comp = b.add_rule("in_u1", 1, q("InComponent('U1')"), Scope::All, width(100));
    let pad = b.add_rule(
        "pad",
        2,
        q("IsPad and HasPad('U1-1')"),
        Scope::All,
        width(100),
    );
    let poly = b.add_rule(
        "poly",
        3,
        q("InNamedPolygon('NOT_POURED')"),
        Scope::All,
        width(100),
    );
    let fp = b.add_rule("fp", 4, q("HasFootprint('TALL')"), Scope::All, width(100));
    let pins = b.add_rule(
        "pins",
        5,
        q("(CompPinCount < 5) and IsComponent"),
        Scope::All,
        width(100),
    );
    let wide = b.add_rule(
        "wide",
        6,
        q("IsVia and (AsMM(ViaSize) > 1)"),
        Scope::All,
        width(100),
    );
    let board2 = b.build();
    let f2 = BoardFacts::build(&board2);
    assert_eq!(f.len(), f2.len());
    let rs = RuleSet::compile(&f2);
    let count = |id| rs.rule(id).unwrap().scope1.bits.count();
    assert_eq!(count(comp), 2, "the component and its pad");
    assert_eq!(count(pad), 1);
    assert_eq!(count(poly), 1);
    assert_eq!(count(fp), 2);
    assert_eq!(count(pins), 1);
    assert_eq!(count(wide), 1);
    assert!(rs
        .issues()
        .iter()
        .all(|i| i.kind != tr_check::ruleset::ScopeIssueKind::Syntax));
}
