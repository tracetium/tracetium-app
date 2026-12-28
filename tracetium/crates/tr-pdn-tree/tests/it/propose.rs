//! Power net proposals: what counts as a reason, and that a name alone never does.
use crate::sample::{three_levels, Draw, Label, Open, Port, Sample, BAR, GROUND, PASSIVE, POWER};
use tr_pdn_tree::propose::{
    propose, Confidence, Design, NetProposal, Options, Proposals, Reason, Role, SeriesKind,
};

fn run_with(s: &Sample, classes: &[(String, Vec<String>)], options: &Options) -> Proposals {
    propose(
        Design {
            netlist: &s.netlist,
            sheets: &s.inputs(),
            net_classes: classes,
        },
        options,
    )
}

fn run(s: &Sample) -> Proposals {
    run_with(s, &[], &Options::default())
}

fn find<'a>(p: &'a Proposals, net: &str) -> Option<&'a NetProposal> {
    p.nets.iter().find(|n| n.net == net)
}

fn get<'a>(p: &'a Proposals, net: &str) -> &'a NetProposal {
    find(p, net).unwrap_or_else(|| panic!("{net} is not proposed: {:#?}", p.nets))
}

fn series(from: &str, parts: &[(&str, SeriesKind)]) -> Reason {
    Reason::Series {
        from: from.into(),
        parts: parts.iter().map(|(d, k)| (d.to_string(), *k)).collect(),
    }
}

#[test]
fn every_supply_level_of_the_sample_is_proposed_with_its_reasons() {
    let p = run(&three_levels(str::to_string));
    assert_eq!(p.warnings, Vec::<String>::new());

    let ret = get(&p, "RET");
    assert_eq!(
        (ret.confidence, ret.role),
        (Confidence::Strong, Some(Role::Ground))
    );
    let core = get(&p, "CORE");
    assert_eq!(
        (core.confidence, core.role),
        (Confidence::Strong, Some(Role::Supply))
    );
    assert_eq!(
        core.reasons,
        [
            Reason::PowerPort { count: 4 },
            Reason::PowerPins {
                pins: vec![("U2".into(), "3".into()), ("U3".into(), "1".into())]
            },
        ]
    );
    assert_eq!(get(&p, "MAIN").confidence, Confidence::Strong);

    let vin = get(&p, "VIN");
    assert_eq!((vin.confidence, vin.role), (Confidence::Likely, None));
    // reached only through series parts
    for (net, reason) in [
        ("VIN_RAW", series("VIN", &[("F1", SeriesKind::Fuse)])),
        ("SW", series("MAIN", &[("L1", SeriesKind::Inductor)])),
        (
            "CORE_A",
            series("CORE", &[("FB1", SeriesKind::FerriteBead)]),
        ),
    ] {
        let n = get(&p, net);
        assert_eq!(n.confidence, Confidence::Likely, "{net}");
        assert!(n.reasons.contains(&reason), "{net}: {:?}", n.reasons);
    }
    // a pull-up does not carry the supply on
    assert_eq!(find(&p, "SCL"), None);
}

#[test]
fn a_net_called_vcc_without_another_reason_is_only_a_weak_hint() {
    let p = run(&three_levels(str::to_string));
    let vcc = get(&p, "VCC");
    assert_eq!(vcc.confidence, Confidence::Weak);
    assert_eq!(vcc.reasons, [Reason::Name { text: "VCC".into() }]);
    assert_eq!(p.nets.last(), Some(vcc), "weak proposals come last");
}

#[test]
fn renaming_every_net_changes_no_confidence_and_no_role() {
    let plain = run(&three_levels(str::to_string));
    // reversed names say nothing: NIAM, EROC, TER …
    let rev = |s: &str| s.chars().rev().collect::<String>();
    let renamed = run(&three_levels(rev));
    for n in &plain.nets {
        let other = find(&renamed, &rev(&n.net)).map(|o| (o.confidence, o.role));
        if n.reasons.iter().all(|r| matches!(r, Reason::Name { .. })) {
            assert_eq!(other, None, "{}", n.net);
        } else {
            assert_eq!(other, Some((n.confidence, n.role)), "{}", n.net);
        }
    }
    // and supply names on signals do not lift them
    let lying = run(&three_levels(|s| {
        if s == "SCL" {
            "GND".into()
        } else {
            s.into()
        }
    }));
    assert_eq!(get(&lying, "GND").confidence, Confidence::Weak);
    assert_eq!(get(&lying, "GND").role, None);
}

