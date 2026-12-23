//! The assembly check and the system nets (QUEUE Q-215 phase 4 step (a), spec §5.6, §5.7, §7d): one synthetic
//! case per finding kind, the system nets, the order of the result and the rule for generated net names.

use std::collections::BTreeMap;

use tr_model::assembly::Assembly;
use tr_model::assembly_check::{
    check, is_generated_net_name, system_nets, BoardFacts, Finding, FindingKind, Report, Severity,
    Target,
};
use tr_model::assembly_link::BoardComponent;
use tr_model::our_id::{OurId, SeededIds};
use tr_model::units::{mm, Point};
use tr_model::{Board, Layer, PadShape, Side, SourceLink};

type Boards = BTreeMap<OurId, Result<BoardFacts, String>>;

fn component(designator: &str, key: Option<&str>, pins: &[&str]) -> BoardComponent {
    BoardComponent {
        designator: designator.into(),
        source_key: key.map(str::to_string),
        pins: pins.iter().map(|p| p.to_string()).collect(),
        system_connector: false,
    }
}

/// Facts of a board from (designator, pins) and (designator, pin, net).
fn facts(components: &[(&str, &[&str])], nets: &[(&str, &str, &str)]) -> BoardFacts {
    BoardFacts::new(
        components
            .iter()
            .map(|(d, pins)| component(d, None, pins))
            .collect(),
        nets.iter().copied(),
    )
}

/// The assembly `Rack` with the board entries MB1 and MB2 and a seeded ID source.
struct Rack {
    ids: SeededIds,
    asm: Assembly,
    mb1: OurId,
    mb2: OurId,
    boards: Boards,
}

impl Rack {
    fn new() -> Rack {
        let mut ids = SeededIds::new(11);
        let mut asm = Assembly::new("Rack", &mut ids).unwrap();
        let mb1 = asm.add_board(&mut ids, "a/A.PrjPcb", "A.PcbDoc").unwrap();
        let mb2 = asm
            .add_board(&mut ids, "b/B.kicad_pro", "B.kicad_pcb")
            .unwrap();
        Rack {
            ids,
            asm,
            mb1,
            mb2,
            boards: Boards::new(),
        }
    }

    fn connector(&mut self, board: OurId, designator: &str, pins: &[&str]) -> OurId {
        self.asm
            .add_connector(&mut self.ids, board, designator, None, pins)
            .unwrap()
    }

    fn connect(&mut self, a: OurId, b: OurId) -> OurId {
        self.asm.connect_direct(&mut self.ids, a, b).unwrap()
    }

    fn pairs(&mut self, connection: OurId, pairs: &[(&str, &str)]) {
        self.asm
            .connection_mut(connection)
            .unwrap()
            .set_pin_map(pairs)
            .unwrap();
    }

    fn check(&self) -> Report {
        check(&self.asm, &self.boards)
    }
}

const P3: &[&str] = &["1", "2", "3"];

/// MB1:J1 and MB2:J1, three pins each, joined 1:1; the nets of the two boards as given per pin.
fn joined(nets1: [&str; 3], nets2: [&str; 3]) -> (Rack, OurId, OurId, OurId) {
    let mut r = Rack::new();
    let a = r.connector(r.mb1, "J1", P3);
    let b = r.connector(r.mb2, "J1", P3);
    let c = r.connect(a, b);
    fn rows(nets: [&str; 3]) -> Vec<(&str, &str, &str)> {
        P3.iter().zip(nets).map(|(p, n)| ("J1", *p, n)).collect()
    }
    r.boards
        .insert(r.mb1, Ok(facts(&[("J1", P3)], &rows(nets1))));
    r.boards
        .insert(r.mb2, Ok(facts(&[("J1", P3)], &rows(nets2))));
    (r, a, b, c)
}

fn texts(list: &[&Finding]) -> Vec<String> {
    list.iter().map(|f| f.text.clone()).collect()
}

fn members(report: &Report) -> Vec<Vec<&str>> {
    report
        .system_nets
        .iter()
        .map(|n| n.members.iter().map(String::as_str).collect())
        .collect()
}

