//! Two versions of a sheet compared object by object: nothing between a sheet and itself, one difference for one edit.
use tr_edit::versions::{sheets, Change, Difference};
use tr_io_refeda::schdoc::parse_file_header;
use tr_model::sch::{SchKind, Sheet};
use tr_model::{mil, Point};

const PAGE: &str = "|RECORD=31|FontIdCount=2|Size1=10|FontName1=Arial|Size2=14|Bold2=T|FontName2=Arial|SheetStyle=0|BorderOn=T|TitleBlockOn=T";
const PART: &[&str] = &[
    "|RECORD=1|Location.X=300|Location.Y=300|CurrentPartId=1|PartCount=2|LibReference=RES|UniqueID=PARTAAAA",
    "|RECORD=14|OwnerIndex=1|OwnerPartId=1|Location.X=290|Location.Y=280|Corner.X=310|Corner.Y=320|Color=128",
    "|RECORD=2|OwnerIndex=1|OwnerPartId=1|Location.X=300|Location.Y=320|PinLength=20|PinConglomerate=33|Electrical=4|Designator=1|Name=A",
    "|RECORD=2|OwnerIndex=1|OwnerPartId=1|Location.X=300|Location.Y=280|PinLength=20|PinConglomerate=35|Electrical=4|Designator=2|Name=B",
    "|RECORD=34|OwnerIndex=1|Location.X=320|Location.Y=305|Text=R1|Name=Designator|FontID=1",
    "|RECORD=41|OwnerIndex=1|Location.X=320|Location.Y=290|Text=10k|Name=Comment|FontID=1",
    "|RECORD=44|OwnerIndex=1",
    "|RECORD=45|OwnerIndex=7|ModelName=R0603|ModelType=PCBLIB|IsCurrent=T",
];
const REST: &[&str] = &[
    "|RECORD=27|LocationCount=2|X1=300|Y1=340|X2=300|Y2=400|Color=8388608|UniqueID=WIREAAAA",
    "|RECORD=25|Location.X=300|Location.Y=380|Text=SIG|FontID=1|UniqueID=LABELAAA",
    "|RECORD=25|Location.X=500|Location.Y=380|Text=GND|FontID=1",
    "|RECORD=25|Location.X=600|Location.Y=380|Text=GND|FontID=1",
];

/// A sheet read from its records, as from a file.
fn sheet(records: &[String]) -> Sheet {
    let mut data = Vec::new();
    let head = format!(
        "|HEADER=Protel for Windows - Schematic Capture Binary File Version 5.0|Weight={}",
        records.len()
    );
    for r in std::iter::once(&head).chain(records) {
        data.extend((r.len() as u32 + 1).to_le_bytes());
        data.extend(r.as_bytes());
        data.push(0);
    }
    parse_file_header("A.SchDoc", &data).unwrap()
}

fn records() -> Vec<String> {
    let all = std::iter::once(&PAGE).chain(PART).chain(REST);
    all.map(|s| s.to_string()).collect()
}

/// The records with `from` replaced in the one record that has it.
fn edited(from: &str, to: &str) -> Vec<String> {
    let mut r = records();
    let hit: Vec<usize> = (0..r.len()).filter(|i| r[*i].contains(from)).collect();
    assert_eq!(hit.len(), 1, "{from}");
    r[hit[0]] = r[hit[0]].replace(from, to);
    r
}

fn one(v: Vec<Difference>) -> Difference {
    assert_eq!(v.len(), 1, "{v:#?}");
    v.into_iter().next().unwrap()
}

#[test]
fn a_sheet_does_not_differ_from_itself() {
    assert_eq!(sheets(&sheet(&records()), &sheet(&records())), []);
}

#[test]
fn the_order_of_the_records_is_no_difference() {
    let mut r = records();
    let n = r.len();
    r.swap(n - 1, n - 4);
    assert_eq!(sheets(&sheet(&records()), &sheet(&r)), []);
}

