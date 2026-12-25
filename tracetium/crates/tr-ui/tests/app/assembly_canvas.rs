//! QUEUE Q-215 ph4b step (b) (spec docs/features Q-215 §7e.5): the block view of the multi-board assembly tab – the
//! view switch Tables | Block View | Both, the shared selection, moving a block as one undo step, dragging a port
//! onto a port of another board = Connect Direct with the refusals said in the status bar, zoom and Fit.
//! Synthetic board files only; they are read, never written.
use super::assembly_connect::{board_project, harness, temp, Fp};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::assembly_view::{self as av, GRID};
use tr_ui::assembly_canvas::{Drag, ViewMode};
use tr_ui::TracetiumApp;

const PINS: &[(&str, &str)] = &[("1", "VIN"), ("2", "GND"), ("3", "SIG")];

/// An assembly "Sys" of two boards with the connectors MB1:J1, MB1:J2, MB2:J3 and MB2:J4, nothing connected.
fn two_boards(tag: &str) -> (Harness<'static, TracetiumApp>, String) {
    let dir = temp(tag);
    let fp = |designator, key, pins| Fp {
        designator,
        key: Some(key),
        system: true,
        pins,
    };
    let main = board_project(
        &dir.join("boards"),
        "Main",
        &[fp("J1", "/a1", PINS), fp("J2", "/a2", &[("1", "GND")])],
    );
    let psu = board_project(
        &dir.join("boards"),
        "Psu",
        &[fp("J3", "/b3", PINS), fp("J4", "/b4", &[("1", "GND")])],
    );
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&dir, "Sys").unwrap();
    assert_eq!(app.assembly_add_board(&k, &main, None).unwrap(), "MB1");
    assert_eq!(app.assembly_add_board(&k, &psu, None).unwrap(), "MB2");
    let d = app.assembly_docs.get_mut(&k).unwrap();
    let picks = d.import_dialog(&k).picks();
    assert_eq!(d.import_connectors(&picks).unwrap(), 4);
    d.clear_selection();
    d.save().unwrap();
    (harness(app), k)
}

fn centre(h: &Harness<'static, TracetiumApp>, label: &str) -> egui::Pos2 {
    h.get_by_label(label).rect().center()
}

fn button(h: &mut Harness<'static, TracetiumApp>, at: egui::Pos2, down: bool) {
    h.event(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: down,
        modifiers: egui::Modifiers::NONE,
    });
}

/// Presses the left button at `from` and moves the pointer to `to` – the button stays down.
fn pull(h: &mut Harness<'static, TracetiumApp>, from: egui::Pos2, to: egui::Pos2) {
    h.hover_at(from);
    h.run_steps(4);
    button(h, from, true);
    h.step();
    for k in 1..=8 {
        h.event(egui::Event::PointerMoved(
            from + (to - from) * (k as f32 / 8.0),
        ));
        h.step();
    }
    h.step();
    h.step();
}

fn release(h: &mut Harness<'static, TracetiumApp>, at: egui::Pos2) {
    button(h, at, false);
    h.run_steps(6);
}

fn connections(h: &Harness<'static, TracetiumApp>, k: &str) -> Vec<String> {
    let d = &h.state().assembly_docs[k];
    d.connection_rows()
        .into_iter()
        .map(|id| d.ed.connection_name(d.assembly().connection(id).unwrap()))
        .collect()
}

fn said(h: &Harness<'static, TracetiumApp>, text: &str) -> bool {
    h.query_by_label(text).is_some()
}

#[test]
fn the_view_switch_shows_the_tables_the_block_view_or_both() {
    let (mut h, k) = two_boards("switch");
    assert_eq!(h.state().assembly_docs[&k].view_mode, ViewMode::Both);
    let seen = |h: &Harness<'static, TracetiumApp>| {
        (
            h.query_by_label("Boards (2)").is_some(),
            h.query_by_label("Block MB1").is_some(),
        )
    };
    assert_eq!(seen(&h), (true, true), "both by default");
    for port in ["Port MB1:J1", "Port MB1:J2", "Port MB2:J3", "Port MB2:J4"] {
        assert!(h.query_by_label(port).is_some(), "{port}");
    }
    h.get_by_label("Tables").click();
    h.run_steps(6);
    assert_eq!(seen(&h), (true, false));
    h.get_by_label("Block View").click();
    h.run_steps(6);
    assert_eq!(seen(&h), (false, true));
    assert_eq!(h.state().assembly_docs[&k].view_mode, ViewMode::BlockView);
    // every block lies inside the canvas after the first fit
    let canvas = h.get_by_label("Block view canvas").rect();
    for b in ["Block MB1", "Block MB2"] {
        assert!(canvas.contains_rect(h.get_by_label(b).rect()), "{b}");
    }
    h.get_by_label("Both").click();
    h.run_steps(6);
    assert_eq!(seen(&h), (true, true));
    // beside the tables the view is narrower than its hint line: the view still ends where the tab ends (left of
    // the Properties panel) and the fit keeps every block in it – found on the installed screenshot of mbblock
    let canvas = h.get_by_label("Block view canvas").rect();
    let panel = h.get_by_label("Properties tab").rect();
    assert!(
        canvas.right() <= panel.left(),
        "the view {canvas:?} runs under the Properties panel {panel:?}"
    );
    for b in ["Block MB1", "Block MB2"] {
        assert!(canvas.contains_rect(h.get_by_label(b).rect()), "{b}");
    }
    assert!(
        !h.state().assembly_docs[&k].is_dirty(),
        "looking changes nothing"
    );
}

