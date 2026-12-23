//! An edited net-class value written back into the project file (R-kicad phase 8, write side) against the other
//! program's own design rule check. The file this test produces from `rules_probe/min01.kicad_pro` is committed as
//! `rules_probe/min01_b03.kicad_pro`; that very file was given to the command-line tool 10.0.6 as a black box
//! (`pcb drc --format json --severity-all` beside `probe.kicad_pcb`) and the numbers below are what it reported.
//!
//! The probe board: pairs of parallel tracks A1–D1 0.4 mm apart, B1–B2 0.25, D2–B3 0.25, no net–B4 0.25,
//! no net–no net 0.25, B1–B5 0.55. Classes before the edit: Default 0.3 mm, A 0.5, B 0.2.
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions, ViolationKind};
use tr_io_kicad::pcb_read::read_pcb_bytes;
use tr_io_kicad::rules::{apply, read_project_rules};
use tr_io_kicad::rules_write::{patch, plan};
use tr_model::{Board, BoardBuilder};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/rules_probe")
        .join(name)
}

fn probe(project_text: &str) -> Board {
    let file = read_pcb_bytes(
        "probe.kicad_pcb",
        std::fs::read(fixture("probe.kicad_pcb")).unwrap(),
    )
    .unwrap();
    apply(file.board, &read_project_rules(project_text).unwrap()).0
}

fn clearance_pairs(board: &Board) -> BTreeSet<String> {
    let res = run_batch(
        board,
        &BatchOptions::for_board(board),
        &AtomicBool::new(false),
        &mut |_| {},
    );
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

/// The clearance of class B set from 0.2 to 0.3 mm in the rule that shows it: ONE value span of the project file
/// changes, and the check reacts. Reference 10.0.6 on the written file: 4 clearance violations – the three of the
/// original file (A1–D1, D2–B3, no net–B4) and now B1–B2 ("netclass 'B' clearance 0.3000 mm; actual 0.2500 mm").
#[test]
fn one_class_value_is_one_span_and_the_check_reacts() {
    let text = std::fs::read_to_string(fixture("min01.kicad_pro")).unwrap();
    let before = probe(&text);
    let rule = before
        .rules()
        .iter()
        .find(|r| r.name == "Clearance_B")
        .unwrap()
        .id;
    let mut b = BoardBuilder::from_board(before.clone());
    assert!(b.set_rule_param(rule, "GAP", "0.3mm"));
    let after = b.build();
    let changes = plan(&read_project_rules(&text).unwrap(), &before, &after).unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].label(), "net class B clearance 0.2 → 0.3 mm");
    let out = patch(&text, &changes).unwrap();
    // one line differs, in one number
    let diff: Vec<(&str, &str)> = text
        .lines()
        .zip(out.lines())
        .filter(|(a, b)| a != b)
        .collect();
    assert_eq!(
        diff,
        [("        \"clearance\": 0.2,", "        \"clearance\": 0.3,")]
    );
    assert_eq!(text.len(), out.len());
    // the committed file is the one the other program measured
    let committed = std::fs::read_to_string(fixture("min01_b03.kicad_pro")).unwrap();
    assert_eq!(out.replace("\r\n", "\n"), committed.replace("\r\n", "\n"));
    // our check on the file as it is read again = the other program's four pairs
    let pairs: BTreeSet<String> = ["A1 D1", "B1 B2", "B3 D2", "- B4"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(clearance_pairs(&probe(&out)), pairs);
    // and the board edited in memory says the same before the save
    assert_eq!(clearance_pairs(&after), pairs);
}

/// A class without a clearance of its own uses the default class's (reference 10.0.6 on `min01.kicad_pro` with the
/// `clearance` line of class B taken out: 4 clearance violations, B1–B2 reported as "netclass 'Default' clearance
/// 0.3000 mm"). Giving such a class its own value inserts the key where the file's sorted keys put it: setting 0.2 mm
/// gives back `min01.kicad_pro` byte for byte.
#[test]
fn a_class_without_a_value_uses_the_default_and_gets_its_own_key_inserted() {
    // a Windows checkout may hold the fixture with CRLF line ends (core.autocrlf): compare in LF
    let full = std::fs::read_to_string(fixture("min01.kicad_pro"))
        .unwrap()
        .replace("\r\n", "\n");
    let line = "        \"clearance\": 0.2,\n";
    assert_eq!(full.matches(line).count(), 1);
    let text = full.replace(line, "");
    let before = probe(&text);
    let pairs: BTreeSet<String> = ["A1 D1", "B1 B2", "B3 D2", "- B4"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(clearance_pairs(&before), pairs);
    let rule = before
        .rules()
        .iter()
        .find(|r| r.name == "Clearance_B")
        .unwrap()
        .id;
    let mut b = BoardBuilder::from_board(before.clone());
    assert!(b.set_rule_param(rule, "GAP", "0.2mm"));
    let changes = plan(&read_project_rules(&text).unwrap(), &before, &b.build()).unwrap();
    assert_eq!(
        changes[0].label(),
        "net class B clearance no value → 0.2 mm"
    );
    assert_eq!(patch(&text, &changes).unwrap(), full);
}

/// The project file the application itself saved (installed-app script `kicad_rules`: class pwr clearance 0.3 → 0.7
/// mm and track width 0.5 → 0.7 mm in Design › Rules…, then File › Save) beside the sample board. Reference 10.0.6
/// on those two files: ONE clearance violation that the original project file does not give – "netclass 'pwr'
/// clearance 0.7000 mm; actual 0.6880 mm" between pad 1 [VIN] of R1 and the arc track of /VOUT (everything else is
/// unchanged: shorting_items 2, copper_edge_clearance 2, solder_mask_bridge 2, 4 unconnected).
#[test]
fn the_file_the_application_saved_gives_the_other_programs_new_violation() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/board7");
    let saved = std::fs::read_to_string(dir.join("saved_by_app.kicad_pro")).unwrap();
    let original = saved
        .replace("\"clearance\": 0.7,", "\"clearance\": 0.3,")
        .replace("\"track_width\": 0.7,", "\"track_width\": 0.5,");
    assert_ne!(saved, original);
    let board = |text: &str| {
        let file = read_pcb_bytes(
            "board.kicad_pcb",
            std::fs::read(dir.join("board.kicad_pcb")).unwrap(),
        )
        .unwrap();
        apply(file.board, &read_project_rules(text).unwrap()).0
    };
    let findings = |b: &Board| -> Vec<String> {
        let res = run_batch(
            b,
            &BatchOptions::for_board(b),
            &AtomicBool::new(false),
            &mut |_| {},
        );
        let mut v: Vec<String> = res
            .violations
            .iter()
            .filter(|v| v.detail == ViolationKind::Clearance)
            .map(|v| {
                let mut n: Vec<&str> = v.nets.iter().map(String::as_str).collect();
                n.sort_unstable();
                n.join(" ")
            })
            .collect();
        v.sort();
        v
    };
    let (before, after) = (findings(&board(&original)), findings(&board(&saved)));
    let mut new = after.clone();
    for f in &before {
        let i = new
            .iter()
            .position(|x| x == f)
            .expect("a finding went away");
        new.remove(i);
    }
    assert_eq!(new, ["/VOUT VIN"], "before {before:?} after {after:?}");
}
