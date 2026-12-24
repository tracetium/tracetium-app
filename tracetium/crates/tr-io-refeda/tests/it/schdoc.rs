use tr_io_refeda::{project, records, schdoc};
use tr_model::sch::{DocKind, SchId, SchKind};
use tr_model::units::{mil, Point};

fn rec(s: &str) -> Vec<u8> {
    let mut b = s.as_bytes().to_vec();
    b.push(0);
    let mut out = (b.len() as u32).to_le_bytes().to_vec();
    out.extend(b);
    out
}

fn synthetic() -> Vec<u8> {
    let mut d = Vec::new();
    d.extend(rec(
        "|HEADER=Protel for Windows - Schematic Capture Binary File Version 5.0|Weight=4",
    ));
    d.extend(rec("|RECORD=31|FontIdCount=1|Size1=10|FontName1=Arial|SheetStyle=1|SnapGridOn=T|SnapGridSize=10|VisibleGridSize=10|BorderOn=T"));
    d.extend(rec("|RECORD=1|Location.X=100|Location.Y=200|CurrentPartId=1|PartCount=2|DisplayMode=0|LibReference=RES|OwnerPartId=-1"));
    d.extend(rec("|RECORD=2|OwnerIndex=1|OwnerPartId=1|Location.X=100|Location.Y=200|PinLength=20|PinConglomerate=58|Electrical=4|Name=A|Designator=1"));
    d.extend(rec(
        "|RECORD=27|LocationCount=2|X1=80|Y1=200|X2=40|Y2=200|X2_Frac=50000|LineWidth=1",
    ));
    let mut cz = b"|RECORD=25|Location.X=40|Location.Y=200|Text=Nap\xe9t\xed".to_vec();
    cz.push(0);
    let mut r = (cz.len() as u32).to_le_bytes().to_vec();
    r.extend(cz);
    d.extend(r);
    d.extend(rec(
        "|RECORD=41|OwnerIndex=1|Name=Value|Text=x|%UTF8%Text=10 k\u{3a9}|IsHidden=T",
    ));
    d
}

#[test]
fn records_split_and_props() {
    let r = records::split(&synthetic()).unwrap();
    assert_eq!(r.len(), 7);
    let mut bad = synthetic();
    bad.truncate(bad.len() - 3);
    assert!(records::split(&bad).is_err());
    let p = records::parse_props(b"|A=1|B=x=y|%UTF8%B=\xc5\xbe|C=\x8a\0junk");
    assert_eq!(p.get("A"), Some("1"));
    assert_eq!(p.get("B"), Some("ž"), "UTF8 variant wins");
    assert_eq!(p.get("C"), Some("Š"), "cp1252");
}

#[test]
fn sheet_objects_owners_units_and_pins() {
    let s = schdoc::parse_file_header("t.SchDoc", &synthetic()).unwrap();
    assert_eq!(s.width, mil(15500.0));
    assert_eq!(s.height, mil(11100.0));
    assert_eq!(s.snap_grid, mil(100.0));
    assert_eq!(s.fonts[0].size, 10);
    assert_eq!(s.objects[0].kind, SchKind::Sheet);
    let comp = &s.objects[1];
    assert_eq!(comp.kind, SchKind::Component);
    assert_eq!(comp.name, "RES");
    let pin = &s.objects[2];
    assert_eq!(pin.owner, Some(SchId(1)));
    assert_eq!(pin.orientation, 2);
    assert!(pin.show_name && pin.show_designator && !pin.hidden);
    assert_eq!(pin.pin_end(), Point::new(mil(800.0), mil(2000.0)));
    assert_eq!(pin.text, "1");
    let w = &s.objects[3];
    assert_eq!(
        w.points,
        vec![
            Point::new(mil(800.0), mil(2000.0)),
            Point::new(mil(405.0), mil(2000.0))
        ]
    );
    assert_eq!(s.objects[4].text, "Nap\u{e9}t\u{ed}");
    let par = &s.objects[5];
    assert_eq!(par.text, "10 kΩ");
    assert!(par.hidden);
    assert!(s.child_visible(pin));
    assert_eq!(s.children(SchId(1)).count(), 2);
}

