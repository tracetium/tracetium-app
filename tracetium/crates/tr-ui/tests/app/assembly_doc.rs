//! QUEUE Q-215 ph2 (spec docs/features Q-215 §7b.11): the multi-board assembly document (our `.TrMbd` format) –
//! File › New › Project… › Multi-board writes the file and opens its tab beside the open board project, Add Board
//! twice → MB1, MB2, Ctrl+S writes the canonical text, Undo "Add Board MB2" removes MB2, the reopened file shows the
//! same rows, a modified tab asks Save / Don't Save / Cancel, a missing board project is shown red and kept, a newer
//! file version and an original-format multi-board project open nothing. Synthetic board projects only.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::path::{Path, PathBuf};
use tr_ui::TracetiumApp;

fn harness(app: TracetiumApp) -> Harness<'static, TracetiumApp> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1600.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn key(h: &mut Harness<'static, TracetiumApp>, k: egui::Key, m: egui::Modifiers) {
    for pressed in [true, false] {
        h.event(egui::Event::Key {
            key: k,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: m,
        });
    }
    h.run();
}

fn type_text(h: &mut Harness<'static, TracetiumApp>, t: &str) {
    h.event(egui::Event::Text(t.to_string()));
    h.run();
}

fn temp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("tr-ui-asm-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A synthetic board project `<dir>/<name>.PrjPcb` listing `boards` (the board files themselves are not needed to
/// list them).
fn board_project(dir: &Path, name: &str, boards: &[&str]) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let mut t = String::from("[Design]\r\nVersion=1.0\r\nHierarchyMode=0\r\n");
    for (i, b) in boards.iter().enumerate() {
        t.push_str(&format!("[Document{}]\r\nDocumentPath={b}\r\n", i + 1));
    }
    let f = dir.join(format!("{name}.PrjPcb"));
    std::fs::write(&f, t).unwrap();
    f
}

/// IDs of our format replaced by `<kind>_*` (they are random; their form is checked separately). Returns the
/// masked text and the IDs found.
fn mask_ids(text: &str) -> (String, Vec<String>) {
    let mut out = String::new();
    let mut ids = Vec::new();
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let hit = ["asm_", "brd_", "con_", "cnx_"]
            .iter()
            .find(|p| text[i..].starts_with(*p))
            .filter(|_| {
                b.len() >= i + 36
                    && b[i + 4..i + 36]
                        .iter()
                        .all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f'))
            });
        if let Some(p) = hit {
            out.push_str(&p[..4]);
            out.push('*');
            ids.push(text[i..i + 36].to_string());
            i += 36;
        } else {
            out.push(b[i] as char);
            i += 1;
        }
    }
    (out, ids)
}

/// The assembly after Add Board twice (the same board project, MB1 and MB2), IDs masked.
const EXPECTED: &str = r#"{
  "format": "tracetium-assembly",
  "version": 1,
  "id": "asm_*",
  "name": "Sys",
  "boards": [
    {
      "id": "brd_*",
      "designator": "MB?",
      "project": "../boards/Main.PrjPcb",
      "board": "Main.PcbDoc",
      "transform": {
        "origin": [0, 0, 0],
        "rotation": [
          [1000000000, 0, 0],
          [0, 1000000000, 0],
          [0, 0, 1000000000]
        ]
      },
      "side_up": "top"
    },
    {
      "id": "brd_*",
      "designator": "MB?",
      "project": "../boards/Main.PrjPcb",
      "board": "Main.PcbDoc",
      "transform": {
        "origin": [0, 0, 0],
        "rotation": [
          [1000000000, 0, 0],
          [0, 1000000000, 0],
          [0, 0, 1000000000]
        ]
      },
      "side_up": "top"
    }
  ],
  "connectors": [],
  "connections": []
}
"#;

/// The board rows of the assembly `key`, in table order: (designator, project, board, status).
fn rows(app: &TracetiumApp, key: &str) -> Vec<(String, String, String, String)> {
    let d = &app.assembly_docs[key];
    d.rows()
        .into_iter()
        .map(|id| {
            let b = d.assembly().board(id).unwrap();
            (
                b.designator.clone(),
                b.project.clone(),
                b.board.clone(),
                d.status(id).text(),
            )
        })
        .collect()
}