#[test]
fn equal_boards_joined_one_to_one_give_no_finding_and_three_system_nets() {
    let (r, ..) = joined(["+5V", "GND", "SIG"], ["+5V", "GND", "SIG"]);
    let report = r.check();
    assert_eq!(report.findings, []);
    assert_eq!(
        members(&report),
        [
            ["MB1:+5V", "MB2:+5V"],
            ["MB1:GND", "MB2:GND"],
            ["MB1:SIG", "MB2:SIG"]
        ]
    );
    let names: Vec<&str> = report.system_nets.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["MB1:+5V", "MB1:GND", "MB1:SIG"]);
    assert_eq!(system_nets(&r.asm, &r.boards), report.system_nets);
    // the same input gives the same result
    assert_eq!(r.check(), report);
}

#[test]
fn a_board_that_was_not_read_is_one_finding_and_joins_nothing() {
    let (mut r, ..) = joined(["+5V", "GND", "SIG"], ["+5V", "GND", "SIG"]);
    r.boards.insert(
        r.mb2,
        Err("board project missing: b/B.kicad_pro".to_string()),
    );
    let report = r.check();
    assert_eq!(report.findings.len(), 1, "{:?}", report.findings);
    let f = &report.findings[0];
    assert_eq!(f.kind, FindingKind::MissingBoard);
    assert_eq!(f.severity, Severity::Error);
    assert_eq!(f.text, "MB2: board project missing: b/B.kicad_pro");
    assert_eq!(f.target, Target::Board(r.mb2));
    // the nets of MB1 still reach the mapped pins; nothing of MB2 is known
    assert_eq!(members(&report), [["MB1:+5V"], ["MB1:GND"], ["MB1:SIG"]]);

    // a board entry the caller says nothing about counts as not read
    r.boards.remove(&r.mb2);
    assert_eq!(
        texts(&r.check().of(FindingKind::MissingBoard)),
        ["MB2: board not read"]
    );
}

#[test]
fn a_connector_that_is_not_on_its_board_is_unresolved() {
    let (mut r, _, b, _) = joined(["+5V", "GND", "SIG"], ["+5V", "GND", "SIG"]);
    r.boards
        .insert(r.mb2, Ok(facts(&[("J7", P3)], &[("J7", "1", "+5V")])));
    let report = r.check();
    let list = report.of(FindingKind::UnresolvedConnector);
    assert_eq!(texts(&list), ["MB2:J1 is not on the board any more"]);
    assert_eq!(list[0].severity, Severity::Error);
    assert_eq!(list[0].target, Target::Connector(b));
    assert_eq!(report.findings.len(), 1, "{:?}", report.findings);
    assert_eq!(members(&report), [["MB1:+5V"], ["MB1:GND"], ["MB1:SIG"]]);
}

#[test]
fn a_renamed_connector_is_followed_by_its_key_and_checked_on_the_board_as_read() {
    let mut r = Rack::new();
    let a = r.connector(r.mb1, "J1", &["1"]);
    let b = r
        .asm
        .add_connector(&mut r.ids, r.mb2, "J3", Some("\\K3"), &["1"])
        .unwrap();
    r.connect(a, b);
    r.boards
        .insert(r.mb1, Ok(facts(&[("J1", &["1"])], &[("J1", "1", "GND")])));
    r.boards.insert(
        r.mb2,
        Ok(BoardFacts::new(
            vec![
                component("J5", Some("\\K3"), &["1"]),
                component("J3", Some("\\OTHER"), &["1"]),
            ],
            [("J5", "1", "0V"), ("J3", "1", "WRONG")],
        )),
    );
    let report = r.check();
    // the net is read at J5 (the key), the row keeps its stored name; nothing is unresolved and nothing is stored
    assert_eq!(
        texts(&report.findings.iter().collect::<Vec<_>>()),
        ["MB1:J1 – MB2:J3: pair 1-1: net names differ (GND / 0V)"]
    );
    assert_eq!(members(&report), [["MB1:GND", "MB2:0V"]]);
    assert_eq!(r.asm.connector(b).unwrap().designator, "J3");
}

