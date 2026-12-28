//! The project options that say what names a net: Allow Ports to Name Nets, Allow Sheet Entries to Name Nets, Power Port
//! Names Take Priority. The expected names are the measured ones; where a case was not measured the test says so.
use super::off_sheet::{nets, Draw, On, On::*, Project};
use tr_conn::{Netlist, Options, Scope};
use tr_model::sch::SchKind;
use tr_model::units::{mil, Point};

fn options(scope: Scope, ports: bool, entries: bool, power: bool) -> Options {
    Options {
        scope,
        port_names: ports,
        entry_names: entries,
        power_names_first: power,
        ..Options::default()
    }
}

/// The name of the one net of a part with `names` on its wire.
fn name_of(names: &[On], ports: bool, power: bool) -> String {
    let p = Project::one(Draw::default().part("J6", true, names));
    let nl = p.compile_with(&options(Scope::Automatic, ports, false, power));
    assert_eq!(nl.nets.len(), 1);
    nl.nets[0].name.clone()
}

#[test]
fn a_port_names_a_net_only_when_the_project_allows_it() {
    assert_eq!(name_of(&[Port("PIN_B")], false, false), "NetJ6_1");
    assert_eq!(name_of(&[Port("PIN_B")], true, false), "PIN_B");
    // the label goes before the port
    for ports in [false, true] {
        assert_eq!(name_of(&[Port("A_PORT"), Label("Z")], ports, false), "Z");
    }
    // among labels the first in the alphabet
    assert_eq!(name_of(&[Label("LB"), Label("LA")], false, false), "LA");
    // numbers as numbers
    assert_eq!(name_of(&[Label("W10"), Label("W2")], false, false), "W2");
    assert_eq!(name_of(&[Port("QB"), Port("QA")], true, false), "QA");
}

#[test]
fn a_power_port_goes_before_a_label_only_with_its_option() {
    let both = [Power("VCC"), Label("ZL")];
    assert_eq!(name_of(&both, false, false), "ZL");
    assert_eq!(name_of(&both, false, true), "VCC");
    assert_eq!(name_of(&[Power("VCC")], false, false), "VCC");
    // before a port either way
    for power in [false, true] {
        assert_eq!(name_of(&[Port("A"), Power("VCC")], true, power), "VCC");
    }
}

/// UniqueID of the wire between the two entries of [`entries`].
const TOP_WIRE: &str = "TOPWIRE";

/// A top sheet with two sheet symbols whose entries SIG_A and SIG_B a wire connects; with `part` a pin is on it, too.
fn entries(part: bool) -> Project {
    let mut top = Draw::default();
    for (y, file, entry) in [(6000.0, "A.SchDoc", "SIG_A"), (4000.0, "B.SchDoc", "SIG_B")] {
        let mut s = Draw::at(SchKind::SheetSymbol, 2000.0, y);
        s.corner = Some(Point::mil(3000.0, y - 1000.0));
        let s = top.add(s);
        let mut f = Draw::at(SchKind::SheetFileName, 2000.0, y - 1100.0);
        f.owner = Some(s);
        f.text = file.into();
        top.add(f);
        let mut e = Draw::at(SchKind::SheetEntry, 0.0, 0.0);
        e.owner = Some(s);
        e.name = entry.into();
        e.radius = mil(500.0);
        top.add(e);
    }
    let mut w = Draw::at(SchKind::Wire, 0.0, 0.0);
    w.points = vec![
        Point::mil(2000.0, 5500.0),
        Point::mil(1500.0, 5500.0),
        Point::mil(1500.0, 3500.0),
        Point::mil(2000.0, 3500.0),
    ];
    w.props.set("UniqueID", TOP_WIRE);
    top.add(w);
    if part {
        let c = top.add(Draw::at(SchKind::Component, 1400.0, 4500.0));
        let mut d = Draw::at(SchKind::Designator, 1400.0, 4500.0);
        d.owner = Some(c);
        d.text = "R9".into();
        top.add(d);
        let mut p = Draw::at(SchKind::Pin, 1400.0, 4500.0);
        p.owner = Some(c);
        p.pin_length = mil(100.0);
        p.text = "1".into();
        top.add(p);
    }
    Project::of(vec![
        ("Top.SchDoc", top),
        (
            "A.SchDoc",
            Draw::default().part("A1", true, &[Port("SIG_A")]),
        ),
        (
            "B.SchDoc",
            Draw::default().part("B1", true, &[Port("SIG_B")]),
        ),
    ])
}

