//! An object exactly at a rule limit is not a violation, and the design rule check
//! gives identical results for a board described in millimetres and in mil.

use crate::common::*;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions};
use tr_model::units::{mil, mm};
use tr_model::{Board, BoardBuilder, Coord, Layer, Point, RuleKind, RuleType, Scope};

/// Two parallel tracks of different nets whose copper is exactly `sep` apart, under a
/// clearance rule of `gap`.
fn board_at(gap: Coord, sep: Coord) -> Board {
    let mut b = empty_board();
    b.add_rule(
        "Clearance",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap },
    );
    let top = Layer::Copper(0);
    let (a, bn) = (b.net("A"), b.net("B"));
    let w = 200 * UM;
    let y0 = 10 * MM;
    let y1 = y0 + w + sep;
    b.add_track(
        top,
        Point::new(5 * MM, y0),
        Point::new(10 * MM, y0),
        w,
        Some(a),
    );
    b.add_track(
        top,
        Point::new(5 * MM, y1),
        Point::new(10 * MM, y1),
        w,
        Some(bn),
    );
    b.build()
}

fn clearance_messages(board: &Board) -> Vec<String> {
    let o = BatchOptions {
        types: [RuleType::Clearance].into(),
        ..BatchOptions::default()
    };
    run_batch(board, &o, &AtomicBool::new(false), &mut |_| {})
        .violations
        .iter()
        .map(|v| v.message.clone())
        .collect()
}

#[test]
fn an_object_exactly_at_the_rule_limit_is_not_a_violation() {
    // limits from mil and from mm, each converted mil <-> mm <-> internal units both
    // ways before use; two tracks whose copper is exactly that far apart are not a
    // clearance violation (the gap equals the rule, it is not short of it).
    let mut limits: Vec<Coord> = [5.0, 10.0, 63.0, 100.0, 200.0]
        .iter()
        .map(|&m| mil(m))
        .collect();
    limits.extend([0.254, 0.5, 1.27, 1.6, 2.54].iter().map(|&m| mm(m)));
    for gap in limits {
        let messages = clearance_messages(&board_at(gap, gap));
        assert!(
            messages.is_empty(),
            "gap {gap}: two tracks exactly at the limit must not be a violation, got {messages:?}"
        );
    }
}

#[test]
fn drc_on_a_board_saved_in_mm_and_reopened_gives_identical_results() {
    // tracks placed exactly at a clearance limit given in millimetres (values that are not
    // whole steps of the board file's 1e-4 mil grid), saved to a board file and reopened
    // (the file stores mil): the design rule check gives the same result as before saving.
    let dir = std::env::temp_dir().join(format!("tr_drc_mm_rt_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Board.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    let template = std::fs::read(&path).unwrap();
    let (sample, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    let o = BatchOptions {
        types: [RuleType::Clearance].into(),
        ..BatchOptions::default()
    };
    let messages = |board: &Board| -> Vec<String> {
        let mut m: Vec<String> = run_batch(board, &o, &AtomicBool::new(false), &mut |_| {})
            .violations
            .iter()
            .map(|v| v.message.clone())
            .collect();
        m.sort();
        m
    };
    let top = Layer::Copper(0);
    for gap_mm in [0.1, 0.15, 0.2, 0.3, 0.33, 0.45] {
        let gap = mm(gap_mm);
        let mut b = BoardBuilder::from_board(sample.clone());
        b.add_rule(
            "ClearanceAtLimitMm",
            1,
            Scope::All,
            Scope::All,
            RuleKind::Clearance { gap },
        );
        let (na, nb) = (b.net("LimitA"), b.net("LimitB"));
        let w = mm(0.25);
        let y0 = mm(40.0);
        let y1 = y0 + w + gap;
        b.add_track(
            top,
            Point::new(mm(50.0), y0),
            Point::new(mm(60.0), y0),
            w,
            Some(na),
        );
        b.add_track(
            top,
            Point::new(mm(50.0), y1),
            Point::new(mm(60.0), y1),
            w,
            Some(nb),
        );
        let edited = b.build();
        let before = messages(&edited);
        tr_io_refeda::pcbwrite::write_pcbdoc(&edited, &template, &path)
            .expect("a board with millimetre coordinates saves");
        let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
        assert!(
            back.rules().iter().any(|r| r.name == "ClearanceAtLimitMm"),
            "gap {gap_mm} mm: the rule is kept on save"
        );
        assert_eq!(
            messages(&back),
            before,
            "gap {gap_mm} mm: DRC after save -> reopen differs from before saving"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_value_below_the_rule_limit_is_a_violation() {
    // the companion case to the exact limit: a gap one step below the rule is reported,
    // so the exact-limit test above is not vacuous.
    let messages = clearance_messages(&board_at(mm(0.5), mm(0.3)));
    assert!(
        messages.iter().any(|m| m.starts_with("Clearance:")),
        "{messages:?}"
    );
    assert!(clearance_messages(&board_at(mm(0.5), mm(0.5))).is_empty());
}

/// Q-281: the test above keeps the 10 mil rule of the sample board, which may be the one that applies. Here the
/// millimetre rule is the only clearance rule, so a changed gap after reopening shows: at the limit there is no
/// violation, 2 um below it there is one, before and after.
#[test]
fn the_millimetre_rule_alone_decides_before_and_after_saving() {
    let dir = std::env::temp_dir().join(format!("tr_drc_mm_only_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Board.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    let template = std::fs::read(&path).unwrap();
    let (sample, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    // the two tracks lie at 40 mm; whatever else the sample holds is not looked at
    let messages = |board: &Board| -> Vec<String> {
        let o = BatchOptions {
            types: [RuleType::Clearance].into(),
            ..BatchOptions::default()
        };
        run_batch(board, &o, &AtomicBool::new(false), &mut |_| {})
            .violations
            .iter()
            .map(|v| v.message.clone())
            .filter(|m| m.contains("LimitA") || m.contains("LimitB"))
            .collect()
    };
    for gap_mm in [0.1, 0.15, 0.2, 0.3, 0.33, 0.45] {
        for below in [0, 2 * UM] {
            let gap = mm(gap_mm);
            let mut b = BoardBuilder::from_board(sample.clone());
            for r in sample.rules().iter().map(|r| (r.id, r.rule_type())) {
                if r.1 == RuleType::Clearance {
                    b.remove_rule(r.0);
                }
            }
            b.add_rule(
                "OnlyMm",
                1,
                Scope::All,
                Scope::All,
                RuleKind::Clearance { gap },
            );
            let (na, nb) = (b.net("LimitA"), b.net("LimitB"));
            let w = mm(0.25);
            for (y, net) in [(mm(40.0), na), (mm(40.0) + w + gap - below, nb)] {
                b.add_track(
                    Layer::Copper(0),
                    Point::new(mm(50.0), y),
                    Point::new(mm(60.0), y),
                    w,
                    Some(net),
                );
            }
            let edited = b.build();
            let before = messages(&edited);
            assert_eq!(
                before.len(),
                usize::from(below > 0),
                "{gap_mm} mm: {before:?}"
            );
            tr_io_refeda::pcbwrite::write_pcbdoc(&edited, &template, &path).unwrap();
            let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
            let gaps: Vec<Coord> = back
                .rules()
                .iter()
                .filter_map(|r| match r.kind {
                    RuleKind::Clearance { gap } => Some(gap),
                    _ => None,
                })
                .collect();
            assert_eq!(gaps.len(), 1);
            assert!((gaps[0] - gap).abs() <= 127, "{gap_mm} mm: {}", gaps[0]);
            assert_eq!(messages(&back), before, "{gap_mm} mm, {below} below");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
