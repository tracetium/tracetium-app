//! The harness document (`.TrHar`): canonical text, strict reading, the invariants, and the cable between two
//! connectors. The golden file is rewritten by `TR_BLESS=1`; its bytes are the format.
use tr_model::harness::{
    End, Harness, HarnessConnector, Part, Wire, MAX_AREA, MAX_DIAMETER, MAX_LENGTH,
};
use tr_model::our_id::{OurId, SeededIds};
use tr_model::our_json::Limits;
use tr_model::units::mm;

const GOLDEN: &str = include_str!("../data/harness_v1.TrHar");
/// The free end of the sample as the file writes it.
const FREE: &str = "\"to\": {\"mpn\": \"SYN-RING-M3\", \"maker\": \"Synthetic\"}";
const PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/harness_v1.TrHar");

fn end(connector: OurId, pin: &str) -> End {
    End::at(connector, pin)
}

fn part(mpn: &str) -> Part {
    Part {
        mpn: mpn.into(),
        maker: "Synthetic".into(),
    }
}

/// A Y cable: P1 to P2 and P3, two wires in one contact of P1, a wire with a free end.
fn sample() -> Harness {
    let ids = &mut SeededIds::new(0x4A52);
    let mut h = Harness::new("W1 – \"power\" and light", ids);
    h.length = mm(150.0);
    h.note = "synthetic".into();
    let mut p1 = HarnessConnector::new(ids, "P1", &["1", "2", "10", "A3"]);
    p1.mpn = "SYN-H254-04".into();
    p1.maker = "Synthetic".into();
    p1.pins[1].contact = part("SYN-CRIMP-28");
    let p2 = HarnessConnector::new(ids, "P2", &["1", "2"]);
    let p3 = HarnessConnector::new(ids, "P3", &["1", "2"]);
    let mut add = |from, to, signal: &str, colour: &str, area| {
        let mut w = Wire::new(ids, from, to);
        w.signal = signal.into();
        w.colour = colour.into();
        w.area = area;
        h.wires.push(w);
    };
    add(
        end(p1.id, "10"),
        end(p3.id, "2"),
        "LED",
        "white/blue",
        140_000,
    );
    add(end(p1.id, "1"), end(p2.id, "1"), "5V", "red", 350_000);
    add(end(p1.id, "2"), end(p2.id, "2"), "GND", "black", 350_000);
    add(end(p1.id, "2"), end(p3.id, "1"), "GND", "black", 140_000);
    add(end(p1.id, "A3"), End::Free(part("SYN-RING-M3")), "", "", 0);
    h.wires[3].length = mm(220.5);
    h.wires[1].part = part("SYN-WIRE-035-RD");
    h.wires[1].diameter = mm(1.4);
    h.wires[4].note = "to the chassis screw".into();
    h.connectors = vec![p1, p2, p3];
    h
}

fn err(text: &str) -> (String, String) {
    let e = Harness::from_text(text).unwrap_err();
    assert!(e.line.is_some() || !e.path.is_empty(), "{e}");
    (e.path, e.message)
}

#[test]
fn the_sample_writes_the_golden_bytes_and_reads_back() {
    let text = sample().to_text().unwrap();
    if std::env::var_os("TR_BLESS").is_some() {
        std::fs::write(PATH, &text).unwrap();
    }
    assert_eq!(text, GOLDEN);
    let back = Harness::from_text(GOLDEN).unwrap();
    let mut want = sample();
    want.normalize();
    assert_eq!(back, want);
    assert_eq!(back.to_text().unwrap(), GOLDEN);
    // pins keep the user's order, CR LF is read and not written
    let crlf = GOLDEN.replace('\n', "\r\n");
    assert_eq!(Harness::from_bytes(crlf.as_bytes()).unwrap(), want);
}

#[test]
fn the_wire_list_goes_by_connector_and_cavity_with_free_ends_last() {
    let h = sample();
    let list: Vec<(String, Option<String>)> = h
        .wires_in_order()
        .iter()
        .map(|w| (h.end_text(&w.from).unwrap(), h.end_text(&w.to)))
        .collect();
    let want = [
        ("P1.1", Some("P2.1")),
        ("P1.2", Some("P2.2")),
        ("P1.2", Some("P3.1")),
        ("P1.10", Some("P3.2")),
        ("P1.A3", None),
    ];
    assert_eq!(list, want.map(|(a, b)| (a.into(), b.map(String::from))));
    assert_eq!(h.wire_length(&h.wires[3]), Some(mm(220.5)));
    assert_eq!(h.wire_length(&h.wires[0]), Some(mm(150.0)));
    let mut none = h.clone();
    none.length = 0;
    assert_eq!(none.wire_length(&none.wires[0]), None);
}

#[test]
fn a_cable_between_two_connectors_has_a_wire_for_each_joined_pair() {
    let ids = &mut SeededIds::new(3);
    let map = [("1", "3"), ("2", "2"), ("9", "1"), ("3", "9")];
    let h = Harness::between("W2", ids, [&["1", "2", "3"], &["1", "2", "3"]], &map);
    h.validate().unwrap();
    let list: Vec<_> = h
        .wires_in_order()
        .iter()
        .map(|w| [&w.from, &w.to].map(|e| h.end_text(e).unwrap()))
        .collect();
    assert_eq!(list, [["P1.1", "P2.3"], ["P1.2", "P2.2"]]);
    // pin numbers no connector of a harness may have are left out
    let map = [("1", "1"), ("", "2")];
    let h = Harness::between("W3", ids, [&["1", "", "1", "2"], &["1", " ", "2"]], &map);
    h.to_text().unwrap();
    assert_eq!((h.connectors[0].pins.len(), h.wires.len()), (2, 1));
}

