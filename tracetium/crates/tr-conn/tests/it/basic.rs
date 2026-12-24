//! Synthetic connectivity rules (no corpus): T joints, crossings, junctions, labels, power ports, scopes, channels.
use tr_conn::{compile, Options, Scope, SheetIn};
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};

struct B {
    objs: Vec<SchObject>,
}
impl B {
    fn new() -> B {
        B { objs: Vec::new() }
    }
    fn add(&mut self, mut o: SchObject) -> SchId {
        o.id = SchId(self.objs.len() as u32);
        self.objs.push(o);
        SchId(self.objs.len() as u32 - 1)
    }
    fn obj(kind: SchKind, x: f64, y: f64) -> SchObject {
        let mut o = SchObject::new(SchId(0), kind);
        o.location = Point::mil(x, y);
        o
    }
    /// resistor-like part with pins "1" (end at x, y) and "2" (end at x + 300, y)
    fn part(&mut self, des: &str, x: f64, y: f64) {
        let c = self.add(Self::obj(SchKind::Component, x + 150.0, y));
        let mut d = Self::obj(SchKind::Designator, x, y + 100.0);
        d.owner = Some(c);
        d.text = des.into();
        self.add(d);
        for (name, px, or) in [("1", x + 100.0, 2u8), ("2", x + 200.0, 0u8)] {
            let mut p = Self::obj(SchKind::Pin, px, y);
            p.owner = Some(c);
            p.pin_length = mil(100.0);
            p.orientation = or;
            p.text = name.into();
            self.add(p);
        }
    }
    fn wire(&mut self, pts: &[(f64, f64)]) {
        let mut w = Self::obj(SchKind::Wire, 0.0, 0.0);
        w.points = pts.iter().map(|(x, y)| Point::mil(*x, *y)).collect();
        self.add(w);
    }
    fn named(&mut self, kind: SchKind, x: f64, y: f64, text: &str) {
        let mut o = Self::obj(kind, x, y);
        if kind == SchKind::Port {
            o.name = text.into();
        } else {
            o.text = text.into();
        }
        self.add(o);
    }
    fn sheet(self, name: &str) -> Sheet {
        Sheet {
            file_name: name.into(),
            width: mil(11000.0),
            height: mil(8500.0),
            fonts: Vec::new(),
            snap_grid: mil(100.0),
            visible_grid: mil(100.0),
            area_color: 0,
            border: true,
            objects: self.objs,
            header: Props::default(),
            raw_header: None,
            additional: Vec::new(),
        }
    }
}

fn opts(scope: Scope) -> Options {
    Options {
        scope,
        ..Options::default()
    }
}

#[test]
fn wires_t_joints_crossings_and_junctions() {
    let mut b = B::new();
    b.part("R1", 0.0, 0.0); // pin ends (0,0) and (300,0)
    b.part("R2", 1000.0, 0.0); // (1000,0), (1300,0)
    b.part("R3", 0.0, 1000.0); // (0,1000), (300,1000)
    b.part("R4", 1000.0, 1000.0);
    b.wire(&[(300.0, 0.0), (1000.0, 0.0)]); // R1.2 – R2.1
    b.wire(&[(600.0, 0.0), (600.0, 500.0)]); // T joint on the first wire (end on a segment)
    b.wire(&[(300.0, 1000.0), (1000.0, 1000.0)]); // R3.2 – R4.1
    b.wire(&[(500.0, 1200.0), (500.0, 800.0)]); // crosses the R3–R4 wire mid-segment: NOT connected
    b.wire(&[(800.0, 1200.0), (800.0, 800.0)]); // crosses too, but a junction sits on the crossing
    b.add(B::obj(SchKind::Junction, 800.0, 1000.0));
    b.named(SchKind::NetLabel, 600.0, 500.0, "A"); // label on the T-wire end
    b.named(SchKind::NetLabel, 800.0, 800.0, "B");
    let s = b.sheet("s.SchDoc");
    let nl = compile(
        &[SheetIn {
            doc: "s.SchDoc",
            sheet: &s,
        }],
        &opts(Scope::Flat),
    );
    assert_eq!(nl.net_of("R1", "2").unwrap().name, "A");
    assert_eq!(nl.net_of("R2", "1").unwrap().name, "A");
    assert_eq!(
        nl.net_of("R3", "2").unwrap().name,
        "B",
        "junction joins the crossing wire"
    );
    assert_eq!(nl.net_of("R4", "1").unwrap().name, "B");
    assert_eq!(
        nl.net_of("R1", "1").unwrap().name,
        "NetR1_1",
        "unconnected pin: auto name"
    );
}

