//! 3D view path: direct board mesh, instanced scene .glb, STL fallback into the cache.
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::time::Instant;
use tr_3d::assembly::{export_assembly, BoardSpec, Placement, Side};
use tr_3d::brep::{self, extrusion_volume};
use tr_3d::cache::MeshCache;
use tr_3d::geom::{v3, Transform};
use tr_3d::mesh::{tessellate, Mesh, MeshOptions};
use tr_3d::stl::{read_stl, write_stl};
use tr_3d::synth;
use tr_3d::view::{board_mesh, board_scene, extrusion_mesh};

fn board(holes: usize) -> BoardSpec {
    let n = (holes as f64).sqrt().ceil().max(1.0) as usize;
    let h = (0..holes)
        .map(|i| {
            (
                5.0 + 60.0 * (i % n) as f64 / n as f64,
                5.0 + 58.0 * (i / n) as f64 / n as f64,
                0.3 + 0.1 * (i % 4) as f64,
            )
        })
        .collect();
    BoardSpec {
        name: "VIEW".into(),
        outline: brep::rounded_rect(0.0, 0.0, 100.0, 70.0, 4.0),
        cutouts: vec![brep::chamfered_rect(70.0, 50.0, 90.0, 65.0, 2.0)],
        holes: h,
        slots: vec![(10.0, 66.0, 30.0, 66.0, 1.2)],
        thickness: 1.6,
        color: None,
    }
}

/// Every undirected edge (welded by exact position) is used exactly twice,
/// once in each direction → closed, consistently oriented surface.
fn assert_closed(m: &Mesh) {
    let key = |p: [f32; 3]| p.map(|x| x.to_bits());
    let mut ids: HashMap<[u32; 3], usize> = HashMap::new();
    let vid: Vec<usize> = m
        .positions
        .iter()
        .map(|&p| {
            let n = ids.len();
            *ids.entry(key(p)).or_insert(n)
        })
        .collect();
    let mut e: HashMap<(usize, usize), i32> = HashMap::new();
    for t in m.indices.chunks(3) {
        for k in 0..3 {
            let (a, b) = (vid[t[k] as usize], vid[t[(k + 1) % 3] as usize]);
            assert_ne!(a, b, "degenerate triangle");
            *e.entry((a, b)).or_default() += 1;
        }
    }
    for (&(a, b), &c) in &e {
        assert_eq!(c, 1, "edge used {c} times in one direction");
        assert_eq!(e.get(&(b, a)), Some(&1), "edge without opposite half");
    }
}

#[test]
fn board_mesh_closed_and_exact() {
    let b = board(64);
    let m = board_mesh(&b, 0.005);
    assert_closed(&m);
    let exact = extrusion_volume(&b.loops(), b.thickness);
    let rel = (m.volume() - exact) / exact;
    assert!(
        rel.abs() < 1e-3 && rel > 0.0,
        "volume {} vs {exact}",
        m.volume()
    ); // inscribed holes → slightly more material
    let (lo, hi) = m.bbox().unwrap();
    assert!(lo[2] == 0.0 && (hi[2] - 1.6).abs() < 1e-6 && (hi[0] - 100.0).abs() < 1e-4);
    // agrees with the truck tessellation of the exported STEP solid
    let step = export_assembly(&b, &BTreeMap::new(), &[], "v", "t")
        .unwrap()
        .0;
    let (tm, cov) = tessellate(&step, &MeshOptions::default()).unwrap();
    assert_eq!(cov.faces_failed, 0);
    assert!(
        (tm.volume() - m.volume()).abs() / exact < 2e-3,
        "truck {} vs view {}",
        tm.volume(),
        m.volume()
    );
}

#[test]
fn concave_outline_and_cw_input() {
    // L-shaped outline given clockwise, a hole given counter-clockwise
    let outline = brep::reverse(&brep::polygon(&[
        [0.0, 0.0],
        [40.0, 0.0],
        [40.0, 10.0],
        [10.0, 10.0],
        [10.0, 40.0],
        [0.0, 40.0],
    ]));
    let loops = vec![outline, brep::circle([5.0, 5.0], 2.0)];
    let m = extrusion_mesh(&loops, 0.0, 1.0, 0.001);
    assert_closed(&m);
    let exact = extrusion_volume(&loops, 1.0);
    assert!((m.volume() - exact).abs() / exact < 1e-3);
}

fn glb_json(g: &[u8]) -> (Value, &[u8]) {
    assert_eq!(&g[0..4], b"glTF");
    assert_eq!(
        u32::from_le_bytes(g[8..12].try_into().unwrap()) as usize,
        g.len()
    );
    let jl = u32::from_le_bytes(g[12..16].try_into().unwrap()) as usize;
    let j: Value = serde_json::from_slice(&g[20..20 + jl]).expect("valid JSON chunk");
    let bl = u32::from_le_bytes(g[20 + jl..24 + jl].try_into().unwrap()) as usize;
    assert_eq!(&g[24 + jl..28 + jl], b"BIN\0");
    (j, &g[28 + jl..28 + jl + bl])
}

