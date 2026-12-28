//! The Power Analysis panel in the application (docs/pdn-ui.md, sections 3.1 and 3.3): its menu entries,
//! opening a setup from every place, the selection both ways, the keys of the focused panel and the question before a
//! setup with changes is lost.
use std::path::{Path, PathBuf};

use egui::accesskit::Role;
use egui::{Key, Modifiers, PointerButton};
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mil, to_mil, Point};
use tr_model::ObjectId;
use tr_pdn_tree::settings::{DeviceKind, Limit, LoadCurrent, NetRole, PowerNetwork};
use tr_ui::closecmd::CloseScope;
use tr_ui::pdn::change::Change;
use tr_ui::pdn::view::Step;
use tr_ui::{AppRequest, Tab, TracetiumApp};

const DOC: &str = "Demo.PcbDoc";
const SECOND: &str = "Second.PcbDoc";
type H = Harness<'static, TracetiumApp>;

/// The sample project; `boards`: 1, or 2 with a copy of the board as a second one.
fn project(tag: &str, boards: usize) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tr-ui-pdna-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    if boards == 2 {
        std::fs::copy(dir.join(DOC), dir.join(SECOND)).unwrap();
        let text = std::fs::read_to_string(&prj).unwrap();
        let more = "[Document8]\r\nDocumentPath=Second.PcbDoc\r\n[Parameter1]";
        std::fs::write(&prj, text.replace("[Parameter1]", more)).unwrap();
    }
    prj
}

fn start(prj: Option<&Path>) -> H {
    let mut app = TracetiumApp::new();
    if let Some(p) = prj {
        app.open_project(p).unwrap();
    }
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 950.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run_steps(4);
    h
}

fn with_board(prj: &Path) -> H {
    let mut h = start(Some(prj));
    h.state_mut().open_document(DOC);
    h.run_steps(4);
    h
}

fn click(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    h.run_steps(6);
}

fn menu(h: &mut H, path: &[&str]) {
    for label in path {
        click(h, label);
    }
}

fn disabled(h: &H, label: &str) -> bool {
    h.get_by_label(label).accesskit_node().is_disabled()
}

fn hover_says(h: &mut H, label: &str, text: &str) {
    h.get_by_label(label).hover();
    h.run_steps(200);
    assert!(h.query_by_label(text).is_some(), "{label}: {text}");
}

fn panel_open(h: &H) -> bool {
    h.state().open_tabs().contains(&Tab::PowerAnalysis)
}

fn setup(h: &mut H, board: &str) -> Option<PowerNetwork> {
    h.state_mut().power_setup(board).unwrap().cloned()
}

fn nets(h: &mut H, board: &str) -> Vec<(String, NetRole)> {
    let all = setup(h, board).map(|s| s.nets).unwrap_or_default();
    all.into_iter().map(|n| (n.net, n.role)).collect()
}

/// SIG as supply, GND as return, R1 as a load, made in the panel.
fn fill(h: &mut H) {
    menu(h, &["Tools", "Power Analysis…"]);
    for (button, field, text) in [
        ("Add Net…", "Net:", "SIG"),
        ("Choose Return Net…", "Return net:", "GND"),
    ] {
        click(h, button);
        h.get_by_role_and_label(Role::TextInput, field)
            .type_text(text);
        h.run_steps(3);
        h.key_press(Key::Enter);
        h.run_steps(4);
    }
    click(h, "2 Sources and Loads");
    click(h, "Add R1 as");
    click(h, "Load");
}

fn current(h: &mut H) -> Option<i64> {
    let s = setup(h, DOC)?;
    match &s.devices.first()?.kind {
        DeviceKind::Load {
            current: LoadCurrent::Total(ua),
            ..
        } => *ua,
        other => panic!("{other:?}"),
    }
}

/// Types a current without leaving the field.
fn type_current(h: &mut H, text: &str) {
    h.get_by_role_and_label(Role::TextInput, "R1 Current")
        .focus();
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(2);
    h.get_by_role_and_label(Role::TextInput, "R1 Current")
        .type_text(text);
    h.run_steps(2);
}

