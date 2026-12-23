//! From the sample schematic to a full document: tree, continuation through series parts, checks, contract devices.
use crate::sample::{three_levels, Draw, Label, Sample, PASSIVE, POWER};
use tr_model::our_id::{OurId, SeededIds};
use tr_pdn::{DeviceKind as Out, NetKey, PdnError, PinRef};
use tr_pdn_tree::check::{check, Finding, Severity};
use tr_pdn_tree::extend::{apply, extensions};
use tr_pdn_tree::problem::{devices, limit_assumptions, limits, LIMIT_ESTIMATE};
use tr_pdn_tree::propose::{Options, SeriesKind};
use tr_pdn_tree::settings::{
    ComponentRef, DeviceKind, Limit, Limits, LoadCurrent, NetRole, Pins, PowerNetwork,
    RegulatorInput,
};
use tr_pdn_tree::tree::build;

/// Builds documents over a compiled sample.
struct Doc<'a> {
    sample: &'a Sample,
    ids: SeededIds,
    doc: PowerNetwork,
}

impl Doc<'_> {
    fn new(sample: &Sample) -> Doc<'_> {
        let mut ids = SeededIds::new(21);
        let doc = PowerNetwork::new(&mut ids);
        Doc { sample, ids, doc }
    }

    fn net(&mut self, name: &str, role: NetRole) -> OurId {
        self.doc.set_net(name, role, &mut self.ids)
    }

    fn on(&self, net: &str, pins: &[&str]) -> Pins {
        let known = self.doc.nets.iter().find(|n| n.net == net);
        Pins {
            net: known
                .unwrap_or_else(|| panic!("{net} is not in the document"))
                .id,
            pins: pins.iter().map(|p| p.to_string()).collect(),
        }
    }

    fn add(&mut self, designator: &str, kind: DeviceKind) -> OurId {
        let c = self
            .sample
            .netlist
            .components
            .iter()
            .find(|c| c.designator == designator);
        let component = ComponentRef {
            designator: designator.into(),
            source_key: c.map(|c| c.uid_path.clone()),
        };
        self.doc.add_device(component, kind, &mut self.ids)
    }

    fn load(
        &mut self,
        designator: &str,
        ua: i64,
        pos: (&str, &[&str]),
        neg: (&str, &[&str]),
    ) -> OurId {
        let kind = DeviceKind::Load {
            current: LoadCurrent::Total(Some(ua)),
            pos: self.on(pos.0, pos.1),
            neg: self.on(neg.0, neg.1),
        };
        self.add(designator, kind)
    }

    fn source(&mut self, designator: &str, uv: i64, pos: (&str, &str), neg: (&str, &str)) -> OurId {
        let kind = DeviceKind::Source {
            v_uv: Some(uv),
            r_out_uohm: Some(0),
            pos: self.on(pos.0, &[pos.1]),
            neg: self.on(neg.0, &[neg.1]),
        };
        self.add(designator, kind)
    }

    fn regulator(
        &mut self,
        designator: &str,
        uv: i64,
        input: RegulatorInput,
        pins: [(&str, &str); 4],
    ) -> OurId {
        let [in_pos, in_neg, out_pos, out_neg] = pins.map(|(net, pin)| self.on(net, &[pin]));
        let kind = DeviceKind::Regulator {
            v_out_uv: Some(uv),
            r_out_uohm: Some(10_000),
            input,
            in_pos,
            in_neg,
            out_pos,
            out_neg,
        };
        self.add(designator, kind)
    }

    fn extend_all(&mut self) {
        for _ in &self.sample.netlist.components {
            let found = extensions(&self.doc, &self.sample.netlist, &Options::default());
            let Some(e) = found.first() else { return };
            apply(&mut self.doc, e, &mut self.ids).expect("the net was just found");
        }
    }

    fn give_series_resistance(&mut self) {
        for d in &mut self.doc.devices {
            if let DeviceKind::Series { r_uohm, .. } = &mut d.kind {
                r_uohm.get_or_insert(20_000);
            }
        }
    }

    fn check(&self) -> Vec<Finding> {
        check(&self.doc, &self.sample.netlist)
    }
}

const LINEAR: RegulatorInput = RegulatorInput::Bias { na: Some(2_500) };

