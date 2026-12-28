//! Space, Shift+Space, X and Y on a finished sheet symbol: the box turns, every entry goes to the side and distance
//! measured in the reference tool, and the designator and the file name return to their default places.
use tr_edit::{sheet_entry_point, SheetEditor};
use tr_model::sch::{Props, SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};

const W: f64 = 1200.0;
const H: f64 = 700.0;

fn empty_sheet() -> Sheet {
    Sheet {
        file_name: "a.SchDoc".into(),
        width: mil(11000.0),
        height: mil(8500.0),
        fonts: Vec::new(),
        snap_grid: mil(100.0),
        visible_grid: mil(100.0),
        area_color: 0,
        border: true,
        objects: Vec::new(),
        header: Props::default(),
        raw_header: None,
        additional: Vec::new(),
    }
}

fn child(sheet: &Sheet, kind: SchKind, text: &str, x: f64, y: f64) -> SchObject {
    let mut o = SchObject::new(SchId(sheet.objects.len() as u32), kind);
    o.owner = Some(SchId(0));
    o.location = Point::mil(x, y);
    o.text = text.into();
    o
}

/// A symbol of 1200 × 700 mil at (1000, 5000) with one entry per side at (side, distance) and both texts moved away.
fn editor(entries: [(i32, f64); 4]) -> SheetEditor {
    let mut sheet = empty_sheet();
    let mut s = SchObject::new(SchId(0), SchKind::SheetSymbol);
    s.location = Point::mil(1000.0, 5000.0);
    s.corner = Some(Point::mil(1000.0 + W, 5000.0 - H));
    sheet.objects.push(s);
    for (side, d) in entries {
        let mut e = child(&sheet, SchKind::SheetEntry, "", 0.0, 0.0);
        e.style = side;
        e.radius = mil(d);
        e.props.set("IOType", side.to_string());
        sheet.objects.push(e);
    }
    let name = child(&sheet, SchKind::SheetName, "BLK1", 1700.0, 5400.0);
    sheet.objects.push(name);
    let file = child(&sheet, SchKind::SheetFileName, "Blk.SchDoc", 300.0, 4000.0);
    sheet.objects.push(file);
    SheetEditor::new(sheet)
}

fn sides(ed: &SheetEditor) -> Vec<(i32, i64)> {
    ed.sheet.objects[1..5]
        .iter()
        .map(|o| (o.style, o.radius / mil(1.0)))
        .collect()
}

/// Left, right, top, bottom at 200, 300, 400 and 500 mil.
const START: [(i32, f64); 4] = [(0, 200.0), (1, 300.0), (2, 400.0), (3, 500.0)];

