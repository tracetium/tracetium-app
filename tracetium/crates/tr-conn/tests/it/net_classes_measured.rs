//! Net classes from the schematic as the reference tool gives them to the board (QUEUE Q-487): one sheet, one option of
//! the project at a time, the class records of the board after the transfer. The order of the members is not compared.
use crate::classes::{run, B, PRJ};
use std::collections::BTreeMap;
use tr_conn::Netlist;
use tr_model::sch::{SchId, SchKind, Sheet};
use tr_model::units::{mil, Point};

type Classes = BTreeMap<String, Vec<String>>;

/// The project with the named options on, every other class option off.
fn project(on: &[&str]) -> String {
    let mut s = format!(
        "{PRJ}[Document1]\r\nDocumentPath=S.SchDoc\r\nClassGenCCAutoEnabled=0\r\n[PrjClassGen]\r\n"
    );
    for key in [
        "CompClassManualEnabled",
        "NetClassAutoBusEnabled",
        "NetClassAutoCompEnabled",
        "NetClassAutoNamedHarnessEnabled",
        "NetClassManualEnabled",
        "NetClassSeparateForBusSections",
    ] {
        s += &format!("{key}={}\r\n", u8::from(on.contains(&key)));
    }
    s
}

const BUS: &str = "NetClassAutoBusEnabled";
const SECTIONS: &str = "NetClassSeparateForBusSections";
const HARNESS: &str = "NetClassAutoNamedHarnessEnabled";
const DIRECTIVES: &str = "NetClassManualEnabled";
const COMPONENTS: &str = "NetClassAutoCompEnabled";

/// A sheet built row by row.
#[derive(Default)]
struct S {
    b: B,
    second: Vec<tr_model::sch::SchObject>,
    row: i32,
    parts: i32,
}

impl S {
    fn y(&self) -> f64 {
        f64::from(self.row) * 1000.0
    }
    /// A part whose pin 1 is not connected and whose pin 2 is on a wire with the net label `net`.
    fn net(&mut self, net: &str) -> (f64, f64) {
        self.row += 1;
        self.parts += 1;
        let y = self.y();
        self.b.part(&format!("R{}", self.parts), (0.0, y));
        self.b.line(SchKind::Wire, &[(300.0, y), (1000.0, y)]);
        self.b.label(500.0, y, net);
        (1000.0, y)
    }
    /// A piece of bus with these labels.
    fn bus(&mut self, labels: &[&str]) -> (f64, f64) {
        self.row += 1;
        let y = self.y();
        self.b.line(SchKind::Bus, &[(5000.0, y), (7000.0, y)]);
        for (i, l) in labels.iter().enumerate() {
            self.b.label(5200.0 + 500.0 * i as f64, y, l);
        }
        (6900.0, y)
    }
    /// A harness connector whose entries are on nets of these names; `label` = the net label of its harness line.
    fn harness(&mut self, label: Option<&str>, nets: &[&str]) -> (f64, f64) {
        self.row += 1;
        let top = self.y();
        let owner = SchId(self.second.len() as u32);
        let mut c = B::obj(SchKind::Other(215), 9000.0, top);
        for (k, v) in [
            ("XSize", 80),
            ("YSize", 50),
            ("PrimaryConnectionPosition", 10),
            ("HarnessConnectorSide", 1),
        ] {
            c.props.set(k, v.to_string());
        }
        self.second.push(c);
        for (i, net) in nets.iter().enumerate() {
            let mut e = B::obj(SchKind::Other(216), 0.0, 0.0);
            e.name = format!("ENTRY{i}");
            e.owner = Some(owner);
            e.props.set("DistanceFromTop", (i + 1).to_string());
            self.second.push(e);
            let y = top - 100.0 * (i + 1) as f64;
            self.b.line(SchKind::Wire, &[(8000.0, y), (9000.0, y)]);
            self.b.label(8200.0, y, net);
        }
        let y = top - 100.0;
        let mut l = B::obj(SchKind::Other(218), 0.0, 0.0);
        l.points = vec![Point::mil(9800.0, y), Point::mil(10800.0, y)];
        self.second.push(l);
        if let Some(label) = label {
            self.b.label(10000.0, y, label);
        }
        (10500.0, y)
    }
    fn class_name(&mut self, (x, y): (f64, f64), class: &str) {
        self.b.directive(x, y, &[("ClassName", class)]);
    }
    fn sheet(mut self) -> Sheet {
        for (i, o) in self.second.iter_mut().enumerate() {
            o.id = SchId(i as u32);
        }
        let mut sh = self.b.sheet("S.SchDoc");
        sh.additional = self.second;
        sh.height = mil(100_000.0);
        sh
    }
}