#[test]
fn each_edit_is_one_difference_that_says_what_changed() {
    for (from, to, said) in [
        ("Text=10k", "Text=22k", "R1 Comment 10k → 22k"),
        ("Text=R1", "Text=R7", "R1 designator R1 → R7"),
        (
            "LibReference=RES",
            "LibReference=RES2",
            "R1 symbol RES → RES2",
        ),
        ("Name=A", "Name=K", "R1 pin 1 name A → K"),
        (
            "ModelName=R0603",
            "ModelName=R0805",
            "R1 model ModelName R0603 → R0805",
        ),
        ("Corner.X=310", "Corner.X=315", "R1 drawing changed"),
        ("Text=SIG", "Text=CLK", "Net Label SIG text SIG → CLK"),
        ("Y2=400", "Y2=450", "Wire shape changed"),
        ("Y1=340", "Y1=330", "Wire shape changed"),
        (
            "SheetStyle=0",
            "SheetStyle=1",
            "Page size 11500 × 7600 mil → 15500 × 11100 mil, SheetStyle 0 → 1",
        ),
        (
            "TitleBlockOn=T",
            "TitleBlockOn=F",
            "Page TitleBlockOn T → F",
        ),
    ] {
        let d = one(sheets(&sheet(&records()), &sheet(&edited(from, to))));
        assert_eq!((d.change, d.summary().as_str()), (Change::Changed, said));
    }
}

#[test]
fn a_text_in_another_font_differs_and_a_renumbered_font_does_not() {
    let label = "Text=SIG|FontID=1";
    let d = one(sheets(
        &sheet(&records()),
        &sheet(&edited(label, "Text=SIG|FontID=2")),
    ));
    assert_eq!(d.summary(), "Net Label SIG font Arial 10 → Arial 14 bold");
    // the same look from another place of the font table
    let swapped: Vec<String> = records()
        .iter()
        .map(|r| {
            r.replace("FontID=1", "FontID=9")
                .replace("Size1=10", "Size1=14|Bold1=T")
                .replace("Size2=14|Bold2=T", "Size2=10")
                .replace("FontID=9", "FontID=2")
        })
        .collect();
    assert_eq!(sheets(&sheet(&records()), &sheet(&swapped)), []);
}

#[test]
fn an_object_of_one_version_is_removed_or_added() {
    let mut less = records();
    less.pop();
    let (all, less) = (sheet(&records()), sheet(&less));
    let d = one(sheets(&all, &less));
    assert_eq!(
        (d.change, d.title().as_str()),
        (Change::Removed, "Net Label GND")
    );
    assert!(d.old.is_some() && d.new.is_none());
    let d = one(sheets(&less, &all));
    assert_eq!(
        (d.change, d.title().as_str()),
        (Change::Added, "Net Label GND")
    );
    assert!(d.old.is_none() && d.new.is_some());
    assert_eq!(d.at, Some(Point::new(mil(6000.0), mil(3800.0))));
}

/// The whole part moves through the editor, with everything it owns.
#[test]
fn a_moved_and_a_turned_part_is_one_difference() {
    let before = sheet(&records());
    let part = before.of_kind(SchKind::Component).next().unwrap().id;
    let mut ed = tr_edit::SheetEditor::new(before.clone());
    ed.move_by(&[part], Point::new(mil(1000.0), 0), "Move");
    let diffs = sheets(&before, &ed.sheet);
    let part_diffs: Vec<_> = diffs.iter().filter(|d| d.kind == "Component").collect();
    assert_eq!(part_diffs.len(), 1, "{diffs:#?}");
    assert_eq!(part_diffs[0].summary(), "R1 moved 25.400 mm");
    let mut ed = tr_edit::SheetEditor::new(before.clone());
    ed.rotate90(&[part], Point::new(mil(3000.0), mil(3000.0)), "Rotate");
    let diffs = sheets(&before, &ed.sheet);
    let d: Vec<_> = diffs.iter().filter(|d| d.kind == "Component").collect();
    assert_eq!(d.len(), 1, "{diffs:#?}");
    assert!(
        d[0].summary().starts_with("R1 orientation 0° → "),
        "{}",
        d[0].summary()
    );
    assert!(!d[0].summary().contains("drawing"), "{}", d[0].summary());
}

