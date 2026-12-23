//! QUEUE Q-072 – auto save + recovery: Tools › Preferences… sets the interval (minutes, decimals allowed) or switches
//! auto save off; a modified board is copied into `.tracetium-recovery` beside the project (the document's own file is
//! untouched); File › Save drops the copy; a program that ends without closing (kill) leaves it, and opening the
//! project again offers it in Recover Documents – Restore puts it in place (the replaced file kept as
//! `<name>.before-restore`), Discard deletes it, Later keeps it for the next opening.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn sample(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-autosave-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap()
}

fn harness(prj: &Path) -> Harness<'static, TracetiumApp> {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn has_text(h: &Harness<'static, TracetiumApp>, t: &str) -> bool {
    h.query_all(egui_kittest::kittest::By::new().label_contains(t))
        .next()
        .is_some()
}

/// Tools › Preferences…: interval `minutes` (and on / off).
fn set_prefs(h: &mut Harness<'static, TracetiumApp>, minutes: &str, on: bool) {
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label("Preferences…").click();
    h.run();
    h.get_by_label("Preferences");
    if h.state().autosave.prefs.autosave != on {
        h.get_by_label("Auto save modified documents").click();
        h.run();
    }
    // the minutes field by its name (Preferences has more text fields since Q-216 ph3)
    let f = h.get_by_label("Auto save minutes field");
    f.click();
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.event(egui::Event::Text(minutes.into()));
    h.run();
    h.get_by_label("OK").click();
    h.run();
    h.run();
}

/// A change on the board: a fill placed through the API as one undo step (the document becomes modified).
fn modify(h: &mut Harness<'static, TracetiumApp>) {
    let ed = h
        .state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap();
    ed.edit_with("Place Fill", |b| {
        b.add_fill(
            tr_model::Layer::Copper(0),
            Point::new(mil(100.0), mil(100.0)),
            Point::new(mil(200.0), mil(150.0)),
            0.0,
            None,
        );
    });
    h.run();
}

/// Run frames (simulated 5 ms each) until a message starting with `prefix` appears; the copy is written on a worker
/// thread, so real time passes too.
fn wait_message(h: &mut Harness<'static, TracetiumApp>, prefix: &str, frames: usize) -> bool {
    for _ in 0..frames {
        h.run();
        if h.state().messages.iter().any(|m| m.starts_with(prefix)) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    false
}

fn fills(prj: &Path) -> usize {
    let b = std::fs::read(prj.parent().unwrap().join(DOC)).unwrap();
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes("t", &b).unwrap();
    board.fills().len()
}

#[test]
fn autosave_copy_then_kill_then_restore() {
    let prj = sample("restore");
    let dir = prj.parent().unwrap().to_path_buf();
    let original = std::fs::read(dir.join(DOC)).unwrap();
    let mut h = harness(&prj);
    set_prefs(&mut h, "0.05", true);
    assert_eq!(h.state().autosave.prefs.autosave_minutes, 0.05);
    modify(&mut h);
    assert!(wait_message(
        &mut h,
        "Auto-saved 1 document (Demo.PcbDoc)",
        3000
    ));
    let copies = tr_ui::autosave::copies(&prj);
    let copy = copies.get(DOC).expect("a copy of the board");
    assert!(copy.starts_with(dir.join(".tracetium-recovery")));
    assert_eq!(
        std::fs::read(dir.join(DOC)).unwrap(),
        original,
        "the document's own file is untouched"
    );
    let (cb, _) =
        tr_io_refeda::pcbdoc::read_pcbdoc_bytes("t", &std::fs::read(copy).unwrap()).unwrap();
    assert_eq!(cb.fills().len(), 1, "the copy holds the change");
    // "kill": the program ends without closing the project
    drop(h);
    assert!(copy.is_file(), "a kill leaves the copy");
    let mut h = harness(&prj);
    h.run();
    h.get_by_label("Recover Documents");
    assert!(has_text(&h, "auto-saved less than a minute ago"));
    h.get_by_label("Restore").click();
    h.run();
    h.run();
    assert!(h.state().recover.is_none());
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.starts_with("Restored Demo.PcbDoc from the auto-saved copy")));
    assert_eq!(fills(&prj), 1, "the restored file has the change");
    // the open board was reloaded from it
    h.run();
    let b = h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone();
    assert_eq!(b.fills().len(), 1);
    let backup = dir
        .join(".tracetium-recovery")
        .join("Demo.PcbDoc.before-restore");
    assert_eq!(
        std::fs::read(&backup).unwrap(),
        original,
        "the replaced file is kept"
    );
    assert!(tr_ui::autosave::copies(&prj).is_empty());
}