fn nets(s: &mut S, names: &str) {
    for n in names.split(' ') {
        s.net(n);
    }
}

/// The first measured sheet.
fn first() -> Sheet {
    let mut s = S::default();
    nets(
        &mut s,
        "A0 A1 A2 A3 E0 E1 E2 E3 U0 U1 G0 G1 M0 B0 B1 B2 X7 X8 X8 X9",
    );
    nets(&mut s, "HN1 HN2 HU1 HU2 HD1 HD2 HM1 HM2 HS1");
    for l in ["A[0..3]", "A[0..1]", "E[3..0]", "G[0..3]", "M[0..0]"] {
        s.bus(&[l]);
    }
    s.bus(&["X[7..8]"]);
    s.bus(&["X[8..9]"]);
    s.bus(&[]);
    let at = s.bus(&["B[0..2]"]);
    s.class_name(at, "MBUS");
    s.harness(Some("HNAME"), &["HN1", "HN2"]);
    s.harness(Some("HNAME2"), &["HM1", "HM2"]);
    s.harness(Some("HSINGLE"), &["HS1"]);
    s.harness(None, &["HU1", "HU2"]);
    let at = s.harness(Some("HDIR"), &["HD1", "HD2"]);
    s.class_name(at, "MHAR");
    for n in ["S0", "S1"] {
        let at = s.net(n);
        s.class_name(at, "MWIRE");
    }
    s.sheet()
}

/// The second measured sheet: sections of one base name.
fn second() -> Sheet {
    let mut s = S::default();
    nets(&mut s, "Q1 Q2 Q3 Q4 V0 V1 W0 W1 W2 W3 X0 X1 X4 X5");
    nets(&mut s, "Y0 Y3 Z0 Z3 Z4 Z7");
    for l in [
        "X[0..1]", "X[4..5]", "Q[1..2]", "Q[3..4]", "Y[0..3]", "Y[3..0]", "Z[3..0]", "Z[4..7]",
        "V[0..1]", "V[0..1]",
    ] {
        s.bus(&[l]);
    }
    s.bus(&["W[0..3]", "W[0..1]"]);
    s.sheet()
}

fn classes(nl: &Netlist) -> Classes {
    let all = nl.classes.net_classes.iter();
    all.map(|c| (c.name.clone(), c.members.clone())).collect()
}

fn compiled(sheet: &Sheet, on: &[&str]) -> Netlist {
    run(&[("S.SchDoc", sheet)], &project(on))
}

/// `NAME: A B; NAME: C`, the members sorted.
fn want(text: &str) -> Classes {
    let class = |c: &str| {
        let (name, members) = c.split_once(':').unwrap();
        let mut m: Vec<String> = members.split_whitespace().map(String::from).collect();
        m.sort();
        (name.trim().to_string(), m)
    };
    text.split(';').map(class).collect()
}

const FIRST_BUSES: &str =
    "X[7..9]: X7 X8 X9; M[0..0]: M0; G[0..3]: G0 G1 G2 G3; E[3..0]: E0 E1 E2 E3; \
                           B[0..2]: B0 B1 B2; A[0..3]: A0 A1 A2 A3";
const FIRST_SECTIONS: &str = "X[7..8]: X7 X8 X9; X[8..9]: X7 X8 X9; M[0..0]: M0; G[0..3]: G0 G1 G2 G3; \
                              E[3..0]: E0 E1 E2 E3; B[0..2]: B0 B1 B2; A[0..3]: A0 A1 A2 A3; A[0..1]: A0 A1";
