//! RUNBOOK §4g gap 8c [UX-BASE board string edit] slice 2 – every Properties field of a free string is editable: Text,
//! X / Y (any unit, relative to the board origin), Text Height, Stroke Width, Rotation, Mirror, Layer; each change is
//! ONE undo step and File › Save writes it into the string's Texts6 record (also for a string read from the file) –
//! the file reads back equal.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::units::{mil, mm, Point};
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

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn mm_text(c: i64) -> String {
    let s = format!("{:.4}", tr_model::units::to_mm(c));
    let s = s.trim_end_matches('0').trim_end_matches('.');
    format!("{}mm", if s == "-0" { "0" } else { s })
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

fn pick(h: &mut Harness<'static, TracetiumApp>, combo_value: &str, item: &str) {
    let combo = h
        .query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some(combo_value))
        .unwrap_or_else(|| panic!("combo showing {combo_value:?}"));
    let at = combo.rect().center();
    combo.click();
    h.run();
    // the popup's entry is the node with that label nearest to the combo box (the layer tabs below the board carry
    // layer names too)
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
fn string_properties_edit_undo_save_and_read_back() {
    let dir = std::env::temp_dir().join(format!("tr-ui-string-props-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    // P, S a string at (600,1120) mil, Save → a file string (re-read)
    h.hover_at(view.to_screen(p(600.0, 1120.0)));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::S);
    click(&mut h, view.to_screen(p(600.0, 1120.0)));
    key(&mut h, egui::Key::Escape);
    save(&mut h);
    // click on it → Properties › String with editable fields
    click(&mut h, view.to_screen(p(630.0, 1140.0)));
    let b0 = board(&h);
    let org = b0.origin();
    let t0 = b0
        .texts()
        .iter()
        .find(|t| t.component.is_none() && t.text == "String")
        .expect("placed string")
        .clone();
    assert!(
        h.query_all(by().label("String")).count() > 0,
        "Properties shows the String section"
    );
    let g = |v: i64| tr_model::units::from_refeda(tr_model::units::to_refeda(v));
    let text = |h: &Harness<'static, TracetiumApp>| board(h).texts().get(t0.id).unwrap().clone();
    let d0 = depth(&mut h);
    // Text
    retype(&mut h, "String", "REV-B");
    assert_eq!(text(&h).text, "REV-B", "Text");
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    // X → +1 mm
    let x = t0.position.x - org.x + mm(1.0);
    retype(&mut h, &mm_text(t0.position.x - org.x), &mm_text(x));
    assert_eq!(text(&h).position.x, org.x + g(x), "X");
    assert_eq!(depth(&mut h), d0 + 2, "undo steps after X");
    // Text Height typed in mil, Stroke Width in mm
    retype(&mut h, &mm_text(t0.height), "80mil");
    assert_eq!(text(&h).height, g(mil(80.0)), "Text Height");
    assert_eq!(depth(&mut h), d0 + 3, "undo steps after Text Height");
    retype(&mut h, &mm_text(t0.stroke_width), "0.4mm");
    assert_eq!(text(&h).stroke_width, g(mm(0.4)), "Stroke Width");
    assert_eq!(depth(&mut h), d0 + 4, "undo steps after Stroke Width");
    // Rotation 0 → 90
    retype(&mut h, "0", "90");
    assert_eq!(text(&h).rotation, 90.0, "Rotation");
    assert_eq!(depth(&mut h), d0 + 5, "undo steps after Rotation");
    // Mirror on
    h.get_by_label("Mirrored").click();
    h.run();
    assert!(text(&h).mirrored, "Mirror");
    assert_eq!(depth(&mut h), d0 + 6, "undo steps after Mirror");
    // Layer → Top Overlay
    let cur = b0.stackup().layer_name(t0.layer);
    let ovl = b0
        .stackup()
        .layer_name(tr_model::Layer::Overlay(tr_model::Side::Top));
    pick(&mut h, &cur, &ovl);
    assert_eq!(
        text(&h).layer,
        tr_model::Layer::Overlay(tr_model::Side::Top),
        "Layer"
    );
    assert_eq!(depth(&mut h), d0 + 7, "seven edits = seven undo steps");
    // Ctrl+Z / Ctrl+Y (pointer over the board)
    h.hover_at(view.to_screen(p(1500.0, 1150.0)));
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(text(&h).layer, t0.layer, "Ctrl+Z undoes the layer");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    assert_eq!(
        text(&h).layer,
        tr_model::Layer::Overlay(tr_model::Side::Top),
        "Ctrl+Y"
    );
    let model = text(&h);
    save(&mut h);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let r = back
        .texts()
        .iter()
        .find(|t| t.component.is_none() && t.text == "REV-B")
        .expect("string saved")
        .clone();
    assert_eq!(
        (
            r.position,
            r.height,
            r.stroke_width,
            r.rotation,
            r.mirrored,
            r.layer
        ),
        (
            model.position,
            model.height,
            model.stroke_width,
            model.rotation,
            model.mirrored,
            model.layer
        ),
        "saved and read back equal"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// UX baseline gap 8c slice 3 – RefEDA text placement keys while Place › String runs: Space = 90° CCW, Shift+Space =
/// 90° CW, X = mirror, Y = mirror + 180°, L = flip to the other side (layer flipped, mirror toggled); the state stays
/// for the next string; the placed strings are saved and read back with that rotation / mirror / layer.
#[test]
fn string_placement_keys_rotate_mirror_flip_then_save() {
    let dir = std::env::temp_dir().join(format!("tr-ui-string-keys-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let before = board(&h).texts().iter().count();
    h.hover_at(view.to_screen(p(600.0, 1120.0)));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::S);
    // Space ×2 = 180, Shift+Space = 90; X = mirrored
    key(&mut h, egui::Key::Space);
    key(&mut h, egui::Key::Space);
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::Space);
    h.run();
    key(&mut h, egui::Key::X);
    click(&mut h, view.to_screen(p(600.0, 1120.0)));
    // Y = mirror toggled back + 180 → 270, not mirrored; L = other side → bottom layer, mirrored again
    key(&mut h, egui::Key::Y);
    key(&mut h, egui::Key::L);
    click(&mut h, view.to_screen(p(900.0, 1120.0)));
    key(&mut h, egui::Key::Escape);
    let b = board(&h);
    let placed: Vec<_> = b
        .texts()
        .iter()
        .filter(|t| t.component.is_none() && t.text == "String")
        .cloned()
        .collect();
    assert_eq!(b.texts().iter().count(), before + 2, "two strings placed");
    let first = placed
        .iter()
        .min_by_key(|t| t.position.x)
        .expect("first string")
        .clone();
    let second = placed
        .iter()
        .max_by_key(|t| t.position.x)
        .expect("second string")
        .clone();
    let top = tr_model::Layer::Copper(0);
    let bottom = tr_model::Layer::Copper(b.copper_count() - 1);
    assert_eq!(
        (first.rotation, first.mirrored, first.layer),
        (90.0, true, top),
        "Space, Space, Shift+Space, X"
    );
    assert_eq!(
        (second.rotation, second.mirrored, second.layer),
        (270.0, true, bottom),
        "then Y, L"
    );
    save(&mut h);
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let mut got: Vec<_> = back
        .texts()
        .iter()
        .filter(|t| t.component.is_none() && t.text == "String")
        .map(|t| (t.position.x, t.rotation, t.mirrored, t.layer))
        .collect();
    got.sort_by_key(|g| g.0);
    assert_eq!(
        got.iter().map(|g| (g.1, g.2, g.3)).collect::<Vec<_>>(),
        vec![(90.0, true, top), (270.0, true, bottom)],
        "saved and read back"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
