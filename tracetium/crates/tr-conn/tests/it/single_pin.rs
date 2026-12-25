//! The project option "Allow Single Pin Nets" (`NetlistSinglePinNets`): which pads have a net on the board. The table
//! is MEASURED in the reference tool (one sheet of eleven resistors, six projects, Update PCB on an empty board, the nets
//! read from the saved boards); the expected lists are that measurement, not computed.
use crate::classes::B;
use crate::net_names::with_entry_out;
use crate::off_sheet::{Draw, On, On::*, Project};
use std::collections::BTreeMap;
use tr_conn::{compile, single_pin_nets_allowed, Options, SheetIn};
use tr_model::sch::{SchKind, Sheet};
use tr_model::units::Point;

type Pads = BTreeMap<String, String>;

/// The measured cases, one per row: a resistor whose pin 1 is free and whose pin 2 is on …
fn sheet() -> Sheet {
    let mut b = B::default();
    let y = |row: u8| f64::from(row) * 500.0;
    for row in 1..=11 {
        b.part(&format!("R{row}"), (0.0, y(row)));
    }
    let named = |kind: SchKind, x: f64, row: u8, text: &str| {
        let mut o = B::obj(kind, x, y(row));
        o.text = text.into();
        o.name = text.into();
        o
    };
    for row in [1, 2, 3, 6] {
        b.line(SchKind::Wire, &[(300.0, y(row)), (600.0, y(row))]);
    }
    b.label(500.0, y(1), "LAB_A"); // a wire with a net label; row 2: a wire without a name
    b.add(named(SchKind::Port, 600.0, 3, "PORT_C"));
    b.add(named(SchKind::PowerPort, 300.0, 4, "PWR_D")); // on the pin; row 5: nothing at all
    b.add(named(SchKind::PowerPort, 600.0, 6, "PWR_W"));
    b.label(300.0, y(7), "LAB_F"); // on the pin
    for (row, net) in [(8, Some("LAB_2")), (10, None)] {
        let (a, z) = (y(row), y(row + 1));
        b.line(SchKind::Wire, &[(300.0, a), (300.0, z)]);
        if let Some(net) = net {
            b.label(300.0, a + 100.0, net);
        }
    }
    b.sheet("S.SchDoc")
}

/// Pad → net on the board with these lines in `[Design]`; pads without a net are left out.
fn pads(design: &str) -> Pads {
    let sheet = sheet();
    let sheets = [SheetIn {
        doc: "S.SchDoc",
        sheet: &sheet,
    }];
    let options = Options::from_prjpcb(&format!("[Design]\r\nVersion=1.0\r\n{design}"));
    let nl = compile(&sheets, &options);
    assert_eq!(nl.components.len(), 11);
    let of = |c: &tr_conn::CompiledComponent| {
        let pad = |(pad, net): &(String, Option<String>)| {
            Some((format!("{}-{pad}", c.designator), net.clone()?))
        };
        c.pins.iter().filter_map(pad).collect::<Vec<_>>()
    };
    nl.components.iter().flat_map(of).collect()
}

/// What the option off left, with the name of the net at the port.
fn named(port: &str) -> Pads {
    let list = [
        ("R1-2", "LAB_A"),
        ("R3-2", port),
        ("R4-2", "PWR_D"),
        ("R6-2", "PWR_W"),
        ("R7-2", "LAB_F"),
        ("R8-2", "LAB_2"),
        ("R9-2", "LAB_2"),
        ("R10-2", "NetR10_2"),
        ("R11-2", "NetR10_2"),
    ];
    list.map(|(a, b)| (a.to_string(), b.to_string())).into()
}

#[test]
fn without_the_key_or_off_a_lone_pin_has_a_net_only_with_a_label_or_port() {
    for key in ["", "NetlistSinglePinNets=0\r\n"] {
        assert_eq!(pads(key), named("NetR3_2"), "{key:?}");
        let ports = format!("{key}AllowPortNetNames=1\r\n");
        assert_eq!(pads(&ports), named("PORT_C"), "{key:?}");
    }
}

#[test]
fn switched_on_every_pin_has_a_net() {
    let mut want = named("NetR3_2");
    for pad in ["R2-2", "R5-1", "R5-2"] {
        want.insert(pad.into(), format!("Net{}", pad.replace('-', "_")));
    }
    for row in 1..=11 {
        want.insert(format!("R{row}-1"), format!("NetR{row}_1"));
    }
    assert_eq!(pads("NetlistSinglePinNets=1\r\n"), want);
}

