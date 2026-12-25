//! Hidden pins and the net their parameter `HiddenNetName` names. The expected nets are MEASURED in the reference tool
//! (its netlists of one-pin parts, one run per case), not computed; a case that was not measured says so.
use super::net_names::with_entry_out;
use super::off_sheet::{Draw, On, On::*, Project};
use tr_conn::{Netlist, Options, Scope, SheetIn};
use tr_model::sch::{SchKind, SchObject};
use tr_model::units::Point;

/// The parameter record that names the net.
const KEY: &str = "HiddenNetName";

/// `d` with a part of one hidden pin that owns a parameter `key` = `net`.
fn hidden_by(mut d: Draw, part: &str, key: &str, net: &str) -> Draw {
    d = d.part(part, false, &[]);
    let pin = d.objects.last_mut().unwrap();
    assert_eq!(pin.kind, SchKind::Pin);
    pin.hidden = true;
    let owner = pin.id;
    let mut o = Draw::at(SchKind::Parameter, 0.0, 0.0);
    o.owner = Some(owner);
    o.name = key.into();
    o.text = net.into();
    d.add(o);
    d
}

fn hidden(d: Draw, part: &str, net: &str) -> Draw {
    hidden_by(d, part, KEY, net)
}

fn compile(p: &Project, scope: Scope, single_pin_nets: bool) -> Netlist {
    p.compile_with(&Options {
        scope,
        single_pin_nets,
        ..Options::default()
    })
}

/// `part: net` of every pad with a net.
fn on_board(p: &Project, scope: Scope, single_pin_nets: bool) -> Vec<String> {
    let nl = compile(p, scope, single_pin_nets);
    let of = |c: &tr_conn::CompiledComponent| {
        let net = c.pins[0].1.clone()?;
        Some(format!("{}: {net}", c.designator))
    };
    nl.components.iter().filter_map(of).collect()
}

fn one_sheet(d: Draw) -> Vec<String> {
    on_board(&Project::one(d), Scope::Automatic, true)
}

#[test]
fn a_hidden_pin_is_on_the_net_its_own_record_names() {
    let one = Project::one(hidden(Draw::default(), "U1", "VHID"));
    assert_eq!(on_board(&one, Scope::Automatic, true), ["U1: VHID"]);
    assert!(on_board(&one, Scope::Automatic, false).is_empty());
    let two = Project::one(hidden(hidden(Draw::default(), "U1", "VHID"), "U2", "VHID"));
    for on in [false, true] {
        assert_eq!(
            on_board(&two, Scope::Automatic, on),
            ["U1: VHID", "U2: VHID"]
        );
    }
    // a record of another name, an empty one, a key in the pin itself and the name of the pin name nothing
    for (key, net) in [("HiddenNet", "GND"), (KEY, "")] {
        let mut d = hidden_by(
            Draw::default().part("R1", true, &[Power("GND")]),
            "U1",
            key,
            net,
        );
        let pin = d.objects.iter_mut().find(|o| o.hidden).unwrap();
        pin.name = "GND".into();
        pin.props.set(KEY, "GND");
        assert_eq!(one_sheet(d), ["R1: GND"], "{key}");
    }
}

#[test]
fn on_its_sheet_it_joins_a_power_port_and_a_label_but_no_port() {
    let with = |on: On, net: &str| {
        let d = Draw::default().part("R1", true, &[on]);
        one_sheet(hidden(d, "U1", net))
    };
    assert_eq!(with(Power("GND"), "GND"), ["R1: GND", "U1: GND"]);
    assert_eq!(with(Label("SIG"), "SIG"), ["R1: SIG", "U1: SIG"]);
    assert_eq!(with(Port("GND"), "GND"), ["R1: NetR1_1", "U1: GND"]);
    // upper and lower case are the same, the power port or label writes the name
    for (drawn, net) in [("GND", "gnd"), ("gnd", "GND")] {
        let want = [format!("R1: {drawn}"), format!("U1: {drawn}")];
        assert_eq!(with(Power(drawn), net), want);
        assert_eq!(with(Label(drawn), net), want);
    }
    // a power port and a label of one name stay as they were without a hidden pin, with one all are joined
    let both = || {
        let d = Draw::default().part("R1", true, &[Power("GND")]);
        d.part("R2", true, &[Label("GND")])
    };
    let nl = compile(
        &Project::one(hidden(both(), "U1", "GND")),
        Scope::Automatic,
        false,
    );
    assert_eq!(nl.nets.len(), 1);
    assert_eq!(nl.nets[0].pins.len(), 3);
}

#[test]
fn across_sheets_it_joins_like_a_power_port() {
    use Scope::*;
    let sub = |on: Option<On>| match on {
        Some(on) => Draw::default().part("R2", true, &[on]),
        None => hidden(Draw::default(), "R2", "GND"),
    };
    let reached = |on: Option<On>, scope: Scope| {
        let p = Project::of(vec![
            (
                "Top.SchDoc",
                with_entry_out(hidden(Draw::default(), "U1", "GND")),
            ),
            ("Sub.SchDoc", sub(on)),
        ]);
        let nl = compile(&p, scope, true);
        let net = nl.net_of("U1", "1").unwrap();
        net.pins.len() == 2
    };
    let scopes = [Automatic, Flat, Hierarchical, Global, StrictHierarchical];
    for (on, want) in [
        (None, [true, true, true, true, false]),
        (Some(Power("GND")), [true, true, true, true, false]),
        (Some(Label("GND")), [false, false, false, true, false]),
        (Some(Port("GND")), [false; 5]),
    ] {
        assert_eq!(scopes.map(|s| reached(on, s)), want, "{:?}", on.is_some());
    }
}

