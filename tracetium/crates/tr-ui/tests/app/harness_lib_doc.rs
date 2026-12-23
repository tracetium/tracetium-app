//! QUEUE Q-216 ph2: the harness library document (our `.TrHlib` format) – File › New › Harness Library… (name +
//! folder), the four tables filled by keyboard (Add <row>, type, Tab to the next cell, Enter ends), Ctrl+S, Undo of a
//! new row removes it whole, Esc in a cell keeps the old value, Ctrl+F4 closes, the file opened again shows the rows.
//! Synthetic parts only (`SYN-…`, maker "Synthetic").
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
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

/// "Add <row>", then the cells in column order (Tab between them, Enter after the last).
fn add_row(h: &mut Harness<'static, TracetiumApp>, button: &str, cells: &[&str]) {
    h.get_by_label(button).click();
    h.run();
    h.run();
    for (i, c) in cells.iter().enumerate() {
        if !c.is_empty() {
            type_text(h, c);
        }
        let last = i + 1 == cells.len();
        key(
            h,
            if last {
                egui::Key::Enter
            } else {
                egui::Key::Tab
            },
            egui::Modifiers::NONE,
        );
        h.run();
    }
}

fn show_table(h: &mut Harness<'static, TracetiumApp>, prefix: &str) {
    let n = h
        .query_all_by_label_contains(prefix)
        .next()
        .expect("table tab");
    n.click();
    h.run();
}

/// IDs of our format replaced by `<kind>_*` (they are random; their form is checked separately).
fn mask_ids(text: &str) -> (String, usize) {
    let mut out = String::new();
    let mut n = 0;
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let hit = ["hlb_", "fam_", "hsg_", "ctc_", "bmp_"]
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
            n += 1;
            i += 36;
        } else {
            out.push(b[i] as char);
            i += 1;
        }
    }
    (out, n)
}

/// The library the keyboard sequence writes, IDs masked (the same text is checked by the installed ui-script hlnew
/// in tools/install_test.sh and tools/install_test.ps1).
const EXPECTED: &str = r#"{
  "format": "tracetium-harness-library",
  "version": 1,
  "id": "hlb_*",
  "name": "Syn",
  "families": [
    {
      "id": "fam_*",
      "name": "SYN-2.54 crimp",
      "maker": "Synthetic",
      "pitch": 254000000,
      "rows": 1,
      "keying": [],
      "source": "measured",
      "note": ""
    }
  ],
  "housings": [
    {
      "id": "hsg_*",
      "mpn": "SYN-H2",
      "maker": "Synthetic",
      "family": "fam_*",
      "role": "receptacle",
      "positions": 2,
      "rows": 1,
      "keying": "",
      "contacts": ["ctc_*"],
      "mates": ["SYN-B2"],
      "source": "measured"
    }
  ],
  "contacts": [
    {
      "id": "ctc_*",
      "mpn": "SYN-C1",
      "maker": "Synthetic",
      "families": ["fam_*"],
      "gender": "socket",
      "wire_min": 200000,
      "wire_max": 500000,
      "insulation_min": 100000000,
      "insulation_max": 160000000,
      "plating": "Sn",
      "rating_ma": 3000,
      "source": "measured"
    }
  ],
  "board_mpns": [
    {
      "id": "bmp_*",
      "mpn": "SYN-B2",
      "maker": "Synthetic",
      "family": "fam_*",
      "role": "header",
      "positions": 2,
      "rows": 1,
      "keying": "",
      "source": "measured"
    }
  ]
}
"#;

