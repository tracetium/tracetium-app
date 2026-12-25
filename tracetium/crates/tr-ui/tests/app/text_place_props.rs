//! Properties of board components › Designator Position / Comment Position (Q-137): Manual or an automatic place, for one
//! component and for a selection, one undo step, saved and read back.
use egui::accesskit::Role;
use egui_kittest::kittest::{by, NodeT, Queryable};
use egui_kittest::Harness;
use tr_model::auto_text::AutoPlace;
use tr_model::{Board, ComponentId, Point, Side, TextRole};
use tr_ui::TracetiumApp;

const DOC: &str = "Demo.PcbDoc";
type H = Harness<'static, TracetiumApp>;

fn open(tag: &str) -> (std::path::PathBuf, H, ComponentId) {
    let dir = std::env::temp_dir().join(format!("tr-ui-text-place-{tag}-{}", std::process::id()));
    let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let mut app = TracetiumApp::new();
    app.open_project(&prj).unwrap();
    app.open_document(DOC);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 1000.0))
        .with_step_dt(0.005)
        .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
    h.run();
    let r1 = board(&h).component_by_designator("R1").unwrap().id;
    (dir, h, r1)
}

fn board(h: &H) -> Board {
    let boards = &h.state().project.as_ref().unwrap().boards;
    boards[DOC].as_ref().unwrap().board().clone()
}

fn select(h: &mut H, ids: &[ComponentId]) {
    let p = h.state_mut().project.as_mut().unwrap();
    let ids = ids.iter().map(|c| (*c).into()).collect();
    p.board_selection.insert(DOC.into(), ids);
    h.run();
}

/// Picks `item` in the combo box right of `label`.
fn pick(h: &mut H, label: &str, item: &str) {
    let row = h.get_by_label(label).rect().center();
    let in_row = |n: &egui_kittest::Node<'_>| {
        let at = n.rect().center();
        (at.y - row.y).abs() < 8.0 && at.x > row.x
    };
    let combo = h
        .query_all(by().role(Role::ComboBox))
        .rfind(in_row)
        .unwrap();
    combo.click();
    h.run();
    let at = row;
    let items = h.query_all(by().label(item));
    let near = |n: &egui_kittest::Node<'_>| n.rect().center().distance(at);
    let item = items.min_by(|a, b| near(a).total_cmp(&near(b))).unwrap();
    item.click();
    h.run();
    h.run();
}

fn place(b: &Board, c: ComponentId, role: TextRole) -> (Option<u8>, Point) {
    let t = b.component_strings(c, role).next().unwrap();
    (t.auto_place.map(AutoPlace::code), t.position)
}

#[test]
fn the_designator_of_a_part_goes_to_its_place_and_is_saved() {
    let (dir, mut h, r1) = open("one");
    select(&mut h, &[r1]);
    let before = place(&board(&h), r1, TextRole::Designator);
    assert_eq!(before.0, None);
    pick(&mut h, "Designator Position", "Right-Center");
    let b = board(&h);
    let after = place(&b, r1, TextRole::Designator);
    assert_eq!(after.0, Some(8));
    let right = b.pads_of(r1).map(|p| p.bbox().max.x).max().unwrap();
    assert!(after.1.x > right, "right of the pads");
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.board_editor(DOC).unwrap();
    assert_eq!(ed.undo_label(), Some("Change Designator Position"));
    ed.undo();
    assert_eq!(place(&ed.board, r1, TextRole::Designator), before);
    ed.redo();
    h.run();
    h.get_by_label("File").click();
    h.run();
    h.get_by_label("Save  Ctrl+S").click();
    h.run();
    let read = || tr_io_refeda::pcbdoc::read_pcbdoc(&dir.join(DOC)).unwrap().0;
    assert_eq!(place(&read(), r1, TextRole::Designator), after);
    // back to Manual: the string stays there
    pick(&mut h, "Designator Position", "Manual");
    let now = place(&board(&h), r1, TextRole::Designator);
    assert_eq!(now, (None, after.1));
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_selection_shows_a_star_and_takes_one_place() {
    let (dir, mut h, r1) = open("many");
    let p = h.state_mut().project.as_mut().unwrap();
    let other = p.board_editor(DOC).unwrap().edit_with("Setup", |b| {
        let part = b.board().component(r1).cloned().unwrap();
        let parts = b.board().component_parts(r1);
        let other = b.add_component_copy(&part, &parts);
        b.translate(other, Point::mil(0.0, 400.0));
        assert!(b.set_text_place(other, TextRole::Designator, AutoPlace::from_code(1)));
        other
    });
    select(&mut h, &[r1, other]);
    assert!(h.query_by_label("2 objects selected").is_some());
    let star = |h: &H| {
        let mut combos = h.query_all(by().role(Role::ComboBox));
        combos.any(|n| n.accesskit_node().value().as_deref() == Some("*"))
    };
    assert!(star(&h));
    pick(&mut h, "Designator Position", "Center-Below");
    assert!(!star(&h));
    for c in [r1, other] {
        let b = board(&h);
        assert_eq!(place(&b, c, TextRole::Designator).0, Some(6));
        let low = b.pads_of(c).map(|p| p.bbox().min.y).min().unwrap();
        assert!(place(&b, c, TextRole::Designator).1.y < low);
        assert_eq!(b.component(c).unwrap().side, Side::Top);
    }
    let p = h.state_mut().project.as_mut().unwrap();
    let ed = p.board_editor(DOC).unwrap();
    ed.undo();
    assert_eq!(place(&ed.board, r1, TextRole::Designator).0, None);
    assert_eq!(place(&ed.board, other, TextRole::Designator).0, Some(1));
    std::fs::remove_dir_all(&dir).ok();
}
