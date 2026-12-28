//! Undo / redo of the multi-board assembly, also of connector references, connections, pin maps and reload.

use tr_edit::assembly::{AssemblyCommand, AssemblyEditor};
use tr_model::assembly::{Assembly, ErrorKind};
use tr_model::assembly_link::{resolve, BoardComponent, Match};
use tr_model::our_id::{self, IdKind, OurId, SeededIds};

fn editor(seed: u64) -> AssemblyEditor {
    let asm = Assembly::new("Rack", &mut SeededIds::new(seed)).unwrap();
    AssemblyEditor::with_ids(asm, Box::new(SeededIds::new(seed + 1)))
}

fn designators(e: &AssemblyEditor) -> Vec<String> {
    let mut d: Vec<String> = e
        .assembly()
        .boards()
        .map(|b| b.designator.clone())
        .collect();
    d.sort();
    d
}

/// An assembly with boards MB1, MB2, a connector on each, one direct connection between them and a harness
/// connection from MB1's second connector.
fn wired() -> (AssemblyEditor, OurId, OurId) {
    let mut ids = SeededIds::new(40);
    let mut asm = Assembly::new("Rack", &mut ids).unwrap();
    let b1 = asm
        .add_board(&mut ids, "main/Main.PrjPcb", "Main.PcbDoc")
        .unwrap();
    let b2 = asm
        .add_board(&mut ids, "psu/Psu.kicad_pro", "Psu.kicad_pcb")
        .unwrap();
    let j1 = asm
        .add_connector(&mut ids, b1, "J1", None, &["1", "2", "3"])
        .unwrap();
    let j9 = asm
        .add_connector(&mut ids, b1, "J9", Some("k-9"), &["1"])
        .unwrap();
    let p1 = asm
        .add_connector(&mut ids, b2, "P1", None, &["1", "2"])
        .unwrap();
    asm.connect_direct(&mut ids, j1, p1).unwrap();
    asm.connect_harness(&mut ids, j9).unwrap();
    (
        AssemblyEditor::with_ids(asm, Box::new(SeededIds::new(41))),
        b1,
        b2,
    )
}

#[test]
fn new_editor_is_clean_without_history() {
    let e = editor(1);
    assert!(!e.is_dirty());
    assert!(!e.can_undo() && !e.can_redo());
    assert_eq!(e.undo_label(), None);
    assert_eq!(e.saved_revision(), Some(e.revision()));
}

#[test]
fn add_undo_redo_keeps_the_board_id() {
    let mut e = editor(2);
    let id = e.add_board("main/Main.PrjPcb", "Main.PcbDoc").unwrap();
    assert_eq!(id.kind(), IdKind::Board);
    assert_eq!(our_id::parse_kind(&id.to_string(), IdKind::Board), Ok(id));
    assert_eq!(e.undo_label(), Some("Add Board MB1"));
    let before = e.assembly().board(id).cloned().unwrap();
    assert_eq!(before.designator, "MB1");

    assert!(e.undo());
    assert!(e.assembly().board(id).is_none());
    assert_eq!(e.assembly().boards().count(), 0);
    assert_eq!(e.redo_label(), Some("Add Board MB1"));

    assert!(e.redo());
    assert_eq!(
        e.assembly().board(id),
        Some(&before),
        "same object, same ID after redo"
    );
    assert!(!e.can_redo());
}

#[test]
fn two_adds_give_mb1_mb2_and_undo_removes_mb2() {
    let mut e = editor(3);
    e.add_board("a/A.PrjPcb", "A.PcbDoc").unwrap();
    // the same project twice is allowed: two entries, two designators (§7b.6)
    let second = e.add_board("a/A.PrjPcb", "A.PcbDoc").unwrap();
    assert_eq!(designators(&e), ["MB1", "MB2"]);
    assert_eq!(e.undo_label(), Some("Add Board MB2"));
    assert!(e.undo());
    assert!(e.assembly().board(second).is_none());
    assert_eq!(designators(&e), ["MB1"]);
    assert_eq!(e.undo_label(), Some("Add Board MB1"));
}

#[test]
fn invalid_path_is_refused_without_a_transaction() {
    let mut e = editor(4);
    let r0 = e.revision();
    let err = e
        .add_board("C:/abs/Main.PrjPcb", "Main.PcbDoc")
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Value);
    let err = e.add_board("main\\Main.PrjPcb", "Main.PcbDoc").unwrap_err();
    assert_eq!(err.kind, ErrorKind::Value);
    assert_eq!(e.assembly().boards().count(), 0);
    assert!(!e.can_undo());
    assert_eq!(e.revision(), r0);
    assert!(!e.is_dirty());
}

#[test]
fn remove_takes_dependants_and_undo_restores_them() {
    let (mut e, b1, b2) = wired();
    let full = e.assembly().clone();
    assert_eq!(full.connectors().count(), 3);
    assert_eq!(full.connections().count(), 2);

    e.remove_board(b1).unwrap();
    assert_eq!(e.undo_label(), Some("Remove Board MB1"));
    let asm = e.assembly();
    assert!(asm.board(b1).is_none());
    assert!(asm.board(b2).is_some());
    // both connectors of MB1 and both connections (direct to MB2, harness) are gone; P1 of MB2 stays
    let left: Vec<&str> = asm.connectors().map(|c| c.designator.as_str()).collect();
    assert_eq!(left, ["P1"]);
    assert_eq!(asm.connections().count(), 0);
    asm.validate().unwrap();

    assert!(e.undo());
    assert_eq!(
        e.assembly(),
        &full,
        "undo restores every object with its ID"
    );
    assert!(e.redo());
    assert!(e.assembly().board(b1).is_none());
    assert_eq!(e.assembly().connectors().count(), 1);
    assert!(e.undo());
    assert_eq!(e.assembly(), &full);
    assert_eq!(e.assembly().to_text().unwrap(), full.to_text().unwrap());
}

#[test]
fn remove_of_the_other_board_keeps_unrelated_connectors() {
    let (mut e, b1, b2) = wired();
    e.remove_board(b2).unwrap();
    let asm = e.assembly();
    let left: Vec<&str> = asm.connectors().map(|c| c.designator.as_str()).collect();
    assert_eq!(left.len(), 2);
    assert!(left.contains(&"J1") && left.contains(&"J9"));
    // the direct J1 – P1 connection used P1, the harness connection from J9 stays
    assert_eq!(asm.connections().count(), 1);
    assert!(asm.board(b1).is_some());
    assert!(e.undo());
    assert_eq!(e.assembly().connections().count(), 2);
}

#[test]
fn rename_and_its_refusals() {
    let mut e = editor(5);
    let a = e.add_board("a/A.PrjPcb", "A.PcbDoc").unwrap();
    let b = e.add_board("b/B.PrjPcb", "B.PcbDoc").unwrap();
    let depth = e.undo_depth();
    let r = e.revision();

    let err = e.rename_board(b, "MB1").unwrap_err();
    assert_eq!(err.kind, ErrorKind::Value);
    assert!(err.message.contains("already used"), "{err}");
    let err = e.rename_board(b, "").unwrap_err();
    assert!(err.message.contains("must not be empty"), "{err}");
    let err = e.rename_board(b, "P\tSU").unwrap_err();
    assert!(err.message.contains("control"), "{err}");
    // the same name again is no edit
    e.rename_board(b, "MB2").unwrap();
    assert_eq!(
        e.undo_depth(),
        depth,
        "refusals and no-op leave no transaction"
    );
    assert_eq!(e.revision(), r);
    assert_eq!(designators(&e), ["MB1", "MB2"]);

    e.rename_board(b, "PSU").unwrap();
    assert_eq!(e.undo_label(), Some("Rename MB2 to PSU"));
    assert_eq!(e.assembly().board(b).unwrap().designator, "PSU");
    // the freed name can be taken by another entry
    e.rename_board(a, "MB2").unwrap();
    assert_eq!(designators(&e), ["MB2", "PSU"]);
    assert!(e.undo());
    assert!(e.undo());
    assert_eq!(designators(&e), ["MB1", "MB2"]);
    assert!(e.redo());
    assert_eq!(e.assembly().board(b).unwrap().designator, "PSU");
}

