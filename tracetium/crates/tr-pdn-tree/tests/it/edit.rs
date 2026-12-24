//! Changes of the document and what follows from them: voltages, currents of the rails, texts of the findings.
use tr_conn::Netlist;
use tr_model::our_id::{OurId, SeededIds};
use tr_pdn_tree::check::{check, Finding};
use tr_pdn_tree::edit::{self, component_ref, Part};
use tr_pdn_tree::problem;
use tr_pdn_tree::rail::{draws, voltages, Draw};
use tr_pdn_tree::settings::{
    ComponentRef, Copper, Detail, DeviceKind, LoadCurrent, NetRole, Pins, PowerDevice,
    PowerNetwork, RegulatorInput,
};
use tr_pdn_tree::tree;

use crate::sample::{three_levels, Sample};

struct Setup {
    s: Sample,
    ids: SeededIds,
    doc: PowerNetwork,
}

impl Setup {
    fn new() -> Setup {
        let mut ids = SeededIds::new(3);
        let doc = PowerNetwork::new(&mut ids);
        Setup {
            s: three_levels(str::to_string),
            ids,
            doc,
        }
    }

    fn netlist(&self) -> &Netlist {
        &self.s.netlist
    }

    fn take(&mut self, net: &str, role: NetRole) -> OurId {
        edit::take_net(&mut self.doc, &self.s.netlist, net, role, &mut self.ids).unwrap()
    }

    fn part(&self, designator: &str) -> ComponentRef {
        let c = self.netlist().components.iter();
        component_ref(c.clone().find(|c| c.designator == designator).unwrap())
    }

    fn add(&mut self, designator: &str, net: &str, part: Part) -> Result<OurId, String> {
        let c = self.part(designator);
        let net = self.id(net);
        edit::add_part(&mut self.doc, &self.s.netlist, &c, net, part, &mut self.ids)
    }

    fn id(&self, net: &str) -> OurId {
        self.doc.nets.iter().find(|n| n.net == net).unwrap().id
    }

    fn device(&mut self, id: OurId) -> &mut PowerDevice {
        self.doc.devices.iter_mut().find(|d| d.id == id).unwrap()
    }

    /// (designator, net of the first terminal) of the devices, in document order.
    fn devices(&self) -> Vec<(String, String)> {
        let row = |d: &PowerDevice| {
            let net = d.kind.terminals()[0].1.net;
            let net = self.doc.net(net).unwrap().net.clone();
            (d.component.designator.clone(), net)
        };
        self.doc.devices.iter().map(row).collect()
    }

    fn load_current(&mut self, designator: &str, ua: i64) {
        for d in &mut self.doc.devices {
            if let (true, DeviceKind::Load { current, .. }) =
                (d.component.designator == designator, &mut d.kind)
            {
                *current = LoadCurrent::Total(Some(ua));
            }
        }
    }

    fn draw(&self, net: &str) -> Draw {
        let volts = voltages(&self.doc);
        draws(&self.doc, &tree::build(&self.doc), &volts)[&self.id(net)].clone()
    }

    /// J1 12 V – F1 – U1 5 V out of `MAIN` – U2 3.3 V – U3 on `CORE`.
    fn complete() -> (Setup, OurId, OurId) {
        let mut t = Setup::new();
        t.take("RET", NetRole::Ground);
        for net in ["VIN_RAW", "MAIN", "CORE"] {
            t.take(net, NetRole::Supply);
        }
        let j1 = t.add("J1", "VIN_RAW", Part::Source).unwrap();
        if let DeviceKind::Source { v_uv, .. } = &mut t.device(j1).kind {
            *v_uv = Some(12_000_000);
        }
        t.device(j1).max_current_ua = Some(2_000_000);
        t.add("F1", "VIN_RAW", Part::Resistor).unwrap();
        let u1 = t
            .doc
            .devices
            .iter()
            .find(|d| d.component.designator == "U1");
        assert!(
            u1.is_none(),
            "U1 has no power pin on a net of the document yet"
        );
        // the fuse brought VIN in
        edit::add_loads(&mut t.doc, &t.s.netlist, &mut t.ids);
        let u1 = t
            .doc
            .devices
            .iter()
            .find(|d| d.component.designator == "U1");
        let u1 = u1.unwrap().id;
        edit::change_part(&mut t.doc, &t.s.netlist, u1, Part::Regulator, &mut t.ids).unwrap();
        let u2 = t
            .doc
            .devices
            .iter()
            .find(|d| d.component.designator == "U2");
        let u2 = u2.unwrap().id;
        edit::change_part(&mut t.doc, &t.s.netlist, u2, Part::Regulator, &mut t.ids).unwrap();
        for (id, v, i) in [
            (
                u1,
                5_000_000,
                RegulatorInput::Efficiency { ppm: Some(800_000) },
            ),
            (u2, 3_300_000, RegulatorInput::Bias { na: Some(1_500) }),
        ] {
            if let DeviceKind::Regulator {
                v_out_uv, input, ..
            } = &mut t.device(id).kind
            {
                (*v_out_uv, *input) = (Some(v), i);
            }
        }
        t.load_current("U3", 1_000_000);
        (t, u1, u2)
    }
}

