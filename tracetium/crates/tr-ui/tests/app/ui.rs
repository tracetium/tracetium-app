//! Headless UI tests through the AccessKit tree (egui_kittest) – the same `TracetiumApp::ui` the binary runs.
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_ui::{AppRequest, Tab, TracetiumApp, MENUS};

fn harness() -> Harness<'static, TracetiumApp> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), TracetiumApp::new());
    h.run();
    h
}

#[test]
fn window_has_menu_bar_and_docked_panels() {
    let h = harness();
    for m in MENUS {
        h.get_by_label(m);
    }
    // panel contents (egui_dock paints the tab captions itself; the AccessKit tree carries the panel contents)
    for t in [
        "No project in the workspace",
        "Nothing selected",
        "No messages",
        "Tracetium",
    ] {
        assert!(
            h.query_all_by_label(t).next().is_some(),
            "panel content {t:?} missing"
        );
    }
    assert_eq!(h.state().open_tabs().len(), 4);
    h.get_by_label("No messages"); // D-049: nothing runs by itself
}

#[test]
fn file_exit_requests_exit() {
    let mut h = harness();
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Exit").click();
    h.run();
    assert_eq!(h.state().requests, vec![AppRequest::Exit]);
}

#[test]
fn view_menu_toggles_messages_panel_and_reset_restores() {
    let mut h = harness();
    h.get_by_label("View").click();
    h.run();
    h.get_by_label("Panels › Messages").click();
    h.run();
    assert!(!h.state().open_tabs().contains(&Tab::Messages));
    h.get_by_label("Window").click();
    h.run();
    h.get_by_label("Reset Layout").click();
    h.run();
    assert!(h.state().open_tabs().contains(&Tab::Messages));
}

#[test]
fn help_about_shows_version_and_licence() {
    let mut h = harness();
    h.get_by_label("Help").click();
    h.run();
    h.get_by_label("About Tracetium…").click();
    h.run();
    h.get_by_label("Licence: MIT OR Apache-2.0");
}

// ---------- R1: project, document tabs, Ctrl+double-click on a sheet symbol ----------

/// Synthetic two-sheet project: Top.SchDoc has a sheet symbol (100,500)-(300,400) pointing to Child.SchDoc.
pub(crate) fn synthetic_project() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-test-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    tr_io_refeda::sample::write_sample_project(&dir).unwrap()
}

fn double_click_at(
    h: &mut Harness<'static, TracetiumApp>,
    pos: egui::Pos2,
    modifiers: egui::Modifiers,
) {
    h.hover_at(pos);
    h.run();
    // let > 0.6 s pass so earlier clicks do not turn this into a triple click
    h.run_steps(150);
    h.event(egui::Event::ModifiersChanged(modifiers));
    for pressed in [true, false, true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        });
    }
    h.step();
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run();
}

#[test]
fn file_open_project_lists_documents_and_double_click_opens_a_sheet() {
    let prj = synthetic_project();
    let mut h = harness();
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Open Project…").click();
    h.run();
    let input = h.get_by_role(egui::accesskit::Role::TextInput);
    input.focus();
    h.run();
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text(prj.to_str().unwrap());
    h.run();
    h.get_by_label("Open").click();
    h.run();
    assert!(
        h.state().project.is_some(),
        "messages: {:?}",
        h.state().messages
    );
    // Projects panel (and the Start page's recent link)
    assert!(h.query_all_by_label("Demo.PrjPcb").count() >= 1);
    let top = h.get_by_label("Top.SchDoc").rect().center();
    double_click_at(&mut h, top, egui::Modifiers::NONE);
    h.run();
    assert!(h
        .state()
        .open_tabs()
        .contains(&Tab::Document("Top.SchDoc".into())));
    let st = h
        .state()
        .last_paint
        .get("Top.SchDoc")
        .copied()
        .unwrap_or_default();
    assert!(st.objects >= 3, "sheet drawn: {st:?}");
}

#[test]
fn ctrl_double_click_on_sheet_symbol_opens_the_child_sheet() {
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    // centre of the sheet symbol on screen
    let view = *h
        .state()
        .project
        .as_ref()
        .unwrap()
        .views
        .get("Top.SchDoc")
        .expect("view after first frame");
    let center = view.to_screen(tr_model::units::Point::new(
        tr_model::units::mil(2000.0),
        tr_model::units::mil(4500.0),
    ));
    double_click_at(&mut h, center, egui::Modifiers::NONE);
    assert!(
        !h.state()
            .open_tabs()
            .contains(&Tab::Document("Child.SchDoc".into())),
        "plain double-click must not descend"
    );
    let sheet = h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
        .as_ref()
        .unwrap()
        .sheet
        .clone();
    assert_eq!(
        tr_ui::project::sheet_symbol_target(&sheet, view.to_world(center)).as_deref(),
        Some("Child.SchDoc")
    );
    double_click_at(&mut h, center, egui::Modifiers::CTRL);
    assert!(
        h.state()
            .open_tabs()
            .contains(&Tab::Document("Child.SchDoc".into())),
        "Ctrl+double-click opens the child"
    );
    assert!(h
        .state()
        .last_paint
        .get("Child.SchDoc")
        .is_some_and(|s| s.objects >= 2));
    assert_eq!(
        h.state().messages,
        [format!("[Warning] {}", tr_ui::EDITOR_BETA_WARNING)]
    );
}

#[test]
fn board_document_opens_from_the_projects_panel_and_draws() {
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let at = h.get_by_label("Demo.PcbDoc").rect().center();
    double_click_at(&mut h, at, egui::Modifiers::NONE);
    assert!(h
        .state()
        .open_tabs()
        .contains(&Tab::Document("Demo.PcbDoc".into())));
    let st = h
        .state()
        .last_paint
        .get("Demo.PcbDoc")
        .copied()
        .unwrap_or_default();
    assert!(st.objects > 0 && st.shapes >= 2, "board drawn: {st:?}");
    assert_eq!(
        h.state().messages,
        [format!("[Warning] {}", tr_ui::EDITOR_BETA_WARNING)]
    );
}

#[test]
fn projects_panel_shows_the_sheet_hierarchy() {
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let (top, children) = app.project.as_mut().unwrap().hierarchy();
    assert_eq!(
        top,
        vec!["Top.SchDoc".to_string()],
        "Child is under Top, not top-level"
    );
    assert_eq!(children["Top.SchDoc"], vec!["Child.SchDoc".to_string()]);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.get_by_label("Source Documents");
    let top_y = h.get_by_label("Top.SchDoc").rect().left();
    let child_x = h.get_by_label("Child.SchDoc").rect().left();
    assert!(
        child_x > top_y + 5.0,
        "child indented under its parent ({child_x} vs {top_y})"
    );
    h.get_by_label("Demo.PcbDoc");
}

/// Board layers (R1): layer tabs under the board, View › View Configuration… with one checkbox per layer, All On,
/// single-layer mode (Shift+S) – each changes what is drawn.
#[test]
fn board_layer_tabs_view_configuration_and_single_layer_mode() {
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let at = h.get_by_label("Demo.PcbDoc").rect().center();
    double_click_at(&mut h, at, egui::Modifiers::NONE);
    let shapes = |h: &Harness<'static, TracetiumApp>| h.state().last_paint["Demo.PcbDoc"].shapes;
    assert_eq!(
        shapes(&h),
        3,
        "Top Layer + Bottom Layer (GND pour) + Multi-Layer meshes"
    );
    // layer tabs
    h.get_by_label("Top Layer");
    h.get_by_label("Multi-Layer").click();
    h.run();
    let doc = "Demo.PcbDoc".to_string();
    assert_eq!(
        h.state().project.as_ref().unwrap().layers[&doc].current,
        Some(tr_model::Layer::MultiLayer),
        "clicking a layer tab makes it the active layer"
    );
    // View › View Configuration… → uncheck Multi-Layer
    h.get_by_label("View").click();
    h.run();
    h.get_by_label("View Configuration…  L").click();
    h.run();
    // Q-232 ph1: a dock tab beside Properties
    h.get_by_label("View Configuration tab");
    h.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Multi-Layer")
        .click();
    h.run();
    assert_eq!(shapes(&h), 2, "hidden layer is not drawn");
    h.get_by_label("All On").click();
    h.run();
    assert_eq!(shapes(&h), 3);
    // single-layer mode (Shift+S over the board) – only the active layer
    let board_center = egui::pos2(640.0, 380.0);
    h.hover_at(board_center);
    h.run();
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::S);
    h.run();
    assert!(h.state().project.as_ref().unwrap().layers[&doc].single);
    assert_eq!(
        shapes(&h),
        1,
        "single layer mode draws the active layer only"
    );
    assert_eq!(
        h.state().messages,
        [format!("[Warning] {}", tr_ui::EDITOR_BETA_WARNING)]
    );
}

// ---------- R2: select, drag (one undo step), undo / redo, save ----------

fn drag(h: &mut Harness<'static, TracetiumApp>, from: egui::Pos2, to: egui::Pos2) {
    h.hover_at(from);
    h.run();
    h.run_steps(150);
    h.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.step();
    for k in 1..=10 {
        let t = k as f32 / 10.0;
        h.event(egui::Event::PointerMoved(from + (to - from) * t));
        h.step();
    }
    h.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
}

/// Select the sheet symbol by clicking it, drag it 1000 mil right (snapped to the grid), undo / redo with
/// Ctrl+Z / Ctrl+Y, Edit menu labels, File › Save writes the file; reopening shows the moved symbol; the tab is marked
/// dirty until saved; Properties shows the selected object.
#[test]
fn schematic_select_drag_undo_redo_and_save() {
    use tr_model::sch::SchKind;
    use tr_model::units::{mil, Point};
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let sym_at = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
            .as_ref()
            .unwrap()
            .sheet
            .objects
            .iter()
            .find(|o| o.kind == SchKind::SheetSymbol)
            .unwrap()
            .location
    };
    let p0 = sym_at(&h);
    let view = *h
        .state()
        .project
        .as_ref()
        .unwrap()
        .views
        .get("Top.SchDoc")
        .unwrap();
    let from = view.to_screen(Point::new(mil(2000.0), mil(4500.0)));
    // click selects
    h.hover_at(from);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    let sel = h.state().project.as_ref().unwrap().selection["Top.SchDoc"].clone();
    assert_eq!(sel.len(), 1, "one object selected");
    h.get_by_label("Sheet Symbol"); // Properties panel
                                    // drag 1000 mil (+ a bit, snaps to the grid)
    let to = view.to_screen(Point::new(mil(3030.0), mil(4500.0)));
    drag(&mut h, from, to);
    let p1 = sym_at(&h);
    assert_eq!(
        p1 - p0,
        Point::new(mil(1000.0), 0),
        "moved by the snapped delta"
    );
    assert!(h.state().project.as_ref().unwrap().is_dirty("Top.SchDoc"));
    assert_eq!(
        tr_ui::tab_label(
            &Tab::Document("Top.SchDoc".into()),
            h.state().project.as_ref()
        ),
        "Top.SchDoc *"
    );
    // undo / redo by keyboard (pointer over the sheet)
    h.hover_at(from);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(sym_at(&h), p0, "Ctrl+Z: one step undoes the whole drag");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Y);
    h.run();
    assert_eq!(sym_at(&h), p1, "Ctrl+Y redoes it");
    // Edit menu shows the step
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Undo Move  Ctrl+Z");
    h.key_press(egui::Key::Escape);
    h.run();
    // File › Save
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(
        !h.state().project.as_ref().unwrap().is_dirty("Top.SchDoc"),
        "{:?}",
        h.state().messages
    );
    assert!(h.state().messages.iter().any(|m| m.starts_with("Saved ")));
    let file = prj.parent().unwrap().join("Top.SchDoc");
    let back = tr_io_refeda::schdoc::read_schdoc(&file).unwrap();
    let q = back
        .objects
        .iter()
        .find(|o| o.kind == SchKind::SheetSymbol)
        .unwrap()
        .location;
    assert_eq!(q, p1, "the saved file has the moved sheet symbol");
}

/// Delete key removes the selection with its children as one undo step.
#[test]
fn schematic_delete_key_and_undo() {
    use tr_model::sch::SchKind;
    use tr_model::units::{mil, Point};
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let n_sym = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
            .as_ref()
            .unwrap()
            .sheet
            .of_kind(SchKind::SheetSymbol)
            .count()
    };
    assert_eq!(n_sym(&h), 1);
    let view = *h
        .state()
        .project
        .as_ref()
        .unwrap()
        .views
        .get("Top.SchDoc")
        .unwrap();
    let at = view.to_screen(Point::new(mil(2000.0), mil(4500.0)));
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
    h.key_press(egui::Key::Delete);
    h.run();
    assert_eq!(n_sym(&h), 0, "deleted");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(n_sym(&h), 1, "undo brings it back");
}

pub(crate) fn click(
    h: &mut Harness<'static, TracetiumApp>,
    at: egui::Pos2,
    button: egui::PointerButton,
) {
    h.hover_at(at);
    h.run();
    h.run_steps(150); // no double click with the previous one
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

/// Place › Wire (orthogonal corner inserted, right-click ends the wire, Esc leaves the tool), P + N net label,
/// undo of a placement, File › Save keeps the new objects.
#[test]
fn place_wire_and_net_label_then_save() {
    use tr_model::sch::SchKind;
    use tr_model::units::{mil, Point};
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let count = |h: &Harness<'static, TracetiumApp>, k: SchKind| {
        h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
            .as_ref()
            .unwrap()
            .sheet
            .of_kind(k)
            .count()
    };
    let (w0, l0) = (count(&h, SchKind::Wire), count(&h, SchKind::NetLabel));
    let view = *h
        .state()
        .project
        .as_ref()
        .unwrap()
        .views
        .get("Top.SchDoc")
        .unwrap();
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Wire  P, W").click();
    h.run();
    assert!(matches!(h.state().tool, Some(tr_ui::Tool::Wire(_))));
    click(&mut h, at(6000.0, 6000.0), egui::PointerButton::Primary);
    click(&mut h, at(8000.0, 7000.0), egui::PointerButton::Primary);
    click(&mut h, at(8000.0, 7000.0), egui::PointerButton::Secondary);
    assert_eq!(
        count(&h, SchKind::Wire),
        w0 + 1,
        "right-click finishes the wire"
    );
    let w = h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
        .as_ref()
        .unwrap()
        .sheet
        .of_kind(SchKind::Wire)
        .last()
        .unwrap()
        .points
        .clone();
    assert_eq!(
        w,
        vec![
            Point::new(mil(6000.0), mil(6000.0)),
            Point::new(mil(8000.0), mil(6000.0)),
            Point::new(mil(8000.0), mil(7000.0))
        ],
        "orthogonal corner inserted, points on the grid"
    );
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().tool.is_none(), "Esc leaves the tool");
    // P, N → net label tool
    h.hover_at(at(5000.0, 5000.0));
    h.run();
    h.key_press(egui::Key::P);
    h.run();
    h.key_press(egui::Key::N);
    h.run();
    assert_eq!(h.state().tool, Some(tr_ui::Tool::NetLabel));
    click(&mut h, at(6500.0, 6000.0), egui::PointerButton::Primary);
    click(&mut h, at(7000.0, 6000.0), egui::PointerButton::Primary);
    assert_eq!(count(&h, SchKind::NetLabel), l0 + 2);
    h.key_press(egui::Key::Escape);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        count(&h, SchKind::NetLabel),
        l0 + 1,
        "undo removes the last placement"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let back =
        tr_io_refeda::schdoc::read_schdoc(&prj.parent().unwrap().join("Top.SchDoc")).unwrap();
    assert_eq!(back.of_kind(SchKind::Wire).count(), w0 + 1);
    assert_eq!(back.of_kind(SchKind::NetLabel).count(), l0 + 1);
    assert_eq!(
        back.header.get("Weight"),
        Some(back.objects.len().to_string().as_str())
    );
}