#[test]
fn two_references_to_one_component_are_a_duplicate() {
    let mut r = Rack::new();
    let first = r.connector(r.mb1, "J1", P3);
    let second = r.connector(r.mb1, "J1", P3);
    r.connector(r.mb1, "J2", P3);
    r.boards
        .insert(r.mb1, Ok(facts(&[("J1", P3), ("J2", P3)], &[])));
    r.boards.insert(r.mb2, Ok(facts(&[], &[])));
    let report = r.check();
    assert_eq!(report.findings.len(), 1, "{:?}", report.findings);
    let f = &report.findings[0];
    assert_eq!(f.kind, FindingKind::DuplicateReference);
    assert_eq!(f.severity, Severity::Error);
    assert_eq!(f.text, "MB1:J1 is referenced 2 times");
    assert!(f.target == Target::Connector(first) || f.target == Target::Connector(second));
}

#[test]
fn a_connector_in_two_direct_connections_is_reported_once() {
    let mut r = Rack::new();
    let a = r.connector(r.mb1, "J1", P3);
    let b1 = r.connector(r.mb2, "J1", P3);
    let b2 = r.connector(r.mb2, "J2", P3);
    r.connect(a, b1);
    r.connect(a, b2);
    // a harness connection does not count as a direct one
    r.asm.connect_harness(&mut r.ids, b1).unwrap();
    r.boards.insert(r.mb1, Ok(facts(&[("J1", P3)], &[])));
    r.boards
        .insert(r.mb2, Ok(facts(&[("J1", P3), ("J2", P3)], &[])));
    let report = r.check();
    assert_eq!(report.findings.len(), 1, "{:?}", report.findings);
    let f = &report.findings[0];
    assert_eq!(f.kind, FindingKind::ConnectorInSeveralConnections);
    assert_eq!(f.severity, Severity::Error);
    assert_eq!(f.text, "MB1:J1 is used by 2 direct connections");
    assert_eq!(f.target, Target::Connector(a));
}

#[test]
fn different_pin_counts_are_a_warning() {
    let mut r = Rack::new();
    let a = r.connector(r.mb1, "J1", P3);
    let b = r.connector(r.mb2, "J1", &["1", "2", "3", "4"]);
    let c = r.connect(a, b);
    r.boards.insert(r.mb1, Ok(facts(&[("J1", P3)], &[])));
    r.boards
        .insert(r.mb2, Ok(facts(&[("J1", &["1", "2", "3", "4"])], &[])));
    let report = r.check();
    assert_eq!(report.findings.len(), 1, "{:?}", report.findings);
    let f = &report.findings[0];
    assert_eq!(f.kind, FindingKind::PinCountDiffers);
    assert_eq!(f.severity, Severity::Warning);
    assert_eq!(f.text, "MB1:J1 – MB2:J1: pin count differs (A 3 / B 4)");
    assert_eq!(f.target, Target::Connection(c));
}

#[test]
fn the_pin_count_is_the_one_of_the_board_as_read_not_the_stored_one() {
    // stored 3 / 3, but the board of MB2 now has a fourth pin on J1
    let (mut r, ..) = joined(["A", "B", "C"], ["A", "B", "C"]);
    r.boards
        .insert(r.mb2, Ok(facts(&[("J1", &["1", "2", "3", "4"])], &[])));
    assert_eq!(
        texts(&r.check().of(FindingKind::PinCountDiffers)),
        ["MB1:J1 – MB2:J1: pin count differs (A 3 / B 4)"]
    );
}

#[test]
fn a_pair_with_a_pin_its_connector_does_not_have_is_reported_per_side() {
    let (mut r, _, _, c) = joined(["A", "B", "C"], ["A", "B", "C"]);
    r.pairs(
        c,
        &[("1", "1"), ("2", "2"), ("3", "3"), ("4", "3"), ("9", "8")],
    );
    let report = r.check();
    let list = report.of(FindingKind::MappedPinMissing);
    assert_eq!(
        texts(&list),
        [
            "MB1:J1 – MB2:J1: pair 4-3: MB1:J1 has no pin 4",
            "MB1:J1 – MB2:J1: pair 9-8: MB1:J1 has no pin 9",
            "MB1:J1 – MB2:J1: pair 9-8: MB2:J1 has no pin 8",
        ]
    );
    assert!(list.iter().all(|f| f.severity == Severity::Error));
    assert_eq!(
        list[0].target,
        Target::Pair {
            connection: c,
            a: "4".into(),
            b: "3".into()
        }
    );
}