/// Without stored ids the pairs come from the place and the name.
#[test]
fn objects_without_an_id_are_paired_by_place_and_name() {
    let bare = |r: Vec<String>| -> Vec<String> {
        r.iter()
            .map(|r| r.split("|UniqueID=").next().unwrap().to_string())
            .collect()
    };
    let a = sheet(&bare(records()));
    // moved: the only label of its name
    let d = one(sheets(
        &a,
        &sheet(&bare(edited(
            "Location.X=300|Location.Y=380",
            "Location.X=310|Location.Y=380",
        ))),
    ));
    assert_eq!(d.summary(), "Net Label SIG moved 2.540 mm");
    // changed at its place
    let d = one(sheets(&a, &sheet(&bare(edited("Text=SIG", "Text=CLK")))));
    assert_eq!(d.summary(), "Net Label SIG text SIG → CLK");
    // one of two equal labels moved: the other one stays paired with itself
    let d = one(sheets(
        &a,
        &sheet(&bare(edited("Location.X=600", "Location.X=700"))),
    ));
    assert_eq!(d.summary(), "Net Label GND moved 25.400 mm");
}

/// Objects that own each other (a damaged file) end the walk.
#[test]
fn owners_in_a_circle_do_not_hang() {
    let mut r = records();
    r[1] = r[1].replace("|UniqueID", "|OwnerIndex=2|UniqueID");
    let s = sheet(&r);
    assert_eq!(sheets(&s, &s), []);
}

/// A damaged file can name any place: the comparison of far objects does not panic.
#[test]
fn places_at_the_end_of_the_range_are_compared() {
    let near = sheet(&records());
    for (x, y) in [
        (i64::MIN, i64::MAX),
        (i64::MAX, i64::MIN),
        (i64::MIN, i64::MIN),
    ] {
        for i in 0..near.objects.len() {
            let mut far = near.clone();
            let o = &mut far.objects[i];
            o.location = Point::new(x, y);
            if let Some(p) = o.points.first_mut() {
                *p = Point::new(x, y);
            }
            assert_eq!(sheets(&far, &far), [], "{i}");
            sheets(&near, &far);
            sheets(&far, &near);
        }
    }
}

/// A line is the same line written from its other end; one with an arrow at an end is not.
#[test]
fn a_line_written_from_its_other_end_is_no_difference() {
    let with = |r: &str| {
        let mut v = records();
        v.push(r.to_string());
        sheet(&v)
    };
    for record in [26, 27, 6] {
        let line = |p: [(i32, i32); 3], more: &str| {
            let p = p.iter().enumerate();
            let p: String = p
                .map(|(i, (x, y))| format!("|X{0}={x}|Y{0}={y}", i + 1))
                .collect();
            with(&format!(
                "|RECORD={record}|UniqueID=LINEAAAA|LocationCount=3{p}{more}"
            ))
        };
        let (there, back) = (
            [(100, 100), (200, 100), (200, 150)],
            [(200, 150), (200, 100), (100, 100)],
        );
        assert_eq!(sheets(&line(there, ""), &line(back, "")), [], "{record}");
        let bent = [(200, 160), (200, 100), (100, 100)];
        let d = one(sheets(&line(there, ""), &line(bent, "")));
        assert!(d.summary().ends_with("shape changed"), "{}", d.summary());
        let moved = [(210, 150), (210, 100), (110, 100)];
        let d = one(sheets(&line(there, ""), &line(moved, "")));
        assert!(d.summary().ends_with("moved 2.540 mm"), "{}", d.summary());
        let arrow = "|EndLineShape=1";
        assert_eq!(sheets(&line(there, arrow), &line(back, arrow)).len(), 1);
    }
    let entry = |a: (i32, i32), b: (i32, i32)| {
        with(&format!(
            "|RECORD=37|UniqueID=ENTRYAAA|Location.X={}|Location.Y={}|Corner.X={}|Corner.Y={}",
            a.0, a.1, b.0, b.1
        ))
    };
    let (a, b) = ((100, 100), (110, 110));
    assert_eq!(sheets(&entry(a, b), &entry(b, a)), []);
    assert_eq!(
        sheets(&entry(a, b), &entry((100, 110), (110, 100))).len(),
        1
    );
}