/// Structural glTF checks: views inside the buffer, accessors inside views,
/// 4-byte alignment, indices in range, node/mesh references valid.
fn validate_glb(g: &[u8]) -> Value {
    let (j, bin) = glb_json(g);
    assert_eq!(
        j["buffers"][0]["byteLength"].as_u64().unwrap() as usize,
        bin.len()
    );
    let views = j["bufferViews"].as_array().unwrap();
    for v in views {
        let (o, l) = (
            v["byteOffset"].as_u64().unwrap() as usize,
            v["byteLength"].as_u64().unwrap() as usize,
        );
        assert!(o % 4 == 0 && o + l <= bin.len());
    }
    let acc = j["accessors"].as_array().unwrap();
    for a in acc {
        let v = &views[a["bufferView"].as_u64().unwrap() as usize];
        let n = a["count"].as_u64().unwrap() as usize;
        let size = if a["type"] == "VEC3" { 12 } else { 4 };
        assert!(n * size <= v["byteLength"].as_u64().unwrap() as usize);
    }
    for m in j["meshes"].as_array().unwrap() {
        let p = &m["primitives"][0];
        let nv = acc[p["attributes"]["POSITION"].as_u64().unwrap() as usize]["count"]
            .as_u64()
            .unwrap() as u32;
        let ia = &acc[p["indices"].as_u64().unwrap() as usize];
        let v = &views[ia["bufferView"].as_u64().unwrap() as usize];
        let o = v["byteOffset"].as_u64().unwrap() as usize;
        for k in 0..ia["count"].as_u64().unwrap() as usize {
            let i = u32::from_le_bytes(bin[o + 4 * k..o + 4 * k + 4].try_into().unwrap());
            assert!(i < nv, "index out of range");
        }
    }
    let nm = j["meshes"].as_array().unwrap().len() as u64;
    for n in j["nodes"].as_array().unwrap() {
        if let Some(m) = n["mesh"].as_u64() {
            assert!(m < nm);
            if let Some(m) = n["matrix"].as_array() {
                assert_eq!(m.len(), 16);
            }
        }
    }
    j
}

fn placements() -> Vec<Placement> {
    vec![
        Placement {
            refdes: "U1".into(),
            model: "qfn".into(),
            x: 30.0,
            y: 30.0,
            rotation_deg: 45.0,
            side: Side::Top,
            model_offset: Transform::IDENTITY,
        },
        Placement {
            refdes: "U2".into(),
            model: "qfn".into(),
            x: 50.0,
            y: 30.0,
            rotation_deg: 0.0,
            side: Side::Bottom,
            model_offset: Transform::IDENTITY,
        },
        Placement {
            refdes: "J1".into(),
            model: "conn".into(),
            x: 20.0,
            y: 55.0,
            rotation_deg: 90.0,
            side: Side::Top,
            model_offset: Transform::translation(v3(0.0, 0.0, 0.1)),
        },
        Placement {
            refdes: "R1".into(),
            model: "0603".into(),
            x: 60.0,
            y: 20.0,
            rotation_deg: 180.0,
            side: Side::Bottom,
            model_offset: Transform::IDENTITY,
        },
        Placement {
            refdes: "X9".into(),
            model: "missing".into(),
            x: 1.0,
            y: 1.0,
            rotation_deg: 0.0,
            side: Side::Top,
            model_offset: Transform::IDENTITY,
        },
    ]
}

fn world_bbox(meshes: impl Iterator<Item = (Mesh, Transform)>) -> ([f64; 3], [f64; 3]) {
    let mut lo = [f64::MAX; 3];
    let mut hi = [f64::MIN; 3];
    for (m, t) in meshes {
        for p in &m.positions {
            let q = t.apply(v3(p[0] as f64, p[1] as f64, p[2] as f64));
            for (k, x) in [q.x, q.y, q.z].into_iter().enumerate() {
                lo[k] = lo[k].min(x);
                hi[k] = hi[k].max(x);
            }
        }
    }
    (lo, hi)
}

