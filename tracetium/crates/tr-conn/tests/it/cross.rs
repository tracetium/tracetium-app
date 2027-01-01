//! The mapping between the objects of the sheets and of the board (QUEUE Q-233): every expectation is written out by
//! hand from the drawn sheet and the placed board, none is taken from the netlist.
use super::components::B;
use super::sync::{bcomp, board};
use tr_conn::cross::CrossMap;
use tr_conn::{compile, Options, SheetIn};
use tr_model::sch::{SchId, SchKind, Sheet};
use tr_model::units::{mil, Point};
use tr_model::{Board, PadId};

fn map(sheets: &[(&str, &Sheet)], opts: &Options, board: &Board) -> CrossMap {
    let ins: Vec<SheetIn> = sheets
        .iter()
        .map(|(doc, sheet)| SheetIn { doc, sheet })
        .collect();
    CrossMap::build(&compile(&ins, opts), board)
}

/// The object added last.
fn last(b: &B) -> SchId {
    SchId(b.objs.len() as u32 - 1)
}

fn named(b: &mut B, kind: SchKind, (x, y): (f64, f64), text: &str) -> SchId {
    let mut o = B::obj(kind, x, y);
    match kind {
        SchKind::Port => o.name = text.into(),
        _ => o.text = text.into(),
    }
    b.add(o)
}

/// The pin object `pin` of part `part`.
fn pin(sh: &Sheet, part: SchId, pin: &str) -> SchId {
    sh.children(part)
        .find(|o| o.kind == SchKind::Pin && o.text == pin)
        .unwrap()
        .id
}

fn pad(b: &Board, part: &str, name: &str) -> PadId {
    let c = b
        .components()
        .iter()
        .find(|c| c.designator == part)
        .unwrap();
    b.pads_of(c.id).find(|p| p.name == name).unwrap().id
}

fn on(doc: &str, ids: &[SchId]) -> Vec<(String, SchId)> {
    ids.iter().map(|i| (doc.to_string(), *i)).collect()
}

#[test]
fn a_multi_part_component_is_one_component_and_gives_back_all_its_parts() {
    let mut b = B::default();
    let a = b.part("U1", "PART1AAA", "DUAL", 1, ["1", "2"], (0.0, 0.0));
    let c = b.part("U1", "PART2BBB", "DUAL", 2, ["3", "4"], (0.0, 1000.0));
    let new = b.part("R9", "NEWPART9", "RES", 1, ["1", "2"], (0.0, 2000.0));
    let sh = b.sheet("Main.SchDoc");
    let mut bd = board();
    let u1 = bcomp(
        &mut bd,
        "U1",
        "\\PART2BBB",
        "R0603",
        (5.0, 5.0),
        &[("1", None), ("2", None), ("3", None), ("4", None)],
    );
    let art = bcomp(&mut bd, "J7", "", "R0603", (20.0, 5.0), &[("1", None)]);
    let bd = bd.build();
    let m = map(&[("Main.SchDoc", &sh)], &Options::default(), &bd);
    assert_eq!(m.parts_of_component(u1), on("Main.SchDoc", &[a, c]));
    assert_eq!(m.components_of_part("Main.SchDoc", a), [u1]);
    assert_eq!(m.components_of_part("Main.SchDoc", c), [u1]);
    let p3 = pin(&sh, c, "3");
    assert_eq!(m.pads_of_pin("Main.SchDoc", p3), [pad(&bd, "U1", "3")]);
    assert_eq!(m.pins_of_pad(pad(&bd, "U1", "3")), on("Main.SchDoc", &[p3]));
    // a part the board does not have, a component the sheets do not have, a pin that touches nothing
    assert!(m.components_of_part("Main.SchDoc", new).is_empty());
    assert!(m.pads_of_pin("Main.SchDoc", pin(&sh, new, "1")).is_empty());
    assert!(m.parts_of_component(art).is_empty());
    assert!(m.pins_of_pad(pad(&bd, "J7", "1")).is_empty());
    assert!(m.nets_of_object("Main.SchDoc", p3).is_empty());
    assert!(m.components_of_part("Other.SchDoc", a).is_empty());
}

