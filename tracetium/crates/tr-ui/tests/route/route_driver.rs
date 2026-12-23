//! Q-042 step 1 (spec §2): the routing sessions run through one driver (`tr_ui::route::BoardSession`). The session
//! keeps the wall time of every preview update (`FrameProf`, the source of the 16 ms budget numbers) – frames that
//! commit are not timed –, a commit is one undo step, Esc drops the route and a second Esc ends the tool and the
//! session. Synthetic sample project.
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-route-driver-{}-{:?}",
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

fn tracks(h: &Harness<'static, TracetiumApp>) -> usize {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .tracks()
        .len()
}

#[test]
fn the_driver_times_preview_frames_commits_once_and_ends_on_the_second_esc() {
    let mut h = harness();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    let before = tracks(&h);
    h.hover_at(at(570.0, 600.0));
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::W);
    h.run();
    h.run();
    // the session exists from the tool's first frame; nothing is timed before a route is started
    assert!(h.state().route.as_ref().is_some_and(|r| r.prof.is_empty()));
    click(&mut h, at(570.0, 600.0));
    assert!(h.state().route.as_ref().unwrap().start.is_some());
    // the head follows the cursor: every such frame is one timed preview update
    let n0 = h.state().route.as_ref().unwrap().prof.len();
    for k in 1..=5 {
        h.hover_at(at(570.0, 600.0 + 40.0 * f64::from(k)));
        h.run();
    }
    let rs = h.state().route.as_ref().unwrap();
    assert!(!rs.preview.is_empty(), "a head is previewed");
    let n1 = rs.prof.len();
    assert!(n1 >= n0 + 5, "{n0} → {n1}");
    let (p50, p95, max) = rs.prof.summary_ms().unwrap();
    assert!(p50 <= p95 && p95 <= max && max > 0.0);
    // the application keeps the same times per session kind – they outlive the session (ui-script reports)
    let kept = h
        .state()
        .preview_times
        .of(tr_ui::route::SessionKind::Route)
        .map_or(0, |p| p.len());
    assert_eq!(kept, n1, "every timed update is kept by the application");
    // a click commits the head as ONE undo step; the committing frame itself is not a preview sample
    let undo_before = h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .ed
        .undo_depth();
    let at_end = at(570.0, 800.0);
    h.hover_at(at_end);
    h.run();
    let n2 = h.state().route.as_ref().unwrap().prof.len();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at_end,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.step();
    assert!(tracks(&h) > before, "the head was committed");
    let lb = h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap();
    assert_eq!(lb.ed.undo_depth(), undo_before + 1, "one undo step");
    assert!(h.state().route.as_ref().unwrap().prof.len() <= n2 + 1);
    h.run();
    // Esc drops the route in progress, the session stays; a second Esc ends the tool and the session
    assert!(h.state().route.as_ref().unwrap().start.is_some());
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().route.as_ref().is_some_and(|r| r.start.is_none()));
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().route.is_none());
    assert!(h.state().tool.is_none());
    let t = &h.state().preview_times;
    assert!(t
        .of(tr_ui::route::SessionKind::Route)
        .is_some_and(|p| p.len() >= n1));
    assert!(t.to_json().starts_with("{\"route\":{\"updates\":"));
}

fn labels_with(h: &Harness<'static, TracetiumApp>, t: &str) -> usize {
    use egui_kittest::kittest::{By, Queryable};
    h.query_all(By::new().label_contains(t)).count()
}

/// Q-042 step 2 (spec §2): the heads-up display at the cursor and the same text in the status bar; Shift+H hides /
/// shows the panel (kept in the placement defaults); Shift+F1 lists the command's shortcuts from the ONE table the
/// keys are read from; Esc closes the list and leaves the route alone.
#[test]
fn hud_follows_the_session_and_shift_f1_lists_the_shortcuts() {
    let mut h = harness();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    h.hover_at(at(570.0, 600.0));
    h.run();
    assert_eq!(labels_with(&h, "Interactive Routing –"), 0);
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::W);
    h.run();
    h.run();
    // panel at the cursor + status bar: the same first line twice
    let idle = "Interactive Routing – click where the route starts";
    assert_eq!(labels_with(&h, idle), 2);
    assert!(!h.state().board_defaults.route_hud_hidden);
    // Shift+H hides the panel; the status bar keeps the text
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::H);
    h.run();
    h.run();
    assert!(h.state().board_defaults.route_hud_hidden);
    assert_eq!(labels_with(&h, idle), 1);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::H);
    h.run();
    h.run();
    assert!(!h.state().board_defaults.route_hud_hidden);
    assert_eq!(labels_with(&h, idle), 2);
    // a started route: net, layer, mode, corners, width, lengths
    click(&mut h, at(570.0, 600.0));
    h.hover_at(at(570.0, 700.0));
    h.run();
    h.run();
    assert_eq!(labels_with(&h, idle), 0);
    assert!(labels_with(&h, "Routing GND on Top Layer") >= 2);
    assert!(labels_with(&h, "Walkaround · corners 45° · width 0.254 mm") >= 2);
    let head = h.state().route.as_ref().unwrap().head_length();
    assert!(head > 0);
    let length = format!(
        "Length {0:.3} mm (placed 0.000 mm + head {0:.3} mm)",
        tr_model::units::to_mm(head)
    );
    assert!(labels_with(&h, &length) >= 2, "{length}");
    // Shift+R goes through the table: mode changes, the panel follows
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::R);
    h.run();
    h.run();
    assert!(labels_with(&h, "Push · corners 45°") >= 2);
    // Shift+F1: the list of this command's shortcuts
    assert_eq!(labels_with(&h, "Shortcuts – Interactive Routing"), 0);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F1);
    h.run();
    h.run();
    assert_eq!(labels_with(&h, "Shortcuts – Interactive Routing"), 1);
    assert_eq!(
        labels_with(&h, "About Tracetium"),
        0,
        "plain F1 only opens About"
    );
    for row in tr_ui::route::keys::shortcuts_of(tr_ui::route::SessionKind::Route) {
        assert!(labels_with(&h, row.what) >= 1, "{}", row.keys);
    }
    assert!(labels_with(&h, "Next routing mode") >= 1);
    // Esc closes the list; the route in progress is not dropped
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert_eq!(labels_with(&h, "Shortcuts – Interactive Routing"), 0);
    assert!(h.state().route.as_ref().unwrap().start.is_some());
    // Shift+F1 twice: open, closed
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F1);
    h.run();
    h.run();
    assert_eq!(labels_with(&h, "Shortcuts – Interactive Routing"), 1);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F1);
    h.run();
    h.run();
    assert_eq!(labels_with(&h, "Shortcuts – Interactive Routing"), 0);
    // leaving the tool takes panel, status text and list away
    h.key_press(egui::Key::Escape);
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    h.run();
    assert!(h.state().route.is_none());
    assert_eq!(labels_with(&h, "Interactive Routing –"), 0);
    assert_eq!(labels_with(&h, "Routing GND"), 0);
}