/// Place › Bus (orthogonal, right-click ends it), P, U bus entry (Space turns it), undo / redo, File › Save writes
/// record 26 / 37 and they read back with the placed geometry.
#[test]
fn place_bus_and_bus_entry_then_save() {
    use tr_model::sch::SchKind;
    use tr_model::units::{mil, Point};
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let sheet = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
            .as_ref()
            .unwrap()
            .sheet
            .clone()
    };
    let (b0, e0) = (
        sheet(&h).of_kind(SchKind::Bus).count(),
        sheet(&h).of_kind(SchKind::BusEntry).count(),
    );
    let view = *h
        .state()
        .project
        .as_ref()
        .unwrap()
        .views
        .get("Top.SchDoc")
        .unwrap();
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Bus  P, B").click();
    h.run();
    assert!(matches!(h.state().tool, Some(tr_ui::Tool::Bus(_))));
    click(&mut h, at(5000.0, 4000.0), egui::PointerButton::Primary);
    click(&mut h, at(7000.0, 5000.0), egui::PointerButton::Primary);
    click(&mut h, at(7000.0, 5000.0), egui::PointerButton::Secondary);
    assert_eq!(
        sheet(&h).of_kind(SchKind::Bus).count(),
        b0 + 1,
        "right-click finishes the bus"
    );
    let bus = sheet(&h)
        .of_kind(SchKind::Bus)
        .last()
        .unwrap()
        .points
        .clone();
    assert_eq!(
        bus,
        vec![
            Point::new(mil(5000.0), mil(4000.0)),
            Point::new(mil(7000.0), mil(4000.0)),
            Point::new(mil(7000.0), mil(5000.0))
        ]
    );
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().tool.is_none());
    // P, U → bus entry; Space turns it 90° CCW before the click
    h.hover_at(at(4000.0, 3000.0));
    h.run();
    h.key_press(egui::Key::P);
    h.run();
    h.key_press(egui::Key::U);
    h.run();
    assert_eq!(h.state().tool, Some(tr_ui::Tool::BusEntry(0)));
    click(&mut h, at(5500.0, 4000.0), egui::PointerButton::Primary);
    h.key_press(egui::Key::Space);
    h.run();
    click(&mut h, at(6000.0, 4000.0), egui::PointerButton::Primary);
    h.key_press(egui::Key::Escape);
    h.run();
    let es: Vec<_> = sheet(&h)
        .of_kind(SchKind::BusEntry)
        .skip(e0)
        .cloned()
        .collect();
    assert_eq!(es.len(), 2);
    assert_eq!(es[0].location, Point::new(mil(5500.0), mil(4000.0)));
    assert_eq!(es[0].corner, Some(Point::new(mil(5600.0), mil(4100.0))));
    assert_eq!(
        es[1].corner,
        Some(Point::new(mil(5900.0), mil(4100.0))),
        "Space turned the entry"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(sheet(&h).of_kind(SchKind::BusEntry).count(), e0 + 1, "undo");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Y);
    h.run();
    assert_eq!(sheet(&h).of_kind(SchKind::BusEntry).count(), e0 + 2, "redo");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let back =
        tr_io_refeda::schdoc::read_schdoc(&prj.parent().unwrap().join("Top.SchDoc")).unwrap();
    assert_eq!(back.of_kind(SchKind::Bus).count(), b0 + 1);
    assert_eq!(back.of_kind(SchKind::Bus).last().unwrap().points, bus);
    let be: Vec<_> = back.of_kind(SchKind::BusEntry).skip(e0).collect();
    assert_eq!(be.len(), 2);
    assert_eq!(be[1].location, Point::new(mil(6000.0), mil(4000.0)));
    assert_eq!(be[1].corner, Some(Point::new(mil(5900.0), mil(4100.0))));
}

/// Ctrl+C / Ctrl+V copies the selection with its children; the pasted copy is saved with correct owner indices.
#[test]
fn copy_paste_sheet_symbol_and_save() {
    use tr_model::sch::SchKind;
    use tr_model::units::{mil, Point};
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let view = *h
        .state()
        .project
        .as_ref()
        .unwrap()
        .views
        .get("Top.SchDoc")
        .unwrap();
    click(
        &mut h,
        view.to_screen(Point::new(mil(2000.0), mil(4500.0))),
        egui::PointerButton::Primary,
    );
    h.event(egui::Event::Copy);
    h.run();
    h.hover_at(view.to_screen(Point::new(mil(7000.0), mil(3000.0))));
    h.run();
    h.event(egui::Event::Paste(String::new()));
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let back =
        tr_io_refeda::schdoc::read_schdoc(&prj.parent().unwrap().join("Top.SchDoc")).unwrap();
    let syms: Vec<_> = back.of_kind(SchKind::SheetSymbol).collect();
    assert_eq!(syms.len(), 2, "pasted copy saved");
    for s in &syms {
        assert!(
            back.children(s.id)
                .any(|c| c.kind == SchKind::SheetFileName),
            "children follow their symbol"
        );
    }
    let u: Vec<_> = syms
        .iter()
        .map(|s| s.props.get("UniqueID").map(|x| x.to_string()))
        .collect();
    if u[0].is_some() {
        assert_ne!(u[0], u[1], "fresh unique id");
    }
}

/// Place › Part… loads the library next to the project, places RES twice at the cursor (one undo step each), the
/// pins are live for Validate, and the saved sheet holds the parts.
#[test]
fn place_part_from_library() {
    use tr_model::sch::SchKind;
    use tr_model::units::{mil, Point};
    let prj = synthetic_project();
    tr_io_refeda::sample::write_sample_schlib(&prj.parent().unwrap().join("Sample.SchLib"))
        .unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Part…  P, P").click();
    h.run();
    h.get_by_label("Place Part");
    h.get_by_label("RES").click();
    h.run();
    h.get_by_label("OK").click(); // the dialog button
    h.run();
    assert!(
        matches!(h.state().tool, Some(tr_ui::Tool::Part(..))),
        "{:?}",
        h.state().messages
    );
    let view = *h
        .state()
        .project
        .as_ref()
        .unwrap()
        .views
        .get("Top.SchDoc")
        .unwrap();
    click(
        &mut h,
        view.to_screen(Point::new(mil(6000.0), mil(2000.0))),
        egui::PointerButton::Primary,
    );
    click(
        &mut h,
        view.to_screen(Point::new(mil(8000.0), mil(2000.0))),
        egui::PointerButton::Primary,
    );
    h.key_press(egui::Key::Escape);
    h.run();
    let sheet = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
            .as_ref()
            .unwrap()
            .sheet
            .clone()
    };
    let s = sheet(&h);
    let comps: Vec<_> = s.of_kind(SchKind::Component).collect();
    assert_eq!(comps.len(), 2);
    assert_eq!(comps[0].location, Point::new(mil(6000.0), mil(2000.0)));
    assert_eq!(
        s.children(comps[1].id)
            .filter(|o| o.kind == SchKind::Pin)
            .count(),
        2
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let back =
        tr_io_refeda::schdoc::read_schdoc(&prj.parent().unwrap().join("Top.SchDoc")).unwrap();
    assert_eq!(back.of_kind(SchKind::Component).count(), 2);
    assert_eq!(back.of_kind(SchKind::Pin).count(), 4);
}

/// Ctrl+A selects every top-level object, Ctrl+X cuts them (one undo step), Ctrl+V brings them back.
#[test]
fn select_all_cut_paste() {
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let live = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
            .as_ref()
            .unwrap()
            .sheet
            .live()
            .count()
    };
    let n0 = live(&h);
    let view = *h
        .state()
        .project
        .as_ref()
        .unwrap()
        .views
        .get("Top.SchDoc")
        .unwrap();
    h.hover_at(view.to_screen(tr_model::units::Point::mil(5000.0, 5000.0)));
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::A);
    h.run();
    assert!(h.state().project.as_ref().unwrap().selection["Top.SchDoc"].len() >= 3);
    h.event(egui::Event::Cut);
    h.run();
    assert!(live(&h) <= 1, "only the sheet record stays");
    h.event(egui::Event::Paste(String::new()));
    h.run();
    assert_eq!(live(&h), n0, "paste restores every object (moved)");
}

/// Tools › Design Rule Check on the board (on demand) – Messages get the summary line.
#[test]
fn design_rule_check_on_demand() {
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let beta = format!("[Warning] {}", tr_ui::EDITOR_BETA_WARNING);
    assert_eq!(h.state().messages, [beta.as_str()]);
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label("Design Rule Check…").click();
    h.run();
    assert_eq!(
        h.state().messages,
        [beta.as_str()],
        "the window opens first"
    );
    // the Design Rule Checker window opens; Run starts the check on its worker thread
    h.get_by_label("Run Design Rule Check").click();
    h.step();
    h.state_mut().drc_wait();
    h.run();
    assert!(
        h.state().messages[0].starts_with("Design Rule Check Demo.PcbDoc:"),
        "{:?}",
        h.state().messages
    );
    // Q-041 phase 3: the batch check of tr-check – line 2 names every checked rule type with its count, every
    // violation row carries its rule type as the tag and a location the Messages panel reads
    let m = h.state().messages.clone();
    for l in &m {
        println!("{l}");
    }
    assert!(
        m[1].starts_with("[Info] ") && m[1].contains("; checked: Clearance "),
        "{}",
        m[1]
    );
    for ty in [
        "Short-Circuit",
        "Un-Routed Net",
        "Width",
        "Hole Size",
        "Minimum Annular Ring",
    ] {
        assert!(m[1].contains(&format!("{ty} ")), "{ty}: {}", m[1]);
    }
    let rows = tr_ui::messages::rows(&m);
    assert_eq!(rows[0].source, "DRC");
    for (r, l) in rows.iter().zip(&m).skip(1) {
        if !l.starts_with("[Info]") && !l.starts_with("[Warning]") {
            assert!(r.location.is_some(), "{l}");
            assert_eq!(r.severity, tr_ui::messages::Severity::Error, "{l}");
        }
    }
}

/// Tools › Polygon Pours › Repour Selected (R3): disabled without a selected polygon; a click in the GND pour's area
/// (no other object there) selects the polygon, Repour Selected pours only it (same fill as Repour All on this board),
/// one undo step, Ctrl+S saves it.
#[test]
fn repour_selected_polygon_and_save() {
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let board = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
            .as_ref()
            .unwrap()
            .board()
            .clone()
    };
    let b0 = board(&h);
    let poly = b0.polygons().iter().next().unwrap().clone();
    let stale = poly.fill.clone();
    // expected fill = what Repour All computes on this board (one polygon)
    let (all, _) = tr_ui::repour(&b0, None);
    let expect = all.polygon(poly.id).unwrap().fill.clone();
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label_contains("Polygon Pours").click();
    h.run();
    assert!(
        egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_label("Repour Selected"))
            .is_disabled(),
        "nothing selected"
    );
    h.key_press(egui::Key::Escape);
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    // a point inside the outline with no other object under it
    let pts = poly.outline.flatten(1000);
    let (mut lo, mut hi) = (pts[0], pts[0]);
    for q in &pts {
        lo = tr_model::Point::new(lo.x.min(q.x), lo.y.min(q.y));
        hi = tr_model::Point::new(hi.x.max(q.x), hi.y.max(q.y));
    }
    let view = *h
        .state()
        .project
        .as_ref()
        .unwrap()
        .views
        .get("Demo.PcbDoc")
        .unwrap();
    let mut at = None;
    'f: for i in 1..20 {
        for j in 1..20 {
            let q =
                tr_model::Point::new(lo.x + (hi.x - lo.x) * i / 20, lo.y + (hi.y - lo.y) * j / 20);
            if tr_render::board_pick::pick_board(&b0, q, tr_model::units::mm(0.5), &|_| true)
                .is_none()
                && tr_render::board_pick::polygon_at(&b0, q, &|_| true) == Some(poly.id)
            {
                at = Some(q);
                break 'f;
            }
        }
    }
    let at = at.expect("a free spot inside the pour");
    eprintln!(
        "free spot inside the pour: {:?} mil",
        (tr_model::units::to_mil(at.x), tr_model::units::to_mil(at.y))
    );
    click(&mut h, view.to_screen(at), egui::PointerButton::Primary);
    assert_eq!(
        h.state().selected_polygons("Demo.PcbDoc"),
        vec![poly.id],
        "click selects the polygon"
    );
    h.get_by_label("Polygon Pour"); // Properties shows the selected polygon
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label_contains("Polygon Pours").click();
    h.run();
    h.get_by_label("Repour Selected").click();
    h.run();
    assert!(
        h.state().messages[0].starts_with("Repour Selected Demo.PcbDoc: 1 polygon(s) poured"),
        "{:?}",
        h.state().messages
    );
    assert_eq!(board(&h).polygon(poly.id).unwrap().fill, expect);
    assert_ne!(board(&h).polygon(poly.id).unwrap().fill, stale);
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Undo Repour Selected  Ctrl+Z");
    h.key_press(egui::Key::Escape);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let (back, _) =
        tr_io_refeda::pcbdoc::read_pcbdoc(&prj.parent().unwrap().join("Demo.PcbDoc")).unwrap();
    assert!(
        back.polygons()
            .iter()
            .next()
            .unwrap()
            .fill
            .as_ref()
            .map_or(0, |f| f.len())
            > 0
    );
}

/// Tools › Polygon Pours › Repour All (R3): the sample's GND polygon has a stale stored fill; Repour All pours it
/// again (larger copper, clear of the SIG via), DRC stays clean, Ctrl+Z / Ctrl+Y swap the fills, Ctrl+S saves them
/// (PcbDoc writer v2) and the file reads back with the new fill.
#[test]
fn repour_all_undo_and_save() {
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let fill = |h: &Harness<'static, TracetiumApp>| -> Vec<tr_model::Shape> {
        let p = h.state().project.as_ref().unwrap();
        let b = p
            .boards
            .get("Demo.PcbDoc")
            .unwrap()
            .as_ref()
            .unwrap()
            .board();
        b.polygons()
            .iter()
            .next()
            .unwrap()
            .fill
            .clone()
            .unwrap_or_default()
    };
    let area = |f: &[tr_model::Shape]| -> f64 {
        f.iter()
            .map(|s| {
                s.outer.signed_area().abs()
                    - s.holes.iter().map(|x| x.signed_area().abs()).sum::<f64>()
            })
            .sum::<f64>()
            / 1e16
    };
    let stale = fill(&h);
    assert_eq!(stale.len(), 1);
    let a0 = area(&stale);
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label_contains("Polygon Pours").click();
    h.run();
    h.get_by_label("Repour All").click();
    h.run();
    assert!(
        h.state().messages[0].starts_with("Repour All Demo.PcbDoc: 1 polygon(s) poured"),
        "{:?}",
        h.state().messages
    );
    let new = fill(&h);
    let a1 = area(&new);
    assert!(
        a1 > 4.0 * a0,
        "repoured fill covers the polygon: {a0:.1} → {a1:.1} mm²"
    );
    // the via (SIG) at (1000, 600) mil is cleared: no fill vertex ring contains its centre
    let via = tr_model::Point::new(tr_model::units::mil(1000.0), tr_model::units::mil(600.0));
    let inside = |c: &tr_model::Contour, p: tr_model::Point| -> bool {
        let pts = c.flatten(1000);
        let mut w = false;
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            if (a.y > p.y) != (b.y > p.y)
                && (p.x as f64)
                    < a.x as f64 + (p.y - a.y) as f64 * (b.x - a.x) as f64 / (b.y - a.y) as f64
            {
                w = !w;
            }
        }
        w
    };
    assert!(
        !new.iter()
            .any(|s| inside(&s.outer, via) && !s.holes.iter().any(|hh| inside(hh, via))),
        "SIG via cleared"
    );
    h.state_mut().design_rule_check("Demo.PcbDoc");
    assert!(
        h.state().messages[0].contains(": 0 clearance, 0 board-edge"),
        "{:?}",
        h.state().messages
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(fill(&h), stale, "undo restores the stale fill");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Y);
    h.run();
    assert_eq!(fill(&h), new, "redo");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let (back, _) =
        tr_io_refeda::pcbdoc::read_pcbdoc(&prj.parent().unwrap().join("Demo.PcbDoc")).unwrap();
    assert_eq!(
        back.polygons()
            .iter()
            .next()
            .unwrap()
            .fill
            .clone()
            .unwrap_or_default(),
        new,
        "saved fill = repoured fill; {:?}",
        h.state().messages
    );
}