/// The part of [`records`] with an arc and an uneven body, turned and mirrored in every way.
#[test]
fn an_edit_made_along_with_a_turn_is_in_the_details() {
    let mut r = records();
    r.push("|RECORD=12|OwnerIndex=1|OwnerPartId=1|Location.X=305|Location.Y=290|Radius=5|StartAngle=30|EndAngle=100".into());
    r.push("|RECORD=6|OwnerIndex=1|OwnerPartId=1|LocationCount=3|X1=290|Y1=280|X2=295|Y2=300|X3=310|Y3=310".into());
    let before = sheet(&r);
    let part = before.of_kind(SchKind::Component).next().unwrap().id;
    let center = Point::new(mil(2000.0), mil(2500.0));
    let gone = |mirror: Option<bool>, quarters: u8, edit: &dyn Fn(&mut Sheet)| {
        let mut ed = tr_edit::SheetEditor::new(before.clone());
        if let Some(horizontal) = mirror {
            ed.mirror(&[part], center, horizontal, "Mirror");
        }
        ed.rotate_quarters(&[part], center, quarters, "Turn");
        let mut after = ed.sheet.clone();
        edit(&mut after);
        let d = one(sheets(&before, &after));
        let what: Vec<String> = d.details.iter().map(|d| d.what.clone()).collect();
        let own = |w: &String| w != "orientation" && w != "mirrored" && !w.starts_with("moved ");
        what.into_iter().filter(own).collect::<Vec<_>>()
    };
    let pin = |s: &mut Sheet| -> usize {
        s.objects
            .iter()
            .position(|o| o.kind == SchKind::Pin && o.text == "1")
            .unwrap()
    };
    type Edit<'e> = (&'e str, &'e dyn Fn(&mut Sheet));
    let edits: [Edit; 4] = [
        ("pin 1 moved", &|s| {
            let i = pin(s);
            s.objects[i].location.x += mil(100.0);
        }),
        ("pin 1 orientation", &|s| {
            let i = pin(s);
            s.objects[i].orientation = (s.objects[i].orientation + 2) % 4;
        }),
        ("drawing changed", &|s| {
            let o = s
                .objects
                .iter_mut()
                .find(|o| o.kind == SchKind::Arc)
                .unwrap();
            o.end_angle += 20.0;
        }),
        ("Comment", &|s| {
            let mut all = s.objects.iter_mut();
            let o = all.find(|o| o.kind == SchKind::Parameter).unwrap();
            o.text = "22k".into();
        }),
    ];
    for mirror in [None, Some(true), Some(false)] {
        for quarters in 0..4 {
            if mirror.is_none() && quarters == 0 {
                continue;
            }
            assert_eq!(
                gone(mirror, quarters, &|_| {}),
                [""; 0],
                "{mirror:?} {quarters}"
            );
            for (said, edit) in edits {
                assert_eq!(
                    gone(mirror, quarters, edit),
                    [said],
                    "{mirror:?} {quarters}"
                );
            }
        }
    }
}

/// Objects that own each other are compared like the others.
#[test]
fn objects_that_own_each_other_are_compared() {
    let with = |value: &str| {
        let mut r = records();
        r[1] = r[1].replace("|UniqueID", "|OwnerIndex=5|UniqueID");
        let i = r.iter().position(|r| r.contains("Text=10k")).unwrap();
        r[i] = r[i].replace("10k", value);
        sheet(&r)
    };
    assert_eq!(sheets(&with("10k"), &with("10k")), []);
    let d = one(sheets(&with("10k"), &with("22k")));
    assert_eq!(d.summary(), "R1 Comment 10k → 22k");
}
