//! Harnesses in the assembly tab: Connect with Harness for two connectors and in place of a direct connection, the
//! tables, plugging, Add Harness File, and the harness in the block view.
use super::assembly_connect::harness;
use super::assembly_props::two_boards;
use egui_kittest::kittest::Queryable;
use tr_model::assembly_check::Target;
use tr_model::our_id::OurId;
use tr_ui::assembly_cmds::AsmCmd;
use tr_ui::assembly_doc::AssemblyDoc;
use tr_ui::assembly_harness::read_harness;
use tr_ui::assembly_harness_edit::Col;
use tr_ui::TracetiumApp;

/// MB1 with J1 and MB2 with J2, both in the assembly (pin 1 VIN, pin 2 GND).
pub(super) fn joined(tag: &str) -> (TracetiumApp, String, [OurId; 2]) {
    let (mut app, k, b1, b2) = two_boards(tag);
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    for board in [b1, b2] {
        let parts = doc.board_read(board).unwrap().components.clone();
        doc.ed.import_connectors(board, &parts).unwrap();
    }
    let id = |name| doc.connector_by_name(name).unwrap();
    let ends = [id("MB1:J1"), id("MB2:J2")];
    (app, k, ends)
}

#[test]
fn two_connectors_get_a_harness_file_and_one_undo_step() {
    let (mut app, k, ends) = joined("hn-two");
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    assert!(!AsmCmd::ConnectHarness.enabled(doc));
    doc.sel_connectors = ends.to_vec();
    assert!(AsmCmd::ConnectHarness.enabled(doc));
    app.assembly_run(&k, AsmCmd::ConnectHarness);
    assert_eq!(
        app.messages.last().map(String::as_str),
        Some("Harness W1 connects MB1:J1 and MB2:J2 with 2 wires, file Harnesses/W1.TrHar.")
    );
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    assert_eq!(doc.undo_label(), Some("Add Harness W1"));
    let file = doc.dir().join("Harnesses/W1.TrHar");
    let on_disk = read_harness(&file).unwrap();
    let signals: Vec<_> = on_disk
        .wires_in_order()
        .iter()
        .map(|w| w.signal.clone())
        .collect();
    assert_eq!(signals, ["VIN", "GND"], "named after the nets of MB1");
    let w1 = doc.sel_harness.as_ref().unwrap().harness;
    assert_eq!(doc.harness_ends_text(w1), "P1 → MB1:J1, P2 → MB2:J2");
    assert_eq!(doc.report().findings, vec![]);
    assert_eq!(doc.system_nets().len(), 2, "the nets run through the wires");

    // the connectors are taken now; undo frees them and leaves the file, the next one gets a name of its own
    doc.sel_connectors = ends.to_vec();
    doc.sel_harness = None;
    assert!(!AsmCmd::ConnectHarness.enabled(doc));
    assert_eq!(
        doc.connect_with_harness().unwrap_err(),
        "W1 is already plugged into MB1:J1"
    );
    doc.select_harness(w1);
    doc.undo();
    assert!(doc.sel_harness.is_none());
    assert!(file.is_file());
    let bytes = std::fs::read(&file).unwrap();
    doc.sel_connectors = ends.to_vec();
    doc.connect_with_harness().unwrap();
    let again = doc.assembly().harnesses().next().unwrap().clone();
    assert_eq!(
        (again.designator.as_str(), again.file.as_str()),
        ("W1", "Harnesses/W1-2.TrHar")
    );
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
}

#[test]
fn a_direct_connection_becomes_a_harness_with_its_pin_map() {
    let (mut app, k, ends) = joined("hn-instead");
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    let n = doc.ed.connect_direct(ends[0], ends[1]).unwrap();
    doc.ed.set_pin_map(n, &[("1", "2"), ("2", "1")]).unwrap();
    doc.sel_connectors = ends.to_vec();
    let why = doc.connect_with_harness().unwrap_err();
    assert!(why.contains("select that connection"), "{why}");
    doc.select_connection(n);
    doc.connect_with_harness().unwrap();
    assert!(doc.assembly().connection(n).is_none());
    let w1 = doc.sel_harness.as_ref().unwrap().harness;
    let h = doc.harness_read(w1).unwrap();
    let wires: Vec<_> = h
        .wires_in_order()
        .iter()
        .map(|w| [&w.from, &w.to].map(|e| h.end_text(e).unwrap()))
        .collect();
    assert_eq!(wires, [["P1.1", "P2.2"], ["P1.2", "P2.1"]]);
    doc.undo();
    assert!(doc.assembly().connection(n).is_some(), "one step back");
    assert_eq!(doc.assembly().harnesses().count(), 0);
}

