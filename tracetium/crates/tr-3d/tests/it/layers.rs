//! Outer-layer artwork (copper, silkscreen) for the 3D view.
use serde_json::Value;
use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::time::Instant;
use tr_3d::from_model::{bodies_scene_layers, ModelExportOptions};
use tr_3d::layers::{
    land_area, layer_art, LayerArtOptions, LayerMesh, COPPER_EXPOSED, COPPER_MASKED, SILK,
};
use tr_3d::synth;
use tr_model::{Layer, Side};

fn layer(v: &[LayerMesh], l: Layer) -> &LayerMesh {
    v.iter()
        .find(|m| m.layer == l)
        .unwrap_or_else(|| panic!("layer {l:?} missing"))
}

fn stadium(len: f64, w: f64) -> f64 {
    len * w + PI * w * w / 4.0
}
fn annulus(d: f64, h: f64) -> f64 {
    PI * (d * d - h * h) / 4.0
}
fn arc_area(sweep_deg: f64, r: f64, w: f64, bands: f64) -> f64 {
    sweep_deg.to_radians() * r * w + bands * PI * w * w / 4.0
}

fn opts() -> LayerArtOptions {
    LayerArtOptions {
        tol: 0.0005,
        ..Default::default()
    }
}

#[test]
fn artwork_counts_and_report() {
    let b = synth::artwork_board();
    let (ls, rep) = layer_art(&b, 1.6, &opts());
    let names: Vec<&str> = ls.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(
        names,
        ["Top Layer", "Bottom Layer", "Top Overlay", "Bottom Overlay"]
    );
    // pads: 5 top + 5 bottom SMD, custom + offset, 3 TH lands on 2 sides (M has no land)
    assert_eq!(rep.pads, 5 + 5 + 2 + 3 * 2);
    assert_eq!(rep.pad_no_land, 2);
    assert_eq!(rep.pad_hole_outside, 0);
    assert_eq!(rep.vias, 4);
    assert_eq!(rep.tracks, 4 + 2); // 3 copper + 1 zero-length, 2 silk
    assert_eq!(rep.arcs, 3 + 2);
    assert_eq!(rep.fills, 1 + 2);
    assert_eq!(rep.regions, 1);
    assert_eq!(rep.pour_pieces, 2);
    assert_eq!(rep.unpoured, 1);
    assert_eq!(
        (rep.texts, rep.texts_skipped, rep.glyphs_missing),
        (2, 0, 0)
    );
    assert_eq!(rep.plane_layers_skipped, 0);
    for l in &ls {
        assert_eq!(l.mesh.open_edges(), 0, "{} not closed", l.name);
        assert_eq!(l.mesh.colors.len(), l.mesh.positions.len());
        assert_eq!(l.mesh.normals.len(), l.mesh.positions.len());
    }
}

#[test]
fn artwork_volumes_exact() {
    let b = synth::artwork_board();
    let o = opts();
    let (ls, _) = layer_art(&b, 1.6, &o);
    let cu = 0.035;
    let n = b.copper_count();
    let pads = |i: u8| {
        b.pads()
            .iter()
            .map(|p| land_area(p, i, n, o.tol))
            .sum::<f64>()
    };
    let vias = 2.0 * annulus(0.6, 0.3);
    // top copper
    let top = pads(0)
        + vias
        + stadium(15.0, 0.25)
        + stadium(50f64.sqrt(), 0.25)
        + PI * 0.04
        + arc_area(90.0, 2.0, 0.3, 1.0)
        + arc_area(270.0, 2.0, 0.3, 2.0)
        + 8.0
        + (12.0 - (4.0 - PI) * 0.25 - PI * 0.25);
    let bot = pads(1) + vias + stadium(229f64.sqrt(), 0.5) + annulus(3.3, 2.7) + (80.0 - PI) + 90.0;
    // text "U1" (height 1, stroke 0.1): one stadium per stroke segment
    let text = |y: f64, mirrored: bool| {
        tr_3d::font::layout("U1", [25.0, y], 1.0, 0.1, 0.0, mirrored)
            .strokes
            .iter()
            .flat_map(|p| {
                p.windows(2)
                    .map(|s| stadium((s[1][0] - s[0][0]).hypot(s[1][1] - s[0][1]), 0.1))
                    .collect::<Vec<_>>()
            })
            .sum::<f64>()
    };
    let silk = stadium(15.5, 0.15) + annulus(2.15, 1.85) + 2.0 + text(7.0, false);
    for (l, area, h) in [
        (Layer::Copper(0), top, cu),
        (Layer::Copper(1), bot, cu),
        (Layer::Overlay(Side::Top), silk, o.silk_thickness),
        (Layer::Overlay(Side::Bottom), silk, o.silk_thickness),
    ] {
        let v = layer(&ls, l).mesh.volume();
        let exact = area * h;
        assert!(((v - exact) / exact).abs() < 2e-3, "{l:?}: {v} vs {exact}");
    }
    // hand-checked lands: custom 2×2 with 0.5×0.5 window, rect TH pad minus its drill, hole > land
    let by_name = |s: &str| b.pads().iter().find(|p| p.name == s).unwrap();
    assert!((land_area(by_name("C"), 0, n, o.tol) - 3.75).abs() < 1e-9);
    assert!((land_area(by_name("1"), 0, n, o.tol) - (1.7 * 1.7 - PI * 0.25)).abs() < 1e-3);
    assert_eq!(land_area(by_name("M"), 0, n, o.tol), 0.0);
    let s = land_area(by_name("S"), 1, n, o.tol);
    assert!(
        (s - (stadium(1.4, 1.6) - stadium(1.2, 0.8))).abs() < 2e-3,
        "{s}"
    );
}

