//! QUEUE Q-028: Create Project › Browse… – the system folder dialog fills Location (start folder = the typed one);
//! without a system dialog (it answered with a reason) the app's own Choose Folder window opens: the folder typed,
//! a sub-folder clicked, Up, Select Folder fills Location; Esc / Cancel close only that window; the reason is asked
//! for once (Browse… then opens the window directly); Create writes the project into the chosen folder.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tr_ui::TracetiumApp;

/// What the fake system dialog saw / answers (fn pointers cannot capture).
static SEEN: Mutex<Vec<Option<PathBuf>>> = Mutex::new(Vec::new());

fn picked_dir() -> PathBuf {
    std::env::temp_dir().join(format!("tr-q028-picked-{}", std::process::id()))
}

fn dialog_picks(start: Option<&Path>) -> Result<Option<PathBuf>, String> {
    SEEN.lock().unwrap().push(start.map(Path::to_path_buf));
    Ok(Some(picked_dir()))
}

fn no_dialog(_start: Option<&Path>) -> Result<Option<PathBuf>, String> {
    SEEN.lock().unwrap().push(None);
    Err("no portal here".into())
}

fn harness(app: TracetiumApp) -> Harness<'static, TracetiumApp> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn location(h: &Harness<'static, TracetiumApp>) -> String {
    h.state().new_project.as_ref().unwrap().location.clone()
}

#[test]
fn system_dialog_fills_location_and_starts_in_the_typed_folder() {
    let start = std::env::temp_dir().join(format!("tr-q028-start-{}", std::process::id()));
    std::fs::create_dir_all(&start).unwrap();
    std::fs::create_dir_all(picked_dir()).unwrap();
    let mut app = TracetiumApp::new();
    app.folder_picker = Some(dialog_picks);
    app.open_new_project();
    app.new_project.as_mut().unwrap().location = start.to_string_lossy().to_string();
    let mut h = harness(app);
    h.get_by_label("Browse…").click();
    h.run();
    assert_eq!(
        location(&h),
        picked_dir().to_string_lossy(),
        "the chosen folder"
    );
    assert!(
        SEEN.lock().unwrap().contains(&Some(start.clone())),
        "started in the typed folder"
    );
    assert!(h.query_by_label("Choose Folder").is_none(), "no own window");
    let _ = std::fs::remove_dir_all(&start);
}

#[test]
fn without_system_dialog_the_choose_folder_window_picks_the_folder() {
    let root = std::env::temp_dir().join(format!("tr-q028-root-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for d in ["Boards", "Boards/Motor", "Other"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    let mut app = TracetiumApp::new();
    app.folder_picker = Some(no_dialog);
    app.open_new_project();
    app.new_project.as_mut().unwrap().name = "Beta".into();
    let mut h = harness(app);
    let asked = |h: &Harness<'static, TracetiumApp>| {
        let _ = h;
        SEEN.lock().unwrap().iter().filter(|x| x.is_none()).count()
    };
    let n0 = asked(&h);
    h.get_by_label("Browse…").click();
    h.run();
    assert!(h.query_by_label("Choose Folder").is_some(), "own window");
    assert!(
        h.query_by_label_contains("no portal here").is_some(),
        "the reason is shown"
    );
    // Esc closes only the Choose Folder window
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(h.query_by_label("Choose Folder").is_none());
    assert!(h.state().new_project.is_some(), "Create Project stays");
    // the second Browse… does not ask the system again
    h.get_by_label("Browse…").click();
    h.run();
    assert_eq!(asked(&h), n0 + 1, "asked once");
    // type the root folder, go into Boards, into Motor, Up, Select Folder
    h.state_mut()
        .new_project
        .as_mut()
        .unwrap()
        .browse
        .as_mut()
        .unwrap()
        .path = root.to_string_lossy().to_string();
    h.run();
    assert!(h.query_by_label("📁 Other").is_some(), "sub-folders listed");
    h.get_by_label("📁 Boards").click();
    h.run();
    h.get_by_label("📁 Motor").click();
    h.run();
    h.get_by_label("Up").click();
    h.run();
    let b = h
        .state()
        .new_project
        .as_ref()
        .unwrap()
        .browse
        .clone()
        .unwrap();
    assert_eq!(b.folder().unwrap(), root.join("Boards"));
    h.get_by_label("Select Folder").click();
    h.run();
    assert!(h.query_by_label("Choose Folder").is_none(), "closed");
    assert_eq!(location(&h), root.join("Boards").to_string_lossy());
    // a missing folder: Select Folder disabled with the reason
    h.get_by_label("Browse…").click();
    h.run();
    h.state_mut()
        .new_project
        .as_mut()
        .unwrap()
        .browse
        .as_mut()
        .unwrap()
        .path = root.join("nope").to_string_lossy().to_string();
    h.run();
    assert!(h.query_by_label_contains("does not exist").is_some());
    assert!(
        egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_label("Select Folder"))
            .is_disabled()
    );
    // two Cancel buttons: the Choose Folder window's is drawn last
    h.query_all_by_label("Cancel").last().unwrap().click();
    h.run();
    assert!(h.query_by_label("Choose Folder").is_none());
    assert_eq!(
        location(&h),
        root.join("Boards").to_string_lossy(),
        "Cancel keeps it"
    );
    // Create writes Beta/Beta.PrjPcb into the chosen folder
    h.get_by_label("Create").click();
    h.run();
    assert!(root
        .join("Boards")
        .join("Beta")
        .join("Beta.PrjPcb")
        .is_file());
    let _ = std::fs::remove_dir_all(&root);
}
