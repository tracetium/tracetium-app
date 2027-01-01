//! A fabrication set as a viewer needs it: what every file is and where that comes from, tables, queries and gaps;
//! plain Gerber, a drill file without its header and damaged files.

use crate::common::{p, MM, UM};
use tr_check::fab::{build_fab_board, image_area, image_shapes, read_fab};
use tr_check::fab_view_data::{
    read_fab_set, FabContent, FabFunction, FabKind, FabObject, FabSet, FunctionSource,
};
use tr_model::{
    Board, BoardBuilder, Contour, CopperKind, Hole, HoleKind, Layer, PadShape, Point, PourSettings,
    Rect, Shape, Side, StackEntry, Stackup,
};
use tr_out::gerber::GerberOptions;

type Files = Vec<(String, Vec<u8>)>;
const TOP: Layer = Layer::Copper(0);
const SILK: Layer = Layer::Overlay(Side::Top);

/// Two tracks 0.2 mm apart, pads of a part, a slot, vias, a stored pour with a hole around a foreign pad, a legend.
fn board() -> Board {
    let mut b = BoardBuilder::new(2, 1_600 * UM);
    b.outline(Contour::rect(Rect::new(p(0, 0), p(40_000, 30_000))));
    let (a, c, gnd) = (b.net("A"), b.net("C"), b.net("GND"));
    b.add_track(TOP, p(2_000, 2_000), p(10_000, 2_000), 200 * UM, Some(a));
    b.add_track(TOP, p(2_000, 2_400), p(10_000, 2_400), 200 * UM, Some(c));
    b.add_arc(TOP, p(30_000, 5_000), 2 * MM, 0.0, 90.0, 200 * UM, Some(c));
    let u1 = b.add_component("U1", "X", p(10_000, 10_000), 0.0, Side::Top);
    let rect = PadShape::rect(MM, 600 * UM);
    b.add_smd_pad(Some(u1), "1", p(8_000, 10_000), TOP, rect.clone(), Some(a));
    let turned = b.add_smd_pad(Some(u1), "2", p(12_000, 10_000), TOP, rect, Some(c));
    b.pad_mut(turned).unwrap().rotation = 30.0;
    let j1 = b.add_component("J1", "X", p(25_000, 20_000), 0.0, Side::Top);
    let mut slot = Hole::round(800 * UM, true);
    slot.kind = HoleKind::Slot {
        length: 2 * MM,
        rotation: 0.0,
    };
    let land = PadShape::rect(2_600 * UM, 1_500 * UM);
    b.add_th_pad(Some(j1), "1", p(25_000, 20_000), land, slot, Some(gnd));
    b.add_via(p(5_000, 20_000), 600 * UM, 300 * UM, Some(gnd));
    b.add_via(p(7_000, 20_000), 600 * UM, 300 * UM, Some(a));
    b.add_via(p(9_000, 20_000), 700 * UM, 400 * UM, Some(c));
    // a pour whose hole keeps 0.25 mm from the via of net A
    let square = |x0, y0, x1, y1| Contour::rect(Rect::new(p(x0, y0), p(x1, y1)));
    let mut fill = Shape::new(square(4_000, 15_000, 12_000, 25_000));
    fill.holes.push(square(6_450, 19_450, 7_550, 20_550));
    fill.holes.push(square(8_400, 19_400, 9_600, 20_600));
    let pg = b.add_polygon(
        "GND",
        TOP,
        fill.outer.clone(),
        Some(gnd),
        PourSettings::default(),
    );
    b.polygon_mut(pg).unwrap().fill = Some(vec![fill]);
    b.add_track(SILK, p(20_000, 25_000), p(24_000, 25_000), 200 * UM, None);
    b.build()
}

fn files_of(b: &Board, attributes: bool) -> Files {
    files_with(
        b,
        &GerberOptions {
            attributes,
            ..Default::default()
        },
    )
}

fn files_with(b: &Board, opts: &GerberOptions) -> Files {
    let mut files = tr_out::fabrication_set(b, opts);
    files.push(tr_out::gbrjob::gerber_job(b, &files, opts));
    files.into_iter().map(|f| (f.name, f.bytes)).collect()
}

fn without_job(files: &Files) -> Files {
    let mut v = files.clone();
    v.retain(|f| !f.0.ends_with(".gbrjob"));
    v
}

fn index(set: &FabSet, name: &str) -> usize {
    set.files.iter().position(|f| f.name == name).unwrap()
}

fn whats(set: &FabSet) -> Vec<String> {
    (0..set.files.len())
        .map(|i| format!("{}: {}", set.files[i].name, set.what(i)))
        .collect()
}

fn all(_: usize) -> bool {
    true
}