#[test]
fn artwork_z_levels_and_colours() {
    let b = synth::artwork_board();
    let o = LayerArtOptions::default();
    let (ls, _) = layer_art(&b, 1.6, &o);
    let zr = |l: Layer| {
        let (lo, hi) = layer(&ls, l).mesh.bbox().unwrap();
        (lo[2] as f64, hi[2] as f64)
    };
    let close = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).abs() < 1e-5 && (a.1 - b.1).abs() < 1e-5;
    assert!(close(zr(Layer::Copper(0)), (1.6, 1.635)));
    assert!(close(zr(Layer::Copper(1)), (-0.035, 0.0)));
    assert!(close(zr(Layer::Overlay(Side::Top)), (1.635, 1.65)));
    assert!(close(zr(Layer::Overlay(Side::Bottom)), (-0.05, -0.035)));
    // exposed copper = pads with a mask opening and untented vias; everything else masked
    let top = &layer(&ls, Layer::Copper(0)).mesh;
    let exposed = top.colors.iter().filter(|c| **c == COPPER_EXPOSED).count();
    let masked = top.colors.iter().filter(|c| **c == COPPER_MASKED).count();
    assert!(exposed > 0 && masked > 0 && exposed + masked == top.colors.len());
    assert!(layer(&ls, Layer::Overlay(Side::Top))
        .mesh
        .colors
        .iter()
        .all(|c| *c == SILK));
    // tented pad T3 (index 3 in the creation order = pad "B1") and the tented via are masked: compare with
    // everything open
    let mut bb = tr_model::BoardBuilder::from_board(b.clone());
    let ids: Vec<_> = bb.board().pads().iter().map(|p| p.id).collect();
    for id in ids {
        bb.pad_mut(id).unwrap().solder_mask = tr_model::Expansion::FromRules;
    }
    let vids: Vec<_> = bb.board().vias().iter().map(|v| v.id).collect();
    for id in vids {
        let v = bb.via_mut(id).unwrap();
        v.tented_top = false;
        v.tented_bottom = false;
    }
    let (ls2, _) = layer_art(&bb.build(), 1.6, &o);
    let exposed2 = layer(&ls2, Layer::Copper(0))
        .mesh
        .colors
        .iter()
        .filter(|c| **c == COPPER_EXPOSED)
        .count();
    assert!(exposed2 > exposed, "{exposed2} vs {exposed}");
}

