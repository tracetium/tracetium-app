//! RUNBOOK §4g gap 12 [UX-BASE dialogs close] – every dialog closes by × and by Esc: Jump Component, About, Open Project
//! by Path, Layer Stack Manager, PCB Rules, Place Part (View Configuration is a dock tab since Q-232 ph1); Esc is consumed by the dialog in front (a
//! placement tool behind it is not cancelled by the same key press).
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_ui::TracetiumApp;

fn harness(tag: &str, doc: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-dialogs-close-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(doc);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn menu(h: &mut Harness<'static, TracetiumApp>, top: &str, item: &str) {
    h.get_by_label(top).click();
    h.run();
    h.get_by_label(item).click();
    h.run();
    h.run();
}

fn esc(h: &mut Harness<'static, TracetiumApp>) {
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
}

fn shown(h: &Harness<'static, TracetiumApp>, title: &str) -> bool {
    h.query_by_label_contains(title).is_some()
}

#[test]
fn esc_closes_every_sheet_dialog() {
    let mut h = harness("sheet", "Top.SchDoc");
    for (top, item, title) in [
        ("Help", "About Tracetium…", "About Tracetium"),
        ("Edit", "Jump Component…  J, C", "Jump Component"),
        ("Edit", "Find Text…  Ctrl+F", "Text to find"),
        ("File", "Open Project by Path…", "Open Project"),
        (
            "Project",
            "Project Options…",
            "Project Options – Demo.PrjPcb",
        ),
    ] {
        menu(&mut h, top, item);
        assert!(shown(&h, title), "{title} opened from {top} › {item}");
        esc(&mut h);
        assert!(!shown(&h, title), "Esc closes {title}");
    }
}

#[test]
fn esc_closes_every_board_dialog_and_not_the_tool_behind() {
    let mut h = harness("board", "Demo.PcbDoc");
    for (top, item, title) in [
        ("Design", "Layer Stack Manager…", "Layer Stack Manager"),
        ("Design", "Rules…", "PCB Rules and Constraints"),
    ] {
        menu(&mut h, top, item);
        assert!(shown(&h, title), "{title} opened from {top} › {item}");
        esc(&mut h);
        assert!(!shown(&h, title), "Esc closes {title}");
    }
    // a placement tool is active and a dialog is open: the first Esc closes only the dialog
    menu(&mut h, "Place", "Fill  P, F");
    assert_eq!(h.state().tool.as_ref().map(|t| t.name()), Some("Fill"));
    menu(&mut h, "Help", "About Tracetium…");
    assert!(shown(&h, "About Tracetium"));
    esc(&mut h);
    assert!(!shown(&h, "About Tracetium"), "Esc closes the dialog");
    assert_eq!(
        h.state().tool.as_ref().map(|t| t.name()),
        Some("Fill"),
        "the same Esc does not leave the tool"
    );
}
