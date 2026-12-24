//! `Repeat(name, first, last)` sheet symbols (QUEUE Q-418). Tests named `measured_…` expect what the reference tool gave
//! on projects of one-pin parts, not the output of the compiler.
use tr_conn::{compile, erc, sync, Netlist, Options, Scope, SheetIn};
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};

#[derive(Default)]
struct Draw(Vec<SchObject>);

impl Draw {
    fn add(&mut self, kind: SchKind, x: f64, y: f64, set: impl FnOnce(&mut SchObject)) -> SchId {
        let id = SchId(self.0.len() as u32);
        let mut o = SchObject::new(id, kind);
        o.location = Point::mil(x, y);
        set(&mut o);
        self.0.push(o);
        id
    }

    fn line(&mut self, kind: SchKind, from: (f64, f64), to: (f64, f64)) {
        self.add(kind, 0.0, 0.0, |o| {
            o.points = vec![Point::mil(from.0, from.1), Point::mil(to.0, to.1)];
        });
    }

    fn text(&mut self, kind: SchKind, x: f64, y: f64, text: &str) {
        self.add(kind, x, y, |o| match kind {
            SchKind::Port => o.name = text.into(),
            _ => o.text = text.into(),
        });
    }

    /// A one-pin part, its pin end at (`x`, `y`).
    fn part(&mut self, designator: &str, x: f64, y: f64) {
        let c = self.add(SchKind::Component, x - 100.0, y, |o| {
            o.props.set("UniqueID", format!("U{designator}"));
        });
        self.add(SchKind::Designator, x, y, |o| {
            o.owner = Some(c);
            o.text = designator.into();
        });
        self.add(SchKind::Pin, x - 100.0, y, |o| {
            o.owner = Some(c);
            o.pin_length = mil(100.0);
            o.text = "1".into();
        });
    }

    /// A sheet symbol with its top left corner at (5000, `top`) and entries on its left side, 100 mil apart: the
    /// first one 100 mil below the top.
    fn symbol(&mut self, name: &str, file: &str, top: f64, entries: &[&str]) {
        let s = self.add(SchKind::SheetSymbol, 5000.0, top, |o| {
            o.corner = Some(Point::mil(6000.0, top - 1000.0));
            o.props.set("UniqueID", format!("S{top}"));
        });
        for (kind, text) in [(SchKind::SheetName, name), (SchKind::SheetFileName, file)] {
            self.add(kind, 5000.0, top, |o| {
                o.owner = Some(s);
                o.text = text.into();
            });
        }
        for (i, name) in entries.iter().enumerate() {
            self.add(SchKind::SheetEntry, 0.0, 0.0, |o| {
                o.owner = Some(s);
                o.name = (*name).into();
                o.radius = mil(100.0 * (i + 1) as f64);
            });
        }
    }

    fn sheet(self, doc: &str) -> Sheet {
        Sheet {
            file_name: doc.into(),
            width: mil(11000.0),
            height: mil(8500.0),
            fonts: Vec::new(),
            snap_grid: mil(100.0),
            visible_grid: mil(100.0),
            area_color: 0,
            border: true,
            objects: self.0,
            header: Props::default(),
            raw_header: None,
            additional: Vec::new(),
        }
    }
}

/// `symbol` with the entries `Repeat(SIG)` and `COM`: the first on a wire `STK` through a bus entry to the bus `bus`,
/// the parts P1… on `STK1`…, P90 on `COM`.
fn top(symbol: &str, bus: &str, parts: usize) -> Sheet {
    let mut d = Draw::default();
    d.symbol(symbol, "CH.SchDoc", 7000.0, &["Repeat(SIG)", "COM"]);
    d.line(SchKind::Wire, (4100.0, 6900.0), (5000.0, 6900.0));
    d.text(SchKind::NetLabel, 4500.0, 6900.0, "STK");
    d.add(SchKind::BusEntry, 4000.0, 6800.0, |o| {
        o.corner = Some(Point::mil(4100.0, 6900.0));
    });
    d.line(SchKind::Bus, (4000.0, 7000.0), (4000.0, 100.0));
    d.text(SchKind::NetLabel, 4000.0, 6000.0, bus);
    for n in 1..=parts {
        let y = 5000.0 - 200.0 * n as f64;
        d.part(&format!("P{n}"), 3000.0, y);
        d.line(SchKind::Wire, (3000.0, y), (3900.0, y));
        d.text(SchKind::NetLabel, 3500.0, y, &format!("STK{n}"));
        d.add(SchKind::BusEntry, 3900.0, y, |o| {
            o.corner = Some(Point::mil(4000.0, y + 100.0));
        });
    }
    d.part("P90", 4500.0, 6800.0);
    d.line(SchKind::Wire, (4500.0, 6800.0), (5000.0, 6800.0));
    d.sheet("Top.SchDoc")
}

