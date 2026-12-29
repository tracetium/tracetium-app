//! The physical components of a compiled design (QUEUE Q-044): unique id paths, multi-part merge, channel copies,
//! pins with and without a net – what the board comparison (`tr_conn::sync`) starts from.
use tr_conn::{compile, Options, Scope, SheetIn};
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
    /// Two-pin part (pin ends at x, y and x + 300, y) – part `part` of `lib` with unique id `uid`.
    pub(super) fn part(
        &mut self,
        des: &str,
        uid: &str,
        lib: &str,
        part: i32,
        pins: [&str; 2],
        (x, y): (f64, f64),
    ) -> SchId {
        let mut c = Self::obj(SchKind::Component, x + 150.0, y);
        c.name = lib.into();
        c.current_part = part;
        c.props.set("UniqueID", uid);
        c.props.set("ComponentDescription", "Two pins");
        let c = self.add(c);
        let mut d = Self::obj(SchKind::Designator, x, y + 100.0);
        d.owner = Some(c);
        d.text = des.into();
        self.add(d);
        let mut p = Self::obj(SchKind::Parameter, x, y + 200.0);
        p.owner = Some(c);
        p.name = "Comment".into();
        p.text = "=Value".into();
        self.add(p);
        let mut p = Self::obj(SchKind::Parameter, x, y + 300.0);
        p.owner = Some(c);
        p.name = "Value".into();
        p.text = "10k".into();
        self.add(p);
        let mut l = Self::obj(SchKind::ImplementationList, x, y);
        l.owner = Some(c);
        let l = self.add(l);
        let mut m = Self::obj(SchKind::Implementation, x, y);
        m.owner = Some(l);
        m.props.set("ModelType", "PCBLIB");
        m.props.set("ModelName", "R0603");
        m.props.set("ModelDatafileEntity0", "Parts.PcbLib");
        m.props.set("IsCurrent", "T");
        self.add(m);
        for (name, px, or) in [(pins[0], x + 100.0, 2u8), (pins[1], x + 200.0, 0u8)] {
            let mut p = Self::obj(SchKind::Pin, px, y);
            p.owner = Some(c);
            p.pin_length = mil(100.0);
            p.orientation = or;
            p.text = name.into();
            self.add(p);
        }
        c
    }
    pub(super) fn wire(&mut self, pts: &[(f64, f64)]) {
        let mut w = Self::obj(SchKind::Wire, 0.0, 0.0);
        w.points = pts.iter().map(|(x, y)| Point::mil(*x, *y)).collect();
        self.add(w);
    }
    pub(super) fn label(&mut self, x: f64, y: f64, text: &str) {
        let mut o = Self::obj(SchKind::NetLabel, x, y);
        o.text = text.into();
        self.add(o);
    }
    pub(super) fn symbol(&mut self, name: &str, file: &str, uid: &str, x: f64, y: f64) {
        let mut s = Self::obj(SchKind::SheetSymbol, x, y);
        s.props.set("UniqueID", uid);
        let s = self.add(s);
        let mut n = Self::obj(SchKind::SheetName, x, y);
        n.owner = Some(s);
        n.text = name.into();
        self.add(n);
        let mut f = Self::obj(SchKind::SheetFileName, x, y);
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

#[test]
fn flat_sheet_components_carry_link_footprint_comment_and_pin_nets() {
    let mut b = B::default();
    let r1 = b.part("R1", "AAAAAAAA", "RES", 1, ["1", "2"], (0.0, 0.0));
    b.part("R2", "BBBBBBBB", "RES", 1, ["1", "2"], (1000.0, 0.0));
    b.part("R?", "CCCCCCCC", "RES", 1, ["1", "2"], (3000.0, 0.0));
    b.wire(&[(300.0, 0.0), (1000.0, 0.0)]); // R1-2 to R2-1
    b.wire(&[(0.0, 0.0), (-200.0, 0.0)]); // a stub on R1-1
    b.label(-200.0, 0.0, "VIN");
    let sh = b.sheet("Main.SchDoc");
    let nl = compile(
        &[SheetIn {
            doc: "Main.SchDoc",
            sheet: &sh,
        }],
        &Options::default(),
    );
    // the project does not allow single pin nets (the default): VIN reaches one pad only
    assert_eq!(nl.components[0].pins[0], ("1".to_string(), None));
    assert!(
        nl.nets.iter().any(|n| n.name == "VIN"),
        "the netlist still lists it"
    );
    let nl = compile(
        &[SheetIn {
            doc: "Main.SchDoc",
            sheet: &sh,
        }],
        &Options {
            single_pin_nets: true,
            ..Options::default()
        },
    );
    assert_eq!(nl.unannotated, 1, "R? is not a component of the design yet");
    assert_eq!(nl.components.len(), 2);
    let c = &nl.components[0];
    assert_eq!(c.designator, "R1");
    assert_eq!(c.source_designator, "R1");
    assert_eq!(c.uid_path, "\\AAAAAAAA");
    assert_eq!(c.uid_paths, ["\\AAAAAAAA"]);
    assert!(c.hierarchy.is_empty());
    assert_eq!(
        (c.footprint.as_str(), c.footprint_library.as_str()),
        ("R0603", "Parts.PcbLib")
    );
    assert_eq!(c.comment, "10k", "an =Name comment shows that parameter");
    assert_eq!(
        (c.lib_reference.as_str(), c.description.as_str()),
        ("RES", "Two pins")
    );
    assert_eq!(c.doc, "Main.SchDoc");
    assert_eq!(c.objects, [("Main.SchDoc".to_string(), r1)]);
    assert_eq!(
        c.pins,
        [
            ("1".to_string(), Some("VIN".to_string())),
            ("2".to_string(), Some("NetR1_2".to_string()))
        ]
    );
    // R2-2 touches nothing: no net (the netlist's lone-pin net is not transferred)
    assert_eq!(
        nl.components[1].pins,
        [
            ("1".to_string(), Some("NetR1_2".to_string())),
            ("2".to_string(), None)
        ]
    );
}

#[test]
fn parts_of_a_multi_part_component_are_one_component_linked_by_its_last_part() {
    let mut b = B::default();
    b.part("U1", "PART1AAA", "DUAL", 1, ["1", "2"], (0.0, 0.0));
    b.part("U1", "PART2BBB", "DUAL", 2, ["3", "4"], (0.0, 1000.0));
    b.wire(&[(300.0, 0.0), (300.0, 1000.0)]); // U1-2 to U1-4
    let sh = b.sheet("Main.SchDoc");
    let nl = compile(
        &[SheetIn {
            doc: "Main.SchDoc",
            sheet: &sh,
        }],
        &Options::default(),
    );
    assert_eq!(nl.components.len(), 1);
    let c = &nl.components[0];
    assert_eq!(c.uid_paths, ["\\PART1AAA", "\\PART2BBB"]);
    assert_eq!(c.uid_path, "\\PART2BBB");
    assert_eq!(c.objects.len(), 2);
    let pins: Vec<&str> = c.pins.iter().map(|p| p.0.as_str()).collect();
    assert_eq!(pins, ["1", "2", "3", "4"]);
    assert_eq!(c.pins[1].1, c.pins[3].1);
    assert!(c.pins[1].1.is_some() && c.pins[0].1.is_none());
}

#[test]
fn a_comma_list_pin_designator_stands_for_those_pads() {
    let mut b = B::default();
    b.part("Q1", "QQQQQQQQ", "FET", 1, ["4", "5, 6,7"], (0.0, 0.0));
    b.wire(&[(300.0, 0.0), (600.0, 0.0)]);
    b.label(600.0, 0.0, "DRAIN");
    let sh = b.sheet("Main.SchDoc");
    let nl = compile(
        &[SheetIn {
            doc: "Main.SchDoc",
            sheet: &sh,
        }],
        &Options::default(),
    );
    let pins: Vec<(&str, Option<&str>)> = nl.components[0]
        .pins
        .iter()
        .map(|(p, n)| (p.as_str(), n.as_deref()))
        .collect();
    assert_eq!(
        pins,
        [
            ("4", None),
            ("5", Some("DRAIN")),
            ("6", Some("DRAIN")),
            ("7", Some("DRAIN"))
        ]
    );
}

#[test]
fn graphical_parts_are_not_components_of_the_design() {
    let mut b = B::default();
    let c = b.part("LOGO1", "GGGGGGGG", "LOGO", 1, ["1", "2"], (0.0, 0.0));
    b.objs[c.0 as usize].props.set("ComponentKind", "2");
    b.part("R1", "AAAAAAAA", "RES", 1, ["1", "2"], (1000.0, 0.0));
    let sh = b.sheet("Main.SchDoc");
    let nl = compile(
        &[SheetIn {
            doc: "Main.SchDoc",
            sheet: &sh,
        }],
        &Options::default(),
    );
    let des: Vec<&str> = nl
        .components
        .iter()
        .map(|c| c.designator.as_str())
        .collect();
    assert_eq!(des, ["R1"]);
}

#[test]
fn channel_copies_have_the_sheet_symbol_in_their_link_and_their_channel_designator() {
    let mut top = B::default();
    top.symbol("CHA", "Chan.SchDoc", "SYMAAAAA", 0.0, 0.0);
    top.symbol("CHB", "Chan.SchDoc", "SYMBBBBB", 2000.0, 0.0);
    top.part("J1", "JJJJJJJJ", "CON", 1, ["1", "2"], (0.0, 3000.0));
    let top = top.sheet("Top.SchDoc");
    let mut ch = B::default();
    ch.part("R1", "RRRRRRRR", "RES", 1, ["1", "2"], (0.0, 0.0));
    let ch = ch.sheet("Chan.SchDoc");
    let nl = compile(
        &[
            SheetIn {
                doc: "Top.SchDoc",
                sheet: &top,
            },
            SheetIn {
                doc: "Chan.SchDoc",
                sheet: &ch,
            },
        ],
        // Automatic scope takes sheets without a port or a sheet entry for a flat design (measured, Q-418)
        &Options {
            scope: Scope::Hierarchical,
            ..Options::default()
        },
    );
    let got: Vec<(&str, &str, &str, Vec<String>)> = nl
        .components
        .iter()
        .map(|c| {
            (
                c.designator.as_str(),
                c.source_designator.as_str(),
                c.uid_path.as_str(),
                c.hierarchy.clone(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("J1", "J1", "\\JJJJJJJJ", vec![]),
            (
                "R1_CHA",
                "R1",
                "\\SYMAAAAA\\RRRRRRRR",
                vec!["CHA".to_string()]
            ),
            (
                "R1_CHB",
                "R1",
                "\\SYMBBBBB\\RRRRRRRR",
                vec!["CHB".to_string()]
            ),
        ]
    );
}

#[test]
fn the_footprint_models_pin_map_turns_pins_into_pads() {
    let mut b = B::default();
    let c = b.part("D1", "DDDDDDDD", "LED", 1, ["A", "K"], (0.0, 0.0));
    b.part("R1", "AAAAAAAA", "RES", 1, ["1", "2"], (300.0, 0.0)); // R1-1 on D1-K
                                                                  // the model maps pin A to pads 1 and 3, pin K to pad 2; an entry without a pin maps nothing
    let model = b
        .objs
        .iter()
        .find(|o| {
            o.kind == SchKind::Implementation
                && o.owner
                    .is_some_and(|l| b.objs[l.0 as usize].owner == Some(c))
        })
        .unwrap()
        .id;
    let mut list = B::obj(SchKind::ImplMapList, 0.0, 0.0);
    list.owner = Some(model);
    let list = b.add(list);
    for (pin, pads) in [
        (Some("A"), vec!["1", "3"]),
        (Some("K"), vec!["2"]),
        (None, vec!["X"]),
    ] {
        let mut e = B::obj(SchKind::ImplMap, 0.0, 0.0);
        e.owner = Some(list);
        if let Some(p) = pin {
            e.props.set("DesIntf", p);
        }
        e.props.set("DesImpCount", pads.len().to_string());
        for (k, p) in pads.iter().enumerate() {
            e.props.set(&format!("DesImp{k}"), *p);
        }
        b.add(e);
    }
    let sh = b.sheet("Main.SchDoc");
    let nl = compile(
        &[SheetIn {
            doc: "Main.SchDoc",
            sheet: &sh,
        }],
        &Options::default(),
    );
    // a comma list without a map entry: those pads
    let r1 = nl.components.iter().find(|c| c.designator == "R1").unwrap();
    assert_eq!(r1.pins.len(), 2);
    let d1 = nl.components.iter().find(|c| c.designator == "D1").unwrap();
    assert_eq!(
        d1.pins,
        [
            ("1".to_string(), None),
            ("2".to_string(), Some("NetD1_K".to_string())),
            ("3".to_string(), None)
        ]
    );
}

impl B {
    /// Compile Mask directive (record 211) over (x0, y0)–(x1, y1).
    fn mask(&mut self, (x0, y0): (f64, f64), (x1, y1): (f64, f64), collapsed: bool) {
        let mut m = Self::obj(SchKind::CompileMask, x0, y0);
        m.corner = Some(Point::mil(x1, y1));
        if collapsed {
            m.props.set("Collapsed", "T");
        }
        self.add(m);
    }
}

fn masked_design(collapsed: bool) -> tr_conn::Netlist {
    let mut b = B::default();
    // R1 and R2 under the mask, R3 outside; one net R1-2 / R2-1 inside, one net R2-2 → R3-1 crossing the border
    b.part("R1", "AAAAAAAA", "RES", 1, ["1", "2"], (0.0, 0.0));
    b.part("R2", "BBBBBBBB", "RES", 1, ["1", "2"], (500.0, 0.0));
    b.part("R3", "CCCCCCCC", "RES", 1, ["1", "2"], (2000.0, 0.0));
    b.wire(&[(300.0, 0.0), (500.0, 0.0)]); // R1-2 to R2-1, wholly inside
    b.label(400.0, 0.0, "INNER");
    b.wire(&[(800.0, 0.0), (2000.0, 0.0)]); // R2-2 to R3-1, crosses the border: stays
    b.label(1500.0, 0.0, "CROSS");
    b.mask((-100.0, -200.0), (1000.0, 400.0), collapsed);
    let sh = b.sheet("Main.SchDoc");
    compile(
        &[SheetIn {
            doc: "Main.SchDoc",
            sheet: &sh,
        }],
        &Options::default(),
    )
}

/// KB-0180: parts, wires and net labels wholly under an active compile mask are not in the design – neither the
/// components nor their pins on any net; a wire crossing the border stays, so its net keeps the unmasked pins.
#[test]
fn kb_0180_parts_under_a_compile_mask_are_absent() {
    let nl = masked_design(false);
    let des: Vec<&str> = nl
        .components
        .iter()
        .map(|c| c.designator.as_str())
        .collect();
    assert_eq!(des, ["R3"], "{des:?}");
    assert!(!nl.nets.iter().any(|n| n.name == "INNER"), "{:?}", nl.nets);
    let cross = nl.nets.iter().find(|n| n.name == "CROSS").expect("CROSS");
    let pins: Vec<String> = cross
        .pins
        .iter()
        .map(|p| format!("{}-{}", p.designator, p.pin))
        .collect();
    assert_eq!(pins, ["R3-1"]);
    assert!(nl
        .nets
        .iter()
        .flat_map(|n| &n.pins)
        .all(|p| p.designator == "R3"));
    assert!(nl.unsupported.is_empty(), "{:?}", nl.unsupported);
}

/// KB-0180: collapsing the mask disables it without deleting it – everything is back in the design.
#[test]
fn kb_0180_collapsed_compile_mask_hides_nothing() {
    let nl = masked_design(true);
    let mut des: Vec<&str> = nl
        .components
        .iter()
        .map(|c| c.designator.as_str())
        .collect();
    des.sort();
    assert_eq!(des, ["R1", "R2", "R3"]);
    assert!(nl.nets.iter().any(|n| n.name == "INNER"));
    let cross = nl.nets.iter().find(|n| n.name == "CROSS").unwrap();
    assert_eq!(cross.pins.len(), 2);
}

/// A part only partly under the mask stays in the design (only wholly enclosed objects are hidden – UNVERIFIED rule,
/// see tr_conn::mask); masked object ids are reported for the canvas.
#[test]
fn q092_partly_covered_part_stays_and_masked_ids_name_the_tops() {
    let mut b = B::default();
    let r1 = b.part("R1", "AAAAAAAA", "RES", 1, ["1", "2"], (0.0, 0.0));
    let r2 = b.part("R2", "BBBBBBBB", "RES", 1, ["1", "2"], (900.0, 0.0)); // pin 2 end at 1200 > 1000
    b.mask((-100.0, -200.0), (1000.0, 400.0), false);
    let sh = b.sheet("Main.SchDoc");
    assert_eq!(tr_conn::mask::masked_ids(&sh), vec![r1]);
    let copy = tr_conn::mask::masked(&sh).unwrap();
    assert!(
        copy.children(r1).next().is_none(),
        "children of a masked part go with it"
    );
    assert!(copy.get(r2).is_some());
    let nl = compile(
        &[SheetIn {
            doc: "Main.SchDoc",
            sheet: &sh,
        }],
        &Options::default(),
    );
    let des: Vec<&str> = nl
        .components
        .iter()
        .map(|c| c.designator.as_str())
        .collect();
    assert_eq!(des, ["R2"]);
    // the open sheet itself is untouched
    assert!(sh.get(r1).is_some());
}

#[test]
fn q050_sheet_facts_name_the_objects_a_change_from_the_board_edits() {
    let mut b = B::default();
    let u1a = b.part("U1", "PART1AAA", "DUAL", 1, ["1", "2"], (0.0, 0.0));
    let u1b = b.part("U1", "PART2BBB", "DUAL", 2, ["3", "4"], (0.0, 1000.0));
    let r1 = b.part("R1", "RRRRRRRR", "RES", 1, ["1", "2"], (0.0, 2000.0));
    b.objs[r1.0 as usize].props.set("DesignatorLocked", "T");
    // R1 gets a second footprint model (not the current one: no IsCurrent key)
    let list = b
        .objs
        .iter()
        .find(|o| o.kind == SchKind::ImplementationList && o.owner == Some(r1))
        .unwrap()
        .id;
    let mut m = B::obj(SchKind::Implementation, 0.0, 0.0);
    m.owner = Some(list);
    m.props.set("ModelType", "PCBLIB");
    m.props.set("ModelName", "R0805");
    let alt = b.add(m);
    let sh = b.sheet("Main.SchDoc");
    let nl = compile(
        &[SheetIn {
            doc: "Main.SchDoc",
            sheet: &sh,
        }],
        &Options::default(),
    );
    let by = |d: &str| nl.components.iter().find(|c| c.designator == d).unwrap();
    let u1 = by("U1");
    // one designator / comment object per part, the models of both parts
    let owner = |id: SchId| sh.get(id).unwrap().owner;
    assert_eq!(
        u1.back
            .designators
            .iter()
            .map(|(_, d)| owner(*d))
            .collect::<Vec<_>>(),
        [Some(u1a), Some(u1b)]
    );
    assert_eq!(u1.back.comments.len(), 2);
    assert_eq!(u1.back.comment_raw.as_deref(), Some("=Value"));
    assert_eq!(
        u1.back.models.iter().map(|m| m.part).collect::<Vec<_>>(),
        [u1a, u1b]
    );
    assert!(u1
        .back
        .models
        .iter()
        .all(|m| m.current && m.name == "R0603"));
    assert!(!u1.back.designator_locked && !u1.back.shared);
    let r = by("R1");
    assert!(r.back.designator_locked);
    let models: Vec<(&str, &str, bool, SchId)> = r
        .back
        .models
        .iter()
        .map(|m| (m.name.as_str(), m.library.as_str(), m.current, m.id))
        .collect();
    assert_eq!(models.len(), 2);
    assert_eq!(models[0].0, "R0603");
    assert_eq!(models[0].1, "Parts.PcbLib");
    assert!(models[0].2);
    assert_eq!(models[1], ("R0805", "", false, alt));
}

#[test]
fn q050_parts_of_a_repeated_sheet_are_marked_shared() {
    let mut top = B::default();
    top.symbol("CHA", "Chan.SchDoc", "SYMAAAAA", 0.0, 0.0);
    top.symbol("CHB", "Chan.SchDoc", "SYMBBBBB", 2000.0, 0.0);
    top.part("J1", "JJJJJJJJ", "CON", 1, ["1", "2"], (0.0, 3000.0));
    let top = top.sheet("Top.SchDoc");
    let mut ch = B::default();
    ch.part("R1", "RRRRRRRR", "RES", 1, ["1", "2"], (0.0, 0.0));
    let ch = ch.sheet("Chan.SchDoc");
    let nl = compile(
        &[
            SheetIn {
                doc: "Top.SchDoc",
                sheet: &top,
            },
            SheetIn {
                doc: "Chan.SchDoc",
                sheet: &ch,
            },
        ],
        // Automatic scope takes sheets without a port or a sheet entry for a flat design (measured, Q-418)
        &Options {
            scope: Scope::Hierarchical,
            ..Options::default()
        },
    );
    let shared: Vec<(&str, bool)> = nl
        .components
        .iter()
        .map(|c| (c.designator.as_str(), c.back.shared))
        .collect();
    assert_eq!(shared, [("J1", false), ("R1_CHA", true), ("R1_CHB", true)]);
}

/// Q-119: the on-demand ERC skips what an active compile mask hides – a wire with two net names wholly under the
/// mask gives "Nets with multiple names" only while the mask is collapsed; a part's floating input under the mask is
/// not reported either.
#[test]
fn q119_erc_skips_objects_under_an_active_compile_mask() {
    let erc = |collapsed: bool| {
        let mut b = B::default();
        b.part("R1", "AAAAAAAA", "RES", 1, ["1", "2"], (0.0, 0.0));
        b.wire(&[(300.0, 0.0), (600.0, 0.0)]); // from R1-2, wholly inside
        b.label(400.0, 0.0, "ONE");
        b.label(500.0, 0.0, "TWO");
        b.mask((-100.0, -200.0), (1000.0, 400.0), collapsed);
        let sh = b.sheet("Main.SchDoc");
        let nl = compile(
            &[SheetIn {
                doc: "Main.SchDoc",
                sheet: &sh,
            }],
            &Options::default(),
        );
        tr_conn::erc::check_project(&nl, &[("Main.SchDoc", &sh)], "")
    };
    let kinds =
        |v: &[tr_conn::erc::Violation]| -> Vec<&'static str> { v.iter().map(|x| x.kind).collect() };
    let active = erc(false);
    assert!(
        !active.iter().any(|x| x.kind == "Nets with multiple names"),
        "{:?}",
        kinds(&active)
    );
    assert!(
        active.iter().all(|x| !x.text.contains("R1")),
        "nothing about the masked part: {active:?}"
    );
    let collapsed = erc(true);
    let multi: Vec<&tr_conn::erc::Violation> = collapsed
        .iter()
        .filter(|x| x.kind == "Nets with multiple names")
        .collect();
    assert_eq!(multi.len(), 1, "{:?}", kinds(&collapsed));
    assert!(
        multi[0].text.contains("ONE") && multi[0].text.contains("TWO"),
        "{:?}",
        multi[0].text
    );
}

/// Q-133 (RefEDA measured, reports/refeda-session/README.md Item 6e): R1 with pin 1 end at (0, 0) (base 100) and pin
/// 2 end at (300, 0) (base 200), wired to R2-2 (LEFT) and R3-1 (RIGHT); one active mask over (x0, -50)–(x1, 50). Returns
/// R1's pins in the netlist (absent = hidden) and the pins of the masked_pins list.
fn partly_covered(x0: f64, x1: f64) -> (Vec<(String, Option<String>)>, usize) {
    let mut b = B::default();
    b.part("R1", "AAAAAAAA", "RES", 1, ["1", "2"], (0.0, 0.0));
    b.wire(&[(-500.0, 0.0), (0.0, 0.0)]);
    b.label(-400.0, 0.0, "LEFT");
    b.wire(&[(300.0, 0.0), (800.0, 0.0)]);
    b.label(700.0, 0.0, "RIGHT");
    // partners outside the mask, so LEFT / RIGHT are nets of two pins
    b.part("R2", "BBBBBBBB", "RES", 1, ["1", "2"], (-800.0, 0.0));
    b.part("R3", "CCCCCCCC", "RES", 1, ["1", "2"], (800.0, 0.0));
    b.mask((x0, -50.0), (x1, 50.0), false);
    let sh = b.sheet("Main.SchDoc");
    let n = tr_conn::mask::masked_pins(&sh).len();
    let nl = compile(
        &[SheetIn {
            doc: "Main.SchDoc",
            sheet: &sh,
        }],
        &Options::default(),
    );
    let r1 = nl
        .components
        .iter()
        .find(|c| c.designator == "R1")
        .expect("a partly covered part stays in the design");
    (r1.pins.clone(), n)
}

/// Q-133: pin 1 wholly under the mask (base and hot spot), body outside – R1 stays with pin 2 only.
#[test]
fn q133_pin_wholly_under_the_mask_is_dropped_part_stays() {
    let (pins, n) = partly_covered(-100.0, 120.0);
    assert_eq!(pins, [("2".to_string(), Some("RIGHT".to_string()))]);
    assert_eq!(n, 1);
}

/// Q-133: only pin 1's hot spot under the mask (base outside) – the same result: pin 1 dropped.
#[test]
fn q133_hot_spot_alone_under_the_mask_drops_the_pin() {
    let (pins, n) = partly_covered(-50.0, 50.0);
    assert_eq!(pins, [("2".to_string(), Some("RIGHT".to_string()))]);
    assert_eq!(n, 1);
}

/// Q-133: pin 1 base and the body edge under the mask, hot spot outside – both pins stay, pin 1 on LEFT.
#[test]
fn q133_base_under_the_mask_but_hot_spot_outside_keeps_the_pin() {
    let (pins, n) = partly_covered(50.0, 150.0);
    assert_eq!(
        pins,
        [
            ("1".to_string(), Some("LEFT".to_string())),
            ("2".to_string(), Some("RIGHT".to_string()))
        ]
    );
    assert_eq!(n, 0);
}

/// Q-133: the collapsed key is `Collapsed=T` only; the former guess `IsCollapsed=T` is no collapsed state.
#[test]
fn q133_only_collapsed_t_disables_a_mask() {
    let mut m = SchObject::new(SchId(0), SchKind::CompileMask);
    assert!(tr_conn::mask::is_active(&m));
    m.props.set("IsCollapsed", "T");
    assert!(tr_conn::mask::is_active(&m));
    m.props.set("Collapsed", "T");
    assert!(!tr_conn::mask::is_active(&m));
}

/// A part with one pin-map record of its footprint model: pin `1`, the count as written, the pads it holds.
fn pin_map_record(count: &str, pads: &[&str]) -> (Sheet, SchId) {
    let mut b = B::default();
    let c = b.part("R1", "AAAAAAAA", "RES", 1, ["1", "2"], (0.0, 0.0));
    let of_part = |o: &&SchObject| {
        o.kind == SchKind::Implementation
            && o.owner
                .is_some_and(|l| b.objs[l.0 as usize].owner == Some(c))
    };
    let model = b.objs.iter().find(of_part).unwrap().id;
    let mut list = B::obj(SchKind::ImplMapList, 0.0, 0.0);
    list.owner = Some(model);
    let list = b.add(list);
    let mut e = B::obj(SchKind::ImplMap, 0.0, 0.0);
    e.owner = Some(list);
    e.props.set("DesIntf", "1");
    e.props.set("DesImpCount", count);
    for (k, p) in pads.iter().enumerate() {
        e.props.set(&format!("DesImp{k}"), *p);
    }
    b.add(e);
    (b.sheet("Main.SchDoc"), c)
}

#[test]
fn a_pin_map_count_beyond_its_pads_costs_no_time_and_is_named() {
    use tr_conn::protel::{pin_map, pin_map_checked};
    let pads = |p: &[&str]| p.iter().map(|p| p.to_string()).collect::<Vec<_>>();
    // the count as it should be: pads 7 and 8, nothing to say
    let (sh, c) = pin_map_record("2", &["7", "8"]);
    let (map, miscounted) = pin_map_checked(&sh, &sh.objects[c.0 as usize]);
    assert_eq!(map.get("1"), Some(&pads(&["7", "8"])));
    assert_eq!(miscounted, Vec::<String>::new());
    // the largest count a file can hold, with two pads and with none: the pads that are there, at once
    let started = std::time::Instant::now();
    for held in [&["7", "8"][..], &[]] {
        let (sh, c) = pin_map_record("9223372036854775807", held);
        let part = &sh.objects[c.0 as usize];
        let (map, miscounted) = pin_map_checked(&sh, part);
        assert_eq!(map.get("1").cloned().unwrap_or_default(), pads(held));
        assert_eq!(miscounted, ["1"]);
        assert_eq!(pin_map(&sh, part), map);
    }
    // 9e18 lookups would not end; a second is far more than the few a record of four properties needs
    assert!(started.elapsed().as_secs() < 1, "{:?}", started.elapsed());
    // a count below the pads held: only the counted ones, and it is named too
    let (sh, c) = pin_map_record("1", &["7", "8"]);
    let (map, miscounted) = pin_map_checked(&sh, &sh.objects[c.0 as usize]);
    assert_eq!(map.get("1"), Some(&pads(&["7"])));
    assert_eq!(miscounted, Vec::<String>::new());
}