const WHAT: [&str; 14] = [
    "copper_l1.gbr: copper L1",
    "copper_l2.gbr: copper L2",
    "drill_npth.drl: drill non-plated L1–L2",
    "drill_pth.drl: drill plated L1–L2",
    "drillguide.gbr: not used: drill map",
    "drillmap.gbr: not used: not a layer the check uses",
    "mask_bot.gbr: solder mask bottom",
    "mask_top.gbr: solder mask top",
    "paste_bot.gbr: not used: paste",
    "paste_top.gbr: not used: paste",
    "profile.gbr: board outline",
    "silk_bot.gbr: legend bottom",
    "silk_top.gbr: legend top",
    "fabrication.gbrjob: Gerber job",
];

/// Q-435: the files with the usual extensions are the same layers, by the attributes, by the job file and by the name
/// alone.
#[test]
fn files_with_the_usual_extensions_are_read_as_the_same_layers() {
    let b = board();
    let names = [
        ("copper_l1.gbr", "GTL"),
        ("copper_l2.gbr", "GBL"),
        ("drillguide.gbr", "GG1"),
        ("drillmap.gbr", "GD1"),
        ("mask_bot.gbr", "GBS"),
        ("mask_top.gbr", "GTS"),
        ("paste_bot.gbr", "GBP"),
        ("paste_top.gbr", "GTP"),
        ("profile.gbr", "GKO"),
        ("silk_bot.gbr", "GBO"),
        ("silk_top.gbr", "GTO"),
    ];
    let mut want: Vec<String> = WHAT.iter().map(|w| w.to_string()).collect();
    for (old, ext) in names {
        let w = want.iter_mut().find(|w| w.starts_with(old)).unwrap();
        *w = w.replace(old, &format!("Main.{ext}"));
    }
    want.sort();
    for attributes in [true, false] {
        let files = files_with(
            &b,
            &GerberOptions {
                attributes,
                names: tr_out::gerber_names::GerberNames::with_extensions("Main"),
                ..Default::default()
            },
        );
        let mut got = whats(&read_fab_set(&files));
        got.sort();
        assert_eq!(got, want);
        let mut got = whats(&read_fab_set(&without_job(&files)));
        got.sort();
        let job = "fabrication.gbrjob: Gerber job";
        let want: Vec<&String> = want.iter().filter(|w| *w != job).collect();
        assert_eq!(got.iter().collect::<Vec<_>>(), want);
    }
}

#[test]
fn every_file_says_what_it_is_from_attributes_job_file_or_name() {
    let b = board();
    let x2 = read_fab_set(&files_of(&b, true));
    assert_eq!(whats(&x2), WHAT);
    assert_eq!((x2.copper_count(), x2.thickness), (2, Some(1_600 * UM)));
    assert!(x2.files.iter().all(|f| f.notes.is_empty()));
    let source = |s: &FabSet, name: &str| s.files[index(s, name)].source;
    assert_eq!(source(&x2, "mask_top.gbr"), FunctionSource::Attribute);
    // without attributes the job file says it, without the job file the name
    let plain = files_of(&b, false);
    let job = read_fab_set(&plain);
    assert_eq!(whats(&job), WHAT);
    assert_eq!(source(&job, "mask_top.gbr"), FunctionSource::JobFile);
    let named = read_fab_set(&without_job(&plain));
    assert_eq!(whats(&named), WHAT[..13]);
    assert_eq!(source(&named, "mask_top.gbr"), FunctionSource::Name);
    // a layer list starts with the top legend and ends with what is no layer
    let order: Vec<&str> = x2
        .stack_order()
        .iter()
        .map(|&i| x2.files[i].name.as_str())
        .collect();
    assert_eq!(
        order[..5],
        [
            "silk_top.gbr",
            "paste_top.gbr",
            "mask_top.gbr",
            "copper_l1.gbr",
            "copper_l2.gbr"
        ]
    );
    assert_eq!(
        order[5..9],
        [
            "mask_bot.gbr",
            "paste_bot.gbr",
            "silk_bot.gbr",
            "profile.gbr"
        ]
    );
    assert_eq!(order[13], "fabrication.gbrjob");
}

/// PR 50 r1-1: plain Gerber with the usual extensions and no job file or drill span: the `.GBL` lies below the inner
/// layers `.G1` and `.G2`, so the set has 4 copper layers and the bottom is L4, not a second L3.
#[test]
fn a_bottom_layer_by_extension_lies_below_the_inner_layers() {
    let mut b = BoardBuilder::new(4, 1_600 * UM);
    b.outline(Contour::rect(Rect::new(p(0, 0), p(40_000, 30_000))));
    for l in 0..4u8 {
        let y = 2_000 + i64::from(l) * 2_000;
        b.add_track(Layer::Copper(l), p(2_000, y), p(10_000, y), 200 * UM, None);
    }
    let files = files_with(
        &b.build(),
        &GerberOptions {
            attributes: false,
            names: tr_out::gerber_names::GerberNames::with_extensions("Plain4"),
            ..Default::default()
        },
    );
    let mut plain = without_job(&files);
    plain.retain(|f| !f.0.ends_with(".drl"));
    let set = read_fab_set(&plain);
    let (g2, gbl) = (index(&set, "Plain4.G2"), index(&set, "Plain4.GBL"));
    assert_eq!(
        (set.copper_count(), set.what(g2), set.what(gbl)),
        (4, "copper L3".to_string(), "copper L4".to_string())
    );
    let built = build_fab_board(&set, MM).unwrap();
    assert_eq!(built.board.copper_count(), 4);
}

