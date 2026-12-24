//! Our own IDs, the assembly document and its text file.
//!
//! `data/assembly_v1.TrMbd` is the canonical text of the document [`built`] makes, written out by hand rules
//! (not by this crate), so it also pins the byte form of format version 1. `data/assembly_v1_shuffled.TrMbd` is
//! the same document with lists, keys, pins and pairs in another order and no white space.

use std::collections::BTreeSet;

use tr_model::assembly::{
    check_block, pin_order, Assembly, AssemblyError, ConnectionKind, ErrorKind, SideUp, Transform,
    BLOCK_LIMIT,
};
use tr_model::assembly_file::Limits;
use tr_model::our_id::{self, IdError, IdKind, IdSource, OsIds, OurId, SeededIds};

const CANONICAL: &str = include_str!("../data/assembly_v1.TrMbd");
const SHUFFLED: &str = include_str!("../data/assembly_v1_shuffled.TrMbd");

const ONE: i64 = 1_000_000_000;
const MB1: &str = "brd_762d5772c5427ff8eb27dbc93914dae5";
const MB2: &str = "brd_8f8eff4efc8bfb4a355c38108b715be5";
const J1_MB1: &str = "con_65567921572fa01b53ee3479065d8244";
const J1_MB2: &str = "con_1faffadc3bcaaf0e5ef8c2ee8f6ea494";
const X2_MB3: &str = "con_1b6178a12e90715db248943e0d9d2495";

/// The three-board sample, made through the public API with seeded IDs.
fn built() -> Assembly {
    let mut ids = SeededIds::new(215);
    let mut asm = Assembly::new("Demo \"A\" – systém", &mut ids).unwrap();
    let b1 = asm
        .add_board(&mut ids, "main/Main.PrjPcb", "Main.PcbDoc")
        .unwrap();
    let b2 = asm
        .add_board(&mut ids, "io/IO.kicad_pro", "IO.kicad_pcb")
        .unwrap();
    let b3 = asm
        .add_board(
            &mut ids,
            "../shared/panel/Panel.PrjPcb",
            "boards/Panel.PcbDoc",
        )
        .unwrap();
    // MB2: 20 mm up, turned 180° about X
    asm.board_mut(b2).unwrap().transform = Transform {
        origin: [0, 0, 2_000_000_000],
        rotation: [[ONE, 0, 0], [0, -ONE, 0], [0, 0, -ONE]],
    };
    // MB3: moved, turned 30° about Z, bottom side up
    let mb3 = asm.board_mut(b3).unwrap();
    mb3.transform = Transform {
        origin: [-1_250_000_000, 4_000_000_000, 0],
        rotation: [
            [866_025_404, -500_000_000, 0],
            [500_000_000, 866_025_404, 0],
            [0, 0, ONE],
        ],
    };
    mb3.side_up = SideUp::Bottom;
    let c1 = asm
        .add_connector(&mut ids, b1, "J1", Some("ABCDEFGH"), &["10", "1", "3", "2"])
        .unwrap();
    let c2 = asm
        .add_connector(
            &mut ids,
            b2,
            "J1",
            Some("0a1b2c3d-1111-2222-3333-444455556666"),
            &["1", "2", "3", "4"],
        )
        .unwrap();
    let c3 = asm
        .add_connector(&mut ids, b3, "X2", None, &["A1", "A2", "B1"])
        .unwrap();
    let c4 = asm
        .add_connector(&mut ids, b1, "J7", None, &["1", "2"])
        .unwrap();
    let x1 = asm.connect_direct(&mut ids, c1, c2).unwrap();
    asm.connection_mut(x1)
        .unwrap()
        .set_pin_map(&[("10", "4"), ("1", "1"), ("3", "2"), ("2", "3")])
        .unwrap();
    asm.connect_harness(&mut ids, c3).unwrap();
    asm.connect_direct(&mut ids, c4, c3).unwrap();
    asm
}

fn id(text: &str) -> OurId {
    our_id::parse(text).unwrap()
}

/// The canonical text with one place changed; the place must exist.
fn changed(from: &str, to: &str) -> String {
    assert!(CANONICAL.contains(from), "the sample has no {from:?}");
    CANONICAL.replacen(from, to, 1)
}

fn read_err(text: &str) -> AssemblyError {
    match Assembly::from_text(text) {
        Ok(_) => panic!("the text was accepted"),
        Err(e) => e,
    }
}

/// Reads `text`, expects an error of `kind` at `field`; returns it for more checks.
fn refused(text: &str, kind: ErrorKind, field: &str) -> AssemblyError {
    let e = read_err(text);
    assert_eq!((e.kind, e.field.as_str()), (kind, field), "{e}");
    e
}

// ---------------------------------------------------------------------------------------------------------------
// IDs

#[test]
fn id_text_form_round_trips_and_names_its_kind() {
    let mut ids = SeededIds::new(7);
    for kind in IdKind::ALL {
        let made = our_id::mint(kind, &mut ids);
        let text = made.to_string();
        assert_eq!(text.len(), kind.prefix().len() + 1 + 32);
        assert!(text.starts_with(&format!("{}_", kind.prefix())));
        assert_eq!(our_id::parse(&text), Ok(made));
        assert_eq!(our_id::parse_kind(&text, kind), Ok(made));
        assert_eq!(made.kind(), kind);
        assert_eq!(format!("{made:?}"), text);
    }
    // leading zeros are kept: always 32 digits
    assert_eq!(
        id("brd_00000000000000000000000000000001").to_string(),
        "brd_00000000000000000000000000000001"
    );
}

#[test]
fn power_network_ids_have_their_own_stored_prefixes() {
    let hex = "0123456789abcdef0123456789abcdef";
    for (prefix, kind) in [
        ("pdn", IdKind::PowerNetwork),
        ("prl", IdKind::PowerRail),
        ("pdv", IdKind::PowerDevice),
    ] {
        assert_eq!(kind.prefix(), prefix);
        assert_eq!(id(&format!("{prefix}_{hex}")).kind(), kind);
    }
}

#[test]
fn parse_rejects_ids_of_other_tools_and_integers() {
    // the forms of imported files and of the engine: 8 upper case letters, a dashed UUID, an integer
    for foreign in [
        "ABCDEFGH",
        "0a1b2c3d-1111-2222-3333-444455556666",
        "12345",
        "0",
    ] {
        assert_eq!(our_id::parse(foreign), Err(IdError::Form), "{foreign}");
    }
    let hex = "0123456789abcdef0123456789abcdef";
    for bad in [
        String::new(),
        "brd".to_string(),
        "brd_".to_string(),
        format!("brd-{hex}"),
        format!("brd_{}", &hex[1..]),          // 31 digits
        format!("brd_{hex}0"),                 // 33 digits
        format!("brd_{}", hex.to_uppercase()), // upper case digits
        format!("BRD_{hex}"),                  // upper case prefix
        format!("b_{hex}"),                    // prefix too short
        format!("board_{hex}"),                // prefix too long
        format!("brd_{}g", &hex[1..]),         // not a hex digit
        format!("brd_+{}", &hex[1..]),         // a sign is not a digit
        format!(" brd_{hex}"),
        format!("brd_{hex} "),
        format!("brd_{hex}\n"),
        format!("brď_{hex}"),
    ] {
        assert_eq!(our_id::parse(&bad), Err(IdError::Form), "{bad:?}");
    }
    assert_eq!(
        our_id::parse(&format!("xyz_{hex}")),
        Err(IdError::UnknownKind)
    );
    assert_eq!(
        our_id::parse_kind(&format!("con_{hex}"), IdKind::Board),
        Err(IdError::WrongKind {
            expected: IdKind::Board,
            found: IdKind::Connector
        })
    );
}

#[test]
fn a_hundred_thousand_minted_ids_are_all_different_and_all_parse() {
    fn run(source: &mut dyn IdSource) {
        let mut seen = BTreeSet::new();
        for n in 0..100_000 {
            let kind = IdKind::ALL[n % IdKind::ALL.len()];
            let made = our_id::mint(kind, source);
            let text = made.to_string();
            assert_eq!(our_id::parse_kind(&text, kind), Ok(made));
            assert!(seen.insert(text), "an ID was minted twice");
        }
        assert_eq!(seen.len(), 100_000);
    }
    run(&mut SeededIds::new(0));
    run(&mut SeededIds::new(u64::MAX));
    run(&mut OsIds);
}

#[test]
fn seeded_ids_repeat_and_the_system_source_does_not() {
    let take = |source: &mut dyn IdSource| -> Vec<OurId> {
        (0..4)
            .map(|_| our_id::mint(IdKind::Board, source))
            .collect()
    };
    assert_eq!(take(&mut SeededIds::new(42)), take(&mut SeededIds::new(42)));
    assert_ne!(take(&mut SeededIds::new(42)), take(&mut SeededIds::new(43)));
    assert_ne!(take(&mut OsIds), take(&mut OsIds));
}

#[test]
fn ids_sort_like_their_text() {
    let mut ids = SeededIds::new(3);
    let mut made: Vec<OurId> = (0..200)
        .map(|n| our_id::mint(IdKind::ALL[n % IdKind::ALL.len()], &mut ids))
        .collect();
    made.sort();
    let texts: Vec<String> = made.iter().map(OurId::to_string).collect();
    let mut sorted = texts.clone();
    sorted.sort();
    assert_eq!(texts, sorted);
}