#[test]
fn new_multi_board_project_opens_beside_the_board_project() {
    let dir = temp("new");
    let prj = board_project(&dir.join("boards"), "Main", &["Main.PcbDoc"]);
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = harness(app);

    // File › New › Project… › Multi-board
    h.get_by_label("File").click();
    h.run_steps(10);
    h.get_by_label_contains("New").hover();
    h.run_steps(10);
    h.get_by_label("Project…").click();
    h.run_steps(10);
    h.get_by_label("Multi-board").click();
    h.run_steps(10);
    {
        let np = h.state_mut().new_project.as_mut().unwrap();
        np.location = dir.to_string_lossy().to_string();
        np.name = "Sys".into();
    }
    h.run_steps(10);
    h.get_by_label("Create").click();
    h.run_steps(10);
    let file = dir.join("Sys").join("Sys.TrMbd");
    assert!(file.is_file(), "the assembly is written at once");
    assert!(!dir.join("Sys").join("Sys.PrjMbd").exists());
    assert!(h.state().new_project.is_none(), "the window closed");
    assert!(h
        .state()
        .open_tabs()
        .iter()
        .any(|t| t.title() == "Sys.TrMbd"));
    assert!(
        h.state().focused_assembly().is_some(),
        "the new tab has the keyboard"
    );
    assert_eq!(
        h.state().project.as_ref().map(|p| p.file.clone()),
        Some(prj.clone()),
        "the board project stays open"
    );
    let asm = tr_model::assembly::Assembly::from_bytes(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(asm.name, "Sys");
    assert_eq!(asm.boards().count(), 0);
    assert!(h.query_by_label_contains("No boards yet").is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn boards_added_saved_undone_and_reopened() {
    let dir = temp("add");
    let prj = board_project(&dir.join("boards"), "Main", &["Main.PcbDoc"]);
    let other = board_project(&dir.join("boards"), "Two", &["A.PcbDoc", "B.PcbDoc"]);
    let none = board_project(&dir.join("boards"), "Empty", &[]);
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&dir, "Sys").unwrap();
    let file = dir.join("Sys").join("Sys.TrMbd");
    let created = std::fs::read(&file).unwrap();
    assert_eq!(app.assembly_add_board(&k, &prj, None).unwrap(), "MB1");
    assert_eq!(app.assembly_add_board(&k, &prj, None).unwrap(), "MB2");
    // refusals change nothing
    let e = app.assembly_add_board(&k, &other, None).unwrap_err();
    assert!(
        e.contains("several board documents") && e.contains("A.PcbDoc, B.PcbDoc"),
        "{e}"
    );
    let e = app.assembly_add_board(&k, &none, None).unwrap_err();
    assert_eq!(e, "Empty.PrjPcb lists no board document");
    let e = app
        .assembly_add_board(&k, &other, Some("C.PcbDoc"))
        .unwrap_err();
    assert!(
        e.contains("does not list the board document C.PcbDoc"),
        "{e}"
    );
    assert_eq!(app.assembly_docs[&k].undo_label(), Some("Add Board MB2"));
    let mut h = harness(app);
    assert_eq!(
        rows(h.state(), &k),
        vec![
            (
                "MB1".into(),
                "../boards/Main.PrjPcb".into(),
                "Main.PcbDoc".into(),
                "ok".into()
            ),
            (
                "MB2".into(),
                "../boards/Main.PrjPcb".into(),
                "Main.PcbDoc".into(),
                "ok".into()
            ),
        ]
    );
    assert!(
        h.state().assembly_docs[&k].is_dirty(),
        "modified (tab title Sys.TrMbd *)"
    );
    assert_eq!(
        std::fs::read(&file).unwrap(),
        created,
        "nothing written before Save"
    );

    // Ctrl+S writes the canonical text
    key(&mut h, egui::Key::S, egui::Modifiers::CTRL);
    assert!(!h.state().assembly_docs[&k].is_dirty());
    let text = std::fs::read_to_string(&file).unwrap();
    let (masked, ids) = mask_ids(&text);
    // the boards are written in ID order (random): the designators are compared as a set
    assert_eq!(
        masked
            .replace("\"MB1\"", "\"MB?\"")
            .replace("\"MB2\"", "\"MB?\""),
        EXPECTED
    );
    assert!(text.contains("\"MB1\"") && text.contains("\"MB2\""));
    assert_eq!(ids.len(), 3);
    use tr_model::our_id::{parse_kind, IdKind};
    assert!(parse_kind(&ids[0], IdKind::Assembly).is_ok(), "{}", ids[0]);
    for id in &ids[1..] {
        assert!(parse_kind(id, IdKind::Board).is_ok(), "{id}");
    }
    let mb2 = h.state().assembly_docs[&k]
        .board_by_designator("MB2")
        .unwrap();

    // Undo "Add Board MB2" (Edit menu caption), Ctrl+Z removes MB2, Ctrl+Y brings back the same entry
    h.get_by_label("Edit").click();
    h.run();
    assert!(h.query_by_label("Undo Add Board MB2  Ctrl+Z").is_some());
    key(&mut h, egui::Key::Escape, egui::Modifiers::NONE);
    key(&mut h, egui::Key::Z, egui::Modifiers::CTRL);
    assert_eq!(rows(h.state(), &k).len(), 1);
    assert!(h.state().assembly_docs[&k].is_dirty());
    key(&mut h, egui::Key::Y, egui::Modifiers::CTRL);
    assert_eq!(
        h.state().assembly_docs[&k].board_by_designator("MB2"),
        Some(mb2),
        "redo puts back the same ID"
    );
    assert!(
        !h.state().assembly_docs[&k].is_dirty(),
        "back at the saved state"
    );

    // closed and opened again: the same rows and IDs
    key(&mut h, egui::Key::F4, egui::Modifiers::CTRL);
    assert!(
        h.state().assembly_docs.is_empty(),
        "an unmodified tab closes at once"
    );
    assert!(!h
        .state()
        .open_tabs()
        .iter()
        .any(|t| t.title() == "Sys.TrMbd"));
    h.state_mut().open_input(&file.to_string_lossy()).unwrap();
    h.run();
    assert_eq!(rows(h.state(), &k).len(), 2);
    assert_eq!(
        h.state().assembly_docs[&k].board_by_designator("MB2"),
        Some(mb2)
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn designator_edited_in_its_cell() {
    let dir = temp("ren");
    let prj = board_project(&dir.join("boards"), "Main", &["Main.PcbDoc"]);
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&dir, "Sys").unwrap();
    app.assembly_add_board(&k, &prj, None).unwrap();
    app.assembly_add_board(&k, &prj, None).unwrap();
    let mut h = harness(app);
    // a click selects the row, Enter opens the cell; a used name is refused there and the editor stays
    h.get_by_label("MB2").click();
    h.run();
    key(&mut h, egui::Key::Enter, egui::Modifiers::NONE);
    h.run();
    assert!(h.state().assembly_docs[&k].rename.is_some());
    key(&mut h, egui::Key::A, egui::Modifiers::COMMAND);
    type_text(&mut h, "MB1");
    key(&mut h, egui::Key::Enter, egui::Modifiers::NONE);
    h.run();
    assert!(h
        .query_by_label("MB1 is the designator of another board.")
        .is_some());
    assert!(h.state().assembly_docs[&k].rename.is_some());
    // Esc keeps the old name
    key(&mut h, egui::Key::Escape, egui::Modifiers::NONE);
    assert!(h.state().assembly_docs[&k].rename.is_none());
    assert!(h.state().assembly_docs[&k]
        .board_by_designator("MB2")
        .is_some());
    // double click, type, Enter: one transaction "Rename MB2 to PSU"
    h.run_steps(200);
    h.get_by_label("MB2").click();
    h.step();
    h.get_by_label("MB2").click();
    h.run();
    h.run();
    key(&mut h, egui::Key::A, egui::Modifiers::COMMAND);
    type_text(&mut h, "PSU");
    key(&mut h, egui::Key::Enter, egui::Modifiers::NONE);
    h.run();
    let d = &h.state().assembly_docs[&k];
    assert!(d.rename.is_none());
    assert!(d.board_by_designator("PSU").is_some());
    assert_eq!(d.undo_label(), Some("Rename MB2 to PSU"));
    // the API refuses an empty name without a transaction
    let d = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    let id = d.board_by_designator("PSU").unwrap();
    assert_eq!(d.rename_board(id, "  ").unwrap_err(), "Type a designator.");
    assert_eq!(d.undo_label(), Some("Rename MB2 to PSU"));
    // Delete removes the selected board; Undo restores it
    h.get_by_label("PSU").click();
    h.run();
    key(&mut h, egui::Key::Delete, egui::Modifiers::NONE);
    assert!(h.state().assembly_docs[&k]
        .board_by_designator("PSU")
        .is_none());
    assert_eq!(
        h.state().assembly_docs[&k].undo_label(),
        Some("Remove Board PSU")
    );
    key(&mut h, egui::Key::Z, egui::Modifiers::CTRL);
    assert_eq!(
        h.state().assembly_docs[&k].board_by_designator("PSU"),
        Some(id)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn closing_a_modified_assembly_asks() {
    let dir = temp("ask");
    let prj = board_project(&dir.join("boards"), "Main", &["Main.PcbDoc"]);
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&dir, "Ask").unwrap();
    let file = dir.join("Ask").join("Ask.TrMbd");
    app.assembly_add_board(&k, &prj, None).unwrap();
    let mut h = harness(app);
    // Cancel: stays open and modified
    key(&mut h, egui::Key::F4, egui::Modifiers::CTRL);
    assert!(h.query_by_label("Save changes to Ask.TrMbd?").is_some());
    h.get_by_label("Cancel").click();
    h.run();
    assert!(h.state().assembly_docs[&k].is_dirty());
    // Save: written, then closed
    key(&mut h, egui::Key::F4, egui::Modifiers::CTRL);
    h.get_by_label("Save").click();
    h.run();
    h.run();
    assert!(h.state().assembly_docs.is_empty());
    let back = tr_model::assembly::Assembly::from_bytes(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(back.boards().count(), 1);
    // Don't Save: closed, the file keeps the saved state
    h.state_mut().open_assembly(&file).unwrap();
    h.run();
    h.state_mut().assembly_add_board(&k, &prj, None).unwrap();
    h.run();
    key(&mut h, egui::Key::F4, egui::Modifiers::CTRL);
    h.get_by_label("Don't Save").click();
    h.run();
    h.run();
    assert!(h.state().assembly_docs.is_empty());
    let back = tr_model::assembly::Assembly::from_bytes(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(back.boards().count(), 1, "not saved");
    // exiting with a modified assembly asks too
    h.state_mut().open_assembly(&file).unwrap();
    h.state_mut().assembly_add_board(&k, &prj, None).unwrap();
    h.run();
    h.state_mut().request_exit();
    h.run();
    assert!(h.query_by_label("Save changes to Ask.TrMbd?").is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_board_project_is_red_and_kept() {
    let dir = temp("miss");
    let prj = board_project(&dir.join("boards"), "Main", &["Main.PcbDoc"]);
    let other = board_project(&dir.join("io"), "IO", &["IO.PcbDoc"]);
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&dir, "Sys").unwrap();
    app.assembly_add_board(&k, &prj, None).unwrap();
    app.assembly_add_board(&k, &other, None).unwrap();
    assert!(app.save_assembly(&k));
    let file = dir.join("Sys").join("Sys.TrMbd");
    let saved = std::fs::read(&file).unwrap();
    // the board project of MB1 disappears, MB2 no longer lists its board
    std::fs::remove_file(&prj).unwrap();
    std::fs::write(
        &other,
        "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=Other.PcbDoc\r\n",
    )
    .unwrap();
    app.close_assembly(&k);
    app.open_assembly(&file).unwrap();
    let mut h = harness(app);
    assert_eq!(
        rows(h.state(), &k)
            .into_iter()
            .map(|r| (r.0, r.3))
            .collect::<Vec<_>>(),
        vec![
            (
                "MB1".to_string(),
                "board project missing: ../boards/Main.PrjPcb".to_string()
            ),
            (
                "MB2".to_string(),
                "board document not in the project: IO.PcbDoc".to_string()
            ),
        ]
    );
    assert!(h
        .query_by_label("board project missing: ../boards/Main.PrjPcb")
        .is_some());
    // the entries stay; Save writes the same file
    h.state_mut()
        .assembly_docs
        .get_mut(&k)
        .unwrap()
        .save()
        .unwrap();
    h.run();
    assert_eq!(std::fs::read(&file).unwrap(), saved);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn newer_version_and_original_format_open_nothing() {
    let dir = temp("ver");
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&dir, "Sys").unwrap();
    app.close_assembly(&k);
    let file = dir.join("Sys").join("Sys.TrMbd");
    let text = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, text.replace("\"version\": 1", "\"version\": 2")).unwrap();
    let e = app.open_input(&file.to_string_lossy()).unwrap_err();
    assert!(e.contains("Sys.TrMbd") && e.contains("version"), "{e}");
    assert!(app.assembly_docs.is_empty());
    assert!(!app.open_tabs().iter().any(|t| t.title() == "Sys.TrMbd"));
    let mbd = dir.join("Old.PrjMbd");
    std::fs::write(&mbd, "[Design]\r\n").unwrap();
    let e = app.open_input(&mbd.to_string_lossy()).unwrap_err();
    assert!(
        e.ends_with("is a multi-board project of the original format, which is not read. Create an assembly: File › New › Multi-board Assembly…."),
        "{e}"
    );
    assert!(app.assembly_docs.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- Q-215 ph2 step (c): Assembly menu, Add Board Project… window, Projects panel nodes ----

const KICAD_PRO: &str = include_str!("../data/hlmate/demo.kicad_pro");
const KICAD_PCB: &str = include_str!("../data/hlmate/demo.kicad_pcb");

/// What the installed ui-script `mbnew` leaves in Sys/Sys.TrMbd (IDs masked, designators as a set): the synthetic
/// KiCad project beside the assembly folder, added twice. install_test.sh / .ps1 compare the sha256 of this text.
const EXPECTED_MBNEW: &str = r#"{
  "format": "tracetium-assembly",
  "version": 1,
  "id": "asm_*",
  "name": "Sys",
  "boards": [
    {
      "id": "brd_*",
      "designator": "MB?",
      "project": "../demo.kicad_pro",
      "board": "demo.kicad_pcb",
      "transform": {
        "origin": [0, 0, 0],
        "rotation": [
          [1000000000, 0, 0],
          [0, 1000000000, 0],
          [0, 0, 1000000000]
        ]
      },
      "side_up": "top"
    },
    {
      "id": "brd_*",
      "designator": "MB?",
      "project": "../demo.kicad_pro",
      "board": "demo.kicad_pcb",
      "transform": {
        "origin": [0, 0, 0],
        "rotation": [
          [1000000000, 0, 0],
          [0, 1000000000, 0],
          [0, 0, 1000000000]
        ]
      },
      "side_up": "top"
    }
  ],
  "connectors": [],
  "connections": []
}
"#;

/// Assembly › <entry> through the menu bar.
fn assembly_menu(h: &mut Harness<'static, TracetiumApp>, entry: &str) {
    h.get_by_label("Assembly").click();
    h.run_steps(10);
    h.get_by_label(entry).click();
    h.run_steps(10);
}

/// Add Board Project… with `path` in the field, then the Add Board button.
fn add_through_window(h: &mut Harness<'static, TracetiumApp>, path: &Path) {
    assembly_menu(h, "Add Board Project…");
    assert!(h.query_by_label("Board Project Path field").is_some());
    h.state_mut().assembly_add.as_mut().unwrap().path = path.to_string_lossy().to_string();
    h.run_steps(5);
    h.get_by_label("Add Board").click();
    h.run_steps(10);
}

const ASSEMBLY_ITEMS: [&str; 9] = [
    "Add Board Project…",
    "Remove Board  Del",
    "Open Board Project",
    "Reload Boards",
    "Import Connectors…",
    "Connect Direct",
    "Disconnect  Del",
    "Remove Connector  Del",
    "Check Assembly",
];

fn is_disabled(h: &Harness<'static, TracetiumApp>, label: &str) -> bool {
    egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_label(label)).is_disabled()
}

/// Q-295 (G27 D4) replaces Q-215 ph2 "listed only for a focused assembly tab" – a declared spec change: the
/// Assembly menu is always listed. Its target is the focused assembly, else the only open one (fronted when an item is
/// used); with none open, or several open and none focused, every item is greyed and the hover says what to do.
#[test]
fn assembly_menu_is_always_listed_and_greyed_with_the_reason() {
    use tr_ui::assembly_doc::{NONE_FOCUSED, NONE_OPEN};
    let dir = temp("menu");
    let mut h = harness(TracetiumApp::new());

    // nothing open: listed, every item greyed; the hover of a greyed item names the way to an assembly
    assert_eq!(h.state().assembly_target(), Err(NONE_OPEN));
    h.get_by_label("Assembly").click();
    h.run_steps(10);
    for item in ASSEMBLY_ITEMS {
        assert!(is_disabled(&h, item), "{item} greyed with no assembly");
    }
    h.get_by_label("Add Board Project…").hover();
    h.run_steps(200);
    assert!(
        h.query_by_label_contains("Open or create an assembly first")
            .is_some(),
        "the disabled hover says why"
    );
    key(&mut h, egui::Key::Escape, egui::Modifiers::NONE);

    // a new assembly has the keys: Add Board / Reload are on, Remove Board waits for a selection
    let k = h.state_mut().new_assembly(&dir, "Sys").unwrap();
    h.run_steps(10);
    assert_eq!(h.state().focused_assembly(), Some(k.clone()));
    h.get_by_label("Assembly").click();
    h.run_steps(10);
    assert!(!is_disabled(&h, "Add Board Project…"));
    assert!(!is_disabled(&h, "Reload Boards"));
    assert!(is_disabled(&h, "Remove Board  Del"), "nothing selected");
    key(&mut h, egui::Key::Escape, egui::Modifiers::NONE);

    // another document tab (Start) is active: the only open assembly is still the target, and using an item
    // fronts it (the menu click does not lose the target)
    assert!(h.state_mut().activate_tab(&tr_ui::Tab::Start));
    h.run_steps(10);
    assert_eq!(h.state().focused_assembly(), None);
    assert_eq!(h.state().assembly_target(), Ok(k.clone()));
    h.get_by_label("Assembly").click();
    h.run_steps(10);
    assert!(!is_disabled(&h, "Add Board Project…"));
    h.get_by_label("Add Board Project…").click();
    h.run_steps(10);
    assert_eq!(
        h.state().assembly_add.as_ref().map(|d| d.key.clone()),
        Some(k.clone())
    );
    assert_eq!(h.state().focused_assembly(), Some(k.clone()), "fronted");
    h.get_by_label("Cancel").click();
    h.run_steps(10);

    // two open, the Start tab active: which one is meant is unclear – greyed, "click the tab first"
    let k2 = h.state_mut().new_assembly(&dir, "Two").unwrap();
    h.run_steps(10);
    assert!(h.state_mut().activate_tab(&tr_ui::Tab::Start));
    h.run_steps(10);
    assert_eq!(h.state().assembly_target(), Err(NONE_FOCUSED));
    h.get_by_label("Assembly").click();
    h.run_steps(10);
    for item in ASSEMBLY_ITEMS {
        assert!(is_disabled(&h, item), "{item} greyed with two assemblies");
    }
    key(&mut h, egui::Key::Escape, egui::Modifiers::NONE);

    // all closed again: the menu stays listed
    h.state_mut().close_assembly(&k);
    h.state_mut().close_assembly(&k2);
    h.run_steps(10);
    assert!(h.query_by_label("Assembly").is_some());
    assert_eq!(h.state().assembly_target(), Err(NONE_OPEN));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn add_board_window_adds_the_kicad_project_twice_like_the_installed_script() {
    let dir = temp("win");
    let pro = dir.join("demo.kicad_pro");
    let pcb = dir.join("demo.kicad_pcb");
    std::fs::write(&pro, KICAD_PRO).unwrap();
    std::fs::write(&pcb, KICAD_PCB).unwrap();
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&dir, "Sys").unwrap();
    let file = dir.join("Sys").join("Sys.TrMbd");
    let mut h = harness(app);
    assert!(h.query_by_label("Sys.TrMbd assembly").is_some());
    assert!(
        h.query_by_label("No project in the workspace").is_none(),
        "the Projects panel lists the assembly instead"
    );

    // the window starts in the folder of the assembly; Esc closes it and adds nothing
    assembly_menu(&mut h, "Add Board Project…");
    {
        let d = h.state().assembly_add.as_ref().unwrap();
        assert_eq!(d.key, k);
        assert_eq!(d.folder(), Some(dir.join("Sys")));
    }
    // a folder in the field is refused with the reason, the window stays
    h.get_by_label("Add Board").click();
    h.run_steps(10);
    assert!(h.state().assembly_add.is_some());
    assert!(h
        .state()
        .assembly_add
        .as_ref()
        .unwrap()
        .error
        .as_deref()
        .unwrap()
        .contains("is a folder"));
    // Up lists the folder above: the board project is a row there, a click takes it
    h.get_by_label("Up").click();
    h.run_steps(10);
    h.get_by_label("demo.kicad_pro").click();
    h.run_steps(10);
    assert_eq!(
        h.state().assembly_add.as_ref().unwrap().typed(),
        Some(pro.clone())
    );
    h.get_by_label("Cancel").click();
    h.run_steps(10);
    assert!(h.state().assembly_add.is_none());
    assert!(rows(h.state(), &k).is_empty());

    add_through_window(&mut h, &pro);
    assert!(h.state().assembly_add.is_none(), "added: the window closed");
    add_through_window(&mut h, &pro);
    assert_eq!(
        rows(h.state(), &k),
        vec![
            (
                "MB1".into(),
                "../demo.kicad_pro".into(),
                "demo.kicad_pcb".into(),
                "ok".into()
            ),
            (
                "MB2".into(),
                "../demo.kicad_pro".into(),
                "demo.kicad_pcb".into(),
                "ok".into()
            ),
        ]
    );
    assert_eq!(
        h.state().assembly_docs[&k].undo_label(),
        Some("Add Board MB2"),
        "one transaction per board"
    );
    // Projects panel: the assembly (modified) with its two boards
    assert!(h.query_by_label("Sys.TrMbd assembly").is_some());
    assert!(h
        .query_by_label("MB1  demo.kicad_pro › demo.kicad_pcb")
        .is_some());
    assert!(h
        .query_by_label("MB2  demo.kicad_pro › demo.kicad_pcb")
        .is_some());

    // saved: the text the installed script is checked against
    key(&mut h, egui::Key::S, egui::Modifiers::CTRL);
    let text = std::fs::read_to_string(&file).unwrap();
    let (masked, ids) = mask_ids(&text);
    assert_eq!(
        masked
            .replace("\"MB1\"", "\"MB?\"")
            .replace("\"MB2\"", "\"MB?\""),
        EXPECTED_MBNEW
    );
    assert_eq!(ids.len(), 3);
    // the board project was only read
    assert_eq!(std::fs::read_to_string(&pro).unwrap(), KICAD_PRO);
    assert_eq!(std::fs::read_to_string(&pcb).unwrap(), KICAD_PCB);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn projects_panel_row_selects_and_menu_removes_and_reloads() {
    let dir = temp("tree");
    let prj = board_project(&dir.join("boards"), "Main", &["Main.PcbDoc"]);
    let two = board_project(&dir.join("boards"), "Two", &["A.PcbDoc", "B.PcbDoc"]);
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let k = app.new_assembly(&dir, "Sys").unwrap();
    app.assembly_add_board(&k, &prj, None).unwrap();
    let mut h = harness(app);

    // a project with several board documents: the window lists them, Add Board without a pick is refused
    add_through_window(&mut h, &two);
    assert!(h.state().assembly_add.is_some(), "still open: pick a board");
    assert!(h.query_by_label("A.PcbDoc").is_some() && h.query_by_label("B.PcbDoc").is_some());
    h.get_by_label("Add Board").click();
    h.run_steps(10);
    assert!(h.query_by_label("Pick the board document first.").is_some());
    h.get_by_label("B.PcbDoc").click();
    h.run_steps(10);
    h.get_by_label("Add Board").click();
    h.run_steps(10);
    assert!(h.state().assembly_add.is_none());
    assert_eq!(
        rows(h.state(), &k)[1],
        (
            "MB2".into(),
            "../boards/Two.PrjPcb".into(),
            "B.PcbDoc".into(),
            "ok".into()
        )
    );

    // a click on a board row of the Projects panel (another dock leaf) fronts the assembly, gives it the keys
    // and selects that row
    let mb1 = h.state().assembly_docs[&k]
        .board_by_designator("MB1")
        .unwrap();
    assert_ne!(h.state().assembly_docs[&k].selected, Some(mb1));
    h.get_by_label("MB1  Main.PrjPcb › Main.PcbDoc").click();
    h.run_steps(10);
    assert_eq!(h.state().focused_assembly(), Some(k.clone()));
    assert_eq!(h.state().assembly_docs[&k].selected, Some(mb1));
    assert_eq!(
        h.state().project.as_ref().map(|p| p.file.clone()),
        Some(prj.clone()),
        "the board project stays open"
    );

    // Assembly › Remove Board removes the selected entry in one transaction
    assembly_menu(&mut h, "Remove Board  Del");
    assert_eq!(rows(h.state(), &k).len(), 1);
    assert_eq!(
        h.state().assembly_docs[&k].undo_label(),
        Some("Remove Board MB1")
    );
    assert!(h.query_by_label("MB1  Main.PrjPcb › Main.PcbDoc").is_none());
    key(&mut h, egui::Key::Z, egui::Modifiers::CTRL);
    assert_eq!(
        h.state().assembly_docs[&k].board_by_designator("MB1"),
        Some(mb1),
        "Undo brings the same entry back"
    );

    // the project of MB2 disappears: Reload Boards shows it red in the table and in the Projects panel
    std::fs::remove_file(&two).unwrap();
    assembly_menu(&mut h, "Reload Boards");
    assert_eq!(
        rows(h.state(), &k)[1].3,
        "board project missing: ../boards/Two.PrjPcb"
    );
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m == "Reload Boards: Sys.TrMbd – 1 board entries found, 1 not found"));
    assert!(
        h.query_by_label("MB2  Two.PrjPcb › B.PcbDoc").is_some(),
        "the entry stays listed"
    );

    // closing the assembly takes an open Add Board window with it
    assembly_menu(&mut h, "Add Board Project…");
    assert!(h.state().assembly_add.is_some());
    assert!(h.state_mut().save_assembly(&k));
    h.state_mut().close_assembly(&k);
    h.run_steps(10);
    assert!(h.state().assembly_docs.is_empty());
    assert!(h.state().assembly_add.is_none());
    assert!(h.query_by_label("Sys.TrMbd assembly").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- Q-297: Add Board Project without typing – Browse… (system dialog) and the open / recent board projects ----

/// The file the fake system dialog of the Q-297 test returns.
static PICKED: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

fn fake_board_dialog(_start: Option<&Path>) -> Result<Option<PathBuf>, String> {
    Ok(PICKED.lock().unwrap().clone())
}

fn no_board_dialog(_start: Option<&Path>) -> Result<Option<PathBuf>, String> {
    Err("no portal".into())
}

fn disabled(h: &Harness<'static, TracetiumApp>, label: &str) -> bool {
    egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_label(label)).is_disabled()
}

#[test]
fn add_board_without_typing_recent_row_and_browse() {
    let dir = temp("q297");
    let pro = dir.join("demo.kicad_pro");
    std::fs::write(&pro, KICAD_PRO).unwrap();
    std::fs::write(dir.join("demo.kicad_pcb"), KICAD_PCB).unwrap();
    let two = board_project(&dir.join("two"), "Two", &["A.PcbDoc", "B.PcbDoc"]);
    let mut app = TracetiumApp::new();
    // recent: a missing one and a schematic-only path are left out of the window's list
    app.recent = vec![
        pro.clone(),
        dir.join("gone").join("Gone.PrjPcb"),
        dir.join("x.SchDoc"),
        two.clone(),
    ];
    app.board_picker = Some(fake_board_dialog);
    let k = app.new_assembly(&dir, "Sys").unwrap();
    let mut h = harness(app);

    // no system dialog wired: Browse… is off and says why (headless app)
    assembly_menu(&mut h, "Add Board Project…");
    {
        let d = h.state().assembly_add.as_ref().unwrap();
        assert_eq!(
            d.candidates,
            vec![(pro.clone(), false), (two.clone(), false)]
        );
        assert!(d.browse_off.is_none(), "the host gave a dialog");
    }
    assert!(h
        .query_by_label("Open and recent board projects (a click adds it):")
        .is_some());
    assert!(h.query_by_label("Recent project Gone.PrjPcb").is_none());
    assert!(!disabled(&h, "Browse…"));
    // ONE click on the recent row adds the board and closes the window
    h.get_by_label("Recent project demo.kicad_pro").click();
    h.run_steps(10);
    assert!(h.state().assembly_add.is_none(), "added: the window closed");
    assert_eq!(rows(h.state(), &k).len(), 1);
    assert_eq!(rows(h.state(), &k)[0].0, "MB1");

    // Browse…: the dialog's file is added like a typed one
    *PICKED.lock().unwrap() = Some(pro.clone());
    assembly_menu(&mut h, "Add Board Project…");
    h.get_by_label("Browse…").click();
    h.run_steps(10);
    assert!(h.state().assembly_add.is_none());
    assert_eq!(rows(h.state(), &k).len(), 2);

    // Browse… on a project with two boards: the window stays and asks which board
    *PICKED.lock().unwrap() = Some(two.clone());
    assembly_menu(&mut h, "Add Board Project…");
    h.get_by_label("Browse…").click();
    h.run_steps(10);
    {
        let d = h.state().assembly_add.as_ref().expect("the window stays");
        assert_eq!(d.typed(), Some(two.clone()));
        assert_eq!(d.boards.len(), 2);
    }
    // the dialog cancelled: nothing changes
    *PICKED.lock().unwrap() = None;
    h.get_by_label("Browse…").click();
    h.run_steps(10);
    assert_eq!(
        h.state().assembly_add.as_ref().unwrap().typed(),
        Some(two.clone())
    );
    h.get_by_label("Cancel").click();
    h.run_steps(10);
    assert_eq!(rows(h.state(), &k).len(), 2);

    // the host has no system dialog: Browse… goes off with the reason, the folder list stays
    h.state_mut().board_picker = Some(no_board_dialog);
    assembly_menu(&mut h, "Add Board Project…");
    h.get_by_label("Browse…").click();
    h.run_steps(10);
    let why = h
        .state()
        .assembly_add
        .as_ref()
        .unwrap()
        .browse_off
        .clone()
        .unwrap();
    assert!(
        why.contains("The system file dialog is not available (no portal)"),
        "{why}"
    );
    assert!(disabled(&h, "Browse…"));
    assert!(h.query_by_label("Or pick from a folder:").is_some());
    assert!(h.query_by_label("Up").is_some());
    h.get_by_label("Cancel").click();
    h.run_steps(10);
    // reopened: still off (the host is not asked again)
    assembly_menu(&mut h, "Add Board Project…");
    assert!(disabled(&h, "Browse…"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn add_board_lists_the_open_board_project_first() {
    let dir = temp("q297open");
    let prj = board_project(&dir.join("boards"), "Main", &["Main.PcbDoc"]);
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let k = app.new_assembly(&dir, "Sys").unwrap();
    let mut h = harness(app);
    assembly_menu(&mut h, "Add Board Project…");
    let cands = h.state().assembly_add.as_ref().unwrap().candidates.clone();
    assert_eq!(cands.len(), 1, "{cands:?}");
    assert!(cands[0].1, "marked open");
    // no host dialog in a headless app: Browse… is off and says why
    assert!(disabled(&h, "Browse…"));
    assert!(h
        .query_by_label("No system file dialog here – type the path or pick from the lists below.")
        .is_some());
    h.get_by_label("Recent project Main.PrjPcb").click();
    h.run_steps(10);
    assert_eq!(rows(h.state(), &k).len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Q-294 (G27 D3): File › New › Multi-board Assembly… – the Create Project window locked to an assembly (no type row,
/// assembly words), Create writes the .TrMbd and opens its tab while the board project stays open; Esc leaves nothing.
#[test]
fn file_new_multi_board_assembly_is_findable_and_locked() {
    let dir = temp("menu-new");
    let prj = board_project(&dir.join("boards"), "Main", &["Main.PcbDoc"]);
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = harness(app);
    let open_item = |h: &mut Harness<'static, TracetiumApp>| {
        h.get_by_label("File").click();
        h.run_steps(10);
        h.get_by_label_contains("New").hover();
        h.run_steps(10);
        h.get_by_label("Multi-board Assembly…").click();
        h.run_steps(10);
    };
    // Esc closes the window, nothing written
    open_item(&mut h);
    assert!(h.state().new_project.as_ref().is_some_and(|n| n.locked));
    key(&mut h, egui::Key::Escape, egui::Modifiers::NONE);
    assert!(h.state().new_project.is_none(), "Esc closes it");
    assert!(!dir.join("Assembly").exists());

    open_item(&mut h);
    assert!(h.query_by_label("New Multi-board Assembly").is_some());
    assert!(
        h.query_by_label("Project Type").is_none(),
        "no type row: the kind cannot turn into PCB"
    );
    assert!(h.query_by_label("Assembly Name").is_some());
    assert!(h.query_by_label("Create assembly folder").is_some());
    {
        let np = h.state_mut().new_project.as_mut().unwrap();
        np.location = dir.to_string_lossy().to_string();
        np.name = "Sys".into();
    }
    h.run_steps(10);
    assert!(h.query_by_label_contains("Assembly file: ").is_some());
    h.get_by_label("Create").click();
    h.run_steps(10);
    let file = dir.join("Sys").join("Sys.TrMbd");
    assert!(file.is_file(), "the assembly is written");
    assert!(h.state().new_project.is_none(), "the window closed");
    assert!(h
        .state()
        .open_tabs()
        .iter()
        .any(|t| t.title() == "Sys.TrMbd"));
    assert_eq!(
        h.state().project.as_ref().map(|p| p.file.clone()),
        Some(prj.clone()),
        "the board project stays open"
    );
    let asm = tr_model::assembly::Assembly::from_bytes(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(asm.name, "Sys");
    let _ = std::fs::remove_dir_all(&dir);
}

fn picker_unavailable(_: Option<&Path>) -> Result<Option<PathBuf>, String> {
    Err("no portal".into())
}

fn picker_cancelled(_: Option<&Path>) -> Result<Option<PathBuf>, String> {
    Ok(None)
}

/// Q-294 (G27 D3): File › Open Multi-board Assembly… – with no system dialog the window opens: Open is off while the
/// path is empty, a wrong extension / missing file / newer version stays in the window with the reason, a saved
/// assembly opens as its tab and the window closes; a dialog that is not available turns Browse… off with the reason;
/// a cancelled system dialog opens nothing.
#[test]
fn file_open_multi_board_assembly_window_and_dialog() {
    let dir = temp("menu-open");
    let prj = board_project(&dir.join("boards"), "Main", &["Main.PcbDoc"]);
    // the file is written by another app instance: this one has nothing open
    TracetiumApp::new().new_assembly(&dir, "Sys").unwrap();
    let app = TracetiumApp::new();
    let file = dir.join("Sys").join("Sys.TrMbd");
    let mut h = harness(app);
    let open_item = |h: &mut Harness<'static, TracetiumApp>| {
        h.get_by_label("File").click();
        h.run_steps(10);
        h.get_by_label("Open Multi-board Assembly…").click();
        h.run_steps(10);
    };
    open_item(&mut h);
    let d = h.state().assembly_open.clone().expect("the window opens");
    assert_eq!(
        d.browse_off.as_deref(),
        Some("No system file dialog here – type or paste the path.")
    );
    assert!(h.query_by_label("Open Multi-board Assembly").is_some());
    let set = |h: &mut Harness<'static, TracetiumApp>, p: &Path| {
        h.state_mut().assembly_open.as_mut().unwrap().path = p.to_string_lossy().to_string();
        h.run_steps(5);
        h.get_by_label("Open").click();
        h.run_steps(10);
    };
    set(&mut h, &prj);
    let e = h
        .state()
        .assembly_open
        .as_ref()
        .unwrap()
        .error
        .clone()
        .unwrap();
    assert!(e.contains("is not a multi-board assembly (.TrMbd)"), "{e}");
    set(&mut h, &dir.join("Nope.TrMbd"));
    let e = h
        .state()
        .assembly_open
        .as_ref()
        .unwrap()
        .error
        .clone()
        .unwrap();
    assert!(e.ends_with("does not exist."), "{e}");
    let newer = dir.join("Newer.TrMbd");
    let text = std::fs::read_to_string(&file).unwrap();
    let bumped = text.replacen("\"version\": 1", "\"version\": 99", 1);
    assert_ne!(bumped, text, "the version field is found: {text}");
    std::fs::write(&newer, bumped).unwrap();
    set(&mut h, &newer);
    assert!(
        h.state().assembly_docs.is_empty(),
        "a newer file opens nothing"
    );
    assert!(h.state().assembly_open.as_ref().unwrap().error.is_some());
    set(&mut h, &file);
    assert!(h.state().assembly_open.is_none(), "the window closed");
    assert!(h
        .state()
        .open_tabs()
        .iter()
        .any(|t| t.title() == "Sys.TrMbd"));

    // a system dialog that is not available: the window, Browse… off with the reason
    h.state_mut().assembly_picker = Some(picker_unavailable);
    open_item(&mut h);
    let d = h.state().assembly_open.clone().expect("the window opens");
    assert_eq!(
        d.browse_off.as_deref(),
        Some("The system file dialog is not available (no portal) – type or paste the path.")
    );
    key(&mut h, egui::Key::Escape, egui::Modifiers::NONE);
    assert!(h.state().assembly_open.is_none(), "Esc closes it");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn open_multi_board_assembly_cancelled_dialog_opens_nothing() {
    let mut app = TracetiumApp::new();
    app.assembly_picker = Some(picker_cancelled);
    let mut h = harness(app);
    h.get_by_label("File").click();
    h.run_steps(10);
    h.get_by_label("Open Multi-board Assembly…").click();
    h.run_steps(10);
    assert!(h.state().assembly_open.is_none());
    assert!(h.state().assembly_docs.is_empty());
}

/// Q-294 (G27 D3): the Start page lists New and Open of a multi-board assembly.
#[test]
fn start_page_lists_new_and_open_multi_board_assembly() {
    let mut h = harness(TracetiumApp::new());
    h.get_by_label("Create Assembly…").click();
    h.run_steps(10);
    assert!(h.state().new_project.as_ref().is_some_and(|n| n.locked));
    key(&mut h, egui::Key::Escape, egui::Modifiers::NONE);
    assert!(h.state().new_project.is_none());
    h.get_by_label("Open Assembly…").click();
    h.run_steps(10);
    assert!(h.state().assembly_open.is_some());
}

fn bar_shown(h: &Harness<'static, TracetiumApp>) -> bool {
    h.query_by_label("Active Bar: Select").is_some()
}

fn click_tab(h: &mut Harness<'static, TracetiumApp>, title: &str) {
    h.get_by_label(&format!("{title} tab")).click();
    h.run_steps(10);
}

/// Q-298: the PCB Active Bar is drawn only while its board is the tab in front – an assembly tab (or the Start
/// page) opened over the board hides it, a click on the board tab shows it again, and a board in a leaf of its own
/// beside the assembly keeps it.
#[test]
fn board_active_bar_is_hidden_behind_an_assembly_tab() {
    let dir = temp("abar");
    let prj = tr_io_refeda::sample::write_sample_project(&dir.join("sample")).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = harness(app);
    h.run_steps(10);
    assert!(bar_shown(&h), "board tab in front: bar shown");
    let k = h.state_mut().new_assembly(&dir, "Sys").unwrap();
    h.run_steps(10);
    assert_eq!(h.state().focused_assembly(), Some(k.clone()));
    assert!(!bar_shown(&h), "assembly tab in front: no board bar");
    click_tab(&mut h, "Demo.PcbDoc");
    assert!(bar_shown(&h), "board tab clicked: bar back");
    click_tab(&mut h, "Sys.TrMbd");
    assert!(!bar_shown(&h));
    h.state_mut().show_home();
    h.run_steps(10);
    assert!(!bar_shown(&h), "Start page in front: no board bar");
    click_tab(&mut h, "Demo.PcbDoc");
    assert!(bar_shown(&h));
    // the assembly in a leaf of its own beside the board: the board stays in front of its leaf
    let asm = tr_ui::Tab::Assembly(k.clone());
    let board = tr_ui::Tab::Document("Demo.PcbDoc".into());
    {
        let d = h.state_mut().dock_mut();
        let at = d.find_tab(&asm).unwrap();
        d.remove_tab(at);
        let b = d.find_tab(&board).unwrap();
        d.main_surface_mut()
            .split_right(b.node, 0.5, vec![asm.clone()]);
    }
    h.run_steps(10);
    click_tab(&mut h, "Sys.TrMbd");
    assert_eq!(h.state().focused_assembly(), Some(k));
    assert!(bar_shown(&h), "board in front of its own leaf: bar shown");
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- Q-298 step 2: the Project column shows the project file name, the full path in its hover ----

/// A board project four folders above the assembly (`../../../../boards/Main.PrjPcb`): the Boards table shows
/// `Main.PrjPcb` (as the Projects panel row does), never the `../` chain; the hover of the cell has the full,
/// cleaned path and the stored text; a missing project shows red with the status in the hover.
#[test]
fn project_column_shows_the_file_name_and_the_full_path_in_the_hover() {
    let dir = temp("q298");
    let prj = board_project(&dir.join("boards"), "Main", &["Main.PcbDoc"]);
    let deep = dir.join("x").join("y").join("z");
    std::fs::create_dir_all(&deep).unwrap();
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&deep, "Sys").unwrap();
    app.assembly_add_board(&k, &prj, None).unwrap();
    let stored = "../../../../boards/Main.PrjPcb";
    assert_eq!(
        rows(&app, &k)[0].1,
        stored,
        "stored relative to the assembly"
    );
    let mut h = harness(app);
    assert!(
        h.query_by_label("Main.PrjPcb").is_some(),
        "file name in the table"
    );
    assert!(
        h.query_by_label(stored).is_none(),
        "no ../ chain in the table"
    );
    assert!(
        h.query_by_label("MB1  Main.PrjPcb › Main.PcbDoc").is_some(),
        "the Projects panel row keeps its text"
    );
    let id = h.state().assembly_docs[&k].rows()[0];
    let hover = h.state().assembly_docs[&k].project_hover(id);
    let full = tr_ui::assembly_doc::clean_path(&prj);
    assert_eq!(
        hover,
        format!("{}\nstored in the assembly: {stored}", full.display())
    );
    assert!(
        !hover.lines().next().unwrap().contains(".."),
        "the hover path is cleaned: {hover}"
    );
    h.get_by_label("Main.PrjPcb").hover();
    h.run_steps(200);
    assert!(
        h.query_by_label_contains("stored in the assembly: ../../../../boards/Main.PrjPcb")
            .is_some(),
        "the cell's hover is shown"
    );
    // the project disappears: same name, red, the status in the hover
    std::fs::remove_file(&prj).unwrap();
    h.state_mut()
        .assembly_docs
        .get_mut(&k)
        .unwrap()
        .reload_boards();
    h.run_steps(5);
    assert!(h.query_by_label("Main.PrjPcb").is_some());
    let hover = h.state().assembly_docs[&k].project_hover(id);
    assert!(
        hover.ends_with(&format!("\nboard project missing: {stored}")),
        "{hover}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// ---- Q-262: assemblies in File › Recent Projects and on the Start page ----

#[test]
fn assembly_goes_into_recent_and_reopens_from_the_menu_and_the_start_page() {
    let dir = temp("q262");
    let prj = board_project(&dir.join("boards"), "Main", &["Main.PcbDoc"]);
    let cfg = dir.join("cfg");
    let mut app = TracetiumApp::new();
    app.config_dir = Some(cfg.clone());
    app.open_project(&prj).unwrap();
    let k = app.new_assembly(&dir, "Sys").unwrap();
    // one most-recent-first list: the assembly in front of the board project, stored in the config file
    assert_eq!(app.recent.len(), 2, "{:?}", app.recent);
    assert!(app.recent[0].ends_with("Sys/Sys.TrMbd"), "{:?}", app.recent);
    assert!(app.recent[1].ends_with("Main.PrjPcb"), "{:?}", app.recent);
    assert!(std::fs::read_to_string(cfg.join("recent_projects.txt"))
        .unwrap()
        .contains("Sys.TrMbd"));
    // the Open Project dialog still starts in the board project's folder
    assert_eq!(
        std::fs::canonicalize(app.last_folder().unwrap()).unwrap(),
        std::fs::canonicalize(prj.parent().unwrap()).unwrap()
    );
    // Add Board Project… offers the board project, never the assembly
    app.open_add_board(&k);
    let c = app.assembly_add.take().unwrap().candidates;
    assert_eq!(c.len(), 1, "{c:?}");
    assert!(c[0].0.ends_with("Main.PrjPcb"));
    let entry = tr_ui::recent::menu_label(&app.recent[0]);
    assert!(entry.ends_with(" (assembly)"), "{entry}");
    let mut h = harness(app);

    // closed, then File › Recent Projects › <path> (assembly) opens the tab again; the board project stays open
    key(&mut h, egui::Key::F4, egui::Modifiers::CTRL);
    assert!(h.state().assembly_docs.is_empty(), "the tab closed");
    h.get_by_label("File").click();
    h.run_steps(10);
    h.get_by_label_contains("Recent Projects").click();
    h.run_steps(10);
    h.get_by_label(&entry).click();
    h.run_steps(10);
    assert!(
        h.state()
            .open_tabs()
            .iter()
            .any(|t| t.title() == "Sys.TrMbd"),
        "messages: {:?}",
        h.state().messages
    );
    assert_eq!(
        h.state().project.as_ref().map(|p| p.file.clone()),
        Some(prj.clone()),
        "the board project stays open"
    );
    let recent = h.state().recent.clone();
    assert_eq!(recent.len(), 2, "no duplicate row: {recent:?}");

    // Start page: the assembly row is marked and opens the tab; a vanished one says what to do
    let mut app = TracetiumApp::new();
    app.recent = vec![
        dir.join("gone").join("Gone.TrMbd"),
        recent[0].clone(),
        recent[1].clone(),
    ];
    let mut h = harness(app);
    h.get_by_label("Recent projects and assemblies");
    h.get_by_label("Main.PrjPcb");
    // right-click on the row: its actions (G27 D5)
    h.get_by_label("Sys.TrMbd (assembly)").click_secondary();
    h.run_steps(10);
    h.get_by_label("Copy Path");
    h.get_by_label("Open").click();
    h.run_steps(10);
    assert!(
        h.state()
            .open_tabs()
            .iter()
            .any(|t| t.title() == "Sys.TrMbd"),
        "messages: {:?}",
        h.state().messages
    );
    assert!(h.state().project.is_none(), "no project was opened");
    let start = h.state().recent.clone();
    assert!(
        start[0].ends_with("Sys.TrMbd"),
        "moved to the front: {start:?}"
    );

    // a vanished assembly: one Messages line with what to do, nothing opens
    let mut app = TracetiumApp::new();
    app.recent = vec![dir.join("gone").join("Gone.TrMbd")];
    let mut h = harness(app);
    h.get_by_label("Gone.TrMbd (assembly)").click();
    h.run_steps(10);
    assert!(h.state().assembly_docs.is_empty());
    let m: Vec<&String> = h
        .state()
        .messages
        .iter()
        .filter(|m| m.contains("Gone.TrMbd"))
        .collect();
    assert_eq!(m.len(), 1, "{:?}", h.state().messages);
    assert!(
        m[0].starts_with("Not found:") && m[0].contains("File › Open Multi-board Assembly…"),
        "{}",
        m[0]
    );
    let _ = std::fs::remove_dir_all(&dir);
}
