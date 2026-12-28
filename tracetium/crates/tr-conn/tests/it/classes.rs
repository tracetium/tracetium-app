//! What the schematic says about classes and differential pairs (QUEUE Q-054): Parameter Set directives, component
//! classes per sheet and from `ClassName`, bus classes, pairs by suffix, the project's class generation options.
use tr_conn::classes::{ClassGen, ClassOrigin};
use tr_conn::{compile, Netlist, Options, SheetIn};
use tr_model::sch::{Props, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Point};

#[derive(Default)]
pub(super) struct B {
    pub(super) objs: Vec<SchObject>,
}
impl B {
    pub(super) fn add(&mut self, mut o: SchObject) -> SchId {
        o.id = SchId(self.objs.len() as u32);
        self.objs.push(o);
        SchId(self.objs.len() as u32 - 1)
    }
    pub(super) fn obj(kind: SchKind, x: f64, y: f64) -> SchObject {
        let mut o = SchObject::new(SchId(0), kind);
        o.location = Point::mil(x, y);
        o
    }
    /// Two-pin part: pin `1` ends at (x, y), pin `2` at (x + 300, y).
    pub(super) fn part(&mut self, des: &str, (x, y): (f64, f64)) -> SchId {
        let mut c = Self::obj(SchKind::Component, x + 150.0, y);
        c.name = "RES".into();
        c.current_part = 1;
        c.props.set("UniqueID", format!("U{des}"));
        let c = self.add(c);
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
        c
    }
    fn param(&mut self, owner: SchId, name: &str, text: &str) {
        let mut p = Self::obj(SchKind::Parameter, 0.0, 0.0);
        p.owner = Some(owner);
        p.name = name.into();
        p.text = text.into();
        self.add(p);
    }
    pub(super) fn line(&mut self, kind: SchKind, pts: &[(f64, f64)]) {
        let mut w = Self::obj(kind, 0.0, 0.0);
        w.points = pts.iter().map(|(x, y)| Point::mil(*x, *y)).collect();
        self.add(w);
    }
    pub(super) fn label(&mut self, x: f64, y: f64, text: &str) {
        let mut o = Self::obj(SchKind::NetLabel, x, y);
        o.text = text.into();
        self.add(o);
    }
    /// Parameter Set directive touching (x, y).
    pub(super) fn directive(&mut self, x: f64, y: f64, params: &[(&str, &str)]) -> SchId {
        let d = self.add(Self::obj(SchKind::ParameterSet, x, y));
        for (n, v) in params {
            self.param(d, n, v);
        }
        d
    }
    pub(super) fn symbol(&mut self, name: &str, file: &str, uid: &str) {
        let mut s = Self::obj(SchKind::SheetSymbol, 5000.0, 5000.0);
        s.props.set("UniqueID", uid);
        let s = self.add(s);
        let mut n = Self::obj(SchKind::SheetName, 5000.0, 5000.0);
        n.owner = Some(s);
        n.text = name.into();
        self.add(n);
        let mut f = Self::obj(SchKind::SheetFileName, 5000.0, 5000.0);
        f.owner = Some(s);
        f.text = file.into();
        self.add(f);
    }
    pub(super) fn sheet(self, name: &str) -> Sheet {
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

pub(super) const PRJ: &str = "[Design]\r\nHierarchyMode=0\r\nNetlistSinglePinNets=1\r\n";

pub(super) fn run(sheets: &[(&str, &Sheet)], prj: &str) -> Netlist {
    let ins: Vec<SheetIn<'_>> = sheets
        .iter()
        .map(|(doc, sheet)| SheetIn { doc, sheet })
        .collect();
    compile(&ins, &Options::from_prjpcb(prj))
}

fn class<'a>(
    v: &'a [tr_conn::classes::DesignClass],
    name: &str,
) -> &'a tr_conn::classes::DesignClass {
    v.iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("no class {name} in {v:?}"))
}

/// R1 and R2 in series: nets VIN (R1-1, labelled), NetR1_2, OUT (R2-2, labelled).
pub(super) fn two_resistors() -> B {
    let mut b = B::default();
    b.part("R1", (0.0, 0.0));
    b.part("R2", (1000.0, 0.0));
    b.line(SchKind::Wire, &[(300.0, 0.0), (1000.0, 0.0)]);
    b.line(SchKind::Wire, &[(0.0, 0.0), (-500.0, 0.0)]);
    b.label(-500.0, 0.0, "VIN");
    b.line(SchKind::Wire, &[(1300.0, 0.0), (1800.0, 0.0)]);
    b.label(1800.0, 0.0, "OUT");
    b
}

