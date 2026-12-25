//! RefEDA keyboard map (W97 table → reports/R2/R2_keymap_*.md): multi-key accelerators, tab cycling, Ctrl+O, F1,
//! Ctrl+PgDn and Backspace in the wire / line tools – driven through real key events on `TracetiumApp::ui`.
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use tr_ui::TracetiumApp;

fn sample_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("tr-keymap-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    tr_io_refeda::sample::write_sample_project(&dir).unwrap()
}

fn harness(app: TracetiumApp) -> Harness<'static, TracetiumApp> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn keys(h: &mut Harness<'static, TracetiumApp>, ks: &[egui::Key]) {
    for k in ks {
        h.key_press(*k);
        h.run();
    }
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

fn scale(h: &Harness<'static, TracetiumApp>, doc: &str) -> f64 {
    h.state().project.as_ref().unwrap().views[doc].scale
}

fn center(h: &Harness<'static, TracetiumApp>) -> egui::Pos2 {
    h.state().project.as_ref().unwrap().views["Top.SchDoc"]
        .screen
        .center()
}

#[test]
fn view_fit_validate_and_tab_cycling_on_a_sheet() {
    use egui::Key::*;
    let mut app = TracetiumApp::new();
    app.open_project(&sample_dir("sheet")).unwrap();
    app.open_document("Child.SchDoc");
    app.open_document("Top.SchDoc");
    let mut h = harness(app);
    assert_eq!(h.state().active_doc.as_deref(), Some("Top.SchDoc"));
    let fitted = scale(&h, "Top.SchDoc");
    let c = center(&h);
    h.hover_at(c);
    h.run();
    keys(&mut h, &[PageUp, PageUp]);
    assert!(scale(&h, "Top.SchDoc") > fitted * 1.4, "PgUp zooms in");
    keys(&mut h, &[V, D]);
    assert!(
        (scale(&h, "Top.SchDoc") - fitted).abs() < fitted * 1e-6,
        "V, D fits the document"
    );
    assert_eq!(h.state().last_shortcut.as_deref(), Some("V, D"));
    // Q-147: V, F and Ctrl+PgDn = Fit All Objects (the objects' box, inside the sheet: at least the document's scale)
    keys(&mut h, &[PageUp]);
    keys(&mut h, &[V, F]);
    h.run();
    let all = scale(&h, "Top.SchDoc");
    assert!(all >= fitted * (1.0 - 1e-6), "V, F fits all objects");
    keys(&mut h, &[PageUp]);
    h.key_press_modifiers(egui::Modifiers::CTRL, PageDown);
    h.run();
    assert!(
        (scale(&h, "Top.SchDoc") - all).abs() < all * 1e-6,
        "Ctrl+PgDn fits all objects"
    );
    // C, C = Project › Validate (on demand, D-049)
    assert!(!h
        .state()
        .messages
        .iter()
        .any(|m| m.starts_with("Validate ")));
    keys(&mut h, &[C, C]);
    assert!(
        h.state()
            .messages
            .first()
            .is_some_and(|m| m.starts_with("Validate ")),
        "C, C validates: {:?}",
        h.state().messages
    );
    // an unknown sequence does nothing and resets: C, X, C does not validate again
    h.state_mut().messages.clear();
    keys(&mut h, &[C, Z, C]);
    assert!(h.state().messages.is_empty(), "C, Z, C is no command");
    // Ctrl+Tab / Ctrl+Shift+Tab cycle the document tabs
    h.key_press_modifiers(egui::Modifiers::CTRL, Tab);
    h.run();
    h.run();
    let after = h.state().active_doc.clone();
    assert_ne!(
        after.as_deref(),
        Some("Top.SchDoc"),
        "Ctrl+Tab moves to another document"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL | egui::Modifiers::SHIFT, Tab);
    h.run();
    h.run();
    assert_eq!(
        h.state().active_doc.as_deref(),
        Some("Top.SchDoc"),
        "Ctrl+Shift+Tab goes back (last shortcut {:?})",
        h.state().last_shortcut
    );
    // F1 = help (About window), Ctrl+O = open a project (no native dialog in tests → the Open Project window)
    keys(&mut h, &[F1]);
    assert!(h.query_by_label("About Tracetium").is_some());
    h.key_press_modifiers(egui::Modifiers::CTRL, O);
    h.run();
    assert_eq!(h.state().last_shortcut.as_deref(), Some("Ctrl+O"));
    assert!(h.query_all_by_label("Open Project").next().is_some());
}

#[test]
fn shortcuts_do_not_fire_while_typing_or_after_p() {
    use egui::Key::*;
    let mut app = TracetiumApp::new();
    app.open_project(&sample_dir("typing")).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = harness(app);
    let c = center(&h);
    h.hover_at(c);
    h.run();
    // P, ... belongs to the Place accelerators: P, C, C does not validate
    keys(&mut h, &[P, C, C]);
    assert!(!h
        .state()
        .messages
        .iter()
        .any(|m| m.starts_with("Validate ")));
    keys(&mut h, &[Escape]);
    // while a text field has the keyboard (File › Open Project by Path…), C, C is typed, not run
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Open Project by Path…").click();
    h.run();
    // the path field of the dialog window (the Properties panel shows Document Options fields too – QUEUE Q-016)
    let field = h
        .query_all(egui_kittest::kittest::by().role(egui::accesskit::Role::TextInput))
        .find(|n| {
            use egui_kittest::kittest::NodeT;
            let mut p = n.accesskit_node().parent();
            while let Some(x) = p {
                if x.role() == egui::accesskit::Role::Window && x.parent().is_some() {
                    return true;
                }
                p = x.parent();
            }
            false
        })
        .expect("path field");
    field.click();
    h.run();
    for _ in 0..2 {
        h.key_press(C);
        h.event(egui::Event::Text("C".into()));
        h.run();
    }
    assert!(!h
        .state()
        .messages
        .iter()
        .any(|m| m.starts_with("Validate ")));
    assert_eq!(
        h.state().open_path_text(),
        "CC",
        "the keys went into the path field"
    );
}

#[test]
fn board_drc_and_repour_all_from_the_keyboard() {
    use egui::Key::*;
    let mut app = TracetiumApp::new();
    app.open_project(&sample_dir("board")).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = harness(app);
    let c = h.state().project.as_ref().unwrap().views["Demo.PcbDoc"]
        .screen
        .center();
    h.hover_at(c);
    h.run();
    keys(&mut h, &[T, D]);
    assert!(
        h.state().drc_dialog.is_some(),
        "T, D opens the Design Rule Checker window"
    );
    // the Design Rule Checker window opens; Run starts the check on its worker thread
    h.get_by_label("Run Design Rule Check").click();
    h.step();
    h.state_mut().drc_wait();
    h.run();
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.starts_with("Design Rule Check Demo.PcbDoc")),
        "T, D runs the DRC: {:?}",
        h.state().messages
    );
    keys(&mut h, &[T, G, A]);
    assert!(
        h.state()
            .messages
            .iter()
            .any(|m| m.starts_with("Repour All Demo.PcbDoc")),
        "T, G, A repours: {:?}",
        h.state().messages
    );
    assert_eq!(h.state().last_shortcut.as_deref(), Some("T, G, A"));
    let fitted = scale(&h, "Demo.PcbDoc");
    keys(&mut h, &[PageUp, V, F]);
    assert!(
        (scale(&h, "Demo.PcbDoc") - fitted).abs() < fitted * 1e-6,
        "V, F fits the board"
    );
}

