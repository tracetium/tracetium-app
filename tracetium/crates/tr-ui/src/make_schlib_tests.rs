//! The parts of Make Schematic Library that need no window (Q-488): undoing a turn and a mirror, telling looks apart,
//! the font table, names and notes. The way through the window is `tests/app/make_schlib.rs`.
use super::*;

/// A sheet of these records (the sheet record with two fonts comes first).
fn sheet(records: &[&str]) -> SheetEditor {
    let head = "|RECORD=31|FontIdCount=2|Size1=10|FontName1=Arial|Size2=14|FontName2=Courier New";
    let mut objects = vec![props(head)];
    objects.extend(records.iter().map(|r| props(r)));
    let objects = objects
        .into_iter()
        .enumerate()
        .map(|(i, p)| tr_io_refeda::schdoc::object_from_props(i as u32, p));
    let mut s = crate::project::lib_component_sheet(&tr_io_refeda::schlib::LibComponent {
        name: String::new(),
        description: String::new(),
        objects: Vec::new(),
        storage: String::new(),
        records: Vec::new(),
        undecoded: 0,
    });
    s.objects = objects.collect();
    s.fonts = SchFont::table_from(&s.objects[0].props);
    SheetEditor::new(s)
}

fn props(record: &str) -> Props {
    let pairs = record.split('|').filter_map(|kv| kv.split_once('='));
    Props(pairs.map(|(k, v)| (k.to_string(), v.to_string())).collect())
}

/// A part that looks different in all eight positions: a body, a slanted line, a circle, an arc, two pins and a polyline.
const PART: [&str; 10] = [
    "|RECORD=1|Location.X=300|Location.Y=300|CurrentPartId=1|PartCount=2|LibReference=ODD|OwnerPartId=-1",
    "|RECORD=14|OwnerIndex=1|OwnerPartId=1|Location.X=290|Location.Y=280|Corner.X=320|Corner.Y=310|IsSolid=T",
    "|RECORD=13|OwnerIndex=1|OwnerPartId=1|Location.X=290|Location.Y=280|Corner.X=310|Corner.Y=290",
    "|RECORD=12|OwnerIndex=1|OwnerPartId=1|Location.X=310|Location.Y=300|Radius=5|EndAngle=360.000",
    "|RECORD=12|OwnerIndex=1|OwnerPartId=1|Location.X=300|Location.Y=300|Radius=5|StartAngle=10.000|EndAngle=80.000",
    "|RECORD=2|OwnerIndex=1|OwnerPartId=1|Location.X=320|Location.Y=300|PinLength=20|PinConglomerate=56|Designator=1|Name=A|FormalType=1",
    "|RECORD=2|OwnerIndex=1|OwnerPartId=1|Location.X=300|Location.Y=310|PinLength=30|PinConglomerate=57|Designator=2|Name=B|FormalType=1",
    "|RECORD=34|OwnerIndex=1|Location.X=290|Location.Y=310|Text=X12|Name=Designator|FontID=2",
    "|RECORD=41|OwnerIndex=1|Location.X=290|Location.Y=270|Text=odd|Name=Comment|FontID=1",
    "|RECORD=6|OwnerIndex=1|OwnerPartId=1|LocationCount=3|X1=290|Y1=280|X2=300|Y2=290|X3=320|Y3=280",
];

#[test]
fn a_part_in_any_position_is_the_same_component() {
    let ids = [SchId(1)];
    let at = Point::ORIGIN;
    for turns in 0..4 {
        for mirror_last in [None, Some(true), Some(false)] {
            let mut straight = sheet(&PART);
            straight.move_by(&ids, Point::mil(700.0, 100.0), "Move");
            let mut other = sheet(&PART);
            if mirror_last == Some(false) {
                other.mirror(&ids, at, true, "X");
            }
            other.rotate_quarters(&ids, at, turns, "Space");
            if mirror_last == Some(true) {
                other.mirror(&ids, at, true, "X");
            }
            let c = collect([&other, &straight].into_iter());
            assert_eq!((c.groups.len(), c.parts), (1, 2), "{turns} {mirror_last:?}");
            // the straight one is taken, and it stands first in the order of the sheets
            let part = &c.groups[0].part;
            assert!(part.upright, "{turns} {mirror_last:?}");
            assert_eq!(c.groups[0].first, 0);
        }
    }
}

#[test]
fn a_turned_part_alone_is_stored_straight() {
    let mut ed = sheet(&PART);
    ed.rotate_quarters(&[SchId(1)], Point::mil(500.0, 0.0), 3, "Turn");
    ed.mirror(&[SchId(1)], Point::ORIGIN, true, "X");
    let c = collect(std::iter::once(&ed));
    let clip = &c.groups[0].part.clip;
    assert_eq!((clip[0].orientation, clip[0].mirrored), (0, false));
    assert_eq!(clip[0].location, Point::ORIGIN);
    // the slanted line and the pins as drawn at the start, measured from the origin of the part
    let ends = (clip[2].location, clip[2].corner.unwrap());
    assert_eq!(
        ends,
        (Point::mil(-100.0, -200.0), Point::mil(100.0, -100.0))
    );
    let corners = [(-100.0, -200.0), (0.0, -100.0), (200.0, -200.0)].map(|(x, y)| Point::mil(x, y));
    assert_eq!(
        (clip[9].location, clip[9].points.as_slice()),
        (Point::ORIGIN, &corners[..])
    );
    assert_eq!((clip[3].start_angle, clip[3].end_angle), (0.0, 360.0));
    assert_eq!((clip[4].start_angle, clip[4].end_angle), (10.0, 80.0));
    assert_eq!(
        (clip[5].location, clip[5].orientation),
        (Point::mil(200.0, 0.0), 0)
    );
    assert_eq!(
        (clip[6].location, clip[6].orientation),
        (Point::mil(0.0, 100.0), 1)
    );
}