#[test]
fn the_empty_table_has_buttons_for_a_new_harness_and_for_a_file() {
    let (app, k, ends) = joined("hn-empty");
    let mut h = harness(app);
    let new = "Connect Selected with Harness";
    let file = "+ Add Harness File…";
    assert!(super::assembly_connect::disabled(&h, new));
    h.get_by_label(file).click();
    h.run_steps(3);
    assert!(h.query_by_label("Add Harness").is_some(), "the window");
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    let doc = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    doc.sel_connectors = ends.to_vec();
    h.run_steps(3);
    h.get_by_label(new).click();
    h.run_steps(3);
    assert_eq!(
        h.state().messages.last().map(String::as_str),
        Some("Harness W1 connects MB1:J1 and MB2:J2 with 2 wires, file Harnesses/W1.TrHar.")
    );
    assert!(h.query_by_label("Harnesses (1)").is_some());
    assert!(h.query_by_label(new).is_none() && h.query_by_label(file).is_none());

    // a harness stays when a board it is plugged into goes
    let doc = &h.state().assembly_docs[&k];
    let board = doc.assembly().connector(ends[0]).unwrap().board();
    assert_eq!(
        doc.remove_question(board),
        "MB1 has 1 connector and 0 connections. They are removed with it (Undo brings them back). \
         Harness W1 is unplugged from it and stays."
    );
}

#[test]
fn a_harness_is_picked_plugged_renamed_and_removed_in_the_window() {
    let (mut app, k, ends) = joined("hn-window");
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    doc.sel_connectors = ends.to_vec();
    doc.connect_with_harness().unwrap();
    let w1 = doc.sel_harness.as_ref().unwrap().harness;
    doc.clear_selection();
    let mut h = harness(app);
    let doc = |h: &egui_kittest::Harness<'static, TracetiumApp>| -> String {
        h.state().assembly_docs[&k].harness_ends_text(w1)
    };

    // the cable of the block view and the row of the table select the same entry
    h.get_by_label("Cable W1").click();
    h.run_steps(3);
    assert!(h.query_by_label("P1.1").is_some(), "the wires are shown");
    let combo = h.get_by_label("P2 is plugged into");
    assert_eq!(combo.value().as_deref(), Some("MB2:J2"));
    combo.click();
    h.run_steps(3);
    h.get_by_label("–").click();
    h.run_steps(3);
    assert_eq!(doc(&h), "P1 → MB1:J1, P2 not plugged in");
    assert_eq!(
        h.state().assembly_docs[&k].undo_label(),
        Some("Unplug W1 from MB2:J2")
    );

    // the same file once more: a second cable
    h.state_mut().assembly_run(&k, AsmCmd::AddHarness);
    h.run_steps(3);
    h.get_by_role_and_label(egui::accesskit::Role::Button, "Harnesses/W1.TrHar")
        .click();
    h.run_steps(3);
    let d = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    let w2 = d.sel_harness.as_ref().unwrap().harness;
    assert_ne!(w1, w2);
    assert_eq!(
        d.harness_ends_text(w2),
        "P1 not plugged in, P2 not plugged in"
    );
    assert_eq!(d.assembly().harness(w2).unwrap().designator, "W2");

    // Delete takes the selected one out
    d.remove_selected_harness().unwrap();
    assert_eq!(d.assembly().harnesses().count(), 1);
    assert!(d.sel_harness.is_none());
}