#[test]
fn a_ticked_net_brings_its_power_pins_as_loads_without_a_current() {
    let mut t = Setup::new();
    t.take("CORE", NetRole::Supply);
    // nothing to return to yet
    assert_eq!(t.devices(), []);
    t.take("RET", NetRole::Ground);
    let on = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(t.devices(), [on("U2", "CORE"), on("U3", "CORE")]);
    for d in &t.doc.devices {
        assert_eq!(d.kind.missing_values(), ["current_ua"], "never 0");
    }
    // ticking again adds nothing
    t.take("CORE", NetRole::Supply);
    assert_eq!(t.doc.devices.len(), 2);
    t.doc.validate().unwrap();
    let e = edit::take_net(
        &mut t.doc,
        &t.s.netlist,
        "NOPE",
        NetRole::Supply,
        &mut t.ids,
    );
    assert_eq!(e.unwrap_err(), "The design has no net NOPE");
}

#[test]
fn a_net_taken_out_takes_its_devices_along_and_can_be_refused() {
    let mut t = Setup::new();
    t.take("RET", NetRole::Ground);
    t.take("CORE", NetRole::Supply);
    edit::drop_net(&mut t.doc, "CORE", true);
    assert_eq!(t.devices(), []);
    assert_eq!(t.doc.net(t.id("CORE")).unwrap().role, NetRole::NotPower);
    edit::drop_net(&mut t.doc, "RET", false);
    assert_eq!(t.doc.nets.len(), 1);
}

#[test]
fn a_regulator_takes_the_place_of_both_loads_and_finds_its_input() {
    let (t, u1, u2) = Setup::complete();
    let on = |a: &str, b: &str| (a.to_string(), b.to_string());
    let mut devices = t.devices();
    devices.sort();
    // U2 had a load on MAIN and one on CORE
    assert_eq!(
        devices,
        [
            on("F1", "VIN_RAW"),
            on("J1", "VIN_RAW"),
            on("U1", "VIN"),
            on("U2", "MAIN"),
            on("U3", "CORE")
        ]
    );
    let findings = check(&t.doc, t.netlist());
    let texts: Vec<String> = findings.iter().map(|f| f.describe(&t.doc)).collect();
    assert_eq!(texts, ["F1: Resistance missing"]);
    assert_ne!(u1, u2);
}

#[test]
fn a_change_that_is_not_possible_says_why_and_changes_nothing() {
    let mut t = Setup::new();
    t.take("CORE", NetRole::Supply);
    let before = t.doc.clone();
    for (part, why) in [
        (Part::Source, "Choose the return net first"),
        (
            Part::Regulator,
            "U3 is on one supply net only: tick its input and its output net",
        ),
        (Part::Resistor, "U3 does not lead to another power net"),
    ] {
        assert_eq!(t.add("U3", "CORE", part).unwrap_err(), why);
        assert_eq!(t.doc, before);
    }
}

#[test]
fn a_series_part_brings_the_net_behind_it_and_can_be_turned_round() {
    let mut t = Setup::new();
    t.take("RET", NetRole::Ground);
    t.take("CORE", NetRole::Supply);
    let fb1 = t.add("FB1", "CORE", Part::Series).unwrap();
    assert_eq!(t.doc.net(t.id("CORE_A")).unwrap().role, NetRole::Supply);
    assert_eq!(t.device(fb1).kind.missing_values(), ["r_uohm", "v_drop_uv"]);
    let before = t.device(fb1).kind.clone();
    assert!(edit::swap_sides(&mut t.doc, fb1));
    let DeviceKind::Series { a, .. } = &t.device(fb1).kind.clone() else {
        panic!("a series part")
    };
    assert_eq!(a.net, t.id("CORE_A"));
    edit::swap_sides(&mut t.doc, fb1);
    assert_eq!(t.device(fb1).kind, before);
    // a resistor is the same part without a fixed drop
    edit::change_part(&mut t.doc, &t.s.netlist, fb1, Part::Resistor, &mut t.ids).unwrap();
    assert_eq!(Part::of(&t.device(fb1).kind), Part::Resistor);
    assert_eq!(t.device(fb1).kind.missing_values(), ["r_uohm"]);
}

