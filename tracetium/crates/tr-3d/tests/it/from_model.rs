//! Board → STEP from the shared document model (tr-model).
use std::collections::BTreeMap;
use tr_3d::check::{check_solids, check_syntax};
use tr_3d::from_model::{
    board_spec, contour_profile, export_board_step, ModelExportOptions, ModelRef,
};
use tr_3d::geom::Transform;
use tr_3d::mesh::{tessellate, MeshOptions};
use tr_3d::synth::{model_board as sample_board, rounded_contour as rounded_outline};
use tr_3d::{brep, p21, synth};
use tr_model::{ArcEdge, Contour, Point, Vertex};

fn resolve(c: &tr_model::Component) -> Option<ModelRef> {
    let key = match c.footprint.as_str() {
        "SOIC8" => "soic8",
        "QFN16" => "qfn16",
        "HDR4" => "conn4",
        _ => return None,
    };
    Some(ModelRef {
        key: key.into(),
        offset: Transform::IDENTITY,
    })
}

fn models() -> BTreeMap<String, p21::StepFile> {
    synth::catalog()
        .into_iter()
        .map(|(k, f)| (k.to_string(), f))
        .collect()
}

#[test]
fn contour_conversion() {
    let p = contour_profile(&rounded_outline(60.0, 40.0, 3.0));
    let exact = 60.0 * 40.0 - (4.0 - std::f64::consts::PI) * 9.0;
    assert!(
        (brep::signed_area(&p) - exact).abs() < 1e-2,
        "{}",
        brep::signed_area(&p)
    );
    let c = contour_profile(&Contour {
        vertices: vec![Vertex {
            p: Point::mm(2.0, 0.0),
            arc: Some(ArcEdge {
                center: Point::ORIGIN,
                ccw: true,
            }),
        }],
    });
    assert_eq!(c.len(), 2, "full circle split in two arcs");
    assert!((brep::signed_area(&c) - 4.0 * std::f64::consts::PI).abs() < 1e-2);
}

#[test]
fn board_spec_from_model() {
    let b = sample_board();
    let (spec, warn) = board_spec(&b, &ModelExportOptions::default());
    assert!((spec.thickness - 1.6).abs() < 1e-6, "{}", spec.thickness);
    // 4 header + 2 through vias (blind skipped, duplicate merged, overlap + edge skipped)
    assert_eq!(spec.holes.len(), 6, "{:?}\n{warn:?}", spec.holes);
    assert_eq!(spec.slots.len(), 1);
    let s = spec.slots[0];
    assert!(
        (s.0 - 55.0).abs() < 1e-9
            && (s.1 - 9.3).abs() < 1e-9
            && (s.3 - 10.7).abs() < 1e-9
            && (s.4 - 1.0).abs() < 1e-9,
        "{s:?}"
    );
    assert_eq!(spec.cutouts.len(), 3, "circle + region + square hole");
    assert_eq!(warn.len(), 2, "{warn:?}");
    assert!(
        warn.iter().any(|w| w.contains("overlaps"))
            && warn.iter().any(|w| w.contains("board edge"))
    );
}

