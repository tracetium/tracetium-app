//! End-to-end path with the main runner's reader on a synthetic PcbDoc:
//! tr-io-refeda writes its own sample board; this test adds a STEP body, an
//! extruded body and an embedded model (zlib STEP stream, as the reference
//! tool stores them) with the `cfb` crate, reads the file back with
//! `tr_io_refeda::pcbdoc::read_pcbdoc`, meshes the embedded model through the
//! cache (stream loaded by `read_embedded_model_raw` on a miss only) and
//! exports / views the board with its bodies. Synthetic data only; the record
//! layout is the one tr-io-refeda reads (self-consistency, not a compatibility
//! proof).
use std::cell::Cell;
use std::collections::BTreeMap;
use std::io::Write;
use tr_3d::cache::MeshCache;
use tr_3d::check::{check_solids, check_syntax};
use tr_3d::from_model::{
    bodies_scene_layers, embedded_model_mesh, embedded_step, export_board_step_bodies,
    ModelExportOptions,
};
use tr_3d::layers::LayerArtOptions;
use tr_3d::mesh::MeshOptions;
use tr_3d::{p21, synth};
use tr_model::BodyModel;

const GUID: &str = "{0A1B2C3D-0000-4000-8000-000000000603}";

fn rec(s: &str) -> Vec<u8> {
    let mut b = s.as_bytes().to_vec();
    b.push(0);
    let mut out = (b.len() as u32).to_le_bytes().to_vec();
    out.extend(b);
    out
}

/// Body record: 18-byte head (layer, flags, net, polygon, component index at
/// 7), u32 props length, props, u32 vertex count, (f64, f64) vertices in
/// RefEDA units (1e-4 mil).
fn body_rec(component: u16, props: &str, outline_mil: &[(f64, f64)]) -> Vec<u8> {
    let mut r = vec![57u8];
    r.extend(0x000cu16.to_le_bytes());
    r.extend(0xffffu16.to_le_bytes());
    r.extend(0xffffu16.to_le_bytes());
    r.extend(component.to_le_bytes());
    r.extend([0xffu8; 9]);
    assert_eq!(r.len(), 18);
    let mut p = props.as_bytes().to_vec();
    p.push(0);
    r.extend((p.len() as u32).to_le_bytes());
    r.extend(p);
    r.extend((outline_mil.len() as u32).to_le_bytes());
    for &(x, y) in outline_mil {
        r.extend((x * 1e4).to_le_bytes());
        r.extend((y * 1e4).to_le_bytes());
    }
    let mut out = vec![12u8];
    out.extend((r.len() as u32).to_le_bytes());
    out.extend(r);
    out
}

fn write_board(path: &std::path::Path, step: &str) {
    tr_io_refeda::sample::write_sample_pcbdoc(path).unwrap();
    let mut c = cfb::open_rw(path).unwrap();
    // R1 (component index 0) at 600 / 600 mil: STEP body rotated 90°, dz 2 mil; an extruded body
    let step_props = format!(
        "|V7_LAYER=MECHANICAL13|MODEL.MODELTYPE=1|MODELID={GUID}|MODEL.2D.X=600mil|MODEL.2D.Y=600mil|MODEL.3D.ROTX=0|MODEL.3D.ROTY=0|MODEL.3D.ROTZ=90|MODEL.3D.DZ=2mil|STANDOFFHEIGHT=0mil|OVERALLHEIGHT=20mil"
    );
    let ext_props = "|V7_LAYER=MECHANICAL13|MODEL.MODELTYPE=0|MODEL.2D.X=600mil|MODEL.2D.Y=700mil|MODEL.3D.ROTX=0|MODEL.3D.ROTY=0|MODEL.3D.ROTZ=0|MODEL.3D.DZ=0mil|STANDOFFHEIGHT=4mil|OVERALLHEIGHT=40mil";
    let mut bodies = body_rec(
        0,
        &step_props,
        &[
            (570.0, 585.0),
            (630.0, 585.0),
            (630.0, 615.0),
            (570.0, 615.0),
        ],
    );
    bodies.extend(body_rec(
        0,
        ext_props,
        &[
            (560.0, 680.0),
            (640.0, 680.0),
            (640.0, 720.0),
            (560.0, 720.0),
        ],
    ));
    c.create_storage("/ComponentBodies6").unwrap();
    c.create_stream("/ComponentBodies6/Data")
        .unwrap()
        .write_all(&bodies)
        .unwrap();
    c.create_storage("/Models").unwrap();
    let models = rec(&format!(
        "|ID={GUID}|NAME=C0603.step|CHECKSUM=-123456789|ROTX=0|ROTY=0|ROTZ=0|DZ=0mil|EMBED=TRUE"
    ));
    c.create_stream("/Models/Data")
        .unwrap()
        .write_all(&models)
        .unwrap();
    let z = miniz_oxide::deflate::compress_to_vec_zlib(step.as_bytes(), 6);
    c.create_stream("/Models/0").unwrap().write_all(&z).unwrap();
    c.flush().unwrap();
}

