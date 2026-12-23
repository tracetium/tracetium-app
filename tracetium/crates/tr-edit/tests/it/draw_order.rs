//! QUEUE Q-025: drawing order – `SheetEditor::move_to_front` (Edit › Move › Bring To Front / Send To Back).
use tr_edit::SheetEditor;
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};

fn obj(id: u32, kind: SchKind, at: Point) -> SchObject {
    let mut o = SchObject::new(SchId(id), kind);
    o.location = at;
    o.props.set("RECORD", kind.record().to_string());
    o.props.set("UniqueID", format!("U{id}"));
    o
}

/// 0 sheet header, 1 rectangle, 2 component with 3 its pin and 4 its designator, 5 text, 6 rectangle.
fn sheet() -> Sheet {
    let mut objects = vec![obj(0, SchKind::Sheet, Point::ORIGIN)];
    objects.push(obj(1, SchKind::Rectangle, Point::mil(100.0, 100.0)));
    objects.push(obj(2, SchKind::Component, Point::mil(200.0, 200.0)));
    let mut pin = obj(3, SchKind::Pin, Point::mil(200.0, 200.0));
    pin.owner = Some(SchId(2));
    objects.push(pin);
    let mut des = obj(4, SchKind::Designator, Point::mil(200.0, 300.0));
    des.owner = Some(SchId(2));
    des.text = "U1".into();
    objects.push(des);
    objects.push(obj(5, SchKind::Label, Point::mil(300.0, 300.0)));
    objects.push(obj(6, SchKind::Rectangle, Point::mil(150.0, 150.0)));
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

fn live_order(e: &SheetEditor) -> Vec<String> {
    e.sheet
        .objects
        .iter()
        .filter(|o| !o.deleted)
        .map(|o| o.props.get("UniqueID").unwrap_or("").to_string())
        .collect()
}

#[test]
fn bring_to_front_moves_the_object_with_its_children_to_the_end_in_one_undo_step() {
    let mut e = SheetEditor::new(sheet());
    e.auto_junctions = false;
    let before = live_order(&e);
    let moved = e.move_to_front(&[SchId(2)], "Bring To Front");
    assert_eq!(moved, vec![(SchId(2), SchId(7))]);
    assert_eq!(
        live_order(&e),
        ["U0", "U1", "U5", "U6", "U2", "U3", "U4"],
        "component + pin + designator drawn last, UniqueIDs kept"
    );
    // the children point at the new component record
    assert_eq!(e.sheet.objects[8].owner, Some(SchId(7)));
    assert_eq!(e.sheet.objects[9].owner, Some(SchId(7)));
    assert_eq!(e.sheet.objects[9].text, "U1");
    assert!(e.is_dirty());
    assert_eq!(e.undo_label(), Some("Bring To Front"));
    assert!(e.undo());
    assert_eq!(live_order(&e), before);
    assert_eq!(e.sheet.objects.len(), 7, "the copies are gone after undo");
    assert!(e.redo());
    assert_eq!(live_order(&e), ["U0", "U1", "U5", "U6", "U2", "U3", "U4"]);
}

#[test]
fn several_objects_keep_their_relative_order_children_and_header_are_ignored() {
    let mut e = SheetEditor::new(sheet());
    e.auto_junctions = false;
    // send-to-back of 6 = the objects below it that overlap it come to the front in their order
    let moved = e.move_to_front(&[SchId(5), SchId(1), SchId(3), SchId(0)], "Send To Back");
    assert_eq!(moved, vec![(SchId(1), SchId(7)), (SchId(5), SchId(8))]);
    assert_eq!(live_order(&e), ["U0", "U2", "U3", "U4", "U6", "U1", "U5"]);
    assert!(e.move_to_front(&[], "x").is_empty());
    assert!(
        e.move_to_front(&[SchId(1)], "x").is_empty(),
        "a tombstone is not moved"
    );
}

#[test]
fn saved_file_keeps_the_new_order_and_owner_indices() {
    // the sample project's Child.SchDoc: 1 = part R1 with 6 children (rectangle, 2 pins, designator, comment, the
    // implementation list) and the footprint model owned by that list (Q-044) – 8 records move together
    let dir = std::env::temp_dir().join(format!("tr-edit-draw-order-{}", std::process::id()));
    tr_io_refeda::sample::write_sample_project(&dir).unwrap();
    let sheet = tr_io_refeda::schdoc::read_schdoc(&dir.join("Child.SchDoc")).unwrap();
    let n = sheet.objects.len();
    let mut e = SheetEditor::new(sheet);
    let moved = e.move_to_front(&[SchId(1)], "Bring To Front");
    assert_eq!(moved, vec![(SchId(1), SchId(n as u32))]);
    let bytes = tr_io_refeda::schdoc::write_file_header(&e.sheet);
    let back = tr_io_refeda::schdoc::parse_file_header("Child.SchDoc", &bytes).unwrap();
    assert_eq!(back.objects.len(), n, "same record count");
    let part = n - 8;
    assert_eq!(back.objects[part].kind, SchKind::Component);
    assert_eq!(back.objects[part].props.get("UniqueID"), Some("ABCDEFGH"));
    for k in part + 1..n - 1 {
        assert_eq!(back.objects[k].owner, Some(SchId(part as u32)), "child {k}");
    }
    assert_eq!(back.objects[part + 4].text, "R1");
    // the model follows its list: the list is the part's last child, the model is owned by the list
    assert_eq!(
        back.objects[n - 1].owner,
        Some(SchId(n as u32 - 2)),
        "footprint model"
    );
    assert_eq!(back.objects[n - 1].props.get("ModelName"), Some("R0603"));
    // the directive's parameter moved up with its owner (one record earlier now)
    let dir_idx = back
        .objects
        .iter()
        .position(|o| o.kind == SchKind::ParameterSet)
        .unwrap();
    assert_eq!(back.objects[dir_idx + 1].owner, Some(SchId(dir_idx as u32)));
}

#[test]
fn move_to_end_in_order_keeps_the_given_order() {
    // QUEUE Q-097: Bring To Front Of / Send To Back Of append in the caller's order (not record order)
    let mut e = SheetEditor::new(sheet());
    e.auto_junctions = false;
    let moved = e.move_to_end_in_order(
        &[SchId(6), SchId(2), SchId(6), SchId(4), SchId(0)],
        "Send To Back Of",
    );
    assert_eq!(moved, vec![(SchId(6), SchId(7)), (SchId(2), SchId(8))]);
    assert_eq!(live_order(&e), ["U0", "U1", "U5", "U6", "U2", "U3", "U4"]);
    assert_eq!(
        e.sheet.objects[9].owner,
        Some(SchId(8)),
        "pin follows the part"
    );
    assert_eq!(e.undo_label(), Some("Send To Back Of"));
    assert!(e.undo());
    assert_eq!(e.sheet.objects.len(), 7);
}