#[test]
fn a_directive_names_the_net_it_touches_and_its_class_name_makes_a_net_class() {
    let mut b = two_resistors();
    let on_wire = b.directive(-300.0, 0.0, &[("ClassName", " Power ")]);
    let on_pin = b.directive(300.0, 0.0, &[("Net Class Name", "Signal")]);
    b.directive(1500.0, 0.0, &[("classname", "Power"), ("Note", "x")]);
    b.directive(4000.0, 4000.0, &[("ClassName", "Lost")]);
    b.directive(1600.0, 0.0, &[("ClassName", "")]);
    let sh = b.sheet("Main.SchDoc");
    let nl = run(&[("Main.SchDoc", &sh)], PRJ);
    assert_eq!(nl.directives.len(), 5);
    assert_eq!(nl.directives[0].net.as_deref(), Some("VIN"));
    assert_eq!(nl.directives[1].net.as_deref(), Some("NetR1_2"));
    assert_eq!(nl.directives[3].net, None);
    let nc = &nl.classes.net_classes;
    assert_eq!(nc.len(), 2, "{nc:?}");
    let p = class(nc, "Power");
    assert_eq!(p.members, ["OUT", "VIN"]);
    assert_eq!(p.origin, ClassOrigin::Directive);
    assert_eq!(p.sources[0], ("Main.SchDoc".to_string(), on_wire));
    assert_eq!(class(nc, "Signal").members, ["NetR1_2"]);
    assert_eq!(class(nc, "Signal").sources[0].1, on_pin);
    assert_eq!(nl.classes.warnings.len(), 1, "{:?}", nl.classes.warnings);
    assert!(nl.classes.warnings[0].contains("touches no net"));
}

#[test]
fn a_directive_where_two_wires_cross_connects_nothing() {
    let mut b = two_resistors();
    // a wire crossing the R1–R2 wire without a junction, labelled OTHER and ending on nothing
    b.line(SchKind::Wire, &[(600.0, -500.0), (600.0, 500.0)]);
    b.directive(600.0, 0.0, &[("ClassName", "X")]);
    let sh = b.sheet("Main.SchDoc");
    let nl = run(&[("Main.SchDoc", &sh)], PRJ);
    let n = nl.nets.iter().find(|n| n.name == "NetR1_2").unwrap();
    assert_eq!(n.pins.len(), 2);
    assert_eq!(class(&nl.classes.net_classes, "X").members, ["NetR1_2"]);
}

#[test]
fn a_net_in_two_classes_is_said_kb_0314() {
    let mut b = two_resistors();
    b.directive(-300.0, 0.0, &[("ClassName", "A")]);
    b.directive(-400.0, 0.0, &[("ClassName", "B")]);
    let sh = b.sheet("Main.SchDoc");
    let nl = run(&[("Main.SchDoc", &sh)], PRJ);
    assert_eq!(nl.classes.net_classes.len(), 2);
    assert!(
        nl.classes
            .warnings
            .iter()
            .any(|w| w.contains("net VIN is in 2 net classes (A, B)")),
        "{:?}",
        nl.classes.warnings
    );
}

#[test]
fn every_sheet_with_components_is_a_component_class_named_after_its_symbol() {
    let mut top = B::default();
    top.part("R9", (0.0, 0.0));
    top.symbol("FILTER", "Child.SchDoc", "SYM1");
    top.symbol("EMPTY", "Empty.SchDoc", "SYM2");
    let top = top.sheet("Top.SchDoc");
    let child = two_resistors().sheet("Child.SchDoc");
    let empty = B::default().sheet("Empty.SchDoc");
    let sheets = [
        ("Top.SchDoc", &top),
        ("sub\\Child.SchDoc", &child),
        ("Empty.SchDoc", &empty),
    ];
    let nl = run(&sheets, PRJ);
    let cc = &nl.classes.component_classes;
    assert_eq!(cc.len(), 2, "{cc:?}");
    assert_eq!(class(cc, "FILTER").members, ["R1", "R2"]);
    assert_eq!(class(cc, "FILTER").origin, ClassOrigin::Sheet);
    // the top sheet has no symbol: its file name (UNVERIFIED against the reference tool)
    assert_eq!(class(cc, "Top").members, ["R9"]);
    // switched off for one document
    let prj = format!(
        "{PRJ}[Document1]\r\nDocumentPath=sub\\Child.SchDoc\r\nClassGenCCAutoEnabled=0\r\nClassGenCCAutoRoomEnabled=1\r\n"
    );
    let nl = run(&sheets, &prj);
    assert_eq!(nl.classes.component_classes.len(), 1);
    assert_eq!(nl.classes.component_classes[0].name, "Top");
}

#[test]
fn a_repeated_sheet_gives_one_class_per_placement() {
    let mut top = B::default();
    top.symbol("CH_A", "Child.SchDoc", "SYM1");
    top.symbol("CH_B", "Child.SchDoc", "SYM2");
    let top = top.sheet("Top.SchDoc");
    let child = two_resistors().sheet("Child.SchDoc");
    // Automatic scope takes sheets without a port or a sheet entry for a flat design (measured, Q-418)
    let prj = PRJ.replacen("[Design]\r\n", "[Design]\r\nHierarchyMode=2\r\n", 1);
    let nl = run(&[("Top.SchDoc", &top), ("Child.SchDoc", &child)], &prj);
    let cc = &nl.classes.component_classes;
    assert_eq!(class(cc, "CH_A").members, ["R1_CH_A", "R2_CH_A"]);
    assert_eq!(class(cc, "CH_B").members, ["R1_CH_B", "R2_CH_B"]);
}