/// R1 on the port SIG, R2 on the port COM, R3 and R4 on the net label LOC.
fn channel() -> Sheet {
    let mut d = Draw::default();
    for (n, (des, kind, name)) in [
        ("R1", SchKind::Port, "SIG"),
        ("R2", SchKind::Port, "COM"),
        ("R3", SchKind::NetLabel, "LOC"),
        ("R4", SchKind::NetLabel, "LOC"),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 1000.0 + 500.0 * n as f64;
        d.part(des, 1000.0, y);
        d.line(SchKind::Wire, (1000.0, y), (2000.0, y));
        d.text(kind, 2000.0, y, name);
    }
    d.sheet("CH.SchDoc")
}

fn built(sheets: &[(&str, &Sheet)], scope: Scope) -> Netlist {
    let sheets: Vec<SheetIn<'_>> = sheets
        .iter()
        .map(|(doc, sheet)| SheetIn { doc, sheet })
        .collect();
    compile(
        &sheets,
        &Options {
            scope,
            ..Options::default()
        },
    )
}

/// `name: part part …` of every net.
fn nets(nl: &Netlist) -> Vec<String> {
    let mut v: Vec<String> = nl
        .nets
        .iter()
        .map(|n| {
            let parts: Vec<&str> = n.pins.iter().map(|p| p.designator.as_str()).collect();
            format!("{}: {}", n.name, parts.join(" "))
        })
        .collect();
    v.sort();
    v
}

fn net_with(nl: &Netlist, part: &str) -> Vec<String> {
    let net = nl.net_of(part, "1").expect(part);
    net.pins.iter().map(|p| p.designator.clone()).collect()
}

#[test]
fn measured_each_channel_takes_its_net_of_the_bus() {
    let (t, c) = (top("Repeat(CH,1,3)", "STK[1..3]", 3), channel());
    let nl = built(&[("Top.SchDoc", &t), ("CH.SchDoc", &c)], Scope::Automatic);
    assert_eq!(
        nets(&nl)[1..],
        [
            "LOC_CH1: R3_CH1 R4_CH1",
            "LOC_CH2: R3_CH2 R4_CH2",
            "LOC_CH3: R3_CH3 R4_CH3",
            "STK1: P1 R1_CH1",
            "STK2: P2 R1_CH2",
            "STK3: P3 R1_CH3",
        ]
    );
    assert_eq!(
        net_with(&nl, "P90"),
        ["P90", "R2_CH1", "R2_CH2", "R2_CH3"],
        "an entry without Repeat is one net for all channels"
    );
    assert!(nl.classes.warnings.is_empty(), "{:?}", nl.classes.warnings);
    assert!(nl.duplicates.is_empty());
}

#[test]
fn measured_eleven_channels_are_the_same_as_eleven_symbols() {
    let c = channel();
    let t = top("Repeat(K,1,11)", "STK[1..11]", 0);
    let repeated = built(&[("Top.SchDoc", &t), ("CH.SchDoc", &c)], Scope::Automatic);
    let mut d = Draw::default();
    for n in 1..=11 {
        d.symbol(&format!("K{n}"), "CH.SchDoc", 2000.0 * n as f64, &["COM"]);
    }
    let t = d.sheet("Top.SchDoc");
    let single = built(&[("Top.SchDoc", &t), ("CH.SchDoc", &c)], Scope::Automatic);
    let of = |nl: &Netlist| -> Vec<(String, Vec<String>)> {
        nl.components
            .iter()
            .filter(|c| c.source_designator != "P90")
            .map(|c| (c.designator.clone(), c.hierarchy.clone()))
            .collect()
    };
    assert_eq!(of(&repeated), of(&single));
    assert_eq!(of(&repeated).len(), 44);
    assert!(of(&repeated).contains(&("R1_K11".into(), vec!["K11".into()])));
}

