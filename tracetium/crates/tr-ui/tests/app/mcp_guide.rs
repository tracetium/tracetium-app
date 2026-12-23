//! Help › Connect an AI Assistant (MCP)… and Start page › Set Up an AI Assistant… open the quick guide, which names
//! the running executable; × / Esc close it.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_ui::{mcp_guide, TracetiumApp};

fn harness() -> Harness<'static, TracetiumApp> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), TracetiumApp::new());
    h.run();
    h
}

fn shown(h: &Harness<'static, TracetiumApp>, text: &str) -> bool {
    h.query_by_label_contains(text).is_some()
}

#[test]
fn help_menu_opens_the_assistant_guide_with_this_executables_path() {
    let mut h = harness();
    h.get_by_label("Help").click();
    h.run();
    h.get_by_label(mcp_guide::MENU_LABEL).click();
    h.run();
    h.run();
    assert!(shown(&h, mcp_guide::TITLE), "the guide window is open");
    let exe = std::env::current_exe().unwrap().display().to_string();
    assert!(
        shown(&h, &format!("This program: {exe}")),
        "the guide names {exe}"
    );
    assert!(h.query_by_label("Copy Claude Code command").is_some());
    assert!(h.query_by_label("Copy Claude Desktop config").is_some());
    assert!(h.query_by_label("Copy setup sentence").is_some());
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert!(!shown(&h, mcp_guide::TITLE), "Esc closes the guide");
}

#[test]
fn start_page_button_opens_the_assistant_guide() {
    let mut h = harness();
    assert!(!shown(&h, mcp_guide::TITLE));
    h.get_by_label(mcp_guide::START_LABEL).click();
    h.run();
    h.run();
    assert!(
        shown(&h, mcp_guide::TITLE),
        "the Start page button opens the guide"
    );
}