#[test]
fn a_pin_in_two_pairs_is_reported_with_its_side() {
    let (mut r, _, _, c) = joined(["A", "B", "C"], ["A", "A", "C"]);
    r.pairs(c, &[("1", "2"), ("3", "2"), ("3", "3")]);
    let report = r.check();
    let list = report.of(FindingKind::PinInSeveralPairs);
    assert_eq!(
        texts(&list),
        [
            "MB1:J1 – MB2:J1: pin 3 of MB1:J1 is in 2 pairs",
            "MB1:J1 – MB2:J1: pin 2 of MB2:J1 is in 2 pairs",
        ]
    );
    assert!(list
        .iter()
        .all(|f| f.severity == Severity::Error && f.target == Target::Connection(c)));
}

#[test]
fn different_net_names_across_a_pair_are_information_and_one_system_net() {
    let (r, _, _, c) = joined(["+5V", "GND", "SIG"], ["+5V", "0V", "SIG"]);
    let report = r.check();
    assert_eq!(report.findings.len(), 1, "{:?}", report.findings);
    let f = &report.findings[0];
    assert_eq!(f.kind, FindingKind::NetNamesDiffer);
    assert_eq!(f.severity, Severity::Info);
    assert_eq!(
        f.text,
        "MB1:J1 – MB2:J1: pair 2-2: net names differ (GND / 0V)"
    );
    assert_eq!(
        f.target,
        Target::Pair {
            connection: c,
            a: "2".into(),
            b: "2".into()
        }
    );
    // members MB1:GND and MB2:0V; the name is the alphabetically first member
    let gnd = report
        .system_nets
        .iter()
        .find(|n| n.members.contains(&"MB2:0V".to_string()))
        .unwrap();
    assert_eq!(gnd.members, ["MB1:GND", "MB2:0V"]);
    assert_eq!(gnd.name, "MB1:GND");
}

#[test]
fn a_pin_without_a_net_joins_nothing_and_gives_no_net_name_finding() {
    let (r, ..) = joined(["+5V", "", "SIG"], ["", "GND", "SIG"]);
    let report = r.check();
    assert_eq!(report.findings, []);
    assert_eq!(
        members(&report),
        [vec!["MB1:+5V"], vec!["MB1:SIG", "MB2:SIG"], vec!["MB2:GND"]]
    );
}

#[test]
fn a_system_net_with_two_named_nets_of_one_board_is_an_error() {
    // MB2 ties its pins 1 and 2 together (net LINK): +5V and GND of MB1 become one system net
    let (r, ..) = joined(["+5V", "GND", "SIG"], ["LINK", "LINK", "SIG"]);
    let report = r.check();
    let list = report.of(FindingKind::PowerNetsJoined);
    assert_eq!(
        texts(&list),
        ["system net MB1:+5V joins +5V and GND of MB1"]
    );
    assert_eq!(list[0].severity, Severity::Error);
    assert_eq!(list[0].target, Target::SystemNet("MB1:+5V".into()));
    assert_eq!(
        members(&report),
        [
            vec!["MB1:+5V", "MB1:GND", "MB2:LINK"],
            vec!["MB1:SIG", "MB2:SIG"]
        ]
    );
    // the two pairs through LINK are also listed as different names, nothing else
    assert_eq!(report.of(FindingKind::NetNamesDiffer).len(), 2);
    assert_eq!(report.findings.len(), 3, "{:?}", report.findings);
}