/// R3: click a component on the board selects it (Properties shows it in mm), left-drag moves it with its pads
/// (snapped to 0.1 mm, one undo step), Ctrl+Z / Ctrl+Y, Edit menu label, File › Save patches the PcbDoc and the
/// re-read file has the moved part; the tab is dirty until saved.
#[test]
fn board_select_drag_undo_redo_and_save() {
    use tr_model::units::{mil, mm, Point};
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let comp = |h: &Harness<'static, TracetiumApp>| {
        let b = h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
            .as_ref()
            .unwrap()
            .board();
        let c = b.components().iter().next().unwrap();
        let pads: Vec<Point> = b
            .pads()
            .iter()
            .filter(|p| p.component == Some(c.id))
            .map(|p| p.position)
            .collect();
        (c.position, pads)
    };
    let (p0, pads0) = comp(&h);
    let view = *h
        .state()
        .project
        .as_ref()
        .unwrap()
        .views
        .get("Demo.PcbDoc")
        .unwrap();
    let from = view.to_screen(Point::new(mil(570.0), mil(600.0))); // pad 1 of R1
    h.hover_at(from);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: from,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    let sel = h.state().project.as_ref().unwrap().board_selection["Demo.PcbDoc"].clone();
    assert_eq!(sel.len(), 1, "component selected");
    h.get_by_label("Component");
    // Properties grid (owner click-test #4 item 2): "Designator" row with the value R1
    h.get_by_label("Designator");
    // since writer v4 the designator is an editable field (value R1)
    assert!(
        h.query_all_by_label("R1").count() >= 1
            || h.query_all(egui_kittest::kittest::by().role(egui::accesskit::Role::TextInput))
                .any(|n| n.value().as_deref() == Some("R1")),
        "designator value shown"
    );
    // drag ~5.03 mm right → snapped to 5.0 mm
    let to = view.to_screen(Point::new(mil(570.0) + mm(5.03), mil(600.0)));
    drag(&mut h, from, to);
    let (p1, pads1) = comp(&h);
    // 5.0 mm on the file's 1e-4 mil grid (196.8504 mil)
    let d = tr_model::units::from_refeda(tr_model::units::to_refeda(mm(5.0)));
    assert!((d - mm(5.0)).abs() < 300);
    assert_eq!(p1 - p0, Point::new(d, 0), "moved by the snapped delta");
    for (a, b) in pads0.iter().zip(&pads1) {
        assert_eq!(*b - *a, Point::new(d, 0), "pads move with the part");
    }
    assert!(h.state().project.as_ref().unwrap().is_dirty("Demo.PcbDoc"));
    assert_eq!(
        tr_ui::tab_label(
            &Tab::Document("Demo.PcbDoc".into()),
            h.state().project.as_ref()
        ),
        "Demo.PcbDoc *"
    );
    h.hover_at(from);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(comp(&h).0, p0, "Ctrl+Z undoes the whole drag");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Y);
    h.run();
    assert_eq!(comp(&h).0, p1, "Ctrl+Y redoes it");
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Undo Move  Ctrl+Z");
    h.key_press(egui::Key::Escape);
    h.run();
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(
        !h.state().project.as_ref().unwrap().is_dirty("Demo.PcbDoc"),
        "{:?}",
        h.state().messages
    );
    assert!(
        h.state().messages.iter().any(|m| m.starts_with("Saved ")),
        "{:?}",
        h.state().messages
    );
    let file = prj.parent().unwrap().join("Demo.PcbDoc");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&file).unwrap();
    let c = back.components().iter().next().unwrap();
    assert_eq!(c.position, p1, "the saved file has the moved component");
    let bp: Vec<Point> = back
        .pads()
        .iter()
        .filter(|p| p.component == Some(c.id))
        .map(|p| p.position)
        .collect();
    assert_eq!(bp, pads1);
    // Space rotates the selected part 90° about its reference point (pads turn around it), one undo step, saved
    let at = view.to_screen(pads1[0]);
    h.hover_at(at);
    h.run();
    h.key_press(egui::Key::Space);
    h.run();
    let rot = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
            .as_ref()
            .unwrap()
            .board()
            .components()
            .iter()
            .next()
            .unwrap()
            .rotation
    };
    assert_eq!(rot(&h), 90.0);
    let (p2, pads2) = comp(&h);
    assert_eq!(p2, p1, "reference point stays");
    assert_eq!(pads2[0], pads1[0].rotated(p1, 90.0));
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Undo Rotate  Ctrl+Z");
    h.key_press(egui::Key::Escape);
    h.run();
    h.hover_at(at);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&file).unwrap();
    let c = back.components().iter().next().unwrap();
    assert_eq!(c.rotation, 90.0, "{:?}", h.state().messages);
    let bp: Vec<Point> = back
        .pads()
        .iter()
        .filter(|p| p.component == Some(c.id))
        .map(|p| p.position)
        .collect();
    assert_eq!(bp, pads2);
}

/// R3 flip: L while dragging a part flips it to the other side (mirrored about the cursor, pads to the
/// bottom copper, designator mirrored on the bottom overlay); the drag goes on; Edit › Undo Flip; File › Save writes
/// it and the re-read board has the part on the bottom; L without a drag stays View Configuration.
#[test]
fn board_flip_part_with_l_while_dragging_and_save() {
    use tr_model::units::{mil, Point};
    use tr_model::{Layer, PadStack, Side};
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let board = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
            .as_ref()
            .unwrap()
            .board()
            .clone()
    };
    let b0 = board(&h);
    let c0 = b0.components().iter().next().unwrap().clone();
    assert_eq!(c0.side, Side::Top);
    let view = *h
        .state()
        .project
        .as_ref()
        .unwrap()
        .views
        .get("Demo.PcbDoc")
        .unwrap();
    let from = view.to_screen(Point::new(mil(570.0), mil(600.0))); // pad 1 of R1
    let to = view.to_screen(Point::new(mil(570.0), mil(800.0)));
    h.hover_at(from);
    h.run();
    h.run_steps(150);
    h.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.step();
    for k in 1..=5 {
        h.event(egui::Event::PointerMoved(
            from + (to - from) * (k as f32 / 10.0),
        ));
        h.step();
    }
    h.key_press(egui::Key::L);
    h.step();
    for k in 6..=10 {
        h.event(egui::Event::PointerMoved(
            from + (to - from) * (k as f32 / 10.0),
        ));
        h.step();
    }
    h.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    let b1 = board(&h);
    let c1 = b1.component(c0.id).unwrap().clone();
    assert_eq!(c1.side, Side::Bottom, "L flipped the part");
    // measured: mirrored about the cursor, which is at 570 mil = 14.478 mm, 14.5 on the grid
    assert!(
        (c0.position.x + c1.position.x - 2 * tr_model::units::mm(14.5)).abs() <= 254,
        "mirrored about the cursor: {}",
        c1.position.x
    );
    assert_ne!(
        c1.position.y, c0.position.y,
        "the drag went on after the flip"
    );
    for p in b1.pads().iter().filter(|p| p.component == Some(c0.id)) {
        if let PadStack::Smd { layer, .. } = p.stack {
            assert_eq!(
                layer,
                Layer::Copper(b1.copper_count() - 1),
                "SMD pads on the bottom copper"
            );
        }
    }
    assert!(
        !h.state().open_tabs().contains(&Tab::ViewConfiguration),
        "L during a drag does not open View Configuration"
    );
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Undo Move  Ctrl+Z");
    h.key_press(egui::Key::Escape);
    h.run();
    h.hover_at(to);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        board(&h).component(c0.id).unwrap().side,
        Side::Bottom,
        "undo of the move keeps the flip"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        board(&h).component(c0.id).unwrap(),
        &c0,
        "undo of the flip restores the part"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Y);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Y);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let file = prj.parent().unwrap().join("Demo.PcbDoc");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&file).unwrap();
    let cb = back.components().iter().next().unwrap();
    assert_eq!(cb.side, Side::Bottom, "{:?}", h.state().messages);
    assert_eq!(cb.position, c1.position);
    let tb: Vec<_> = back
        .texts()
        .iter()
        .filter(|t| t.component == Some(cb.id))
        .collect();
    assert!(tb
        .iter()
        .all(|t| t.mirrored && t.layer != Layer::Overlay(Side::Top)));
}

/// R3 Place › Arc (Center): centre, radius / start, end clicks = one arc on the current layer (one undo step "Place
/// Arc"), P, A shortcut, Esc steps back; File › Save writes the Arcs6 record and the re-read board has the arc.
#[test]
fn board_place_arc_and_save() {
    use tr_model::units::{mm, Point};
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let arcs = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
            .as_ref()
            .unwrap()
            .board()
            .arcs()
            .iter()
            .cloned()
            .collect::<Vec<_>>()
    };
    let n0 = arcs(&h).len();
    let view = *h
        .state()
        .project
        .as_ref()
        .unwrap()
        .views
        .get("Demo.PcbDoc")
        .unwrap();
    let at = |x: f64, y: f64| view.to_screen(Point::new(mm(x), mm(y)));
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Arc (Center)  P, A").click();
    h.run();
    assert!(matches!(
        h.state().tool,
        Some(tr_ui::Tool::BoardArc(None, None))
    ));
    click(&mut h, at(20.0, 10.0), egui::PointerButton::Primary);
    click(&mut h, at(22.0, 10.0), egui::PointerButton::Primary);
    click(&mut h, at(20.0, 12.0), egui::PointerButton::Primary);
    let a = arcs(&h);
    assert_eq!(a.len(), n0 + 1, "three clicks place one arc");
    let new = a.last().unwrap().clone();
    assert!((new.center.x - mm(20.0)).abs() < 300 && (new.center.y - mm(10.0)).abs() < 300);
    assert!((new.radius - mm(2.0)).abs() < 300, "radius {}", new.radius);
    assert_eq!((new.start_angle, new.end_angle), (0.0, 90.0));
    assert!(new.component.is_none());
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(
        h.state().tool.is_none(),
        "Esc with no centre leaves the tool"
    );
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Undo Place Arc  Ctrl+Z");
    h.key_press(egui::Key::Escape);
    h.run();
    // P, A shortcut opens the tool too
    h.hover_at(at(30.0, 10.0));
    h.run();
    h.key_press(egui::Key::P);
    h.run();
    h.key_press(egui::Key::A);
    h.run();
    assert!(matches!(
        h.state().tool,
        Some(tr_ui::Tool::BoardArc(None, None))
    ));
    h.key_press(egui::Key::Escape);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let file = prj.parent().unwrap().join("Demo.PcbDoc");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&file).unwrap();
    assert_eq!(back.arcs().len(), n0 + 1, "{:?}", h.state().messages);
    let b = back.arcs().iter().last().unwrap();
    assert_eq!(
        (b.center, b.radius, b.start_angle, b.end_angle, b.width),
        (new.center, new.radius, 0.0, 90.0, new.width)
    );
}

/// R3 writer v1: Place › Track (net from the start pad, 45° corner, right-click ends = one undo step), P + V via,
/// select + Delete, Ctrl+Z, File › Save writes the added tracks / via and the re-read board has them.
#[test]
fn board_place_track_via_delete_and_save() {
    use tr_model::units::{mil, Point};
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let board = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
            .as_ref()
            .unwrap()
            .board()
            .clone()
    };
    let b0 = board(&h);
    let (nt0, nv0) = (b0.tracks().len(), b0.vias().len());
    let pad_net = b0
        .pads()
        .iter()
        .find(|p| p.position == Point::new(mil(570.0), mil(600.0)))
        .and_then(|p| p.net);
    let view = *h
        .state()
        .project
        .as_ref()
        .unwrap()
        .views
        .get("Demo.PcbDoc")
        .unwrap();
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Line  P, L").click();
    h.run();
    assert_eq!(
        h.state().tool,
        Some(tr_ui::Tool::BoardTrack(Vec::new(), None))
    );
    let start = view.to_screen(Point::new(mil(570.0), mil(600.0))); // pad 1 of R1
    let end = view.to_screen(Point::new(mil(570.0) + mil(300.0), mil(600.0) + mil(100.0)));
    click(&mut h, start, egui::PointerButton::Primary);
    click(&mut h, end, egui::PointerButton::Primary);
    click(&mut h, end, egui::PointerButton::Secondary);
    let b1 = board(&h);
    assert_eq!(b1.tracks().len(), nt0 + 2, "straight + 45° segment");
    let new: Vec<_> = b1.tracks().iter().skip(nt0).collect();
    assert!(
        new.iter().all(|t| t.net == pad_net && t.net.is_some()),
        "net of the start pad"
    );
    assert_eq!(new[0].start, Point::new(mil(570.0), mil(600.0)));
    let d = new[1].end - new[1].start;
    assert_eq!(d.x.abs(), d.y.abs(), "second segment at 45°");
    let undo_label = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
            .as_ref()
            .unwrap()
            .ed
            .undo_label()
            .map(String::from)
    };
    assert_eq!(undo_label(&h).as_deref(), Some("Place Track"));
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().tool, None, "second Esc leaves the tool");
    // P, V: via at an empty spot
    let via_at = Point::new(mil(570.0) + mil(300.0), mil(600.0) + mil(400.0));
    h.hover_at(view.to_screen(via_at));
    h.run();
    h.key_press(egui::Key::P);
    h.run();
    h.key_press(egui::Key::V);
    h.run();
    assert_eq!(h.state().tool, Some(tr_ui::Tool::BoardVia));
    click(&mut h, view.to_screen(via_at), egui::PointerButton::Primary);
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().tool, None);
    let b2 = board(&h);
    assert_eq!(b2.vias().len(), nv0 + 1);
    let v = b2.vias().iter().last().unwrap().clone();
    assert!(v.diameter > 0 && v.hole > 0 && v.hole < v.diameter);
    // select the new via, Delete, Ctrl+Z
    click(
        &mut h,
        view.to_screen(v.position),
        egui::PointerButton::Primary,
    );
    assert_eq!(
        h.state().project.as_ref().unwrap().board_selection["Demo.PcbDoc"],
        vec![tr_model::ObjectId::from(v.id)]
    );
    h.key_press(egui::Key::Delete);
    h.run();
    assert_eq!(board(&h).vias().len(), nv0, "deleted");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(board(&h).vias().len(), nv0 + 1, "undo restores the via");
    // File › Save writes the new objects; the board is re-read from the file
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.starts_with("Saved ") && m.contains("3 added")),
        "{:?}",
        h.state().messages
    );
    assert!(!h.state().project.as_ref().unwrap().is_dirty("Demo.PcbDoc"));
    let file = prj.parent().unwrap().join("Demo.PcbDoc");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&file).unwrap();
    assert_eq!(back.tracks().len(), nt0 + 2);
    assert_eq!(back.vias().len(), nv0 + 1);
    assert!(back
        .vias()
        .iter()
        .any(|x| x.position == v.position && x.net == v.net));
    assert!(back
        .tracks()
        .iter()
        .any(|t| t.start == new[0].start && t.end == new[0].end && t.net == pad_net));
    assert_eq!(
        board(&h).tracks().len(),
        nt0 + 2,
        "editor shows the re-read board"
    );
}