#[test]
fn a_file_that_is_no_harness_is_refused_and_a_finding_selects_the_wire() {
    let (mut app, k, ends) = joined("hn-add");
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    let dir = doc.dir();
    std::fs::write(dir.join("bad.TrHar"), "{}").unwrap();
    for (file, why) in [
        ("Sys.TrMbd", "ends with .TrHar"),
        ("none.TrHar", "is not there"),
        ("bad.TrHar", "bad.TrHar: "),
    ] {
        let e = doc.add_harness_file(file.as_ref()).unwrap_err();
        assert!(e.contains(why), "{file}: {e}");
    }
    assert_eq!(doc.assembly().harnesses().count(), 0);

    doc.sel_connectors = ends.to_vec();
    doc.connect_with_harness().unwrap();
    let w1 = doc.sel_harness.as_ref().unwrap().harness;
    let wire = doc.harness_read(w1).unwrap().wires[0].id;
    doc.clear_selection();
    assert!(doc.show_finding(&Target::Wire { harness: w1, wire }));
    assert_eq!(doc.sel_harness.as_ref().unwrap().wires, [wire]);
    assert!(doc.show_finding(&Target::Harness(w1)));
    assert_eq!(doc.sel_harness.as_ref().unwrap().wires, []);
    doc.undo();
    assert!(!doc.show_finding(&Target::Harness(w1)));
}

/// Q-530 (1): a finding of a harness or a wire, followed from Messages, selects it and says nothing about a lost row;
/// a wire no longer in the harness file shows its harness.
#[test]
fn a_finding_of_a_harness_or_a_wire_followed_from_messages_selects_it() {
    let (mut app, k, ends) = joined("hn-finding");
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    doc.sel_connectors = ends.to_vec();
    doc.connect_with_harness().unwrap();
    let w1 = doc.sel_harness.as_ref().unwrap().harness;
    let wire = doc.harness_read(w1).unwrap().wires[1].id;
    doc.clear_selection();
    let before = app.messages.len();
    assert!(app.assembly_show_finding(&k, &Target::Wire { harness: w1, wire }));
    let sel = app.assembly_docs[&k].sel_harness.clone().unwrap();
    assert_eq!((sel.harness, sel.wires), (w1, vec![wire]));
    assert!(app.assembly_show_finding(&k, &Target::Harness(w1)));
    let sel = app.assembly_docs[&k].sel_harness.clone().unwrap();
    assert_eq!((sel.harness, sel.wires), (w1, vec![]));
    let gone = tr_model::our_id::mint(
        tr_model::our_id::IdKind::Wire,
        &mut tr_model::our_id::SeededIds::new(5),
    );
    assert!(app.assembly_show_finding(
        &k,
        &Target::Wire {
            harness: w1,
            wire: gone
        }
    ));
    let sel = app.assembly_docs[&k].sel_harness.clone().unwrap();
    assert_eq!((sel.harness, sel.wires), (w1, vec![]));
    assert_eq!(app.messages.len(), before, "{:?}", &app.messages[before..]);
}

/// Q-530 (5): Take Lengths from 3D of a harness without wires says that it has no wires, not to show the 3D view.
#[test]
fn take_lengths_without_wires_says_the_harness_has_no_wires() {
    let (mut app, k, ends) = joined("hn-nowires");
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    doc.sel_connectors = ends.to_vec();
    doc.connect_with_harness().unwrap();
    let w1 = doc.sel_harness.as_ref().unwrap().harness;
    let why = doc.take_lengths(w1, &[], "10").unwrap_err();
    assert!(why.contains("no wires"), "{why}");
    assert!(!why.contains("3D view"), "{why}");
}

/// The value of the text field `label`.
fn value(h: &egui_kittest::Harness<'static, TracetiumApp>, label: &str) -> String {
    let field = h.get_by_role_and_label(egui::accesskit::Role::TextInput, label);
    field.value().unwrap_or_default()
}

fn type_into(h: &mut egui_kittest::Harness<'static, TracetiumApp>, label: &str, text: &str) {
    use egui::{Key, Modifiers};
    h.get_by_role_and_label(egui::accesskit::Role::TextInput, label)
        .click();
    h.run_steps(2);
    h.key_press_modifiers(Modifiers::COMMAND, Key::A);
    h.run_steps(1);
    h.event(egui::Event::Text(text.to_string()));
    h.run_steps(2);
}

