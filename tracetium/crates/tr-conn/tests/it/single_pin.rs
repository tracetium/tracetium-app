//! The project option "Allow Single Pin Nets" (`NetlistSinglePinNets`): which pads have a net on the board. The table
//! is MEASURED in the reference tool (one sheet of eleven resistors, six projects, Update PCB on an empty board, the nets
//! read from the saved boards); the expected lists are that measurement, not computed.
use crate::classes::B;
use std::collections::BTreeMap;
use tr_conn::{compile, single_pin_nets_allowed, Options, SheetIn};
use tr_model::sch::{SchKind, Sheet};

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