#[test]
fn labels_power_ports_and_scope() {
    let mk = |label: &str, pwr: &str, des: &str, name: &str| {
        let mut b = B::new();
        b.part(des, 0.0, 0.0);
        b.named(SchKind::NetLabel, 0.0, 0.0, label);
        b.named(SchKind::PowerPort, 300.0, 0.0, pwr);
        b.sheet(name)
    };
    let a = mk("SIG", "VCC", "R1", "a.SchDoc");
    let c = mk("SIG", "VCC", "R2", "c.SchDoc");
    let ins = [
        SheetIn {
            doc: "a.SchDoc",
            sheet: &a,
        },
        SheetIn {
            doc: "c.SchDoc",
            sheet: &c,
        },
    ];
    let global = compile(&ins, &opts(Scope::Global));
    assert_eq!(
        global.net_of("R1", "1"),
        global.net_of("R2", "1"),
        "global: labels are global"
    );
    assert_eq!(global.net_of("R1", "2").unwrap().name, "VCC");
    assert_eq!(
        global.net_of("R1", "2"),
        global.net_of("R2", "2"),
        "power ports are global"
    );
    // Q-390: "only ports global"
    let flat = compile(&ins, &opts(Scope::Flat));
    assert_ne!(
        flat.net_of("R1", "1"),
        flat.net_of("R2", "1"),
        "flat: labels stay on their sheet"
    );
    assert_eq!(flat.net_of("R1", "2"), flat.net_of("R2", "2"));
    let hier = compile(&ins, &opts(Scope::Hierarchical));
    assert_ne!(
        hier.net_of("R1", "1"),
        hier.net_of("R2", "1"),
        "hierarchical: labels stay on their sheet"
    );
    assert_eq!(hier.net_of("R1", "2"), hier.net_of("R2", "2"));
}

/// Q-390: what each scope joins, with the expected pins written out by hand. Two sheets, each with a part whose pin 1
/// is on the net label LBL and pin 2 on the port PRT, and a second part on the power port VCC.
#[test]
fn each_scope_joins_what_its_description_says() {
    let mk = |a: &str, p: &str, doc: &str| {
        let mut b = B::new();
        b.part(a, 0.0, 0.0);
        b.named(SchKind::NetLabel, 0.0, 0.0, "LBL");
        b.named(SchKind::Port, 300.0, 0.0, "PRT");
        b.part(p, 0.0, 3000.0);
        b.named(SchKind::PowerPort, 0.0, 3000.0, "VCC");
        b.sheet(doc)
    };
    let (a, c) = (mk("R1", "R3", "a.SchDoc"), mk("R2", "R4", "c.SchDoc"));
    let ins = [
        SheetIn {
            doc: "a.SchDoc",
            sheet: &a,
        },
        SheetIn {
            doc: "c.SchDoc",
            sheet: &c,
        },
    ];
    // (scope, labels join, ports join, power ports join, sheets without a symbol are named), measured in the reference
    // tool; it leaves the parts of c.SchDoc out in the two hierarchical scopes
    for (scope, labels, ports, power, named) in [
        (Scope::Global, true, true, true, false),
        (Scope::Flat, false, true, true, false),
        (Scope::Hierarchical, false, false, true, true),
        (Scope::StrictHierarchical, false, false, false, true),
        // ports and no sheet entry: Flat
        (Scope::Automatic, false, true, true, false),
    ] {
        let nl = compile(&ins, &opts(scope));
        for (pin, joined) in [("1", labels), ("2", ports)] {
            let pins: Vec<String> = nl
                .net_of("R1", pin)
                .unwrap()
                .pins
                .iter()
                .map(|p| format!("{}-{}", p.designator, p.pin))
                .collect();
            let want: Vec<String> = ["R1", "R2"]
                .iter()
                .take(if joined { 2 } else { 1 })
                .map(|d| format!("{d}-{pin}"))
                .collect();
            assert_eq!(pins, want, "{scope:?} pin {pin}");
        }
        let vcc = nl.net_of("R3", "1").unwrap().pins.len();
        assert_eq!(vcc, if power { 2 } else { 1 }, "{scope:?}");
        let said = nl
            .classes
            .warnings
            .iter()
            .any(|w| w.starts_with("2 sheets have no sheet symbol (a.SchDoc, c.SchDoc)"));
        assert_eq!(said, named, "{scope:?} {:?}", nl.classes.warnings);
    }
}

