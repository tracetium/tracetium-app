//! Net classes and board constraints of a project file against the other program's own design rule check
//! (R-kicad phase 8, read side). The reference numbers below were measured with its command-line tool 10.0.6, run
//! as a black box on these very files (`pcb drc --format json --severity-all`); the files are synthetic
//! (`fixtures/SOURCE.md`).
//!
//! The probe board holds six pairs of parallel tracks on the top layer, each pair with its own gap:
//! A1–D1 0.4 mm, B1–B2 0.25, D2–B3 0.25, no net–B4 0.25, no net–no net 0.25, B1–B5 0.55. Classes: Default 0.3 mm,
//! A 0.5 (net A1), B 0.2 (nets B*).
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions, ViolationKind};
use tr_io_kicad::pcb_read::read_pcb_bytes;
use tr_io_kicad::rules::{apply, read_project_rules};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/rules_probe")
        .join(name)
}

/// The net pairs our batch check reports as clearance violations (`-` = copper without a net).
fn clearance_pairs(project: &str) -> BTreeSet<String> {
    let file = read_pcb_bytes(
        "probe.kicad_pcb",
        std::fs::read(fixture("probe.kicad_pcb")).unwrap(),
    )
    .unwrap();
    let rules = read_project_rules(&std::fs::read_to_string(fixture(project)).unwrap()).unwrap();
    let (board, done) = apply(file.board, &rules);
    assert_eq!(
        done.classes,
        [
            ("Default".to_string(), 2),
            ("A".to_string(), 1),
            ("B".to_string(), 5)
        ]
    );
    let res = run_batch(
        &board,
        &BatchOptions::for_board(&board),
        &AtomicBool::new(false),
        &mut |_| {},
    );
    assert!(!res.cancelled);
    res.violations
        .iter()
        .filter(|v| v.detail == ViolationKind::Clearance)
        .map(|v| {
            let mut n: Vec<&str> = v.nets.iter().map(String::as_str).collect();
            n.sort_unstable();
            match n.len() {
                0 => "- -".to_string(),
                1 => format!("- {}", n[0]),
                _ => n.join(" "),
            }
        })
        .collect()
}

fn set(pairs: &[&str]) -> BTreeSet<String> {
    pairs.iter().map(|s| s.to_string()).collect()
}

/// Reference 10.0.6, board minimum 0.1 mm – 3 clearance violations: A1–D1 ("netclass 'A' clearance 0.5000 mm;
/// actual 0.4000 mm"), D2–B3 and no net–B4 (both "netclass 'Default' clearance 0.3000 mm; actual 0.2500 mm").
/// B1–B2 (two nets of class B, 0.2 mm) and the pair without nets are not reported.
#[test]
fn the_larger_class_clearance_counts_and_copper_without_a_net_is_default() {
    assert_eq!(
        clearance_pairs("min01.kicad_pro"),
        set(&["A1 D1", "B3 D2", "- B4"])
    );
}

/// Reference 10.0.6, board minimum 0.6 mm – 5 clearance violations ("board minimum clearance 0.6000 mm"): every
/// pair with at least one net, also B1–B5 at 0.55 mm. The pair without nets is still not reported.
#[test]
fn the_board_minimum_is_a_floor_under_every_class() {
    assert_eq!(
        clearance_pairs("min06.kicad_pro"),
        set(&["A1 D1", "B1 B2", "B3 D2", "- B4", "B1 B5"])
    );
}
