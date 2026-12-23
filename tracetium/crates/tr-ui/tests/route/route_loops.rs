//! Q-051 spec §3: automatic loop removal of Interactive Routing. An old SIG route with a detour lies on the sample
//! board; a new route from a point on its first track to a point on its last track takes the old copper between the
//! two points out – in the SAME undo step as the click, the two joined tracks are cut. Shift+D switches it off; a
//! branch on the old route keeps it; a route placed with two clicks is its own new path.
use egui_kittest::Harness;
use tr_model::units::{from_refeda, mm, to_refeda, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn g(v: i64) -> i64 {
    from_refeda(to_refeda(v))
}

fn pt(x: f64, y: f64) -> Point {
    Point::new(g(mm(x)), g(mm(y)))
}

fn harness(tag: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!("tr-ui-route-loops-{tag}-{}", std::process::id()));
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

fn click(h: &mut Harness<'static, TracetiumApp>, x: f64, y: f64) {
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let at = view.to_screen(Point::new(mm(x), mm(y)));
    h.hover_at(at);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
}

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn depth(h: &Harness<'static, TracetiumApp>) -> usize {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .ed
        .undo_depth()
}

fn add_run(h: &mut Harness<'static, TracetiumApp>, pts: &[(f64, f64)]) -> Vec<tr_model::TrackId> {
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.board_editor(DOC).unwrap();
    let sig = ed.board.net_by_name("SIG").map(|n| n.id);
    let segs: Vec<_> = pts
        .windows(2)
        .map(|s| {
            (
                tr_model::Layer::Copper(0),
                pt(s[0].0, s[0].1),
                pt(s[1].0, s[1].1),
                g(mm(0.254)),
                sig,
            )
        })
        .collect();
    ed.add_tracks(&segs, "Place Track")
}

const OLD: [(f64, f64); 6] = [
    (27.0, 28.0),
    (29.0, 28.0),
    (31.0, 26.0),
    (34.0, 26.0),
    (36.0, 28.0),
    (38.0, 28.0),
];

/// SIG tracks in the test area as sorted (start, end) pairs with x ascending inside a pair.
fn sig_runs(b: &tr_model::Board) -> Vec<((i64, i64), (i64, i64))> {
    let sig = b.net_by_name("SIG").map(|n| n.id);
    let mut v: Vec<_> = b
        .tracks()
        .iter()
        .filter(|t| t.net == sig && t.start.x.min(t.end.x) >= g(mm(26.9)))
        .map(|t| {
            let (a, e) = ((t.start.x, t.start.y), (t.end.x, t.end.y));
            if a <= e {
                (a, e)
            } else {
                (e, a)
            }
        })
        .collect();
    v.sort();
    v
}

fn start_routing(h: &mut Harness<'static, TracetiumApp>) {
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    h.hover_at(view.to_screen(Point::new(mm(28.0), mm(28.0))));
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::W);
    h.run();
    h.run();
}

fn leave(h: &mut Harness<'static, TracetiumApp>) {
    h.key_press(egui::Key::Escape);
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
}

fn drc(h: &mut Harness<'static, TracetiumApp>) -> String {
    h.state_mut().design_rule_check(DOC);
    h.state().messages[0]
        .split(" (")
        .next()
        .unwrap()
        .to_string()
}

#[test]
fn a_re_route_takes_the_old_copper_between_its_ends_out_in_the_same_undo_step() {
    let mut h = harness("remove");
    let old = add_run(&mut h, &OLD);
    h.run();
    let before = board(&h);
    let d0 = depth(&h);
    // (the old route ends in nothing on both sides: with Remove Net Antennas the cut-off ends would go too – the
    // two-click test below shows that; here the sub-option is off)
    h.state_mut().board_defaults.routing.keep_antennas = true;
    start_routing(&mut h);
    click(&mut h, 28.0, 28.0);
    {
        let rs = h.state().route.as_ref().unwrap();
        let (_, _, n) = rs.start.expect("route started on the old track");
        assert_eq!(before.net_name(n), Some("SIG"));
    }
    click(&mut h, 37.0, 28.0);
    let after = board(&h);
    assert_eq!(
        depth(&h),
        d0 + 1,
        "the click and the removal are one undo step"
    );
    // the three middle tracks are gone, the first and the last are cut at the route's ends
    for t in &old {
        assert!(after.track(*t).is_none(), "old track {t:?} was replaced");
    }
    let y = mm(28.0);
    let near = |a: i64, b: i64| (a - b).abs() <= 300;
    let runs = sig_runs(&after);
    assert_eq!(runs.len(), 3, "{runs:?}");
    assert!(
        near(runs[0].0 .0, mm(27.0)) && near(runs[0].1 .0, mm(28.0)),
        "{runs:?}"
    );
    assert!(
        near(runs[1].0 .0, mm(28.0)) && near(runs[1].1 .0, mm(37.0)),
        "{runs:?}"
    );
    assert!(
        near(runs[2].0 .0, mm(37.0)) && near(runs[2].1 .0, mm(38.0)),
        "{runs:?}"
    );
    assert!(
        runs.iter().all(|r| near(r.0 .1, y) && near(r.1 .1, y)),
        "{runs:?}"
    );
    assert!(
        h.state().messages.iter().any(|m| m
            == "Interactive Routing: loop removed – 10.657 mm of the old route (5 track(s); Shift+D: keep loops)"),
        "{:?}",
        h.state().messages
    );
    leave(&mut h);
    // SIG is as connected as before: the DRC result did not change
    let now = drc(&mut h);
    {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor(DOC).unwrap();
        assert_eq!(ed.undo_label(), Some("Interactive Routing"));
        assert!(ed.undo());
        assert_eq!(
            sig_runs(&ed.board).len(),
            5,
            "undo brings the old route back whole"
        );
        assert!(ed.redo());
    }
    h.run();
    assert_eq!(sig_runs(&board(&h)).len(), 3);
    assert_eq!(drc(&mut h), now);
}