#[test]
fn model_board_exports_valid_step() {
    let b = sample_board();
    let (text, rep) = export_board_step(
        &b,
        &models(),
        resolve,
        &ModelExportOptions::default(),
        "model_board.step",
        "2026-10-30T00:00:00",
    )
    .unwrap();
    assert!(check_syntax(&text).ok());
    assert_eq!(rep.instances, 3);
    assert_eq!(rep.skipped, vec!["X1".to_string()]);
    let f = p21::parse(&text).unwrap();
    let board_solid = check_solids(&f)
        .into_iter()
        .max_by_key(|s| s.faces)
        .unwrap();
    assert!(board_solid.errors.is_empty(), "{:?}", board_solid.errors);
    // genus = holes + slots + cutouts = 6 + 1 + 3
    assert_eq!(board_solid.genus, Some(10));
    let (spec, _) = board_spec(&b, &ModelExportOptions::default());
    let (m, cov) = tessellate(
        &export_board_step(
            &b,
            &BTreeMap::new(),
            |_| None,
            &ModelExportOptions::default(),
            "b",
            "t",
        )
        .unwrap()
        .0,
        &MeshOptions::default(),
    )
    .unwrap();
    assert_eq!(cov.faces_failed, 0, "{}", cov.report());
    let exact = brep::extrusion_volume(&spec.loops(), spec.thickness);
    assert!(
        (m.volume() - exact).abs() / exact < 2e-3,
        "{} vs {exact}",
        m.volume()
    );
    // bottom component below the board, top components above
    let (am, _) = tessellate(&text, &MeshOptions::default()).unwrap();
    let (lo, hi) = am.bbox().unwrap();
    assert!(lo[2] < -0.5 && hi[2] > 2.0, "{lo:?} {hi:?}");
}

#[test]
fn vias_optional() {
    let b = sample_board();
    let opts = ModelExportOptions {
        vias: false,
        ..Default::default()
    };
    let (spec, warn) = board_spec(&b, &opts);
    assert_eq!(spec.holes.len(), 4);
    assert!(warn.is_empty(), "{warn:?}");
    let opts = ModelExportOptions {
        min_drill_mm: 0.5,
        ..Default::default()
    };
    assert_eq!(board_spec(&b, &opts).0.holes.len(), 4);
}

// ---- tr-model 0.3.0 bodies ------------------------------------------------

#[test]
fn body_transform_follows_model_convention() {
    use tr_3d::from_model::body_transform;
    use tr_3d::geom::v3;
    let b = synth::model_board_with_bodies();
    let th = 1.6;
    let get = |d: &str| {
        let c = b
            .components()
            .iter()
            .find(|c| c.designator == d)
            .unwrap()
            .id;
        b.bodies_of(c).next().unwrap().clone()
    };
    // top, rotated 90°: model origin on the top face, model +X → board +Y, +Z up
    let t = body_transform(&get("U1"), th);
    assert!((t.apply(v3(0.0, 0.0, 0.0)) - v3(20.0, 15.0, th)).len() < 1e-9);
    assert!((t.apply_vec(v3(1.0, 0.0, 0.0)) - v3(0.0, 1.0, 0.0)).len() < 1e-9);
    assert!((t.apply_vec(v3(0.0, 0.0, 1.0)) - v3(0.0, 0.0, 1.0)).len() < 1e-9);
    // bottom: S = Rx(180°) → model +Z points down, origin dz below the bottom face
    let u = body_transform(&get("U2"), th);
    assert!((u.apply(v3(0.0, 0.0, 0.0)) - v3(40.0, 15.0, -0.1)).len() < 1e-9);
    assert!((u.apply_vec(v3(0.0, 0.0, 1.0)) - v3(0.0, 0.0, -1.0)).len() < 1e-9);
    let a = 30f64.to_radians();
    assert!((u.apply_vec(v3(1.0, 0.0, 0.0)) - v3(a.cos(), -a.sin(), 0.0)).len() < 1e-9);
}