/// Minimal plain Gerber containing one horizontal 0.2 mm copper track without X2 attributes.
fn plain_track(name: &str, y_mm: usize) -> (String, Vec<u8>) {
    let y = y_mm * 1_000_000;
    let body = format!(
        "%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.2*%\nD10*\nX1000000Y{y}D02*\nX5000000Y{y}D01*\nM02*\n"
    );
    (name.into(), body.into_bytes())
}

/// PR 50 r2-1: a valid 64-layer plain set (`.GTL`, `.G1`..`.G62`, `.GBL`) builds normally, while
/// a set implying 65 layers by name (`.G63` + `.GBL` or `copper_l64.gbr` + `.GBL`) reports an
/// error instead of panicking on geometry bit masks. Manual assignment to Copper(63) stays 64.
#[test]
fn an_inferred_layer_count_above_64_is_reported_not_panicked() {
    let mut valid = vec![plain_track("Probe.GTL", 1)];
    for i in 1..63u8 {
        valid.push(plain_track(&format!("Probe.G{i}"), usize::from(i) + 1));
    }
    valid.push(plain_track("Probe.GBL", 64));
    let set64 = read_fab_set(&valid);
    assert_eq!(set64.copper_count(), 64);
    assert_eq!(set64.what(63), "copper L64");
    let built64 = build_fab_board(&set64, MM).unwrap();
    assert_eq!(built64.board.copper_count(), 64);
    let mut layers: Vec<u8> = built64
        .board
        .tracks()
        .iter()
        .map(|t| match t.layer {
            Layer::Copper(i) => i,
            other => panic!("expected copper layer, got {other:?}"),
        })
        .collect();
    layers.sort();
    assert_eq!(layers, (0..64).collect::<Vec<_>>());

    let over_ext = read_fab_set(&[plain_track("Probe.G63", 1), plain_track("Probe.GBL", 2)]);
    assert_eq!(over_ext.copper_count(), 65);
    let err = build_fab_board(&over_ext, MM).unwrap_err();
    assert!(err.contains("65") && err.contains("64"), "{err}");

    let over_stem = read_fab_set(&[
        plain_track("copper_l64.gbr", 1),
        plain_track("Probe.GBL", 2),
    ]);
    assert!(build_fab_board(&over_stem, MM).is_err());

    let mut manual = over_ext.clone();
    assert!(manual.set_function(0, FabFunction::Copper(63)));
    assert_eq!(manual.copper_count(), 64);
    assert_eq!(
        build_fab_board(&manual, MM).unwrap().board.copper_count(),
        64
    );
}

#[test]
fn plain_gerber_gives_the_same_layers_and_nets_from_touching_copper() {
    let b = board();
    let (x2, plain) = (files_of(&b, true), files_of(&b, false));
    let (sx, sp) = (read_fab_set(&x2), read_fab_set(&plain));
    for (f, g) in sx.files.iter().zip(&sp.files) {
        let (Some(i), Some(j)) = (f.image(), g.image()) else {
            continue;
        };
        assert_eq!(image_shapes(i, UM), image_shapes(j, UM), "{}", f.name);
        assert!(!i.negative || f.unused_reason().is_none());
    }
    let (bx, bp) = (read_fab(&x2, MM).unwrap(), read_fab(&plain, MM).unwrap());
    assert!(!bx.nets_from_copper && bp.nets_from_copper);
    let counts = |b: &Board| {
        (
            b.tracks().len(),
            b.pads().len() + b.vias().len(),
            b.regions().len(),
        )
    };
    assert_eq!(counts(&bx.board).0, counts(&bp.board).0);
    assert_eq!(counts(&bx.board).1, counts(&bp.board).1);
    // the via of GND lies in the pour of GND: one net; the via of A stands free in its hole
    let net_at = |x| {
        bp.board
            .vias()
            .iter()
            .find(|v| v.position == p(x, 20_000))
            .unwrap()
            .net
    };
    assert!(net_at(5_000).is_some() && net_at(5_000) != net_at(7_000));
}

