//! Brand slice 4 (BRAND.md §6): command palette – Ctrl+Shift+P or a click on the title-row field opens it; typed words
//! filter commands, parts and nets; Enter runs the highlighted row. Synthetic sample project, no private data.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_ui::TracetiumApp;

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-palette-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn palette(h: &mut Harness<'static, TracetiumApp>, query: &str) {
    h.key_press_modifiers(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, egui::Key::P);
    h.run();
    assert!(
        h.state().palette_is_open(),
        "Ctrl+Shift+P opens the palette"
    );
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text(query);
    h.run();
}

#[test]
fn part_query_jumps_to_the_part() {
    let mut h = harness();
    palette(&mut h, "R1");
    h.get_by_label("Part R1 – Child.SchDoc");
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(!h.state().palette_is_open(), "Enter runs and closes");
    let p = h.state().project.as_ref().unwrap();
    assert_eq!(
        p.selection.get("Child.SchDoc").map(|v| v.len()),
        Some(1),
        "R1 selected"
    );
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.starts_with("Jump Component R1")),
        "{:?}",
        h.state().messages
    );
}

#[test]
fn net_query_selects_the_net_on_the_board() {
    let mut h = harness();
    palette(&mut h, "net gnd");
    h.key_press(egui::Key::Enter);
    h.run();
    let p = h.state().project.as_ref().unwrap();
    let n = p.board_selection.values().map(|v| v.len()).sum::<usize>();
    assert!(n > 0, "GND copper selected: {:?}", h.state().messages);
    assert!(
        h.state().messages.iter().any(|m| m.starts_with("Net GND:")),
        "{:?}",
        h.state().messages
    );
}

#[test]
fn command_query_runs_the_menu_command_and_escape_closes() {
    let mut h = harness();
    palette(&mut h, "home");
    h.get_by_label("View › Home");
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(!h.state().palette_is_open(), "Esc closes");
    // the title-row field opens it too; Theme › Light runs like the View menu item
    h.get_by_label("Command palette").click();
    h.run();
    assert!(h.state().palette_is_open());
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text("theme light");
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(h.ctx.theme(), egui::Theme::Light);
}