/// Q-390: with a stored number that names no scope the parts of every top sheet are in the reference tool's netlist, so
/// nothing is said about the top sheets.
#[test]
fn several_top_sheets_are_said_only_in_a_chosen_scope() {
    let mk = |r: &str, doc: &str| {
        let mut b = B::new();
        b.part(r, 0.0, 0.0);
        b.sheet(doc)
    };
    let (a, c) = (mk("R1", "a.SchDoc"), mk("R2", "c.SchDoc"));
    let ins = [
        SheetIn {
            doc: "a.SchDoc",
            sheet: &a,
        },
        SheetIn {
            doc: "c.SchDoc",
            sheet: &c,
        },
    ];
    for (stored, said) in [(0, 0), (1, 0), (2, 1), (3, 0), (4, 1), (5, 0)] {
        let o = Options::from_prjpcb(&format!("[Design]\r\nHierarchyMode={stored}\r\n"));
        let w = compile(&ins, &o).classes.warnings;
        assert_eq!(w.len(), said, "{stored} {w:?}");
    }
}

/// Q-390: Automatic is Hierarchical with sheet entries, Flat with ports only, Global with neither.
#[test]
fn automatic_scope_follows_the_sheets() {
    let sheet = |port: bool, entry: bool| {
        let mut b = B::new();
        b.part("R1", 0.0, 0.0);
        if port {
            b.named(SchKind::Port, 0.0, 0.0, "P");
        }
        if entry {
            b.add(B::obj(SchKind::SheetEntry, 0.0, 0.0));
        }
        b.sheet("s.SchDoc")
    };
    for (port, entry, want) in [
        (false, false, Scope::Global),
        (true, false, Scope::Flat),
        (false, true, Scope::Hierarchical),
        (true, true, Scope::Hierarchical),
    ] {
        let s = sheet(port, entry);
        let ins = [SheetIn {
            doc: "s.SchDoc",
            sheet: &s,
        }];
        assert_eq!(Scope::Automatic.in_use(&ins), want, "{port} {entry}");
        for chosen in &Scope::ALL[1..] {
            assert_eq!(chosen.in_use(&ins), *chosen);
        }
    }
}

/// Q-390: in flat scope a port `D[0..1]` on two sheets carries D0 and D1 between them, D2 stays on its sheet; without
/// the bus port the labels stay apart.
#[test]
fn a_bus_port_joins_its_elements_in_flat_scope() {
    for (port, joined) in [("D[0..1]", true), ("DATA", false)] {
        let mk = |n: usize, doc: &str| {
            let mut b = B::new();
            for (i, l) in ["D0", "D1", "D2"].iter().enumerate() {
                let y = 1000.0 * i as f64;
                b.part(&format!("R{}", n + i), 0.0, y);
                b.named(SchKind::NetLabel, 0.0, y, l);
            }
            b.named(SchKind::Port, 5000.0, 5000.0, port);
            b.sheet(doc)
        };
        let (a, c) = (mk(1, "a.SchDoc"), mk(4, "c.SchDoc"));
        let ins = [
            SheetIn {
                doc: "a.SchDoc",
                sheet: &a,
            },
            SheetIn {
                doc: "c.SchDoc",
                sheet: &c,
            },
        ];
        let nl = compile(&ins, &opts(Scope::Flat));
        let count = |d: &str| nl.net_of(d, "1").unwrap().pins.len();
        let n = if joined { 2 } else { 1 };
        assert_eq!((count("R1"), count("R2"), count("R3")), (n, n, 1), "{port}");
    }
}