/// The drill file without everything up to the `%` that ends its header.
fn headerless(files: &mut Files) {
    let f = files.iter_mut().find(|f| f.0 == "drill_pth.drl").unwrap();
    let text = String::from_utf8(f.1.clone()).unwrap();
    f.1 = text.split_once("%\n").unwrap().1.as_bytes().to_vec();
}

#[test]
fn a_drill_file_without_header_keeps_every_hole_and_no_diameter_is_invented() {
    let b = board();
    let full = files_of(&b, true);
    let mut cut = full.clone();
    headerless(&mut cut);
    let (sf, sc) = (read_fab_set(&full), read_fab_set(&cut));
    let i = index(&sf, "drill_pth.drl");
    let uses = |s: &FabSet| -> Vec<_> {
        let t = s.drill_table(i);
        t.iter().map(|r| (r.tool, r.holes, r.slots)).collect()
    };
    assert_eq!(uses(&sf), [(1, 2, 0), (2, 1, 0), (3, 0, 1)]);
    assert_eq!(uses(&sf), uses(&sc));
    assert!(sf.drill_table(i).iter().all(|r| r.diameter.is_some()));
    assert!(sc.drill_table(i).iter().all(|r| r.diameter.is_none()));
    assert_eq!(
        sc.files[i].notes,
        [
            "tool T1 diameter unknown (2 hits)",
            "tool T2 diameter unknown (1 hit)",
            "tool T3 diameter unknown (1 hit)",
            "units / format assumed (inch, 2.4 TZ)",
        ]
    );
    // a hole without a diameter is found at its centre (inches are assumed: 5 mm became 5 inch)
    let at = tr_model::Point::new(tr_model::units::inch(5.0), tr_model::units::inch(20.0));
    let hit = &sc.query_at(at, 0, &all)[0];
    assert_eq!(
        (hit.kind, hit.code, hit.diameter),
        (FabKind::Hole, Some(1), None)
    );
    // where the edge of such a hole is, no file says: no distance, not that of a hole of size zero
    let hole = |set: &FabSet, index| {
        let o = FabObject { file: i, index };
        set.edge_clearance(o, FabObject { file: i, index: 1 })
    };
    assert!(hole(&sf, 0).is_some_and(|g| g.distance > 0));
    assert_eq!((hole(&sc, 0), hole(&sc, 1)), (None, None));
    let copper = FabObject {
        file: index(&sc, "copper_l1.gbr"),
        index: 0,
    };
    assert_eq!(sc.edge_clearance(copper, hit.object), None);
    assert_eq!(sc.edge_clearance(hit.object, copper), None);
    // the check gets no hole and says so once
    let fab = read_fab(&cut, MM).unwrap();
    assert_eq!(fab.board.vias().len(), 0);
    let said = "drill_pth.drl: 4 hole(s) with unknown tool diameter skipped in DFM drill checks";
    assert_eq!(
        fab.notes.iter().filter(|n| *n == said).count(),
        1,
        "{:?}",
        fab.notes
    );
    assert!(fab
        .notes
        .iter()
        .any(|n| n.contains("units / format assumed")));
}

#[test]
fn the_function_of_a_file_can_be_changed_and_the_board_built_again() {
    let mut files = without_job(&files_of(&board(), false));
    for f in &mut files {
        if f.0 == "copper_l1.gbr" {
            f.0 = "front.gbr".into();
        }
    }
    let mut set = read_fab_set(&files);
    let front = index(&set, "front.gbr");
    let why = "not used: no file function and an unknown extension";
    assert_eq!(set.what(front), why);
    let before = build_fab_board(&set, MM).unwrap();
    assert!(set.set_function(front, FabFunction::Copper(0)));
    assert_eq!(set.files[front].source, FunctionSource::Manual);
    let after = build_fab_board(&set, MM).unwrap();
    assert!(after.board.tracks().len() > before.board.tracks().len());
    assert_eq!(after.board.copper_count(), 2);
    set.reset_function(front);
    assert_eq!(set.what(front), why);
    // the bottom copper follows the number of layers
    let bottom = index(&set, "copper_l2.gbr");
    assert!(set.set_function(bottom, FabFunction::CopperBottom));
    assert!(set.set_function(front, FabFunction::Copper(4)));
    assert_eq!(
        (set.copper_count(), set.what(bottom)),
        (5, "copper L5".into())
    );
    // a layer file is no drill file and the other way round
    let drill = index(&set, "drill_pth.drl");
    let npth = FabFunction::Drill {
        plated: false,
        span: None,
    };
    assert!(!set.set_function(front, npth) && !set.set_function(drill, FabFunction::Profile));
    assert!(set.set_function(drill, npth));
    let fab = build_fab_board(&set, MM).unwrap();
    assert!(fab.board.vias().is_empty());
    assert!(!set.set_function(front, FabFunction::Copper(64)));
    assert!(!set.set_function(99, FabFunction::Profile));
}