/// Every menu entry that leads to the power analysis is there.
#[test]
fn the_program_shows_the_entries() {
    let mut h = with_board(&project("entries", 1));
    for (m, entry) in [
        ("Tools", "Power Analysis…"),
        ("Tools", "Clear Power Map"),
        ("File", "Open Power Analysis Setup…"),
        ("View", "Panels › Power Analysis"),
    ] {
        click(&mut h, m);
        assert!(h.query_by_label(entry).is_some(), "{entry}");
        h.key_press(Key::Escape);
        h.run_steps(3);
    }
}

/// E1, E4: listed and disabled with the reason without a board; with one the panel opens.
#[test]
fn the_tools_menu_opens_the_panel_of_a_board() {
    let mut h = start(None);
    click(&mut h, "Tools");
    assert!(disabled(&h, "Power Analysis…"));
    hover_says(&mut h, "Power Analysis…", "Open a board first");
    drop(h);
    let mut h = with_board(&project("e1", 1));
    menu(&mut h, &["Tools", "Power Analysis…"]);
    assert!(panel_open(&h));
    assert!(h
        .query_by_role_and_label(Role::Button, "Add Net…")
        .is_some());
    // looking at the panel makes no setup
    assert_eq!(setup(&mut h, DOC), None);
    click(&mut h, "Tools");
    assert!(disabled(&h, "Clear Power Map"));
    let why = "The board has no power analysis result";
    hover_says(&mut h, "Clear Power Map", why);
}

/// E2: the View menu toggles it, Reset Layout removes it.
#[test]
fn the_view_menu_toggles_the_panel() {
    let mut h = with_board(&project("e2", 1));
    assert!(!panel_open(&h), "not in the default layout");
    let toggle = ["View", "Panels › Power Analysis"];
    menu(&mut h, &toggle);
    assert!(panel_open(&h));
    menu(&mut h, &toggle);
    assert!(!panel_open(&h));
    menu(&mut h, &toggle);
    menu(&mut h, &["View", "Reset Layout"]);
    assert!(!panel_open(&h));
}

/// A click on a point of the board.
fn press(h: &mut H, x: f64, y: f64, button: PointerButton) {
    let view = h.state().project.as_ref().unwrap().views[DOC];
    let at = view.to_screen(Point::new(mil(x), mil(y)));
    h.hover_at(at);
    h.run_steps(150);
    for pressed in [true, false] {
        let modifiers = Modifiers::NONE;
        h.event(egui::Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers,
        });
        h.run_steps(2);
    }
    h.run_steps(3);
}

const NET_ENTRY: &str = "Analyse Power of This Net…";

/// E3: the net of the clicked copper is ticked; copper without a net gives the reason.
#[test]
fn a_right_click_on_copper_analyses_its_net() {
    let mut h = with_board(&project("e3", 1));
    // a pad of a net that only the board has: the panel opens and Messages says why nothing is ticked
    press(&mut h, 251.9685, 322.8346, PointerButton::Primary);
    press(&mut h, 251.9685, 322.8346, PointerButton::Secondary);
    click(&mut h, NET_ENTRY);
    assert!(panel_open(&h));
    assert_eq!(nets(&mut h, DOC), []);
    let said = h.state().messages.iter().any(|m| m.contains("DP_P"));
    assert!(said, "{:?}", h.state().messages);
    let (x, y) = {
        let p = h.state().project.as_ref().unwrap();
        let b = p.boards[DOC].as_ref().unwrap().board();
        let sig = b.net_by_name("SIG").unwrap().id;
        let at = b
            .pads()
            .iter()
            .find(|p| p.net == Some(sig))
            .unwrap()
            .position;
        (to_mil(at.x), to_mil(at.y))
    };
    press(&mut h, x, y, PointerButton::Primary);
    // a track ends on the pad of R1: the click asks which of the two is meant
    click(&mut h, "Track SIG (Top Layer)");
    press(&mut h, x, y, PointerButton::Secondary);
    click(&mut h, NET_ENTRY);
    assert_eq!(nets(&mut h, DOC), [("SIG".into(), NetRole::Supply)]);
    assert_eq!(h.state().pdn.panel.step, Step::Rails);
    // again: it is ticked already, no second step
    press(&mut h, x, y, PointerButton::Secondary);
    click(&mut h, NET_ENTRY);
    assert_eq!(nets(&mut h, DOC).len(), 1);
    assert!(h.state_mut().undo_power_setup(DOC, true));
    assert!(!h.state_mut().undo_power_setup(DOC, true));
}