/// Q-390: `HierarchyMode` is read from `[Design]` only; a value that names no scope compiles as
/// Hierarchical (measured for 5: the ports do not connect the sheets, power ports do).
#[test]
fn the_stored_scope_is_read_from_the_design_section() {
    for (text, stored, scope) in [
        ("[Design]\r\nVersion=1.0\r\n", None, Scope::Automatic),
        (
            "[Design]\r\nHierarchyMode=0\r\n",
            Some("0"),
            Scope::Automatic,
        ),
        ("[Design]\nHierarchyMode=1\n", Some("1"), Scope::Flat),
        (
            "\u{feff}[Design]\r\nhierarchymode = 2\r\n",
            Some("2"),
            Scope::Hierarchical,
        ),
        ("[Design]\r\nHierarchyMode=3\r\n", Some("3"), Scope::Global),
        (
            "[Design]\r\nHierarchyMode=4\r\n",
            Some("4"),
            Scope::StrictHierarchical,
        ),
        (
            "[Design]\r\nHierarchyMode=5\r\n",
            Some("5"),
            Scope::Hierarchical,
        ),
        (
            "[Design]\r\nHierarchyMode=-1\r\n",
            Some("-1"),
            Scope::Hierarchical,
        ),
        (
            "[Design]\r\nHierarchyMode=99999999999999999999999\r\n",
            Some("99999999999999999999999"),
            Scope::Hierarchical,
        ),
        (
            "[Other]\r\nHierarchyMode=3\r\n[Design]\r\nVersion=1.0\r\n",
            None,
            Scope::Automatic,
        ),
    ] {
        assert_eq!(tr_conn::stored_hierarchy_mode(text), stored, "{text:?}");
        let o = Options::from_prjpcb(text);
        assert_eq!(o.scope, scope, "{text:?}");
        let unknown = stored.is_some_and(|v| !["0", "1", "2", "3", "4"].contains(&v));
        assert_eq!(o.scope_unknown, unknown, "{text:?}");
    }
    for s in Scope::ALL {
        assert_eq!(Scope::of_stored(s.stored()), Some(s));
    }
}

/// Q-390, measured in the reference tool: a top sheet with a symbol for each of two sheets below. On the top sheet R0-2
/// is on the entry PRT of the first symbol.
#[test]
fn each_scope_joins_the_sheets_of_a_hierarchy_as_measured() {
    let child = |r: usize, doc: &str| {
        let mut b = B::new();
        b.part(&format!("R{r}"), 0.0, 0.0);
        b.named(SchKind::NetLabel, 0.0, 0.0, "LBL");
        b.named(SchKind::Port, 300.0, 0.0, "PRT");
        b.part(&format!("R{}", r + 2), 0.0, 3000.0);
        b.named(SchKind::PowerPort, 0.0, 3000.0, "VCC");
        b.sheet(doc)
    };
    let mut top = B::new();
    for (i, file) in ["A.SchDoc", "B.SchDoc"].iter().enumerate() {
        let y = 5000.0 - 3000.0 * i as f64;
        let mut sym = B::obj(SchKind::SheetSymbol, 2000.0, y);
        sym.corner = Some(Point::mil(3000.0, y - 1000.0));
        let s = top.add(sym);
        for (kind, text) in [
            (SchKind::SheetFileName, *file),
            (SchKind::SheetName, if i == 0 { "U_A" } else { "U_B" }),
        ] {
            let mut o = B::obj(kind, 2000.0, y);
            o.owner = Some(s);
            o.text = text.into();
            top.add(o);
        }
        let mut e = B::obj(SchKind::SheetEntry, 0.0, 0.0);
        e.owner = Some(s);
        e.name = "PRT".into();
        e.radius = mil(500.0);
        top.add(e);
    }
    // pin 2 of R0 ends on the entry of the first symbol: left edge, 500 mil below its top
    top.part("R0", 1700.0, 4500.0);
    let (t, a, b) = (
        top.sheet("Top.SchDoc"),
        child(1, "A.SchDoc"),
        child(2, "B.SchDoc"),
    );
    let ins = [
        SheetIn {
            doc: "Top.SchDoc",
            sheet: &t,
        },
        SheetIn {
            doc: "A.SchDoc",
            sheet: &a,
        },
        SheetIn {
            doc: "B.SchDoc",
            sheet: &b,
        },
    ];
    // (scope, LBL, entry with the port below it, the port on both sheets, VCC)
    for (scope, want) in [
        (Scope::Automatic, (false, true, false, true)),
        (Scope::Flat, (false, false, true, true)),
        (Scope::Hierarchical, (false, true, false, true)),
        (Scope::Global, (true, false, true, true)),
        (Scope::StrictHierarchical, (false, true, false, false)),
    ] {
        let nl = compile(&ins, &opts(scope));
        let on = |d: &str, p: &str, other: &str| {
            let net = nl.net_of(d, p).unwrap();
            net.pins.iter().any(|x| x.designator == other)
        };
        let got = (
            on("R1", "1", "R2"),
            on("R0", "2", "R1"),
            on("R1", "2", "R2"),
            on("R3", "1", "R4"),
        );
        assert_eq!(got, want, "{scope:?}");
        // one top sheet, nothing to say about it; each name that stays on its sheet is two nets
        let mut names = Vec::new();
        if !want.0 {
            names.push("LBL: 2 separate nets have this name – A.SchDoc (R1-1), B.SchDoc (R2-1); on a board");
        }
        if want.2 {
            // the entry of the top sheet is not connected with the ports of its name
            names.push("PRT: 2 separate nets have this name – A.SchDoc + B.SchDoc (R1-2 and 1 more pin), Top.SchDoc (R0-2); on a board");
        }
        if !want.3 {
            names.push("VCC: 2 separate nets have this name – A.SchDoc (R3-1), B.SchDoc (R4-1); on a board");
        }
        let said = &nl.classes.warnings;
        assert_eq!(said.len(), names.len(), "{scope:?} {said:?}");
        for (s, n) in said.iter().zip(&names) {
            assert!(s.starts_with(n), "{scope:?} {s}");
        }
        let sheets = [("Top.SchDoc", &t), ("A.SchDoc", &a), ("B.SchDoc", &b)];
        let found: Vec<(String, Vec<String>)> = tr_conn::erc::check_project(&nl, &sheets, "")
            .into_iter()
            .filter(|v| v.kind == "Duplicate nets")
            .map(|v| {
                let mut docs: Vec<String> = v.places.into_iter().map(|p| p.doc).collect();
                docs.sort();
                (v.text, docs)
            })
            .collect();
        assert_eq!(found.len(), names.len(), "{scope:?} {found:?}");
        for ((text, docs), n) in found.iter().zip(&names) {
            assert!(text.starts_with(n), "{scope:?} {text}");
            assert!(
                docs.starts_with(&["A.SchDoc".into(), "B.SchDoc".into()]),
                "{docs:?}"
            );
        }
    }
}

