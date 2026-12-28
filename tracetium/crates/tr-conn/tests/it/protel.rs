//! Protel netlist export: a synthetic round trip.
use super::off_sheet::{Draw, On::*, Project};
use tr_conn::protel::{listed_nets, parse_protel, protel};
use tr_conn::Options;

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
    let t = protel(&listed_nets(&nl, false), &comps);
    assert!(t.starts_with("[\r\nR1\r\nR0603\r\n10k\r\n\r\n\r\n\r\n]\r\n(\r\nGND\r\n"));
    let (c, n) = parse_protel(&t);
    assert_eq!(c, comps);
    assert_eq!(n["GND"], vec!["C1-1".to_string(), "R1-2".to_string()]);
}

/// MEASURED: the reference tool leaves every net of one pin out of its Protel netlist while Allow Single Pin Nets is
/// off, whatever names it, and lists them all with the option on.
#[test]
fn nets_of_one_pin_are_listed_only_with_the_project_option() {
    let parts = Draw::default()
        .part("R1", true, &[Label("LAB")])
        .part("R2", false, &[Power("VP")])
        .part("R3", true, &[Port("PT")])
        .part("R4", true, &[])
        .part("R5", true, &[Label("TWO")])
        .part("R6", true, &[Label("TWO")]);
    let p = Project::one(parts);
    for (key, want) in [
        ("", &["TWO"][..]),
        ("NetlistSinglePinNets=0\r\n", &["TWO"]),
        (
            "NetlistSinglePinNets=1\r\n",
            &["LAB", "NetR3_1", "NetR4_1", "TWO", "VP"],
        ),
    ] {
        let options = Options::from_prjpcb(&format!("[Design]\r\nVersion=1.0\r\n{key}"));
        let nl = p.compile_with(&options);
        let text = protel(&listed_nets(&nl, options.single_pin_nets), &[]);
        let (_, nets) = parse_protel(&text);
        assert_eq!(nets.keys().collect::<Vec<_>>(), want, "{key:?}");
        assert_eq!(nets["TWO"], ["R5-1", "R6-1"]);
    }
}