const FIRST_HARNESSES: &str = "HSINGLE: HS1; HNAME: HN1 HN2; HNAME2: HM1 HM2; HDIR: HD1 HD2";
const FIRST_DIRECTIVES: &str = "MWIRE: S0 S1; MHAR: HD1 HD2; MBUS: B0 B1 B2";

#[test]
fn measured_no_option_gives_no_class() {
    let nl = compiled(&first(), &[]);
    assert!(nl.classes.net_classes.is_empty());
    // the sections are nothing without the buses
    assert!(classes(&compiled(&first(), &[SECTIONS])).is_empty());
}

#[test]
fn measured_classes_of_buses() {
    assert_eq!(classes(&compiled(&first(), &[BUS])), want(FIRST_BUSES));
    let second = classes(&compiled(&second(), &[BUS]));
    let all = "Z[0..7]: Z0 Z1 Z2 Z3 Z4 Z5 Z6 Z7; Y[0..3]: Y0 Y1 Y2 Y3; X[0..5]: X0 X1 X4 X5; \
               W[0..1]: W0 W1; V[0..1]: V0 V1; Q[1..4]: Q1 Q2 Q3 Q4";
    assert_eq!(second, want(all));
}

#[test]
fn measured_separate_classes_of_bus_sections() {
    let on = [BUS, SECTIONS];
    assert_eq!(classes(&compiled(&first(), &on)), want(FIRST_SECTIONS));
    let z = "Z0 Z1 Z2 Z3 Z4 Z5 Z6 Z7";
    let all = format!(
        "Z[4..7]: {z}; Z[3..0]: {z}; Y[3..0]: Y0 Y1 Y2 Y3; Y[0..3]: Y0 Y1 Y2 Y3; X[4..5]: X0 X1 X4 X5; \
         X[0..1]: X0 X1 X4 X5; W[0..1]: W0 W1; V[0..1]: V0 V1; Q[3..4]: Q1 Q2 Q3 Q4; Q[1..2]: Q1 Q2 Q3 Q4"
    );
    assert_eq!(classes(&compiled(&second(), &on)), want(&all));
}

#[test]
fn measured_classes_of_named_harnesses() {
    let nl = compiled(&first(), &[HARNESS]);
    assert_eq!(classes(&nl), want(FIRST_HARNESSES));
}

#[test]
fn measured_classes_of_directives() {
    let nl = compiled(&first(), &[DIRECTIVES]);
    assert_eq!(classes(&nl), want(FIRST_DIRECTIVES));
    assert!(nl.classes.warnings.is_empty(), "{:?}", nl.classes.warnings);
}

/// Pin 1 of every part is not connected: its net is in the class and not on the board.
#[test]
fn measured_classes_of_components() {
    let nl = compiled(&first(), &[COMPONENTS]);
    let got = classes(&nl);
    assert_eq!(got.len(), nl.components.len());
    assert_eq!(got["R1_Nets"], ["A0", "NetR1_1"]);
    assert_eq!(got["R31_Nets"], ["NetR31_1", "S1"]);
    assert!(nl.components.iter().all(|c| c.pins[0].1.is_none()));
}

#[test]
fn measured_all_options_give_the_sum() {
    let all = [BUS, SECTIONS, HARNESS, DIRECTIVES, COMPONENTS];
    let mut sum = classes(&compiled(&first(), &[COMPONENTS]));
    sum.extend(want(FIRST_SECTIONS));
    sum.extend(want(FIRST_HARNESSES));
    sum.extend(want(FIRST_DIRECTIVES));
    assert_eq!(classes(&compiled(&first(), &all)), sum);
}