#[test]
fn measured_a_repeat_inside_a_repeat_numbers_through_the_design() {
    let mut t = Draw::default();
    t.symbol("Repeat(OU,1,2)", "Mid.SchDoc", 7000.0, &["COM"]);
    let mut m = Draw::default();
    m.symbol("Repeat(INN,1,2)", "CH.SchDoc", 7000.0, &["COM"]);
    m.part("Q5", 1000.0, 1000.0);
    let (t, m, c) = (t.sheet("Top.SchDoc"), m.sheet("Mid.SchDoc"), channel());
    let nl = built(
        &[("Top.SchDoc", &t), ("Mid.SchDoc", &m), ("CH.SchDoc", &c)],
        Scope::Automatic,
    );
    let r1: Vec<(&str, String)> = nl
        .components
        .iter()
        .filter(|c| c.source_designator == "R1")
        .map(|c| (c.designator.as_str(), c.hierarchy.join("/")))
        .collect();
    assert_eq!(
        r1,
        [
            ("R1_INN1", "OU1/INN1".to_string()),
            ("R1_INN2", "OU1/INN2".to_string()),
            ("R1_INN3", "OU2/INN3".to_string()),
            ("R1_INN4", "OU2/INN4".to_string()),
        ]
    );
    assert_eq!(nl.net_of("R3_INN4", "1").unwrap().name, "LOC_INN4");
    assert!(nl.duplicates.is_empty());
}

#[test]
fn measured_flat_and_global_scope_repeat_no_sheet() {
    let c = channel();
    let mut two = Draw::default();
    two.symbol("A1", "CH.SchDoc", 7000.0, &["COM"]);
    two.symbol("A2", "CH.SchDoc", 4000.0, &["COM"]);
    let two = two.sheet("Top.SchDoc");
    let repeat = top("Repeat(CH,1,3)", "STK[1..3]", 0);
    for scope in [Scope::Flat, Scope::Global] {
        for t in [&two, &repeat] {
            let nl = built(&[("Top.SchDoc", t), ("CH.SchDoc", &c)], scope);
            let parts: Vec<&str> = nl
                .components
                .iter()
                .map(|c| c.designator.as_str())
                .filter(|d| d.starts_with('R'))
                .collect();
            assert_eq!(parts, ["R1", "R2", "R3", "R4"], "{scope:?}");
            assert!(nl.duplicates.is_empty());
            let said =
                |w: &String| w.contains("CH.SchDoc is placed") && w.contains("compiled once");
            assert!(nl.classes.warnings.iter().any(said), "the user is told");
        }
    }
}

/// Measured: a bus right on the entry does not connect the channels and is an error.
#[test]
fn measured_a_bus_on_the_entry_connects_no_channel() {
    let mut d = Draw::default();
    d.symbol("Repeat(CH,1,2)", "CH.SchDoc", 7000.0, &["Repeat(SIG)"]);
    d.line(SchKind::Bus, (3000.0, 6900.0), (5000.0, 6900.0));
    d.text(SchKind::NetLabel, 3500.0, 6900.0, "STK[1..2]");
    let (t, c) = (d.sheet("Top.SchDoc"), channel());
    let nl = built(&[("Top.SchDoc", &t), ("CH.SchDoc", &c)], Scope::Automatic);
    assert_eq!(net_with(&nl, "R1_CH1"), ["R1_CH1"]);
    let [w] = &nl.classes.warnings[..] else {
        panic!("{:?}", nl.classes.warnings);
    };
    assert!(
        w.contains("Repeat(SIG) on Top.SchDoc does not connect channel 1, 2"),
        "{w}"
    );
    let found = erc::check_project(&nl, &[("Top.SchDoc", &t), ("CH.SchDoc", &c)], "");
    let found: Vec<_> = found.iter().filter(|v| v.kind == "Sheet symbols").collect();
    assert_eq!(found.len(), 1, "Validate says it, too");
    assert_eq!((found[0].level, &found[0].text), (2, w));
}

