//! The layer stack-up of a KiCad board in the window: the board uses the file's own thicknesses and dielectric values,
//! and Messages says once when the file has none.

use std::path::{Path, PathBuf};
use tr_model::StackEntry;
use tr_ui::TracetiumApp;

fn project(tag: &str, board: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("tr-ui-kicad-stackup-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../tr-io-kicad/tests/fixtures")
        .join(board);
    std::fs::copy(from, dir.join("demo.kicad_pcb")).unwrap();
    std::fs::write(
        dir.join("demo.kicad_pro"),
        "{\n  \"meta\": {\n    \"filename\": \"demo.kicad_pro\",\n    \"version\": 1\n  }\n}\n",
    )
    .unwrap();
    dir.join("demo.kicad_pro")
}

fn opened(tag: &str, board: &str) -> TracetiumApp {
    let mut app = TracetiumApp::new();
    app.open_project(&project(tag, board)).unwrap();
    app.open_document("demo.kicad_pcb");
    app.open_document("demo.kicad_pcb");
    app
}

fn stack_messages(app: &TracetiumApp) -> Vec<String> {
    app.messages
        .iter()
        .filter(|m| m.contains("stack-up"))
        .map(|m| m.to_string())
        .collect()
}

#[test]
fn a_board_without_a_stackup_says_once_that_defaults_are_used() {
    let app = opened("none", "board7/board.kicad_pcb");
    let said = stack_messages(&app);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].starts_with("[Warning] demo.kicad_pcb: ")
            && said[0].contains("no layer stack-up in the file, default thicknesses"),
        "{said:?}"
    );
}

/// Differential: what the job file and the Order PCB data say about the board, against the job file the tool makes
/// from the same board. The thickness is the one set in the file (1.6), not the sum of the layers (1.5518).
#[test]
fn manufacturing_data_state_the_thickness_set_in_the_file() {
    let tool: serde_json::Value = serde_json::from_str(include_str!(
        "../../../tr-io-kicad/tests/fixtures/stackup/job_stackup.json"
    ))
    .unwrap();
    let mut app = opened("job", "stackup/board.kicad_pcb");
    let p = app.project.as_mut().unwrap();
    let board = &p.load_board("demo.kicad_pcb").as_ref().unwrap().ed.board;
    let job = tr_out::gbrjob::gerber_job(board, &[], &Default::default());
    let ours: serde_json::Value = serde_json::from_slice(&job.bytes).unwrap();
    for key in ["BoardThickness", "LayerNumber"] {
        assert_eq!(
            ours["GeneralSpecs"][key].as_f64(),
            tool["GeneralSpecs"][key].as_f64(),
            "{key}"
        );
    }
    let order = tr_out::fab_package::board_parameters(board, &Default::default());
    assert_eq!(order.thickness, Some(tr_model::units::mm(1.6)));

    // a value that is not in the file is left out, not written as 1 and 0
    let layers = ours["MaterialStackup"].as_array().unwrap();
    let of = |name: &str| layers.iter().find(|l| l["Name"] == name).unwrap();
    let unset = of("dielectric 3 (1/2)");
    assert!(unset.get("DielectricConstant").is_none() && unset.get("LossTangent").is_none());
    let core = of("dielectric 2");
    assert_eq!(
        (
            core["DielectricConstant"].as_f64(),
            core["LossTangent"].as_f64()
        ),
        (Some(4.4), Some(0.02))
    );
}

#[test]
fn notes_about_the_stackup_are_no_lost_objects() {
    let mut app = opened("notes", "board7/board.kicad_pcb");
    let p = app.project.as_mut().unwrap();
    let stats = &p.load_board("demo.kicad_pcb").as_ref().unwrap().stats;
    assert_eq!((stats.skipped.len(), stats.notes.len()), (0, 1));
}

#[test]
fn the_stackup_of_the_file_reaches_the_board_and_only_missing_values_are_named() {
    let mut app = opened("file", "stackup/board.kicad_pcb");
    let said = stack_messages(&app);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].contains("dielectric 3 (1/2)") && !said[0].contains("default"),
        "{said:?}"
    );
    let p = app.project.as_mut().unwrap();
    let board = &p.load_board("demo.kicad_pcb").as_ref().unwrap().ed.board;
    let first = board.stackup().entries.iter().find_map(|e| match e {
        StackEntry::Dielectric { thickness, dk, .. } => Some((*thickness, *dk)),
        _ => None,
    });
    assert_eq!(first, Some((tr_model::units::mm(0.1164), 4.16)));
}
