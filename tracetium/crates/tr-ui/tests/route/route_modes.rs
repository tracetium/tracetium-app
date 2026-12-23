//! Q-051 spec §2: the conflict modes of Interactive Routing – Shift+R visits Walkaround → Push → HugNPush → Stop At
//! First Obstacle → Ignore, skipping the modes switched off in Tools › PCB Preferences › Interactive Routing; Stop At
//! First Obstacle ends the head in front of the first copper in the way and moves nothing; HugNPush goes around what
//! it can go around (nothing moved). Synthetic sample project with a free SIG track across the route.
use egui_kittest::kittest::{By, Queryable};
use egui_kittest::Harness;
use tr_model::units::{from_refeda, mil, to_refeda, Point};
use tr_ui::{RouteUiMode, TracetiumApp};

const DOC: &str = "Demo.PcbDoc";

fn g(v: i64) -> i64 {
    from_refeda(to_refeda(v))
}

fn harness(tag: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!("tr-ui-route-modes-{tag}-{}", std::process::id()));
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

fn click(h: &mut Harness<'static, TracetiumApp>, at: egui::Pos2) {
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

/// A free SIG track (vertical, x = 750 mil, y 700 … 1000 mil) across the path of the route.
fn add_sig(h: &mut Harness<'static, TracetiumApp>) -> (Option<tr_model::NetId>, tr_model::TrackId) {
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.board_editor(DOC).unwrap();
    let sig = ed.board.net_by_name("SIG").map(|n| n.id);
    let t = ed.add_tracks(
        &[(
            tr_model::Layer::Copper(0),
            Point::new(g(mil(750.0)), g(mil(700.0))),
            Point::new(g(mil(750.0)), g(mil(1000.0))),
            g(mil(10.0)),
            sig,
        )],
        "Place Track",
    );
    (sig, t[0])
}

fn mode(h: &Harness<'static, TracetiumApp>) -> RouteUiMode {
    h.state().route.as_ref().unwrap().mode
}

fn shift_r(h: &mut Harness<'static, TracetiumApp>) {
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::R);
    h.run();
}

#[test]
fn shift_r_visits_the_five_modes_and_skips_the_ones_switched_off() {
    let mut h = harness("cycle");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    h.hover_at(view.to_screen(Point::new(mil(570.0), mil(600.0))));
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::W);
    h.run();
    h.run();
    assert_eq!(mode(&h), RouteUiMode::Walkaround);
    for (m, name) in [
        (RouteUiMode::Push, "Push (shove)"),
        (RouteUiMode::HugNPush, "HugNPush Obstacles"),
        (RouteUiMode::StopAtFirst, "Stop At First Obstacle"),
        (RouteUiMode::Ignore, "Ignore Obstacles"),
        (RouteUiMode::Walkaround, "Walkaround"),
    ] {
        shift_r(&mut h);
        assert_eq!(mode(&h), m);
        assert_eq!(
            h.state().messages.last().unwrap(),
            &format!("Interactive Routing mode: {name}"),
            "{:?}",
            h.state().messages
        );
    }
    // the Inspector has a button per mode; the heads-up text names the mode
    for t in ["Walkaround", "Push", "HugNPush", "Stop", "Ignore"] {
        assert!(
            h.query_all(By::new().label(t)).next().is_some(),
            "MODE button {t:?}"
        );
    }
    h.get_by_label("Stop").click();
    h.run();
    assert_eq!(mode(&h), RouteUiMode::StopAtFirst);
    h.get_by_label("Walkaround").click();
    h.run();
    // preferences: Push and Stop At First Obstacle out of the cycle
    {
        let r = &mut h.state_mut().board_defaults.routing;
        assert!(r.set_enabled(RouteUiMode::Push, false));
        assert!(r.set_enabled(RouteUiMode::StopAtFirst, false));
    }
    let mut seen = Vec::new();
    for _ in 0..3 {
        shift_r(&mut h);
        seen.push(mode(&h));
    }
    assert_eq!(
        seen,
        [
            RouteUiMode::HugNPush,
            RouteUiMode::Ignore,
            RouteUiMode::Walkaround
        ]
    );
    // the last mode left cannot be switched off; Shift+R then stays on it
    {
        let r = &mut h.state_mut().board_defaults.routing;
        assert!(r.set_enabled(RouteUiMode::HugNPush, false));
        assert!(r.set_enabled(RouteUiMode::Ignore, false));
        assert!(!r.set_enabled(RouteUiMode::Walkaround, false));
        assert!(r.enabled(RouteUiMode::Walkaround));
    }
    shift_r(&mut h);
    assert_eq!(mode(&h), RouteUiMode::Walkaround);
    // the preference is part of the stored placement defaults
    let stored = h.state().place_defaults();
    let text = serde_json::to_string(&stored).unwrap();
    assert!(text.contains("\"no_push\":true"), "{text}");
    let back: tr_ui::placedefs::Stored = serde_json::from_str(&text).unwrap();
    assert_eq!(back.board.routing, stored.board.routing);
}

