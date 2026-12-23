//! Owner click-test #2 item 1: Start page closable / re-openable, documents stay in the document area.
use egui_dock::{DockState, NodeIndex};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_ui::{layout_ok, Tab, TracetiumApp};

fn harness() -> Harness<'static, TracetiumApp> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), TracetiumApp::new());
    h.run();
    h
}

fn project() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-layout-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    tr_io_refeda::sample::write_sample_project(&dir).unwrap()
}

fn ctrl_f4(h: &mut Harness<'static, TracetiumApp>) {
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::F4);
    h.run();
}

fn menu(h: &mut Harness<'static, TracetiumApp>, top: &str, item: &str) {
    h.get_by_label(top).click();
    h.run();
    h.get_by_label(item).click();
    h.run();
}

/// Leaf (main surface node) holding this tab.
fn leaf_of(app: &TracetiumApp, t: &Tab) -> Option<NodeIndex> {
    app.dock()
        .find_tab(t)
        .filter(|p| p.surface.is_main())
        .map(|p| p.node)
}

#[test]
fn layout_rule_rejects_documents_in_panel_areas() {
    assert!(layout_ok(&TracetiumApp::default_layout()));
    // a document dropped into the Projects leaf
    let mut d = TracetiumApp::default_layout();
    let (n, _) = d.main_surface().find_tab(&Tab::Projects).unwrap();
    d.main_surface_mut()[n].append_tab(Tab::Document("A.SchDoc".into()));
    assert!(!layout_ok(&d));
    // a panel dropped into the Start leaf
    let mut d = TracetiumApp::default_layout();
    let (n, _) = d.main_surface().find_tab(&Tab::Start).unwrap();
    d.main_surface_mut()[n].append_tab(Tab::Messages);
    assert!(!layout_ok(&d));
    // a document split next to the document area: fine
    let mut d = TracetiumApp::default_layout();
    let (n, _) = d.main_surface().find_tab(&Tab::Start).unwrap();
    d.main_surface_mut()
        .split_right(n, 0.5, vec![Tab::Document("A.SchDoc".into())]);
    assert!(layout_ok(&d));
    // a document split next to the Projects panel (outside the document area): rejected
    let mut d = TracetiumApp::default_layout();
    let (n, _) = d.main_surface().find_tab(&Tab::Projects).unwrap();
    d.main_surface_mut()
        .split_below(n, 0.5, vec![Tab::Document("A.SchDoc".into())]);
    assert!(!layout_ok(&d));
    // a document in a floating window: rejected
    let mut d = TracetiumApp::default_layout();
    d.add_window(vec![Tab::Document("A.SchDoc".into())]);
    assert!(!layout_ok(&d));
    // only panels: fine
    assert!(layout_ok(&DockState::new(vec![Tab::Projects])));
}

#[test]
fn start_page_closes_with_ctrl_f4_and_view_home_reopens_it_in_the_document_area() {
    let mut h = harness();
    let start_leaf = leaf_of(h.state(), &Tab::Start).unwrap();
    ctrl_f4(&mut h);
    assert!(
        !h.state().open_tabs().contains(&Tab::Start),
        "Ctrl+F4 closes Start"
    );
    assert!(h.query_all_by_label("Open a Project…").next().is_none());
    menu(&mut h, "View", "Home");
    assert!(h.state().open_tabs().contains(&Tab::Start));
    h.get_by_label("Open a Project…");
    // re-created where the default layout has it: above Messages, not next to a panel
    let leaf = leaf_of(h.state(), &Tab::Start).unwrap();
    assert_eq!(leaf, start_leaf, "Start back in the centre");
    assert!(layout_ok(h.state().dock()));
    // Window › Close Document closes it as well, Window › Home re-opens it
    menu(&mut h, "Window", "Close Document  Ctrl+F4");
    assert!(!h.state().open_tabs().contains(&Tab::Start));
    menu(&mut h, "Window", "Home");
    assert!(h.state().open_tabs().contains(&Tab::Start));
}

#[test]
fn documents_open_in_the_document_area_even_after_start_was_closed() {
    let prj = project();
    let mut h = harness();
    h.state_mut().open_project(&prj).unwrap();
    h.run();
    ctrl_f4(&mut h); // close Start → no document leaf left
    assert!(!h.state().open_tabs().contains(&Tab::Start));
    let doc = h
        .state()
        .project
        .as_ref()
        .unwrap()
        .project
        .documents
        .iter()
        .find(|d| d.path.ends_with(".SchDoc"))
        .unwrap()
        .path
        .clone();
    h.state_mut().open_document(&doc);
    h.run();
    let t = Tab::Document(doc.clone());
    let leaf = leaf_of(h.state(), &t).expect("document in the main surface");
    for p in [Tab::Projects, Tab::Properties, Tab::Messages] {
        assert_ne!(
            leaf_of(h.state(), &p),
            Some(leaf),
            "{p:?} shares the document leaf"
        );
    }
    assert!(layout_ok(h.state().dock()));
    // View › Home now opens Start next to the document
    menu(&mut h, "View", "Home");
    assert_eq!(leaf_of(h.state(), &Tab::Start), Some(leaf));
    // closing / re-opening a panel never puts it into the document area
    menu(&mut h, "View", "Panels › Properties");
    menu(&mut h, "View", "Panels › Properties");
    assert!(h.state().open_tabs().contains(&Tab::Properties));
    assert_ne!(leaf_of(h.state(), &Tab::Properties), Some(leaf));
    assert!(layout_ok(h.state().dock()));
}

#[test]
fn dragging_the_start_tab_onto_the_projects_panel_snaps_back() {
    let mut h = harness();
    // find the Start tab caption: the top of the centre leaf (Projects takes the left 18 %)
    let tab = egui::pos2(1280.0 * 0.18 + 30.0, 38.0);
    let target = egui::pos2(110.0, 400.0); // middle of the Projects panel
    h.hover_at(tab);
    h.run();
    h.event(egui::Event::PointerButton {
        pos: tab,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.step();
    for i in 1..=20 {
        let f = i as f32 / 20.0;
        h.hover_at(tab + (target - tab) * f);
        h.step();
    }
    h.event(egui::Event::PointerButton {
        pos: target,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run_steps(4);
    assert!(layout_ok(h.state().dock()), "{:?}", h.state().dock());
    assert_ne!(
        leaf_of(h.state(), &Tab::Start),
        leaf_of(h.state(), &Tab::Projects),
        "Start must not dock into the Projects panel"
    );
}
