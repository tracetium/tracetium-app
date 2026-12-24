//! QUEUE Q-351: assemblies and harness libraries (documents without a project) in the Projects panel folder "Free
//! Documents" and in every close command: row › Close, the tab menu, Window › Close Documents / Close All, Close All
//! of the panel's folders, exit. Each modified one asks Save / Don't Save / Cancel; Cancel or a failed save stops the
//! rest. Synthetic documents only.
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_model::assembly::Axis;
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};
use tr_ui::assembly_props::Field;
use tr_ui::harness_doc::{Col, Table};
use tr_ui::{AppRequest, Tab, TracetiumApp};

type H = Harness<'static, TracetiumApp>;
const CHILD: &str = "Child.SchDoc";

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tr-ui-freedoc-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn harness(app: TracetiumApp) -> H {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    run(&mut h);
    h
}

fn run(h: &mut H) {
    h.run();
    h.run();
}

/// The sample project with Child.SchDoc open, then the assembly Sys and the library Lib (keys returned).
fn mixed(tag: &str) -> (H, PathBuf, String, String) {
    let dir = temp(tag);
    let prj = tr_io_refeda::sample::write_sample_project(&dir.join("prj")).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(CHILD);
    let asm = app.new_assembly(&dir, "Sys").unwrap();
    let lib = app.new_harness(&dir, "Lib").unwrap();
    (harness(app), dir, asm, lib)
}

/// Only the assembly and the library, no project.
fn free_only(tag: &str) -> (H, PathBuf, String, String) {
    let dir = temp(tag);
    let mut app = TracetiumApp::new();
    let asm = app.new_assembly(&dir, "Sys").unwrap();
    let lib = app.new_harness(&dir, "Lib").unwrap();
    (harness(app), dir, asm, lib)
}

fn edit_asm(h: &mut H, dir: &Path, key: &str) {
    let prj = dir.join("Main.PrjPcb");
    std::fs::write(
        &prj,
        "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=Main.PcbDoc\r\n",
    )
    .unwrap();
    h.state_mut().assembly_add_board(key, &prj, None).unwrap();
    run(h);
    assert!(h.state().assembly_docs[key].is_dirty());
}

fn edit_lib(h: &mut H, key: &str, name: &str) {
    let d = h.state_mut().harness_docs.get_mut(key).unwrap();
    let row = d.add_row(Table::Families);
    d.begin_edit(Table::Families, row, Col::Name);
    d.edit.as_mut().unwrap().text = name.into();
    d.commit_edit(None).unwrap();
    run(h);
    assert!(h.state().harness_docs[key].is_dirty());
}

fn edit_child(h: &mut H) {
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.sheets.get_mut(CHILD).unwrap().as_mut().unwrap();
    let f = ed.sheet.of_kind(SchKind::TextFrame).next().unwrap().id;
    ed.move_by(&[f], Point::new(mil(100.0), 0), "Move");
    run(h);
}

fn families(path: &str) -> Vec<String> {
    tr_model::harness_lib::HarnessLibrary::from_bytes(&std::fs::read(path).unwrap())
        .unwrap()
        .families
        .iter()
        .map(|f| f.name.clone())
        .collect()
}

fn context(h: &mut H, on: &str, item: &str) {
    h.get_by_label(on).click_secondary();
    run(h);
    h.get_by_label(item).click();
    run(h);
}

fn menu(h: &mut H, top: &str, item: &str) {
    h.get_by_label(top).click();
    h.run();
    h.get_by_label(item).click();
    run(h);
}

fn click(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    run(h);
}

fn asks(h: &H, file: &str) -> bool {
    h.query_by_label(&format!("Save changes to {file}?"))
        .is_some()
}

/// Titles of the closable tabs, in dock order.
fn open(h: &H) -> Vec<String> {
    h.state()
        .open_tabs()
        .iter()
        .filter(|t| matches!(t, Tab::Document(_) | Tab::Assembly(_) | Tab::HarnessLib(_)))
        .map(|t| t.title().to_string())
        .collect()
}