#[test]
fn next_designator_after_rename_and_remove() {
    let mut e = editor(6);
    let a = e.add_board("a/A.PrjPcb", "A.PcbDoc").unwrap();
    e.rename_board(a, "CPU").unwrap();
    e.add_board("b/B.PrjPcb", "B.PcbDoc").unwrap();
    assert_eq!(designators(&e), ["CPU", "MB1"]);
    assert_eq!(e.undo_label(), Some("Add Board MB1"));
}

#[test]
fn dirty_follows_the_saved_state_through_undo_and_redo() {
    let mut e = editor(7);
    e.add_board("a/A.PrjPcb", "A.PcbDoc").unwrap();
    assert!(e.is_dirty());
    e.mark_saved();
    assert!(!e.is_dirty());
    let saved = e.revision();
    assert_eq!(e.saved_revision(), Some(saved));

    e.add_board("b/B.PrjPcb", "B.PcbDoc").unwrap();
    assert!(e.is_dirty());
    assert_ne!(e.revision(), saved);
    assert!(e.undo());
    assert!(!e.is_dirty(), "undo back to the saved state is clean");
    assert_eq!(e.revision(), saved);
    assert!(e.undo());
    assert!(e.is_dirty(), "undo past the saved state is modified");
    assert!(e.redo());
    assert!(!e.is_dirty());
    assert!(e.redo());
    assert!(e.is_dirty());
}

#[test]
fn a_new_edit_after_undo_drops_redo_and_an_unreachable_saved_state() {
    let mut e = editor(8);
    e.add_board("a/A.PrjPcb", "A.PcbDoc").unwrap();
    e.add_board("b/B.PrjPcb", "B.PcbDoc").unwrap();
    e.mark_saved();
    assert!(e.undo());
    let id = e.add_board("c/C.PrjPcb", "C.PcbDoc").unwrap();
    assert!(!e.can_redo());
    assert_eq!(
        e.saved_revision(),
        None,
        "the saved state was only reachable by redo"
    );
    assert!(e.is_dirty());
    // every revision of a new edit is new: undo / redo never come back to the dropped saved state
    assert!(e.undo());
    assert!(e.is_dirty());
    assert!(e.redo());
    assert!(e.is_dirty());
    assert_eq!(e.assembly().board(id).unwrap().designator, "MB2");
}

#[test]
fn revision_changes_on_every_step() {
    let mut e = editor(9);
    let r0 = e.revision();
    e.add_board("a/A.PrjPcb", "A.PcbDoc").unwrap();
    let r1 = e.revision();
    assert_ne!(r1, r0);
    e.add_board("b/B.PrjPcb", "B.PcbDoc").unwrap();
    let r2 = e.revision();
    assert!(r2 != r1 && r2 != r0);
    e.undo();
    assert_eq!(e.revision(), r1);
    e.redo();
    assert_eq!(e.revision(), r2);
}

#[test]
fn a_refused_command_rolls_back_the_whole_transaction() {
    let mut e = editor(10);
    let a = e.add_board("a/A.PrjPcb", "A.PcbDoc").unwrap();
    let b = e.add_board("b/B.PrjPcb", "B.PcbDoc").unwrap();
    let before = e.assembly().clone();
    let depth = e.undo_depth();
    let r = e.revision();
    // first command is fine, the second takes a used name: nothing of the transaction may stay
    let err = e
        .run(
            "Swap",
            vec![
                AssemblyCommand::SetDesignator {
                    id: a,
                    old: "MB1".into(),
                    new: "X".into(),
                },
                AssemblyCommand::SetDesignator {
                    id: b,
                    old: "MB2".into(),
                    new: "X".into(),
                },
            ],
        )
        .unwrap_err();
    assert!(err.message.contains("already used"), "{err}");
    assert_eq!(e.assembly(), &before);
    assert_eq!(e.undo_depth(), depth);
    assert_eq!(e.revision(), r);

    // a swap through a temporary name is one transaction with one label
    e.run(
        "Swap MB1 and MB2",
        vec![
            AssemblyCommand::SetDesignator {
                id: a,
                old: "MB1".into(),
                new: "tmp".into(),
            },
            AssemblyCommand::SetDesignator {
                id: b,
                old: "MB2".into(),
                new: "MB1".into(),
            },
            AssemblyCommand::SetDesignator {
                id: a,
                old: "tmp".into(),
                new: "MB2".into(),
            },
        ],
    )
    .unwrap();
    assert_eq!(e.assembly().board(a).unwrap().designator, "MB2");
    assert_eq!(e.assembly().board(b).unwrap().designator, "MB1");
    assert_eq!(e.undo_depth(), depth + 1);
    assert!(e.undo());
    assert_eq!(
        e.assembly(),
        &before,
        "undo runs the inverse commands in reverse order"
    );
}

#[test]
fn unknown_board_is_refused() {
    let mut e = editor(11);
    let stray = our_id::mint(IdKind::Board, &mut SeededIds::new(99));
    assert_eq!(
        e.remove_board(stray).unwrap_err().kind,
        ErrorKind::UnknownReference
    );
    assert_eq!(
        e.rename_board(stray, "X").unwrap_err().kind,
        ErrorKind::UnknownReference
    );
    assert!(!e.can_undo());
    assert!(!e.undo() && !e.redo());
}

#[test]
fn edited_assembly_round_trips_through_its_text() {
    let (mut e, b1, _) = wired();
    e.rename_board(b1, "CPU").unwrap();
    e.add_board("io/Io.PrjPcb", "Io.PcbDoc").unwrap();
    let text = e.assembly().to_text().unwrap();
    let back = Assembly::from_text(&text).unwrap();
    assert_eq!(&back, e.assembly());
}

// ---- phase 3 step (a): connector references, connections, pin maps, reload (spec §7c.4) ----

fn component(designator: &str, key: Option<&str>, pins: &[&str]) -> BoardComponent {
    BoardComponent {
        designator: designator.into(),
        footprint: String::new(),
        comment: String::new(),
        source_key: key.map(str::to_string),
        pins: pins.iter().map(|p| p.to_string()).collect(),
        system_connector: false,
    }
}

/// Boards MB1 and MB2 without connectors.
fn two_boards() -> (AssemblyEditor, OurId, OurId) {
    let mut e = editor(60);
    let b1 = e.add_board("main/Main.PrjPcb", "Main.PcbDoc").unwrap();
    let b2 = e.add_board("psu/Psu.kicad_pro", "Psu.kicad_pcb").unwrap();
    (e, b1, b2)
}

