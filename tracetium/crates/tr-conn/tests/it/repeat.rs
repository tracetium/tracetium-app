//! `Repeat(name, first, last)` sheet symbols (QUEUE Q-418). Tests named `measured_…` expect what the reference tool gave
//! on projects of one-pin parts, not the output of the compiler.
use tr_conn::{compile, erc, Netlist, Options, Scope, SheetIn};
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
    let mut named = nets(&nl);
    named.retain(|n| !n.contains("P90")); // the common net, below
    assert_eq!(
        named,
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
        w.contains("Repeat(SIG) on Top.SchDoc connects no channel"),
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

/// The top sheet of [`top`] with `STK` on the wire of the entry replaced by `label` (`None`: no label), without the bus
/// when `bus` is off.
fn relabelled(symbol: &str, label: Option<&str>, bus: bool) -> Sheet {
    let mut t = top(symbol, "STK[1..3]", 3);
    for o in &mut t.objects {
        if o.kind == SchKind::NetLabel && o.text == "STK" {
            match label {
                Some(l) => o.text = l.into(),
                None => o.deleted = true,
            }
        }
        if !bus && matches!(o.kind, SchKind::Bus | SchKind::BusEntry) {
            o.deleted = true;
        }
    }
    t
}

/// `net of R1` of every channel, in the order of the components.
fn r1(nl: &Netlist) -> Vec<String> {
    let parts = nl.components.iter().filter(|c| c.source_designator == "R1");
    parts
        .map(|c| {
            let net = &nl.net_of(&c.designator, "1").unwrap().name;
            format!("{} {net}", c.designator)
        })
        .collect()
}

#[test]
fn measured_the_nets_take_the_numbers_as_written_and_the_rooms_count_from_one() {
    let c = channel();
    let stk = |numbers: [usize; 3]| {
        let of = |(i, n): (usize, usize)| format!("R1_CH{} STK{n}", i + 1);
        numbers.into_iter().enumerate().map(of).collect::<Vec<_>>()
    };
    // (symbol, bus, numbers of the nets, the nets that Validate names as not on the bus)
    for (symbol, bus, numbers, missing) in [
        ("Repeat(CH,2,4)", "STK[2..4]", [2, 3, 4], None),
        ("Repeat(CH,2,4)", "STK[1..3]", [2, 3, 4], Some("STK4")),
        ("Repeat(CH,1,3)", "STK[3..1]", [1, 2, 3], None),
        ("Repeat(CH,1,3)", "STK[0..4]", [1, 2, 3], None),
        ("Repeat(CH,1,3)", "STK[1..2]", [1, 2, 3], Some("STK3")),
        ("repeat( CH , 1 , 3 )", "STK[1..3]", [1, 2, 3], None),
    ] {
        let t = top(symbol, bus, 4);
        let nl = built(&[("Top.SchDoc", &t), ("CH.SchDoc", &c)], Scope::Automatic);
        assert_eq!(r1(&nl), stk(numbers), "{symbol} {bus}");
        let p = format!("P{}", numbers[2]);
        assert_eq!(net_with(&nl, &p), [p.as_str(), "R1_CH3"], "{symbol} {bus}");
        let said: Vec<_> = nl.placing_notes.iter().map(|(_, n)| n.as_str()).collect();
        match missing {
            Some(m) => assert!(said.len() == 1 && said[0].ends_with(m), "{said:?}"),
            None => assert!(said.is_empty(), "{said:?}"),
        }
    }
}

#[test]
fn measured_the_label_on_the_wire_connects_and_not_the_bus() {
    let c = channel();
    let run = |label, bus| {
        let t = relabelled("Repeat(CH,1,3)", label, bus);
        r1(&built(
            &[("Top.SchDoc", &t), ("CH.SchDoc", &c)],
            Scope::Automatic,
        ))
    };
    let stk = ["R1_CH1 STK1", "R1_CH2 STK2", "R1_CH3 STK3"];
    assert_eq!(run(Some("STK"), false), stk, "without a bus");
    let foo = ["R1_CH1 FOO1", "R1_CH2 FOO2", "R1_CH3 FOO3"];
    assert_eq!(run(Some("FOO"), true), foo);
    let alone = [
        "R1_CH1 NetR1_CH1_1",
        "R1_CH2 NetR1_CH2_1",
        "R1_CH3 NetR1_CH3_1",
    ];
    assert_eq!(run(None, true), alone);
}

#[test]
fn measured_two_repeats_of_one_sheet() {
    let mut d = Draw::default();
    for (name, top) in [("Repeat(A,1,2)", 7000.0), ("Repeat(B,1,2)", 4000.0)] {
        d.symbol(name, "CH.SchDoc", top, &["Repeat(SIG)"]);
        d.line(SchKind::Wire, (4100.0, top - 100.0), (5000.0, top - 100.0));
        d.text(SchKind::NetLabel, 4500.0, top - 100.0, "STK");
    }
    let (t, c) = (d.sheet("Top.SchDoc"), channel());
    let nl = built(&[("Top.SchDoc", &t), ("CH.SchDoc", &c)], Scope::Automatic);
    assert_eq!(net_with(&nl, "R1_A1"), ["R1_A1", "R1_B1"]);
    assert_eq!(net_with(&nl, "R1_B2"), ["R1_A2", "R1_B2"]);
}

#[test]
fn measured_channel_letters_and_indexes_count_from_one() {
    let (t, c) = (top("Repeat(CH,2,3)", "STK[1..3]", 0), channel());
    let sheets = [("Top.SchDoc", &t), ("CH.SchDoc", &c)].map(|(doc, sheet)| SheetIn { doc, sheet });
    for (format, want) in [
        ("$Component$ChannelAlpha", ["R1A STK2", "R1B STK3"]),
        ("$Component_$ChannelIndex", ["R1_1 STK2", "R1_2 STK3"]),
    ] {
        let o = Options {
            channel_format: format.into(),
            ..Options::default()
        };
        assert_eq!(r1(&compile(&sheets, &o)), want);
    }
}

#[test]
fn measured_one_channel_or_a_reversed_range_keeps_the_designators() {
    let c = channel();
    let t = top("Repeat(CH,1,1)", "STK[1..1]", 1);
    let nl = built(&[("Top.SchDoc", &t), ("CH.SchDoc", &c)], Scope::Automatic);
    assert_eq!(r1(&nl), ["R1 STK1"]);
    assert_eq!(nl.net_of("R3", "1").unwrap().name, "LOC");
    let t = top("Repeat(CH,3,1)", "STK[1..3]", 3);
    let nl = built(&[("Top.SchDoc", &t), ("CH.SchDoc", &c)], Scope::Automatic);
    assert_eq!(net_with(&nl, "R1"), ["R1"]);
    assert_eq!(net_with(&nl, "P90"), ["P90", "R2"], "COM connects");
}

/// A plain symbol INN on a sheet that is placed twice gives INN1 and INN2.
#[test]
fn measured_a_plain_symbol_on_a_repeated_sheet_is_numbered() {
    let mut t = Draw::default();
    t.symbol("Repeat(OU,1,2)", "Mid.SchDoc", 7000.0, &["COM"]);
    let mut m = Draw::default();
    m.symbol("INN", "CH.SchDoc", 7000.0, &["COM"]);
    let (t, m, c) = (t.sheet("Top.SchDoc"), m.sheet("Mid.SchDoc"), channel());
    let nl = built(
        &[("Top.SchDoc", &t), ("Mid.SchDoc", &m), ("CH.SchDoc", &c)],
        Scope::Automatic,
    );
    let names: Vec<String> = r1(&nl)
        .iter()
        .map(|r| r.split(' ').next().unwrap().to_string())
        .collect();
    assert_eq!(names, ["R1_INN1", "R1_INN2"]);
    assert!(nl.duplicates.is_empty());
}

/// The link of a board component: the place of the channel, from 1, before the id of a `Repeat(…)` symbol.
#[test]
fn measured_the_board_links_to_a_channel_by_its_place() {
    let c = channel();
    let links = |sheets: &[(&str, &Sheet)]| -> Vec<String> {
        let nl = built(sheets, Scope::Automatic);
        let r1 = nl.components.iter().filter(|c| c.source_designator == "R1");
        r1.map(|c| format!("{} {}", c.designator, c.uid_path))
            .collect()
    };
    for symbol in ["Repeat(CH,1,3)", "Repeat(CH,2,4)"] {
        let t = top(symbol, "STK[1..3]", 0);
        assert_eq!(
            links(&[("Top.SchDoc", &t), ("CH.SchDoc", &c)]),
            [
                "R1_CH1 \\1S7000\\UR1",
                "R1_CH2 \\2S7000\\UR1",
                "R1_CH3 \\3S7000\\UR1",
            ]
        );
    }
    let t = top("Repeat(CH,1,1)", "STK[1..1]", 0);
    assert_eq!(
        links(&[("Top.SchDoc", &t), ("CH.SchDoc", &c)]),
        ["R1 \\1S7000\\UR1"]
    );
    let mut t = Draw::default();
    t.symbol("Repeat(OU,1,2)", "Mid.SchDoc", 7000.0, &["COM"]);
    let t = t.sheet("Top.SchDoc");
    for (inner, want) in [
        (
            "Repeat(INN,1,2)",
            &[
                "R1_INN1 \\1S7000\\1S4000\\UR1",
                "R1_INN2 \\1S7000\\2S4000\\UR1",
                "R1_INN3 \\2S7000\\1S4000\\UR1",
                "R1_INN4 \\2S7000\\2S4000\\UR1",
            ][..],
        ),
        (
            "INN",
            &[
                "R1_INN1 \\1S7000\\S4000\\UR1",
                "R1_INN2 \\2S7000\\S4000\\UR1",
            ],
        ),
    ] {
        let mut m = Draw::default();
        m.symbol(inner, "CH.SchDoc", 4000.0, &["COM"]);
        let m = m.sheet("Mid.SchDoc");
        let got = links(&[("Top.SchDoc", &t), ("Mid.SchDoc", &m), ("CH.SchDoc", &c)]);
        assert_eq!(got, want, "{inner}");
    }
}

/// What a `Repeat(port)` entry does not connect is said, once, and Validate says it, too.
#[test]
fn an_entry_that_leaves_something_unconnected_says_so() {
    let run = |entry: &str, pin_on_wire: bool| {
        let mut t = top("Repeat(CH,1,3)", "STK[1..3]", 3);
        for o in &mut t.objects {
            if o.kind == SchKind::SheetEntry && o.name == "Repeat(SIG)" {
                o.name = entry.into();
            }
        }
        if pin_on_wire {
            let mut d = Draw(std::mem::take(&mut t.objects));
            d.part("P80", 4100.0, 6900.0);
            t.objects = d.0;
        }
        let c = channel();
        let sheets = [("Top.SchDoc", &t), ("CH.SchDoc", &c)];
        let nl = built(&sheets, Scope::Automatic);
        let found = erc::check_project(&nl, &sheets, "");
        let found = found.into_iter().filter(|v| v.kind == "Sheet symbols");
        let found: Vec<_> = found.map(|v| (v.level, v.text)).collect();
        assert_eq!(found, nl.placing_notes);
        (found, net_with(&nl, "R1_CH2"))
    };
    let warning = |text: &str| vec![(1, format!("Sheet entry {text}"))];
    let connected = ["P2", "R1_CH2"];
    assert_eq!(
        run("Repeat(SIG)", false),
        (vec![], connected.map(String::from).to_vec())
    );
    let (said, net) = run("Repeat(SIGNAL)", false);
    assert_eq!(
        said,
        warning("Repeat(SIGNAL) on Top.SchDoc: CH.SchDoc has no port SIGNAL")
    );
    assert_eq!(net, ["R1_CH2"]);
    let (said, net) = run("Repeat(sig)", false);
    assert_eq!(
        said,
        warning(
            "Repeat(sig) on Top.SchDoc is not connected to the port SIG of CH.SchDoc: upper and lower case differ"
        )
    );
    assert_eq!(net, ["R1_CH2"]);
    let (said, _) = run("Repeat(D[0..3])", false);
    assert_eq!(
        said,
        warning("Repeat(D[0..3]) on Top.SchDoc: the port D[0..3] is a bus, its nets are connected to no channel")
    );
    let (said, net) = run("Repeat(SIG)", true);
    assert_eq!(
        said,
        warning(
            "Repeat(SIG) on Top.SchDoc: the net of its wire has the pins P80-1, which are connected to no channel"
        )
    );
    assert_eq!(net, connected, "the channels are connected all the same");
}

/// The `Sheet symbols` results of Validate, which are the placing notes.
fn said(nl: &Netlist, sheets: &[(&str, &Sheet)]) -> Vec<String> {
    let found = erc::check_project(nl, sheets, "");
    let found: Vec<_> = found
        .into_iter()
        .filter(|v| v.kind == "Sheet symbols")
        .collect();
    let notes: Vec<String> = nl.placing_notes.iter().map(|(_, n)| n.clone()).collect();
    let texts: Vec<String> = found.into_iter().map(|v| v.text).collect();
    assert_eq!(texts, notes);
    texts
}

/// A pin on the wire of a `Repeat(port)` entry that a port or a net label of a channel's net joins to that channel is
/// connected, and nothing says otherwise (review tracetium-app#163 r1-1).
#[test]
fn a_pin_that_a_name_joins_to_a_channel_is_not_called_unconnected() {
    for (symbol, kind, name, channel_part, own_part) in [
        ("Repeat(CH,1,1)", SchKind::Port, "STK1", "R1", "P1"),
        ("Repeat(CH,1,3)", SchKind::Port, "STK2", "R1_CH2", "P2"),
        ("Repeat(CH,1,1)", SchKind::NetLabel, "STK1", "R1", "P1"),
    ] {
        let t = top(symbol, "STK[1..3]", 3);
        let mut d = Draw(t.objects);
        d.part("P80", 4100.0, 6900.0);
        d.text(kind, 4300.0, 6900.0, name);
        let t = d.sheet("Top.SchDoc");
        let c = channel();
        let sheets = [("Top.SchDoc", &t), ("CH.SchDoc", &c)];
        let nl = built(&sheets, Scope::Automatic);
        let net = net_with(&nl, "P80");
        assert!(
            net.contains(&channel_part.to_string()),
            "{symbol} {name}: {net:?}"
        );
        assert!(
            net.contains(&own_part.to_string()),
            "{symbol} {name}: {net:?}"
        );
        let said = said(&nl, &sheets);
        let pins: Vec<_> = said.iter().filter(|n| n.contains("pins")).collect();
        assert!(
            pins.is_empty(),
            "{symbol} {name}: P80 is on {net:?}, but: {pins:?}"
        );
    }
}

/// A pin elsewhere that the label of a `Repeat(port)` entry's wire joins to that wire is on no channel, like a pin
/// drawn on the wire, and is said the same way (review tracetium-app#163 r1-1).
#[test]
fn a_pin_that_the_entry_label_joins_from_elsewhere_is_said() {
    let t = top("Repeat(CH,1,3)", "STK[1..3]", 3);
    let mut d = Draw(t.objects);
    d.part("P80", 1000.0, 6000.0);
    d.line(SchKind::Wire, (1000.0, 6000.0), (2000.0, 6000.0));
    d.text(SchKind::NetLabel, 1500.0, 6000.0, "STK");
    let t = d.sheet("Top.SchDoc");
    let c = channel();
    let sheets = [("Top.SchDoc", &t), ("CH.SchDoc", &c)];
    let nl = built(&sheets, Scope::Automatic);
    assert_eq!(net_with(&nl, "P80"), ["P80"]);
    assert_eq!(net_with(&nl, "R1_CH2"), ["P2", "R1_CH2"]);
    assert_eq!(
        said(&nl, &sheets),
        ["Sheet entry Repeat(SIG) on Top.SchDoc: the net of its wire has the pins P80-1, which are connected to no channel"]
    );
}
