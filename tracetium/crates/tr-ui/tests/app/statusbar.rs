//! Brand slice 4 (BRAND.md §6): status bar – mode hint of the active tool, Grid / Snap / Units / Zoom of the active
//! document. Synthetic sample project.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_ui::{Tool, TracetiumApp};

fn harness(doc: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-status-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(doc);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    h
}

/// A label containing this text exists (Role::Label keeps its text in the value – `By::label_contains` reads it).
fn has_text(h: &Harness<'static, TracetiumApp>, t: &str) -> bool {
    h.query_all(egui_kittest::kittest::By::new().label_contains(t))
        .next()
        .is_some()
}

#[test]
fn sheet_shows_grid_snap_units_zoom_and_the_wire_hint() {
    let mut h = harness("Top.SchDoc");
    h.get_by_label("Grid 100mil");
    h.get_by_label("Snap On");
    h.get_by_label("Units mil");
    assert!(has_text(&h, "Zoom "), "zoom shown");
    assert!(has_text(&h, "Select · "), "select hint");
    h.state_mut().tool = Some(Tool::Wire(Vec::new()));
    h.run();
    h.get_by_label("90 Degree Start · Wire · Shift+Space mode · Space start / end · Bksp undo segment · Tab properties · Esc finish");
}

#[test]
fn board_shows_the_board_grid_in_mm() {
    let h = harness("Demo.PcbDoc");
    h.get_by_label("Grid 0.100mm");
    h.get_by_label("Units mm");
}

#[test]
fn zoom_100_percent_is_real_size() {
    let real = (96.0 / 25.4) / tr_model::units::mm(1.0) as f64;
    assert!((tr_ui::zoom_percent(real) - 100.0).abs() < 1e-9);
    assert!((tr_ui::zoom_percent(real * 2.0) - 200.0).abs() < 1e-9);
}
