//! Q-093 (P-pcb-0800, P-pcb-0799, Q-045 §9 leftovers): the Hide Connections switch of a net is one undo step and is
//! saved with the board; right-click › Net Actions / Component Actions › Show Nets / Hide Nets; the N menu at the
//! pointer; the colour of the lines (the net's own, else the Connection Lines system colour); single-layer mode
//! draws only the lines with an end on the active layer unless View Configuration › All Connections in Single
//! Layer Mode is on; boards with plane layers follow edits through the plane cache instead of rebuilding.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::collections::BTreeSet;
use tr_model::units::{mil, Point};
use tr_ui::connections::{BoardConnections, Cmd, LineLook, Painted, Scope};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn dir(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "tr-ui-q093-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ))
}

fn harness_at(prj: &std::path::Path) -> Harness<'static, TracetiumApp> {
    let mut app = TracetiumApp::new();
    app.open_project(prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let prj = tr_io_refeda::sample::write_sample_project(&dir(tag)).unwrap();
    (harness_at(&prj), prj)
}

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn ed<'a>(h: &'a Harness<'static, TracetiumApp>) -> &'a tr_edit::BoardEditor {
    &h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .ed
}

fn ed_mut<'a>(h: &'a mut Harness<'static, TracetiumApp>) -> &'a mut tr_edit::BoardEditor {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
}

fn bc<'a>(h: &'a Harness<'static, TracetiumApp>) -> &'a BoardConnections {
    h.state().connections(DOC).expect("the board was painted")
}

fn painted(h: &Harness<'static, TracetiumApp>) -> Painted {
    tr_ui::connections::painted(&h.ctx, DOC).expect("painted")
}

fn net(h: &Harness<'static, TracetiumApp>, name: &str) -> tr_model::NetId {
    ed(h).board.net_by_name(name).unwrap().id
}

fn hidden_names(h: &Harness<'static, TracetiumApp>) -> Vec<String> {
    let b = &ed(h).board;
    let mut v: Vec<String> = b
        .nets()
        .iter()
        .filter(|n| n.hide_connections)
        .map(|n| n.name.clone())
        .collect();
    v.sort();
    v
}

fn at(h: &Harness<'static, TracetiumApp>, x: f64, y: f64) -> egui::Pos2 {
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    view.to_screen(p(x, y))
}

fn press(h: &mut Harness<'static, TracetiumApp>, x: f64, y: f64, button: egui::PointerButton) {
    let pos = at(h, x, y);
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
}

fn hover_board(h: &mut Harness<'static, TracetiumApp>) {
    let pos = at(h, 1000.0, 1000.0);
    h.hover_at(pos);
    h.run();
}

fn keys(h: &mut Harness<'static, TracetiumApp>, ks: &[egui::Key]) {
    for k in ks {
        h.key_press(*k);
        h.run();
    }
}

#[test]
fn a_switch_is_one_undo_step_marks_the_board_modified_and_is_saved_with_it() {
    let (mut h, prj) = harness("save");
    assert!(!ed(&h).is_dirty());
    assert!(hidden_names(&h).is_empty());
    // Hide Net DP_P by a click on its pad
    h.state_mut().connections_command(Cmd {
        show: false,
        scope: Scope::Net,
    });
    h.run();
    press(&mut h, 251.9685, 322.8346, egui::PointerButton::Primary);
    assert_eq!(hidden_names(&h), ["DP_P"]);
    assert_eq!(painted(&h).drawn, 2);
    assert!(ed(&h).is_dirty(), "the switch is part of the board");
    assert_eq!(ed(&h).undo_label(), Some("Hide Connections"));
    // the same click again changes nothing: no second undo step
    let depth = ed(&h).undo_depth();
    press(&mut h, 251.9685, 322.8346, egui::PointerButton::Primary);
    assert_eq!(ed(&h).undo_depth(), depth);
    // undo / redo
    ed_mut(&mut h).undo();
    h.run();
    assert!(hidden_names(&h).is_empty());
    assert_eq!(painted(&h).drawn, 3);
    ed_mut(&mut h).redo();
    h.run();
    assert_eq!(hidden_names(&h), ["DP_P"]);
    assert_eq!(painted(&h).drawn, 2);
    assert_eq!(
        bc(&h).rebuilds,
        2,
        "undo / redo of a snapshot step rebuild; the edit itself did not"
    );
    // save, reopen: the net is still hidden
    let msg = h
        .state_mut()
        .project
        .as_mut()
        .unwrap()
        .save_board(DOC)
        .unwrap();
    assert!(msg.starts_with("Saved"), "{msg}");
    assert!(!ed(&h).is_dirty());
    drop(h);
    let mut h = harness_at(&prj);
    h.run();
    assert_eq!(hidden_names(&h), ["DP_P"]);
    assert_eq!(
        (painted(&h).drawn, painted(&h).hidden, painted(&h).total),
        (2, 1, 3)
    );
    h.get_by_label("3 unrouted (1 hidden)");
    // Show All brings it back (one step) and that is saved too
    h.state_mut().connections_command(Cmd {
        show: true,
        scope: Scope::All,
    });
    h.run();
    assert!(hidden_names(&h).is_empty());
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .save_board(DOC)
        .unwrap();
    drop(h);
    let h = harness_at(&prj);
    assert!(hidden_names(&h).is_empty());
}

