//! Generated inputs for the public schematic, board and project readers and writers.

use std::fmt::Write;
use tr_io_kicad::{
    libtable, lockfile, pcb_read, pcb_write, prl, rules, rules_write, sch_read, sch_write, sexpr,
    symbols,
};
use tr_model::sch::SchKind;
use tr_model::{BoardBuilder, Point};

fn schematic(version: u32) -> String {
    let mut text = format!("(kicad_sch (version {version}) (paper \"A4\")\n");
    for i in 1..=32 {
        let uuid = format!("10000000-0000-4000-8000-{i:012x}");
        let uuid = if version == 20230121 {
            uuid
        } else {
            format!("\"{uuid}\"")
        };
        writeln!(
            text,
            r#"(label "NET_{i}" (at {} {} 0) (effects (font (size 1 1))) (uuid {uuid}))"#,
            i + 10,
            i + 20,
        )
        .unwrap();
    }
    text.push(')');
    text
}

fn board() -> String {
    let mut text = String::from(
        r#"(kicad_pcb (version 20221018) (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
        (net 1 "TEST_NET")"#,
    );
    for i in 1..=32 {
        writeln!(
            text,
            r#"(segment (start {i} 0) (end {i} 10) (width 0.{:06}) (layer "F.Cu")
            (net 1) (tstamp 10000000-0000-4000-8000-{i:012x}))"#,
            200_000 + i,
        )
        .unwrap();
    }
    text.push(')');
    text
}

#[test]
fn moved_and_renamed_labels_read_back_in_both_dialects() {
    for version in [20230121, 20260306] {
        let input = schematic(version);
        let file = sch_read::read_sch_bytes("generated.kicad_sch", input.into_bytes()).unwrap();
        let mut edited = file.sheet.clone();
        assert_eq!(edited.of_kind(SchKind::NetLabel).count(), 32);
        for (i, label) in edited
            .objects
            .iter_mut()
            .filter(|o| o.kind == SchKind::NetLabel)
            .enumerate()
        {
            label.location = label.location + Point::new((i as i64 + 1) * sch_read::GRID, 0);
            label.text = format!("RENAMED_{i}");
            label.name.clone_from(&label.text);
        }
        let written = sch_write::patch(&file, &edited).unwrap();
        assert_eq!(written.changed, 32, "version {version}");
        let back =
            sch_read::read_sch_bytes("generated.kicad_sch", written.text.into_bytes()).unwrap();
        assert_eq!(back.version, version);
        assert_eq!(back.sheet.objects.len(), edited.objects.len());
        for (actual, expected) in back.sheet.objects.iter().zip(&edited.objects) {
            assert_eq!(
                actual, expected,
                "version {version}, object {:?}",
                expected.id
            );
        }
    }
}

#[test]
fn generated_track_widths_and_added_tracks_read_back() {
    let file = pcb_read::read_pcb_bytes("generated", board().into_bytes()).unwrap();
    assert_eq!(file.board.tracks().len(), 32);
    let mut builder = BoardBuilder::from_board(file.board.clone());
    for (i, track) in file.board.tracks().iter().enumerate() {
        let shift = Point::new(-((i as i64 + 1) * 1000), 3000);
        builder.add_track(
            track.layer,
            track.start + shift,
            track.end + shift,
            track.width + 100,
            track.net,
        );
    }
    let edited = builder.build();
    let written = pcb_write::patch(&file, &edited).unwrap();
    assert_eq!(written.added, 32);
    let back = pcb_read::read_pcb_bytes("generated", written.text.into_bytes()).unwrap();
    let tracks = |board: &tr_model::Board| {
        let mut tracks: Vec<_> = board
            .tracks()
            .iter()
            .map(|t| {
                (
                    t.start.x, t.start.y, t.end.x, t.end.y, t.width, t.layer, t.net,
                )
            })
            .collect();
        tracks.sort_by_key(|t| (t.0, t.1));
        tracks
    };
    assert_eq!(tracks(&back.board), tracks(&edited));
}

