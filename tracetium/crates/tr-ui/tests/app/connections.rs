//! Q-045 (P-pcb-0800, P-pcb-0046, P-pcb-0121): connection lines and net highlight on the synthetic sample board.
//! The board has three connections to route (GND: R1 pad 1 – the through-hole pad; DP_P and DP_N: the two free
//! pads each). The lines follow edits through the editor's journal (routing a net removes its line, undo brings it
//! back), a drag in progress moves them live, View › Connections hides / shows all, one net or the nets of a
//! component (click, name prompt, list window), and Ctrl+click highlights a net without touching the selection.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_ui::connections::{BoardConnections, Cmd, Painted, Scope};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn harness(tag: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-connections-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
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

/// (net name, lines) of every net with lines.
fn counts(h: &Harness<'static, TracetiumApp>) -> Vec<(String, usize)> {
    let b = &ed(h).board;
    let mut v: Vec<(String, usize)> = bc(h)
        .lines()
        .iter()
        .map(|(n, l)| (b.net_name(Some(*n)).unwrap().to_string(), l.len()))
        .collect();
    v.sort();
    v
}

/// The lines equal a state built from scratch for the board as it is (no drag).
fn assert_fresh(h: &Harness<'static, TracetiumApp>, ctx: &str) {
    let fresh = BoardConnections::new(ed(h));
    assert_eq!(bc(h).lines(), fresh.lines(), "{ctx}");
}

/// Connections the Un-Routed Net check's model counts: pieces − 1 per net.
fn open_pieces(h: &Harness<'static, TracetiumApp>) -> usize {
    let g = tr_geom::model::from_model(&ed(h).board);
    tr_geom::conn::OnlineConn::full(&g)
        .opens()
        .iter()
        .map(|(_, k)| k - 1)
        .sum()
}

fn at(h: &Harness<'static, TracetiumApp>, x: f64, y: f64) -> egui::Pos2 {
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    view.to_screen(p(x, y))
}

fn click(h: &mut Harness<'static, TracetiumApp>, x: f64, y: f64, mods: egui::Modifiers) {
    let pos = at(h, x, y);
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
    h.event(egui::Event::ModifiersChanged(mods));
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: mods,
        });
    }
    h.run();
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run();
}

fn selection(h: &Harness<'static, TracetiumApp>) -> Vec<tr_model::ObjectId> {
    h.state()
        .project
        .as_ref()
        .unwrap()
        .board_selection
        .get(DOC)
        .cloned()
        .unwrap_or_default()
}

fn cmd(show: bool, scope: Scope) -> Cmd {
    Cmd { show, scope }
}

const CTRL: egui::Modifiers = egui::Modifiers::COMMAND;

#[test]
fn sample_board_has_three_lines_and_they_follow_edits_undo_and_redo() {
    let mut h = harness("edits");
    let three = vec![
        ("DP_N".to_string(), 1),
        ("DP_P".to_string(), 1),
        ("GND".to_string(), 1),
    ];
    assert_eq!(counts(&h), three);
    assert_eq!(
        painted(&h),
        Painted {
            drawn: 3,
            off_layer: 0,
            total: 3,
            hidden: 0,
            highlight: 0,
            live_frames: 0
        }
    );
    h.get_by_label("3 unrouted");
    assert_fresh(&h, "start");
    // the GND line joins R1 pad 1 and the through-hole pad
    let gnd = &bc(&h).lines()[&net(&h, "GND")][0];
    let mut ends = [gnd.a, gnd.b];
    ends.sort();
    assert_eq!(ends, [p(300.0, 900.0), p(570.0, 600.0)]);

    // route DP_P: one track from pad P1 to pad P2 – its line goes, through the journal (no rebuild)
    let dp_p = net(&h, "DP_P");
    let (a, b) = {
        let board = &ed(&h).board;
        let mut pads: Vec<Point> = board
            .pads()
            .iter()
            .filter(|x| x.net == Some(dp_p))
            .map(|x| x.position)
            .collect();
        pads.sort();
        (pads[0], pads[1])
    };
    ed_mut(&mut h).add_tracks(
        &[(tr_model::Layer::Copper(0), a, b, mil(10.0), Some(dp_p))],
        "Test Track",
    );
    h.run();
    assert_eq!(
        counts(&h),
        three[..1]
            .iter()
            .chain(&three[2..])
            .cloned()
            .collect::<Vec<_>>()
    );
    assert_eq!(
        bc(&h).rebuilds,
        0,
        "an added track comes through the journal"
    );
    assert_fresh(&h, "DP_P routed");
    h.get_by_label("2 unrouted");
    // undo brings the line back, redo removes it again
    ed_mut(&mut h).undo();
    h.run();
    assert_eq!(counts(&h), three);
    assert_fresh(&h, "undo");
    ed_mut(&mut h).redo();
    h.run();
    assert_eq!(bc(&h).total(), 2);
    assert_fresh(&h, "redo");

    // half a route: a track from P1 that stops short – the line now starts at the track end (KB-0228: the same
    // touch model as the checks)
    ed_mut(&mut h).undo();
    let half = Point::new((a.x + b.x) / 2, a.y);
    ed_mut(&mut h).add_tracks(
        &[(tr_model::Layer::Copper(0), a, half, mil(10.0), Some(dp_p))],
        "Half Track",
    );
    h.run();
    let l = &bc(&h).lines()[&dp_p];
    assert_eq!(l.len(), 1);
    let mut ends = [l[0].a, l[0].b];
    ends.sort();
    assert_eq!(ends, [half, b], "from the track end to the far pad");
    assert_fresh(&h, "half routed");
}

