//! QUEUE Q-094 – auto save, Recover and File › Save Copy As on a KiCad project: a modified sheet / board is copied
//! into `.tracetium-recovery` as the text File › Save would write (the file's own text, patched), the document's own
//! file is untouched; after a "kill" the project offers Recover Documents and Restore puts the copy in place (the
//! replaced file kept); while the other program holds the document Restore waits and the copy stays. The File menu
//! offers Save Copy As… for a KiCad document and shows Save As… disabled.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_ui::saveas::SaveMode;
use tr_ui::TracetiumApp;

const SHEET: &str = "load.kicad_sch";
const BOARD: &str = "demo.kicad_pcb";

/// The synthetic two-sheet project of the tr-io-kicad fixtures with a project file and a board, LF line ends.
fn sample(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-autosave-kicad-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures");
    let lf = |f: PathBuf| std::fs::read_to_string(f).unwrap().replace("\r\n", "\n");
    for f in ["demo.kicad_sch", "load.kicad_sch"] {
        std::fs::write(dir.join(f), lf(src.join("demo7").join(f))).unwrap();
    }
    std::fs::write(
        dir.join("demo.kicad_pcb"),
        lf(src.join("board7/board.kicad_pcb")),
    )
    .unwrap();
    std::fs::write(
        dir.join("demo.kicad_pro"),
        "{\n  \"meta\": {\n    \"filename\": \"demo.kicad_pro\",\n    \"version\": 1\n  }\n}\n",
    )
    .unwrap();
    dir.join("demo.kicad_pro")
}

fn harness(prj: &Path, docs: &[&str]) -> Harness<'static, TracetiumApp> {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    for d in docs {
        app.open_document(d);
    }
    app.autosave.prefs.autosave_minutes = 0.05;
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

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

/// Give R4 of the child sheet the value 5k6 (one undo step; the document becomes modified).
fn edit(h: &mut Harness<'static, TracetiumApp>) {
    let ed = h
        .state_mut()
        .project
        .as_mut()
        .unwrap()
        .editor(SHEET)
        .unwrap();
    let id = ed
        .sheet
        .objects
        .iter()
        .find(|o| o.name == "Comment" && o.text == "4k7")
        .unwrap()
        .id;
    ed.modify(id, "Value", |o| o.text = "5k6".into());
    h.run();
}

fn has_value(file: &Path, v: &str) -> bool {
    let f = tr_io_kicad::sch_read::read_sch_bytes(SHEET, std::fs::read(file).unwrap()).unwrap();
    f.sheet
        .objects
        .iter()
        .any(|o| o.name == "Comment" && o.text == v)
}

#[test]
fn a_modified_kicad_sheet_is_copied_and_restored_after_a_kill() {
    let prj = sample("restore");
    let dir = prj.parent().unwrap().to_path_buf();
    let original = std::fs::read(dir.join(SHEET)).unwrap();
    let mut h = harness(&prj, &[SHEET]);
    edit(&mut h);
    assert!(
        wait_message(&mut h, "Auto-saved 1 document (load.kicad_sch)", 3000),
        "{:?}",
        h.state().messages
    );
    let copies = tr_ui::autosave::copies(&prj);
    let copy = copies.get(SHEET).expect("a copy of the sheet").clone();
    assert!(copy.starts_with(dir.join(".tracetium-recovery")));
    assert!(
        std::fs::read(dir.join(SHEET)).unwrap() == original,
        "the document's own file is untouched"
    );
    // the copy is a KiCad sheet of the same format: the original text with one changed line
    let ct = std::fs::read_to_string(&copy).unwrap();
    let ot = String::from_utf8(original.clone()).unwrap();
    assert_eq!(ct.lines().count(), ot.lines().count());
    assert_eq!(
        ct.lines().zip(ot.lines()).filter(|(a, b)| a != b).count(),
        1
    );
    assert!(has_value(&copy, "5k6"), "the copy holds the change");
    // "kill": the program ends without closing the project
    drop(h);
    assert!(copy.is_file(), "a kill leaves the copy");
    // the other program has the sheet open: Restore waits, the copy stays for the next opening
    let lock = dir.join("~load.kicad_sch.lck");
    std::fs::write(&lock, r#"{"hostname":"otherpc","username":"alice"}"#).unwrap();
    let mut h = harness(&prj, &[]);
    h.run();
    h.get_by_label("Recover Documents");
    h.get_by_label("Restore").click();
    h.run();
    h.run();
    assert!(
        h.state().messages.iter().any(|m| m
            .starts_with("Not restored – load.kicad_sch: open in KiCad (user alice on otherpc)")),
        "{:?}",
        h.state().messages
    );
    assert!(std::fs::read(dir.join(SHEET)).unwrap() == original);
    assert!(copy.is_file());
    assert_eq!(
        tr_ui::autosave::copies(&prj).len(),
        1,
        "the copy is still listed"
    );
    drop(h);
    std::fs::remove_file(&lock).unwrap();
    // free again: Restore puts the copy in place
    let mut h = harness(&prj, &[]);
    h.run();
    h.get_by_label("Recover Documents");
    h.get_by_label("Restore").click();
    h.run();
    h.run();
    assert!(h.state().recover.is_none());
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.starts_with("Restored load.kicad_sch from the auto-saved copy")),
        "{:?}",
        h.state().messages
    );
    assert!(std::fs::read_to_string(dir.join(SHEET)).unwrap() == ct);
    let backup = dir
        .join(".tracetium-recovery")
        .join("load.kicad_sch.before-restore");
    assert!(
        std::fs::read(&backup).unwrap() == original,
        "the replaced file is kept"
    );
    assert!(tr_ui::autosave::copies(&prj).is_empty());
    // the sheet opens from the restored file, not modified
    h.state_mut().open_document(SHEET);
    h.run();
    let p = h.state().project.as_ref().unwrap();
    assert!(!p.is_dirty(SHEET));
    let s = &p.sheets[SHEET].as_ref().unwrap().sheet;
    assert!(s
        .objects
        .iter()
        .any(|o| o.name == "Comment" && o.text == "5k6"));
}