/// R2 bus: a sheet entry / port named `D[0..1]` carries D0 and D1 between parent and child – in hierarchical scope
/// the same-named local net labels on both sides join through it (without the bus entry they stay apart).
#[test]
fn bus_sheet_entry_joins_its_elements_across_the_hierarchy() {
    for bus in [true, false] {
        let entry_name = if bus { "D[0..1]" } else { "DATA" };
        let mut top = B::new();
        top.part("R1", 500.0, 3000.0);
        top.part("R2", 500.0, 2000.0);
        top.named(SchKind::NetLabel, 500.0, 3000.0, "D0");
        top.named(SchKind::NetLabel, 500.0, 2000.0, "D1");
        let mut sym = B::obj(SchKind::SheetSymbol, 2000.0, 5000.0);
        sym.corner = Some(Point::mil(3000.0, 4000.0));
        let s = top.add(sym);
        let mut f = B::obj(SchKind::SheetFileName, 2000.0, 3900.0);
        f.owner = Some(s);
        f.text = "Child.SchDoc".into();
        top.add(f);
        let mut nm = B::obj(SchKind::SheetName, 2000.0, 5100.0);
        nm.owner = Some(s);
        nm.text = "U_Child".into();
        top.add(nm);
        let mut e = B::obj(SchKind::SheetEntry, 0.0, 0.0);
        e.owner = Some(s);
        e.name = entry_name.into();
        e.radius = mil(500.0);
        top.add(e);
        let mut child = B::new();
        child.part("R3", 500.0, 3000.0);
        child.part("R4", 500.0, 2000.0);
        child.named(SchKind::NetLabel, 500.0, 3000.0, "D0");
        child.named(SchKind::NetLabel, 500.0, 2000.0, "D1");
        child.named(SchKind::Port, 3000.0, 3000.0, entry_name);
        let (t, c) = (top.sheet("Top.SchDoc"), child.sheet("Child.SchDoc"));
        let sheets = [
            SheetIn {
                doc: "Top.SchDoc",
                sheet: &t,
            },
            SheetIn {
                doc: "Child.SchDoc",
                sheet: &c,
            },
        ];
        let nl = compile(&sheets, &opts(Scope::Hierarchical));
        let net = |d: &str, p: &str| {
            nl.net_of(d, p).map(|n| {
                n.pins
                    .iter()
                    .map(|x| format!("{}-{}", x.designator, x.pin))
                    .collect::<Vec<_>>()
            })
        };
        if bus {
            assert_eq!(
                net("R1", "1"),
                Some(vec!["R1-1".to_string(), "R3-1".to_string()])
            );
            assert_eq!(
                net("R2", "1"),
                Some(vec!["R2-1".to_string(), "R4-1".to_string()])
            );
        } else {
            assert_eq!(
                net("R1", "1"),
                Some(vec!["R1-1".to_string()]),
                "local labels stay apart without the bus entry"
            );
        }
    }
    assert_eq!(
        tr_conn::bus_elements("A[3..1]"),
        Some(vec!["A3".into(), "A2".into(), "A1".into()])
    );
    assert_eq!(tr_conn::bus_elements("CLK"), None);
}