/// E5: a new setup for the only board at once, for one of several after a question.
#[test]
fn file_new_asks_for_the_board_when_there_are_several() {
    let new = ["File", "New ⏵"];
    let entry = "Power Analysis Setup…";
    let mut h = start(None);
    menu(&mut h, &new);
    assert!(disabled(&h, entry));
    hover_says(&mut h, entry, "Open a project with a board first");
    drop(h);
    let mut h = start(Some(&project("e5", 1)));
    menu(&mut h, &new);
    click(&mut h, entry);
    assert!(panel_open(&h));
    assert_eq!(h.state().power_board().as_deref(), Some(DOC));
    drop(h);
    let mut h = start(Some(&project("e5two", 2)));
    menu(&mut h, &new);
    click(&mut h, entry);
    assert!(!panel_open(&h));
    assert!(h.query_by_label("Choose Board").is_some());
    h.query_all_by_role_and_label(Role::Button, SECOND)
        .next_back()
        .unwrap()
        .click();
    h.run_steps(6);
    assert!(panel_open(&h));
    assert_eq!(h.state().power_board().as_deref(), Some(SECOND));
    assert_eq!(
        setup(&mut h, SECOND),
        None,
        "empty until something is ticked"
    );
}

/// A saved setup of the project; returns its path.
fn saved(prj: &Path) -> PathBuf {
    let mut h = with_board(prj);
    fill(&mut h);
    assert!(h.state_mut().save_power_setup(DOC));
    prj.with_file_name("Demo.TrPdn")
}