#[test]
fn right_click_net_actions_and_component_actions_show_and_hide_the_nets_of_the_selection() {
    let (mut h, _) = harness("rclick");
    // select the DP_P pad (plain click), right-click › Net Actions › Hide Nets
    press(&mut h, 251.9685, 322.8346, egui::PointerButton::Primary);
    let sel = h.state().project.as_ref().unwrap().board_selection[DOC].clone();
    assert_eq!(sel.len(), 1, "the pad is selected");
    press(&mut h, 251.9685, 322.8346, egui::PointerButton::Secondary);
    h.get_by_label("Net Actions ⏵").click();
    h.run();
    h.get_by_label("Hide Nets").click();
    h.run();
    assert_eq!(hidden_names(&h), ["DP_P"]);
    assert_eq!(painted(&h).hidden, 1);
    assert!(
        h.query_by_label("Net Actions ⏵").is_none(),
        "the menu closed"
    );
    // … and Show Nets again
    press(&mut h, 251.9685, 322.8346, egui::PointerButton::Secondary);
    h.get_by_label("Net Actions ⏵").click();
    h.run();
    h.get_by_label("Show Nets").click();
    h.run();
    assert!(hidden_names(&h).is_empty());
    // select R1 (a click on the part body), right-click › Component Actions › Hide Nets: GND and SIG
    press(&mut h, 600.0, 600.0, egui::PointerButton::Primary);
    let sel = h.state().project.as_ref().unwrap().board_selection[DOC].clone();
    assert!(
        sel.iter()
            .any(|id| ed(&h).board.kind_of(*id) == Some(tr_model::ObjKind::Component)),
        "{sel:?}"
    );
    press(&mut h, 600.0, 600.0, egui::PointerButton::Secondary);
    h.get_by_label("Component Actions ⏵").click();
    h.run();
    h.get_by_label("Hide Nets").click();
    h.run();
    assert_eq!(hidden_names(&h), ["GND", "SIG"]);
    assert_eq!((painted(&h).drawn, painted(&h).hidden), (2, 1));
    assert_eq!(ed(&h).undo_label(), Some("Hide Connections"));
    // the Messages line names the nets
    assert!(h
        .state()
        .messages
        .iter()
        .any(|m| m.contains("nets of the selected components") && m.contains("GND")));
}

#[test]
fn n_opens_the_connections_menu_at_the_pointer_and_the_keys_still_finish_the_command() {
    let (mut h, _) = harness("nmenu");
    hover_board(&mut h);
    keys(&mut h, &[egui::Key::N]);
    h.get_by_label("Connections");
    h.get_by_label("Hide All  (A)");
    // H, A from the keyboard: Hide All, the menu closes
    keys(&mut h, &[egui::Key::H, egui::Key::A]);
    assert!(
        h.query_by_label("Hide All  (A)").is_none(),
        "the menu closed"
    );
    assert_eq!(hidden_names(&h).len(), 4);
    assert_eq!(painted(&h).drawn, 0);
    // N, then a pick with the mouse: Show All
    hover_board(&mut h);
    keys(&mut h, &[egui::Key::N]);
    h.get_by_label("Show All  (A)").click();
    h.run();
    assert!(hidden_names(&h).is_empty());
    assert!(
        h.query_by_label("Show All  (A)").is_none(),
        "the menu closed"
    );
    // the menu stays open past the accelerator time-out (3 s) and Esc closes it without a command
    hover_board(&mut h);
    keys(&mut h, &[egui::Key::N]);
    h.run_steps(800);
    h.get_by_label("Hide All  (A)");
    keys(&mut h, &[egui::Key::Escape]);
    assert!(h.query_by_label("Hide All  (A)").is_none());
    assert!(hidden_names(&h).is_empty(), "Esc runs nothing");
    // after Esc a plain H, A is no accelerator of Connections any more
    keys(&mut h, &[egui::Key::H, egui::Key::A]);
    assert!(hidden_names(&h).is_empty());
}