#[test]
fn backspace_removes_the_last_wire_vertex() {
    use tr_model::sch::SchKind;
    use tr_model::units::{mil, Point};
    let mut app = TracetiumApp::new();
    app.open_project(&sample_dir("wire")).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = harness(app);
    let view = h.state().project.as_ref().unwrap().views["Top.SchDoc"];
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    h.hover_at(at(5000.0, 5000.0));
    h.run();
    keys(&mut h, &[egui::Key::P, egui::Key::W]);
    assert!(matches!(h.state().tool, Some(tr_ui::Tool::Wire(_))));
    click(&mut h, at(6000.0, 6000.0), egui::PointerButton::Primary);
    click(&mut h, at(8000.0, 6000.0), egui::PointerButton::Primary);
    click(&mut h, at(8000.0, 7000.0), egui::PointerButton::Primary);
    keys(&mut h, &[egui::Key::Backspace]);
    click(&mut h, at(8000.0, 7000.0), egui::PointerButton::Secondary);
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
            Point::new(mil(8000.0), mil(6000.0))
        ],
        "Backspace dropped the last vertex"
    );
}

/// P, T = Place › Text String and P, V, N = Place › Generic No ERC on a sheet: a click places the object (one undo
/// step each), Ctrl+S writes records 4 / 22 that read back.
#[test]
fn place_text_string_and_no_erc_from_the_keyboard_then_save() {
    use tr_model::sch::SchKind;
    use tr_model::units::{mil, Point};
    let prj = sample_dir("text");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = harness(app);
    let count = |h: &Harness<'static, TracetiumApp>, k: SchKind| {
        h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
            .as_ref()
            .unwrap()
            .sheet
            .of_kind(k)
            .count()
    };
    let (t0, n0) = (count(&h, SchKind::Label), count(&h, SchKind::NoErc));
    let view = h.state().project.as_ref().unwrap().views["Top.SchDoc"];
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    h.hover_at(at(5000.0, 5000.0));
    h.run();
    keys(&mut h, &[egui::Key::P, egui::Key::T]);
    assert_eq!(h.state().tool, Some(tr_ui::Tool::Text));
    click(&mut h, at(6000.0, 5000.0), egui::PointerButton::Primary);
    keys(&mut h, &[egui::Key::Escape]);
    assert!(h.state().tool.is_none());
    h.hover_at(at(5000.0, 5000.0));
    h.run();
    keys(&mut h, &[egui::Key::P, egui::Key::V, egui::Key::N]);
    assert_eq!(h.state().tool, Some(tr_ui::Tool::NoErc));
    click(&mut h, at(7000.0, 5000.0), egui::PointerButton::Primary);
    keys(&mut h, &[egui::Key::Escape]);
    assert_eq!(count(&h, SchKind::Label), t0 + 1);
    assert_eq!(count(&h, SchKind::NoErc), n0 + 1);
    // P, V, X is no command: the prefix is dropped, no tool
    h.hover_at(at(5000.0, 5000.0));
    h.run();
    keys(&mut h, &[egui::Key::P, egui::Key::V, egui::Key::X]);
    assert!(h.state().tool.is_none());
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let back =
        tr_io_refeda::schdoc::read_schdoc(&prj.parent().unwrap().join("Top.SchDoc")).unwrap();
    let text: Vec<_> = back.of_kind(SchKind::Label).collect();
    assert_eq!(text.len(), t0 + 1, "saved: {:?}", h.state().messages);
    let t = text.last().unwrap();
    assert_eq!(t.location, Point::new(mil(6000.0), mil(5000.0)));
    assert_eq!(t.text, "Text");
    let ne: Vec<_> = back.of_kind(SchKind::NoErc).collect();
    assert_eq!(ne.len(), n0 + 1);
    assert_eq!(
        ne.last().unwrap().location,
        Point::new(mil(7000.0), mil(5000.0))
    );
}

