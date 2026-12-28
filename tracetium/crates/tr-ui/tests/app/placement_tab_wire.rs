//! RUNBOOK §4g gap 17 [UX-BASE placement Tab] slice 6 (sheet): Tab during Place › Wire / Bus / Sheet Symbol / Text
//! Frame pauses the placement – Properties shows Width (wire / bus), Designator + File Name (sheet symbol) or Text
//! (text frame), a click adds no vertex / fixes no corner while paused; Resume placement or Tab continues; a typed
//! sheet-symbol name ending in a number counts up per placement with its file name (Power1 / Power1.SchDoc, Power2 …).
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Child.SchDoc";

fn harness() -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-placetab-wire-{}-{:?}",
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

fn key(h: &mut Harness<'static, TracetiumApp>, k: egui::Key) {
    h.key_press(k);
    h.run();
}

fn retype(h: &mut Harness<'static, TracetiumApp>, old: &str, new: &str) {
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.value().as_deref() == Some(old))
        .unwrap_or_else(|| panic!("a field showing {old:?}"))
        .focus();
    h.run();
    h.key_press(egui::Key::End);
    for _ in 0..old.chars().count() {
        h.key_press(egui::Key::Backspace);
    }
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("focused field")
        .type_text(new);
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
}

fn retype_prefix(h: &mut Harness<'static, TracetiumApp>, prefix: &str, new: &str) {
    let old = h
        .query_all(by().role(Role::TextInput))
        .filter_map(|n| n.value())
        .find(|v| v.starts_with(prefix))
        .unwrap_or_else(|| panic!("a field starting with {prefix:?}"));
    retype(h, &old, new);
}

fn objs(h: &Harness<'static, TracetiumApp>, kind: SchKind) -> Vec<tr_model::sch::SchObject> {
    let p = h.state().project.as_ref().unwrap();
    p.sheets[DOC]
        .as_ref()
        .unwrap()
        .sheet
        .objects
        .iter()
        .filter(|o| o.kind == kind && !o.deleted)
        .cloned()
        .collect()
}

fn pick(h: &mut Harness<'static, TracetiumApp>, combo_value: &str, item: &str) {
    let combo = h
        .query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some(combo_value))
        .unwrap_or_else(|| panic!("combo showing {combo_value:?}"));
    let at = combo.rect().center();
    combo.click();
    h.run();
    h.query_all(by().label(item))
        .min_by(|a, b| {
            let d = |n: &egui_kittest::Node<'_>| n.rect().center().distance(at);
            d(a).total_cmp(&d(b))
        })
        .unwrap_or_else(|| panic!("item {item:?}"))
        .click();
    h.run();
    h.run();
}

#[test]
fn tab_pauses_wire_and_bus_with_width() {
    let mut h = harness();
    let view = h.state().project.as_ref().unwrap().views[DOC];
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    let paused = "PLACEMENT · PAUSED (Tab resumes)";
    let w0 = objs(&h, SchKind::Wire).len();
    // wire: P, W, start click, Tab, Width Large, a click adds no vertex, Resume, end click, Esc finishes
    h.hover_at(at(1500.0, 1500.0));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::W);
    click(&mut h, at(1500.0, 1500.0));
    key(&mut h, egui::Key::Tab);
    assert!(h.state().placement_paused);
    assert!(h.query_by_label(paused).is_some());
    assert!(h.query_by_label("Width").is_some());
    click(&mut h, at(1500.0, 1900.0));
    match h.state().tool.as_ref() {
        Some(tr_ui::Tool::Wire(pts)) => assert_eq!(pts.len(), 1, "paused click added a vertex"),
        t => panic!("wire tool expected, got {t:?}"),
    }
    pick(&mut h, "Small", "Large");
    assert_eq!(h.state().sheet_defaults.wire_width, 3);
    h.get_by_label("Resume placement").click();
    h.run();
    assert!(!h.state().placement_paused);
    click(&mut h, at(1900.0, 1500.0));
    key(&mut h, egui::Key::Escape);
    let w = objs(&h, SchKind::Wire);
    assert_eq!(w.len(), w0 + 1);
    assert_eq!(w.last().unwrap().line_width, 3);
    key(&mut h, egui::Key::Escape);
    assert!(h.state().tool.is_none());
    // bus: P, B, Tab shows Small (measured), pick Smallest, Tab resumes, two clicks, Esc
    let b0 = objs(&h, SchKind::Bus).len();
    h.hover_at(at(1500.0, 2500.0));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::B);
    key(&mut h, egui::Key::Tab);
    assert!(h.query_by_label("Bus").is_some());
    pick(&mut h, "Small", "Smallest");
    key(&mut h, egui::Key::Tab);
    assert!(!h.state().placement_paused);
    click(&mut h, at(1500.0, 2500.0));
    click(&mut h, at(1900.0, 2500.0));
    key(&mut h, egui::Key::Escape);
    let b = objs(&h, SchKind::Bus);
    assert_eq!(b.len(), b0 + 1);
    assert_eq!(b.last().unwrap().line_width, 0);
    key(&mut h, egui::Key::Escape);
    assert!(!h.state().placement_paused);
}