#[test]
fn wires_are_edited_in_the_table_and_saved_with_the_assembly() {
    let (mut app, k, ends) = joined("hn-edit");
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    doc.sel_connectors = ends.to_vec();
    doc.connect_with_harness().unwrap();
    doc.save().unwrap();
    let w1 = doc.sel_harness.as_ref().unwrap().harness;
    let file = doc.dir().join("Harnesses/W1.TrHar");
    let before = std::fs::read(&file).unwrap();
    let mut h = harness(app);
    h.run_steps(3);

    // one cell, then one value for both wires
    type_into(&mut h, "P1.1 colour", "red");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    let doc = &h.state().assembly_docs[&k];
    assert_eq!(doc.undo_label(), Some("Change Colour of W1 P1.1"));
    h.get_by_label("Select All Wires").click();
    h.run_steps(3);
    type_into(&mut h, "P1.2 cross-section", "0,35");
    // leaving the cell by a click that selects something else takes the text
    h.get_by_label("Cable W1").click();
    h.run_steps(3);
    let doc = &h.state().assembly_docs[&k];
    assert_eq!(
        doc.undo_label(),
        Some("Change Cross-section of 2 Wires of W1")
    );
    let areas: Vec<_> = doc
        .harness_read(w1)
        .unwrap()
        .wires
        .iter()
        .map(|w| w.area)
        .collect();
    assert_eq!(areas, [350_000, 350_000]);
    assert_eq!(value(&h, "P1.1 cross-section"), "0.35");
    let runs = doc.cable_runs();
    let colours = runs[0].strands.iter().map(|s| s.colour.as_str());
    assert_eq!(
        colours.filter(|c| *c == "red").count(),
        1,
        "the 3D view takes it"
    );

    // refused: the reason is said, the value stays
    type_into(&mut h, "Harness length", "long");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(h.query_by_label_contains("is not a length").is_some());
    assert_eq!(value(&h, "Harness length"), "");
    type_into(&mut h, "Harness length", "120");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);

    assert_eq!(std::fs::read(&file).unwrap(), before, "nothing written yet");
    let doc = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    assert!(doc.is_dirty());
    doc.save().unwrap();
    assert!(!doc.is_dirty());
    let saved = read_harness(&file).unwrap();
    assert_eq!(saved.length, 12_000_000_000);
    assert_eq!(&saved, doc.harness_read(w1).unwrap());

    // back over the save: modified again, and saving writes the older content
    doc.undo();
    assert!(doc.is_dirty());
    doc.refresh(true);
    doc.save().unwrap();
    assert_eq!(read_harness(&file).unwrap().length, 0);
}

#[test]
fn wires_are_added_and_removed() {
    let (mut app, k, ends) = joined("hn-wires");
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    doc.sel_connectors = ends.to_vec();
    doc.connect_with_harness().unwrap();
    let w1 = doc.sel_harness.as_ref().unwrap().harness;
    let mut wires: Vec<_> = doc.harness_read(w1).unwrap().wires.clone();
    wires.sort_by_key(|w| w.signal != "VIN");
    doc.sel_harness.as_mut().unwrap().wires = vec![wires[0].id];
    doc.delete_in_harness().unwrap();
    assert_eq!(doc.harness_read(w1).unwrap().wires.len(), 1);
    let new = doc
        .add_wire(w1, wires[0].from.clone(), wires[0].to.clone())
        .unwrap();
    assert_eq!(doc.undo_label(), Some("Add Wire to W1"));
    let h = doc.harness_read(w1).unwrap();
    let w = h.wires.iter().find(|w| w.id == new).unwrap();
    assert_eq!(w.signal, "VIN", "named after the net");
    let same = wires[0].from.clone();
    let why = doc.add_wire(w1, same.clone(), same).unwrap_err();
    assert!(why.contains("same pin"), "{why}");
    doc.undo();
    doc.undo();
    let mut back = doc.harness_read(w1).unwrap().wires.clone();
    back.sort_by_key(|w| w.signal != "VIN");
    assert_eq!(back, wires);
}

