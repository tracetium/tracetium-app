//! Harness entries of the assembly file: where they are written, what is refused, plugs and routes.
use tr_model::assembly::{Assembly, ErrorKind};
use tr_model::assembly_harness::{check_point, HarnessUse, MAX_VIA};
use tr_model::harness::HarnessConnector;
use tr_model::our_id::{OurId, SeededIds};

const PLAIN: &str = include_str!("../data/assembly_v1.TrMbd");
const GOLDEN: &str = include_str!("../data/assembly_v1_harness.TrMbd");
const PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/data/assembly_v1_harness.TrMbd"
);

/// The canonical sample with W1 (two ends plugged, a route with two points and one that goes straight) and W2
/// (nothing plugged in). Returns the harness connectors P1, P2, P3 of W1.
fn built() -> (Assembly, OurId, [OurId; 3]) {
    let ids = &mut SeededIds::new(0x77);
    let mut asm = Assembly::from_text(PLAIN).unwrap();
    let cons: Vec<OurId> = asm.connectors().map(|c| c.id()).collect();
    let p = ["P1", "P2", "P3"].map(|d| HarnessConnector::new(ids, d, &["1"]).id);
    let mut w1 = HarnessUse::new(ids, "W1", "cables/Power.TrHar");
    w1.plug(p[0], Some(cons[0]));
    w1.plug(p[1], Some(cons[1]));
    w1.set_route(p[0], p[1], Some(vec![[1, 2, 3], [-40, 50, 60_000_000_000]]));
    w1.set_route(p[2], p[0], Some(vec![]));
    let id = w1.id();
    asm.restore_harness(w1).unwrap();
    let name = asm.next_harness_designator();
    asm.restore_harness(HarnessUse::new(ids, &name, "cables/Power.TrHar"))
        .unwrap();
    (asm, id, p)
}

#[test]
fn harnesses_are_the_last_list_and_a_file_without_them_keeps_its_bytes() {
    let (asm, id, [p1, p2, p3]) = built();
    let text = asm.to_text().unwrap();
    if std::env::var_os("TR_BLESS").is_some() {
        std::fs::write(PATH, &text).unwrap();
    }
    assert_eq!(text, GOLDEN);
    assert_eq!(Assembly::from_text(GOLDEN).unwrap(), asm);
    let (head, _) = GOLDEN.split_once(",\n  \"harnesses\": [").unwrap();
    assert_eq!(format!("{head}\n}}\n"), PLAIN);
    let plain = Assembly::from_text(PLAIN).unwrap();
    assert_eq!(plain.harnesses().count(), 0);
    assert_eq!(plain.to_text().unwrap(), PLAIN);

    let h = asm.harness(id).unwrap();
    assert_eq!(h.designator, "W1");
    assert_eq!(h.route(p1, p2).unwrap()[0], [1, 2, 3]);
    assert_eq!(
        h.route(p2, p1).unwrap()[1],
        [1, 2, 3],
        "the other way round"
    );
    assert_eq!(h.route(p1, p3), Some(vec![]));
    assert_eq!(h.route(p2, p3), None);
    assert_eq!(asm.next_harness_designator(), "W3");
}

#[test]
fn a_connector_a_harness_is_plugged_into_cannot_be_removed() {
    let (mut asm, id, p) = built();
    let con = asm.harness(id).unwrap().ends()[&p[0]];
    for c in asm.connections().map(|c| c.id()).collect::<Vec<_>>() {
        asm.remove_connection(c).unwrap();
    }
    let e = asm.remove_connector(con).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Referenced);
    assert!(e.message.contains("W1 is plugged into it"), "{e}");
    let taken = asm.remove_harness(id).unwrap();
    asm.remove_connector(con).unwrap();
    // and the harness cannot come back without its connector
    let e = asm.restore_harness(taken).unwrap_err();
    assert_eq!(e.kind, ErrorKind::UnknownReference);
}