#[test]
fn save_drops_the_copy_discard_and_later() {
    let prj = sample("discard");
    let mut h = harness(&prj);
    set_prefs(&mut h, "0.05", true);
    modify(&mut h);
    assert!(wait_message(&mut h, "Auto-saved 1 document", 3000));
    assert_eq!(tr_ui::autosave::copies(&prj).len(), 1);
    // File › Save: the copy goes
    h.state_mut().save_interactive(DOC);
    for _ in 0..5 {
        h.run();
    }
    assert!(tr_ui::autosave::copies(&prj).is_empty(), "saved → no copy");
    // modify again, copy, kill, Later keeps it, Discard deletes it
    modify(&mut h);
    h.state_mut().messages.clear();
    assert!(wait_message(&mut h, "Auto-saved 1 document", 3000));
    drop(h);
    let mut h = harness(&prj);
    h.run();
    h.get_by_label("Later").click();
    h.run();
    assert!(h.state().recover.is_none());
    assert_eq!(
        tr_ui::autosave::copies(&prj).len(),
        1,
        "Later keeps the copy"
    );
    // closing normally keeps an unanswered copy too
    h.state_mut().close_project_now();
    h.run();
    assert_eq!(tr_ui::autosave::copies(&prj).len(), 1);
    drop(h);
    let mut h = harness(&prj);
    h.run();
    h.get_by_label("Discard").click();
    h.run();
    assert!(
        tr_ui::autosave::copies(&prj).is_empty(),
        "Discard deletes it"
    );
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m == "Discarded the auto-saved copy of Demo.PcbDoc"));
}

#[test]
fn switched_off_writes_nothing_and_a_normal_close_drops_copies() {
    let prj = sample("off");
    let mut h = harness(&prj);
    set_prefs(&mut h, "0.05", false);
    assert!(!h.state().autosave.prefs.autosave);
    modify(&mut h);
    assert!(!wait_message(&mut h, "Auto-saved", 1500), "off: no copy");
    assert!(tr_ui::autosave::copies(&prj).is_empty());
    // on again: a copy, then Close Project (Don't save path) drops it
    set_prefs(&mut h, "0.05", true);
    assert!(wait_message(&mut h, "Auto-saved 1 document", 3000));
    assert_eq!(tr_ui::autosave::copies(&prj).len(), 1);
    h.state_mut().close_project_now();
    h.run();
    assert!(tr_ui::autosave::copies(&prj).is_empty());
    assert!(
        !prj.parent().unwrap().join(".tracetium-recovery").exists(),
        "empty folder removed"
    );
    // a refused interval keeps the window with a message
    let prj2 = sample("bad");
    h.state_mut().open_project(&prj2).unwrap();
    h.run();
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label("Preferences…").click();
    h.run();
    // the minutes field by its name (Preferences has more text fields since Q-216 ph3)
    let f = h.get_by_label("Auto save minutes field");
    f.click();
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.event(egui::Event::Text("0".into()));
    h.run();
    h.get_by_label("OK").click();
    h.run();
    assert!(has_text(&h, "Enter minutes between 0.05 and 120"));
}
