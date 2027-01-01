//! Brand item 4 (BRAND.md §6): while Interactive Routing runs the Inspector shows the routing panel – net, layer,
//! width, rule, via, clearance, MODE (Walkaround / Push / HugNPush / Stop / Ignore), CORNERS (45° / 90° / Arc), LENGTH. The width typed
//! there is the width of the routed track; Shift+R / Shift+Space cycle mode / corners. Synthetic sample project.
use egui_kittest::kittest::{By, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_ui::{RouteCorner, RouteUiMode, TracetiumApp};

const DOC: &str = "Demo.PcbDoc";

fn by<'a>() -> By<'a> {
    By::new()
}

fn has_text(h: &Harness<'static, TracetiumApp>, t: &str) -> bool {
    h.query_all(by().label_contains(t)).next().is_some()
}

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-route-inspector-{}-{:?}",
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

fn click(h: &mut Harness<'static, TracetiumApp>, at: egui::Pos2, button: egui::PointerButton) {
    h.hover_at(at);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
}

fn retype(h: &mut Harness<'static, TracetiumApp>, old: &str, new: &str) {
    h.query_all(by().role(egui::accesskit::Role::TextInput))
        .find(|n| n.value().as_deref() == Some(old))
        .unwrap_or_else(|| panic!("a field showing {old:?}"))
        .focus();
    h.run();
    h.key_press(egui::Key::End);
    for _ in 0..old.chars().count() {
        h.key_press(egui::Key::Backspace);
    }
    h.run();
    h.query_all(by().role(egui::accesskit::Role::TextInput))
        .find(|n| n.is_focused())
        .expect("focused field")
        .type_text(new);
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
}

fn mm3(c: i64) -> String {
    format!("{:.3} mm", tr_model::units::to_mm(c))
}

#[test]
fn routing_panel_shows_and_drives_the_route() {
    let mut h = harness();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let start = view.to_screen(Point::new(mil(570.0), mil(600.0)));
    let mid = view.to_screen(Point::new(mil(570.0), mil(850.0)));
    h.hover_at(start);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::W);
    h.run();
    h.run();
    for t in [
        "ROUTING",
        "MODE",
        "CORNERS",
        "LENGTH",
        "Clearance",
        "Rule",
        "Walkaround",
        "Push",
        "HugNPush",
        "Stop",
        "Ignore",
        "45°",
        "90°",
        "Arc",
    ] {
        assert!(has_text(&h, t), "routing panel shows {t:?}");
    }
    assert!(
        has_text(&h, "click a pad to start"),
        "no net before the start click"
    );
    // MODE / CORNERS buttons
    h.get_by_label("Push").click();
    h.run();
    assert_eq!(h.state().route.as_ref().unwrap().mode, RouteUiMode::Push);
    h.get_by_label("90°").click();
    h.run();
    assert_eq!(h.state().route.as_ref().unwrap().corner, RouteCorner::C90);
    // Shift+R / Shift+Space cycle them (RefEDA keys), the Messages line names the mode
    // (after Push come HugNPush and Stop At First Obstacle – Q-051, tests/route/route_modes.rs)
    for (mode, name) in [
        (RouteUiMode::HugNPush, "HugNPush Obstacles"),
        (RouteUiMode::StopAtFirst, "Stop At First Obstacle"),
        (RouteUiMode::Ignore, "Ignore Obstacles"),
    ] {
        h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::R);
        h.run();
        assert_eq!(h.state().route.as_ref().unwrap().mode, mode);
        assert!(h.state().messages.iter().any(|m| m.contains(name)));
    }
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::R);
    h.run();
    assert_eq!(
        h.state().route.as_ref().unwrap().mode,
        RouteUiMode::Walkaround
    );
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Space);
    h.run();
    assert_eq!(h.state().route.as_ref().unwrap().corner, RouteCorner::Arc);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Space);
    h.run();
    assert_eq!(h.state().route.as_ref().unwrap().corner, RouteCorner::C45);
    // start on the pad: the net and the rule width appear
    click(&mut h, start, egui::PointerButton::Primary);
    h.run();
    let (net, w0) = {
        let st = h.state();
        let rs = st.route.as_ref().unwrap();
        let (_, l, n) = rs.start.expect("route started");
        let b = st.project.as_ref().unwrap().boards[DOC]
            .as_ref()
            .unwrap()
            .board();
        (
            b.net_name(n).unwrap_or("No Net").to_string(),
            rs.settings(b, n, l).width,
        )
    };
    assert!(has_text(&h, &net), "net {net} shown");
    // type a new width (any unit, shown in mm)
    retype(&mut h, &mm3(w0), "0.5mm");
    let w = h.state().route.as_ref().unwrap().width;
    // snapped to the PcbDoc file resolution (0.0001 mil) like every typed board length
    let half = tr_model::units::from_refeda(tr_model::units::to_refeda(tr_model::units::mm(0.5)));
    assert_eq!(w, Some(half), "{:?}", h.state().messages);
    assert!(h
        .query_all(by().role(egui::accesskit::Role::TextInput))
        .any(|n| n.value().as_deref() == Some("0.500 mm")));
    // route one segment: the new track has the typed width, LENGTH counts it
    let before = h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .tracks()
        .len();
    h.hover_at(mid);
    h.run();
    click(&mut h, mid, egui::PointerButton::Primary);
    h.run();
    let (after, widths, routed) = {
        let st = h.state();
        let b = st.project.as_ref().unwrap().boards[DOC]
            .as_ref()
            .unwrap()
            .board();
        let new: Vec<i64> = b.tracks().iter().skip(before).map(|t| t.width).collect();
        (b.tracks().len(), new, st.route.as_ref().unwrap().routed)
    };
    assert!(
        after > before,
        "a track was routed: {:?}",
        h.state().messages
    );
    assert!(widths.iter().all(|w| *w == half), "widths {widths:?}");
    assert!(routed > mil(200.0), "routed length {routed}");
    h.run();
    assert!(has_text(&h, &mm3(routed)), "LENGTH shows {}", mm3(routed));
    // Esc twice leaves the tool: the Inspector goes back to the normal board panel
    h.key_press(egui::Key::Escape);
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(
        !has_text(&h, "ROUTING"),
        "routing panel gone after the tool ends"
    );
}

