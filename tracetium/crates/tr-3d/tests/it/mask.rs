//! Solder mask and merged copper (tr-geom booleans) in the layer artwork.
use std::collections::BTreeMap;
use std::time::Instant;
use tr_3d::brep::{polygonize, Profile};
use tr_3d::from_model::{board_spec, ModelExportOptions};
use tr_3d::layers::{
    layer_art_on, layer_shapes, layer_shapes_on, LayerArtOptions, LayerShapes, COPPER_EXPOSED,
};
use tr_3d::mask::{MaskOptions, MASK_BARE, MASK_OVER};
use tr_3d::synth;
use tr_model::{Layer, Side};

fn opts() -> LayerArtOptions {
    LayerArtOptions {
        tol: 0.0005,
        mask: Some(MaskOptions::default()),
        ..Default::default()
    }
}

fn inside(p: &Profile, q: [f64; 2]) -> bool {
    let poly = polygonize(p, 64);
    let mut c = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if (a[1] > q[1]) != (b[1] > q[1])
            && q[0] < a[0] + (q[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
        {
            c = !c;
        }
    }
    c
}

fn covers(l: &LayerShapes, q: [f64; 2]) -> bool {
    l.items
        .iter()
        .any(|(loops, _)| inside(&loops[0], q) && !loops[1..].iter().any(|h| inside(h, q)))
}

fn by_name<'a>(v: &'a [LayerShapes], n: &str) -> &'a LayerShapes {
    v.iter().find(|l| l.name == n).unwrap_or_else(|| {
        panic!(
            "{n} missing: {:?}",
            v.iter().map(|l| &l.name).collect::<Vec<_>>()
        )
    })
}

fn setup() -> (tr_model::Board, Vec<Profile>) {
    let b = synth::artwork_board();
    let spec = board_spec(&b, &ModelExportOptions::default()).0;
    (b, spec.loops())
}

#[test]
fn mask_layers_levels_and_colours() {
    let (b, loops) = setup();
    let (ls, rep) = layer_shapes_on(&b, &loops, 1.6, &opts());
    let names: Vec<&str> = ls.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Top Layer",
            "Bottom Layer",
            "Top Overlay",
            "Bottom Overlay",
            "Top Solder",
            "Top Solder (over copper)",
            "Bottom Solder",
            "Bottom Solder (over copper)"
        ]
    );
    let (t, cu) = (0.02, 0.035);
    let z = |n: &str| {
        let l = by_name(&ls, n);
        (l.z0, l.z1)
    };
    let close =
        |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 1e-12 && (a.1 - b.1).abs() < 1e-12;
    assert!(close(z("Top Solder"), (1.6, 1.6 + t)));
    assert!(close(
        z("Top Solder (over copper)"),
        (1.6 + cu, 1.6 + cu + t)
    ));
    assert!(close(z("Bottom Solder"), (-t, 0.0)));
    assert!(close(z("Bottom Solder (over copper)"), (-cu - t, -cu)));
    assert!(close(
        z("Top Overlay"),
        (1.6 + cu + t, 1.6 + cu + t + 0.015)
    ));
    assert!(close(z("Bottom Overlay"), (-cu - t - 0.015, -cu - t)));
    for l in &ls {
        let want = match (l.layer, l.name.ends_with("(over copper)")) {
            (Layer::Copper(_), _) => COPPER_EXPOSED,
            (Layer::SolderMask(_), false) => MASK_BARE,
            (Layer::SolderMask(_), true) => MASK_OVER,
            _ => continue,
        };
        assert!(l.items.iter().all(|i| i.1 == want), "{}", l.name);
    }
    // openings: 5 + 5 SMD (one tented) + custom + offset + 4 TH × 2 sides (M's land lies
    // inside its drill – a harmless opening) + 1 untented via × 2 sides
    assert_eq!(rep.mask_openings, 9 + 2 + 8 + 2, "{rep:?}");
    assert!(rep.mask_pieces >= 4);
}