#[test]
fn a_click_in_the_block_view_selects_what_the_table_row_selects() {
    let (mut h, k) = two_boards("select");
    let id = |h: &Harness<'static, TracetiumApp>, name: &str| {
        h.state().assembly_docs[&k].connector_by_name(name).unwrap()
    };
    let (j1, j3) = (id(&h, "MB1:J1"), id(&h, "MB2:J3"));
    h.get_by_label("Block MB2").click();
    h.run_steps(6);
    {
        let d = &h.state().assembly_docs[&k];
        assert_eq!(d.selected, d.board_by_designator("MB2"));
    }
    h.get_by_label("Port MB1:J1").click();
    h.run_steps(6);
    {
        let d = &h.state().assembly_docs[&k];
        assert_eq!(d.selected, None);
        assert_eq!(d.sel_connectors, vec![j1]);
    }
    // a connection: its line selects it and shows the pin map – also when the tables are hidden
    let cnx = h
        .state_mut()
        .assembly_docs
        .get_mut(&k)
        .unwrap()
        .drop_port(j1, j3)
        .unwrap()
        .expect("connected");
    h.state_mut()
        .assembly_docs
        .get_mut(&k)
        .unwrap()
        .clear_selection();
    h.run_steps(6);
    assert!(!said(&h, "Pin map of MB1:J1 – MB2:J3"));
    h.get_by_label("Connection MB1:J1 – MB2:J3").click();
    h.run_steps(6);
    assert_eq!(h.state().assembly_docs[&k].sel_connection, Some(cnx));
    assert!(said(&h, "Pin map of MB1:J1 – MB2:J3"));
    h.get_by_label("Block View").click();
    h.run_steps(6);
    assert!(
        said(&h, "Pin map of MB1:J1 – MB2:J3"),
        "under the block view"
    );
    assert!(h.query_by_label("Boards (2)").is_none());
    // a click on empty space selects nothing
    let canvas = h.get_by_label("Block view canvas").rect();
    let empty = canvas.left_top() + egui::vec2(6.0, 6.0);
    h.hover_at(empty);
    h.run_steps(4);
    button(&mut h, empty, true);
    h.step();
    release(&mut h, empty);
    let d = &h.state().assembly_docs[&k];
    assert_eq!(
        (d.selected, d.sel_connectors.len(), d.sel_connection),
        (None, 0, None)
    );
}

#[test]
fn dragging_a_block_moves_it_as_one_undo_step() {
    let (mut h, k) = two_boards("move");
    let (mb1, mb2) = {
        let d = &h.state().assembly_docs[&k];
        (
            d.board_by_designator("MB1").unwrap(),
            d.board_by_designator("MB2").unwrap(),
        )
    };
    let auto = av::layout(h.state().assembly_docs[&k].assembly())
        .block(mb2)
        .unwrap()
        .at;
    let view = h.state().assembly_docs[&k].canvas.view.expect("drawn");
    let from = centre(&h, "Block MB2");
    let to = from + egui::vec2(view.len(3 * GRID), view.len(2 * GRID));
    pull(&mut h, from, to);
    {
        let d = &h.state().assembly_docs[&k];
        assert!(matches!(d.canvas.drag, Some(Drag::Block { board, .. }) if board == mb2));
        assert_eq!(
            d.assembly().board(mb2).unwrap().block,
            None,
            "a preview only"
        );
        assert!(!d.is_dirty());
    }
    release(&mut h, to);
    {
        let d = &h.state().assembly_docs[&k];
        assert_eq!(d.canvas.drag, None);
        assert_eq!(
            d.assembly().board(mb2).unwrap().block,
            Some([auto[0] + 3 * GRID, auto[1] + 2 * GRID])
        );
        // the block that was never moved keeps the place it was shown at
        assert_eq!(d.assembly().board(mb1).unwrap().block, Some([0, 0]));
        assert_eq!(d.undo_label(), Some("Move Block MB2"));
        assert!(d.is_dirty());
    }
    // the node followed the block
    let moved = centre(&h, "Block MB2");
    assert!((moved - to).length() < 2.0, "{moved:?} vs {to:?}");
    h.state_mut().assembly_docs.get_mut(&k).unwrap().undo();
    h.run_steps(6);
    let d = &h.state().assembly_docs[&k];
    assert_eq!(d.assembly().board(mb1).unwrap().block, None);
    assert_eq!(d.assembly().board(mb2).unwrap().block, None);
    assert!(!d.is_dirty(), "one step back = the file's state");
}