/// P, S = Place › Sheet Symbol: two clicks give the corners; the symbol carries its sheet name and file name
/// (records 15 / 32 / 33, children of the symbol), one undo step, saved.
#[test]
fn place_sheet_symbol_from_the_keyboard_then_save() {
    use tr_model::sch::SchKind;
    use tr_model::units::{mil, Point};
    let prj = sample_dir("sheetsym");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = harness(app);
    let count = |h: &Harness<'static, TracetiumApp>, k: SchKind| {
        h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
            .as_ref()
            .unwrap()
            .sheet
            .of_kind(k)
            .count()
    };
    let s0 = count(&h, SchKind::SheetSymbol);
    let view = h.state().project.as_ref().unwrap().views["Top.SchDoc"];
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    h.hover_at(at(5000.0, 5000.0));
    h.run();
    keys(&mut h, &[egui::Key::P, egui::Key::S]);
    assert_eq!(h.state().tool, Some(tr_ui::Tool::SheetSymbol(None)));
    click(&mut h, at(6000.0, 6000.0), egui::PointerButton::Primary);
    assert_eq!(
        count(&h, SchKind::SheetSymbol),
        s0,
        "first click = first corner only"
    );
    click(&mut h, at(8000.0, 5000.0), egui::PointerButton::Primary);
    assert_eq!(count(&h, SchKind::SheetSymbol), s0 + 1);
    keys(&mut h, &[egui::Key::Escape]);
    assert!(h.state().tool.is_none());
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(
        count(&h, SchKind::SheetSymbol),
        s0,
        "one undo step removes it with its texts"
    );
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Y);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let back =
        tr_io_refeda::schdoc::read_schdoc(&prj.parent().unwrap().join("Top.SchDoc")).unwrap();
    let sym = back.of_kind(SchKind::SheetSymbol).last().unwrap().clone();
    assert_eq!(sym.location, Point::new(mil(6000.0), mil(6000.0)));
    assert_eq!(sym.corner, Some(Point::new(mil(8000.0), mil(5000.0))));
    let kids: Vec<_> = back
        .children(sym.id)
        .map(|o| (o.kind, o.text.clone()))
        .collect();
    let at_: Vec<_> = back.children(sym.id).map(|o| o.location).collect();
    assert!(
        at_.contains(&Point::new(mil(6000.0), mil(6100.0))),
        "name 100 mil above: {at_:?}"
    );
    assert!(
        at_.contains(&Point::new(mil(6000.0), mil(6000.0))),
        "file name on the upper left corner (measured): {at_:?}"
    );
    assert!(
        kids.contains(&(SchKind::SheetName, "Sheet1".to_string())),
        "{kids:?}"
    );
    assert!(
        kids.contains(&(SchKind::SheetFileName, "Sheet1.SchDoc".to_string())),
        "{kids:?}"
    );
}