/// Update the board; every row is done and nothing is left to do. Returns the rows (action, object).
fn transfer(nl: &Netlist, b: &mut tr_model::BoardBuilder) -> Vec<String> {
    use tr_conn::sync::{diff, execute, Placement, SyncOptions};
    let mut l = diff(nl, b.board(), &SyncOptions::default());
    execute(
        &mut l,
        nl,
        b,
        &crate::directive_rules::Lib,
        &Placement::default(),
    );
    for c in &l.changes {
        assert_eq!(c.done, Some(Ok(())), "{:?}", c.kind);
    }
    let left = diff(nl, b.board(), &SyncOptions::default());
    assert!(left.changes.is_empty(), "{:?}", left.changes);
    let row = |c: &tr_conn::sync::Change| format!("{} {}", c.kind.action(), c.kind.object());
    l.changes.iter().map(row).collect()
}

/// After the transfer nothing is left to do, the members without a net on the board included; a bus member that loses
/// its last part stays in the class by its name.
#[test]
fn the_classes_reach_the_board_and_are_no_difference_afterwards() {
    let on_board = |b: &tr_model::BoardBuilder| -> Classes {
        let b = b.board();
        let class = |c: &tr_model::NetClass| {
            let nets = c.nets.iter().map(|n| b.net(*n).unwrap().name.clone());
            let mut m: Vec<String> = nets.chain(c.absent.iter().cloned()).collect();
            m.sort();
            (c.name.clone(), m)
        };
        b.net_classes().iter().map(class).collect()
    };
    let all = [BUS, SECTIONS, HARNESS, DIRECTIVES, COMPONENTS];
    let mut nl = compiled(&first(), &all);
    for c in &mut nl.components {
        c.footprint = "R0603".into();
    }
    let mut b = tr_model::Board::builder(2, mil(63.0));
    transfer(&nl, &mut b);
    assert_eq!(on_board(&b), classes(&nl));
    let g = |b: &tr_model::BoardBuilder| {
        let mut all = b.board().net_classes().iter();
        all.find(|c| c.name == "G[0..3]").unwrap().clone()
    };
    assert_eq!(g(&b).absent, ["G2", "G3"]);

    // the part on G1 goes: the net leaves the board, not the class
    let g1 = nl.components.iter().position(|c| {
        let mut pins = c.pins.iter();
        pins.any(|p| p.1.as_deref() == Some("G1"))
    });
    let gone = nl.components.remove(g1.unwrap());
    let class = format!("{}_Nets", gone.designator);
    nl.classes.net_classes.retain(|c| c.name != class);
    transfer(&nl, &mut b);
    assert!(b.board().net_by_name("G1").is_none());
    let now = g(&b);
    assert_eq!((now.nets.len(), now.absent.len()), (1, 3));
}

/// Not measured, so nothing new is done: with a second sheet a bus is a class of its nets that exist and a harness gives
/// none.
#[test]
fn a_design_of_two_sheets_keeps_the_classes_it_had() {
    let (first, other) = (first(), S::default().sheet());
    let sheets = [("S.SchDoc", &first), ("T.SchDoc", &other)];
    let nl = run(&sheets, &project(&[BUS, HARNESS]));
    let got = classes(&nl);
    assert_eq!(got["G[0..3]"], ["G0", "G1"]);
    assert_eq!(got["X[7..8]"], ["X7", "X8"]);
    assert!(!got.contains_key("HNAME"));
    let said = |w: &&String| w.contains("Harness HNAME on S.SchDoc");
    assert_eq!(nl.classes.warnings.iter().filter(said).count(), 1);
}