#[test]
fn control_signals_of_a_supply_get_no_name_hint() {
    let mut d = Draw::new();
    for (i, net) in ["VCC_EN", "PWR_GOOD", "VOUT_FB", "I2C_SDA", "P3", "NRST"]
        .iter()
        .enumerate()
    {
        d.part(
            &format!("R{i}"),
            "1k",
            &[("1", PASSIVE, Label(net)), ("2", PASSIVE, Open)],
        );
    }
    for (i, net) in ["+3V3", "3.3V", "VDD_IO", "3P3V", "P1V8", "N5V"]
        .iter()
        .enumerate()
    {
        d.part(
            &format!("C{i}"),
            "1u",
            &[("1", PASSIVE, Label(net)), ("2", PASSIVE, Open)],
        );
    }
    let p = run(&Sample::of(vec![d]));
    let mut names: Vec<&str> = p.nets.iter().map(|n| n.net.as_str()).collect();
    names.sort();
    assert_eq!(names, ["+3V3", "3.3V", "3P3V", "N5V", "P1V8", "VDD_IO"]);
}

#[test]
fn a_net_class_counts_when_marked_or_named_for_power() {
    let s = three_levels(str::to_string);
    let classes = [
        ("Fast".to_string(), vec!["SCL".to_string()]),
        ("PowerNets".to_string(), vec!["VCC".to_string()]),
    ];
    let p = run_with(&s, &classes, &Options::default());
    assert_eq!(find(&p, "SCL"), None);
    let vcc = get(&p, "VCC");
    assert_eq!(vcc.confidence, Confidence::Likely);
    assert_eq!(
        vcc.reasons[0],
        Reason::NetClass {
            class: "PowerNets".into(),
            marked: false
        }
    );
    let marked = Options {
        power_classes: vec!["Fast".into()],
        ..Options::default()
    };
    assert_eq!(
        get(&run_with(&s, &classes, &marked), "SCL").reasons,
        [Reason::NetClass {
            class: "Fast".into(),
            marked: true
        }]
    );
}

#[test]
fn a_shunt_or_strap_resistor_supports_but_does_not_carry() {
    let mut d = Draw::new();
    d.part("U1", "", &[("1", POWER, Label("A"))]);
    d.part(
        "R1",
        "0R01 1%",
        &[("1", PASSIVE, Label("A")), ("2", PASSIVE, Label("B"))],
    );
    d.part(
        "R2",
        "4k7",
        &[("1", PASSIVE, Label("A")), ("2", PASSIVE, Label("C"))],
    );
    d.part(
        "U2",
        "",
        &[("1", PASSIVE, Label("B")), ("2", PASSIVE, Label("C"))],
    );
    let p = run(&Sample::of(vec![d]));
    assert_eq!(get(&p, "B").confidence, Confidence::Weak);
    assert_eq!(
        get(&p, "B").reasons,
        [series("A", &[("R1", SeriesKind::Resistor)])]
    );
    assert_eq!(find(&p, "C"), None);
}

#[test]
fn two_nets_never_raise_each_other_through_one_series_part() {
    let mut d = Draw::new();
    d.part("U1", "", &[("1", POWER, Label("A"))]);
    d.part(
        "L1",
        "",
        &[("1", PASSIVE, Label("A")), ("2", PASSIVE, Label("B"))],
    );
    d.part(
        "FB2",
        "",
        &[("1", PASSIVE, Label("B")), ("2", PASSIVE, Label("C"))],
    );
    d.part("U2", "", &[("1", PASSIVE, Label("C"))]);
    let p = run(&Sample::of(vec![d]));
    // A has one reason of its own; B and C stand on it, so they give nothing back
    assert_eq!(get(&p, "A").reasons.len(), 1);
    assert_eq!(get(&p, "A").confidence, Confidence::Likely);
    assert_eq!(
        get(&p, "C").reasons,
        [series(
            "A",
            &[
                ("FB2", SeriesKind::FerriteBead),
                ("L1", SeriesKind::Inductor)
            ]
        )]
    );
}

#[test]
fn many_pins_alone_are_weak() {
    let mut d = Draw::new();
    for i in 0..10 {
        d.part(&format!("U{i}"), "", &[("1", PASSIVE, Label("CLK"))]);
    }
    let p = run(&Sample::of(vec![d]));
    assert_eq!(get(&p, "CLK").confidence, Confidence::Weak);
    assert_eq!(get(&p, "CLK").reasons, [Reason::ManyPins { count: 10 }]);
}

#[test]
fn symbols_that_disagree_give_no_role() {
    let mut d = Draw::new();
    d.part(
        "U1",
        "",
        &[
            ("1", PASSIVE, Port("X", BAR)),
            ("2", PASSIVE, Port("X", GROUND)),
        ],
    );
    let p = run(&Sample::of(vec![d]));
    assert_eq!(get(&p, "X").role, None);
    assert_eq!(get(&p, "X").reasons, [Reason::PowerPort { count: 2 }]);
}