#[test]
fn class_name_parameters_of_components_make_or_join_classes() {
    let mut b = two_resistors();
    let r1 = b
        .objs
        .iter()
        .find(|o| o.kind == SchKind::Component)
        .unwrap()
        .id;
    b.param(r1, "ClassName", "Hot, Precise ,");
    let r2 = b
        .objs
        .iter()
        .filter(|o| o.kind == SchKind::Component)
        .nth(1)
        .unwrap()
        .id;
    b.param(r2, "classname", "Hot");
    let sh = b.sheet("Main.SchDoc");
    let nl = run(&[("Main.SchDoc", &sh)], PRJ);
    let cc = &nl.classes.component_classes;
    assert_eq!(class(cc, "Hot").members, ["R1", "R2"]);
    assert_eq!(class(cc, "Hot").origin, ClassOrigin::Parameter);
    assert_eq!(class(cc, "Precise").members, ["R1"]);
    assert_eq!(class(cc, "Main").members, ["R1", "R2"]);
    assert_eq!(
        nl.components[0].parameters,
        [("ClassName".to_string(), "Hot, Precise ,".to_string())]
    );
    let nl = run(
        &[("Main.SchDoc", &sh)],
        &format!("{PRJ}[PrjClassGen]\r\nCompClassManualEnabled=0\r\n"),
    );
    assert_eq!(nl.classes.component_classes.len(), 1);
}

/// Two parts whose pins carry D_P / D_N (and CLK_H / CLK_L on the second pins).
fn pair_sheet() -> B {
    let mut b = B::default();
    b.part("J1", (0.0, 0.0));
    b.part("J2", (0.0, 1000.0));
    for (y, a, c) in [(0.0, "D_P", "CLK_H"), (1000.0, "D_N", "CLK_L")] {
        b.line(SchKind::Wire, &[(0.0, y), (-500.0, y)]);
        b.label(-500.0, y, a);
        b.line(SchKind::Wire, &[(300.0, y), (800.0, y)]);
        b.label(800.0, y, c);
    }
    // each net needs a second pad or the board never gets it: U1 / U2 on the same labels
    b.part("U1", (3000.0, 0.0));
    b.part("U2", (3000.0, 1000.0));
    for (y, a, c) in [(0.0, "D_P", "CLK_H"), (1000.0, "D_N", "CLK_L")] {
        b.line(SchKind::Wire, &[(3000.0, y), (2500.0, y)]);
        b.label(2500.0, y, a);
        b.line(SchKind::Wire, &[(3300.0, y), (3800.0, y)]);
        b.label(3800.0, y, c);
    }
    b
}

#[test]
fn two_flagged_nets_named_alike_are_a_pair_and_its_class() {
    let mut b = pair_sheet();
    let p = b.directive(
        -300.0,
        0.0,
        &[
            ("DifferentialPair", "True"),
            ("DifferentialPairClassName", "Fast"),
        ],
    );
    let n = b.directive(-300.0, 1000.0, &[("DifferentialPair", "true")]);
    // the project's own suffixes
    b.directive(
        600.0,
        0.0,
        &[("DifferentialPair", "True"), ("ClassName", "Clocks")],
    );
    b.directive(600.0, 1000.0, &[("DifferentialPair", "True")]);
    let sh = b.sheet("Main.SchDoc");
    let prj = format!("{PRJ}[DiffPairSuffix1]\r\nPositive=_H\r\nNegative=_L\r\n");
    let nl = run(&[("Main.SchDoc", &sh)], &prj);
    let dp = &nl.classes.diff_pairs;
    assert_eq!(dp.len(), 2, "{dp:?} {:?}", nl.classes.warnings);
    assert_eq!(
        (
            dp[0].name.as_str(),
            dp[0].positive.as_str(),
            dp[0].negative.as_str()
        ),
        ("CLK", "CLK_H", "CLK_L")
    );
    assert_eq!(
        (
            dp[1].name.as_str(),
            dp[1].positive.as_str(),
            dp[1].negative.as_str()
        ),
        ("D", "D_P", "D_N")
    );
    assert_eq!(
        dp[1].sources,
        [
            ("Main.SchDoc".to_string(), p),
            ("Main.SchDoc".to_string(), n)
        ]
    );
    assert_eq!(class(&nl.classes.diff_pair_classes, "Fast").members, ["D"]);
    // a class name on a pair directive is a net class of that net
    assert_eq!(class(&nl.classes.net_classes, "Clocks").members, ["CLK_H"]);
    assert!(nl.classes.warnings.is_empty(), "{:?}", nl.classes.warnings);
    // without the project's suffixes CLK_H / CLK_L are two halves without a partner
    let nl = run(&[("Main.SchDoc", &sh)], PRJ);
    assert_eq!(nl.classes.diff_pairs.len(), 1);
    assert_eq!(nl.classes.warnings.len(), 2, "{:?}", nl.classes.warnings);
}