/// MB1 with J1 (key k1, pins 1–4), MB2 with J1 (no key, pins 1–4) and J3 (key k3, pins 1–3); MB1:J1 – MB2:J3
/// connected. Returns the editor, the board entries and the three connector references.
fn connected() -> (AssemblyEditor, [OurId; 2], [OurId; 3], OurId) {
    let (mut e, b1, b2) = two_boards();
    let a = e
        .import_connectors(b1, &[component("J1", Some("k1"), &["1", "2", "3", "4"])])
        .unwrap();
    let b = e
        .import_connectors(
            b2,
            &[
                component("J1", None, &["1", "2", "3", "4"]),
                component("J3", Some("k3"), &["1", "2", "3"]),
            ],
        )
        .unwrap();
    let n = e.connect_direct(a[0], b[1]).unwrap();
    (e, [b1, b2], [a[0], b[0], b[1]], n)
}

fn pairs(e: &AssemblyEditor, id: OurId) -> Vec<(String, String)> {
    e.assembly().connection(id).unwrap().pin_map().to_vec()
}

fn pair(a: &str, b: &str) -> (String, String) {
    (a.to_string(), b.to_string())
}

#[test]
fn import_connectors_is_one_transaction_and_ids_survive_undo() {
    let (mut e, b1, _) = two_boards();
    let depth = e.undo_depth();
    let ids = e
        .import_connectors(
            b1,
            &[
                component("J2", Some("k2"), &["2", "1"]),
                component("J1", None, &["1"]),
                component("J10", Some("k10"), &[]),
            ],
        )
        .unwrap();
    assert_eq!(ids.len(), 3);
    assert_eq!(e.undo_depth(), depth + 1);
    assert_eq!(e.undo_label(), Some("Import Connectors MB1 (3)"));
    for id in &ids {
        assert_eq!(id.kind(), IdKind::Connector);
        assert_eq!(e.assembly().connector(*id).unwrap().board(), b1);
    }
    let j2 = e.assembly().connector(ids[0]).unwrap();
    assert_eq!(
        (j2.designator.as_str(), j2.source_key.as_deref()),
        ("J2", Some("k2"))
    );
    assert_eq!(j2.pins(), ["1", "2"]);
    assert_eq!(e.end_name(ids[0]), "MB1:J2");

    assert!(e.undo());
    assert_eq!(e.assembly().connectors().count(), 0);
    assert_eq!(e.redo_label(), Some("Import Connectors MB1 (3)"));
    assert!(e.redo());
    let again: Vec<OurId> = ids
        .iter()
        .filter(|id| e.assembly().connector(**id).is_some())
        .copied()
        .collect();
    assert_eq!(again, ids, "the same IDs after redo");
}

#[test]
fn import_skips_what_the_board_entry_already_references() {
    let (mut e, b1, b2) = two_boards();
    let first = [
        component("J1", Some("k1"), &["1"]),
        component("J2", None, &["1"]),
    ];
    e.import_connectors(b1, &first).unwrap();
    let depth = e.undo_depth();
    let revision = e.revision();
    // all known: no transaction
    assert_eq!(e.import_connectors(b1, &first).unwrap(), []);
    assert_eq!((e.undo_depth(), e.revision()), (depth, revision));
    // J1 renamed on the board keeps its key (known), J2 without a key is known by its designator, the list
    // names J7 twice (taken once), J8 is new
    let second = [
        component("J5", Some("k1"), &["1"]),
        component("J2", Some("k2"), &["1"]),
        component("J7", Some("k7"), &["1"]),
        component("J7", Some("k7"), &["1"]),
        component("J8", None, &["1"]),
    ];
    let added = e.import_connectors(b1, &second).unwrap();
    assert_eq!(added.len(), 2);
    assert_eq!(e.undo_label(), Some("Import Connectors MB1 (2)"));
    assert_eq!(e.end_name(added[0]), "MB1:J7");
    assert_eq!(e.end_name(added[1]), "MB1:J8");
    // another board entry has its own references
    let other = e.import_connectors(b2, &first).unwrap();
    assert_eq!(other.len(), 2);
    assert_eq!(e.undo_label(), Some("Import Connectors MB2 (2)"));
}

#[test]
fn import_refuses_an_unusable_component_and_leaves_no_trace() {
    let (mut e, b1, _) = two_boards();
    let depth = e.undo_depth();
    let bad = [
        component("J1", None, &["1"]),
        component("J2", None, &["1", "1"]),
    ];
    let err = e.import_connectors(b1, &bad).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Value);
    assert_eq!(e.assembly().connectors().count(), 0);
    assert_eq!(e.undo_depth(), depth);
    let stranger = our_id::mint(IdKind::Board, &mut SeededIds::new(999));
    let err = e
        .import_connectors(stranger, &[component("J1", None, &[])])
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::UnknownReference);
}

#[test]
fn connect_direct_pairs_equal_pins_and_undo_keeps_the_connection_id() {
    let (mut e, _, [a, _, b3], n) = connected();
    assert_eq!(n.kind(), IdKind::Connection);
    assert_eq!(e.undo_label(), Some("Connect MB1:J1 – MB2:J3"));
    // J1 has 1–4, J3 has 1–3: the shared pins, each with itself
    assert_eq!(
        pairs(&e, n),
        [pair("1", "1"), pair("2", "2"), pair("3", "3")]
    );
    let c = e.assembly().connection(n).unwrap().clone();
    assert_eq!((c.a(), c.b()), (a, Some(b3)));
    assert!(e.undo());
    assert!(e.assembly().connection(n).is_none());
    assert!(e.redo());
    assert_eq!(*e.assembly().connection(n).unwrap(), c);

    e.disconnect(n).unwrap();
    assert_eq!(e.undo_label(), Some("Disconnect MB1:J1 – MB2:J3"));
    assert_eq!(e.assembly().connections().count(), 0);
    assert!(e.undo());
    assert_eq!(*e.assembly().connection(n).unwrap(), c);
}

#[test]
fn connect_refusals_leave_no_transaction() {
    let (mut e, _, [a, _, _], n) = connected();
    let depth = e.undo_depth();
    let err = e.connect_direct(a, a).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Value);
    let stranger = our_id::mint(IdKind::Connector, &mut SeededIds::new(998));
    let err = e.connect_direct(a, stranger).unwrap_err();
    assert_eq!(err.kind, ErrorKind::UnknownReference);
    let gone = our_id::mint(IdKind::Connection, &mut SeededIds::new(997));
    assert_eq!(
        e.disconnect(gone).unwrap_err().kind,
        ErrorKind::UnknownReference
    );
    assert_eq!(
        e.set_pin_map(gone, &[]).unwrap_err().kind,
        ErrorKind::UnknownReference
    );
    assert_eq!(
        e.remove_connector(stranger).unwrap_err().kind,
        ErrorKind::UnknownReference
    );
    assert_eq!(e.undo_depth(), depth);
    assert_eq!(e.assembly().connections().count(), 1);
    assert!(e.assembly().connection(n).is_some());
}

#[test]
fn a_second_connection_of_a_connector_is_not_refused() {
    // a finding of the assembly check (phase 4), not a broken document
    let (mut e, _, [a, b1, _], _) = connected();
    let second = e.connect_direct(a, b1).unwrap();
    assert_eq!(e.undo_label(), Some("Connect MB1:J1 – MB2:J1"));
    assert_eq!(pairs(&e, second).len(), 4);
    assert_eq!(e.assembly().connections().count(), 2);
    e.assembly().validate().unwrap();
}

