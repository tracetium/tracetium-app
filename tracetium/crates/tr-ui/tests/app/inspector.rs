//! Brand slice 4 (BRAND.md §6): the Inspector (Properties panel) shows section captions – board part GENERAL /
//! PLACEMENT / PARAMETERS (count), schematic part GENERAL · PLACEMENT / PARAMETERS (count). Synthetic sample project.
use egui_kittest::kittest::{By, Queryable};
use egui_kittest::Harness;
use tr_ui::TracetiumApp;

fn has_text(h: &Harness<'static, TracetiumApp>, t: &str) -> bool {
    h.query_all(By::new().label_contains(t)).next().is_some()
}

fn app() -> TracetiumApp {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-inspector-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app
}

fn harness(app: TracetiumApp) -> Harness<'static, TracetiumApp> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.run();
    h
}

#[test]
fn board_part_shows_general_placement_parameters() {
    let mut app = app();
    app.open_document("Demo.PcbDoc");
    let p = app.project.as_mut().unwrap();
    let b = p.load_board("Demo.PcbDoc").as_ref().unwrap();
    let c =
        b.ed.board
            .components()
            .iter()
            .next()
            .expect("a part on the sample board");
    let (id, n) = (tr_model::ObjectId::from(c.id), c.parameters.len());
    p.board_selection.insert("Demo.PcbDoc".into(), vec![id]);
    let h = harness(app);
    assert!(has_text(&h, "GENERAL"), "GENERAL section");
    assert!(has_text(&h, "PLACEMENT"), "PLACEMENT section");
    assert!(
        has_text(&h, &format!("PARAMETERS ({n})")),
        "PARAMETERS section with the count"
    );
}

#[test]
fn sheet_part_shows_sections_and_the_parameter_count() {
    let mut app = app();
    let m = app.jump_component("R1");
    assert!(m.starts_with("Jump Component R1"), "{m}");
    let h = harness(app);
    assert!(has_text(&h, "GENERAL · PLACEMENT"), "section caption");
    assert!(
        has_text(&h, "PARAMETERS ("),
        "parameters caption with the count"
    );
}