/// R4 slice 1: File › Fabrication Outputs › Gerber Files + NC Drill / ODB++ / IPC-2581, File › Assembly Outputs ›
/// Pick and Place File and Reports › Bill of Materials write their files into "Project Outputs for <project>".
#[test]
fn outputs_from_the_menus() {
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let out = prj.parent().unwrap().join("Project Outputs for Demo");
    for (menu, sub, item, check) in [
        (
            "File",
            Some("Fabrication Outputs"),
            "Gerber Files + NC Drill",
            "Gerber/copper_l1.gbr",
        ),
        ("File", Some("Fabrication Outputs"), "ODB++ Files", "ODB"),
        (
            "File",
            Some("Fabrication Outputs"),
            "IPC-2581 File",
            "IPC-2581",
        ),
        (
            "File",
            Some("Assembly Outputs"),
            "Pick and Place File",
            "Pick Place/Pick Place for Demo.csv",
        ),
        ("Reports", None, "Bill of Materials", "BOM/Demo BOM.csv"),
        // R4 slice 2
        (
            "File",
            Some("Fabrication Outputs"),
            "Test Point Report",
            "Test Points/Demo.ipc",
        ),
        (
            "File",
            Some("Fabrication Outputs"),
            "Drill Drawings",
            "Drill Drawing/Demo Drill Drawing.gbr",
        ),
        ("File", Some("Export"), "DXF…", "DXF/Demo.dxf"),
        ("File", Some("Export"), "STEP 3D…", "STEP/Demo.step"),
        ("File", None, "Smart PDF…", "PDF/Demo.pdf"),
    ] {
        h.get_by_label(menu).click();
        h.run();
        if let Some(s) = sub {
            // submenu buttons carry an arrow after the text
            h.get_by_label_contains(s).click();
            h.run();
        }
        h.get_by_label(item).click();
        h.run();
        let p = out.join(check);
        assert!(
            p.exists(),
            "{item}: {} missing; messages {:?}",
            p.display(),
            h.state().messages
        );
        if p.is_dir() {
            assert!(
                std::fs::read_dir(&p).unwrap().count() > 0,
                "{item}: empty folder"
            );
        }
        assert!(
            h.state()
                .messages
                .first()
                .is_some_and(|m| m.starts_with(item)),
            "{:?}",
            h.state().messages
        );
    }
    let g = std::fs::read_to_string(out.join("Gerber/copper_l1.gbr")).unwrap();
    assert!(
        g.contains("%TF.FileFunction,Copper,L1,Top"),
        "Gerber X2 header"
    );
    assert!(out.join("Gerber").read_dir().unwrap().any(|e| e
        .unwrap()
        .file_name()
        .to_string_lossy()
        .ends_with(".drl")));
    let ipc = std::fs::read_to_string(out.join("Test Points/Demo.ipc")).unwrap();
    assert!(
        ipc.lines().any(|l| l.starts_with("317")),
        "IPC-D-356A through-hole record"
    );
    assert!(ipc.trim_end().ends_with("999"), "IPC-D-356A end record");
    let step = std::fs::read_to_string(out.join("STEP/Demo.step")).unwrap();
    assert!(
        step.starts_with("ISO-10303-21;") && step.contains("MANIFOLD_SOLID_BREP"),
        "STEP board solid"
    );
    let dxf = std::fs::read_to_string(out.join("DXF/Demo.dxf")).unwrap();
    let (sections, ents, _) = tr_export::dxf_census(&dxf);
    assert_eq!(sections, ["HEADER", "TABLES", "ENTITIES"]);
    assert!(ents.get("POLYLINE").is_some_and(|n| *n >= 3), "{ents:?}");
    let pdf = std::fs::read(out.join("PDF/Demo.pdf")).unwrap();
    assert!(pdf.starts_with(b"%PDF-") && pdf.len() > 1000);
    // Smart PDF = both schematic sheets (vector, with their texts) + the board pages
    let t = String::from_utf8_lossy(&pdf);
    assert!(
        h.state().messages[0].contains(": 2 sheets + "),
        "{:?}",
        h.state().messages
    );
    // sheet texts as PDF text: base-14 `(…) Tj` or the embedded face's glyph ids read through its ToUnicode map (Q-379)
    let texts = tr_out::pdf::written_texts(&t);
    assert!(
        texts.iter().any(|x| x == "R1") && texts.iter().any(|x| x == "SIG"),
        "sheet texts as PDF text"
    );
    let dd = std::fs::read_to_string(out.join("Drill Drawing/Demo Drill Drawing.gbr")).unwrap();
    assert!(
        dd.contains("%TF.FileFunction,Drawing*%"),
        "Gerber X2 drill drawing = the reference's Drill Drawing (Drawing_1)"
    );
    // the same menu item writes the reference's Drill Guide (Drillmap_1): one cross per hole
    let dg = std::fs::read_to_string(out.join("Drill Drawing/Demo Drill Guide.gbr")).unwrap();
    assert!(
        dg.contains("%TF.FileFunction,Drillmap*%") && dg.matches("D01*").count() >= 2,
        "Gerber X2 drill guide"
    );
}

/// R2: X / Y mirror the selected part (one undo step each, IsMirrored + flipped children as the reference stores them),
/// Ctrl+S saves it.
#[test]
fn schematic_mirror_x_y_and_save() {
    use tr_model::sch::SchKind;
    use tr_model::units::{mil, Point};
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Child.SchDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let comp = |h: &Harness<'static, TracetiumApp>| {
        let s = &h.state().project.as_ref().unwrap().sheets["Child.SchDoc"]
            .as_ref()
            .unwrap()
            .sheet;
        let c = s.of_kind(SchKind::Component).next().unwrap().clone();
        let pins: Vec<(Point, u8)> = s
            .children(c.id)
            .filter(|o| o.kind == SchKind::Pin)
            .map(|o| (o.location, o.orientation))
            .collect();
        (c, pins)
    };
    let (c0, pins0) = comp(&h);
    let view = *h
        .state()
        .project
        .as_ref()
        .unwrap()
        .views
        .get("Child.SchDoc")
        .unwrap();
    click(
        &mut h,
        view.to_screen(Point::new(mil(3000.0), mil(3050.0))),
        egui::PointerButton::Primary,
    );
    h.key_press(egui::Key::X);
    h.run();
    let (c1, _) = comp(&h);
    assert!(c1.mirrored && !c0.mirrored, "X toggles IsMirrored");
    let label = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().sheets["Child.SchDoc"]
            .as_ref()
            .unwrap()
            .undo_label()
            .map(String::from)
    };
    assert_eq!(label(&h).as_deref(), Some("Mirror X"));
    h.key_press(egui::Key::Y);
    h.run();
    let (c2, pins2) = comp(&h);
    assert!(
        !c2.mirrored && c2.orientation == (c0.orientation + 2) % 4,
        "Y = X + 180°"
    );
    assert_eq!(label(&h).as_deref(), Some("Mirror Y"));
    for ((p0, o0), (p2, o2)) in pins0.iter().zip(&pins2) {
        assert_eq!(p0.x, p2.x);
        if o0 % 2 == 1 {
            assert_eq!((*o0 + 2) % 4, *o2, "vertical pins turn round");
        }
    }
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let file = prj.parent().unwrap().join("Child.SchDoc");
    let back = tr_io_refeda::schdoc::read_schdoc(&file).unwrap();
    let bc = back.of_kind(SchKind::Component).next().unwrap();
    assert_eq!(bc.orientation, c2.orientation, "{:?}", h.state().messages);
    assert_eq!(bc.mirrored, c2.mirrored);
}

/// R3: Design › Layer Stack Manager… shows the board's stack (total thickness in mm); Design › Rules… opens the rules
/// editor (its own tests: tests/rules_editor.rs).
#[test]
fn design_layer_stack_and_rules_windows() {
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.get_by_label("Design").click();
    h.run();
    h.get_by_label("Layer Stack Manager…").click();
    h.run();
    assert_eq!(h.state().layer_stack.as_deref(), Some("Demo.PcbDoc"));
    assert!(
        h.get_all_by_label("Top Layer").count() >= 2,
        "stack row + layer tab"
    );
    assert!(h.get_all_by_label("Bottom Layer").count() >= 1);
    assert_eq!(h.get_all_by_label("Copper").count(), 2, "two copper rows");
    h.get_by_label("Total");
    let st = h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
        .as_ref()
        .unwrap()
        .board()
        .stackup()
        .clone();
    let total: tr_model::Coord = st
        .entries
        .iter()
        .map(|e| match e {
            tr_model::StackEntry::Copper { thickness, .. } => *thickness,
            tr_model::StackEntry::Dielectric { thickness, .. } => *thickness,
        })
        .sum();
    let txt = format!(
        "{:.4} mm ({:.2} mil)",
        tr_model::units::to_mm(total),
        tr_model::units::to_mil(total)
    );
    h.get_by_label(&txt);
    h.get_by_label("Design").click();
    h.run();
    h.get_by_label("Rules…").click();
    h.run();
    h.run();
    let w = h.state().rules_editor.as_ref().expect("the rules editor");
    assert_eq!(w.doc, "Demo.PcbDoc");
    let n = h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
        .as_ref()
        .unwrap()
        .board()
        .rules()
        .iter()
        .filter(|r| !r.is_derived())
        .count();
    assert_eq!(w.rules.len(), n);
    h.get_by_label("PCB Rules and Constraints Editor [mm] – Demo.PcbDoc");
    assert_eq!(
        tr_ui::rule_value(&tr_model::RuleKind::Clearance {
            gap: tr_model::mm(0.2)
        }),
        "0.2000 mm"
    );
}

/// Writes the project option Allow Single Pin Nets into the project file.
fn allow_single_pin_nets(prj: &std::path::Path, key: &str) {
    let text = std::fs::read_to_string(prj).unwrap();
    let lines = text
        .lines()
        .filter(|l| !l.starts_with("NetlistSinglePinNets="));
    let text: String = lines.map(|l| format!("{l}\r\n")).collect();
    let design = format!("[Design]\r\nNetlistSinglePinNets={key}\r\n");
    std::fs::write(prj, text.replacen("[Design]\r\n", &design, 1)).unwrap();
}

/// R4: Design › Netlist For Project › Protel writes the project netlist (same nets as Validate).
#[test]
fn netlist_for_project_protel() {
    let prj = synthetic_project();
    allow_single_pin_nets(&prj, "1"); // both nets of the sample have one pin
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.get_by_label("Design").click();
    h.run();
    h.get_by_label_contains("Netlist For Project").click();
    h.run();
    h.get_by_label("Protel").click();
    h.run();
    let f = prj
        .parent()
        .unwrap()
        .join("Project Outputs for Demo/Netlist/Demo.NET");
    let t = std::fs::read_to_string(&f).unwrap_or_else(|_| panic!("{:?}", h.state().messages));
    let (comps, nets) = tr_conn::protel::parse_protel(&t);
    assert!(comps.iter().any(|c| c.designator.starts_with("R1")), "{t}");
    assert!(nets.contains_key("SIG"), "{nets:?}");
    assert!(
        h.state().messages[0].starts_with("Netlist Demo:"),
        "{:?}",
        h.state().messages
    );
}

/// The netlist leaves the nets of one pin out while the project does not allow them, and Messages says how many.
#[test]
fn netlist_without_the_nets_of_one_pin() {
    let prj = synthetic_project();
    for (key, want) in [("0", &[][..]), ("1", &["GND", "SIG"])] {
        allow_single_pin_nets(&prj, key);
        let mut app = TracetiumApp::new();
        app.open_project(&prj).unwrap();
        let file = app.export_netlist().unwrap();
        let (_, nets) = tr_conn::protel::parse_protel(&std::fs::read_to_string(file).unwrap());
        assert_eq!(nets.keys().collect::<Vec<_>>(), want, "{key}");
        let counted = format!("{} nets", want.len());
        assert!(app.messages[0].contains(&counted), "{:?}", app.messages);
        let said = app
            .messages
            .iter()
            .any(|m| m.contains("nets of one pin left out of the netlist: 2 "));
        assert_eq!(said, key == "0", "{:?}", app.messages);
    }
}

/// R2: X while dragging a part mirrors it and the drag goes on (RefEDA behaviour): steps Move, Mirror X, Move.
#[test]
fn schematic_mirror_while_dragging() {
    use tr_model::sch::SchKind;
    use tr_model::units::{mil, Point};
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Child.SchDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let comp = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().sheets["Child.SchDoc"]
            .as_ref()
            .unwrap()
            .sheet
            .of_kind(SchKind::Component)
            .next()
            .unwrap()
            .clone()
    };
    let c0 = comp(&h);
    let view = *h
        .state()
        .project
        .as_ref()
        .unwrap()
        .views
        .get("Child.SchDoc")
        .unwrap();
    let from = view.to_screen(Point::new(mil(3000.0), mil(3050.0)));
    let mid = view.to_screen(Point::new(mil(3500.0), mil(3050.0)));
    let to = view.to_screen(Point::new(mil(4000.0), mil(3050.0)));
    click(&mut h, from, egui::PointerButton::Primary);
    h.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    h.step();
    for k in 1..=8 {
        h.event(egui::Event::PointerMoved(
            from + (mid - from) * (k as f32 / 8.0),
        ));
        h.step();
    }
    h.key_press(egui::Key::X);
    h.step();
    for k in 1..=8 {
        h.event(egui::Event::PointerMoved(
            mid + (to - mid) * (k as f32 / 8.0),
        ));
        h.step();
    }
    h.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    h.run();
    let c1 = comp(&h);
    let mut ed = h.state().project.as_ref().unwrap().sheets["Child.SchDoc"]
        .as_ref()
        .unwrap()
        .clone();
    let mut labels = Vec::new();
    while let Some(l) = ed.undo_label().map(String::from) {
        labels.push(l);
        ed.undo();
    }
    assert_eq!(
        labels,
        ["Move", "Mirror X", "Move"],
        "move so far, mirror about the grab point, move on"
    );
    assert!(c1.mirrored, "mirrored while dragging");
    assert!(c1.location.x > c0.location.x, "the drag went on");
}