/// UX baseline gap 2 (RUNBOOK §4g, PARITY P-schematic-0297): P, F = Place › Text Frame – click (or Enter) fixes the
/// first corner, the second click / Enter the opposite corner; the tool repeats for the next frame, Esc steps back
/// and then leaves; one undo step per frame; saved as record 28 (Location lower-left, Corner upper-right, "Text").
#[test]
fn place_text_frame_from_the_keyboard_then_save() {
    use tr_model::sch::SchKind;
    use tr_model::units::{mil, Point};
    let prj = sample_dir("tframe");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = harness(app);
    let frames = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
            .as_ref()
            .unwrap()
            .sheet
            .of_kind(SchKind::TextFrame)
            .filter(|o| !o.deleted)
            .count()
    };
    let f0 = frames(&h);
    let view = h.state().project.as_ref().unwrap().views["Top.SchDoc"];
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    h.hover_at(at(5000.0, 5000.0));
    h.run();
    keys(&mut h, &[egui::Key::P, egui::Key::F]);
    assert_eq!(h.state().tool, Some(tr_ui::Tool::TextFrame(None)));
    click(&mut h, at(6000.0, 6000.0), egui::PointerButton::Primary);
    assert_eq!(frames(&h), f0, "first click = first corner only");
    click(&mut h, at(8000.0, 5000.0), egui::PointerButton::Primary);
    assert_eq!(frames(&h), f0 + 1);
    assert_eq!(
        h.state().tool,
        Some(tr_ui::Tool::TextFrame(None)),
        "the tool repeats"
    );
    // second frame with Enter at both corners
    h.hover_at(at(3000.0, 3000.0));
    h.run();
    keys(&mut h, &[egui::Key::Enter]);
    h.hover_at(at(4000.0, 2500.0));
    h.run();
    keys(&mut h, &[egui::Key::Enter]);
    assert_eq!(frames(&h), f0 + 2, "Enter places corners like a click");
    // Esc after a first corner drops only that corner, a second Esc leaves the tool
    click(&mut h, at(7000.0, 7000.0), egui::PointerButton::Primary);
    keys(&mut h, &[egui::Key::Escape]);
    assert_eq!(h.state().tool, Some(tr_ui::Tool::TextFrame(None)));
    keys(&mut h, &[egui::Key::Escape]);
    assert!(h.state().tool.is_none());
    assert_eq!(frames(&h), f0 + 2);
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(frames(&h), f0 + 1, "one undo step per frame");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Y);
    h.run();
    assert_eq!(frames(&h), f0 + 2);
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let back =
        tr_io_refeda::schdoc::read_schdoc(&prj.parent().unwrap().join("Top.SchDoc")).unwrap();
    let placed: Vec<_> = back.of_kind(SchKind::TextFrame).collect();
    assert_eq!(placed.len(), f0 + 2);
    let fr = placed
        .iter()
        .find(|o| o.location == Point::new(mil(6000.0), mil(5000.0)))
        .expect("first frame: Location = lower-left");
    assert_eq!(fr.corner, Some(Point::new(mil(8000.0), mil(6000.0))));
    // the reference tool's factory defaults (oracle probe A20261109T0822)
    assert_eq!(fr.text, tr_io_refeda::schdoc::new::DEFAULT_TEXT_FRAME_TEXT);
    assert_eq!(fr.props.get("IsSolid"), Some("T"));
    assert_eq!(fr.props.get("AreaColor"), Some("16777215"));
    assert_eq!(fr.props.get("LineWidth"), None);
    assert_eq!(fr.props.get("WordWrap"), Some("T"));
    assert_eq!(fr.props.get("ClipToRect"), Some("T"));
    let fr2 = placed
        .iter()
        .find(|o| o.location == Point::new(mil(3000.0), mil(2500.0)))
        .expect("second frame");
    assert_eq!(fr2.corner, Some(Point::new(mil(4000.0), mil(3000.0))));
}

