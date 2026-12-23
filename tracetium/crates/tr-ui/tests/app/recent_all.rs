//! QUEUE Q-343 step 2/2: File › All Recent Documents and Projects… – one table (documents first, then projects) with
//! Name, Type, Location and Modified; Open opens the selected entry, Remove from List removes it from the stored list
//! (a new app on the same config folder does not list it), a row's right-click menu offers Open / Remove from List /
//! Copy Path, Open and Remove are off without a selection, empty lists show what to do. Synthetic sample project.
use egui::accesskit::Role;
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_ui::recent;
use tr_ui::TracetiumApp;

fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tr-ui-recentall-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

fn harness(app: TracetiumApp) -> Harness<'static, TracetiumApp> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn settle(h: &mut Harness<'static, TracetiumApp>) {
    for _ in 0..6 {
        h.run();
    }
}

/// File › All Recent Documents and Projects…
fn open_all_recent(h: &mut Harness<'static, TracetiumApp>) {
    h.get_by_label("File").click();
    h.run_steps(10);
    h.get_by_label("All Recent Documents and Projects…").click();
    settle(h);
    assert!(h.state().recent_all.is_some(), "the window opened");
}

fn disabled(h: &Harness<'static, TracetiumApp>, label: &str) -> bool {
    h.query_all_by_label(label)
        .any(|n| n.accesskit_node().role() == Role::Button && n.accesskit_node().is_disabled())
}

fn button<'a>(h: &'a Harness<'static, TracetiumApp>, label: &'a str) -> egui_kittest::Node<'a> {
    h.query_all_by_label(label)
        .find(|n| n.accesskit_node().role() == Role::Button)
        .unwrap_or_else(|| panic!("no button {label}"))
}

/// The sample project (recorded in Recent Projects) with Child.SchDoc opened (recorded in Recent Documents) and its
/// tab closed again; own config folder.
fn setup(tag: &str) -> (Harness<'static, TracetiumApp>, PathBuf, PathBuf) {
    let dir = temp(tag);
    let prj = tr_io_refeda::sample::write_sample_project(&dir.join("p")).unwrap();
    let cfg = dir.join("cfg");
    let mut app = TracetiumApp::new();
    app.config_dir = Some(cfg.clone());
    app.open_project(&prj).unwrap();
    app.open_document("Child.SchDoc");
    let mut h = harness(app);
    h.state_mut().close_documents(
        vec!["Child.SchDoc".into()],
        tr_ui::closecmd::CloseThen::Nothing,
    );
    settle(&mut h);
    assert!(!h
        .state()
        .open_tabs()
        .iter()
        .any(|t| t.title() == "Child.SchDoc"));
    (h, dir, cfg)
}

fn right_click(h: &mut Harness<'static, TracetiumApp>, label: &str) {
    let at = h.get_by_label(label).rect().center();
    h.hover_at(at);
    h.run();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    settle(h);
}

