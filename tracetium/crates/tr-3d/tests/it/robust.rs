//! Robustness of every consumer of untrusted component models against
//! damaged STEP files (deterministic mutations of the synthetic corpus).
use std::collections::BTreeMap;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tr_3d::assembly::{export_assembly, BoardSpec, Placement, Side};
use tr_3d::check::check_syntax;
use tr_3d::fuzz::{corpus, mutate, pipeline, Mutation, Rng, ALL};
use tr_3d::geom::Transform;
use tr_3d::mesh::{tessellate, Mesh, MeshOptions};
use tr_3d::{brep, p21, synth};

fn fast_opts() -> MeshOptions {
    MeshOptions {
        deadline: Some(Duration::from_millis(500)),
        own_budget: Some(Duration::from_millis(500)),
        ..MeshOptions::default()
    }
}

/// Runs `pipeline` on a worker thread; panics, defects and cases over
/// `limit` are returned as failures.
fn run_case(text: String, limit: Duration) -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    let o = fast_opts();
    std::thread::spawn(move || {
        let _ = tx.send(std::panic::catch_unwind(|| pipeline(&text, &o)));
    });
    match rx.recv_timeout(limit) {
        Ok(Ok(Ok(_))) => Ok(()),
        Ok(Ok(Err(e))) => Err(e),
        Ok(Err(p)) => Err(format!(
            "panic: {}",
            p.downcast_ref::<String>()
                .cloned()
                .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_default()
        )),
        Err(_) => Err(format!("not finished after {limit:?}")),
    }
}

/// 10 mutation kinds × 16 seed models × 4 seeds. Each case must finish in
/// 10 s (truck deadline 0.5 s + own-mesher budget 0.5 s + slack for the
/// loaded test machine) without a panic or defect.
#[test]
fn timing_mutated_models_never_panic_hang_or_corrupt_output() {
    let models = corpus();
    assert!(models.len() >= 16);
    let t0 = Instant::now();
    let mut fails = vec![];
    let mut n = 0;
    for (name, text) in &models {
        for (k, m) in ALL.iter().enumerate() {
            for s in 0..4u64 {
                let mut rng = Rng::new(s * 1000 + k as u64 * 7 + name.len() as u64 + 77);
                let t = mutate(text, *m, &mut rng);
                n += 1;
                if let Err(e) = run_case(t.clone(), Duration::from_secs(10)) {
                    if let Ok(dir) = std::env::var("ES3D_FUZZ_OUT") {
                        let _ = std::fs::write(format!("{dir}/robust_{name}_{m:?}_{s}.step"), &t);
                    }
                    fails.push(format!("{name} {m:?} seed {s}: {e}"));
                }
            }
        }
    }
    let dt = t0.elapsed();
    eprintln!("robustness: {n} mutated files in {dt:?}");
    assert!(
        fails.is_empty(),
        "{} of {n} cases failed:\n{}",
        fails.len(),
        fails.join("\n")
    );
    assert!(
        dt < tr_3d::perf::budget(Duration::from_secs(240)),
        "mutation corpus took {dt:?} (budget 240 s, TR_PERF_SLACK applies)"
    );
}

#[test]
fn mutations_are_deterministic_and_change_the_text() {
    let text = synth::box_part(1.0, 2.0, 3.0).to_string();
    for m in ALL {
        let a = mutate(&text, m, &mut Rng::new(5));
        let b = mutate(&text, m, &mut Rng::new(5));
        assert_eq!(a, b, "{m:?}");
        let changed = (0..8).any(|s| mutate(&text, m, &mut Rng::new(s)) != text);
        assert!(changed, "{m:?} never changes the file");
    }
}

/// Found by the mutation run: a VERTEX_POINT whose point is the vertex
/// itself made the point lookup loop forever (tail call → no stack overflow).
#[test]
fn vertex_reference_cycle_terminates() {
    let mut f = synth::box_part(2.0, 2.0, 1.0);
    let v = f.ids_of("VERTEX_POINT").next().unwrap();
    if let Some(p) = f
        .entities
        .get_mut(&v)
        .and_then(|r| r.part_mut("VERTEX_POINT"))
    {
        p.params[1] = p21::Param::Ref(v);
    }
    let text = f.to_string();
    run_case(text, Duration::from_secs(10)).unwrap();
}

fn board() -> BoardSpec {
    BoardSpec {
        name: "B".into(),
        outline: brep::rounded_rect(0.0, 0.0, 30.0, 20.0, 1.0),
        cutouts: vec![],
        holes: vec![],
        slots: vec![],
        thickness: 1.6,
        color: None,
    }
}

fn place(r: &str, m: &str) -> Placement {
    Placement {
        refdes: r.into(),
        model: m.into(),
        x: 5.0,
        y: 5.0,
        rotation_deg: 0.0,
        side: Side::Top,
        model_offset: Transform::IDENTITY,
    }
}

/// A model without a root product used to fail the whole export; now only
/// its placements are skipped (and reported).
#[test]
fn broken_model_skips_its_placements_only() {
    let mut models = BTreeMap::new();
    models.insert("good".to_string(), synth::chip_0603());
    let mut bad = synth::box_part(1.0, 1.0, 1.0);
    let sdr: Vec<u64> = bad.ids_of("SHAPE_DEFINITION_REPRESENTATION").collect();
    for id in sdr {
        bad.entities.remove(&id);
    }
    models.insert("bad".to_string(), bad);
    let (text, rep) = export_assembly(
        &board(),
        &models,
        &[place("R1", "good"), place("U1", "bad"), place("R2", "good")],
        "a.step",
        "2026-10-31T00:00:00",
    )
    .unwrap();
    assert_eq!(rep.instances, 2);
    assert_eq!(rep.skipped, vec!["U1".to_string()]);
    assert!(
        rep.warnings
            .iter()
            .any(|w| w.starts_with("U1: model 'bad'")),
        "{:?}",
        rep.warnings
    );
    assert!(check_syntax(&text).ok());
}

/// References to entities missing from a model are written as `$`, never as
/// `#0` (which made the whole assembly invalid).
#[test]
fn dangling_model_references_become_unset() {
    let mut m = synth::chip_0603();
    let style = m.ids_of("STYLED_ITEM").next().expect("styled item");
    // point the style at an entity that does not exist
    if let Some(p) = m
        .entities
        .get_mut(&style)
        .and_then(|r| r.part_mut("STYLED_ITEM"))
    {
        p.params[2] = p21::Param::Ref(999_999);
    }
    assert_eq!(tr_3d::assembly::dangling_refs(&m), 1);
    let mut models = BTreeMap::new();
    models.insert("m".to_string(), m);
    let (text, rep) = export_assembly(
        &board(),
        &models,
        &[place("R1", "m")],
        "a.step",
        "2026-10-31T00:00:00",
    )
    .unwrap();
    assert!(
        rep.warnings
            .iter()
            .any(|w| w.contains("1 reference(s) to missing entities")),
        "{:?}",
        rep.warnings
    );
    assert!(
        !text.contains("#0)") && !text.contains("#0,"),
        "#0 in output"
    );
    let r = check_syntax(&text);
    assert!(r.ok(), "{:?}", r.errors);
}

#[test]
fn non_finite_triangles_are_dropped() {
    let mut m = Mesh {
        positions: vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [f32::INFINITY, 0.0, 0.0],
            [0.0, f32::NAN, 0.0],
        ],
        normals: vec![
            [0.0, 0.0, 1.0],
            [0.0, 0.0, 1.0],
            [f32::NAN, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, 0.0, 1.0],
        ],
        colors: vec![],
        indices: vec![0, 1, 2, 0, 1, 3, 4, 1, 2],
    };
    m.paint([0.5, 0.5, 0.5]);
    assert_eq!(m.drop_non_finite(), 2);
    assert_eq!(m.triangles(), 1);
    assert_eq!(m.positions.len(), 3);
    assert_eq!(m.colors.len(), 3);
    assert_eq!(m.normals[2], [0.0, 0.0, 1.0]);
    assert!(m.positions.iter().flatten().all(|v| v.is_finite()));
}