/// R3: Place › Interactive Routing (Ctrl+W): start on R1 pad 1 (GND), the head walks around the SIG pad / track by the
/// clearance rule, click fixes it (one undo step "Interactive Routing"), right-click ends the route, Esc the tool;
/// the DRC finds no new clearance violation; Ctrl+Z removes the route; File › Save writes it.
#[test]
fn board_interactive_routing_walkaround() {
    use tr_model::units::{mil, Point};
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let board = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
            .as_ref()
            .unwrap()
            .board()
            .clone()
    };
    let drc = |h: &mut Harness<'static, TracetiumApp>| {
        h.state_mut().design_rule_check("Demo.PcbDoc");
        h.state().messages[0].clone()
    };
    let before = drc(&mut h);
    let b0 = board(&h);
    let gnd = b0.net_by_name("GND").map(|n| n.id);
    let nt0 = b0.tracks().len();
    let view = *h
        .state()
        .project
        .as_ref()
        .unwrap()
        .views
        .get("Demo.PcbDoc")
        .unwrap();
    let start = view.to_screen(Point::new(mil(570.0), mil(600.0)));
    let target = view.to_screen(Point::new(mil(800.0), mil(700.0)));
    h.hover_at(start);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::W);
    h.run();
    assert_eq!(h.state().tool, Some(tr_ui::Tool::BoardRoute));
    click(&mut h, start, egui::PointerButton::Primary);
    assert!(
        h.state().route.as_ref().is_some_and(|r| r.start.is_some()),
        "route started"
    );
    h.hover_at(target);
    h.run();
    assert!(
        h.state()
            .route
            .as_ref()
            .is_some_and(|r| !r.preview.is_empty()),
        "preview follows the cursor"
    );
    click(&mut h, target, egui::PointerButton::Primary);
    let b1 = board(&h);
    let new: Vec<_> = b1.tracks().iter().skip(nt0).cloned().collect();
    assert!(!new.is_empty(), "the route was fixed");
    assert!(new.iter().all(|t| t.net == gnd), "net of the start pad");
    assert_eq!(
        new[0].start,
        Point::new(mil(570.0), mil(600.0)),
        "starts at the pad centre"
    );
    assert!(
        new.len() >= 2,
        "walks around the SIG copper (not one straight segment): {new:?}"
    );
    click(&mut h, target, egui::PointerButton::Secondary);
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().tool, None);
    let after = drc(&mut h);
    assert_eq!(
        before.split(" (").next(),
        after.split(" (").next(),
        "no new clearance violation"
    );
    let label = h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
        .as_ref()
        .unwrap()
        .ed
        .undo_label()
        .map(String::from);
    assert_eq!(label.as_deref(), Some("Interactive Routing"));
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    let file = prj.parent().unwrap().join("Demo.PcbDoc");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&file).unwrap();
    assert_eq!(
        back.tracks().len(),
        b1.tracks().len(),
        "{:?}",
        h.state().messages
    );
}

/// R3: '*' while routing places a via at the head's end and the route goes on on the next copper layer.
#[test]
fn board_interactive_routing_layer_change_with_via() {
    use tr_model::units::{mil, Point};
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let board = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
            .as_ref()
            .unwrap()
            .board()
            .clone()
    };
    let b0 = board(&h);
    let (nt0, nv0) = (b0.tracks().len(), b0.vias().len());
    let view = *h
        .state()
        .project
        .as_ref()
        .unwrap()
        .views
        .get("Demo.PcbDoc")
        .unwrap();
    let start = view.to_screen(Point::new(mil(570.0), mil(600.0)));
    let p1 = view.to_screen(Point::new(mil(570.0), mil(800.0)));
    let p2 = view.to_screen(Point::new(mil(800.0), mil(800.0)));
    h.hover_at(start);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::W);
    h.run();
    click(&mut h, start, egui::PointerButton::Primary);
    h.hover_at(p1);
    h.run();
    h.event(egui::Event::Text("*".into()));
    h.run();
    let b1 = board(&h);
    assert_eq!(b1.vias().len(), nv0 + 1, "a via at the layer change");
    assert_eq!(
        h.state().route.as_ref().and_then(|r| r.start).map(|s| s.1),
        Some(1),
        "routing goes on on the bottom layer"
    );
    h.hover_at(p2);
    h.run();
    click(&mut h, p2, egui::PointerButton::Primary);
    let b2 = board(&h);
    assert!(
        b2.tracks()
            .iter()
            .skip(nt0)
            .any(|t| t.layer == tr_model::Layer::Copper(1)),
        "bottom-layer track after the via"
    );
    let v = b2.vias().iter().last().unwrap();
    assert!(v.from == 0 && v.to == 1);
}

/// R3: Shift+R switches Interactive Routing to push & shove: a free SIG track across the route is pushed aside (the
/// commit replaces it), no new clearance violation, the board saves.
#[test]
fn board_interactive_routing_shove_mode() {
    use tr_model::units::{from_refeda, mil, to_refeda, Point};
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    // a free SIG track (vertical, x = 750 mil) across the path of the route
    let g = |v: i64| from_refeda(to_refeda(v));
    let sig = {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.board_editor("Demo.PcbDoc").unwrap();
        let sig = ed.board.net_by_name("SIG").map(|n| n.id);
        let t = ed.add_tracks(
            &[(
                tr_model::Layer::Copper(0),
                Point::new(g(mil(750.0)), g(mil(700.0))),
                Point::new(g(mil(750.0)), g(mil(1000.0))),
                g(mil(10.0)),
                sig,
            )],
            "Place Track",
        );
        (sig, t[0])
    };
    h.run();
    let drc = |h: &mut Harness<'static, TracetiumApp>| {
        h.state_mut().design_rule_check("Demo.PcbDoc");
        h.state().messages[0]
            .split(" (")
            .next()
            .unwrap()
            .to_string()
    };
    let before = drc(&mut h);
    let view = *h
        .state()
        .project
        .as_ref()
        .unwrap()
        .views
        .get("Demo.PcbDoc")
        .unwrap();
    let start = view.to_screen(Point::new(mil(570.0), mil(600.0)));
    let mid = view.to_screen(Point::new(mil(570.0), mil(850.0)));
    let target = view.to_screen(Point::new(mil(900.0), mil(850.0)));
    h.hover_at(start);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::W);
    h.run();
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::R);
    h.run();
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.contains("Push (shove)")),
        "{:?}",
        h.state().messages
    );
    click(&mut h, start, egui::PointerButton::Primary);
    h.hover_at(mid);
    h.run();
    click(&mut h, mid, egui::PointerButton::Primary);
    h.hover_at(target);
    h.run();
    click(&mut h, target, egui::PointerButton::Primary);
    click(&mut h, target, egui::PointerButton::Secondary);
    h.key_press(egui::Key::Escape);
    h.run();
    let b = h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
        .as_ref()
        .unwrap()
        .board()
        .clone();
    assert!(
        b.track(sig.1).is_none(),
        "the SIG track was pushed (replaced): {:?}",
        h.state().messages
    );
    assert!(
        b.tracks()
            .iter()
            .any(|t| t.net == sig.0 && t.start.x != g(mil(750.0))),
        "pushed SIG copper is on the board"
    );
    assert_eq!(drc(&mut h), before, "no new clearance violation");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let file = prj.parent().unwrap().join("Demo.PcbDoc");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&file).unwrap();
    assert_eq!(
        back.tracks().len(),
        b.tracks().len(),
        "{:?}",
        h.state().messages
    );
}

/// R5 slice 1: a schematic library of the project opens as a tab (Projects › Other Documents): component list with
/// filter, the selected symbol drawn by the schematic painter, description and pin count.
#[test]
fn schematic_library_document_view() {
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    // Projects panel: Other Documents › Sample.SchLib (double-click opens, like the other documents)
    h.get_by_label_contains("Other Documents").click();
    h.run();
    let at = h.get_by_label("Sample.SchLib").rect().center();
    double_click_at(&mut h, at, egui::Modifiers::NONE);
    assert!(h
        .state()
        .open_tabs()
        .contains(&Tab::Document("Sample.SchLib".into())));
    h.run();
    h.get_by_label("SCH Library – 1 components");
    assert!(
        h.get_all_by_label("RES").count() >= 2,
        "list entry + heading"
    );
    h.get_by_label("– Resistor – 2 pins");
    let st = h
        .state()
        .last_paint
        .get("Sample.SchLib")
        .copied()
        .unwrap_or_default();
    assert!(st.shapes >= 3, "body + 2 pins drawn: {st:?}");
}

/// R5 slice 3: Edit Component opens the library symbol as its own schematic tab; a pin dragged 200 mil up is one
/// undo step, Ctrl+S writes it into the SchLib (SchLib writer v0) and the library tab shows the new place.
#[test]
fn schematic_library_component_edit_and_save() {
    use tr_model::sch::SchKind;
    use tr_model::units::{mil, Point};
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.get_by_label_contains("Other Documents").click();
    h.run();
    let at = h.get_by_label("Sample.SchLib").rect().center();
    double_click_at(&mut h, at, egui::Modifiers::NONE);
    h.run();
    h.get_by_label("Edit Component").click();
    h.run();
    h.run();
    let key = "Sample.SchLib|RES".to_string();
    assert!(
        h.state().open_tabs().contains(&Tab::Document(key.clone())),
        "{:?}",
        h.state().open_tabs()
    );
    let view = *h.state().project.as_ref().unwrap().views.get(&key).unwrap();
    // pin A: location (-100, 0) mil, pointing left
    let from = view.to_screen(Point::new(mil(-150.0), mil(0.0)));
    let to = view.to_screen(Point::new(mil(-150.0), mil(200.0)));
    drag(&mut h, from, to);
    let pin_y = |h: &Harness<'static, TracetiumApp>| {
        let p = h.state().project.as_ref().unwrap();
        let ed = p.sheets.get(&key).unwrap().as_ref().unwrap();
        ed.sheet
            .objects
            .iter()
            .find(|o| o.kind == SchKind::Pin && o.props.get("Name") == Some("A"))
            .unwrap()
            .location
            .y
    };
    assert_eq!(pin_y(&h), mil(200.0), "pin dragged");
    assert!(h.state().project.as_ref().unwrap().is_dirty(&key));
    // Place › Pin (P, P in a library component tab): click places pin "3" (next free designator)
    let spot = view.to_screen(Point::new(mil(0.0), mil(-300.0)));
    h.hover_at(spot);
    h.run();
    h.key_press(egui::Key::P);
    h.run();
    h.key_press(egui::Key::P);
    h.run();
    assert_eq!(h.state().tool.as_ref().map(|t| t.name()), Some("Pin"));
    click(&mut h, spot, egui::PointerButton::Primary);
    h.key_press(egui::Key::Escape);
    h.run();
    let pins = |h: &Harness<'static, TracetiumApp>| -> Vec<String> {
        let p = h.state().project.as_ref().unwrap();
        let ed = p.sheets.get(&key).unwrap().as_ref().unwrap();
        ed.sheet
            .objects
            .iter()
            .filter(|o| !o.deleted && o.kind == SchKind::Pin)
            .map(|o| o.props.get("Designator").unwrap_or("").to_string())
            .collect()
    };
    assert_eq!(pins(&h), ["1", "2", "3"], "pin placed");
    // Place › Line (P, L) and Place › Rectangle (P, R): two clicks each
    for (k, a, b) in [
        (egui::Key::L, (-300.0, -500.0), (300.0, -500.0)),
        (egui::Key::R, (-500.0, -300.0), (-300.0, -400.0)),
    ] {
        let a = view.to_screen(Point::new(mil(a.0), mil(a.1)));
        let b = view.to_screen(Point::new(mil(b.0), mil(b.1)));
        h.hover_at(a);
        h.run();
        h.key_press(egui::Key::P);
        h.run();
        h.key_press(k);
        h.run();
        click(&mut h, a, egui::PointerButton::Primary);
        h.run_steps(150);
        click(&mut h, b, egui::PointerButton::Primary);
        h.key_press(egui::Key::Escape);
        h.run();
        h.key_press(egui::Key::Escape);
        h.run();
    }
    assert!(h.state().tool.is_none());
    h.hover_at(spot);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.starts_with("Saved RES in")),
        "{:?}",
        h.state().messages
    );
    let lib =
        tr_io_refeda::schlib::read_schlib(&prj.parent().unwrap().join("Sample.SchLib")).unwrap();
    let a = lib[0]
        .objects
        .iter()
        .find(|o| o.kind == SchKind::Pin && o.props.get("Name") == Some("A"))
        .unwrap();
    assert_eq!(a.location.y, mil(200.0), "saved in the library");
    let p3 = lib[0]
        .objects
        .iter()
        .find(|o| o.kind == SchKind::Pin && o.props.get("Designator") == Some("3"))
        .expect("new pin saved");
    assert_eq!(p3.location, Point::new(0, mil(-300.0)));
    assert_eq!(p3.pin_length, mil(300.0));
    let line = lib[0]
        .objects
        .iter()
        .find(|o| o.kind == SchKind::Line)
        .expect("line saved");
    assert_eq!(line.location, Point::new(mil(-300.0), mil(-500.0)));
    assert_eq!(line.corner, Some(Point::new(mil(300.0), mil(-500.0))));
    let rects: Vec<_> = lib[0]
        .objects
        .iter()
        .filter(|o| o.kind == SchKind::Rectangle)
        .collect();
    assert_eq!(rects.len(), 2, "body + new rectangle");
    assert!(rects
        .iter()
        .any(|r| r.location == Point::new(mil(-500.0), mil(-400.0))
            && r.corner == Some(Point::new(mil(-300.0), mil(-300.0)))));
    assert!(!h.state().project.as_ref().unwrap().is_dirty(&key));
}

/// R5: SCH Library › Add creates Component_1 in the file, Delete + Confirm Delete removes the selected component.
#[test]
fn schematic_library_add_and_delete_component() {
    let prj = synthetic_project();
    let lib = prj.parent().unwrap().join("Sample.SchLib");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.get_by_label_contains("Other Documents").click();
    h.run();
    let at = h.get_by_label("Sample.SchLib").rect().center();
    double_click_at(&mut h, at, egui::Modifiers::NONE);
    h.run();
    h.get_by_label("Add").click();
    h.run();
    h.run();
    h.get_by_label("SCH Library – 2 components");
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.starts_with("Added Component_1")),
        "{:?}",
        h.state().messages
    );
    let names = |p: &std::path::Path| -> Vec<String> {
        tr_io_refeda::schlib::read_schlib(p)
            .unwrap()
            .into_iter()
            .map(|c| c.name)
            .collect()
    };
    assert_eq!(names(&lib), ["Component_1", "RES"]);
    // the new component is selected: Delete asks once
    h.get_by_label("Delete").click();
    h.run();
    h.get_by_label("Delete Component_1 from the library?");
    h.get_by_label("Confirm Delete").click();
    h.run();
    h.run();
    h.get_by_label("SCH Library – 1 components");
    assert_eq!(names(&lib), ["RES"]);
}

