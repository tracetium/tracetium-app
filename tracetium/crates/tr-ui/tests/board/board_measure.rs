//! QUEUE Q-145 (P-pcb-0435): Reports › Measure Distance / Ctrl+M on a board – start and end clicks (snapped), the
//! result window in mm and mil (Copy → clipboard, OK closes), the Messages line, the overlay kept until Shift+C, Q
//! toggles the board units the overlay labels use, the tool repeats until Esc.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mm, Point};
use tr_ui::{measure, Tool, TracetiumApp};

const DOC: &str = "Demo.PcbDoc";

fn harness(tag: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-board-measure-{tag}-{}-{:?}",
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

fn click(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2) {
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
}

fn last_message(h: &Harness<'static, TracetiumApp>) -> String {
    h.state().messages.last().cloned().unwrap_or_default()
}

#[test]
fn measure_distance_start_end_result_window_overlay_and_shift_c() {
    let mut h = harness("main");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    // Reports › Measure Distance
    h.get_by_label("Reports").click();
    h.run();
    h.get_by_label("Measure Distance  Ctrl+M").click();
    h.run();
    assert!(matches!(h.state().tool, Some(Tool::BoardMeasure(None))));
    // start (5,5) mm, end (17,14) mm – on the 0.1 mm snap grid: 12 x 9 mm, 15 mm direct
    let (a, b) = (Point::new(mm(5.0), mm(5.0)), Point::new(mm(17.0), mm(14.0)));
    click(&mut h, view.to_screen(a));
    assert!(matches!(h.state().tool, Some(Tool::BoardMeasure(Some(_)))));
    click(&mut h, view.to_screen(b));
    assert!(
        matches!(h.state().tool, Some(Tool::BoardMeasure(None))),
        "the tool waits for the next start point"
    );
    let ov = measure::overlays(&h.ctx, DOC);
    assert_eq!(ov.len(), 1, "one overlay");
    let m = ov[0];
    let near =
        |p: Point, q: Point| (p.x - q.x).abs() <= mm(0.001) && (p.y - q.y).abs() <= mm(0.001);
    assert!(near(m.a, a) && near(m.b, b), "the snapped clicks: {m:?}");
    assert_eq!(
        last_message(&h),
        "Measure Distance: 15mm (590.551mil) – X 12mm (472.441mil), Y 9mm (354.331mil)"
    );
    // the result window in both units
    h.get_by_label("Distance = 15mm (590.551mil)");
    h.get_by_label("X Distance = 12mm (472.441mil)");
    h.get_by_label("Y Distance = 9mm (354.331mil)");
    h.get_by_label("Copy Results").click();
    let mut copied = None;
    for _ in 0..6 {
        h.step();
        for c in &h.output().platform_output.commands {
            if let egui::OutputCommand::CopyText(t) = c {
                copied = Some(t.clone());
            }
        }
        if copied.is_some() {
            break;
        }
    }
    assert_eq!(
        copied.as_deref(),
        Some("Distance = 15mm (590.551mil)\nX Distance = 12mm (472.441mil)\nY Distance = 9mm (354.331mil)")
    );
    h.run();
    h.get_by_label("OK").click();
    h.run();
    assert!(
        h.query_by_label("Distance = 15mm (590.551mil)").is_none(),
        "OK closes the window"
    );
    // Q over the board toggles the board units (the overlay labels follow them)
    let mil0 = tr_ui::board_units_mil(&h.ctx);
    h.hover_at(view.to_screen(Point::new(mm(10.0), mm(20.0))));
    h.run();
    h.key_press(egui::Key::Q);
    h.run();
    assert_ne!(tr_ui::board_units_mil(&h.ctx), mil0, "Q toggles the units");
    // a second measurement, then Esc leaves the tool – both overlays stay
    click(&mut h, view.to_screen(Point::new(mm(3.0), mm(3.0))));
    click(&mut h, view.to_screen(Point::new(mm(3.0), mm(8.0))));
    assert_eq!(measure::overlays(&h.ctx, DOC).len(), 2);
    h.get_by_label("Distance = 5mm (196.85mil)");
    h.key_press(egui::Key::Escape); // closes the result window in front
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().tool.is_none(), "Esc leaves the tool");
    assert_eq!(measure::overlays(&h.ctx, DOC).len(), 2, "overlays stay");
    // Shift+C clears them
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::C);
    h.run();
    assert!(measure::overlays(&h.ctx, DOC).is_empty(), "Shift+C clears");
    assert_eq!(
        last_message(&h),
        "Measure Distance: 2 measurement overlay(s) cleared"
    );
    // Ctrl+M starts it again
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::M);
    h.run();
    assert!(
        matches!(h.state().tool, Some(Tool::BoardMeasure(None))),
        "Ctrl+M"
    );
}