/// Geometry beyond the f32 range (found by the mutation run: an extreme
/// number in the CBS corpus file gave inf positions in the .glb); the mesh
/// is now finite and the loss reported.
#[test]
fn overflowing_geometry_gives_a_finite_mesh() {
    let (_, cbs) = corpus().into_iter().find(|(n, _)| n == "cbs").unwrap();
    let text = mutate(&cbs, Mutation::ExtremeNumber, &mut Rng::new(2017));
    let (m, cov) = tessellate(&text, &fast_opts()).unwrap();
    assert!(m.triangles() > 0);
    assert!(m.positions.iter().flatten().all(|v| v.is_finite()));
    assert!(
        cov.errors.iter().any(|e| e.contains("non-finite")),
        "{:?}",
        cov.errors
    );
}

/// The own-mesher budget bounds hostile faces: with a 1 ms budget the
/// torus still meshes (watertight, coarser) and the faces are counted.
#[test]
fn own_mesher_budget_cuts_refinement_short() {
    let text = synth::revolved_torus(3.0, 1.0, true).to_string();
    let fine = MeshOptions {
        own_only: true,
        own_budget: None,
        ..MeshOptions::with_tolerance(0.0001, 0.002)
    };
    let cut = MeshOptions {
        own_budget: Some(Duration::from_millis(1)),
        ..fine
    };
    let t0 = Instant::now();
    let (mf, cf) = tessellate(&text, &fine).unwrap();
    let t_fine = t0.elapsed();
    let t1 = Instant::now();
    let (mc, cc) = tessellate(&text, &cut).unwrap();
    let t_cut = t1.elapsed();
    eprintln!(
        "torus fine {} tri {t_fine:?}, budget 1 ms {} tri {t_cut:?}, cut {}",
        mf.triangles(),
        mc.triangles(),
        cc.faces_cut
    );
    assert_eq!(cf.faces_cut, 0);
    assert!(cc.faces_cut > 0, "{}", cc.report());
    assert!(mc.triangles() < mf.triangles());
    assert_eq!(mc.open_edges(), 0);
    assert_eq!(cc.faces_failed, 0);
}

/// Run 15: the chord-error pass of the refinement is polled as well. A fine
/// torus (rel. tolerance 1e-4) whose area refinement ends inside a 300 ms
/// budget then scanned 65 k triangles (seven surface evaluations each) in
/// one unpolled pass: ≈ 1.0 s in total.
#[test]
fn timing_chord_pass_respects_the_budget() {
    let text = synth::revolved_torus(3.0, 1.0, true).to_string();
    let o = MeshOptions {
        own_only: true,
        own_budget: Some(Duration::from_millis(300)),
        ..MeshOptions::with_tolerance(1e-4, 2e-3)
    };
    // best of three (shared test machine); the old code took ≥ 0.52 s
    let mut best = Duration::MAX;
    let mut out = None;
    for _ in 0..3 {
        let t = Instant::now();
        let r = tessellate(&text, &o).unwrap();
        best = best.min(t.elapsed());
        out = Some(r);
    }
    let (m, c) = out.unwrap();
    eprintln!(
        "torus 1e-4, budget 300 ms: best {best:?}, {} tri, cut {}",
        m.triangles(),
        c.faces_cut
    );
    assert!(
        best < tr_3d::perf::budget(Duration::from_millis(470)),
        "{best:?}"
    );
    assert!(c.faces_cut > 0, "{}", c.report());
    assert_eq!(c.faces_failed, 0);
    assert_eq!(m.open_edges(), 0);
}

/// Run 15: boundary points of a revolved face are projected from the
/// neighbour's foot point. With a very fine tolerance (12 k boundary points)
/// the global search took ≈ 125 ms and the face was given up past a 40 ms
/// budget (the body drawn as its bounding box). The budget honours
/// `TR_PERF_SLACK` (D-094): on the shared Windows build machine (factor 2) it is
/// 80 ms, still below the ≈125 ms the old search needed.
#[test]
fn timing_fine_revolved_face_is_not_given_up_at_a_tight_budget() {
    let text = synth::revolved_torus(3.0, 1.0, true).to_string();
    let o = MeshOptions {
        own_only: true,
        own_budget: Some(tr_3d::perf::budget(Duration::from_millis(40))),
        ..MeshOptions::with_tolerance(1e-6, 2e-5)
    };
    // best of five with a growing pause (shared test machine, D-127): desktop runs 47229152090 and 47537327537
    // (linux-wsl, both build jobs testing on one PC; three tries back to back were not enough) gave the face up past
    // the 80 ms budget; the old search needs ≈125 ms on a free machine, so it still fails
    // all five tries there
    let mut tries = Vec::new();
    let (m, c) = loop {
        let (m, c) = tessellate(&text, &o).unwrap();
        eprintln!("{}", c.report().lines().next().unwrap());
        if c.bodies_boxed == 0 || tries.len() == 4 {
            break (m, c);
        }
        tries.push(c.report());
        std::thread::sleep(Duration::from_secs(1 << (tries.len() - 1)));
    };
    assert_eq!(
        c.bodies_boxed,
        0,
        "{}\n{:?}\nearlier tries: {tries:?}",
        c.report(),
        c.errors
    );
    assert_eq!(c.faces_failed, 0);
    assert!(m.triangles() > 1000);
    assert_eq!(m.open_edges(), 0);
}

/// Run 16: an ear clip cut by the budget closes the rest with a fan; its
/// collinear triangles were dropped as degenerate, opening the mesh (4033
/// open edges on the fine torus).
#[test]
fn budget_cut_fallback_stays_watertight() {
    let text = synth::revolved_torus(3.0, 1.0, true).to_string();
    let o = MeshOptions {
        own_only: true,
        force_fallback: true,
        // ×TR_PERF_SLACK (D-094): desktop runs 48253562674 / 48293262288 (linux-wsl, the build PC busy with the agents'
        // own cargo) boxed the body in all five tries, even in the retry alone – 5 ms ran out before the ear clip
        // started; 10 ms on the build machine still cuts the clip (checked below: fallback 1, cut >= 1)
        own_budget: Some(tr_3d::perf::budget(Duration::from_millis(5))),
        // Q-226 nominal work clock (desktop run 48707174082, linux-wsl busy: boxed in all ten tries on the wall clock):
        // the work before the ear clip is counted nominally, so it no longer eats the budget on a busy PC; the ear-clip
        // refinement itself is not counted and stops at the clock's wall cap (×100 = 0.5 s, 1 s with TR_PERF_SLACK 2;
        // the full refinement takes ~5 s) – that is the cut checked below
        nominal_clock: Some(100),
        ..MeshOptions::with_tolerance(1e-6, 2e-5)
    };
    // best of five with a growing pause (shared test machine, D-127): on a busy PC the 5 ms can run out before the ear
    // clip starts and the body is drawn as a box instead of reaching the fallback this test is about (desktop runs
    // 47229152090 and 47537327537, linux-wsl; three tries back to back were not enough);
    // the try that reaches the fallback is checked in full
    let mut tries = Vec::new();
    let (m, c) = loop {
        let (m, c) = tessellate(&text, &o).unwrap();
        eprintln!("{}", c.report().lines().next().unwrap());
        if c.bodies_boxed == 0 || tries.len() == 4 {
            break (m, c);
        }
        tries.push(c.report());
        std::thread::sleep(Duration::from_secs(1 << (tries.len() - 1)));
    };
    assert_eq!(
        (c.faces_fallback, c.faces_failed, c.bodies_boxed),
        (1, 0, 0),
        "{}\nearlier tries: {tries:?}",
        c.report()
    );
    assert!(c.faces_cut >= 1);
    assert_eq!(m.open_edges(), 0);
}