#[test]
fn an_ignored_component_is_not_asked_for_again() {
    let mut t = Setup::new();
    t.take("RET", NetRole::Ground);
    t.take("CORE", NetRole::Supply);
    let u3 = t.part("U3");
    edit::ignore(&mut t.doc, &t.s.netlist, &u3);
    assert_eq!(edit::add_loads(&mut t.doc, &t.s.netlist, &mut t.ids), 0);
    let listed = |t: &Setup| {
        let all = edit::candidates(&t.doc, t.netlist());
        all.iter().any(|c| c.component == u3)
            || check(&t.doc, t.netlist())
                .iter()
                .any(|f| f.describe(&t.doc).starts_with("U3"))
    };
    assert!(!listed(&t));
    t.doc.validate().unwrap();
    edit::unignore(&mut t.doc, &t.s.netlist, &u3);
    assert!(listed(&t));
}

#[test]
fn voltages_are_counted_from_the_return() {
    let (mut t, u1, _) = Setup::complete();
    let at = |t: &Setup, net: &str| voltages(&t.doc).nets.get(&t.id(net)).copied();
    for (net, uv) in [
        ("RET", 0),
        ("VIN_RAW", 12_000_000),
        ("VIN", 12_000_000),
        ("MAIN", 5_000_000),
        ("CORE", 3_300_000),
    ] {
        assert_eq!(at(&t, net), Some(uv), "{net}");
    }
    // a diode drop in the fuse's place
    for d in &mut t.doc.devices {
        if let DeviceKind::Series { v_drop_uv, .. } = &mut d.kind {
            *v_drop_uv = Some(300_000);
        }
    }
    assert_eq!(at(&t, "VIN"), Some(11_700_000));
    // the return moved to the output of the regulator: the same source now makes negative rails
    t.doc.nets.iter_mut().for_each(|n| {
        n.role = match n.net.as_str() {
            "MAIN" => NetRole::Ground,
            _ => NetRole::Supply,
        }
    });
    assert_eq!(at(&t, "MAIN"), Some(0));
    assert_eq!(at(&t, "RET"), Some(-5_000_000));
    assert_eq!(at(&t, "CORE"), Some(-1_700_000));
    // without a return nothing has a voltage
    edit::drop_net(&mut t.doc, "MAIN", false);
    assert_eq!(voltages(&t.doc).nets.len(), 0);
    let _ = u1;
}

#[test]
fn a_negative_supply_is_below_the_return_and_a_contradiction_is_named() {
    let mut t = Setup::new();
    t.take("RET", NetRole::Ground);
    t.take("VIN_RAW", NetRole::Supply);
    let j1 = t.add("J1", "VIN_RAW", Part::Source).unwrap();
    let set = |t: &mut Setup, id, v| {
        if let DeviceKind::Source { v_uv, .. } = &mut t.device(id).kind {
            *v_uv = Some(v);
        }
    };
    set(&mut t, j1, -5_000_000);
    let v = voltages(&t.doc);
    assert_eq!(v.nets[&t.id("VIN_RAW")], -5_000_000);
    assert_eq!(v.conflicts, []);
    // a second source on the same net with another voltage
    let twin = t.doc.devices[0].clone();
    let second = t.doc.add_device(twin.component, twin.kind, &mut t.ids);
    set(&mut t, second, 3_000_000);
    assert_eq!(voltages(&t.doc).conflicts, [second]);
}

#[test]
fn the_current_of_a_rail_adds_up_through_series_parts_and_regulators() {
    let (mut t, ..) = Setup::complete();
    let (core, main) = (t.draw("CORE"), t.draw("MAIN"));
    assert_eq!((core.ua, core.unknown.len()), (1_000_000, 0));
    // linear: output current + 1.5 µA of its own, rounded up
    assert_eq!(main.ua, 1_000_002);
    // switching: 5 V · 1.000002 A / (80 % · 12 V) = 0.520834 A
    let raw = t.draw("VIN_RAW");
    assert_eq!(raw.ua, 520_834);
    assert_eq!(t.draw("VIN").ua, raw.ua);
    assert_eq!(raw.available_ua, Some(2_000_000));
    assert_eq!(main.available_ua, None);
    assert!(!raw.shared && !main.shared);

    // an open current is named on every rail above it
    for d in &mut t.doc.devices {
        if let DeviceKind::Load { current, .. } = &mut d.kind {
            *current = LoadCurrent::Total(None);
        }
    }
    let raw = t.draw("VIN_RAW");
    let u3 = t
        .doc
        .devices
        .iter()
        .find(|d| d.component.designator == "U3");
    assert_eq!(raw.unknown, [u3.unwrap().id]);
}

#[test]
fn parts_in_parallel_do_not_count_a_load_twice() {
    let (mut t, ..) = Setup::complete();
    let f1 = t
        .doc
        .devices
        .iter()
        .find(|d| d.component.designator == "F1");
    let twin = f1.unwrap().clone();
    let mut second = twin.component;
    second.designator = "F2".into();
    t.doc.add_device(second, twin.kind, &mut t.ids);
    let raw = t.draw("VIN_RAW");
    assert_eq!((raw.ua, raw.shared), (520_834, false));
}

