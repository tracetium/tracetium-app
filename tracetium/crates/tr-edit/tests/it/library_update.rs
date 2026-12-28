//! Tools › Update From Libraries (Q-492): a placed part against its library component, on a sheet and a library made
//! here from records.
use tr_edit::libupdate::{compare, take, Difference, What};
use tr_edit::SheetEditor;
use tr_io_refeda::schdoc::{object_from_props, parse_file_header};
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::Point;

fn props(r: &str) -> Props {
    let pair = |f: &str| {
        f.split_once('=')
            .map(|(k, v)| (k.to_string(), v.to_string()))
    };
    Props(r.split('|').filter_map(pair).collect())
}

fn objects(records: &[&str]) -> Vec<SchObject> {
    let one = |(i, r): (usize, &&str)| object_from_props(i as u32, props(r));
    records.iter().enumerate().map(one).collect()
}

fn at(x: i64, y: i64) -> Point {
    Point::new(x * 25_400_000, y * 25_400_000)
}

/// A gate with two parts: every part a box, a line that is not symmetric, an ellipse, an arc and two pins; a parameter,
/// a Comment that is not set, a footprint with a pin map.
const LIB: [&str; 19] = [
    "|RECORD=1|LibReference=DUAL|ComponentDescription=Two-part gate|PartCount=3|DisplayModeCount=1|CurrentPartId=1",
    "|RECORD=2|OwnerIndex=0|OwnerPartId=1|Location.X=-10|Location.Y=5|PinLength=10|PinConglomerate=58|Name=IN|Designator=1|Electrical=0",
    "|RECORD=2|OwnerIndex=0|OwnerPartId=1|Location.X=10|PinLength=10|PinConglomerate=56|Name=OUT|Designator=2|Electrical=2",
    "|RECORD=2|OwnerIndex=0|OwnerPartId=2|Location.X=-10|Location.Y=5|PinLength=10|PinConglomerate=58|Name=IN|Designator=3|Electrical=0",
    "|RECORD=2|OwnerIndex=0|OwnerPartId=2|Location.X=10|PinLength=10|PinConglomerate=56|Name=OUT|Designator=4|Electrical=2",
    "|RECORD=14|OwnerIndex=0|OwnerPartId=1|Location.X=-10|Location.Y=-6|Corner.X=10|Corner.Y=9|Color=128|AreaColor=11599871|IsSolid=T",
    "|RECORD=14|OwnerIndex=0|OwnerPartId=2|Location.X=-10|Location.Y=-6|Corner.X=10|Corner.Y=9|Color=128|AreaColor=11599871|IsSolid=T",
    "|RECORD=13|OwnerIndex=0|OwnerPartId=1|Location.X=-10|Location.Y=9|Corner.X=3|Corner.Y=-6|Color=128",
    "|RECORD=8|OwnerIndex=0|OwnerPartId=1|Location.X=2|Location.Y=3|Radius=4|SecondaryRadius=2|Color=128",
    "|RECORD=12|OwnerIndex=0|OwnerPartId=1|Location.X=1|Location.Y=1|Radius=3|StartAngle=10.000|EndAngle=120.000|Color=128",
    "|RECORD=6|OwnerIndex=0|OwnerPartId=2|LocationCount=3|X1=0|Y1=0|X2=5|Y2=1|X3=5|Y3=7|Color=128",
    "|RECORD=34|OwnerIndex=0|OwnerPartId=-1|Location.X=-10|Location.Y=12|Text=U?|Name=Designator",
    "|RECORD=41|OwnerIndex=0|OwnerPartId=-1|Location.X=-10|Location.Y=-15|Text=*|Name=Comment",
    "|RECORD=41|OwnerIndex=0|OwnerPartId=-1|Location.X=-10|Location.Y=-25|Text=5 ns|Name=Delay|IsHidden=T",
    "|RECORD=44|OwnerIndex=0",
    "|RECORD=45|OwnerIndex=14|ModelName=SOIC8|ModelType=PCBLIB|ModelDatafileEntity0=Gates.PcbLib|IsCurrent=T",
    "|RECORD=46|OwnerIndex=15",
    "|RECORD=47|OwnerIndex=16|DesIntf=1|DesImpCount=1|DesImp0=7",
    "|RECORD=45|OwnerIndex=14|ModelName=gate|ModelType=SIM|IsCurrent=T",
];