/// MEASURED: the number of the sheet goes before `_P` / `_N`, also in lower case, so the pair stays and has the number
/// in its name.
#[test]
fn a_pair_stays_a_pair_with_the_number_of_its_sheet() {
    for lower in [false, true] {
        let mut b = pair_sheet();
        for o in b.objs.iter_mut().filter(|o| o.kind == SchKind::NetLabel) {
            if lower && o.text.starts_with("D_") {
                o.text = o.text.replace("_P", "_p").replace("_N", "_n");
            }
        }
        for y in [0.0, 1000.0] {
            b.directive(-300.0, y, &[("DifferentialPair", "True")]);
        }
        let mut number = B::obj(SchKind::Parameter, 0.0, 0.0);
        number.name = "SheetNumber".into();
        number.text = "20".into();
        b.add(number);
        let sh = b.sheet("Main.SchDoc");
        let prj = format!("[Design]\r\nAppendSheetNumberToLocalNets=1\r\n{PRJ}");
        let nl = run(&[("Main.SchDoc", &sh)], &prj);
        let dp = &nl.classes.diff_pairs;
        assert_eq!(dp.len(), 1, "{dp:?} {:?}", nl.classes.warnings);
        let names = [&dp[0].name, &dp[0].positive, &dp[0].negative];
        let want = if lower {
            ["D_20", "D_20_p", "D_20_n"]
        } else {
            ["D_20", "D_20_P", "D_20_N"]
        };
        assert_eq!(names, want);
        assert!(nl.classes.warnings.is_empty(), "{:?}", nl.classes.warnings);
    }
}

#[test]
fn half_a_pair_makes_no_pair_and_says_so_kb_0312() {
    let mut b = pair_sheet();
    b.directive(-300.0, 0.0, &[("DifferentialPair", "True")]);
    b.directive(-300.0, 1000.0, &[("DifferentialPair", "False")]);
    let sh = b.sheet("Main.SchDoc");
    let nl = run(&[("Main.SchDoc", &sh)], PRJ);
    assert!(nl.classes.diff_pairs.is_empty());
    assert!(
        nl.classes.warnings.len() == 1
            && nl.classes.warnings[0]
                .starts_with("net D_P carries a differential pair directive but has no partner"),
        "{:?}",
        nl.classes.warnings
    );
}

#[test]
fn a_named_bus_is_a_net_class_of_the_nets_its_label_names() {
    let mut b = B::default();
    b.part("R1", (0.0, 0.0));
    b.part("R2", (0.0, 1000.0));
    b.part("R3", (3000.0, 0.0));
    b.part("R4", (3000.0, 1000.0));
    for (x, y, name) in [
        (0.0, 0.0, "D0"),
        (0.0, 1000.0, "D1"),
        (3000.0, 0.0, "D0"),
        (3000.0, 1000.0, "D1"),
    ] {
        b.line(SchKind::Wire, &[(x, y), (x - 300.0, y)]);
        b.label(x - 300.0, y, name);
    }
    // the bus: two touching lines, labelled on the first; D2 and D3 are no nets, but members of the class (Q-487)
    b.line(SchKind::Bus, &[(-1000.0, 0.0), (-1000.0, 2000.0)]);
    b.line(SchKind::Bus, &[(-1000.0, 2000.0), (2000.0, 2000.0)]);
    b.label(-1000.0, 500.0, "D[0..3]");
    b.directive(1000.0, 2000.0, &[("ClassName", "Data")]);
    let sh = b.sheet("Main.SchDoc");
    let nl = run(&[("Main.SchDoc", &sh)], PRJ);
    let nc = &nl.classes.net_classes;
    assert_eq!(class(nc, "D[0..3]").members, ["D0", "D1", "D2", "D3"]);
    assert_eq!(class(nc, "D[0..3]").origin, ClassOrigin::Bus);
    // a directive on the bus stands for every net of the bus that exists
    assert_eq!(class(nc, "Data").members, ["D0", "D1"]);
    let nl = run(
        &[("Main.SchDoc", &sh)],
        &format!("{PRJ}[PrjClassGen]\r\nNetClassAutoBusEnabled=0\r\nNetClassManualEnabled=0\r\n"),
    );
    assert!(nl.classes.net_classes.is_empty());
}

#[test]
fn nothing_is_generated_without_a_project_file_and_the_options_are_read() {
    let mut b = two_resistors();
    b.directive(-300.0, 0.0, &[("ClassName", "Power")]);
    let sh = b.sheet("Main.SchDoc");
    let nl = compile(
        &[SheetIn {
            doc: "Main.SchDoc",
            sheet: &sh,
        }],
        &Options::default(),
    );
    assert!(nl.classes.is_empty() && nl.directives.is_empty());
    let g = ClassGen::from_prjpcb(
        "[Document1]\r\nDocumentPath=A\\One.SchDoc\r\nClassGenCCAutoEnabled=0\r\nClassGenCCAutoRoomEnabled=1\r\n\
         [Document2]\r\nDocumentPath=Two.SchDoc\r\nClassGenCCAutoEnabled=1\r\n[DiffPairSuffix1]\r\nPositive=_H\r\n\
         Negative=_L\r\n[DiffPairSuffix2]\r\nPositive=+\r\nNegative=-\r\n[PrjClassGen]\r\nCompClassManualEnabled=0\r\n\
         CompClassManualRoomEnabled=1\r\nNetClassAutoBusEnabled=0\r\nNetClassAutoCompEnabled=1\r\n\
         NetClassAutoNamedHarnessEnabled=1\r\nNetClassManualEnabled=0\r\nNetClassSeparateForBusSections=1\r\n",
    );
    assert_eq!(g.comp_per_sheet.get("one.schdoc"), Some(&false));
    assert_eq!(g.comp_per_sheet.get("two.schdoc"), Some(&true));
    assert_eq!(g.rooms_per_sheet.get("one.schdoc"), Some(&true));
    assert!(
        !g.comp_manual && g.comp_manual_rooms && !g.net_bus && g.net_component && g.net_harness
    );
    assert!(!g.net_manual && g.net_bus_sections && g.comp_per_sheet_default && g.diff_pairs);
    assert_eq!(
        g.suffixes,
        [
            ("_H".to_string(), "_L".to_string()),
            ("+".to_string(), "-".to_string())
        ]
    );
}