#[test]
fn a_port_dropped_on_a_port_of_another_board_connects_and_refusals_are_said() {
    let (mut h, k) = two_boards("drop");
    let (a, b) = (centre(&h, "Port MB1:J1"), centre(&h, "Port MB2:J3"));
    pull(&mut h, a, b);
    assert!(said(&h, "Release to connect MB1:J1 – MB2:J3"));
    assert!(connections(&h, &k).is_empty(), "nothing before the release");
    release(&mut h, b);
    assert_eq!(connections(&h, &k), vec!["MB1:J1 – MB2:J3".to_string()]);
    {
        let d = &h.state().assembly_docs[&k];
        assert_eq!(d.undo_label(), Some("Connect MB1:J1 – MB2:J3"));
        assert_eq!(d.sel_connection, d.connection_by_name("MB1:J1 – MB2:J3"));
        assert_eq!(d.canvas.status, None);
    }
    assert!(
        said(&h, "Pin map of MB1:J1 – MB2:J3"),
        "the new row is selected"
    );

    // a port that already has a direct connection refuses the drop: said while over it and after the drop
    let refusal = "MB2:J3 is already connected to MB1:J1";
    let (a, b) = (centre(&h, "Port MB1:J2"), centre(&h, "Port MB2:J3"));
    pull(&mut h, a, b);
    assert!(said(&h, refusal), "while over the port");
    release(&mut h, b);
    assert!(said(&h, refusal), "after the drop");
    assert_eq!(connections(&h, &k).len(), 1);

    // two ports of one board: the menu command is named
    let (a, b) = (centre(&h, "Port MB1:J2"), centre(&h, "Port MB1:J1"));
    pull(&mut h, a, b);
    release(&mut h, b);
    assert!(!said(&h, refusal));
    assert!(said(
        &h,
        "MB1:J2 and MB1:J1 are on the same board – use Assembly › Connect Direct"
    ));
    assert_eq!(connections(&h, &k).len(), 1);
    // the next click in the view takes the sentence away
    h.get_by_label("Block MB2").click();
    h.run_steps(6);
    h.run_steps(3);
    assert_eq!(h.state().assembly_docs[&k].canvas.status, None);

    // Esc gives a drag up; dropping on empty space connects nothing
    let (a, b) = (centre(&h, "Port MB1:J2"), centre(&h, "Port MB2:J4"));
    pull(&mut h, a, b);
    h.key_press(egui::Key::Escape);
    h.step();
    release(&mut h, b);
    assert_eq!(connections(&h, &k).len(), 1, "cancelled");
    let nowhere = a + (b - a) * 0.5;
    pull(&mut h, a, nowhere);
    release(&mut h, nowhere);
    assert_eq!(connections(&h, &k).len(), 1);
    assert_eq!(h.state().assembly_docs[&k].canvas.status, None);

    // the free pair connects; undo takes exactly that connection back
    pull(&mut h, a, b);
    release(&mut h, b);
    assert_eq!(
        connections(&h, &k),
        vec!["MB1:J1 – MB2:J3".to_string(), "MB1:J2 – MB2:J4".to_string()]
    );
    h.state_mut().assembly_docs.get_mut(&k).unwrap().undo();
    h.run_steps(6);
    assert_eq!(connections(&h, &k).len(), 1);
}

