//! Q-466: the texts of a part with automatic position after a turn or mirror on the sheet, against 97 measured parts
//! (`auto_texts.txt`), and the parts the rule leaves alone.
use tr_edit::{mirror_object, rotate_object_quarters, SheetEditor};
use tr_model::sch::Props;
use tr_model::sch::{SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};

struct Part {
    name: String,
    mirrored: bool,
    /// The component with its children as measured, the texts away from their places.
    objects: Vec<SchObject>,
    /// Wanted place of every text with automatic position.
    want: Vec<(SchId, String, Point)>,
}

fn measured_parts() -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    for line in include_str!("auto_texts.txt").lines() {
        let mut w = line.split_whitespace();
        let kind = w.next().unwrap();
        if kind == "#" {
            continue;
        }
        let first = w.next().unwrap();
        if kind == "C" {
            let mut c = SchObject::new(SchId(0), SchKind::Component);
            c.orientation = w.next().unwrap().parse().unwrap();
            c.mirrored = w.next() == Some("M");
            c.current_part = 1;
            c.part_count = 2;
            parts.push(Part {
                name: first.into(),
                mirrored: c.mirrored,
                objects: vec![c],
                want: Vec::new(),
            });
            continue;
        }
        let part = parts.last_mut().unwrap();
        let fields: Vec<&str> = w.next().unwrap_or(first).split(',').collect();
        let n: Vec<f64> = fields.iter().map_while(|f| f.parse().ok()).collect();
        let id = SchId(part.objects.len() as u32);
        let mut o = SchObject::new(
            id,
            match (kind, first) {
                ("B", _) => SchKind::Rectangle,
                ("L", _) => SchKind::Line,
                ("A", _) => SchKind::Ellipse,
                ("P", _) => SchKind::Pin,
                ("t", "Designator") => SchKind::Designator,
                _ => SchKind::Parameter,
            },
        );
        o.owner = Some(SchId(0));
        o.location = Point::mil(n[0], n[1]);
        o.hidden = fields.contains(&"H");
        match kind {
            "B" | "L" => {
                o.corner = Some(Point::mil(n[2], n[3]));
                o.line_width = u8::from(kind == "L");
            }
            "A" => (o.radius, o.radius2) = (mil(n[2]), mil(n[2])),
            "P" => (o.pin_length, o.orientation) = (mil(n[2]), n[3] as u8),
            _ => {
                o.name = first.into();
                o.font_id = [10.0, 16.0, 24.0].iter().position(|s| *s == n[2]).unwrap() as u16 + 1;
                if fields.contains(&"N") {
                    o.props.set("NotAutoPosition", "T");
                } else {
                    part.want.push((id, first.into(), o.location));
                    o.location = Point::mil(-37.0, 53.0);
                }
            }
        }
        part.objects.push(o);
    }
    parts
}

fn editor(objects: Vec<SchObject>) -> SheetEditor {
    let font = |size| SchFont {
        name: "Times New Roman".into(),
        size,
        bold: false,
        italic: false,
        underline: false,
        rotation: 0,
    };
    let mut header = Props::default();
    header.set("HEADER", "schematic");
    SheetEditor::new(Sheet {
        file_name: "a.SchDoc".into(),
        width: mil(11000.0),
        height: mil(8500.0),
        fonts: vec![font(10), font(16), font(24)],
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: true,
        objects,
        header,
        raw_header: None,
        additional: Vec::new(),
    })
}

const O: Point = Point { x: 0, y: 0 };

fn part(name: &str) -> Part {
    measured_parts()
        .into_iter()
        .find(|p| p.name == name)
        .unwrap()
}

fn check(e: &SheetEditor, p: &Part, how: &str, bad: &mut Vec<String>) {
    for (id, text, at) in &p.want {
        let o = e.sheet.get(*id).unwrap();
        if (o.location, o.orientation, o.justification) != (*at, 0, 0) {
            bad.push(format!(
                "{} {how} {text}: {:?}, measured {at:?}",
                p.name, o.location
            ));
        }
    }
}

#[test]
fn texts_stand_where_they_were_measured_after_every_turn_and_mirror() {
    let parts = measured_parts();
    assert_eq!(parts.len(), 97);
    let mut bad = Vec::new();
    for p in &parts {
        // back by the turn (or mirror) first, so the editor's own step ends in the measured state
        for turns in 1..4u8 {
            let mut objects = p.objects.clone();
            for o in &mut objects {
                rotate_object_quarters(o, O, 4 - turns);
            }
            let mut e = editor(objects);
            e.rotate_quarters(&[SchId(0)], O, turns, "Rotate");
            check(&e, p, &format!("turned {turns}"), &mut bad);
        }
        for horizontal in [true, false] {
            let mut objects = p.objects.clone();
            for o in &mut objects {
                mirror_object(o, O, horizontal);
            }
            let mut e = editor(objects);
            e.mirror(&[SchId(0)], O, horizontal, "Mirror");
            check(&e, p, &format!("mirrored {horizontal}"), &mut bad);
        }
    }
    assert!(bad.is_empty(), "{} wrong:\n{}", bad.len(), bad.join("\n"));
    assert!(parts.iter().any(|p| p.mirrored));
}

#[test]
fn a_turn_with_its_texts_is_one_undo_step() {
    let p = part("M1-A5");
    let mut e = editor(p.objects.clone());
    let before = e.sheet.objects.clone();
    e.rotate90(&[SchId(0)], O, "Rotate");
    let after = e.sheet.objects.clone();
    assert_ne!(before, after);
    assert!(e.undo());
    assert_eq!(e.sheet.objects, before);
    assert!(!e.can_undo());
    assert!(e.redo());
    assert_eq!(e.sheet.objects, after);
}