/// The `.kicad_sch` reader keeps global labels as power ports and picks the style of a power symbol by its name.
#[test]
fn imported_global_labels_are_no_power_ports_and_imported_symbols_give_no_role() {
    let mut d = Draw::new();
    d.part(
        "U1",
        "",
        &[
            ("1", PASSIVE, Port("SDA", 0)),
            ("2", PASSIVE, Port("GND", GROUND)),
        ],
    );
    d.part(
        "U2",
        "",
        &[
            ("1", PASSIVE, Port("SDA", 0)),
            ("2", PASSIVE, Port("GND", GROUND)),
        ],
    );
    d.ports("SDA")
        .for_each(|o| o.props.set("KiCadKind", "global_label"));
    d.ports("GND")
        .for_each(|o| o.props.set("KiCadKind", "power_symbol"));
    let p = run(&Sample::of(vec![d]));
    assert_eq!(find(&p, "SDA"), None);
    assert_eq!(get(&p, "GND").reasons[0], Reason::PowerPort { count: 2 });
    assert_eq!(get(&p, "GND").role, None);
}

#[test]
fn an_off_sheet_connector_says_nothing_about_power() {
    let mut d = Draw::new();
    d.part("U1", "", &[("1", PASSIVE, Port("SDA", BAR))]);
    d.part("U2", "", &[("1", PASSIVE, Port("SDA", GROUND))]);
    d.part("U3", "", &[("1", PASSIVE, Port("AUX", BAR))]);
    d.part("U4", "", &[("1", PASSIVE, Port("AUX", BAR))]);
    d.ports("SDA")
        .for_each(|o| o.props.set("IsCrossSheetConnector", "T"));
    // a connector next to a real power port of its name is another net and does not count as a port
    d.ports("AUX")
        .take(1)
        .for_each(|o| o.props.set("IsCrossSheetConnector", "T"));
    let p = run(&Sample::of(vec![d]));
    assert_eq!(find(&p, "SDA"), None);
    assert_eq!(get(&p, "AUX").reasons[0], Reason::PowerPort { count: 1 });
}

#[test]
fn a_jumper_type_part_carries_the_supply_on_whatever_its_designator() {
    let mut d = Draw::new();
    d.part("U1", "", &[("1", POWER, Label("A"))]);
    let c = d.part(
        "X1",
        "",
        &[("1", PASSIVE, Label("A")), ("2", PASSIVE, Label("B"))],
    );
    d.object(c).props.set("ComponentKindVersion3", "6");
    d.part("U2", "", &[("1", PASSIVE, Label("B"))]);
    let p = run(&Sample::of(vec![d]));
    assert_eq!(
        get(&p, "B").reasons,
        [series("A", &[("X1", SeriesKind::Jumper)])]
    );
}

#[test]
fn a_part_left_out_of_the_netlist_is_named_in_the_warnings() {
    let mut d = Draw::new();
    for part in ["", ""] {
        d.part("U1", part, &[("1", POWER, Label("A"))]);
    }
    let mut s = Sample::of(vec![d]);
    s.netlist.duplicates = vec![("U1".into(), "Sheet1.SchDoc".into())];
    s.netlist.unsupported.insert("harness".into(), 2);
    let w = run(&s).warnings;
    assert_eq!(w.len(), 2, "{w:?}");
    assert!(w[0].contains("harness") && w[1].contains("U1"), "{w:?}");
}

#[test]
fn the_reasons_read_as_text() {
    let p = run(&three_levels(str::to_string));
    let text =
        |net: &str| -> Vec<String> { get(&p, net).reasons.iter().map(Reason::describe).collect() };
    assert_eq!(
        text("CORE"),
        [
            "4 power port symbols are on the net",
            "power pins: U2-3, U3-1"
        ]
    );
    assert_eq!(text("CORE_A"), ["continues CORE through FB1"]);
    assert_eq!(
        text("VCC"),
        ["the name \"VCC\" reads like a power net (a hint only)"]
    );
}

#[test]
fn a_part_marked_as_not_fitted_joins_no_nets() {
    let mut d = Draw::new();
    d.part("U1", "", &[("1", POWER, Label("A"))]);
    for (part, comment, net) in [
        ("R1", "0R DNP", "B"),
        ("FB1", "dnp", "C"),
        ("R2", "0R", "D"),
    ] {
        d.part(
            part,
            comment,
            &[("1", PASSIVE, Label("A")), ("2", PASSIVE, Label(net))],
        );
        d.part(&format!("U{net}"), "", &[("1", PASSIVE, Label(net))]);
    }
    let p = run(&Sample::of(vec![d]));
    assert_eq!(find(&p, "B"), None);
    assert_eq!(find(&p, "C"), None);
    assert_eq!(
        get(&p, "D").reasons,
        [series("A", &[("R2", SeriesKind::Resistor)])]
    );
}
