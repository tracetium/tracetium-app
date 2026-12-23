//! QUEUE Q-341 (parity P-schematic-0215): sheet Edit › Cut / Copy / Copy With Reference / Paste and the preference
//! Reset Designators on Paste. Copy With Reference waits for a click that becomes the paste handle; Esc cancels;
//! with the option on every pasted part gets `<prefix>?` inside the paste's one undo step (Copy and Cut alike); the
//! option is off by default (a pasted copy keeps its designator). Synthetic sample (R1 on Child.SchDoc).
use egui_kittest::kittest::{NodeT, Queryable};
use egui_kittest::Harness;
use tr_model::sch::{SchId, SchKind};
use tr_model::units::Point;
use tr_ui::TracetiumApp;

const DOC: &str = "Child.SchDoc";

fn harness(tag: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!("tr-ui-schclip-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 900.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    h
}

fn sheet<'a>(h: &'a Harness<'static, TracetiumApp>) -> &'a tr_model::sch::Sheet {
    &h.state().project.as_ref().unwrap().sheets[DOC]
        .as_ref()
        .unwrap()
        .sheet
}

/// Live components and their designator texts, in object order.
fn parts(h: &Harness<'static, TracetiumApp>) -> Vec<(SchId, Point, String)> {
    let s = sheet(h);
    s.live()
        .filter(|o| o.kind == SchKind::Component)
        .map(|c| {
            let d = s.children(c.id).find(|o| o.kind == SchKind::Designator);
            (
                c.id,
                c.location,
                d.map(|d| d.text.clone()).unwrap_or_default(),
            )
        })
        .collect()
}

fn r1(h: &Harness<'static, TracetiumApp>) -> (SchId, Point) {
    let p = parts(h);
    let r = p.iter().find(|p| p.2 == "R1").expect("sample has R1");
    (r.0, r.1)
}

fn select(h: &mut Harness<'static, TracetiumApp>, ids: Vec<SchId>) {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .selection
        .insert(DOC.into(), ids);
    h.run();
}

fn screen(h: &Harness<'static, TracetiumApp>, p: Point) -> egui::Pos2 {
    h.state().project.as_ref().unwrap().views[DOC].to_screen(p)
}

fn edit(h: &mut Harness<'static, TracetiumApp>, item: &str) {
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label(item).click();
    h.run();
}

fn click_at(h: &mut Harness<'static, TracetiumApp>, at: egui::Pos2, button: egui::PointerButton) {
    h.hover_at(at);
    h.run();
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.run();
    }
}

fn paste_at(h: &mut Harness<'static, TracetiumApp>, at: Point) {
    let s = screen(h, at);
    h.hover_at(s);
    h.run();
    h.event(egui::Event::Paste(String::new()));
    h.run();
}

fn undo(h: &mut Harness<'static, TracetiumApp>) {
    h.key_press_modifiers(egui::Modifiers::CTRL, egui::Key::Z);
    h.run();
}

fn reset_on(h: &mut Harness<'static, TracetiumApp>) {
    h.state_mut().autosave.prefs.reset_designators_on_paste = true;
    h.run();
}

#[test]
fn copy_with_reference_anchors_paste() {
    let mut h = harness("anchor");
    let (id, at) = r1(&h);
    select(&mut h, vec![id]);
    edit(&mut h, "Copy With Reference");
    assert!(h
        .state()
        .messages
        .last()
        .unwrap()
        .contains("click the reference point"));
    let p = at + Point::mil(200.0, 100.0);
    let sp = screen(&h, p);
    click_at(&mut h, sp, egui::PointerButton::Primary);
    let m = h.state().messages.last().unwrap().clone();
    assert!(
        m.contains("reference point (") && m.contains("Ctrl+V"),
        "{m}"
    );
    assert_eq!(
        h.state().project.as_ref().unwrap().selection[DOC],
        vec![id],
        "the reference click does not change the selection"
    );
    let anchor = h.state().clipboard.anchor.expect("reference point kept");
    let n0 = parts(&h).len();
    let q = at + Point::mil(3000.0, -2000.0);
    paste_at(&mut h, q);
    let after = parts(&h);
    assert_eq!(after.len(), n0 + 1);
    let pasted = after.last().unwrap();
    assert_eq!(
        pasted.1 - at,
        q - anchor,
        "the picked point sits on the pointer"
    );
    assert_eq!(
        pasted.2, "R1",
        "the option is off by default: the copy keeps its designator"
    );
    undo(&mut h);
    assert_eq!(parts(&h).len(), n0, "one undo removes the whole paste");
}