#[test]
fn tab_pauses_sheet_symbol_and_text_frame() {
    let mut h = harness();
    let view = h.state().project.as_ref().unwrap().views[DOC];
    let at = |x: f64, y: f64| view.to_screen(Point::new(mil(x), mil(y)));
    // sheet symbol: P, S, Tab, Designator Power1, a click fixes no corner, Resume, 2 × two clicks = Power1, Power2
    h.hover_at(at(1500.0, 1500.0));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::S);
    key(&mut h, egui::Key::Tab);
    assert!(h.query_by_label("Sheet Symbol").is_some());
    assert!(h.query_by_label("File Name").is_some());
    click(&mut h, at(1500.0, 1500.0));
    assert!(matches!(
        h.state().tool,
        Some(tr_ui::Tool::SheetSymbol(None))
    ));
    retype_prefix(&mut h, "Sheet", "Power1");
    h.get_by_label("Resume placement").click();
    h.run();
    click(&mut h, at(1500.0, 1500.0));
    click(&mut h, at(2000.0, 1100.0));
    click(&mut h, at(2500.0, 1500.0));
    click(&mut h, at(3000.0, 1100.0));
    key(&mut h, egui::Key::Escape);
    let names: Vec<String> = objs(&h, SchKind::SheetName)
        .into_iter()
        .map(|o| o.text)
        .collect();
    let files: Vec<String> = objs(&h, SchKind::SheetFileName)
        .into_iter()
        .map(|o| o.text)
        .collect();
    for (n, f) in [("Power1", "Power1.SchDoc"), ("Power2", "Power2.SchDoc")] {
        assert!(names.contains(&n.to_string()), "{names:?}");
        assert!(files.contains(&f.to_string()), "{files:?}");
    }
    // text frame: P, F, Tab, Text "Note A", Resume, two clicks
    h.hover_at(at(1500.0, 3000.0));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::F);
    key(&mut h, egui::Key::Tab);
    assert!(h.query_by_label("Text Frame").is_some());
    click(&mut h, at(1500.0, 3000.0));
    assert!(matches!(h.state().tool, Some(tr_ui::Tool::TextFrame(None))));
    retype(
        &mut h,
        tr_io_refeda::schdoc::new::DEFAULT_TEXT_FRAME_TEXT,
        "Note A",
    );
    key(&mut h, egui::Key::Tab);
    click(&mut h, at(1500.0, 3000.0));
    click(&mut h, at(2200.0, 2600.0));
    key(&mut h, egui::Key::Escape);
    let tf: Vec<String> = objs(&h, SchKind::TextFrame)
        .into_iter()
        .map(|o| o.text)
        .collect();
    assert!(tf.contains(&"Note A".to_string()), "{tf:?}");
    assert!(!h.state().placement_paused);
}