/// E6: the entry of the File menu, a double-click in the Projects panel and a dropped path all open board and panel.
#[test]
fn a_setup_file_opens_its_board_and_the_panel() {
    let prj = project("e6", 1);
    let file = saved(&prj);
    let shown = |h: &mut H, how: &str| {
        assert!(panel_open(h), "{how}");
        assert!(h.state().open_tabs().contains(&Tab::Document(DOC.into())));
        assert_eq!(h.state().power_board().as_deref(), Some(DOC), "{how}");
        assert_eq!(nets(h, DOC).len(), 2, "{how}");
        assert!(h.state().unsaved_power_setups().is_empty(), "{how}");
    };
    // the window lists the files of the project
    let mut h = start(Some(&prj));
    menu(&mut h, &["File", "Open Power Analysis Setup…"]);
    h.query_all_by_role_and_label(Role::Button, "Demo.TrPdn")
        .next_back()
        .unwrap()
        .click();
    h.run_steps(6);
    shown(&mut h, "window");
    assert!(h.query_by_label("Open Power Analysis Setup").is_none());
    drop(h);
    // without a project: the setup brings its own
    let mut h = start(None);
    h.state_mut().open_input(&file.to_string_lossy()).unwrap();
    h.run_steps(6);
    shown(&mut h, "path");
    drop(h);
    let mut h = start(Some(&prj));
    let row = h.get_by_label("Demo.TrPdn").rect().center();
    h.event(egui::Event::PointerMoved(row));
    for pressed in [true, false, true, false] {
        h.event(egui::Event::PointerButton {
            pos: row,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        h.run_steps(1);
    }
    h.run_steps(6);
    shown(&mut h, "double-click");
}

/// E6: a setup of a board the project does not have says so; another board can be chosen, which is a change.
#[test]
fn a_setup_without_its_board_offers_another_one() {
    let prj = project("e6b", 1);
    let file = saved(&prj);
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace(DOC, "Gone.PcbDoc")).unwrap();
    let mut h = start(Some(&prj));
    h.state_mut().open_input(&file.to_string_lossy()).unwrap();
    h.run_steps(6);
    assert!(!panel_open(&h));
    let why = "The board Gone.PcbDoc of this setup is not in the open project.";
    assert!(h.query_by_label(why).is_some());
    click(&mut h, "Choose Board…");
    h.query_all_by_role_and_label(Role::Button, DOC)
        .next_back()
        .unwrap()
        .click();
    h.run_steps(6);
    assert!(panel_open(&h));
    assert_eq!(nets(&mut h, DOC).len(), 2);
    assert_eq!(h.state().unsaved_power_setups(), [DOC]);
}

/// E7: the Start page lists the setup and opens it with its project.
#[test]
fn the_start_page_lists_recent_setups() {
    let prj = project("e7", 1);
    let config = prj.parent().unwrap().join("config");
    std::fs::create_dir_all(&config).unwrap();
    let file = saved(&prj);
    let mut h = start(None);
    h.state_mut().config_dir = Some(config);
    h.state_mut().open_input(&file.to_string_lossy()).unwrap();
    h.run_steps(4);
    h.state_mut().close_project_now();
    h.run_steps(6);
    assert!(h.query_by_label("Recent power analysis setups").is_some());
    let row = h.query_all_by_label_contains("Demo.TrPdn").next();
    row.expect("a row").click();
    h.run_steps(8);
    assert!(panel_open(&h));
    assert_eq!(nets(&mut h, DOC).len(), 2);
}

/// D6: a row selects its pins on the board, a pin on the board marks its row.
#[test]
fn the_selection_goes_both_ways() {
    let mut h = with_board(&project("d6", 1));
    fill(&mut h);
    let selected = |h: &H| -> Vec<ObjectId> {
        let p = h.state().project.as_ref().unwrap();
        p.board_selection.get(DOC).cloned().unwrap_or_default()
    };
    let marked = |h: &H| {
        let row = h.query_all_by_label("R1").next().unwrap();
        row.accesskit_node().toggled() == Some(egui::accesskit::Toggled::True)
            || row.accesskit_node().is_selected() == Some(true)
    };
    assert!(!marked(&h));
    h.query_all_by_label("R1").next().unwrap().click();
    h.run_steps(5);
    let pads = selected(&h);
    assert_eq!(pads.len(), 2, "both pins of R1");
    assert!(marked(&h));
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_selection.insert(DOC.into(), Vec::new());
    h.run_steps(3);
    assert!(!marked(&h));
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_selection.insert(DOC.into(), vec![pads[0]]);
    h.run_steps(3);
    assert!(marked(&h));
}

fn marked_title(h: &H) -> bool {
    tr_ui::pdn::app::title(&h.state().pdn) == "Power Analysis *"
}

/// D8: the keys of the focused panel act on the setup; a value still being typed is part of what is saved. The title
/// has the mark until then, and the board keeps its bytes.
#[test]
fn the_keys_of_the_panel_save_and_undo_the_setup() {
    let prj = project("d8", 1);
    let board = std::fs::read(prj.with_file_name(DOC)).unwrap();
    let mut h = with_board(&prj);
    fill(&mut h);
    assert!(marked_title(&h));
    type_current(&mut h, "350mA");
    assert_eq!(current(&mut h), None, "still being typed");
    h.key_press_modifiers(Modifiers::COMMAND, Key::S);
    h.run_steps(6);
    assert_eq!(current(&mut h), Some(350_000));
    assert!(!marked_title(&h));
    let file = prj.with_file_name("Demo.TrPdn");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("350000"), "{text}");
    h.key_press_modifiers(Modifiers::COMMAND, Key::Z);
    h.run_steps(4);
    assert_eq!(current(&mut h), None);
    assert!(marked_title(&h));
    h.key_press_modifiers(Modifiers::COMMAND, Key::Y);
    h.run_steps(4);
    assert_eq!(current(&mut h), Some(350_000));
    // the Edit menu names the step
    click(&mut h, "Edit");
    click(&mut h, "Undo Change Value  Ctrl+Z");
    assert_eq!(current(&mut h), None);
    menu(&mut h, &["File", "Save  Ctrl+S"]);
    assert!(h.state().unsaved_power_setups().is_empty());
    assert_eq!(std::fs::read(prj.with_file_name(DOC)).unwrap(), board);
    assert!(h.state().dirty_documents().is_empty());
    drop(h);
    let mut again = with_board(&prj);
    assert_eq!(nets(&mut again, DOC).len(), 2);
}

