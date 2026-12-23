//! Q-353 step 2 (D3 b): the Create Project Description is kept on the opened project for the session only. When a
//! modified document defers the open behind the save question, the text waits for exactly that project; Cancel
//! drops it. Synthetic sample project.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Child.SchDoc";

/// The sample project open with a modified sheet, and the Create Project window filled (name Gamma, a description).
fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-q353-desc-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir.join("sample")).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    {
        let p = app.project.as_mut().unwrap();
        let ed = p.sheets.get_mut(DOC).unwrap().as_mut().unwrap();
        let f = ed.sheet.of_kind(SchKind::TextFrame).next().unwrap().clone();
        ed.move_by(&[f.id], Point::new(mil(100.0), 0), "Move");
    }
    app.open_new_project();
    let np = app.new_project.as_mut().unwrap();
    np.location = dir.join("new").to_string_lossy().to_string();
    np.name = "Gamma".into();
    np.description = "first board".into();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

fn new_file(dir: &std::path::Path) -> std::path::PathBuf {
    dir.join("new").join("Gamma").join("Gamma.PrjPcb")
}

#[test]
fn pending_description_survives_close_then_open() {
    let (mut h, dir) = harness("open");
    h.state_mut().create_new_project().unwrap();
    h.run();
    h.run();
    assert!(
        h.state().close_prompt.is_some(),
        "the modified sheet is asked about first"
    );
    assert_eq!(
        h.state().pending_description,
        Some((new_file(&dir), "first board".to_string()))
    );
    h.get_by_label("Don't Save").click();
    h.run();
    h.run();
    let p = h.state().project.as_ref().unwrap();
    assert_eq!(p.file, new_file(&dir), "the new project is open");
    assert_eq!(p.description, "first board");
    assert!(h.state().pending_description.is_none());
    let text = std::fs::read_to_string(new_file(&dir)).unwrap();
    assert!(
        !text.contains("first board"),
        "session only – never written (D3 b)"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pending_description_cleared_on_cancel() {
    let (mut h, dir) = harness("cancel");
    h.state_mut().create_new_project().unwrap();
    h.run();
    h.run();
    assert!(h.state().pending_description.is_some());
    h.get_by_label("Cancel").click();
    h.run();
    h.run();
    assert!(h.state().close_prompt.is_none());
    assert!(
        h.state().pending_description.is_none(),
        "Cancel drops the waiting description"
    );
    let p = h.state().project.as_ref().unwrap();
    assert_ne!(p.file, new_file(&dir), "the old project stays open");
    assert_eq!(p.description, "");
    // opened directly (nothing modified): the description is on the project at once
    let mut app = TracetiumApp::new();
    app.open_new_project();
    let np = app.new_project.as_mut().unwrap();
    np.location = dir.join("direct").to_string_lossy().to_string();
    np.name = "Delta".into();
    np.description = "  second  ".into();
    app.create_new_project().unwrap();
    assert_eq!(app.project.as_ref().unwrap().description, "second");
    assert!(app.pending_description.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