/// QUEUE Q-173 (N-056): the rule texts a directive carries, as RefEDA stores them (`%UTF8%` copy with U+00A6, ANSI
/// copy with byte 0x8E read as Windows-1252 U+017D), with the rule parameter's UniqueID and the net it touches.
#[test]
fn a_directive_rule_on_a_net_is_compiled_with_its_unique_id_and_off_net_it_warns() {
    let mut b = two_resistors();
    let d = b.directive(-300.0, 0.0, &[]);
    let rule = |b: &mut B, uid: &str, text: &str| {
        let mut p = B::obj(SchKind::Parameter, -300.0, -16.0);
        p.owner = Some(d);
        p.name = "Rule".into();
        p.text = text.into();
        p.props.set("UniqueID", uid);
        b.add(p);
    };
    rule(
        &mut b,
        "BSYXEUAZ",
        "UNIONINDEX=0\u{a6}RULEKIND=Width\u{a6}NETSCOPE=AnyNet\u{a6}LAYERKIND=SameLayer\u{a6}NAME=Schematic Width Constraint\u{a6}MAXLIMIT=25mil\u{a6}MINLIMIT=8mil\u{a6}PREFEREDWIDTH=15mil\u{a6}UNIT=Imperial",
    );
    rule(
        &mut b,
        "ODZRKIYD",
        "UNIONINDEX=0\u{17d}RULEKIND=Clearance\u{17d}NETSCOPE=DifferentNets\u{17d}LAYERKIND=SameLayer\u{17d}NAME=Schematic Clearance Constraint\u{17d}GAP=10mil\u{17d}GENERICCLEARANCE=10mil\u{17d}IGNOREPADTOPADCLEARANCEINFOOTPRINT=FALSE\u{17d}OBJECTCLEARANCES= \u{17d}UNIT=Imperial",
    );
    // a plain parameter named Rule without rule keys (every new sheet has one, Text=*) is no rule
    b.param(d, "Rule", "*");
    // a directive on nothing: its rule goes nowhere and says so
    let lost = b.directive(4000.0, 4000.0, &[]);
    let mut p = B::obj(SchKind::Parameter, 4000.0, 3984.0);
    p.owner = Some(lost);
    p.name = "Rule".into();
    p.text = "UNIONINDEX=0\u{a6}RULEKIND=Width\u{a6}NAME=Lost".into();
    b.add(p);
    let sh = b.sheet("Sheet1.SchDoc");
    let nl = run(&[("Sheet1.SchDoc", &sh)], PRJ);
    assert_eq!(nl.rules.len(), 2, "{:?}", nl.rules);
    let w = &nl.rules[0];
    assert_eq!(
        (w.kind(), w.name(), w.unique_id.as_str(), w.net.as_str()),
        ("Width", "Schematic Width Constraint", "BSYXEUAZ", "VIN")
    );
    assert_eq!(w.key("PREFEREDWIDTH"), Some("15mil"));
    assert_eq!(w.keys.len(), 9);
    let c = &nl.rules[1];
    assert_eq!((c.kind(), c.unique_id.as_str()), ("Clearance", "ODZRKIYD"));
    assert_eq!(c.key("OBJECTCLEARANCES"), Some(" "));
    assert!(
        nl.classes
            .warnings
            .iter()
            .any(|w| w.contains("carries a rule but touches no net")),
        "{:?}",
        nl.classes.warnings
    );
}

/// QUEUE Q-173 (N-056): Generate Rooms of a sheet (`ClassGenCCAutoRoomEnabled=1`) asks for a room named like the
/// sheet's component class; off (the measured default 0) or without the sheet class: no room.
#[test]
fn generate_rooms_of_a_sheet_asks_for_a_room_named_like_its_class() {
    let sh = two_resistors().sheet("Sheet1.SchDoc");
    let prj = |cc: u8, room: u8| {
        format!(
            "{PRJ}[Document1]\r\nDocumentPath=Sheet1.SchDoc\r\nClassGenCCAutoEnabled={cc}\r\nClassGenCCAutoRoomEnabled={room}\r\n"
        )
    };
    let nl = run(&[("Sheet1.SchDoc", &sh)], &prj(1, 1));
    assert_eq!(nl.rooms, vec!["Sheet1".to_string()]);
    assert!(nl
        .classes
        .component_classes
        .iter()
        .any(|c| c.name == "Sheet1"));
    assert!(run(&[("Sheet1.SchDoc", &sh)], &prj(1, 0)).rooms.is_empty());
    assert!(run(&[("Sheet1.SchDoc", &sh)], &prj(0, 1)).rooms.is_empty());
}