/// A setup with changes is asked about before the program ends.
#[test]
fn leaving_asks_about_a_setup_with_changes() {
    let prj = project("exit", 1);
    let file = prj.with_file_name("Demo.TrPdn");
    let mut h = with_board(&prj);
    fill(&mut h);
    let exit = |h: &H| h.state().requests.contains(&AppRequest::Exit);
    for (answer, leaves, written) in [("Cancel", false, false), ("Save", true, true)] {
        h.state_mut().request_exit();
        h.run_steps(4);
        assert!(h.query_by_label("Save changes to Demo.TrPdn?").is_some());
        click(&mut h, answer);
        assert_eq!((exit(&h), file.exists()), (leaves, written), "{answer}");
    }
    drop(h);
    let before = std::fs::read(&file).unwrap();
    let mut h = with_board(&prj);
    menu(&mut h, &["Tools", "Power Analysis…"]);
    click(&mut h, "2 Sources and Loads");
    type_current(&mut h, "1");
    h.key_press(Key::Enter);
    h.run_steps(3);
    h.state_mut().request_exit();
    h.run_steps(4);
    click(&mut h, "Don't Save");
    assert!(exit(&h));
    assert_eq!(std::fs::read(&file).unwrap(), before);
}

/// The allowed drop of a board's setup; `None`: the board has no setup.
fn drop_limit(h: &mut H, board: &str) -> Option<Limit> {
    setup(h, board).map(|s| s.limits.max_drop_ppm)
}

/// Types 7 into `Allowed drop` of the first of two boards and leaves the field as it is.
fn half_typed(tag: &str) -> H {
    let mut h = with_board(&project(tag, 2));
    h.state_mut().open_document(SECOND);
    h.run_steps(3);
    h.state_mut().open_document(DOC);
    h.run_steps(3);
    menu(&mut h, &["Tools", "Power Analysis…", "3 Limits"]);
    let field = "Allowed drop";
    h.get_by_role_and_label(Role::TextInput, field).focus();
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(2);
    h.get_by_role_and_label(Role::TextInput, field)
        .type_text("7");
    h.run_steps(2);
    assert_eq!(drop_limit(&mut h, DOC), None, "still being typed");
    h
}

/// A value belongs to the board it was typed for, also when another board comes to the front before Enter.
#[test]
fn a_value_being_typed_stays_with_its_board() {
    // a click on the tab of the other board
    let mut h = half_typed("two_click");
    let tab = format!("{SECOND} tab");
    let at = h.get_by_label(&tab).rect().center();
    h.hover_at(at);
    h.run_steps(1);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        h.run_steps(1);
    }
    h.run_steps(5);
    assert_eq!(h.state().power_board().as_deref(), Some(SECOND));
    assert_eq!(drop_limit(&mut h, DOC), Some(Limit::Set(70_000)));
    assert_eq!(drop_limit(&mut h, SECOND), None);
    drop(h);
    // the program shows the other board
    let mut h = half_typed("two_open");
    h.state_mut().open_document(SECOND);
    h.run_steps(5);
    assert_eq!(h.state().power_board().as_deref(), Some(SECOND));
    assert_eq!(drop_limit(&mut h, DOC), Some(Limit::Set(70_000)));
    assert_eq!(drop_limit(&mut h, SECOND), None);
}

/// "Don't Save" for the setup and then Cancel for a document: nothing closes, and the setup keeps its changes.
#[test]
fn a_cancelled_close_keeps_the_changes_of_the_setup() {
    let mut h = with_board(&project("cancel", 1));
    fill(&mut h);
    let before = setup(&mut h, DOC);
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.board_editor(DOC).unwrap();
    let ids: Vec<ObjectId> = ed.board.tracks().iter().map(|t| t.id.into()).collect();
    ed.delete(&ids[..1], "Delete");
    h.run_steps(3);
    assert!(!h.state().dirty_documents().is_empty());
    for _ in 0..2 {
        // the second time it is asked again
        h.state_mut().request_exit();
        h.run_steps(4);
        click(&mut h, "Don't Save");
        assert!(h.state().close_prompt.is_some());
        click(&mut h, "Cancel");
        assert!(!h.state().requests.contains(&AppRequest::Exit));
        assert_eq!(setup(&mut h, DOC), before);
        assert_eq!(h.state().unsaved_power_setups(), [DOC]);
    }
}