// ---------------------------------------------------------------------------------------------------------------
// the file: canonical bytes

#[test]
fn the_built_sample_writes_the_canonical_bytes() {
    assert_eq!(built().to_text().unwrap(), CANONICAL);
}

#[test]
fn write_read_write_is_byte_identical() {
    let first = built().to_text().unwrap();
    let read = Assembly::from_text(&first).unwrap();
    assert_eq!(read, built());
    assert_eq!(read.to_text().unwrap(), first);
    assert_eq!(Assembly::from_bytes(first.as_bytes()).unwrap(), read);
    // the file as stored reads to the same document too
    assert_eq!(
        Assembly::from_text(CANONICAL).unwrap().to_text().unwrap(),
        CANONICAL
    );
}

#[test]
fn another_order_in_the_file_gives_the_same_document_and_the_writer_restores_the_order() {
    let read = Assembly::from_text(SHUFFLED).unwrap();
    assert_eq!(read, built());
    assert_eq!(read.to_text().unwrap(), CANONICAL);
}

#[test]
fn windows_line_ends_are_read_and_not_written() {
    let read = Assembly::from_text(&CANONICAL.replace('\n', "\r\n")).unwrap();
    assert_eq!(read, built());
    assert!(!read.to_text().unwrap().contains('\r'));
}

#[test]
fn an_empty_assembly_round_trips() {
    let asm = Assembly::new("Empty", &mut SeededIds::new(1)).unwrap();
    let text = asm.to_text().unwrap();
    assert!(text.ends_with("  \"boards\": [],\n  \"connectors\": [],\n  \"connections\": []\n}\n"));
    assert_eq!(Assembly::from_text(&text).unwrap(), asm);
}