#[test]
fn removing_the_pour_opens_the_pads_it_joined() {
    // KB-0233: copper that is gone no longer connects. Two GND vias dropped on the bottom pour are one piece with
    // it – one line to the nearest of them is all GND needs besides its pad-to-pad line; without the pour each via
    // is a piece of its own and gets its line.
    let mut h = harness("pour");
    let gnd = net(&h, "GND");
    assert_eq!(bc(&h).lines()[&gnd].len(), 1);
    // the sample's stored pour fill reaches no pad: dead copper is a piece for the Un-Routed Net check but
    // nothing to draw a line to
    assert_eq!(open_pieces(&h), bc(&h).total() + 1);
    let poly = ed(&h).board.polygons().iter().next().unwrap().id;
    assert!(
        ed(&h).board.polygon(poly).unwrap().fill.is_some(),
        "the sample pour has a stored fill"
    );
    // (the stored fill is the rectangle 100 … 700 × 100 … 500 mil on the bottom layer)
    for (x, y) in [(450.0, 200.0), (600.0, 400.0)] {
        ed_mut(&mut h).add_via(p(x, y), mil(24.0), mil(12.0), Some(gnd), "Test Via");
    }
    h.run();
    assert_fresh(&h, "vias on the pour");
    assert_eq!(
        bc(&h).lines()[&gnd].len(),
        2,
        "pad – pad, and one line to the pour's piece"
    );
    // KB-0106: with every piece holding a pad or via, the lines are exactly what the check counts
    assert_eq!(open_pieces(&h), bc(&h).total());
    ed_mut(&mut h).delete(&[poly.into()], "Delete");
    h.run();
    assert_fresh(&h, "pour deleted");
    assert_eq!(bc(&h).lines()[&gnd].len(), 3, "each via is open again");
    assert_eq!(open_pieces(&h), bc(&h).total());
    ed_mut(&mut h).undo();
    h.run();
    assert_fresh(&h, "pour back");
    assert_eq!(bc(&h).lines()[&gnd].len(), 2);
}

