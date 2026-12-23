//! Brand item 4 (BRAND.md §5, Workspace v2): Messages panel – tabs Messages · Compile log · Find results, severity chips
//! with counts, "Filter messages" field, columns Code · Description · Document · Location (mm) · Source.
//! Synthetic sample project; D-049: nothing is checked until the user runs a check.
use egui_kittest::kittest::{By, Queryable};
use egui_kittest::Harness;
use tr_ui::TracetiumApp;

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-msgs-{}-{:?}",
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
    h.run();
    h
}

fn has(h: &Harness<'static, TracetiumApp>, t: &str) -> bool {
    h.query_all(By::new().label_contains(t)).next().is_some()
}

const LINES: [&str; 5] = [
    "Design Rule Check Demo.PcbDoc: 1 clearance, 0 board-edge violations (3 ms)",
    "[Clearance] Top Layer: Track – Pad 0.100 mm < 0.200 mm at (12.500, -3.250) mm",
    "Validate Demo: 2 sheets, 10 nets, 2 violations",
    "[Error] Floating input pin: U1-3 (Child.SchDoc)",
    "[Warning] Off-grid object: Net Label A (Top.SchDoc)",
];

#[test]
fn columns_chips_and_counts() {
    let mut h = harness();
    h.get_by_label("No messages"); // nothing runs by itself
    h.state_mut().messages = LINES.iter().map(|s| s.to_string()).collect();
    h.run();
    h.run();
    for c in ["Code", "Description", "Document", "Location (mm)", "Source"] {
        h.get_by_label(c);
    }
    h.get_by_label("All 5");
    h.get_by_label("Errors 2");
    h.get_by_label("Warnings 1");
    h.get_by_label("Info 2");
    // rows keep the message line as their name (ui-scripts look for message text)
    h.get_by_label(LINES[1]);
    h.get_by_label(LINES[4]);
    // the columns read from the lines
    let rows = tr_ui::messages::rows(&h.state().messages);
    assert_eq!(rows[1].location, Some((12.5, -3.25)));
    assert_eq!(rows[1].document, "Demo.PcbDoc");
    assert_eq!(rows[3].code, "ERC-001");
    assert_eq!(rows[4].document, "Top.SchDoc");
}

#[test]
fn chip_filter_text_filter_and_tabs() {
    let mut h = harness();
    h.state_mut().messages = LINES.iter().map(|s| s.to_string()).collect();
    h.run();
    h.get_by_label("Errors 2").click();
    h.run();
    h.run();
    assert!(has(&h, "Floating input pin"));
    assert!(
        !has(&h, "Off-grid object"),
        "warning hidden by the Errors chip"
    );
    assert!(!has(&h, "Validate Demo"), "info hidden by the Errors chip");
    h.get_by_label("All 5").click();
    h.run();
    h.get_by_label("Filter messages").click();
    h.run();
    h.get_by_label("Filter messages").type_text("top.sch");
    h.run();
    h.run();
    assert!(has(&h, "Off-grid object"));
    assert!(
        !has(&h, "Floating input pin"),
        "text filter over the columns"
    );
    // Compile log = the raw lines (text filter still applies)
    h.get_by_label("Compile log").click();
    h.run();
    h.run();
    assert_eq!(
        tr_ui::messages::state(&h.ctx).tab,
        tr_ui::messages::PanelTab::CompileLog
    );
    assert!(has(&h, "[Warning] Off-grid object"));
    // Find results: only lines of palette searches
    h.get_by_label("Find results").click();
    h.run();
    h.run();
    assert!(!has(&h, "Off-grid object"));
}

#[test]
fn a_real_validate_fills_the_table() {
    let mut h = harness();
    h.state_mut().validate();
    h.run();
    h.run();
    let n = h.state().messages.len();
    assert!(n > 0);
    h.get_by_label(&format!("All {n}"));
    let rows = tr_ui::messages::rows(&h.state().messages);
    assert_eq!(rows[0].source, "ERC");
    assert!(rows.iter().skip(1).all(|r| r.source == "ERC"));
}