#[test]
fn another_look_gets_a_suffix_and_other_values_only_a_note() {
    let mut other = PART;
    let long_pin = PART[5].replace("PinLength=20", "PinLength=40");
    other[5] = &long_pin;
    let mut value = PART;
    value[8] =
        "|RECORD=41|OwnerIndex=1|Location.X=290|Location.Y=270|Text=even|Name=Comment|FontID=1";
    let sheets = [sheet(&PART), sheet(&other), sheet(&value)];
    let c = collect(sheets.iter());
    let made = build(&c).unwrap();
    assert_eq!(
        (made.components, made.parts, made.incomplete),
        (2, 3, false)
    );
    assert_eq!(
        made.notes,
        [
            "same name with another look, stored as: ODD_2",
            "parameters or footprints differ on the sheets, one part's were taken: ODD",
        ]
    );
    let lib = tr_io_refeda::schlib::read_schlib_bytes(&made.bytes).unwrap();
    let names: Vec<&str> = lib.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["ODD", "ODD_2"]);
    let pin = |i: usize| {
        lib[i]
            .objects
            .iter()
            .find(|o| o.text == "1")
            .unwrap()
            .pin_length
    };
    assert_eq!(
        (pin(0), pin(1)),
        (Point::mil(200.0, 0.0).x, Point::mil(400.0, 0.0).x)
    );
    // both designators are free again, the comment is the first part's
    for p in &lib {
        let text = |k: SchKind| p.objects.iter().find(|o| o.kind == k).unwrap().text.clone();
        assert_eq!(
            (text(SchKind::Designator), text(SchKind::Parameter)),
            ("X?".into(), "odd".into())
        );
    }
}

#[test]
fn names_a_library_cannot_hold_and_lost_settings_are_said() {
    let mut part = PART;
    let head = PART[0].replace("=ODD|", "=74LVC1G/08|");
    let pin = format!(
        "{}|Name_CustomFontID=2|SwapIdPart=|SymBol_OuterEdge=1",
        PART[5]
    );
    (part[0], part[5]) = (&head, &pin);
    let ed = sheet(&part);
    let made = build(&collect(std::iter::once(&ed))).unwrap();
    assert!(made.incomplete);
    assert_eq!(
        made.notes,
        [
            "names a library cannot hold, stored: 74LVC1G/08 as 74LVC1G_08",
            "not carried over: Name_CustomFontID",
        ]
    );
    // the dot on the pin's outer edge came along
    let lib = tr_io_refeda::schlib::read_schlib_bytes(&made.bytes).unwrap();
    let pin = lib[0].objects.iter().find(|o| o.text == "1").unwrap();
    assert_eq!(pin.props.get("SymBol_OuterEdge"), Some("1"));
}

#[test]
fn the_fonts_of_two_sheets_share_one_table() {
    let mut second = sheet(&PART);
    second.sheet.fonts.reverse();
    let mut fonts = Vec::new();
    let mut ids = Vec::new();
    for ed in [&sheet(&PART), &second] {
        fonts.extend(
            ed.sheet
                .fonts
                .iter()
                .take(if fonts.is_empty() { 2 } else { 0 })
                .cloned(),
        );
        for mut o in ed.copy(&[SchId(1)]) {
            map_font(&mut o, &ed.sheet.fonts, &mut fonts);
            if o.kind == SchKind::Designator {
                ids.push((o.font_id, o.props.get("FontID").map(str::to_string)));
            }
        }
    }
    assert_eq!(fonts.len(), 2);
    assert_eq!(
        ids,
        [(2, Some("2".to_string())), (1, Some("1".to_string()))]
    );
}

/// One setting that differs makes another component, whatever kind of object it belongs to.
#[test]
fn a_small_difference_in_the_look_is_another_component() {
    let place = "OwnerIndex=1|OwnerPartId=1|Location.X=290|Location.Y=280";
    let boxed = format!("{place}|Corner.X=320|Corner.Y=310");
    let line = "OwnerIndex=1|OwnerPartId=1|LocationCount=2|X1=1|Y1=2|X2=3|Y2=4";
    let cases = [
        (4, format!("{place}|Text=A|FontID=1"), "Orientation=1"),
        (4, format!("{place}|Text=A|FontID=1"), "Justification=4"),
        (4, format!("{place}|Text=A"), "FontID=2"),
        (3, format!("{place}|Symbol=1"), "ScaleFactor=2"),
        (6, line.to_string(), "EndLineShape=1"),
        (10, format!("{boxed}|CornerXRadius=2"), "CornerYRadius=3"),
        (14, boxed.clone(), "Transparent=T"),
        (28, format!("{boxed}|Text=A"), "Alignment=2"),
        (30, boxed, "FileName=logo.png"),
        (
            14,
            format!("{place}|Corner.X=1|Corner.Y=2"),
            "NobodyKnowsThis=5",
        ),
    ];
    for (kind, record, more) in cases {
        let plain = format!("|RECORD={kind}|{record}");
        let other = format!("{plain}|{more}");
        // the same difference in the file's housekeeping is none
        let same = format!("{plain}|IndexInSheet=7|UniqueID=ABCDEFGH|IsNotAccesible=F");
        let with = |r: &str| {
            let mut v = PART.to_vec();
            v.push(r);
            sheet(&v)
        };
        let sheets = [with(&plain), with(&other), with(&same)];
        let c = collect(sheets.iter());
        assert_eq!((c.groups.len(), c.parts), (2, 3), "{kind} {more}");
        let made = build(&c).unwrap();
        let note = "same name with another look, stored as: ODD_2";
        assert_eq!(made.notes.first().map(String::as_str), Some(note), "{more}");
    }
}