#[test]
fn small_radius_arc_and_options() {
    let mut bb = tr_model::Board::builder(2, tr_model::mm(1.6));
    bb.outline(tr_model::Contour::rect(tr_model::Rect::new(
        tr_model::Point::mm(0.0, 0.0),
        tr_model::Point::mm(10.0, 10.0),
    )));
    // radius 0.1 < half width 0.2: chain of stadiums; covers at least the swept region
    bb.add_arc(
        Layer::Copper(0),
        tr_model::Point::mm(5.0, 5.0),
        tr_model::mm(0.1),
        0.0,
        180.0,
        tr_model::mm(0.4),
        None,
    );
    // zero width outline track: skipped
    bb.add_track(
        Layer::Copper(0),
        tr_model::Point::mm(1.0, 1.0),
        tr_model::Point::mm(2.0, 1.0),
        0,
        None,
    );
    let b = bb.build();
    let (ls, rep) = layer_art(&b, 1.6, &opts());
    assert_eq!((rep.arcs, rep.tracks), (1, 0));
    let m = &ls[0].mesh;
    assert_eq!(m.open_edges(), 0);
    let (lo, hi) = m.bbox().unwrap();
    // x from 4.7 to 5.3, y from 4.8 (start / end caps) to 5.3
    assert!(
        (lo[0] - 4.7).abs() < 1e-3 && (hi[0] - 5.3).abs() < 1e-3 && (hi[1] - 5.3).abs() < 1e-3,
        "{lo:?} {hi:?}"
    );
    // options: nothing requested → nothing drawn
    let (none, r) = layer_art(
        &b,
        1.6,
        &LayerArtOptions {
            copper: false,
            silkscreen: false,
            ..Default::default()
        },
    );
    assert!(none.is_empty() && r.triangles == 0);
}

#[test]
fn plane_outer_layer_skipped() {
    let mut bb = tr_model::BoardBuilder::from_board(synth::artwork_board());
    let mut st = bb.board().stackup().clone();
    for e in st.entries.iter_mut() {
        if let tr_model::StackEntry::Copper { index: 1, kind, .. } = e {
            *kind = tr_model::CopperKind::Plane;
        }
    }
    bb.stackup(st);
    let (ls, rep) = layer_art(&bb.build(), 1.6, &LayerArtOptions::default());
    assert_eq!(rep.plane_layers_skipped, 1);
    assert!(ls.iter().all(|l| l.layer != Layer::Copper(1)));
}

fn glb_json(g: &[u8]) -> Value {
    assert_eq!(&g[0..4], b"glTF");
    let jl = u32::from_le_bytes(g[12..16].try_into().unwrap()) as usize;
    serde_json::from_slice(&g[20..20 + jl]).expect("valid JSON chunk")
}