#[test]
fn a_loop_through_generated_net_names_is_not_a_joined_power_net() {
    for (one, two) in [
        ("+5V", "NetJ1_2"),
        ("Net-(J1-Pad1)", "GND"),
        ("NetJ1_1", "NetJ1_2"),
        ("unconnected-(J1-Pad1)", "Net-(J1-Pad2)"),
    ] {
        let (r, ..) = joined([one, two, "SIG"], ["LINK", "LINK", "SIG"]);
        let report = r.check();
        assert_eq!(
            report.of(FindingKind::PowerNetsJoined),
            Vec::<&Finding>::new(),
            "{one} / {two}"
        );
        assert_eq!(report.system_nets.len(), 2, "{one} / {two}");
    }
    // three named nets of one board in one system net: one line that names all three
    let (r, ..) = joined(["+5V", "GND", "+3V3"], ["LINK", "LINK", "LINK"]);
    assert_eq!(
        texts(&r.check().of(FindingKind::PowerNetsJoined)),
        ["system net MB1:+3V3 joins +3V3, +5V and GND of MB1"]
    );
}

#[test]
fn generated_net_names_are_told_from_named_ones() {
    for name in [
        "NetC1_1",
        "NetJ3_10",
        "NetU1_A1",
        "NetR12_2",
        "Net-(R1-Pad1)",
        "Net-(J1-Pin_3)",
        "unconnected-(U1-NC-Pad4)",
    ] {
        assert!(is_generated_net_name(name), "{name}");
    }
    for name in [
        "GND",
        "+5V",
        "Net",
        "Net_1",
        "Network_1",
        "NetC1",
        "NetC1_",
        "Net1_1",
        "NETC1_1",
        "netC1_1",
        "NetC_1",
        "NetC1_1-2",
        "",
    ] {
        assert!(!is_generated_net_name(name), "{name}");
    }
}

#[test]
fn findings_come_by_kind_in_the_listed_order_and_rows_in_pin_order() {
    let mut r = Rack::new();
    let mb3 = r
        .asm
        .add_board(&mut r.ids, "c/C.PrjPcb", "C.PcbDoc")
        .unwrap();
    let a1 = r.connector(r.mb1, "J1", P3);
    let a2 = r.connector(r.mb1, "J2", &["1", "2"]);
    r.connector(r.mb1, "J2", &["1", "2"]);
    let a10 = r.connector(r.mb1, "J10", P3);
    r.connector(r.mb1, "J9", P3);
    r.connector(r.mb1, "J11", P3);
    let b1 = r.connector(r.mb2, "J1", P3);
    let b2 = r.connector(r.mb2, "J2", P3);
    r.connector(mb3, "J1", P3);
    let c1 = r.connect(a1, b1);
    r.connect(a1, b2);
    r.connect(a2, b2);
    let c10 = r.connect(a10, b1);
    r.pairs(c1, &[("1", "1"), ("2", "1"), ("3", "7")]);
    r.pairs(c10, &[("1", "2")]);
    r.boards.insert(
        r.mb1,
        Ok(facts(
            &[("J1", P3), ("J2", &["1", "2"]), ("J10", P3)],
            &[("J1", "1", "+5V"), ("J1", "2", "GND"), ("J10", "1", "X")],
        )),
    );
    r.boards.insert(
        r.mb2,
        Ok(facts(
            &[("J1", P3), ("J2", P3)],
            &[("J1", "1", "LINK"), ("J1", "2", "Y")],
        )),
    );
    let report = r.check();
    let kinds: Vec<FindingKind> = report.findings.iter().map(|f| f.kind).collect();
    let mut sorted = kinds.clone();
    sorted.sort();
    assert_eq!(kinds, sorted);
    for kind in FindingKind::ALL {
        assert!(kinds.contains(&kind), "{kind:?} missing in {kinds:?}");
        assert_eq!(kind.severity(), report.of(kind)[0].severity);
    }
    assert_eq!(
        texts(&report.of(FindingKind::MissingBoard)),
        ["MB3: board not read"]
    );
    // J9 before J11: digit runs compare as numbers
    assert_eq!(
        texts(&report.of(FindingKind::UnresolvedConnector)),
        [
            "MB1:J9 is not on the board any more",
            "MB1:J11 is not on the board any more"
        ]
    );
    assert_eq!(
        texts(&report.of(FindingKind::ConnectorInSeveralConnections)),
        [
            "MB1:J1 is used by 2 direct connections",
            "MB2:J1 is used by 2 direct connections",
            "MB2:J2 is used by 2 direct connections"
        ]
    );
    assert_eq!(
        texts(&report.of(FindingKind::PinCountDiffers)),
        ["MB1:J2 – MB2:J2: pin count differs (A 2 / B 3)"]
    );
    assert_eq!(
        texts(&report.of(FindingKind::NetNamesDiffer)),
        [
            "MB1:J1 – MB2:J1: pair 1-1: net names differ (+5V / LINK)",
            "MB1:J1 – MB2:J1: pair 2-1: net names differ (GND / LINK)",
            "MB1:J10 – MB2:J1: pair 1-2: net names differ (X / Y)"
        ]
    );
    // the kinds have fixed, different words for machine-readable output
    let mut keys: Vec<&str> = FindingKind::ALL.iter().map(|k| k.key()).collect();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), FindingKind::ALL.len());
}

