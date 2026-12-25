//! QUEUE Q-021 (P-schematic-0217, UX baseline 15) through real events on `TracetiumApp::ui`: on a sheet, Ctrl+R / Edit ›
//! Duplicate copies the selection and a copy floats on the cursor (RefEDA rubber stamp); every click places one copy
//! (ONE undo step "Duplicate" each, own unique IDs, a part keeps its pins / designator / comment) and the next copy
//! floats on; Space / X / Y turn or mirror the floating copy; Esc / right-click removes the floating copy and ends.
//! Synthetic sample project, no private data.
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use tr_model::sch::{SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};
use tr_ui::TracetiumApp;

const DOC: &str = "Child.SchDoc";

fn harness(tag: &str) -> Harness<'static, TracetiumApp> {
    let dir = std::env::temp_dir().join(format!(
        "tr-sheet-dup-{tag}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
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

fn at(h: &Harness<'static, TracetiumApp>, x: f64, y: f64) -> egui::Pos2 {
    let view = h.state().project.as_ref().unwrap().views[DOC];
    view.to_screen(Point::new(mil(x), mil(y)))
}

fn hover(h: &mut Harness<'static, TracetiumApp>, x: f64, y: f64) {
    let p = at(h, x, y);
    h.hover_at(p);
    h.run();
    h.run();
}

fn click(h: &mut Harness<'static, TracetiumApp>, x: f64, y: f64, button: egui::PointerButton) {
    let p = at(h, x, y);
    h.hover_at(p);
    h.run();
    h.run_steps(150);
    for pressed in [true, false] {
        h.event(egui::Event::PointerButton {
            pos: p,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    h.run();
    h.run();
}

fn sheet(h: &Harness<'static, TracetiumApp>) -> Sheet {
    h.state().project.as_ref().unwrap().sheets[DOC]
        .as_ref()
        .unwrap()
        .sheet
        .clone()
}

fn depth(h: &mut Harness<'static, TracetiumApp>) -> usize {
    h.state_mut()
        .project
        .as_mut()
        .unwrap()
        .editor(DOC)
        .unwrap()
        .undo_depth()
}

fn of(s: &Sheet, k: SchKind) -> Vec<SchObject> {
    s.live().filter(|o| o.kind == k).cloned().collect()
}

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

#[test]
fn ctrl_r_stamps_note_copies_until_esc_one_undo_step_each() {
    use egui::PointerButton::{Primary, Secondary};
    let mut h = harness("note");
    let n0 = of(&sheet(&h), SchKind::TextFrame).len();
    // select the note (6000,3000)–(8000,3800) mil
    click(&mut h, 7000.0, 3400.0, Primary);
    let d0 = depth(&mut h);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::R);
    h.run();
    hover(&mut h, 500.0, 500.0);
    assert_eq!(
        of(&sheet(&h), SchKind::TextFrame).len(),
        n0 + 1,
        "a copy floats"
    );
    // the floating copy follows the cursor (its anchor = the note's location corner)
    hover(&mut h, 600.0, 700.0);
    let fl = of(&sheet(&h), SchKind::TextFrame);
    assert_eq!(fl.len(), n0 + 1);
    assert!(fl.iter().any(|o| o.location == p(600.0, 700.0)), "follows");
    for (k, (x, y)) in [(1usize, (500.0, 500.0)), (2, (500.0, 1500.0))] {
        click(&mut h, x, y, Primary);
        assert_eq!(
            depth(&mut h),
            d0 + k + 1,
            "placed copy {k} + the floating next one"
        );
    }
    // a click placed no selection change of the original and started no drag: right-click ends, floating copy gone
    click(&mut h, 3000.0, 1000.0, Secondary);
    let s = sheet(&h);
    let tf = of(&s, SchKind::TextFrame);
    assert_eq!(
        tf.len(),
        n0 + 2,
        "two copies placed, the floating one removed"
    );
    assert_eq!(depth(&mut h), d0 + 2, "ONE undo step per copy");
    let orig = tf.iter().find(|o| o.location == p(6000.0, 3000.0)).unwrap();
    for (x, y) in [(500.0, 500.0), (500.0, 1500.0)] {
        let c = tf
            .iter()
            .find(|o| o.location == p(x, y))
            .unwrap_or_else(|| panic!("copy at {x},{y}"));
        assert_eq!(
            c.corner.unwrap() - c.location,
            orig.corner.unwrap() - orig.location
        );
        assert_eq!(c.text, orig.text);
    }
    assert_eq!(
        h.state_mut()
            .project
            .as_mut()
            .unwrap()
            .editor(DOC)
            .unwrap()
            .undo_label(),
        Some("Duplicate")
    );
    // the stamp ended: a click selects again, Ctrl+Z takes the last copy back
    click(&mut h, 7000.0, 3400.0, Primary);
    let sel = h.state().project.as_ref().unwrap().selection[DOC].clone();
    assert_eq!(sel.len(), 1);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::Z);
    h.run();
    assert_eq!(of(&sheet(&h), SchKind::TextFrame).len(), n0 + 1);
}

#[test]
fn edit_menu_duplicate_turns_a_part_with_space_and_leaves_its_wires_alone() {
    use egui::PointerButton::Primary;
    let mut h = harness("part");
    let s0 = sheet(&h);
    let wires0 = of(&s0, SchKind::Wire);
    let parts0 = of(&s0, SchKind::Component);
    assert_eq!(parts0.len(), 1);
    // select R1 by its body, then Edit › Duplicate
    click(&mut h, 3000.0, 3000.0, Primary);
    h.get_by_label("Edit").click();
    h.run();
    h.get_by_label("Duplicate  Ctrl+R").click();
    h.run();
    hover(&mut h, 4500.0, 1500.0);
    assert_eq!(of(&sheet(&h), SchKind::Component).len(), 2, "a copy floats");
    // Space turns the floating copy 90° about the cursor
    h.key_press(egui::Key::Space);
    h.run();
    hover(&mut h, 4500.0, 1500.0);
    click(&mut h, 4500.0, 1500.0, Primary);
    h.key_press(egui::Key::Escape);
    h.run();
    h.run();
    let s = sheet(&h);
    let parts = of(&s, SchKind::Component);
    assert_eq!(parts.len(), 2, "one copy placed");
    let copy = parts.iter().find(|o| o.id != parts0[0].id).unwrap();
    assert_eq!(copy.location, p(4500.0, 1500.0));
    assert_eq!(copy.orientation & 3, 1, "turned 90°");
    assert_ne!(
        copy.props.get("UniqueID"),
        parts0[0].props.get("UniqueID"),
        "own unique ID"
    );
    // its pins, body, designator and comment came along, owned by the copy
    let kids: Vec<&SchObject> = s.live().filter(|o| o.owner == Some(copy.id)).collect();
    assert_eq!(kids.iter().filter(|o| o.kind == SchKind::Pin).count(), 2);
    assert!(kids
        .iter()
        .any(|o| o.kind == SchKind::Designator && o.text == "R1"));
    assert!(kids
        .iter()
        .any(|o| o.kind == SchKind::Parameter && o.text == "10k"));
    // Q-466: turned, its pins point left and right, so the designator stands on the body and the comment below it
    let texts: Vec<_> = kids
        .iter()
        .filter(|o| matches!(o.kind, SchKind::Designator | SchKind::Parameter))
        .map(|o| (o.text.as_str(), o.location, o.orientation, o.justification))
        .collect();
    assert_eq!(
        texts,
        [
            ("R1", p(4300.0, 1600.0), 0, 0),
            ("10k", p(4300.0, 1300.0), 0, 0)
        ]
    );
    // the original's wires were not stretched by the floating copy
    assert_eq!(of(&s, SchKind::Wire), wires0, "wires unchanged");
    assert_eq!(
        parts
            .iter()
            .find(|o| o.id == parts0[0].id)
            .unwrap()
            .location,
        parts0[0].location
    );
}