#[test]
fn prjpcb_documents() {
    let p = project::parse_prjpcb("X", "[Design]\r\nVersion=1.0\r\n[Document1]\r\nDocumentPath=Main.SchDoc\r\n[Document2]\r\nDocumentPath=sub\\Board.PcbDoc\r\n[DocumentsX]\r\nDocumentPath=no.SchDoc\r\n[Document3]\r\nDocumentPath=Job.OutJob\r\n");
    assert_eq!(p.documents.len(), 3);
    assert_eq!(p.documents[1].kind, DocKind::Pcb);
    assert_eq!(p.documents[2].kind, DocKind::OutJob);
}

#[test]
fn sample_board_reads_back() {
    let dir = std::env::temp_dir().join(format!("tr-io-sample-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("Demo.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&p).unwrap();
    let (b, st) = tr_io_refeda::pcbdoc::read_pcbdoc(&p).unwrap();
    assert_eq!(
        (st.tracks, st.vias, st.pads, st.components, st.nets),
        (1, 1, 7, 2, 4)
    );
    // MH1 = a pad-less "Standard (No BOM)" part (component type from COMPONENTKINDVERSION2)
    assert_eq!(
        b.component_by_designator("MH1").map(|c| c.kind),
        Some(tr_model::ComponentKind::StandardNoBom)
    );
    assert_eq!(
        b.component_by_designator("R1").map(|c| c.kind),
        Some(tr_model::ComponentKind::Standard)
    );
    // differential pair "DP" (DifferentialPairs6) with DP_P positive, DP_N negative
    let dp = b.diff_pairs().iter().next().expect("diff pair read");
    assert_eq!(dp.name, "DP");
    assert_eq!(b.net(dp.positive).unwrap().name, "DP_P");
    assert_eq!(b.net(dp.negative).unwrap().name, "DP_N");
    assert_eq!(b.copper_count(), 2);
    assert_eq!(b.outline().len(), 4);
    let v = b.vias().iter().next().unwrap();
    assert_eq!((v.from, v.to, v.diameter), (0, 1, mil(24.0)));
    assert_eq!(b.pads().iter().filter(|p| p.is_smd()).count(), 6);
    assert_eq!(
        b.net_name(b.tracks().iter().next().unwrap().net),
        Some("SIG")
    );
}

/// Show Parameter Name (Q-340): `ShowName=T` as in original files – read, written only while on, removed when off.
#[test]
fn show_parameter_name_is_the_show_name_key_of_a_parameter() {
    let p = schdoc::new::parameter(SchId(1), Point::mil(0.0, 0.0), "UVLO", "5 V");
    assert!(!p.param_name_shown && !p.locked);
    assert_eq!(p.props.get("ShowName"), None);
    let mut q = p.clone();
    q.param_name_shown = true;
    schdoc::sync_props(&mut q);
    assert_eq!(q.props.get("ShowName"), Some("T"));
    let back = schdoc::object_from_props(9, q.props.clone());
    assert!(back.param_name_shown);
    q.param_name_shown = false;
    schdoc::sync_props(&mut q);
    assert_eq!(q.props.get("ShowName"), None);
    // a pin's own ShowName-like flag is not the parameter's
    let s = schdoc::parse_file_header("t.SchDoc", &synthetic()).unwrap();
    assert!(s.objects.iter().all(|o| !o.param_name_shown));
}

/// The Lock of a parameter (Q-355, measured): `ReadOnlyState=3`, no key when unlocked.
#[test]
fn parameter_lock_is_read_only_state_3() {
    let p = schdoc::new::parameter(SchId(1), Point::mil(0.0, 0.0), "UVLO", "5 V");
    assert_eq!(p.props.get("ReadOnlyState"), None);
    let mut l = p.clone();
    l.locked = true;
    schdoc::sync_props(&mut l);
    assert_eq!(l.props.get("ReadOnlyState"), Some("3"));
    assert!(schdoc::object_from_props(9, l.props.clone()).locked);
    l.locked = false;
    schdoc::sync_props(&mut l);
    assert_eq!(l.props, p.props, "unlocked = the record without the key");
}

/// Q-355: only 3 is the closed lock; 1 locks the name alone and 2 the value alone, with the lock open (measured), and
/// any other value nothing. Every state survives an edit of its record; the key of another record kind (a designator
/// carries `ReadOnlyState=1`) is never a lock; records that were not edited stay byte for byte.
#[test]
fn other_read_only_states_are_kept_and_are_not_the_lock() {
    let records = [
        "|RECORD=31|SheetStyle=1",
        "|RECORD=1|OwnerPartId=-1|LibReference=RES|CurrentPartId=1|PartCount=2",
        "|RECORD=41|OwnerIndex=1|Text=a|Name=Locked|ReadOnlyState=3|UniqueID=AAAAAAAA",
        "|RECORD=41|OwnerPartId=-1|Text=1|Name=SheetNumber|ReadOnlyState=1|UniqueID=BBBBBBBB",
        "|RECORD=41|OwnerIndex=1|Text=b|Name=Two|ReadOnlyState=2|UniqueID=CCCCCCCC",
        "|RECORD=41|OwnerIndex=1|Text=c|Name=Free|UniqueID=DDDDDDDD",
        "|RECORD=34|OwnerIndex=1|Text=R1|Name=Designator|ReadOnlyState=3|UniqueID=EEEEEEEE",
        "|RECORD=41|OwnerIndex=1|Text=d|Name=Odd|ReadOnlyState=4|UniqueID=FFFFFFFF",
    ];
    let mut d =
        rec("|HEADER=Protel for Windows - Schematic Capture Binary File Version 5.0|Weight=8");
    for r in records {
        d.extend(rec(r));
    }
    let s = schdoc::parse_file_header("t.SchDoc", &d).unwrap();
    let locked: Vec<&str> = s
        .objects
        .iter()
        .filter(|o| o.locked)
        .map(|o| o.name.as_str())
        .collect();
    assert_eq!(locked, ["Locked"]);
    let read_only: Vec<(bool, bool)> = s.objects[2..]
        .iter()
        .map(|o| (o.name_locked(), o.value_locked()))
        .collect();
    let (yes, no) = (true, false);
    let want = [
        (yes, yes),
        (yes, no),
        (no, yes),
        (no, no),
        (no, no),
        (no, no),
    ];
    assert_eq!(read_only, want, "name, value");
    assert_eq!(schdoc::write_file_header(&s), d, "untouched: byte for byte");

    // new values: every state stays as read
    let mut e = s.clone();
    for o in &mut e.objects[2..] {
        o.text.push('x');
        o.touch();
    }
    let back = schdoc::parse_file_header("t.SchDoc", &schdoc::write_file_header(&e)).unwrap();
    let states: Vec<Option<&str>> = back.objects[2..]
        .iter()
        .map(|o| o.props.get("ReadOnlyState"))
        .collect();
    let want = [Some("3"), Some("1"), Some("2"), None, Some("3"), Some("4")];
    assert_eq!(states, want);
    assert_eq!(back.objects[3].text, "1x");

    // locking 1 or 2 makes it 3; after unlocking the key is gone and the state before does not return (measured)
    for i in [3, 4] {
        let mut o = s.objects[i].clone();
        (o.locked, o.half_lock) = (true, None);
        schdoc::sync_props(&mut o);
        assert_eq!(o.props.get("ReadOnlyState"), Some("3"));
        o.locked = false;
        schdoc::sync_props(&mut o);
        assert_eq!(o.props.get("ReadOnlyState"), None);
    }

    // unlocking one changes that record only
    let mut u = s.clone();
    u.objects[2].locked = false;
    u.objects[2].touch();
    let want = [
        &d[..],
        &rec(records[2])[..],
        &rec("|RECORD=41|OwnerIndex=1|Text=a|Name=Locked|UniqueID=AAAAAAAA")[..],
    ];
    let at = want[0]
        .windows(want[1].len())
        .position(|w| w == want[1])
        .unwrap();
    let mut expected = d[..at].to_vec();
    expected.extend(want[2]);
    expected.extend(&d[at + want[1].len()..]);
    assert_eq!(schdoc::write_file_header(&u), expected);
}

#[test]
fn an_off_sheet_connector_is_told_from_a_power_port_and_kept_byte_for_byte() {
    // the first record as the reference tool saved it (another UniqueID); the others: a rotated style that is drawn as
    // Left, the key switched off, a plain power port, a place outside any sheet
    let connector = "|RECORD=17|IndexInSheet=33|OwnerPartId=-1|Style=1|ShowNetName=T|Location.X=350|Location.Y=500|Orientation=2|Color=255|FontID=1|Text=OS12|IsCrossSheetConnector=T|UniqueID=ABCDEFGH";
    let records = [
        connector,
        "|RECORD=17|Style=7|Location.X=10|Location.Y=20|Text=OS1|IsCrossSheetConnector=T",
        "|RECORD=17|Style=2|Location.X=10|Location.Y=30|Text=VCC|IsCrossSheetConnector=F",
        "|RECORD=17|Style=2|Location.X=10|Location.Y=40|Text=VCC",
        "|RECORD=17|Location.X=363000000000|Location.Y=-363000000000|Text=OS1|IsCrossSheetConnector=T",
    ];
    let mut data =
        rec("|HEADER=Protel for Windows - Schematic Capture Binary File Version 5.0|Weight=6");
    data.extend(rec("|RECORD=31|FontIdCount=1|Size1=10|FontName1=Arial"));
    for r in records {
        data.extend(rec(r));
    }
    let mut s = schdoc::parse_file_header("t.SchDoc", &data).unwrap();
    let read: Vec<bool> = s.objects[1..]
        .iter()
        .map(|o| o.is_off_sheet_connector())
        .collect();
    assert_eq!(read, [true, true, false, false, true]);
    assert_eq!(s.objects[1].text, "OS12");
    assert_eq!(s.objects[1].location, Point::mil(3500.0, 5000.0));
    let ports: Vec<SchId> = s.power_ports().map(|o| o.id).collect();
    assert_eq!(ports, [SchId(3), SchId(4)]);
    assert_eq!(schdoc::write_file_header(&s), data);
    let nl = tr_conn::compile(
        &[tr_conn::SheetIn {
            doc: "t.SchDoc",
            sheet: &s,
        }],
        &tr_conn::Options::default(),
    );
    assert!(nl.nets.is_empty(), "nothing has a pin, nothing panics");

    // another name: still a connector, its neighbours untouched
    s.objects[1].text = "OS2".into();
    schdoc::sync_props(&mut s.objects[1]);
    s.objects[1].touch();
    let again = schdoc::write_file_header(&s);
    let back = schdoc::parse_file_header("t.SchDoc", &again).unwrap();
    assert!(back.objects[1].is_off_sheet_connector());
    assert_eq!(back.objects[1].text, "OS2");
    let tail: usize = records[1..].iter().map(|r| rec(r).len()).sum();
    assert_eq!(again[again.len() - tail..], data[data.len() - tail..]);
}

/// The place of a sheet entry (Q-274, measured): set in mil -> `DistanceFromTop`, `DistanceFromTop_Frac1`.
const ENTRY_PLACES: [(f64, Option<&str>, Option<&str>); 9] = [
    (100.0, Some("1"), None),
    (50.0, None, Some("500000")),
    (550.0, Some("5"), Some("500000")),
    (825.0, Some("8"), Some("250000")),
    (1010.0, Some("10"), Some("100000")),
    (1201.0, Some("12"), Some("10000")),
    (1412.5, Some("14"), Some("125000")),
    (1633.3333, Some("16"), Some("333333")),
    (1899.9999, Some("18"), Some("999999")),
];

#[test]
fn sheet_entry_place_has_the_measured_keys() {
    let keys = |o: &tr_model::sch::SchObject| {
        let get = |k: &str| o.props.get(k).map(str::to_string);
        (get("DistanceFromTop"), get("DistanceFromTop_Frac1"))
    };
    let order = |o: &tr_model::sch::SchObject| -> Vec<String> {
        let k = o.props.0.iter().map(|(k, _)| k.clone());
        k.skip_while(|k| k != "Side")
            .take_while(|k| k != "AreaColor")
            .collect()
    };
    for (at, whole, frac) in ENTRY_PLACES {
        let distance = mil(at);
        let want = (whole.map(str::to_string), frac.map(str::to_string));
        let mut want_order = vec!["Side"];
        want_order.extend(whole.map(|_| "DistanceFromTop"));
        want_order.extend(frac.map(|_| "DistanceFromTop_Frac1"));
        want_order.push("Color");
        // a new entry
        let new = schdoc::new::sheet_entry(SchId(1), 1, distance, "A", 0);
        assert_eq!(
            (keys(&new), order(&new)),
            (
                want.clone(),
                want_order.iter().map(|s| s.to_string()).collect()
            ),
            "{at} mil, new"
        );
        assert_eq!(new.radius, distance, "{at} mil read back");
        // an entry moved there from every other place: the same keys in the same order
        for (from, ..) in ENTRY_PLACES {
            let mut o = schdoc::new::sheet_entry(SchId(1), 1, mil(from), "A", 0);
            o.radius = distance;
            schdoc::sync_props(&mut o);
            assert_eq!(
                (keys(&o), order(&o)),
                (want.clone(), order(&new)),
                "{from} -> {at} mil"
            );
        }
    }
}

/// Q-274: the first 100 mil hold no `DistanceFromTop=0`; a stored 0 of an entry that is not moved stays as read.
#[test]
fn a_zero_distance_of_a_sheet_entry_is_not_written_but_kept() {
    let new = schdoc::new::sheet_entry(SchId(1), 0, 0, "A", 0);
    assert_eq!(new.props.get("DistanceFromTop"), None);
    assert_eq!(new.radius, 0);
    let mut p = new.props.clone();
    p.set("DistanceFromTop", "0");
    let mut o = schdoc::object_from_props(1, p.clone());
    o.name = "B".into();
    schdoc::sync_props(&mut o);
    assert_eq!(o.props.get("DistanceFromTop"), Some("0"));
}

/// A damaged distance is bounded: no overflow while reading or when it is added to a place on the sheet.
#[test]
fn a_damaged_sheet_entry_distance_is_bounded() {
    for v in [i64::MAX, i64::MIN] {
        let mut p = schdoc::new::sheet_entry(SchId(1), 0, 0, "A", 0).props;
        p.set("DistanceFromTop", v.to_string());
        p.set("DistanceFromTop_Frac1", v.to_string());
        let o = schdoc::object_from_props(1, p.clone());
        assert_eq!(o.radius.signum(), v.signum());
        assert!(o.radius.checked_mul(4).is_some());
        let mut same = o.clone();
        schdoc::sync_props(&mut same);
        assert_eq!(same.props, p, "the stored values stay");
    }
}

/// Q-400 step 3: a placed Off Sheet Connector is written with the keys, order and values of the measured record (which
/// also has `IndexInSheet`, left out for every new object); a style and an orientation of 0 have no key.
#[test]
fn a_new_off_sheet_connector_has_the_measured_record() {
    let text = |o: &tr_model::sch::SchObject| -> String {
        let keys = o.props.0.iter().filter(|(k, _)| k != "UniqueID");
        keys.map(|(k, v)| format!("|{k}={v}")).collect()
    };
    let at = Point::mil(3500.0, 5000.0);
    let turned = schdoc::new::off_sheet_connector(at, "OS12", 1, 2);
    assert_eq!(
        text(&turned),
        "|RECORD=17|OwnerPartId=-1|Style=1|ShowNetName=T|Location.X=350|Location.Y=500|Orientation=2|Color=255|FontID=1|Text=OS12|IsCrossSheetConnector=T"
    );
    assert_eq!(turned.props.0.last().unwrap().0, "UniqueID");
    assert!(turned.is_off_sheet_connector());
    let plain = schdoc::new::off_sheet_connector(at, "OS1", 0, 0);
    assert_eq!(
        text(&plain),
        "|RECORD=17|OwnerPartId=-1|ShowNetName=T|Location.X=350|Location.Y=500|Color=255|FontID=1|Text=OS1|IsCrossSheetConnector=T"
    );
    // read back as what was placed
    let back = schdoc::object_from_props(5, turned.props.clone());
    assert!(back.is_off_sheet_connector());
    let seen = (back.text.as_str(), back.style, back.orientation, back.color);
    assert_eq!(seen, ("OS12", 1, 2, 255));
    assert_eq!(back.location, at);
}