/// The Place menu lists Text Frame on a sheet and picks the tool.
#[test]
fn place_menu_has_text_frame() {
    let prj = sample_dir("tframemenu");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = harness(app);
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("Text Frame  P, F").click();
    h.run();
    assert_eq!(h.state().tool, Some(tr_ui::Tool::TextFrame(None)));
}

/// UX baseline gap 3 (RUNBOOK §4g, PARITY drawing objects): Place › Drawing Tools on a sheet – P, D, L line (90°
/// corner, Space = any angle, right-click ends), P, D, Y polygon, P, D, R rectangle, P, D, E ellipse (centre, X, Y
/// radius), P, D, A arc (centre, radius, start, end); one undo step each, saved as records 6 / 7 / 14 / 8 / 12.
#[test]
fn place_drawing_tools_from_the_keyboard_then_save() {
    use tr_model::sch::SchKind;
    use tr_model::units::{mil, Point};
    let prj = sample_dir("draw");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = harness(app);
    let count = |h: &Harness<'static, TracetiumApp>, k: SchKind| {
        h.state().project.as_ref().unwrap().sheets["Top.SchDoc"]
            .as_ref()
            .unwrap()
            .sheet
            .of_kind(k)
            .filter(|o| !o.deleted)
            .count()
    };
    let kinds = [
        SchKind::Polyline,
        SchKind::Polygon,
        SchKind::Rectangle,
        SchKind::Ellipse,
        SchKind::Arc,
    ];
    let before: Vec<usize> = kinds.iter().map(|k| count(&h, *k)).collect();
    let view = h.state().project.as_ref().unwrap().views["Top.SchDoc"];
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    let l = |h: &mut Harness<'static, TracetiumApp>, x: f64, y: f64| {
        click(h, at(x, y), egui::PointerButton::Primary)
    };
    let r = |h: &mut Harness<'static, TracetiumApp>, x: f64, y: f64| {
        click(h, at(x, y), egui::PointerButton::Secondary)
    };
    h.hover_at(at(6000.0, 6000.0));
    h.run();
    // line: 90° corner first, Space → any angle for the last segment
    keys(&mut h, &[egui::Key::P, egui::Key::D, egui::Key::L]);
    assert_eq!(
        h.state().tool,
        Some(tr_ui::Tool::SchLine(Vec::new(), false))
    );
    l(&mut h, 6000.0, 6000.0);
    l(&mut h, 7000.0, 6500.0);
    keys(&mut h, &[egui::Key::Space]);
    l(&mut h, 7500.0, 7000.0);
    r(&mut h, 7500.0, 7000.0);
    keys(&mut h, &[egui::Key::Escape]);
    assert!(h.state().tool.is_none());
    // polygon
    keys(&mut h, &[egui::Key::P, egui::Key::D, egui::Key::Y]);
    l(&mut h, 8000.0, 6000.0);
    l(&mut h, 9000.0, 6000.0);
    l(&mut h, 8500.0, 7000.0);
    r(&mut h, 8500.0, 7000.0);
    keys(&mut h, &[egui::Key::Escape]);
    // rectangle
    keys(&mut h, &[egui::Key::P, egui::Key::D, egui::Key::R]);
    l(&mut h, 6000.0, 3000.0);
    l(&mut h, 7000.0, 2000.0);
    keys(&mut h, &[egui::Key::Escape]);
    // ellipse: centre, X radius 500, Y radius 300
    keys(&mut h, &[egui::Key::P, egui::Key::D, egui::Key::E]);
    l(&mut h, 8000.0, 3000.0);
    l(&mut h, 8500.0, 3000.0);
    l(&mut h, 8000.0, 3300.0);
    keys(&mut h, &[egui::Key::Escape]);
    // arc: centre, radius 400, start 0°, end 90°
    keys(&mut h, &[egui::Key::P, egui::Key::D, egui::Key::A]);
    l(&mut h, 9500.0, 3000.0);
    l(&mut h, 9900.0, 3000.0);
    l(&mut h, 9900.0, 3000.0);
    l(&mut h, 9500.0, 3400.0);
    keys(&mut h, &[egui::Key::Escape]);
    assert!(h.state().tool.is_none());
    let after: Vec<usize> = kinds.iter().map(|k| count(&h, *k)).collect();
    for i in 0..kinds.len() {
        assert_eq!(after[i], before[i] + 1, "{:?}", kinds[i]);
    }
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
    assert_eq!(count(&h, SchKind::Arc), before[4], "one undo step");
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Y);
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let back =
        tr_io_refeda::schdoc::read_schdoc(&prj.parent().unwrap().join("Top.SchDoc")).unwrap();
    let line = back.of_kind(SchKind::Polyline).last().unwrap();
    assert_eq!(
        line.points,
        vec![
            Point::new(mil(6000.0), mil(6000.0)),
            Point::new(mil(7000.0), mil(6000.0)),
            Point::new(mil(7000.0), mil(6500.0)),
            Point::new(mil(7500.0), mil(7000.0)),
        ],
        "90° corner, then the any-angle segment"
    );
    let poly = back.of_kind(SchKind::Polygon).last().unwrap();
    assert_eq!(poly.points.len(), 3);
    assert!(poly.solid);
    let rect = back.of_kind(SchKind::Rectangle).last().unwrap();
    assert_eq!(rect.location, Point::new(mil(6000.0), mil(2000.0)));
    assert_eq!(rect.corner, Some(Point::new(mil(7000.0), mil(3000.0))));
    let e = back.of_kind(SchKind::Ellipse).last().unwrap();
    assert_eq!(e.location, Point::new(mil(8000.0), mil(3000.0)));
    assert_eq!((e.radius, e.radius2), (mil(500.0), mil(300.0)));
    let a = back.of_kind(SchKind::Arc).last().unwrap();
    assert_eq!(a.location, Point::new(mil(9500.0), mil(3000.0)));
    assert_eq!(a.radius, mil(400.0));
    assert_eq!((a.start_angle, a.end_angle), (0.0, 90.0));
}

