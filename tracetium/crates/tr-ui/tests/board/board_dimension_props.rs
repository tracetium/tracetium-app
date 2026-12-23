//! QUEUE Q-024 (UX-BASE 8e, P-pcb-0416): the Properties panel edits board dimensions – Text Height, Unit (Mils), and a
//! multi-selection of two dimensions (mixed Text Height shown as "*", one value typed for both); every edit is ONE
//! undo step (Ctrl+Z / Ctrl+Y), the references are listed, and File › Save writes the edited records: the board reads
//! back equal.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";

fn board(h: &Harness<'static, TracetiumApp>) -> tr_model::Board {
    h.state().project.as_ref().unwrap().boards[DOC]
        .as_ref()
        .unwrap()
        .board()
        .clone()
}

fn depth(h: &mut Harness<'static, TracetiumApp>) -> usize {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .board_editor(DOC)
        .unwrap()
        .undo_depth()
}

fn click_mod(h: &mut Harness<'static, TracetiumApp>, pos: egui::Pos2, modifiers: egui::Modifiers) {
    h.event(egui::Event::ModifiersChanged(modifiers));
    h.hover_at(pos);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        });
    }
    h.run();
    h.event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
    h.run();
}

fn key(h: &mut Harness<'static, TracetiumApp>, k: egui::Key) {
    h.key_press(k);
    h.run();
}

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

/// P, D, L then three clicks: reference points `a`, `b`, dimension line through `at` (horizontal).
fn place(
    h: &mut Harness<'static, TracetiumApp>,
    to: impl Fn(Point) -> egui::Pos2,
    pts: [Point; 3],
) {
    h.hover_at(to(pts[0]));
    h.run();
    key(h, egui::Key::P);
    key(h, egui::Key::D);
    key(h, egui::Key::L);
    for q in pts {
        click_mod(h, to(q), egui::Modifiers::NONE);
    }
    key(h, egui::Key::Escape);
    if h.state().tool.is_some() {
        key(h, egui::Key::Escape);
    }
    assert!(h.state().tool.is_none());
}

fn save(h: &mut Harness<'static, TracetiumApp>) {
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(
        !h.state().project.as_ref().unwrap().is_dirty(DOC),
        "saved: {:?}",
        h.state().messages.iter().rev().take(3).collect::<Vec<_>>()
    );
}

/// Retype the field showing `old` in the row labelled `label` (the text input nearest to that label).
fn retype(h: &mut Harness<'static, TracetiumApp>, label: &str, old: &str, new: &str) {
    let at = h.get_by_label(label).rect().center();
    h.query_all(by().role(Role::TextInput))
        .filter(|n| n.value().as_deref() == Some(old))
        .min_by(|a, b| {
            let d = |n: &egui_kittest::Node<'_>| (n.rect().center().y - at.y).abs();
            d(a).total_cmp(&d(b))
        })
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

fn text_of(b: &tr_model::Board, k: usize) -> tr_model::DimText {
    b.dimensions()[k].text.clone().expect("value text")
}

#[test]
fn edit_dimension_properties_then_save() {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-dimension-props-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 1000.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let to = |q: Point| view.to_screen(q);
    let n0 = board(&h).dimensions().len();
    place(
        &mut h,
        to,
        [p(200.0, 1150.0), p(700.0, 1150.0), p(450.0, 1100.0)],
    );
    place(
        &mut h,
        to,
        [p(200.0, 900.0), p(900.0, 900.0), p(550.0, 850.0)],
    );
    save(&mut h);
    assert_eq!(
        board(&h).dimension_source(n0),
        Some(n0 as u32),
        "file dimensions now"
    );

    // one dimension: Properties lists its editable fields and its references
    click_mod(&mut h, to(p(300.0, 1100.0)), egui::Modifiers::NONE);
    assert_eq!(
        h.state().project.as_ref().unwrap().dim_selection(DOC),
        vec![n0]
    );
    assert!(h.query_by_label("Linear Dimension").is_some());
    assert!(h.query_by_label("REFERENCES").is_some());
    assert_eq!(
        h.query_all_by_label_contains("Free point @").count(),
        2,
        "both references listed"
    );
    // Text Height 2 mm → 1.5 mm: one undo step, the document is modified
    let d0 = depth(&mut h);
    retype(&mut h, "Text Height", "2mm", "1.5mm");
    let b = board(&h);
    let t = text_of(&b, n0);
    assert!(
        (tr_model::units::to_mm(t.height) - 1.5).abs() < 1e-4,
        "text height {}",
        tr_model::units::to_mm(t.height)
    );
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    assert!(h.state().project.as_ref().unwrap().is_dirty(DOC));
    // Unit Millimeters → Mils: the value text follows (suffix mm → mil)
    pick(&mut h, "Millimeters", "Mils");
    assert_eq!(text_of(&board(&h), n0).text, "500.00mil");
    assert_eq!(depth(&mut h), d0 + 2);

    // two dimensions: Text Height mixed ("*"); typing 1 mm sets both in ONE undo step
    click_mod(&mut h, to(p(300.0, 850.0)), egui::Modifiers::SHIFT);
    assert_eq!(
        h.state().project.as_ref().unwrap().dim_selection(DOC),
        vec![n0, n0 + 1]
    );
    assert!(h.query_by_label("2 Dimensions").is_some());
    let before = board(&h).dimensions().to_vec();
    assert!(
        h.query_all(by().role(Role::TextInput))
            .any(|n| n.value().as_deref() == Some("*")),
        "mixed values shown as *"
    );
    retype(&mut h, "Text Height", "*", "1mm");
    let b = board(&h);
    for k in [n0, n0 + 1] {
        assert!((tr_model::units::to_mm(text_of(&b, k).height) - 1.0).abs() < 1e-4);
    }
    assert_eq!(depth(&mut h), d0 + 3, "both in one undo step");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(board(&h).dimensions(), &before[..], "Ctrl+Z restores both");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    assert!((tr_model::units::to_mm(text_of(&board(&h), n0 + 1).height) - 1.0).abs() < 1e-4);

    // File › Save writes the edited records; the file reads back with the edits
    let model = board(&h);
    save(&mut h);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(back.dimensions(), model.dimensions(), "read back equal");
    assert_eq!(text_of(&back, n0).text, "500.00mil");
    let _ = std::fs::remove_dir_all(&dir);
}