/// A body tilted about all three axes, on the top and on the bottom side: model points end at measured board points
/// (written out, not computed with the crate's own transform).
#[test]
fn body_transform_of_a_tilted_body() {
    use tr_3d::from_model::body_transform;
    use tr_3d::geom::v3;
    use tr_model::units::mm;
    let b = synth::model_board_with_bodies();
    let mut body = b.bodies().iter().next().unwrap().clone();
    body.position = Point::mm(10.0, 5.0);
    body.rotation = [20.0, 30.0, 220.0];
    body.dz = mm(0.5);
    let th = 1.6;
    // model point, expected on the top, expected on the bottom
    let cases = [
        ([0.0, 0.0, 0.0], [10.0, 5.0, 2.1], [10.0, 5.0, -0.5]),
        (
            [1.0, 0.0, 0.0],
            [9.336586, 4.443330, 1.6],
            [9.336586, 5.556670, 0.0],
        ),
        (
            [0.0, 2.0, 0.0],
            [10.946043, 3.340461, 2.692396],
            [10.946043, 6.659539, -1.092396],
        ),
        (
            [0.0, 0.0, 3.0],
            [8.260692, 4.879974, 4.541393],
            [8.260692, 5.120026, -2.941393],
        ),
    ];
    for (side, pick) in [(tr_model::Side::Top, 0), (tr_model::Side::Bottom, 1)] {
        body.side = side;
        let t = body_transform(&body, th);
        for (m, top, bottom) in cases {
            let want = [top, bottom][pick];
            let got = t.apply(v3(m[0], m[1], m[2]));
            assert!(
                (got.x - want[0]).abs() < 1e-5
                    && (got.y - want[1]).abs() < 1e-5
                    && (got.z - want[2]).abs() < 1e-5,
                "{side:?} {m:?}: {got:?} vs {want:?}"
            );
        }
    }
}

#[test]
fn board_with_bodies_exports_valid_step() {
    use tr_3d::from_model::export_board_step_bodies;
    let b = synth::model_board_with_bodies();
    let (text, rep) = export_board_step_bodies(
        &b,
        &models(),
        &ModelExportOptions::default(),
        "bodies.step",
        "2026-10-30T00:00:00",
    )
    .unwrap();
    let r = check_syntax(&text);
    assert!(r.ok(), "{:?}", r.errors);
    let f = p21::parse(&text).unwrap();
    for s in check_solids(&f) {
        assert!(s.errors.is_empty(), "solid #{}: {:?}", s.solid, s.errors);
    }
    assert_eq!(rep.skipped, vec!["X1".to_string()], "{rep:?}");
    // board + soic8 + qfn16 + extruded J1
    let (m, cov) = tessellate(&text, &MeshOptions::default()).unwrap();
    assert_eq!(cov.faces_failed, 0, "{}", cov.report());
    let (lo, hi) = m.bbox().unwrap();
    assert!(
        hi[2] as f64 >= 1.6 + 3.0 - 1e-3,
        "extruded J1 reaches 3 mm above the top: {hi:?}"
    );
    assert!((lo[2] as f64) < -0.1, "bottom QFN below the board: {lo:?}");
    // extruded body volume is exact: 10 × 2.5 × 2.5
    let (gen_pls, generated, notes) = tr_3d::from_model::body_placements(&b, 1.6);
    assert!(notes.is_empty());
    assert_eq!(gen_pls.len(), 4);
    let ex = generated.values().next().unwrap();
    let (em, _) = tessellate(&ex.to_string(), &MeshOptions::default()).unwrap();
    assert!((em.volume() - 62.5).abs() < 1e-6, "{}", em.volume());
}