/// Byte-level damage to the other untrusted inputs: cached .glb entries,
/// STL files from the external fallback, embedded model streams. No panic,
/// and what reads back is consistent (indices in range).
#[test]
fn damaged_glb_stl_and_embedded_streams_are_rejected_or_consistent() {
    let (mesh, _) = tessellate(&synth::soic(8).to_string(), &MeshOptions::default()).unwrap();
    let glb = tr_3d::glb::write_glb_meta(
        &mesh,
        &tr_3d::glb::GlbMeta {
            source: "tr-3d".into(),
            faces: 10,
            faces_failed: 0,
            bodies_boxed: 0,
            vet: String::new(),
        },
    );
    let stl = tr_3d::stl::write_stl(&mesh);
    let step = synth::chip_0603().to_string();
    let zlib = miniz_oxide::deflate::compress_to_vec_zlib(step.as_bytes(), 6);
    let consistent = |m: &Mesh| {
        m.indices.iter().all(|&i| (i as usize) < m.positions.len())
            && m.normals.len() == m.positions.len()
    };
    let mut rng = Rng::new(42);
    for case in 0..3000 {
        let (src, kind): (&[u8], usize) = match case % 3 {
            0 => (&glb, 0),
            1 => (&stl, 1),
            _ => (&zlib, 2),
        };
        let mut b = src.to_vec();
        match rng.below(4) {
            0 => b.truncate(rng.below(b.len())),
            1 => {
                for _ in 0..1 + rng.below(8) {
                    let i = rng.below(b.len());
                    b[i] = rng.below(256) as u8;
                }
            }
            2 => {
                // overwrite a little-endian u32 (lengths, counts, indices)
                let i = rng.below(b.len().saturating_sub(4).max(1));
                let v = [0u32, 1, u32::MAX, 0x7fff_ffff, rng.below(1 << 20) as u32][rng.below(5)];
                if i + 4 <= b.len() {
                    b[i..i + 4].copy_from_slice(&v.to_le_bytes());
                }
            }
            _ => {
                // JSON / text digits
                if let Some(i) = (0..b.len())
                    .map(|_| rng.below(b.len()))
                    .find(|&i| b[i].is_ascii_digit())
                {
                    b[i] = b'9';
                    b.insert(i, b'9');
                }
            }
        }
        let r = std::panic::catch_unwind(|| match kind {
            0 => {
                let _ = tr_3d::glb::read_glb_meta(&b);
                tr_3d::glb::read_glb(&b).is_none_or(|m| consistent(&m))
            }
            1 => tr_3d::stl::read_stl(&b).map_or(true, |m| consistent(&m)),
            _ => tr_3d::from_model::embedded_step(&b).map_or(true, |t| {
                let _ = p21::parse(&t);
                true
            }),
        });
        assert_eq!(
            r.ok(),
            Some(true),
            "case {case} (input kind {kind}) panicked or read back inconsistent data"
        );
    }
}

/// A compression bomb in an embedded model stream is refused, not inflated.
#[test]
fn embedded_stream_inflation_is_limited() {
    let mut big = b"ISO-10303-21;\n".to_vec();
    big.resize(tr_3d::from_model::EMBEDDED_MAX_BYTES + 1024, b' ');
    let z = miniz_oxide::deflate::compress_to_vec_zlib(&big, 6);
    assert!(z.len() < 2 << 20, "bomb is small: {} bytes", z.len());
    drop(big);
    assert!(tr_3d::from_model::embedded_step(&z).is_err());
}

fn plain_board() -> BoardSpec {
    BoardSpec {
        name: "B".into(),
        outline: brep::rect(0.0, 0.0, 40.0, 30.0),
        cutouts: vec![],
        holes: vec![],
        slots: vec![],
        thickness: 1.6,
        color: None,
    }
}

fn export_ok(b: &BoardSpec) -> (String, Vec<String>) {
    let (text, rep) =
        export_assembly(b, &BTreeMap::new(), &[], "b.step", "2026-10-31T00:00:00").unwrap();
    let sy = check_syntax(&text);
    assert!(sy.ok(), "{:?}", sy.errors);
    let f = p21::parse(&text).unwrap();
    for s in tr_3d::check::check_solids(&f) {
        assert!(s.errors.is_empty(), "{:?}", s.errors);
    }
    (text, rep.warnings)
}

/// Openings that would break the board face are dropped with a warning;
/// touching ones (tangent drills, a cut-out meeting the edge) are kept.
#[test]
fn board_openings_are_validated() {
    let mut b = plain_board();
    b.holes = vec![
        (5.0, 5.0, 2.0),      // 0 ok
        (6.0, 5.0, 2.0),      // 1 overlaps 0
        (9.0, 5.0, 2.0),      // 2 tangent to nothing; ok
        (11.0, 5.0, 2.0),     // 3 tangent to 2: kept
        (50.0, 5.0, 1.0),     // 4 outside
        (39.8, 15.0, 1.0),    // 5 crosses the edge
        (20.0, 20.0, 0.0),    // 6 zero diameter
        (f64::NAN, 1.0, 1.0), // 7 NaN
        (30.0, 15.0, 1.0),    // 8 inside the cut-out below
    ];
    b.cutouts = vec![
        brep::rect(25.0, 10.0, 35.0, 20.0),
        brep::polygon(&[[20.0, 0.0], [22.0, 3.0], [18.0, 3.0]]),
    ];
    b.slots = vec![(5.0, 25.0, 15.0, 25.0, 1.0), (24.0, 15.0, 36.0, 15.0, 1.0)]; // second crosses the cut-out
    let (_, warnings) = export_ok(&b);
    let (checked, w) = tr_3d::boardcheck::sanitize(&b).unwrap();
    assert_eq!(w, warnings);
    let kept: Vec<usize> = checked
        .holes
        .iter()
        .map(|h| b.holes.iter().position(|x| x == h).unwrap())
        .collect();
    assert_eq!(kept, vec![0, 2, 3], "{w:#?}");
    assert_eq!(checked.cutouts.len(), 2, "touching cut-out kept: {w:#?}");
    assert_eq!(checked.slots.len(), 1, "{w:#?}");
    assert_eq!(w.len(), 7, "{w:#?}");
    assert!(
        w.iter()
            .any(|x| x.starts_with("hole 1") && x.contains("overlaps")),
        "{w:#?}"
    );
    assert!(w
        .iter()
        .any(|x| x.starts_with("hole 4") && x.contains("outside")));
    assert!(w
        .iter()
        .any(|x| x.starts_with("hole 8") && x.contains("nested")));
    assert!(w
        .iter()
        .any(|x| x.starts_with("hole 5") && x.contains("crosses")));
}

#[test]
fn unusable_boards_are_refused() {
    let mut b = plain_board();
    b.thickness = f64::NAN;
    assert!(matches!(
        export_assembly(&b, &BTreeMap::new(), &[], "b", "t"),
        Err(tr_3d::assembly::ExportError::BadBoard(_))
    ));
    let mut b = plain_board();
    b.outline = brep::polygon(&[[0.0, 0.0], [10.0, 8.0], [10.0, 0.0], [0.0, 12.0]]); // bow tie
    let e = export_assembly(&b, &BTreeMap::new(), &[], "b", "t")
        .unwrap_err()
        .to_string();
    assert!(e.contains("intersects itself"), "{e}");
    let mut b = plain_board();
    b.outline = brep::polygon(&[[0.0, 0.0], [10.0, 0.0], [20.0, 0.0]]); // no area
    assert!(export_assembly(&b, &BTreeMap::new(), &[], "b", "t").is_err());
}