/// A window with unapplied changes and a setup with changes: Close Project asks once for each, and a Cancel in the
/// second question keeps both.
#[test]
fn closing_the_project_asks_for_the_windows_and_for_the_setup() {
    let prj = project("both", 1);
    let mut h = with_board(&prj);
    fill(&mut h);
    let before = setup(&mut h, DOC);
    let app = h.state_mut();
    app.open_sheet_numbering();
    let rows = &mut app.sheet_numbering.as_mut().unwrap().rows;
    rows[0].sheet_number = "77".into();
    assert!(app.asks_before_leaving());
    for (answer, open) in [("Cancel", true), ("Don't Save", false)] {
        h.state_mut().close_scope(CloseScope::Project);
        h.run_steps(4);
        assert!(h.state().unapplied_ask.is_some());
        assert!(h.query_by_label("Save changes to Demo.TrPdn?").is_none());
        click(&mut h, "Discard Changes");
        assert!(h.state().unapplied_ask.is_none());
        assert!(h.query_by_label("Save changes to Demo.TrPdn?").is_some());
        // the window behind has a Cancel too: the one of the question stands beside Don't Save
        let row = h.get_by_label("Don't Save").rect().center().y;
        h.get_all_by_label(answer)
            .find(|b| (b.rect().center().y - row).abs() < 2.0)
            .expect("a button of the question")
            .click();
        h.run_steps(6);
        assert!(h.state().unapplied_ask.is_none(), "asked once");
        assert!(h.query_by_label("Save changes to Demo.TrPdn?").is_none());
        assert_eq!(h.state().project.is_some(), open, "{answer}");
        assert_eq!(h.state().sheet_numbering.is_some(), open, "{answer}");
        if open {
            assert_eq!(setup(&mut h, DOC), before);
        }
    }
    assert!(!prj.with_file_name("Demo.TrPdn").exists());
}

/// Two boards of one name in two folders: the setups have the same file name before the first save, and still each of
/// them is asked about.
#[test]
fn setups_of_the_same_name_are_asked_about_one_by_one() {
    let prj = project("same_name", 1);
    let dir = prj.parent().unwrap();
    std::fs::create_dir_all(dir.join("Sub")).unwrap();
    std::fs::copy(dir.join(DOC), dir.join("Sub").join(DOC)).unwrap();
    let text = std::fs::read_to_string(&prj).unwrap();
    let more = "[Document8]\r\nDocumentPath=Sub\\Demo.PcbDoc\r\n[Parameter1]";
    std::fs::write(&prj, text.replace("[Parameter1]", more)).unwrap();
    let mut h = with_board(&prj);
    let app = h.state_mut();
    let boards = [DOC, "Sub\\Demo.PcbDoc"];
    for b in boards {
        app.open_document(b);
        let limit = Change::Limit(0, Limit::Set(70_000));
        app.edit_power_setup(b, "Test", |doc, basis, ids| limit.apply(doc, basis, ids))
            .unwrap();
        assert_eq!(app.power_setup_name(b), "Demo.TrPdn");
    }
    assert_eq!(app.unsaved_power_setups().len(), 2);
    app.close_scope(CloseScope::Project);
    h.run_steps(4);
    for _ in boards {
        assert!(h.state().project.is_some());
        click(&mut h, "Don't Save");
    }
    assert!(h.state().project.is_none());
}

/// Docked beside Properties the panel is narrow: every field of a part is in sight, and the part that was just added
/// has the keyboard in its first field.
#[test]
fn a_new_part_waits_for_its_value_in_a_narrow_panel() {
    let mut h = with_board(&project("narrow", 1));
    fill(&mut h);
    let field = h.get_by_role_and_label(Role::TextInput, "R1 Current");
    assert!(field.is_focused());
    let (at, screen) = (field.rect(), h.ctx.content_rect());
    assert!(at.right() <= screen.right(), "{at:?} in {screen:?}");
    field.type_text("2 A");
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(4);
    assert_eq!(current(&mut h), Some(2_000_000));
    assert!(h.query_by_label_contains("add it as a Load").is_none());
    click(&mut h, "3 Limits");
    for (i, button) in h.get_all_by_label("Confirm").enumerate() {
        let at = button.rect();
        assert!(at.right() <= screen.right(), "limit {i}: {at:?}");
    }
    let at = h.get_by_label("Confirm Temperature").rect();
    assert!(at.right() <= screen.right(), "{at:?}");
}