/// QUEUE Q-249: every placement comes with the side its body is mounted on, and the geometry agrees with it: a bottom
/// body lies below the board, a top one above. The placements themselves are the ones the STEP export writes.
#[test]
fn placed_bodies_carry_the_side_of_their_body() {
    use tr_3d::from_model::{body_placements, placed_bodies};
    use tr_model::units::mm;
    use tr_model::Side::{Bottom, Top};
    let mut b = tr_model::BoardBuilder::from_board(synth::model_board_with_bodies());
    // free extruded bodies on both sides: an L (polygon) and a full circle (one arc)
    let ell = tr_model::Contour::from_points([
        Point::mm(2.0, 2.0),
        Point::mm(8.0, 2.0),
        Point::mm(8.0, 4.0),
        Point::mm(4.0, 4.0),
        Point::mm(4.0, 9.0),
        Point::mm(2.0, 9.0),
    ]);
    let circle = tr_model::Contour::circle(Point::mm(50.0, 30.0), mm(2.0));
    for (side, layer) in [(Top, 13), (Bottom, 14)] {
        for outline in [&ell, &circle] {
            let layer = tr_model::Layer::Mechanical(layer);
            let model = tr_model::BodyModel::Extruded;
            let id = b.add_body(None, layer, side, model, Point::mm(0.0, 0.0), [0.0; 3], 0);
            let body = b.body_mut(id).unwrap();
            body.outline = outline.clone();
            (body.standoff, body.overall) = (mm(0.5), mm(3.0));
        }
    }
    let b = b.build();
    let th = 1.6;
    let (placed, generated, _) = placed_bodies(&b, th);
    let (plain, _, _) = body_placements(&b, th);
    assert_eq!(placed.len(), b.bodies().len());
    let models = models();
    let mut seen = [0; 2];
    for (((side, pl), body), p) in placed.iter().zip(b.bodies()).zip(&plain) {
        assert_eq!(*side, body.side, "{}", pl.refdes);
        let (t, u) = (pl.transform(th), p.transform(th));
        assert_eq!((&pl.model, t.r, t.t), (&p.model, u.r, u.t));
        let Some(f) = generated.get(&pl.model).or_else(|| models.get(&pl.model)) else {
            assert_eq!(pl.refdes, "X1", "only X1 has no model");
            continue;
        };
        let (m, _) = tessellate(&f.to_string(), &MeshOptions::default()).unwrap();
        for q in &m.positions {
            let z = t
                .apply(tr_3d::geom::v3(q[0].into(), q[1].into(), q[2].into()))
                .z;
            match side {
                Top => assert!(z > th - 1e-3, "{}: z {z}", pl.refdes),
                Bottom => assert!(z < 1e-3, "{}: z {z}", pl.refdes),
            }
        }
        seen[usize::from(*side == Bottom)] += 1;
    }
    assert_eq!(
        seen,
        [4, 3],
        "top: U1, J1 and two free ones; bottom: U2 and two free ones"
    );
}

#[test]
fn bodies_scene_matches_step_export() {
    use tr_3d::from_model::{bodies_scene, export_board_step_bodies};
    let b = synth::model_board_with_bodies();
    let mut meshes = BTreeMap::new();
    for (k, f) in models() {
        meshes.insert(
            k,
            tessellate(&f.to_string(), &MeshOptions::default())
                .unwrap()
                .0,
        );
    }
    let (glb, rep) = bodies_scene(&b, &meshes, &ModelExportOptions::default(), 0.01);
    assert_eq!(rep.missing, vec!["X1".to_string()]);
    assert_eq!(rep.instances, 4); // board + U1 + U2 + J1
    assert_eq!(&glb[0..4], b"glTF");
    // same placements as the STEP export (shared Placement::transform): the
    // world bbox of the placed meshes equals the tessellated STEP bbox
    let (pls, generated, _) = tr_3d::from_model::body_placements(&b, 1.6);
    let mut lo = [0.0f64, 0.0, 0.0];
    let mut hi = [60.0f64, 40.0, 1.6];
    for pl in &pls {
        let m = match meshes.get(&pl.model) {
            Some(m) => m.clone(),
            None => match generated.get(&pl.model) {
                Some(f) => {
                    tessellate(&f.to_string(), &MeshOptions::default())
                        .unwrap()
                        .0
                }
                None => continue,
            },
        };
        let t = pl.transform(1.6);
        for p in &m.positions {
            let q = t.apply(tr_3d::geom::v3(p[0] as f64, p[1] as f64, p[2] as f64));
            for (k, v) in [q.x, q.y, q.z].into_iter().enumerate() {
                lo[k] = lo[k].min(v);
                hi[k] = hi[k].max(v);
            }
        }
    }
    let (text, _) =
        export_board_step_bodies(&b, &models(), &ModelExportOptions::default(), "b.step", "t")
            .unwrap();
    let (m, _) = tessellate(&text, &MeshOptions::default()).unwrap();
    let (a0, a1) = m.bbox().unwrap();
    for k in 0..3 {
        assert!(
            (lo[k] - a0[k] as f64).abs() < 0.02 && (hi[k] - a1[k] as f64).abs() < 0.02,
            "placed {lo:?}..{hi:?} vs step {a0:?}..{a1:?}"
        );
    }
}