#[test]
fn a_part_of_a_repeated_sheet_is_one_component_per_channel_and_its_wire_one_net_per_channel() {
    let mut top = B::default();
    // the part of the top sheet has the object number the part of the channel sheet has
    let j1 = top.part("J1", "JJJJJJJJ", "CON", 1, ["1", "2"], (0.0, 3000.0));
    top.symbol("CHA", "Chan.SchDoc", "SYMAAAAA", 0.0, 0.0);
    top.symbol("CHB", "Chan.SchDoc", "SYMBBBBB", 2000.0, 0.0);
    let top = top.sheet("Top.SchDoc");
    let mut ch = B::default();
    let r1 = ch.part("R1", "RRRRRRRR", "RES", 1, ["1", "2"], (0.0, 0.0));
    ch.wire(&[(300.0, 0.0), (600.0, 0.0)]);
    let wire = last(&ch);
    ch.label(600.0, 0.0, "OUT");
    let label = last(&ch);
    let ch = ch.sheet("Chan.SchDoc");
    assert_eq!(j1, r1, "the same object number on two documents");
    let mut bd = board();
    let pads = [("1", None), ("2", None)];
    let b_j1 = bcomp(&mut bd, "J1", "\\JJJJJJJJ", "R0603", (5.0, 5.0), &pads);
    let link = "\\SYMAAAAA\\RRRRRRRR";
    let b_a = bcomp(&mut bd, "R1_CHA", link, "R0603", (15.0, 5.0), &pads);
    let link = "\\SYMBBBBB\\RRRRRRRR";
    let b_b = bcomp(&mut bd, "R1_CHB", link, "R0603", (25.0, 5.0), &pads);
    let bd = bd.build();
    let opts = Options {
        scope: tr_conn::Scope::Hierarchical,
        ..Default::default()
    };
    let m = map(&[("Top.SchDoc", &top), ("Chan.SchDoc", &ch)], &opts, &bd);
    assert_eq!(m.components_of_part("Top.SchDoc", j1), [b_j1]);
    let mut both = m.components_of_part("Chan.SchDoc", r1).to_vec();
    both.sort();
    assert_eq!(both, [b_a, b_b]);
    for c in [b_a, b_b] {
        assert_eq!(m.parts_of_component(c), on("Chan.SchDoc", &[r1]));
    }
    let p2 = pin(&ch, r1, "2");
    let mut pads = m.pads_of_pin("Chan.SchDoc", p2).to_vec();
    pads.sort();
    assert_eq!(pads, [pad(&bd, "R1_CHA", "2"), pad(&bd, "R1_CHB", "2")]);
    let mut nets = m.nets_of_object("Chan.SchDoc", wire).to_vec();
    nets.sort();
    assert_eq!(nets, ["OUT_CHA", "OUT_CHB"]);
    assert_eq!(
        m.objects_of_net("OUT_CHB"),
        on("Chan.SchDoc", &[wire, label, p2])
    );
}

#[test]
fn a_pin_leads_to_every_pad_its_map_or_its_name_gives_it() {
    let mut b = B::default();
    let d1 = b.part("D1", "DDDDDDDD", "LED", 1, ["A", "K"], (0.0, 0.0));
    let q1 = b.part("Q1", "QQQQQQQQ", "FET", 1, ["4", "5, 6"], (0.0, 1000.0));
    let r1 = b.part("R1", "AAAAAAAA", "RES", 1, ["1", "2"], (0.0, 2000.0));
    let model = b
        .objs
        .iter()
        .find(|o| {
            o.kind == SchKind::Implementation
                && o.owner
                    .is_some_and(|l| b.objs[l.0 as usize].owner == Some(d1))
        })
        .unwrap()
        .id;
    let mut l = B::obj(SchKind::ImplMapList, 0.0, 0.0);
    l.owner = Some(model);
    let l = b.add(l);
    let mut e = B::obj(SchKind::ImplMap, 0.0, 0.0);
    e.owner = Some(l);
    e.props.set("DesIntf", "A");
    e.props.set("DesImpCount", "2");
    e.props.set("DesImp0", "1");
    e.props.set("DesImp1", "3");
    b.add(e);
    let sh = b.sheet("Main.SchDoc");
    let mut bd = board();
    let pads = [("1", None), ("2", None), ("3", None)];
    bcomp(&mut bd, "D1", "\\DDDDDDDD", "LED", (5.0, 5.0), &pads);
    let pads = [("4", None), ("5", None), ("6", None)];
    bcomp(&mut bd, "Q1", "\\QQQQQQQQ", "FET", (15.0, 5.0), &pads);
    // two pads of one name
    let pads = [("1", None), ("2", None), ("2", None)];
    let b_r1 = bcomp(&mut bd, "R1", "\\AAAAAAAA", "R", (25.0, 5.0), &pads);
    let bd = bd.build();
    let m = map(&[("Main.SchDoc", &sh)], &Options::default(), &bd);
    let a = pin(&sh, d1, "A");
    assert_eq!(
        m.pads_of_pin("Main.SchDoc", a),
        [pad(&bd, "D1", "1"), pad(&bd, "D1", "3")]
    );
    assert_eq!(m.pins_of_pad(pad(&bd, "D1", "3")), on("Main.SchDoc", &[a]));
    // the map has no entry for K and the footprint no pad K
    assert!(m.pads_of_pin("Main.SchDoc", pin(&sh, d1, "K")).is_empty());
    assert_eq!(
        m.pads_of_pin("Main.SchDoc", pin(&sh, q1, "5, 6")),
        [pad(&bd, "Q1", "5"), pad(&bd, "Q1", "6")]
    );
    let twins: Vec<PadId> = bd
        .pads_of(b_r1)
        .filter(|p| p.name == "2")
        .map(|p| p.id)
        .collect();
    assert_eq!(twins.len(), 2);
    let p2 = pin(&sh, r1, "2");
    assert_eq!(m.pads_of_pin("Main.SchDoc", p2), twins);
    for t in twins {
        assert_eq!(m.pins_of_pad(t), on("Main.SchDoc", &[p2]));
    }
}

