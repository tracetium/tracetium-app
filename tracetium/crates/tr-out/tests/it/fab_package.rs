//! The fabrication package (QUEUE Q-116): the board parameters a maker's order form asks for, computed by ONE
//! function from the model, the file set of the package and its manifest.
use tr_model::{
    mm, Board, BoardBuilder, Hole, Layer, PadShape, Point, Rect, RuleKind, Scope, Side,
};
use tr_out::assembly::Variant;
use tr_out::fab_package::{
    board_parameters, build, manifest_json, BoardParameters, ManifestMeta, ASSEMBLY_DIR, GERBER_DIR,
};

fn p(x: f64, y: f64) -> Point {
    Point::new(mm(x), mm(y))
}

/// 40 × 30 mm, 2 layers, 1.6 mm: R1 (two SMD pads, top), C1 (two SMD pads, bottom), J1 (a through pad 1.8 mm with
/// a 1.0 mm hole and a slot pad), tracks 0.25 mm and 0.15 mm on top, an arc 0.2 mm on the bottom, a via 0.6 / 0.3 mm,
/// Clearance rules 0.2 mm and 0.127 mm (the second one disabled).
fn board() -> BoardBuilder {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(p(10.0, 5.0), p(50.0, 35.0)));
    let (gnd, sig) = (b.net("GND"), b.net("SIG"));
    let r1 = b.add_component("R1", "R0603", p(20.0, 20.0), 0.0, Side::Top);
    b.add_smd_pad(
        Some(r1),
        "1",
        p(19.2, 20.0),
        Layer::Copper(0),
        PadShape::rect(mm(0.9), mm(0.9)),
        Some(gnd),
    );
    b.add_smd_pad(
        Some(r1),
        "2",
        p(20.8, 20.0),
        Layer::Copper(0),
        PadShape::rect(mm(0.9), mm(0.9)),
        Some(sig),
    );
    let c1 = b.add_component("C1", "C0603", p(30.0, 20.0), 0.0, Side::Bottom);
    b.add_smd_pad(
        Some(c1),
        "1",
        p(29.2, 20.0),
        Layer::Copper(1),
        PadShape::rect(mm(0.9), mm(0.9)),
        Some(gnd),
    );
    b.add_smd_pad(
        Some(c1),
        "2",
        p(30.8, 20.0),
        Layer::Copper(1),
        PadShape::rect(mm(0.9), mm(0.9)),
        Some(sig),
    );
    let j1 = b.add_component("J1", "HDR2", p(40.0, 20.0), 0.0, Side::Top);
    b.add_th_pad(
        Some(j1),
        "1",
        p(40.0, 20.0),
        PadShape::round(mm(1.8)),
        Hole::round(mm(1.0), true),
        Some(gnd),
    );
    let mut slot = Hole::round(mm(0.8), true);
    slot.kind = tr_model::HoleKind::Slot {
        length: mm(2.0),
        rotation: 0.0,
    };
    b.add_th_pad(
        Some(j1),
        "2",
        p(40.0, 24.0),
        PadShape::rect(mm(3.0), mm(1.6)),
        slot,
        Some(sig),
    );
    b.add_track(
        Layer::Copper(0),
        p(20.8, 20.0),
        p(25.0, 20.0),
        mm(0.25),
        Some(sig),
    );
    b.add_track(
        Layer::Copper(0),
        p(25.0, 20.0),
        p(25.0, 25.0),
        mm(0.15),
        Some(sig),
    );
    // not copper: a silkscreen line thinner than every track
    b.add_track(
        Layer::Overlay(Side::Top),
        p(18.0, 21.0),
        p(22.0, 21.0),
        mm(0.1),
        None,
    );
    b.add_arc(
        Layer::Copper(1),
        p(30.0, 25.0),
        mm(2.0),
        0.0,
        90.0,
        mm(0.2),
        Some(sig),
    );
    b.add_via(p(25.0, 25.0), mm(0.6), mm(0.3), Some(sig));
    b.add_rule(
        "Clearance",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: mm(0.2) },
    );
    let off = b.add_rule(
        "Tight",
        2,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: mm(0.127) },
    );
    b.rule_mut(off).unwrap().enabled = false;
    b
}

fn all() -> Variant {
    Variant::default()
}