#[test]
fn changing_one_pair_of_the_pin_map_is_one_transaction() {
    let (mut e, _, _, n) = connected();
    let depth = e.undo_depth();
    // pin 3 of A now goes to pin 2 of B, pin 2 of A to pin 3 of B (given out of order)
    e.set_pin_map(n, &[("3", "2"), ("1", "1"), ("2", "3")])
        .unwrap();
    assert_eq!(e.undo_depth(), depth + 1);
    assert_eq!(e.undo_label(), Some("Change Pin Map MB1:J1 – MB2:J3"));
    let changed = [pair("1", "1"), pair("2", "3"), pair("3", "2")];
    assert_eq!(pairs(&e, n), changed);

    // the same map again (any order) is no edit
    let revision = e.revision();
    e.set_pin_map(n, &[("2", "3"), ("3", "2"), ("1", "1")])
        .unwrap();
    assert_eq!((e.undo_depth(), e.revision()), (depth + 1, revision));

    // a pair twice is refused, nothing changes
    let err = e.set_pin_map(n, &[("1", "1"), ("1", "1")]).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Value);
    assert_eq!(pairs(&e, n), changed);
    assert_eq!(e.undo_depth(), depth + 1);

    // a pin the connector does not have, one pin in two pairs: stored (findings of the check)
    e.set_pin_map(n, &[("1", "1"), ("1", "2"), ("9", "3")])
        .unwrap();
    assert_eq!(
        pairs(&e, n),
        [pair("1", "1"), pair("1", "2"), pair("9", "3")]
    );
    assert!(e.undo());
    assert_eq!(pairs(&e, n), changed);
    assert!(e.undo());
    assert_eq!(
        pairs(&e, n),
        [pair("1", "1"), pair("2", "2"), pair("3", "3")]
    );
    assert!(e.redo());
    assert_eq!(pairs(&e, n), changed);
    // an empty map is allowed
    e.set_pin_map(n, &[]).unwrap();
    assert!(pairs(&e, n).is_empty());
}

#[test]
fn removing_a_connector_takes_its_connections_and_undo_restores_them() {
    let (mut e, _, [a, b1, b3], n) = connected();
    let second = e.connect_direct(a, b1).unwrap();
    let before = e.assembly().clone();
    e.remove_connector(a).unwrap();
    assert_eq!(e.undo_label(), Some("Remove Connector MB1:J1"));
    assert!(e.assembly().connector(a).is_none());
    assert_eq!(e.assembly().connections().count(), 0);
    assert!(e.assembly().connector(b1).is_some() && e.assembly().connector(b3).is_some());
    e.assembly().validate().unwrap();
    assert!(e.undo());
    assert_eq!(*e.assembly(), before);
    assert!(e.assembly().connection(n).is_some() && e.assembly().connection(second).is_some());
    assert!(e.redo());
    assert!(e.assembly().connector(a).is_none());
    assert!(e.undo());

    // a connector without connections
    e.remove_connector(b1).unwrap();
    assert_eq!(e.undo_label(), Some("Remove Connector MB2:J1"));
    assert_eq!(e.assembly().connections().count(), 1);
}

#[test]
fn removing_a_board_with_imported_connectors_and_connections_undoes_whole() {
    let (mut e, [_, b2], _, _) = connected();
    let before = e.assembly().clone();
    e.remove_board(b2).unwrap();
    assert_eq!(e.assembly().connectors().count(), 1);
    assert_eq!(e.assembly().connections().count(), 0);
    assert!(e.undo());
    assert_eq!(*e.assembly(), before);
}

/// Spec §6 ph3 acceptance, model level: J3 becomes J5 on the board with the same source key – the reference
/// follows (same ID, connection and pin map untouched) and the note says so.
#[test]
fn a_renamed_connector_is_followed_through_a_reload() {
    let (mut e, [_, b2], [_, _, j3], n) = connected();
    e.set_pin_map(n, &[("1", "1"), ("2", "3"), ("3", "2")])
        .unwrap();
    e.mark_saved();
    let map = pairs(&e, n);
    let board_now = [
        component("J1", None, &["1", "2", "3", "4"]),
        component("J5", Some("k3"), &["1", "2", "3"]),
    ];
    let stored: Vec<_> = e
        .assembly()
        .connectors()
        .filter(|c| c.board() == b2)
        .cloned()
        .collect();
    let resolved = resolve("MB2", stored.iter(), &board_now);
    let notes: Vec<&str> = resolved
        .iter()
        .flat_map(|r| r.notes.iter().map(String::as_str))
        .collect();
    assert_eq!(notes, ["J3 is now J5 on MB2"]);
    assert_eq!(e.apply_resolution(b2, &resolved).unwrap(), 1);
    assert_eq!(e.undo_label(), Some("Update Connectors MB2"));
    assert!(e.is_dirty());
    let now = e.assembly().connector(j3).unwrap();
    assert_eq!(now.designator, "J5");
    assert_eq!(now.source_key.as_deref(), Some("k3"));
    assert_eq!(e.end_name(j3), "MB2:J5");
    assert_eq!(e.assembly().connection(n).unwrap().b(), Some(j3));
    assert_eq!(pairs(&e, n), map);
    // the file says J5 and reads back the same
    let text = e.assembly().to_text().unwrap();
    assert!(text.contains("\"designator\": \"J5\"") && !text.contains("\"designator\": \"J3\""));
    assert_eq!(Assembly::from_text(&text).unwrap(), *e.assembly());

    // a second reload of the same board changes nothing: no transaction
    let depth = e.undo_depth();
    let stored: Vec<_> = e
        .assembly()
        .connectors()
        .filter(|c| c.board() == b2)
        .cloned()
        .collect();
    let again = resolve("MB2", stored.iter(), &board_now);
    assert!(again.iter().all(|r| r.notes.is_empty()));
    assert_eq!(e.apply_resolution(b2, &again).unwrap(), 0);
    assert_eq!(e.undo_depth(), depth);

    // undo returns the stored J3 and the clean state
    assert!(e.undo());
    assert_eq!(e.assembly().connector(j3).unwrap().designator, "J3");
    assert!(!e.is_dirty());
}

/// Spec §6 ph3 acceptance, model level: the connector is deleted on the board – the reference is unresolved and
/// kept with everything that uses it; the document is not changed.
#[test]
fn a_deleted_connector_stays_unresolved_and_kept() {
    let (mut e, [_, b2], [_, _, j3], n) = connected();
    e.mark_saved();
    let before = e.assembly().clone();
    let board_now = [component("J1", None, &["1", "2", "3", "4"])];
    let stored: Vec<_> = e
        .assembly()
        .connectors()
        .filter(|c| c.board() == b2)
        .cloned()
        .collect();
    let resolved = resolve("MB2", stored.iter(), &board_now);
    let unresolved: Vec<OurId> = resolved
        .iter()
        .filter(|r| r.how == Match::Unresolved)
        .map(|r| r.connector)
        .collect();
    assert_eq!(unresolved, [j3]);
    let notes: Vec<&str> = resolved
        .iter()
        .flat_map(|r| r.notes.iter().map(String::as_str))
        .collect();
    assert_eq!(notes, ["J3 on MB2 is not on the board any more"]);
    let depth = e.undo_depth();
    assert_eq!(e.apply_resolution(b2, &resolved).unwrap(), 0);
    assert_eq!(e.undo_depth(), depth);
    assert!(!e.is_dirty());
    assert_eq!(*e.assembly(), before);
    assert!(e.assembly().connector(j3).is_some());
    assert!(e.assembly().connection(n).is_some());
}