#[test]
fn lines_take_the_net_colour_else_the_system_colour() {
    let (mut h, _) = harness("colour");
    let (dp, gnd) = (net(&h, "DP_P"), net(&h, "GND"));
    let sys = egui::Color32::from_rgb(1, 2, 3);
    ed_mut(&mut h).edit_with("Colour", |b| {
        b.net_mut(dp).unwrap().color = Some(0x0000ff); // RefEDA 0x00BBGGRR: red
    });
    h.run();
    let b = &ed(&h).board;
    assert_eq!(
        tr_ui::connections::line_color(b, dp, sys),
        egui::Color32::from_rgb(255, 0, 0)
    );
    assert_eq!(tr_ui::connections::line_color(b, gnd, sys), sys);
    // View Configuration › Connection Lines sets the system colour of the layer state
    let mut st = tr_ui::project::LayerState::default();
    assert_eq!(st.line_look(), LineLook::default());
    st.connection_color = Some([1, 2, 3]);
    assert_eq!(st.line_look().system, sys);
}

#[test]
fn single_layer_mode_draws_only_lines_with_an_end_on_the_active_layer() {
    let (mut h, _) = harness("single");
    let n = ed(&h).board.copper_count();
    assert_eq!(painted(&h).drawn, 3);
    // which lines touch which copper layer, from the model: a pad on one layer or a multi-layer pad
    let on = |h: &Harness<'static, TracetiumApp>, layer: u8| -> usize {
        bc(h)
            .visible_lines()
            .filter(|l| bc(h).touches_layer(l, layer))
            .count()
    };
    let (top, bottom) = (on(&h, 0), on(&h, n - 1));
    assert!(top > 0, "the sample has lines on the top layer");
    {
        let st = h
            .state_mut()
            .project
            .as_mut()
            .unwrap()
            .layers
            .get_mut(DOC)
            .unwrap();
        st.single = true;
        st.current = Some(tr_model::Layer::Copper(n - 1));
    }
    h.run();
    h.run();
    assert_eq!(
        (painted(&h).drawn, painted(&h).off_layer),
        (bottom, 3 - bottom),
        "bottom layer active"
    );
    {
        let st = h
            .state_mut()
            .project
            .as_mut()
            .unwrap()
            .layers
            .get_mut(DOC)
            .unwrap();
        st.current = Some(tr_model::Layer::Copper(0));
    }
    h.run();
    assert_eq!((painted(&h).drawn, painted(&h).off_layer), (top, 3 - top));
    // a non-copper active layer: no line
    {
        let st = h
            .state_mut()
            .project
            .as_mut()
            .unwrap()
            .layers
            .get_mut(DOC)
            .unwrap();
        st.current = Some(tr_model::Layer::Overlay(tr_model::Side::Top));
    }
    h.run();
    assert_eq!((painted(&h).drawn, painted(&h).off_layer), (0, 3));
    // All Connections in Single Layer Mode keeps every line; the count in the status bar never changes
    {
        let st = h
            .state_mut()
            .project
            .as_mut()
            .unwrap()
            .layers
            .get_mut(DOC)
            .unwrap();
        st.all_connections_single = true;
    }
    h.run();
    assert_eq!((painted(&h).drawn, painted(&h).off_layer), (3, 0));
    h.get_by_label("3 unrouted");
}

#[test]
fn view_configuration_has_the_single_layer_option_and_the_system_colour() {
    let (mut h, _) = harness("viewcfg");
    hover_board(&mut h);
    keys(&mut h, &[egui::Key::L]);
    h.get_by_label("View Configuration tab");
    h.get_by_label("All Connections in Single Layer Mode")
        .click();
    h.run();
    assert!(
        h.state().project.as_ref().unwrap().layers[DOC].all_connections_single,
        "the box sets the option"
    );
    h.get_by_label("Connection Lines");
}