/// Sets library reference and part id of the last component added.
fn last_component(b: &mut B, lib: &str, part: i32) {
    let c = b
        .objs
        .iter_mut()
        .rev()
        .find(|o| o.kind == SchKind::Component)
        .unwrap();
    c.name = lib.into();
    c.current_part = part;
}

/// Two different parts with one designator: only the first in document order is in the netlist; the parts of one
/// multi-part component (same library reference, other part id) are not duplicates.
#[test]
fn duplicate_designator_keeps_the_first_part_only() {
    let mut a = B::new();
    a.part("R1", 0.0, 0.0);
    last_component(&mut a, "RES", 1);
    a.named(SchKind::NetLabel, 0.0, 0.0, "X");
    a.part("U1", 0.0, 1000.0);
    last_component(&mut a, "MCU", 1);
    a.part("U1", 0.0, 2000.0);
    last_component(&mut a, "MCU", 2);
    let mut b = B::new();
    b.part("R1", 0.0, 0.0);
    last_component(&mut b, "CONN", 1);
    b.named(SchKind::NetLabel, 0.0, 0.0, "Y");
    let (a, b) = (a.sheet("a.SchDoc"), b.sheet("b.SchDoc"));
    let nl = compile(
        &[
            SheetIn {
                doc: "a.SchDoc",
                sheet: &a,
            },
            SheetIn {
                doc: "b.SchDoc",
                sheet: &b,
            },
        ],
        &opts(Scope::Flat),
    );
    assert_eq!(nl.net_of("R1", "1").unwrap().name, "X");
    assert!(
        nl.nets.iter().all(|n| n.name != "Y"),
        "the second R1 gives no pins"
    );
    assert_eq!(
        nl.duplicates,
        vec![("R1".to_string(), "b.SchDoc".to_string())]
    );
}

/// Hierarchical scope: a port name that ends up on several different nets (two child sheets each with a port "OUT",
/// not joined on the parent) names none of them – they get auto names; a port name on one net names it.
#[test]
fn a_port_name_on_several_nets_names_each_of_them() {
    for two in [true, false] {
        let mut top = B::new();
        let files: &[&str] = if two {
            &["A.SchDoc", "C.SchDoc"]
        } else {
            &["A.SchDoc"]
        };
        for (i, f) in files.iter().enumerate() {
            let y = 5000.0 - 2000.0 * i as f64;
            let mut sym = B::obj(SchKind::SheetSymbol, 2000.0, y);
            sym.corner = Some(Point::mil(3000.0, y - 1000.0));
            let s = top.add(sym);
            let mut fname = B::obj(SchKind::SheetFileName, 2000.0, y - 1100.0);
            fname.owner = Some(s);
            fname.text = (*f).into();
            top.add(fname);
            let mut e = B::obj(SchKind::SheetEntry, 0.0, 0.0);
            e.owner = Some(s);
            e.name = "OUT".into();
            e.radius = mil(500.0);
            top.add(e);
        }
        let mk = |des: &str, name: &str| {
            let mut c = B::new();
            c.part(des, 500.0, 3000.0); // pin 1 ends at (500, 3000)
            c.named(SchKind::Port, 500.0, 3000.0, "OUT");
            c.sheet(name)
        };
        let (t, a, c) = (
            top.sheet("Top.SchDoc"),
            mk("R1", "A.SchDoc"),
            mk("R2", "C.SchDoc"),
        );
        let mut sheets = vec![
            SheetIn {
                doc: "Top.SchDoc",
                sheet: &t,
            },
            SheetIn {
                doc: "A.SchDoc",
                sheet: &a,
            },
        ];
        if two {
            sheets.push(SheetIn {
                doc: "C.SchDoc",
                sheet: &c,
            });
        }
        let nl = compile(
            &sheets,
            &Options {
                port_names: true,
                ..opts(Scope::Hierarchical)
            },
        );
        if two {
            assert_eq!(nl.net_of("R1", "1").unwrap().name, "OUT");
            assert_eq!(nl.net_of("R2", "1").unwrap().name, "OUT");
            assert_eq!(nl.nets.iter().filter(|n| n.name == "OUT").count(), 2);
        } else {
            assert_eq!(nl.net_of("R1", "1").unwrap().name, "OUT");
        }
    }
}