fn lib() -> Vec<SchObject> {
    let mut v = objects(&LIB);
    v[0].owner = None;
    v
}

fn empty_sheet() -> Sheet {
    let rec = |s: &str| {
        let mut b = ((s.len() + 1) as u32).to_le_bytes().to_vec();
        b.extend(s.as_bytes());
        b.push(0);
        b
    };
    let mut data =
        rec("|HEADER=Protel for Windows - Schematic Capture Binary File Version 5.0|Weight=1");
    data.extend(rec(
        "|RECORD=31|SheetStyle=4|FontIdCount=1|Size1=10|FontName1=Times New Roman",
    ));
    parse_file_header("Gates.SchDoc", &data).unwrap()
}

/// A sheet with the library component as part `n` of U1 at (300, 200) with a unique ID of its own.
fn placed(n: i32) -> (SheetEditor, SchId) {
    let mut ed = SheetEditor::new(empty_sheet());
    let mut clip = lib();
    clip[0].current_part = n;
    clip[0].props.set("UniqueID", "GATEUNIQ");
    clip[11].text = "U1".into();
    clip[12].text = "DUAL".into();
    let id = ed.paste(&clip, at(300, 200), "Place Part")[0];
    (ed, id)
}

fn differences(ed: &SheetEditor, id: SchId, lib: &[SchObject]) -> Vec<Difference> {
    compare(&ed.sheet, id, lib).unwrap()
}

fn update_all(ed: &mut SheetEditor, id: SchId, lib: &[SchObject]) -> usize {
    let what: Vec<What> = differences(ed, id, lib)
        .into_iter()
        .map(|d| d.what)
        .collect();
    let n = what.len();
    let c = take(&ed.sheet, &[(id, lib, what)]);
    ed.change_and_add(c.changed, c.added, "Update From Libraries");
    n
}

fn child<'a>(ed: &'a SheetEditor, id: SchId, kind: SchKind, text: &str) -> &'a SchObject {
    let hit = |o: &&SchObject| o.kind == kind && (o.text == text || o.name == text);
    ed.sheet.children(id).find(hit).unwrap()
}

/// The changed library: the box wider, pin 1 further out with another name, pin 2 gone, pin 5 new, a new value and a
/// new parameter, another footprint, a new description.
fn changed_lib() -> Vec<SchObject> {
    let mut r = LIB.to_vec();
    r[0] = "|RECORD=1|LibReference=DUAL|ComponentDescription=Fast gate|PartCount=3|DisplayModeCount=1|CurrentPartId=1";
    r[1] = "|RECORD=2|OwnerIndex=0|OwnerPartId=1|Location.X=-20|Location.Y=5|PinLength=10|PinConglomerate=58|Name=A|Designator=1|Electrical=0";
    r[2] = "|RECORD=2|OwnerIndex=0|OwnerPartId=1|Location.X=20|PinLength=10|PinConglomerate=56|Name=Y|Designator=5|Electrical=2";
    r[5] = "|RECORD=14|OwnerIndex=0|OwnerPartId=1|Location.X=-20|Location.Y=-6|Corner.X=20|Corner.Y=9|Color=128|AreaColor=11599871|IsSolid=T";
    r[13] = "|RECORD=41|OwnerIndex=0|OwnerPartId=-1|Location.X=-10|Location.Y=-25|Text=2 ns|Name=Delay|IsHidden=T";
    r[15] = "|RECORD=45|OwnerIndex=14|ModelName=SOIC14|ModelType=PCBLIB|ModelDatafileEntity0=Gates.PcbLib|IsCurrent=T";
    r.push("|RECORD=41|OwnerIndex=0|OwnerPartId=-1|Location.X=-10|Location.Y=-35|Text=125 C|Name=Limit|IsHidden=T");
    let mut v = objects(&r);
    v[0].owner = None;
    v
}

