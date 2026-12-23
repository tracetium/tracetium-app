//! QUEUE Q-013 (P-env-0175): File › Save As… replaces the project member with the new copy (relative path inside the
//! project folder tree, absolute outside), File › Save Copy As… writes a copy without relinking; the first File › Save
//! of a never-saved document asks for the name. Synthetic sample, no private data.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};
use tr_ui::adddoc::NewDocKind;
use tr_ui::saveas::SaveMode;
use tr_ui::TracetiumApp;

fn sample(tag: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let base = std::env::temp_dir().join(format!("tr-ui-saveas-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let prj = tr_io_refeda::sample::write_sample_project(&base.join("prj")).unwrap();
    (base, prj)
}

fn harness(app: TracetiumApp) -> Harness<'static, TracetiumApp> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn prj_text(prj: &std::path::Path) -> String {
    String::from_utf8_lossy(&std::fs::read(prj).unwrap()).to_string()
}

fn move_note(h: &mut Harness<'static, TracetiumApp>, doc: &str) {
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.editor(doc).unwrap();
    let f = ed.sheet.of_kind(SchKind::TextFrame).next().unwrap().clone();
    ed.move_by(&[f.id], Point::new(mil(100.0), 0), "Move");
    h.run();
}

/// Clicks the window's Save button once its place on screen no longer changes: the window sizes itself to the line
/// under the field, and a click aimed at last frame's rect misses while it still moves (Windows CI, desktop runs
/// 43576976250 and 43577655140).
fn click_save_when_settled(h: &mut Harness<'static, TracetiumApp>) {
    h.run();
    let mut last = h.get_by_label("Save").rect();
    let mut still = 0;
    for _ in 0..40 {
        h.step();
        let r = h.get_by_label("Save").rect();
        if r == last {
            still += 1;
            if still >= 3 {
                break;
            }
        } else {
            still = 0;
            last = r;
        }
    }
    h.get_by_label("Save").click();
    h.run();
}

/// What the app said and what the Save As window shows – failure text of the save assertions.
fn save_state(h: &Harness<'static, TracetiumApp>) -> String {
    format!(
        "messages: {:?}\nwindow: {:?}",
        h.state().messages.iter().rev().take(5).collect::<Vec<_>>(),
        h.state()
            .save_as
            .as_ref()
            .map(|w| (w.path.clone(), w.error.clone()))
    )
}

fn tab_titles(h: &Harness<'static, TracetiumApp>) -> Vec<String> {
    h.state()
        .open_tabs()
        .iter()
        .map(|t| t.title().to_string())
        .collect()
}

/// Save As into a sub-folder of the project: the new file holds the edit, the old file stays unchanged on disk, the
/// project file lists `Sub\Child2.SchDoc` instead of `Child.SchDoc`, the tab continues as Child2.SchDoc (not modified).
#[test]
fn save_as_inside_the_project_tree_relinks_with_a_relative_path() {
    let (base, prj) = sample("rel");
    let dir = prj.parent().unwrap().to_path_buf();
    std::fs::create_dir_all(dir.join("Sub")).unwrap();
    let old_bytes = std::fs::read(dir.join("Child.SchDoc")).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Child.SchDoc");
    let mut h = harness(app);
    move_note(&mut h, "Child.SchDoc");
    // File › Save As…
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save As…").click();
    h.run();
    assert!(h.state().save_as.is_some());
    // the prefilled path is the existing file → refused, Save disabled
    assert!(h.query_by_label_contains("already exists").is_some());
    let target = dir.join("Sub").join("Child2.SchDoc");
    h.state_mut().save_as.as_mut().unwrap().path = target.to_string_lossy().to_string();
    h.run();
    assert!(h
        .query_by_label("In the project as: Sub\\Child2.SchDoc")
        .is_some());
    click_save_when_settled(&mut h);
    h.run();
    assert!(
        h.state().save_as.is_none(),
        "window closed: {}",
        save_state(&h)
    );
    assert!(target.is_file());
    assert_eq!(
        std::fs::read(dir.join("Child.SchDoc")).unwrap(),
        old_bytes,
        "old file kept"
    );
    let t = prj_text(&prj);
    assert!(
        t.contains("[Document2]\r\nDocumentPath=Sub\\Child2.SchDoc\r\n"),
        "{t}"
    );
    assert!(!t.contains("DocumentPath=Child.SchDoc"));
    let key = "Sub\\Child2.SchDoc";
    assert!(
        tab_titles(&h).iter().any(|t| t == "Child2.SchDoc"),
        "{:?}",
        tab_titles(&h)
    );
    assert!(!tab_titles(&h).iter().any(|t| t == "Child.SchDoc"));
    let p = h.state().project.as_ref().unwrap();
    assert!(!p.is_dirty(key));
    assert!(p.sheets.contains_key(key) && !p.sheets.contains_key("Child.SchDoc"));
    // the new file holds the moved note; reopened, the project loads it
    let moved = tr_io_refeda::schdoc::read_schdoc(&target).unwrap();
    let orig = tr_io_refeda::schdoc::read_schdoc_bytes("Child.SchDoc", &old_bytes).unwrap();
    let fx = |s: &tr_model::sch::Sheet| s.of_kind(SchKind::TextFrame).next().unwrap().location;
    assert_eq!(fx(&moved), fx(&orig) + Point::new(mil(100.0), 0));
    let mut p2 = tr_ui::project::OpenProject::open(&prj).unwrap();
    assert!(p2.load(key).is_ok());
    let _ = std::fs::remove_dir_all(&base);
}

/// Save As outside the project folder: the project file keeps the ABSOLUTE path. Save Copy As: a copy with the edit,
/// project and open document unchanged (still modified).
#[test]
fn save_as_outside_is_absolute_and_save_copy_as_does_not_relink() {
    let (base, prj) = sample("abs");
    let outside = base.join("elsewhere");
    std::fs::create_dir_all(&outside).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Child.SchDoc");
    let mut h = harness(app);
    move_note(&mut h, "Child.SchDoc");
    // Save Copy As
    h.state_mut().open_save_as("Child.SchDoc", SaveMode::Copy);
    let copy = outside.join("Backup.SchDoc");
    h.state_mut().save_as.as_mut().unwrap().path = copy.to_string_lossy().to_string();
    click_save_when_settled(&mut h);
    assert!(copy.is_file(), "{}", save_state(&h));
    assert!(prj_text(&prj).contains("DocumentPath=Child.SchDoc\r\n"));
    assert!(!prj_text(&prj).contains("Backup"));
    assert!(
        h.state().project.as_ref().unwrap().is_dirty("Child.SchDoc"),
        "still modified"
    );
    // wrong extension refused
    h.state_mut().open_save_as("Child.SchDoc", SaveMode::SaveAs);
    h.state_mut().save_as.as_mut().unwrap().path =
        outside.join("X.PcbDoc").to_string_lossy().to_string();
    h.run();
    assert!(h
        .query_by_label("The file name must end in .SchDoc")
        .is_some());
    // Save As outside → absolute
    let target = outside.join("Moved.SchDoc");
    h.state_mut().save_as.as_mut().unwrap().path = target.to_string_lossy().to_string();
    // the window re-sizes when its line under the field changes – the click waits until it stands still
    click_save_when_settled(&mut h);
    let abs =
        tr_ui::saveas::plain_path(std::fs::canonicalize(&outside).unwrap()).join("Moved.SchDoc");
    let t = prj_text(&prj);
    assert!(
        t.contains(&format!("DocumentPath={}\r\n", abs.display())),
        "{t}\nwanted DocumentPath={}\n{}",
        abs.display(),
        save_state(&h)
    );
    let key = abs.to_string_lossy().to_string();
    let p = h.state_mut().project.as_mut().unwrap();
    assert!(!p.is_dirty(&key));
    assert_eq!(p.resolve(&key), abs);
    let _ = std::fs::remove_dir_all(&base);
}

/// The first File › Save (Ctrl+S) of a document from Add New opens Save As with the project folder + default name;
/// Enter saves it under that name and adds it to the project; a board Save As works the same way.
#[test]
fn first_save_of_a_new_document_asks_for_the_name() {
    let (base, prj) = sample("first");
    let dir = prj.parent().unwrap().to_path_buf();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.add_new_document(NewDocKind::Schematic).unwrap();
    let mut h = harness(app);
    h.run();
    h.state_mut().save_interactive("Sheet1.SchDoc");
    h.run();
    let w = h.state().save_as.as_ref().expect("Save As window");
    assert_eq!(w.mode, SaveMode::SaveAs);
    assert_eq!(std::path::PathBuf::from(&w.path), dir.join("Sheet1.SchDoc"));
    assert!(!dir.join("Sheet1.SchDoc").exists());
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
    assert!(h.state().save_as.is_none());
    assert!(dir.join("Sheet1.SchDoc").is_file());
    assert!(prj_text(&prj).contains("DocumentPath=Sheet1.SchDoc\r\n"));
    // a new board saved under another name right away
    h.state_mut().add_new_document(NewDocKind::Pcb).unwrap();
    h.run();
    h.state_mut().open_save_as("PCB1.PcbDoc", SaveMode::SaveAs);
    h.state_mut().save_as.as_mut().unwrap().path = "Main.PcbDoc".to_string();
    click_save_when_settled(&mut h);
    assert!(dir.join("Main.PcbDoc").is_file(), "{}", save_state(&h));
    let t = prj_text(&prj);
    assert!(
        t.contains("DocumentPath=Main.PcbDoc\r\n") && !t.contains("PCB1"),
        "{t}"
    );
    assert!(tab_titles(&h).iter().any(|t| t == "Main.PcbDoc"));
    let p = h.state().project.as_ref().unwrap();
    assert!(!p.is_new("Main.PcbDoc") && !p.is_dirty("Main.PcbDoc"));
    let _ = std::fs::remove_dir_all(&base);
}

/// Q-362 (owner MCP test 0.8.139): after the first Save As the open document already carries its new name – the title
/// block's `=DocumentName`, the board name MCP get_board reports and the ODB++ job name – without a reopen; an undo of
/// a structural board step (whole-board snapshot) does not bring the old name back.
#[test]
fn save_as_renames_the_open_document_without_a_reopen() {
    let (base, prj) = sample("rename");
    let dir = prj.parent().unwrap().to_path_buf();
    std::fs::create_dir_all(dir.join("Sub")).unwrap();
    let mut p = tr_ui::project::OpenProject::open(&prj).unwrap();
    // schematic: title block special string
    p.load("Child.SchDoc").unwrap();
    let (key, _) = p
        .save_as("Child.SchDoc", &dir.join("Sub").join("Renamed.SchDoc"))
        .unwrap();
    assert_eq!(key, "Sub\\Renamed.SchDoc");
    let Some(Ok(ed)) = p.sheets.get(&key) else {
        panic!("sheet not kept under {key}")
    };
    assert_eq!(ed.sheet.file_name, "Renamed.SchDoc");
    assert_eq!(
        tr_render::sheet::special_string(&ed.sheet, "=DocumentName"),
        "Renamed.SchDoc"
    );
    // board: a structural step first (whole-board snapshot in the undo history)
    assert!(p.load_board("Demo.PcbDoc").is_ok());
    {
        let Some(Ok(lb)) = p.boards.get_mut("Demo.PcbDoc") else {
            panic!("board")
        };
        lb.ed.edit_with("test step", |_| ());
        assert!(lb.ed.can_undo());
    }
    let (bkey, _) = p
        .save_as("Demo.PcbDoc", &dir.join("Board2.PcbDoc"))
        .unwrap();
    let Some(Ok(lb)) = p.boards.get_mut(&bkey) else {
        panic!("board not kept under {bkey}")
    };
    assert_eq!(lb.ed.board.name(), "Board2.PcbDoc");
    let odb = tr_out::odbpp::odbpp_tgz(&lb.ed.board, &Default::default());
    assert_eq!(odb.name, "board2.tgz");
    lb.ed.undo();
    assert_eq!(
        lb.ed.board.name(),
        "Board2.PcbDoc",
        "undo keeps the new name"
    );
    let _ = std::fs::remove_dir_all(&base);
}