#[test]
fn the_table_lists_a_document_and_a_project_and_open_opens_the_selected_document() {
    let (mut h, dir, _cfg) = setup("open");
    open_all_recent(&mut h);
    h.get_by_label("Recent entry Child.SchDoc");
    h.get_by_label("Recent entry Demo.PrjPcb");
    for col in [
        "Name",
        "Type",
        "Location",
        "Modified",
        "Schematic",
        "Project",
    ] {
        assert!(
            h.query_all_by_label(col).count() >= 1,
            "column / type {col}"
        );
    }
    let folder = recent::canonical(&dir.join("p")).display().to_string();
    assert!(
        h.query_all_by_label(&folder).count() >= 2,
        "Location {folder}"
    );
    let date = recent::modified_label(&dir.join("p").join("Child.SchDoc")).unwrap();
    assert!(h.query_all_by_label(&date).count() >= 1, "Modified {date}");
    assert!(disabled(&h, "Open"), "Open is off without a selection");
    assert!(
        disabled(&h, "Remove from List"),
        "Remove is off without a selection"
    );
    h.get_by_label("Recent entry Child.SchDoc").click();
    settle(&mut h);
    assert!(!disabled(&h, "Open"));
    button(&h, "Open").click();
    settle(&mut h);
    assert!(
        h.state()
            .open_tabs()
            .iter()
            .any(|t| t.title() == "Child.SchDoc"),
        "messages: {:?}",
        h.state().messages
    );
    assert_eq!(h.state().active_doc.as_deref(), Some("Child.SchDoc"));
    assert!(h.state().recent_all.is_none(), "the window closed");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn remove_from_list_removes_the_entry_and_a_new_app_does_not_list_it() {
    let (mut h, dir, cfg) = setup("remove");
    open_all_recent(&mut h);
    h.get_by_label("Recent entry Child.SchDoc").click();
    settle(&mut h);
    button(&h, "Remove from List").click();
    settle(&mut h);
    assert!(h.query_by_label("Recent entry Child.SchDoc").is_none());
    assert!(
        h.query_by_label("Recent entry Demo.PrjPcb").is_some(),
        "the project stays"
    );
    assert!(h.state().recent_docs.is_empty());
    assert!(h.state().recent_all.is_some(), "the window stays open");
    assert!(
        !disabled(&h, "Remove from List"),
        "the selection moved to the next row"
    );
    // a new app on the same config folder (what with_user_config loads)
    assert!(recent::load_docs(Some(&cfg)).is_empty());
    assert_eq!(recent::load(Some(&cfg)).len(), 1);
    // the project row is removed too, from its own list
    button(&h, "Remove from List").click();
    settle(&mut h);
    assert!(recent::load(Some(&cfg)).is_empty());
    assert!(h
        .query_by_label("No recent documents or projects yet.")
        .is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_row_right_click_offers_open_remove_and_copy_path_and_open_works() {
    let (mut h, dir, _cfg) = setup("menu");
    open_all_recent(&mut h);
    right_click(&mut h, "Recent entry Child.SchDoc");
    assert!(h.query_by_label("Copy Path").is_some());
    assert_eq!(
        h.query_all_by_label("Remove from List").count(),
        2,
        "menu + button"
    );
    // the menu's Open is the one that is not the (disabled) window button
    let at = h
        .query_all_by_label("Open")
        .find(|n| !n.accesskit_node().is_disabled())
        .expect("menu Open")
        .rect()
        .center();
    h.hover_at(at);
    h.run();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    settle(&mut h);
    assert!(
        h.state()
            .open_tabs()
            .iter()
            .any(|t| t.title() == "Child.SchDoc"),
        "messages: {:?}",
        h.state().messages
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn empty_lists_show_what_to_do_and_open_project_goes_to_the_open_route() {
    let dir = temp("empty");
    let mut app = TracetiumApp::new();
    app.config_dir = Some(dir.join("cfg"));
    let mut h = harness(app);
    open_all_recent(&mut h);
    assert!(h
        .query_by_label("No recent documents or projects yet.")
        .is_some());
    assert!(h.query_by_label_contains("Recent entry").is_none());
    h.get_by_label("Open Project…").click();
    settle(&mut h);
    assert!(h.state().recent_all.is_none(), "the window closed");
    // no system file dialog in the test: browse_open shows the Open Project window
    assert!(
        h.query_by_label("Open Project").is_some(),
        "Open Project window"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_file_menu_item_is_on_with_empty_lists() {
    let h = harness(TracetiumApp::new());
    let mut h = h;
    h.get_by_label("File").click();
    h.run_steps(10);
    let n = h.get_by_label("All Recent Documents and Projects…");
    assert!(!n.accesskit_node().is_disabled());
    let _ = Path::new("");
}

/// Live objects of a sheet of the open project.
fn live(h: &Harness<'static, TracetiumApp>, doc: &str) -> usize {
    h.state().project.as_ref().unwrap().sheets[doc]
        .as_ref()
        .unwrap()
        .sheet
        .live()
        .count()
}

#[test]
fn up_down_select_rows_and_delete_removes_the_entry_without_deleting_on_the_sheet_behind() {
    // QUEUE Q-392: a sheet with everything selected is the active tab behind the window
    let (mut h, dir, cfg) = setup("keys");
    h.state_mut().open_document("Child.SchDoc");
    settle(&mut h);
    h.state_mut().select_all_active();
    settle(&mut h);
    let before = live(&h, "Child.SchDoc");
    assert!(before > 0, "the sample sheet has objects");
    open_all_recent(&mut h);
    assert!(disabled(&h, "Open"), "no selection yet");
    h.key_press(egui::Key::ArrowDown);
    settle(&mut h);
    assert!(!disabled(&h, "Open"), "Down selects the first row");
    h.key_press(egui::Key::ArrowDown);
    settle(&mut h);
    h.key_press(egui::Key::ArrowDown);
    settle(&mut h);
    h.key_press(egui::Key::ArrowUp);
    settle(&mut h);
    // Down, Down (stops at the last row), Up = the first row (Child.SchDoc) again
    h.key_press(egui::Key::Delete);
    settle(&mut h);
    assert!(
        h.query_by_label("Recent entry Child.SchDoc").is_none(),
        "Delete removed the selected document entry"
    );
    assert!(h.query_by_label("Recent entry Demo.PrjPcb").is_some());
    assert!(recent::load_docs(Some(&cfg)).is_empty(), "stored at once");
    assert_eq!(
        live(&h, "Child.SchDoc"),
        before,
        "the selected sheet objects behind the window are not deleted"
    );
    assert!(h.state().recent_all.is_some(), "the window stays open");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn enter_opens_the_selected_row_and_closes_the_window() {
    let (mut h, dir, _cfg) = setup("enter");
    open_all_recent(&mut h);
    h.key_press(egui::Key::ArrowDown);
    settle(&mut h);
    h.key_press(egui::Key::Enter);
    settle(&mut h);
    assert_eq!(
        h.state().active_doc.as_deref(),
        Some("Child.SchDoc"),
        "messages: {:?}",
        h.state().messages
    );
    assert!(h.state().recent_all.is_none(), "the window closed");
    let _ = std::fs::remove_dir_all(&dir);
}