#[test]
fn scene_with_layers() {
    let b = synth::artwork_board();
    let ((glb, srep), lrep) = bodies_scene_layers(
        &b,
        &BTreeMap::new(),
        &ModelExportOptions::default(),
        Some(&LayerArtOptions::default()),
        0.01,
    );
    let lrep = lrep.unwrap();
    let j = glb_json(&glb);
    let names: Vec<&str> = j["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n["name"].as_str())
        .collect();
    for n in ["Top Layer", "Bottom Layer", "Top Overlay", "Bottom Overlay"] {
        assert!(names.contains(&n), "{names:?}");
    }
    assert_eq!(srep.meshes, 5);
    assert!(srep.triangles_drawn >= lrep.triangles);
    // without layers: board only
    let ((_, s0), l0) = bodies_scene_layers(
        &b,
        &BTreeMap::new(),
        &ModelExportOptions::default(),
        None,
        0.01,
    );
    assert!(l0.is_none() && s0.meshes == 1);
}

/// Budget: 2 × 20 000 tracks, 5 000 pads, 3 000 vias (through: both sides),
/// 2 000 arcs, 5 000 silkscreen segments, 1 000 designator texts.
#[test]
fn timing_perf_layer_art_large_board() {
    let b = synth::artwork_board_large(20_000, 5_000, 3_000, 2_000, 5_000);
    let t = Instant::now();
    let (ls, rep) = layer_art(&b, 1.6, &LayerArtOptions::default());
    let ms = t.elapsed().as_secs_f64() * 1e3;
    assert_eq!(rep.tracks, 45_000);
    assert_eq!(rep.vias, 6_000);
    assert_eq!(rep.pads, 5_000);
    assert_eq!(rep.arcs, 2_000);
    assert_eq!(rep.texts, 1_000);
    let tris: usize = ls.iter().map(|l| l.mesh.triangles()).sum();
    println!(
        "layer art: {ms:.0} ms, {tris} triangles, {} vertices",
        ls.iter().map(|l| l.mesh.positions.len()).sum::<usize>()
    );
    assert!(
        ms < tr_3d::perf::budget_ms(2000.0),
        "layer art {ms:.0} ms (budget 2000)"
    );
}

#[test]
fn designator_text_resolves_and_mirrors() {
    let mut bb = tr_model::Board::builder(2, tr_model::mm(1.6));
    bb.outline(tr_model::Contour::rect(tr_model::Rect::new(
        tr_model::Point::mm(0.0, 0.0),
        tr_model::Point::mm(20.0, 20.0),
    )));
    let c = bb.add_component(
        "R7",
        "0603",
        tr_model::Point::mm(10.0, 10.0),
        0.0,
        Side::Bottom,
    );
    let t = bb.add_text(
        Layer::Overlay(Side::Bottom),
        tr_model::Point::mm(10.0, 10.0),
        tr_model::mm(1.0),
        ".Designator",
    );
    {
        let tm = bb.text_mut(t).unwrap();
        tm.component = Some(c);
        tm.mirrored = true;
    }
    let mut tt = bb.add_text(
        Layer::Overlay(Side::Top),
        tr_model::Point::mm(2.0, 2.0),
        tr_model::mm(1.0),
        "TT",
    );
    bb.text_mut(tt).unwrap().font = tr_model::Font::TrueType {
        name: "Arial".into(),
        bold: false,
        italic: false,
    };
    tt = bb.add_text(
        Layer::Copper(0),
        tr_model::Point::mm(2.0, 15.0),
        tr_model::mm(1.0),
        "CU",
    );
    let _ = tt;
    let b = bb.build();
    let (ls, rep) = layer_art(&b, 1.6, &LayerArtOptions::default());
    assert_eq!(
        (rep.texts, rep.texts_skipped, rep.texts_truetype),
        (3, 0, 1)
    );
    let silk = &layer(&ls, Layer::Overlay(Side::Bottom)).mesh;
    let (lo, hi) = silk.bbox().unwrap();
    // "R7" mirrored: ink runs left of the anchor, 0 … 1 mm above it
    assert!(
        hi[0] <= 10.0 + 1e-4
            && lo[0] < 9.0
            && (lo[1] - 10.0).abs() < 1e-3
            && (hi[1] - 11.0).abs() < 1e-3,
        "{lo:?} {hi:?}"
    );
    assert!(layer(&ls, Layer::Copper(0)).mesh.triangles() > 0);
}

#[test]
fn step_export_with_layers() {
    use tr_3d::check::{check_solids, check_syntax};
    use tr_3d::from_model::export_board_step_bodies;
    use tr_3d::mesh::{tessellate, MeshOptions};
    let b = synth::artwork_board();
    let lo = LayerArtOptions {
        tol: 0.0005,
        ..Default::default()
    };
    let opts = ModelExportOptions {
        layers: Some(lo.clone()),
        ..Default::default()
    };
    let (text, rep) = export_board_step_bodies(
        &b,
        &BTreeMap::new(),
        &opts,
        "artwork.step",
        "2026-10-30T00:00:00",
    )
    .unwrap();
    let syn = check_syntax(&text);
    assert!(syn.ok(), "{:?}", syn.errors);
    assert_eq!(
        (rep.instances, rep.generated),
        (0, 4),
        "one generated part per layer"
    );
    let f = tr_3d::p21::parse(&text).unwrap();
    let (shapes, _) = tr_3d::layers::layer_shapes(&b, 1.6, &lo);
    let items: usize = shapes.iter().map(|l| l.items.len()).sum();
    let solids = check_solids(&f);
    assert_eq!(solids.len(), 1 + items);
    for s in &solids {
        assert!(s.errors.is_empty(), "solid #{}: {:?}", s.solid, s.errors);
    }
    for l in ["TOP_LAYER", "BOTTOM_LAYER", "TOP_OVERLAY", "BOTTOM_OVERLAY"] {
        assert!(text.contains(&format!("'{l}'")), "{l} part missing");
    }
    // meshing the exported file gives the board + the layer prisms at the same place
    let (m, _) = tessellate(
        &text,
        &MeshOptions {
            own_only: true,
            ..MeshOptions::with_tolerance(0.0005, 0.002)
        },
    )
    .unwrap();
    let (ls, _) = layer_art(&b, 1.6, &lo);
    let spec = tr_3d::from_model::board_spec(&b, &opts).0;
    let expect = tr_3d::view::board_mesh(&spec, 0.0005).volume()
        + ls.iter().map(|l| l.mesh.volume()).sum::<f64>();
    assert!(
        ((m.volume() - expect) / expect).abs() < 1e-3,
        "{} vs {expect}",
        m.volume()
    );
    let (lo3, hi3) = m.bbox().unwrap();
    assert!(
        (lo3[2] + 0.05).abs() < 1e-4 && (hi3[2] - 1.65).abs() < 1e-4,
        "{lo3:?} {hi3:?}"
    );
}

/// tr-model 0.8: hidden designator / comment texts are not drawn.
#[test]
fn hidden_texts_are_not_drawn() {
    let mut bb = tr_model::Board::builder(2, tr_model::mm(1.6));
    bb.outline(tr_model::Contour::rect(tr_model::Rect::new(
        tr_model::Point::mm(0.0, 0.0),
        tr_model::Point::mm(20.0, 20.0),
    )));
    let c = bb.add_component(
        "R7",
        "0603",
        tr_model::Point::mm(10.0, 10.0),
        0.0,
        Side::Top,
    );
    let shown = bb.add_text(
        Layer::Overlay(Side::Top),
        tr_model::Point::mm(2.0, 2.0),
        tr_model::mm(1.0),
        "AB",
    );
    let hidden = bb.add_text(
        Layer::Overlay(Side::Top),
        tr_model::Point::mm(10.0, 10.0),
        tr_model::mm(1.0),
        ".Designator",
    );
    {
        let tm = bb.text_mut(hidden).unwrap();
        tm.component = Some(c);
        tm.hidden = true;
    }
    let _ = shown;
    let b = bb.build();
    let (ls, rep) = layer_art(&b, 1.6, &LayerArtOptions::default());
    assert_eq!((rep.texts, rep.texts_hidden), (1, 1));
    let (_, hi) = layer(&ls, Layer::Overlay(Side::Top)).mesh.bbox().unwrap();
    assert!(
        hi[0] < 5.0 && hi[1] < 4.0,
        "only the shown text near (2, 2): {hi:?}"
    );
}

fn one_text_board(
    font: tr_model::Font,
    text: &str,
    stroke: f64,
    inverted: Option<f64>,
    rot: f64,
    mirrored: bool,
) -> tr_model::Board {
    let mut bb = tr_model::Board::builder(2, tr_model::mm(1.6));
    bb.outline(tr_model::Contour::rect(tr_model::Rect::new(
        tr_model::Point::mm(0.0, 0.0),
        tr_model::Point::mm(20.0, 20.0),
    )));
    let t = bb.add_text(
        Layer::Overlay(Side::Top),
        tr_model::Point::mm(10.0, 10.0),
        tr_model::mm(1.0),
        text,
    );
    let tm = bb.text_mut(t).unwrap();
    tm.font = font;
    tm.stroke_width = tr_model::mm(stroke);
    tm.rotation = rot;
    tm.mirrored = mirrored;
    tm.inverted = inverted.map(|m| (tr_model::mm(m), tr_model::mm(m)));
    bb.build()
}

/// tr-model 0.10: TrueType texts are drawn with the stroke font (a record
/// without a usable width gets a tenth of the height).
#[test]
fn truetype_texts_drawn_with_stroke_font() {
    let tt = tr_model::Font::TrueType {
        name: "Arial".into(),
        bold: false,
        italic: false,
    };
    let o = opts();
    let area = |b: &tr_model::Board| {
        layer(&layer_art(b, 1.6, &o).0, Layer::Overlay(Side::Top))
            .mesh
            .volume()
            / o.silk_thickness
    };
    let (_, rep) = layer_art(
        &one_text_board(tt.clone(), "-", 0.0, None, 0.0, false),
        1.6,
        &o,
    );
    assert_eq!(
        (rep.texts, rep.texts_truetype, rep.texts_skipped),
        (1, 1, 0)
    );
    // '-' = one segment of 3 units, u = (h − w) / 8 with w = 0.1 h
    let a0 = area(&one_text_board(tt.clone(), "-", 0.0, None, 0.0, false));
    let e0 = stadium(3.0 * 0.9 / 8.0, 0.1);
    // (end caps of radius 0.05 polygonised at 0.5 µm chord tolerance: −0.2 %)
    assert!((a0 - e0).abs() < 5e-3 * e0, "{a0} vs {e0}");
    // a usable width is kept, identical to the stroke font
    let a1 = area(&one_text_board(tt, "-", 0.2, None, 0.0, false));
    let a2 = area(&one_text_board(
        tr_model::Font::Stroke,
        "-",
        0.2,
        None,
        0.0,
        false,
    ));
    assert!(
        (a1 - a2).abs() < 1e-9 && (a1 - stadium(0.3, 0.2)).abs() < 5e-3 * a1,
        "{a1} {a2}"
    );
}

/// tr-model 0.10: an inverted text is its box minus the strokes.
#[test]
fn inverted_text_is_knocked_out_of_its_box() {
    use tr_3d::layers::inverted_box;
    let o = opts();
    for (rot, mir) in [(0.0, false), (90.0, false), (30.0, true), (270.0, true)] {
        let b = one_text_board(tr_model::Font::Stroke, "-", 0.2, Some(0.25), rot, mir);
        let (ls, rep) = layer_art(&b, 1.6, &o);
        assert_eq!((rep.texts, rep.texts_inverted), (1, 1));
        let m = &layer(&ls, Layer::Overlay(Side::Top)).mesh;
        assert_eq!(m.open_edges(), 0);
        // '-' ink spans x 0.05 … 0.55, box x −0.25 … 0.8, y −0.25 … 1.25
        let expect = 1.05 * 1.5 - stadium(0.3, 0.2);
        let a = m.volume() / o.silk_thickness;
        assert!(
            (a - expect).abs() < 2e-3 * expect,
            "rot {rot} mir {mir}: {a} vs {expect}"
        );
        // the box turns / mirrors about the anchor like the text; CCW
        let bx = inverted_box("-", [10.0, 10.0], 1.0, 0.2, rot, mir, 0.25, 0.25);
        let sa: f64 = (0..4)
            .map(|i| bx[i][0] * bx[(i + 1) % 4][1] - bx[(i + 1) % 4][0] * bx[i][1])
            .sum::<f64>()
            / 2.0;
        assert!((sa - 1.05 * 1.5).abs() < 1e-9, "{sa}");
        let laid = tr_3d::font::layout("-", [10.0, 10.0], 1.0, 0.2, rot, mir);
        let (lo, hi) = m.bbox().unwrap();
        for p in laid.strokes.iter().flatten() {
            assert!(
                (p[0] as f32) > lo[0]
                    && (p[0] as f32) < hi[0]
                    && (p[1] as f32) > lo[1]
                    && (p[1] as f32) < hi[1]
            );
        }
        let far = bx
            .iter()
            .map(|q| ((q[0] - 10.0).powi(2) + (q[1] - 10.0).powi(2)).sqrt())
            .fold(0.0, f64::max);
        assert!(
            (far - (0.8f64.powi(2) + 1.25f64.powi(2)).sqrt()).abs() < 1e-9,
            "{far}"
        );
    }
    // empty inverted text: the cell 0 … h plus margins
    let b = one_text_board(tr_model::Font::Stroke, "", 0.2, Some(0.25), 0.0, false);
    let (ls, rep) = layer_art(&b, 1.6, &o);
    assert_eq!(rep.texts_inverted, 1);
    let a = layer(&ls, Layer::Overlay(Side::Top)).mesh.volume() / o.silk_thickness;
    assert!((a - 0.5 * 1.5).abs() < 1e-6, "{a}");
}

/// Inverted and TrueType texts go into the STEP export as valid solids.
#[test]
fn inverted_text_step_export() {
    use tr_3d::check::{check_solids, check_syntax};
    use tr_3d::from_model::export_board_step_bodies;
    for (font, inv) in [
        (tr_model::Font::Stroke, Some(0.25)),
        (
            tr_model::Font::TrueType {
                name: "Arial".into(),
                bold: true,
                italic: false,
            },
            Some(0.1),
        ),
    ] {
        let b = one_text_board(font, "A8", 0.15, inv, 45.0, true);
        let opts = ModelExportOptions {
            layers: Some(opts()),
            ..Default::default()
        };
        let (text, _) = export_board_step_bodies(
            &b,
            &BTreeMap::new(),
            &opts,
            "inv.step",
            "2026-11-02T00:00:00",
        )
        .unwrap();
        let syn = check_syntax(&text);
        assert!(syn.ok(), "{:?}", syn.errors);
        let f = tr_3d::p21::parse(&text).unwrap();
        let solids = check_solids(&f);
        assert!(solids.len() >= 2, "board + knocked-out box");
        for s in &solids {
            assert!(s.errors.is_empty(), "solid #{}: {:?}", s.solid, s.errors);
        }
    }
}