type Do = fn(&mut SheetEditor);
/// The key, what it does, and where the entries of [`START`] go.
type Key = (&'static str, Do, [(i32, i64); 4]);
const KEYS: [Key; 4] = [
    (
        "Space",
        |e| e.rotate90(&[SchId(0)], Point::mil(1600.0, 4600.0), "Rotate"),
        // W − d = 800 and 700
        [(3, 200), (2, 300), (0, 800), (1, 700)],
    ),
    (
        "Shift+Space",
        |e| e.rotate90_cw(&[SchId(0)], Point::mil(1600.0, 4600.0), "Rotate"),
        // H − d = 500 and 400
        [(2, 500), (3, 400), (1, 400), (0, 500)],
    ),
    (
        "X",
        |e| e.mirror(&[SchId(0)], Point::mil(1600.0, 4600.0), true, "Mirror X"),
        [(1, 200), (0, 300), (2, 800), (3, 700)],
    ),
    (
        "Y",
        |e| e.mirror(&[SchId(0)], Point::mil(1600.0, 4600.0), false, "Mirror Y"),
        [(0, 500), (1, 400), (3, 400), (2, 500)],
    ),
];

#[test]
fn entries_go_to_the_measured_side_and_distance() {
    for (key, act, want) in KEYS {
        let mut ed = editor(START);
        let before = ed.sheet.objects.clone();
        act(&mut ed);
        assert_eq!(sides(&ed), want, "{key}");
        for (a, b) in ed.sheet.objects[1..5].iter().zip(&before[1..5]) {
            assert_eq!(a.props.get("IOType"), b.props.get("IOType"), "{key}");
        }
        ed.undo();
        assert_eq!(ed.sheet.objects, before, "{key}: one undo step");
    }
}

/// The hot spots of the entries are the old ones turned about the same point (computed here on its own).
#[test]
fn every_entry_stays_at_its_place_on_the_turned_box() {
    let c = Point::mil(1600.0, 4600.0);
    type Map = fn(Point) -> Point;
    let maps: [Map; 4] = [
        |p| Point::new(-p.y, p.x),
        |p| Point::new(p.y, -p.x),
        |p| Point::new(-p.x, p.y),
        |p| Point::new(p.x, -p.y),
    ];
    for ((key, act, _), map) in KEYS.into_iter().zip(maps) {
        let mut ed = editor(START);
        let spots = |ed: &SheetEditor| -> Vec<Point> {
            ed.sheet.objects[1..5]
                .iter()
                .map(|e| sheet_entry_point(&ed.sheet, e).unwrap())
                .collect()
        };
        let want: Vec<Point> = spots(&ed).into_iter().map(|p| map(p - c) + c).collect();
        act(&mut ed);
        assert_eq!(spots(&ed), want, "{key}");
    }
}

/// The file name stands on the upper left corner, the designator above it by the height of the file name's font –
/// the designator's own font does not count.
#[test]
fn the_anchor_stays_the_upper_left_corner_and_both_texts_return_to_it() {
    for (key, act, _) in KEYS {
        for (size, up) in [(8, 80.0), (10, 100.0), (17, 170.0), (20, 200.0)] {
            let mut ed = editor(START);
            let font = |size: u16| SchFont {
                name: "Arial".into(),
                size,
                bold: false,
                italic: false,
                underline: false,
                rotation: 0,
            };
            ed.sheet.fonts = vec![font(36), font(size)];
            ed.sheet.objects[5].font_id = 1;
            ed.sheet.objects[6].font_id = 2;
            act(&mut ed);
            let s = &ed.sheet.objects[0];
            let box_ = s.corner.unwrap() - s.location;
            let want = if key.ends_with("Space") {
                Point::mil(H, -W)
            } else {
                Point::mil(W, -H)
            };
            assert_eq!(box_, want, "{key}");
            let designator = s.location + Point::mil(0.0, up);
            assert_eq!(ed.sheet.objects[5].location, designator, "{key} {size}");
            assert_eq!(ed.sheet.objects[6].location, s.location, "{key} {size}");
        }
    }
}

/// A plain move keeps the offset of both texts.
#[test]
fn a_move_keeps_the_offset_of_the_texts() {
    let mut ed = editor(START);
    ed.move_by(&[SchId(0)], Point::mil(300.0, -200.0), "Move");
    assert_eq!(ed.sheet.objects[5].location, Point::mil(2000.0, 5200.0));
    assert_eq!(ed.sheet.objects[6].location, Point::mil(600.0, 3800.0));
}

/// The name and the file of a KiCad sheet are named fields above and below it: they keep their distance from there.
#[test]
fn the_fields_of_a_kicad_sheet_keep_their_distance() {
    let mut ed = editor(START);
    let set = |ed: &mut SheetEditor, i: usize, name: &str, y: f64| {
        ed.sheet.objects[i].name = name.into();
        ed.sheet.objects[i].location = Point::mil(1000.0, y);
    };
    set(&mut ed, 5, "Sheetname", 5030.0);
    set(&mut ed, 6, "Sheetfile", 5000.0 - H - 20.0);
    ed.rotate90(&[SchId(0)], Point::mil(1600.0, 4600.0), "Rotate");
    let (a, c) = {
        let s = &ed.sheet.objects[0];
        (s.location, s.corner.unwrap())
    };
    assert_eq!(ed.sheet.objects[5].location, a + Point::mil(0.0, 30.0));
    assert_eq!(
        ed.sheet.objects[6].location,
        Point::new(a.x, c.y) - Point::mil(0.0, 20.0)
    );
}

/// An entry without its symbol does not turn and makes no undo step; an entry that a damaged file puts past the end
/// of its side stays on the symbol.
#[test]
fn a_lone_entry_stays_and_a_damaged_distance_is_bounded() {
    let mut ed = editor([(0, 200.0), (1, 9000.0), (2, 9000.0), (3, 500.0)]);
    let before = ed.sheet.objects.clone();
    ed.rotate90(&[SchId(1)], Point::mil(0.0, 0.0), "Rotate");
    assert_eq!(ed.sheet.objects, before);
    assert!(!ed.can_undo());
    ed.mirror(&[SchId(0)], Point::mil(0.0, 0.0), true, "Mirror X");
    assert_eq!(sides(&ed)[2], (2, 0));
}
