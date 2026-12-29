use tr_edit::SheetEditor;
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};

fn obj(id: u32, kind: SchKind, at: Point) -> SchObject {
    let mut o = SchObject::new(SchId(id), kind);
    o.location = at;
    o.raw = Some(vec![id as u8]); // pretend it was read from a file
    o
}

/// Component (0) with a pin (1, end at 200,100 mil), a wire (2) from the pin end to (500,100), a net label (3) on the
/// wire's far end, an unrelated wire (4).
fn sheet() -> Sheet {
    let mut objects = vec![obj(0, SchKind::Component, Point::mil(100.0, 100.0))];
    let mut pin = obj(1, SchKind::Pin, Point::mil(100.0, 100.0));
    pin.owner = Some(SchId(0));
    pin.pin_length = mil(100.0);
    objects.push(pin);
    let mut w = obj(2, SchKind::Wire, Point::ORIGIN);
    w.points = vec![Point::mil(200.0, 100.0), Point::mil(500.0, 100.0)];
    objects.push(w);
    objects.push(obj(3, SchKind::NetLabel, Point::mil(500.0, 100.0)));
    let mut w2 = obj(4, SchKind::Wire, Point::ORIGIN);
    w2.points = vec![Point::mil(0.0, 900.0), Point::mil(300.0, 900.0)];
    objects.push(w2);
    Sheet {
        file_name: "t.SchDoc".into(),
        width: mil(11000.0),
        height: mil(8500.0),
        fonts: Vec::new(),
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: true,
        objects,
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

#[test]
fn a_drag_alone_moves_children_but_no_wire_and_undoes_in_one_step() {
    let mut e = SheetEditor::new(sheet());
    let before = e.sheet.objects.clone();
    e.drag_begin_alone(&[SchId(0)], "Move");
    assert!(e.dragging_alone());
    e.drag_to(Point::mil(0.0, 300.0));
    e.drag_end();
    assert!(!e.dragging_alone());
    assert_eq!(e.sheet.objects[0].location, Point::mil(100.0, 400.0));
    assert_eq!(e.sheet.objects[1].location, Point::mil(100.0, 400.0), "pin");
    assert_eq!(e.sheet.objects[2..], before[2..], "wires, label untouched");
    e.undo();
    assert!(!e.can_undo());
    assert_eq!(e.sheet.objects[..2], before[..2]);
    // the next plain drag stretches again
    e.drag_begin(&[SchId(0)], "Move");
    e.drag_to(Point::mil(0.0, 300.0));
    assert!(!e.dragging_alone());
    assert_ne!(e.sheet.objects[2].points, before[2].points);
}

#[test]
fn drag_moves_children_stretches_attached_wires_and_undoes_in_one_step() {
    let mut e = SheetEditor::new(sheet());
    assert!(!e.is_dirty());
    e.drag_begin(&[SchId(0)], "Move");
    for k in 1..=10 {
        e.drag_to(Point::mil(10.0 * k as f64, 0.0)); // many frames…
    }
    e.drag_to(Point::mil(0.0, 300.0));
    e.drag_end();
    let s = &e.sheet;
    assert_eq!(s.objects[0].location, Point::mil(100.0, 400.0));
    assert_eq!(
        s.objects[1].location,
        Point::mil(100.0, 400.0),
        "child pin moves along"
    );
    // orthogonal rubber band (default, owner click-test #2 item 2): a Z with its middle leg on the 100 mil grid
    assert_eq!(
        s.objects[2].points,
        vec![
            Point::mil(200.0, 400.0),
            Point::mil(300.0, 400.0),
            Point::mil(300.0, 100.0),
            Point::mil(500.0, 100.0)
        ],
        "rubber band"
    );
    assert_eq!(
        s.objects[3].location,
        Point::mil(500.0, 100.0),
        "net label stays"
    );
    assert_eq!(s.objects[4].points[0], Point::mil(0.0, 900.0));
    assert!(
        s.objects[0].raw.is_none() && s.objects[2].raw.is_none(),
        "edited objects are touched"
    );
    assert!(
        s.objects[3].raw.is_some() && s.objects[4].raw.is_some(),
        "others keep their raw record"
    );
    assert!(e.is_dirty());
    assert_eq!(e.undo_label(), Some("Move"));
    assert!(e.undo());
    assert_eq!(
        e.sheet,
        sheet(),
        "ONE undo restores everything (incl. raw records)"
    );
    assert!(!e.is_dirty());
    assert!(e.redo());
    assert_eq!(e.sheet.objects[2].points[0], Point::mil(200.0, 400.0));
    // any-angle mode (option): only the attached vertex moves
    let mut e = SheetEditor::new(sheet());
    e.orthogonal_drag = false;
    e.drag_begin(&[SchId(0)], "Move");
    e.drag_to(Point::mil(0.0, 300.0));
    e.drag_end();
    assert_eq!(
        e.sheet.objects[2].points,
        vec![Point::mil(200.0, 400.0), Point::mil(500.0, 100.0)],
        "any-angle rubber band"
    );
}

#[test]
fn dragging_a_wire_end_object_and_cancel() {
    let mut e = SheetEditor::new(sheet());
    e.drag_begin(&[SchId(3)], "Move");
    e.drag_to(Point::mil(0.0, -100.0));
    assert_eq!(
        e.sheet.objects[2].points.last(),
        Some(&Point::mil(500.0, 0.0)),
        "wire follows the label"
    );
    assert!(e.sheet.objects[2]
        .points
        .windows(2)
        .all(|w| w[0].x == w[1].x || w[0].y == w[1].y));
    e.drag_cancel();
    assert_eq!(e.sheet, sheet());
    assert!(!e.can_undo());
    e.drag_begin(&[SchId(3)], "Move");
    e.drag_end();
    assert!(!e.can_undo(), "a click without movement records nothing");
}

#[test]
fn modify_add_save_state_and_redo_cut() {
    let mut e = SheetEditor::new(sheet());
    e.modify(SchId(3), "Edit Text", |o| o.text = "VCC".into());
    assert_eq!(e.sheet.objects[3].text, "VCC");
    e.mark_saved();
    assert!(!e.is_dirty());
    let id = e.add(
        SchObject::new(SchId(0), SchKind::Junction),
        "Place Junction",
    );
    assert_eq!(id, SchId(5));
    assert_eq!(e.sheet.objects.len(), 6);
    assert!(e.is_dirty());
    e.undo();
    assert_eq!(e.sheet.objects.len(), 5);
    assert!(!e.is_dirty(), "back at the saved state");
    e.undo();
    assert_eq!(e.sheet.objects[3].text, "");
    e.move_by(&[SchId(4)], Point::mil(100.0, 0.0), "Nudge"); // cuts the redo history incl. the saved state
    assert!(!e.can_redo());
    assert!(e.is_dirty());
    assert_eq!(e.sheet.objects[4].points[1], Point::mil(400.0, 900.0));
}

#[test]
fn delete_with_children_is_one_undo_step() {
    let mut e = SheetEditor::new(sheet());
    e.delete(&[SchId(0)], "Delete");
    assert!(
        e.sheet.get(SchId(0)).is_none() && e.sheet.get(SchId(1)).is_none(),
        "component + pin gone"
    );
    assert_eq!(e.sheet.live().count(), 3);
    assert!(e.sheet.get(SchId(2)).is_some(), "wires stay");
    e.undo();
    assert_eq!(e.sheet, sheet());
}

#[test]
fn copy_paste_remaps_owners_and_is_one_step() {
    let mut e = SheetEditor::new(sheet());
    let clip = e.copy(&[SchId(0)]);
    assert_eq!(clip.len(), 2, "component + pin");
    assert_eq!(clip[1].owner, Some(SchId(0)), "clipboard-relative owner");
    let tops = e.paste(&clip, Point::mil(0.0, 1000.0), "Paste");
    assert_eq!(tops, vec![SchId(5)]);
    assert_eq!(e.sheet.objects[6].owner, Some(SchId(5)));
    assert_eq!(e.sheet.objects[6].location, Point::mil(100.0, 1100.0));
    assert!(e.sheet.objects[5].raw.is_none());
    e.undo();
    assert_eq!(e.sheet, sheet());
}

#[test]
fn rotate90_turns_parts_and_pins_about_the_centre() {
    let mut e = SheetEditor::new(sheet());
    e.rotate90(&[SchId(0)], Point::mil(100.0, 100.0), "Rotate");
    assert_eq!(e.sheet.objects[0].orientation, 1);
    assert_eq!(e.sheet.objects[1].orientation, 1, "pin turns with the part");
    assert_eq!(
        e.sheet.objects[1].pin_end(),
        Point::mil(100.0, 200.0),
        "pin end now points up"
    );
    assert_eq!(
        e.sheet.objects[2].points[0],
        Point::mil(200.0, 100.0),
        "wires stay"
    );
    e.undo();
    assert_eq!(e.sheet, sheet());
}

#[test]
fn mirror_x_and_y_flip_children_and_undo() {
    let mut ed = SheetEditor::new(sheet());
    let c = Point::mil(100.0, 100.0);
    ed.mirror(&[SchId(0)], c, true, "Mirror X");
    let comp = ed.sheet.get(SchId(0)).unwrap().clone();
    let pin = ed.sheet.get(SchId(1)).unwrap().clone();
    assert!(comp.mirrored && comp.orientation == 0);
    assert_eq!(pin.location, Point::mil(100.0, 100.0));
    assert_eq!(pin.orientation, 2, "pin points left after mirror X");
    assert_eq!(ed.undo_label(), Some("Mirror X"));
    assert!(ed.undo());
    assert!(!ed.sheet.get(SchId(0)).unwrap().mirrored);
    assert_eq!(ed.sheet.get(SchId(1)).unwrap().orientation, 0);
    ed.mirror(&[SchId(0)], Point::mil(100.0, 0.0), false, "Mirror Y");
    let comp = ed.sheet.get(SchId(0)).unwrap();
    assert!(comp.mirrored && comp.orientation == 2, "Y = X + 180°");
    assert_eq!(comp.location, Point::mil(100.0, -100.0));
}

/// A line is drawn from its first to its second end: turned and mirrored it keeps its slant (Q-488).
#[test]
fn a_slanted_line_turns_and_mirrors_with_its_ends() {
    let mut line = SchObject::new(SchId(0), SchKind::Line);
    line.corner = Some(Point::mil(200.0, 100.0));
    let mut turned = line.clone();
    tr_edit::rotate_object_quarters(&mut turned, Point::ORIGIN, 1);
    assert_eq!(turned.location, Point::ORIGIN);
    assert_eq!(turned.corner, Some(Point::mil(-100.0, 200.0)));
    tr_edit::mirror_object(&mut line, Point::ORIGIN, true);
    assert_eq!(line.location, Point::ORIGIN);
    assert_eq!(line.corner, Some(Point::mil(-200.0, 100.0)));
}