/// A wire from the end of the hidden pin, with `names` on its other end.
fn wire_on_pin(mut d: Draw, names: &[On]) -> Draw {
    let end = d.objects.iter().find(|o| o.hidden).unwrap().pin_end();
    let far = Point::mil(3000.0, 7000.0);
    let mut wire: SchObject = Draw::at(SchKind::Wire, 0.0, 0.0);
    wire.points = vec![end, far];
    d.add(wire);
    names.iter().for_each(|&n| d.name(3000.0, 7000.0, n));
    d
}

#[test]
fn what_lies_at_the_place_of_a_hidden_pin_is_not_joined() {
    let base = |net: &str| hidden(Draw::default().part("R1", true, &[Label("SIG")]), "U1", net);
    // a wire of another net, then one of the pin's net
    let other = wire_on_pin(base("GND"), &[Label("SIG")]);
    assert_eq!(one_sheet(other), ["R1: SIG", "U1: GND"]);
    let same = wire_on_pin(base("SIG"), &[Label("SIG")]);
    assert_eq!(one_sheet(same), ["R1: SIG", "U1: SIG"]);
    // a pin without a net name is on no net, and its place joins nothing
    let unnamed = Project::one(wire_on_pin(base(""), &[Label("SIG")]));
    assert_eq!(on_board(&unnamed, Scope::Automatic, true), ["R1: SIG"]);
    let nl = compile(&unnamed, Scope::Automatic, true);
    assert!(nl.net_of("U1", "1").is_none());
    // a power port of another name right on the pin
    let mut d = base("GND");
    let end = d.objects.iter().find(|o| o.hidden).unwrap().pin_end();
    let mut port = Draw::at(SchKind::PowerPort, 0.0, 0.0);
    port.location = end;
    port.text = "VCC".into();
    d.add(port);
    assert_eq!(one_sheet(d), ["R1: SIG", "U1: GND"]);
}

#[test]
fn a_hidden_pin_of_a_part_that_is_not_placed_is_left_out() {
    // (part the pin belongs to, placed part, on the net): 0 = every part
    for (owner_part, placed, want) in [(2, 1, false), (2, 2, true), (0, 2, true)] {
        let mut d = hidden(
            Draw::default().part("R1", true, &[Power("GND")]),
            "U1",
            "GND",
        );
        let pin = d.objects.iter_mut().find(|o| o.hidden).unwrap();
        pin.owner_part = owner_part;
        let owner = pin.owner.unwrap();
        let part = d.objects.iter_mut().find(|o| o.id == owner).unwrap();
        part.part_count = 3;
        part.current_part = placed;
        let nl = compile(&Project::one(d), Scope::Automatic, true);
        assert_eq!(
            nl.net_of("U1", "1").is_some(),
            want,
            "{owner_part} {placed}"
        );
    }
}

#[test]
fn the_connection_matrix_sees_a_hidden_pin_on_its_net_only() {
    // every pair of the matrix is reported, so a net shows by the objects it lists (our own rule, not measured)
    let matrix = crate::erc_places::matrix('W');
    let listed = |p: &Project| {
        let nl = compile(p, Scope::Automatic, true);
        let sheets: Vec<_> = p.0.iter().map(|(d, s)| (*d, s)).collect();
        let found = tr_conn::erc::connection_problems(&nl, &sheets, &matrix);
        found.iter().any(|v| v.text.contains("U1-1"))
    };
    let d = |on: On| Draw::default().part("R1", true, &[on]);
    assert!(listed(&Project::one(hidden(d(Power("gnd")), "U1", "GND"))));
    assert!(listed(&Project::one(hidden(d(Label("GND")), "U1", "GND"))));
    assert!(!listed(&Project::one(hidden(d(Label("SIG")), "U1", "GND"))));
    let over = wire_on_pin(hidden(d(Label("SIG")), "U1", "GND"), &[Label("SIG")]);
    assert!(!listed(&Project::one(over)));
}

#[test]
fn the_net_is_read_from_a_sheet_file() {
    let file = std::env::temp_dir().join(format!("tr-conn-hidden-{}.SchDoc", std::process::id()));
    let mut records = Vec::new();
    for (i, x) in [(1, 300), (2, 600)] {
        let part = records.len() + 1;
        records.extend([
            format!("|RECORD=1|Location.X={x}|Location.Y=300|CurrentPartId=1|PartCount=2|LibReference=IC|UniqueID=PART{i}"),
            format!("|RECORD=2|OwnerIndex={part}|OwnerPartId=1|Location.X={x}|Location.Y=320|PinLength=20|PinConglomerate=37|Electrical=7|Designator=1|Name=VCC"),
            format!("|RECORD=41|OwnerIndex={}|IsHidden=T|Name={KEY}|Text=VHID", part + 1),
            format!("|RECORD=34|OwnerIndex={part}|Location.X={x}|Location.Y=305|Text=U{i}|Name=Designator"),
        ]);
    }
    let records: Vec<&str> = records.iter().map(String::as_str).collect();
    tr_io_refeda::sample::write_schdoc_records(&file, &records).unwrap();
    let sheet = tr_io_refeda::schdoc::read_schdoc(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    let nl = tr_conn::compile(
        &[SheetIn {
            doc: "A.SchDoc",
            sheet: &sheet,
        }],
        &Options::default(),
    );
    assert_eq!(nl.nets.len(), 1);
    assert_eq!(
        (nl.nets[0].name.as_str(), nl.nets[0].pins.len()),
        ("VHID", 2)
    );
    assert_eq!(nl.components[1].pins[0].1.as_deref(), Some("VHID"));
}