#[test]
fn view_connections_hides_and_shows_all_a_net_and_the_nets_of_a_component() {
    let mut h = harness("vis");
    assert_eq!(painted(&h).drawn, 3);
    // Hide All (accelerator N, H, A over the board)
    let pos = at(&h, 1000.0, 1000.0);
    h.hover_at(pos);
    h.run();
    for k in [egui::Key::N, egui::Key::H, egui::Key::A] {
        h.key_press(k);
        h.run();
    }
    assert!(
        ed(&h).board.nets().iter().all(|n| n.hide_connections),
        "N, H, A = Hide All: every net's Hide Connections switch is on"
    );
    assert_eq!(
        (painted(&h).drawn, painted(&h).hidden, painted(&h).total),
        (0, 3, 3)
    );
    // KB-0070: hidden lines are never silent – the status bar says how many
    h.get_by_label("3 unrouted (3 hidden)");

    // Show Net: the next click on a pad of DP_P shows that net; the command stays for more clicks
    h.state_mut().connections_command(cmd(true, Scope::Net));
    h.run();
    assert!(h.state().connections_pick().is_some());
    let sel0 = selection(&h);
    click(&mut h, 251.9685, 322.8346, egui::Modifiers::NONE);
    assert_eq!(painted(&h).drawn, 1);
    assert!(bc(&h).visible(net(&h, "DP_P")));
    assert_eq!(selection(&h), sel0, "the pick click does not select");
    assert!(
        h.state().connections_pick().is_some(),
        "the command waits for the next click"
    );
    // a click on free space asks for the name
    click(&mut h, 1000.0, 1000.0, egui::Modifiers::NONE);
    h.get_by_label("Net Name");
    {
        let pr = h
            .state_mut()
            .project
            .as_mut()
            .unwrap()
            .conn_ui
            .prompt
            .as_mut()
            .unwrap();
        pr.text = "no_such_net".into();
    }
    h.get_by_label("OK").click();
    h.run();
    h.get_by_label("No net named no_such_net on this board");
    {
        let pr = h
            .state_mut()
            .project
            .as_mut()
            .unwrap()
            .conn_ui
            .prompt
            .as_mut()
            .unwrap();
        pr.text = "dp_n".into();
    }
    h.get_by_label("OK").click();
    h.run();
    assert!(h.query_by_label("Net Name").is_none(), "the prompt closed");
    assert_eq!(painted(&h).drawn, 2);
    h.get_by_label("3 unrouted (1 hidden)");
    // Esc ends the command
    let pos = at(&h, 1000.0, 1000.0);
    h.hover_at(pos);
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(
        h.state().connections_pick().is_none(),
        "Esc ends the pick command"
    );

    // Show All, then Hide Component Nets of R1 through the prompt's list window (?)
    h.state_mut().connections_command(cmd(true, Scope::All));
    h.run();
    assert_eq!((painted(&h).drawn, painted(&h).hidden), (3, 0));
    h.state_mut()
        .connections_command(cmd(false, Scope::Component));
    h.run();
    click(&mut h, 1000.0, 1000.0, egui::Modifiers::NONE);
    h.get_by_label("Component Designator");
    {
        let pr = h
            .state_mut()
            .project
            .as_mut()
            .unwrap()
            .conn_ui
            .prompt
            .as_mut()
            .unwrap();
        pr.text = "?".into();
    }
    h.get_by_label("OK").click();
    h.run();
    h.get_by_label("Components Placed");
    h.get_by_label("MH1");
    h.get_by_label("R1").click();
    h.run();
    h.get_by_label("OK").click();
    h.run();
    assert!(
        h.query_by_label("Components Placed").is_none(),
        "the list closed"
    );
    // R1 has pads on GND and SIG: the GND line is hidden, SIG had none
    assert!(!bc(&h).visible(net(&h, "GND")) && !bc(&h).visible(net(&h, "SIG")));
    assert_eq!((painted(&h).drawn, painted(&h).hidden), (2, 1));
    // … and shown again by a click on the part
    h.state_mut()
        .connections_command(cmd(true, Scope::Component));
    h.run();
    click(&mut h, 600.0, 600.0, egui::Modifiers::NONE);
    assert_eq!((painted(&h).drawn, painted(&h).hidden), (3, 0));
    assert_fresh(&h, "switches never change the lines");
}

#[test]
fn lines_of_a_dragged_part_follow_the_pointer_and_equal_a_rebuild_after_the_drop() {
    let mut h = harness("drag");
    let (gnd, sig) = (net(&h, "GND"), net(&h, "SIG"));
    assert!(!bc(&h).lines().contains_key(&sig), "SIG is routed");
    let from = at(&h, 600.0, 600.0);
    let to = at(&h, 700.0, 800.0);
    h.hover_at(from);
    h.run();
    h.run_steps(150);
    h.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.step();
    for k in 1..=10 {
        h.event(egui::Event::PointerMoved(
            from + (to - from) * (k as f32 / 10.0),
        ));
        h.step();
    }
    // the button is still down: the model is untouched, the lines already show the part where the pointer is
    let (ids, d) = {
        let (ids, d) = ed(&h).drag_state().expect("a drag is in progress");
        (ids.to_vec(), d)
    };
    assert_eq!(ids.len(), 1);
    assert_ne!(d, Point::ORIGIN);
    assert!(bc(&h).live());
    assert!(painted(&h).live_frames > 0, "{:?}", painted(&h));
    let moved = |q: Point| q + d;
    let l = &bc(&h).lines()[&gnd];
    assert_eq!(l.len(), 1);
    let mut ends = [l[0].a, l[0].b];
    ends.sort();
    let mut want = [p(300.0, 900.0), moved(p(570.0, 600.0))];
    want.sort();
    assert_eq!(ends, want, "the GND line ends on the moved pad");
    // pad 2 left its track: SIG has a line from the moved pad back to the track end
    let l = &bc(&h).lines()[&sig];
    assert_eq!(l.len(), 1);
    let mut ends = [l[0].a, l[0].b];
    ends.sort();
    let mut want = [p(630.0, 600.0), moved(p(630.0, 600.0))];
    want.sort();
    assert_eq!(
        ends, want,
        "a pad pulled off its track gets a line to the track end"
    );
    assert_eq!(painted(&h).drawn, 4);
    // drop
    h.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    assert!(ed(&h).drag_state().is_none());
    assert!(!bc(&h).live());
    assert_eq!(bc(&h).total(), 4);
    assert_eq!(bc(&h).rebuilds, 0);
    assert_fresh(&h, "after the drop");
    // undo: the part is back, SIG is routed again
    ed_mut(&mut h).undo();
    h.run();
    assert_eq!(bc(&h).total(), 3);
    assert_fresh(&h, "after undo");
}