/// Leave Interactive Routing (Esc) and start it again.
fn again(h: &mut Harness<'static, TracetiumApp>, at: egui::Pos2) {
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(!has_text(h, "ROUTING"), "the command has ended");
    h.hover_at(at);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::W);
    h.run();
    h.run();
    assert!(has_text(h, "ROUTING"));
}

/// The settings a route without a net would use now.
fn sizes(h: &Harness<'static, TracetiumApp>) -> (i64, i64, i64) {
    let st = h.state();
    let b = st.project.as_ref().unwrap().boards[DOC].as_ref().unwrap();
    let s = st.route.as_ref().unwrap().settings(b.board(), None, 0);
    (s.width, s.via_diameter, s.via_hole)
}

#[test]
fn typed_sizes_are_kept_when_the_command_ends() {
    let mut h = harness();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let at = view.to_screen(Point::new(mil(570.0), mil(850.0)));
    h.hover_at(at);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::W);
    h.run();
    h.run();
    let rule = sizes(&h);
    retype(&mut h, &mm3(rule.0), "0.41mm");
    retype(&mut h, &mm3(rule.1), "0.93mm");
    let typed = sizes(&h);
    assert_ne!((typed.0, typed.1), (rule.0, rule.1));
    assert_eq!(typed.2, rule.2);
    again(&mut h, at);
    assert_eq!(sizes(&h), typed);
    assert!(has_text(&h, "(User, 4)"), "the heads-up display says so");
    // Use rule values goes back for good
    h.get_by_label("Use rule values").click();
    h.run();
    again(&mut h, at);
    assert_eq!(sizes(&h), rule);
}

/// LENGTH and the heads-up display count the route in progress, not every route since the command started.
#[test]
fn the_length_starts_at_zero_with_every_route() {
    let mut h = harness();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    h.hover_at(at(570.0, 600.0));
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::W);
    h.run();
    let routed = |h: &Harness<'static, TracetiumApp>| h.state().route.as_ref().unwrap().routed;
    let near = |a: i64, want: f64| (a - mil(want)).abs() < mil(10.0);
    click(&mut h, at(570.0, 600.0), egui::PointerButton::Primary);
    click(&mut h, at(570.0, 800.0), egui::PointerButton::Primary);
    assert!(near(routed(&h), 200.0), "{}", routed(&h));
    click(&mut h, at(570.0, 900.0), egui::PointerButton::Primary);
    assert!(near(routed(&h), 300.0), "both pieces: {}", routed(&h));
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(near(routed(&h), 300.0), "the finished route still shows");
    click(&mut h, at(300.0, 900.0), egui::PointerButton::Primary);
    assert_eq!(routed(&h), 0, "a new route");
    click(&mut h, at(300.0, 1000.0), egui::PointerButton::Primary);
    assert!(near(routed(&h), 100.0), "{}", routed(&h));
    assert!(has_text(&h, &mm3(routed(&h))));
    // Backspace takes the piece back, the length with it
    h.key_press(egui::Key::Backspace);
    h.run();
    assert_eq!(routed(&h), 0);
}