const WIDTH: &str = "UNIONINDEX=0\u{a6}RULEKIND=Width\u{a6}NAME=W\u{a6}MAXLIMIT=25mil";

/// A directive at (x, y) with one Width rule, rule parameter UniqueID `uid`.
pub(super) fn rule_directive(b: &mut B, (x, y): (f64, f64), uid: &str) {
    let d = b.directive(x, y, &[]);
    let mut p = B::obj(SchKind::Parameter, x, y);
    p.owner = Some(d);
    p.name = "Rule".into();
    p.text = WIDTH.into();
    p.props.set("UniqueID", uid);
    b.add(p);
}

/// (UniqueID, scope) of every rule.
fn rules(nl: &Netlist) -> Vec<(String, String)> {
    nl.rules
        .iter()
        .map(|r| (r.unique_id.clone(), r.scope()))
        .collect()
}

/// Wires D0 and D1 beside the bus `D[0..1]`, whose line carries a directive with a rule (`BUSRULEA`).
pub(super) fn bus_sheet() -> Sheet {
    let mut b = B::default();
    for (i, y) in [(0, 0.0), (1, 1000.0)] {
        for (part, x) in [(1, 0.0), (3, 3000.0)] {
            b.part(&format!("R{}", part + i), (x, y));
            b.line(SchKind::Wire, &[(x, y), (x - 300.0, y)]);
            b.label(x - 300.0, y, &format!("D{i}"));
        }
    }
    b.line(SchKind::Bus, &[(-1000.0, 0.0), (-1000.0, 2000.0)]);
    b.label(-1000.0, 500.0, "D[0..1]");
    rule_directive(&mut b, (-1000.0, 1500.0), "BUSRULEA");
    b.sheet("Main.SchDoc")
}

#[test]
fn a_directive_rule_on_a_bus_is_one_rule_for_the_net_class_of_the_bus() {
    let sh = bus_sheet();
    let nl = run(&[("Main.SchDoc", &sh)], PRJ);
    assert_eq!(
        rules(&nl),
        [("BUSRULEA".to_string(), "InNetClass('D[0..1]')".to_string())]
    );
    assert!(nl.rules_read && nl.rules_left_out.is_empty());
    assert_eq!(
        class(&nl.classes.net_classes, "D[0..1]").members,
        ["D0", "D1"]
    );
    // without the bus class the board form is not known: no rule, and it says so
    let nl = run(
        &[("Main.SchDoc", &sh)],
        &format!("{PRJ}[PrjClassGen]\r\nNetClassAutoBusEnabled=0\r\n"),
    );
    assert!(nl.rules.is_empty());
    assert_eq!(nl.rules_left_out, ["BUSRULEA"]);
    assert!(nl
        .classes
        .warnings
        .iter()
        .any(|w| w.contains("is on a bus that has no net class")));
}

/// Wires E0 and E1 end at the two entries of a harness connector, whose signal harness carries a directive with a
/// rule. `side` = the connector's bracket side: 1 = right, 0 = left (the sheet mirrored).
pub(super) fn harness_sheet(side: i64) -> Sheet {
    named_harness_sheet(side, &[("E0", "E0"), ("E1", "E1")])
}

/// [`harness_sheet`] with up to four wires: (net, name of the entry it ends at).
pub(super) fn named_harness_sheet(side: i64, nets: &[(&str, &str)]) -> Sheet {
    let m = if side == 0 { -1.0 } else { 1.0 };
    let mut b = B::default();
    // the row of each wire: 100 mil x (4 - row) above the origin
    let rows = [4, 1, 2, 3];
    for (i, ((net, _), row)) in nets.iter().zip(rows).enumerate() {
        let y = 100.0 * f64::from(4 - row);
        // pin 2 of the part at x = -700 (mirrored: pin 1 at +700)
        let x = if side == 0 { 700.0 } else { -1000.0 };
        b.part(&format!("R{i}"), (x, y));
        b.line(SchKind::Wire, &[(-700.0 * m, y), (0.0, y)]);
        b.label(-300.0 * m, y, net);
    }
    rule_directive(&mut b, (1200.0 * m, 300.0), "ATDJUCGQ");
    let mut sh = b.sheet("Main.SchDoc");
    let mut second = Vec::new();
    // box 800 x 500 mil with its entry edge at x = 0, top at y = 400
    let mut c = B::obj(
        SchKind::Other(215),
        if side == 0 { -800.0 } else { 0.0 },
        400.0,
    );
    for (k, v) in [
        ("XSize", 80),
        ("YSize", 50),
        ("PrimaryConnectionPosition", 10),
        ("HarnessConnectorSide", side),
    ] {
        c.props.set(k, v.to_string());
    }
    second.push(c);
    for ((_, name), row) in nets.iter().zip(rows) {
        let mut e = B::obj(SchKind::Other(216), 0.0, 0.0);
        e.name = (*name).into();
        e.owner = Some(SchId(0));
        e.props.set("DistanceFromTop", row.to_string());
        second.push(e);
    }
    // the harness: two lines that meet, the directive is on the second
    for (a, z) in [(800.0, 1000.0), (1000.0, 1500.0)] {
        let mut l = B::obj(SchKind::Other(218), 0.0, 0.0);
        l.points = vec![Point::mil(a * m, 300.0), Point::mil(z * m, 300.0)];
        second.push(l);
    }
    for (i, o) in second.iter_mut().enumerate() {
        o.id = SchId(i as u32);
    }
    sh.additional = second;
    sh
}