fn whats(v: &[Difference]) -> Vec<What> {
    v.iter().map(|d| d.what.clone()).collect()
}

#[test]
fn an_unchanged_part_has_no_difference_in_any_position() {
    for part in [1, 2] {
        for turns in 0..4 {
            for flip in ["", "x", "y"] {
                let (mut ed, id) = placed(part);
                ed.rotate_quarters(&[id], at(300, 200), turns, "Rotate");
                if !flip.is_empty() {
                    ed.mirror(&[id], at(300, 200), flip == "x", "Mirror");
                }
                // the general turn takes a line as a box; put the two ends where they belong
                let line = lay_line(turns, flip);
                let l = child(&ed, id, SchKind::Line, "").id;
                ed.modify(l, "Line", |o| {
                    (o.location, o.corner) = (line.0, Some(line.1))
                });
                let e = child(&ed, id, SchKind::Ellipse, "").id;
                if turns % 2 == 1 {
                    ed.modify(e, "Ellipse", |o| {
                        std::mem::swap(&mut o.radius, &mut o.radius2)
                    });
                }
                let d = differences(&ed, id, &lib());
                assert!(
                    d.is_empty(),
                    "part {part}, {turns} turns, mirror {flip:?}: {d:?}"
                );
            }
        }
    }
}

/// The ends of the library's line on the sheet, worked out on their own.
fn lay_line(turns: u8, flip: &str) -> (Point, Point) {
    let one = |mut x: i64, mut y: i64| {
        for _ in 0..turns {
            (x, y) = (-y, x);
        }
        match flip {
            "x" => x = -x,
            "y" => y = -y,
            _ => {}
        }
        at(300 + x, 200 + y)
    };
    (one(-10, 9), one(3, -6))
}

#[test]
fn a_part_mirrored_before_its_turn_has_no_pin_difference() {
    let (mut ed, id) = placed(1);
    ed.mirror(&[id], at(300, 200), true, "Mirror");
    ed.rotate_quarters(&[id], at(300, 200), 1, "Rotate");
    let w = whats(&differences(&ed, id, &lib()));
    assert!(!w.contains(&What::Pins), "{w:?}");
}

#[test]
fn every_difference_is_named_and_taken_once() {
    for (turns, flip) in [(0, false), (1, false), (3, true), (2, true)] {
        let (mut ed, id) = placed(1);
        ed.rotate_quarters(&[id], at(300, 200), turns, "Rotate");
        if flip {
            ed.mirror(&[id], at(300, 200), true, "Mirror");
        }
        let pin1 = child(&ed, id, SchKind::Pin, "1").id;
        let before = ed.sheet.clone();
        let steps = ed.undo_depth();
        let new = changed_lib();
        let d = differences(&ed, id, &new);
        let want = [
            What::Graphics,
            What::Pins,
            What::Description,
            What::Parameter("Delay".into()),
            What::Parameter("Limit".into()),
            What::Footprint,
        ];
        assert_eq!(whats(&d), want);
        assert_eq!(d[1].text, "1 pin changed, 1 pin added, 1 pin removed");
        assert_eq!(d[1].details[0], "Pin 1: place, name IN → A");
        assert_eq!(d[3].text, "5 ns → 2 ns");
        assert_eq!(d[4].text, "new, 125 C");
        assert_eq!(d[5].text, "SOIC8 → SOIC14");

        update_all(&mut ed, id, &new);
        assert_eq!(ed.undo_depth(), steps + 1, "one undo step");
        assert_eq!(differences(&ed, id, &new), [], "nothing is left to take");
        // the part is still itself
        let (was, is) = (before.get(id).unwrap(), ed.sheet.get(id).unwrap());
        assert_eq!(
            (
                was.location,
                was.orientation,
                was.mirrored,
                was.current_part
            ),
            (is.location, is.orientation, is.mirrored, is.current_part)
        );
        assert_eq!(is.props.get("UniqueID"), Some("GATEUNIQ"));
        assert_eq!(child(&ed, id, SchKind::Designator, "Designator").text, "U1");
        assert_eq!(child(&ed, id, SchKind::Parameter, "Comment").text, "DUAL");
        assert_eq!(
            child(&ed, id, SchKind::Pin, "1").id,
            pin1,
            "the pin keeps its record"
        );
        assert!(
            ed.sheet.children(id).all(|o| o.text != "2"),
            "pin 2 is gone"
        );
        // a model that is not a footprint stays
        let sim = |o: &&SchObject| o.props.get("ModelType") == Some("SIM");
        assert_eq!(ed.sheet.live().filter(sim).count(), 1);
        ed.undo();
        let live = |s: &Sheet| s.live().cloned().collect::<Vec<_>>();
        let mut back = live(&ed.sheet);
        let mut old = live(&before);
        back.iter_mut().chain(&mut old).for_each(|o| o.raw = None);
        assert_eq!(back, old);
    }
}