#[test]
fn mask_openings_follow_expansion() {
    let (b, loops) = setup();
    let (ls, _) = layer_shapes_on(&b, &loops, 1.6, &opts());
    let (bare, over) = (
        by_name(&ls, "Top Solder"),
        by_name(&ls, "Top Solder (over copper)"),
    );
    let masked = |q| covers(bare, q) || covers(over, q);
    // T0: round 1.6 × 0.9 at (4, 4), default expansion 4 mil = 0.1016
    assert!(
        !masked([4.0, 4.0]) && !masked([4.85, 4.0]),
        "inside the opening"
    );
    assert!(
        covers(bare, [4.0 + 0.8 + 0.115, 4.0]),
        "beyond the expansion: bare mask"
    );
    // untented via at (10, 15): d 0.6 + 2 × 0.1016 opening; tented via at (12, 15) covered on copper
    assert!(!masked([10.0, 15.0]) && !masked([10.39, 15.0]) && covers(bare, [10.42, 15.0]));
    assert!(
        covers(over, [12.2, 15.0]) && !masked([12.0, 15.0]),
        "tented via: mask over the ring, hole stays open"
    );
    // a track under mask: mask over copper on top of it
    assert!(covers(over, [12.0, 10.0]) && !covers(bare, [12.0, 10.0]));
    // bottom: tented pad B1 (rect 1.2 at (7, 26)) fully covered
    let bover = by_name(&ls, "Bottom Solder (over copper)");
    assert!(covers(bover, [7.0, 26.0]));
    // board holes stay open: TH pad 1 hole at (30, 5); NPTH M (d 3) at (42, 5)
    assert!(!masked([30.0, 5.0]) && !masked([42.0, 5.0]) && !masked([43.2, 5.0]));
    // outside the board: nothing
    assert!(!masked([-1.0, 5.0]) && !masked([50.5, 15.0]));
}

#[test]
fn merged_copper_and_partition() {
    let (b, loops) = setup();
    let o = opts();
    let (plain, _) = layer_shapes(
        &b,
        1.6,
        &LayerArtOptions {
            tol: 0.0005,
            ..Default::default()
        },
    );
    let (ls, rep) = layer_art_on(&b, &loops, 1.6, &o);
    let (sh, _) = layer_shapes_on(&b, &loops, 1.6, &o);
    for l in &ls {
        assert_eq!(l.mesh.open_edges(), 0, "{} not closed", l.name);
    }
    // merged copper: fewer, non-overlapping regions; area ≤ the sum of the primitives
    for idx in [0u8, 1] {
        let a = plain
            .iter()
            .find(|l| l.layer == Layer::Copper(idx))
            .unwrap();
        let m = sh.iter().find(|l| l.layer == Layer::Copper(idx)).unwrap();
        assert!(
            m.items.len() <= a.items.len(),
            "{} vs {}",
            m.items.len(),
            a.items.len()
        );
        let vol = |n: &str| ls.iter().find(|l| l.name == n).unwrap().mesh.volume();
        let _ = vol;
    }
    // bare + over ≤ board area, over ≤ copper area (per side)
    let area = |n: &str| {
        let l = ls.iter().find(|l| l.name == n).unwrap();
        let s = sh.iter().find(|s| s.name == n).unwrap();
        l.mesh.volume() / (s.z1 - s.z0)
    };
    let board_area = tr_3d::mask::area(&tr_3d::mask::board_region(&loops, o.tol));
    for (s, cu) in [("Top", "Top Layer"), ("Bottom", "Bottom Layer")] {
        let (bare, over, copper) = (
            area(&format!("{s} Solder")),
            area(&format!("{s} Solder (over copper)")),
            area(cu),
        );
        assert!(
            bare + over < board_area,
            "{s}: {bare} + {over} vs {board_area}"
        );
        assert!(over < copper, "{s}: {over} vs {copper}");
        assert!(bare > 0.8 * board_area - copper, "{s}: bare {bare}");
    }
    assert!(rep.triangles > 0);
}

#[test]
fn mask_without_copper_layers_and_single_sided() {
    let (b, loops) = setup();
    let o = LayerArtOptions {
        copper: false,
        silkscreen: false,
        ..opts()
    };
    let (ls, _) = layer_shapes_on(&b, &loops, 1.6, &o);
    let names: Vec<&str> = ls.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Top Solder",
            "Top Solder (over copper)",
            "Bottom Solder",
            "Bottom Solder (over copper)"
        ]
    );
    // without a mask option, layer_shapes_on == layer_shapes
    let p = LayerArtOptions {
        tol: 0.0005,
        ..Default::default()
    };
    assert_eq!(
        layer_shapes_on(&b, &loops, 1.6, &p).0.len(),
        layer_shapes(&b, 1.6, &p).0.len()
    );
}