#[test]
fn stop_at_first_obstacle_ends_the_head_in_front_of_the_track_and_moves_nothing() {
    let mut h = harness("stop");
    let (sig, sig_track) = add_sig(&mut h);
    h.run();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let start = view.to_screen(Point::new(mil(570.0), mil(600.0)));
    let mid = view.to_screen(Point::new(mil(570.0), mil(850.0)));
    let target = view.to_screen(Point::new(mil(900.0), mil(850.0)));
    h.hover_at(start);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::W);
    h.run();
    h.state_mut().route.as_mut().unwrap().mode = RouteUiMode::StopAtFirst;
    click(&mut h, start);
    click(&mut h, mid);
    let before = board(&h);
    let depth = h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .ed
        .undo_depth();
    // the pointer beyond the SIG track: the head stops in front of it
    h.hover_at(target);
    h.run();
    h.run();
    {
        let st = h.state();
        let rs = st.route.as_ref().unwrap();
        assert!(!rs.reached, "the head does not reach the cursor");
        assert!(rs.moved.is_empty(), "nothing is pushed in the preview");
        let end = rs.preview.last().expect("a head").1;
        let b = st.project.as_ref().unwrap().boards[DOC]
            .as_ref()
            .unwrap()
            .board();
        let (_, l, n) = rs.start.unwrap();
        let w = rs.settings(b, n, l).width;
        let cl = b.clearance(n, sig, tr_model::Layer::Copper(0));
        let gap = g(mil(750.0)) - g(mil(10.0)) / 2 - (end.x + w / 2);
        assert!(
            gap >= cl && gap <= cl + tr_model::units::mm(0.02),
            "the head ends at the clearance: gap {gap}, rule {cl}"
        );
        assert_eq!(end.y, rs.start.unwrap().0.y, "a straight head");
    }
    assert!(
        h.query_all(By::new().label_contains("Stopped at the first obstacle"))
            .next()
            .is_some(),
        "the heads-up display says why the head is short"
    );
    // a click places the cut head: one undo step, the SIG track is where it was, no new violation
    click(&mut h, target);
    let after = board(&h);
    assert_eq!(after.tracks().len(), before.tracks().len() + 1);
    assert_eq!(after.track(sig_track), before.track(sig_track));
    let ed_depth = h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .ed
        .undo_depth();
    assert_eq!(ed_depth, depth + 1, "one undo step");
    let new = after.tracks().iter().last().unwrap().clone();
    assert!(new.end.x < g(mil(750.0)) && new.end.x > g(mil(700.0)));
    // `*` does not drop a via on a head that did not reach the cursor
    assert_eq!(after.vias().len(), before.vias().len());
}

#[test]
fn hug_and_push_goes_around_what_it_can_go_around() {
    let mut h = harness("hug");
    let (sig, sig_track) = add_sig(&mut h);
    h.run();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let start = view.to_screen(Point::new(mil(570.0), mil(600.0)));
    let mid = view.to_screen(Point::new(mil(570.0), mil(850.0)));
    let target = view.to_screen(Point::new(mil(900.0), mil(850.0)));
    h.hover_at(start);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::W);
    h.run();
    h.state_mut().route.as_mut().unwrap().mode = RouteUiMode::HugNPush;
    click(&mut h, start);
    click(&mut h, mid);
    let before = board(&h);
    h.hover_at(target);
    h.run();
    h.run();
    {
        let rs = h.state().route.as_ref().unwrap();
        assert!(
            rs.reached,
            "going around the track's end reaches the cursor"
        );
        assert!(rs.moved.is_empty(), "nothing is pushed");
        assert!(
            rs.preview.len() > 1,
            "the head goes around: {:?}",
            rs.preview
        );
    }
    click(&mut h, target);
    let after = board(&h);
    assert_eq!(
        after.track(sig_track),
        before.track(sig_track),
        "the SIG track stays"
    );
    assert!(after.tracks().len() > before.tracks().len() + 1);
    let of_sig = |b: &tr_model::Board| b.tracks().iter().filter(|t| t.net == sig).count();
    assert_eq!(
        of_sig(&after),
        of_sig(&before),
        "no SIG copper was replaced"
    );
    // the same click in Push mode replaces the SIG track (tests/app/ui.rs board_interactive_routing_shove_mode)
}