#[test]
fn synthetic_pcbdoc_bodies_embedded_model_to_step_and_scene() {
    let dir = std::env::temp_dir().join(format!("es3d-refeda-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Bodies.PcbDoc");
    let step = synth::chip_0603().to_string();
    write_board(&path, &step);

    let (b, stats) = tr_io_refeda::pcbdoc::read_pcbdoc(&path).unwrap();
    assert_eq!(stats.bodies, 2);
    assert_eq!(stats.models, 1);
    let m = b.embedded_model(GUID).expect("embedded model");
    assert_eq!(
        (m.name.as_str(), m.checksum.as_str(), m.stream),
        ("C0603.step", "-123456789", Some(0))
    );
    let bodies: Vec<_> = b.bodies().iter().collect();
    assert!(matches!(&bodies[0].model, BodyModel::Step { model_id } if model_id == GUID));
    assert_eq!(bodies[1].model, BodyModel::Extruded);
    assert_eq!(bodies[0].rotation, [0.0, 0.0, 90.0]);

    // stored stream → STEP text (zlib) → mesh through the cache; second call hits the alias without loading
    let raw = tr_io_refeda::pcbdoc::read_embedded_model_raw(&path, 0).unwrap();
    assert_eq!(embedded_step(&raw).unwrap(), step);
    let cache = MeshCache::new(dir.join("cache"), MeshOptions::default()).unwrap();
    let loads = Cell::new(0);
    let load = || {
        loads.set(loads.get() + 1);
        tr_io_refeda::pcbdoc::read_embedded_model_raw(&path, 0)
            .map_err(|e| std::io::Error::other(e.to_string()))
    };
    let first = embedded_model_mesh(&cache, m, load).unwrap();
    assert!(!first.hit && first.mesh.triangles() > 0);
    let second = embedded_model_mesh(&cache, m, load).unwrap();
    assert!(second.hit);
    assert_eq!(loads.get(), 1, "the stream is read on a miss only");

    // STEP export with the embedded model + extruded body + layer artwork
    let mut models = BTreeMap::new();
    models.insert(GUID.to_string(), p21::parse(&step).unwrap());
    let opts = ModelExportOptions {
        layers: Some(LayerArtOptions::default()),
        ..Default::default()
    };
    let (text, rep) =
        export_board_step_bodies(&b, &models, &opts, "bodies.step", "2026-10-30T00:00:00").unwrap();
    assert!(check_syntax(&text).ok());
    assert!(rep.skipped.is_empty(), "{:?}", rep.skipped);
    let f = p21::parse(&text).unwrap();
    assert!(check_solids(&f).iter().all(|s| s.errors.is_empty()));
    // the chip sits on the top face at R1 (600 / 600 mil = 15.24 mm), turned 90°, 2 mil up
    let (mesh, _) = tr_3d::mesh::tessellate(&text, &MeshOptions::default()).unwrap();
    let th = tr_model::units::to_mm(b.stackup().thickness());
    let (lo, hi) = mesh.bbox().unwrap();
    assert!(hi[2] as f64 > th + 0.5, "{hi:?}");
    let _ = lo;

    // 3D view: board + R1 chip + extruded body + layers
    let mut meshes = BTreeMap::new();
    meshes.insert(GUID.to_string(), first.mesh.clone());
    let ((glb, srep), lrep) =
        bodies_scene_layers(&b, &meshes, &opts, Some(&LayerArtOptions::default()), 0.01);
    assert!(srep.missing.is_empty(), "{:?}", srep.missing);
    let jl = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
    let j: serde_json::Value = serde_json::from_slice(&glb[20..20 + jl]).unwrap();
    let r1: Vec<&serde_json::Value> = j["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["name"] == "R1")
        .collect();
    assert_eq!(r1.len(), 2, "STEP body + extruded body");
    let mat: Vec<f64> = r1[0]["matrix"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    // column-major: Rz(90°) and translation (15.24, 15.24, thickness + 2 mil)
    let want = [
        0.0,
        1.0,
        0.0,
        0.0,
        -1.0,
        0.0,
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
        0.0,
        15.24,
        15.24,
        th + 0.0508,
        1.0,
    ];
    assert!(
        mat.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-9),
        "{mat:?}"
    );
    let lrep = lrep.unwrap();
    assert_eq!((lrep.tracks, lrep.vias), (1, 2), "{lrep:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A slot set in this program goes through the board where the saved file has it, turned by its own angle and by that
/// of its pad.
#[test]
fn a_saved_slot_is_cut_through_the_board() {
    use tr_model::{BoardBuilder, Hole, HoleKind, PadShape, Point};
    let dir = std::env::temp_dir().join(format!("tr_3d_slot_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("Slot.PcbDoc");
    tr_io_refeda::sample::write_sample_pcbdoc(&path).unwrap();
    let sample = std::fs::read(&path).unwrap();
    let read = |bytes: &[u8]| {
        tr_io_refeda::pcbdoc::read_pcbdoc_bytes("t", bytes)
            .unwrap()
            .0
    };
    let mut b = BoardBuilder::from_board(read(&sample));
    let len = |v: f64| tr_model::units::file_len(tr_model::mm(v));
    let r = b.board().outline().bbox();
    let on_grid = tr_model::units::file_len;
    let at = Point::new(
        on_grid(r.min.x / 2 + r.max.x / 2),
        on_grid(r.min.y + tr_model::mm(3.0)),
    );
    for (dx, pad, slot) in [(-3.0, 0.0, 90.0), (3.0, 90.0, 90.0)] {
        let hole = Hole {
            kind: HoleKind::Slot {
                length: len(1.6),
                rotation: slot,
            },
            ..Hole::round(len(0.6), true)
        };
        let place = Point::new(at.x + len(dx), at.y);
        let id = b.add_th_pad(None, "S", place, PadShape::round(len(2.0)), hole, None);
        b.pad_mut(id).unwrap().rotation = pad;
    }
    tr_io_refeda::pcbwrite::write_pcbdoc(&b.build(), &sample, &path).unwrap();
    let board = read(&std::fs::read(&path).unwrap());
    let _ = std::fs::remove_dir_all(&dir);
    let (spec, _) = tr_3d::from_model::board_spec(&board, &Default::default());
    let (x, y) = (tr_model::units::to_mm(at.x), tr_model::units::to_mm(at.y));
    let mut got = spec.slots.clone();
    got.sort_by(|a, b| a.0.total_cmp(&b.0));
    let want = [
        (x - 3.0, y - 0.5, x - 3.0, y + 0.5, 0.6),
        (x + 3.5, y, x + 2.5, y, 0.6),
    ];
    assert_eq!(got.len(), 2, "{got:?}");
    for (g, w) in got.iter().zip(want) {
        let far = [g.0 - w.0, g.1 - w.1, g.2 - w.2, g.3 - w.3, g.4 - w.4];
        assert!(far.iter().all(|d| d.abs() < 1e-4), "{got:?} {want:?}");
    }
}