/// R5: Edit Footprint opens the library footprint in the board editor (own tab); a pad dragged 1 mm right is one undo
/// step, File › Save writes the PcbLib (PcbLib writer v0) and the library reads back with the moved pad.
#[test]
fn footprint_edit_and_save() {
    use tr_model::units::{mil, mm, Point};
    let prj = synthetic_project();
    let lib = prj.parent().unwrap().join("Sample.PcbLib");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.get_by_label_contains("Other Documents").click();
    h.run();
    let at = h.get_by_label("Sample.PcbLib").rect().center();
    double_click_at(&mut h, at, egui::Modifiers::NONE);
    h.run();
    h.get_by_label("Edit Footprint").click();
    h.run();
    h.run();
    let key = "Sample.PcbLib|R0603".to_string();
    assert!(h.state().open_tabs().contains(&Tab::Document(key.clone())));
    let view = *h.state().project.as_ref().unwrap().views.get(&key).unwrap();
    let pad_x = |h: &Harness<'static, TracetiumApp>| -> Vec<i64> {
        let b = h.state().project.as_ref().unwrap().boards[&key]
            .as_ref()
            .unwrap()
            .board();
        let mut v: Vec<i64> = b.pads().iter().map(|p| p.position.x).collect();
        v.sort();
        v
    };
    assert_eq!(pad_x(&h), [mil(-30.0), mil(30.0)]);
    let from = view.to_screen(Point::new(mil(30.0), 0));
    let to = view.to_screen(Point::new(mil(30.0) + mm(1.02), 0));
    drag(&mut h, from, to);
    let d = tr_model::units::from_refeda(tr_model::units::to_refeda(mm(1.0)));
    assert_eq!(
        pad_x(&h),
        [mil(-30.0), mil(30.0) + d],
        "pad dragged (0.1 mm grid)"
    );
    assert!(h.state().project.as_ref().unwrap().is_dirty(&key));
    // Place › Pad (P, P in a footprint tab): a copy of the newest pad, designator 3
    let spot = view.to_screen(Point::new(0, mm(0.5)));
    h.hover_at(spot);
    h.run();
    h.key_press(egui::Key::P);
    h.run();
    h.key_press(egui::Key::P);
    h.run();
    assert_eq!(h.state().tool.as_ref().map(|t| t.name()), Some("Pad"));
    click(&mut h, spot, egui::PointerButton::Primary);
    h.key_press(egui::Key::Escape);
    h.run();
    let names = |h: &Harness<'static, TracetiumApp>| -> Vec<String> {
        let b = h.state().project.as_ref().unwrap().boards[&key]
            .as_ref()
            .unwrap()
            .board();
        let mut v: Vec<String> = b.pads().iter().map(|p| p.name.clone()).collect();
        v.sort();
        v
    };
    assert_eq!(names(&h), ["1", "2", "3"], "pad placed");
    // select pad 1 and Delete
    let p1 = view.to_screen(Point::new(mil(-30.0), 0));
    click(&mut h, p1, egui::PointerButton::Primary);
    h.key_press(egui::Key::Delete);
    h.run();
    assert_eq!(names(&h), ["2", "3"], "pad 1 deleted");
    // Properties › Designator of the moved pad: "A1" (selected the way a click does – click selection is covered above)
    let id2 = {
        let b = h.state().project.as_ref().unwrap().boards[&key]
            .as_ref()
            .unwrap()
            .board();
        b.pads()
            .iter()
            .find(|p| p.name == "2")
            .map(|p| tr_model::ObjectId::from(p.id))
            .unwrap()
    };
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_selection
        .insert(key.clone(), vec![id2]);
    h.run();
    h.get_by_label("Pad");
    // the Designator field (the panel also has X / Y fields since owner click-test #4 item 2)
    h.query_all(by().role(egui::accesskit::Role::TextInput))
        .find(|n| n.value().as_deref() == Some("2"))
        .expect("Designator field showing 2")
        .focus();
    h.run();
    h.key_press(egui::Key::End);
    h.key_press(egui::Key::Backspace);
    h.run();
    h.query_all(by().role(egui::accesskit::Role::TextInput))
        .find(|n| n.is_focused())
        .expect("focused Designator field")
        .type_text("A1");
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
    assert_eq!(names(&h), ["3", "A1"], "pad renamed in Properties");
    h.hover_at(from);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.starts_with("Saved R0603 in")),
        "{:?}",
        h.state().messages
    );
    let fps = tr_io_refeda::pcblib::read_pcblib(&lib).unwrap();
    let mut saved: Vec<(String, i64)> = fps[0]
        .board
        .pads()
        .iter()
        .map(|p| (p.name.clone(), p.position.x))
        .collect();
    saved.sort();
    assert_eq!(
        saved,
        [("3".to_string(), 0), ("A1".to_string(), mil(30.0) + d)],
        "saved in the library: moved + renamed pad, new pad, deleted pad gone"
    );
    assert!(!h.state().project.as_ref().unwrap().is_dirty(&key));
}

/// R5: PCB Library › Add creates PCBComponent_1 in the file, Delete + Confirm Delete removes the selected footprint.
#[test]
fn footprint_library_add_and_delete() {
    let prj = synthetic_project();
    let lib = prj.parent().unwrap().join("Sample.PcbLib");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.get_by_label_contains("Other Documents").click();
    h.run();
    let at = h.get_by_label("Sample.PcbLib").rect().center();
    double_click_at(&mut h, at, egui::Modifiers::NONE);
    h.run();
    h.get_by_label("Add").click();
    h.run();
    h.run();
    h.get_by_label("PCB Library – 2 footprints");
    let names = |p: &std::path::Path| -> Vec<String> {
        tr_io_refeda::pcblib::read_pcblib(p)
            .unwrap()
            .into_iter()
            .map(|f| f.name)
            .collect()
    };
    assert_eq!(names(&lib), ["PCBComponent_1", "R0603"]);
    h.get_by_label("Delete").click();
    h.run();
    h.get_by_label("Delete PCBComponent_1 from the library?");
    h.get_by_label("Confirm Delete").click();
    h.run();
    h.run();
    h.get_by_label("PCB Library – 1 footprints");
    assert_eq!(names(&lib), ["R0603"]);
}

/// R5 slice 2: a footprint library of the project opens as a tab: footprint list, the footprint drawn by the board
/// painter, pad count / height / description.
#[test]
fn footprint_library_document_view() {
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.get_by_label_contains("Other Documents").click();
    h.run();
    let at = h.get_by_label("Sample.PcbLib").rect().center();
    double_click_at(&mut h, at, egui::Modifiers::NONE);
    h.run();
    h.get_by_label("PCB Library – 1 footprints");
    assert!(
        h.get_all_by_label("R0603").count() >= 2,
        "list entry + heading"
    );
    h.get_by_label("– 2 pads – height 0.508 mm – Resistor 0603");
    let st = h
        .state()
        .last_paint
        .get("Sample.PcbLib")
        .copied()
        .unwrap_or_default();
    assert!(st.shapes >= 1 || st.objects >= 1, "footprint drawn: {st:?}");
}

/// R5: an integrated library opens with both sides (Footprints / Symbols switch).
#[test]
fn integrated_library_document_both_sides() {
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Sample.IntLib");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.get_by_label("PCB Library – 1 footprints");
    h.get_by_label("Symbols").click();
    h.run();
    h.get_by_label("SCH Library – 1 components");
    h.get_by_label("– Resistor – 2 pins");
}

/// R4: an OutJob of the project opens as a tab (outputs with type / name / document / engine support); Generate
/// Content writes every enabled supported output and reports the rest.
#[test]
fn outjob_document_generate_content() {
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.OutJob");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.get_by_label("OutJob Demo.OutJob – 6 outputs");
    h.get_by_label("Gerber X2 Files");
    h.get_by_label("Export STEP");
    // Settings column: the P&P setup the engine applies
    h.get_by_label(
        "mm, CSV, columns: Designator / Comment / Footprint / Center-X / Center-Y / Layer / Rotation",
    );
    assert_eq!(
        h.query_all_by_label("not yet").count(),
        0,
        "every sample output is generated"
    );
    h.get_by_label("Generate Content").click();
    h.run();
    let m = h.state().messages.clone();
    assert!(
        m[0].starts_with("OutJob Demo.OutJob: 5 outputs generated (")
            && m[0].ends_with("0 not supported yet, 1 disabled"),
        "{m:?}"
    );
    assert!(out_has_step(&prj), "{m:?}");
    let out = prj.parent().unwrap().join("Project Outputs for Demo");
    // R4 OutJob names (R20261103T0608): the Folder Structure medium's [PublishSettings] expressions name the folders
    // and single-file outputs (project parameter Revision = B); multi-file Gerber keeps the engine's layer names
    for f in [
        // Gerber X2: reference layer labels from the X2 FileFunction + the X2 drill files
        "OUTING_Demo_Rev_B/Demo_GerberX2/Demo_Gerber X2 Files_Copper_Signal_Top.gbr",
        "OUTING_Demo_Rev_B/Demo_GerberX2/Demo_Gerber X2 Files_Copper_Signal_Bot.gbr",
        "OUTING_Demo_Rev_B/Demo_GerberX2/Demo_Gerber X2 Files_Legend_Top.gbr",
        "OUTING_Demo_Rev_B/Demo_GerberX2/Demo_Gerber X2 Files_PTH_Drill.gbr",
        "OUTING_Demo_Rev_B/Demo_GerberX2/drill_pth.drl",
        "OUTING_Demo_Rev_B/Demo_Pick Place/Demo_Generates pick and place files.csv",
        "OUTING_Demo_Rev_B/Demo_BOM/Demo_Bill of Materials.csv",
        "OUTING_Demo_Rev_B/Demo_BOM/Demo_Bill of Materials.xlsx",
        "PDF/Demo.pdf",
    ] {
        assert!(out.join(f).exists(), "{f} missing; {m:?}");
    }
    // R4 OutJob P&P settings: the reference report layout with the OutJob's columns (Comment + Footprint shown)
    let pnp = std::fs::read_to_string(
        out.join("OUTING_Demo_Rev_B/Demo_Pick Place/Demo_Generates pick and place files.csv"),
    )
    .unwrap();
    let lines: Vec<&str> = pnp.split("\r\n").collect();
    assert_eq!(lines[0], "Tracetium Pick and Place Locations");
    assert!(
        lines[1].ends_with("Demo_Generates pick and place files.csv"),
        "{}",
        lines[1]
    );
    assert_eq!(lines[3], "=".repeat(120));
    assert_eq!(
        &lines[8..12],
        [
            "Revision:   Not in VersionControl",
            "Variant:    No variations",
            "Units used: mm",
            ""
        ]
    );
    assert_eq!(
        lines[12],
        "\"Designator\",\"Comment\",\"Footprint\",\"Center-X(mm)\",\"Center-Y(mm)\",\"Layer\",\"Rotation\""
    );
    assert!(
        lines.iter().any(|l| l.starts_with("\"R1\",")
            && l.contains("mm\",\"")
            && l.contains("\"TopLayer\"")),
        "{pnp}"
    );
    assert!(!pnp.contains("\"MH1\""), "Standard (No BOM) not placed");
    assert!(
        !out.join("Test Points").exists(),
        "disabled output not generated"
    );
}

fn out_has_step(prj: &std::path::Path) -> bool {
    prj.parent()
        .unwrap()
        .join("Project Outputs for Demo/STEP/Demo.step")
        .exists()
}

/// R3: Properties of a selected part – Show Designator / Show Comment switch its texts (one undo step) and File › Save
/// stores them as the component's NAMEON / COMMENTON.
#[test]
fn board_component_show_comment_and_save() {
    use tr_model::units::{mil, Point};
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let comment_hidden = |b: &tr_model::Board| {
        b.texts()
            .iter()
            .find(|t| t.role == tr_model::TextRole::Comment)
            .map(|t| t.hidden)
    };
    let board = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
            .as_ref()
            .unwrap()
            .board()
            .clone()
    };
    assert_eq!(
        comment_hidden(&board(&h)),
        Some(true),
        "COMMENTON=FALSE in the file"
    );
    assert_eq!(
        board(&h).components().iter().next().unwrap().comment,
        "10k",
        "comment = the comment text"
    );
    let view = *h
        .state()
        .project
        .as_ref()
        .unwrap()
        .views
        .get("Demo.PcbDoc")
        .unwrap();
    click(
        &mut h,
        view.to_screen(Point::new(mil(600.0), mil(600.0))),
        egui::PointerButton::Primary,
    );
    h.get_by_label("Show Comment").click();
    h.run();
    assert_eq!(comment_hidden(&board(&h)), Some(false));
    let label = h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
        .as_ref()
        .unwrap()
        .ed
        .undo_label()
        .map(String::from);
    assert_eq!(label.as_deref(), Some("Show Comment"));
    h.hover_at(view.to_screen(Point::new(mil(600.0), mil(600.0))));
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let file = prj.parent().unwrap().join("Demo.PcbDoc");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&file).unwrap();
    assert_eq!(
        comment_hidden(&back),
        Some(false),
        "{:?}",
        h.state().messages
    );
}

/// R4: Project › Variants – with a variant current, its not-fitted parts are left out of the pick and place file.
#[test]
fn project_variant_drives_pick_and_place() {
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let pnp = prj
        .parent()
        .unwrap()
        .join("Project Outputs for Demo/Pick Place/Pick Place for Demo.csv");
    h.state_mut()
        .generate_outputs("Demo.PcbDoc", tr_ui::OutputKind::PickPlace);
    assert!(
        std::fs::read_to_string(&pnp).unwrap().contains("R1"),
        "fitted without a variant"
    );
    // a "Standard (No BOM)" part (sample MH1) is not placed (the reference P&P setting Include Standard (No BOM)
    // Items is off – tests/pnp_variants_reference.rs) and never in the BOM
    assert!(!std::fs::read_to_string(&pnp).unwrap().contains("MH1"));
    h.state_mut()
        .generate_outputs("Demo.PcbDoc", tr_ui::OutputKind::Bom);
    let bom = prj
        .parent()
        .unwrap()
        .join("Project Outputs for Demo/BOM/Demo BOM.csv");
    let bom_text = std::fs::read_to_string(&bom).unwrap_or_default();
    assert!(
        bom_text.contains("R1") && !bom_text.contains("MH1"),
        "{bom_text}"
    );
    // the reported point is the pads' bounding-box centre (the reference tool's "Center")
    {
        let p = h.state().project.as_ref().unwrap();
        let b = p.boards["Demo.PcbDoc"].as_ref().unwrap().board();
        let c = b.component_by_designator("R1").unwrap();
        let at = tr_out::assembly::place_point(b, c, tr_out::assembly::PlacePoint::PadCenter)
            - b.origin();
        let x = format!("{:.4}", tr_model::units::to_mm(at.x));
        let line = std::fs::read_to_string(&pnp)
            .unwrap()
            .lines()
            .find(|l| l.starts_with("R1,"))
            .unwrap()
            .to_string();
        assert!(
            line.contains(&format!(",{x},")),
            "{line} vs pad centre x {x}"
        );
    }
    h.get_by_label("Project").click();
    h.run();
    h.get_by_label_contains("Variants").click();
    h.run();
    h.get_by_label("Without R1").click();
    h.run();
    assert_eq!(h.state().variant.as_deref(), Some("Without R1"));
    h.state_mut()
        .generate_outputs("Demo.PcbDoc", tr_ui::OutputKind::PickPlace);
    assert!(
        !std::fs::read_to_string(&pnp).unwrap().contains("R1"),
        "not fitted in the variant"
    );
}

/// R4: Reports › Bill of Materials – All Variants writes one BOM per variant (and one without variations).
#[test]
fn bom_for_all_variants_in_one_go() {
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.get_by_label("Reports").click();
    h.run();
    h.get_by_label("Bill of Materials – All Variants").click();
    h.run();
    let bom = prj.parent().unwrap().join("Project Outputs for Demo/BOM");
    let all = std::fs::read_to_string(bom.join("No Variations/Demo BOM.csv")).unwrap();
    let without = std::fs::read_to_string(bom.join("Without R1/Demo BOM.csv")).unwrap();
    assert!(all.contains("R1,10k") && all.contains(",Yes"), "{all}");
    assert!(
        without.contains(",No") && !without.contains(",Yes"),
        "R1 not fitted in the variant: {without}"
    );
    // alternate part: the variant's Comment value replaces R1's
    let alt = std::fs::read_to_string(bom.join("R1 22k/Demo BOM.csv")).unwrap();
    assert!(alt.contains("R1,22k") && !alt.contains("10k"), "{alt}");
    assert!(h.state().messages[0].starts_with("Bill of Materials – all variants: 3 variants"));
    // R4: pick and place of the alternate-part variant carries the variant's comment too
    h.state_mut().variant = Some("R1 22k".into());
    let files = h
        .state_mut()
        .generate_outputs("Demo.PcbDoc", tr_ui::OutputKind::PickPlace);
    let pnp = std::fs::read_to_string(&files[0]).unwrap();
    assert!(pnp.contains("R1,22k,") && !pnp.contains("10k"), "{pnp}");
}

// --- File › Open Project usability (bug 2026-10-31: native dialog, quoted path, folder, empty input, recent,
// drag & drop) ---

static PICKED: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);
static PICK_START: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);

fn fake_picker(start: Option<&std::path::Path>) -> Result<Option<std::path::PathBuf>, String> {
    *PICK_START.lock().unwrap() = start.map(|p| p.to_path_buf());
    Ok(PICKED.lock().unwrap().clone())
}