#[test]
fn a_cancelled_drag_puts_the_lines_back() {
    let mut h = harness("cancel");
    let before = bc(&h).lines().clone();
    let from = at(&h, 600.0, 600.0);
    let to = at(&h, 900.0, 300.0);
    h.hover_at(from);
    h.run();
    h.run_steps(150);
    h.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.step();
    for k in 1..=6 {
        h.event(egui::Event::PointerMoved(
            from + (to - from) * (k as f32 / 6.0),
        ));
        h.step();
    }
    assert!(bc(&h).live());
    assert_ne!(*bc(&h).lines(), before);
    h.key_press(egui::Key::Escape);
    h.run();
    h.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    assert!(ed(&h).drag_state().is_none());
    assert_eq!(
        *bc(&h).lines(),
        before,
        "Esc: the lines are where they were"
    );
    assert_fresh(&h, "after Esc");
}

#[test]
fn ctrl_click_highlights_nets_and_leaves_the_selection_alone() {
    let mut h = harness("highlight");
    let (gnd, sig) = (net(&h, "GND"), net(&h, "SIG"));
    // a plain click selects the SIG track
    click(&mut h, 800.0, 600.0, egui::Modifiers::NONE);
    let sel = selection(&h);
    assert_eq!(sel.len(), 1);
    // Ctrl+click on the track: its net is highlighted, the selection stays
    click(&mut h, 800.0, 600.0, CTRL);
    assert_eq!(
        bc(&h).highlight().iter().copied().collect::<Vec<_>>(),
        vec![sig]
    );
    assert_eq!(painted(&h).highlight, 1);
    assert_eq!(
        selection(&h),
        sel,
        "Ctrl+click does not change the selection"
    );
    h.get_by_label("Highlight: SIG");
    // Shift+Ctrl+click on the GND through-hole pad adds GND
    click(&mut h, 300.0, 900.0, CTRL | egui::Modifiers::SHIFT);
    let mut want = vec![gnd, sig];
    want.sort();
    assert_eq!(bc(&h).highlight().iter().copied().collect::<Vec<_>>(), want);
    h.get_by_label("Highlight: GND, SIG");
    // … and once more removes it
    click(&mut h, 300.0, 900.0, CTRL | egui::Modifiers::SHIFT);
    assert_eq!(bc(&h).highlight().len(), 1);
    // Ctrl+click on free space ends the highlight
    click(&mut h, 1000.0, 1000.0, CTRL);
    assert!(bc(&h).highlight().is_empty());
    assert_eq!(painted(&h).highlight, 0);
    assert_eq!(selection(&h), sel);
    assert!(h.query_by_label("Highlight: SIG").is_none());
    // Shift+C ends it too
    click(&mut h, 800.0, 600.0, CTRL);
    assert_eq!(painted(&h).highlight, 1);
    let pos = at(&h, 1000.0, 1000.0);
    h.hover_at(pos);
    h.run();
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::C);
    h.run();
    assert!(bc(&h).highlight().is_empty(), "Shift+C");
    // Shift+click still toggles the selection (the board's toggle key is Shift)
    click(&mut h, 300.0, 900.0, egui::Modifiers::SHIFT);
    assert_eq!(selection(&h).len(), 2);
}