/// 4 layers, 20 × 20 mm, copper 1 = GND plane (as tr-geom's plane tests build it).
fn plane_board() -> tr_model::Board {
    use tr_model::{CopperKind, Rect, StackEntry};
    let mm = tr_model::units::UNITS_PER_MIL * 1000 / 254 * 10;
    let mut b = tr_model::Board::builder(4, 16 * mm / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(20 * mm, 20 * mm)));
    b.net("GND");
    b.net("SIG");
    let mut st = b.board().stackup().clone();
    for e in st.entries.iter_mut() {
        if let StackEntry::Copper {
            index,
            kind,
            plane_net,
            ..
        } = e
        {
            if *index == 1 {
                *kind = CopperKind::Plane;
                *plane_net = Some("GND".to_string());
            }
        }
    }
    b.stackup(st);
    b.build()
}

#[test]
fn a_board_with_a_plane_follows_edits_through_the_plane_cache() {
    let mm = |v: f64| (v * tr_model::units::UNITS_PER_MIL as f64 * 1000.0 / 25.4) as i64;
    let pt = |x: f64, y: f64| Point::new(mm(x), mm(y));
    let mut ed = tr_edit::BoardEditor::new(plane_board());
    let gnd = ed.board.net_by_name("GND").unwrap().id;
    let sig = ed.board.net_by_name("SIG").unwrap().id;
    let mut bc = BoardConnections::new(&ed);
    let fresh = |ed: &tr_edit::BoardEditor| BoardConnections::new(ed).lines().clone();
    // two GND vias far apart: the plane joins them – no line
    ed.add_via(pt(3.0, 3.0), mm(0.6), mm(0.3), Some(gnd), "Via");
    ed.add_via(pt(17.0, 17.0), mm(0.6), mm(0.3), Some(gnd), "Via");
    bc.poll(&ed);
    assert!(bc.lines().is_empty(), "{:?}", bc.lines());
    assert_eq!(bc.lines(), &fresh(&ed));
    // a GND track on the top layer that touches nothing: one line to the plane's piece
    ed.add_tracks(
        &[(
            tr_model::Layer::Copper(0),
            pt(8.0, 10.0),
            pt(10.0, 10.0),
            mm(0.25),
            Some(gnd),
        )],
        "Track",
    );
    bc.poll(&ed);
    assert_eq!(bc.lines().get(&gnd).map(Vec::len), Some(1));
    assert_eq!(bc.lines(), &fresh(&ed));
    // a GND via under its end joins it through the plane: the line goes
    ed.add_via(pt(10.0, 10.0), mm(0.6), mm(0.3), Some(gnd), "Via");
    bc.poll(&ed);
    assert!(bc.lines().is_empty(), "{:?}", bc.lines());
    assert_eq!(bc.lines(), &fresh(&ed));
    // SIG vias cut anti-pads into the plane; moving a GND via keeps it on the plane
    for x in [5.0, 6.0, 7.0] {
        ed.add_via(pt(x, 15.0), mm(0.6), mm(0.3), Some(sig), "Via");
    }
    let v = ed.board.vias().iter().next().unwrap().id;
    ed.move_by(&[v.into()], pt(1.0, 1.0), "Move");
    bc.poll(&ed);
    assert_eq!(bc.lines(), &fresh(&ed));
    assert_eq!(bc.rebuilds, 0, "every edit came through the journal");
    assert!(bc.plane_updates >= 4, "{}", bc.plane_updates);
    // a Hide Connections switch is no plane input: still no rebuild
    bc.set_nets(&mut ed, &BTreeSet::from([gnd]), false);
    assert_eq!(bc.rebuilds, 0);
    assert!(!bc.visible(gnd));
    // a stack-up edit (the plane's net) rebuilds – the plane cache cannot follow it
    let mut st = ed.board.stackup().clone();
    for e in st.entries.iter_mut() {
        if let tr_model::StackEntry::Copper { plane_net, .. } = e {
            if plane_net.is_some() {
                *plane_net = Some("SIG".to_string());
            }
        }
    }
    ed.edit_with("Stack", |b| {
        b.stackup(st);
    });
    bc.poll(&ed);
    assert_eq!(bc.rebuilds, 1);
    assert_eq!(bc.lines(), &fresh(&ed));
}