#[test]
fn a_resistor_to_the_return_is_a_load() {
    let (mut t, ..) = Setup::complete();
    let fuse = t
        .doc
        .devices
        .iter()
        .position(|d| d.component.designator == "F1");
    let ret = t.id("RET");
    let mut bleed = t.doc.devices[fuse.unwrap()].kind.clone();
    if let DeviceKind::Series { r_uohm, b, .. } = &mut bleed {
        b.net = ret;
        *r_uohm = Some(24_000_000);
    }
    let part = ComponentRef {
        designator: "R9".into(),
        source_key: None,
    };
    let r9 = t.doc.add_device(part, bleed, &mut t.ids);
    // 12 V / 24 Ω
    assert_eq!(t.draw("VIN_RAW").ua, 520_834 + 500_000);
    if let DeviceKind::Series { r_uohm, .. } = &mut t.device(r9).kind {
        *r_uohm = None;
    }
    assert_eq!(t.draw("VIN_RAW").unknown, [r9]);
}

#[test]
fn the_physical_data_reach_the_problem_and_an_assumption_is_named() {
    let given = Copper {
        temperature_mc: Some(85_000),
        plating_nm: Some(20_000),
    };
    assert_eq!(problem::material(&given).temp_c, 85.0);
    assert_eq!(problem::plating(&given), Some(20e-6));
    assert_eq!(problem::copper_assumptions(&given), []);
    let open = Copper::default();
    assert_eq!(problem::material(&open).temp_c, 20.0);
    assert_eq!(problem::plating(&open), None);
    assert!(problem::copper_assumptions(&open)[0]
        .detail
        .contains("20 °C"));
    let edge = |d| problem::mesh(d).max_edge_m;
    assert!(
        edge(Detail::Coarse) > edge(Detail::Normal) && edge(Detail::Normal) > edge(Detail::Fine)
    );
}

/// Resistors between a rail and the return (bleeders, loads drawn as resistors) are loads of their rail; nothing is
/// followed through the return. The order of the designators makes no difference.
#[test]
fn resistors_to_the_return_are_loads_of_their_rail() {
    for names in [("R1", "R2"), ("R2", "R1"), ("A1", "Z1"), ("Z1", "A1")] {
        for turned in [false, true] {
            let (mut t, ..) = Setup::complete();
            let ret = t.id("RET");
            for (name, net, r) in [(names.0, "VIN", 24_000_000), (names.1, "CORE", 3_300_000)] {
                let pins = |net, pin: &str| Pins {
                    net,
                    pins: vec![pin.to_string()],
                };
                let (mut a, mut b) = (pins(t.id(net), "1"), pins(ret, "2"));
                if turned {
                    std::mem::swap(&mut a, &mut b);
                }
                let kind = DeviceKind::Series {
                    r_uohm: Some(r),
                    v_drop_uv: Some(0),
                    a,
                    b,
                };
                let component = ComponentRef {
                    designator: name.to_string(),
                    source_key: None,
                };
                t.doc.add_device(component, kind, &mut t.ids);
            }
            // CORE: 1 A + 3.3 V / 3.3 Ω. MAIN: that and 1.5 µA, rounded up. VIN: 12 V / 24 Ω and
            // 5 V · 2.000002 A / (80 % · 12 V) = 1.041667 A
            for (net, ua) in [
                ("CORE", 2_000_000),
                ("MAIN", 2_000_002),
                ("VIN", 1_541_667),
                ("VIN_RAW", 1_541_667),
            ] {
                let d = t.draw(net);
                assert!((d.ua - ua).abs() <= 1, "{names:?} {net}: {} µA", d.ua);
                assert!(d.unknown.is_empty() && !d.shared, "{names:?} {net}");
            }
            let tree = tree::build(&t.doc);
            assert_eq!(tree.unfed, []);
            assert_eq!((tree.loops, tree.several_feeds), (vec![], vec![]));
        }
    }
}

/// A diode from the return to the rail (a clamp, a freewheeling diode) carries nothing at the nominal voltage.
#[test]
fn a_diode_against_its_direction_draws_nothing() {
    let (mut t, ..) = Setup::complete();
    for (forward, ua) in [(false, 1_000_000), (true, 3_600_000)] {
        let pins = |net| Pins {
            net,
            pins: vec!["1".into()],
        };
        let (mut a, mut b) = (pins(t.id("RET")), pins(t.id("CORE")));
        if forward {
            std::mem::swap(&mut a, &mut b);
        }
        let kind = DeviceKind::Series {
            r_uohm: Some(1_000_000),
            v_drop_uv: Some(700_000),
            a,
            b,
        };
        let component = ComponentRef {
            designator: "D1".into(),
            source_key: None,
        };
        let id = t.doc.add_device(component, kind, &mut t.ids);
        // forward: 1 A + (3.3 V - 0.7 V) / 1 Ω
        assert_eq!(t.draw("CORE").ua, ua);
        t.doc.devices.retain(|d| d.id != id);
    }
}