#[test]
fn a_modified_kicad_board_is_copied_and_save_drops_the_copy() {
    let prj = sample("board");
    let dir = prj.parent().unwrap().to_path_buf();
    let original = std::fs::read(dir.join(BOARD)).unwrap();
    let mut h = harness(&prj, &[BOARD]);
    {
        let ed = h
            .state_mut()
            .project
            .as_mut()
            .unwrap()
            .board_editor(BOARD)
            .unwrap();
        let id = tr_model::ObjectId::from(ed.board.components().iter().next().unwrap().id);
        ed.move_by(&[id], tr_model::units::Point::new(2_000_000, 0), "Move");
    }
    h.run();
    assert!(
        wait_message(&mut h, "Auto-saved 1 document (demo.kicad_pcb)", 3000),
        "{:?}",
        h.state().messages
    );
    let copy = tr_ui::autosave::copies(&prj)[BOARD].clone();
    assert!(std::fs::read(dir.join(BOARD)).unwrap() == original);
    let cb = tr_io_kicad::pcb_read::read_pcb_bytes(BOARD, std::fs::read(&copy).unwrap()).unwrap();
    let ob = tr_io_kicad::pcb_read::read_pcb_bytes(BOARD, original.clone()).unwrap();
    assert_eq!(cb.version, ob.version, "same format version");
    assert_ne!(
        cb.board.components().iter().next().unwrap().position,
        ob.board.components().iter().next().unwrap().position,
        "the copy holds the move"
    );
    // File › Save: the file gets the same text, the copy goes
    let text = std::fs::read(&copy).unwrap();
    h.state_mut().save_interactive(BOARD);
    for _ in 0..5 {
        h.run();
    }
    assert!(std::fs::read(dir.join(BOARD)).unwrap() == text);
    assert!(tr_ui::autosave::copies(&prj).is_empty(), "saved → no copy");
}

#[test]
fn file_menu_offers_the_copy_and_shows_save_as_disabled() {
    let prj = sample("menu");
    let dir = prj.parent().unwrap().to_path_buf();
    let mut h = harness(&prj, &[SHEET]);
    h.state_mut().autosave.suspended = true;
    edit(&mut h);
    h.get_by_label("File").click();
    h.run();
    assert!(
        egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_label("Save As…")).is_disabled()
    );
    assert!(
        !egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_label("Save Copy As…"))
            .is_disabled()
    );
    h.get_by_label("Save Copy As…").click();
    h.run();
    let w = h.state().save_as.clone().expect("the window");
    assert_eq!(w.mode, SaveMode::Copy);
    assert!(w.path.ends_with("load.kicad_sch"), "{}", w.path);
    // the prefilled name exists; another format is refused by name; a free .kicad_sch name saves
    assert!(h
        .state_mut()
        .confirm_save_as()
        .unwrap_err()
        .contains("already exists"));
    h.state_mut().save_as.as_mut().unwrap().path = dir.join("x.SchDoc").display().to_string();
    assert_eq!(
        h.state_mut().confirm_save_as().unwrap_err(),
        "The file name must end in .kicad_sch"
    );
    h.state_mut().save_as.as_mut().unwrap().path = dir.join("copy.kicad_sch").display().to_string();
    let m = h.state_mut().confirm_save_as().unwrap();
    assert!(m.starts_with("Saved a copy of load.kicad_sch as "), "{m}");
    assert!(dir.join("copy.kicad_sch").is_file());
    assert!(h.state().save_as.is_none());
    // the command Save As (shortcut / first save paths) gives the sentence instead of a window
    h.state_mut().open_save_as(SHEET, SaveMode::SaveAs);
    assert!(h.state().save_as.is_none());
    assert!(h
        .state()
        .messages
        .last()
        .unwrap()
        .starts_with("Save As – load.kicad_sch: a KiCad sheet is found by the file name stored in its sheet symbol"));
}

/// A renamed field reaches the file; a lock, which a KiCad sheet cannot hold, is named in the message of the save.
#[test]
fn a_renamed_field_is_saved_and_a_lock_is_named_in_the_message() {
    let prj = sample("field");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(SHEET);
    let p = app.project.as_mut().unwrap();
    let ed = p.editor(SHEET).unwrap();
    let r4 = ed
        .sheet
        .of_kind(tr_model::sch::SchKind::Component)
        .next()
        .unwrap()
        .id;
    tr_ui::place::add_parameter(ed, r4, "MPN", "RC-4k7", false).unwrap();
    let said = p.save(SHEET).unwrap();
    assert!(said.contains("0 changed, 1 added, 0 removed"), "{said}");
    let ed = p.editor(SHEET).unwrap();
    let id = ed
        .sheet
        .objects
        .iter()
        .find(|o| o.name == "MPN")
        .unwrap()
        .id;
    tr_ui::place::rename_parameter(ed, id, "Part No").unwrap();
    tr_ui::place::set_parameter_locked(ed, id, true).unwrap();
    let said = p.save(SHEET).unwrap();
    assert!(said.contains("1 changed, 0 added, 0 removed"), "{said}");
    assert!(said.contains("1 changed lock is not in the file"), "{said}");
    let text = std::fs::read_to_string(prj.with_file_name(SHEET)).unwrap();
    assert!(text.contains("(property \"Part No\" \"RC-4k7\""));
    assert!(!text.contains("\"MPN\""));
    let _ = std::fs::remove_dir_all(prj.parent().unwrap());
}