#[test]
fn a_sheet_entry_never_names_a_net_with_a_pin() {
    for scope in [Scope::Flat, Scope::Global] {
        for on in [false, true] {
            let nl = entries(true).compile_with(&options(scope, false, on, false));
            assert_eq!(
                nets(&nl),
                ["NetA1_1: A1", "NetB1_1: B1", "NetR9_1: R9"],
                "{scope:?} {on}"
            );
        }
    }
    // hierarchical: the entries join the ports of both sheets; the ports name the net when allowed
    let of = |ports| {
        nets(&entries(false).compile_with(&options(Scope::Hierarchical, ports, true, false)))
    };
    assert_eq!(of(false), ["NetA1_1: A1 B1"]);
    assert_eq!(of(true), ["SIG_A: A1 B1"]);
}

/// MEASURED (reports/refeda-session/Q-418-netnames-20261224T0517.md, "Allow Sheet Entries to Name Nets"): the one case
/// where the option shows – Flat and Global scope, a wire of the top sheet between two sheet entries and without a pin –
/// gets the name of an entry when the option is on and none when it is off. RefEDA then calls it `N000-1`, its own name
/// of a net without pins; such a net is in no netlist, so here the wire just has no name. Which of the two entries names
/// it was not separated by the measurement: the first in the alphabet, as among labels. Entries do not join the ports
/// of the sheets in these scopes, so the nets of the pins do not change.
#[test]
fn a_sheet_entry_names_a_wire_without_a_pin_in_flat_and_global_scope() {
    for scope in [Scope::Flat, Scope::Global] {
        let of = |on| entries(false).compile_with(&options(scope, false, on, false));
        let wire_names = |nl: &Netlist| {
            let mut v: Vec<String> = nl
                .links
                .iter()
                .filter(|l| l.doc == "Top.SchDoc")
                .flat_map(|l| l.nets.iter().cloned())
                .collect();
            v.sort();
            v.dedup();
            v
        };
        let on = of(true);
        assert_eq!(
            on.wire_nets.get(TOP_WIRE).map(String::as_str),
            Some("SIG_A"),
            "{scope:?}"
        );
        assert_eq!(wire_names(&on), ["SIG_A"], "{scope:?}");
        assert_eq!(nets(&on), ["NetA1_1: A1", "NetB1_1: B1"], "{scope:?}");
        let off = of(false);
        assert_eq!(off.wire_nets.get(TOP_WIRE), None, "{scope:?}");
        assert!(wire_names(&off).is_empty(), "{scope:?}");
        assert_eq!(nets(&off), nets(&on), "{scope:?}");
    }
}

#[test]
fn the_options_change_names_and_never_connections() {
    let joined = |nl: &Netlist| {
        let mut v: Vec<String> = nets(nl)
            .iter()
            .map(|n| n.split_once(": ").unwrap().1.to_string())
            .collect();
        v.sort();
        v
    };
    let mixed = Project::of(vec![
        (
            "A.SchDoc",
            Draw::default()
                .part("A1", true, &[Port("X"), Label("L"), Power("P")])
                .part("A2", true, &[Label("X"), Power("L")]),
        ),
        (
            "B.SchDoc",
            Draw::default()
                .part("B1", true, &[Port("X"), Power("L")])
                .part("B2", true, &[Connector("X"), Label("P")]),
        ),
    ]);
    for p in [&mixed, &entries(true), &entries(false)] {
        for scope in [
            Scope::Automatic,
            Scope::Flat,
            Scope::Hierarchical,
            Scope::StrictHierarchical,
            Scope::Global,
        ] {
            let base = joined(&p.compile_with(&options(scope, false, false, false)));
            for i in 1..8 {
                let o = options(scope, i & 1 != 0, i & 2 != 0, i & 4 != 0);
                assert_eq!(joined(&p.compile_with(&o)), base, "{scope:?} {i}");
            }
        }
    }
}

#[test]
fn the_options_are_read_from_the_design_section() {
    let read = |t: &str| {
        let o = Options::from_prjpcb(t);
        (o.port_names, o.entry_names, o.power_names_first)
    };
    // sheet entries name nets without the key
    let without = (false, true, false);
    assert_eq!(read("[Design]\r\nVersion=1.0\r\n"), without);
    let t = "[Design]\r\nAllowPortNetNames=1\r\nAllowSheetEntryNetNames=1\r\nPowerPortNamesTakePriority=1\r\n";
    assert_eq!(read(t), (true, true, true));
    assert_eq!(read(&t.replace("=1", "=0")), (false, false, false));
    // the keys of another section are not the project's
    assert_eq!(read(&t.replace("[Design]", "[Other]")), without);
}

