//! Q-123 (Q-093 leftovers, P-pcb-0801, KB-0070): the Connection Color of a net in Edit Net (one undo step, saved in
//! the net's record, Default = the system colour); View Configuration's connection-line options are one set for
//! every board and kept across sessions (`connections.json`); the plane copper follows a drag in progress (the
//! anti-pads of dragged vias move with them, so a plane split or joined by the drag changes the lines at once).
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_ui::connections::{BoardConnections, ConnPrefs};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn dir(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "tr-ui-q123-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ))
}

fn harness_with(prj: &std::path::Path, app: TracetiumApp) -> Harness<'static, TracetiumApp> {
    let mut app = app;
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
    (harness_with(&prj, TracetiumApp::new()), prj)
}

fn ed<'a>(h: &'a Harness<'static, TracetiumApp>) -> &'a tr_edit::BoardEditor {
    &h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .ed
}

fn net(h: &Harness<'static, TracetiumApp>, name: &str) -> tr_model::NetId {
    ed(h).board.net_by_name(name).unwrap().id
}

fn system(h: &Harness<'static, TracetiumApp>) -> egui::Color32 {
    h.state().project.as_ref().unwrap().layers[DOC]
        .line_look()
        .system
}

#[test]
fn edit_net_sets_the_connection_color_as_one_undo_step_and_it_is_saved() {
    let (mut h, prj) = harness("color");
    let dp = net(&h, "DP_P");
    let gnd = net(&h, "GND");
    let sys = system(&h);
    // KB-0070: change net colour of one net → its lines red, the other nets keep theirs
    assert!(h.state_mut().open_edit_net(DOC, dp));
    h.run();
    h.get_by_label("Connection Color");
    let before = ed(&h).board.net(dp).unwrap().color;
    {
        let w = h.state_mut().edit_net.as_mut().unwrap();
        assert_eq!(w.color, before, "the window starts with the net's colour");
        w.color = Some(0x0000ff);
    }
    let undo0 = ed(&h).undo_depth();
    assert!(h.state_mut().edit_net_ok());
    h.run();
    assert_eq!(ed(&h).undo_depth(), undo0 + 1, "one undo step");
    assert_eq!(
        tr_ui::connections::line_color(&ed(&h).board, dp, sys),
        egui::Color32::from_rgb(255, 0, 0)
    );
    assert_eq!(
        tr_ui::connections::line_color(&ed(&h).board, gnd, sys),
        ed(&h)
            .board
            .net(gnd)
            .unwrap()
            .color
            .map_or(sys, tr_ui::connections::refeda_color)
    );
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.starts_with("Edit Net DP_P: ") && m.ends_with("Connection Color #FF0000")),
        "{:?}",
        h.state().messages
    );
    // undo / redo
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .undo();
    assert_eq!(ed(&h).board.net(dp).unwrap().color, before);
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .redo();
    assert_eq!(ed(&h).board.net(dp).unwrap().color, Some(0x0000ff));
    // typed in the window: #RRGGBB in the text field next to the colour button, OK
    assert!(h.state_mut().open_edit_net(DOC, dp));
    h.run();
    h.get_by_label("#FF0000");
    h.query_all_by_role(egui::accesskit::Role::TextInput)
        .next()
        .expect("the colour field")
        .click();
    h.run();
    h.query_all_by_role(egui::accesskit::Role::TextInput)
        .next()
        .expect("the colour field")
        .type_text("#00ff00");
    h.run();
    assert_eq!(
        h.state().edit_net.as_ref().unwrap().color,
        Some(0x00ff00),
        "green (0x00BBGGRR)"
    );
    h.get_by_label("OK").click();
    h.run();
    assert!(h.state().edit_net.is_none());
    assert_eq!(ed(&h).board.net(dp).unwrap().color, Some(0x00ff00));
    // Default: no colour of its own
    assert!(h.state_mut().open_edit_net(DOC, gnd));
    h.run();
    h.state_mut().edit_net.as_mut().unwrap().color = Some(0x123456);
    assert!(h.state_mut().edit_net_ok());
    assert!(h.state_mut().open_edit_net(DOC, gnd));
    h.run();
    h.get_by_label("Default").click();
    h.run();
    assert_eq!(
        h.state().edit_net.as_ref().unwrap().color,
        None,
        "the Default button"
    );
    assert!(h.state_mut().edit_net_ok());
    assert!(h.state_mut().open_edit_net(DOC, gnd));
    h.run();
    assert!(!h.state_mut().edit_net_ok(), "no change: no undo step");
    assert_eq!(ed(&h).board.net(gnd).unwrap().color, None);
    assert_eq!(tr_ui::connections::line_color(&ed(&h).board, gnd, sys), sys);
    // saved in the net's record (COLOR) and read back
    let msg = h
        .state_mut()
        .project
        .as_mut()
        .unwrap()
        .save_board(DOC)
        .unwrap();
    assert!(msg.starts_with("Saved"), "{msg}");
    drop(h);
    let mut h = harness_with(&prj, TracetiumApp::new());
    assert_eq!(ed(&h).board.net(dp).unwrap().color, Some(0x00ff00));
    // R-Q-123 (review S1-1): the SAVED colour of DP_P set back to Default through the window, saved, reopened – stays
    // Default (the record lost its COLOR key; before, the old colour came back)
    assert!(h.state_mut().open_edit_net(DOC, dp));
    h.run();
    // a typed #RRGGBB left in the field (set directly: this window is not the first text field of the tree)
    h.state_mut().edit_net.as_mut().unwrap().hex = "#0000ff".into();
    h.run();
    h.get_by_label("Default").click();
    h.run();
    assert_eq!(h.state().edit_net.as_ref().unwrap().color, None);
    assert!(
        h.state().edit_net.as_ref().unwrap().hex.is_empty(),
        "review S3-1: no stale #RRGGBB beside Default"
    );
    h.get_by_label("OK").click();
    h.run();
    assert_eq!(ed(&h).board.net(dp).unwrap().color, None);
    let msg = h
        .state_mut()
        .project
        .as_mut()
        .unwrap()
        .save_board(DOC)
        .unwrap();
    assert!(msg.starts_with("Saved"), "{msg}");
    drop(h);
    let h = harness_with(&prj, TracetiumApp::new());
    assert_eq!(ed(&h).board.net(dp).unwrap().color, None, "Default saved");
}