/// Place › Drawing Tools submenu lists the five tools on a sheet.
#[test]
fn place_menu_has_drawing_tools() {
    let prj = sample_dir("drawmenu");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = harness(app);
    h.get_by_label("Place").click();
    h.run();
    // submenu buttons carry an arrow after the text
    h.query_all_by_label_contains("Drawing Tools")
        .next()
        .expect("Drawing Tools submenu")
        .click();
    h.run();
    h.get_by_label("Ellipse  P, D, E").click();
    h.run();
    assert_eq!(h.state().tool, Some(tr_ui::Tool::SchEllipse(None, None)));
}

/// J, C = Edit › Jump Component: type a designator, Enter – its sheet tab opens, the part is selected and the view
/// zooms onto it; an unknown designator gives a sentence.
#[test]
fn jump_component_from_the_keyboard() {
    let mut app = TracetiumApp::new();
    app.open_project(&sample_dir("jump")).unwrap();
    app.open_document("Top.SchDoc");
    let mut h = harness(app);
    let c = center(&h);
    h.hover_at(c);
    h.run();
    keys(&mut h, &[egui::Key::J, egui::Key::C]);
    assert!(
        h.query_by_label("Designator").is_some(),
        "Jump Component window"
    );
    h.run();
    h.event(egui::Event::Text("r1".into()));
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
    assert_eq!(
        h.state().messages.last().map(String::as_str),
        Some("Jump Component r1: Child.SchDoc")
    );
    assert_eq!(h.state().active_doc.as_deref(), Some("Child.SchDoc"));
    let p = h.state().project.as_ref().unwrap();
    let sel = &p.selection["Child.SchDoc"];
    assert_eq!(sel.len(), 1);
    let sheet = &p.sheets["Child.SchDoc"].as_ref().unwrap().sheet;
    assert_eq!(
        sheet.objects[sel[0].0 as usize].kind,
        tr_model::sch::SchKind::Component
    );
    // the view zoomed in onto the part (2000 mil window)
    let v = p.views["Child.SchDoc"];
    let part = sheet.objects[sel[0].0 as usize].location;
    let on = v.to_screen(part);
    assert!(v.screen.contains(on), "part on screen");
    // Edit › Jump Component… with an unknown designator
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Jump Component…  J, C").click();
    h.run();
    h.run();
    h.event(egui::Event::Text("X99".into()));
    h.run();
    h.get_by_label("OK").click();
    h.run();
    assert_eq!(
        h.state().messages.last().map(String::as_str),
        Some("Jump Component: X99 not found")
    );
}