#[test]
fn a_click_names_aperture_size_net_pin_and_component() {
    let set = read_fab_set(&files_of(&board(), true));
    let copper = index(&set, "copper_l1.gbr");
    let on_copper = |i| i == copper;
    let hits = set.query_at(p(8_300, 10_100), 0, &on_copper);
    assert_eq!(hits.len(), 1, "{hits:?}");
    let h = &hits[0];
    let form = h.form.as_ref().unwrap();
    assert_eq!((h.kind, h.at), (FabKind::Flash, p(8_000, 10_000)));
    assert_eq!(
        (form.shape.as_str(), form.size),
        ("rectangle", (MM, 600 * UM))
    );
    assert_eq!(h.net.as_deref(), Some("A"));
    assert_eq!(h.pin, Some(("U1".into(), "1".into())));
    assert_eq!(h.component.as_deref(), Some("U1"));
    assert_eq!(h.function.as_deref(), Some("SMDPad,CuDef"));
    let row = set
        .aperture_table(copper)
        .into_iter()
        .find(|r| Some(r.code) == h.code)
        .unwrap();
    assert_eq!((&row.form, row.uses), (form, 1));
    // beside the pad there is nothing, within the reach of the click there is
    assert!(set.query_at(p(8_510, 10_000), 0, &on_copper).is_empty());
    assert_eq!(set.query_at(p(8_510, 10_000), 11 * UM, &on_copper).len(), 1);
    // the turned pad: its size is that of the pad, its outline is turned
    let h = &set.query_at(p(12_390, 10_250), 0, &on_copper)[0];
    let form = h.form.as_ref().unwrap();
    assert_eq!((form.size, form.rotation), ((MM, 600 * UM), 30.0));
    assert!(set.query_at(p(12_450, 9_800), 0, &on_copper).is_empty());
    // every object of the net, on every file
    let net = set.net_objects("A");
    assert!(net.iter().any(|o| o.file == copper) && net.iter().any(|o| o.file != copper));
    assert!(set.net_objects("").is_empty() && set.net_objects("B").is_empty());
    // the via in the pour: its land, the pour around it, then the hole
    let drill = index(&set, "drill_pth.drl");
    let shown = |i| i == copper || i == drill;
    let hits = set.query_at(p(5_000, 20_000), 0, &shown);
    let kinds: Vec<FabKind> = hits.iter().map(|h| h.kind).collect();
    assert_eq!(kinds, [FabKind::Flash, FabKind::Region, FabKind::Hole]);
    // in the clearance around the foreign via the pour is cut away
    assert!(set.query_at(p(7_400, 20_000), 0, &on_copper).is_empty());
}

fn object_at(set: &FabSet, name: &str, x: i64, y: i64) -> FabObject {
    let i = index(set, name);
    set.query_at(p(x, y), 0, &|f| f == i)[0].object
}

#[test]
fn gaps_are_exact_to_a_micrometre_and_see_what_is_cut_away() {
    let set = read_fab_set(&files_of(&board(), true));
    let cu = |x, y| object_at(&set, "copper_l1.gbr", x, y);
    let gap = |a, b| set.edge_clearance(a, b).unwrap();
    let near = |v: i64, want: i64| assert!((v - want * UM).abs() <= UM, "{v} is not {want} µm");
    // the two tracks
    let g = gap(cu(5_000, 2_000), cu(5_000, 2_400));
    assert_eq!(g.distance, 200 * UM);
    let (a, b) = g.ends.unwrap();
    assert_eq!((a.y, b.y), (2_100 * UM, 2_300 * UM));
    // pad edge to track, end of the arc to end of the track
    near(gap(cu(8_000, 10_000), cu(5_000, 2_400)).distance, 7_200);
    near(
        gap(cu(32_000, 5_000), cu(5_000, 2_000)).distance,
        ((20_000f64.powi(2) + 5_000f64.powi(2)).sqrt() - 200.0) as i64,
    );
    // the pour is cut back around the via of the other net, and touches its own
    let pour = cu(11_000, 16_000);
    let g = gap(pour, cu(7_000, 20_000));
    near(g.distance, 250);
    let g = gap(pour, cu(5_000, 20_000));
    assert_eq!((g.distance, g.ends), (0, None));
    // hole wall to hole wall
    let hole = |x| object_at(&set, "drill_pth.drl", x, 20_000);
    near(gap(hole(5_000), hole(7_000)).distance, 1_700);
    // a file that is no layer has no objects
    let none = FabObject {
        file: index(&set, "fabrication.gbrjob"),
        index: 0,
    };
    assert_eq!(set.edge_clearance(none, pour), None);
    // centres
    let snap = |x, y| set.snap_centre(p(x, y), 300 * UM, &all);
    assert_eq!(snap(8_200, 10_100), Some(p(8_000, 10_000)));
    assert_eq!(snap(10_100, 2_050), Some(p(10_000, 2_000)));
    assert_eq!(snap(18_000, 10_000), None);
}