#[test]
fn a_harness_with_an_added_wire_is_saved_again_and_again() {
    let (mut app, k, ends) = joined("hn-again");
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    doc.sel_connectors = ends.to_vec();
    doc.connect_with_harness().unwrap();
    let w1 = doc.sel_harness.as_ref().unwrap().harness;
    let first = doc.harness_read(w1).unwrap().wires[0].clone();
    doc.remove_wires(w1, &[first.id]).unwrap();
    doc.save().unwrap();
    // the file lists the wires by their ID: the new one comes before the one that is there
    let there = doc.harness_read(w1).unwrap().wires[0].id;
    let mut tries = 0;
    let new = loop {
        let new = doc
            .add_wire(w1, first.from.clone(), first.to.clone())
            .unwrap();
        if new < there {
            break new;
        }
        doc.undo();
        tries += 1;
        assert!(tries < 5000, "no ID before {there:?}");
    };
    doc.save().unwrap();
    let col = tr_ui::assembly_harness_edit::Col::Colour;
    doc.set_wires(w1, &[new], col, "blue").unwrap();
    doc.save().unwrap();
    assert!(!doc.is_dirty());
    // nothing was changed outside the tab: the steps stay
    doc.refresh(true);
    assert!(doc.undo_label().is_some());
    doc.undo();
    let h = doc.harness_read(w1).unwrap();
    assert!(h.wires.iter().all(|w| w.colour != "blue"));
    doc.save().unwrap();
}

#[test]
fn a_save_of_a_harness_touches_no_file_but_its_own() {
    let (mut app, k, ends) = joined("hn-temp");
    let (w1, file, wire) = with_w1(&mut app, &k, ends);
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    let mut other = file.clone().into_os_string();
    other.push(".tracetium-tmp");
    std::fs::write(&other, "not ours").unwrap();
    let col = tr_ui::assembly_harness_edit::Col::Colour;
    doc.set_wires(w1, &[wire], col, "blue").unwrap();
    doc.save().unwrap();
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "not ours");
    let names = std::fs::read_dir(file.parent().unwrap()).unwrap().count();
    assert_eq!(names, 2, "nothing left behind");
}

#[test]
fn a_harness_file_changed_by_another_program_is_not_written_over() {
    let (mut app, k, ends) = joined("hn-other");
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    doc.sel_connectors = ends.to_vec();
    doc.connect_with_harness().unwrap();
    doc.save().unwrap();
    let w1 = doc.sel_harness.as_ref().unwrap().harness;
    let file = doc.dir().join("Harnesses/W1.TrHar");
    let mut other = read_harness(&file).unwrap();
    other.note = "from elsewhere".into();
    std::fs::write(&file, other.to_text().unwrap()).unwrap();
    let wire = other.wires[0].id;
    doc.set_wires(
        w1,
        &[wire],
        tr_ui::assembly_harness_edit::Col::Colour,
        "blue",
    )
    .unwrap();
    let why = doc.save().unwrap_err();
    assert!(why.contains("changed by another program"), "{why}");
    assert!(doc.is_dirty());
    doc.refresh(true);
    assert_eq!(
        doc.harness_read(w1)
            .unwrap()
            .wires
            .iter()
            .filter(|w| w.colour == "blue")
            .count(),
        1
    );
    assert_eq!(read_harness(&file).unwrap(), other);
    // as the message says
    doc.undo();
    doc.refresh(true);
    assert_eq!(doc.harness_read(w1).unwrap(), &other);
    doc.set_wires(
        w1,
        &[wire],
        tr_ui::assembly_harness_edit::Col::Colour,
        "blue",
    )
    .unwrap();
    doc.save().unwrap();
    let now = read_harness(&file).unwrap();
    assert_eq!(
        (now.note.as_str(), doc.is_dirty()),
        ("from elsewhere", false)
    );
}

/// The harness of [`joined`] made with Connect with Harness, saved: its entry, its file and its first wire.
fn with_w1(
    app: &mut TracetiumApp,
    k: &str,
    ends: [OurId; 2],
) -> (OurId, std::path::PathBuf, OurId) {
    let doc = app.assembly_docs.get_mut(k).unwrap();
    doc.sel_connectors = ends.to_vec();
    doc.connect_with_harness().unwrap();
    doc.save().unwrap();
    let w1 = doc.sel_harness.as_ref().unwrap().harness;
    let file = doc.project_path(&doc.assembly().harness(w1).unwrap().file.clone());
    (w1, file, doc.harness_read(w1).unwrap().wires[0].id)
}

