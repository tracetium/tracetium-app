//! Which CSV files carry the UTF-8 mark: those a person opens in a spreadsheet, never a file for production.
use std::path::{Path, PathBuf};

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_ui::{OutputKind, TracetiumApp};

use crate::ui::synthetic_project;

const PCB: &str = "Demo.PcbDoc";
const MARK: &[u8] = &[0xEF, 0xBB, 0xBF];

/// Every CSV file below `dir`: its path in `dir` and whether it starts with the mark.
fn csv_files(dir: &Path) -> Vec<(PathBuf, bool)> {
    let mut found = Vec::new();
    let mut open = vec![dir.to_path_buf()];
    while let Some(d) = open.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let path = e.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else if path.extension().is_some_and(|x| x == "csv") {
                let marked = std::fs::read(&path).unwrap().starts_with(MARK);
                found.push((path.strip_prefix(dir).unwrap().to_path_buf(), marked));
            }
        }
    }
    found.sort();
    found
}

fn opened(prj: &Path) -> TracetiumApp {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    app.open_document(PCB);
    app
}

#[test]
fn the_bill_of_materials_of_the_reports_menu_has_the_mark() {
    let prj = synthetic_project();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), opened(&prj));
    h.run();
    for item in ["Bill of Materials – All Variants", "Bill of Materials"] {
        h.get_by_label("Reports").click();
        h.run();
        h.get_by_label(item).click();
        h.run();
    }
    let bom = prj.parent().unwrap().join("Project Outputs for Demo/BOM");
    // the menu's own file and one per variant (the sample has two, and one without variations)
    let files = csv_files(&bom);
    assert_eq!(files.len(), 4, "{files:?}");
    assert!(files.iter().all(|(_, marked)| *marked), "{files:?}");
    // the mark is the only difference from the file for a program
    let marked = std::fs::read(bom.join("Demo BOM.csv")).unwrap();
    let plain = h.state_mut().generate_outputs(PCB, OutputKind::Bom);
    assert_eq!(marked, [MARK, &std::fs::read(&plain[0]).unwrap()].concat());
}

#[test]
fn files_for_production_have_no_mark() {
    let prj = synthetic_project();
    let mut app = opened(&prj);
    for kind in [
        OutputKind::PickPlace,
        OutputKind::TestPoint,
        OutputKind::Bom,
    ] {
        app.generate_outputs_from_menu(PCB, kind);
    }
    app.generate_outjob("Demo.OutJob");
    app.release("A").unwrap();
    let files = csv_files(prj.parent().unwrap());
    let has = |part: &str| {
        files
            .iter()
            .any(|(p, _)| p.to_string_lossy().contains(part))
    };
    for part in ["Pick Place for", "Pin List", "OUTING_", "Releases"] {
        assert!(has(part), "{part}: {files:?}");
    }
    assert!(files.iter().all(|(_, marked)| !marked), "{files:?}");
}