/// RefEDA letters the channels of a sheet placed by several sheet symbols by the symbols' designators (SheetName) in
/// alphabetical order – not file order (synthetic probe R20261106T1809_CH1, RefEDA lane A20261106T1923).
#[test]
fn channel_letters_follow_the_sheet_symbol_designators() {
    let mut top = B::new();
    // file order B, E, A, D, C (the probe's order)
    for (i, n) in ["CH_B", "CH_E", "CH_A", "CH_D", "CH_C"].iter().enumerate() {
        let x = 2000.0 + 2000.0 * i as f64;
        let mut sym = B::obj(SchKind::SheetSymbol, x, 5000.0);
        sym.corner = Some(Point::mil(x + 1000.0, 4000.0));
        let s = top.add(sym);
        let mut f = B::obj(SchKind::SheetFileName, x, 3900.0);
        f.owner = Some(s);
        f.text = "Ch.SchDoc".into();
        top.add(f);
        let mut nm = B::obj(SchKind::SheetName, x, 5100.0);
        nm.owner = Some(s);
        nm.text = (*n).into();
        top.add(nm);
        let mut e = B::obj(SchKind::SheetEntry, 0.0, 0.0);
        e.owner = Some(s);
        e.name = "P".into();
        e.radius = mil(500.0);
        top.add(e);
        top.wire(&[(x - 500.0, 4500.0), (x, 4500.0)]);
        top.named(SchKind::NetLabel, x - 500.0, 4500.0, &format!("N_{n}"));
    }
    let mut child = B::new();
    child.part("R1", 500.0, 3000.0);
    child.wire(&[(200.0, 3000.0), (500.0, 3000.0)]);
    child.named(SchKind::Port, 200.0, 3000.0, "P");
    let (t, c) = (top.sheet("Top.SchDoc"), child.sheet("Ch.SchDoc"));
    let sheets = [
        SheetIn {
            doc: "Top.SchDoc",
            sheet: &t,
        },
        SheetIn {
            doc: "Ch.SchDoc",
            sheet: &c,
        },
    ];
    let o = Options {
        channel_format: "$Component$ChannelAlpha".into(),
        ..opts(Scope::Hierarchical)
    };
    let nl = compile(&sheets, &o);
    for l in ["A", "B", "C", "D", "E"] {
        let n = nl
            .net_of(&format!("R1{l}"), "1")
            .unwrap_or_else(|| panic!("no R1{l}"));
        assert_eq!(n.name, format!("N_CH_{l}"), "R1{l}");
    }
}

/// QUEUE Q-134: a pin whose local net is named by one net label of its own (pin, wire, label – no other pin, no
/// port, power port or sheet entry) lists that label in `sole_labels`; a net with a second pin, a second label or a
/// power port does not.
#[test]
fn sole_labels_name_the_pins_local_nets() {
    let mut b = B::new();
    b.part("U1", 0.0, 0.0); // pin ends (0,0) and (300,0)
    b.part("R2", 0.0, 2000.0); // (0,2000), (300,2000)
    b.part("R3", 2000.0, 2000.0); // (2000,2000), (2300,2000)
                                  // U1-1: wire + label A only
    b.wire(&[(0.0, 0.0), (-300.0, 0.0)]);
    b.named(SchKind::NetLabel, -300.0, 0.0, "A");
    // U1-2: wire + label B + a power port on the same net – not alone
    b.wire(&[(300.0, 0.0), (600.0, 0.0)]);
    b.named(SchKind::NetLabel, 600.0, 0.0, "B");
    b.named(SchKind::PowerPort, 450.0, 0.0, "VCC");
    // R2-2 and R3-1 share a net with one label – two pins: not alone
    b.wire(&[(300.0, 2000.0), (2000.0, 2000.0)]);
    b.named(SchKind::NetLabel, 1000.0, 2000.0, "C");
    // R2-1: two labels on its net – not alone
    b.wire(&[(0.0, 2000.0), (-500.0, 2000.0)]);
    b.named(SchKind::NetLabel, -200.0, 2000.0, "D1");
    b.named(SchKind::NetLabel, -500.0, 2000.0, "D2");
    // R3-2: one label right on the pin end (no wire)
    b.named(SchKind::NetLabel, 2300.0, 2000.0, "E");
    let s = b.sheet("s.SchDoc");
    let nl = compile(
        &[SheetIn {
            doc: "s.SchDoc",
            sheet: &s,
        }],
        &opts(Scope::Flat),
    );
    let pin = |des_x: f64, des_y: f64, name: &str| -> SchId {
        // the pin object of the part placed at (x, y) with that name
        let comp = s
            .objects
            .iter()
            .find(|o| {
                o.kind == SchKind::Component && o.location == Point::mil(des_x + 150.0, des_y)
            })
            .unwrap()
            .id;
        s.objects
            .iter()
            .find(|o| o.kind == SchKind::Pin && o.owner == Some(comp) && o.text == name)
            .unwrap()
            .id
    };
    let label = |t: &str| {
        s.objects
            .iter()
            .find(|o| o.kind == SchKind::NetLabel && o.text == t)
            .unwrap()
            .id
    };
    let got = |p: SchId| nl.sole_labels.get(&("s.SchDoc".to_string(), p)).cloned();
    assert_eq!(got(pin(0.0, 0.0, "1")), Some((label("A"), "A".to_string())));
    assert_eq!(got(pin(0.0, 0.0, "2")), None, "power port on the net");
    assert_eq!(got(pin(0.0, 2000.0, "2")), None, "second pin on the net");
    assert_eq!(got(pin(2000.0, 2000.0, "1")), None, "second pin on the net");
    assert_eq!(got(pin(0.0, 2000.0, "1")), None, "two labels");
    assert_eq!(
        got(pin(2000.0, 2000.0, "2")),
        Some((label("E"), "E".to_string()))
    );
}