#[test]
fn folder_lists_both_kinds_and_a_row_closes_its_document() {
    let (mut h, dir, asm, lib) = free_only("row");
    h.get_by_label("Free Documents");
    assert!(
        h.query_by_label("No project in the workspace").is_none(),
        "the panel is not empty"
    );
    // a click brings the tab to the front (the library was opened last)
    click(&mut h, "Sys.TrMbd assembly");
    assert_eq!(h.state().focused_assembly().as_deref(), Some(asm.as_str()));
    click(&mut h, "Lib.TrHlib harness library");
    assert_eq!(h.state().focused_harness().as_deref(), Some(lib.as_str()));
    // modified: Cancel and Esc keep it, Don't Save drops the change, the row and the tab
    let before = std::fs::read(&asm).unwrap();
    edit_asm(&mut h, &dir, &asm);
    context(&mut h, "Sys.TrMbd assembly", "Close Sys.TrMbd");
    assert!(asks(&h, "Sys.TrMbd"));
    click(&mut h, "Cancel");
    context(&mut h, "Sys.TrMbd assembly", "Close Sys.TrMbd");
    h.key_press(egui::Key::Escape);
    run(&mut h);
    assert!(h.state().close_prompt.is_none());
    assert_eq!(open(&h), ["Sys.TrMbd", "Lib.TrHlib"]);
    context(&mut h, "Sys.TrMbd assembly", "Close Sys.TrMbd");
    click(&mut h, "Don't Save");
    assert!(h.query_by_label("Sys.TrMbd assembly").is_none());
    assert_eq!(open(&h), ["Lib.TrHlib"]);
    assert_eq!(std::fs::read(&asm).unwrap(), before);
    // Save writes the library
    edit_lib(&mut h, &lib, "F1");
    context(&mut h, "Lib.TrHlib harness library", "Close Lib.TrHlib");
    click(&mut h, "Save");
    assert_eq!(families(&lib), ["F1"]);
    assert!(h.query_by_label("Free Documents").is_none());
    h.get_by_label("No project in the workspace");
    // and it opens again
    h.state_mut().open_harness(Path::new(&lib)).unwrap();
    run(&mut h);
    h.get_by_label("Lib.TrHlib harness library");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn close_all_documents_asks_for_every_kind_in_tab_order() {
    let (mut h, dir, asm, lib) = mixed("all");
    edit_child(&mut h);
    edit_asm(&mut h, &dir, &asm);
    edit_lib(&mut h, &lib, "F1");
    let before = std::fs::read(&asm).unwrap();
    context(&mut h, "Child.SchDoc tab", "Close All Documents");
    assert!(asks(&h, CHILD));
    h.get_by_label("2 more modified documents follow.");
    click(&mut h, "Don't Save");
    assert!(asks(&h, "Sys.TrMbd"));
    click(&mut h, "Don't Save");
    assert!(asks(&h, "Lib.TrHlib"));
    click(&mut h, "Save");
    assert!(open(&h).is_empty() && h.state().close_prompt.is_none());
    assert!(h.state().assembly_docs.is_empty() && h.state().harness_docs.is_empty());
    assert!(h.state().project.is_some(), "the project stays");
    assert_eq!(std::fs::read(&asm).unwrap(), before);
    assert_eq!(families(&lib), ["F1"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cancel_keeps_the_rest_and_what_was_answered_stays_closed() {
    let (mut h, dir, asm, lib) = mixed("cancel");
    edit_child(&mut h);
    edit_lib(&mut h, &lib, "F1");
    menu(&mut h, "Window", "Close Documents");
    assert!(asks(&h, CHILD));
    click(&mut h, "Don't Save");
    assert!(asks(&h, "Lib.TrHlib"));
    click(&mut h, "Cancel");
    assert_eq!(open(&h), ["Sys.TrMbd", "Lib.TrHlib"]);
    assert!(h.state().harness_docs[&lib].is_dirty(), "the edit stays");
    assert!(h.state().assembly_docs.contains_key(&asm));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn window_close_all_closes_the_free_documents_and_the_project() {
    // without a project the entries still work
    let (mut h, dir, _, _) = free_only("winfree");
    menu(&mut h, "Window", "Close All");
    assert!(open(&h).is_empty() && h.state().assembly_docs.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
    let (mut h, dir, _, lib) = mixed("winall");
    edit_lib(&mut h, &lib, "F1");
    menu(&mut h, "Window", "Close All");
    assert!(h.state().project.is_some(), "not before the answer");
    click(&mut h, "Don't Save");
    assert!(open(&h).is_empty() && h.state().project.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn project_commands_leave_the_free_documents_alone() {
    let (mut h, dir, asm, lib) = mixed("prj");
    edit_asm(&mut h, &dir, &asm);
    edit_lib(&mut h, &lib, "F1");
    context(&mut h, "Demo.PrjPcb project", "Close Project Documents");
    assert!(h.state().close_prompt.is_none());
    assert_eq!(open(&h), ["Sys.TrMbd", "Lib.TrHlib"]);
    // another project replaces the open one
    let prj2 = tr_io_refeda::sample::write_sample_project(&dir.join("other")).unwrap();
    h.state_mut().open_input(&prj2.to_string_lossy()).unwrap();
    run(&mut h);
    assert_eq!(h.state().project.as_ref().unwrap().file, prj2);
    assert_eq!(open(&h), ["Sys.TrMbd", "Lib.TrHlib"]);
    context(&mut h, "Demo.PrjPcb project", "Close Project");
    assert!(h.state().project.is_none() && h.state().close_prompt.is_none());
    assert_eq!(open(&h), ["Sys.TrMbd", "Lib.TrHlib"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The window's close button with only an assembly modified: before, the program ended without a question.
#[test]
fn window_close_button_and_exit_ask_for_the_free_documents() {
    let (mut h, dir, asm, lib) = free_only("exit");
    edit_asm(&mut h, &dir, &asm);
    h.input_mut()
        .viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .events
        .push(egui::ViewportEvent::Close);
    run(&mut h);
    assert!(asks(&h, "Sys.TrMbd"));
    assert!(h.state().requests.is_empty());
    click(&mut h, "Cancel");
    assert!(h.state().requests.is_empty());
    edit_lib(&mut h, &lib, "F1");
    menu(&mut h, "File", "Exit");
    assert!(asks(&h, "Lib.TrHlib"));
    click(&mut h, "Save");
    assert!(asks(&h, "Sys.TrMbd"));
    assert!(h.state().requests.is_empty(), "one question is still open");
    click(&mut h, "Don't Save");
    assert!(h.state().requests.contains(&AppRequest::Exit));
    assert_eq!(families(&lib), ["F1"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A cell still being edited: the typed value is taken before the question; a refused one is never lost silently.
#[test]
fn a_cell_being_typed_is_taken_or_stops_the_save() {
    let (mut h, dir, asm, lib) = free_only("typed");
    edit_lib(&mut h, &lib, "F1");
    assert!(h.state_mut().save_harness(&lib));
    let begin = |h: &mut H, col: Col, text: &str| {
        let d = h.state_mut().harness_docs.get_mut(&lib).unwrap();
        let row = d.lib.families[0].id;
        d.begin_edit(Table::Families, row, col);
        d.edit.as_mut().unwrap().text = text.into();
        run(h);
    };
    begin(&mut h, Col::Name, "F2");
    menu(&mut h, "Window", "Close Documents");
    assert!(asks(&h, "Lib.TrHlib"));
    click(&mut h, "Cancel");
    assert_eq!(h.state().harness_docs[&lib].lib.families[0].name, "F2");
    assert!(h.state_mut().save_harness(&lib));
    // a refused value: asked although nothing else changed; Save cannot write it and stops the command
    begin(&mut h, Col::Pitch, "wide");
    menu(&mut h, "Window", "Close Documents");
    assert!(asks(&h, "Lib.TrHlib"));
    let lines = h.state().messages.len();
    click(&mut h, "Save");
    assert_eq!(open(&h), ["Sys.TrMbd", "Lib.TrHlib"], "nothing closed");
    assert!(h.state().messages.len() > lines, "the reason is reported");
    assert!(h.state().harness_docs[&lib].edit.is_some());
    assert!(h.state().assembly_docs.contains_key(&asm));
    // Don't Save drops it
    menu(&mut h, "Window", "Close Documents");
    click(&mut h, "Don't Save");
    assert!(open(&h).is_empty());
    assert_eq!(families(&lib), ["F2"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The same for a refused placement of an assembly's board (its text stays red in Properties).
#[test]
fn a_refused_placement_asks_and_stops_the_save() {
    let (mut h, dir, asm, _) = free_only("place");
    edit_asm(&mut h, &dir, &asm);
    assert!(h.state_mut().save_assembly(&asm));
    let d = h.state_mut().assembly_docs.get_mut(&asm).unwrap();
    let id = d.rows()[0];
    d.select_board(id);
    d.set_placement_text(id, Field::Origin(Axis::X), "abc")
        .unwrap_err();
    assert!(!d.is_dirty());
    run(&mut h);
    context(&mut h, "Sys.TrMbd assembly", "Close Sys.TrMbd");
    assert!(asks(&h, "Sys.TrMbd"));
    click(&mut h, "Save");
    assert!(h.state().assembly_docs.contains_key(&asm));
    let last = h.state().messages.last().unwrap();
    assert!(
        last.contains("Sys.TrMbd not saved") && last.contains("abc"),
        "{last}"
    );
    context(&mut h, "Sys.TrMbd assembly", "Close Sys.TrMbd");
    click(&mut h, "Don't Save");
    assert!(h.state().assembly_docs.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failed_save_stops_the_rest() {
    let (mut h, dir, asm, lib) = free_only("fail");
    edit_asm(&mut h, &dir, &asm);
    edit_lib(&mut h, &lib, "F1");
    // a folder in place of the file: it cannot be written
    std::fs::remove_file(&asm).unwrap();
    std::fs::create_dir(&asm).unwrap();
    menu(&mut h, "Window", "Close All");
    assert!(asks(&h, "Sys.TrMbd"));
    let lines = h.state().messages.len();
    click(&mut h, "Save");
    assert!(h.state().close_prompt.is_none(), "the command stopped");
    assert!(h.state().messages.len() > lines, "the reason is reported");
    assert_eq!(open(&h), ["Sys.TrMbd", "Lib.TrHlib"]);
    assert!(h.state().assembly_docs[&asm].is_dirty());
    assert!(families(&lib).is_empty(), "the library was not asked about");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn files_of_the_same_name_are_two_documents() {
    let dir = temp("twice");
    let (a, b) = (dir.join("left"), dir.join("right"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    let mut app = TracetiumApp::new();
    let ka = app.new_harness(&a, "Lib").unwrap();
    let kb = app.new_harness(&b, "Lib").unwrap();
    let mut h = harness(app);
    // the rows show their folders
    h.get_by_label("left");
    h.get_by_label("right");
    edit_lib(&mut h, &kb, "F1");
    let rows: Vec<_> = h
        .get_all_by_label("Lib.TrHlib harness library")
        .map(|n| n.rect().center())
        .collect();
    assert_eq!(rows.len(), 2);
    h.state_mut().close_harness(&ka);
    run(&mut h);
    assert!(
        h.state().close_prompt.is_none(),
        "the left one is unmodified"
    );
    assert_eq!(h.state().harness_docs.keys().collect::<Vec<_>>(), [&kb]);
    assert!(h.state().open_tabs().contains(&Tab::HarnessLib(kb)));
    assert!(h.query_by_label("right").is_none(), "one name: no folder");
    let _ = std::fs::remove_dir_all(&dir);
}

/// × and a middle-click on a tab take the same way as the menus.
#[test]
fn middle_click_on_a_tab_asks_and_drops_the_document() {
    let (mut h, dir, asm, lib) = free_only("middle");
    edit_asm(&mut h, &dir, &asm);
    let middle = |h: &mut H, label: &str| {
        let pos = h.get_by_label(label).rect().center();
        h.event(egui::Event::PointerMoved(pos));
        h.run();
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Middle,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            h.run();
        }
        run(h);
    };
    middle(&mut h, "Lib.TrHlib tab");
    assert!(!h.state().harness_docs.contains_key(&lib));
    middle(&mut h, "Sys.TrMbd tab");
    assert!(asks(&h, "Sys.TrMbd"));
    click(&mut h, "Don't Save");
    assert!(open(&h).is_empty() && h.state().assembly_docs.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn folder_close_all_closes_only_its_own_documents() {
    let (mut h, dir, asm, lib) = mixed("folder");
    for d in ["Top.SchDoc", "Demo.PcbDoc", "Sample.SchLib", "Demo.OutJob"] {
        h.state_mut().open_document(d);
    }
    run(&mut h);
    edit_child(&mut h);
    // folded or not, the folder means the same documents
    click(&mut h, "Source Documents");
    context(&mut h, "Source Documents", "Close All");
    assert!(asks(&h, CHILD));
    click(&mut h, "Cancel");
    assert_eq!(open(&h).len(), 7, "Cancel keeps all");
    context(&mut h, "Source Documents", "Close All");
    click(&mut h, "Don't Save");
    assert_eq!(
        open(&h),
        ["Sys.TrMbd", "Lib.TrHlib", "Sample.SchLib", "Demo.OutJob"]
    );
    context(&mut h, "Other Documents", "Close All");
    assert_eq!(open(&h), ["Sys.TrMbd", "Lib.TrHlib"]);
    // nothing of the folder is open: the entry stays, disabled
    h.get_by_label("Source Documents").click_secondary();
    run(&mut h);
    assert!(h.get_by_label("Close All").accesskit_node().is_disabled());
    h.key_press(egui::Key::Escape);
    run(&mut h);
    edit_lib(&mut h, &lib, "F1");
    edit_asm(&mut h, &dir, &asm);
    context(&mut h, "Free Documents", "Close All");
    click(&mut h, "Save");
    click(&mut h, "Save");
    assert!(open(&h).is_empty() && h.state().project.is_some());
    assert_eq!(families(&lib), ["F1"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// With no project document open, Close All of Free Documents and Close All Documents ask in the same order.
#[test]
fn folder_and_global_command_ask_in_the_same_order() {
    let (mut h, dir, asm, lib) = free_only("order");
    // tab order library, assembly (the panel lists the assembly first)
    h.state_mut().close_assembly(&asm);
    h.state_mut().open_assembly(Path::new(&asm)).unwrap();
    edit_asm(&mut h, &dir, &asm);
    edit_lib(&mut h, &lib, "F1");
    context(&mut h, "Free Documents", "Close All");
    let by_folder = h.state().close_prompt.clone().unwrap();
    click(&mut h, "Cancel");
    menu(&mut h, "Window", "Close Documents");
    assert_eq!(h.state().close_prompt.as_ref(), Some(&by_folder));
    assert_eq!(
        by_folder.docs,
        [Tab::HarnessLib(lib.clone()), Tab::Assembly(asm.clone())]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The question does not block the windows behind it: a document modified while it is open is asked about as well.
#[test]
fn a_change_made_during_the_question_is_asked_about_before_the_exit() {
    let (mut h, dir, asm, lib) = mixed("meanwhile");
    edit_asm(&mut h, &dir, &asm);
    menu(&mut h, "File", "Exit");
    assert!(asks(&h, "Sys.TrMbd"));
    edit_lib(&mut h, &lib, "F1");
    edit_child(&mut h);
    click(&mut h, "Don't Save");
    assert!(h.state().requests.is_empty(), "two documents are modified");
    assert!(asks(&h, "Lib.TrHlib"));
    click(&mut h, "Save");
    assert!(asks(&h, CHILD));
    click(&mut h, "Don't Save");
    assert!(h.state().requests.contains(&AppRequest::Exit));
    assert_eq!(families(&lib), ["F1"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Close Project with a sheet that has no tab, modified during the question.
#[test]
fn close_project_asks_for_a_sheet_without_a_tab_modified_during_the_question() {
    let (mut h, dir, asm, _) = mixed("notab");
    edit_asm(&mut h, &dir, &asm);
    let tab = Tab::Document(CHILD.into());
    let at = h.state().dock().find_tab(&tab).unwrap();
    h.state_mut().dock_mut().remove_tab(at);
    run(&mut h);
    menu(&mut h, "Window", "Close All");
    assert!(asks(&h, "Sys.TrMbd"));
    edit_child(&mut h);
    click(&mut h, "Don't Save");
    assert!(h.state().project.is_some() && asks(&h, CHILD));
    let _ = std::fs::remove_dir_all(&dir);
}

fn enter(h: &mut H, pressed: bool) {
    h.event(egui::Event::Key {
        key: egui::Key::Enter,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
}

/// Enter on the menu entry runs the command; the same press, still held, answers nothing.
#[test]
fn the_enter_that_runs_the_command_does_not_answer_the_question() {
    let (mut h, dir, asm, lib) = mixed("menukey");
    edit_asm(&mut h, &dir, &asm);
    edit_lib(&mut h, &lib, "F1");
    let before = std::fs::read(&asm).unwrap();
    h.get_by_label("Window").click();
    h.run();
    h.get_by_label("Close Documents").focus();
    h.run();
    for _ in 0..5 {
        // a held key: egui marks every press after the first as a repeat
        enter(&mut h, true);
        h.step();
    }
    assert!(asks(&h, "Sys.TrMbd"));
    assert_eq!(std::fs::read(&asm).unwrap(), before);
    // released and pressed again: Save, once
    enter(&mut h, false);
    h.step();
    for _ in 0..5 {
        enter(&mut h, true);
        h.step();
    }
    assert_ne!(std::fs::read(&asm).unwrap(), before);
    assert!(asks(&h, "Lib.TrHlib"), "one press answers one question");
    assert!(families(&lib).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Enter and Esc in a text field behind the question belong to the field.
#[test]
fn enter_in_a_field_behind_the_question_does_not_answer_it() {
    let (mut h, dir, asm, lib) = free_only("behind");
    edit_asm(&mut h, &dir, &asm);
    edit_lib(&mut h, &lib, "F1");
    let before = std::fs::read(&asm).unwrap();
    h.state_mut().close_assembly(&asm);
    run(&mut h);
    assert!(asks(&h, "Sys.TrMbd"));
    for key in [egui::Key::Enter, egui::Key::Escape] {
        let d = h.state_mut().harness_docs.get_mut(&lib).unwrap();
        let row = d.lib.families[0].id;
        d.begin_edit(Table::Families, row, Col::Name);
        run(&mut h);
        assert!(h.ctx.text_edit_focused(), "the cell has the keyboard");
        h.key_press(key);
        run(&mut h);
        assert!(asks(&h, "Sys.TrMbd"), "{key:?} did not answer");
        h.state_mut().harness_docs.get_mut(&lib).unwrap().edit = None;
        run(&mut h);
    }
    assert_eq!(std::fs::read(&asm).unwrap(), before);
    // without a field the key answers
    h.key_press(egui::Key::Escape);
    run(&mut h);
    assert!(h.state().close_prompt.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A refused placement together with a designator still being typed: the refusal is not lost.
#[test]
fn a_typed_designator_does_not_hide_a_refused_placement() {
    let (mut h, dir, asm, _) = free_only("both");
    edit_asm(&mut h, &dir, &asm);
    assert!(h.state_mut().save_assembly(&asm));
    let d = h.state_mut().assembly_docs.get_mut(&asm).unwrap();
    let id = d.rows()[0];
    d.begin_rename(id);
    d.rename.as_mut().unwrap().text = "MB7".into();
    d.set_placement_text(id, Field::Origin(Axis::X), "abc")
        .unwrap_err();
    h.state_mut().close_assembly(&asm);
    h.step();
    assert!(h.state().close_prompt.is_some());
    h.state_mut().answer_close_prompt(Some(true));
    assert!(h.state().assembly_docs.contains_key(&asm), "stays open");
    let last = h.state().messages.last().unwrap();
    assert!(
        last.contains("Sys.TrMbd not saved") && last.contains("abc"),
        "{last}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