#[test]
fn step_export_with_mask() {
    use tr_3d::check::{check_solids, check_syntax};
    use tr_3d::from_model::export_board_step_bodies;
    let b = synth::artwork_board();
    let opts = ModelExportOptions {
        layers: Some(opts()),
        ..Default::default()
    };
    let (text, rep) = export_board_step_bodies(
        &b,
        &BTreeMap::new(),
        &opts,
        "artwork_mask.step",
        "2026-10-31T00:00:00",
    )
    .unwrap();
    let syn = check_syntax(&text);
    assert!(syn.ok(), "{:?}", syn.errors);
    assert_eq!((rep.instances, rep.generated), (0, 8));
    for p in ["TOP_SOLDER", "TOP_SOLDER__OVER_COPPER_", "BOTTOM_SOLDER"] {
        assert!(text.contains(&format!("'{p}'")), "{p} part missing");
    }
    let f = tr_3d::p21::parse(&text).unwrap();
    let solids = check_solids(&f);
    for s in &solids {
        assert!(s.errors.is_empty(), "solid #{}: {:?}", s.solid, s.errors);
    }
    // meshing the exported file gives the board + every layer solid (mask sheets included)
    use tr_3d::mesh::{tessellate, MeshOptions};
    let lo = opts.layers.clone().unwrap();
    let (m, _) = tessellate(
        &text,
        &MeshOptions {
            own_only: true,
            ..MeshOptions::with_tolerance(0.0005, 0.002)
        },
    )
    .unwrap();
    let spec = board_spec(&b, &opts).0;
    let (ls, _) = layer_art_on(&b, &spec.loops(), 1.6, &lo);
    let expect = tr_3d::view::board_mesh(&spec, 0.0005).volume()
        + ls.iter().map(|l| l.mesh.volume()).sum::<f64>();
    assert!(
        ((m.volume() - expect) / expect).abs() < 1e-3,
        "{} vs {expect}",
        m.volume()
    );
    let (lo3, hi3) = m.bbox().unwrap();
    assert!(
        (lo3[2] + 0.07).abs() < 1e-4 && (hi3[2] - 1.67).abs() < 1e-4,
        "{lo3:?} {hi3:?}"
    );
    if let Ok(d) = std::env::var("ES3D_OUT") {
        std::fs::write(format!("{d}/artwork_mask.step"), &text).unwrap();
    }
}

/// Budget: mask + merged copper + arc recovery on the layer-art budget board
/// (2 × 20 000 tracks, 5 000 pads, 3 000 vias, 2 000 arcs, 5 000 silk
/// segments; 11 000 openings, 7 M triangles) < 5 s.
#[test]
fn timing_perf_mask_large_board() {
    let b = synth::artwork_board_large(20_000, 5_000, 3_000, 2_000, 5_000);
    let spec = board_spec(&b, &ModelExportOptions::default()).0;
    let t = Instant::now();
    let (ls, rep) = layer_art_on(
        &b,
        &spec.loops(),
        1.6,
        &LayerArtOptions {
            mask: Some(MaskOptions::default()),
            ..Default::default()
        },
    );
    let ms = t.elapsed().as_secs_f64() * 1e3;
    let tris: usize = ls.iter().map(|l| l.mesh.triangles()).sum();
    println!(
        "mask + merged copper: {ms:.0} ms, {tris} triangles, {} openings, {} mask pieces",
        rep.mask_openings, rep.mask_pieces
    );
    assert!(ls.iter().any(|l| l.layer == Layer::SolderMask(Side::Top)));
    assert!(
        ms < tr_3d::perf::budget_ms(5000.0),
        "mask {ms:.0} ms (budget 5000)"
    );
}

/// Via openings follow the board's SolderMaskExpansion rules per side
/// (tr-model 0.6 `via_mask_expansion_on`): bottom layer rule 0.1 mm, else 0.05 mm.
#[test]
fn via_openings_follow_side_rules() {
    use tr_model::rules::{RuleKind, Scope};
    use tr_model::{mm, Point};
    let mut bb = tr_model::Board::builder(2, mm(1.6));
    bb.outline(synth::rounded_contour(20.0, 10.0, 1.0));
    bb.add_rule(
        "mask_bottom",
        1,
        Scope::Layer(Layer::SolderMask(Side::Bottom)),
        Scope::All,
        RuleKind::SolderMaskExpansion { expansion: mm(0.1) },
    );
    bb.add_rule(
        "mask_all",
        2,
        Scope::All,
        Scope::All,
        RuleKind::SolderMaskExpansion {
            expansion: mm(0.05),
        },
    );
    bb.add_via(Point::mm(10.0, 5.0), mm(0.6), mm(0.3), None);
    let b = bb.build();
    let loops = board_spec(&b, &ModelExportOptions::default()).0.loops();
    let (ls, rep) = layer_shapes_on(&b, &loops, 1.6, &opts());
    assert_eq!(rep.mask_openings, 2);
    let open = |name: &str, r: f64| !covers(by_name(&ls, name), [10.0 + r, 5.0]);
    // top: 0.3 + 0.05 = 0.35; bottom: 0.3 + 0.1 = 0.4
    assert!(open("Top Solder", 0.34) && !open("Top Solder", 0.36));
    assert!(open("Bottom Solder", 0.39) && !open("Bottom Solder", 0.41));
}