#[test]
fn a_reload_stores_new_pins_and_a_learned_key_and_skips_other_boards() {
    let (mut e, [b1, b2], [a, j1, j3], n) = connected();
    let board_now = [
        component("J1", Some("k-new"), &["1", "2", "3", "4", "5", "6"]),
        component("J3", Some("k3"), &["1", "2", "3"]),
    ];
    let stored: Vec<_> = e
        .assembly()
        .connectors()
        .filter(|c| c.board() == b2)
        .cloned()
        .collect();
    let mut resolved = resolve("MB2", stored.iter(), &board_now);
    // a result for a reference of another board entry is ignored
    let mut foreign = resolved[0].clone();
    foreign.connector = a;
    resolved.push(foreign);
    assert_eq!(e.apply_resolution(b2, &resolved).unwrap(), 1);
    let now = e.assembly().connector(j1).unwrap();
    assert_eq!(now.source_key.as_deref(), Some("k-new"));
    assert_eq!(now.pins().len(), 6);
    assert_eq!(e.assembly().connector(a).unwrap().designator, "J1");
    assert_eq!(e.assembly().connector(a).unwrap().pins().len(), 4);
    assert_eq!(e.assembly().connector(j3).unwrap().pins().len(), 3);
    // the pin map of an existing connection is not rewritten by a reload
    assert_eq!(pairs(&e, n).len(), 3);
    assert!(e.undo());
    assert_eq!(e.assembly().connector(j1).unwrap().source_key, None);
    assert_eq!(e.assembly().connector(j1).unwrap().pins().len(), 4);
    let stranger = our_id::mint(IdKind::Board, &mut SeededIds::new(996));
    assert_eq!(
        e.apply_resolution(stranger, &resolved).unwrap_err().kind,
        ErrorKind::UnknownReference
    );
    let _ = b1;
}

#[test]
fn phase_3_commands_run_and_roll_back_through_the_generic_transaction() {
    let (mut e, _, [a, _, j3], n) = connected();
    let before = e.assembly().clone();
    let depth = e.undo_depth();
    let entry = e.assembly().connection(n).unwrap().clone();
    // the second command is refused (the connection is already gone): the first one is rolled back
    let err = e
        .run(
            "Broken",
            vec![
                AssemblyCommand::RemoveConnection(entry.clone()),
                AssemblyCommand::RemoveConnection(entry.clone()),
            ],
        )
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::UnknownReference);
    assert_eq!(*e.assembly(), before);
    assert_eq!(e.undo_depth(), depth);
    // removing a connector that is still used, without its connections listed, is refused by the model
    let connector = e.assembly().connector(j3).unwrap().clone();
    let err = e
        .run(
            "Broken",
            vec![AssemblyCommand::RemoveConnector {
                entry: connector,
                connections: vec![],
            }],
        )
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Referenced);
    assert_eq!(*e.assembly(), before);
    // several commands as one step
    let first = e.assembly().connector(a).unwrap().clone();
    e.run(
        "Clear",
        vec![
            AssemblyCommand::RemoveConnection(entry),
            AssemblyCommand::RemoveConnector {
                entry: first,
                connections: vec![],
            },
        ],
    )
    .unwrap();
    assert_eq!(e.undo_depth(), depth + 1);
    assert!(e.undo());
    assert_eq!(*e.assembly(), before);
}

// ---------------------------------------------------------------------------------------------------------------
// phase 4b step (a), spec §7e.4: the place of a block in the block view

const GRID: i64 = tr_model::assembly_view::GRID;
const STEP: i64 = tr_model::assembly_view::BLOCK_WIDTH + tr_model::assembly_view::BLOCK_GAP;

fn block(e: &AssemblyEditor, id: OurId) -> Option<[i64; 2]> {
    e.assembly().board(id).unwrap().block
}

#[test]
fn the_first_move_stores_every_block_in_one_undo_step() {
    let (mut e, b1, b2) = wired();
    let b3 = e.add_board("io/Io.kicad_pro", "Io.kicad_pcb").unwrap();
    e.mark_saved();
    let depth = e.undo_depth();
    assert_eq!(
        (block(&e, b1), block(&e, b2), block(&e, b3)),
        (None, None, None)
    );
    // what the user saw before the move: the automatic row
    let seen = tr_model::assembly_view::layout(e.assembly());
    assert_eq!(seen.block(b2).unwrap().at, [STEP, 0]);
    assert_eq!(seen.block(b3).unwrap().at, [2 * STEP, 0]);

    e.move_block(b1, [3 * GRID, 20 * GRID]).unwrap();
    assert_eq!(e.undo_depth(), depth + 1);
    assert_eq!(e.undo_label(), Some("Move Block MB1"));
    assert!(e.is_dirty());
    assert_eq!(block(&e, b1), Some([3 * GRID, 20 * GRID]));
    // the others stay where they were seen, now stored
    assert_eq!(block(&e, b2), Some([STEP, 0]));
    assert_eq!(block(&e, b3), Some([2 * STEP, 0]));
    let after = tr_model::assembly_view::layout(e.assembly());
    assert_eq!(after.block(b2).unwrap().at, seen.block(b2).unwrap().at);
    assert_eq!(after.block(b3).unwrap().at, seen.block(b3).unwrap().at);
    assert!(after.blocks.iter().all(|b| b.placed));

    // one Undo takes all of it back, and the document is unmodified again
    assert!(e.undo());
    assert_eq!(
        (block(&e, b1), block(&e, b2), block(&e, b3)),
        (None, None, None)
    );
    assert!(!e.is_dirty());
    assert_eq!(e.redo_label(), Some("Move Block MB1"));
    assert!(e.redo());
    assert_eq!(block(&e, b1), Some([3 * GRID, 20 * GRID]));
    assert_eq!(block(&e, b3), Some([2 * STEP, 0]));

    // a later move changes only its own block
    e.move_block(b2, [-4 * GRID, 0]).unwrap();
    assert_eq!(e.undo_label(), Some("Move Block MB2"));
    assert_eq!(block(&e, b2), Some([-4 * GRID, 0]));
    assert_eq!(block(&e, b1), Some([3 * GRID, 20 * GRID]));
    assert!(e.undo());
    assert_eq!(block(&e, b2), Some([STEP, 0]));
}

#[test]
fn a_move_snaps_to_the_grid_and_the_same_place_is_no_edit() {
    let (mut e, b1, _) = wired();
    e.move_block(b1, [3 * GRID + 17, -2 * GRID - GRID / 2])
        .unwrap();
    assert_eq!(block(&e, b1), Some([3 * GRID, -2 * GRID]));
    let (depth, revision) = (e.undo_depth(), e.revision());
    // the same place, also when given off the grid
    e.move_block(b1, [3 * GRID, -2 * GRID]).unwrap();
    e.move_block(b1, [3 * GRID - 5, -2 * GRID + 5]).unwrap();
    assert_eq!((e.undo_depth(), e.revision()), (depth, revision));
}