#[test]
fn a_cell_being_typed_in_is_taken_when_the_view_changes() {
    let (mut app, k, ends) = joined("type-view");
    let (w1, ..) = with_w1(&mut app, &k, ends);
    let mut h = harness(app);
    h.run_steps(3);
    type_into(&mut h, "P1.1 colour", "red");
    let dirty = h.state().assembly_docs[&k].is_dirty();
    assert!(dirty, "closing the tab asks for a text not taken yet");
    let at = h.get_by_label("3D").rect().center();
    super::assembly_3d::click_at(&mut h, at);
    h.run_steps(5);
    let d = &h.state().assembly_docs[&k];
    let wires = &d.harness_read(w1).unwrap().wires;
    assert!(wires.iter().any(|w| w.colour == "red"));
    assert_eq!(d.undo_label(), Some("Change Colour of W1 P1.1"));
}

/// Connect with Harness, Undo, the file that is left deleted, Connect with Harness again.
#[test]
fn a_new_harness_with_the_name_of_an_old_one_is_read_from_its_file() {
    let (mut app, k, ends) = joined("same-name");
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    doc.sel_connectors = ends.to_vec();
    doc.connect_with_harness().unwrap();
    let file = doc.dir().join("Harnesses/W1.TrHar");
    doc.undo();
    std::fs::remove_file(&file).unwrap();
    doc.sel_connectors = ends.to_vec();
    doc.connect_with_harness().unwrap();
    let w1 = doc.sel_harness.as_ref().unwrap().harness;
    assert_eq!(doc.harness_read(w1), Ok(&read_harness(&file).unwrap()));
    assert_eq!(doc.harness_ends_text(w1), "P1 → MB1:J1, P2 → MB2:J2");
    let wire = doc.harness_read(w1).unwrap().wires[0].id;
    doc.set_wires(w1, &[wire], Col::Colour, "red").unwrap();
    doc.save().unwrap();
}

#[test]
fn a_harness_file_that_changed_since_is_read_again_when_it_is_added() {
    let (mut app, k, ends) = joined("add-again");
    let (_, file, _) = with_w1(&mut app, &k, ends);
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    doc.remove_selected_harness().unwrap();
    let mut other = read_harness(&file).unwrap();
    other.note = "from elsewhere".into();
    std::fs::write(&file, other.to_text().unwrap()).unwrap();
    let id = doc.add_harness_file(&file).unwrap();
    assert_eq!(doc.harness_read(id).unwrap().note, "from elsewhere");
}

#[test]
fn a_save_that_is_refused_writes_none_of_the_harness_files() {
    let (mut app, k, ends) = joined("two-files");
    let (w1, f1, wire) = with_w1(&mut app, &k, ends);
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    let f2 = doc.dir().join("Harnesses/W2.TrHar");
    std::fs::copy(&f1, &f2).unwrap();
    let w2 = doc.add_harness_file(&f2).unwrap();
    doc.save().unwrap();
    let before = std::fs::read(&f1).unwrap();
    doc.set_wires(w1, &[wire], Col::Colour, "red").unwrap();
    doc.set_wires(w2, &[wire], Col::Colour, "blue").unwrap();
    let mut other = read_harness(&f2).unwrap();
    other.note = "from elsewhere".into();
    std::fs::write(&f2, other.to_text().unwrap()).unwrap();
    assert!(doc.save().unwrap_err().contains("W2.TrHar was changed"));
    assert_eq!(std::fs::read(&f1).unwrap(), before);
}

#[test]
fn a_harness_taken_out_keeps_its_file_and_another_order_number_loses_the_maker() {
    let (mut app, k, ends) = joined("taken-out");
    let (w1, file, wire) = with_w1(&mut app, &k, ends);
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    let mut h = read_harness(&file).unwrap();
    h.wires[0].part.mpn = "A-1".into();
    h.wires[0].part.maker = "Maker A".into();
    std::fs::write(&file, h.to_text().unwrap()).unwrap();
    doc.refresh(true);
    let part = |doc: &AssemblyDoc| {
        let h = doc.harness_read(w1).unwrap();
        h.wires.iter().find(|w| w.id == wire).unwrap().part.clone()
    };
    doc.set_wires(w1, &[wire], Col::Part, "A-1").unwrap();
    assert_eq!(part(doc).maker, "Maker A");
    doc.set_wires(w1, &[wire], Col::Part, "B-2").unwrap();
    assert_eq!(
        (part(doc).mpn.as_str(), part(doc).maker.as_str()),
        ("B-2", "")
    );
    let before = std::fs::read(&file).unwrap();
    doc.select_harness(w1);
    doc.delete_in_harness().unwrap();
    doc.save().unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), before);
}
