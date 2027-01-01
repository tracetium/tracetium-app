//! Q-232 ph1 (D-112, owner click-through 2026-11-21 §14): View Configuration is a dock tab, not a window – L on a
//! board opens it beside Properties, a second L brings it to the front, View › Panels lists it with a check mark and
//! closes it; its content follows the board document drawn last; without a board it says so.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_ui::{Tab, TracetiumApp};

fn dir(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "tr-ui-viewcfg-tab-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ))
}

fn harness(app: TracetiumApp) -> Harness<'static, TracetiumApp> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn panels_entry(h: &mut Harness<'static, TracetiumApp>) {
    h.get_by_label("View").click();
    h.run();
    h.get_by_label("Panels › View Configuration").click();
    h.run();
    h.run();
}

fn hover_board(h: &mut Harness<'static, TracetiumApp>, doc: &str) {
    let pos = {
        let view = *h.state().project.as_ref().unwrap().views.get(doc).unwrap();
        view.to_screen(Point::new(mil(1000.0), mil(1000.0)))
    };
    h.hover_at(pos);
    h.run();
}

fn same_leaf(app: &TracetiumApp, a: &Tab, b: &Tab) -> bool {
    match (app.dock().find_tab(a), app.dock().find_tab(b)) {
        (Some(x), Some(y)) => x.surface == y.surface && x.node == y.node,
        _ => false,
    }
}

#[test]
fn l_opens_the_tab_beside_properties_a_second_l_focuses_it_and_view_panels_closes_it() {
    let prj = tr_io_refeda::sample::write_sample_project(&dir("open")).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = harness(app);
    assert!(
        !h.state().open_tabs().contains(&Tab::ViewConfiguration),
        "not in the default layout"
    );
    hover_board(&mut h, "Demo.PcbDoc");
    h.key_press(egui::Key::L);
    h.run();
    h.run();
    h.get_by_label("View Configuration tab");
    assert!(
        same_leaf(h.state(), &Tab::ViewConfiguration, &Tab::Properties),
        "docked as a tab beside Properties: {:?}",
        h.state().dock()
    );
    assert!(tr_ui::layout_ok(h.state().dock()));
    h.get_by_label("All On");
    // Properties to the front, then L again → View Configuration is the shown tab again (not a second one)
    h.get_by_label("Properties tab").click();
    h.run();
    h.run();
    assert!(
        h.query_by_label("All On").is_none(),
        "Properties is in front"
    );
    hover_board(&mut h, "Demo.PcbDoc");
    h.key_press(egui::Key::L);
    h.run();
    h.run();
    h.get_by_label("All On");
    let n = h
        .state()
        .open_tabs()
        .iter()
        .filter(|t| **t == Tab::ViewConfiguration)
        .count();
    assert_eq!(n, 1, "one View Configuration tab");
    // View › Panels shows it checked; the entry closes it
    panels_entry(&mut h);
    assert!(
        h.query_by_label("View Configuration tab").is_none(),
        "closed"
    );
    assert!(!h.state().open_tabs().contains(&Tab::ViewConfiguration));
    // the entry opens it again, beside Properties
    panels_entry(&mut h);
    h.get_by_label("View Configuration tab");
    assert!(same_leaf(
        h.state(),
        &Tab::ViewConfiguration,
        &Tab::Properties
    ));
    assert_eq!(
        h.state().messages,
        [format!("[Warning] {}", tr_ui::EDITOR_BETA_WARNING)]
    );
}

#[test]
fn without_a_board_the_tab_says_so() {
    let prj = tr_io_refeda::sample::write_sample_project(&dir("noboard")).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = harness(app);
    panels_entry(&mut h);
    h.get_by_label("View Configuration tab");
    h.get_by_label("No board document is active");
    assert!(h.query_by_label("All On").is_none());
}

#[test]
fn the_tab_works_on_the_board_drawn_last() {
    let d = dir("two");
    let _ = tr_io_refeda::sample::write_sample_project(&d).unwrap();
    std::fs::copy(d.join("Demo.PcbDoc"), d.join("Second.PcbDoc")).unwrap();
    let prj = d.join("Two.PrjPcb");
    std::fs::write(
        &prj,
        "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=Demo.PcbDoc\r\n[Document2]\r\nDocumentPath=Second.PcbDoc\r\n",
    )
    .unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    app.open_document("Second.PcbDoc");
    let mut h = harness(app);
    h.run();
    assert_eq!(h.state().active_board.as_deref(), Some("Second.PcbDoc"));
    panels_entry(&mut h);
    h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Multi-Layer")
        .click();
    h.run();
    h.run();
    let hidden = |h: &Harness<'static, TracetiumApp>, doc: &str| {
        h.state()
            .project
            .as_ref()
            .unwrap()
            .layers
            .get(doc)
            .is_some_and(|s| s.hidden.contains(&tr_model::Layer::MultiLayer))
    };
    assert!(
        hidden(&h, "Second.PcbDoc"),
        "the focused board loses the layer"
    );
    assert!(!hidden(&h, "Demo.PcbDoc"), "the other board keeps it");
    // the other board to the front → the same tab now works on it
    h.get_by_label("Demo.PcbDoc tab").click();
    h.run();
    h.run();
    assert_eq!(h.state().active_board.as_deref(), Some("Demo.PcbDoc"));
    h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Multi-Layer")
        .click();
    h.run();
    h.run();
    assert!(hidden(&h, "Demo.PcbDoc"), "now the other board loses it");
}

/// Two layers of a pair on one line can be wider than the panel: they scroll sideways, the fields below stay in view.
#[test]
fn a_wide_pair_of_layers_leaves_the_colour_fields_in_the_panel() {
    let prj = tr_io_refeda::sample::write_sample_project(&dir("wide")).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = harness(app);
    panels_entry(&mut h);
    let pair = h.get_by_label("Component Layer Pairs").rect();
    h.get_by_label("System Colours").click();
    h.run();
    h.run();
    let label = h.get_by_label("Board Area Background").rect();
    let fields: Vec<egui::Rect> = h
        .get_all_by_role(egui::accesskit::Role::TextInput)
        .map(|n| n.rect())
        .filter(|r| r.left() > pair.left() && r.top() >= label.top() - 4.0)
        .collect();
    assert!(!fields.is_empty(), "the colour fields are shown");
    for r in fields {
        assert!(r.right() <= 1280.0, "a field leaves the window: {r:?}");
    }
}