#[test]
fn texts_with_quotes_backslashes_and_other_scripts_round_trip() {
    let mut ids = SeededIds::new(9);
    let mut asm = Assembly::new("a \\ b \"c\" / ž 板 🙂", &mut ids).unwrap();
    let b = asm.add_board(&mut ids, "p/x.PrjPcb", "x.PcbDoc").unwrap();
    asm.board_mut(b).unwrap().designator = "MB \"main\"".to_string();
    let text = asm.to_text().unwrap();
    assert!(text.contains(r#""name": "a \\ b \"c\" / ž 板 🙂""#));
    assert_eq!(Assembly::from_text(&text).unwrap(), asm);
    // escapes the writer never produces are still read: \/ and \u pairs
    let escaped = text
        .replace("ž 板 🙂", "\\u017e \\u677f \\ud83d\\ude42")
        .replace(" / ", " \\/ ");
    assert_eq!(Assembly::from_text(&escaped).unwrap(), asm);
}

// ---------------------------------------------------------------------------------------------------------------
// the file: every malformed case is an error naming the field, never a panic

#[test]
fn an_id_of_a_wrong_form_is_refused_with_field_and_line() {
    let e = refused(
        &changed(MB1, "BRD_762D5772C5427FF8EB27DBC93914DAE5"),
        ErrorKind::Id,
        "boards[0].id",
    );
    assert_eq!(e.line, Some(8));
    assert!(e.to_string().starts_with("line 8: boards[0].id: "), "{e}");
    // the forms of other tools in an ID field
    refused(&changed(MB1, "ABCDEFGH"), ErrorKind::Id, "boards[0].id");
    refused(
        &changed(
            "asm_e65f073cd213517948802a2f667f2a6e",
            "0a1b2c3d-1111-2222-3333-444455556666",
        ),
        ErrorKind::Id,
        "id",
    );
    // an integer where an ID text belongs
    refused(
        &changed(&format!("\"{MB1}\""), "17"),
        ErrorKind::Type,
        "boards[0].id",
    );
}

#[test]
fn an_id_with_the_prefix_of_another_kind_is_refused() {
    let e = refused(
        &changed(MB1, "con_762d5772c5427ff8eb27dbc93914dae5"),
        ErrorKind::Id,
        "boards[0].id",
    );
    assert!(
        e.message.contains("'con' ID where a 'brd' ID is required"),
        "{e}"
    );
    refused(&changed("asm_e65f", "brd_e65f"), ErrorKind::Id, "id");
    // a reference of the wrong kind: connection end naming a board
    refused(
        &changed(
            &format!("\"a\": \"{J1_MB1}\""),
            &format!("\"a\": \"{MB1}\""),
        ),
        ErrorKind::Id,
        "connections[0].a",
    );
    refused(
        &changed(
            &format!("\"board\": \"{MB2}\""),
            &format!("\"board\": \"{J1_MB2}\""),
        ),
        ErrorKind::Id,
        "connectors[1].board",
    );
}

#[test]
fn a_repeated_id_is_refused() {
    let e = refused(&changed(MB2, MB1), ErrorKind::DuplicateId, "boards[1].id");
    assert_eq!(e.line, Some(23));
    refused(
        &changed(
            &format!("\"id\": \"{J1_MB2}\""),
            &format!("\"id\": \"{X2_MB3}\""),
        ),
        ErrorKind::DuplicateId,
        "connectors[1].id",
    );
    refused(
        &changed(
            "cnx_13657428371aba93fe732524830cd87f",
            "cnx_009a12463547204234654255ae51bd5f",
        ),
        ErrorKind::DuplicateId,
        "connections[1].id",
    );
}

#[test]
fn a_reference_to_an_object_that_is_not_in_the_file_is_refused() {
    let nobody = "con_00000000000000000000000000000000";
    refused(
        &changed(
            &format!("\"a\": \"{J1_MB1}\""),
            &format!("\"a\": \"{nobody}\""),
        ),
        ErrorKind::UnknownReference,
        "connections[0].a",
    );
    refused(
        &changed(
            &format!("\"b\": \"{J1_MB2}\""),
            &format!("\"b\": \"{nobody}\""),
        ),
        ErrorKind::UnknownReference,
        "connections[0].b",
    );
    refused(
        &changed(
            &format!("\"board\": \"{MB2}\""),
            "\"board\": \"brd_00000000000000000000000000000000\"",
        ),
        ErrorKind::UnknownReference,
        "connectors[1].board",
    );
}

#[test]
fn a_newer_or_impossible_version_is_refused() {
    let e = refused(
        &changed("\"version\": 1", "\"version\": 2"),
        ErrorKind::Version,
        "version",
    );
    assert_eq!(e.line, Some(3));
    assert!(e.message.contains("newer"), "{e}");
    refused(
        &changed("\"version\": 1", "\"version\": 0"),
        ErrorKind::Version,
        "version",
    );
    refused(
        &changed("\"version\": 1", "\"version\": -1"),
        ErrorKind::Version,
        "version",
    );
    refused(
        &changed("\"version\": 1", "\"version\": \"1\""),
        ErrorKind::Type,
        "version",
    );
    refused(
        &changed("\"version\": 1", "\"version\": 1.0"),
        ErrorKind::Type,
        "version",
    );
}

#[test]
fn a_rotation_or_origin_that_is_not_an_integer_is_refused() {
    let e = refused(
        &changed("[866025404, -500000000, 0]", "[866025404.5, -500000000, 0]"),
        ErrorKind::Type,
        "boards[2].transform.rotation[0][0]",
    );
    assert_eq!(e.line, Some(45));
    assert!(
        e.message.contains("integer") && e.message.contains("866025404.5"),
        "{e}"
    );
    refused(
        &changed("[500000000, 866025404, 0]", "[500000000, 8.66025404e8, 0]"),
        ErrorKind::Type,
        "boards[2].transform.rotation[1][1]",
    );
    refused(
        &changed("[0, 0, 2000000000]", "[0, 0, 2000000000.0]"),
        ErrorKind::Type,
        "boards[1].transform.origin[2]",
    );
    refused(
        &changed("[0, 0, 2000000000]", "[0, 0, \"2000000000\"]"),
        ErrorKind::Type,
        "boards[1].transform.origin[2]",
    );
    // an integer too large for 64 bits is not an integer of the format
    refused(
        &changed("[0, 0, 2000000000]", "[0, 0, 9223372036854775808]"),
        ErrorKind::Type,
        "boards[1].transform.origin[2]",
    );
    refused(
        &changed("[0, 0, 2000000000]", "[0, 0]"),
        ErrorKind::Value,
        "boards[1].transform.origin",
    );
}

#[test]
fn a_matrix_that_is_not_a_rotation_is_refused() {
    let field = "boards[1].transform.rotation";
    // a mirror
    refused(
        &changed("[0, 0, -1000000000]", "[0, 0, 1000000000]"),
        ErrorKind::Value,
        field,
    );
    // rows not of length 1
    refused(
        &changed("[0, -1000000000, 0]", "[0, -900000000, 0]"),
        ErrorKind::Value,
        field,
    );
    refused(
        &changed("[0, -1000000000, 0]", "[0, 0, 0]"),
        ErrorKind::Value,
        field,
    );
    // rows not at a right angle
    refused(
        &changed("[0, -1000000000, 0]", "[0, 0, -1000000000]"),
        ErrorKind::Value,
        field,
    );
    // far out of range, also the one value whose absolute value does not fit
    refused(
        &changed("[0, -1000000000, 0]", "[0, -9223372036854775808, 0]"),
        ErrorKind::Value,
        field,
    );
    refused(
        &changed("[0, -1000000000, 0]", "[0, 9223372036854775807, 0]"),
        ErrorKind::Value,
        field,
    );
    // two rows only
    refused(
        &changed("          [0, -1000000000, 0],\n", ""),
        ErrorKind::Value,
        field,
    );
}

#[test]
fn more_than_a_million_entries_in_a_list_is_refused() {
    let mut pins = String::from("\"pins\": [");
    for n in 0..1_000_001 {
        if n > 0 {
            pins.push(',');
        }
        pins.push_str("\"1\"");
    }
    pins.push(']');
    let e = refused(
        &changed("\"pins\": [\"A1\", \"A2\", \"B1\"]", &pins),
        ErrorKind::TooLarge,
        "",
    );
    assert!(e.message.contains("1000000"), "{e}");
    assert!(e.line.is_some(), "{e}");
}

#[test]
fn the_limits_bound_bytes_entries_and_values() {
    let read = |limits: Limits| Assembly::from_text_with(CANONICAL, limits);
    assert!(read(Limits::default()).is_ok());
    let exact = Limits {
        max_bytes: CANONICAL.len(),
        max_entries: 100,
        ..Limits::default()
    };
    assert!(read(exact).is_ok());
    let e = read(Limits {
        max_bytes: CANONICAL.len() - 1,
        ..exact
    })
    .unwrap_err();
    assert_eq!((e.kind, e.line), (ErrorKind::TooLarge, None));
    // keys of one object, entries of one list
    let two = Limits {
        max_entries: 2,
        ..exact
    };
    let e = Assembly::from_text_with("{\"a\": 1, \"b\": 2, \"c\": 3}", two).unwrap_err();
    assert_eq!((e.kind, e.field.as_str()), (ErrorKind::TooLarge, ""));
    assert!(e.message.contains("keys"), "{e}");
    let e = Assembly::from_text_with("{\"a\": [1, 2, 3]}", two).unwrap_err();
    assert_eq!((e.kind, e.field.as_str()), (ErrorKind::TooLarge, ""));
    assert!(e.message.contains("list"), "{e}");
    // 7 entries per list are enough for every list of the sample, 28 values for the whole file are not
    let e = read(Limits {
        max_entries: 7,
        ..exact
    })
    .unwrap_err();
    assert_eq!(e.kind, ErrorKind::TooLarge);
    assert!(e.message.contains("values"), "{e}");
    let big = vec![b' '; Limits::default().max_bytes + 1];
    assert_eq!(
        Assembly::from_bytes(&big).unwrap_err().kind,
        ErrorKind::TooLarge
    );
}

#[test]
fn unknown_repeated_and_missing_keys_are_refused() {
    refused(
        &changed("\"version\": 1,", "\"version\": 1,\n  \"comment\": \"x\","),
        ErrorKind::UnknownField,
        "comment",
    );
    refused(
        &changed(
            "\"side_up\": \"top\"",
            "\"side_up\": \"top\",\n      \"colour\": 3",
        ),
        ErrorKind::UnknownField,
        "boards[0].colour",
    );
    refused(
        &changed(
            "\"origin\": [0, 0, 0],",
            "\"origin\": [0, 0, 0],\n        \"scale\": 1,",
        ),
        ErrorKind::UnknownField,
        "boards[0].transform.scale",
    );
    let e = refused(
        &changed(
            "\"designator\": \"MB1\",",
            "\"designator\": \"MB1\",\n      \"designator\": \"MB9\",",
        ),
        ErrorKind::DuplicateField,
        "boards[0].designator",
    );
    assert_eq!(e.line, Some(10));
    refused(
        &changed("  \"name\": \"Demo \\\"A\\\" – systém\",\n", ""),
        ErrorKind::Missing,
        "name",
    );
    refused(
        &changed("      \"designator\": \"MB2\",\n", ""),
        ErrorKind::Missing,
        "boards[1].designator",
    );
    refused(
        &changed("      \"source_key\": \"ABCDEFGH\",\n", ""),
        ErrorKind::Missing,
        "connectors[3].source_key",
    );
    refused(
        &changed("      \"b\": null,\n", ""),
        ErrorKind::Missing,
        "connections[2].b",
    );
    refused(
        &changed("        \"origin\": [0, 0, 0],\n", ""),
        ErrorKind::Missing,
        "boards[0].transform.origin",
    );
}

#[test]
fn values_the_format_does_not_allow_are_refused() {
    refused(
        &changed(
            "\"format\": \"tracetium-assembly\"",
            "\"format\": \"something-else\"",
        ),
        ErrorKind::Value,
        "format",
    );
    refused(
        &changed("\"side_up\": \"bottom\"", "\"side_up\": \"left\""),
        ErrorKind::Value,
        "boards[2].side_up",
    );
    refused(
        &changed("\"kind\": \"harness\"", "\"kind\": \"cable\""),
        ErrorKind::Value,
        "connections[2].kind",
    );
    refused(
        &changed("\"name\": \"Demo \\\"A\\\" – systém\"", "\"name\": \"\""),
        ErrorKind::Value,
        "name",
    );
    refused(
        &changed("\"name\": \"Demo", "\"name\": \"\\u0007Demo"),
        ErrorKind::Value,
        "name",
    );
    refused(
        &changed("\"designator\": \"MB2\"", "\"designator\": \"MB1\""),
        ErrorKind::Value,
        "boards[1].designator",
    );
    refused(
        &changed("\"designator\": \"MB2\"", "\"designator\": \"\""),
        ErrorKind::Value,
        "boards[1].designator",
    );
    refused(
        &changed("\"designator\": \"X2\"", "\"designator\": \"\""),
        ErrorKind::Value,
        "connectors[0].designator",
    );
    refused(
        &changed("\"source_key\": \"ABCDEFGH\"", "\"source_key\": \"\""),
        ErrorKind::Value,
        "connectors[3].source_key",
    );
    refused(
        &changed("\"source_key\": \"ABCDEFGH\"", "\"source_key\": 5"),
        ErrorKind::Type,
        "connectors[3].source_key",
    );
    // paths: relative, '/' separators
    for bad in [
        "",
        "/abs/Main.PrjPcb",
        "C:/abs/Main.PrjPcb",
        "main\\\\Main.PrjPcb",
        "main//Main.PrjPcb",
        "main/",
    ] {
        refused(
            &changed(
                "\"project\": \"main/Main.PrjPcb\"",
                &format!("\"project\": \"{bad}\""),
            ),
            ErrorKind::Value,
            "boards[0].project",
        );
    }
    refused(
        &changed("\"board\": \"Main.PcbDoc\"", "\"board\": \"/Main.PcbDoc\""),
        ErrorKind::Value,
        "boards[0].board",
    );
    // pins and pin maps
    refused(
        &changed("[\"A1\", \"A2\", \"B1\"]", "[\"A1\", \"A2\", \"A1\"]"),
        ErrorKind::Value,
        "connectors[0].pins",
    );
    refused(
        &changed("[\"A1\", \"A2\", \"B1\"]", "[\"A1\", \"\", \"B1\"]"),
        ErrorKind::Value,
        "connectors[0].pins",
    );
    refused(
        &changed("[\"A1\", \"A2\", \"B1\"]", "[\"A1\", 2, \"B1\"]"),
        ErrorKind::Type,
        "connectors[0].pins[1]",
    );
    refused(
        &changed("[\"A1\", \"A2\", \"B1\"]", "\"A1\""),
        ErrorKind::Type,
        "connectors[0].pins",
    );
    refused(
        &changed("[\"2\", \"3\"]", "[\"1\", \"1\"]"),
        ErrorKind::Value,
        "connections[0].pin_map",
    );
    refused(
        &changed("[\"2\", \"3\"]", "[\"2\", \"3\", \"4\"]"),
        ErrorKind::Value,
        "connections[0].pin_map[1]",
    );
    refused(
        &changed("[\"2\", \"3\"]", "[\"2\", 3]"),
        ErrorKind::Type,
        "connections[0].pin_map[1][1]",
    );
    refused(
        &changed("[\"2\", \"3\"]", "[\"2\", \"\"]"),
        ErrorKind::Value,
        "connections[0].pin_map",
    );
    // connection ends
    refused(
        &changed(&format!("\"b\": \"{J1_MB2}\""), "\"b\": null"),
        ErrorKind::Value,
        "connections[0].b",
    );
    refused(
        &changed(
            &format!("\"b\": \"{J1_MB2}\""),
            &format!("\"b\": \"{J1_MB1}\""),
        ),
        ErrorKind::Value,
        "connections[0].b",
    );
    refused(
        &changed("\"b\": null", &format!("\"b\": \"{J1_MB2}\"")),
        ErrorKind::Value,
        "connections[2].b",
    );
    // lists that are not lists, entries that are not objects
    refused(
        &changed("\"connections\": [", "\"connections\": 3, \"x\": ["),
        ErrorKind::UnknownField,
        "x",
    );
    refused(
        &changed(
            "    {\n      \"id\": \"brd_762d",
            "    7,\n    {\n      \"id\": \"brd_762d",
        ),
        ErrorKind::Type,
        "boards[0]",
    );
}

#[test]
fn text_that_is_not_the_json_of_the_format_is_refused() {
    // text that is not JSON: the error has the line and no field
    for text in [
        String::new(),
        "   \n ".to_string(),
        "{".to_string(),
        "{\"format\"".to_string(),
        "{\"format\":".to_string(),
        "{'format': 1}".to_string(),
        "{\"format\": tru}".to_string(),
        "{\"format\": 01}".to_string(),
        "{\"format\": -}".to_string(),
        "{\"format\": 1.}".to_string(),
        "{\"format\": 1e}".to_string(),
        "{\"format\": \"a\nb\"}".to_string(),
        "{\"format\": \"\\q\"}".to_string(),
        "{\"format\": \"\\u12\"}".to_string(),
        "{\"format\": \"\\ud83d\"}".to_string(),
        "{\"format\": \"\\ude42\"}".to_string(),
        "{\"format\": \"\\ud83d\\u0041\"}".to_string(),
        "{\"format\": \"open}".to_string(),
        "{\"format\": 1,}".to_string(),
        "{\"format\": 1 \"version\": 1}".to_string(),
        "{\"a\": [1 2]}".to_string(),
        "{\"a\": [1,]}".to_string(),
        format!("{CANONICAL}{{}}"),
    ] {
        let e = read_err(&text);
        assert_eq!(
            (e.kind, e.field.as_str()),
            (ErrorKind::Syntax, ""),
            "{text:?}: {e}"
        );
        assert!(e.line.is_some(), "{text:?}");
    }
    // a leading byte order mark is read (an editor may add one); the next save writes none
    let with_mark = Assembly::from_text(&format!("\u{feff}{CANONICAL}")).unwrap();
    assert_eq!(with_mark.to_text().unwrap(), CANONICAL);
    // a JSON value that is not an object has the wrong type
    for text in ["[]", "null"] {
        let e = read_err(text);
        assert_eq!(
            (e.kind, e.field.as_str(), e.line),
            (ErrorKind::Type, "", Some(1)),
            "{text:?}: {e}"
        );
    }
    // nesting deeper than the limit of 8
    let e = read_err("{\"a\":[[[[[[[[[1]]]]]]]]]}");
    assert_eq!(
        (e.kind, e.field.as_str(), e.line),
        (ErrorKind::TooLarge, "", Some(1)),
        "{e}"
    );
    // the line of a syntax error is the line where the reader stops
    let e = read_err(&changed("\"version\": 1,", "\"version\": 1"));
    assert_eq!((e.kind, e.line), (ErrorKind::Syntax, Some(4)), "{e}");
    let e = Assembly::from_bytes(b"{\n\"format\": \"\xff\"}").unwrap_err();
    assert_eq!((e.kind, e.line), (ErrorKind::Syntax, Some(2)));
}

#[test]
fn no_cut_or_damaged_file_panics_or_is_half_read() {
    // every prefix of the file
    for (at, _) in CANONICAL.char_indices() {
        if at < CANONICAL.trim_end().len() {
            assert!(
                Assembly::from_text(&CANONICAL[..at]).is_err(),
                "prefix of {at} bytes"
            );
        }
    }
    // every byte replaced by structure characters, digits and letters: an error or a whole valid document
    let mut accepted = 0;
    for (at, c) in CANONICAL.char_indices() {
        for put in [
            "\"", "{", "}", "[", "]", ",", ":", "0", "-", "x", "\\", "\n", "",
        ] {
            let mut text = String::with_capacity(CANONICAL.len());
            text.push_str(&CANONICAL[..at]);
            text.push_str(put);
            text.push_str(&CANONICAL[at + c.len_utf8()..]);
            if let Ok(asm) = Assembly::from_text(&text) {
                accepted += 1;
                let again = asm.to_text().unwrap();
                assert_eq!(Assembly::from_text(&again).unwrap(), asm);
            }
        }
    }
    // changes inside a name, a path or white space still give a valid document – most others must not
    assert!(accepted > 0);
}

// ---------------------------------------------------------------------------------------------------------------
// the document: IDs persist, invariants hold

#[test]
fn ids_survive_edit_save_reload_and_a_new_order() {
    let mut asm = built();
    let before: Vec<OurId> = asm
        .boards()
        .map(|b| b.id())
        .chain(asm.connectors().map(|c| c.id()))
        .chain(asm.connections().map(|c| c.id()))
        .collect();
    assert_eq!(before.len(), 10);
    let asm_id = asm.id();

    // edit: rename, move, new pins, new pin map
    let mb1 = id(MB1);
    asm.board_mut(mb1).unwrap().designator = "MAIN".to_string();
    asm.board_mut(mb1).unwrap().transform.origin = [1, 2, 3];
    asm.name = "Renamed".to_string();
    asm.connector_mut(id(J1_MB1)).unwrap().designator = "J5".to_string();
    asm.connector_mut(id(J1_MB1))
        .unwrap()
        .set_pins(&["4", "3", "2", "1"])
        .unwrap();
    asm.validate().unwrap();

    // save, reload, save
    let text = asm.to_text().unwrap();
    let reloaded = Assembly::from_text(&text).unwrap();
    assert_eq!(reloaded, asm);
    assert_eq!(reloaded.id(), asm_id);
    let after: Vec<OurId> = reloaded
        .boards()
        .map(|b| b.id())
        .chain(reloaded.connectors().map(|c| c.id()))
        .chain(reloaded.connections().map(|c| c.id()))
        .collect();
    assert_eq!(after, before);
    assert_eq!(reloaded.board(mb1).unwrap().designator, "MAIN");
    assert_eq!(
        reloaded.connector(id(J1_MB1)).unwrap().pins(),
        ["1", "2", "3", "4"]
    );
    assert_eq!(reloaded.connector(id(J1_MB1)).unwrap().board(), mb1);
}

#[test]
fn remove_and_restore_bring_back_the_same_object_and_a_new_object_gets_a_new_id() {
    let mut ids = SeededIds::new(77);
    let mut asm = built();
    let original = asm.clone();

    // a board with connectors and a connector with connections cannot be taken out
    let e = asm.remove_board(id(MB1)).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Referenced);
    assert!(e.message.contains("J1") && e.message.contains("J7"), "{e}");
    assert_eq!(
        asm.remove_connector(id(J1_MB1)).unwrap_err().kind,
        ErrorKind::Referenced
    );
    assert_eq!(asm, original);

    // take out connection → connector, then undo in the reverse order: the same document, the same IDs
    let x1 = id("cnx_009a12463547204234654255ae51bd5f");
    let connection = asm.remove_connection(x1).unwrap();
    let connector = asm.remove_connector(id(J1_MB1)).unwrap();
    assert!(asm.connection(x1).is_none() && asm.connector(id(J1_MB1)).is_none());
    assert_eq!(
        asm.remove_connection(x1).unwrap_err().kind,
        ErrorKind::UnknownReference
    );

    // while it is out, a newly added connector does not get the old ID
    let other = asm
        .add_connector(&mut ids, id(MB1), "J9", None, &["1"])
        .unwrap();
    assert_ne!(other, connector.id());
    asm.remove_connector(other).unwrap();

    // the connection cannot come back before its connector
    assert_eq!(
        asm.restore_connection(connection.clone()).unwrap_err().kind,
        ErrorKind::UnknownReference
    );
    asm.restore_connector(connector.clone()).unwrap();
    asm.restore_connection(connection.clone()).unwrap();
    assert_eq!(asm, original);
    assert_eq!(asm.to_text().unwrap(), CANONICAL);

    // restoring an object that is there is refused
    assert_eq!(
        asm.restore_connector(connector).unwrap_err().kind,
        ErrorKind::DuplicateId
    );
    assert_eq!(
        asm.restore_connection(connection).unwrap_err().kind,
        ErrorKind::DuplicateId
    );

    // a board without connectors: out and back
    let mb = asm.add_board(&mut ids, "x/X.PrjPcb", "X.PcbDoc").unwrap();
    assert_eq!(asm.board(mb).unwrap().designator, "MB4");
    let entry = asm.remove_board(mb).unwrap();
    assert_eq!(asm, original);
    asm.restore_board(entry.clone()).unwrap();
    assert_eq!(asm.board(mb), Some(&entry));
    assert_eq!(asm.restore_board(entry).unwrap_err().kind, ErrorKind::Value); // its designator is taken
}

#[test]
fn new_boards_get_the_next_free_designator_and_start_unplaced() {
    let mut ids = SeededIds::new(5);
    let mut asm = Assembly::new("A", &mut ids).unwrap();
    assert_eq!(asm.id().kind(), IdKind::Assembly);
    let b1 = asm.add_board(&mut ids, "a/A.PrjPcb", "A.PcbDoc").unwrap();
    let b2 = asm.add_board(&mut ids, "a/A.PrjPcb", "A.PcbDoc").unwrap(); // the same project twice is allowed
    let b3 = asm
        .add_board(&mut ids, "b/B.kicad_pro", "B.kicad_pcb")
        .unwrap();
    let names: Vec<&str> = [b1, b2, b3]
        .iter()
        .map(|b| asm.board(*b).unwrap().designator.as_str())
        .collect();
    assert_eq!(names, ["MB1", "MB2", "MB3"]);
    assert_eq!(asm.board(b1).unwrap().transform, Transform::IDENTITY);
    assert_eq!(asm.board(b1).unwrap().side_up, SideUp::Top);
    assert_eq!(b1.kind(), IdKind::Board);
    // a freed number is used again, a user name does not disturb the count
    asm.remove_board(b2).unwrap();
    asm.board_mut(b3).unwrap().designator = "PANEL".to_string();
    assert_eq!(asm.next_board_designator(), "MB2");
    let b4 = asm.add_board(&mut ids, "c/C.PrjPcb", "C.PcbDoc").unwrap();
    assert_eq!(asm.board(b4).unwrap().designator, "MB2");
    assert_eq!(asm.next_board_designator(), "MB3");
    // a bad path adds nothing
    let count = asm.boards().count();
    assert_eq!(
        asm.add_board(&mut ids, "C:\\abs\\X.PrjPcb", "X.PcbDoc")
            .unwrap_err()
            .kind,
        ErrorKind::Value
    );
    assert_eq!(
        asm.add_board(&mut ids, "x/X.PrjPcb", "").unwrap_err().kind,
        ErrorKind::Value
    );
    assert_eq!(asm.boards().count(), count);
}

#[test]
fn a_direct_connection_starts_with_the_one_to_one_pin_map() {
    let mut ids = SeededIds::new(6);
    let mut asm = Assembly::new("A", &mut ids).unwrap();
    let b1 = asm.add_board(&mut ids, "a/A.PrjPcb", "A.PcbDoc").unwrap();
    let b2 = asm.add_board(&mut ids, "b/B.PrjPcb", "B.PcbDoc").unwrap();
    let c1 = asm
        .add_connector(&mut ids, b1, "J1", None, &["3", "1", "2", "SH"])
        .unwrap();
    let c2 = asm
        .add_connector(&mut ids, b2, "P1", None, &["1", "2", "4", "SH"])
        .unwrap();
    let x = asm.connect_direct(&mut ids, c1, c2).unwrap();
    let connection = asm.connection(x).unwrap();
    assert_eq!(connection.kind(), ConnectionKind::Direct);
    assert_eq!((connection.a(), connection.b()), (c1, Some(c2)));
    let pairs: Vec<(&str, &str)> = connection
        .pin_map()
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    assert_eq!(pairs, [("1", "1"), ("2", "2"), ("SH", "SH")]);

    let h = asm.connect_harness(&mut ids, c2).unwrap();
    assert_eq!(asm.connection(h).unwrap().kind(), ConnectionKind::Harness);
    assert_eq!(asm.connection(h).unwrap().b(), None);
    assert!(asm.connection(h).unwrap().pin_map().is_empty());

    // refused: itself, an unknown connector, a board ID in place of a connector, a connector on an unknown board
    let count = asm.connections().count();
    assert_eq!(
        asm.connect_direct(&mut ids, c1, c1).unwrap_err().kind,
        ErrorKind::Value
    );
    let stranger = our_id::mint(IdKind::Connector, &mut ids);
    assert_eq!(
        asm.connect_direct(&mut ids, c1, stranger).unwrap_err().kind,
        ErrorKind::UnknownReference
    );
    assert_eq!(
        asm.connect_direct(&mut ids, stranger, c1).unwrap_err().kind,
        ErrorKind::UnknownReference
    );
    assert_eq!(
        asm.connect_direct(&mut ids, c1, b2).unwrap_err().kind,
        ErrorKind::UnknownReference
    );
    assert_eq!(
        asm.connect_harness(&mut ids, b1).unwrap_err().kind,
        ErrorKind::UnknownReference
    );
    assert_eq!(asm.connections().count(), count);
    assert_eq!(
        asm.add_connector(&mut ids, c1, "J2", None, &["1"])
            .unwrap_err()
            .kind,
        ErrorKind::UnknownReference
    );
    assert_eq!(
        asm.add_connector(&mut ids, b1, "J2", None, &["1", "1"])
            .unwrap_err()
            .kind,
        ErrorKind::Value
    );
    assert_eq!(
        asm.add_connector(&mut ids, b1, "", None, &["1"])
            .unwrap_err()
            .kind,
        ErrorKind::Value
    );
    assert_eq!(
        asm.add_connector(&mut ids, b1, "J2", Some(""), &["1"])
            .unwrap_err()
            .kind,
        ErrorKind::Value
    );
    assert_eq!(asm.connectors().count(), 2);

    // a refused pin map changes nothing
    let connection = asm.connection_mut(x).unwrap();
    assert_eq!(
        connection
            .set_pin_map(&[("1", "2"), ("1", "2")])
            .unwrap_err()
            .kind,
        ErrorKind::Value
    );
    assert_eq!(
        connection.set_pin_map(&[("1", "")]).unwrap_err().kind,
        ErrorKind::Value
    );
    assert_eq!(connection.pin_map().len(), 3);
    // one pin may be mapped to two pins – that is for the assembly check to judge, not a broken document
    connection.set_pin_map(&[("1", "2"), ("1", "1")]).unwrap();
    assert_eq!(connection.pin_map()[0], ("1".to_string(), "1".to_string()));
    asm.validate().unwrap();
}

#[test]
fn an_edit_that_breaks_the_document_is_found_before_writing() {
    type Break = (&'static str, fn(&mut Assembly));
    let breaks: [Break; 6] = [
        ("designator", |a| {
            a.board_mut(id(MB2)).unwrap().designator = "MB1".to_string()
        }),
        ("designator", |a| {
            a.board_mut(id(MB2)).unwrap().designator.clear()
        }),
        ("project", |a| {
            a.board_mut(id(MB2)).unwrap().project = "D:\\x.PrjPcb".to_string()
        }),
        ("transform.rotation", |a| {
            a.board_mut(id(MB2)).unwrap().transform.rotation[0][0] = 5
        }),
        ("designator", |a| {
            a.connector_mut(id(J1_MB2)).unwrap().designator = "J\n1".to_string()
        }),
        ("name", |a| a.name.clear()),
    ];
    for (field, edit) in breaks {
        let mut asm = built();
        edit(&mut asm);
        let e = asm.validate().unwrap_err();
        assert!(e.field.ends_with(field), "{e}");
        assert_eq!((e.kind, e.line), (ErrorKind::Value, None));
        assert_eq!(asm.to_text().unwrap_err(), e);
    }
    let e = {
        let mut asm = built();
        asm.board_mut(id(MB2)).unwrap().designator = "MB1".to_string();
        asm.validate().unwrap_err()
    };
    assert_eq!(e.field, format!("boards[{MB2}].designator"));
}

#[test]
fn transform_check_accepts_rotations_only() {
    assert_eq!(Transform::default(), Transform::IDENTITY);
    assert!(Transform::IDENTITY.check().is_ok());
    let with = |rotation| Transform {
        origin: [0; 3],
        rotation,
    };
    // every 90° turn about Z and a free angle rounded to 1e-9
    assert!(with([[0, -ONE, 0], [ONE, 0, 0], [0, 0, ONE]])
        .check()
        .is_ok());
    assert!(with([[-ONE, 0, 0], [0, -ONE, 0], [0, 0, ONE]])
        .check()
        .is_ok());
    assert!(with([
        [707_106_781, -707_106_781, 0],
        [707_106_781, 707_106_781, 0],
        [0, 0, ONE]
    ])
    .check()
    .is_ok());
    // rounded to 1e-3 only: not a rotation any more
    assert!(with([
        [707_000_000, -707_000_000, 0],
        [707_000_000, 707_000_000, 0],
        [0, 0, ONE]
    ])
    .check()
    .is_err());
    assert!(with([[ONE, 0, 0], [0, ONE, 0], [0, 0, -ONE]])
        .check()
        .is_err());
    assert!(with([[0; 3]; 3]).check().is_err());
    assert!(with([[i64::MIN; 3]; 3]).check().is_err());
    assert!(with([[ONE + 1, 0, 0], [0, ONE, 0], [0, 0, ONE]])
        .check()
        .is_err());
    // any origin is fine
    let far = Transform {
        origin: [i64::MIN, i64::MAX, 0],
        ..Transform::IDENTITY
    };
    assert!(far.check().is_ok());
}

#[test]
fn rotation_row_products_accept_the_tolerance_edge_and_reject_the_next_step() {
    // Same permutation on rows and columns: P R P^T keeps the determinant positive.
    let permutations = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    for axes in permutations {
        let row_a = axes.iter().position(|&a| a == 0).unwrap();
        let row_b = axes.iter().position(|&a| a == 1).unwrap();
        let first = row_a.min(row_b);
        let second = row_a.max(row_b);
        for s in [-1001_i64, -1000, -999, 999, 1000, 1001] {
            let base = [[ONE, s, 0], [0, ONE, 0], [0, 0, ONE]];
            let rotation = axes.map(|i| axes.map(|j| base[i][j]));
            let dot: i128 = rotation[row_a]
                .iter()
                .zip(rotation[row_b])
                .map(|(&a, b)| i128::from(a) * i128::from(b))
                .sum();
            assert_eq!(dot, i128::from(s) * 1_000_000_000);
            // These rows stay well within the length band; only their angle can fail.
            let length_excess = i128::from(s) * i128::from(s);
            assert!(length_excess < 1_000_000_000_000);
            let reason = (s.abs() == 1001).then(|| {
                format!(
                    "rows {} and {} are not at a right angle",
                    first + 1,
                    second + 1
                )
            });
            rotation_edge_through_check_and_reader(rotation, reason.as_deref());
        }
        for t in [999_999_i64, 1_000_000, 1_000_001] {
            let base = [[ONE, t, 0], [-t, ONE, 0], [0, 0, ONE]];
            let rotation = axes.map(|i| axes.map(|j| base[i][j]));
            let dot: i128 = rotation[row_a]
                .iter()
                .zip(rotation[row_b])
                .map(|(&a, b)| i128::from(a) * i128::from(b))
                .sum();
            assert_eq!(dot, 0, "length cases keep the rows at right angles");
            let excess = i128::from(t) * i128::from(t);
            assert_eq!(
                excess,
                match t {
                    999_999 => 999_998_000_001,
                    1_000_000 => 1_000_000_000_000,
                    1_000_001 => 1_000_002_000_001,
                    _ => unreachable!(),
                }
            );
            let reason =
                (t == 1_000_001).then(|| format!("row {} does not have length 1", first + 1));
            rotation_edge_through_check_and_reader(rotation, reason.as_deref());
        }
    }
}

#[test]
fn each_rotation_row_can_be_the_first_length_fault_at_the_tolerance_edge() {
    // One shortened diagonal entry isolates each row's length, including the third row.
    for row in 0..3 {
        for (diagonal, deficit, accepted) in [
            (999_999_500_i64, 999_999_750_000_i128, true),
            (999_999_499, 1_001_999_748_999, false),
        ] {
            let mut rotation = [[ONE, 0, 0], [0, ONE, 0], [0, 0, ONE]];
            rotation[row][row] = diagonal;
            assert_eq!(
                1_000_000_000_000_000_000_i128 - i128::from(diagonal) * i128::from(diagonal),
                deficit
            );
            assert_eq!(deficit <= 1_000_000_000_000, accepted);
            let reason = (!accepted).then(|| format!("row {} does not have length 1", row + 1));
            rotation_edge_through_check_and_reader(rotation, reason.as_deref());
        }
    }
}

/// Exercise the direct check and the public reader independently; accepted matrices round-trip exactly.
fn rotation_edge_through_check_and_reader(rotation: [[i64; 3]; 3], reason: Option<&str>) {
    let transform = Transform {
        origin: [0; 3],
        rotation,
    };
    assert_eq!(
        transform.check(),
        reason.map_or(Ok(()), |s| Err(s.to_string())),
        "{rotation:?}"
    );
    // Substitute hand-built text so the reader cannot depend on the writer accepting the matrix first.
    let original =
        "[1000000000, 0, 0],\n          [0, -1000000000, 0],\n          [0, 0, -1000000000]";
    let replacement = rotation
        .map(|r| format!("[{}, {}, {}]", r[0], r[1], r[2]))
        .join(",\n          ");
    let text = changed(original, &replacement);
    if let Some(reason) = reason {
        let e = refused(&text, ErrorKind::Value, "boards[1].transform.rotation");
        assert_eq!(e.message, reason, "{rotation:?}: {e}");
    } else {
        let read = Assembly::from_text(&text).unwrap();
        assert_eq!(read.board(id(MB2)).unwrap().transform.rotation, rotation);
        let written = read.to_text().unwrap();
        assert_eq!(Assembly::from_text(&written).unwrap(), read);
        assert_eq!(
            Assembly::from_text(&written).unwrap().to_text().unwrap(),
            written
        );
    }
}

#[test]
fn pins_are_ordered_by_number_then_text() {
    let mut pins = vec![
        "10", "2", "1", "A10", "A2", "B1", "A1", "02", "SH", "1A", "1",
    ];
    pins.sort_by(|a, b| pin_order(a, b));
    assert_eq!(
        pins,
        ["1", "1", "1A", "02", "2", "10", "A1", "A2", "A10", "B1", "SH"]
    );
    use std::cmp::Ordering::{Equal, Greater, Less};
    assert_eq!(pin_order("7", "7"), Equal);
    assert_eq!(pin_order("", "1"), Less);
    assert_eq!(pin_order("A", "A1"), Less);
    assert_eq!(
        pin_order("99999999999999999999999999", "100000000000000000000000000"),
        Less
    );
    assert_eq!(pin_order("b", "B"), Greater);
    // antisymmetric over a mixed set
    let set = ["1", "01", "001", "1a", "a1", "a01", "a", "", "10", "9"];
    for a in set {
        for b in set {
            assert_eq!(pin_order(a, b), pin_order(b, a).reverse(), "{a:?} {b:?}");
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// the assembly's own harness libraries (QUEUE Q-258, Q-216 spec §5.7 / §6)

/// The canonical sample with a harness library list after `name`.
fn with_libraries(list: &str) -> String {
    changed(
        "  \"boards\": [\n",
        &format!("  \"harness_libraries\": [{list}],\n  \"boards\": [\n"),
    )
}

#[test]
fn harness_libraries_round_trip_in_the_users_order() {
    let mut asm = built();
    asm.set_harness_libraries(&["libs/zeta.TrHlib", "../shared/alpha.TrHlib", "b.TrHlib"])
        .unwrap();
    let text = asm.to_text().unwrap();
    // written after `name`, on one line, in the given order (not sorted)
    let expected = with_libraries(r#""libs/zeta.TrHlib", "../shared/alpha.TrHlib", "b.TrHlib""#);
    assert_eq!(text, expected);
    let read = Assembly::from_text(&text).unwrap();
    assert_eq!(
        read.harness_libraries(),
        ["libs/zeta.TrHlib", "../shared/alpha.TrHlib", "b.TrHlib"]
    );
    assert_eq!(read, asm);
    assert_eq!(read.to_text().unwrap(), text);
}

#[test]
fn harness_libraries_absent_or_empty_read_as_none_and_are_not_written() {
    // a file without the key (every file written before Q-258) keeps its bytes
    let read = Assembly::from_text(CANONICAL).unwrap();
    assert!(read.harness_libraries().is_empty());
    assert_eq!(read.to_text().unwrap(), CANONICAL);
    // `[]` is the same document; the writer leaves the key out
    let read = Assembly::from_text(&with_libraries("")).unwrap();
    assert!(read.harness_libraries().is_empty());
    assert_eq!(read, built());
    assert_eq!(read.to_text().unwrap(), CANONICAL);
    // the key may stand anywhere in the object
    let moved = CANONICAL.replacen(
        "\n}\n",
        ",\n  \"harness_libraries\": [\"a.TrHlib\"]\n}\n",
        1,
    );
    let read = Assembly::from_text(&moved).unwrap();
    assert_eq!(read.harness_libraries(), ["a.TrHlib"]);
    assert_eq!(read.to_text().unwrap(), with_libraries(r#""a.TrHlib""#));
}

#[test]
fn bad_harness_library_lists_are_refused_with_field_and_line() {
    let line = |text: &str| {
        1 + text[..text.find("\"harness_libraries\"").unwrap()]
            .matches('\n')
            .count() as u32
    };
    for (list, why) in [
        (r#""C:/libs/a.TrHlib""#, "drive"),
        (r#""libs\\a.TrHlib""#, "'/'"),
        (r#""/libs/a.TrHlib""#, "empty parts"),
        (r#""libs//a.TrHlib""#, "empty parts"),
        (r#""""#, "empty"),
        (r#""a.TrHlib", "b.TrHlib", "a.TrHlib""#, "listed twice"),
    ] {
        let text = with_libraries(list);
        let e = refused(&text, ErrorKind::Value, "harness_libraries");
        assert!(e.message.contains(why), "{list}: {e}");
        assert_eq!(e.line, Some(line(&text)), "{list}: {e}");
    }
    refused(
        &with_libraries(r#""a.TrHlib", 7"#),
        ErrorKind::Type,
        "harness_libraries[1]",
    );
    refused(
        &changed(
            "  \"boards\": [\n",
            "  \"harness_libraries\": \"a.TrHlib\",\n  \"boards\": [\n",
        ),
        ErrorKind::Type,
        "harness_libraries",
    );
    refused(
        &changed(
            "  \"boards\": [\n",
            "  \"harness_libraries\": [],\n  \"harness_libraries\": [],\n  \"boards\": [\n",
        ),
        ErrorKind::DuplicateField,
        "harness_libraries",
    );
}

#[test]
fn set_harness_libraries_refuses_bad_lists_and_changes_nothing() {
    let mut asm = built();
    asm.set_harness_libraries(&["one.TrHlib"]).unwrap();
    for bad in [
        vec!["a.TrHlib", "a.TrHlib"],
        vec!["C:/a.TrHlib"],
        vec!["x\\a.TrHlib"],
        vec![""],
        vec!["a\tb.TrHlib"],
    ] {
        let e = asm.set_harness_libraries(&bad).unwrap_err();
        assert_eq!(
            (e.kind, e.field.as_str()),
            (ErrorKind::Value, "harness_libraries"),
            "{bad:?}"
        );
        assert_eq!(asm.harness_libraries(), ["one.TrHlib"], "{bad:?}");
    }
    asm.set_harness_libraries(&[]).unwrap();
    assert_eq!(asm.to_text().unwrap(), CANONICAL);
}

/// A list as long as the format allows is checked in one pass: comparing every path with all earlier ones takes hours
/// here, so the limit of a minute says nothing about the machine.
#[test]
fn a_harness_library_list_at_the_allowed_length_opens_and_saves() {
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let paths: Vec<String> = (0..1_000_000).rev().map(|n| format!("l/{n}")).collect();
        let list = |paths: &[String]| with_libraries(&format!("\"{}\"", paths.join("\", \"")));
        let text = list(&paths);
        let asm = Assembly::from_text(&text).unwrap();
        let same = asm.harness_libraries() == paths && asm.to_text().unwrap() == text;
        // only the last entry repeats the first one
        let mut twice = paths;
        *twice.last_mut().unwrap() = twice[0].clone();
        done.send((same, read_err(&list(&twice)))).unwrap();
    });
    let (same, e) = wait
        .recv_timeout(std::time::Duration::from_secs(60))
        .expect("the list is checked within a minute");
    assert!(same, "read and written in the same order");
    assert_eq!(
        (e.kind, e.field.as_str()),
        (ErrorKind::Value, "harness_libraries")
    );
    assert_eq!(e.message, "harness library 'l/999999' is listed twice");
}

#[test]
fn the_assemblys_libraries_come_first_in_the_lookup_order() {
    use std::path::{Path, PathBuf};
    let dir = Path::new("work").join("system");
    let mut asm = built();
    asm.set_harness_libraries(&["libs/own.TrHlib", "../shared/common.TrHlib"])
        .unwrap();
    let own = dir.join("libs").join("own.TrHlib");
    let common_pref = Path::new("work").join("shared").join("common.TrHlib");
    let user = Path::new("home").join("user.TrHlib");
    let prefs = vec![
        user.to_string_lossy().to_string(),
        // the same file as the assembly's second entry, written another way: read once, in the assembly's place
        common_pref.to_string_lossy().to_string(),
    ];
    let order: Vec<PathBuf> = asm
        .harness_libraries_in_use(&dir, &prefs)
        .iter()
        .map(PathBuf::from)
        .collect();
    assert_eq!(
        order,
        vec![
            own,
            dir.join("..").join("shared").join("common.TrHlib"),
            user.clone()
        ]
    );
    // without an own list the Preferences list is used as it is
    let plain = built();
    assert_eq!(plain.harness_libraries_in_use(&dir, &prefs), prefs);
    // a Preferences list naming one file twice reads it once
    let twice = vec![prefs[0].clone(), prefs[0].clone()];
    assert_eq!(
        plain.harness_libraries_in_use(&dir, &twice),
        vec![prefs[0].clone()]
    );
    assert!(plain.harness_libraries_in_use(&dir, &[]).is_empty());
}

#[test]
fn damaged_harness_library_lists_never_panic() {
    let base = with_libraries(r#""libs/a.TrHlib", "../b.TrHlib""#);
    let bytes = base.as_bytes();
    let start = base.find("\"harness_libraries\"").unwrap();
    let end = start + base[start..].find('\n').unwrap();
    for cut in start..=end {
        let _ = Assembly::from_bytes(&bytes[..cut]);
        for b in *b"\",][\\0/\n" {
            let mut v = bytes.to_vec();
            v[cut] = b;
            let _ = Assembly::from_bytes(&v);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// block places of the block view (QUEUE Q-215 phase 4b, spec §7e.2)

/// The canonical sample with a block place written in MB1's entry (the first `side_up` of the file).
fn with_block(value: &str) -> String {
    changed(
        "      \"side_up\": \"top\"\n",
        &format!("      \"side_up\": \"top\",\n      \"block\": {value}\n"),
    )
}

#[test]
fn a_block_place_round_trips_and_is_written_last_in_its_entry() {
    let mut asm = built();
    asm.board_mut(id(MB1)).unwrap().block = Some([254_000_000, -508_000_000]);
    let text = asm.to_text().unwrap();
    assert_eq!(text, with_block("[254000000, -508000000]"));
    let read = Assembly::from_text(&text).unwrap();
    assert_eq!(
        read.board(id(MB1)).unwrap().block,
        Some([254_000_000, -508_000_000])
    );
    assert_eq!(read.board(id(MB2)).unwrap().block, None);
    assert_eq!(read, asm);
    assert_eq!(read.to_text().unwrap(), text);
    // the largest place the view accepts, both ways
    for edge in [BLOCK_LIMIT, -BLOCK_LIMIT] {
        asm.board_mut(id(MB1)).unwrap().block = Some([edge, edge]);
        let text = asm.to_text().unwrap();
        assert_eq!(Assembly::from_text(&text).unwrap(), asm);
    }
}

#[test]
fn a_file_without_block_places_keeps_its_bytes() {
    // every file written before the block view existed
    let read = Assembly::from_text(CANONICAL).unwrap();
    assert!(read.boards().all(|b| b.block.is_none()));
    assert_eq!(read.to_text().unwrap(), CANONICAL);
    // a new board entry is not placed
    let mut ids = SeededIds::new(7);
    let mut asm = Assembly::new("Rack", &mut ids).unwrap();
    let b = asm.add_board(&mut ids, "a/A.PrjPcb", "A.PcbDoc").unwrap();
    assert_eq!(asm.board(b).unwrap().block, None);
    assert!(!asm.to_text().unwrap().contains("block"));
    // the key may stand anywhere in its entry; the writer puts it last
    let moved = changed(
        "      \"designator\": \"MB1\",\n",
        "      \"block\": [0, 0],\n      \"designator\": \"MB1\",\n",
    );
    let read = Assembly::from_text(&moved).unwrap();
    assert_eq!(read.board(id(MB1)).unwrap().block, Some([0, 0]));
    assert_eq!(read.to_text().unwrap(), with_block("[0, 0]"));
}

#[test]
fn bad_block_places_are_refused_with_field_and_line() {
    let line = |text: &str| {
        1 + text[..text.find("\"block\"").unwrap()]
            .matches('\n')
            .count() as u32
    };
    for (value, kind, field, why) in [
        (
            "[1]",
            ErrorKind::Value,
            "boards[0].block",
            "found 1 entries",
        ),
        (
            "[1, 2, 3]",
            ErrorKind::Value,
            "boards[0].block",
            "found 3 entries",
        ),
        ("[]", ErrorKind::Value, "boards[0].block", "found 0 entries"),
        ("null", ErrorKind::Type, "boards[0].block", "list"),
        ("\"0, 0\"", ErrorKind::Type, "boards[0].block", "list"),
        ("{}", ErrorKind::Type, "boards[0].block", "list"),
        ("[1.5, 2]", ErrorKind::Type, "boards[0].block[0]", "integer"),
        ("[1, 2e3]", ErrorKind::Type, "boards[0].block[1]", "integer"),
        (
            "[1, \"2\"]",
            ErrorKind::Type,
            "boards[0].block[1]",
            "integer",
        ),
        (
            "[1, null]",
            ErrorKind::Type,
            "boards[0].block[1]",
            "integer",
        ),
        (
            "[1000000000001, 0]",
            ErrorKind::Value,
            "boards[0].block",
            "outside",
        ),
        (
            "[0, -1000000000001]",
            ErrorKind::Value,
            "boards[0].block",
            "outside",
        ),
    ] {
        let text = with_block(value);
        let e = refused(&text, kind, field);
        assert!(e.message.contains(why), "{value}: {e}");
        assert_eq!(e.line, Some(line(&text)), "{value}: {e}");
    }
    refused(
        &changed(
            "      \"side_up\": \"top\"\n",
            "      \"side_up\": \"top\",\n      \"block\": [0, 0],\n      \"block\": [0, 0]\n",
        ),
        ErrorKind::DuplicateField,
        "boards[0].block",
    );
    // the key belongs to a board entry only
    refused(
        &changed(
            "  \"boards\": [\n",
            "  \"block\": [0, 0],\n  \"boards\": [\n",
        ),
        ErrorKind::UnknownField,
        "block",
    );
}

#[test]
fn a_block_place_out_of_range_is_found_before_writing() {
    assert_eq!(BLOCK_LIMIT, 1_000_000_000_000);
    assert!(check_block([BLOCK_LIMIT, -BLOCK_LIMIT]).is_ok());
    assert!(check_block([BLOCK_LIMIT + 1, 0]).is_err());
    assert!(check_block([0, -BLOCK_LIMIT - 1]).is_err());
    assert!(check_block([i64::MIN, i64::MAX]).is_err());
    let mut asm = built();
    asm.board_mut(id(MB2)).unwrap().block = Some([0, BLOCK_LIMIT + 1]);
    let e = asm.validate().unwrap_err();
    assert_eq!(
        (e.kind, e.field.as_str(), e.line),
        (
            ErrorKind::Value,
            format!("boards[{MB2}].block").as_str(),
            None
        )
    );
    assert_eq!(asm.to_text().unwrap_err(), e);
}

#[test]
fn a_removed_board_comes_back_with_its_block_place() {
    let mut ids = SeededIds::new(9);
    let mut asm = Assembly::new("Rack", &mut ids).unwrap();
    let b = asm.add_board(&mut ids, "a/A.PrjPcb", "A.PcbDoc").unwrap();
    asm.board_mut(b).unwrap().block = Some([508_000_000, 254_000_000]);
    let taken = asm.remove_board(b).unwrap();
    assert_eq!(taken.block, Some([508_000_000, 254_000_000]));
    asm.restore_board(taken).unwrap();
    assert_eq!(
        asm.board(b).unwrap().block,
        Some([508_000_000, 254_000_000])
    );
}

#[test]
fn damaged_block_places_never_panic() {
    let base = with_block("[254000000, -508000000]");
    let bytes = base.as_bytes();
    let start = base.find("\"block\"").unwrap();
    let end = start + base[start..].find('\n').unwrap();
    for cut in start..=end {
        let _ = Assembly::from_bytes(&bytes[..cut]);
        for b in *b"\",][-.e9\n" {
            let mut v = bytes.to_vec();
            v[cut] = b;
            let _ = Assembly::from_bytes(&v);
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// phase 5 step (a), spec §7f: turning a placement and reading it as angles

use tr_model::assembly::{check_origin, Axis, PLACEMENT_LIMIT};

/// Every placement quarter turns can reach from the identity.
fn quarter_placements() -> Vec<Transform> {
    let mut found = vec![Transform::IDENTITY];
    let mut next = 0;
    while next < found.len() {
        for axis in Axis::ALL {
            let t = found[next].quarter_turned(axis, 1);
            if !found.contains(&t) {
                found.push(t);
            }
        }
        next += 1;
    }
    found
}

fn near(a: [f64; 3], b: [f64; 3], by: f64) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() <= by)
}

#[test]
fn quarter_turns_reach_exactly_the_24_placements_of_a_box_and_all_are_rotations() {
    let all = quarter_placements();
    assert_eq!(all.len(), 24);
    for t in &all {
        t.check().unwrap();
        assert!(t
            .rotation
            .iter()
            .flatten()
            .all(|v| [0, ONE, -ONE].contains(v)));
        assert_eq!(t.origin, [0, 0, 0]);
    }
}

#[test]
fn four_quarter_turns_are_no_turn_and_negative_turns_go_back() {
    let start = Transform {
        origin: [1, -2, 3],
        rotation: [
            [866_025_404, -500_000_000, 0],
            [500_000_000, 866_025_404, 0],
            [0, 0, ONE],
        ],
    };
    for axis in Axis::ALL {
        assert_eq!(start.quarter_turned(axis, 4), start);
        assert_eq!(start.quarter_turned(axis, 0), start);
        assert_eq!(
            start.quarter_turned(axis, 1).quarter_turned(axis, -1),
            start
        );
        assert_eq!(
            start.quarter_turned(axis, 3),
            start.quarter_turned(axis, -1)
        );
        assert_eq!(
            start.quarter_turned(axis, 2),
            start.quarter_turned(axis, 1).quarter_turned(axis, 1)
        );
        let turned = start.quarter_turned(axis, 1);
        assert_ne!(turned, start);
        assert_eq!(turned.origin, start.origin, "the origin stays");
        turned.check().unwrap();
    }
}

#[test]
fn a_quarter_turn_goes_counter_clockwise_seen_from_the_positive_end_of_its_axis() {
    let turn = |axis| Transform::IDENTITY.quarter_turned(axis, 1);
    assert_eq!(turn(Axis::Z).apply_mm([1.0, 0.0, 0.0]), [0.0, 1.0, 0.0]);
    assert_eq!(turn(Axis::X).apply_mm([0.0, 1.0, 0.0]), [0.0, 0.0, 1.0]);
    assert_eq!(turn(Axis::Y).apply_mm([0.0, 0.0, 1.0]), [1.0, 0.0, 0.0]);
}

#[test]
fn half_a_turn_about_x_twenty_millimetres_up_is_the_sample_placement_bottom_side_up() {
    let mut t = Transform::IDENTITY.quarter_turned(Axis::X, 2);
    t.origin = [0, 0, 2_000_000_000];
    assert_eq!(t.rotation, [[ONE, 0, 0], [0, -ONE, 0], [0, 0, -ONE]]);
    assert_eq!(t.side_up(), SideUp::Bottom);
    assert_eq!(Transform::IDENTITY.side_up(), SideUp::Top);
    // a board on its edge counts as top side up
    assert_eq!(
        Transform::IDENTITY.quarter_turned(Axis::X, 1).side_up(),
        SideUp::Top
    );
    // a point 10 mm along the board's Y and 1.6 mm above its top is below the origin and at −Y
    assert_eq!(t.apply_mm([5.0, 10.0, 1.6]), [5.0, -10.0, 20.0 - 1.6]);
}

#[test]
fn angles_of_every_quarter_placement_are_whole_and_give_the_same_matrix_again() {
    for t in quarter_placements() {
        let a = t.angles();
        for v in a {
            assert!(
                [-90.0, 0.0, 90.0, 180.0].contains(&v),
                "{a:?} of {:?}",
                t.rotation
            );
        }
        assert_eq!(
            Transform::rotation_of_angles(a).unwrap(),
            t.rotation,
            "{a:?}"
        );
    }
}

#[test]
fn angles_are_x_first_then_y_then_z() {
    let of = |a| Transform::rotation_of_angles(a).unwrap();
    let id = Transform::IDENTITY;
    assert_eq!(of([0.0, 0.0, 0.0]), id.rotation);
    assert_eq!(of([90.0, 0.0, 0.0]), id.quarter_turned(Axis::X, 1).rotation);
    assert_eq!(
        of([0.0, -90.0, 0.0]),
        id.quarter_turned(Axis::Y, -1).rotation
    );
    assert_eq!(
        of([0.0, 0.0, 270.0]),
        id.quarter_turned(Axis::Z, 3).rotation
    );
    assert_eq!(
        of([360.0, -720.0, 180.0]),
        id.quarter_turned(Axis::Z, 2).rotation
    );
    assert_eq!(
        of([90.0, 0.0, 90.0]),
        id.quarter_turned(Axis::X, 1)
            .quarter_turned(Axis::Z, 1)
            .rotation
    );
    assert_ne!(
        of([90.0, 0.0, 90.0]),
        id.quarter_turned(Axis::Z, 1)
            .quarter_turned(Axis::X, 1)
            .rotation
    );
    // the sample's MB3: 30° about Z
    assert_eq!(
        of([0.0, 0.0, 30.0]),
        [
            [866_025_404, -500_000_000, 0],
            [500_000_000, 866_025_404, 0],
            [0, 0, ONE]
        ]
    );
}

#[test]
fn free_angles_give_rotations_and_read_back_as_the_angles_set() {
    let steps = [-167.5, -90.0, -42.25, 0.0, 12.5, 77.0, 90.0, 135.125, 180.0];
    let level = [-77.0, -42.25, 0.0, 12.5, 60.0, 88.0];
    for x in steps {
        for y in level {
            for z in steps {
                let rotation = Transform::rotation_of_angles([x, y, z]).unwrap();
                let t = Transform {
                    origin: [0, 0, 0],
                    rotation,
                };
                t.check().unwrap_or_else(|why| panic!("{x} {y} {z}: {why}"));
                let back = t.angles();
                let same = |a: f64, b: f64| {
                    let d = (a - b).rem_euclid(360.0);
                    d.min(360.0 - d) < 1e-5
                };
                assert!(
                    same(back[0], x) && same(back[1], y) && same(back[2], z),
                    "{x} {y} {z} read back as {back:?}"
                );
                assert!(back.iter().all(|a| *a > -180.0 && *a <= 180.0));
                // set again from what was read: the stored matrix moves by a few 1e-9 at most
                let again = Transform::rotation_of_angles(back).unwrap();
                for (a, b) in again.iter().flatten().zip(rotation.iter().flatten()) {
                    assert!((a - b).abs() <= 200, "{x} {y} {z}: {a} / {b}");
                }
            }
        }
    }
}

#[test]
fn a_board_on_its_nose_reads_with_the_angle_about_z_as_zero_and_the_same_matrix() {
    for (x, y, z) in [(25.0, 90.0, 40.0), (25.0, -90.0, 40.0), (0.0, 90.0, 0.0)] {
        let rotation = Transform::rotation_of_angles([x, y, z]).unwrap();
        let t = Transform {
            origin: [0, 0, 0],
            rotation,
        };
        t.check().unwrap();
        let back = t.angles();
        assert_eq!(back[1], y);
        assert_eq!(back[2], 0.0);
        let again = Transform::rotation_of_angles(back).unwrap();
        for (a, b) in again.iter().flatten().zip(rotation.iter().flatten()) {
            assert!((a - b).abs() <= 2, "{x} {y} {z}: {a} / {b}");
        }
    }
    assert!(near(Transform::IDENTITY.angles(), [0.0, 0.0, 0.0], 0.0));
}

#[test]
fn an_angle_that_is_not_a_number_is_refused_with_its_axis() {
    let why = Transform::rotation_of_angles([0.0, f64::NAN, 0.0]).unwrap_err();
    assert_eq!(why, "the angle about Y is not a number");
    assert!(Transform::rotation_of_angles([f64::INFINITY, 0.0, 0.0]).is_err());
}

#[test]
fn the_origin_the_application_sets_is_within_ten_metres() {
    check_origin([PLACEMENT_LIMIT, -PLACEMENT_LIMIT, 0]).unwrap();
    assert!(check_origin([0, 0, PLACEMENT_LIMIT + 1]).is_err());
    assert!(check_origin([i64::MIN, 0, 0]).is_err());
}