#[test]
fn every_kind_of_net_object_names_its_net_and_the_net_names_them_back() {
    let mut b = B::default();
    let r1 = b.part("R1", "AAAAAAAA", "RES", 1, ["1", "2"], (0.0, 0.0));
    let r2 = b.part("R2", "BBBBBBBB", "RES", 1, ["1", "2"], (0.0, 1000.0));
    b.wire(&[(300.0, 0.0), (600.0, 0.0)]);
    let w1 = last(&b);
    b.wire(&[(600.0, 0.0), (600.0, 500.0)]);
    let w2 = last(&b);
    b.label(400.0, 0.0, "VCC");
    let label = last(&b);
    let power = named(&mut b, SchKind::PowerPort, (600.0, 500.0), "VCC");
    let junction = named(&mut b, SchKind::Junction, (600.0, 0.0), "");
    // the other net: a port on R2-2, nothing named VCC; and a wire that reaches no pin and has no name
    let port = named(&mut b, SchKind::Port, (300.0, 1000.0), "SIG");
    b.wire(&[(5000.0, 0.0), (5500.0, 0.0)]);
    let loose = last(&b);
    let sh = b.sheet("Main.SchDoc");
    let mut bd = board();
    let vcc = bd.net("VCC");
    let sig = bd.net("SIG");
    let bd = bd.build();
    let opts = Options {
        port_names: true,
        ..Options::default()
    };
    let m = map(&[("Main.SchDoc", &sh)], &opts, &bd);
    let (r1_2, r2_2) = (pin(&sh, r1, "2"), pin(&sh, r2, "2"));
    let mut on_vcc = m.objects_of_net("VCC").to_vec();
    on_vcc.sort();
    let mut want = on("Main.SchDoc", &[r1_2, w1, w2, label, power, junction]);
    want.sort();
    assert_eq!(on_vcc, want);
    for (_, o) in want {
        assert_eq!(m.nets_of_object("Main.SchDoc", o), ["VCC"], "{o:?}");
    }
    assert_eq!(m.nets_of_object("Main.SchDoc", port), ["SIG"]);
    assert_eq!(m.objects_of_net("SIG"), on("Main.SchDoc", &[port, r2_2]));
    assert!(m.nets_of_object("Main.SchDoc", loose).is_empty());
    // a part is no net object
    assert!(m.nets_of_object("Main.SchDoc", r1).is_empty());
    assert_eq!(
        (m.board_net("VCC"), m.board_net("SIG")),
        (Some(vcc), Some(sig))
    );
    assert_eq!(m.board_net("GND"), None);
    assert!(m.objects_of_net("GND").is_empty());
}