/// A sheet with the port SIG, placed by the symbols CH1 to CH3; with `joined` a wire connects their entries.
fn channels(joined: bool) -> Project {
    let mut top = Draw::default();
    for i in 1..=3 {
        let y = 1500.0 * f64::from(i);
        let mut s = Draw::at(SchKind::SheetSymbol, 2000.0, y);
        s.corner = Some(Point::mil(3000.0, y - 1000.0));
        s.props.set("UniqueID", format!("CH{i}"));
        let s = top.add(s);
        for (kind, text) in [
            (SchKind::SheetName, format!("CH{i}")),
            (SchKind::SheetFileName, "A.SchDoc".into()),
        ] {
            let mut o = Draw::at(kind, 2000.0, y);
            o.owner = Some(s);
            o.text = text;
            top.add(o);
        }
        let mut e = Draw::at(SchKind::SheetEntry, 0.0, 0.0);
        e.owner = Some(s);
        e.name = "SIG".into();
        e.radius = mil(500.0);
        top.add(e);
    }
    if joined {
        let mut w = Draw::at(SchKind::Wire, 0.0, 0.0);
        w.points = vec![Point::mil(2000.0, 1000.0), Point::mil(2000.0, 4000.0)];
        top.add(w);
    }
    let channel = Draw::default().part("J1", true, &[Port("SIG")]);
    Project::of(vec![("Top.SchDoc", top), ("A.SchDoc", channel)])
}

#[test]
fn a_port_of_a_channel_names_its_net_with_the_channel() {
    let names = |joined: bool, ports: bool| -> Vec<String> {
        let o = options(Scope::Automatic, ports, true, false);
        let nl = channels(joined).compile_with(&o);
        nl.nets.iter().map(|n| n.name.clone()).collect()
    };
    assert_eq!(names(false, true), ["SIG_CH1", "SIG_CH2", "SIG_CH3"]);
    assert_eq!(names(true, true), ["SIG_CH1"]);
    let auto = ["NetJ1_CH1_1", "NetJ1_CH2_1", "NetJ1_CH3_1"];
    assert_eq!(names(false, false), auto);
}

#[test]
fn a_net_without_a_name_is_named_after_the_first_part_and_pin() {
    // one net of these parts, each with these pins
    let name = |parts: &[(&str, &[&str])]| {
        let mut d = Draw::default();
        for (des, pins) in parts {
            let c = d.add(Draw::at(SchKind::Component, 0.0, 0.0));
            let mut t = Draw::at(SchKind::Designator, 0.0, 0.0);
            t.owner = Some(c);
            t.text = (*des).into();
            d.add(t);
            for pin in *pins {
                let mut p = Draw::at(SchKind::Pin, 0.0, 0.0);
                p.owner = Some(c);
                p.pin_length = mil(100.0);
                p.text = (*pin).into();
                d.add(p);
            }
        }
        let nl = Project::one(d).compile_with(&Options::default());
        assert_eq!(nl.nets.len(), 1);
        nl.nets[0].name.clone()
    };
    assert_eq!(name(&[("R10", &["1"]), ("R2", &["1"])]), "NetR2_1");
    let three: [(&str, &[&str]); 3] = [("R21", &["1"]), ("U21", &["1"]), ("C21", &["1"])];
    assert_eq!(name(&three), "NetC21_1");
    assert_eq!(name(&[("U30", &["10", "2"])]), "NetU30_2");
    assert_eq!(name(&[("D1", &["K", "A"])]), "NetD1_A");
    assert_eq!(name(&[("D1", &["A", "1"])]), "NetD1_1");
}

/// One net over two sheets: `top` on the wire of the entry OUT of the top sheet, `sub` beside the port OUT of the sheet
/// below; `parts` = the part of the top sheet and the one below.
fn two_levels(top_names: &[On], sub: &[On], parts: [&str; 2]) -> Project {
    let mut top = Draw::default().part(parts[0], true, top_names); // its wire ends at (500, 0)
    let mut s = Draw::at(SchKind::SheetSymbol, 500.0, 500.0);
    s.corner = Some(Point::mil(1500.0, -500.0));
    let s = top.add(s);
    let mut f = Draw::at(SchKind::SheetFileName, 500.0, -600.0);
    f.owner = Some(s);
    f.text = "Sub.SchDoc".into();
    top.add(f);
    let mut e = Draw::at(SchKind::SheetEntry, 0.0, 0.0);
    e.owner = Some(s);
    e.name = "OUT".into();
    e.radius = mil(500.0);
    top.add(e);
    let names: Vec<On> = sub.iter().copied().chain([Port("OUT")]).collect();
    Project::of(vec![
        ("Top.SchDoc", top),
        ("Sub.SchDoc", Draw::default().part(parts[1], true, &names)),
    ])
}

