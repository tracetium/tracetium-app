//! Owner 2026-11-07 (text frames were not editable, neither text nor shape): in-place editing
//! (F2 / click, pause, click; Ctrl / Shift + Enter = new line; green tick accepts, red cross / Esc discards; a text
//! string: Enter accepts), resize by the 8 handles (corner = both axes, side = one axis; one undo step; Esc / right
//! click cancels), Properties › Font (sheet font table) and Alignment, double-click = Properties. Synthetic sample,
//! no private data.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, Queryable};
use egui_kittest::Harness;
use tr_model::sch::{SchKind, SchObject};
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Child.SchDoc";

fn harness(tag: &str) -> (Harness<'static, TracetiumApp>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("tr-ui-tfedit-{tag}-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    (h, dir)
}

fn editor<'a>(h: &'a Harness<'static, TracetiumApp>) -> &'a tr_edit::SheetEditor {
    h.state().project.as_ref().unwrap().sheets[DOC]
        .as_ref()
        .unwrap()
}

fn frame(h: &Harness<'static, TracetiumApp>) -> SchObject {
    editor(h)
        .sheet
        .of_kind(SchKind::TextFrame)
        .next()
        .unwrap()
        .clone()
}

fn select(h: &mut Harness<'static, TracetiumApp>, id: tr_model::sch::SchId) {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .selection
        .insert(DOC.into(), vec![id]);
    h.run();
}

fn screen(h: &Harness<'static, TracetiumApp>, p: Point) -> egui::Pos2 {
    h.state().project.as_ref().unwrap().views[DOC].to_screen(p)
}

fn press(
    h: &mut Harness<'static, TracetiumApp>,
    at: egui::Pos2,
    b: egui::PointerButton,
    down: bool,
) {
    h.event(egui::Event::PointerButton {
        pos: at,
        button: b,
        pressed: down,
        modifiers: egui::Modifiers::NONE,
    });
}

fn centre(f: &SchObject) -> Point {
    let c = f.corner.unwrap();
    Point::new((f.location.x + c.x) / 2, (f.location.y + c.y) / 2)
}

#[test]
fn f2_edits_a_text_frame_in_place_tick_accepts_esc_discards() {
    let (mut h, dir) = harness("f2");
    let f = frame(&h);
    select(&mut h, f.id);
    let at = screen(&h, centre(&f));
    h.hover_at(at);
    h.run();
    let d0 = editor(&h).undo_depth();
    // F2 opens the editor with the text; type, Ctrl+Enter = new line, type, tick accepts
    h.key_press(egui::Key::F2);
    h.run();
    h.run();
    let field = h
        .query_all(by().role(Role::MultilineTextInput))
        .find(|n| n.value().as_deref() == Some("Note"))
        .expect("in-place editor showing the frame text");
    assert!(
        field.is_focused(),
        "the in-place editor has the keyboard focus"
    );
    // the text starts highlighted (RefEDA): typing replaces it
    h.query_all(by().role(Role::MultilineTextInput))
        .find(|n| n.is_focused())
        .unwrap()
        .type_text("Line one");
    h.run();
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Enter);
    h.run();
    h.query_all(by().role(Role::MultilineTextInput))
        .find(|n| n.is_focused())
        .unwrap()
        .type_text("P W");
    h.run();
    // typing P / W / space in the editor must not start a canvas tool
    assert!(h.state().tool.is_none(), "keys went to the editor only");
    assert_eq!(frame(&h).text, "Note", "nothing applied before accept");
    h.get_by_label("Accept").click();
    h.run();
    h.run();
    assert_eq!(frame(&h).text, "Line one~1P W");
    assert_eq!(editor(&h).undo_depth(), d0 + 1, "one undo step");
    // only the Properties panel's Text field shows the text now – the in-place editor is closed
    assert_eq!(
        h.query_all(by().role(Role::MultilineTextInput))
            .filter(|n| n.value().as_deref() == Some("Line one\nP W"))
            .count(),
        1,
        "editor closed"
    );
    // F2 again, change, Esc discards
    h.hover_at(at);
    h.run();
    h.key_press(egui::Key::F2);
    h.run();
    h.run();
    h.query_all(by().role(Role::MultilineTextInput))
        .find(|n| n.is_focused())
        .expect("editor open again")
        .type_text("XYZ");
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    assert_eq!(frame(&h).text, "Line one~1P W", "Esc discards");
    assert_eq!(editor(&h).undo_depth(), d0 + 1);
    // undo / redo of the in-place edit, then saved → read back
    h.hover_at(at);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(frame(&h).text, "Note");
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    assert_eq!(frame(&h).text, "Line one~1P W");
    h.state_mut().project.as_mut().unwrap().save(DOC).unwrap();
    let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap();
    assert_eq!(
        back.of_kind(SchKind::TextFrame).next().unwrap().text,
        "Line one~1P W"
    );
}