/// The place of the new pin 5 on a part turned by 90° and mirrored, worked out by hand: (20, 0) → (0, 20) → (0, 20),
/// pointing up.
#[test]
fn the_new_pin_lies_where_the_turned_part_has_it() {
    let (mut ed, id) = placed(1);
    ed.rotate_quarters(&[id], at(300, 200), 1, "Rotate");
    ed.mirror(&[id], at(300, 200), true, "Mirror");
    update_all(&mut ed, id, &changed_lib());
    let p = child(&ed, id, SchKind::Pin, "5");
    assert_eq!((p.location, p.pin_end()), (at(300, 220), at(300, 230)));
    // pin 1: (-20, 5) → (-5, -20) → (5, -20)
    assert_eq!(child(&ed, id, SchKind::Pin, "1").location, at(305, 180));
}

#[test]
fn only_what_is_picked_is_taken_and_own_parameters_stay() {
    let (mut ed, id) = placed(1);
    let mut own = child(&ed, id, SchKind::Parameter, "Delay").clone();
    own.name = "Mine".into();
    own.props.set("Name", "Mine");
    ed.add(own, "Add Parameter");
    let new = changed_lib();
    let c = take(
        &ed.sheet,
        &[(id, &new, vec![What::Parameter("Delay".into())])],
    );
    assert_eq!((c.changed.len(), c.added.len()), (1, 0));
    update_all(&mut ed, id, &new);
    assert_eq!(child(&ed, id, SchKind::Parameter, "Mine").text, "5 ns");
}

#[test]
fn a_locked_value_is_not_taken() {
    let (mut ed, id) = placed(1);
    let p = child(&ed, id, SchKind::Parameter, "Delay").id;
    ed.modify(p, "Lock", |o| o.locked = true);
    let new = changed_lib();
    let d = differences(&ed, id, &new);
    let delay = d.iter().find(|d| d.what == What::Parameter("Delay".into()));
    assert!(delay.unwrap().blocked.is_some());
    update_all(&mut ed, id, &new);
    assert_eq!(child(&ed, id, SchKind::Parameter, "Delay").text, "5 ns");
}