#[test]
fn a_move_out_of_range_or_of_an_unknown_board_changes_nothing() {
    let (mut e, b1, b2) = wired();
    let (depth, revision) = (e.undo_depth(), e.revision());
    let limit = tr_model::assembly::BLOCK_LIMIT;
    let err = e.move_block(b1, [limit + GRID, 0]).unwrap_err();
    assert_eq!(err.kind, ErrorKind::Value);
    assert_eq!(err.field, format!("boards[{b1}].block"));
    // nothing stored, not even the automatic place of the other block
    assert_eq!((block(&e, b1), block(&e, b2)), (None, None));
    assert_eq!((e.undo_depth(), e.revision()), (depth, revision));
    assert!(!e.is_dirty());
    let stranger = our_id::mint(IdKind::Board, &mut SeededIds::new(999));
    let err = e.move_block(stranger, [0, 0]).unwrap_err();
    assert_eq!(err.kind, ErrorKind::UnknownReference);
    assert_eq!((e.undo_depth(), e.revision()), (depth, revision));
    // a SetBlock of the generic transaction is checked the same way and rolls back
    let err = e
        .run(
            "Bad",
            vec![
                AssemblyCommand::SetBlock {
                    id: b2,
                    old: None,
                    new: Some([GRID, GRID]),
                },
                AssemblyCommand::SetBlock {
                    id: b1,
                    old: None,
                    new: Some([0, -limit - 1]),
                },
            ],
        )
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Value);
    assert_eq!((block(&e, b1), block(&e, b2)), (None, None));
    assert_eq!(e.undo_depth(), depth);
}

#[test]
fn a_removed_board_keeps_its_block_place_through_undo() {
    let (mut e, b1, b2) = wired();
    e.move_block(b1, [10 * GRID, 10 * GRID]).unwrap();
    let text = e.assembly().to_text().unwrap();
    e.remove_board(b1).unwrap();
    assert!(e.assembly().board(b1).is_none());
    assert_eq!(block(&e, b2), Some([STEP, 0]));
    assert!(e.undo());
    assert_eq!(block(&e, b1), Some([10 * GRID, 10 * GRID]));
    assert_eq!(e.assembly().to_text().unwrap(), text);
    // a board added after the others were placed is not placed: the view puts it right of them
    let b3 = e.add_board("io/Io.kicad_pro", "Io.kicad_pcb").unwrap();
    assert_eq!(block(&e, b3), None);
    let view = tr_model::assembly_view::layout(e.assembly());
    assert_eq!(view.block(b3).unwrap().at, [2 * STEP, 0]);
}

#[test]
fn moved_blocks_round_trip_through_the_text_and_ids_stay() {
    let (mut e, b1, b2) = wired();
    e.move_block(b2, [-6 * GRID, 8 * GRID]).unwrap();
    let text = e.assembly().to_text().unwrap();
    assert_eq!(text.matches("\"block\": [").count(), 2);
    assert!(text.contains(&format!("\"block\": [{}, {}]", -6 * GRID, 8 * GRID)));
    let read = Assembly::from_text(&text).unwrap();
    assert_eq!(&read, e.assembly());
    assert_eq!(read.board(b1).unwrap().block, Some([0, 0]));
    assert_eq!(read.board(b2).unwrap().block, Some([-6 * GRID, 8 * GRID]));
    // undone: the text has no place at all, as before the move
    assert!(e.undo());
    assert!(!e.assembly().to_text().unwrap().contains("block"));
}

// ---------------------------------------------------------------------------------------------------------------
// phase 5 step (a), spec §7f: the placement of a board in space

use tr_model::assembly::{Axis, SideUp, Transform, PLACEMENT_LIMIT, ROTATION_ONE as ONE};

const MM: i64 = tr_model::units::UNITS_PER_MM;

fn placement(e: &AssemblyEditor, id: OurId) -> (Transform, SideUp) {
    let b = e.assembly().board(id).unwrap();
    (b.transform, b.side_up)
}

#[test]
fn twenty_millimetres_up_and_half_a_turn_about_x_are_two_undo_steps_and_the_exact_matrix() {
    let (mut e, b1, b2) = wired();
    let start = placement(&e, b2);
    assert_eq!(start, (Transform::IDENTITY, SideUp::Top));
    e.set_origin(b2, [0, 0, 20 * MM]).unwrap();
    assert_eq!(e.undo_label(), Some("Move MB2"));
    e.turn_board(b2, Axis::X, 2).unwrap();
    assert_eq!(e.undo_label(), Some("Rotate MB2 180° about X"));
    assert_eq!(e.undo_depth(), 2);
    let placed = Transform {
        origin: [0, 0, 20 * MM],
        rotation: [[ONE, 0, 0], [0, -ONE, 0], [0, 0, -ONE]],
    };
    assert_eq!(placement(&e, b2), (placed, SideUp::Bottom));
    assert_eq!(placement(&e, b1), start, "the other board stays");
    // the file holds the integers and reads back as the same document
    let text = e.assembly().to_text().unwrap();
    assert!(text.contains("\"origin\": [0, 0, 2000000000]"), "{text}");
    assert!(text.contains("\"side_up\": \"bottom\""));
    let read = Assembly::from_text(&text).unwrap();
    assert_eq!(&read, e.assembly());
    assert_eq!(read.to_text().unwrap(), text);
    // undo: the turn alone, then the move
    assert!(e.undo());
    assert_eq!(
        placement(&e, b2),
        (
            Transform {
                origin: [0, 0, 20 * MM],
                ..Transform::IDENTITY
            },
            SideUp::Top
        )
    );
    assert!(e.undo());
    assert_eq!(placement(&e, b2), start);
    assert!(!e.is_dirty());
    assert!(e.redo() && e.redo());
    assert_eq!(placement(&e, b2), (placed, SideUp::Bottom));
}

#[test]
fn turn_labels_name_the_turn_and_a_full_turn_is_no_edit() {
    let (mut e, b1, _) = wired();
    e.turn_board(b1, Axis::Z, 1).unwrap();
    assert_eq!(e.undo_label(), Some("Rotate MB1 90° about Z"));
    e.turn_board(b1, Axis::Y, -1).unwrap();
    assert_eq!(e.undo_label(), Some("Rotate MB1 −90° about Y"));
    e.turn_board(b1, Axis::X, 6).unwrap();
    assert_eq!(e.undo_label(), Some("Rotate MB1 180° about X"));
    let depth = e.undo_depth();
    let revision = e.revision();
    e.turn_board(b1, Axis::X, 4).unwrap();
    e.turn_board(b1, Axis::Z, 0).unwrap();
    e.turn_board(b1, Axis::Y, -8).unwrap();
    assert_eq!((e.undo_depth(), e.revision()), (depth, revision));
}

#[test]
fn four_quarter_turns_bring_the_first_placement_back_exactly() {
    let (mut e, b1, _) = wired();
    e.set_angles(b1, [10.0, 20.0, 30.0]).unwrap();
    assert_eq!(e.undo_label(), Some("Rotate MB1"));
    let free = placement(&e, b1);
    for axis in Axis::ALL {
        for _ in 0..4 {
            e.turn_board(b1, axis, 1).unwrap();
            e.assembly().board(b1).unwrap().transform.check().unwrap();
        }
        assert_eq!(placement(&e, b1), free, "{axis:?}");
    }
    assert_eq!(e.undo_depth(), 13);
}