#[test]
fn ctrl_wheel_zooms_and_fit_shows_every_block_again() {
    let (mut h, k) = two_boards("zoom");
    let fitted = h.state().assembly_docs[&k].canvas.view.expect("drawn");
    let canvas = h.get_by_label("Block view canvas").rect();
    h.hover_at(canvas.center());
    h.run_steps(4);
    for _ in 0..6 {
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 1.0),
            phase: egui::TouchPhase::Move,
            modifiers: egui::Modifiers::CTRL,
        });
        h.run_steps(3);
    }
    h.run_steps(30);
    let zoomed = h.state().assembly_docs[&k].canvas.view.unwrap();
    assert!(
        zoomed.scale > fitted.scale * 1.2,
        "{} vs {}",
        zoomed.scale,
        fitted.scale
    );
    h.get_by_label("Fit").click();
    h.run_steps(6);
    h.run_steps(3);
    let back = h.state().assembly_docs[&k].canvas.view.unwrap();
    assert!((back.scale / fitted.scale - 1.0).abs() < 1e-6);
    for b in ["Block MB1", "Block MB2"] {
        assert!(canvas.contains_rect(h.get_by_label(b).rect()), "{b}");
    }
    assert!(!h.state().assembly_docs[&k].is_dirty());
}

fn right_click(h: &mut Harness<'static, TracetiumApp>, at: egui::Pos2) {
    h.hover_at(at);
    h.run_steps(4);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.step();
    }
    h.run_steps(5);
}

/// desktop-ux-review D2 / D5: the empty view carries the button that fills it, and blocks, ports, lines and the
/// empty space have a right-click menu with their commands.
#[test]
fn the_empty_view_offers_add_board_and_objects_have_right_click_menus() {
    let dir = temp("menus");
    let mut app = TracetiumApp::new();
    let k = app.new_assembly(&dir, "Empty").unwrap();
    let mut h = harness(app);
    assert!(h.state().assembly_add.is_none());
    h.get_by_label("+ Add Board Project…").click();
    h.run_steps(5);
    assert!(
        h.state().assembly_add.is_some(),
        "the Add Board window opened"
    );
    assert_eq!(h.state().assembly_docs[&k].assembly().boards().count(), 0);

    let (mut h, k) = two_boards("menus2");
    assert!(h.query_by_label("+ Add Board Project…").is_none());
    // port: Connect Direct is greyed until two are selected; Remove Connector removes this one
    let at = centre(&h, "Port MB1:J2");
    right_click(&mut h, at);
    assert!(super::assembly_connect::disabled(&h, "Connect Direct"));
    h.get_by_label("Remove Connector").click();
    h.run_steps(5);
    assert!(h.query_by_label("Port MB1:J2").is_none());
    assert_eq!(
        h.state().assembly_docs[&k].undo_label(),
        Some("Remove Connector MB1:J2")
    );
    // line: Disconnect
    let (j1, j3) = {
        let d = &h.state().assembly_docs[&k];
        (
            d.connector_by_name("MB1:J1").unwrap(),
            d.connector_by_name("MB2:J3").unwrap(),
        )
    };
    let d = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    d.drop_port(j1, j3).unwrap();
    h.run_steps(6);
    let at = centre(&h, "Connection MB1:J1 – MB2:J3");
    right_click(&mut h, at);
    h.get_by_label("Disconnect").click();
    h.run_steps(5);
    assert!(connections(&h, &k).is_empty());
    // block: Rename opens the designator editor of its row; Import Connectors… opens its window
    let at = centre(&h, "Block MB2");
    right_click(&mut h, at);
    for item in [
        "Import Connectors…",
        "Rename",
        "Remove Board",
        "Reload Boards",
    ] {
        assert!(h.query_by_label(item).is_some(), "{item}");
    }
    h.get_by_label("Rename").click();
    h.run_steps(5);
    {
        let d = &h.state().assembly_docs[&k];
        assert_eq!(
            d.rename.as_ref().map(|r| r.board),
            d.board_by_designator("MB2")
        );
    }
    h.state_mut()
        .assembly_docs
        .get_mut(&k)
        .unwrap()
        .cancel_rename();
    h.run_steps(6);
    let at = centre(&h, "Block MB2");
    right_click(&mut h, at);
    h.get_by_label("Import Connectors…").click();
    h.run_steps(5);
    assert!(h.state().assembly_import.is_some());
}

// ---- Q-215 ph4b step (c) (spec §7e.5, §7e.8): check marks, system-net highlight, arrow keys ----

fn connect(
    h: &mut Harness<'static, TracetiumApp>,
    k: &str,
    a: &str,
    b: &str,
) -> tr_model::our_id::OurId {
    let d = h.state_mut().assembly_docs.get_mut(k).unwrap();
    let (ia, ib) = (
        d.connector_by_name(a).unwrap(),
        d.connector_by_name(b).unwrap(),
    );
    d.select_connector(ia, false);
    d.select_connector(ib, true);
    let id = d.connect_selected().unwrap();
    d.clear_selection();
    id
}