/// Random degenerate boards (NaN / huge / negative values, overlapping and
/// outside openings, reversed outlines): an error or a valid solid, never a
/// panic, a zero DIRECTION or a broken shell.
#[test]
fn random_degenerate_boards_export_valid_or_refuse() {
    fn v(rng: &mut Rng) -> f64 {
        match rng.below(12) {
            0 => 0.0,
            1 => f64::NAN,
            2 => 1e300,
            3 => -5.0,
            _ => rng.below(4000) as f64 / 100.0,
        }
    }
    let (mut ok, mut refused) = (0, 0);
    for s in 0..600u64 {
        let mut rng = Rng::new(s + 9000);
        let mut outline = match rng.below(3) {
            0 => brep::rounded_rect(0.0, 0.0, 40.0, 30.0, 2.0),
            1 => brep::polygon(
                &(0..3 + rng.below(6))
                    .map(|_| [v(&mut rng), v(&mut rng)])
                    .collect::<Vec<_>>(),
            ),
            _ => brep::circle([20.0, 15.0], v(&mut rng)),
        };
        if rng.below(4) == 0 {
            outline.reverse();
        }
        let holes = (0..rng.below(8))
            .map(|_| (v(&mut rng), v(&mut rng), v(&mut rng) / 4.0))
            .collect();
        let slots = (0..rng.below(3))
            .map(|_| {
                (
                    v(&mut rng),
                    v(&mut rng),
                    v(&mut rng),
                    v(&mut rng),
                    v(&mut rng) / 8.0,
                )
            })
            .collect();
        let cutouts = (0..rng.below(3))
            .map(|_| {
                brep::rounded_rect(
                    v(&mut rng),
                    v(&mut rng),
                    v(&mut rng),
                    v(&mut rng),
                    v(&mut rng) / 10.0,
                )
            })
            .collect();
        let thickness = if rng.below(6) == 0 { v(&mut rng) } else { 1.6 };
        let b = BoardSpec {
            name: "B".into(),
            outline,
            cutouts,
            holes,
            slots,
            thickness,
            color: None,
        };
        match std::panic::catch_unwind(|| export_assembly(&b, &BTreeMap::new(), &[], "b", "t")) {
            Err(_) => panic!("seed {s}: panic"),
            Ok(Err(_)) => refused += 1,
            Ok(Ok((text, _))) => {
                let sy = check_syntax(&text);
                assert!(sy.ok(), "seed {s}: {:?}", sy.errors);
                for c in tr_3d::check::check_solids(&p21::parse(&text).unwrap()) {
                    assert!(c.errors.is_empty(), "seed {s}: {:?}", c.errors);
                }
                ok += 1;
            }
        }
    }
    eprintln!("degenerate boards: {ok} exported, {refused} refused");
    assert!(ok > 200 && refused > 100);
}

/// Defective component models are left out of the board STEP (reported once
/// per placement); clean models of the catalog all pass the vetting.
#[test]
fn defective_models_are_left_out() {
    for (name, f) in synth::catalog() {
        assert_eq!(tr_3d::vet::model_defect(&f), None, "{name}");
    }
    let mut cyc = synth::box_part(1.0, 1.0, 1.0);
    let lp = cyc.ids_of("EDGE_LOOP").next().unwrap();
    if let Some(p) = cyc
        .entities
        .get_mut(&lp)
        .and_then(|r| r.part_mut("EDGE_LOOP"))
    {
        if let p21::Param::List(l) = &mut p.params[1] {
            l[0] = p21::Param::Ref(lp);
        }
    }
    let d = tr_3d::vet::model_defect(&cyc).unwrap();
    assert!(
        d.contains("EDGE_LOOP parameter 1 refers to EDGE_LOOP"),
        "{d}"
    );
    let mut models = BTreeMap::new();
    models.insert("bad".to_string(), cyc);
    models.insert("good".to_string(), synth::chip_0603());
    let pl = vec![place("U1", "bad"), place("R1", "good"), place("U2", "bad")];
    let (text, rep) =
        export_assembly(&board(), &models, &pl, "a.step", "2026-10-31T00:00:00").unwrap();
    assert_eq!(rep.skipped, vec!["U1".to_string(), "U2".to_string()]);
    assert_eq!((rep.instances, rep.models_merged), (1, 1));
    assert_eq!(
        rep.warnings
            .iter()
            .filter(|w| w.contains("left out"))
            .count(),
        2,
        "{:?}",
        rep.warnings
    );
    assert!(check_syntax(&text).ok());
}

/// Add records (`#id=…;` lines with ids from `base`) to a model.
fn with_records(f: &p21::StepFile, recs: &[&str]) -> p21::StepFile {
    let text = f.to_string();
    let mut add = String::new();
    for r in recs {
        add.push_str(r);
        add.push('\n');
    }
    p21::parse(&text.replacen("ENDSEC;\nEND-ISO", &format!("{add}ENDSEC;\nEND-ISO"), 1)).unwrap()
}

/// Run 11: damage outside the shape (an orphan point with an extreme
/// coordinate, a property record with a dangling reference, a cycle of two
/// unused records, a damaged colour) is removed and the model merged; damage
/// inside the shape still leaves the model out.
#[test]
fn damage_outside_the_shape_is_pruned() {
    let good = synth::box_part(2.0, 1.0, 0.5);
    let solids = |f: &p21::StepFile| f.ids_of("MANIFOLD_SOLID_BREP").count();
    let n0 = good.entities.len();
    let base = good.entities.keys().max().unwrap() + 100;
    let cases: Vec<(&str, Vec<String>, usize, usize)> = vec![
        (
            "orphan point",
            vec![format!("#{base}=CARTESIAN_POINT('',(1.E301,0.,0.));")],
            1,
            0,
        ),
        (
            "dangling property",
            vec![
                format!("#{base}=PROPERTY_DEFINITION('p','',#{});", base + 50),
                format!(
                    "#{}=PROPERTY_DEFINITION_REPRESENTATION(#{base},#{});",
                    base + 1,
                    base + 51
                ),
            ],
            2,
            0,
        ),
        (
            "unused cycle",
            vec![
                format!("#{base}=GEOMETRIC_CURVE_SET('',(#{}));", base + 1),
                format!("#{}=GEOMETRIC_CURVE_SET('',(#{base}));", base + 1),
            ],
            2,
            0,
        ),
        (
            "damaged colour",
            vec![
                format!("#{base}=COLOUR_RGB('',1.E305,0.,0.);"),
                format!("#{}=FILL_AREA_STYLE_COLOUR('',#{base});", base + 1),
            ],
            2,
            2,
        ),
    ];
    let mut models = BTreeMap::new();
    let mut pl = vec![];
    for (k, (name, recs, removed, pres)) in cases.iter().enumerate() {
        let refs: Vec<&str> = recs.iter().map(|s| s.as_str()).collect();
        let f = with_records(&good, &refs);
        assert!(tr_3d::vet::model_defect(&f).is_some(), "{name}");
        let p = tr_3d::vet::prune(&f)
            .unwrap_or_else(|e| panic!("{name}: {e}"))
            .unwrap();
        assert_eq!(
            (p.removed, p.presentation_removed),
            (*removed, *pres),
            "{name}"
        );
        assert_eq!(p.file.entities.len(), n0, "{name}");
        assert_eq!(tr_3d::vet::model_defect(&p.file), None, "{name}");
        assert_eq!(solids(&p.file), 1, "{name}");
        models.insert(format!("m{k}"), f);
        pl.push(place(&format!("U{k}"), &format!("m{k}")));
    }
    assert_eq!(tr_3d::vet::prune(&good), Ok(None));
    // inside the shape: a face bound referring to a missing loop
    let fb = good.ids_of("FACE_OUTER_BOUND").next().unwrap();
    let mut bad = good.clone();
    if let Some(p) = bad
        .entities
        .get_mut(&fb)
        .and_then(|r| r.part_mut("FACE_OUTER_BOUND"))
    {
        p.params[1] = p21::Param::Ref(base + 999);
    }
    let e = tr_3d::vet::prune(&bad).unwrap_err();
    assert!(e.contains("missing"), "{e}");
    models.insert("bad".into(), bad);
    pl.push(place("U9", "bad"));
    let (text, rep) =
        export_assembly(&board(), &models, &pl, "a.step", "2026-10-31T00:00:00").unwrap();
    assert_eq!(
        (rep.instances, rep.models_merged, rep.models_pruned),
        (4, 4, 4)
    );
    assert_eq!(rep.skipped, vec!["U9".to_string()]);
    assert_eq!(
        rep.warnings
            .iter()
            .filter(|w| w.contains("outside the shape removed"))
            .count(),
        4,
        "{:?}",
        rep.warnings
    );
    assert!(check_syntax(&text).ok());
    let out = p21::parse(&text).unwrap();
    assert_eq!(tr_3d::assembly::dangling_refs(&out), 0);
    for c in tr_3d::check::check_solids(&out) {
        assert!(c.errors.is_empty(), "{:?}", c.errors);
    }
}