#[test]
fn the_same_place_or_rotation_again_is_no_edit() {
    let (mut e, b1, _) = wired();
    e.set_origin(b1, [0, 0, 0]).unwrap();
    e.set_angles(b1, [0.0, 0.0, 0.0]).unwrap();
    e.set_angles(b1, [360.0, 0.0, -360.0]).unwrap();
    assert!(!e.can_undo());
    e.set_origin(b1, [MM, 2 * MM, -3 * MM]).unwrap();
    e.set_angles(b1, [0.0, 0.0, 30.0]).unwrap();
    let depth = e.undo_depth();
    e.set_origin(b1, [MM, 2 * MM, -3 * MM]).unwrap();
    e.set_angles(b1, [0.0, 0.0, 30.0]).unwrap();
    assert_eq!(e.undo_depth(), depth);
    // setting angles keeps the origin, setting the origin keeps the rotation
    let (t, side) = placement(&e, b1);
    assert_eq!(t.origin, [MM, 2 * MM, -3 * MM]);
    assert_eq!(
        t.rotation,
        [
            [866_025_404, -500_000_000, 0],
            [500_000_000, 866_025_404, 0],
            [0, 0, ONE]
        ]
    );
    assert_eq!(side, SideUp::Top);
}

#[test]
fn a_placement_out_of_range_a_bad_angle_or_an_unknown_board_changes_nothing() {
    let (mut e, b1, _) = wired();
    let before = e.assembly().clone();
    let far = e.set_origin(b1, [0, PLACEMENT_LIMIT + 1, 0]).unwrap_err();
    assert_eq!(far.kind, ErrorKind::Value);
    assert_eq!(far.field, format!("boards[{b1}].transform.origin"));
    assert!(far.message.contains("10 000 mm"), "{}", far.message);
    let nan = e.set_angles(b1, [0.0, 0.0, f64::NAN]).unwrap_err();
    assert_eq!(nan.field, format!("boards[{b1}].transform.rotation"));
    assert_eq!(nan.message, "the angle about Z is not a number");
    let nobody = our_id::mint(IdKind::Board, &mut SeededIds::new(999));
    for error in [
        e.set_origin(nobody, [0, 0, 0]).unwrap_err(),
        e.turn_board(nobody, Axis::X, 1).unwrap_err(),
        e.set_angles(nobody, [0.0, 0.0, 0.0]).unwrap_err(),
    ] {
        assert_eq!(error.kind, ErrorKind::UnknownReference);
    }
    // a matrix that is no rotation is refused by the command itself and rolls the transaction back
    let bad = Transform {
        origin: [0, 0, 0],
        rotation: [[ONE, 0, 0], [0, ONE, 0], [0, 0, -ONE]],
    };
    let refused = e
        .run(
            "Mirror",
            vec![
                AssemblyCommand::SetBlock {
                    id: b1,
                    old: None,
                    new: Some([0, 0]),
                },
                AssemblyCommand::SetPlacement {
                    id: b1,
                    old: (Transform::IDENTITY, SideUp::Top),
                    new: (bad, SideUp::Bottom),
                },
            ],
        )
        .unwrap_err();
    assert_eq!(refused.field, format!("boards[{b1}].transform.rotation"));
    assert_eq!(e.assembly(), &before);
    assert!(!e.can_undo() && !e.is_dirty());
}

/// Q-530 (6): a refused placement of a mechanical part names the part, not a board entry.
#[test]
fn a_refused_placement_of_a_part_names_the_part() {
    let (mut e, _, _) = wired();
    let part = e
        .add_part("Case", "mech/Case.step", Default::default())
        .unwrap();
    let before = e.assembly().clone();
    let far = e.set_origin(part, [0, PLACEMENT_LIMIT + 1, 0]).unwrap_err();
    assert_eq!(far.field, format!("parts[{part}].transform.origin"));
    let nan = e.set_angles(part, [f64::NAN, 0.0, 0.0]).unwrap_err();
    assert_eq!(nan.field, format!("parts[{part}].transform.rotation"));
    assert_eq!(e.assembly(), &before);
}

#[test]
fn the_side_up_follows_the_rotation_and_a_removed_board_keeps_its_placement_through_undo() {
    let (mut e, _, b2) = wired();
    e.turn_board(b2, Axis::Y, 2).unwrap();
    assert_eq!(placement(&e, b2).1, SideUp::Bottom);
    e.turn_board(b2, Axis::Y, 1).unwrap();
    assert_eq!(placement(&e, b2).1, SideUp::Top, "on its edge");
    e.turn_board(b2, Axis::Y, 1).unwrap();
    assert_eq!(placement(&e, b2).1, SideUp::Top);
    e.set_angles(b2, [135.0, 0.0, 15.0]).unwrap();
    e.set_origin(b2, [5 * MM, 0, 20 * MM]).unwrap();
    let placed = placement(&e, b2);
    assert_eq!(placed.1, SideUp::Bottom);
    e.remove_board(b2).unwrap();
    assert!(e.assembly().board(b2).is_none());
    assert!(e.undo());
    assert_eq!(placement(&e, b2), placed);
    // moving the block of the block view does not touch the placement
    e.move_block(b2, [4 * GRID, 0]).unwrap();
    assert_eq!(placement(&e, b2), placed);
}

#[test]
fn reset_placement_is_one_undo_step_and_no_edit_on_a_board_that_was_never_placed() {
    let (mut e, b1, b2) = wired();
    let start = placement(&e, b2);
    e.reset_placement(b2).unwrap();
    assert_eq!(e.undo_depth(), 0, "nothing to reset");
    e.set_origin(b2, [MM, -2 * MM, 20 * MM]).unwrap();
    e.set_angles(b2, [10.0, 20.0, 30.0]).unwrap();
    e.turn_board(b2, Axis::X, 2).unwrap();
    let placed = placement(&e, b2);
    let depth = e.undo_depth();
    e.reset_placement(b2).unwrap();
    assert_eq!(e.undo_label(), Some("Reset Placement MB2"));
    assert_eq!(e.undo_depth(), depth + 1);
    assert_eq!(placement(&e, b2), start);
    assert_eq!(placement(&e, b1), start);
    assert!(e.undo());
    assert_eq!(placement(&e, b2), placed);
    assert!(e.redo());
    assert_eq!(placement(&e, b2), start);
    // an unknown board entry is refused and changes nothing
    let revision = e.revision();
    let nobody = our_id::mint(IdKind::Board, &mut SeededIds::new(999));
    assert!(e.reset_placement(nobody).is_err());
    assert_eq!(e.revision(), revision);
}

// ---- harnesses ----