/// A member without a net that the design no longer lists leaves the class, also when the same transfer brings a net of
/// that name. A design whose class lists hold only the nets that exist says nothing about such a member.
#[test]
fn a_member_without_a_net_leaves_the_class_with_its_label() {
    let sheet = |label: &str, extra: &str| {
        let mut s = S::default();
        nets(&mut s, "G0 G1");
        nets(&mut s, extra);
        s.bus(&[label]);
        let mut nl = compiled(&s.sheet(), &[BUS]);
        for c in &mut nl.components {
            c.footprint = "R0603".into();
        }
        // the class keeps its name: a label is not renamed on the board
        nl.classes.net_classes[0].name = "G".into();
        nl
    };
    let class = |b: &tr_model::BoardBuilder| {
        let c = b.board().net_classes().iter().next().unwrap();
        (c.nets.len(), c.absent.clone())
    };
    let mut b = tr_model::Board::builder(2, mil(63.0));
    transfer(&sheet("G[0..4]", ""), &mut b);
    assert_eq!(class(&b), (2, ["G2", "G3", "G4"].map(String::from).into()));

    let mut several = sheet("G[0..1]", "");
    several.classes.lists_absent = false;
    assert_eq!(transfer(&several, &mut b), [""; 0]);

    let rows = transfer(&sheet("G[0..2]", "G3"), &mut b);
    for row in ["Remove G3 from G", "Remove G4 from G"] {
        assert_eq!(rows.iter().filter(|r| *r == row).count(), 1, "{rows:?}");
    }
    assert_eq!(class(&b), (2, vec!["G2".to_string()]));
    assert!(b.board().net_by_name("G3").is_some());
}

fn said(nl: &Netlist, what: &str) -> usize {
    let all = nl.classes.warnings.iter();
    all.filter(|w| w.contains(what)).count()
}

#[test]
fn a_pair_directive_on_a_harness_says_only_what_is_not_transferred() {
    let mut s = S::default();
    nets(&mut s, "H1 H2");
    let (x, y) = s.harness(None, &["H1", "H2"]);
    let params = [("ClassName", "CH"), ("DifferentialPair", "True")];
    s.b.directive(x, y, &params);
    let nl = compiled(&s.sheet(), &[DIRECTIVES]);
    assert_eq!(classes(&nl), want("CH: H1 H2"));
    assert_eq!(said(&nl, "touches no net"), 0);
    assert_eq!(said(&nl, "its differential pair is not transferred"), 1);
}

/// Not measured which class the rule is for, so it stays out and the message names the class that holds the nets.
#[test]
fn a_rule_on_a_section_of_a_merged_bus_names_the_class_of_the_bus() {
    let mut s = S::default();
    nets(&mut s, "X7 X8 X9");
    let at = s.bus(&["X[7..8]"]);
    s.bus(&["X[8..9]"]);
    crate::classes::rule_directive(&mut s.b, at, "SECTION1");
    let sheet = s.sheet();
    let nl = compiled(&sheet, &[BUS]);
    assert!(nl.rules.is_empty());
    assert_eq!(nl.rules_left_out, ["SECTION1"]);
    let why = "bus section X[7..8], whose nets are in the net class X[7..9]";
    assert_eq!(said(&nl, why), 1, "{:?}", nl.classes.warnings);
    assert_eq!(said(&nl, "no net class"), 0);
    // with a class of its own the section has its rule
    let nl = compiled(&sheet, &[BUS, SECTIONS]);
    assert_eq!(nl.rules[0].scope(), "InNetClass('X[7..8]')");
    // no bus classes: nothing holds the nets
    assert_eq!(said(&compiled(&sheet, &[DIRECTIVES]), "no net class"), 1);
}

#[test]
fn a_harness_entry_a_damaged_file_loses_is_said_with_the_class() {
    let mut s = S::default();
    nets(&mut s, "H1 H2 N1 N2");
    let at = s.harness(None, &["H1", "H2"]);
    s.class_name(at, "CH");
    s.harness(Some("NAMED"), &["N1", "N2"]);
    for i in [1, 5] {
        s.second[i]
            .props
            .set("DistanceFromTop", (-i64::MAX).to_string());
    }
    let sheet = s.sheet();
    for (on, class) in [(DIRECTIVES, "CH: H2"), (HARNESS, "NAMED: N2")] {
        let nl = compiled(&sheet, &[on]);
        assert_eq!(classes(&nl), want(class));
        assert_eq!(said(&nl, "the file is damaged"), 1, "{on}");
    }
    // no class of a harness is asked for: nothing is lost
    assert_eq!(said(&compiled(&sheet, &[BUS]), "the file is damaged"), 0);
}