/// A resistor or a diode to the return does not make a rail 0 V: without a given voltage the rail has none, and the
/// current of the part is not known.
#[test]
fn a_part_to_the_return_gives_a_rail_no_voltage() {
    for drop in [0, 700_000] {
        for turned in [false, true] {
            let (mut t, u1, u2) = Setup::complete();
            for id in [u1, u2] {
                if let DeviceKind::Regulator { v_out_uv, .. } = &mut t.device(id).kind {
                    *v_out_uv = None;
                }
            }
            let pins = |net| Pins {
                net,
                pins: vec!["1".into()],
            };
            let (mut a, mut b) = (pins(t.id("CORE")), pins(t.id("RET")));
            if turned {
                std::mem::swap(&mut a, &mut b);
            }
            let kind = DeviceKind::Series {
                r_uohm: Some(3_300_000),
                v_drop_uv: Some(drop),
                a,
                b,
            };
            let component = ComponentRef {
                designator: "R1".into(),
                source_key: None,
            };
            let r1 = t.doc.add_device(component, kind, &mut t.ids);
            let volts = voltages(&t.doc);
            for net in ["CORE", "MAIN"] {
                assert_eq!(volts.nets.get(&t.id(net)), None, "{net}");
            }
            let core = t.draw("CORE");
            assert_eq!((core.ua, &core.unknown[..]), (1_000_000, &[r1][..]));
            assert!(t.draw("VIN_RAW").unknown.contains(&r1));
        }
    }
}

/// A series part between two nets of the document.
fn series(t: &mut Setup, name: &str, (a, b): (&str, &str), drop: Option<i64>) -> OurId {
    let pins = |net| Pins {
        net,
        pins: vec!["1".into()],
    };
    let kind = DeviceKind::Series {
        r_uohm: Some(10_000),
        v_drop_uv: drop,
        a: pins(t.id(a)),
        b: pins(t.id(b)),
    };
    let component = ComponentRef {
        designator: name.into(),
        source_key: None,
    };
    t.doc.add_device(component, kind, &mut t.ids)
}

/// `complete()` with one more supply net that nothing feeds.
fn with_aux() -> Setup {
    let (mut t, ..) = Setup::complete();
    t.take("SCL", NetRole::Supply);
    t
}

fn volts(t: &Setup, net: &str) -> Option<i64> {
    voltages(&t.doc).nets.get(&t.id(net)).copied()
}

/// A drop nobody has given is not 0 V: the net behind it has no voltage until the drop is known.
#[test]
fn a_missing_drop_leaves_the_voltage_behind_it_open() {
    let mut t = with_aux();
    let d1 = series(&mut t, "D1", ("MAIN", "SCL"), None);
    assert_eq!(volts(&t, "SCL"), None);
    if let DeviceKind::Series { v_drop_uv, .. } = &mut t.device(d1).kind {
        *v_drop_uv = Some(700_000);
    }
    assert_eq!(volts(&t, "SCL"), Some(4_300_000));
    // also on the way to a regulator: its input current is then not known
    for d in &mut t.doc.devices {
        if let (true, DeviceKind::Series { v_drop_uv, .. }) =
            (d.component.designator == "F1", &mut d.kind)
        {
            *v_drop_uv = None;
        }
    }
    assert_eq!(volts(&t, "VIN"), None);
    let u1 = t.doc.devices.iter();
    let u1 = u1
        .clone()
        .find(|d| d.component.designator == "U1")
        .unwrap()
        .id;
    assert!(t.draw("VIN_RAW").unknown.contains(&u1));
}

/// A diode feeds only in its direction; a net behind its cathode does not lift the anode to 5.7 V.
#[test]
fn a_diode_feeds_no_net_against_its_direction() {
    let mut t = with_aux();
    series(&mut t, "D1", ("SCL", "MAIN"), Some(700_000));
    assert_eq!(volts(&t, "SCL"), None);
    // nor does it make a voltage of less than its drop
    let mut t = with_aux();
    series(&mut t, "D1", ("CORE", "SCL"), Some(3_300_000));
    assert_eq!(volts(&t, "SCL"), None);
    // a part without a drop leads both ways
    for ends in [("SCL", "MAIN"), ("MAIN", "SCL")] {
        let mut t = with_aux();
        series(&mut t, "R1", ends, Some(0));
        assert_eq!(volts(&t, "SCL"), Some(5_000_000));
    }
}

/// Two supplies joined by diodes: the higher one feeds, whichever comes first in the document.
#[test]
fn of_two_diodes_the_higher_supply_counts() {
    for order in [["VIN", "MAIN"], ["MAIN", "VIN"]] {
        let mut t = with_aux();
        for (i, from) in order.into_iter().enumerate() {
            series(&mut t, &format!("D{i}"), (from, "SCL"), Some(500_000));
        }
        assert_eq!(volts(&t, "SCL"), Some(11_500_000));
    }
}

