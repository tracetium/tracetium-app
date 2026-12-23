//! Protel netlist export: a synthetic round trip.
use tr_conn::protel::{parse_protel, protel};

#[test]
fn protel_text_round_trips() {
    let mut nl = tr_conn::Netlist::default();
    nl.nets.push(tr_conn::Net {
        name: "GND".into(),
        named: true,
        pins: vec![
            tr_conn::PinRef {
                designator: "R1".into(),
                pin: "2".into(),
                name: "2".into(),
                sheet: "a".into(),
                electrical: None,
                object: None,
            },
            tr_conn::PinRef {
                designator: "C1".into(),
                pin: "1".into(),
                name: "1".into(),
                sheet: "a".into(),
                electrical: None,
                object: None,
            },
        ],
        identifiers: vec![],
        no_erc: false,
    });
    let comps = vec![tr_conn::protel::NetlistComponent {
        designator: "R1".into(),
        footprint: "R0603".into(),
        comment: "10k".into(),
    }];
    let t = protel(&nl, &comps);
    assert!(t.starts_with("[\r\nR1\r\nR0603\r\n10k\r\n\r\n\r\n\r\n]\r\n(\r\nGND\r\n"));
    let (c, n) = parse_protel(&t);
    assert_eq!(c, comps);
    assert_eq!(n["GND"], vec!["C1-1".to_string(), "R1-2".to_string()]);
}