#[test]
fn a_directive_rule_on_a_harness_is_one_rule_per_net_with_the_net_in_its_unique_id() {
    for side in [1, 0] {
        let sh = harness_sheet(side);
        let nl = run(&[("Main.SchDoc", &sh)], PRJ);
        assert_eq!(
            rules(&nl),
            [
                ("ATDJUCGQ-E1".to_string(), "InNet('E1')".to_string()),
                ("ATDJUCGQ-E0".to_string(), "InNet('E0')".to_string()),
            ],
            "side {side}: {:?}",
            nl.classes.warnings
        );
        assert!(nl.classes.net_classes.is_empty());
        // the far end is open: the harness may have more nets than this sheet shows
        assert_eq!(nl.rules_left_out, ["ATDJUCGQ"]);
    }
}

#[test]
fn a_harness_rule_whose_board_form_is_not_known_is_left_out_with_a_warning() {
    let said = |nl: &Netlist, what: &str| {
        assert!(nl.rules.is_empty(), "{:?}", nl.rules);
        assert_eq!(nl.rules_left_out, ["ATDJUCGQ"]);
        assert!(
            nl.classes.warnings.iter().any(|w| w.contains(what)),
            "{:?}",
            nl.classes.warnings
        );
    };
    let sh = harness_sheet(1);
    let on = format!("{PRJ}[PrjClassGen]\r\nNetClassAutoNamedHarnessEnabled=1\r\n");
    said(
        &run(&[("Main.SchDoc", &sh)], &on),
        "net classes for named harnesses are on",
    );
    // an entry that carries a harness itself
    let mut nested = sh;
    let mut l = B::obj(SchKind::Other(218), 0.0, 0.0);
    l.id = SchId(nested.additional.len() as u32);
    l.points = vec![Point::mil(-500.0, 0.0), Point::mil(0.0, 0.0)];
    nested.additional.push(l);
    said(
        &run(&[("Main.SchDoc", &nested)], PRJ),
        "holds another harness",
    );
}

struct NoLibrary;
impl tr_conn::sync::FootprintSource for NoLibrary {
    fn find(&self, name: &str, _library: &str) -> Result<tr_conn::sync::Footprint, String> {
        Err(format!("no footprint {name}"))
    }
}

#[test]
fn the_rules_of_a_harness_reach_the_board_and_are_no_difference_afterwards() {
    use tr_conn::sync::{diff, execute, Group, Placement, SyncOptions};
    let sh = harness_sheet(1);
    let nl = run(&[("Main.SchDoc", &sh)], PRJ);
    let mut b = tr_model::Board::builder(2, mil(63.0));
    let mut l = diff(&nl, b.board(), &SyncOptions::default());
    execute(&mut l, &nl, &mut b, &NoLibrary, &Placement::default());
    let rows: Vec<_> = l
        .changes
        .iter()
        .filter(|c| c.kind.group() == Group::AddRules)
        .map(|c| (c.kind.object(), c.done.clone()))
        .collect();
    assert_eq!(
        rows,
        [
            ("W (Scope=InNet('E1'))".to_string(), Some(Ok(()))),
            ("W (Scope=InNet('E0'))".to_string(), Some(Ok(()))),
        ]
    );
    let on_board: Vec<_> = b
        .board()
        .rules()
        .iter()
        .filter(|r| !r.is_derived())
        .map(|r| (r.name.as_str(), r.unique_id.as_str(), r.priority))
        .collect();
    assert_eq!(
        on_board,
        [("W", "ATDJUCGQ-E1", 2), ("W_1", "ATDJUCGQ-E0", 1)]
    );
    let left = tr_conn::compare::compare(&nl, b.board(), &SyncOptions::default());
    assert!(left.items.iter().all(|i| !i.ty.title().contains("Rule")));
}

#[test]
fn a_rule_parameter_without_a_rule_kind_is_remembered_as_left_out() {
    let mut b = two_resistors();
    rule_directive(&mut b, (-300.0, 0.0), "NOTARULE");
    b.objs.last_mut().unwrap().text = "MAXLIMIT=25mil".into();
    let sh = b.sheet("Main.SchDoc");
    let nl = run(&[("Main.SchDoc", &sh)], PRJ);
    assert!(nl.rules.is_empty());
    assert_eq!(nl.rules_left_out, ["NOTARULE"]);
}