/// A damaged colour used by one solid: its style chain and styled item are
/// removed, the presentation representation keeps the other styled items.
#[test]
fn damaged_colour_keeps_other_colours() {
    let mut m = synth::chip_0603();
    let styled0 = m.ids_of("STYLED_ITEM").count();
    assert!(styled0 >= 2, "{styled0}");
    let col = m.ids_of("COLOUR_RGB").next().unwrap();
    if let Some(p) = m
        .entities
        .get_mut(&col)
        .and_then(|r| r.part_mut("COLOUR_RGB"))
    {
        p.params[1] = p21::Param::Real(1e305);
    }
    let p = tr_3d::vet::prune(&m).unwrap().unwrap();
    let styled = p.file.ids_of("STYLED_ITEM").count();
    assert!(styled >= 1 && styled < styled0, "{styled} of {styled0}");
    assert_eq!(
        p.file
            .ids_of("MECHANICAL_DESIGN_GEOMETRIC_PRESENTATION_REPRESENTATION")
            .count(),
        1
    );
    assert_eq!(p.lists_edited, 1);
    assert_eq!(
        p.removed, p.presentation_removed,
        "only presentation records removed"
    );
    assert_eq!(tr_3d::vet::model_defect(&p.file), None);
    assert_eq!(
        p.file.ids_of("MANIFOLD_SOLID_BREP").count(),
        m.ids_of("MANIFOLD_SOLID_BREP").count()
    );
}