#[test]
fn hex_text_and_parsing() {
    use tr_ui::connections::{hex_text, parse_hex};
    assert_eq!(parse_hex("#FF8000"), Some([255, 128, 0]));
    assert_eq!(parse_hex(" ff8000 "), Some([255, 128, 0]));
    assert_eq!(parse_hex("#FF80"), None);
    assert_eq!(parse_hex("#GG0000"), None);
    assert_eq!(hex_text([1, 2, 255]), "#0102FF");
    assert_eq!(
        tr_ui::editnet::to_refeda(egui::Color32::from_rgb(1, 2, 3)),
        0x030201
    );
    assert_eq!(tr_ui::editnet::color_text(Some(0x030201)), "#010203");
    assert_eq!(tr_ui::editnet::color_text(None), "Default");
}

#[test]
fn view_configuration_options_apply_to_every_board_and_are_kept_across_sessions() {
    let cfg = dir("cfg");
    let _ = std::fs::remove_dir_all(&cfg);
    let prj = tr_io_refeda::sample::write_sample_project(&dir("prefs")).unwrap();
    let mut app = TracetiumApp::new();
    app.config_dir = Some(cfg.clone());
    assert!(!app.restore_conn_prefs(), "no file yet");
    let mut h = harness_with(&prj, app);
    assert_eq!(system(&h), tr_render::palette::PCB_CONNECTION);
    // typed into View Configuration: #FF0000, Enter; the option box
    let pos = {
        let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
        view.to_screen(Point::new(mil(1000.0), mil(1000.0)))
    };
    h.hover_at(pos);
    h.run();
    h.key_press(egui::Key::L);
    h.run();
    h.get_by_label("View Configuration tab");
    // Q-234: the #RRGGBB fields are in the closed section Colours by Value
    h.get_by_label("Colours by Value (#RRGGBB)").click();
    h.run();
    h.query_all_by_role(egui::accesskit::Role::TextInput)
        .next()
        .expect("the colour field")
        .click();
    h.run();
    h.query_all_by_role(egui::accesskit::Role::TextInput)
        .next()
        .expect("the colour field")
        .type_text("#ff0000");
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
    assert_eq!(system(&h), egui::Color32::from_rgb(255, 0, 0));
    h.get_by_label("#FF0000");
    h.get_by_label("All Connections in Single Layer Mode")
        .click();
    h.run();
    h.run();
    let want = ConnPrefs {
        all_connections_single: true,
        connection_color: Some([255, 0, 0]),
    };
    assert_eq!(h.state().conn_prefs, want);
    assert_eq!(
        h.state().project.as_ref().unwrap().conn_defaults,
        want,
        "boards opened later start with them"
    );
    // stored in the config folder
    assert_eq!(ConnPrefs::load(&cfg), Some(want));
    assert!(cfg.join(tr_ui::connections::CONN_PREFS_FILE).exists());
    drop(h);
    // the next session
    let mut app = TracetiumApp::new();
    app.config_dir = Some(cfg.clone());
    assert!(app.restore_conn_prefs());
    let h = harness_with(&prj, app);
    let st = &h.state().project.as_ref().unwrap().layers[DOC];
    assert!(st.all_connections_single);
    assert_eq!(st.line_look().system, egui::Color32::from_rgb(255, 0, 0));
    // without persist (tests, other ui-scripts) nothing is read
    let mut app = TracetiumApp::new();
    app.config_dir = Some(cfg.clone());
    let h = harness_with(&prj, app);
    assert_eq!(
        h.state().project.as_ref().unwrap().layers[DOC].conn(),
        ConnPrefs::default()
    );
    // a broken file keeps the defaults
    std::fs::write(cfg.join(tr_ui::connections::CONN_PREFS_FILE), "{broken").unwrap();
    let mut app = TracetiumApp::new();
    app.config_dir = Some(cfg.clone());
    assert!(!app.restore_conn_prefs());
    assert_eq!(app.conn_prefs, ConnPrefs::default());
}

