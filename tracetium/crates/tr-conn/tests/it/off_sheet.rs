//! Off Sheet Connectors: what they join and what they do not, as measured on projects of one-pin parts. The expected
//! nets are the measured results, not the output of the compiler.
use tr_conn::{compile, erc, Netlist, Options, Scope, SheetIn};
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};

/// What sits on the pin of a part.
#[derive(Clone, Copy)]
pub(crate) enum On {
    Connector(&'static str),
    Port(&'static str),
    Label(&'static str),
    Power(&'static str),
}
use On::*;

#[derive(Default)]
pub(crate) struct Draw {
    pub(crate) objects: Vec<SchObject>,
}

impl Draw {
    pub(crate) fn add(&mut self, mut o: SchObject) -> SchId {
        let id = SchId(self.objects.len() as u32);
        o.id = id;
        self.objects.push(o);
        id
    }

    pub(crate) fn at(kind: SchKind, x: f64, y: f64) -> SchObject {
        let mut o = SchObject::new(SchId(0), kind);
        o.location = Point::mil(x, y);
        o
    }

    pub(crate) fn name(&mut self, x: f64, y: f64, what: On) {
        let (kind, text) = match what {
            Connector(t) | Power(t) => (SchKind::PowerPort, t),
            Port(t) => (SchKind::Port, t),
            Label(t) => (SchKind::NetLabel, t),
        };
        let mut o = Self::at(kind, x, y);
        match what {
            Port(_) => o.name = text.into(),
            Connector(_) => {
                o.text = text.into();
                o.props.set("IsCrossSheetConnector", "T");
            }
            _ => o.text = text.into(),
        }
        self.add(o);
    }

    /// A one-pin part in its own row, `names` on a wire from its pin (without `wire`: right on the pin).
    pub(crate) fn part(mut self, designator: &str, wire: bool, names: &[On]) -> Draw {
        let y = 1000.0 * self.objects.len() as f64;
        let c = self.add(Self::at(SchKind::Component, 0.0, y));
        let mut d = Self::at(SchKind::Designator, 0.0, y);
        d.owner = Some(c);
        d.text = designator.into();
        self.add(d);
        let mut p = Self::at(SchKind::Pin, 0.0, y);
        p.owner = Some(c);
        p.pin_length = mil(100.0);
        p.text = "1".into();
        self.add(p);
        let x = if wire {
            let mut w = Self::at(SchKind::Wire, 0.0, 0.0);
            w.points = vec![Point::mil(100.0, y), Point::mil(500.0, y)];
            self.add(w);
            500.0
        } else {
            100.0
        };
        for &n in names {
            self.name(x, y, n);
        }
        self
    }

    /// A sheet symbol that names `files`.
    fn symbol(mut self, name: &str, files: &str) -> Draw {
        let y = 1000.0 * self.objects.len() as f64;
        let mut s = Self::at(SchKind::SheetSymbol, 5000.0, y);
        s.corner = Some(Point::mil(6000.0, y - 500.0));
        s.props.set("UniqueID", name);
        let s = self.add(s);
        for (kind, text) in [(SchKind::SheetName, name), (SchKind::SheetFileName, files)] {
            let mut o = Self::at(kind, 5000.0, y);
            o.owner = Some(s);
            o.text = text.into();
            self.add(o);
        }
        self
    }
}

pub(crate) struct Project(pub(crate) Vec<(&'static str, Sheet)>);

impl Project {
    pub(crate) fn of(sheets: Vec<(&'static str, Draw)>) -> Project {
        Project(
            sheets
                .into_iter()
                .map(|(doc, d)| {
                    let sheet = Sheet {
                        file_name: doc.into(),
                        width: mil(11000.0),
                        height: mil(8500.0),
                        fonts: Vec::new(),
                        snap_grid: mil(100.0),
                        visible_grid: mil(100.0),
                        area_color: 0,
                        border: true,
                        objects: d.objects,
                        header: Props::default(),
                        raw_header: None,
                        additional: Vec::new(),
                    };
                    (doc, sheet)
                })
                .collect(),
        )
    }

    pub(crate) fn one(d: Draw) -> Project {
        Project::of(vec![("A.SchDoc", d)])
    }

    fn compile(&self, scope: Scope) -> Netlist {
        self.compile_with(&Options {
            scope,
            ..Options::default()
        })
    }

    pub(crate) fn compile_with(&self, opts: &Options) -> Netlist {
        let sheets: Vec<SheetIn> = self
            .0
            .iter()
            .map(|(doc, sheet)| SheetIn { doc, sheet })
            .collect();
        compile(&sheets, opts)
    }

    fn check(&self, nl: &Netlist, kind: &str) -> Vec<erc::Violation> {
        let sheets: Vec<(&str, &Sheet)> = self.0.iter().map(|(d, s)| (*d, s)).collect();
        erc::check_project(nl, &sheets, "")
            .into_iter()
            .filter(|v| v.kind == kind)
            .collect()
    }
}

/// The nets as `NAME: parts`, sorted.
pub(crate) fn nets(nl: &Netlist) -> Vec<String> {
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

const FLAT: [Scope; 3] = [Scope::Automatic, Scope::Flat, Scope::Global];
const ALL: [Scope; 4] = [
    Scope::Automatic,
    Scope::Flat,
    Scope::Global,
    Scope::Hierarchical,
];

fn two_on_one_sheet(a: On, b: On) -> Project {
    Project::one(
        Draw::default()
            .part("A1", true, &[a])
            .part("A2", true, &[b]),
    )
}

fn two_sheets(a: On, b: On) -> Project {
    Project::of(vec![
        ("A.SchDoc", Draw::default().part("A1", true, &[a])),
        ("B.SchDoc", Draw::default().part("B1", true, &[b])),
    ])
}

/// A top sheet whose symbols name `files` over sheets A and B.
fn under(files: &[&str], a: On, b: On) -> Project {
    let mut top = Draw::default();
    for (i, f) in files.iter().enumerate() {
        top = top.symbol(&format!("S{i}"), f);
    }
    let mut p = two_sheets(a, b);
    p.0.extend(Project::of(vec![("Top.SchDoc", top)]).0);
    p
}

#[test]
fn a_connector_joins_connectors_and_ports_of_its_sheet() {
    for scope in ALL {
        for other in [Connector("OS1"), Port("OS1")] {
            let nl = two_on_one_sheet(Connector("OS1"), other).compile(scope);
            assert_eq!(nets(&nl), ["OS1: A1 A2"], "{scope:?}");
        }
    }
}

#[test]
fn a_connector_never_joins_a_label_or_a_power_port_and_the_check_says_so() {
    for other in [Label("OS1"), Power("OS1")] {
        for scope in ALL {
            let p = two_on_one_sheet(Connector("OS1"), other);
            let nl = p.compile(scope);
            assert_eq!(nets(&nl), ["OS1: A1", "OS1: A2"], "{scope:?}");
            let v = p.check(&nl, "Duplicate nets");
            assert_eq!(v.len(), 1, "{v:?}");
            assert_eq!(v[0].places.len(), 2, "the connector and the other object");
            assert_ne!(v[0].places[0], v[0].places[1]);
            assert!(nl.classes.warnings.iter().any(|w| w.contains("OS1: 2")));
        }
        for scope in FLAT {
            let nl = two_sheets(Connector("OS1"), other).compile(scope);
            assert_eq!(nets(&nl), ["OS1: A1", "OS1: B1"], "{scope:?}");
        }
    }
}

#[test]
fn across_sheets_a_connector_joins_connectors_and_ports_outside_hierarchical_scope() {
    for scope in FLAT {
        for other in [Connector("OS1"), Port("OS1")] {
            let nl = two_sheets(Connector("OS1"), other).compile(scope);
            assert_eq!(nets(&nl), ["OS1: A1 B1"], "{scope:?}");
        }
    }
    let nl = two_sheets(Connector("OS1"), Connector("OS1")).compile(Scope::Hierarchical);
    assert_eq!(nl.nets.len(), 2, "{:?}", nets(&nl));
}

#[test]
fn upper_and_lower_case_is_one_connector_name() {
    let nl = two_on_one_sheet(Connector("os8"), Connector("OS8")).compile(Scope::Flat);
    assert_eq!(nets(&nl), ["OS8: A1 A2"]);
    let nl = two_sheets(Connector("os8"), Connector("OS8")).compile(Scope::Flat);
    assert_eq!(nets(&nl), ["OS8: A1 B1"]);
    // ports alone keep their own rule
    let nl = two_sheets(Port("os8"), Port("OS8")).compile_with(&Options {
        scope: Scope::Flat,
        port_names: true,
        ..Options::default()
    });
    assert_eq!(nets(&nl), ["OS8: B1", "os8: A1"]);
}

#[test]
fn a_connector_right_on_a_pin_connects_and_names_the_net() {
    let nl = Project::one(Draw::default().part("A1", false, &[Connector("OS6")]).part(
        "A2",
        true,
        &[Connector("OS6")],
    ))
    .compile(Scope::Automatic);
    assert_eq!(nets(&nl), ["OS6: A1 A2"]);
    assert!(nl.nets[0].named);
}

#[test]
fn a_net_label_on_the_wire_names_the_net_before_the_connector() {
    let p = Project::one(
        Draw::default()
            .part("A1", true, &[Connector("OS7"), Label("LBL7")])
            .part("A2", true, &[Connector("OS7")]),
    );
    let nl = p.compile(Scope::Flat);
    assert_eq!(nets(&nl), ["LBL7: A1 A2"]);
    let v = p.check(&nl, "Nets with multiple names");
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].text, "LBL7: LBL7, OS7");
    assert_eq!(v[0].places.len(), 3, "the label and both connectors");
}

#[test]
fn sheets_of_one_sheet_symbol_share_their_connectors_but_not_their_ports() {
    let both = ["A.SchDoc;B.SchDoc"];
    let run = |files: &[&str], a, b| under(files, a, b).compile(Scope::Hierarchical);
    for other in [Connector("OS1"), Port("OS1")] {
        for files in [&both[..], &[" a.schdoc ; B.SCHDOC;"]] {
            let nl = run(files, Connector("OS1"), other);
            assert_eq!(nets(&nl), ["OS1: A1 B1"]);
            assert_eq!(nl.unsupported.values().sum::<usize>(), 1, "said once");
        }
    }
    let nl = run(&both, Port("P1"), Port("P1"));
    assert_eq!(nl.nets.len(), 2, "{:?}", nets(&nl));
}

#[test]
fn sheets_of_two_sheet_symbols_share_nothing() {
    for other in [Connector("OS1"), Port("OS1")] {
        let nl =
            under(&["A.SchDoc", "B.SchDoc"], Connector("OS1"), other).compile(Scope::Hierarchical);
        assert_eq!(nl.nets.len(), 2, "{:?}", nets(&nl));
        assert_ne!(nl.nets[0].name, nl.nets[1].name, "a board would join them");
    }
}

#[test]
fn a_sheet_that_two_sheet_symbols_name_is_left_apart() {
    // not measured: nothing is joined and the netlist says that the symbols are not fully compiled
    for files in [
        ["A.SchDoc;B.SchDoc", "A.SchDoc;B.SchDoc"],
        ["A.SchDoc;B.SchDoc", "B.SchDoc"],
        ["A.SchDoc;Missing.SchDoc", "B.SchDoc"],
    ] {
        let nl = under(&files, Connector("OS1"), Connector("OS1")).compile(Scope::Hierarchical);
        assert_eq!(nl.nets.len(), 2, "{files:?} {:?}", nets(&nl));
        assert!(!nl.unsupported.is_empty());
    }
}

#[test]
fn a_connector_drives_no_net_and_one_without_a_name_joins_nothing() {
    let nl = two_on_one_sheet(Connector(""), Connector("")).compile(Scope::Flat);
    assert_eq!(nets(&nl), ["NetA1_1: A1", "NetA2_1: A2"]);

    let mut d =
        Draw::default()
            .part("A1", true, &[Connector("OS1")])
            .part("A2", true, &[Connector("OS1")]);
    for o in &mut d.objects {
        if o.kind == SchKind::Pin {
            o.electrical = Some(tr_model::sch::PinElectrical::Input);
        }
    }
    let p = Project::one(d);
    let nl = p.compile(Scope::Flat);
    assert_eq!(p.check(&nl, "Nets with no driving source").len(), 1);
}

#[test]
fn a_power_port_without_the_key_keeps_its_rules() {
    for scope in ALL {
        let nl = two_sheets(Power("VCC"), Power("VCC")).compile(scope);
        assert_eq!(nets(&nl), ["VCC: A1 B1"], "{scope:?}");
    }
    let nl = two_on_one_sheet(Power("VCC"), Label("VCC")).compile(Scope::Hierarchical);
    assert_eq!(nets(&nl), ["VCC: A1 A2"]);
}

#[test]
fn a_repeated_sheet_names_no_net_after_its_connector_or_port() {
    // not measured: a connector is treated like a port, so the nets of the two placements never share a name
    let run = |on: On| {
        let top = Draw::default()
            .symbol("S0", "A.SchDoc")
            .symbol("S1", "A.SchDoc");
        let a = Draw::default()
            .part("A1", true, &[on])
            .part("A2", true, &[on]);
        let p = Project::of(vec![("A.SchDoc", a), ("Top.SchDoc", top)]);
        nets(&p.compile(Scope::Hierarchical))
    };
    let automatic = ["NetA1_S0_1: A1_S0 A2_S0", "NetA1_S1_1: A1_S1 A2_S1"];
    assert_eq!(run(Connector("X")), automatic);
    assert_eq!(run(Port("X")), automatic);
    assert_eq!(run(Label("X")), ["X_S0: A1_S0 A2_S0", "X_S1: A1_S1 A2_S1"]);
}

#[test]
fn a_connector_joins_the_ports_of_two_other_sheets_of_its_symbol() {
    // follows from the measured pairs (connector + port joined); this case itself is not measured
    let run = |a: On| {
        let top = Draw::default().symbol("S0", "A.SchDoc;B.SchDoc;C.SchDoc");
        let one = |des: &str, on: On| Draw::default().part(des, true, &[on]);
        let p = Project::of(vec![
            ("A.SchDoc", one("A1", a)),
            ("B.SchDoc", one("B1", Port("X"))),
            ("C.SchDoc", one("C1", Port("X"))),
            ("Top.SchDoc", top),
        ]);
        nets(&p.compile(Scope::Hierarchical))
    };
    assert_eq!(run(Connector("X")), ["X: A1 B1 C1"]);
    assert_eq!(run(Connector("Y")).len(), 3, "the ports alone stay apart");
}