/// The sheet of [`bus_sheet`] with a second section `D[2..3]` of the bus; `connected`: its nets D2 and D3 reach pads.
fn two_section_sheet(connected: bool) -> Sheet {
    let mut b = B::default();
    let rows: &[(usize, f64)] = if connected {
        &[(0, 0.0), (1, 1000.0), (2, 5000.0), (3, 6000.0)]
    } else {
        &[(0, 0.0), (1, 1000.0)]
    };
    for (i, y) in rows {
        for (part, x) in [(1, 0.0), (10, 3000.0)] {
            b.part(&format!("R{}", part + i), (x, *y));
            b.line(SchKind::Wire, &[(x, *y), (x - 300.0, *y)]);
            b.label(x - 300.0, *y, &format!("D{i}"));
        }
    }
    b.line(SchKind::Bus, &[(-1000.0, 0.0), (-1000.0, 2000.0)]);
    b.label(-1000.0, 500.0, "D[0..1]");
    rule_directive(&mut b, (-1000.0, 1500.0), "BUSRULEA");
    b.line(SchKind::Bus, &[(-1000.0, 3000.0), (1000.0, 3000.0)]);
    b.label(-500.0, 3000.0, "D[2..3]");
    b.sheet("Main.SchDoc")
}

/// PR 200 r1-2 and r2-1: a second section of the bus makes one class `D[0..3]` of both (sections off). Which nets the
/// rule of the directive on section `D[0..1]` is for there is not measured in the reference tool: no rule is made up,
/// the warning names the rule and the sections, and a rule the board already has under that id stays (left out).
#[test]
fn a_rule_on_a_bus_section_of_a_shared_class_is_said_and_not_made_up() {
    use tr_conn::sync::{diff, execute, Group, Placement, SyncOptions};
    for connected in [false, true] {
        let sh = two_section_sheet(connected);
        let d = run(&[("Main.SchDoc", &sh)], PRJ);
        let names: Vec<_> = d
            .classes
            .net_classes
            .iter()
            .map(|c| c.name.as_str())
            .collect();
        assert!(names.contains(&"D[0..3]"), "{names:?}");
        assert!(!names.contains(&"D[0..1]"), "{names:?}");
        assert_eq!(rules(&d), [], "connected {connected}");
        assert_eq!(d.rules_left_out, ["BUSRULEA"]);
        let said: Vec<_> = d
            .classes
            .warnings
            .iter()
            .filter(|w| w.contains("carries a rule"))
            .collect();
        assert_eq!(
            said,
            ["Directive on Main.SchDoc carries a rule but is on the bus section D[0..1], whose nets are in the net \
              class D[0..3] together with those of D[2..3]; which of these nets such a rule is for is not measured in \
              the reference tool: the rule W is not given to the board"],
            "connected {connected}"
        );
        // Update PCB writes no rule for it, with any scope
        let mut b = tr_model::Board::builder(2, mil(63.0));
        let mut l = diff(&d, b.board(), &SyncOptions::default());
        execute(&mut l, &d, &mut b, &NoLibrary, &Placement::default());
        assert!(l.changes.iter().all(|c| c.kind.group() != Group::AddRules));
        assert!(b.board().rules().iter().all(|r| r.is_derived()));
    }
    // sections as separate classes: the class is named like the label, the rule is for it as measured
    let sh = two_section_sheet(true);
    let d = run(
        &[("Main.SchDoc", &sh)],
        &format!("{PRJ}[PrjClassGen]\r\nNetClassSeparateForBusSections=1\r\n"),
    );
    assert_eq!(
        rules(&d),
        [("BUSRULEA".to_string(), "InNetClass('D[0..1]')".to_string())]
    );
    assert!(d.rules_left_out.is_empty());
}

/// A design of two sheets has the net VB, but not in the class Power; the board's class still names VB without a net.
/// The new net must not join the class: the same transfer takes the name out (PR 226 r1-1).
#[test]
fn a_new_net_of_several_sheets_does_not_join_a_class_it_is_not_in() {
    use tr_conn::sync::{diff, execute, Placement, SyncOptions};
    let sheet = |first: usize, net: &str, class: bool| {
        let mut b = B::default();
        for (i, x) in [(0, 0.0), (1, 3000.0)] {
            b.part(&format!("R{}", first + i), (x, 0.0));
            b.line(SchKind::Wire, &[(x, 0.0), (x - 300.0, 0.0)]);
            b.label(x - 300.0, 0.0, net);
        }
        if class {
            b.directive(-150.0, 0.0, &[("ClassName", "Power")]);
        }
        b.sheet("S.SchDoc")
    };
    let (one, two) = (sheet(10, "VA", true), sheet(20, "VB", false));
    let mut d = run(&[("Main.SchDoc", &one), ("Second.SchDoc", &two)], PRJ);
    for c in &mut d.components {
        c.footprint = "R0603".into();
    }
    let mut b = tr_model::Board::builder(2, mil(63.0));
    let id = b.add_net_class("Power", Vec::new());
    b.net_class_mut(id).unwrap().absent = vec!["VB".into(), "OLD".into()];
    let mut l = diff(&d, b.board(), &SyncOptions::default());
    let lib = &crate::directive_rules::Lib;
    execute(&mut l, &d, &mut b, lib, &Placement::default());
    let (va, vb) = (b.net("VA"), b.net("VB"));
    let class = b.board().net_classes().iter().find(|c| c.id == id).unwrap();
    assert_eq!(class.nets, [va]);
    assert!(!class.nets.contains(&vb));
    // a name the design has no net of is no difference
    assert_eq!(class.absent, ["OLD"]);
    assert!(diff(&d, b.board(), &SyncOptions::default())
        .changes
        .is_empty());
}