/// The whole sample described: the user names the nets with devices, the series parts are found.
fn full(sample: &Sample) -> Doc<'_> {
    let mut d = Doc::new(sample);
    d.net("RET", NetRole::Ground);
    for net in ["VIN", "SW", "MAIN", "CORE"] {
        d.net(net, NetRole::Supply);
    }
    d.regulator(
        "U1",
        3_300_000,
        RegulatorInput::Efficiency { ppm: Some(900_000) },
        [("VIN", "1"), ("RET", "2"), ("SW", "3"), ("RET", "2")],
    );
    d.regulator(
        "U2",
        1_200_000,
        LINEAR,
        [("MAIN", "1"), ("RET", "2"), ("CORE", "3"), ("RET", "2")],
    );
    d.load("U3", 250_000, ("CORE", &["1"]), ("RET", &["2"]));
    d.extend_all();
    // F1 was found from VIN; the current runs the other way
    d.source("J1", 12_000_000, ("VIN_RAW", "1"), ("RET", "2"));
    let analog = d.on("CORE_A", &["3"]);
    let ret = d.on("RET", &["2"]);
    d.add(
        "U3",
        DeviceKind::Load {
            current: LoadCurrent::Total(Some(1_000)),
            pos: analog,
            neg: ret,
        },
    );
    d.give_series_resistance();
    d
}

#[test]
fn three_supply_levels_give_one_tree_from_the_source_to_the_loads() {
    let s = three_levels(str::to_string);
    let d = full(&s);
    let tree = build(&d.doc);
    assert_eq!(
        tree.describe(&d.doc),
        "\
J1 source -> VIN_RAW
  F1 series -> VIN
    U1 regulator -> SW
      L1 series -> MAIN
        U2 regulator -> CORE
          FB1 series -> CORE_A
            U3 load
          U3 load
"
    );
    assert!(tree.unfed.is_empty() && tree.several_feeds.is_empty() && tree.loops.is_empty());
}

#[test]
fn a_complete_document_has_no_errors() {
    let s = three_levels(str::to_string);
    let d = full(&s);
    // the feedback pin of the regulator is on MAIN; it draws nothing, so only the regulator's own nets are asked for
    assert_eq!(d.check(), []);
    d.doc.to_text().expect("the document can be saved");
}

#[test]
fn series_parts_are_followed_one_after_the_other_but_never_into_refused_nets() {
    let s = three_levels(str::to_string);
    let mut d = Doc::new(&s);
    d.net("CORE", NetRole::Supply);
    let found = extensions(&d.doc, &s.netlist, &Options::default());
    assert_eq!(found.len(), 1);
    let e = &found[0];
    assert_eq!(
        (e.component.designator.as_str(), e.part),
        ("FB1", SeriesKind::FerriteBead)
    );
    assert_eq!(e.from, ("CORE".to_string(), vec!["1".to_string()]));
    assert_eq!(e.to, ("CORE_A".to_string(), vec!["2".to_string()]));
    // "600R" of a bead is its impedance, not its resistance
    assert_eq!(e.r_uohm, None);

    let mut refused = Doc::new(&s);
    refused.net("CORE", NetRole::Supply);
    refused.net("CORE_A", NetRole::NotPower);
    assert_eq!(
        extensions(&refused.doc, &s.netlist, &Options::default()),
        []
    );

    d.extend_all();
    assert_eq!(d.doc.nets.len(), 2);
    assert_eq!(d.doc.nets[1].role, NetRole::Supply);
    assert_eq!(d.doc.devices.len(), 1);
}

#[test]
fn a_shunt_takes_its_resistance_from_its_value() {
    let mut draw = Draw::new();
    draw.part("U1", "", &[("1", POWER, Label("A"))]);
    draw.part(
        "R1",
        "2m5",
        &[("1", PASSIVE, Label("A")), ("2", PASSIVE, Label("B"))],
    );
    draw.part("U2", "", &[("1", POWER, Label("B"))]);
    let s = Sample::of(vec![draw]);
    let mut d = Doc::new(&s);
    d.net("A", NetRole::Supply);
    let e = extensions(&d.doc, &s.netlist, &Options::default());
    assert_eq!(e[0].r_uohm, Some(2_500));
}

#[test]
fn what_is_missing_is_listed() {
    let s = three_levels(str::to_string);
    let mut d = Doc::new(&s);
    let ret = d.net("RET", NetRole::Ground);
    let core = d.net("CORE", NetRole::Supply);
    let main = d.net("MAIN", NetRole::Supply);
    let load = d.load("U3", 1, ("CORE", &["1"]), ("RET", &["2"]));
    if let DeviceKind::Load { current, .. } = &mut d.doc.devices[0].kind {
        *current = LoadCurrent::Total(None);
    }
    let found = d.check();
    assert_eq!(
        found,
        [
            Finding::NotDescribed {
                net: core,
                designator: "U2".into()
            },
            Finding::NetUnused { net: main },
            Finding::NotDescribed {
                net: main,
                designator: "U2".into()
            },
            Finding::ValueMissing {
                device: load,
                key: "current_ua"
            },
            Finding::NoSource,
        ]
    );
    assert_eq!(found[0].severity(), Severity::Note);
    assert_eq!(found[4].severity(), Severity::Error);
    assert!(d.doc.net(ret).is_some());
}