static NO_DIALOG_CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Host without a system dialog (Linux without an xdg desktop portal, audit F-E03).
fn no_dialog_picker(_: Option<&std::path::Path>) -> Result<Option<std::path::PathBuf>, String> {
    NO_DIALOG_CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    Err("no xdg desktop portal (test)".into())
}

/// Audit F-E03: without a system dialog File › Open Project… opens the app's own path window with the reason (no
/// helper program), hides Browse…, and does not ask the host again; the typed path then opens the project.
#[test]
fn open_project_without_a_system_dialog_falls_back_to_the_path_window() {
    let prj = synthetic_project();
    let (mut h, _) = isolated_harness("nodialog");
    h.state_mut().file_picker = Some(no_dialog_picker);
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Open Project…").click();
    h.run();
    h.get_by_label("Project file (.PrjPcb / .TrMbd), its folder or a project document:");
    h.get_by_label_contains("No system file dialog: no xdg desktop portal (test)");
    assert!(h.query_by_label("Browse…").is_none());
    // the next File › Open Project… / Ctrl+O goes straight to this window (same entry point the menu uses)
    h.state_mut().browse_open();
    h.run();
    assert_eq!(NO_DIALOG_CALLS.load(std::sync::atomic::Ordering::SeqCst), 1);
    h.get_by_role(egui::accesskit::Role::TextInput).focus();
    h.run();
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text(&format!("\"{}\"", prj.display()));
    h.run();
    h.get_by_label("Open").click();
    h.run();
    assert!(
        h.state().project.is_some(),
        "messages: {:?}",
        h.state().messages
    );
}

fn isolated_harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let cfg = std::env::temp_dir().join(format!("tr-ui-cfg-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cfg);
    let mut app = TracetiumApp::new();
    app.config_dir = Some(cfg.clone());
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, cfg)
}

fn open_path_window_and_type(h: &mut Harness<'static, TracetiumApp>, text: &str) {
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Open Project by Path…").click();
    h.run();
    h.get_by_role(egui::accesskit::Role::TextInput).focus();
    h.run();
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text(text);
    h.run();
}

#[test]
fn open_project_quoted_path_folder_and_empty_input() {
    let prj = synthetic_project();
    let (mut h, cfg) = isolated_harness("quoted");
    // empty input: Open is disabled
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Open Project by Path…").click();
    h.run();
    assert!(
        egui_kittest::kittest::NodeT::accesskit_node(&h.get_by_label("Open")).is_disabled(),
        "Open must be disabled while the field is empty"
    );
    // quoted path (Windows "Copy as path")
    h.get_by_role(egui::accesskit::Role::TextInput).focus();
    h.run();
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text(&format!("  \"{}\" ", prj.display()));
    h.run();
    h.get_by_label("Open").click();
    h.run();
    assert!(
        h.state().project.is_some(),
        "messages: {:?}",
        h.state().messages
    );
    // the project went into File › Recent Projects and the config file
    assert_eq!(h.state().recent.len(), 1);
    assert!(std::fs::read_to_string(cfg.join("recent_projects.txt"))
        .unwrap()
        .contains("Demo.PrjPcb"));
    // folder path opens the single project inside
    let (mut h2, _) = isolated_harness("folder");
    open_path_window_and_type(&mut h2, prj.parent().unwrap().to_str().unwrap());
    h2.get_by_label("Open").click();
    h2.run();
    assert!(
        h2.state().project.is_some(),
        "messages: {:?}",
        h2.state().messages
    );
    // a missing file: a sentence in the window, no os error code
    let (mut h3, _) = isolated_harness("missing");
    open_path_window_and_type(&mut h3, "\"/no/such/dir/X.PrjPcb\"");
    h3.get_by_label("Open").click();
    h3.run();
    assert!(h3.state().project.is_none());
    let m = h3.state().messages.join("|");
    assert!(
        m.contains("Not found: /no/such/dir/X.PrjPcb") && !m.contains("os error"),
        "{m}"
    );
    // shown in the Open Project window (and in Messages)
    assert!(
        h3.query_all_by_label("Not found: /no/such/dir/X.PrjPcb")
            .count()
            >= 2
    );
}

#[test]
fn folder_with_several_projects_lists_them_to_pick() {
    let prj = synthetic_project();
    let dir = prj.parent().unwrap();
    std::fs::copy(&prj, dir.join("Second.PrjPcb")).unwrap();
    let (mut h, _) = isolated_harness("several");
    open_path_window_and_type(&mut h, dir.to_str().unwrap());
    h.get_by_label("Open").click();
    h.run();
    assert!(h.state().project.is_none());
    h.get_by_label("Several projects in this folder – pick one:");
    h.get_by_label("Second.PrjPcb").click();
    h.run();
    assert_eq!(h.state().project.as_ref().unwrap().project.name, "Second");
}

#[test]
fn file_open_project_uses_the_native_dialog_and_recent_projects_reopens() {
    let prj = synthetic_project();
    let (mut h, _) = isolated_harness("dialog");
    h.state_mut().file_picker = Some(fake_picker);
    *PICKED.lock().unwrap() = Some(prj.clone());
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Open Project…").click();
    h.run();
    assert!(
        h.state().project.is_some(),
        "messages: {:?}",
        h.state().messages
    );
    // no path window when the native dialog is available
    assert!(h
        .query_by_label("Project file (.PrjPcb / .TrMbd), its folder or a project document:")
        .is_none());
    // second time the dialog starts in the folder of the last project
    *PICKED.lock().unwrap() = None; // user cancels
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Open Project…").click();
    h.run();
    let start = PICK_START.lock().unwrap().clone().unwrap();
    assert_eq!(
        std::fs::canonicalize(start).unwrap(),
        std::fs::canonicalize(prj.parent().unwrap()).unwrap()
    );
    // File › Recent Projects lists it and reopens it after another project replaced it
    let entry = h.state().recent[0].display().to_string();
    h.state_mut().project = None;
    h.get_by_label("File").click();
    h.run();
    h.get_by_label_contains("Recent Projects").click();
    h.run();
    h.get_by_label(&entry).click();
    h.run();
    assert!(
        h.state().project.is_some(),
        "messages: {:?}",
        h.state().messages
    );
}

#[test]
fn dropping_a_document_onto_the_window_opens_its_project_and_the_document() {
    let prj = synthetic_project();
    let (mut h, _) = isolated_harness("drop");
    h.input_mut()
        .dropped_files
        .push(std::sync::Arc::new(TestDrop(
            prj.parent().unwrap().join("Top.SchDoc"),
        )));
    h.run();
    assert!(
        h.state().project.is_some(),
        "messages: {:?}",
        h.state().messages
    );
    assert!(h
        .state()
        .open_tabs()
        .contains(&Tab::Document("Top.SchDoc".into())));
}

#[derive(Debug)]
struct TestDrop(std::path::PathBuf);
impl egui::DroppedFile for TestDrop {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

/// R3: Tools › Interactive Length Tuning – click the sample track (370 mil), move along it, click: accordion meanders
/// lengthen the chain towards the target (one undo step "Interactive Length Tuning"), Ctrl+Z restores it, File › Save
/// writes the tuned copper.
#[test]
fn interactive_length_tuning_meanders_a_track() {
    use tr_model::units::{mil, Point};
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let board = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
            .as_ref()
            .unwrap()
            .board()
            .clone()
    };
    let net_len = |b: &tr_model::Board| -> f64 {
        let sig = b
            .tracks()
            .iter()
            .find(|t| t.start == Point::new(mil(630.0), mil(600.0)))
            .map(|t| t.net)
            .unwrap_or(None);
        b.tracks()
            .iter()
            .filter(|t| t.net == sig && t.layer == tr_model::Layer::Copper(0))
            .map(|t| {
                let dx = (t.end.x - t.start.x) as f64;
                let dy = (t.end.y - t.start.y) as f64;
                (dx * dx + dy * dy).sqrt()
            })
            .sum::<f64>()
            + b.arcs().iter().map(|_| 0.0).sum::<f64>()
    };
    let b0 = board(&h);
    let len0 = net_len(&b0);
    assert!(
        (tr_model::units::to_mil(len0 as i64) - 370.0).abs() < 0.01,
        "{len0}"
    );
    h.get_by_label("Tools").click();
    h.run();
    h.get_by_label("Interactive Length Tuning").click();
    h.run();
    assert_eq!(h.state().tool, Some(tr_ui::Tool::BoardTune));
    let view = *h
        .state()
        .project
        .as_ref()
        .unwrap()
        .views
        .get("Demo.PcbDoc")
        .unwrap();
    click(
        &mut h,
        view.to_screen(Point::new(mil(680.0), mil(600.0))),
        egui::PointerButton::Primary,
    );
    assert!(
        h.state().tune.as_ref().unwrap().start.is_some(),
        "track picked"
    );
    // tool window with the target (default: base length + 2 mm, rounded up)
    h.get_by_label("Target length (mm)");
    assert_eq!(h.state().tune.as_ref().unwrap().target_mm, 12.0);
    let end = view.to_screen(Point::new(mil(980.0), mil(600.0)));
    h.hover_at(end);
    h.run();
    h.run_steps(5);
    let st = h.state().tune.as_ref().unwrap().status.clone();
    assert!(st.contains("meanders"), "{st}");
    assert!(!h.state().tune.as_ref().unwrap().preview.is_empty());
    click(&mut h, end, egui::PointerButton::Primary);
    let b1 = board(&h);
    let len1 = net_len(&b1);
    assert!(
        tr_model::units::to_mm(len1 as i64) > tr_model::units::to_mm(len0 as i64) + 1.5,
        "tuned: {} → {} mm ({st})",
        tr_model::units::to_mm(len0 as i64),
        tr_model::units::to_mm(len1 as i64)
    );
    assert!(b1.tracks().len() > b0.tracks().len());
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.starts_with("Interactive Length Tuning: Length")),
        "{:?}",
        h.state().messages
    );
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().tool, None);
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Undo Interactive Length Tuning  Ctrl+Z")
        .click();
    h.run();
    assert_eq!(
        board(&h).tracks().len(),
        b0.tracks().len(),
        "undo restores the chain"
    );
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Redo Interactive Length Tuning  Ctrl+Y")
        .click();
    h.run();
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    let file = prj.parent().unwrap().join("Demo.PcbDoc");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&file).unwrap();
    assert_eq!(
        back.tracks().len(),
        b1.tracks().len(),
        "{:?}",
        h.state().messages
    );
    assert!((net_len(&back) - len1).abs() < 10.0);
}

/// R3: Place › Interactive Differential Pair Routing – click pad P1 of pair DP (sample board): the partner starts at
/// N1, both members follow the cursor as a coupled pair; click fixes them (one undo step), File › Save writes them.
#[test]
fn interactive_differential_pair_routing() {
    use tr_model::units::Point;
    let prj = synthetic_project();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let board = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().boards["Demo.PcbDoc"]
            .as_ref()
            .unwrap()
            .board()
            .clone()
    };
    let b0 = board(&h);
    let dp = b0.diff_pairs().iter().next().unwrap().clone();
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Interactive Differential Pair Routing")
        .click();
    h.run();
    assert_eq!(h.state().tool, Some(tr_ui::Tool::BoardPairRoute));
    let view = *h
        .state()
        .project
        .as_ref()
        .unwrap()
        .views
        .get("Demo.PcbDoc")
        .unwrap();
    use tr_model::units::mm;
    let pad_p = b0.pads().iter().find(|p| p.name == "P1").unwrap().position;
    let pad_n = b0.pads().iter().find(|p| p.name == "N1").unwrap().position;
    click(&mut h, view.to_screen(pad_p), egui::PointerButton::Primary);
    let st = h.state().pair.as_ref().unwrap().start;
    assert_eq!(
        st.map(|s| (s.0, s.1)),
        Some((pad_p, pad_n)),
        "{:?}",
        h.state().messages
    );
    // pointer 0.1 mm below the pair's centre line (exactly on it tr-route builds a degenerate end jog – reported to
    // the LRT lane in the model notes)
    // pointer along the pair, 0.1 mm off the centre line (exactly on it tr-route builds a degenerate end jog –
    // reported to the LRT lane in the model notes); '*' drops a via pair and continues on the bottom layer
    let mid = view.to_screen(Point::new(mm(25.4), mm(7.3)));
    h.hover_at(mid);
    h.run();
    h.run_steps(5);
    let ps = h.state().pair.as_ref().unwrap();
    assert!(
        !ps.preview.is_empty() && ps.clean,
        "preview {} clean {}",
        ps.preview.len(),
        ps.clean
    );
    let nv0 = b0.vias().len();
    h.event(egui::Event::Text("*".into()));
    h.run();
    let b2 = board(&h);
    assert_eq!(b2.vias().len(), nv0 + 2, "{:?}", h.state().messages);
    let on = |b: &tr_model::Board, n| b.tracks().iter().filter(|t| t.net == Some(n)).count();
    assert!(
        on(&b2, dp.positive) >= 2 && on(&b2, dp.negative) >= 2,
        "{:?}",
        h.state().messages
    );
    assert_eq!(
        h.state().pair.as_ref().unwrap().start.map(|s| s.2),
        Some(1),
        "continues on the bottom layer from the vias"
    );
    let end = view.to_screen(Point::new(mm(30.0), mm(7.3)));
    h.hover_at(end);
    h.run();
    h.run_steps(5);
    click(&mut h, end, egui::PointerButton::Primary);
    let b1 = board(&h);
    let on_bottom = b1
        .tracks()
        .iter()
        .filter(|t| {
            t.layer == tr_model::Layer::Copper(1)
                && (t.net == Some(dp.positive) || t.net == Some(dp.negative))
        })
        .count();
    assert!(on_bottom >= 2, "{:?}", h.state().messages);
    assert!(
        h.state().pair.as_ref().unwrap().start.is_none(),
        "a click ends the route"
    );
    // Esc leaves the tool
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().tool, None);
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Undo Interactive Differential Pair Routing  Ctrl+Z");
    h.key_press(egui::Key::Escape);
    h.run();
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    let file = prj.parent().unwrap().join("Demo.PcbDoc");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&file).unwrap();
    let pb = back.net_by_name("DP_P").unwrap().id;
    let nb = back.net_by_name("DP_N").unwrap().id;
    assert_eq!(
        on(&back, pb),
        on(&b1, dp.positive),
        "{:?}",
        h.state().messages
    );
    assert_eq!(on(&back, nb), on(&b1, dp.negative));
}

/// Start page: Open Project… / Open Project by Path… buttons and the recent projects as links (click opens).
#[test]
fn start_page_lists_recent_projects_and_opens_one() {
    let prj = synthetic_project();
    let (mut h, _) = isolated_harness("startpage");
    h.state_mut().recent = vec![prj.clone()];
    h.run();
    h.get_by_label("Recent projects and assemblies");
    h.get_by_label("Demo.PrjPcb").click();
    h.run();
    assert!(
        h.state().project.is_some(),
        "messages: {:?}",
        h.state().messages
    );
    // the path window from the start page
    h.state_mut().project = None;
    h.run();
    h.get_by_label("Open by Path…").click();
    h.run();
    h.get_by_label("Project file (.PrjPcb / .TrMbd), its folder or a project document:");
}