#[test]
fn what_breaks_the_document_is_refused_and_never_written() {
    type Break = fn(&mut Harness);
    let cases: [(Break, &str, &str); 18] = [
        (|h| h.name = " ".into(), "name", "empty"),
        (|h| h.length = -1, "length", "outside"),
        (|h| h.length = MAX_LENGTH + 1, "length", "outside"),
        (
            |h| h.connectors[1].designator = "P1".into(),
            "connectors[1].designator",
            "used twice",
        ),
        (
            |h| h.connectors[2].pins[1].number = "1".into(),
            "connectors[2].pins[1].number",
            "listed twice",
        ),
        (
            |h| h.connectors[0].pins[2].number.clear(),
            "connectors[0].pins[2].number",
            "empty",
        ),
        (
            |h| h.connectors[1].id = h.connectors[0].id,
            "connectors[1].id",
            "used twice",
        ),
        (
            |h| h.connectors[1].id = h.wires[0].id,
            "connectors[1].id",
            "'wir' ID",
        ),
        (
            |h| {
                h.connectors.remove(2);
            },
            "wires[0].to",
            "not in the harness",
        ),
        (
            |h| h.wires[1].from = end(h.connectors[0].id, "7"),
            "wires[1].from",
            "no pin \"7\"",
        ),
        (
            |h| h.wires[4].from = h.wires[4].to.clone(),
            "wires[4]",
            "both ends",
        ),
        (
            |h| h.wires[1].to = h.wires[1].from.clone(),
            "wires[1].to",
            "same pin",
        ),
        (
            |h| h.wires[2].area = MAX_AREA + 1,
            "wires[2].area",
            "outside",
        ),
        (
            |h| h.wires[2].colour = "red\n".into(),
            "wires[2].colour",
            "control character",
        ),
        (
            |h| h.connectors[0].pins[1].contact.mpn.push('\t'),
            "connectors[0].pins[1].contact",
            "control character",
        ),
        (
            |h| h.wires[4].to = End::Free(part("a\n")),
            "wires[4].to.mpn",
            "control character",
        ),
        (
            |h| h.wires[1].part.maker.push('\n'),
            "wires[1].maker",
            "control character",
        ),
        (
            |h| h.wires[1].diameter = MAX_DIAMETER + 1,
            "wires[1].diameter",
            "outside",
        ),
    ];
    for (change, path, message) in cases {
        let mut h = sample();
        change(&mut h);
        let e = h.to_text().unwrap_err();
        assert_eq!(e.path, path, "{e}");
        assert!(e.message.contains(message), "{e}");
    }
}

#[test]
fn a_file_that_is_not_a_harness_is_refused_with_the_place() {
    let edit = |from: &str, to: &str| {
        assert!(GOLDEN.contains(from), "{from}");
        GOLDEN.replacen(from, to, 1)
    };
    for (text, path, message) in [
        (
            edit("\"tracetium-harness\"", "\"tracetium-assembly\""),
            "format",
            "is not a harness",
        ),
        (edit("\"version\": 1", "\"version\": 2"), "version", "newer"),
        (
            edit("\"version\": 1", "\"version\": 0"),
            "version",
            "outside",
        ),
        (
            edit("\"tracetium-harness\"", "1"),
            "format",
            "a text is expected",
        ),
        (edit("\"area\": 0", "\"area\": 0.5"), "area", "0.5"),
        (edit("\"area\": 0", "\"area\": -1"), "area", "outside"),
        (edit(FREE, "\"to\": []"), "to", "0 entries"),
        (edit(FREE, "\"to\": 3"), "to", "a free end is expected"),
        (edit(FREE, "\"to\": null, \"to\": null"), "to", "repeated"),
        (edit(FREE, "\"two\": null"), "two", "unknown key"),
        (
            edit(&format!("      {FREE},\n"), ""),
            "",
            "\"to\" is missing",
        ),
        (
            edit("\"mpn\": \"SYN-RING-M3\", ", ""),
            "to",
            "\"mpn\" is missing",
        ),
        (
            edit("\"contact\": \"\"", "\"contact\": 1"),
            "contact",
            "a text is expected",
        ),
        (edit("\"hrn_", "\"hcn_"), "id", "'hcn' ID"),
    ] {
        let (p, m) = err(&text);
        assert!(p.ends_with(path), "{p}: {m}");
        assert!(m.contains(message), "{p}: {m}");
    }
    let small = Limits {
        max_entries: 2,
        ..Limits::default()
    };
    assert!(Harness::from_text_with(GOLDEN, small).is_err());
    assert!(Harness::from_bytes(b"{\xff}")
        .unwrap_err()
        .message
        .contains("UTF-8"));
}

#[test]
fn a_damaged_file_never_panics_and_what_is_read_is_written_back() {
    for n in 0..GOLDEN.len() {
        let _ = Harness::from_bytes(&GOLDEN.as_bytes()[..n]);
    }
    let mut s = 0x9E37_79B9u32;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s as usize
    };
    for _ in 0..5_000 {
        let mut m = GOLDEN.as_bytes().to_vec();
        for _ in 0..1 + next() % 3 {
            let at = next() % m.len();
            match next() % 3 {
                0 => m[at] = next().to_le_bytes()[0],
                1 => {
                    let to = (at + next() % 40).min(m.len());
                    m.drain(at..to);
                }
                _ => {
                    let to = (at + next() % 80).min(m.len());
                    let part = m[at..to].to_vec();
                    m.splice(at..at, part);
                }
            }
            if m.is_empty() {
                break;
            }
        }
        if let Ok(h) = Harness::from_bytes(&m) {
            assert_eq!(Harness::from_text(&h.to_text().unwrap()).unwrap(), h);
        }
    }
}