#[test]
fn harness_edits_are_one_transaction_each_and_undo_restores_the_text() {
    let (mut e, [_, b2], [j1, other, j3], _) = connected();
    let mut ids = SeededIds::new(90);
    let ends =
        ["P1", "P2"].map(|d| tr_model::harness::HarnessConnector::new(&mut ids, d, &["1"]).id);
    let start = e.assembly().to_text().unwrap();
    let mut texts = vec![start];
    let w = e.add_harness("W1.TrHar", &[(ends[0], j1)]).unwrap();
    let via = vec![[1, 2, 3], [4, 5, 6]];
    type Step<'a> = Box<dyn Fn(&mut AssemblyEditor) + 'a>;
    let steps: Vec<(Step, &str)> = vec![
        (Box::new(|_| {}), "Add Harness W1"),
        (
            Box::new(|e| e.plug_harness(w, ends[1], Some(j3)).unwrap()),
            "Plug W1 into MB2:J3",
        ),
        (
            Box::new(|e| {
                e.set_routes("Route Cables", vec![(w, ends, Some(via.clone()))])
                    .unwrap()
            }),
            "Route Cables",
        ),
        (
            Box::new(|e| e.rename_harness(w, "MAIN").unwrap()),
            "Rename W1 to MAIN",
        ),
        (
            Box::new(|e| e.plug_harness(w, ends[1], None).unwrap()),
            "Unplug MAIN from MB2:J3",
        ),
        (
            Box::new(|e| e.remove_connector(j1).unwrap()),
            "Remove Connector MB1:J1",
        ),
        (
            Box::new(|e| e.plug_harness(w, ends[0], Some(other)).unwrap()),
            "Plug MAIN into MB2:J1",
        ),
        (
            Box::new(|e| e.remove_board(b2).unwrap()),
            "Remove Board MB2",
        ),
        (
            Box::new(|e| e.remove_harness(w).unwrap()),
            "Remove Harness MAIN",
        ),
    ];
    let count = steps.len();
    for (step, label) in steps {
        step(&mut e);
        assert_eq!(e.undo_label(), Some(label));
        texts.push(e.assembly().to_text().unwrap());
        match label {
            // the route led to the place the end is not at any more
            "Route Cables" => assert_eq!(
                e.assembly().harness(w).unwrap().route(ends[0], ends[1]),
                Some(via.clone())
            ),
            "Unplug MAIN from MB2:J3" => {
                assert!(e.assembly().harness(w).unwrap().routes().is_empty())
            }
            "Remove Connector MB1:J1" | "Remove Board MB2" => {
                assert!(
                    e.assembly().harness(w).unwrap().ends().is_empty(),
                    "the harness stays"
                );
            }
            _ => {}
        }
    }
    for k in (0..count).rev() {
        assert!(e.undo());
        assert_eq!(e.assembly().to_text().unwrap(), texts[k], "undo to {k}");
    }
    for text in &texts[1..] {
        assert!(e.redo());
        assert_eq!(&e.assembly().to_text().unwrap(), text);
    }
}

#[test]
fn harness_edits_that_change_nothing_or_are_refused_leave_no_transaction() {
    let (mut e, _, [j1, ..], _) = connected();
    let mut ids = SeededIds::new(91);
    let ends =
        ["P1", "P2"].map(|d| tr_model::harness::HarnessConnector::new(&mut ids, d, &["1"]).id);
    let w = e.add_harness("W1.TrHar", &[(ends[0], j1)]).unwrap();
    let depth = e.undo_depth();
    e.plug_harness(w, ends[0], Some(j1)).unwrap();
    e.plug_harness(w, ends[1], None).unwrap();
    e.rename_harness(w, "W1").unwrap();
    e.set_routes("Route Cables", vec![(w, ends, None)]).unwrap();
    assert!(e.plug_harness(w, ends[1], Some(j1)).is_err(), "taken");
    assert!(e.rename_harness(w, "").is_err());
    assert!(e.add_harness("/abs.TrHar", &[]).is_err());
    assert!(e.remove_harness(j1).is_err());
    assert_eq!(e.undo_depth(), depth);
    assert_eq!(e.add_harness("W1.TrHar", &[]).map(|id| id == w), Ok(false));
    assert_eq!(e.undo_label(), Some("Add Harness W2"));
}

/// A mechanical part is added where the caller says, changed and removed, each as one step that undo takes back whole.
#[test]
fn a_part_is_added_changed_and_removed_in_one_step_each() {
    let mut e = editor(70);
    let at = tr_model::assembly::Transform {
        origin: [15_000_000_000, -7, 0],
        ..Default::default()
    };
    let id = e.add_part("Case", "mech/Case.step", at).unwrap();
    let twin = e
        .add_part("Case", "mech/Case.step", Default::default())
        .unwrap();
    let part = |e: &AssemblyEditor, id| e.assembly().part(id).cloned();
    let first = part(&e, id).unwrap();
    assert_eq!(first.transform, at);
    assert_eq!(part(&e, twin).unwrap().designator, "Case 2");
    assert_eq!(e.undo_label(), Some("Add Part Case 2"));

    // nothing changed = no step; a taken name is refused and leaves no step
    let depth = e.undo_depth();
    e.edit_part(id, "Set Colour of", |_| {}).unwrap();
    assert!(e
        .edit_part(id, "Rename Part", |p| p.designator = "Case 2".into())
        .is_err());
    assert_eq!((e.undo_depth(), part(&e, id)), (depth, Some(first.clone())));

    e.edit_part(id, "Set Colour of", |p| p.colour = Some([1, 2, 3]))
        .unwrap();
    e.set_origin(id, [0, 0, 5]).unwrap();
    let moved = part(&e, id).unwrap();
    assert_eq!(
        (moved.colour, moved.transform.origin),
        (Some([1, 2, 3]), [0, 0, 5])
    );
    e.remove_part(id).unwrap();
    assert!(part(&e, id).is_none() && e.remove_part(id).is_err());
    assert!(e.undo());
    assert_eq!(part(&e, id), Some(moved));
    assert!(e.undo() && e.undo());
    assert_eq!(part(&e, id), Some(first));
    while e.undo() {}
    assert!(!e.is_dirty() && e.assembly().parts().next().is_none());
    while e.redo() {}
    assert!(part(&e, id).is_none() && part(&e, twin).is_some());
}

/// A connector of a mechanical part is one undo step to add, change and remove; with it, or with its part, the cable
/// is pulled out, and undo plugs it in again.
#[test]
fn a_connector_of_a_part_goes_with_its_cable_and_comes_back_with_it() {
    let mut e = editor(90);
    let motor = e
        .add_part("Motor", "motor.step", Default::default())
        .unwrap();
    let at = [100, 200, 300];
    let j1 = e.add_part_connector(motor, at, [0.0, -2.0, 0.0]).unwrap();
    assert_eq!(e.undo_label(), Some("Add Connector Motor:J1"));
    let c = e.assembly().part_connector(j1).unwrap().1.clone();
    assert_eq!((c.at, c.out()), (at, [0, -1_000_000_000, 0]));
    e.edit_part_connector(j1, "Rename Connector", |c| c.designator = "Tags".into())
        .unwrap();
    let depth = e.undo_depth();
    let twice = vec!["1".to_string(); 2];
    assert!(e
        .edit_part_connector(j1, "Change Pins of", |c| c.set_pins(twice))
        .is_err());
    assert_eq!(e.undo_depth(), depth);

    let end = our_id::mint(IdKind::HarnessConnector, &mut SeededIds::new(91));
    let w = e.add_harness("W1.TrHar", &[(end, j1)]).unwrap();
    let plugged = |e: &AssemblyEditor| e.assembly().harness(w).unwrap().ends().get(&end).copied();
    e.remove_part_connector(j1).unwrap();
    assert_eq!(e.undo_label(), Some("Remove Connector Motor:Tags"));
    assert_eq!(plugged(&e), None);
    assert!(e.undo());
    assert_eq!(plugged(&e), Some(j1));
    e.remove_part(motor).unwrap();
    assert_eq!(plugged(&e), None);
    assert!(e.undo());
    assert_eq!(plugged(&e), Some(j1));
    assert_eq!(e.assembly().plug_name(j1).as_deref(), Some("Motor:Tags"));
}