/// Run 12: the 3D view vets models exactly like the board export – pruned
/// models are meshed without their damaged records (same mesh as the clean
/// model), defective ones are meshed as far as possible and flagged; the
/// cache keeps the vetting tag across hits.
#[test]
fn view_vetting_matches_board_export() {
    use tr_3d::vet::VetStatus;
    let good = synth::box_part(2.0, 1.0, 0.5);
    let base = good.entities.keys().max().unwrap() + 100;
    let (m0, c0) = tessellate(&good.to_string(), &fast_opts()).unwrap();
    assert_eq!(c0.vet, VetStatus::Clean);
    assert!(!c0.report().contains("vetting"));
    // orphan point with an extreme coordinate: pruned, same mesh as the clean model
    let orphan = with_records(
        &good,
        &[&format!("#{base}=CARTESIAN_POINT('',(1.E301,0.,0.));")],
    );
    let (m1, c1) = tessellate(&orphan.to_string(), &fast_opts()).unwrap();
    assert!(
        matches!(&c1.vet, VetStatus::Pruned { removed: 1, .. }),
        "{:?}",
        c1.vet
    );
    assert!(
        c1.report().contains("outside the shape removed"),
        "{}",
        c1.report()
    );
    assert_eq!(
        (m1.triangles(), m1.positions.len()),
        (m0.triangles(), m0.positions.len())
    );
    assert!((m1.volume() - 1.0).abs() < 1e-6, "{}", m1.volume());
    assert_eq!(
        c1.entities.get("CARTESIAN_POINT").map(|e| e.0),
        c0.entities.get("CARTESIAN_POINT").map(|e| e.0 + 1),
        "histogram of the file as given"
    );
    // damaged colour on a two-colour part: pruned, every face still meshed, one colour kept
    let mut chip = synth::chip_0603();
    let (mc, cc) = tessellate(&chip.to_string(), &fast_opts()).unwrap();
    let col = chip.ids_of("COLOUR_RGB").next().unwrap();
    if let Some(p) = chip
        .entities
        .get_mut(&col)
        .and_then(|r| r.part_mut("COLOUR_RGB"))
    {
        p.params[1] = p21::Param::Real(1e305);
    }
    let (md, cd) = tessellate(&chip.to_string(), &fast_opts()).unwrap();
    assert!(matches!(cd.vet, VetStatus::Pruned { .. }), "{:?}", cd.vet);
    assert_eq!((cd.faces, cd.faces_failed), (cc.faces, cc.faces_failed));
    assert_eq!(md.triangles(), mc.triangles());
    assert!(md
        .colors
        .iter()
        .all(|c| c.iter().all(|x| x.is_finite() && (0.0..=1.0).contains(x))));
    // damage inside the shape: defective, flagged, still meshed as far as possible
    let fb = good.ids_of("FACE_OUTER_BOUND").next().unwrap();
    let mut bad = good.clone();
    if let Some(p) = bad
        .entities
        .get_mut(&fb)
        .and_then(|r| r.part_mut("FACE_OUTER_BOUND"))
    {
        p.params[1] = p21::Param::Ref(base + 999);
    }
    let (_, cb) = tessellate(&bad.to_string(), &fast_opts()).unwrap();
    assert!(
        matches!(&cb.vet, VetStatus::Defective(e) if e.contains("missing")),
        "{:?}",
        cb.vet
    );
    assert!(cb.report().contains("left out of the board STEP"));
    // cache: tag stored and read back on a hit
    let dir = std::env::temp_dir().join(format!(
        "es3d-vet-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let cache = tr_3d::cache::MeshCache::new(&dir, fast_opts()).unwrap();
    for (text, tag) in [
        (good.to_string(), "clean"),
        (orphan.to_string(), "pruned"),
        (bad.to_string(), "defective"),
    ] {
        let a = cache.get_or_build(text.as_bytes()).unwrap();
        assert!(!a.hit);
        let b = cache.get_or_build(text.as_bytes()).unwrap();
        assert!(b.hit);
        assert_eq!((a.meta.vet.as_str(), b.meta.vet.as_str()), (tag, tag));
        assert_eq!(b.meta.left_out_of_board_step(), tag == "defective");
    }
    // entries without the tag (external meshes, older writers) read as unknown
    let k = cache.put_external(b"x", &m0, "freecad").unwrap();
    let meta = tr_3d::glb::read_glb_meta(&std::fs::read(cache.path_for(&k)).unwrap()).unwrap();
    assert_eq!(meta.vet, "");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Run 12 (mutation seed 90007): a curve-bounded surface on a cylinder whose
/// origin is at 1e308. Its boundary overflowed to a 20 k-point loop; spade's
/// angle refinement then spent ≈ 10 s in one uninterruptible call (adding no
/// vertex), the chord-error loop kept inserting points for infinite errors,
/// and the truck worker meshed it without any budget long after the caller
/// had given up – 12.8 s per file. Now: area-only refinement for dense
/// boundaries, chunked refinement with budget polling, no splits for
/// non-finite errors, worker own meshing bounded by the deadline.
#[test]
fn timing_overflowing_cbs_cylinder_is_fast() {
    let text = corpus()
        .into_iter()
        .find(|(n, _)| n == "cbs")
        .expect("cbs model in the corpus")
        .1;
    let mut f = p21::parse(&text).unwrap();
    let cyl = f
        .ids_of("CYLINDRICAL_SURFACE")
        .next()
        .expect("cylinder in the cbs model");
    let ax = f
        .get(cyl)
        .unwrap()
        .part("CYLINDRICAL_SURFACE")
        .unwrap()
        .params[1]
        .as_ref_id()
        .unwrap();
    let pt = f
        .get(ax)
        .unwrap()
        .part("AXIS2_PLACEMENT_3D")
        .unwrap()
        .params[1]
        .as_ref_id()
        .unwrap();
    if let Some(p) = f
        .entities
        .get_mut(&pt)
        .and_then(|r| r.part_mut("CARTESIAN_POINT"))
    {
        p.params[1] = p21::Param::List(vec![
            p21::Param::Real(1e308),
            p21::Param::Real(0.0),
            p21::Param::Real(0.0),
        ]);
    }
    let opts = MeshOptions {
        deadline: Some(Duration::from_secs(1)),
        own_budget: Some(Duration::from_secs(1)),
        ..MeshOptions::default()
    };
    let t = Instant::now();
    let (m, cov) = tessellate(&f.to_string(), &opts).unwrap();
    let dt = t.elapsed();
    assert!(
        dt < tr_3d::perf::budget(Duration::from_millis(900)),
        "{dt:?}\n{}",
        cov.report()
    );
    assert_eq!(
        (cov.deadline_bodies, cov.faces_cut),
        (0, 0),
        "{}",
        cov.report()
    );
    assert!(m.positions.iter().all(|p| p.iter().all(|x| x.is_finite())));
    assert!(
        matches!(cov.vet, tr_3d::vet::VetStatus::Defective(_)),
        "{:?}",
        cov.vet
    );
    run_case(f.to_string(), Duration::from_secs(5)).unwrap();
}

/// Run 12 (mutation seed 90005): a torus whose generating circle sits at
/// y = 1e8 (a revolved surface 1e8 mm across) – out of range for truck, so
/// own meshing only. It was meshed twice (in the truck worker until the
/// deadline, then again by the caller) and the Lawson flip passes over its
/// 170 k triangles ran ≈ 2 s past the own-mesher budget. Now own-only bodies
/// are meshed once, by the caller, and the flips poll the budget.
#[test]
fn timing_huge_revolved_surface_respects_the_budget() {
    let text = corpus()
        .into_iter()
        .find(|(n, _)| n == "torus")
        .expect("torus model in the corpus")
        .1;
    let mut f = p21::parse(&text).unwrap();
    let rev = f
        .ids_of("SURFACE_OF_REVOLUTION")
        .next()
        .expect("revolved surface");
    let circ = f
        .get(rev)
        .unwrap()
        .part("SURFACE_OF_REVOLUTION")
        .unwrap()
        .params[1]
        .as_ref_id()
        .unwrap();
    let ax = f.get(circ).unwrap().part("CIRCLE").unwrap().params[1]
        .as_ref_id()
        .unwrap();
    let pt = f
        .get(ax)
        .unwrap()
        .part("AXIS2_PLACEMENT_3D")
        .unwrap()
        .params[1]
        .as_ref_id()
        .unwrap();
    if let Some(p) = f
        .entities
        .get_mut(&pt)
        .and_then(|r| r.part_mut("CARTESIAN_POINT"))
    {
        if let p21::Param::List(l) = &mut p.params[1] {
            l[1] = p21::Param::Real(1e8);
        }
    }
    let opts = MeshOptions {
        deadline: Some(Duration::from_millis(500)),
        own_budget: Some(Duration::from_millis(500)),
        ..MeshOptions::default()
    };
    let t = Instant::now();
    let (m, cov) = tessellate(&f.to_string(), &opts).unwrap();
    let dt = t.elapsed();
    assert!(
        dt < tr_3d::perf::budget(Duration::from_millis(2000)),
        "{dt:?}\n{}",
        cov.report()
    );
    assert_eq!(cov.deadline_bodies, 0, "{}", cov.report());
    assert!(m.triangles() > 0 && m.positions.iter().all(|p| p.iter().all(|x| x.is_finite())));
}

/// Run 13: the scene model list says up front, per model, what the board
/// STEP export will do – its "left out" designators are exactly the export's
/// skipped ones (for defective models), pruned and unknown models listed.
#[test]
fn scene_model_list_matches_board_export() {
    use tr_3d::from_model::{bodies_model_list, export_board_step_bodies, ModelExportOptions};
    let b = synth::model_board_with_bodies();
    let mut models: BTreeMap<String, p21::StepFile> = synth::catalog()
        .into_iter()
        .map(|(k, f)| (k.to_string(), f))
        .collect();
    // soic8 (U1): damage inside the shape -> defective; qfn16 (U2): orphan point -> pruned
    let soic = models.get_mut("soic8").unwrap();
    let fb = soic.ids_of("FACE_OUTER_BOUND").next().unwrap();
    let missing = soic.entities.keys().max().unwrap() + 999;
    if let Some(p) = soic
        .entities
        .get_mut(&fb)
        .and_then(|r| r.part_mut("FACE_OUTER_BOUND"))
    {
        p.params[1] = p21::Param::Ref(missing);
    }
    let q = models["qfn16"].clone();
    let base = q.entities.keys().max().unwrap() + 100;
    models.insert(
        "qfn16".into(),
        with_records(
            &q,
            &[&format!("#{base}=CARTESIAN_POINT('',(1.E301,0.,0.));")],
        ),
    );
    // tags as the 3D view gets them: from the mesh cache metadata
    let dir = std::env::temp_dir().join(format!(
        "es3d-mlist-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let cache = tr_3d::cache::MeshCache::new(&dir, fast_opts()).unwrap();
    let mut tags = BTreeMap::new();
    for k in ["soic8", "qfn16"] {
        let c = cache
            .get_or_build(models[k].to_string().as_bytes())
            .unwrap();
        tags.insert(k.to_string(), c.meta.vet.clone());
    }
    let list = bodies_model_list(&b, &|k: &str| tags.get(k).cloned());
    let tag = |m: &str| {
        list.entries
            .iter()
            .find(|e| e.model == m)
            .map(|e| e.tag.as_str())
    };
    assert_eq!(tag("soic8"), Some("defective"));
    assert_eq!(tag("qfn16"), Some("pruned"));
    assert_eq!(tag("missing"), Some("unknown"));
    assert_eq!(
        list.entries.iter().filter(|e| e.tag == "clean").count(),
        1,
        "extruded J1: {list:?}"
    );
    assert_eq!(list.entries[0].model, "soic8", "defective first");
    assert_eq!(list.lines().len(), 3, "{:?}", list.lines());
    assert!(
        list.lines()[0].contains("left out of the board STEP") && list.lines()[0].ends_with("U1")
    );
    // the export agrees: U1 left out (+ X1 whose model is not provided), U2 merged pruned
    let (_, rep) =
        export_board_step_bodies(&b, &models, &ModelExportOptions::default(), "b.step", "t")
            .unwrap();
    let mut skipped = rep.skipped.clone();
    skipped.retain(|r| r != "X1");
    assert_eq!(skipped, list.left_out_refdes(), "{rep:?}");
    assert_eq!(rep.models_pruned, list.pruned().count());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Run 14: the model list also says which models' native meshes are
/// incomplete (cache meta `needs_fallback`): a soic8 whose line direction is
/// zero-length, meshed without the own mesher, is boxed; a clean model with
/// failed faces is listed first among the clean ones; extruded bodies never
/// need the fallback.
#[test]
fn scene_model_list_flags_fallback_candidates() {
    use tr_3d::from_model::bodies_model_list_meta;
    let b = synth::model_board_with_bodies();
    let mut models: BTreeMap<String, p21::StepFile> = synth::catalog()
        .into_iter()
        .map(|(k, f)| (k.to_string(), f))
        .collect();
    let soic = models["soic8"].clone();
    let dir_id = soic
        .ids_of("VECTOR")
        .next()
        .and_then(|v| soic.get(v).unwrap().part("VECTOR").unwrap().params[1].as_ref_id())
        .unwrap();
    let text = soic.to_string();
    let rec = text
        .lines()
        .find(|l| l.starts_with(&format!("#{dir_id}=")))
        .unwrap()
        .to_string();
    models.insert(
        "soic8".into(),
        p21::parse(&text.replacen(&rec, &format!("#{dir_id}=DIRECTION('',(0.,0.,0.));"), 1))
            .unwrap(),
    );
    let dir = std::env::temp_dir().join(format!(
        "es3d-mlist-fb-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let cache = tr_3d::cache::MeshCache::new(
        &dir,
        MeshOptions {
            own_faces: false,
            ..fast_opts()
        },
    )
    .unwrap();
    let mut metas = BTreeMap::new();
    for k in ["soic8", "qfn16"] {
        let c = cache
            .get_or_build(models[k].to_string().as_bytes())
            .unwrap();
        metas.insert(k.to_string(), c.meta.clone());
    }
    assert!(metas["soic8"].needs_fallback(), "{:?}", metas["soic8"]);
    assert!(!metas["qfn16"].needs_fallback(), "{:?}", metas["qfn16"]);
    // zero-length direction: damage inside the shape -> defective as well
    assert_eq!(metas["soic8"].vet, "defective");
    // X1's model (not provided to the export): a clean entry with failed faces
    metas.insert(
        "missing".into(),
        tr_3d::glb::GlbMeta {
            source: "tr-3d".into(),
            faces: 10,
            faces_failed: 1,
            vet: "clean".into(),
            ..Default::default()
        },
    );
    let list = bodies_model_list_meta(&b, &|k: &str| metas.get(k).cloned());
    let e = |m: &str| list.entries.iter().find(|e| e.model == m).unwrap().clone();
    assert!(e("soic8").needs_fallback, "{:?}", e("soic8"));
    assert!(!e("qfn16").needs_fallback);
    assert_eq!(
        list.needing_fallback()
            .map(|e| e.model.as_str())
            .collect::<Vec<_>>(),
        ["soic8", "missing"]
    );
    let clean: Vec<&str> = list
        .entries
        .iter()
        .filter(|e| e.tag == "clean")
        .map(|e| e.model.as_str())
        .collect();
    assert_eq!(clean.len(), 3, "{list:?}");
    assert_eq!(
        clean[0], "missing",
        "fallback candidates first within a tag: {clean:?}"
    );
    let lines = list.lines();
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(
        lines[0].starts_with("soic8 (defective)")
            && lines[0].contains("fallback mesher")
            && lines[0].ends_with("U1"),
        "{lines:?}"
    );
    assert!(
        lines[1].starts_with("missing (clean)")
            && lines[1].contains("fallback mesher")
            && lines[1].ends_with("X1"),
        "{lines:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn natural_designator_order() {
    use tr_3d::vet::natural_cmp;
    let mut v = vec![
        "R10",
        "R2",
        "C1",
        "R002",
        "U1_A",
        "R1",
        "U10",
        "U9",
        "R99999999999999999999999",
    ];
    v.sort_by(|a, b| natural_cmp(a, b));
    assert_eq!(
        v,
        [
            "C1",
            "R1",
            "R002",
            "R2",
            "R10",
            "R99999999999999999999999",
            "U1_A",
            "U9",
            "U10"
        ]
    );
}

/// Run 13 (mutation seed 95078, 6 stacked mutations): a GEOMETRIC_SET that
/// lists itself twice made the scene walk branch 2^64 ways (no cycle check
/// for set elements, only a depth limit) – the file never finished. Now set
/// elements are cycle-checked and the whole walk has a work bound, which also
/// covers acyclic diamonds (each set listing the next one twice).
#[test]
fn timing_self_listing_geometric_set_is_fast() {
    let text = corpus()
        .into_iter()
        .find(|(n, _)| n == "cbs")
        .expect("cbs model in the corpus")
        .1;
    let f = p21::parse(&text).unwrap();
    let gs = f
        .ids_of("GEOMETRIC_SET")
        .next()
        .expect("geometric set in the cbs model");
    let elems = match &f.get(gs).unwrap().part("GEOMETRIC_SET").unwrap().params[1] {
        p21::Param::List(l) => l.clone(),
        _ => panic!(),
    };
    let base = f.entities.keys().max().unwrap() + 100;
    let set_with = |extra: &[u64]| {
        let mut g = f.clone();
        let mut l = elems.clone();
        l.extend(extra.iter().map(|&i| p21::Param::Ref(i)));
        if let Some(p) = g
            .entities
            .get_mut(&gs)
            .and_then(|r| r.part_mut("GEOMETRIC_SET"))
        {
            p.params[1] = p21::Param::List(l);
        }
        g
    };
    let n0 = tr_3d::scene::bodies(&f).len();
    // self-listing (twice)
    let cyc = set_with(&[gs, gs]);
    // acyclic diamond 60 deep: set i lists set i+1 twice, the last one the original elements
    let mut recs = vec![];
    for i in 0..60u64 {
        recs.push(format!(
            "#{}=GEOMETRIC_SET('',(#{},#{}));",
            base + i,
            base + i + 1,
            base + i + 1
        ));
    }
    let leaf: Vec<String> = elems
        .iter()
        .filter_map(|e| e.as_ref_id())
        .map(|i| format!("#{i}"))
        .collect();
    recs.push(format!(
        "#{}=GEOMETRIC_SET('',({}));",
        base + 60,
        leaf.join(",")
    ));
    let refs: Vec<&str> = recs.iter().map(|s| s.as_str()).collect();
    let diamond = with_records(&set_with(&[base]), &refs);
    for (name, g) in [("self", cyc), ("diamond", diamond)] {
        let t = Instant::now();
        let bodies = tr_3d::scene::bodies(&g);
        let dt = t.elapsed();
        assert!(
            dt < tr_3d::perf::budget(Duration::from_secs(2)),
            "{name}: scene walk {dt:?}"
        );
        assert!(
            bodies.len() >= n0,
            "{name}: original elements still found ({} < {n0})",
            bodies.len()
        );
        run_case(g.to_string(), Duration::from_secs(5)).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

/// The exact case of `fuzz_run` (same seeding) – for budget regressions.
fn fuzz_case(model: &str, m: Mutation, seed: u64, stack: usize) -> String {
    let text = corpus()
        .into_iter()
        .find(|(n, _)| n == model)
        .expect("model in the corpus")
        .1;
    let k = ALL.iter().position(|x| *x == m).unwrap();
    let mut rng = Rng::new(seed * 1000 + k as u64 * 7 + model.len() as u64);
    let mut t = mutate(&text, m, &mut rng);
    for _ in 0..stack {
        let extra = ALL[rng.below(ALL.len())];
        if extra != Mutation::Truncate {
            t = mutate(&t, extra, &mut rng);
        }
    }
    t
}

/// The exact single-mutation case of `ES3D_FUZZ_V2=1 fuzz_run` (V2 corpus / mutation set).
fn fuzz_case_v2(model: &str, m: Mutation, seed: u64) -> String {
    let text = tr_3d::fuzz::corpus_v2()
        .into_iter()
        .find(|(n, _)| n == model)
        .expect("model in the corpus")
        .1;
    let k = tr_3d::fuzz::ALL_V2.iter().position(|x| *x == m).unwrap();
    let mut rng = Rng::new(seed * 1000 + k as u64 * 7 + model.len() as u64);
    mutate(&text, m, &mut rng)
}

/// Run 15, V2 sweep seed 111092 (`degrees`, ExtremeNumber): a cone face
/// whose parameter loops overflow (16 k boundary points, all on u = ±0 after
/// scaling) – spade's bulk load took 2.3 s to refuse it, then untangling and
/// ear clipping used up the rest of the budget for two non-finite triangles.
/// The CDT input is now pre-checked (repeated vertices, zero-area loops) and
/// overflowing faces are given up. Was 2.45 s at 1 s deadline + 1 s budget.
#[test]
fn timing_overflowing_parameter_loops_are_given_up_quickly() {
    let opts = MeshOptions {
        deadline: Some(Duration::from_secs(1)),
        own_budget: Some(Duration::from_secs(1)),
        ..MeshOptions::default()
    };
    let text = fuzz_case_v2("degrees", Mutation::ExtremeNumber, 111092);
    let t = Instant::now();
    let r = tessellate(&text, &opts);
    let dt = t.elapsed();
    assert!(
        dt < tr_3d::perf::budget(Duration::from_millis(1500)),
        "{dt:?}"
    );
    let (mesh, c) = r.unwrap();
    assert!(mesh.positions.iter().flatten().all(|v| v.is_finite()));
    assert!(c.faces_failed >= 1, "{}", c.report());
}

/// Run 16: a collinear boundary that crosses itself (V2 torus ExtremeNumber
/// seed 118071) was refused with the Steiner grid and then loaded plainly –
/// quadratic, 3.9 s in one uninterruptible call; 5.4 s in all at a 1 s
/// deadline + 1 s budget. Now retried with a shifted grid only.
#[test]
fn timing_refused_collinear_boundary_is_not_loaded_plainly() {
    let opts = MeshOptions {
        deadline: Some(Duration::from_secs(1)),
        own_budget: Some(Duration::from_secs(1)),
        ..MeshOptions::default()
    };
    let text = fuzz_case_v2("torus", Mutation::ExtremeNumber, 118071);
    let t = Instant::now();
    let r = tessellate(&text, &opts);
    let dt = t.elapsed();
    assert!(
        dt < tr_3d::perf::budget(Duration::from_millis(2500)),
        "{dt:?}"
    );
    let (mesh, _) = r.unwrap();
    assert!(mesh.positions.iter().flatten().all(|v| v.is_finite()));
}

/// Run 13: two phases the own-mesher budget did not reach – the projection
/// of every boundary point onto a B-spline surface (seed 94093: > 1 s for a
/// 6-face box) and spade's bulk load of a 10 k-vertex constraint loop
/// (seed 95048, 6 stacked mutations: 3.8 s in one call). Constraints of large
/// loops are now inserted one by one, both phases poll the budget (with a
/// 50 ms grace, so faces that merely start late still mesh coarse). At a 1 s
/// deadline + 1 s budget both cases were 2.3 / 3.9 s; the bound is 2 s.
#[test]
fn timing_projection_and_constraint_loading_respect_the_budget() {
    let opts = MeshOptions {
        deadline: Some(Duration::from_secs(1)),
        own_budget: Some(Duration::from_secs(1)),
        ..MeshOptions::default()
    };
    for (model, m, seed, stack) in [
        ("bspline", Mutation::ExtremeNumber, 94093, 0),
        ("cbs", Mutation::ExtremeNumber, 95048, 6),
    ] {
        let text = fuzz_case(model, m, seed, stack);
        let t = Instant::now();
        let r = tessellate(&text, &opts);
        let dt = t.elapsed();
        assert!(
            dt < tr_3d::perf::budget(Duration::from_millis(1900)),
            "{model} {seed}: {dt:?}"
        );
        if let Ok((mesh, _)) = r {
            assert!(mesh.positions.iter().flatten().all(|v| v.is_finite()));
        }
    }
}

/// Run 13 (review of depth-limited recursions after seed 95078): the colour
/// search below a STYLED_ITEM followed every reference to depth 12 without
/// remembering visited records – a style listing itself six times was 6^12
/// paths. Now each record is searched once per depth bound.
#[test]
fn timing_self_listing_style_is_fast() {
    let good = synth::chip_0603();
    let (_, c0) = tessellate(&good.to_string(), &fast_opts()).unwrap();
    let si = good
        .ids_of("STYLED_ITEM")
        .next()
        .expect("styled item in the chip");
    let base = good.entities.keys().max().unwrap() + 100;
    let mut f = with_records(&good, &[&format!("#{base}=PRESENTATION_STYLE_ASSIGNMENT((#{base},#{base},#{base},#{base},#{base},#{base}));")]);
    if let Some(p) = f
        .entities
        .get_mut(&si)
        .and_then(|r| r.part_mut("STYLED_ITEM"))
    {
        if let p21::Param::List(l) = &mut p.params[1] {
            l.insert(0, p21::Param::Ref(base));
        }
    }
    let t = Instant::now();
    let cols = tr_3d::style::item_colours(&f);
    let dt = t.elapsed();
    assert!(
        dt < tr_3d::perf::budget(Duration::from_millis(200)),
        "{dt:?}"
    );
    assert_eq!(
        cols.len(),
        tr_3d::style::item_colours(&good).len(),
        "the real style behind the loop still found"
    );
    let (_, c1) = tessellate(&f.to_string(), &fast_opts()).unwrap();
    assert_eq!(c1.faces, c0.faces);
}

/// Run 13: the curve reader follows a SURFACE_CURVE's 3D curve and then each
/// PCURVE of its associated geometry; a surface curve whose 3D curve and
/// whose PCURVEs all lead back to itself branched (1 + k)-fold per level.
#[test]
fn timing_self_referencing_surface_curve_is_fast() {
    let good = synth::box_part(1.0, 1.0, 1.0);
    let plane = good.ids_of("PLANE").next().unwrap();
    let b = good.entities.keys().max().unwrap() + 100;
    let (s, p, dr, ctx) = (b, b + 1, b + 2, b + 3);
    let f = with_records(
        &good,
        &[
            &format!("#{s}=SURFACE_CURVE('',#{s},(#{p},#{p},#{p},#{p},#{p},#{p}),.CURVE_3D.);"),
            &format!("#{p}=PCURVE('',#{plane},#{dr});"),
            &format!("#{dr}=DEFINITIONAL_REPRESENTATION('',(#{s}),#{ctx});"),
            &format!("#{ctx}=(GEOMETRIC_REPRESENTATION_CONTEXT(2)PARAMETRIC_REPRESENTATION_CONTEXT()REPRESENTATION_CONTEXT('2D SPACE',''));"),
        ],
    );
    let t = Instant::now();
    assert!(tr_3d::pgeom::curve(&f, s).is_none());
    let dt = t.elapsed();
    assert!(
        dt < tr_3d::perf::budget(Duration::from_millis(200)),
        "{dt:?}"
    );
}