#[test]
fn shift_d_keeps_loops_and_a_branch_keeps_this_one() {
    let mut h = harness("keep");
    add_run(&mut h, &OLD);
    h.run();
    start_routing(&mut h);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::D);
    h.run();
    assert!(h.state().board_defaults.routing.keep_loops);
    assert_eq!(
        h.state().messages.last().unwrap(),
        "Interactive Routing: automatic loop removal off – a re-route leaves the old copper on the board"
    );
    click(&mut h, 28.0, 28.0);
    click(&mut h, 37.0, 28.0);
    assert_eq!(
        sig_runs(&board(&h)).len(),
        6,
        "the old route and the new track"
    );
    leave(&mut h);
    // back on: this loop is now made of the first re-route and the detour; a branch on the detour keeps it
    {
        let p = h.state_mut().project.as_mut().unwrap();
        assert!(p.board_editor(DOC).unwrap().undo());
    }
    add_run(&mut h, &[(32.5, 26.0), (32.5, 24.5)]);
    h.run();
    start_routing(&mut h);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::D);
    h.run();
    assert!(!h.state().board_defaults.routing.keep_loops);
    let n = sig_runs(&board(&h)).len();
    click(&mut h, 28.0, 28.0);
    click(&mut h, 37.0, 28.0);
    assert_eq!(sig_runs(&board(&h)).len(), n + 1, "nothing removed");
    assert!(
        h.state().messages.iter().any(|m| m
            == "Interactive Routing: the old route stays beside the new one (a loop) – other copper of the net branches off at (32.500, 26.000) mm"),
        "{:?}",
        h.state().messages
    );
}

#[test]
fn a_route_placed_with_two_clicks_is_the_new_path_not_part_of_the_loop() {
    let mut h = harness("two");
    add_run(&mut h, &OLD);
    h.run();
    let d0 = depth(&h);
    start_routing(&mut h);
    click(&mut h, 28.0, 28.0);
    // first click below the old route: nothing is joined yet, nothing removed
    click(&mut h, 32.0, 28.6);
    assert_eq!(depth(&h), d0 + 1);
    let mid = sig_runs(&board(&h));
    assert!(
        mid.len() > 5,
        "the old route is whole after the first piece: {mid:?}"
    );
    assert!(!h.state().messages.iter().any(|m| m.contains("loop")));
    // the second click joins the last old track: the old copper between the route's START and this end goes,
    // the route's own first piece stays
    click(&mut h, 37.0, 28.0);
    assert_eq!(depth(&h), d0 + 2);
    let runs = sig_runs(&board(&h));
    let near = |a: i64, b: i64| (a - b).abs() <= 300;
    assert!(
        runs.iter()
            .all(|r| r.0 .1 > g(mm(27.5)) && r.1 .1 > g(mm(27.5))),
        "the detour (y = 26) is gone: {runs:?}"
    );
    // Remove Net Antennas (on by default): the two cut-off ends of the old route (27 … 28 and 37 … 38 mm) ended
    // in nothing – they went with the loop; what is left is the new route from 28 to 37 mm
    assert!(near(runs[0].0 .0, mm(28.0)), "{runs:?}");
    assert!(near(runs.last().unwrap().1 .0, mm(37.0)), "{runs:?}");
    assert_eq!(runs.len(), 4, "the four pieces of the new route: {runs:?}");
    assert!(
        h.state().messages.iter().any(|m| m
            == "Interactive Routing: loop removed – 10.657 mm of the old route (5 track(s), 2 dead end(s); Shift+D: keep loops)"),
        "{:?}",
        h.state().messages
    );
}