#[test]
fn a_changed_schematic_is_noticed_by_net_pin_and_component() {
    let before = three_levels(str::to_string);
    let d = full(&before);
    let core = d.doc.nets.iter().find(|n| n.net == "CORE").unwrap().id;

    // the net got another name: its pins tell where it went
    let renamed = three_levels(|n| {
        if n == "CORE" {
            "VCORE".into()
        } else {
            n.into()
        }
    });
    let found = check(&d.doc, &renamed.netlist);
    assert_eq!(
        found,
        [Finding::NetMissing {
            net: core,
            now: vec!["VCORE".into()]
        }]
    );

    // the load got another designator, its link stays
    let mut netlist = before.netlist.clone();
    let c = netlist
        .components
        .iter_mut()
        .find(|c| c.designator == "U3")
        .unwrap();
    c.designator = "U30".into();
    let renumbered = check(&d.doc, &netlist);
    let count = |f: &dyn Fn(&Finding) -> bool| renumbered.iter().filter(|x| f(x)).count();
    assert_eq!(
        count(&|f| matches!(f, Finding::Renumbered { designator, .. } if designator == "U30")),
        2
    );
    assert_eq!(
        count(&|f| f.severity() == Severity::Error),
        0,
        "{renumbered:?}"
    );

    // the part is gone
    netlist.components.retain(|c| c.designator != "U30");
    let gone = check(&d.doc, &netlist);
    assert_eq!(
        gone.iter()
            .filter(|f| matches!(f, Finding::ComponentMissing { .. }))
            .count(),
        2
    );
}

#[test]
fn a_pin_on_another_net_and_a_forgotten_pin_are_named() {
    let mut draw = Draw::new();
    draw.part(
        "J1",
        "",
        &[("1", PASSIVE, Label("A")), ("2", PASSIVE, Label("G"))],
    );
    draw.part(
        "U1",
        "",
        &[
            ("1", POWER, Label("A")),
            ("2", POWER, Label("A")),
            ("3", POWER, Label("G")),
            ("4", PASSIVE, Label("X")),
        ],
    );
    draw.part("U2", "", &[("1", PASSIVE, Label("X"))]);
    let s = Sample::of(vec![draw]);
    let mut d = Doc::new(&s);
    let a = d.net("A", NetRole::Supply);
    d.net("G", NetRole::Ground);
    d.source("J1", 5_000_000, ("A", "1"), ("G", "2"));
    let u1 = d.load("U1", 1_000, ("A", &["1", "4"]), ("G", &["3"]));
    assert_eq!(
        d.check(),
        [
            Finding::PinElsewhere {
                device: u1,
                pin: "4".into(),
                net: a,
                now: Some("X".into())
            },
            Finding::PinsLeftOut {
                device: u1,
                net: a,
                pins: vec!["2".into()]
            },
        ]
    );
}

/// A board with an isolated supply: A / G1 on the input side, B / G2 on the output side.
fn isolated() -> Sample {
    let mut draw = Draw::new();
    draw.part(
        "J1",
        "",
        &[("1", PASSIVE, Label("A")), ("2", PASSIVE, Label("G1"))],
    );
    draw.part(
        "U1",
        "",
        &[
            ("1", POWER, Label("A")),
            ("2", POWER, Label("G1")),
            ("3", POWER, Label("B")),
            ("4", POWER, Label("G2")),
        ],
    );
    draw.part(
        "U2",
        "",
        &[
            ("1", POWER, Label("B")),
            ("2", POWER, Label("G2")),
            ("3", POWER, Label("G1")),
        ],
    );
    draw.part(
        "NT1",
        "",
        &[("1", PASSIVE, Label("G1")), ("2", PASSIVE, Label("G2"))],
    );
    Sample::of(vec![draw])
}