#[test]
fn a_pin_that_leaves_its_wire_is_named_before() {
    let (mut ed, id) = placed(1);
    let wire = |ed: &mut SheetEditor, a: Point, b: Point| {
        let mut w = SchObject::new(SchId(0), SchKind::Wire);
        w.points = vec![a, b];
        ed.add(w, "Place Wire")
    };
    let contacts = |ed: &SheetEditor| differences(ed, id, &changed_lib())[1].contacts.clone();
    assert!(contacts(&ed).is_empty(), "nothing is connected");
    // pin 2 ends at (320, 200) and goes away; pin 1 moves from (280, 205) to (270, 205) along its wire
    wire(&mut ed, at(280, 205), at(250, 205));
    assert!(contacts(&ed).is_empty(), "pin 1 stays on its wire");
    wire(&mut ed, at(320, 200), at(320, 150));
    assert_eq!(contacts(&ed), ["Pin 2 comes off what it is connected to"]);
    // the new pin 5 ends at (330, 200)
    wire(&mut ed, at(330, 250), at(330, 150));
    assert_eq!(contacts(&ed).len(), 2);
    assert_eq!(contacts(&ed)[1], "Pin 5 lands on another connection");
}

#[test]
fn what_cannot_be_compared_says_why() {
    let (ed, id) = placed(2);
    let mut one = lib();
    one[0].part_count = 2;
    let e = compare(&ed.sheet, id, &one).unwrap_err();
    assert_eq!(
        e,
        "the library component has 1 part, the sheet shows part 2"
    );
    assert!(compare(&ed.sheet, SchId(9999), &lib()).is_err());
    assert!(compare(&ed.sheet, id, &[]).is_err());
}

/// The sheet draws in record order: a box taken from the library must stay before the pins it lay before, also when the
/// library symbol has more graphics than the placed one, or its filled shape is not the first.
#[test]
fn a_taken_box_stays_below_the_pin_names() {
    const HEAD: &str = "|RECORD=1|LibReference=BOX|PartCount=2|DisplayModeCount=1|CurrentPartId=1";
    const PIN: &str = "|RECORD=2|OwnerIndex=0|OwnerPartId=1|Location.X=-10|PinLength=10|PinConglomerate=58|Name=IN|Designator=1|Electrical=0";
    const BOX: &str = "|RECORD=14|OwnerIndex=0|OwnerPartId=1|Location.X=-10|Location.Y=-6|Corner.X=10|Corner.Y=9|Color=128|AreaColor=11599871|IsSolid=T";
    const WIDE: &str = "|RECORD=14|OwnerIndex=0|OwnerPartId=1|Location.X=-10|Location.Y=-6|Corner.X=30|Corner.Y=9|Color=128|AreaColor=11599871|IsSolid=T";
    const LINE: &str = "|RECORD=13|OwnerIndex=0|OwnerPartId=1|Location.X=0|Location.Y=0|Corner.X=3|Corner.Y=5|Color=128";
    let symbol = |r: &[&str]| {
        let mut v = objects(r);
        v[0].owner = None;
        v
    };
    for new in [
        symbol(&[HEAD, WIDE, PIN]),
        symbol(&[HEAD, LINE, WIDE, PIN]),
        symbol(&[HEAD, PIN, LINE, WIDE, LINE]),
    ] {
        let mut ed = SheetEditor::new(empty_sheet());
        let id = ed.paste(&symbol(&[HEAD, BOX, PIN]), at(300, 200), "Place Part")[0];
        update_all(&mut ed, id, &new);
        assert_eq!(differences(&ed, id, &new), []);
        let place = |kind| {
            let live: Vec<_> = ed.sheet.children(id).filter(|o| o.kind == kind).collect();
            assert_eq!(live.len(), 1, "{kind:?}");
            live[0].id
        };
        assert!(place(SchKind::Rectangle) < place(SchKind::Pin));
    }
}