fn mark(h: &Harness<'static, TracetiumApp>, name: &str) -> bool {
    h.query_by_label_contains(&format!("Check mark {name}:"))
        .is_some()
}

#[test]
fn the_last_check_marks_its_ports_and_a_click_on_a_mark_shows_the_messages_row() {
    use tr_ui::messages;
    let (mut h, k) = two_boards("marks");
    // MB1:J2 has one pin (GND), MB2:J3 three (VIN, GND, SIG): a warning on the connection, an info on its pair
    let cnx = connect(&mut h, &k, "MB1:J2", "MB2:J3");
    h.run_steps(6);
    for port in ["MB1:J1", "MB1:J2", "MB2:J3", "MB2:J4"] {
        assert!(!mark(&h, port), "{port}: nothing is marked before a check");
    }
    let report = h.state_mut().assembly_check(&k).expect("open");
    assert_eq!(report.findings.len(), 2, "{:?}", report.findings);
    h.run_steps(6);
    let label = |port: &str| format!("Check mark {port}: 1 warning, 1 info");
    for port in ["MB1:J2", "MB2:J3"] {
        assert!(
            h.query_by_label(&label(port)).is_some(),
            "{port}: both ends of the connection carry its findings"
        );
    }
    for port in ["MB1:J1", "MB2:J4"] {
        assert!(!mark(&h, port), "{port} has no finding");
    }
    // the mark sits outside its block, beside the port
    let (m, p, b) = (
        h.get_by_label(&label("MB1:J2")).rect(),
        h.get_by_label("Port MB1:J2").rect(),
        h.get_by_label("Block MB1").rect(),
    );
    assert!(
        (m.center() - p.center()).length() < 40.0,
        "{m:?} vs port {p:?}"
    );
    assert!(!b.contains(m.center()), "{m:?} inside block {b:?}");
    // a click = the Messages row of the worst finding, and the row of the assembly it is about
    h.get_by_label(&label("MB1:J2")).click();
    h.run_steps(8);
    let app = h.state();
    let line = app
        .messages
        .iter()
        .position(|t| t.starts_with("[Warning] "))
        .expect("the warning row");
    assert_eq!(messages::state(&h.ctx).selected, Some(line));
    assert_eq!(app.assembly_docs[&k].sel_connection, Some(cnx));
    assert!(app.assembly_docs[&k].check_is_current());
    // an edit: the marks stay (drawn hollow), the tab says the check is old
    let d = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    let j1 = d.connector_by_name("MB1:J1").unwrap();
    d.select_connector(j1, false);
    assert_eq!(d.remove_selected_connectors().unwrap(), 1);
    h.run_steps(6);
    assert!(!h.state().assembly_docs[&k].check_is_current());
    assert!(h.query_by_label(&label("MB1:J2")).is_some());
    // Messages replaced by other lines: the mark still selects the row of the assembly and says why no row shows
    h.state_mut().set_messages(vec![]);
    h.state_mut()
        .assembly_docs
        .get_mut(&k)
        .unwrap()
        .clear_selection();
    h.run_steps(4);
    h.get_by_label(&label("MB2:J3")).click();
    h.run_steps(8);
    let app = h.state();
    assert_eq!(app.assembly_docs[&k].sel_connection, Some(cnx));
    assert!(
        app.messages
            .iter()
            .any(|t| t.contains("run Check Assembly again")),
        "{:#?}",
        app.messages
    );
}

#[test]
fn a_selected_system_net_highlights_the_ports_and_lines_it_runs_through() {
    let (mut h, k) = two_boards("netglow");
    let cnx = connect(&mut h, &k, "MB1:J1", "MB2:J3");
    h.run_steps(6);
    assert_eq!(
        h.state_mut()
            .assembly_docs
            .get_mut(&k)
            .unwrap()
            .system_net_reach(),
        None
    );
    let ids = |h: &Harness<'static, TracetiumApp>, names: &[&str]| {
        let d = &h.state().assembly_docs[&k];
        let mut v: Vec<_> = names
            .iter()
            .map(|n| d.connector_by_name(n).unwrap())
            .collect();
        v.sort();
        v
    };
    assert!(h
        .state_mut()
        .assembly_docs
        .get_mut(&k)
        .unwrap()
        .select_system_net("MB1:GND"));
    h.run_steps(6);
    let (name, reach) = h
        .state_mut()
        .assembly_docs
        .get_mut(&k)
        .unwrap()
        .system_net_reach()
        .expect("selected");
    assert_eq!(name, "MB1:GND");
    assert_eq!(
        reach.connectors.iter().copied().collect::<Vec<_>>(),
        ids(&h, &["MB1:J1", "MB1:J2", "MB2:J3", "MB2:J4"]),
        "every connector with a pin on GND of either board"
    );
    assert_eq!(reach.connections.iter().copied().collect::<Vec<_>>(), [cnx]);
    assert!(said(
        &h,
        "System net MB1:GND: 4 ports and 1 connection highlighted in the block view"
    ));
    assert!(h
        .state_mut()
        .assembly_docs
        .get_mut(&k)
        .unwrap()
        .select_system_net("MB1:SIG"));
    h.run_steps(6);
    assert!(said(
        &h,
        "System net MB1:SIG: 2 ports and 1 connection highlighted in the block view"
    ));
    // another selection ends the highlight
    h.get_by_label("Block MB1").click();
    h.run_steps(6);
    assert_eq!(h.state().assembly_docs[&k].canvas.net_note, None);
    assert!(h
        .query_by_label_contains("highlighted in the block view")
        .is_none());
}