#[test]
fn click_pause_click_starts_in_place_editing_double_click_shows_properties() {
    let (mut h, _dir) = harness("slow");
    let f = frame(&h);
    let at = screen(&h, centre(&f));
    let click = |h: &mut Harness<'static, TracetiumApp>| {
        h.hover_at(at);
        h.run();
        press(h, at, egui::PointerButton::Primary, true);
        press(h, at, egui::PointerButton::Primary, false);
        h.run();
    };
    // first click selects, pause, second click → editor after the double-click time
    click(&mut h);
    assert_eq!(
        h.state().project.as_ref().unwrap().selection[DOC],
        vec![f.id]
    );
    h.run_steps(150);
    click(&mut h);
    h.run_steps(150);
    assert!(
        h.query_all(by().role(Role::MultilineTextInput))
            .any(|n| n.value().as_deref() == Some("Note") && n.is_focused()),
        "click, pause, click opens the in-place editor"
    );
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    // double-click: no in-place editor, the Properties panel shows the frame
    h.run_steps(150);
    click(&mut h);
    click(&mut h);
    h.run_steps(150);
    assert!(
        !h.query_all(by().role(Role::MultilineTextInput))
            .any(|n| n.is_focused()),
        "a double-click does not start in-place editing"
    );
    h.get_by_label("TEXT FRAME");
}

#[test]
fn text_string_enter_accepts_in_place_edit() {
    let (mut h, _dir) = harness("label");
    // a free text string placed through the editor
    let id = {
        let p = h.state_mut().project.as_mut().unwrap();
        let ed = p.sheets.get_mut(DOC).unwrap().as_mut().unwrap();
        ed.add(
            tr_io_refeda::schdoc::new::text(Point::new(mil(500.0), mil(500.0)), "Text"),
            "Place Text String",
        )
    };
    select(&mut h, id);
    let at = screen(&h, Point::new(mil(520.0), mil(520.0)));
    h.hover_at(at);
    h.run();
    h.key_press(egui::Key::F2);
    h.run();
    h.run();
    h.query_all(by().role(Role::TextInput))
        .find(|n| n.is_focused())
        .expect("single-line in-place editor")
        .type_text("R12 note");
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    h.run();
    assert_eq!(editor(&h).sheet.get(id).unwrap().text, "R12 note");
}

#[test]
fn handles_resize_the_frame_one_undo_step_esc_cancels() {
    let (mut h, dir) = harness("resize");
    let f = frame(&h);
    select(&mut h, f.id);
    let hs = tr_edit::resize_handles(&f).unwrap();
    let d0 = editor(&h).undo_depth();
    // bottom-right corner handle: +200 mil right, 100 mil down – both axes
    let from = screen(&h, hs[4]);
    let to = screen(&h, hs[4] + Point::new(mil(200.0), -mil(100.0)));
    h.hover_at(from);
    h.run();
    press(&mut h, from, egui::PointerButton::Primary, true);
    for k in 1..=8 {
        h.event(egui::Event::PointerMoved(
            from + (to - from) * (k as f32 / 8.0),
        ));
        h.step();
    }
    press(&mut h, to, egui::PointerButton::Primary, false);
    h.run();
    let g = frame(&h);
    let hs2 = tr_edit::resize_handles(&g).unwrap();
    assert_eq!(
        hs2[4],
        hs[4] + Point::new(mil(200.0), -mil(100.0)),
        "corner moved"
    );
    assert_eq!(hs2[0], hs[0], "opposite corner stays");
    assert_eq!(editor(&h).undo_depth(), d0 + 1, "one undo step");
    // left side handle: only x changes
    let from = screen(&h, hs2[7]);
    let to = screen(&h, hs2[7] + Point::new(-mil(100.0), mil(100.0)));
    h.hover_at(from);
    h.run();
    press(&mut h, from, egui::PointerButton::Primary, true);
    for k in 1..=8 {
        h.event(egui::Event::PointerMoved(
            from + (to - from) * (k as f32 / 8.0),
        ));
        h.step();
    }
    press(&mut h, to, egui::PointerButton::Primary, false);
    h.run();
    let k = frame(&h);
    let hs3 = tr_edit::resize_handles(&k).unwrap();
    assert_eq!(
        hs3[6],
        Point::new(hs2[6].x - mil(100.0), hs2[6].y),
        "side handle: x only"
    );
    assert_eq!(hs3[2], hs2[2]);
    assert_eq!(editor(&h).undo_depth(), d0 + 2);
    // a resize cancelled with Esc leaves no step
    let from = screen(&h, hs3[1]);
    let to = screen(&h, hs3[1] + Point::new(0, mil(300.0)));
    h.hover_at(from);
    h.run();
    press(&mut h, from, egui::PointerButton::Primary, true);
    for k in 1..=8 {
        h.event(egui::Event::PointerMoved(
            from + (to - from) * (k as f32 / 8.0),
        ));
        h.step();
    }
    h.key_press(egui::Key::Escape);
    h.run();
    press(&mut h, to, egui::PointerButton::Primary, false);
    h.run();
    assert_eq!(frame(&h).corner, k.corner);
    assert_eq!(frame(&h).location, k.location);
    assert_eq!(editor(&h).undo_depth(), d0 + 2, "cancelled: no step");
    // undo the side resize, save, read back the corner resize
    h.hover_at(screen(&h, centre(&k)));
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(frame(&h).location, g.location);
    assert_eq!(frame(&h).corner, g.corner);
    h.state_mut().project.as_mut().unwrap().save(DOC).unwrap();
    let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap();
    let b = back.of_kind(SchKind::TextFrame).next().unwrap();
    assert_eq!((b.location, b.corner), (g.location, g.corner));
}