#[test]
fn embedded_model_streams_inflate() {
    use tr_3d::from_model::{embedded_step, EmbeddedError};
    let text = synth::chip_0603().to_string();
    let z = miniz_oxide::deflate::compress_to_vec_zlib(text.as_bytes(), 6);
    assert_eq!(embedded_step(&z).unwrap(), text);
    let raw = miniz_oxide::deflate::compress_to_vec(text.as_bytes(), 6);
    assert_eq!(embedded_step(&raw).unwrap(), text);
    assert_eq!(embedded_step(text.as_bytes()).unwrap(), text);
    assert!(matches!(
        embedded_step(b"not a model"),
        Err(EmbeddedError::Inflate(_))
    ));
    let z2 = miniz_oxide::deflate::compress_to_vec_zlib(b"hello", 6);
    assert_eq!(embedded_step(&z2), Err(EmbeddedError::NotStep));
}

/// Embedded models through the cache by their stored checksum: the stream is
/// read and inflated only on the first lookup; same checksum later → hit
/// without calling the loader; empty checksum → content-keyed.
#[test]
fn embedded_model_mesh_cached_by_checksum() {
    use std::cell::Cell;
    use tr_3d::cache::MeshCache;
    use tr_3d::from_model::embedded_model_mesh;
    let dir = std::env::temp_dir().join(format!(
        "es3d-embcache-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let cache = MeshCache::new(&dir, MeshOptions::default()).unwrap();
    let text = synth::chip_0603().to_string();
    let z = miniz_oxide::deflate::compress_to_vec_zlib(text.as_bytes(), 6);
    let mut em = tr_model::EmbeddedModel {
        id: "{M1}".into(),
        name: "R0603.step".into(),
        checksum: "123456789".into(),
        rotation: [0.0; 3],
        dz: 0,
        stream: Some(0),
    };
    let loads = Cell::new(0);
    let load = || {
        loads.set(loads.get() + 1);
        Ok(z.clone())
    };
    let r1 = embedded_model_mesh(&cache, &em, load).unwrap();
    assert!(!r1.hit && r1.mesh.triangles() > 0);
    let r2 = embedded_model_mesh(&cache, &em, load).unwrap();
    assert!(r2.hit);
    assert_eq!(r2.mesh, r1.mesh);
    assert_eq!(loads.get(), 1, "a checksum hit must not read the stream");
    // another checksum with the same bytes: loader called, content cache hit
    em.checksum = "987".into();
    let r3 = embedded_model_mesh(&cache, &em, load).unwrap();
    assert!(r3.hit && loads.get() == 2);
    // no checksum: always loads, content-keyed
    em.checksum.clear();
    let r4 = embedded_model_mesh(&cache, &em, load).unwrap();
    assert!(r4.hit && loads.get() == 3 && r4.key == r1.key);
    // broken stream → error, nothing cached under the alias
    em.checksum = "bad".into();
    assert!(embedded_model_mesh(&cache, &em, || Ok(b"garbage".to_vec())).is_err());
    assert!(!cache.path_for(&cache.alias_key("embedded:bad")).exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// tr-model 0.11 `flip_component` (RefEDA `L`): a flipped body should be the
/// physical mirror image of the unflipped one about the vertical plane
/// x = axis (turned over, i.e. rotated 180° about that line through the board's
/// mid-plane) so that it stays over its mirrored pads. With the documented
/// bottom convention (S = Rx(180°)) that needs rotation[2] → rotation[2] + 180°;
/// tr-model 0.11 sets 360° − rotation[2], which leaves the body turned by 180°
/// about Z against its pads (MODEL_REQUESTS 8). Fixed in tr-model 0.13.1 (rotation[2] + 180°) – no longer ignored.
#[test]
fn flipped_body_is_the_mirror_image_of_the_unflipped_one() {
    flipped_body_check(|_| {});
}

/// The convention request 8 asked for, now what tr-model 0.13.1 stores (= RefEDA's own flip, oracle
/// R20261103T0108): the flip maps rotation[2] r → r + 180° (mod 360) in both directions, so flipping twice restores the
/// value (before 0.13.1 this test applied the 180° − r correction to the 0.11 value 360° − r).
#[test]
fn flipped_body_with_rotation_plus_180_is_the_mirror_image() {
    for theta in [0.0, 30.0, 90.0, 215.0] {
        let mut bb = tr_model::Board::builder(2, tr_model::mm(1.6));
        let c = bb.add_component(
            "U1",
            "SOIC8",
            tr_model::Point::mm(12.0, 15.0),
            theta,
            tr_model::Side::Top,
        );
        let bid = bb.add_body(
            Some(c),
            tr_model::Layer::Overlay(tr_model::Side::Top),
            tr_model::Side::Top,
            tr_model::BodyModel::Step {
                model_id: "m".into(),
            },
            tr_model::Point::mm(12.0, 15.0),
            [0.0, 0.0, theta],
            0,
        );
        assert!(bb.flip_component(c, tr_model::mm(20.0)));
        let r = bb.body_mut(bid).unwrap().rotation[2];
        assert!(
            (r - (theta + 180.0) % 360.0).abs() < 1e-9,
            "θ {theta}: stored {r}"
        );
        assert!(bb.flip_component(c, tr_model::mm(20.0)));
        assert!((bb.body_mut(bid).unwrap().rotation[2] - theta).abs() < 1e-9);
    }
    flipped_body_check(|_| {});
}

fn flipped_body_check(fix: impl Fn(&mut tr_model::ComponentBody)) {
    use tr_3d::from_model::body_transform;
    use tr_3d::geom::v3;
    let t = 1.6;
    for theta in [0.0, 30.0, 90.0, 215.0] {
        let mut bb = tr_model::Board::builder(2, tr_model::mm(t));
        bb.outline(tr_model::Contour::rect(tr_model::Rect::new(
            tr_model::Point::mm(0.0, 0.0),
            tr_model::Point::mm(40.0, 40.0),
        )));
        let c = bb.add_component(
            "U1",
            "SOIC8",
            tr_model::Point::mm(12.0, 15.0),
            theta,
            tr_model::Side::Top,
        );
        let bid = bb.add_body(
            Some(c),
            tr_model::Layer::Overlay(tr_model::Side::Top),
            tr_model::Side::Top,
            tr_model::BodyModel::Step {
                model_id: "m".into(),
            },
            tr_model::Point::mm(12.0, 15.0),
            [0.0, 0.0, theta],
            0,
        );
        let before = body_transform(&bb.body_mut(bid).unwrap().clone(), t);
        let axis = 20.0;
        assert!(bb.flip_component(c, tr_model::mm(axis)));
        let mut body = bb.body_mut(bid).unwrap().clone();
        fix(&mut body);
        let after = body_transform(&body, t);
        for l in [v3(1.0, 0.5, 0.0), v3(-2.0, 0.7, 1.3), v3(0.3, -1.1, 0.4)] {
            let w = before.apply(l);
            let w2 = after.apply(l);
            let expect = v3(2.0 * axis - w.x, w.y, t - w.z);
            assert!(
                (w2.x - expect.x).abs() < 1e-6
                    && (w2.y - expect.y).abs() < 1e-6
                    && (w2.z - expect.z).abs() < 1e-6,
                "θ {theta}: {w2:?} vs {expect:?}"
            );
        }
    }
}