/// A stored reference keeps its link when the design is numbered anew.
#[test]
fn a_renumbered_component_is_still_the_same_part() {
    let mut t = Setup::new();
    t.take("RET", NetRole::Ground);
    t.take("CORE", NetRole::Supply);
    let mut all = t.s.netlist.components.iter_mut();
    let c = all.find(|c| c.designator == "U3").unwrap();
    c.designator = "U30".into();
    let now = component_ref(c);
    edit::ignore(&mut t.doc, &t.s.netlist, &now);
    assert!(t.devices().iter().all(|(d, _)| d != "U3"));
    // the other way round: stored with the new name, asked for with the old one
    let old = ComponentRef {
        designator: "U3".into(),
        ..now
    };
    edit::ignore(&mut t.doc, &t.s.netlist, &old);
    assert_eq!(t.doc.ignored.len(), 1);
    edit::unignore(&mut t.doc, &t.s.netlist, &old);
    assert_eq!(t.doc.ignored, []);
}

/// What a source delivers stays when it becomes a regulator, and the other way.
#[test]
fn a_changed_kind_keeps_the_values_of_its_output() {
    let (mut t, u1, _) = Setup::complete();
    t.device(u1).max_current_ua = Some(3_000_000);
    if let DeviceKind::Regulator { r_out_uohm, .. } = &mut t.device(u1).kind {
        *r_out_uohm = Some(2_000);
    }
    let change = |t: &mut Setup, part| {
        edit::change_part(&mut t.doc, &t.s.netlist, u1, part, &mut t.ids).unwrap();
    };
    change(&mut t, Part::Source);
    let DeviceKind::Source {
        v_uv, r_out_uohm, ..
    } = &t.device(u1).kind
    else {
        panic!("a source")
    };
    assert_eq!((*v_uv, *r_out_uohm), (Some(5_000_000), Some(2_000)));
    change(&mut t, Part::Regulator);
    let DeviceKind::Regulator {
        v_out_uv,
        r_out_uohm,
        input,
        ..
    } = &t.device(u1).kind
    else {
        panic!("a regulator")
    };
    assert_eq!((*v_out_uv, *r_out_uohm), (Some(5_000_000), Some(2_000)));
    assert_eq!(
        *input,
        RegulatorInput::Efficiency { ppm: None },
        "open again"
    );
    assert_eq!(t.device(u1).max_current_ua, Some(3_000_000));
}

/// A supply net fed by nothing.
fn net(t: &mut Setup, name: &str) {
    let id = tr_model::our_id::mint(tr_model::our_id::IdKind::PowerRail, &mut t.ids);
    let mut n = t.doc.nets[0].clone();
    (n.id, n.net, n.role) = (id, name.into(), NetRole::Supply);
    t.doc.nets.push(n);
}

fn part(t: &mut Setup, name: &str, kind: DeviceKind) -> OurId {
    let component = ComponentRef {
        designator: name.into(),
        source_key: None,
    };
    t.doc.add_device(component, kind, &mut t.ids)
}

fn pins(t: &Setup, net: &str) -> Pins {
    Pins {
        net: t.id(net),
        pins: vec!["1".into()],
    }
}

fn load(t: &mut Setup, name: &str, net: &str, ua: i64) -> OurId {
    let (pos, neg) = (pins(t, net), pins(t, "RET"));
    let current = LoadCurrent::Total(Some(ua));
    part(t, name, DeviceKind::Load { current, pos, neg })
}

/// A switching regulator without losses.
fn switcher(t: &mut Setup, name: &str, (from, to): (&str, &str), v: i64) -> OurId {
    let kind = DeviceKind::Regulator {
        v_out_uv: Some(v),
        r_out_uohm: Some(0),
        input: RegulatorInput::Efficiency {
            ppm: Some(1_000_000),
        },
        in_pos: pins(t, from),
        in_neg: pins(t, "RET"),
        out_pos: pins(t, to),
        out_neg: pins(t, "RET"),
    };
    part(t, name, kind)
}

/// Two diodes lead to SCL, from CORE (3.3 V) and from MAIN (5 V); behind it 3 V and 1 A. The current belongs to MAIN,
/// where the voltage comes from, whichever diode the tree shows first.
#[test]
fn the_current_behind_two_diodes_goes_where_the_voltage_comes_from() {
    for (low, high) in [("D1", "Z2"), ("Z2", "D1")] {
        let mut t = with_aux();
        let main = t.draw("MAIN").ua;
        series(&mut t, low, ("CORE", "SCL"), Some(300_000));
        series(&mut t, high, ("MAIN", "SCL"), Some(300_000));
        net(&mut t, "AUX");
        switcher(&mut t, "U8", ("SCL", "AUX"), 3_000_000);
        load(&mut t, "U9", "AUX", 1_000_000);
        assert_eq!(volts(&t, "SCL"), Some(4_700_000));
        // 3 V · 1 A / 4.7 V
        assert_eq!(t.draw("SCL").ua, 638_297);
        assert_eq!(t.draw("CORE").ua, 1_000_000, "{low} {high}");
        assert_eq!(t.draw("MAIN").ua, main + 638_297, "{low} {high}");
        // every rail that can carry a part says so
        for net in ["SCL", "CORE", "MAIN"] {
            assert!(t.draw(net).shared, "{net}");
        }
        assert!(!t.draw("AUX").shared);
    }
}