/// Status bar cursor position: board in mm, Q toggles mm ↔ mil (RefEDA); a sheet shows mil.
#[test]
fn status_bar_cursor_position_and_q_toggles_units() {
    use tr_model::units::{mm, Point};
    let mut app = TracetiumApp::new();
    app.open_project(&sample_dir("units")).unwrap();
    app.open_document("Demo.PcbDoc");
    let mut h = harness(app);
    let view = h.state().project.as_ref().unwrap().views["Demo.PcbDoc"];
    h.hover_at(view.to_screen(Point::new(mm(10.0), mm(5.0))));
    h.run();
    h.run();
    assert!(
        h.query_by_label("X:10.000mm Y:5.000mm").is_some(),
        "board cursor in mm"
    );
    h.key_press(egui::Key::Q);
    h.run();
    h.run();
    assert!(
        h.query_by_label("X:393.7mil Y:196.9mil").is_some(),
        "Q switches the board readout to mil"
    );
    h.key_press(egui::Key::Q);
    h.run();
    h.run();
    assert!(
        h.query_by_label("X:10.000mm Y:5.000mm").is_some(),
        "Q again = mm"
    );
}

/// Idle right-click on a sheet: context menu with Copy / Paste / Delete / Rotate / Mirror and Place ›; the object
/// under the pointer becomes the selection; a right-click that cancels a drag opens no menu.
#[test]
fn sheet_context_menu_on_right_click() {
    use tr_model::sch::SchKind;
    use tr_model::units::{mil, Point};
    let mut app = TracetiumApp::new();
    app.open_project(&sample_dir("ctx")).unwrap();
    app.open_document("Child.SchDoc");
    let mut h = harness(app);
    let count = |h: &Harness<'static, TracetiumApp>, k: SchKind| {
        h.state().project.as_ref().unwrap().sheets["Child.SchDoc"]
            .as_ref()
            .unwrap()
            .sheet
            .of_kind(k)
            .count()
    };
    let view = h.state().project.as_ref().unwrap().views["Child.SchDoc"];
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    let j0 = count(&h, SchKind::Junction);
    assert!(j0 >= 1);
    // right-click on the junction at (3000, 2000) mil → menu, Delete removes it
    click(&mut h, at(3000.0, 2000.0), egui::PointerButton::Secondary);
    h.run();
    assert!(
        h.query_by_label("Delete  Del").is_some(),
        "context menu open"
    );
    h.get_by_label("Delete  Del").click();
    h.run();
    assert_eq!(
        count(&h, SchKind::Junction),
        j0 - 1,
        "Delete from the context menu"
    );
    // right-click on empty space → Place › Net Label picks the tool
    click(&mut h, at(4200.0, 3600.0), egui::PointerButton::Secondary);
    h.run();
    assert!(
        h.query_by_label("Copy  Ctrl+C").is_some(),
        "context menu open on empty space"
    );
    // the context menu's submenu button ("Place" + arrow) – not the menu bar's "Place"
    let sub = h
        .query_all_by_label_contains("Place")
        .find(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.starts_with("Place") && l.trim() != "Place" && !l.contains(','))
        })
        .expect("context Place submenu");
    sub.click();
    h.run();
    let items: Vec<_> = h.query_all_by_label("Net Label  P, N").collect();
    items.last().unwrap().click();
    h.run();
    assert_eq!(h.state().tool, Some(tr_ui::Tool::NetLabel));
}