#[test]
fn an_off_sheet_connector_names_its_net_and_the_net_names_it_back() {
    let mut b = B::default();
    let r1 = b.part("R1", "AAAAAAAA", "RES", 1, ["1", "2"], (0.0, 0.0));
    let connector = named(&mut b, SchKind::PowerPort, (300.0, 0.0), "SIG");
    let o = &mut b.objs[connector.0 as usize];
    o.props.set("IsCrossSheetConnector", "T");
    let sh = b.sheet("Main.SchDoc");
    let mut bd = board();
    let sig = bd.net("SIG");
    let m = map(&[("Main.SchDoc", &sh)], &Options::default(), &bd.build());
    assert_eq!(m.nets_of_object("Main.SchDoc", connector), ["SIG"]);
    let mut back = m.objects_of_net("SIG").to_vec();
    back.sort();
    let mut want = on("Main.SchDoc", &[pin(&sh, r1, "2"), connector]);
    want.sort();
    assert_eq!(back, want);
    assert_eq!(m.board_net("SIG"), Some(sig));
}

#[test]
fn a_bus_and_its_entries_stand_for_the_nets_labelled_on_the_sheet() {
    let mut b = B::default();
    b.part("R1", "AAAAAAAA", "RES", 1, ["1", "2"], (0.0, 0.0));
    b.part("R2", "BBBBBBBB", "RES", 1, ["1", "2"], (0.0, 1000.0));
    b.label(300.0, 0.0, "D0");
    b.label(300.0, 1000.0, "D2");
    let bus = |b: &mut B, pts: [(f64, f64); 2]| {
        let mut o = B::obj(SchKind::Bus, 0.0, 0.0);
        o.points = pts.iter().map(|(x, y)| Point::mil(*x, *y)).collect();
        b.add(o)
    };
    // two lines of one bus, named once, and a bus without a name
    let one = bus(&mut b, [(2000.0, 0.0), (2000.0, 1000.0)]);
    let two = bus(&mut b, [(2000.0, 1000.0), (3000.0, 1000.0)]);
    let bare = bus(&mut b, [(5000.0, 0.0), (5000.0, 1000.0)]);
    b.label(2500.0, 1000.0, "D[0..2]");
    let mut e = B::obj(SchKind::BusEntry, 1900.0, 400.0);
    e.corner = Some(Point::new(mil(2000.0), mil(500.0)));
    let entry = b.add(e);
    let sh = b.sheet("Main.SchDoc");
    let m = map(
        &[("Main.SchDoc", &sh)],
        &Options::default(),
        &board().build(),
    );
    for o in [one, two, entry] {
        // D1 has no label on the sheet: the bus name alone is no net
        assert_eq!(m.nets_of_object("Main.SchDoc", o), ["D0", "D2"], "{o:?}");
    }
    assert!(m.nets_of_object("Main.SchDoc", bare).is_empty());
    // the way back leads to the net's own objects, not to the bus
    assert!(!m
        .objects_of_net("D0")
        .iter()
        .any(|(_, o)| [one, two, entry].contains(o)));
}

#[test]
fn pins_follow_a_designator_the_board_annotation_gives_their_part() {
    let mut b = B::default();
    let r1 = b.part("R1", "AAAAAAAA", "RES", 1, ["1", "2"], (0.0, 0.0));
    let sh = b.sheet("Main.SchDoc");
    let mut bd = board();
    let c = bcomp(
        &mut bd,
        "R101",
        "\\AAAAAAAA",
        "R0603",
        (5.0, 5.0),
        &[("1", None), ("2", None)],
    );
    let bd = bd.build();
    let opts = Options {
        board_designators: [("\\AAAAAAAA".to_string(), "R101".to_string())].into(),
        ..Default::default()
    };
    let m = map(&[("Main.SchDoc", &sh)], &opts, &bd);
    assert_eq!(m.components_of_part("Main.SchDoc", r1), [c]);
    assert_eq!(
        m.pads_of_pin("Main.SchDoc", pin(&sh, r1, "2")),
        [pad(&bd, "R101", "2")]
    );
}