/// Copper that a later clear object (`%LPC*%`) erased is not found within the reach of a click and not snapped to; what
/// is left of an object is.
#[test]
fn erased_copper_is_neither_found_nor_snapped_to() {
    let gerber = "%TF.FileFunction,Copper,L1,Top*%\n%FSLAX46Y46*%\n%MOMM*%\n\
        %ADD10C,1.0*%\n%ADD11C,1.2*%\n%ADD12C,0.4*%\n%LPD*%\nG01*\n\
        D10*\nX0Y0D03*\nX5000000Y0D03*\nX10000000Y0D03*\n\
        D12*\nX20000000Y0D02*\nX24000000Y0D01*\n\
        %LPC*%\nD11*\nX0Y0D03*\nX20000000Y0D03*\nD12*\nX10000000Y0D03*\n\
        G36*\nX5000000Y-1000000D02*\nX6000000Y-1000000D01*\nX6000000Y1000000D01*\nX5000000Y1000000D01*\n\
        X5000000Y-1000000D01*\nG37*\n%LPD*%\nD12*\nX0Y3000000D03*\nM02*\n";
    let set = read_fab_set(&[("a.gtl".into(), gerber.as_bytes().to_vec())]);
    assert_eq!(set.files[0].notes, Vec::<String>::new());
    let find = |x, y, reach: i64| -> Vec<tr_model::Point> {
        let hits = set.query_at(p(x, y), reach * UM, &all);
        hits.iter().map(|h| h.at).collect()
    };
    // erased completely: nothing at any reach, beside the eraser or in it
    for (x, reach) in [
        (0, 0),
        (0, 700),
        (610, 0),
        (610, 50),
        (610, 300),
        (450, 500),
    ] {
        assert!(find(x, 0, reach).is_empty(), "{x} / {reach}");
    }
    // the right half erased: the left half is within reach from 100 µm, not from 50
    assert_eq!(find(4_800, 0, 0), [p(5_000, 0)]);
    assert!(find(5_100, 0, 50).is_empty());
    assert_eq!(find(5_100, 0, 150), [p(5_000, 0)]);
    // a ring is left
    assert!(find(10_000, 0, 150).is_empty());
    assert_eq!(find(10_000, 0, 250), [p(10_000, 0)]);
    // the track begins where the eraser ends, 600 µm from its first point
    assert!(find(20_300, 0, 250).is_empty());
    assert_eq!(find(20_300, 0, 350), [p(22_000, 0)]);
    let snap = |x, y| set.snap_centre(p(x, y), 300 * UM, &all);
    assert_eq!((snap(100, 0), snap(20_100, 0)), (None, None));
    // the centre of a pad that is still there, the other end of the track, copper drawn after the eraser
    assert_eq!(snap(5_100, 0), Some(p(5_000, 0)));
    assert_eq!(snap(10_100, 0), Some(p(10_000, 0)));
    assert_eq!(snap(24_100, 0), Some(p(24_000, 0)));
    assert_eq!(snap(100, 3_000), Some(p(0, 3_000)));
}

/// A plane layer is written as dark copper with clear openings: the read-back shows copper where the plane is and none
/// in the opening of a foreign via.
#[test]
fn a_plane_layer_reads_back_with_its_openings() {
    let mut st = Stackup::simple(4, 1_600 * UM);
    let mut i = 0;
    for e in st.entries.iter_mut() {
        if let StackEntry::Copper { kind, .. } = e {
            if i == 1 {
                *kind = CopperKind::Plane;
            }
            i += 1;
        }
    }
    let mut b = BoardBuilder::new(4, 1_600 * UM);
    b.stackup(st);
    b.outline(Contour::rect(Rect::new(p(0, 0), p(20_000, 10_000))));
    let n = b.net("A");
    b.add_via(p(5_000, 5_000), 600 * UM, 300 * UM, Some(n));
    let set = read_fab_set(&files_of(&b.build(), true));
    let k = index(&set, "copper_l2.gbr");
    assert_eq!(set.files[k].function, FabFunction::Copper(1));
    let on = |x, y| !set.query_at(p(x, y), 0, &|f| f == k).is_empty();
    assert!(on(12_000, 5_000) && !on(5_000, 5_000) && !on(5_180, 5_000));
    let img = set.files[k].image().unwrap();
    let opening = img.objects.iter().filter(|o| !o.dark).count();
    assert!(opening > 0);
    // one area with the opening as its hole, smaller than the board
    let shapes = image_shapes(img, UM);
    assert_eq!((shapes.len(), shapes[0].holes.len()), (1, 1));
    let share = image_area(img, UM) / (200.0 * (MM as f64).powi(2));
    assert!(share > 0.8 && share < 0.999, "{share}");
}