fn part(
    b: &mut tr_model::BoardBuilder,
    designator: &str,
    key: &str,
    pins: &[(&str, &str)],
) -> tr_model::ComponentId {
    let id = b.add_component(designator, "HDR", Point::mm(0.0, 0.0), 0.0, Side::Top);
    for (i, (pin, net)) in pins.iter().enumerate() {
        let net = (!net.is_empty()).then(|| b.net(net));
        b.add_smd_pad(
            Some(id),
            pin,
            Point::mm(i as f64, 0.0),
            Layer::Copper(0),
            PadShape::rect(mm(1.0), mm(1.0)),
            net,
        );
    }
    if !key.is_empty() {
        b.component_mut(id).unwrap().source = Some(SourceLink {
            unique_id: key.into(),
            ..Default::default()
        });
    }
    id
}

#[test]
fn the_facts_of_a_read_board_hold_its_components_and_the_nets_of_named_pads() {
    let mut b = Board::builder(2, mm(1.6));
    // pin 2 on two pads with different nets, pin 3 without a net, one pad without a name
    part(
        &mut b,
        "J1",
        "\\KJ1",
        &[
            ("1", "GND"),
            ("2", "B"),
            ("2", "A"),
            ("2", "A"),
            ("3", ""),
            ("", "GND"),
        ],
    );
    part(&mut b, "R1", "", &[("1", "GND")]);
    let facts = BoardFacts::from_board(&b.build());
    let names: Vec<&str> = facts
        .components
        .iter()
        .map(|c| c.designator.as_str())
        .collect();
    assert_eq!(names, ["J1", "R1"]);
    assert_eq!(facts.components[0].pins, ["1", "2", "3"]);
    assert_eq!(facts.components[0].source_key.as_deref(), Some("\\KJ1"));
    assert_eq!(facts.nets("J1", "1"), ["GND"]);
    assert_eq!(facts.nets("J1", "2"), ["A", "B"]);
    assert!(facts.nets("J1", "3").is_empty());
    assert!(facts.nets("J1", "4").is_empty());
    assert!(facts.nets("J9", "1").is_empty());
}

#[test]
fn a_pin_number_on_pads_of_two_nets_joins_both_with_its_mate() {
    let mut r = Rack::new();
    let a = r.connector(r.mb1, "J1", &["1"]);
    let b = r.connector(r.mb2, "J1", &["1"]);
    r.connect(a, b);
    r.boards.insert(
        r.mb1,
        Ok(facts(
            &[("J1", &["1"])],
            &[("J1", "1", "NetJ1_1"), ("J1", "1", "SHIELD")],
        )),
    );
    r.boards.insert(
        r.mb2,
        Ok(facts(&[("J1", &["1"])], &[("J1", "1", "SHIELD")])),
    );
    let report = r.check();
    assert_eq!(
        members(&report),
        [["MB1:NetJ1_1", "MB1:SHIELD", "MB2:SHIELD"]]
    );
    assert_eq!(
        texts(&report.findings.iter().collect::<Vec<_>>()),
        ["MB1:J1 – MB2:J1: pair 1-1: net names differ (NetJ1_1, SHIELD / SHIELD)"]
    );
}

// ---- Q-215 phase 4b step (c): what a system net reaches, and the marks of a report in the block view ----

