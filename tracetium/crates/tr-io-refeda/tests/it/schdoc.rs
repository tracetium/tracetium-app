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

/// Q-349, measured on a part: its Comment reads 2 as locked too, locking writes 3 and unlocking leaves 1. An edit that
/// does not touch the lock keeps the state.
#[test]
fn the_comment_is_locked_by_2_and_3_and_keeps_the_key_when_unlocked() {
    for (state, locked) in [
        (None, false),
        (Some("1"), false),
        (Some("2"), true),
        (Some("3"), true),
    ] {
        let mut p = schdoc::new::parameter(SchId(1), Point::mil(0.0, 0.0), "Comment", "10k").props;
        if let Some(s) = state {
            p.set("ReadOnlyState", s);
        }
        let read = schdoc::object_from_props(9, p);
        assert_eq!(read.locked, locked, "{state:?}");
        let mut o = read.clone();
        o.text = "22k".into();
        schdoc::sync_props(&mut o);
        assert_eq!(o.props.get("ReadOnlyState"), state);
        o.locked = !locked;
        schdoc::sync_props(&mut o);
        let want = if locked { "1" } else { "3" };
        assert_eq!(o.props.get("ReadOnlyState"), Some(want), "{state:?}");
    }
}

/// Q-355: only 3 is the lock. Every other `ReadOnlyState` reads as unlocked and survives an edit of its record; the
/// key of another record kind (a designator carries `ReadOnlyState=1`) is never the lock; records that were not
/// edited stay byte for byte.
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
    ];
    let mut d =
        rec("|HEADER=Protel for Windows - Schematic Capture Binary File Version 5.0|Weight=7");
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
    assert_eq!(states, [Some("3"), Some("1"), Some("2"), None, Some("3")]);
    assert_eq!(back.objects[3].text, "1x");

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
