//! Q-129: Hugging Style while dragging (Shift+Space cycles 45 Degree → Mixed → Rounded; Tools › PCB Preferences ›
//! Dragging) on the synthetic sample: the SIG track (pad of R1 → via) dragged down gets 45° legs, with Rounded every
//! corner of the dragged copper is an arc (ONE undo step, a Messages line), with 45 Degree none. Mixed: a via dragged
//! into a track of another net wraps that track round the via in arcs centred on the via.
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn harness(
    tag: &str,
    extra: impl FnOnce(&mut tr_edit::BoardEditor),
) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-route-q129-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    extra(app.project.as_mut().unwrap().board_editor(DOC).unwrap());
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn undo_depth(h: &Harness<'static, TracetiumApp>) -> usize {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .ed
        .undo_depth()
}

fn at(h: &Harness<'static, TracetiumApp>, x: f64, y: f64) -> egui::Pos2 {
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    view.to_screen(Point::new(mil(x), mil(y)))
}

/// Press at `from`, slide to `to` pressing Shift+Space `n` times halfway, release.
fn drag_with_shift_space(
    h: &mut Harness<'static, TracetiumApp>,
    from: (f64, f64),
    to: (f64, f64),
    n: usize,
) {
    let (a, b) = (at(h, from.0, from.1), at(h, to.0, to.1));
    h.hover_at(a);
    h.run();
    h.run_steps(150);
    h.event(egui::Event::PointerButton {
        pos: a,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.step();
    for k in 1..=10 {
        let t = k as f32 / 10.0;
        h.event(egui::Event::PointerMoved(a + (b - a) * t));
        h.step();
        if k == 5 {
            for _ in 0..n {
                h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Space);
                h.step();
                h.step();
            }
        }
    }
    h.event(egui::Event::PointerButton {
        pos: b,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.step();
    h.run();
}

fn has_message(h: &Harness<'static, TracetiumApp>, s: &str) -> bool {
    h.state().messages.iter().any(|m| m.contains(s))
}

#[test]
fn shift_space_cycles_the_hugging_style_and_rounded_puts_arcs_on_the_dragged_corners() {
    // 45 Degree (the default): the dragged SIG track gets sharp 45° legs
    let mut h = harness("deg45", |_| {});
    assert_eq!(
        h.state().board_defaults.drag.hugging,
        tr_ui::route::HuggingStyle::Deg45
    );
    let arcs0 = board(&h).arcs().len();
    drag_with_shift_space(&mut h, (826.0, 600.0), (826.0, 550.0), 0);
    let b = board(&h);
    assert!(
        b.tracks().len() > 1,
        "the track was dragged: {:?}",
        h.state().messages
    );
    assert_eq!(b.arcs().len(), arcs0, "no arc with 45 Degree");

    // Shift+Space twice while dragging: Mixed, then Rounded – every corner of the dragged copper is an arc
    let mut h = harness("rounded", |_| {});
    let sig = board(&h).net_by_name("SIG").unwrap().id;
    let depth = undo_depth(&h);
    drag_with_shift_space(&mut h, (826.0, 600.0), (826.0, 550.0), 2);
    assert_eq!(
        h.state().board_defaults.drag.hugging,
        tr_ui::route::HuggingStyle::Rounded
    );
    assert!(
        has_message(&h, "Drag: Hugging Style Mixed"),
        "{:?}",
        h.state().messages
    );
    assert!(
        has_message(&h, "Drag: Hugging Style Rounded"),
        "{:?}",
        h.state().messages
    );
    assert!(
        has_message(&h, "arc(s) at the corners (Hugging Style Rounded)"),
        "{:?}",
        h.state().messages
    );
    let b = board(&h);
    let new_arcs: Vec<&tr_model::Arc> = b.arcs().iter().filter(|a| a.net == Some(sig)).collect();
    assert!(
        new_arcs.len() >= 2,
        "both corners of the dragged track are arcs: {}",
        new_arcs.len()
    );
    for a in &new_arcs {
        // twice the width (10 mil) at most
        assert!(a.radius <= mil(20.0) + 2, "radius {}", a.radius);
    }
    assert_eq!(undo_depth(&h), depth + 1, "one undo step");
    // the style is kept with the placement defaults
    assert_eq!(
        h.state().place_defaults().board.drag.hugging,
        tr_ui::route::HuggingStyle::Rounded
    );
}

#[test]
fn mixed_wraps_a_pushed_track_round_the_dragged_via() {
    // a DP_P track from pad P1 to pad P2 (fixed ends; ui-script q129 routes it) and the sample's SIG via (1000, 600)
    // dragged down onto the track's line: the via pushes the track, the pushed bump wraps the via; with Mixed the
    // bump's corners round the via are arcs centred on it (the corners where the bump leaves the line stay 45°)
    const Y: f64 = 322.8346;
    let mut h = harness("mixed", |ed| {
        let dpp = ed.board.net_by_name("DP_P").unwrap().id;
        let top = tr_model::Layer::Copper(0);
        let p = |x: f64, y: f64| Point::new(mil(x), mil(y));
        ed.add_tracks(
            &[(top, p(251.9685, Y), p(1299.2126, Y), mil(10.0), Some(dpp))],
            "Test Track",
        );
    });
    h.state_mut().board_defaults.drag.hugging = tr_ui::route::HuggingStyle::Mixed;
    let arcs0 = board(&h).arcs().len();
    drag_with_shift_space(&mut h, (1000.0, 600.0), (1000.0, Y + 8.0), 0);
    let b = board(&h);
    let sig = b.net_by_name("SIG").unwrap().id;
    let via = b
        .vias()
        .iter()
        .find(|v| v.net == Some(sig))
        .expect("the SIG via");
    assert!(
        via.position.y < mil(400.0),
        "the via moved down onto the track: {:?} {:?}",
        via.position,
        h.state().messages
    );
    let dpp = b.net_by_name("DP_P").unwrap().id;
    let arcs: Vec<&tr_model::Arc> = b.arcs().iter().filter(|a| a.net == Some(dpp)).collect();
    assert!(
        b.arcs().len() > arcs0 && !arcs.is_empty(),
        "the pushed DP_P corners round the via are arcs: {:?}",
        h.state().messages
    );
    for a in &arcs {
        let d = ((a.center.x - via.position.x) as f64).hypot((a.center.y - via.position.y) as f64);
        assert!(d < mil(1.0) as f64, "arc centred on the via: {d}");
    }
    assert!(
        has_message(&h, "arc(s) at the corners (Hugging Style Mixed)"),
        "{:?}",
        h.state().messages
    );
}