#[test]
fn a_load_returning_to_the_wrong_side_of_an_isolated_regulator_has_no_return() {
    let s = isolated();
    let build = |pin: &'static str, net: &'static str| {
        let mut d = Doc::new(&s);
        for (net, role) in [
            ("A", NetRole::Supply),
            ("B", NetRole::Supply),
            ("G1", NetRole::Ground),
            ("G2", NetRole::Ground),
        ] {
            d.net(net, role);
        }
        d.source("J1", 5_000_000, ("A", "1"), ("G1", "2"));
        d.regulator(
            "U1",
            5_000_000,
            LINEAR,
            [("A", "1"), ("G1", "2"), ("B", "3"), ("G2", "4")],
        );
        let load = d.load("U2", 1_000, ("B", &["1"]), (net, &[pin]));
        (d, load)
    };
    let (right, _) = build("2", "G2");
    assert_eq!(right.check(), []);
    let (mut wrong, load) = build("3", "G1");
    assert_eq!(wrong.check(), [Finding::NoReturn { device: load }]);
    // a net tie between the two returns closes the loop
    let kind = DeviceKind::Series {
        r_uohm: Some(100),
        v_drop_uv: Some(0),
        a: wrong.on("G1", &["1"]),
        b: wrong.on("G2", &["2"]),
    };
    wrong.add("NT1", kind);
    assert_eq!(wrong.check(), []);
}

#[test]
fn parallel_feeds_loops_and_unfed_devices_are_reported_and_the_tree_ends() {
    let mut draw = Draw::new();
    for j in ["J1", "J2"] {
        draw.part(
            j,
            "",
            &[("1", PASSIVE, Label("A")), ("2", PASSIVE, Label("G"))],
        );
    }
    let reg = |a, b| {
        [
            ("1", PASSIVE, Label(a)),
            ("2", PASSIVE, Label("G")),
            ("3", PASSIVE, Label(b)),
        ]
    };
    draw.part("U1", "", &reg("A", "B"));
    draw.part("U2", "", &reg("B", "A"));
    draw.part("U3", "", &reg("C", "A"));
    draw.part("U4", "", &[("1", PASSIVE, Label("C"))]);
    let s = Sample::of(vec![draw]);
    let mut d = Doc::new(&s);
    let a = d.net("A", NetRole::Supply);
    d.net("B", NetRole::Supply);
    d.net("C", NetRole::Supply);
    d.net("G", NetRole::Ground);
    let j1 = d.source("J1", 5_000_000, ("A", "1"), ("G", "2"));
    let j2 = d.source("J2", 5_000_000, ("A", "1"), ("G", "2"));
    let nets = |a, b| [(a, "1"), ("G", "2"), (b, "3"), ("G", "2")];
    d.regulator("U1", 1, LINEAR, nets("A", "B"));
    let back = d.regulator("U2", 1, LINEAR, nets("B", "A"));
    let unfed = d.regulator("U3", 1, LINEAR, nets("C", "A"));
    assert_eq!(
        d.check(),
        [
            Finding::Unfed { device: unfed },
            Finding::SeveralFeeds {
                net: a,
                devices: vec![j1, back, j2]
            },
            Finding::Loop { device: back },
        ]
    );
    let text = build(&d.doc).describe(&d.doc);
    assert!(text.contains("J2 source -> A (shown above)"), "{text}");
}

#[test]
fn a_negative_rail_flows_from_the_source_through_its_negative_net() {
    let mut draw = Draw::new();
    for part in ["J1", "U1"] {
        draw.part(
            part,
            "",
            &[("1", PASSIVE, Label("G")), ("2", PASSIVE, Label("NEG"))],
        );
    }
    let s = Sample::of(vec![draw]);
    let mut d = Doc::new(&s);
    d.net("G", NetRole::Ground);
    d.net("NEG", NetRole::Supply);
    d.source("J1", 12_000_000, ("G", "1"), ("NEG", "2"));
    d.load("U1", 1_000, ("G", &["1"]), ("NEG", &["2"]));
    assert_eq!(d.check(), []);
    assert_eq!(
        build(&d.doc).describe(&d.doc),
        "J1 source -> NEG\n  U1 load\n"
    );
}

fn key(n: &tr_pdn_tree::settings::PowerNet) -> Option<NetKey> {
    Some(NetKey(format!("key:{}", n.net)))
}