/// A second update after one that put a line behind the pins, and a library symbol with one filled shape more than the
/// placed one. The pin moves behind the shapes with its own parameter and keeps its `UniqueID`.
#[test]
fn a_filled_shape_never_comes_after_a_pin_it_was_not_after_before() {
    const HEAD: &str = "|RECORD=1|LibReference=BOX|PartCount=2|DisplayModeCount=1|CurrentPartId=1";
    const PIN: &str = "|RECORD=2|OwnerIndex=0|OwnerPartId=1|Location.X=-10|PinLength=10|PinConglomerate=58|Name=IN|Designator=1|Electrical=0|UniqueID=ABCDEFGH";
    const OF_PIN: &str =
        "|RECORD=41|OwnerIndex=2|OwnerPartId=-1|Name=PinUniqueId|Text=XYZ|IsHidden=T";
    const LINE: &str = "|RECORD=13|OwnerIndex=0|OwnerPartId=1|Location.X=0|Location.Y=0|Corner.X=3|Corner.Y=5|Color=128";
    let filled = |right: i32| {
        format!("|RECORD=14|OwnerIndex=0|OwnerPartId=1|Location.X=-10|Location.Y=-6|Corner.X={right}|Corner.Y=9|Color=128|AreaColor=11599871|IsSolid=T")
    };
    let (small, wide, wider) = (filled(10), filled(30), filled(40));
    let symbol = |r: &[&str]| {
        let mut v = objects(r);
        v[0].owner = None;
        v
    };
    let rounds: [&[&[&str]]; 3] = [
        &[&[HEAD, LINE, &wide, PIN], &[HEAD, LINE, &wider, PIN]],
        &[&[HEAD, &wide, &wider, PIN]],
        &[
            &[HEAD, LINE, &wide, &wider, LINE, PIN],
            &[HEAD, &wider, PIN],
        ],
    ];
    for libraries in rounds {
        let mut ed = SheetEditor::new(empty_sheet());
        let placed = symbol(&[HEAD, &small, PIN, OF_PIN]);
        let id = ed.paste(&placed, at(300, 200), "Place Part")[0];
        let before = ed.sheet.objects.clone();
        for records in libraries {
            let new = symbol(records);
            let what: Vec<What> = (differences(&ed, id, &new).into_iter())
                .map(|d| d.what)
                .collect();
            let c = take(&ed.sheet, &[(id, &new, what)]);
            let moved_pins = |o: &&SchObject| c.moved.contains(&o.id) && o.kind == SchKind::Pin;
            let new_pins = c.added.iter().filter(|o| o.kind == SchKind::Pin).count();
            assert_eq!(c.added.iter().filter(moved_pins).count(), new_pins);
            ed.change_and_add(c.changed, c.added, "Update From Libraries");
            assert_eq!(differences(&ed, id, &new), []);
            let pins: Vec<_> = (ed.sheet.children(id))
                .filter(|o| o.kind == SchKind::Pin)
                .collect();
            assert_eq!(pins.len(), 1);
            assert_eq!(pins[0].props.get("UniqueID"), Some("ABCDEFGH"));
            let own: Vec<_> = ed.sheet.children(pins[0].id).collect();
            assert_eq!(own.len(), 1);
            assert!(own[0].id > pins[0].id && own[0].text == "XYZ");
            let boxes: Vec<_> = (ed.sheet.children(id))
                .filter(|o| o.kind == SchKind::Rectangle)
                .collect();
            let wanted = records.iter().filter(|r| r.contains("RECORD=14")).count();
            assert_eq!(boxes.len(), wanted);
            assert!(boxes.iter().all(|b| b.id < pins[0].id));
        }
        for _ in libraries {
            ed.undo();
        }
        let live: Vec<_> = ed.sheet.live().cloned().collect();
        assert_eq!(live, before);
    }
}

#[test]
fn a_picture_is_left_alone() {
    let (ed, id) = placed(1);
    let mut v = lib();
    let mut p = object_from_props(
        v.len() as u32,
        props("|RECORD=30|OwnerIndex=0|OwnerPartId=1|Location.X=1|Location.Y=1|Corner.X=5|Corner.Y=5|FileName=a.png"),
    );
    p.owner = Some(SchId(0));
    v.push(p);
    let d = differences(&ed, id, &v);
    assert_eq!(whats(&d), [What::Graphics]);
    assert!(d[0].blocked.is_some());
    let c = take(&ed.sheet, &[(id, &v, vec![What::Graphics])]);
    assert!(c.changed.is_empty() && c.added.is_empty());
}