#[test]
fn the_parameters_of_a_board_are_what_its_copper_holes_and_rules_say() {
    let b = board().build();
    let got = board_parameters(&b, &all());
    assert_eq!(
        got,
        BoardParameters {
            copper_layers: 2,
            size: Some((mm(40.0), mm(30.0))),
            thickness: Some(b.stackup().thickness()),
            // the 0.15 mm track; the 0.1 mm silkscreen line is not copper
            min_track_width: Some(mm(0.15)),
            // the enabled rule; the disabled 0.127 mm one does not count
            min_clearance_rule: Some(mm(0.2)),
            // the via's hole
            min_hole: Some(mm(0.3)),
            // the via: (0.6 − 0.3) / 2; J1-1 has (1.8 − 1.0) / 2, the slot pad (1.6 − 0.8) / 2
            min_annular_ring: Some(mm(0.15)),
            holes: 3,
            slots: 1,
            vias: 1,
            components: (2, 1),
            smd_pads: (2, 2),
        }
    );
    assert!(
        got.thickness.unwrap() >= mm(1.6),
        "the stack is at least its core"
    );
}

#[test]
fn what_a_board_does_not_have_is_none_not_a_guess() {
    // an empty two-layer board whose stack says no thickness
    let b = Board::builder(2, 0).build();
    assert_eq!(b.stackup().thickness(), 0);
    let got = board_parameters(&b, &all());
    assert_eq!(
        got,
        BoardParameters {
            copper_layers: 2,
            ..Default::default()
        }
    );
    assert_eq!(
        (
            got.size,
            got.thickness,
            got.min_track_width,
            got.min_clearance_rule
        ),
        (None, None, None, None)
    );
    assert_eq!((got.min_hole, got.min_annular_ring), (None, None));
}

#[test]
fn a_part_the_variant_leaves_out_is_not_counted_and_not_in_the_assembly_files() {
    let b = board().build();
    let mut v = Variant::default();
    v.not_fitted.insert("C1".into());
    let got = board_parameters(&b, &v);
    assert_eq!((got.components, got.smd_pads), ((2, 0), (2, 0)));
    // the board itself is the same board: copper and holes do not depend on what is fitted
    let whole = board_parameters(&b, &all());
    assert_eq!(
        (got.min_track_width, got.min_hole, got.holes, got.size),
        (
            whole.min_track_width,
            whole.min_hole,
            whole.holes,
            whole.size
        )
    );
    let pkg = build(&b, &v, &Default::default(), &Default::default());
    let text = |name: &str| {
        String::from_utf8_lossy(&pkg.files.iter().find(|f| f.name == name).unwrap().bytes)
            .to_string()
    };
    let pnp = text("assembly/pick_place.csv");
    assert!(pnp.contains("R1") && !pnp.contains("C1"), "{pnp}");
    assert_eq!(pkg.parameters, got);
}

#[test]
fn the_package_holds_every_layer_the_drill_files_the_job_file_and_the_assembly_files() {
    let b = board().build();
    let pkg = build(&b, &all(), &Default::default(), &Default::default());
    let names: Vec<&str> = pkg.files.iter().map(|f| f.name.as_str()).collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted, "sorted by name");
    for want in [
        "gerber/copper_l1.gbr",
        "gerber/copper_l2.gbr",
        "gerber/mask_top.gbr",
        "gerber/mask_bot.gbr",
        "gerber/paste_top.gbr",
        "gerber/paste_bot.gbr",
        "gerber/silk_top.gbr",
        "gerber/silk_bot.gbr",
        "gerber/profile.gbr",
        "assembly/bom.csv",
        "assembly/pick_place.csv",
    ] {
        assert!(names.contains(&want), "{want} missing in {names:?}");
    }
    // the set of the single output command, file for file, under gerber/ – and its job file
    let set = tr_out::fabrication_set(&b, &Default::default());
    for f in &set {
        let mine = pkg
            .files
            .iter()
            .find(|x| x.name == format!("{GERBER_DIR}/{}", f.name))
            .unwrap_or_else(|| panic!("{} missing", f.name));
        assert_eq!(
            mine.bytes, f.bytes,
            "{} is the output command's file",
            f.name
        );
    }
    assert!(
        names
            .iter()
            .any(|n| n.starts_with("gerber/") && n.ends_with(".drl")),
        "{names:?}"
    );
    assert!(
        names
            .iter()
            .any(|n| n.starts_with("gerber/") && n.ends_with(".gbrjob")),
        "{names:?}"
    );
    assert_eq!(pkg.files.len(), set.len() + 3);
    assert_eq!(
        pkg.files
            .iter()
            .filter(|f| f.name.starts_with(&format!("{ASSEMBLY_DIR}/")))
            .count(),
        2
    );
    assert_eq!(
        pkg.bytes(),
        pkg.files.iter().map(|f| f.bytes.len()).sum::<usize>()
    );
    assert_eq!(pkg.parameters, board_parameters(&b, &all()));
}