#[test]
fn the_contract_devices_carry_si_values_and_the_extractors_net_keys() {
    let s = three_levels(str::to_string);
    let d = full(&s);
    let out = devices(&d.doc, &s.netlist, &key).unwrap();
    assert_eq!(out.len(), d.doc.devices.len());
    for (doc, dev) in d.doc.devices.iter().zip(&out) {
        assert_eq!(dev.id.0, doc.id.to_string());
    }
    let Out::Regulator {
        v_out,
        r_out,
        input,
        in_pos,
        ..
    } = &out[1].kind
    else {
        panic!("U2 is a regulator")
    };
    assert_eq!(
        (*v_out, *r_out, *input),
        (1.2, 0.01, tr_pdn::RegulatorInput::Bias(2.5e-6))
    );
    assert_eq!(in_pos.net, NetKey("key:MAIN".into()));
    assert_eq!(in_pos.pins, [PinRef::new("U2", "1")]);
}

#[test]
fn a_load_given_per_pin_becomes_one_sink_per_pin() {
    let mut draw = Draw::new();
    draw.part(
        "U1",
        "",
        &[
            ("1", POWER, Label("A")),
            ("2", POWER, Label("A")),
            ("3", POWER, Label("G")),
        ],
    );
    let s = Sample::of(vec![draw]);
    let mut d = Doc::new(&s);
    d.net("A", NetRole::Supply);
    d.net("G", NetRole::Ground);
    let kind = DeviceKind::Load {
        current: LoadCurrent::PerPin(vec![
            ("1".into(), Some(300_000)),
            ("2".into(), Some(100_000)),
        ]),
        pos: d.on("A", &["1", "2"]),
        neg: d.on("G", &["3"]),
    };
    let id = d.add("U1", kind);
    let got: Vec<(String, f64, Vec<PinRef>, usize)> = devices(&d.doc, &s.netlist, &key)
        .unwrap()
        .into_iter()
        .map(|x| match x.kind {
            Out::CurrentSink { i, pos, neg } => (x.id.0, i, pos.pins, neg.pins.len()),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        got,
        [
            (format!("{id}/1"), 0.3, vec![PinRef::new("U1", "1")], 1),
            (format!("{id}/2"), 0.1, vec![PinRef::new("U1", "2")], 1),
        ]
    );
}

#[test]
fn missing_data_is_an_error_that_names_it() {
    let s = three_levels(str::to_string);
    let what = |d: &Doc<'_>, key: &dyn Fn(&tr_pdn_tree::settings::PowerNet) -> Option<NetKey>| {
        match devices(&d.doc, &s.netlist, key) {
            Err(PdnError::MissingData { what }) => what,
            other => panic!("{other:?}"),
        }
    };
    let mut d = full(&s);
    assert_eq!(
        what(&d, &|n| key(n).filter(|_| n.net != "MAIN")),
        "copper of net MAIN"
    );
    let fuse = d
        .doc
        .devices
        .iter_mut()
        .find(|x| x.component.designator == "F1")
        .unwrap();
    let DeviceKind::Series { r_uohm, .. } = &mut fuse.kind else {
        panic!("F1 is a series part")
    };
    *r_uohm = None;
    assert_eq!(what(&d, &key), "resistance of F1");
    d.doc.devices[0].component = ComponentRef {
        designator: "U99".into(),
        source_key: None,
    };
    assert_eq!(what(&d, &key), "component U99 in the schematic");
}

#[test]
fn components_that_share_a_link_are_told_apart_by_designator() {
    let s = three_levels(str::to_string);
    let d = full(&s);
    let mut netlist = s.netlist.clone();
    for c in &mut netlist.components {
        c.uid_path = "\\SAME".into();
        c.uid_paths = vec!["\\SAME".into()];
    }
    let mut doc = d.doc.clone();
    for x in &mut doc.devices {
        x.component.source_key = Some("\\SAME".into());
    }
    assert_eq!(check(&doc, &netlist), []);
    assert_eq!(extensions(&doc, &netlist, &Options::default()), []);
}

