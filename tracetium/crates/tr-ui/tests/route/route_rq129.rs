//! R-Q-129 (review of Q-129, S1-1, part 2): Automatically Terminate Routing (on by default) takes the end of the
//! routed head itself – not the last track of the click's edit, which is copper of another net when the click shoved
//! it, and not missing when the head's last corner is an arc that reaches the pad. Synthetic sample board (GND route
//! from the part's GND pad at (14.478, 15.24) mm to the free GND pad at (7.62, 22.86) mm).
use egui_kittest::Harness;
use tr_model::units::{from_refeda, mm, to_refeda, Point};
use tr_ui::{RouteCorner, RouteUiMode, TracetiumApp};

const DOC: &str = "Demo.PcbDoc";

fn g(v: i64) -> i64 {
    from_refeda(to_refeda(v))
}

fn pt(x: f64, y: f64) -> Point {
    Point::new(g(mm(x)), g(mm(y)))
}

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-route-rq129-{tag}-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn add_run(
    h: &mut Harness<'static, TracetiumApp>,
    net: &str,
    pts: &[(f64, f64)],
    w: f64,
) -> Vec<tr_model::TrackId> {
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.board_editor(DOC).unwrap();
    let n = ed.board.net_by_name(net).map(|n| n.id);
    let segs: Vec<_> = pts
        .windows(2)
        .map(|s| {
            (
                tr_model::Layer::Copper(0),
                pt(s[0].0, s[0].1),
                pt(s[1].0, s[1].1),
                g(mm(w)),
                n,
            )
        })
        .collect();
    ed.add_tracks(&segs, "Place Track")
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

fn hover(h: &mut Harness<'static, TracetiumApp>, x: f64, y: f64) {
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    h.hover_at(view.to_screen(Point::new(mm(x), mm(y))));
    h.run();
    h.run_steps(150);
    h.run();
}

fn tool(h: &mut Harness<'static, TracetiumApp>, key: egui::Key, at: (f64, f64)) {
    hover(h, at.0, at.1);
    h.key_press_modifiers(egui::Modifiers::CTRL, key);
    h.run();
    h.run();
}

fn finished(h: &Harness<'static, TracetiumApp>) {
    assert!(
        h.state().route.as_ref().unwrap().start.is_none(),
        "the route is finished: {:?}",
        h.state().messages
    );
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m
                .contains("reached pad 1 of its net – finished (Automatically Terminate Routing)")),
        "{:?}",
        h.state().messages
    );
}

/// Push mode (the shove of tests/app/ui.rs board_interactive_routing_shove_mode): a GND route from the part's GND pad
/// (570, 600) mil down to (570, 850) mil, then right to (900, 850) mil through a free SIG track (x = 750 mil, 700 …
/// 1000 mil), which the click pushes aside. The route goes on from where ITS head ended – (900, 850) mil – not from an
/// end of the shoved SIG copper (before the fix the last track of the click's edit, a SIG track, gave the end), and the
/// SIG copper does not count as routed length.
#[test]
fn a_click_that_shoves_another_net_goes_on_from_its_own_end() {
    let (mut h, _dir) = harness("shove");
    let sig = add_run(&mut h, "SIG", &[(19.05, 17.78), (19.05, 25.4)], 0.254);
    tool(&mut h, egui::Key::W, (14.478, 15.24));
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::R);
    h.run();
    assert_eq!(h.state().route.as_ref().unwrap().mode, RouteUiMode::Push);
    click(&mut h, 14.478, 15.24);
    click(&mut h, 14.478, 21.59);
    let (from, _, _) = h.state().route.as_ref().unwrap().start.unwrap();
    let routed0 = h.state().route.as_ref().unwrap().routed;
    click(&mut h, 22.86, 21.59);
    let b = board(&h);
    assert!(
        b.track(sig[0]).is_none(),
        "the SIG track was pushed (replaced): {:?}",
        h.state().messages
    );
    let rs = h.state().route.as_ref().unwrap();
    let (at, _, _) = rs.start.expect("the route goes on");
    // the click lands on the snap grid near (22.86, 21.59) mm; the new start is the end of the GND head there
    assert!(
        at.x.abs_diff(mm(22.86)) < mm(0.06) as u64 && at.y.abs_diff(mm(21.59)) < mm(0.06) as u64,
        "the route goes on from its own end near (22.86, 21.59) mm, not from {at:?}"
    );
    let gnd = b.net_by_name("GND").unwrap().id;
    assert!(
        b.tracks().iter().any(|t| t.net == Some(gnd) && t.end == at),
        "a GND track of the click ends at {at:?}"
    );
    // the click's routed length is the GND head's, straight right from the previous end (the SIG copper is not
    // counted)
    let head = ((at.x - from.x) as f64).hypot((at.y - from.y) as f64);
    assert!(
        ((rs.routed - routed0) as f64 - head).abs() < mm(0.01) as f64,
        "routed length of the click {} vs head {head}",
        rs.routed - routed0
    );
}

/// Corner style Arc: a route whose last corner's arc runs up to the pad (the last leg is shorter than the arc's
/// tangent length) has no track ending at the pad. It is finished there; with Automatically Terminate Routing off it
/// goes on from the pad centre, where the arc ends (before the fix it went on from the end of the last track, before
/// the arc).
#[test]
fn a_route_whose_last_arc_reaches_the_pad_ends_at_the_pad() {
    let pad = pt(7.62, 22.86);
    for off in [false, true] {
        let (mut h, _dir) = harness(if off { "arc_off" } else { "arc" });
        h.state_mut().board_defaults.routing.no_auto_terminate = off;
        tool(&mut h, egui::Key::W, (14.478, 15.24));
        h.state_mut().route.as_mut().unwrap().corner = RouteCorner::Arc;
        click(&mut h, 14.478, 15.24);
        // a fixed first stretch to about (7.7, 19.8) mm; then the head runs ~3 mm straight down and a last 45° leg
        // of ~0.1 mm to the pad – shorter than the arc's tangent length (radius 2 × 0.254 mm): the arc ends at the pad
        click(&mut h, 7.72, 19.76);
        assert!(h.state().route.as_ref().unwrap().start.is_some());
        click(&mut h, 7.62, 22.86);
        let b = board(&h);
        let gnd = b.net_by_name("GND").unwrap().id;
        let last = b.arcs().iter().filter(|a| a.net == Some(gnd)).find(|a| {
            let e = a.end_angle.to_radians();
            let at = (
                a.center.x as f64 + a.radius as f64 * e.cos(),
                a.center.y as f64 + a.radius as f64 * e.sin(),
            );
            (at.0 - pad.x as f64).hypot(at.1 - pad.y as f64) < mm(0.01) as f64
        });
        assert!(last.is_some(), "an arc of the route ends at the pad");
        assert!(
            b.tracks()
                .iter()
                .filter(|t| t.net == Some(gnd))
                .all(|t| t.end != pad && t.start != pad),
            "no track of the route ends at the pad"
        );
        if off {
            let (at, _, _) = h.state().route.as_ref().unwrap().start.expect("goes on");
            assert!(
                at.x.abs_diff(pad.x) <= 2 && at.y.abs_diff(pad.y) <= 2,
                "goes on from the pad centre, not from {at:?}"
            );
        } else {
            finished(&h);
        }
    }
}