#[test]
fn the_legend_reads_back_complete() {
    let mut b = BoardBuilder::new(2, 1_600 * UM);
    b.outline(Contour::rect(Rect::new(p(0, 0), p(40_000, 30_000))));
    for k in 0..25 {
        let y = 1_000 + 1_000 * k;
        b.add_track(SILK, p(2_000, y), p(12_000, y), 200 * UM, None);
    }
    let set = read_fab_set(&files_of(&b.build(), true));
    let img = set.files[index(&set, "silk_top.gbr")].image().unwrap();
    assert_eq!(img.objects.len(), 25);
    let mm2 = image_area(img, UM / 10) / (MM as f64).powi(2);
    let want = 25.0 * (10.0 * 0.2 + std::f64::consts::PI * 0.01);
    assert!((mm2 - want).abs() < 0.01, "{mm2} mm², expected {want}");
}

#[test]
fn values_no_board_can_have_are_noted_and_left_out() {
    let text = |s: &str| s.as_bytes().to_vec();
    let job = r#"{"GeneralSpecs":{"BoardThickness":1e300,"LayerNumber":4096},"FilesAttributes":[{"Path":7},
        {"Path":"sub/Top.gbr","FileFunction":"Copper,L1,Top"},{"Path":"x"},3]}"#;
    let files: Files = vec![
        ("a.gbrjob".into(), text(job)),
        // 9 m is within the number range of a file, but no board
        ("top.gbr".into(), text("%FSLAX46Y46*%%MOMM*%%ADD10C,1*%%ADD11C,3000*%D10*X9000000000Y0D03*X0Y0D03*X5000000D01*D11*X0Y0D03*M02*")),
        ("d.drl".into(), text("M48\nMETRIC\nT1C0.3\nT2C5000\n%\nT1\nX1.0Y1.0\nX5000.0Y0.0\nT2\nX0.0Y0.0\nM30\n")),
        ("e.drl".into(), text("M48\n; #@! TF.FileFunction,Plated,1,200,PTH\nMETRIC\nT1C0.3\n%\nT1\nX2.0Y1.0\nM30\n")),
        ("x.g64".into(), text("%FSLAX46Y46*%%MOMM*%M02*")),
        ("l0.gbr".into(), text("%TF.FileFunction,Copper,L0*%%FSLAX46Y46*%%MOMM*%M02*")),
        ("b.gbrjob".into(), text("{")),
    ];
    let set = read_fab_set(&files);
    assert_eq!(set.files[0].notes.len(), 2, "{:?}", set.files[0].notes);
    assert_eq!((set.thickness, set.job_layers), (None, None));
    assert_eq!(set.files[1].source, FunctionSource::JobFile);
    assert_eq!(set.files[1].image().unwrap().objects.len(), 2);
    assert_eq!(
        set.files[1].notes,
        ["2 object(s) farther than 1 m from the origin (not read)"]
    );
    assert_eq!(set.files[2].drill().unwrap().hits.len(), 1);
    assert_eq!(
        set.files[3].notes,
        ["drill span L1–L200 is not usable: read as through all layers"]
    );
    let what: Vec<String> = (4..7).map(|i| set.what(i)).collect();
    assert_eq!(
        what,
        [
            "not used: no file function and an unknown extension",
            "not used: copper without a layer number",
            "not used: unreadable job file",
        ]
    );
    let fab = build_fab_board(&set, 1_600 * UM).unwrap();
    assert_eq!((fab.board.tracks().len(), fab.board.vias().len()), (1, 2));
    // no files at all
    let empty = read_fab_set(&[]);
    assert_eq!((empty.copper_count(), empty.stack_order().len()), (0, 0));
    assert!(build_fab_board(&empty, MM).is_err());
}

#[test]
fn a_drill_header_says_plated_when_no_attribute_does() {
    let read = |name: &str, head: &str| {
        let body = "METRIC\nT1C0.3\n%\nT1\nX1.0Y1.0\nM30\n";
        let files = [(
            name.to_string(),
            format!("M48\n{head}\n{body}").into_bytes(),
        )];
        let f = read_fab_set(&files).files.remove(0);
        let FabFunction::Drill { plated, .. } = f.function else {
            panic!("{name}: not a drill file");
        };
        (plated, f.source)
    };
    use FunctionSource::{Attribute, Header, Name};
    assert_eq!(read("x-NonPlated.txt", ";TYPE=NON_PLATED"), (false, Header));
    assert_eq!(read("npth.txt", ";TYPE=PLATED"), (true, Header));
    assert_eq!(read("npth.txt", ";"), (false, Name));
    let attribute = "; #@! TF.FileFunction,Plated,1,2,PTH\n;TYPE=NON_PLATED";
    assert_eq!(read("npth.txt", attribute), (true, Attribute));
}