#[test]
fn a_refused_change_leaves_the_harness_as_it_was() {
    let (mut asm, id, p) = built();
    let before = asm.clone();
    type Break = fn(&mut HarnessUse, [OurId; 3]);
    let cases: [(Break, &str); 8] = [
        (|h, _| h.designator = "W2".into(), "used twice"),
        (|h, _| h.designator = String::new(), "empty"),
        (|h, _| h.file = "../a\\b.TrHar".into(), "'/'"),
        (
            |h, p| {
                let c = h.ends()[&p[0]];
                h.plug(p[2], Some(c));
            },
            "two ends are plugged",
        ),
        (
            |h, p| {
                h.plug(p[2], Some(p[1]));
            },
            "no connector reference",
        ),
        (
            |h, p| h.set_route(p[1], p[1], Some(vec![])),
            "two connectors",
        ),
        (
            |h, p| h.set_route(p[1], p[2], Some(vec![[0; 3]; MAX_VIA + 1])),
            "more than",
        ),
        (
            |h, p| h.set_route(p[1], p[2], Some(vec![[i64::MIN, 0, 0]])),
            "10 000 mm",
        ),
    ];
    for (change, message) in cases {
        let mut h = asm.harness(id).unwrap().clone();
        change(&mut h, p);
        let e = asm.set_harness(h).unwrap_err();
        assert!(e.message.contains(message), "{e}");
        assert_eq!(asm, before);
    }
}

#[test]
fn a_route_point_out_of_range_is_called_outside_with_the_allowed_range() {
    let limit = tr_model::assembly::PLACEMENT_LIMIT;
    assert_eq!(check_point([limit, -limit, 0]), Ok(()));
    for p in [[limit + 1, 0, 0], [0, -limit - 1, 0], [0, 0, i64::MIN]] {
        let why = check_point(p).unwrap_err();
        assert!(why.contains("outside"), "{why}");
        assert!(why.contains("within ±10 000 mm"), "{why}");
        assert!(!why.contains("passes within"), "{why}");
    }
}

#[test]
fn a_file_with_a_bad_harness_is_refused_with_field_and_line() {
    let (_, _, p) = built();
    let end = GOLDEN.find("\"ends\": [\n").unwrap();
    let pair = GOLDEN[end..].lines().nth(1).unwrap();
    for (from, to, kind, field) in [
        (
            "\"W2\"".to_string(),
            "\"W1\"",
            ErrorKind::Value,
            "designator",
        ),
        (
            "\"file\"".into(),
            "\"path\"",
            ErrorKind::UnknownField,
            "path",
        ),
        ("[1, 2, 3]".into(), "[1, 2]", ErrorKind::Value, "via[0]"),
        (
            "[1, 2, 3]".into(),
            "[1, 2, 3.5]",
            ErrorKind::Type,
            "via[0][2]",
        ),
        (
            "[1, 2, 3]".into(),
            "[1, 2, 900000000000000]",
            ErrorKind::Value,
            "routes",
        ),
        (pair.into(), "[],", ErrorKind::Value, "ends[0]"),
        (
            "      \"routes\": []".into(),
            "      \"routes\": null",
            ErrorKind::Type,
            "routes",
        ),
        (
            format!("[\"{}\", \"con_", p[0]),
            "[\"hrn_00000000000000000000000000000001\", \"con_",
            ErrorKind::Id,
            "[0]",
        ),
    ] {
        assert!(GOLDEN.contains(&from), "{from}");
        let e = Assembly::from_text(&GOLDEN.replacen(&from, to, 1)).unwrap_err();
        assert_eq!(e.kind, kind, "{e}");
        assert!(
            e.field.starts_with("harnesses[") && e.field.ends_with(field),
            "{e}"
        );
        assert!(e.line.is_some());
    }
    // one end listed twice, one route listed twice
    let twice = GOLDEN.replacen(pair, &format!("{pair}\n{pair}"), 1);
    let e = Assembly::from_text(&twice).unwrap_err();
    assert!(e.message.contains("listed twice"), "{e}");
    // damage never panics
    for n in 0..GOLDEN.len() {
        let _ = Assembly::from_bytes(&GOLDEN.as_bytes()[..n]);
    }
    let mut s = 0x1357_9BDFu32;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        s as usize
    };
    let from = GOLDEN.find("\"harnesses\"").unwrap();
    for _ in 0..3_000 {
        let mut m = GOLDEN.as_bytes().to_vec();
        let at = from + next() % (m.len() - from);
        if next() % 2 == 0 {
            m[at] = next().to_le_bytes()[0];
        } else {
            let to = (at + next() % 80).min(m.len());
            let part = m[at..to].to_vec();
            m.splice(at..at, part);
        }
        if let Ok(a) = Assembly::from_bytes(&m) {
            assert_eq!(Assembly::from_text(&a.to_text().unwrap()).unwrap(), a);
        }
    }
}
