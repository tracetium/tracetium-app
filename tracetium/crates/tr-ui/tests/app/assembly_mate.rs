//! Assembly › Put on Connected Board: the selected board goes where its connectors plug in, as one undo step; the
//! button in Properties and the command say the same; what cannot be done is said and changes nothing.
use super::assembly_connect::harness;
use super::assembly_props::two_boards;
use egui_kittest::kittest::Queryable;
use tr_ui::assembly_cmds::AsmCmd;

#[test]
fn a_connected_board_is_put_on_the_other_and_back_in_one_step() {
    let (mut app, k, b1, b2) = two_boards("mate");
    let doc = app.assembly_docs.get_mut(&k).unwrap();
    doc.select_board(b2);
    assert!(!AsmCmd::PutOnConnected.enabled(doc), "nothing joins them");
    assert_eq!(
        doc.put_on(None).unwrap_err(),
        "MB2 was not moved: MB2 is not connected to another board"
    );
    for (board, name) in [(b1, "J1"), (b2, "J2")] {
        let part = doc.board_read(board).unwrap().components.clone();
        let part = part.iter().filter(|c| c.designator == name).cloned();
        doc.ed
            .import_connectors(board, &part.collect::<Vec<_>>())
            .unwrap();
    }
    let ends: Vec<_> = doc.assembly().connectors().map(|c| c.id()).collect();
    doc.ed.connect_direct(ends[0], ends[1]).unwrap();
    doc.select_board(b2);
    assert!(AsmCmd::PutOnConnected.enabled(doc));
    let start = doc.assembly().board(b2).unwrap().transform;

    let mut h = harness(app);
    h.get_by_label("Put on MB1").click();
    h.run_steps(3);
    let doc = &h.state().assembly_docs[&k];
    assert_eq!(doc.undo_label(), Some("Put MB2 on MB1"));
    let to = doc.assembly().board(b2).unwrap().transform;
    assert_ne!(to, start);
    assert!(to.rotation[2][2] < 0, "both connectors are on the top side");
    let line = doc.mate_note().unwrap().text.clone();
    assert!(
        line.starts_with("MB2 is on MB1: MB2:J2 on MB1:J1."),
        "{line}"
    );
    assert!(h.query_by_label(&line).is_some());

    // undone: the board is back and the line is gone; the command says the same in Messages
    h.state_mut().assembly_docs.get_mut(&k).unwrap().undo();
    h.run_steps(3);
    assert!(h.query_by_label(&line).is_none());
    let doc = &h.state().assembly_docs[&k];
    assert_eq!(doc.assembly().board(b2).unwrap().transform, start);
    h.state_mut().assembly_run(&k, AsmCmd::PutOnConnected);
    let doc = &h.state().assembly_docs[&k];
    assert_eq!(doc.assembly().board(b2).unwrap().transform, to);
    assert_eq!(h.state().messages.last(), Some(&line));
}