/// Q-390: several top sheets are said by the ERC, too, in the scopes the project names (measured there only).
#[test]
fn several_top_sheets_are_a_violation_of_the_erc() {
    let mk = |des: &str, doc: &str| {
        let mut b = B::new();
        b.part(des, 0.0, 0.0);
        b.sheet(doc)
    };
    let (a, b) = (mk("R1", "a.SchDoc"), mk("R2", "b.SchDoc"));
    let sheets = [("a.SchDoc", &a), ("b.SchDoc", &b)];
    let ins = sheets.map(|(doc, sheet)| SheetIn { doc, sheet });
    for (scope, times) in [
        (Scope::Hierarchical, 1),
        (Scope::StrictHierarchical, 1),
        (Scope::Automatic, 0),
        (Scope::Flat, 0),
        (Scope::Global, 0),
    ] {
        let nl = compile(&ins, &opts(scope));
        let said: Vec<_> = tr_conn::erc::check(&nl, &sheets)
            .into_iter()
            .filter(|v| v.kind == "Sheet symbols" && v.level == 1)
            .collect();
        assert_eq!(said.len(), times, "{scope:?} {said:?}");
        for v in said {
            assert!(v.text.contains("(a.SchDoc, b.SchDoc)"));
            assert!(nl.classes.warnings.contains(&v.text));
        }
    }
}

/// Q-390: two sheets, each with one pin on the power port VCC. The matrix reports every pair, and only the scopes with
/// project-wide power ports connect the two pins.
#[test]
fn power_ports_of_strict_hierarchical_scope_stay_on_their_sheet_in_the_erc() {
    let mk = |des: &str, doc: &str| {
        let mut b = B::new();
        b.part(des, 0.0, 0.0);
        b.named(SchKind::PowerPort, 0.0, 0.0, "VCC");
        b.sheet(doc)
    };
    let (a, b) = (mk("R1", "a.SchDoc"), mk("R2", "b.SchDoc"));
    let sheets = [("a.SchDoc", &a), ("b.SchDoc", &b)];
    let ins = sheets.map(|(doc, sheet)| SheetIn { doc, sheet });
    let matrix: String = (1..=17)
        .map(|k| format!("L{k}={}\n", "W".repeat(17)))
        .collect();
    for (mode, joined) in [(1, true), (2, true), (3, true), (4, false)] {
        let text = format!("[Design]\nHierarchyMode={mode}\n[ERC Connection Matrix]\n{matrix}");
        let nl = compile(&ins, &Options::from_prjpcb(&text));
        assert_eq!(nl.net_of("R1", "1") == nl.net_of("R2", "1"), joined);
        let v: Vec<String> = tr_conn::erc::connection_problems(&nl, &sheets, &text)
            .into_iter()
            .map(|v| v.text)
            .collect();
        let want: &[&str] = if joined { &["Pin R1-1, Pin R2-1"] } else { &[] };
        assert_eq!(v, want, "HierarchyMode={mode}");
    }
}
