//! RUNBOOK §4g gap 8 [UX-BASE board place] – Place › String on a board: Place › String (menu, Active Bar, P, S), each
//! click places a free stroke text "String" on the current layer with its bottom-left corner at the cursor (one undo
//! step "Place String"), Esc leaves the tool. A click on the text selects it (Properties: String); Ctrl+C / Ctrl+V
//! copies it, Delete removes it; File › Save writes the texts and the file reads back with them.
use egui_kittest::kittest::Queryable;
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

fn strings(b: &tr_model::Board) -> Vec<tr_model::Text> {
    b.texts()
        .iter()
        .filter(|t| t.component.is_none())
        .cloned()
        .collect()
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

fn selection(h: &Harness<'static, TracetiumApp>) -> Vec<tr_model::ObjectId> {
    h.state()
        .project
        .as_ref()
        .unwrap()
        .board_selection
        .get(DOC)
        .cloned()
        .unwrap_or_default()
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

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "tr-ui-place-string-{tag}-{}-{:?}",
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
    (h, dir)
}

fn tool_name(h: &Harness<'static, TracetiumApp>) -> Option<&'static str> {
    h.state().tool.as_ref().map(|t| t.name())
}

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn near(a: Point, b: Point) -> bool {
    (a.x - b.x).abs() <= mm(0.1) && (a.y - b.y).abs() <= mm(0.1)
}

#[test]
fn place_string_from_the_menu_and_the_keyboard_then_save() {
    let (mut h, dir) = harness("place");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let n0 = strings(&board(&h)).len();
    let d0 = depth(&mut h);
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("String  P, S").click();
    h.run();
    assert_eq!(tool_name(&h), Some("String"));
    click(&mut h, view.to_screen(p(300.0, 1000.0)));
    let s1 = strings(&board(&h));
    assert_eq!(s1.len(), n0 + 1, "a click places a string");
    let t = s1.iter().find(|t| t.text == "String").unwrap().clone();
    assert!(near(t.position, p(300.0, 1000.0)), "{:?}", t.position);
    assert_eq!(t.layer, tr_model::Layer::Copper(0), "current layer (top)");
    assert_eq!(
        (t.font.clone(), t.rotation, t.mirrored),
        (tr_model::Font::Stroke, 0.0, false)
    );
    assert!(
        (t.height - mil(60.0)).abs() <= mm(0.1) && (t.stroke_width - mil(10.0)).abs() <= mm(0.1)
    );
    assert_eq!(depth(&mut h), d0 + 1, "one undo step");
    // the tool keeps placing; Esc leaves it
    click(&mut h, view.to_screen(p(300.0, 1100.0)));
    assert_eq!(strings(&board(&h)).len(), n0 + 2);
    key(&mut h, egui::Key::Escape);
    assert_eq!(tool_name(&h), None, "Esc leaves the tool");
    // P, S over the board
    h.hover_at(view.to_screen(p(700.0, 1000.0)));
    h.run();
    key(&mut h, egui::Key::P);
    key(&mut h, egui::Key::S);
    assert_eq!(tool_name(&h), Some("String"), "P, S starts Place String");
    click(&mut h, view.to_screen(p(700.0, 1000.0)));
    key(&mut h, egui::Key::Escape);
    assert_eq!(strings(&board(&h)).len(), n0 + 3);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(
        strings(&board(&h)).len(),
        n0 + 2,
        "Ctrl+Z removes the last string"
    );
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    assert_eq!(strings(&board(&h)).len(), n0 + 3);
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    assert!(!h.state().project.as_ref().unwrap().is_dirty(DOC), "saved");
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    let bs: Vec<_> = strings(&back)
        .into_iter()
        .filter(|t| t.text == "String")
        .collect();
    assert_eq!(bs.len(), 3, "saved file has the three strings");
    assert!(bs.iter().any(|t| near(t.position, p(300.0, 1000.0))));
    assert!(bs
        .iter()
        .all(|t| t.font == tr_model::Font::Stroke && t.layer == tr_model::Layer::Copper(0)));
}

#[test]
fn click_selects_a_string_copy_paste_delete_and_save() {
    let (mut h, dir) = harness("edit");
    let view = *h.state().project.as_ref().unwrap().views.get(DOC).unwrap();
    let n0 = strings(&board(&h)).len();
    h.get_by_label("Place").click();
    h.run();
    h.get_by_label("String  P, S").click();
    h.run();
    click(&mut h, view.to_screen(p(300.0, 1000.0)));
    key(&mut h, egui::Key::Escape);
    let t0 = strings(&board(&h))
        .into_iter()
        .find(|t| t.text == "String")
        .unwrap();
    // a click on the text selects it; Properties shows String
    click(&mut h, view.to_screen(p(400.0, 1030.0)));
    assert_eq!(selection(&h), vec![tr_model::ObjectId(t0.id.0)]);
    h.get_by_label("Text Height"); // Properties › String section
    let d0 = depth(&mut h);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::C);
    h.run();
    let target = Point::new(t0.position.x + mm(5.0), t0.position.y);
    h.hover_at(view.to_screen(target));
    h.run();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::V);
    h.run();
    // QUEUE Q-022: the paste floats on the cursor until a click places it
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: view.to_screen(target),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    let s = strings(&board(&h));
    assert_eq!(s.len(), n0 + 2, "Ctrl+V pastes the string");
    let new = s
        .iter()
        .find(|t| t.id != t0.id && t.text == "String")
        .unwrap()
        .clone();
    assert!(near(new.position, target));
    assert_eq!((new.height, new.stroke_width), (t0.height, t0.stroke_width));
    assert_eq!(depth(&mut h), d0 + 1);
    key(&mut h, egui::Key::Delete);
    assert_eq!(strings(&board(&h)).len(), n0 + 1, "Delete removes the copy");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(strings(&back).len(), n0 + 1);
    // delete the placed string too (ids are new after a structural save) and save again
    let t1 = strings(&board(&h))
        .into_iter()
        .find(|t| t.text == "String")
        .unwrap();
    click(&mut h, view.to_screen(p(400.0, 1030.0)));
    assert_eq!(selection(&h), vec![tr_model::ObjectId(t1.id.0)]);
    key(&mut h, egui::Key::Delete);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::S);
    h.run();
    let (back, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap();
    assert_eq!(
        strings(&back).len(),
        n0,
        "deleted string is gone from the file"
    );
}
