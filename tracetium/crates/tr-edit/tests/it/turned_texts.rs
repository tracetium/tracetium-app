//! Q-446, measured: turning a part that is already on a sheet puts its automatic Designator and Comment where placing
//! it turned would put them; moving it only moves them along.
use tr_edit::SheetEditor;
use tr_model::sch::{SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};

const PART: SchId = SchId(1);

/// The measured part at (4000, 4000) mil: body 400 x 200 mil below the origin, pins of 200 mil left and right.
fn sheet(file: &str) -> Sheet {
    let mut part = SchObject::new(PART, SchKind::Component);
    part.location = Point::mil(4000.0, 4000.0);
    let child = |id: u32, kind, x: f64, y: f64| {
        let mut o = SchObject::new(SchId(id), kind);
        o.owner = Some(PART);
        o.location = Point::mil(4000.0 + x, 4000.0 + y);
        o
    };
    let mut body = child(2, SchKind::Rectangle, 0.0, -200.0);
    body.corner = Some(Point::mil(4400.0, 4000.0));
    let mut left = child(3, SchKind::Pin, 0.0, -100.0);
    left.orientation = 2;
    left.pin_length = mil(200.0);
    let mut right = child(4, SchKind::Pin, 400.0, -100.0);
    right.pin_length = mil(200.0);
    let mut designator = child(5, SchKind::Designator, 0.0, 0.0);
    designator.text = "U1".into();
    let mut comment = child(6, SchKind::Parameter, 0.0, -300.0);
    comment.name = "Comment".into();
    comment.text = "KOM1".into();
    let header = SchObject::new(SchId(0), SchKind::Label);
    Sheet {
        file_name: file.into(),
        width: mil(10000.0),
        height: mil(10000.0),
        fonts: Vec::new(),
        snap_grid: 0,
        visible_grid: 0,
        area_color: 0,
        border: false,
        objects: vec![header, part, body, left, right, designator, comment],
        header: Default::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

/// Places of Designator and Comment, relative to the part, in mil.
fn texts(e: &SheetEditor) -> [Point; 2] {
    let o = Point::mil(4000.0, 4000.0);
    [5, 6].map(|i| {
        let t = &e.sheet.objects[i];
        assert_eq!((t.orientation, t.justification), (0, 0));
        t.location - o
    })
}

#[test]
fn a_part_on_the_sheet_takes_its_automatic_texts_along_when_it_is_turned() {
    let at = Point::mil(4000.0, 4000.0);
    let mut e = SheetEditor::new(sheet("Top.SchDoc"));
    let start = e.sheet.clone();
    // body (0, 0) - (200, 400), then (-400, 0) - (0, 200), then (-200, -400) - (0, 0), then the start again
    for (designator, comment) in [
        ((200.0, 300.0), (200.0, 200.0)),
        ((-400.0, 200.0), (-400.0, -100.0)),
        ((0.0, -100.0), (0.0, -200.0)),
        ((0.0, 0.0), (0.0, -300.0)),
    ] {
        e.rotate90(&[PART], at, "Rotate");
        let want = [designator, comment].map(|(x, y)| Point::mil(x, y));
        assert_eq!(texts(&e), want);
    }
    for _ in 0..4 {
        e.undo();
    }
    assert_eq!(e.sheet, start, "one undo step for each turn");
}

/// The place of a hidden Comment after a turn: 20 mil past the end of the left and of the top pin.
#[test]
fn a_hidden_comment_leaves_its_place_to_the_designator() {
    let mut s = sheet("Top.SchDoc");
    s.objects[6].hidden = true;
    let mut e = SheetEditor::new(s);
    e.rotate90(&[PART], Point::mil(4000.0, 4000.0), "Rotate");
    let want = [(200.0, 200.0), (0.0, 620.0)].map(|(x, y)| Point::mil(x, y));
    assert_eq!(texts(&e), want);
}

#[test]
fn a_moved_part_a_text_by_hand_and_another_format_are_left_alone() {
    let at = Point::mil(4000.0, 4000.0);
    let mut e = SheetEditor::new(sheet("Top.SchDoc"));
    e.move_by(&[PART], Point::mil(100.0, 0.0), "Move");
    let want = [(100.0, 0.0), (100.0, -300.0)].map(|(x, y)| Point::mil(x, y));
    assert_eq!(texts(&e), want);
    let mut s = sheet("Top.SchDoc");
    s.objects[5].props.set("NotAutoPosition", "T");
    let mut e = SheetEditor::new(s);
    e.rotate90(&[PART], at, "Rotate");
    assert_eq!(e.sheet.objects[5].orientation, 1);
    assert_eq!(e.sheet.objects[5].location, at);
    let mut e = SheetEditor::new(sheet("top.kicad_sch"));
    e.rotate90(&[PART], at, "Rotate");
    assert_eq!(e.sheet.objects[6].orientation, 1);
    assert_eq!(e.sheet.objects[6].location - at, Point::mil(300.0, 0.0));
}

/// Measured: dragging a text without its part changes its location alone. Moving the part keeps the text where it is
/// on the part, the next turn puts it to its automatic place.
#[test]
fn a_dragged_text_goes_back_to_its_automatic_place_when_the_part_is_turned() {
    let at = Point::mil(4000.0, 4000.0);
    for moved in [5usize, 6] {
        let mut e = SheetEditor::new(sheet("Top.SchDoc"));
        let start = e.sheet.clone();
        let from = start.objects[moved].location;
        e.move_by(&[SchId(moved as u32)], Point::mil(700.0, 50.0), "Move");
        let mut want = start.objects[moved].clone();
        want.location = from + Point::mil(700.0, 50.0);
        want.touch();
        assert_eq!(e.sheet.objects[moved], want, "the location alone");
        e.move_by(&[PART], Point::mil(100.0, 0.0), "Move");
        let place = e.sheet.objects[moved].location;
        assert_eq!(place, from + Point::mil(800.0, 50.0));
        e.undo();
        e.rotate90(&[PART], at, "Rotate");
        let want = [(200.0, 300.0), (200.0, 200.0)].map(|(x, y)| Point::mil(x, y));
        assert_eq!(texts(&e), want);
        e.undo();
        e.undo();
        assert_eq!(e.sheet, start);
    }
}

/// Measured: a designator whose automatic position is switched off has `OverrideNotAutoPosition=T`; it turns with the
/// part, (x, y) to (-y, x), and gets the next orientation each time.
#[test]
fn a_designator_with_its_automatic_position_off_turns_with_the_part() {
    let at = Point::mil(4000.0, 4000.0);
    let mut s = sheet("Top.SchDoc");
    s.objects[5].props.set("OverrideNotAutoPosition", "T");
    s.objects[5].location = at + Point::mil(50.0, 30.0);
    let mut e = SheetEditor::new(s);
    for (turns, x, y) in [(1, -30.0, 50.0), (2, -50.0, -30.0), (3, 30.0, -50.0)] {
        e.rotate90(&[PART], at, "Rotate");
        let d = &e.sheet.objects[5];
        assert_eq!((d.orientation, d.justification), (turns, 0));
        assert_eq!(d.location - at, Point::mil(x, y));
    }
}
