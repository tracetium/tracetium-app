//! QUEUE Q-074 (Q-041 leftovers): the report options "Report Drilled SMT Pads" and "Report Multilayer Pads with 0
//! size Hole" list their pads only when switched on (from the board's Design Rule Checker options or the batch
//! options), and a Hole Size rule given in percent is checked against the pad's smaller land size.
use crate::common;

use common::*;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions, ViolationKind};
use tr_model::{Board, BoardBuilder, Hole, Layer, PadShape, RuleKind, RuleType, Scope};

const TOP: Layer = Layer::Copper(0);

/// SMD pad S1 without a hole, S2 with a 0.3 mm hole; through pad T1 with a 0.8 mm hole on a 1.6 mm land, T2 with a
/// 0 size hole.
fn board() -> BoardBuilder {
    let mut b = empty_board();
    b.add_smd_pad(
        None,
        "S1",
        p(2_000, 2_000),
        TOP,
        PadShape::rect(MM, MM),
        None,
    );
    let s2 = b.add_smd_pad(
        None,
        "S2",
        p(5_000, 2_000),
        TOP,
        PadShape::rect(MM, MM),
        None,
    );
    b.add_th_pad(
        None,
        "T1",
        p(8_000, 2_000),
        PadShape::round(1_600 * UM),
        Hole::round(800 * UM, true),
        None,
    );
    b.add_th_pad(
        None,
        "T2",
        p(11_000, 2_000),
        PadShape::round(1_600 * UM),
        Hole::round(0, true),
        None,
    );
    let mut like = b.clone().build().pad(s2).cloned().unwrap();
    like.hole = Some(Hole::round(300 * UM, true));
    b.add_pad_like(&like, p(14_000, 2_000), "S3");
    b
}

fn run(b: &Board, o: BatchOptions) -> tr_check::BatchResult {
    run_batch(b, &o, &AtomicBool::new(false), &mut |_| {})
}

#[test]
fn drilled_smt_and_zero_hole_pads_are_listed_when_asked() {
    let b = board().build();
    let base = BatchOptions {
        types: Default::default(),
        polygon_necks: false,
        ..BatchOptions::default()
    };
    // off (the default): nothing
    let r = run(&b, base.clone());
    assert!(r.violations.iter().all(|v| !matches!(
        v.detail,
        ViolationKind::DrilledSmtPad | ViolationKind::ZeroHolePad
    )));
    let r = run(
        &b,
        BatchOptions {
            drilled_smt_pads: true,
            zero_hole_pads: true,
            ..base
        },
    );
    let drilled: Vec<&str> = r
        .violations
        .iter()
        .filter(|v| v.detail == ViolationKind::DrilledSmtPad)
        .map(|v| v.message.as_str())
        .collect();
    let zero: Vec<&str> = r
        .violations
        .iter()
        .filter(|v| v.detail == ViolationKind::ZeroHolePad)
        .map(|v| v.message.as_str())
        .collect();
    assert_eq!(drilled.len(), 1, "{drilled:?}");
    assert!(
        drilled[0].starts_with("Drilled SMT pad: ") && drilled[0].contains("0.3"),
        "{}",
        drilled[0]
    );
    assert_eq!(zero.len(), 1, "{zero:?}");
    assert!(zero[0].starts_with("Multilayer pad with 0 size hole: "));
    // counted as report options, not as a rule type
    let opt: std::collections::BTreeMap<_, _> = r.report_options.iter().cloned().collect();
    assert_eq!(opt.get("Drilled SMT pad"), Some(&1));
    assert_eq!(opt.get("Multilayer pad with 0 size hole"), Some(&1));
}

#[test]
fn the_board_options_switch_the_pad_reports_on() {
    let b = board().build();
    // an options record as a board file carries it (key set of the corpus' record; one key is enough here)
    let mut o = tr_model::DrcOptions::from_record(vec![("MAXVIOLATIONCOUNT".into(), "500".into())]);
    assert!(o.set_flag(tr_model::DrcFlag::ReportDrilledSmtPads, true));
    o.set_flag(tr_model::DrcFlag::ReportZeroHoleMultilayerPads, false);
    let mut bb = BoardBuilder::from_board(b);
    bb.set_drc_options(o);
    let b = bb.build();
    let bo = BatchOptions::for_board(&b);
    assert!(bo.drilled_smt_pads && !bo.zero_hole_pads);
    let r = run(
        &b,
        BatchOptions {
            types: Default::default(),
            ..bo
        },
    );
    assert_eq!(
        r.violations
            .iter()
            .filter(|v| v.detail == ViolationKind::DrilledSmtPad)
            .count(),
        1
    );
    assert!(r
        .violations
        .iter()
        .all(|v| v.detail != ViolationKind::ZeroHolePad));
}

#[test]
fn hole_size_in_percent_of_the_land() {
    // 30 … 45 % of the land: T1 = 0.8 / 1.6 = 50 % (too large), S3 (0.3 / 1 mm = 30 %) inside, T2 has no hole
    let mut b = board();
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
    let b = b.build();
    let r = run(
        &b,
        BatchOptions {
            types: [RuleType::HoleSize].into(),
            polygon_necks: false,
            ..BatchOptions::default()
        },
    );
    let rows: Vec<&str> = r
        .violations
        .iter()
        .filter(|v| v.detail == ViolationKind::HoleSize)
        .map(|v| v.message.as_str())
        .collect();
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(
        rows[0].contains("50.0 % of the land") && rows[0].contains("> 45 %"),
        "{}",
        rows[0]
    );
    assert!(r
        .warnings
        .iter()
        .any(|w| w.contains("\"HolePct\"") && w.contains("UNVERIFIED")));
}