#[test]
fn copy_with_reference_esc_cancels() {
    let mut h = harness("esc");
    let (id, at) = r1(&h);
    select(&mut h, vec![id]);
    edit(&mut h, "Copy With Reference");
    // the pointer goes back onto the sheet after the menu, as a user's does
    let sp = screen(&h, at + Point::mil(500.0, 500.0));
    h.hover_at(sp);
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h
        .state()
        .messages
        .last()
        .unwrap()
        .contains("cancelled – nothing copied"));
    assert!(h.state().clipboard.is_empty(), "nothing copied");
}

#[test]
fn paste_resets_designators() {
    let mut h = harness("reset");
    reset_on(&mut h);
    let (id, at) = r1(&h);
    select(&mut h, vec![id]);
    edit(&mut h, "Copy  Ctrl+C");
    let n0 = parts(&h).len();
    paste_at(&mut h, at + Point::mil(2000.0, 0.0));
    let after = parts(&h);
    assert_eq!(after.last().unwrap().2, "R?");
    assert_eq!(
        after.iter().filter(|p| p.2 == "R1").count(),
        1,
        "the original stays R1"
    );
    assert!(h
        .state()
        .messages
        .last()
        .unwrap()
        .contains("reset to <prefix>?"));
    undo(&mut h);
    assert_eq!(parts(&h).len(), n0, "reset and paste are one undo step");
}

#[test]
fn cut_paste_resets_designator() {
    let mut h = harness("cut");
    reset_on(&mut h);
    let (id, at) = r1(&h);
    select(&mut h, vec![id]);
    edit(&mut h, "Cut  Ctrl+X");
    assert!(parts(&h).iter().all(|p| p.2 != "R1"), "cut removes R1");
    paste_at(&mut h, at);
    assert_eq!(parts(&h).last().unwrap().2, "R?");
}

#[test]
fn cut_undo_paste_resets_designator() {
    let mut h = harness("cutundo");
    reset_on(&mut h);
    let (id, at) = r1(&h);
    select(&mut h, vec![id]);
    edit(&mut h, "Cut  Ctrl+X");
    undo(&mut h);
    paste_at(&mut h, at + Point::mil(2000.0, 0.0));
    let p = parts(&h);
    assert_eq!(
        p.iter().filter(|p| p.2 == "R1").count(),
        1,
        "exactly one R1"
    );
    assert_eq!(p.last().unwrap().2, "R?");
}

#[test]
fn option_checkbox_and_default_off() {
    let mut h = harness("option");
    assert!(
        !h.state().autosave.prefs.reset_designators_on_paste,
        "default off"
    );
    edit(&mut h, "Reset Designators on Paste");
    assert!(h.state().autosave.prefs.reset_designators_on_paste);
    assert!(
        h.state().clipboard.reset_designators,
        "the clipboard follows the preference"
    );
}

#[test]
fn disabled_items_say_why() {
    let mut h = harness("disabled");
    select(&mut h, Vec::new());
    h.get_by_label("Edit").click();
    h.run();
    for item in [
        "Cut  Ctrl+X",
        "Copy  Ctrl+C",
        "Copy With Reference",
        "Paste  Ctrl+V",
    ] {
        let n = h.get_by_label(item);
        assert!(n.accesskit_node().is_disabled(), "{item} disabled");
    }
}