/// What is on one of the two sheets, on one net.
enum Side {
    Nothing,
    /// A wire without a pin.
    Wire(&'static [On]),
    /// A wire on the pin of R1.
    Pin(&'static [On]),
}

impl Side {
    fn draw(&self) -> Draw {
        match self {
            Side::Nothing => Draw::default(),
            Side::Wire(names) => {
                let mut d = Draw::default();
                let mut w = Draw::at(SchKind::Wire, 0.0, 0.0);
                w.points = vec![Point::mil(100.0, 0.0), Point::mil(500.0, 0.0)];
                d.add(w);
                names.iter().for_each(|&n| d.name(500.0, 0.0, n));
                d
            }
            Side::Pin(names) => Draw::default().part("R1", true, names),
        }
    }
}

/// The net of R1 on the board: [option off, option on].
fn on_board(p: &Project, port_names: bool) -> [Option<String>; 2] {
    [false, true].map(|single_pin_nets| {
        let nl = p.compile_with(&Options {
            single_pin_nets,
            port_names,
            ..Options::default()
        });
        nl.components[0].pins[0].1.clone()
    })
}

#[test]
fn a_port_joined_to_a_sheet_entry_does_not_keep_the_net_of_a_lone_pin() {
    use Side::*;
    // (top sheet with the entry OUT, sheet below, the name while ports name nothing and while they do, kept when off) –
    // measured with a netlist of the reference tool that keeps named nets of one pin
    let auto = ["NetR1_1", "OUT"];
    for (i, (top, sub, names, kept)) in [
        (Nothing, Pin(&[Port("OUT")]), auto, false),
        (Wire(&[]), Pin(&[Port("OUT")]), auto, false),
        (Wire(&[Label("TL")]), Pin(&[Port("OUT")]), ["TL"; 2], true),
        (Pin(&[]), Wire(&[Port("OUT")]), auto, false),
        (Pin(&[]), Wire(&[Port("OUT"), Label("L")]), ["L"; 2], true),
        // a port no entry names
        (Nothing, Pin(&[Port("P")]), ["NetR1_1", "P"], true),
        (Nothing, Pin(&[Power("VP")]), ["VP"; 2], true),
        (Nothing, Pin(&[Connector("OFF")]), ["OFF"; 2], true),
        (Nothing, Pin(&[]), ["NetR1_1"; 2], false),
    ]
    .into_iter()
    .enumerate()
    {
        let p = Project::of(vec![
            ("Top.SchDoc", with_entry_out(top.draw())),
            ("Sub.SchDoc", sub.draw()),
        ]);
        for (port_names, name) in [false, true].into_iter().zip(names) {
            let name = Some(name.to_string());
            let want = [name.clone().filter(|_| kept), name];
            assert_eq!(on_board(&p, port_names), want, "row {i}, {port_names}");
        }
    }
}

#[test]
fn a_hidden_pin_that_touches_nothing_has_no_net_either_way() {
    for (hidden, on) in [(false, Some("NetR1_1".to_string())), (true, None)] {
        let mut p = Project::one(Draw::default().part("R1", false, &[]));
        let pin = |o: &&mut tr_model::sch::SchObject| o.kind == SchKind::Pin;
        p.0[0].1.objects.iter_mut().find(pin).unwrap().hidden = hidden;
        assert_eq!(on_board(&p, false), [None, on], "hidden: {hidden}");
    }
}

#[test]
fn the_key_counts_in_the_design_section_only() {
    for (text, on) in [
        ("", false),
        ("[Design]\nnetlistsinglepinnets=1\n", true),
        ("[Design]\nNetlistSinglePinNets= 1 \n", true),
        ("[Design]\nNetlistSinglePinNets=\n", false),
        (
            "[Other]\nNetlistSinglePinNets=1\n[Design]\nVersion=1.0\n",
            false,
        ),
    ] {
        assert_eq!(single_pin_nets_allowed(text), on, "{text:?}");
        assert_eq!(Options::from_prjpcb(text).single_pin_nets, on, "{text:?}");
    }
}

/// Parts of one hidden pin each: (designator, net of the parameter HiddenNet, key HiddenNetName of the pin itself),
/// and a visible part R9 with `on` on its wire.
fn hidden_pins(parts: &[(&str, Option<&str>, Option<&str>)], on: &[On]) -> Project {
    let mut d = Draw::default().part("R9", true, on);
    let mut pins = Vec::new();
    for (des, net, key) in parts {
        d = d.part(des, false, &[]);
        let mut o = Draw::at(SchKind::Parameter, 0.0, 0.0);
        o.name = "HiddenNet".into();
        o.text = net.unwrap_or_default().into();
        pins.push((d.add(o), key.map(String::from)));
    }
    let mut p = Project::one(d);
    let objects = &mut p.0[0].1.objects;
    for (parameter, key) in pins {
        let i = parameter.0 as usize; // the pin is the object before its parameter
        assert_eq!(objects[i - 1].kind, SchKind::Pin);
        objects[i - 1].hidden = true;
        if let Some(key) = key {
            objects[i - 1].props.set("HiddenNetName", key);
        }
        objects[i].owner = Some(objects[i - 1].id);
    }
    p
}

/// `part: net` of every pad with a net, the option off or on.
fn part_nets(p: &Project, single_pin_nets: bool) -> Vec<String> {
    let nl = p.compile_with(&Options {
        single_pin_nets,
        ..Options::default()
    });
    let of = |c: &tr_conn::CompiledComponent| {
        let net = c.pins[0].1.clone()?;
        Some(format!("{}: {net}", c.designator))
    };
    nl.components.iter().filter_map(of).collect()
}

#[test]
fn hidden_pins_are_on_the_net_their_parameter_names() {
    // measured: one pin counts with the option only, two pins always, the key of the pin itself names nothing
    let one = hidden_pins(&[("U1", Some("VHID"), None)], &[Label("SIG")]);
    assert_eq!(part_nets(&one, false), ["R9: SIG"]);
    assert_eq!(part_nets(&one, true), ["R9: SIG", "U1: VHID"]);
    let two = [("U1", Some("VHID"), None), ("U2", Some("VHID"), None)];
    let two = hidden_pins(&two, &[Label("SIG")]);
    for on in [false, true] {
        assert_eq!(part_nets(&two, on), ["R9: SIG", "U1: VHID", "U2: VHID"]);
    }
    let key = [("U1", None, Some("VHID")), ("U2", None, Some("VHID"))];
    let key = hidden_pins(&key, &[Label("SIG")]);
    for on in [false, true] {
        assert_eq!(part_nets(&key, on), ["R9: SIG"]);
    }
}

#[test]
fn a_hidden_pin_joins_the_power_port_of_its_name_and_not_what_it_lies_on() {
    // not measured: the documented purpose of a hidden pin's net, and no short to a wire drawn over the pin
    let u1 = [("U1", Some("GND"), None)];
    let p = hidden_pins(&u1, &[Power("GND")]);
    assert_eq!(part_nets(&p, false), ["R9: GND", "U1: GND"]);
    let mut p = hidden_pins(&u1, &[Label("SIG")]);
    let objects = &mut p.0[0].1.objects;
    let pin = objects.iter().find(|o| o.hidden).unwrap();
    let mut wire = Draw::at(SchKind::Wire, 0.0, 0.0);
    wire.points = vec![pin.pin_end(), Point::mil(500.0, 0.0)];
    wire.id = tr_model::sch::SchId(objects.len() as u32);
    objects.push(wire);
    assert_eq!(part_nets(&p, true), ["R9: SIG", "U1: GND"]);
}

#[test]
fn the_net_of_a_hidden_pin_is_read_from_a_sheet_file() {
    let file = std::env::temp_dir().join(format!("tr-conn-hidden-{}.SchDoc", std::process::id()));
    let mut records = Vec::new();
    for (i, x) in [(1, 300), (2, 600)] {
        let part = records.len() + 1;
        records.extend([
            format!("|RECORD=1|Location.X={x}|Location.Y=300|CurrentPartId=1|PartCount=2|LibReference=IC|UniqueID=PART{i}"),
            format!("|RECORD=2|OwnerIndex={part}|OwnerPartId=1|Location.X={x}|Location.Y=320|PinLength=20|PinConglomerate=37|Electrical=7|Designator=1|Name=VCC"),
            format!("|RECORD=41|OwnerIndex={}|IsHidden=T|Name=HiddenNet|Text=VHID", part + 1),
            format!("|RECORD=34|OwnerIndex={part}|Location.X={x}|Location.Y=305|Text=U{i}|Name=Designator"),
        ]);
    }
    let records: Vec<&str> = records.iter().map(String::as_str).collect();
    tr_io_refeda::sample::write_schdoc_records(&file, &records).unwrap();
    let sheet = tr_io_refeda::schdoc::read_schdoc(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    let p = Project(vec![("A.SchDoc", sheet)]);
    assert_eq!(part_nets(&p, false), ["U1: VHID", "U2: VHID"]);
}