#[test]
fn scene_matches_step_export() {
    let b = board(16);
    let files: BTreeMap<String, tr_3d::p21::StepFile> = [
        ("qfn", synth::qfn(4.0, 6, 0.5)),
        ("conn", synth::connector(4)),
        ("0603", synth::chip_0603()),
    ]
    .into_iter()
    .map(|(k, f)| (k.to_string(), f))
    .collect();
    let opts = MeshOptions::default();
    let models: BTreeMap<String, Mesh> = files
        .iter()
        .map(|(k, f)| (k.clone(), tessellate(&f.to_string(), &opts).unwrap().0))
        .collect();
    let pls = placements();
    let (g, rep) = board_scene(&b, &pls, &models, 0.01);
    assert_eq!(rep.missing, vec!["X9".to_string()]);
    assert_eq!((rep.meshes, rep.instances), (4, 5)); // board + 3 models; board + 4 placements
    assert!(rep.triangles_drawn > rep.triangles_unique);
    let j = validate_glb(&g);
    let names: Vec<&str> = j["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["board_assembly", "VIEW", "U1", "U2", "J1", "R1"]);
    assert_eq!(
        j["nodes"][2]["mesh"], j["nodes"][3]["mesh"],
        "shared model mesh"
    );

    // expanded scene bbox == bbox of the tessellated STEP assembly
    let bm = board_mesh(&b, 0.01);
    let scene_items = std::iter::once((bm, Transform::IDENTITY)).chain(
        pls.iter()
            .filter_map(|p| Some((models.get(&p.model)?.clone(), p.transform(b.thickness)))),
    );
    let (slo, shi) = world_bbox(scene_items);
    let (step, _) = export_assembly(&b, &files, &pls, "s", "t").unwrap();
    let (am, _) = tessellate(&step, &opts).unwrap();
    let (alo, ahi) = world_bbox(std::iter::once((am, Transform::IDENTITY)));
    for k in 0..3 {
        assert!(
            (slo[k] - alo[k]).abs() < 0.02 && (shi[k] - ahi[k]).abs() < 0.02,
            "axis {k}: scene {slo:?}..{shi:?} vs step {alo:?}..{ahi:?}"
        );
    }
    assert!(slo[2] < -0.5, "bottom parts below the board");
}

#[test]
fn stl_fallback_through_cache() {
    let dir = std::env::temp_dir().join(format!(
        "es3d-stl-{}-{}",
        std::process::id(),
        Instant::now().elapsed().as_nanos()
    ));
    let cache = MeshCache::new(&dir, MeshOptions::default()).unwrap();
    let step = synth::soic(8).to_string();
    let native = cache.get_or_build(step.as_bytes()).unwrap();
    assert_eq!(native.meta.source, "tr-3d");
    assert!(native.meta.faces > 0 && !native.meta.needs_fallback());
    // simulate an external mesher result: the native mesh shifted by 1 mm
    let mut ext = native.mesh.clone();
    for p in &mut ext.positions {
        p[2] += 1.0;
    }
    let stl = read_stl(&write_stl(&ext)).unwrap();
    assert_eq!(stl.triangles(), ext.triangles());
    assert!((stl.volume() - ext.volume()).abs() / ext.volume().abs() < 1e-4);
    let key = cache
        .put_external(step.as_bytes(), &stl, "freecad")
        .unwrap();
    let hit = cache.get_or_build(step.as_bytes()).unwrap();
    assert!(hit.hit && hit.key == key);
    assert_eq!(hit.meta.source, "freecad");
    assert_eq!(hit.mesh.positions, stl.positions);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn timing_perf_board_mesh_and_scene() {
    let b = board(2000);
    let t = Instant::now();
    let m = board_mesh(&b, 0.01);
    let ms = t.elapsed().as_secs_f64() * 1e3;
    eprintln!(
        "PERF board mesh 2000 holes: {ms:.1} ms, {} triangles (budget 150 ms)",
        m.triangles()
    );
    assert!(
        ms < tr_3d::perf::budget_ms(150.0),
        "board mesh {ms:.1} ms (budget 150 ms × {})",
        tr_3d::perf::slack()
    );
    let models: BTreeMap<String, Mesh> = [
        ("qfn", synth::qfn(4.0, 6, 0.5)),
        ("0603", synth::chip_0603()),
    ]
    .into_iter()
    .map(|(k, f)| {
        (
            k.to_string(),
            tessellate(&f.to_string(), &MeshOptions::default())
                .unwrap()
                .0,
        )
    })
    .collect();
    let pls: Vec<Placement> = (0..2000)
        .map(|i| Placement {
            refdes: format!("C{i}"),
            model: if i % 5 == 0 { "qfn" } else { "0603" }.into(),
            x: 2.0 + (i % 50) as f64 * 1.3,
            y: 2.0 + (i / 50) as f64 * 1.6,
            rotation_deg: (i % 4) as f64 * 90.0,
            side: if i % 2 == 0 { Side::Top } else { Side::Bottom },
            model_offset: Transform::IDENTITY,
        })
        .collect();
    let t = Instant::now();
    let (g, rep) = board_scene(&b, &pls, &models, 0.01);
    let ms = t.elapsed().as_secs_f64() * 1e3;
    eprintln!("PERF scene 2000 parts: {ms:.1} ms, {:.2} MB, {} unique / {} drawn triangles (budget 250 ms)", g.len() as f64 / 1e6, rep.triangles_unique, rep.triangles_drawn);
    assert!(
        ms < tr_3d::perf::budget_ms(250.0),
        "scene {ms:.1} ms (budget 250 ms × {})",
        tr_3d::perf::slack()
    );
    validate_glb(&g);
}