/// The wire of the entry shows the nets of all channels in Cross Probe, not a net `STK` that no part has.
#[test]
fn the_wire_of_a_repeated_entry_stands_for_the_nets_of_all_channels() {
    let (t, c) = (top("Repeat(CH,1,2)", "STK[1..2]", 2), channel());
    let nl = built(&[("Top.SchDoc", &t), ("CH.SchDoc", &c)], Scope::Automatic);
    let wire = t.of_kind(SchKind::Wire).next().unwrap().id;
    let links: Vec<&tr_conn::cross::SheetLink> = nl
        .links
        .iter()
        .filter(|l| l.doc == "Top.SchDoc" && l.object == wire)
        .collect();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].nets, ["STK1", "STK2"]);
}

#[test]
fn a_repeat_that_cannot_be_read_is_one_sheet_and_is_said() {
    let c = channel();
    for (name, why) in [
        ("Repeat(CH,3,1)", "the last channel comes before the first"),
        ("Repeat(CH,1)", "not of the form"),
        ("Repeat(CH,a,b)", "whole numbers"),
        ("Repeat(CH,0,4294967295)", "more than 1000 channels"),
        ("Repeat(CH,1,99999999999999999999)", "whole numbers"),
    ] {
        let t = top(name, "STK[1..3]", 0);
        let nl = built(&[("Top.SchDoc", &t), ("CH.SchDoc", &c)], Scope::Automatic);
        assert!(nl.net_of("R1", "1").is_some(), "{name}");
        assert!(
            nl.classes.warnings.iter().any(|w| w.contains(why)),
            "{name}: {:?}",
            nl.classes.warnings
        );
    }
}

/// Nested symbols multiply: a damaged project ends at a limit and says so.
#[test]
fn the_number_of_placements_is_bounded() {
    let mut t = Draw::default();
    t.symbol("Repeat(A,1,1000)", "Mid.SchDoc", 7000.0, &["COM"]);
    let mut m = Draw::default();
    m.symbol("Repeat(B,1,1000)", "CH.SchDoc", 7000.0, &["COM"]);
    let mut c = Draw::default();
    c.part("R1", 1000.0, 1000.0);
    let (t, m, c) = (
        t.sheet("Top.SchDoc"),
        m.sheet("Mid.SchDoc"),
        c.sheet("CH.SchDoc"),
    );
    let nl = built(
        &[("Top.SchDoc", &t), ("Mid.SchDoc", &m), ("CH.SchDoc", &c)],
        Scope::Hierarchical,
    );
    assert!(nl.components.len() < 10_000);
    assert!(
        nl.classes
            .warnings
            .iter()
            .any(|w| w.contains("more than 10000 sheets")),
        "{:?}",
        nl.classes.warnings
    );
}

/// The channels of one symbol have the same unique id path: board components are told apart by their designators.
#[test]
fn board_components_with_the_link_of_all_channels_are_matched_by_designator() {
    let (t, c) = (top("Repeat(CH,1,3)", "STK[1..3]", 0), channel());
    let nl = built(&[("Top.SchDoc", &t), ("CH.SchDoc", &c)], Scope::Automatic);
    let mut b = super::sync::board();
    for (i, des) in ["R1_CH3", "R1_CH1", "R1_CH2"].into_iter().enumerate() {
        let part = nl.components.iter().find(|c| c.designator == des).unwrap();
        super::sync::bcomp(
            &mut b,
            des,
            &part.uid_path,
            "FP",
            (5.0 * i as f64, 5.0),
            &[],
        );
    }
    let board = b.build();
    let pairs = sync::component_pairs(&nl, &board);
    assert_eq!(pairs.len(), 3);
    for (id, i) in pairs {
        assert_eq!(
            board.component(id).unwrap().designator,
            nl.components[i].designator
        );
    }
}