/// QUEUE Q-054: P, V, P = Place › Directives › Parameter Set and P, V, F = Differential Pair on a sheet. A click
/// puts the directive on the wire under the pointer – the parameter set and its parameters as ONE undo step; the
/// class names typed while the placement is paused go into the directive; Ctrl+S writes records 43 / 41 that read
/// back with their owner.
#[test]
fn place_parameter_set_and_differential_pair_directives_from_the_keyboard_then_save() {
    use tr_model::sch::SchKind;
    use tr_model::units::{mil, Point};
    const DOC: &str = "Child.SchDoc";
    let prj = sample_dir("directive");
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = harness(app);
    // (label, [(parameter name, text)]) of every directive, in sheet order
    let directives = |s: &tr_model::sch::Sheet| -> Vec<(String, Vec<(String, String)>)> {
        s.of_kind(SchKind::ParameterSet)
            .map(|d| {
                (
                    d.name.clone(),
                    s.children(d.id)
                        .filter(|c| c.kind == SchKind::Parameter)
                        .map(|c| (c.name.clone(), c.text.clone()))
                        .collect(),
                )
            })
            .collect()
    };
    let sheet = |h: &Harness<'static, TracetiumApp>| {
        h.state().project.as_ref().unwrap().sheets[DOC]
            .as_ref()
            .unwrap()
            .sheet
            .clone()
    };
    let before = directives(&sheet(&h));
    assert_eq!(before.len(), 1, "the sample's own directive");
    let view = h.state().project.as_ref().unwrap().views[DOC];
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    h.hover_at(at(4000.0, 2400.0));
    h.run();
    keys(&mut h, &[egui::Key::P, egui::Key::V, egui::Key::P]);
    assert_eq!(h.state().tool, Some(tr_ui::Tool::Directive(false, 0)));
    // a plain parameter set first (no class name typed)
    click(&mut h, at(4000.0, 2000.0), egui::PointerButton::Primary);
    // the Net Class Name of the next ones (what the paused placement's Properties field sets)
    h.state_mut().sheet_defaults.directive_net_class = "Signals".into();
    click(&mut h, at(4400.0, 2000.0), egui::PointerButton::Primary);
    keys(&mut h, &[egui::Key::Escape]);
    assert!(h.state().tool.is_none());
    h.hover_at(at(4000.0, 2400.0));
    h.run();
    keys(&mut h, &[egui::Key::P, egui::Key::V, egui::Key::F]);
    assert_eq!(h.state().tool, Some(tr_ui::Tool::Directive(true, 0)));
    h.state_mut().sheet_defaults.directive_net_class.clear();
    h.state_mut().sheet_defaults.directive_pair_class = "Fast".into();
    // Space turns the directive on the cursor by 90°
    keys(&mut h, &[egui::Key::Space]);
    assert_eq!(h.state().tool, Some(tr_ui::Tool::Directive(true, 1)));
    click(&mut h, at(3000.0, 3700.0), egui::PointerButton::Primary);
    keys(&mut h, &[egui::Key::Escape]);
    let s = |a: &str, b: &str| (a.to_string(), b.to_string());
    let want = vec![
        before[0].clone(),
        ("Parameter Set".to_string(), vec![]),
        ("Parameter Set".to_string(), vec![s("ClassName", "Signals")]),
        (
            "DIFFPAIR".to_string(),
            vec![
                s("DifferentialPair", "True"),
                s("DifferentialPairClassName", "Fast"),
            ],
        ),
    ];
    assert_eq!(directives(&sheet(&h)), want);
    let placed: Vec<_> = sheet(&h).of_kind(SchKind::ParameterSet).cloned().collect();
    assert_eq!(placed[2].location, Point::new(mil(4400.0), mil(2000.0)));
    assert_eq!((placed[2].orientation, placed[3].orientation), (0, 1));
    // ONE undo step takes a directive with its parameters, redo brings both back
    {
        let p = h.state_mut().project.as_mut().unwrap();
        assert!(p.editor(DOC).unwrap().undo());
    }
    h.run();
    assert_eq!(directives(&sheet(&h)), want[..3]);
    assert!(
        sheet(&h)
            .of_kind(SchKind::Parameter)
            .all(|p| p.name != "DifferentialPair"),
        "the parameters went with their directive"
    );
    {
        let p = h.state_mut().project.as_mut().unwrap();
        assert!(p.editor(DOC).unwrap().redo());
    }
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::S);
    h.run();
    let back = tr_io_refeda::schdoc::read_schdoc(&prj.parent().unwrap().join(DOC)).unwrap();
    assert_eq!(directives(&back), want, "saved: {:?}", h.state().messages);
    assert_eq!(
        back.of_kind(SchKind::ParameterSet)
            .last()
            .unwrap()
            .orientation,
        1,
        "the turn is saved"
    );
    // P, V and another key is no command
    h.hover_at(at(4000.0, 2400.0));
    h.run();
    keys(&mut h, &[egui::Key::P, egui::Key::V, egui::Key::X]);
    assert!(h.state().tool.is_none());
}
