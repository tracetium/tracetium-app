//! QUEUE Q-402: an active Generic No ERC marker (record 22, `IsActive=T`, `SuppressAll=T`) on the connection point of
//! a pin or on a wire of a net keeps the three pin checks – "Nets containing floating input pins", "Unconnected
//! objects in net", "Nets with no driving source" – from reporting that net. A marker that is not active, or one
//! that does not suppress all violations, changes nothing; neither does a marker beside the net. Synthetic sheet (CI).
use tr_conn::erc::{check, Violation};
use tr_conn::{compile, Netlist, Options, SheetIn};
use tr_model::sch::{PinElectrical, Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};

struct B {
    objs: Vec<SchObject>,
}
impl B {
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
    /// two-pin part with input pins: pin "1" ends at (x, y), pin "2" at (x + 300, y)
    fn inputs(&mut self, des: &str, x: f64, y: f64) {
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
            p.electrical = Some(PinElectrical::Input);
            self.add(p);
        }
    }
    fn wire(&mut self, pts: &[(f64, f64)]) {
        let mut w = Self::obj(SchKind::Wire, 0.0, 0.0);
        w.points = pts.iter().map(|(x, y)| Point::mil(*x, *y)).collect();
        self.add(w);
    }
    /// a No ERC marker with the two keys as given (`None` = key absent)
    fn no_erc(&mut self, x: f64, y: f64, active: Option<&str>, all: Option<&str>) {
        let mut o = Self::obj(SchKind::NoErc, x, y);
        if let Some(a) = active {
            o.props.set("IsActive", a);
        }
        if let Some(a) = all {
            o.props.set("SuppressAll", a);
        }
        self.add(o);
    }
    fn sheet(self) -> Sheet {
        Sheet {
            file_name: "n.SchDoc".into(),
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

fn run(b: B) -> (Netlist, Vec<Violation>) {
    let s = b.sheet();
    let nl = compile(
        &[SheetIn {
            doc: "n.SchDoc",
            sheet: &s,
        }],
        &Options::default(),
    );
    let v = check(&nl, &[("n.SchDoc", &s)]);
    (nl, v)
}

/// the texts of the findings of `kind`
fn of(v: &[Violation], kind: &str) -> Vec<String> {
    let mut t: Vec<String> = v
        .iter()
        .filter(|x| x.kind == kind)
        .map(|x| x.text.clone())
        .collect();
    t.sort();
    t
}

const FLOATING: &str = "Nets containing floating input pins";
const UNCONNECTED: &str = "Unconnected objects in net";
const NO_DRIVER: &str = "Nets with no driving source";

#[test]
fn a_marker_on_the_end_of_a_lone_input_pin_silences_that_pin_only() {
    let mut b = B { objs: Vec::new() };
    b.inputs("U1", 0.0, 0.0); // U1-1 ends at (0, 0), U1-2 at (300, 0)
    b.no_erc(0.0, 0.0, Some("T"), Some("T"));
    let (nl, v) = run(b);
    // U1-2 has no marker: still all three findings; U1-1 none
    assert_eq!(of(&v, FLOATING), ["NetU1_2: pin U1-2"], "{v:?}");
    assert_eq!(of(&v, UNCONNECTED), ["NetU1_2: pin U1-2"], "{v:?}");
    assert_eq!(of(&v, NO_DRIVER), ["NetU1_2"], "{v:?}");
    let flag = |name: &str| nl.nets.iter().find(|n| n.name == name).map(|n| n.no_erc);
    assert_eq!(
        (flag("NetU1_1"), flag("NetU1_2")),
        (Some(true), Some(false))
    );
}

#[test]
fn a_marker_on_a_wire_silences_no_driving_source_of_that_net_only() {
    let mut b = B { objs: Vec::new() };
    b.inputs("U1", 0.0, 0.0);
    b.inputs("U2", 1000.0, 0.0); // U2-1 ends at (1000, 0)
    b.wire(&[(300.0, 0.0), (1000.0, 0.0)]); // U1-2 – U2-1: two inputs, no driver
    b.no_erc(600.0, 0.0, Some("T"), Some("T")); // in the middle of the wire, not on a vertex
    b.inputs("U3", 0.0, 1000.0);
    b.inputs("U4", 1000.0, 1000.0);
    b.wire(&[(300.0, 1000.0), (1000.0, 1000.0)]); // the same net without a marker
    b.no_erc(600.0, 900.0, Some("T"), Some("T")); // beside it: marks nothing
    let (nl, v) = run(b);
    assert_eq!(nl.nets.iter().filter(|n| n.no_erc).count(), 1, "{nl:?}");
    let d = of(&v, NO_DRIVER);
    assert!(!d.contains(&"NetU1_2".to_string()), "{d:?}");
    assert!(d.contains(&"NetU3_2".to_string()), "{d:?}");
    // the marker joined nothing: U1-2 and U2-1 are one net of two pins, the lone pins are still lone
    let net = nl.nets.iter().find(|n| n.no_erc).unwrap();
    assert_eq!(net.pins.len(), 2, "{net:?}");
    assert_eq!(of(&v, FLOATING).len(), 4, "U1-1, U2-2, U3-1, U4-2: {v:?}");
}

#[test]
fn an_inactive_or_specific_marker_silences_nothing() {
    for (active, all) in [
        (None, Some("T")),
        (Some("F"), Some("T")),
        (Some("T"), None),
        (Some("T"), Some("F")),
        (None, None),
    ] {
        let mut b = B { objs: Vec::new() };
        b.inputs("U1", 0.0, 0.0);
        b.no_erc(0.0, 0.0, active, all);
        let (nl, v) = run(b);
        assert!(nl.nets.iter().all(|n| !n.no_erc), "{active:?} {all:?}");
        assert_eq!(of(&v, FLOATING).len(), 2, "{active:?} {all:?}: {v:?}");
        assert_eq!(of(&v, UNCONNECTED).len(), 2, "{active:?} {all:?}: {v:?}");
    }
}
