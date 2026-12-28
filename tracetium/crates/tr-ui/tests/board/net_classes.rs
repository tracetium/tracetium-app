//! QUEUE Q-384: Design › Classes… and Design › Create NetClass from Selected Nets on a board.
//! New, rename, members, delete – each OK is one undo step, two saves one after the other keep it; a class that a rule
//! names is neither renamed nor deleted; All Nets and the classes of a KiCad board are shown only.
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use tr_model::{NetId, ObjectId, RuleKind, Scope};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";
type H = Harness<'static, TracetiumApp>;

struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn harness(app: TracetiumApp) -> H {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1400.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn sample(tag: &str) -> (Scratch, H) {
    let dir = std::env::temp_dir().join(format!("tr-ui-net-classes-{}-{tag}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    (Scratch(dir), harness(app))
}

fn board(h: &H) -> &tr_model::Board {
    let p = h.state().project.as_ref().unwrap();
    p.boards[DOC].as_ref().unwrap().board()
}

fn net(h: &H, name: &str) -> NetId {
    board(h).net_by_name(name).unwrap().id
}

/// The classes of the board: name and members, sorted.
fn classes(b: &tr_model::Board) -> Vec<(String, Vec<String>)> {
    let class = |c: &tr_model::NetClass| {
        let names = c.nets.iter().map(|n| b.net(*n).unwrap().name.clone());
        let mut names: Vec<String> = names.collect();
        names.sort();
        (c.name.clone(), names)
    };
    b.net_classes().iter().map(class).collect()
}

fn class(name: &str, nets: &[&str]) -> (String, Vec<String>) {
    (name.into(), nets.iter().map(|n| n.to_string()).collect())
}

fn editor(h: &mut H) -> &mut tr_edit::BoardEditor {
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_editor(DOC).unwrap()
}

fn select(h: &mut H, objects: Vec<ObjectId>) {
    let p = h.state_mut().project.as_mut().unwrap();
    p.board_selection.insert(DOC.into(), objects);
    h.run();
}

fn press(h: &mut H, path: &[&str]) {
    for label in path {
        h.get_by_label(label).click();
        h.run();
    }
}

fn enabled(h: &H, label: &str) -> bool {
    !h.get_by_label(label).accesskit_node().is_disabled()
}

fn type_name(h: &mut H, name: &str) {
    h.get_by_label("Class Name").click();
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.run();
    h.event(egui::Event::Text(name.into()));
    h.run();
}

fn save(h: &mut H, dir: &std::path::Path) -> tr_model::Board {
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run();
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    b
}

#[test]
fn a_class_is_made_filled_renamed_and_deleted_with_two_saves() {
    let (dir, mut h) = sample("whole");
    let depth = editor(&mut h).undo_depth();
    press(&mut h, &["Design", "Classes…"]);
    // All Nets has every net and is not to be changed
    h.get_by_label("Members (4)");
    h.get_by_label("Other nets (0)");
    assert!(!enabled(&h, "Delete Class"));
    press(&mut h, &["New Class"]);
    // the name is selected: typing replaces it
    h.event(egui::Event::Text("HV".into()));
    h.run();
    press(&mut h, &["GND", "SIG", "Add to Class"]);
    h.get_by_label("Members (2)");
    h.get_by_label("Changes wait – OK or Apply makes them one undo step.");
    assert!(classes(board(&h)).is_empty(), "nothing before OK");
    press(&mut h, &["Apply"]);
    assert_eq!(classes(board(&h)), [class("HV", &["GND", "SIG"])]);
    assert_eq!(editor(&mut h).undo_depth(), depth + 1);
    assert_eq!(editor(&mut h).undo_label(), Some("Edit Net Classes"));
    let b = save(&mut h, &dir.0);
    assert_eq!(classes(&b), [class("HV", &["GND", "SIG"])]);

    // the second save: another name, one net less
    press(&mut h, &["SIG", "Remove from Class"]);
    type_name(&mut h, "Mains");
    press(&mut h, &["OK"]);
    assert!(h.state().net_classes.is_none(), "OK closes the window");
    let b = save(&mut h, &dir.0);
    assert_eq!(classes(&b), [class("Mains", &["GND"])]);

    press(&mut h, &["Design", "Classes…", "Delete Class", "OK"]);
    assert!(classes(board(&h)).is_empty());
    let b = save(&mut h, &dir.0);
    assert!(classes(&b).is_empty());
}

#[test]
fn a_name_that_is_not_taken_holds_ok_back() {
    let (_dir, mut h) = sample("names");
    let gnd = net(&h, "GND");
    editor(&mut h).edit_with("class", |b| {
        b.add_net_class("HV", vec![gnd]);
    });
    press(&mut h, &["Design", "Classes…", "New Class"]);
    for (name, why) in [
        ("hv", "the board has a net class hv already"),
        ("", "Not taken: "),
        ("A|B", "Not taken: "),
        ("All Signals", "belong to classes the board keeps itself"),
        ("<Outside>", "belong to classes the board keeps itself"),
        ("Čidla", "Not taken: "),
    ] {
        type_name(&mut h, "x");
        type_name(&mut h, name);
        if name.is_empty() {
            h.key_press(egui::Key::Backspace);
            h.run();
        }
        h.get_by_label_contains(why);
        assert!(!enabled(&h, "OK"), "{name}");
    }
    type_name(&mut h, "LV");
    press(&mut h, &["OK"]);
    assert_eq!(
        classes(board(&h)),
        [class("HV", &["GND"]), class("LV", &[])]
    );
}

#[test]
fn a_class_that_a_rule_names_keeps_its_name_and_its_place() {
    let (_dir, mut h) = sample("rule");
    let gnd = net(&h, "GND");
    editor(&mut h).edit_with("class and rule", |b| {
        b.add_net_class("HV", vec![gnd]);
        let scope = Scope::NetClass("HV".into());
        b.add_rule(
            "Clearance_HV",
            1,
            scope,
            Scope::All,
            RuleKind::ShortCircuit { allowed: false },
        );
    });
    press(&mut h, &["Design", "Classes…"]);
    h.get_by_label("Named by Clearance_HV: the class can be neither renamed nor deleted.");
    assert!(!enabled(&h, "Delete Class"));
    assert!(!enabled(&h, "Class Name"));
    // its members are free
    press(&mut h, &["SIG", "Add to Class", "OK"]);
    assert_eq!(classes(board(&h)), [class("HV", &["GND", "SIG"])]);
}

#[test]
fn a_rule_made_while_the_window_is_open_still_holds_the_class() {
    let (_dir, mut h) = sample("late-rule");
    editor(&mut h).edit_with("class", |b| {
        b.add_net_class("HV", Vec::new());
    });
    press(&mut h, &["Design", "Classes…", "Delete Class"]);
    editor(&mut h).edit_with("rule", |b| {
        let scope = Scope::NetClass("hv".into());
        b.add_rule(
            "Late",
            1,
            scope,
            Scope::All,
            RuleKind::ShortCircuit { allowed: false },
        );
    });
    press(&mut h, &["OK"]);
    h.get_by_label("The rule Late names the net class HV: it can be neither renamed nor deleted.");
    assert_eq!(classes(board(&h)), [class("HV", &[])]);
}

#[test]
fn an_undo_behind_waiting_changes_writes_nothing() {
    let (_dir, mut h) = sample("undo");
    editor(&mut h).edit_with("class", |b| {
        b.add_net_class("HV", Vec::new());
    });
    press(&mut h, &["Design", "Classes…", "SIG", "Add to Class"]);
    editor(&mut h).undo();
    h.run();
    press(&mut h, &["OK"]);
    h.get_by_label_contains("changed while this window was open");
    assert!(classes(board(&h)).is_empty());
    // without waiting changes the window follows the board
    press(&mut h, &["Cancel", "Design", "Classes…"]);
    editor(&mut h).redo();
    h.run();
    h.get_by_label("HV");
}

#[test]
fn a_class_of_the_selected_nets() {
    let (_dir, mut h) = sample("selected");
    press(&mut h, &["Design"]);
    assert!(!enabled(&h, "Create NetClass from Selected Nets"));
    h.key_press(egui::Key::Escape);
    h.run();
    let r1 = board(&h).component_by_designator("R1").unwrap().id;
    let via = board(&h).vias().iter().next().unwrap().id;
    let pour = board(&h).polygons().iter().next().unwrap().id;
    // a component gives the nets of its pads, a pour its own
    select(&mut h, vec![ObjectId(pour.0)]);
    press(&mut h, &["Design", "Create NetClass from Selected Nets"]);
    h.event(egui::Event::Text("Return".into()));
    h.run();
    select(&mut h, vec![ObjectId(r1.0), ObjectId(via.0)]);
    press(&mut h, &["Add Nets of Selection"]);
    h.get_by_label("1 net added.");
    press(&mut h, &["OK"]);
    assert_eq!(classes(board(&h)), [class("Return", &["GND", "SIG"])]);
}

#[test]
fn a_member_that_is_not_on_the_board_is_shown_and_can_go() {
    let (_dir, mut h) = sample("absent");
    editor(&mut h).edit_with("class", |b| {
        let id = b.add_net_class("HV", Vec::new());
        b.net_class_mut(id).unwrap().absent = vec!["GONE".into(), "KEPT".into()];
    });
    press(&mut h, &["Design", "Classes…"]);
    h.get_by_label("KEPT (not on the board)");
    press(
        &mut h,
        &["GONE (not on the board)", "Remove from Class", "OK"],
    );
    let b = board(&h);
    assert_eq!(b.net_classes().iter().next().unwrap().absent, ["KEPT"]);
}

#[test]
fn the_classes_of_a_kicad_board_are_only_shown() {
    use std::path::Path;
    let dir = std::env::temp_dir().join(format!("tr-ui-net-classes-{}-kicad", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dir = Scratch(dir);
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tr-io-kicad/tests/fixtures");
    for (from, to) in [
        ("demo7/demo.kicad_sch", "demo.kicad_sch"),
        ("demo7/load.kicad_sch", "load.kicad_sch"),
        ("board7/board.kicad_pcb", "demo.kicad_pcb"),
    ] {
        std::fs::copy(src.join(from), dir.0.join(to)).unwrap();
    }
    let pro =
        "{\n  \"meta\": {\n    \"filename\": \"demo.kicad_pro\",\n    \"version\": 1\n  }\n}\n";
    std::fs::write(dir.0.join("demo.kicad_pro"), pro).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&dir.0.join("demo.kicad_pro")).unwrap();
    app.open_document("demo.kicad_pcb");
    let mut h = harness(app);
    press(&mut h, &["Design"]);
    assert!(!enabled(&h, "Create NetClass from Selected Nets"));
    press(&mut h, &["Classes…"]);
    h.get_by_label_contains("of a .kicad_pcb / .kicad_pro project are shown only");
    for b in [
        "New Class",
        "Delete Class",
        "Add to Class",
        "Remove from Class",
        "Class Name",
    ] {
        assert!(!enabled(&h, b), "{b}");
    }
}
#[test]
fn the_window_stays_as_high_as_its_lists() {
    let (_dir, mut h) = sample("height");
    press(&mut h, &["Design", "Classes…", "New Class"]);
    h.run_steps(20);
    let ok = h.get_by_label("OK").rect();
    assert!(ok.bottom() < 500.0, "{ok:?}");
}

/// Review r1-2: renaming back to the name a class has on the board still checks the other rows, and OK refuses two
/// classes of one name.
#[test]
fn the_name_of_the_board_is_not_taken_back_when_another_class_has_it() {
    let (_dir, mut h) = sample("swap");
    editor(&mut h).edit_with("classes", |b| {
        b.add_net_class("Alpha", Vec::new());
        b.add_net_class("Beta", Vec::new());
    });
    press(&mut h, &["Design", "Classes…", "Alpha"]);
    type_name(&mut h, "Gamma");
    press(&mut h, &["Beta"]);
    type_name(&mut h, "Alpha");
    press(&mut h, &["Gamma"]);
    type_name(&mut h, "Alpha");
    h.get_by_label_contains("the board has a net class Alpha already");
    assert!(!enabled(&h, "OK"));
    let names: Vec<String> = h
        .state()
        .net_classes
        .as_ref()
        .unwrap()
        .rows
        .iter()
        .map(|r| r.name.clone())
        .collect();
    assert_eq!(
        names,
        ["Gamma", "Alpha"],
        "the shown class keeps its last name"
    );
    // the last check before the file: two rows of one name are refused by OK itself
    let mut w = h.state().net_classes.clone().unwrap();
    w.show(Some(0));
    w.rows[0].name = "alpha".into();
    assert!(w
        .apply(editor(&mut h))
        .unwrap_err()
        .contains("Two net classes are named alpha"));
    assert_eq!(
        classes(board(&h)),
        [class("Alpha", &[]), class("Beta", &[])]
    );
}

/// Review r1-3: a board behind a sheet and a footprint tab are no target of the two commands.
#[test]
fn the_commands_need_a_board_in_front() {
    let (_dir, mut h) = sample("front");
    let via = board(&h).vias().iter().next().unwrap().id;
    select(&mut h, vec![ObjectId(via.0)]);
    assert_eq!(h.state().net_class_target().as_deref(), Ok(DOC));
    for (doc, why) in [
        ("Top.SchDoc", "the document in front is no board"),
        ("Sample.PcbLib|R0603", "A footprint has no net classes"),
    ] {
        h.state_mut().open_document(doc);
        h.run();
        assert!(
            h.state().net_class_target().unwrap_err().contains(why),
            "{doc}"
        );
        press(&mut h, &["Design"]);
        assert!(!enabled(&h, "Classes…"), "{doc}");
        assert!(!enabled(&h, "Create NetClass from Selected Nets"), "{doc}");
        h.key_press(egui::Key::Escape);
        h.run();
    }
    assert!(!h.state_mut().open_net_classes("Sample.PcbLib|R0603"));
    assert!(h.state().net_classes.is_none());
}

/// Review r1-4: all non-members in, all members out, the nets of the selection out, Shift marks a range, and the
/// right-click menu of a class row.
#[test]
fn bulk_member_actions_range_marking_and_the_row_menu() {
    let (_dir, mut h) = sample("bulk");
    press(&mut h, &["Design", "Classes…", "New Class"]);
    h.event(egui::Event::Text("HV".into()));
    h.run();
    press(&mut h, &["Add All Non-members"]);
    h.get_by_label("Members (4)");
    h.get_by_label("4 nets added.");
    press(&mut h, &["Remove All Members"]);
    h.get_by_label("Members (0)");
    assert!(!enabled(&h, "Remove All Members"));
    // Shift: from the first marked row to the clicked one, in the order shown
    let others: Vec<String> = {
        let mut n: Vec<String> = board(&h).nets().iter().map(|n| n.name.clone()).collect();
        n.sort_by(|a, b| tr_conn::natural(a, b));
        n
    };
    h.get_by_label(&others[0]).click();
    h.run();
    h.get_by_label(&others[2])
        .click_modifiers(egui::Modifiers::SHIFT);
    h.run();
    press(&mut h, &["Add to Class"]);
    h.get_by_label("Members (3)");
    // right-click on a member row: Remove from Class takes it out
    h.get_by_label(&others[1]).click_secondary();
    h.run();
    menu(&mut h, "Remove from Class");
    h.get_by_label("Members (2)");
    h.get_by_label(&others[1]).click_secondary();
    h.run();
    menu(&mut h, "Add to Class");
    h.get_by_label("Members (3)");
    // the nets of the selection leave the class
    let via = board(&h).vias().iter().next().unwrap().id;
    select(&mut h, vec![ObjectId(via.0)]);
    let via_net = board(&h).via(via).unwrap().net.unwrap();
    let was_member = h.state().net_classes.as_ref().unwrap().rows[0]
        .nets
        .contains(&via_net);
    press(&mut h, &["Remove Nets of Selection"]);
    h.get_by_label(if was_member {
        "1 net removed."
    } else {
        "No net of the selection is a member."
    });
    assert!(!h.state().net_classes.as_ref().unwrap().rows[0]
        .nets
        .contains(&via_net));
    // right-click on the row: Rename and Delete; New makes another class
    h.get_by_label("HV").click_secondary();
    h.run();
    menu(&mut h, "Delete Class");
    assert!(h.query_by_label("HV").is_none());
    h.get_by_label("All Nets").click_secondary();
    h.run();
    assert!(
        h.query_by_label("Rename Class").is_none(),
        "All Nets has no menu"
    );
    press(&mut h, &["New Class"]);
    h.event(egui::Event::Text("LV".into()));
    h.run();
    press(&mut h, &["OK"]);
    assert_eq!(classes(board(&h)), [class("LV", &[])]);
}

/// Click the entry `label` of the open menu (the window has a button of the same name behind it).
fn menu(h: &mut H, label: &str) {
    let all: Vec<_> = h.query_all_by_label(label).collect();
    assert_eq!(all.len(), 2, "{label}: the button and the menu entry");
    all[1].click();
    h.run();
}