#[test]
fn the_arrow_keys_move_the_selected_block_one_grid_step_and_the_check_stays_current() {
    let (mut h, k) = two_boards("arrows");
    connect(&mut h, &k, "MB1:J1", "MB2:J3");
    h.state_mut().assembly_check(&k).expect("open");
    h.run_steps(6);
    assert!(h.state().assembly_docs[&k].check_is_current());
    let mb2 = h.state().assembly_docs[&k]
        .board_by_designator("MB2")
        .unwrap();
    let auto = av::layout(h.state().assembly_docs[&k].assembly())
        .block(mb2)
        .unwrap()
        .at;
    // nothing selected: the keys do nothing
    h.key_press(egui::Key::ArrowRight);
    h.run_steps(4);
    assert_ne!(
        h.state().assembly_docs[&k].undo_label(),
        Some("Move Block MB2")
    );
    assert_eq!(
        h.state().assembly_docs[&k]
            .assembly()
            .board(mb2)
            .unwrap()
            .block,
        None
    );
    h.get_by_label("Block MB2").click();
    h.run_steps(6);
    h.key_press(egui::Key::ArrowRight);
    h.run_steps(4);
    {
        let d = &h.state().assembly_docs[&k];
        assert_eq!(
            d.assembly().board(mb2).unwrap().block,
            Some([auto[0] + GRID, auto[1]])
        );
        assert_eq!(d.undo_label(), Some("Move Block MB2"));
        assert!(
            d.check_is_current(),
            "the place of a block is view-only: the last check still describes the assembly"
        );
    }
    h.key_press(egui::Key::ArrowDown);
    h.run_steps(4);
    h.key_press(egui::Key::ArrowLeft);
    h.run_steps(4);
    h.key_press(egui::Key::ArrowUp);
    h.run_steps(4);
    h.key_press(egui::Key::ArrowUp);
    h.run_steps(4);
    {
        let d = &h.state().assembly_docs[&k];
        assert_eq!(
            d.assembly().board(mb2).unwrap().block,
            Some([auto[0], auto[1] - GRID])
        );
        assert!(d.check_is_current());
    }
    // one key press = one undo step; undo keeps the check current as well
    h.state_mut().assembly_docs.get_mut(&k).unwrap().undo();
    h.run_steps(4);
    {
        let d = &h.state().assembly_docs[&k];
        assert_eq!(
            d.assembly().board(mb2).unwrap().block,
            Some([auto[0], auto[1]])
        );
        assert!(d.check_is_current());
    }
    // a real edit makes it old
    let d = h.state_mut().assembly_docs.get_mut(&k).unwrap();
    let cnx = d.connection_rows()[0];
    d.select_connection(cnx);
    d.disconnect_selected().unwrap();
    assert!(!d.check_is_current());
    d.undo();
    // while the designator is edited the arrows belong to the text field
    let at = d.assembly().board(mb2).unwrap().block;
    d.select_board(mb2);
    d.begin_rename(mb2);
    h.run_steps(6);
    h.key_press(egui::Key::ArrowRight);
    h.run_steps(4);
    assert_eq!(
        h.state().assembly_docs[&k]
            .assembly()
            .board(mb2)
            .unwrap()
            .block,
        at
    );
}