#[test]
fn the_name_of_the_higher_sheet_goes_first_with_its_option() {
    // the name without and with Higher Level Names Take Priority
    let names = |p: Project, power: bool| {
        [false, true].map(|higher| {
            let nl = p.compile_with(&Options {
                higher_level_first: higher,
                ..options(Scope::Automatic, true, true, power)
            });
            assert_eq!(nl.nets.len(), 1, "{:?}", nets(&nl));
            nl.nets[0].name.clone()
        })
    };
    let r = ["R1", "R2"];
    let labels = two_levels(&[Label("ZZZ")], &[Label("AAA")], r);
    assert_eq!(names(labels, false), ["AAA", "ZZZ"]);
    let ports = two_levels(&[Port("UB")], &[Port("UA")], r);
    assert_eq!(names(ports, false), ["OUT", "UB"]);
    // in Flat and Global scope the option changes nothing: the port UA of both sheets is one net
    let flat = two_levels(&[Label("ZZZ"), Port("UA")], &[Label("AAA"), Port("UA")], r);
    for scope in [Scope::Flat, Scope::Global] {
        let nl = flat.compile_with(&Options {
            higher_level_first: true,
            ..options(scope, true, true, false)
        });
        assert_eq!(nets(&nl), ["AAA: R1 R2"], "{scope:?}");
    }
    // on one sheet the alphabet decides
    let one = two_levels(&[Label("Z2"), Label("Z1")], &[Label("A")], r);
    assert_eq!(names(one, false), ["A", "Z1"]);
    // the kind goes before the sheet: the label below, not the port or the power port above
    let kinds = || two_levels(&[Port("UB"), Power("VCC")], &[Label("ZZ")], r);
    assert_eq!(names(kinds(), false), ["ZZ", "ZZ"]);
    assert_eq!(names(kinds(), true), ["VCC", "VCC"]);
}

#[test]
fn an_auto_name_comes_from_a_part_of_the_higher_sheet_with_the_option() {
    let p = two_levels(&[], &[], ["D72", "B72"]);
    for (higher, want) in [(false, "NetB72_1"), (true, "NetD72_1")] {
        let o = Options::from_prjpcb(&format!(
            "[Design]\r\nNameNetsHierarchically={}\r\n",
            u8::from(higher)
        ));
        assert_eq!(o.higher_level_first, higher);
        assert_eq!(nets(&p.compile_with(&o)), [format!("{want}: B72 D72")]);
    }
}

/// Two objects of the sheets share a number in `net_ids` exactly when they are on one net, whatever its name is. The
/// expected nets come from the pins alone (`Netlist::nets`), not from the links.
#[test]
fn the_objects_of_separate_nets_of_one_name_have_numbers_of_their_own() {
    let project = Project::of(vec![
        ("A.SchDoc", Draw::default().part("A1", true, &[Label("X")])),
        ("B.SchDoc", Draw::default().part("B1", true, &[Label("X")])),
    ]);
    for (scope, separate) in [(Scope::Hierarchical, 2), (Scope::Global, 1)] {
        let nl = project.compile_with(&options(scope, false, false, false));
        assert_eq!(nl.nets.iter().filter(|n| n.name == "X").count(), separate);
        let of = |doc: &str| {
            let mut ids: Vec<usize> = Vec::new();
            for l in nl.links.iter().filter(|l| l.doc == doc) {
                assert_eq!(l.nets.len(), l.net_ids.len());
                ids.extend(&l.net_ids);
            }
            assert!(ids.len() >= 3, "pin, wire and label: {ids:?}");
            ids.dedup();
            assert_eq!(ids.len(), 1, "one net on {doc}");
            ids[0]
        };
        assert_eq!(of("A.SchDoc") != of("B.SchDoc"), separate == 2, "{scope:?}");
    }
}

/// Review tracetium-app#208 r1-3: the wiring an object is part of has a number whether it has a net name or not. The
/// label X of a part's pin is a net; the pin of the other part touches nothing and is part of no wiring.
#[test]
fn every_object_of_a_net_has_the_number_of_its_wiring() {
    let project = Project::of(vec![
        ("A.SchDoc", Draw::default().part("A1", true, &[Label("X")])),
        ("B.SchDoc", Draw::default().part("B1", true, &[Label("X")])),
    ]);
    let nl = project.compile_with(&options(Scope::Hierarchical, false, false, false));
    let mut named = 0;
    for l in nl.links.iter().filter(|l| !l.bus) {
        match l.net_ids.first() {
            Some(id) => {
                assert_eq!(l.island, Some(*id), "{l:?}");
                named += 1;
            }
            // without a net: only a pin has no wiring at all
            None => assert!(l.island.is_none() == l.component.is_some(), "{l:?}"),
        }
    }
    assert!(named >= 6, "pin, wire and label on two sheets: {named}");
}