/// The higher of two supplies has a diode without a drop: neither the voltage behind it nor what depends on it is
/// known. A lower supply cannot change the voltage, so its missing drop leaves it as it is.
#[test]
fn a_missing_value_leaves_open_only_what_it_can_change() {
    for (from, settled) in [("VIN", None), ("CORE", Some(4_500_000))] {
        let mut t = with_aux();
        series(&mut t, "D1", (from, "SCL"), None);
        series(&mut t, "D2", ("MAIN", "SCL"), Some(500_000));
        net(&mut t, "AUX");
        let u8 = switcher(&mut t, "U8", ("SCL", "AUX"), 3_000_000);
        load(&mut t, "U9", "AUX", 1_000_000);
        assert_eq!(volts(&t, "SCL"), settled, "{from}");
        assert_eq!(t.draw("SCL").unknown.contains(&u8), settled.is_none());
        assert_eq!(volts(&t, "AUX"), Some(3_000_000));
    }
    // a source without a voltage may be the higher one
    let mut t = with_aux();
    series(&mut t, "D2", ("MAIN", "SCL"), Some(500_000));
    net(&mut t, "EXT");
    series(&mut t, "D1", ("EXT", "SCL"), Some(500_000));
    assert_eq!(volts(&t, "SCL"), Some(4_500_000), "nothing feeds EXT");
    let (pos, neg) = (pins(&t, "EXT"), pins(&t, "RET"));
    let kind = DeviceKind::Source {
        v_uv: None,
        r_out_uohm: Some(0),
        pos,
        neg,
    };
    part(&mut t, "J8", kind);
    assert_eq!((volts(&t, "SCL"), volts(&t, "EXT")), (None, None));
}

/// A diode in a negative rail: the anode is the load side, 0.7 V nearer to the return.
#[test]
fn a_diode_brings_a_negative_rail_on() {
    let mut t = with_aux();
    net(&mut t, "NEG");
    let (pos, neg) = (pins(&t, "NEG"), pins(&t, "RET"));
    let kind = DeviceKind::Source {
        v_uv: Some(-5_000_000),
        r_out_uohm: Some(0),
        pos,
        neg,
    };
    part(&mut t, "J8", kind);
    let d1 = series(&mut t, "D1", ("SCL", "NEG"), Some(700_000));
    let u9 = load(&mut t, "U9", "SCL", 250_000);
    assert_eq!(volts(&t, "SCL"), Some(-4_300_000));
    assert_eq!((t.draw("SCL").ua, t.draw("NEG").ua), (250_000, 250_000));
    let unfed = tree::build(&t.doc).unfed;
    assert!(!unfed.contains(&d1) && !unfed.contains(&u9));
    // a load on another return has no way back
    let lost = Finding::NoReturn { device: u9 };
    assert!(!check(&t.doc, t.netlist()).contains(&lost));
    net(&mut t, "RET2");
    t.doc.nets.last_mut().unwrap().role = NetRole::Ground;
    let other = pins(&t, "RET2");
    if let DeviceKind::Load { neg, .. } = &mut t.device(u9).kind {
        *neg = other;
    }
    assert!(check(&t.doc, t.netlist()).contains(&lost));
    // the other way round it conducts nothing
    if let DeviceKind::Series { a, b, .. } = &mut t.device(d1).kind {
        std::mem::swap(a, b);
    }
    assert_eq!(volts(&t, "SCL"), None);
}

/// A drop below zero would give 5.7 V behind 5 V: it is no value.
#[test]
fn a_drop_below_zero_makes_no_voltage() {
    let mut t = with_aux();
    series(&mut t, "D1", ("MAIN", "SCL"), Some(-700_000));
    assert_eq!(volts(&t, "SCL"), None);
}