#[test]
fn a_right_click_on_a_check_mark_lists_every_finding_and_system_nets_brings_the_tables_back() {
    use tr_ui::messages;
    let (mut h, k) = two_boards("markmenu");
    let cnx = connect(&mut h, &k, "MB1:J2", "MB2:J3");
    h.state_mut().assembly_check(&k).expect("open");
    h.run_steps(6);
    let at = centre(&h, "Check mark MB1:J2: 1 warning, 1 info");
    right_click(&mut h, at);
    assert!(
        h.query_all_by_label("Check Assembly").count() >= 2,
        "the tab's button and the item of the mark's menu"
    );
    // the menu holds one item per finding: the less serious one is reachable too
    let info = h
        .state()
        .messages
        .iter()
        .find(|t| t.starts_with("[Info] "))
        .cloned()
        .expect("the info row");
    let item = h
        .query_all_by_label(&info)
        .min_by(|a, b| {
            let d = |n: &egui_kittest::Node<'_>| (n.rect().center() - at).length();
            d(a).total_cmp(&d(b))
        })
        .expect("the finding is an item of the mark's menu");
    item.click();
    h.run_steps(8);
    let app = h.state();
    let line = app.messages.iter().position(|t| *t == info).unwrap();
    assert_eq!(messages::state(&h.ctx).selected, Some(line));
    let d = &app.assembly_docs[&k];
    assert_eq!(d.sel_connection, Some(cnx));
    assert!(
        matches!(&d.sel_pair, Some((c, a, b)) if *c == cnx && a == "1" && b == "1"),
        "{:?}",
        d.sel_pair
    );
    // System Nets ticked while only the block view is shown: the tables (where the list lives) come back
    h.get_by_label("Block View").click();
    h.run_steps(6);
    assert_eq!(h.state().assembly_docs[&k].view_mode, ViewMode::BlockView);
    h.get_by_label("System Nets").click();
    h.run_steps(6);
    let d = &h.state().assembly_docs[&k];
    assert!(d.show_system_nets);
    assert_eq!(d.view_mode, ViewMode::Both);
    assert!(h.query_by_label_contains("System Nets (").is_some());
}

// ---- the views of the tab from the View menu and the keys 2 / 3, as on a board tab ----

fn press(h: &mut Harness<'static, TracetiumApp>, k: egui::Key, m: egui::Modifiers) {
    for pressed in [true, false] {
        h.event(egui::Event::Key {
            key: k,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: m,
        });
    }
    h.run_steps(4);
}

fn mode(h: &Harness<'static, TracetiumApp>, k: &str) -> ViewMode {
    h.state().assembly_docs[k].view_mode
}

/// Whether the menu item `label` (drawn last, after the tab's own switch) carries the mark.
fn marked(h: &Harness<'static, TracetiumApp>, label: &str) -> bool {
    use egui_kittest::kittest::NodeT;
    let n = h.query_all_by_label(label).last().expect(label);
    let a = n.accesskit_node();
    a.is_selected() == Some(true) || a.toggled() == Some(egui::accesskit::Toggled::True)
}

#[test]
fn keys_2_and_3_show_the_block_view_and_the_3d_view() {
    let (mut h, k) = two_boards("keys23");
    assert_eq!(h.state().focused_assembly().as_deref(), Some(k.as_str()));
    assert_eq!(mode(&h, &k), ViewMode::Both);
    press(&mut h, egui::Key::Num3, egui::Modifiers::NONE);
    assert_eq!(mode(&h, &k), ViewMode::View3d);
    assert!(h.query_by_label(tr_ui::assembly_3d::VIEW_LABEL).is_some());
    // 0 in the 3D view stays the top view: the view is kept
    press(&mut h, egui::Key::Num0, egui::Modifiers::NONE);
    assert_eq!(mode(&h, &k), ViewMode::View3d);
    press(&mut h, egui::Key::Num2, egui::Modifiers::NONE);
    assert_eq!(mode(&h, &k), ViewMode::BlockView);
    assert!(h.query_by_label("Block view canvas").is_some());
    // a held modifier: no key acts
    for m in [
        egui::Modifiers::CTRL,
        egui::Modifiers::SHIFT,
        egui::Modifiers::ALT,
    ] {
        press(&mut h, egui::Key::Num3, m);
        assert_eq!(mode(&h, &k), ViewMode::BlockView, "{m:?}");
    }
    // the hover texts of the switch name the keys
    let hints = [ViewMode::BlockView, ViewMode::View3d].map(|m| m.hint());
    assert!(hints[0].ends_with("(key 2)") && hints[1].ends_with("(key 3)"));
}

