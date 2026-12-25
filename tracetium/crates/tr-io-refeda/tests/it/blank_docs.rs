//! QUEUE Q-012: blank documents of Add New to Project are writable by the normal savers.

use tr_io_refeda::blank::{blank_pcbdoc_bytes, blank_schdoc_bytes};
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mil, BoardBuilder, Point};

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("tr_blank_{name}_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn track_added_to_a_blank_board_saves_and_reads_back() {
    let dir = tmp("pcb");
    let p = dir.join("PCB1.PcbDoc");
    let bytes = blank_pcbdoc_bytes().unwrap();
    std::fs::write(&p, &bytes).unwrap();
    let (board, _) = read_pcbdoc_bytes("PCB1", &bytes).unwrap();
    let mut b = BoardBuilder::from_board(board);
    b.add_track(
        tr_model::Layer::Copper(0),
        Point::mil(1000.0, 1000.0),
        Point::mil(2000.0, 1000.0),
        mil(10.0),
        None,
    );
    let edited = b.build();
    let st = write_pcbdoc(&edited, &bytes, &p).unwrap();
    assert_eq!(st.added, 1);
    let written = std::fs::read(&p).unwrap();
    let (back, _) = read_pcbdoc_bytes("PCB1", &written).unwrap();
    assert_eq!(back.tracks().len(), 1);
    let t = back.tracks().iter().next().unwrap();
    assert_eq!(t.layer, tr_model::Layer::Copper(0));
    assert_eq!(t.start, Point::mil(1000.0, 1000.0));
    assert_eq!(t.end, Point::mil(2000.0, 1000.0));
    assert_eq!(t.width, mil(10.0));
    assert!(t.net.is_none() && t.component.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wire_added_to_a_blank_sheet_saves_and_reads_back() {
    let dir = tmp("sch");
    let p = dir.join("Sheet1.SchDoc");
    let bytes = blank_schdoc_bytes().unwrap();
    std::fs::write(&p, &bytes).unwrap();
    let mut s = tr_io_refeda::schdoc::read_schdoc_bytes("Sheet1.SchDoc", &bytes).unwrap();
    let n0 = s.objects.len();
    s.objects.push(tr_io_refeda::schdoc::new::wire(&[
        tr_model::units::Point::new(mil(100.0), mil(100.0)),
        tr_model::units::Point::new(mil(500.0), mil(100.0)),
    ]));
    tr_io_refeda::schdoc::write_schdoc(&s, Some(&bytes), &p).unwrap();
    let back = tr_io_refeda::schdoc::read_schdoc(&p).unwrap();
    assert_eq!(back.objects.len(), n0 + 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-428: a new sheet has no `ReferenceZonesOn` key (`T` would switch the zones off) and shows its zones.
#[test]
fn blank_sheet_shows_its_reference_zones() {
    let s =
        tr_io_refeda::schdoc::read_schdoc_bytes("Sheet1.SchDoc", &blank_schdoc_bytes().unwrap())
            .unwrap();
    assert_eq!(s.objects[0].props.get("ReferenceZonesOn"), None);
    assert_eq!(s.reference_zones(), Some((4, 4, mil(200.0))));
}

/// QUEUE Q-428: `ReferenceZonesOn` of an existing sheet is read, never converted: `T`, `F` and no key at all come out
/// of a save – with an edit, with and without the original file – as they went in.
#[test]
fn reference_zones_key_survives_a_save_unchanged() {
    let dir = tmp("sch_zones");
    let blank = blank_schdoc_bytes().unwrap();
    let base = tr_io_refeda::schdoc::read_schdoc_bytes("Sheet1.SchDoc", &blank).unwrap();
    for value in [Some("T"), Some("F"), None] {
        let p = dir.join("Sheet1.SchDoc");
        let mut s = base.clone();
        if let Some(v) = value {
            s.objects[0].props.set("ReferenceZonesOn", v);
            s.objects[0].raw = None;
        }
        tr_io_refeda::schdoc::write_schdoc(&s, None, &p).unwrap();
        let original = std::fs::read(&p).unwrap();
        for template in [Some(original.as_slice()), None] {
            let mut s =
                tr_io_refeda::schdoc::read_schdoc_bytes("Sheet1.SchDoc", &original).unwrap();
            assert_eq!(s.objects[0].props.get("ReferenceZonesOn"), value);
            assert_eq!(s.reference_zones().is_none(), value == Some("T"));
            let record = s.objects[0].raw.clone();
            assert!(record.is_some());
            s.objects.push(tr_io_refeda::schdoc::new::wire(&[
                tr_model::units::Point::new(mil(100.0), mil(100.0)),
                tr_model::units::Point::new(mil(500.0), mil(100.0)),
            ]));
            tr_io_refeda::schdoc::write_schdoc(&s, template, &p).unwrap();
            let back = tr_io_refeda::schdoc::read_schdoc(&p).unwrap();
            assert_eq!(back.objects.len(), 2);
            assert_eq!(back.objects[0].props.get("ReferenceZonesOn"), value);
            assert_eq!(back.objects[0].raw, record, "sheet record byte for byte");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-228: a sheet pin keeps its IEEE symbol keys through a save, also when the pin itself was moved, and an
/// untouched pin keeps its record byte for byte.
#[test]
fn ieee_symbol_keys_of_a_pin_survive_a_save() {
    let dir = tmp("sch_ieee");
    let p = dir.join("Pins.SchDoc");
    let part = "|RECORD=1|LibReference=X|PartCount=2|CurrentPartId=1|Location.X=100|Location.Y=100";
    let pin = "|RECORD=2|OwnerIndex=0|OwnerPartId=1|Location.X=100|Location.Y=100|PinLength=20\
        |PinConglomerate=0|Electrical=4|Symbol_Inner=9|Symbol_InnerEdge=3|Symbol_OuterEdge=1|Symbol_Outer=33|Name=A\
        |Designator=1";
    tr_io_refeda::sample::write_schdoc_records(&p, &[part, pin]).unwrap();
    let original = std::fs::read(&p).unwrap();
    let is_pin = |o: &&mut tr_model::sch::SchObject| o.kind == tr_model::sch::SchKind::Pin;
    for moved in [false, true] {
        let mut s = tr_io_refeda::schdoc::read_schdoc_bytes("Pins.SchDoc", &original).unwrap();
        let o = s.objects.iter_mut().find(is_pin).unwrap();
        let record = o.raw.clone();
        assert!(record.is_some());
        if moved {
            o.location.x += mil(100.0);
            o.touch();
        }
        tr_io_refeda::schdoc::write_schdoc(&s, Some(&original), &p).unwrap();
        let mut back = tr_io_refeda::schdoc::read_schdoc(&p).unwrap();
        let o = back.objects.iter_mut().find(is_pin).unwrap();
        let keys = ["Inner", "InnerEdge", "OuterEdge", "Outer"];
        let values = keys.map(|k| o.props.get_i64(&format!("Symbol_{k}")));
        assert_eq!(values, [Some(9), Some(3), Some(1), Some(33)]);
        assert_eq!(o.raw == record, !moved);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-029: a via and a free string on a blank board (no via / text record to copy) save with the writer's own
/// fresh records and read back with their values; a second save of the written file copies them as templates.
#[test]
fn via_and_string_added_to_a_blank_board_save_and_read_back() {
    let dir = tmp("pcb_via_text");
    let p = dir.join("PCB1.PcbDoc");
    let bytes = blank_pcbdoc_bytes().unwrap();
    std::fs::write(&p, &bytes).unwrap();
    let (board, _) = read_pcbdoc_bytes("PCB1", &bytes).unwrap();
    let mut b = BoardBuilder::from_board(board);
    b.add_via(Point::mil(1500.0, 1200.0), mil(30.0), mil(15.0), None);
    let side = tr_model::Side::Top;
    b.add_text(
        tr_model::Layer::Overlay(side),
        Point::mil(2500.0, 1200.0),
        mil(60.0),
        "Hello",
    );
    let edited = b.build();
    let st = write_pcbdoc(&edited, &bytes, &p).unwrap();
    assert_eq!(st.added, 2);
    let written = std::fs::read(&p).unwrap();
    let (back, _) = read_pcbdoc_bytes("PCB1", &written).unwrap();
    assert_eq!(back.vias().len(), 1);
    let v = back.vias().iter().next().unwrap();
    assert_eq!(v.position, Point::mil(1500.0, 1200.0));
    assert_eq!(v.diameter, mil(30.0));
    assert_eq!(v.hole, mil(15.0));
    assert_eq!((v.from, v.to), (0, 1));
    assert!(v.net.is_none());
    assert_eq!(back.texts().len(), 1);
    let t = back.texts().iter().next().unwrap();
    assert_eq!(t.text, "Hello");
    assert_eq!(t.layer, tr_model::Layer::Overlay(side));
    assert_eq!(t.position, Point::mil(2500.0, 1200.0));
    assert_eq!(t.height, mil(60.0));
    assert_eq!(t.font, tr_model::Font::Stroke);
    assert!(t.component.is_none());

    // second edit of the saved file: the records written above are now the templates
    let mut b2 = BoardBuilder::from_board(back);
    b2.add_via(Point::mil(500.0, 500.0), mil(24.0), mil(12.0), None);
    b2.add_text(
        tr_model::Layer::Overlay(side),
        Point::mil(500.0, 900.0),
        mil(40.0),
        "Two",
    );
    let st2 = write_pcbdoc(&b2.build(), &written, &p).unwrap();
    assert_eq!(st2.added, 2);
    let (back2, _) = read_pcbdoc_bytes("PCB1", &std::fs::read(&p).unwrap()).unwrap();
    assert_eq!(back2.vias().len(), 2);
    assert_eq!(back2.texts().len(), 2);
    assert!(back2
        .vias()
        .iter()
        .any(|v| v.position == Point::mil(500.0, 500.0) && v.diameter == mil(24.0)));
    assert!(back2.texts().iter().any(|t| t.text == "Two"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// QUEUE Q-029 / Q-131: a TrueType string on a blank board (no text record to copy) – until Q-131 the save refused it
/// rather than write a wrong font; now the writer sets the font fields itself (TrueType flag, bold, italic, name),
/// so the string is saved and reads back with its font.
#[test]
fn truetype_string_on_a_blank_board_is_written_with_its_font() {
    let dir = tmp("pcb_tt");
    let p = dir.join("PCB1.PcbDoc");
    let bytes = blank_pcbdoc_bytes().unwrap();
    std::fs::write(&p, &bytes).unwrap();
    let (board, _) = read_pcbdoc_bytes("PCB1", &bytes).unwrap();
    let mut b = BoardBuilder::from_board(board);
    let id = b.add_text(
        tr_model::Layer::Overlay(tr_model::Side::Top),
        Point::mil(1000.0, 1000.0),
        mil(60.0),
        "TT",
    );
    b.text_mut(id).unwrap().font = tr_model::Font::TrueType {
        name: "Arial".into(),
        bold: false,
        italic: false,
    };
    let edited = b.build();
    write_pcbdoc(&edited, &bytes, &p).unwrap();
    let (back, _) = read_pcbdoc_bytes("PCB1", &std::fs::read(&p).unwrap()).unwrap();
    let t = back
        .texts()
        .iter()
        .find(|t| t.text == "TT")
        .expect("the string");
    assert_eq!(
        t.font,
        tr_model::Font::TrueType {
            name: "Arial".into(),
            bold: false,
            italic: false,
        }
    );
    // a barcode string is still refused
    let mut b = BoardBuilder::from_board(back);
    let id = b.add_text(
        tr_model::Layer::Overlay(tr_model::Side::Top),
        Point::mil(500.0, 500.0),
        mil(60.0),
        "BC",
    );
    b.text_mut(id).unwrap().font = tr_model::Font::Barcode {
        kind: "Code39".into(),
    };
    let e = write_pcbdoc(&b.build(), &std::fs::read(&p).unwrap(), &p).unwrap_err();
    assert!(
        e.to_string().contains("free stroke or TrueType string"),
        "{e}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn cfb_stream(file: &[u8], name: &str) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(file)).unwrap();
    let mut d = Vec::new();
    c.open_stream(name).ok()?.read_to_end(&mut d).unwrap();
    Some(d)
}

/// Q-114: a new board starts with the six default rules and a Design Rule Checker options record (a board of the
/// reference is never without rules); an edited rule value and an unticked rule type save and read back, and an
/// unchanged save leaves both sections byte for byte.
#[test]
fn blank_board_has_default_rules_and_checker_options() {
    use tr_model::rule_record::length_text;
    use tr_model::{DrcList, RuleKind, RuleType};
    let dir = tmp("pcb_rules");
    let p = dir.join("PCB1.PcbDoc");
    let bytes = blank_pcbdoc_bytes().unwrap();
    let (board, st) = read_pcbdoc_bytes("PCB1", &bytes).unwrap();
    assert!(!st.drc_options_default);
    let names: Vec<&str> = board
        .rules()
        .iter()
        .filter(|r| !r.is_derived())
        .map(|r| r.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "Clearance",
            "Width",
            "RoutingVias",
            "HoleSize",
            "ShortCircuit",
            "UnRoutedNet"
        ]
    );
    assert!(board
        .rules()
        .iter()
        .filter(|r| !r.is_derived())
        .all(|r| r.priority == 1 && r.enabled));
    // OUR defaults (Q-114 §2.1), reference defaults UNVERIFIED.
    let rule = |name: &str| {
        board
            .rules()
            .iter()
            .find(|r| !r.is_derived() && r.name == name)
            .unwrap()
    };
    assert_eq!(
        rule("Clearance").kind,
        RuleKind::Clearance { gap: mil(10.0) }
    );
    assert_eq!(
        rule("Width").kind,
        RuleKind::Width {
            width: tr_model::Range3 {
                min: mil(10.0),
                preferred: mil(10.0),
                max: mil(10.0),
            }
        }
    );
    match &rule("RoutingVias").kind {
        RuleKind::ViaStyle { diameter, hole } => {
            assert_eq!(diameter.preferred, mil(50.0));
            assert_eq!(hole.preferred, mil(28.0));
        }
        other => panic!("RoutingVias must be a via-style rule, got {other:?}"),
    }
    let rules_data = cfb_stream(&bytes, "/Rules6/Data").unwrap();
    let rules_text = String::from_utf8_lossy(&rules_data);
    for want in [
        "|GAP=10mil|",
        "|MAXLIMIT=10mil|MINLIMIT=10mil|PREFEREDWIDTH=10mil",
        "|HOLEWIDTH=28mil|WIDTH=50mil|",
    ] {
        assert!(rules_text.contains(want), "{want} not in {rules_text}");
    }
    assert_eq!(
        cfb_stream(&bytes, "/Rules6/Header").unwrap(),
        6u32.to_le_bytes()
    );
    let o = board.drc_options();
    assert!(o.in_file());
    // Q-276 (Q-213 G4): the record every measured RefEDA 26 board carries, value for value
    assert_eq!(
        cfb_stream(&bytes, "/Design Rule Checker Options6/Data").unwrap()[4..]
            .split(|&c| c == 0)
            .next()
            .unwrap(),
        tr_io_refeda::sample::blank_drc_options_record().as_bytes()
    );
    assert_eq!(o.ticked(DrcList::Batch, &RuleType::UnRoutedNet), Some(true));
    assert_eq!(o.ticked(DrcList::Batch, &RuleType::Width), Some(true));
    // unchanged: both sections as they were
    write_pcbdoc(&board, &bytes, &p).unwrap();
    let same = std::fs::read(&p).unwrap();
    for s in ["/Rules6/Data", "/Design Rule Checker Options6/Data"] {
        assert_eq!(cfb_stream(&same, s), cfb_stream(&bytes, s), "{s}");
    }
    // Clearance 0.2 mm, Width 0.2 / 0.25 / 1 mm, Batch Un-Routed Net unticked
    let mut b = BoardBuilder::from_board(board);
    let id = |b: &BoardBuilder, n: &str| b.board().rules().iter().find(|r| r.name == n).unwrap().id;
    let (cl, w) = (id(&b, "Clearance"), id(&b, "Width"));
    let mm = |v: f64| mil(v / 0.0254);
    assert!(b.set_rule_param(cl, "GAP", &length_text(mm(0.2))));
    assert!(b.set_rule_param(cl, "GENERICCLEARANCE", &length_text(mm(0.2))));
    assert!(b.set_rule_param(w, "MINLIMIT", &length_text(mm(0.2))));
    assert!(b.set_rule_param(w, "PREFEREDWIDTH", &length_text(mm(0.25))));
    assert!(b.set_rule_param(w, "MAXLIMIT", &length_text(mm(1.0))));
    let mut o = b.board().drc_options().clone();
    assert!(o.set_ticked(DrcList::Batch, &RuleType::UnRoutedNet, false));
    b.set_drc_options(o.clone());
    let edited = b.build();
    let st = write_pcbdoc(&edited, &bytes, &p).unwrap();
    assert_eq!((st.added, st.deleted), (0, 0));
    let written = std::fs::read(&p).unwrap();
    let (back, _) = read_pcbdoc_bytes("PCB1", &written).unwrap();
    assert_eq!(back.drc_options(), &o);
    let r = |n: &str| back.rules().iter().find(|r| r.name == n).unwrap();
    // on the file's length grid of 1e-4 mil: 0.2 mm is stored as 7.874 mil
    assert_eq!(r("Clearance").kind, RuleKind::Clearance { gap: mil(7.874) });
    let text = String::from_utf8_lossy(&cfb_stream(&written, "/Rules6/Data").unwrap()).to_string();
    for want in [
        "|GAP=7.874mil|",
        "|MAXLIMIT=39.3701mil|MINLIMIT=7.874mil|PREFEREDWIDTH=9.8425mil",
    ] {
        assert!(text.contains(want), "{want} not in {text}");
    }
    assert_eq!(
        cfb_stream(&written, "/Rules6/Header").unwrap(),
        6u32.to_le_bytes()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Q-114: a board file without a `Rules6` section (a board of Add New before Q-114; here a probe board) – a rule
/// that has to be saved gets the section added instead of the old refusal.
#[test]
fn a_rule_saved_into_a_board_without_the_rules_section_adds_it() {
    let dir = tmp("pcb_norules");
    let f = dir.join("p1.PcbDoc");
    tr_io_refeda::sample::write_probe_p1(&f, false, true).unwrap();
    let bytes = std::fs::read(&f).unwrap();
    assert!(cfb_stream(&bytes, "/Rules6/Data").is_none());
    let (board, _) = read_pcbdoc_bytes("t", &bytes).unwrap();
    assert_eq!(board.rules().iter().filter(|r| !r.is_derived()).count(), 0);
    let mut b = BoardBuilder::from_board(board);
    let raw: Vec<(String, String)> = tr_io_refeda::sample::clearance_rule(8.0)
        .split('|')
        .skip(1)
        .map(|kv| {
            let (k, v) = kv.split_once('=').unwrap();
            (k.to_string(), v.to_string())
        })
        .collect();
    b.add_rule_record(Some(0), raw);
    let out = dir.join("out.PcbDoc");
    let st = write_pcbdoc(&b.build(), &bytes, &out).unwrap();
    assert_eq!(st.added, 1);
    let written = std::fs::read(&out).unwrap();
    assert_eq!(
        cfb_stream(&written, "/Rules6/Header").unwrap(),
        1u32.to_le_bytes()
    );
    let (back, _) = read_pcbdoc_bytes("t", &written).unwrap();
    let file: Vec<_> = back.rules().iter().filter(|r| !r.is_derived()).collect();
    assert_eq!(file.len(), 1);
    assert_eq!(
        file[0].kind,
        tr_model::RuleKind::Clearance { gap: mil(8.0) }
    );
    let _ = std::fs::remove_dir_all(&dir);
}