#[test]
fn a_part_with_a_voltage_drop_is_followed_one_way_and_parallel_beads_make_no_loop() {
    let mut draw = Draw::new();
    let two = |a, b| [("1", PASSIVE, Label(a)), ("2", PASSIVE, Label(b))];
    draw.part("J1", "", &two("A", "G"));
    draw.part("FB1", "", &two("A", "B"));
    draw.part("FB2", "", &two("A", "B"));
    draw.part("D1", "", &two("C", "B"));
    draw.part("U1", "", &two("C", "G"));
    let s = Sample::of(vec![draw]);
    let mut d = Doc::new(&s);
    for net in ["A", "B", "C"] {
        d.net(net, NetRole::Supply);
    }
    d.net("G", NetRole::Ground);
    d.source("J1", 5_000_000, ("A", "1"), ("G", "2"));
    d.extend_all();
    d.give_series_resistance();
    let diode = |d: &Doc<'_>, a: (&str, &str), b: (&str, &str)| DeviceKind::Series {
        r_uohm: Some(0),
        v_drop_uv: Some(300_000),
        a: d.on(a.0, &[a.1]),
        b: d.on(b.0, &[b.1]),
    };
    let backwards = diode(&d, ("C", "1"), ("B", "2"));
    let id = d.add("D1", backwards);
    let load = d.load("U1", 1_000, ("C", &["1"]), ("G", &["2"]));
    let tree = build(&d.doc);
    assert_eq!(tree.unfed, [id, load]);
    assert_eq!((tree.several_feeds.len(), tree.loops.len()), (1, 0));

    let forwards = diode(&d, ("B", "2"), ("C", "1"));
    d.doc.devices.iter_mut().find(|x| x.id == id).unwrap().kind = forwards;
    let tree = build(&d.doc);
    assert_eq!((tree.unfed.len(), tree.loops.len()), (0, 0));
    assert_eq!(
        tree.describe(&d.doc),
        "J1 source -> A\n  FB1 series -> B\n    D1 series -> C\n      U1 load\n  FB2 series -> B (shown above)\n"
    );
}

#[test]
fn a_lost_part_is_not_replaced_by_another_one_with_the_same_link() {
    let s = three_levels(str::to_string);
    let d = full(&s);
    let mut netlist = s.netlist.clone();
    netlist.components.retain(|c| c.designator != "FB1");
    for c in &mut netlist.components {
        c.uid_paths = vec!["\\SAME".into()];
    }
    let mut doc = d.doc.clone();
    for x in &mut doc.devices {
        x.component.source_key = Some("\\SAME".into());
    }
    let bead = doc
        .devices
        .iter()
        .find(|x| x.component.designator == "FB1")
        .unwrap()
        .id;
    assert_eq!(
        check(&doc, &netlist),
        [Finding::ComponentMissing { device: bead }]
    );
    let got = devices(&doc, &netlist, &key);
    assert!(
        matches!(&got, Err(PdnError::MissingData { what }) if what == "component FB1 in the schematic"),
        "{got:?}"
    );
}

#[test]
fn a_device_with_both_terminals_on_one_net_is_an_error() {
    let mut draw = Draw::new();
    for part in ["J1", "U1"] {
        draw.part(
            part,
            "",
            &[("1", PASSIVE, Label("A")), ("2", PASSIVE, Label("A"))],
        );
    }
    let s = Sample::of(vec![draw]);
    let mut d = Doc::new(&s);
    let net = d.net("A", NetRole::Supply);
    let source = d.source("J1", 5_000_000, ("A", "1"), ("A", "2"));
    let load = d.load("U1", 1, ("A", &["1"]), ("A", &["2"]));
    let found = d.check();
    for device in [source, load] {
        let finding = Finding::OneNet { device, net };
        assert_eq!(finding.severity(), Severity::Error);
        assert!(found.contains(&finding), "{found:?}");
    }
}

#[test]
fn limits_are_converted_to_si_and_emptied_ones_stay_unchecked() {
    let mixed = Limits {
        max_drop_ppm: Limit::Set(30_000),
        max_current_density: Limit::Off,
        max_barrel_current_ua: Limit::Estimate(1_500_000),
    };
    assert_eq!(
        limits(&mixed),
        tr_pdn::Limits {
            max_drop_fraction: Some(0.03),
            max_current_density: None,
            max_barrel_current: Some(1.5),
        }
    );
    assert_eq!(
        limits(&Limits::default()),
        tr_pdn::Limits {
            max_drop_fraction: Some(0.025),
            max_current_density: Some(3.0e7),
            max_barrel_current: Some(0.8),
        }
    );
}

#[test]
fn every_limit_that_is_still_an_estimate_is_an_assumption() {
    let all = limit_assumptions(&Limits::default());
    assert_eq!(all.len(), 3);
    assert!(all.iter().all(|a| a.code == LIMIT_ESTIMATE));
    let mut some = Limits::default();
    some.max_drop_ppm = some.max_drop_ppm.confirmed();
    some.max_current_density = Limit::Off;
    some.max_barrel_current_ua = Limit::Estimate(700_000);
    let left = limit_assumptions(&some);
    assert_eq!(left.len(), 1);
    // an estimate of another version is not explained with today's reason
    assert_eq!(left[0].detail, "max_barrel_current_ua is an estimate");
}