#[test]
fn the_view_menu_lists_the_four_views_with_a_mark_at_the_current_one() {
    let (mut h, k) = two_boards("viewmenu");
    let items = ["Tables", "Block View  2", "3D  3", "Both"];
    let modes = [
        ViewMode::Tables,
        ViewMode::BlockView,
        ViewMode::View3d,
        ViewMode::Both,
    ];
    h.get_by_label("View").click();
    h.run_steps(3);
    for (i, m) in items.iter().zip(modes) {
        // Tables and Both: the item of the tab's switch and that of the menu
        let n = h.query_all_by_label(i).count();
        assert_eq!(n, if i.contains("  ") { 1 } else { 2 }, "{i}");
        assert_eq!(marked(&h, i), m == ViewMode::Both, "{i}");
    }
    h.get_by_label("View").click();
    h.run_steps(3);
    for (i, m) in items.iter().zip(modes).rev() {
        h.get_by_label("View").click();
        h.run_steps(3);
        h.query_all_by_label(i).last().unwrap().click();
        h.run_steps(4);
        assert_eq!(mode(&h, &k), m, "{i}");
        assert!(
            h.query_by_label("Block View  2").is_none(),
            "the menu closed"
        );
        h.get_by_label("View").click();
        h.run_steps(3);
        for (j, n) in items.iter().zip(modes) {
            assert_eq!(marked(&h, j), n == m, "{i}: {j}");
        }
        h.get_by_label("View").click();
        h.run_steps(3);
    }
    // the menu and the switch show the same view
    assert_eq!(
        h.state().assembly_docs[&k].view_mode,
        ViewMode::Tables,
        "the last one clicked"
    );
    assert!(h.query_by_label("Block view canvas").is_none());
}

#[test]
fn without_an_assembly_tab_the_view_menu_has_no_assembly_views() {
    let dir = temp("viewmenu-none");
    let prj = tr_io_refeda::sample::write_sample_project(&dir.join("sample")).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = harness(app);
    h.get_by_label("View").click();
    h.run_steps(3);
    assert!(h.query_by_label("2D Layout Mode  2").is_some());
    for i in ["Block View  2", "3D  3"] {
        assert!(h.query_by_label(i).is_none(), "{i}");
    }
}

#[test]
fn a_digit_typed_into_the_designator_field_does_not_switch_the_view() {
    let (mut h, k) = two_boards("keys-field");
    h.get_by_label("MB2").click();
    h.run_steps(3);
    press(&mut h, egui::Key::Enter, egui::Modifiers::NONE);
    assert!(h.state().assembly_docs[&k].rename.is_some());
    for (key, text) in [(egui::Key::Num2, "2"), (egui::Key::Num3, "3")] {
        h.event(egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        h.event(egui::Event::Text(text.into()));
        h.event(egui::Event::Key {
            key,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(4);
        assert_eq!(mode(&h, &k), ViewMode::Both, "{text}");
    }
    let typed = h.state().assembly_docs[&k]
        .rename
        .as_ref()
        .unwrap()
        .text
        .clone();
    assert!(
        typed.ends_with("23"),
        "the digits went into the field: {typed:?}"
    );
    // Esc ends the editor: the keys act again
    press(&mut h, egui::Key::Escape, egui::Modifiers::NONE);
    assert!(h.state().assembly_docs[&k].rename.is_none());
    press(&mut h, egui::Key::Num2, egui::Modifiers::NONE);
    assert_eq!(mode(&h, &k), ViewMode::BlockView);
}

#[test]
fn the_board_tab_still_answers_to_2_and_3_beside_an_assembly() {
    let dir = temp("keys-board");
    let prj = tr_io_refeda::sample::write_sample_project(&dir.join("sample")).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let k = app.new_assembly(&dir, "Sys").unwrap();
    let mut h = harness(app);
    h.run_steps(6);
    assert_eq!(h.state().focused_assembly().as_deref(), Some(k.as_str()));
    h.get_by_label("Demo.PcbDoc tab").click();
    h.run_steps(10);
    assert_eq!(h.state().focused_assembly(), None);
    let in_3d =
        |h: &Harness<'static, TracetiumApp>| h.query_by_label_contains("3D view · ").is_some();
    assert!(!in_3d(&h));
    let canvas = h.get_by_label("Demo.PcbDoc tab").rect().center() + egui::vec2(0.0, 300.0);
    h.hover_at(canvas);
    h.run_steps(2);
    press(&mut h, egui::Key::Num3, egui::Modifiers::NONE);
    assert!(in_3d(&h), "3 = 3D Layout Mode of the board");
    h.hover_at(canvas);
    h.run_steps(2);
    press(&mut h, egui::Key::Num2, egui::Modifiers::NONE);
    assert!(!in_3d(&h), "2 = 2D Layout Mode of the board");
    // the keys went to the board, not to the assembly behind it
    assert_eq!(mode(&h, &k), ViewMode::Both);
    let _ = std::fs::remove_dir_all(&dir);
}
