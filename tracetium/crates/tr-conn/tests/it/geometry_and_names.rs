//! Connectivity follows the geometry for diagonal wires too, a No ERC marker never joins the wires it sits on, net
//! names that end in a backslash (negation marks) work on power ports as on net labels, a power port names the net
//! it sits on also when the rest of the net is reached through a bus, and channel letters stay letters past Z.
use tr_conn::{channel_designator, compile, Netlist, Options, Scope, SheetIn};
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
    /// two-pin part: pin "1" ends at (x, y), pin "2" at (x + 300, y)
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
    fn line(&mut self, kind: SchKind, pts: &[(f64, f64)]) {
        let mut w = Self::obj(kind, 0.0, 0.0);
        w.points = pts.iter().map(|(x, y)| Point::mil(*x, *y)).collect();
        self.add(w);
    }
    fn wire(&mut self, pts: &[(f64, f64)]) {
        self.line(SchKind::Wire, pts);
    }
    fn text(&mut self, kind: SchKind, x: f64, y: f64, text: &str) {
        let mut o = Self::obj(kind, x, y);
        o.text = text.into();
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

fn run(sheets: &[(&str, &Sheet)], scope: Scope) -> Netlist {
    let ins: Vec<SheetIn> = sheets
        .iter()
        .map(|(doc, sheet)| SheetIn { doc, sheet })
        .collect();
    compile(
        &ins,
        &Options {
            scope,
            ..Options::default()
        },
    )
}

fn same(nl: &Netlist, a: (&str, &str), b: (&str, &str)) -> bool {
    let (x, y) = (nl.net_of(a.0, a.1), nl.net_of(b.0, b.1));
    x.is_some() && x.map(|n| &n.name) == y.map(|n| &n.name)
}

#[test]
fn a_diagonal_wire_connects_by_geometry() {
    let mut b = B::new();
    b.part("R1", 0.0, 0.0); // R1.2 ends at (300, 0)
    b.part("R2", 900.0, 600.0); // R2.1 ends at (900, 600)
    b.part("R3", 300.0, 900.0); // R3.2 ends at (600, 900)
    b.part("R4", 400.0, 1200.0); // R4.2 ends at (700, 1200)
    b.part("R5", 1500.0, 0.0); // R5.1 ends at (1500, 0)
    b.wire(&[(300.0, 0.0), (900.0, 600.0)]); // 45° diagonal R1.2 – R2.1
    b.wire(&[(600.0, 300.0), (600.0, 900.0)]); // ends exactly on the diagonal's middle: a T joint
    b.wire(&[(700.0, 1200.0), (700.0, 401.0)]); // ends 1 mil beside the diagonal: not connected
    b.wire(&[(1500.0, 0.0), (1000.0, 500.0)]); // crosses nothing; a label on its middle names it
    b.text(SchKind::NetLabel, 1250.0, 250.0, "DIAG");
    // a shallow diagonal (slope 1 / 3): a wire ending on a point of it that lies on the grid joins it
    b.part("R6", 0.0, 2000.0); // R6.2 at (300, 2000)
    b.part("R7", 1200.0, 2300.0); // R7.1 at (1200, 2300)
    b.part("R8", 300.0, 2600.0); // R8.2 at (600, 2600)
    b.wire(&[(300.0, 2000.0), (1200.0, 2300.0)]);
    b.wire(&[(600.0, 2100.0), (600.0, 2600.0)]);
    let s = b.sheet("d.SchDoc");
    let nl = run(&[("d.SchDoc", &s)], Scope::Flat);
    assert!(same(&nl, ("R1", "2"), ("R2", "1")), "the diagonal itself");
    assert!(
        same(&nl, ("R1", "2"), ("R3", "2")),
        "a wire ending on the diagonal's middle joins it"
    );
    assert!(
        !same(&nl, ("R1", "2"), ("R4", "2")),
        "a wire ending 1 mil beside the diagonal does not join it"
    );
    assert_eq!(
        nl.net_of("R5", "1").map(|n| n.name.as_str()),
        Some("DIAG"),
        "a label on a diagonal wire names its net"
    );
    assert!(same(&nl, ("R6", "2"), ("R7", "1")), "shallow diagonal");
    assert!(
        same(&nl, ("R6", "2"), ("R8", "2")),
        "a wire ending on a shallow diagonal joins it"
    );
}

#[test]
fn a_no_erc_marker_on_crossing_wires_does_not_connect_them() {
    let mut b = B::new();
    b.part("R1", 0.0, 0.0); // R1.2 at (300, 0)
    b.part("R2", 1000.0, 0.0); // R2.1 at (1000, 0)
    b.part("R3", 500.0, 500.0); // R3.2 at (800, 500)
    b.part("R4", 500.0, -500.0); // R4.2 at (800, -500)
    b.wire(&[(300.0, 0.0), (1000.0, 0.0)]);
    b.wire(&[(800.0, 500.0), (800.0, -500.0)]); // crosses the first wire at (800, 0)
    b.add(B::obj(SchKind::NoErc, 800.0, 0.0)); // marker right on the crossing
                                               // a diagonal pair crossing under a marker too
    b.part("R5", 0.0, 1000.0); // R5.2 at (300, 1000)
    b.part("R6", 800.0, 1500.0); // R6.1 at (800, 1500)
    b.part("R7", 0.0, 1500.0); // R7.2 at (300, 1500)
    b.part("R8", 800.0, 1000.0); // R8.1 at (800, 1000)
    b.wire(&[(300.0, 1000.0), (800.0, 1500.0)]);
    b.wire(&[(300.0, 1500.0), (800.0, 1000.0)]); // crossing at (550, 1250)
    b.add(B::obj(SchKind::NoErc, 550.0, 1250.0));
    let s = b.sheet("n.SchDoc");
    let nl = run(&[("n.SchDoc", &s)], Scope::Flat);
    assert!(same(&nl, ("R1", "2"), ("R2", "1")));
    assert!(same(&nl, ("R3", "2"), ("R4", "2")));
    assert!(
        !same(&nl, ("R1", "2"), ("R3", "2")),
        "a No ERC marker on a crossing joins nothing"
    );
    assert!(same(&nl, ("R5", "2"), ("R6", "1")));
    assert!(same(&nl, ("R7", "2"), ("R8", "1")));
    assert!(
        !same(&nl, ("R5", "2"), ("R7", "2")),
        "a No ERC marker on a diagonal crossing joins nothing"
    );
}

#[test]
fn names_ending_in_a_backslash_work_on_power_ports() {
    // sheet a: R1.1 on power port "R\S\T\" (each letter negated), R1.2 on power port "RESET\" (trailing mark)
    // sheet b: R2.1 on power port "R\S\T\", R2.2 on a net label "RESET\"; R3.1 on power port "RST", R3.2 on "RESET"
    let mut a = B::new();
    a.part("R1", 0.0, 0.0);
    a.text(SchKind::PowerPort, 0.0, 0.0, "R\\S\\T\\");
    a.text(SchKind::PowerPort, 300.0, 0.0, "RESET\\");
    let a = a.sheet("a.SchDoc");
    let mut b = B::new();
    b.part("R2", 0.0, 0.0);
    b.text(SchKind::PowerPort, 0.0, 0.0, "R\\S\\T\\");
    b.text(SchKind::NetLabel, 300.0, 0.0, "RESET\\");
    b.part("R3", 0.0, 1000.0);
    b.text(SchKind::PowerPort, 0.0, 1000.0, "RST");
    b.text(SchKind::PowerPort, 300.0, 1000.0, "RESET");
    b.part("R4", 0.0, 2000.0);
    b.text(SchKind::PowerPort, 300.0, 2000.0, "RESET\\");
    let b = b.sheet("b.SchDoc");
    for scope in [Scope::Flat, Scope::Global, Scope::Hierarchical] {
        let nl = run(&[("a.SchDoc", &a), ("b.SchDoc", &b)], scope);
        let name = |d: &str, p: &str| nl.net_of(d, p).map(|n| n.name.clone());
        assert!(
            same(&nl, ("R1", "1"), ("R2", "1")),
            "{scope:?}: power ports R\\S\\T\\ on two sheets are one net"
        );
        assert_eq!(
            name("R1", "1").as_deref(),
            Some("R\\S\\T\\"),
            "{scope:?}: the net keeps the name with its negation marks"
        );
        assert!(
            !same(&nl, ("R1", "1"), ("R3", "1")),
            "{scope:?}: R\\S\\T\\ is not the plain RST"
        );
        assert!(
            same(&nl, ("R1", "2"), ("R4", "2")),
            "{scope:?}: power ports RESET\\ on two sheets are one net"
        );
        assert_eq!(name("R1", "2").as_deref(), Some("RESET\\"), "{scope:?}");
        assert!(
            same(&nl, ("R1", "2"), ("R2", "2")),
            "{scope:?}: a net label RESET\\ next to the power port RESET\\ of its sheet joins it"
        );
        assert!(
            !same(&nl, ("R1", "2"), ("R3", "2")),
            "{scope:?}: RESET\\ is not the plain RESET"
        );
    }
}

#[test]
fn a_power_port_or_a_label_names_a_net_reached_through_a_bus() {
    // one sheet: R1.1 and R2.1 sit on wires labelled D0 and D1 that run into a bus D[0..1] through bus entries;
    // across the bus, wires labelled D0 / D1 go to R3.1 / R4.1, and R3.1 also carries the power port VDATA
    let mut b = B::new();
    b.line(SchKind::Bus, &[(1000.0, -500.0), (1000.0, 1500.0)]);
    b.text(SchKind::NetLabel, 1000.0, 1200.0, "D[0..1]");
    for (i, y) in [(0, 0.0), (1, 500.0)] {
        // left side
        b.part(&format!("R{}", i + 1), 0.0, y); // pin 2 at (300, y) – the pin 1 end is the net end
        b.wire(&[(300.0, y), (900.0, y)]);
        b.line(SchKind::BusEntry, &[(900.0, y), (1000.0, y - 100.0)]);
        b.text(SchKind::NetLabel, 600.0, y, &format!("D{i}"));
        // right side
        b.part(&format!("R{}", i + 3), 1800.0, y); // pin 1 at (1800, y)
        b.wire(&[(1100.0, y), (1800.0, y)]);
        b.line(SchKind::BusEntry, &[(1000.0, y - 100.0), (1100.0, y)]);
        b.text(SchKind::NetLabel, 1400.0, y, &format!("D{i}"));
    }
    b.text(SchKind::PowerPort, 1800.0, 0.0, "VDATA");
    let s = b.sheet("bus.SchDoc");
    let cases = [Scope::Flat, Scope::Global, Scope::Hierarchical]
        .into_iter()
        .flat_map(|scope| [(scope, false, "D0"), (scope, true, "VDATA")]);
    for (scope, power_names_first, want) in cases {
        let sheet = SheetIn {
            doc: "bus.SchDoc",
            sheet: &s,
        };
        let opts = Options {
            scope,
            power_names_first,
            ..Options::default()
        };
        let nl = compile(&[sheet], &opts);
        let name = |d: &str, p: &str| nl.net_of(d, p).map(|n| n.name.clone());
        assert!(
            same(&nl, ("R1", "2"), ("R3", "1")),
            "{scope:?}: D0 across the bus is one net"
        );
        assert_eq!(
            name("R1", "2").as_deref(),
            Some(want),
            "{scope:?}: Power Port Names Take Priority {power_names_first}, also on the far side of the bus"
        );
        assert_eq!(
            name("R2", "2").as_deref(),
            Some("D1"),
            "{scope:?}: the other bus member keeps its label name"
        );
        assert!(same(&nl, ("R2", "2"), ("R4", "1")), "{scope:?}");
        assert!(!same(&nl, ("R1", "2"), ("R2", "2")), "{scope:?}");
    }
}

#[test]
fn channel_letters_stay_alphabetic_past_z() {
    let f = "$Component$ChannelAlpha";
    let cases = [
        (0, "R1A"),
        (25, "R1Z"),
        (26, "R1AA"),
        (27, "R1AB"),
        (51, "R1AZ"),
        (52, "R1BA"),
        (701, "R1ZZ"),
        (702, "R1AAA"),
    ];
    for (idx, want) in cases {
        assert_eq!(channel_designator(f, "R1", "Ch", idx), want, "index {idx}");
    }
    // every index up to 2000: letters only, distinct, and the index shows in $ChannelIndex unchanged
    let mut seen = std::collections::HashSet::new();
    for idx in 0..2000usize {
        let s = channel_designator("$ChannelAlpha", "R1", "Ch", idx);
        assert!(s.chars().all(|c| c.is_ascii_uppercase()), "{idx}: {s}");
        assert!(seen.insert(s.clone()), "{idx}: {s} repeats");
        assert_eq!(
            channel_designator("$Component_$ChannelIndex", "U3", "Ch", idx),
            format!("U3_{}", idx + 1)
        );
    }
}