/// Is a point inside the areas (odd number of contours around it)?
fn covered(areas: &[Shape], at: Point) -> bool {
    let inside = |c: &Contour| {
        let v: Vec<Point> = c.vertices.iter().map(|v| v.p).collect();
        let mut odd = false;
        for i in 0..v.len() {
            let (a, b) = (v[i], v[(i + 1) % v.len()]);
            if (a.y > at.y) != (b.y > at.y) {
                let t = (at.y - a.y) as f64 / (b.y - a.y) as f64;
                odd ^= (at.x as f64) < a.x as f64 + t * (b.x - a.x) as f64;
            }
        }
        odd
    };
    areas
        .iter()
        .any(|s| inside(&s.outer) && !s.holes.iter().any(inside))
}

#[test]
fn the_picture_of_a_file_is_what_it_leaves_on_the_board() {
    let mut files = files_of(&board(), true);
    let set = read_fab_set(&files);
    let copper = set.picture(index(&set, "copper_l1.gbr"), 2 * UM);
    // pad, pour and the gap the pour keeps around the via of another net
    for (x, y, want) in [
        (8_000, 10_000, true),
        (4_500, 16_000, true),
        (6_500, 19_500, false),
        (7_000, 20_000, true),
        (1_000, 1_000, false),
    ] {
        assert_eq!(covered(&copper, p(x, y)), want, "{x} {y}");
    }
    let drill = (0..set.files.len())
        .find(|i| set.drill_table(*i).iter().any(|t| t.slots > 0))
        .unwrap();
    let holes = set.picture(drill, 2 * UM);
    assert!(covered(&holes, p(25_900, 20_000)), "the slot in its length");
    assert!(!covered(&holes, p(25_900, 20_450)));
    assert!(set.holes_of_unknown_size(drill).is_empty());

    headerless(&mut files);
    let set = read_fab_set(&files);
    assert!(set.picture(drill, 2 * UM).is_empty(), "no size is invented");
    assert!(!set.holes_of_unknown_size(drill).is_empty());
}

#[test]
fn the_areas_of_a_net_are_its_copper_and_holes_only() {
    let set = read_fab_set(&files_of(&board(), true));
    let gnd = set.object_areas(&set.net_objects("GND"), 2 * UM, &|| false);
    assert!(covered(&gnd, p(4_500, 16_000)) && covered(&gnd, p(25_900, 20_000)));
    // via of net A, the gap around it, pad of net A
    for (x, y) in [(7_000, 20_000), (6_500, 19_500), (8_000, 10_000)] {
        assert!(!covered(&gnd, p(x, y)), "{x} {y}");
    }
    let stopped = set.object_areas(&set.net_objects("GND"), 2 * UM, &|| true);
    assert!(stopped.len() < gnd.len());
}

/// A plane with thousands of openings: they are cut together, not one by one over the whole layer (4 000 took 19 s in an
/// optimised build). What is drawn after them stays, also inside an opening.
#[test]
fn a_plane_with_thousands_of_openings_is_ready_at_once() {
    use std::fmt::Write;
    const SIDE: usize = 64;
    let mut text =
        String::from("%FSLAX46Y46*%\n%MOMM*%\n%ADD10C,0.5*%\n%ADD11C,0.2*%\nG01*\nG36*\n");
    text += "X0Y0D02*\nX64000000Y0D01*\nX64000000Y64000000D01*\nX0Y64000000D01*\nX0Y0D01*\nG37*\n";
    let flash = |text: &mut String, i: usize| {
        let at = |k: usize| k * 1_000_000 + 500_000;
        writeln!(text, "X{}Y{}D03*", at(i % SIDE), at(i / SIDE)).unwrap();
    };
    text += "%LPC*%\nD10*\n";
    (0..SIDE * SIDE).for_each(|i| flash(&mut text, i));
    text += "%LPD*%\nD11*\n";
    flash(&mut text, 0);
    text += "%LPC*%\nD10*\n";
    flash(&mut text, 1);
    text += "M02*\n";
    let set = read_fab_set(&[("copper_l1.gbr".into(), text.into_bytes())]);
    let FabContent::Gerber(image) = &set.files[0].content else {
        panic!("a Gerber file")
    };
    let start = std::time::Instant::now();
    let shapes = image_shapes(image, UM);
    let took = start.elapsed();
    // the plane and the island in its first opening
    assert_eq!(shapes.len(), 2);
    let holes: usize = shapes.iter().map(|s| s.holes.len()).sum();
    assert_eq!(holes, SIDE * SIDE);
    assert!(took.as_secs() < 10, "{took:?}");
}