/// R4 (R20261103T0108): Reports › Bill of Materials lists the COMPILED SCHEMATIC like RefEDA – a part that exists only
/// on a sheet (no footprint on the board) is in the BOM too, and Messages says so. Fixture: the sample's schematic R1
/// renamed to R7 on Child.SchDoc (the board keeps R1), then the real menu path.
#[test]
fn bom_lists_schematic_only_parts() {
    let prj = synthetic_project();
    let child = prj.parent().unwrap().join("Child.SchDoc");
    let bytes = std::fs::read(&child).unwrap();
    let mut sh = tr_io_refeda::schdoc::read_schdoc(&child).unwrap();
    let n = sh
        .objects
        .iter_mut()
        .filter(|o| o.kind == tr_model::sch::SchKind::Designator && o.text == "R1")
        .map(|o| {
            o.text = "R7".into();
            o.raw = None; // edited: the writer re-serialises it
        })
        .count();
    assert_eq!(n, 1);
    tr_io_refeda::schdoc::write_schdoc(&sh, Some(&bytes), &child).unwrap();
    let back = tr_io_refeda::schdoc::read_schdoc(&child).unwrap();
    assert!(back
        .objects
        .iter()
        .any(|o| o.kind == tr_model::sch::SchKind::Designator && o.text == "R7"));
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.get_by_label("Reports").click();
    h.run();
    h.get_by_label("Bill of Materials").click();
    h.run();
    let bom = prj
        .parent()
        .unwrap()
        .join("Project Outputs for Demo/BOM/Demo BOM.csv");
    let text = std::fs::read_to_string(&bom).unwrap_or_default();
    assert!(
        text.contains("R7"),
        "schematic-only part listed: {text} {:?}",
        h.state().messages
    );
    assert!(text.contains("R1"), "board part listed: {text}");
    assert!(!text.contains("MH1"), "Standard (No BOM) stays out: {text}");
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.contains("1 schematic-only part")),
        "{:?}",
        h.state().messages
    );
}

/// R4 (R20261103T0407): Project › Release… builds `Releases/<project>_<rev>/` (sources, outputs, checks, manifest with
/// SHA-256) + a deterministic zip; the same revision is refused; a second revision gives byte-equal outputs.
#[test]
fn project_release_package() {
    let prj = synthetic_project();
    let dir = prj.parent().unwrap().to_path_buf();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h.get_by_label("Project").click();
    h.run();
    h.get_by_label("Release…").click();
    h.run();
    h.get_by_label("Release").click();
    h.run();
    let zip = dir.join("Releases/Demo_A.zip");
    assert!(zip.is_file(), "{:?}", h.state().messages);
    let rel = dir.join("Releases/Demo_A");
    let man = std::fs::read_to_string(rel.join("manifest.json")).unwrap();
    for must in [
        "\"revision\": \"A\"",
        "sources/Demo.PrjPcb",
        "outputs/Gerber/",
        "outputs/IPC-2581/",
        "outputs/BOM/",
        "outputs/Pick Place/",
        "checks/validate.txt",
        "\"erc_errors\"",
    ] {
        assert!(man.contains(must), "{must} missing in\n{man}");
    }
    // every listed hash is the file's own
    for l in man.lines().filter(|l| l.contains("\"sha256\"")) {
        let path = l
            .split("\"path\": \"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        let sha = l
            .split("\"sha256\": \"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        let b = std::fs::read(rel.join(path)).unwrap();
        assert_eq!(tr_ui::release::sha256_hex(&b), sha, "{path}");
    }
    assert!(
        h.state().messages[0].starts_with("Release Demo_A:"),
        "{:?}",
        h.state().messages
    );
    // same revision again: refused, nothing overwritten
    let before = std::fs::read(&zip).unwrap();
    assert!(h.state_mut().release("A").is_err());
    assert_eq!(std::fs::read(&zip).unwrap(), before);
    // revision B: every output file byte-equal to A (deterministic outputs)
    h.state_mut().release("B").unwrap();
    let a = tr_ui::release::files_under(&rel.join("outputs"));
    let b = tr_ui::release::files_under(&dir.join("Releases/Demo_B/outputs"));
    assert_eq!(a.len(), b.len());
    let differ: Vec<&String> = a
        .iter()
        .zip(&b)
        .filter(|((_, pa), (_, pb))| std::fs::read(pa).unwrap() != std::fs::read(pb).unwrap())
        .map(|((r, _), _)| r)
        .collect();
    assert!(
        differ.is_empty(),
        "outputs differ between two releases: {differ:?}"
    );
    assert!(h.state_mut().release("bad/rev").is_err());
}

/// A mouse click in separate frames (press, release) like a real pointer.
fn pointer_click(h: &mut Harness<'static, TracetiumApp>, label: &str) {
    let pos = h.get_by_label(label).rect().center();
    h.hover_at(pos);
    h.run();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        });
        h.run();
    }
}

#[test]
fn menus_open_while_a_dialog_window_is_shown() {
    // R20261105T1110 observation: with the Open Project window open a click on File did nothing –
    // every dialog window opened at (16, 16) over the menu bar and took the click
    let (mut h, _) = isolated_harness("menu_with_dialog");
    h.state_mut().file_picker = Some(no_dialog_picker);
    pointer_click(&mut h, "File");
    pointer_click(&mut h, "Open Project by Path…");
    h.get_by_label("Project file (.PrjPcb / .TrMbd), its folder or a project document:");
    pointer_click(&mut h, "File");
    assert!(
        h.query_by_label("Open Project by Path…").is_some(),
        "File menu did not open while the Open Project window is shown"
    );
    pointer_click(&mut h, "Edit");
    assert!(h.query_by_label("Open Project by Path…").is_none());
    pointer_click(&mut h, "Help");
    pointer_click(&mut h, "About Tracetium…");
    h.get_by_label("Project file (.PrjPcb / .TrMbd), its folder or a project document:");
    for menu in ["File", "Edit", "View", "Help"] {
        pointer_click(&mut h, menu);
        let item = if menu == "File" {
            "Open Project by Path…"
        } else {
            "About Tracetium…"
        };
        if menu == "File" || menu == "Help" {
            assert!(
                h.query_by_label(item).is_some(),
                "{menu} menu did not open over two dialogs"
            );
        }
        h.key_press(egui::Key::Escape);
        h.run();
    }
    // every window lies below the menu bar
    let bar_bottom = h.get_by_label("File").rect().bottom();
    h.ctx.memory(|m| {
        for l in m.layer_ids().filter(|l| l.order == egui::Order::Middle) {
            if let Some(r) = m.area_rect(l.id) {
                assert!(
                    r.top() >= bar_bottom,
                    "window {r:?} reaches into the menu bar (bottom {bar_bottom})"
                );
            }
        }
    });
}

/// Q-115 (finding of docs/IDEAS.md): the value of a rule – the Value column of the rules lists and `value` of the MCP
/// tool get_rules – is a sentence for EVERY rule kind, never Rust debug text. One instance of each kind: no value
/// holds `{`, `}`, `Some(` or `None`; the sentences of the kinds that used to fall through are pinned.
#[test]
fn rule_values_are_sentences_for_every_kind() {
    use tr_model::{mm, ConnectStyle, Range3, RuleKind as K};
    let r3 = |a: f64, b: f64, c: f64| Range3 {
        min: mm(a),
        preferred: mm(b),
        max: mm(c),
    };
    let relief = ConnectStyle::Relief {
        conductor_width: mm(0.25),
        entries: 4,
        air_gap: mm(0.3),
    };
    let s = |t: &str| t.to_string();
    let cases: Vec<(K, &str)> = vec![
        (K::Clearance { gap: mm(0.2) }, "0.2000 mm"),
        (K::PlaneClearance { gap: mm(0.5) }, "0.5000 mm"),
        (
            K::Width {
                width: r3(0.2, 0.25, 1.0),
            },
            "min 0.2000 / pref 0.2500 / max 1.0000 mm",
        ),
        (
            K::ViaStyle {
                diameter: r3(0.5, 0.6, 0.7),
                hole: r3(0.2, 0.3, 0.4),
            },
            "diameter min 0.5000 / pref 0.6000 / max 0.7000 mm; hole min 0.2000 / pref 0.3000 / max 0.4000 mm",
        ),
        (
            K::DiffPair {
                width: r3(0.1, 0.1, 0.1),
                gap: r3(0.2, 0.2, 0.2),
                max_uncoupled: mm(5.0),
            },
            "width min 0.1000 / pref 0.1000 / max 0.1000 mm; gap min 0.2000 / pref 0.2000 / max 0.2000 mm",
        ),
        (K::RoutingLayers { layers: vec![0, 1] }, "2 layers allowed"),
        (K::RoutingLayers { layers: vec![0] }, "1 layer allowed"),
        (
            K::PolygonConnect { style: relief },
            "relief connect, 4 conductors 0.2500 mm wide, air gap 0.3000 mm",
        ),
        (
            K::PlaneConnect {
                style: ConnectStyle::Direct,
            },
            "direct connect",
        ),
        (K::SolderMaskExpansion { expansion: mm(0.05) }, "0.0500 mm"),
        (K::PasteMaskExpansion { expansion: 0 }, "0.0000 mm"),
        (
            K::HoleSize {
                min: mm(0.2),
                max: mm(6.0),
            },
            "0.2000 … 6.0000 mm",
        ),
        (K::HoleToHoleClearance { gap: mm(0.25) }, "0.2500 mm"),
        (K::MinAnnularRing { ring: mm(0.15) }, "0.1500 mm"),
        (K::BoardOutlineClearance { gap: mm(0.3) }, "0.3000 mm"),
        (K::SilkToSolderMask { gap: mm(0.1) }, "0.1000 mm"),
        (
            K::PolygonConnectFull {
                th_pad: relief,
                smd_pad: ConnectStyle::Direct,
                via: ConnectStyle::NoConnect,
                th_pad_angle: 90.0,
                smd_pad_angle: 90.0,
                via_angle: 90.0,
                th_pad_auto: None,
                smd_pad_auto: None,
                via_auto: None,
            },
            "through-hole pad: relief connect, 4 conductors 0.2500 mm wide, air gap 0.3000 mm; SMD pad: direct connect; via: no connect; conductors at 90°",
        ),
        (
            K::PlaneConnectFull {
                pad: relief,
                via: ConnectStyle::Direct,
                pad_expansion: mm(0.5),
                via_expansion: mm(0.4),
                relief_angle: None,
            },
            "pad: relief connect, 4 conductors 0.2500 mm wide, air gap 0.3000 mm, expansion 0.5000 mm; via: direct connect, expansion 0.4000 mm",
        ),
        (
            K::Length {
                min: 0,
                max: mm(100.0),
            },
            "0.0000 … 100.0000 mm",
        ),
        (K::MatchedLengths { tolerance: mm(1.0) }, "tolerance 1.0000 mm"),
        (K::ShortCircuit { allowed: false }, "short circuits not allowed"),
        (
            K::UnRoutedNet {
                check_bad_connections: true,
            },
            "check for bad connections: yes",
        ),
        (K::UnConnectedPin, "every pin must be connected"),
        (K::ModifiedPolygon, "polygon pours must be poured and not shelved"),
        (K::ViasUnderSmd { allowed: true }, "vias under SMD pads allowed"),
        (K::NetAntennae { tolerance: 0 }, "tolerance 0.0000 mm"),
        (K::SilkToSilk { gap: mm(0.2) }, "0.2000 mm"),
        (K::SilkToBoardRegion, "silkscreen must stay on the board"),
        (K::MinSolderMaskSliver { width: mm(0.1) }, "0.1000 mm"),
        (
            K::ComponentClearance {
                gap: mm(0.25),
                vertical_gap: mm(0.3),
                mode: 2,
                show_distances: false,
            },
            "horizontal 0.2500 mm, vertical 0.3000 mm, vertical mode code 2, show actual distances: no",
        ),
        (
            K::Height {
                height: r3(0.0, 12.0, 25.0),
            },
            "min 0.0000 / pref 12.0000 / max 25.0000 mm",
        ),
        (K::LayerPairs { enforce: true }, "enforce layer pairs: yes"),
        (K::SmdToCorner { distance: 0 }, "0.0000 mm"),
        (K::SmdToPlane { distance: mm(1.0) }, "1.0000 mm"),
        (
            K::SmdEntry {
                any_angle: false,
                corner: true,
                side: false,
            },
            "any angle: no, corner: yes, side: no",
        ),
        (
            K::AcuteAngle {
                min_angle_deg: 60.0,
                tracks_only: true,
            },
            "minimum angle 60°, tracks only: yes",
        ),
        (K::SmdNeckDown { percent: 50.0 }, "track at most 50 % of the pad width"),
        (
            K::RoutingCorners {
                style: s("45-Degree"),
                min_setback: mm(0.1),
                max_setback: mm(2.5),
            },
            "style 45-Degree, setback 0.1000 … 2.5000 mm",
        ),
        (K::RoutingPriority { priority: 3 }, "priority 3"),
        (K::RoutingTopology { topology: s("Shortest") }, "topology Shortest"),
        (
            K::FanoutControl {
                style: s("Auto"),
                direction: s("Alternating"),
                bga_direction: s("Out"),
                via_mode: s("Centered"),
                via_grid: mm(0.025),
            },
            "style Auto, direction Alternating, BGA direction Out, via placement Centered, via grid 0.0250 mm",
        ),
        (K::Creepage { distance: mm(8.0) }, "8.0000 mm"),
        (K::SupplyNets { voltage: 3.3 }, "3.3 V"),
        (
            K::TestpointStyle {
                assembly: false,
                size: r3(1.0, 1.5, 2.5),
                hole: r3(0.0, 0.8, 1.0),
                grid: mm(0.025),
                use_grid: true,
                grid_tolerance: mm(0.01),
                allow_top: true,
                allow_bottom: false,
                under_component: true,
            },
            "size min 1.0000 / pref 1.5000 / max 2.5000 mm; hole min 0.0000 / pref 0.8000 / max 1.0000 mm; grid 0.0250 mm (used: yes); top: yes, bottom: no, under a component: yes",
        ),
        (
            K::TestpointUsage {
                assembly: false,
                valid: Some(2),
                allow_multiple: false,
            },
            "usage code 2, more testpoints on one net: no",
        ),
        (
            K::TestpointUsage {
                assembly: true,
                valid: None,
                allow_multiple: true,
            },
            "more testpoints on one net: yes",
        ),
        (
            K::HoleSizePercent {
                min: 20.0,
                max: 80.0,
            },
            "20 … 80 % of the pad size",
        ),
        (
            K::WidthLayers {
                layers: vec![(s("TOPLAYER"), r3(0.1, 0.2, 0.3))],
            },
            "widths of 1 layer",
        ),
        (
            K::DiffPairLayers {
                layers: vec![
                    (s("TOPLAYER"), r3(0.1, 0.1, 0.1), r3(0.2, 0.2, 0.2)),
                    (s("BOTTOMLAYER"), r3(0.1, 0.1, 0.1), r3(0.2, 0.2, 0.2)),
                ],
            },
            "widths and gaps of 2 layers",
        ),
        (
            K::ClearanceObjects {
                pairs: vec![(s("Via"), s("Track"), mm(0.3))],
            },
            "1 object pair with its own clearance",
        ),
        (
            K::Other {
                kind: s("FutureKind"),
                params: vec![(s("A"), s("1")), (s("B"), s("2"))],
            },
            "FutureKind: 2 values kept as stored",
        ),
    ];
    // one case per kind at least (the kind names of the model, both testpoint forms)
    let kinds: std::collections::BTreeSet<String> = cases
        .iter()
        .map(|(k, _)| {
            format!("{k:?}")
                .split([' ', '{'])
                .next()
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(kinds.len(), 49, "{kinds:?}");
    for (k, want) in &cases {
        let got = tr_ui::rule_value(k);
        assert_eq!(&got, want, "{k:?}");
        for bad in ["{", "}", "Some(", "None", "\""] {
            assert!(!got.contains(bad), "{got}");
        }
    }
}