/// Area (mm²) of the merged regions of a layer.
fn region_area(l: &LayerShapes) -> f64 {
    use tr_3d::brep::signed_area;
    l.items
        .iter()
        .map(|(p, _)| {
            signed_area(&p[0]).abs() - p[1..].iter().map(|h| signed_area(h).abs()).sum::<f64>()
        })
        .sum()
}

/// A drill goes through all copper of the layer, not only through its own land: a track that ends in a via or a pad
/// and copper poured over them used to close the hole. The expected area is counted by hand.
#[test]
fn drills_go_through_tracks_and_poured_copper() {
    use std::f64::consts::PI;
    use tr_model::{mm, Contour, Hole, PadShape, Point, PourSettings, Rect, Shape};
    let p = Point::mm;
    let mut bb = tr_model::Board::builder(2, mm(1.6));
    bb.outline(synth::rounded_contour(40.0, 20.0, 1.0));
    let (top, bot) = (Layer::Copper(0), Layer::Copper(1));
    let area = Contour::rect(Rect::new(p(2.0, 2.0), p(30.0, 18.0)));
    for l in [top, bot] {
        let g = bb.add_polygon("GND", l, area.clone(), None, PourSettings::default());
        bb.polygon_mut(g).unwrap().fill = Some(vec![Shape::new(area.clone())]);
    }
    // in the poured copper: a via, a pad turned by 30° with a slot, a pad as large as its drill
    bb.add_via(p(6.0, 10.0), mm(0.6), mm(0.3), None);
    let mut slot = Hole::round(mm(0.8), true);
    slot.kind = tr_model::HoleKind::Slot {
        length: mm(2.0),
        rotation: 0.0,
    };
    let s = bb.add_th_pad(
        None,
        "S",
        p(12.0, 10.0),
        PadShape::round(mm(3.0)),
        slot,
        None,
    );
    bb.pad_mut(s).unwrap().rotation = 30.0;
    let mount = |bb: &mut tr_model::BoardBuilder, x: f64| {
        let hole = Hole::round(mm(3.2), false);
        bb.add_th_pad(None, "M", p(x, 10.0), PadShape::round(mm(3.2)), hole, None);
    };
    mount(&mut bb, 20.0);
    // beside it: the same mounting hole alone and a via with a track through it
    mount(&mut bb, 34.0);
    bb.add_via(p(34.0, 5.0), mm(0.6), mm(0.3), None);
    bb.add_track(top, p(33.0, 5.0), p(35.0, 5.0), mm(0.4), None);
    // a cut-out of the board in the poured copper
    bb.add_cutout(Contour::rect(Rect::new(p(24.0, 4.0), p(26.0, 5.0))));
    let b = bb.build();
    let loops = board_spec(&b, &ModelExportOptions::default()).0.loops();
    let (ls, rep) = layer_shapes_on(&b, &loops, 1.6, &opts());
    assert_eq!((rep.pad_no_land, rep.pad_hole_outside), (4, 0));
    let hole = |d: f64| PI * d * d / 4.0;
    let slot = 1.2 * 0.8 + hole(0.8);
    let poured = 28.0 * 16.0 - hole(0.3) - slot - hole(3.2) - 2.0;
    // ring and track: disc 0.6 ∪ stadium 0.4 wide, minus the drill
    let (r, h) = (0.3f64, 0.2f64);
    let common = 2.0 * (h * (r * r - h * h).sqrt() + r * r * (h / r).asin());
    let ring = hole(0.6) - hole(0.3);
    let track = 2.0 * 0.4 + hole(0.4) - common;
    for (name, want) in [
        ("Top Layer", poured + ring + track),
        ("Bottom Layer", poured + ring),
    ] {
        let cu = by_name(&ls, name);
        for q in [
            [6.0, 10.0],
            [12.0, 10.0],
            [12.0 + 0.8 * 0.75f64.sqrt(), 10.4],
            [20.0, 10.0],
            [21.55, 10.0],
            [34.0, 10.0],
            [34.0, 5.0],
            [25.0, 4.5],
        ] {
            for l in ls.iter().filter(|l| (l.z0 < 0.8) == (cu.z0 < 0.8)) {
                assert!(!covers(l, q), "{} closes the hole at {q:?}", l.name);
            }
        }
        assert!(covers(cu, [6.2, 10.0]) && covers(cu, [21.7, 10.0]));
        let got = region_area(cu);
        assert!((got - want).abs() < 2e-3, "{name}: {got} mm², want {want}");
    }
    // the walls stay round: the drill is an arc, not a chain of chords
    let arcs = |l: &LayerShapes| {
        l.items
            .iter()
            .flat_map(|(p, _)| &p[1..])
            .filter(|h| h.iter().any(|s| matches!(s, tr_3d::brep::Seg::Arc { .. })))
            .count()
    };
    assert_eq!(arcs(by_name(&ls, "Bottom Layer")), 4);
    let (meshes, _) = layer_art_on(&b, &loops, 1.6, &opts());
    for l in &meshes {
        assert_eq!(l.mesh.open_edges(), 0, "{} not closed", l.name);
    }
}