/// A test digest: the caller owns the hash function.
fn digest(b: &[u8]) -> String {
    format!(
        "len{}sum{}",
        b.len(),
        b.iter().map(|x| *x as u64).sum::<u64>()
    )
}

#[test]
fn the_manifest_names_the_parameters_and_every_file_with_its_size_and_digest() {
    let b = board().build();
    let pkg = build(&b, &all(), &Default::default(), &Default::default());
    let meta = ManifestMeta {
        generator: "Tracetium 0.0.0",
        project: "Demo \"A\"",
        board: "Demo.PcbDoc",
        variant: "",
        quantity: 5,
        bom_source: Default::default(),
    };
    let m = manifest_json(&pkg, &meta, &digest);
    assert_eq!(m, manifest_json(&pkg, &meta, &digest), "deterministic");
    // the other source of the bill of materials is named as such (Q-149)
    let sch = ManifestMeta {
        bom_source: tr_out::fab_package::BomSource::Schematic,
        ..meta.clone()
    };
    assert!(manifest_json(&pkg, &sch, &digest).contains("\"bom_source\": \"schematic\","));
    for want in [
        "\"bom_source\": \"board\",",
        "\"schema\": 1,",
        "\"generator\": \"Tracetium 0.0.0\",",
        "\"project\": \"Demo \\\"A\\\"\",",
        "\"board\": \"Demo.PcbDoc\",",
        "\"variant\": \"\",",
        "\"quantity\": 5,",
        "\"copper_layers\": 2,",
        "\"board_width_mm\": 40.0000,",
        "\"board_height_mm\": 30.0000,",
        "\"min_track_width_mm\": 0.1500,",
        "\"min_clearance_rule_mm\": 0.2000,",
        "\"min_hole_mm\": 0.3000,",
        "\"min_annular_ring_mm\": 0.1500,",
        "\"holes\": 3,",
        "\"slots\": 1,",
        "\"vias\": 1,",
        "\"components_top\": 2,",
        "\"components_bottom\": 1,",
        "\"smd_pads_top\": 2,",
        "\"smd_pads_bottom\": 2\n",
    ] {
        assert!(m.contains(want), "{want} not in\n{m}");
    }
    for f in &pkg.files {
        let row = format!(
            "{{\"name\": \"{}\", \"bytes\": {}, \"sha256\": \"{}\"}}",
            f.name,
            f.bytes.len(),
            digest(&f.bytes)
        );
        assert!(m.contains(&row), "{row} not in\n{m}");
    }
    assert_eq!(m.matches("{\"name\": ").count(), pkg.files.len());
    // balanced and closed: a JSON reader of the window's tests parses it (tr-ui); here the shape
    assert!(m.starts_with("{\n") && m.ends_with("}\n"));
    assert_eq!(m.matches('{').count(), m.matches('}').count());
    assert_eq!(m.matches('[').count(), m.matches(']').count());
    // a board that says nothing writes null, never 0
    let empty = build(
        &Board::builder(2, 0).build(),
        &all(),
        &Default::default(),
        &Default::default(),
    );
    let m = manifest_json(&empty, &meta, &digest);
    for want in [
        "\"board_width_mm\": null,",
        "\"thickness_mm\": null,",
        "\"min_track_width_mm\": null,",
        "\"min_clearance_rule_mm\": null,",
        "\"min_hole_mm\": null,",
        "\"min_annular_ring_mm\": null,",
    ] {
        assert!(m.contains(want), "{want} not in\n{m}");
    }
}

#[test]
fn what_a_file_format_could_not_represent_is_carried_into_the_manifest() {
    let b = board().build();
    let mut pkg = build(&b, &all(), &Default::default(), &Default::default());
    assert!(
        manifest_json(&pkg, &ManifestMeta::default(), &digest).contains("\"not_represented\": []")
    );
    pkg.files[0].skipped.push(("objects a test cannot draw", 3));
    let name = pkg.files[0].name.clone();
    let m = manifest_json(&pkg, &ManifestMeta::default(), &digest);
    assert!(
        m.contains(&format!(
            "{{\"file\": \"{name}\", \"what\": \"objects a test cannot draw\", \"count\": 3}}"
        )),
        "{m}"
    );
}