/// Without a Comment in the rows a lone designator takes the Comment's place (measured with the Comment hidden and with
/// it placed by hand).
#[test]
fn a_lone_designator_takes_the_place_of_the_comment() {
    for by_hand in [false, true] {
        let mut objects = part("M4-A0").objects;
        let c = objects.iter_mut().find(|o| o.name == "Comment").unwrap();
        if by_hand {
            c.props.set("NotAutoPosition", "T");
        } else {
            c.hidden = true;
        }
        let mut e = editor(objects);
        e.rotate_quarters(&[SchId(0)], O, 2, "Rotate");
        let d = e.sheet.of_kind(SchKind::Designator).next().unwrap();
        // body (-400, 0) – (0, 200), pins left and right
        assert_eq!(d.location, Point::mil(-400.0, -100.0), "by hand {by_hand}");
    }
}

/// A designator says "placed by hand" with its own key; it turns with the part, also upside down (measured).
#[test]
fn a_designator_placed_by_hand_turns_with_its_part() {
    let mut objects = part("M4-A0").objects;
    let d = objects
        .iter_mut()
        .find(|o| o.kind == SchKind::Designator)
        .unwrap();
    d.props.set("OverrideNotAutoPosition", "T");
    d.location = Point::mil(100.0, 50.0);
    let mut e = editor(objects);
    e.rotate90(&[SchId(0)], O, "Rotate");
    let d = |e: &SheetEditor| {
        let d = e.sheet.of_kind(SchKind::Designator).next().unwrap();
        (d.location, d.orientation, d.justification)
    };
    assert_eq!(d(&e), (Point::mil(-50.0, 100.0), 1, 0));
    e.rotate90(&[SchId(0)], O, "Rotate");
    assert_eq!(d(&e), (Point::mil(-100.0, -50.0), 2, 0));
}

/// Not measured, so the texts only turn with the part as before: a part without a body, one with a
/// label outside the body; and a sheet of another format.
#[test]
fn parts_that_were_not_measured_keep_turning_their_texts() {
    let turned = |objects: Vec<SchObject>, header: bool| {
        let mut e = editor(objects);
        if !header {
            e.sheet.header = Props::default();
        }
        e.rotate90(&[SchId(0)], O, "Rotate");
        let d = e.sheet.of_kind(SchKind::Designator).next().unwrap();
        (d.location, d.orientation)
    };
    let base = part("M4-A0").objects;
    let only_turned = (Point::mil(-53.0, -37.0), 1);
    assert_ne!(turned(base.clone(), true), only_turned);
    assert_eq!(turned(base.clone(), false), only_turned);
    let mut bare = base.clone();
    bare[1].kind = SchKind::Label;
    assert_eq!(turned(bare, true), only_turned);
    let mut labelled = base.clone();
    let mut label = SchObject::new(SchId(base.len() as u32), SchKind::Label);
    label.owner = Some(SchId(0));
    label.location = Point::mil(-300.0, 500.0);
    labelled.push(label);
    assert_eq!(turned(labelled, true), only_turned);
}

/// Turning the text alone is the user's own step: nothing is placed anew.
#[test]
fn turning_a_text_alone_places_nothing() {
    let objects = part("M4-A0").objects;
    let d = objects
        .iter()
        .find(|o| o.kind == SchKind::Designator)
        .unwrap()
        .clone();
    let mut e = editor(objects);
    e.rotate90(&[d.id], d.location, "Rotate");
    let now = e.sheet.get(d.id).unwrap();
    assert_eq!((now.location, now.orientation), (d.location, 1));
}

/// Measured: of a component of several parts only the shown one counts, with its body and its pins; a pin that all
/// parts share takes its side, but does not count towards the two pins that put the `Value` second.
#[test]
fn of_several_parts_the_shown_one_decides() {
    // part 1: body 400 x 200 below the origin, pins left and right; part 2: larger, with pins up and down
    let component = |own_right: bool, shown: i32| {
        let mut objects = part("M4-A1").objects;
        objects[0].part_count = 3;
        objects[0].current_part = shown;
        for o in &mut objects[1..4] {
            o.owner_part = 1;
        }
        objects[3].owner_part = i32::from(own_right);
        for (kind, x, y, direction) in [
            (SchKind::Rectangle, 0.0, -600.0, 0),
            (SchKind::Pin, 300.0, 0.0, 1),
            (SchKind::Pin, 300.0, -600.0, 3),
            (SchKind::Pin, 400.0, -600.0, 3),
        ] {
            let mut o = SchObject::new(SchId(objects.len() as u32), kind);
            o.owner = Some(SchId(0));
            o.owner_part = 2;
            o.location = Point::mil(x, y);
            o.corner = (kind == SchKind::Rectangle).then_some(Point::mil(600.0, 0.0));
            o.pin_length = mil(100.0);
            o.orientation = direction;
            objects.push(o);
        }
        for o in &mut objects {
            rotate_object_quarters(o, O, 3);
        }
        let mut e = editor(objects);
        e.rotate90(&[SchId(0)], O, "Rotate");
        ["Designator", "Value", "Comment"].map(|n| {
            let o = e.sheet.live().find(|o| o.name == n).unwrap();
            o.location
        })
    };
    let p = Point::mil;
    assert_eq!(
        component(true, 1),
        [p(0.0, 0.0), p(0.0, -300.0), p(0.0, -400.0)]
    );
    assert_eq!(
        component(false, 1),
        [p(0.0, 0.0), p(0.0, -400.0), p(0.0, -300.0)]
    );
    assert_eq!(
        component(true, 2),
        [p(600.0, -100.0), p(600.0, -300.0), p(600.0, -200.0)]
    );
}