#[test]
fn set_conn_prefs_reaches_every_open_board() {
    let (mut h, _) = harness("every");
    let c = ConnPrefs {
        all_connections_single: true,
        connection_color: Some([1, 2, 3]),
    };
    h.state_mut().set_conn_prefs(c);
    let p = h.state().project.as_ref().unwrap();
    assert!(p.layers.values().all(|st| st.conn() == c));
    assert_eq!(p.conn_defaults, c);
}

/// 4 layers, 20 × 20 mm, copper 1 = GND plane.
fn plane_board() -> tr_model::Board {
    use tr_model::{CopperKind, Rect, StackEntry};
    let mm = tr_model::units::mm(1.0);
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
fn a_drag_opening_a_ring_of_anti_pads_joins_the_plane_while_the_button_is_down() {
    let mm = tr_model::units::mm;
    let pt = |x: f64, y: f64| Point::new(mm(x), mm(y));
    let mut ed = tr_edit::BoardEditor::new(plane_board());
    let gnd = ed.board.net_by_name("GND").unwrap().id;
    let sig = ed.board.net_by_name("SIG").unwrap().id;
    // a ring of 16 SIG vias (radius 2 mm, 0.785 mm apart) whose anti-pads overlap: the plane copper inside is an
    // island; a GND via inside and one outside – GND is in two pieces: one line
    let mut ring = Vec::new();
    for i in 0..16 {
        let a = i as f64 / 16.0 * std::f64::consts::TAU;
        ed.add_via(
            pt(10.0 + 2.0 * a.cos(), 10.0 + 2.0 * a.sin()),
            mm(0.6),
            mm(0.3),
            Some(sig),
            "Via",
        );
        ring.push(ed.board.vias().iter().last().unwrap().id);
    }
    ed.add_via(pt(10.0, 10.0), mm(0.6), mm(0.3), Some(gnd), "Via");
    ed.add_via(pt(17.0, 17.0), mm(0.6), mm(0.3), Some(gnd), "Via");
    let mut bc = BoardConnections::new(&ed);
    assert_eq!(bc.lines().get(&gnd).map(Vec::len), Some(1), "island");
    // drag two neighbouring ring vias 3 mm outwards: the ring opens while the button is down
    let ids: Vec<tr_model::ObjectId> = ring[..2].iter().map(|v| (*v).into()).collect();
    ed.drag_begin(&ids, "Move");
    ed.drag_to(pt(3.0, 0.5));
    let t = std::time::Instant::now();
    assert!(bc.poll(&ed));
    let step = t.elapsed();
    assert_eq!(bc.plane_live, 1, "the plane copper followed the drag");
    assert!(bc.lines().get(&gnd).is_none(), "joined: no GND line");
    // the same as the board with the vias really there
    let mut moved = tr_edit::BoardEditor::new(ed.board.clone());
    moved.move_by(&ids, pt(3.0, 0.5), "Move");
    assert_eq!(bc.lines(), BoardConnections::new(&moved).lines());
    // Esc (cancel): back to the island
    ed.drag_cancel();
    bc.poll(&ed);
    assert_eq!(bc.lines().get(&gnd).map(Vec::len), Some(1));
    assert_eq!(bc.lines(), BoardConnections::new(&ed).lines());
    // again, and dropped: the journal takes the move; equal to a fresh build
    ed.drag_begin(&ids, "Move");
    ed.drag_to(pt(3.0, 0.5));
    bc.poll(&ed);
    ed.drag_end();
    bc.poll(&ed);
    assert!(bc.lines().get(&gnd).is_none());
    assert_eq!(bc.lines(), BoardConnections::new(&ed).lines());
    assert_eq!(bc.rebuilds, 0, "no rebuild");
    eprintln!("Q-123 plane live step: {:.2} ms", step.as_secs_f64() * 1e3);
}