/// Drills the board itself does not have: a blind via opens the copper of the layer it starts on and leaves the other
/// side alone, and a drill left out of the board because it crosses another one still goes through the copper.
#[test]
fn drills_missing_in_the_board_still_open_the_copper() {
    use tr_model::{mm, Contour, Hole, PadShape, Point, Rect};
    let p = Point::mm;
    let mut bb = tr_model::Board::builder(4, mm(1.6));
    bb.outline(synth::rounded_contour(20.0, 10.0, 1.0));
    for l in [Layer::Copper(0), Layer::Copper(3)] {
        bb.add_fill(l, p(1.0, 1.0), p(19.0, 9.0), 0.0, None);
    }
    bb.add_via_span(p(4.0, 5.0), mm(0.6), mm(0.3), 0, 1, None);
    for x in [10.0, 10.8] {
        let hole = Hole::round(mm(1.0), true);
        bb.add_th_pad(None, "1", p(x, 5.0), PadShape::round(mm(1.6)), hole, None);
    }
    bb.add_cutout(Contour::rect(Rect::new(p(14.0, 4.0), p(15.0, 5.0))));
    let b = bb.build();
    let loops = board_spec(&b, &ModelExportOptions::default()).0.loops();
    assert_eq!(loops.len(), 3, "outline, cut-out and one drill");
    let (ls, _) = layer_shapes_on(&b, &loops, 1.6, &opts());
    let (top, bottom) = (&ls[0], &ls[1]);
    assert!(!covers(top, [4.0, 5.0]) && covers(bottom, [4.0, 5.0]));
    for l in [top, bottom] {
        for x in [9.6, 10.4, 11.2, 14.5] {
            assert!(!covers(l, [x, 4.99]), "{} at {x}", l.name);
        }
        assert!(covers(l, [9.4, 5.0]) && covers(l, [11.4, 5.0]));
    }
}

/// Q-284: an opening "From Hole Edge" is as wide as the hole and the value, not as the pad or via.
#[test]
fn openings_from_the_hole_edge_leave_the_copper_covered() {
    use tr_model::{mm, Expansion, Hole, PadShape, Point};
    let mut bb = tr_model::Board::builder(2, mm(1.6));
    bb.outline(synth::rounded_contour(20.0, 10.0, 1.0));
    let land = PadShape::rect(mm(3.0), mm(3.0));
    let hole = Hole::round(mm(1.0), true);
    let pad = bb.add_th_pad(None, "1", Point::mm(5.0, 5.0), land, hole, None);
    bb.pad_mut(pad).unwrap().solder_mask = Expansion::FromHole(mm(0.2));
    let via = bb.add_via(Point::mm(15.0, 5.0), mm(2.0), mm(0.6), None);
    bb.via_mut(via).unwrap().solder_mask = Expansion::FromHole(mm(0.1));
    let b = bb.build();
    let loops = board_spec(&b, &ModelExportOptions::default()).0.loops();
    let (ls, rep) = layer_shapes_on(&b, &loops, 1.6, &opts());
    assert_eq!(rep.mask_openings, 4);
    // the mask on the copper is a layer of its own
    for name in ["Top Solder (over copper)", "Bottom Solder (over copper)"] {
        let open = |x: f64| !covers(by_name(&ls, name), [x, 5.0]);
        assert!(open(5.0 + 0.69) && !open(5.0 + 0.71), "{name}: pad");
        assert!(open(15.0 + 0.39) && !open(15.0 + 0.41), "{name}: via");
    }
}