#[test]
fn new_harness_library_filled_by_keyboard_saves_and_reopens() {
    let dir = std::env::temp_dir().join(format!("tr-ui-hlib-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut h = harness(TracetiumApp::new());

    // File › New › Harness Library…
    h.get_by_label("File").click();
    h.run();
    h.get_by_label_contains("New").hover();
    h.run_steps(10);
    h.get_by_label("Harness Library…").click();
    h.run();
    h.get_by_label("Harness Library Name field").click();
    h.run();
    type_text(&mut h, "Syn");
    h.get_by_label("Harness Library Folder field").click();
    h.run();
    key(&mut h, egui::Key::A, egui::Modifiers::COMMAND);
    type_text(&mut h, &dir.to_string_lossy());
    h.get_by_label("Create").click();
    h.run();
    h.run();
    let file = dir.join("Syn.TrHlib");
    assert!(file.is_file(), "the new library is written at once");
    assert!(h
        .state()
        .open_tabs()
        .iter()
        .any(|t| t.title() == "Syn.TrHlib"));
    assert!(
        h.state().focused_harness().is_some(),
        "the new tab has the keyboard"
    );

    add_row(
        &mut h,
        "Add Family",
        &[
            "SYN-2.54 crimp",
            "Synthetic",
            "2.54mm",
            "1",
            "",
            "measured",
            "",
        ],
    );
    assert!(h.query_by_label("SYN-2.54 crimp").is_some());
    show_table(&mut h, "Contacts (");
    add_row(
        &mut h,
        "Add Contact",
        &[
            "SYN-C1",
            "Synthetic",
            "SYN-2.54 crimp",
            "socket",
            "0.2-0.5",
            "1.0-1.6mm",
            "Sn",
            "3A",
            "measured",
        ],
    );
    show_table(&mut h, "Housings (");
    add_row(
        &mut h,
        "Add Housing",
        &[
            "SYN-H2",
            "Synthetic",
            "SYN-2.54 crimp",
            "receptacle",
            "2",
            "1",
            "",
            "SYN-C1",
            "SYN-B2",
            "measured",
        ],
    );
    show_table(&mut h, "Board MPNs (");
    add_row(
        &mut h,
        "Add Board MPN",
        &[
            "SYN-B2",
            "Synthetic",
            "SYN-2.54 crimp",
            "header",
            "2",
            "1",
            "",
            "measured",
        ],
    );
    {
        let key = h.state().focused_harness().unwrap();
        let d = &h.state().harness_docs[&key];
        assert!(d.edit.is_none(), "Enter ended the row");
        assert!(d.lib.incomplete().is_empty(), "{:?}", d.lib.incomplete());
        assert_eq!(d.lib.housings[0].contacts, vec![d.lib.contacts[0].id]);
        assert!(d.is_dirty());
    }
    assert!(
        h.query_by_label("Syn.TrHlib * tab").is_some()
            || h.query_by_label("Syn.TrHlib tab").is_some()
    );

    // Ctrl+S
    key(&mut h, egui::Key::S, egui::Modifiers::COMMAND);
    let key0 = h.state().focused_harness().unwrap();
    assert!(!h.state().harness_docs[&key0].is_dirty(), "saved");
    let saved = std::fs::read_to_string(&file).unwrap();

    // Undo of a new row removes it whole
    add_row(&mut h, "Add Board MPN", &["SYN-B9", "Synthetic"]);
    assert_eq!(h.state().harness_docs[&key0].lib.board_mpns.len(), 2);
    key(&mut h, egui::Key::Z, egui::Modifiers::COMMAND);
    assert_eq!(h.state().harness_docs[&key0].lib.board_mpns.len(), 1);
    assert!(
        !h.state().harness_docs[&key0].is_dirty(),
        "back at the saved state"
    );

    // Esc in a cell keeps the old value
    h.get_by_label("SYN-B2").click();
    h.run();
    h.run();
    key(&mut h, egui::Key::A, egui::Modifiers::COMMAND);
    type_text(&mut h, "SYN-XX");
    key(&mut h, egui::Key::Escape, egui::Modifiers::NONE);
    assert_eq!(
        h.state().harness_docs[&key0].lib.board_mpns[0].mpn,
        "SYN-B2"
    );
    assert!(h.query_by_label("SYN-B2").is_some());

    // Ctrl+F4 closes (nothing to ask), the file opened again shows the four rows
    key(&mut h, egui::Key::F4, egui::Modifiers::CTRL);
    h.run();
    assert!(h.state().harness_docs.is_empty());
    assert!(!h
        .state()
        .open_tabs()
        .iter()
        .any(|t| t.title() == "Syn.TrHlib"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), saved);
    h.state_mut().open_input(&file.to_string_lossy()).unwrap();
    h.run();
    h.run();
    assert!(
        h.query_by_label("SYN-2.54 crimp").is_some(),
        "Families shown first"
    );
    for (tab, label) in [
        ("Housings (", "SYN-H2"),
        ("Contacts (", "SYN-C1"),
        ("Board MPNs (", "SYN-B2"),
    ] {
        show_table(&mut h, tab);
        assert!(h.query_by_label(label).is_some(), "{label}");
    }
    let (masked, ids) = mask_ids(&saved);
    assert_eq!(
        ids, 9,
        "library + 4 rows + family in 3 rows + contact in the housing: {masked}"
    );
    assert_eq!(masked, EXPECTED, "the saved file except its IDs");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A modified library asks Save / Don't Save / Cancel on Ctrl+F4; Cancel keeps it, Don't Save drops the change.
#[test]
fn closing_a_modified_library_asks() {
    let dir = std::env::temp_dir().join(format!("tr-ui-hlib-ask-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut app = TracetiumApp::new();
    let key0 = app.new_harness(&dir, "Ask").unwrap();
    let mut h = harness(app);
    add_row(&mut h, "Add Family", &["F"]);
    assert!(h.state().harness_docs[&key0].is_dirty());
    key(&mut h, egui::Key::F4, egui::Modifiers::CTRL);
    assert!(h.query_by_label("Save changes to Ask.TrHlib?").is_some());
    h.get_by_label("Cancel").click();
    h.run();
    assert!(h.state().harness_docs.contains_key(&key0));
    key(&mut h, egui::Key::F4, egui::Modifiers::CTRL);
    h.get_by_label("Don't Save").click();
    h.run();
    h.run();
    assert!(h.state().harness_docs.is_empty());
    let back = tr_model::harness_lib::HarnessLibrary::from_bytes(
        &std::fs::read(dir.join("Ask.TrHlib")).unwrap(),
    )
    .unwrap();
    assert!(back.families.is_empty(), "not saved");
    let _ = std::fs::remove_dir_all(&dir);
}

fn disabled(h: &Harness<'static, TracetiumApp>, label: &str) -> bool {
    egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_label(label)).is_disabled()
}

fn menu(h: &mut Harness<'static, TracetiumApp>, name: &str) {
    h.get_by_label(name).click();
    h.run();
}

/// Family names in the saved file, sorted (the file keeps its rows in ID order, and IDs are random).
fn families_on_disk(path: &std::path::Path) -> Vec<String> {
    tr_model::harness_lib::HarnessLibrary::from_bytes(&std::fs::read(path).unwrap())
        .unwrap()
        .families
        .iter()
        .map(|f| f.name.clone())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// QUEUE Q-257: with a library tab focused, Edit › Undo / Redo name the library's step and act on it, File › Save
/// writes it, File › Save All writes it too (also with no project open); both are disabled when nothing is modified.
#[test]
fn edit_and_file_menus_act_on_a_focused_library() {
    let dir = std::env::temp_dir().join(format!("tr-ui-hlib-menus-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("Menus.TrHlib");
    let mut app = TracetiumApp::new();
    let key0 = app.new_harness(&dir, "Menus").unwrap();
    let mut h = harness(app);
    // nothing modified: Save and Save All disabled, Undo / Redo without a step
    menu(&mut h, "File");
    assert!(
        disabled(&h, "Save  Ctrl+S"),
        "a saved library: Save disabled"
    );
    assert!(
        disabled(&h, "Save All"),
        "nothing modified: Save All disabled"
    );
    h.key_press(egui::Key::Escape);
    h.run();
    menu(&mut h, "Edit");
    assert!(disabled(&h, "Undo") && disabled(&h, "Redo"));
    h.key_press(egui::Key::Escape);
    h.run();
    add_row(&mut h, "Add Family", &["SYN-M1"]);
    assert!(h.state().harness_docs[&key0].is_dirty());
    // Edit › Undo Add Family removes the row, Edit › Redo Add Family brings it back
    menu(&mut h, "Edit");
    h.get_by_label("Undo Add Family  Ctrl+Z").click();
    h.run();
    h.run();
    assert!(h.query_by_label("SYN-M1").is_none(), "undone from the menu");
    assert!(h.state().harness_docs[&key0].lib.families.is_empty());
    menu(&mut h, "Edit");
    h.get_by_label("Redo Add Family  Ctrl+Y").click();
    h.run();
    h.run();
    assert!(h.query_by_label("SYN-M1").is_some(), "redone from the menu");
    // File › Save writes the library
    menu(&mut h, "File");
    assert!(!disabled(&h, "Save  Ctrl+S"));
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    h.run();
    assert!(!h.state().harness_docs[&key0].is_dirty());
    assert_eq!(families_on_disk(&file), ["SYN-M1"]);
    menu(&mut h, "File");
    assert!(disabled(&h, "Save  Ctrl+S"), "saved: Save disabled again");
    h.key_press(egui::Key::Escape);
    h.run();
    // a second family, written by File › Save All (no project is open)
    add_row(&mut h, "Add Family", &["SYN-M2"]);
    menu(&mut h, "File");
    assert!(
        !disabled(&h, "Save All"),
        "a modified library: Save All enabled"
    );
    h.get_by_label("Save All").click();
    h.run();
    h.run();
    assert!(!h.state().harness_docs[&key0].is_dirty());
    assert_eq!(families_on_disk(&file), ["SYN-M1", "SYN-M2"]);
    menu(&mut h, "File");
    assert!(disabled(&h, "Save All"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Q-298: a harness library tab opened over a board hides the board's Active Bar; the board tab brings it back.
#[test]
fn board_active_bar_is_hidden_behind_a_library_tab() {
    let dir = std::env::temp_dir().join(format!("tr-ui-hlib-abar-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let prj = tr_io_refeda::sample::write_sample_project(&dir.join("sample")).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = harness(app);
    h.run_steps(10);
    let bar = |h: &Harness<'static, TracetiumApp>| h.query_by_label("Active Bar: Select").is_some();
    assert!(bar(&h), "board tab in front: bar shown");
    h.state_mut().new_harness(&dir, "Lib").unwrap();
    h.run_steps(10);
    assert!(!bar(&h), "library tab in front: no board bar");
    h.get_by_label("Demo.PcbDoc tab").click();
    h.run_steps(10);
    assert!(bar(&h), "board tab clicked: bar back");
    let _ = std::fs::remove_dir_all(&dir);
}
