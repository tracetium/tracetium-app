//! QUEUE Q-031: Save As / Save Copy As › Browse… – the system save dialog gets the window title, the start folder (the
//! folder of the path field), the field's file name and the document's extension, and fills the path field (the
//! extension added when the dialog left it out); a cancel leaves the field; without a system dialog (it answered with a
//! reason – asked once) the app's own Choose Folder window opens: Select Folder keeps the file name, Esc closes only
//! that window; Save then writes the file into the chosen folder.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tr_ui::saveas::SaveMode;
use tr_ui::TracetiumApp;

type Seen = (String, Option<PathBuf>, String, String);
static SEEN: Mutex<Vec<Seen>> = Mutex::new(Vec::new());
static ANSWER: Mutex<Option<PathBuf>> = Mutex::new(None);

fn dialog(
    title: &str,
    start: Option<&Path>,
    name: &str,
    ext: &str,
) -> Result<Option<PathBuf>, String> {
    SEEN.lock().unwrap().push((
        title.to_string(),
        start.map(Path::to_path_buf),
        name.to_string(),
        ext.to_string(),
    ));
    Ok(ANSWER.lock().unwrap().clone())
}

fn no_dialog(_t: &str, _s: Option<&Path>, _n: &str, _e: &str) -> Result<Option<PathBuf>, String> {
    SEEN.lock()
        .unwrap()
        .push(("none".into(), None, String::new(), String::new()));
    Err("no portal here".into())
}

fn sample(tag: &str) -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("tr_q031_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let prj = tr_io_refeda::sample::write_sample_project(&base.join("proj")).unwrap();
    (base, prj)
}

fn harness(app: TracetiumApp) -> Harness<'static, TracetiumApp> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn field(h: &Harness<'static, TracetiumApp>) -> String {
    h.state().save_as.as_ref().unwrap().path.clone()
}

/// One test for both dialog kinds: the fake dialogs share static state.
#[test]
fn browse_uses_the_system_save_dialog_else_the_choose_folder_window() {
    // --- system dialog
    let (base, prj) = sample("sys");
    let other = base.join("elsewhere");
    std::fs::create_dir_all(&other).unwrap();
    let mut app = TracetiumApp::new();
    app.save_picker = Some(dialog);
    app.open_project(&prj).unwrap();
    app.open_document("Child.SchDoc");
    app.open_save_as("Child.SchDoc", SaveMode::Copy);
    let mut h = harness(app);
    // the dialog returns a name without the extension: it is added
    *ANSWER.lock().unwrap() = Some(other.join("Backup"));
    h.get_by_label("Browse…").click();
    h.run();
    h.run();
    let want = other.join("Backup.SchDoc");
    assert_eq!(field(&h), want.to_string_lossy());
    {
        let seen = SEEN.lock().unwrap();
        let (t, start, name, ext) = seen.last().unwrap().clone();
        assert_eq!(t, "Save Copy As");
        let start = std::fs::canonicalize(start.unwrap()).unwrap();
        assert_eq!(start, std::fs::canonicalize(prj.parent().unwrap()).unwrap());
        assert_eq!(name, "Child.SchDoc");
        assert_eq!(ext, "SchDoc");
    }
    assert!(h.query_by_label("Choose Folder").is_none(), "no own window");
    // cancel keeps the field; the next dialog starts in the folder of the field
    *ANSWER.lock().unwrap() = None;
    h.get_by_label("Browse…").click();
    h.run();
    assert_eq!(field(&h), want.to_string_lossy());
    {
        let seen = SEEN.lock().unwrap();
        let (_, start, name, _) = seen.last().unwrap().clone();
        assert_eq!(
            std::fs::canonicalize(start.unwrap()).unwrap(),
            std::fs::canonicalize(&other).unwrap()
        );
        assert_eq!(name, "Backup.SchDoc");
    }
    h.get_by_label("Save").click();
    h.run();
    h.run();
    assert!(want.is_file(), "{:?}", h.state().messages);
    drop(h);
    let _ = std::fs::remove_dir_all(&base);

    // --- no system dialog: the own Choose Folder window
    let (base, prj) = sample("own");
    let target = base.join("Archive");
    std::fs::create_dir_all(target.join("Sub")).unwrap();
    let mut app = TracetiumApp::new();
    app.save_picker = Some(no_dialog);
    app.open_project(&prj).unwrap();
    app.open_document("Child.SchDoc");
    app.open_save_as("Child.SchDoc", SaveMode::SaveAs);
    let mut h = harness(app);
    let asked = || {
        SEEN.lock()
            .unwrap()
            .iter()
            .filter(|s| s.0 == "none")
            .count()
    };
    let n0 = asked();
    h.get_by_label("Browse…").click();
    h.run();
    h.run();
    assert_eq!(asked(), n0 + 1);
    assert!(h.query_by_label("Choose Folder").is_some(), "own window");
    // Esc closes only the Choose Folder window
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(h.query_by_label("Choose Folder").is_none());
    assert!(h.state().save_as.is_some(), "Save As stays open");
    // second Browse…: the reason is known – the window opens without asking again
    h.get_by_label("Browse…").click();
    h.run();
    h.run();
    assert_eq!(asked(), n0 + 1, "asked once");
    {
        let w = h.state_mut().save_as.as_mut().unwrap();
        w.browse.as_mut().unwrap().path = target.to_string_lossy().to_string();
    }
    h.run();
    h.get_by_label("📁 Sub").click();
    h.run();
    h.get_by_label("Up").click();
    h.run();
    h.get_by_label("Select Folder").click();
    h.run();
    h.run();
    assert!(h.query_by_label("Choose Folder").is_none());
    let want = target.join("Child.SchDoc");
    assert_eq!(
        std::fs::canonicalize(PathBuf::from(field(&h)).parent().unwrap()).unwrap(),
        std::fs::canonicalize(&target).unwrap()
    );
    assert!(field(&h).ends_with("Child.SchDoc"));
    h.get_by_label("Save").click();
    h.run();
    h.run();
    assert!(want.is_file(), "{:?}", h.state().messages);
    let _ = std::fs::remove_dir_all(&base);
}
