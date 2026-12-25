//! Harnesses in the assembly tab: Connect with Harness for two connectors and in place of a direct connection, the
//! tables, plugging, Add Harness File, and the harness in the block view.
use super::assembly_connect::harness;
use super::assembly_props::two_boards;
use egui_kittest::kittest::Queryable;
use tr_model::assembly_check::Target;
use tr_model::our_id::OurId;
use tr_ui::assembly_cmds::AsmCmd;
use tr_ui::assembly_harness::read_harness;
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
    assert_eq!(doc.sel_harness.as_ref().unwrap().wire, Some(wire));
    assert!(doc.show_finding(&Target::Harness(w1)));
    assert_eq!(doc.sel_harness.as_ref().unwrap().wire, None);
    doc.undo();
    assert!(!doc.show_finding(&Target::Harness(w1)));
}