/// The annotation file may give two components one designator; a component and its pins still go to the same
/// component of the board.
#[test]
fn two_components_with_one_board_level_designator_keep_their_own_pins() {
    let mut b = B::default();
    let r1 = b.part("R1", "AAAAAAAA", "RES", 1, ["1", "2"], (0.0, 0.0));
    let r2 = b.part("R2", "BBBBBBBB", "RES", 1, ["1", "2"], (0.0, 1000.0));
    let r10 = b.part("R10", "CCCCCCCC", "RES", 1, ["1", "2"], (0.0, 2000.0));
    let sh = b.sheet("Main.SchDoc");
    let mut bd = board();
    let pads = [("1", None), ("2", None)];
    let one = bcomp(&mut bd, "R77", "\\AAAAAAAA", "R", (5.0, 5.0), &pads);
    let two = bcomp(&mut bd, "R77", "\\BBBBBBBB", "R", (15.0, 5.0), &pads);
    let ten = bcomp(&mut bd, "A1", "\\CCCCCCCC", "R", (25.0, 5.0), &pads);
    let bd = bd.build();
    let to = |uid: &str, designator: &str| (format!("\\{uid}"), designator.to_string());
    let opts = Options {
        // the last one also changes the order of the components
        board_designators: [
            to("AAAAAAAA", "R77"),
            to("BBBBBBBB", "R77"),
            to("CCCCCCCC", "A1"),
        ]
        .into(),
        ..Default::default()
    };
    let m = map(&[("Main.SchDoc", &sh)], &opts, &bd);
    for (part, component) in [(r1, one), (r2, two), (r10, ten)] {
        assert_eq!(m.components_of_part("Main.SchDoc", part), [component]);
        for name in ["1", "2"] {
            let id = pin(&sh, part, name);
            let want = bd.pads_of(component).find(|p| p.name == name).unwrap().id;
            assert_eq!(m.pads_of_pin("Main.SchDoc", id), [want]);
            assert_eq!(m.pins_of_pad(want), on("Main.SchDoc", &[id]));
        }
    }
}

#[test]
fn a_connection_point_of_a_damaged_sheet_is_a_warning_of_the_mapping() {
    let mut b = B::default();
    let r1 = b.part("R1", "AAAAAAAA", "RES", 1, ["1", "2"], (0.0, 0.0));
    let sound = b.sheet("Main.SchDoc");
    let bd = board().build();
    let opts = Options::default();
    assert!(map(&[("Main.SchDoc", &sound)], &opts, &bd)
        .warnings()
        .is_empty());
    let mut sheet = sound;
    let id = pin(&sheet, r1, "2");
    let o = &mut sheet.objects[id.0 as usize];
    o.location.x = i64::MAX;
    let m = map(&[("Main.SchDoc", &sheet)], &opts, &bd);
    let [line] = m.warnings() else {
        panic!("{:?}", m.warnings());
    };
    assert!(line.contains("Main.SchDoc: pin 2 of R1"), "{line}");
}

/// Not a check: prints what a probe or Cross Select Mode costs on a large project after an edit of a sheet (compile
/// and mapping) and after an edit of the board (mapping alone).
/// `cargo test --release -p tr-conn --test it measure_the_mapping -- --ignored --nocapture`
#[test]
#[ignore = "measurement"]
fn measure_the_mapping_of_a_large_project() {
    for (sheets, parts) in [(10, 100), (40, 100), (80, 125)] {
        let names: Vec<String> = (0..sheets).map(|s| format!("S{s}.SchDoc")).collect();
        let mut bd = board();
        let docs: Vec<Sheet> = (names.iter().enumerate())
            .map(|(s, name)| {
                let mut b = B::default();
                for i in 0..parts {
                    let (at, uid) = ((0.0, 400.0 * i as f64), format!("P{s:03}{i:04}"));
                    let part = format!("R{}", s * parts + i + 1);
                    b.part(&part, &uid, "RES", 1, ["1", "2"], at);
                    b.wire(&[(300.0, at.1), (600.0, at.1)]);
                    let net = format!("N{}", s * parts + i);
                    b.label(600.0, at.1, &net);
                    let pads = [("1", None), ("2", Some(net.as_str()))];
                    let place = (i as f64, s as f64);
                    bcomp(&mut bd, &part, &format!("\\{uid}"), "R0603", place, &pads);
                }
                b.sheet(name)
            })
            .collect();
        let bd = bd.build();
        let ins: Vec<SheetIn> = (names.iter().zip(&docs))
            .map(|(doc, sheet)| SheetIn { doc, sheet })
            .collect();
        let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1e3;
        let mut best = [f64::MAX; 2];
        for _ in 0..7 {
            let t = std::time::Instant::now();
            let design = compile(&ins, &Options::default());
            best[0] = best[0].min(ms(t));
            let t = std::time::Instant::now();
            let m = CrossMap::build(&design, &bd);
            best[1] = best[1].min(ms(t));
            assert_eq!(m.components_of_part("S0.SchDoc", SchId(0)).len(), 1);
        }
        let [compile, map] = best;
        println!(
            "{} parts on {sheets} sheets: compile {compile:.0} ms, mapping {map:.0} ms",
            sheets * parts
        );
    }
}