/// Networks made at random with missing values: whatever the user fills in, a voltage that was settled before stays,
/// and the order of the devices makes no difference.
#[test]
fn a_settled_voltage_does_not_depend_on_a_missing_value() {
    let mut seed = 7u64;
    let mut roll = move |n: u64| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) % n
    };
    let names = ["N0", "N1", "N2", "N3", "N4", "N5"];
    let (mut settled, mut left_open) = (0, 0);
    for round in 0..400 {
        let mut t = Setup::new();
        t.take("RET", NetRole::Ground);
        t.doc.devices.clear();
        for n in names {
            net(&mut t, n);
        }
        // one direction a round: rails of both signs joined by parts are no supply
        let sign = [1, -1][round % 2];
        for (i, at) in names.iter().take(2).enumerate() {
            let kind = DeviceKind::Source {
                v_uv: (roll(4) > 0).then(|| sign * (1 + roll(12) as i64) * 1_000_000),
                r_out_uohm: Some(0),
                pos: pins(&t, at),
                neg: pins(&t, "RET"),
            };
            part(&mut t, &format!("J{i}"), kind);
        }
        for i in 0..6 {
            let (a, b) = (names[roll(6) as usize], names[roll(6) as usize]);
            let drop = (roll(4) > 0).then(|| roll(4) as i64 * 400_000);
            if a != b {
                series(&mut t, &format!("D{i}"), (a, b), drop);
            }
        }
        let before = voltages(&t.doc).nets;
        settled += before.len();
        left_open += names.len() + 1 - before.len();
        t.doc.devices.reverse();
        assert_eq!(voltages(&t.doc).nets, before, "round {round}");
        for _ in 0..4 {
            let mut full = t.doc.clone();
            for d in &mut full.devices {
                match &mut d.kind {
                    DeviceKind::Source { v_uv, .. } if v_uv.is_none() => {
                        *v_uv = Some(sign * roll(20) as i64 * 1_000_000);
                    }
                    DeviceKind::Series { v_drop_uv, .. } if v_drop_uv.is_none() => {
                        *v_drop_uv = Some(roll(5) as i64 * 500_000);
                    }
                    _ => {}
                }
            }
            let after = voltages(&full).nets;
            for (net, v) in &before {
                assert_eq!(after.get(net), Some(v), "round {round}");
            }
        }
    }
    assert!(settled > 800 && left_open > 400, "{settled} {left_open}");
}

/// A source of `v` µV on `hot` against RET.
fn source(t: &mut Setup, name: &str, hot: &str, v: Option<i64>) -> OurId {
    let kind = DeviceKind::Source {
        v_uv: v,
        r_out_uohm: Some(0),
        pos: pins(t, hot),
        neg: pins(t, "RET"),
    };
    part(t, name, kind)
}

/// Two negative supplies with a diode each: the direction of both follows from the polarity of the rails, not from
/// which of them wins, and not from a voltage that is still missing.
#[test]
fn two_negative_supplies_carry_their_own_loads() {
    for negb in [Some(-3_000_000), None] {
        let mut t = with_aux();
        for n in ["NEGA", "NEGB"] {
            net(&mut t, n);
        }
        source(&mut t, "J8", "NEGA", Some(-5_000_000));
        source(&mut t, "J9", "NEGB", negb);
        series(&mut t, "D1", ("SCL", "NEGA"), Some(700_000));
        series(&mut t, "D2", ("SCL", "NEGB"), Some(700_000));
        load(&mut t, "U8", "SCL", 100_000);
        load(&mut t, "U9", "NEGB", 1_000_000);
        assert_eq!(volts(&t, "SCL"), negb.map(|_| -4_300_000));
        assert_eq!(tree::build(&t.doc).unfed, [], "{negb:?}");
        let (a, b) = (t.draw("NEGA"), t.draw("NEGB"));
        assert_eq!((a.ua, b.ua), (100_000, 1_000_000), "{negb:?}");
        assert!(a.shared && b.shared, "either can carry SCL");
    }
}

/// SYS is held by a regulator on BAT, or by a source; USB leads to it through a diode as well. The current belongs to
/// what holds the voltage.
#[test]
fn a_held_net_draws_from_what_holds_it() {
    for (by_regulator, diode) in [(true, "D1"), (true, "Z9"), (false, "D1"), (false, "Z9")] {
        let mut t = with_aux();
        for n in ["USB", "BAT", "SYS"] {
            net(&mut t, n);
        }
        source(&mut t, "J7", "USB", Some(5_000_000));
        source(&mut t, "J8", "BAT", Some(4_000_000));
        series(&mut t, diode, ("USB", "SYS"), Some(300_000));
        match by_regulator {
            true => switcher(&mut t, "U8", ("BAT", "SYS"), 5_000_000),
            false => source(&mut t, "J9", "SYS", Some(5_000_000)),
        };
        load(&mut t, "U9", "SYS", 1_000_000);
        let (usb, bat) = (t.draw("USB"), t.draw("BAT"));
        // 5 V · 1 A / 4 V
        let expected = if by_regulator { 1_250_000 } else { 0 };
        assert_eq!((usb.ua, bat.ua), (0, expected), "{diode}");
        assert_eq!((usb.shared, bat.shared), (true, by_regulator));
        assert_eq!(t.draw("SYS").ua, 1_000_000);
    }
}
