//! Every export that carries nets – IPC-D-356A, IPC-2581 and ODB++ – lists every net of the board that has copper:
//! short and long names (longer than the 14 characters of an IPC-D-356A net field), names with a leading sign or a
//! dollar, lower case, a net with a single pad and a net that is only a via. IPC-D-356A lists the last two as N/C.

use tr_model::{mm, Board, Hole, Layer, PadShape, Point, Rect, Side};
use tr_out::assembly::Variant;

const NETS: &[&str] = &[
    "GND",
    "+3V3",
    "-RESET",
    "N$7",
    "clk",
    "SDA_1",
    "VERY_LONG_NET_NAME_123",
    "ANOTHER_VERY_LONG_NAME_456",
];
const SINGLE: &str = "SINGLE_PAD";
const VIA_ONLY: &str = "VIA_ONLY";

fn board() -> Board {
    let mut b = Board::builder(4, mm(1.6));
    b.outline_rect(Rect::new(Point::ORIGIN, Point::mm(60.0, 40.0)));
    for (i, name) in NETS.iter().enumerate() {
        let n = b.net(name);
        let x = 5.0 + 6.0 * i as f64;
        let c = b.add_component(
            &format!("R{}", i + 1),
            "R0603",
            Point::mm(x, 10.0),
            0.0,
            Side::Top,
        );
        b.add_smd_pad(
            Some(c),
            "1",
            Point::mm(x, 10.0),
            Layer::Copper(0),
            PadShape::rect(mm(0.8), mm(0.9)),
            Some(n),
        );
        b.add_th_pad(
            None,
            "TP",
            Point::mm(x, 20.0),
            PadShape::round(mm(1.6)),
            Hole::round(mm(0.8), true),
            Some(n),
        );
        b.add_track(
            Layer::Copper(0),
            Point::mm(x, 10.0),
            Point::mm(x, 20.0),
            mm(0.25),
            Some(n),
        );
    }
    let s = b.net(SINGLE);
    let c = b.add_component("J1", "X", Point::mm(10.0, 30.0), 0.0, Side::Top);
    b.add_smd_pad(
        Some(c),
        "1",
        Point::mm(10.0, 30.0),
        Layer::Copper(0),
        PadShape::rect(mm(1.0), mm(1.0)),
        Some(s),
    );
    let v = b.net(VIA_ONLY);
    b.add_via(Point::mm(30.0, 30.0), mm(0.6), mm(0.3), Some(v));
    b.build()
}

fn all_nets() -> Vec<&'static str> {
    NETS.iter().copied().chain([SINGLE, VIA_ONLY]).collect()
}

#[test]
fn ipc_d_356a_lists_every_net_of_two_or_more_points() {
    let bd = board();
    let text = String::from_utf8_lossy(&tr_out::netlist::ipc356(&bd).bytes).into_owned();
    // a name is in a record's net field (columns 4–17) or, when too long for it, in an alias line whose alias a
    // record uses
    let mut field_names = std::collections::BTreeSet::new();
    let mut aliases = std::collections::BTreeMap::new();
    for l in text.lines() {
        if let Some(rest) = l.strip_prefix("P  NNAME") {
            if let Some((k, name)) = rest.split_once(' ') {
                aliases.insert(format!("NNAME{k}"), name.trim().to_string());
            }
        } else if l.len() >= 17 && (l.starts_with("317") || l.starts_with("327")) {
            field_names.insert(l[3..17].trim().to_string());
        }
    }
    let mut missing = Vec::new();
    for n in NETS.iter().copied() {
        let direct = field_names.contains(n);
        let via_alias = aliases
            .iter()
            .any(|(k, v)| v == n && field_names.contains(k));
        if !direct && !via_alias {
            missing.push(n);
        }
    }
    assert!(missing.is_empty(), "missing nets {missing:?} in\n{text}");
    // a net of one pad or one via connects nothing: its record is there, as N/C (measured, ipc356_measured.rs)
    for (net, record) in [
        (SINGLE, "327N/C              J1    -1   "),
        (VIA_ONLY, "317N/C              VIA   -"),
    ] {
        assert!(!text.contains(net), "{net} in\n{text}");
        let of = text.lines().filter(|l| l.starts_with(record));
        assert_eq!(of.count(), 1, "{net} in\n{text}");
    }
}

#[test]
fn ipc_2581_lists_every_net() {
    let bd = board();
    let doc = tr_out::ipc2581::ipc2581(&bd, &Variant::default(), &Default::default());
    let xml = String::from_utf8_lossy(&doc.bytes).into_owned();
    let missing: Vec<&str> = all_nets()
        .into_iter()
        .filter(|n| !xml.contains(&format!("<LogicalNet name=\"{n}\"")))
        .collect();
    assert!(missing.is_empty(), "no LogicalNet for {missing:?}");
    let no_copper: Vec<&str> = all_nets()
        .into_iter()
        .filter(|n| !xml.contains(&format!("net=\"{n}\"")))
        .collect();
    assert!(
        no_copper.is_empty(),
        "no copper feature set carries {no_copper:?}"
    );
}

#[test]
fn odb_lists_every_net() {
    let bd = board();
    let job = tr_out::odbpp::odbpp(&bd, &Default::default());
    // the nets live in the step's EDA data (`NET <name>` records); a cadnet netlist, when written, lists them too
    let file = |suffix: &str| -> Option<String> {
        job.files
            .iter()
            .find(|(n, _)| n.ends_with(suffix))
            .map(|(_, b)| String::from_utf8_lossy(b).into_owned())
    };
    let eda = file("eda/data").expect("eda/data written");
    let eda_nets: Vec<&str> = eda.lines().filter_map(|l| l.strip_prefix("NET ")).collect();
    let cadnet = file("netlists/cadnet/netlist");
    let cad_nets: Option<Vec<&str>> = cadnet.as_deref().map(|c| {
        c.lines()
            .filter(|l| l.starts_with('$'))
            .filter_map(|l| l.split_whitespace().nth(1))
            .collect()
    });
    let mut missing = Vec::new();
    for n in all_nets() {
        let t = tr_out::odbpp::odb_token(n);
        if !eda_nets
            .iter()
            .any(|e| e.split_whitespace().next() == Some(t.as_str()))
        {
            missing.push(format!("eda/data: {n}"));
        }
        if cad_nets.as_ref().is_some_and(|c| !c.contains(&t.as_str())) {
            missing.push(format!("cadnet: {n}"));
        }
    }
    assert!(missing.is_empty(), "{missing:?} in eda nets {eda_nets:?}");
}