/// Q-149: a clearance rule's per object-kind table is part of what the design allows – a pair's value replaces the
/// rule's gap for that pair of kinds.
#[test]
fn the_smallest_clearance_reads_the_per_kind_table_of_an_enabled_rule() {
    let table = |b: &mut BoardBuilder, name: &str, gaps: &[f64]| {
        b.add_rule(
            name,
            1,
            Scope::All,
            Scope::All,
            RuleKind::ClearanceObjects {
                pairs: gaps
                    .iter()
                    .map(|g| ("Track".to_string(), "SMDPad".to_string(), mm(*g)))
                    .collect(),
            },
        )
    };
    // the rule allows 0.2 mm, its table 0.1 mm between a track and an SMD pad (and more elsewhere)
    let mut b = board();
    table(&mut b, "Clearance", &[0.25, 0.1, 0.3]);
    let got = board_parameters(&b.build(), &all());
    assert_eq!(got.min_clearance_rule, Some(mm(0.1)));
    // a table with larger values only: the rule's own gap stays the smallest
    let mut b = board();
    table(&mut b, "Clearance", &[0.25, 0.3]);
    assert_eq!(
        board_parameters(&b.build(), &all()).min_clearance_rule,
        Some(mm(0.2))
    );
    // the table of the DISABLED rule (0.127 mm, "Tight") counts as little as the rule does
    let mut b = board();
    let t = table(&mut b, "Tight", &[0.05]);
    b.rule_mut(t).unwrap().enabled = false;
    assert_eq!(
        board_parameters(&b.build(), &all()).min_clearance_rule,
        Some(mm(0.2))
    );
    // … also when only the table's own flag says enabled, and a table without any rule of its name
    let mut b = board();
    table(&mut b, "Tight", &[0.05]);
    table(&mut b, "Nobody", &[0.04]);
    assert_eq!(
        board_parameters(&b.build(), &all()).min_clearance_rule,
        Some(mm(0.2))
    );
    // a value 0 in the table is "not set", never the smallest clearance
    let mut b = board();
    table(&mut b, "Clearance", &[0.0]);
    assert_eq!(
        board_parameters(&b.build(), &all()).min_clearance_rule,
        Some(mm(0.2))
    );
}

#[test]
fn a_part_is_placed_at_the_centre_of_its_pads_like_in_the_pick_and_place_output() {
    let mut b = board();
    // a connector whose reference point is its first pin: pads at x = 20, 24 and 28 mm
    let j = b.add_component("J9", "HDR3", Point::mm(20.0, 9.0), 0.0, Side::Top);
    for (pin, x) in [("1", 20.0), ("2", 24.0), ("3", 28.0)] {
        let land = PadShape::rect(mm(1.0), mm(2.0));
        b.add_smd_pad(
            Some(j),
            pin,
            Point::mm(x, 9.0),
            Layer::Copper(0),
            land,
            None,
        );
    }
    // a part without pads stays where it is
    b.add_component("M9", "MARK", Point::mm(7.0, 8.0), 0.0, Side::Top);
    b.origin(Point::mm(25.4, -12.7));
    let b = b.build();
    let pkg = build(&b, &all(), &Default::default(), &Default::default());
    let file = pkg
        .files
        .iter()
        .find(|f| f.name == "assembly/pick_place.csv");
    let csv = String::from_utf8(file.unwrap().bytes.clone()).unwrap();
    assert!(csv.contains("J9,,HDR3,Top,24.0000,9.0000,"), "{csv}");
    assert!(csv.contains("M9,,MARK,Top,7.0000,8.0000,"), "{csv}");
}

#[test]
fn the_centre_of_a_part_turns_with_it() {
    // a SOT-23 with its reference in the middle: the box of its pads in the axes of the board is off at 30° and 45°
    for side in [Side::Top, Side::Bottom] {
        for turn in [0.0, 30.0, 45.0, 90.0, 180.0, 270.0, 317.5] {
            let mut b = board();
            let q = b.add_component("Q9", "SOT23", Point::mm(20.0, 9.0), turn, side);
            let (sin, cos) = f64::to_radians(turn).sin_cos();
            let layer = Layer::Copper(if side == Side::Top { 0 } else { 1 });
            for (pin, x, y) in [("1", -0.95, -1.0), ("2", 0.95, -1.0), ("3", 0.0, 1.0)] {
                let at = Point::mm(20.0 + x * cos - y * sin, 9.0 + x * sin + y * cos);
                let land = PadShape::rect(mm(0.6), mm(0.9));
                b.add_smd_pad(Some(q), pin, at, layer, land, None);
            }
            let pkg = build(&b.build(), &all(), &Default::default(), &Default::default());
            let mut files = pkg.files.iter();
            let file = files.find(|f| f.name == "assembly/pick_place.csv");
            let csv = String::from_utf8(file.unwrap().bytes.clone()).unwrap();
            let line = csv.lines().find(|l| l.starts_with("Q9,")).unwrap();
            assert!(line.contains(",20.0000,9.0000,"), "{side:?} {turn}: {line}");
        }
    }
}