#[test]
fn hidden_net_names_read_back_with_json_escaping() {
    let names: Vec<_> = (0..32).map(|i| format!(r#"NET_{i}/"branch"\µ"#)).collect();
    let initial = r#"{"board":{"unrelated":42},"keep":[1,2]}"#;
    let written = prl::patch_hidden_nets(Some(initial), &names).unwrap();
    assert_eq!(prl::hidden_nets(&written).unwrap(), names);
    let json: serde_json::Value = serde_json::from_str(&written).unwrap();
    assert_eq!(json["board"]["unrelated"], 42);
    assert_eq!(json["keep"], serde_json::json!([1, 2]));
}

#[test]
fn readers_handle_truncated_inputs() {
    let schematic = schematic(20260306);
    for n in 0..schematic.len() {
        assert!(sch_read::read_sch_bytes("truncated", schematic.as_bytes()[..n].to_vec()).is_err());
    }

    let board = board();
    for n in 0..board.len() {
        assert!(pcb_read::read_pcb_bytes("truncated", board.as_bytes()[..n].to_vec()).is_err());
    }

    let project = br#"{"net_settings":{"classes":[{"name":"Default","clearance":0.2}]}}"#;
    for n in 0..project.len() {
        let text = std::str::from_utf8(&project[..n]).unwrap();
        assert!(rules::read_project_rules(text).is_err());
    }
}

#[test]
fn readers_handle_seeded_random_bytes() {
    // A fixed seed keeps failures reproducible. Parse errors are valid outcomes.
    let mut state = 0x724d_d093_u32;
    for len in 0..=256 {
        let bytes: Vec<_> = (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state.to_le_bytes()[0]
            })
            .collect();
        let _ = sch_read::read_sch_bytes("random", bytes.clone());
        let _ = pcb_read::read_pcb_bytes("random", bytes.clone());
        let text = String::from_utf8_lossy(&bytes);
        let _ = rules::read_project_rules(&text);
        let _ = prl::hidden_nets(&text);
        check_secondary_readers(&text);
    }
}

#[test]
fn generated_clearances_read_back_after_project_save() {
    let input = r#"{"net_settings":{"classes":[{"name":"Default","clearance":0.2}]},"keep":42}"#;
    let mut input = input.to_string();
    for i in 0..32 {
        let before = rules::read_project_rules(&input).unwrap();
        let clearance = 20_000_100 + i * 100;
        let change = rules_write::KeyChange {
            place: rules_write::Place::Class {
                index: 0,
                name: "Default".into(),
            },
            key: "clearance".into(),
            old: before.classes[0].value("clearance"),
            new: clearance,
            rule: "Clearance_Default".into(),
        };
        let written = rules_write::patch(&input, &[change]).unwrap();
        let mut expected = before.clone();
        expected.classes[0].values[0].1 = clearance;
        assert_eq!(rules::read_project_rules(&written).unwrap(), expected);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&written).unwrap()["keep"],
            42
        );
        input = written;
    }
}

fn check_secondary_readers(text: &str) {
    let _ = lockfile::parse(text);
    for kind in [libtable::LibKind::Symbols, libtable::LibKind::Footprints] {
        let _ = libtable::read_table(kind, text.into(), std::path::Path::new("."), &|_| None);
    }
    if let Ok(doc) = sexpr::Doc::parse(text.into()) {
        for node in &doc.nodes {
            let _ = symbols::read_symbols(node, doc.src());
        }
    }
}

#[test]
fn secondary_readers_handle_truncated_and_structured_inputs() {
    let symbol = r#"(kicad_symbol_lib (version 20231120) (symbol "TEST" (property "Reference" "U") (symbol "TEST_0_1" (rectangle (start 0 0) (end 1 1) (stroke (width 0.1) (type default)) (fill (type none))))))"#;
    let doc = sexpr::Doc::parse(symbol.into()).unwrap();
    assert_eq!(
        symbols::read_symbols(doc.root().unwrap(), doc.src()).len(),
        1
    );
    for (kind, root) in [
        (libtable::LibKind::Symbols, "sym_lib_table"),
        (libtable::LibKind::Footprints, "fp_lib_table"),
    ] {
        let text = format!("({root} (lib (name TEST) (type Native) (uri missing)))");
        assert_eq!(
            libtable::read_table(kind, text.clone(), std::path::Path::new("."), &|_| None)
                .unwrap()
                .len(),
            1
        );
        for n in 0..text.len() {
            check_secondary_readers(&text[..n]);
        }
    }
    let lock = r#"{"hostname":"test-host","username":"test-user"}"#;
    assert_eq!(lockfile::parse(lock).hostname, "test-host");
    for text in [symbol, lock] {
        for n in 0..text.len() {
            check_secondary_readers(&text[..n]);
        }
    }
}