fn pick_combo(h: &mut Harness<'static, TracetiumApp>, current: &str, item: &str) {
    h.query_all(by().role(Role::ComboBox))
        .find(|n| n.value().as_deref() == Some(current))
        .unwrap_or_else(|| panic!("combo showing {current:?}"))
        .click();
    h.run();
    h.get_all_by_label(item).last().unwrap().click();
    h.run();
    h.run();
}

#[test]
fn font_and_alignment_in_properties_saved_and_read_back() {
    let (mut h, dir) = harness("font");
    let f = frame(&h);
    select(&mut h, f.id);
    h.get_by_label("TEXT FRAME");
    let d0 = editor(&h).undo_depth();
    let n_fonts = editor(&h).sheet.fonts.len();
    let size0 = editor(&h).sheet.font(f.font_id).unwrap().size;
    assert_ne!(size0, 14);
    // Alignment: no key = Centre (oracle A20261109T1123: absent / 0 = centre, 1 = left, 2 = right) → Left
    assert_eq!(frame(&h).props.get_i64("Alignment"), None);
    pick_combo(&mut h, "Centre", "Left");
    assert_eq!(frame(&h).props.get_i64("Alignment"), Some(1));
    assert_eq!(editor(&h).undo_depth(), d0 + 1);
    // size → 14: a new entry in the sheet font table, the frame points at it (one step)
    pick_combo(&mut h, &size0.to_string(), "14");
    let g = frame(&h);
    assert_eq!(editor(&h).sheet.fonts.len(), n_fonts + 1);
    assert_eq!(editor(&h).sheet.font(g.font_id).unwrap().size, 14);
    assert_eq!(editor(&h).undo_depth(), d0 + 2);
    // Bold
    h.get_by_label("Bold").click();
    h.run();
    h.run();
    let k = frame(&h);
    assert!(editor(&h).sheet.font(k.font_id).unwrap().bold);
    assert_eq!(editor(&h).undo_depth(), d0 + 3);
    // undo Bold: back to the 14 pt entry; undo size: the table shrinks again
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(frame(&h).font_id, g.font_id);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(frame(&h).font_id, f.font_id);
    assert_eq!(editor(&h).sheet.fonts.len(), n_fonts);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Y);
    h.run();
    let k2 = frame(&h);
    assert_eq!(k2.font_id, k.font_id);
    // saved → read back: the frame's FontID names a 14 pt bold font of the file's table, alignment left (1)
    h.state_mut().project.as_mut().unwrap().save(DOC).unwrap();
    let back = tr_io_refeda::schdoc::read_schdoc(&dir.join(DOC)).unwrap();
    let b = back.of_kind(SchKind::TextFrame).next().unwrap();
    let bf = back.font(b.font_id).unwrap();
    assert_eq!((bf.size, bf.bold), (14, true));
    assert_eq!(b.props.get_i64("Alignment"), Some(1));
    assert_eq!(back.fonts.len(), n_fonts + 2);
}
