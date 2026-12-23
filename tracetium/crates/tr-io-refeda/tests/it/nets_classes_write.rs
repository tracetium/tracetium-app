//! QUEUE Q-059 – nets added in the editor (Paste Special › Keep net name) and component class members (Paste
//! Special › Add to component class) are saved: `Nets6` gains records at its end (the file's own net indices stay),
//! `Classes6` component class records get their `M<n>` members rewritten or are appended. Synthetic sample and blank
//! board.
use std::io::Read;
use tr_io_refeda::pcbdoc::read_pcbdoc_bytes;
use tr_io_refeda::pcbwrite::write_pcbdoc;
use tr_model::{mil, mm, Board, BoardBuilder, ComponentClass, Layer, Point};

fn header(bytes: &[u8], name: &str) -> u32 {
    let mut c = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
    let mut s = c.open_stream(name).unwrap();
    let mut v = Vec::new();
    s.read_to_end(&mut v).unwrap();
    u32::from_le_bytes([v[0], v[1], v[2], v[3]])
}

fn save(edited: &Board, template: &[u8], tag: &str) -> Vec<u8> {
    let dir = std::env::temp_dir().join(format!("tr_q059_{}_{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("t.PcbDoc");
    write_pcbdoc(edited, template, &out).unwrap_or_else(|e| panic!("{tag}: {e}"));
    let b = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    b
}

fn sample() -> Vec<u8> {
    // One folder per call: the tests of this file run on parallel threads of ONE process, so a folder named by the
    // process id alone was removed by one test while another was writing its sample into it (Windows desktop run
    // 43292357893: "0 bytes is too small" / "cannot find the path").
    static CALL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = CALL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tr_q059_sample_{}_{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("s.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&p).unwrap();
    let b = std::fs::read(&p).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    b
}

#[test]
fn sample_board_reads_component_classes() {
    let (b, _) = read_pcbdoc_bytes("s", &sample()).unwrap();
    assert_eq!(
        b.component_classes(),
        &[
            ComponentClass {
                name: "All Components".into(),
                members: vec![],
                auto: true
            },
            ComponentClass {
                name: "Passives".into(),
                members: vec!["R1".into()],
                auto: false
            },
            ComponentClass {
                name: "Child".into(),
                members: vec!["R1".into()],
                auto: false
            },
        ]
    );
    assert_eq!(
        b.component_classes_of("R1").collect::<Vec<_>>(),
        ["Passives", "Child"]
    );
    assert!(b.net_classes().is_empty(), "the sample has no net class");
}

#[test]
fn new_net_and_class_members_are_saved() {
    let bytes = sample();
    let (board, _) = read_pcbdoc_bytes("s", &bytes).unwrap();
    let r1 = board
        .components()
        .iter()
        .find(|c| c.designator == "R1")
        .unwrap()
        .clone();
    let mut b = BoardBuilder::from_board(board.clone());
    let new = b.net("NEW_NET");
    b.add_track(
        Layer::Copper(0),
        Point::new(mil(200.0), mil(200.0)),
        Point::new(mil(350.0), mil(200.0)),
        mil(10.0),
        Some(new),
    );
    let mut parts = board.component_parts(r1.id);
    for t in &mut parts.texts {
        if t.role == tr_model::TextRole::Designator && t.text == "R1" {
            t.text = "R2".into();
        }
    }
    let mut c2 = r1.clone();
    c2.designator = "R2".into();
    let id = b.add_component_copy(&c2, &parts);
    let q = |v| tr_model::units::from_refeda(tr_model::units::to_refeda(v));
    b.translate(id, Point::new(q(mm(4.0)), q(mm(2.0))));
    assert!(b.add_to_component_class("Passives", "R2"));
    assert!(b.add_to_component_class("Fresh", "R2"));
    assert!(
        !b.add_to_component_class("All Components", "R2"),
        "never the superclass"
    );
    let edited = b.build();
    let written = save(&edited, &bytes, "sample");
    let (back, _) = read_pcbdoc_bytes("s", &written).unwrap();
    let names: Vec<&str> = back.nets().iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["GND", "SIG", "DP_P", "DP_N", "NEW_NET"]);
    assert_eq!(header(&written, "/Nets6/Header"), 5);
    let t = back.tracks().iter().last().unwrap();
    assert_eq!(back.net_name(t.net), Some("NEW_NET"));
    // the file's own objects keep their nets (indices unchanged)
    let gnd = back.net_by_name("GND").unwrap().id;
    assert!(back.pads().iter().any(|p| p.net == Some(gnd)));
    assert_eq!(
        back.component_classes(),
        &[
            ComponentClass {
                name: "All Components".into(),
                members: vec![],
                auto: true
            },
            ComponentClass {
                name: "Passives".into(),
                members: vec!["R1".into(), "R2".into()],
                auto: false
            },
            ComponentClass {
                name: "Child".into(),
                members: vec!["R1".into()],
                auto: false
            },
            ComponentClass {
                name: "Fresh".into(),
                members: vec!["R2".into()],
                auto: false
            },
        ]
    );
    assert_eq!(header(&written, "/Classes6/Header"), 4);
    // a second save of the read-back board without changes: nothing new
    let again = save(&back, &written, "again");
    let (b2, _) = read_pcbdoc_bytes("s", &again).unwrap();
    assert_eq!(b2.nets().len(), 5);
    assert_eq!(b2.component_classes(), back.component_classes());
}

#[test]
fn blank_board_gets_net_and_class_records() {
    let bytes = tr_io_refeda::blank::blank_pcbdoc_bytes().unwrap();
    let (board, _) = read_pcbdoc_bytes("b", &bytes).unwrap();
    let mut b = BoardBuilder::from_board(board);
    b.net("A");
    b.add_to_component_class("Group", "U1");
    let written = save(&b.build(), &bytes, "blank");
    let (back, _) = read_pcbdoc_bytes("b", &written).unwrap();
    assert_eq!(
        back.nets()
            .iter()
            .map(|n| n.name.as_str())
            .collect::<Vec<_>>(),
        ["A"]
    );
    assert_eq!(back.component_classes()[0].members, vec!["U1".to_string()]);
}

#[test]
fn removing_a_class_member_is_refused_not_lost() {
    let bytes = sample();
    let (board, _) = read_pcbdoc_bytes("s", &bytes).unwrap();
    let mut j = serde_json::to_value(&board).unwrap();
    j["component_classes"][1]["name"] = serde_json::json!("Renamed");
    let edited: Board = serde_json::from_value(j).unwrap();
    let dir = std::env::temp_dir().join(format!("tr_q059_ref_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let r = write_pcbdoc(&edited, &bytes, &dir.join("t.PcbDoc"));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(r.is_err(), "renaming a class is not saved yet");
}
