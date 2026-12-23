//! The board constraints of a project file other than clearance, against the other program's own design rule check
//! (R-kicad phase 8). `fixtures/rules_probe2/` is a synthetic board seeded with one case per constraint; the
//! reference numbers were measured with the command-line tool 10.0.6 as a black box (`pcb drc --format json
//! --severity-all`): track_width 1 (W1, 0.1 mm under the minimum 0.2), via_diameter 1 (V1, 0.4 under 0.5),
//! drill_out_of_range 1 (V1, 0.2 under 0.3), annular_width 2 (V1 and V3, 0.1 under 0.15), hole_to_hole 1 (the two
//! vias of net H 0.55 mm apart: 0.15 between the holes, under 0.25), copper_edge_clearance 2 (track E1 0.3 mm and
//! via E2 0.15 mm from the outline, under 0.5), clearance 0.
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions};
use tr_io_kicad::pcb_read::read_pcb_bytes;
use tr_io_kicad::rules::{apply, read_project_rules};

#[test]
fn every_mapped_constraint_finds_what_the_other_program_finds() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/rules_probe2");
    let file = read_pcb_bytes(
        "probe.kicad_pcb",
        std::fs::read(dir.join("probe.kicad_pcb")).unwrap(),
    )
    .unwrap();
    let rules =
        read_project_rules(&std::fs::read_to_string(dir.join("probe.kicad_pro")).unwrap()).unwrap();
    let (board, _) = apply(file.board, &rules);
    let res = run_batch(
        &board,
        &BatchOptions::for_board(&board),
        &AtomicBool::new(false),
        &mut |_| {},
    );
    // what was found, per kind, as the objects named (a via that breaks a rule on both copper layers is listed
    // once per layer by our check and once by the other program: the objects are compared, not the lines)
    let mut got: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for v in &res.violations {
        got.entry(format!("{:?}", v.detail))
            .or_default()
            .insert(v.object_text.join(" / "));
    }
    let want: BTreeMap<String, BTreeSet<String>> = [
        ("Width", vec!["Track (W1)"]),
        ("ViaStyle", vec!["Via (V1)"]),
        ("HoleSize", vec!["Via (V1)"]),
        ("AnnularRing", vec!["Via (V1)", "Via (V3)"]),
        ("HoleToHole", vec!["Via (H) / Via (H)"]),
        (
            "BoardEdge",
            vec!["Track (E1) / Board outline", "Via (E2) / Board outline"],
        ),
        // the two close vias of net H are joined by nothing: the other program lists it under "unconnected" (2:
        // this pair and the far pair), ours as one net in pieces
        ("UnroutedNet", vec!["Via (H) / Via (H)"]),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.into_iter().map(str::to_string).collect()))
    .collect();
    assert_eq!(got, want);
}