#[test]
fn a_system_net_reaches_the_connectors_and_connections_whose_pins_are_on_it() {
    use tr_model::assembly_check::system_net_reach;
    // MB1:J1 – MB2:J1 joined 1:1; MB1:J9 has a pin on GND but no connection; MB2:J8 only touches another net
    let (mut r, a, b, c) = joined(["+5V", "GND", "SIG"], ["VCC", "GND", "SIG"]);
    let j9 = r.connector(r.mb1, "J9", &["1"]);
    let j8 = r.connector(r.mb2, "J8", &["1"]);
    let rows1 = [
        ("J1", "1", "+5V"),
        ("J1", "2", "GND"),
        ("J1", "3", "SIG"),
        ("J9", "1", "GND"),
    ];
    let rows2 = [
        ("J1", "1", "VCC"),
        ("J1", "2", "GND"),
        ("J1", "3", "SIG"),
        ("J8", "1", "AUX"),
    ];
    r.boards
        .insert(r.mb1, Ok(facts(&[("J1", P3), ("J9", &["1"])], &rows1)));
    r.boards
        .insert(r.mb2, Ok(facts(&[("J1", P3), ("J8", &["1"])], &rows2)));
    let report = r.check();
    let gnd = report
        .system_nets
        .iter()
        .find(|n| n.name == "MB1:GND")
        .expect("system net MB1:GND");
    let reach = system_net_reach(&r.asm, &r.boards, gnd);
    assert_eq!(
        reach.connectors.iter().copied().collect::<Vec<_>>(),
        {
            let mut v = vec![a, b, j9];
            v.sort();
            v
        },
        "J8 is on AUX only"
    );
    assert_eq!(reach.connections.iter().copied().collect::<Vec<_>>(), [c]);
    // a board that is not read reaches nothing on its side
    r.boards.insert(r.mb2, Err("file not found".into()));
    let reach = system_net_reach(&r.asm, &r.boards, gnd);
    assert!(!reach.connectors.contains(&b) && !reach.connectors.contains(&j8));
    assert!(reach.connectors.contains(&a) && reach.connectors.contains(&j9));
    assert_eq!(
        reach.connections.len(),
        1,
        "the pair's MB1 pin is still on GND"
    );
}

#[test]
fn the_marks_of_a_report_name_the_ports_and_blocks_of_its_findings() {
    use tr_model::assembly_check::{marks, Marks};
    // pins 1 and 2 tied on MB2: one error on the system net, two infos on pairs of the connection
    let (mut r, a, b, _c) = joined(["+5V", "GND", "SIG"], ["LINK", "LINK", "SIG"]);
    // a connector that is not on its board (error on the connector) and a board entry that is not read
    let gone = r.connector(r.mb1, "J7", &["1"]);
    let mb3 = r
        .asm
        .add_board(&mut r.ids, "c/C.PrjPcb", "C.PcbDoc")
        .unwrap();
    let report = r.check();
    let m = marks(&r.asm, &r.boards, &report);
    assert_eq!(m.boards.keys().copied().collect::<Vec<_>>(), [mb3]);
    assert_eq!(
        Marks::worst(&report.findings, &m.boards[&mb3]),
        Some(Severity::Error)
    );
    let kinds = |id: OurId| -> Vec<FindingKind> {
        m.connectors[&id]
            .iter()
            .map(|i| report.findings[*i].kind)
            .collect()
    };
    assert_eq!(kinds(gone), [FindingKind::UnresolvedConnector]);
    for end in [a, b] {
        assert_eq!(
            kinds(end),
            [
                FindingKind::NetNamesDiffer,
                FindingKind::NetNamesDiffer,
                FindingKind::PowerNetsJoined
            ],
            "both ends carry the pair findings and the system net that runs through the connection"
        );
        assert_eq!(
            Marks::worst(&report.findings, &m.connectors[&end]),
            Some(Severity::Error)
        );
    }
    assert_eq!(m.connectors.len(), 3);
    assert_eq!(Marks::worst(&report.findings, &[]), None);
    // a report with no findings marks nothing
    let (clean, ..) = joined(["A", "B", "C"], ["A", "B", "C"]);
    assert_eq!(
        marks(&clean.asm, &clean.boards, &clean.check()),
        Marks::default()
    );
}
