//! Performance budgets (thresholds are generous multiples of measured times;
//! the test profile is optimised, see Cargo.toml).
use std::collections::BTreeMap;
use std::time::Instant;
use tr_3d::assembly::{export_assembly, BoardSpec, Placement, Side};
use tr_3d::check::check_syntax;
use tr_3d::geom::Transform;
use tr_3d::mesh::{tessellate, MeshOptions};
use tr_3d::{brep, p21, synth};

fn big_board(holes: usize) -> BoardSpec {
    let mut h = vec![];
    let n = (holes as f64).sqrt().ceil() as usize;
    for i in 0..holes {
        h.push((
            5.0 + 190.0 * (i % n) as f64 / n as f64,
            5.0 + 140.0 * (i / n) as f64 / n as f64,
            0.3,
        ));
    }
    BoardSpec {
        name: "BIG".into(),
        outline: brep::rounded_rect(0.0, 0.0, 200.0, 150.0, 5.0),
        cutouts: vec![],
        holes: h,
        slots: vec![],
        thickness: 1.6,
        color: Some([0.0, 0.4, 0.1]),
    }
}

/// `limit_ms` is the budget as written; a machine that sets `TR_PERF_SLACK` (the busy self-hosted build machine,
/// owner D-094 point 4) gets it multiplied by its factor, like every other tr-3d timing test (`tr_3d::perf`).
fn budget(name: &str, ms: f64, limit_ms: f64) {
    let limit_ms = tr_3d::perf::budget_ms(limit_ms);
    eprintln!("PERF {name}: {ms:.1} ms (budget {limit_ms} ms)");
    assert!(
        ms < limit_ms,
        "{name}: {ms:.1} ms exceeds budget {limit_ms} ms"
    );
}

#[test]
fn timing_perf_board_2000_holes_export() {
    let b = big_board(2000);
    let t = Instant::now();
    let (text, _) = export_assembly(&b, &BTreeMap::new(), &[], "b", "t").unwrap();
    budget(
        "board 2000 holes export",
        t.elapsed().as_secs_f64() * 1e3,
        1000.0,
    );
    assert!(check_syntax(&text).ok());
}

#[test]
fn timing_perf_assembly_1000_parts_and_parse() {
    let models: BTreeMap<String, p21::StepFile> = synth::catalog()
        .into_iter()
        .map(|(n, f)| (n.to_string(), f))
        .collect();
    let keys: Vec<&String> = models.keys().collect();
    let pls: Vec<Placement> = (0..1000)
        .map(|i| Placement {
            refdes: format!("U{i}"),
            model: keys[i % keys.len()].clone(),
            x: 5.0 + (i % 40) as f64 * 4.5,
            y: 5.0 + (i / 40) as f64 * 5.5,
            rotation_deg: (i * 15 % 360) as f64,
            side: if i % 3 == 0 { Side::Bottom } else { Side::Top },
            model_offset: Transform::IDENTITY,
        })
        .collect();
    let b = big_board(500);
    let t = Instant::now();
    let (text, rep) = export_assembly(&b, &models, &pls, "a", "t").unwrap();
    budget(
        "assembly 1000 parts export",
        t.elapsed().as_secs_f64() * 1e3,
        1500.0,
    );
    assert_eq!(rep.instances, 1000);
    let mb = text.len() as f64 / 1e6;
    let t = Instant::now();
    let f = p21::parse(&text).unwrap();
    let ms = t.elapsed().as_secs_f64() * 1e3;
    eprintln!("PERF parse {mb:.2} MB: {:.1} MB/s", mb / (ms / 1e3));
    budget("parse per MB", ms / mb, 150.0);
    assert!(f.entities.len() > 10_000);
    let t = Instant::now();
    assert!(check_syntax(&text).ok());
    budget(
        "syntax check per MB",
        t.elapsed().as_secs_f64() * 1e3 / mb,
        250.0,
    );
}

#[test]
fn timing_perf_tessellate_models() {
    let soic = synth::soic(8).to_string();
    let t = Instant::now();
    let (m, _) = tessellate(&soic, &MeshOptions::default()).unwrap();
    budget("tessellate soic8", t.elapsed().as_secs_f64() * 1e3, 100.0);
    assert!(m.triangles() > 50);
    let board = export_assembly(&big_board(400), &BTreeMap::new(), &[], "b", "t")
        .unwrap()
        .0;
    let t = Instant::now();
    let (m, cov) = tessellate(&board, &MeshOptions::default()).unwrap();
    budget(
        "tessellate board with 400 holes",
        t.elapsed().as_secs_f64() * 1e3,
        1000.0,
    );
    assert_eq!(cov.faces_failed, 0);
    eprintln!("board mesh: {} triangles", m.triangles());
    // own mesher only (no truck): CDT faces, board planes with 400 holes
    let own = MeshOptions {
        own_only: true,
        ..MeshOptions::default()
    };
    let t = Instant::now();
    let (m2, cov) = tessellate(&soic, &own).unwrap();
    budget(
        "own-only tessellate soic8",
        t.elapsed().as_secs_f64() * 1e3,
        150.0,
    );
    assert_eq!(cov.faces_failed, 0);
    assert!(m2.triangles() > 50);
    let t = Instant::now();
    let (m2, cov) = tessellate(&board, &own).unwrap();
    budget(
        "own-only tessellate board with 400 holes",
        t.elapsed().as_secs_f64() * 1e3,
        1500.0,
    );
    assert_eq!(cov.faces_failed, 0);
    assert!(
        (m2.volume() - m.volume()).abs() / m.volume() < 0.01,
        "own {} vs truck {}",
        m2.volume(),
        m.volume()
    );
    // sphere/torus-like whole-domain and seam faces of every catalog variant
    let t = Instant::now();
    for (_, f) in synth::catalog() {
        let (_, c) = tessellate(
            &synth::with_offset_surfaces(
                &synth::with_rect_trimmed_surfaces(&synth::with_trimmed_curves(&f, true)),
                0.1,
            )
            .to_string(),
            &MeshOptions::default(),
        )
        .unwrap();
        assert_eq!(c.faces_failed, 0);
    }
    budget(
        "catalog entity variants (all wrappers)",
        t.elapsed().as_secs_f64() * 1e3,
        1500.0,
    );
}

/// Untangling path on a large face: 400 holes plus a cut-out touching the
/// board edge (both caps need the parameter-space repair before the CDT),
/// and the torus periodic in both directions as a generic surface.
#[test]
fn timing_perf_untangle_and_biperiodic() {
    let mut b = big_board(400);
    b.cutouts.push(brep::polygon(&[
        [100.0, 0.0],
        [104.0, 3.0],
        [100.0, 6.0],
        [96.0, 3.0],
    ]));
    let (text, _) = export_assembly(&b, &BTreeMap::new(), &[], "b", "t").unwrap();
    let o = MeshOptions {
        own_only: true,
        ..MeshOptions::default()
    };
    let t = Instant::now();
    let (m, cov) = tessellate(&text, &o).unwrap();
    budget(
        "own-only board 400 holes + touching cut-out",
        t.elapsed().as_secs_f64() * 1e3,
        1500.0,
    );
    assert_eq!(cov.faces_failed, 0, "{}", cov.report());
    assert_eq!(cov.faces_untangled, 2, "{}", cov.report());
    assert_eq!(m.open_edges(), 0);
    let rt = synth::revolved_torus(3.0, 1.0, true).to_string();
    let t = Instant::now();
    let (_, cov) = tessellate(&rt, &MeshOptions::default()).unwrap();
    budget(
        "revolved torus (u+v periodic, default tolerance)",
        t.elapsed().as_secs_f64() * 1e3,
        300.0,
    );
    assert_eq!(cov.faces_failed, 0);
}

/// Board validation alone (run 11: grid boundary lookups, cached cell sides,
/// no self-intersection test for drills; was ≈ 50 ms for 2000 drills).
#[test]
fn timing_perf_board_validation_2000_drills() {
    let b = big_board(2000);
    let mut best = f64::MAX;
    for _ in 0..3 {
        let t = Instant::now();
        let (o, w) = tr_3d::boardcheck::sanitize(&b).unwrap();
        best = best.min(t.elapsed().as_secs_f64() * 1e3);
        assert_eq!((o.holes.len(), w.len()), (2000, 0));
    }
    budget("board validation 2000 drills", best, 40.0);
}

/// Run 12: the vetting now runs before every tessellation too (3D view), so
/// its cost per MB of model text has a budget (board file with 2000 drills,
/// ≈ 100 k records, clean: full defect scan + cycle search; 21.8 → ≈ 10 ms/MB
/// with the dense index and the CSR cycle search).
#[test]
fn timing_perf_vetting_per_mb() {
    let (text, _) = export_assembly(&big_board(2000), &BTreeMap::new(), &[], "b", "t").unwrap();
    let f = p21::parse(&text).unwrap();
    let mb = text.len() as f64 / 1e6;
    let mut best = f64::MAX;
    for _ in 0..3 {
        let t = Instant::now();
        let (st, _) = tr_3d::vet::vet(&f);
        best = best.min(t.elapsed().as_secs_f64() * 1e3);
        assert_eq!(st, tr_3d::vet::VetStatus::Clean);
    }
    eprintln!(
        "PERF vetting {mb:.2} MB, {} records: {best:.1} ms",
        f.entities.len()
    );
    budget("vetting per MB", best / mb, 60.0);
}

/// Run 17: the finishing work after a face's refinement (≈ 1 µs per vertex)
/// is reserved in the own-mesher budget – a fine torus at a 300 ms budget
/// ended at ≈ 385 ms (run 16), now ≈ 260 ms; at 1 s + 1 s a mutated torus
/// refined to the 200 k cap 2.2 s → ≈ 1 s.
#[test]
fn timing_perf_fine_torus_ends_within_the_own_budget() {
    let text = synth::revolved_torus(3.0, 1.0, true).to_string();
    for b in [150u64, 300] {
        let o = MeshOptions {
            own_only: true,
            own_budget: Some(std::time::Duration::from_millis(b)),
            ..MeshOptions::with_tolerance(1e-6, 2e-5)
        };
        let t = Instant::now();
        let (m, c) = tessellate(&text, &o).unwrap();
        let ms = t.elapsed().as_secs_f64() * 1e3;
        assert_eq!(
            (c.faces_failed, c.bodies_boxed, m.open_edges()),
            (0, 0, 0),
            "{}",
            c.report()
        );
        assert!(m.triangles() > 10_000, "{}", m.triangles());
        budget(
            &format!("fine torus at a {b} ms own budget"),
            ms,
            b as f64 * 1.2,
        );
    }
}

/// Sets this thread's finishing rate (`finish::set`) and puts it back to
/// `None` when dropped, also when an assertion unwinds, so no hand-set rate
/// outlives the test that set it.
struct FinishRate;

impl FinishRate {
    fn set(rate: Option<f64>) -> Self {
        tr_3d::facemesh::finish::set(rate);
        FinishRate
    }
}

impl Drop for FinishRate {
    fn drop(&mut self) {
        tr_3d::facemesh::finish::set(None);
    }
}

/// Run 18: the finishing reserve is measured at run time. Meshing the fine
/// torus unbudgeted leaves a per-thread estimate in the clamp range; a
/// pretended slow machine (10 µs per vertex) makes the refinement stop
/// earlier, so the mesh ends coarser but within the budget.
///
/// Q-241: the coarser-mesh comparison runs on the nominal work clock, so it no
/// longer depends on the machine's load (on the wall clock a busy machine cut
/// both runs at their first check: 18558 / 18558 triangles). `own_only` routes
/// every body to `Route::OwnOnly`, which leaves no truck job, so the own mesher
/// runs on this thread, where the thread-local hand-set rate applies (a rate
/// the meshing thread did not see could not make the two meshes differ). The
/// wall-clock timing of the same budget is checked separately.
#[test]
fn timing_perf_finishing_reserve_is_measured_and_scales() {
    use tr_3d::facemesh::finish;
    const FAST: f64 = 1e-6;
    const SLOW: f64 = 10e-6;
    const NOMINAL_CAP: u32 = 100;
    let _reset = FinishRate::set(None);
    let text = synth::revolved_torus(3.0, 1.0, true).to_string();
    // real measurement on the wall clock: in range, and published process-wide
    let o = MeshOptions {
        own_only: true,
        ..MeshOptions::with_tolerance(1e-4, 2e-3)
    };
    let (m, _) = tessellate(&text, &o).unwrap();
    let r = finish::measured().expect("a large face was measured");
    // (other tests of this binary may publish too: only the range is checked)
    let shared = finish::shared_estimate().expect("the measurement was published");
    eprintln!(
        "PERF measured finishing cost: {:.2} µs per vertex, shared {:.2} µs ({} triangles)",
        r * 1e6,
        shared * 1e6,
        m.triangles()
    );
    let in_range = |x: f64| (finish::RANGE.0..=finish::RANGE.1).contains(&x);
    assert!(in_range(r), "{r}");
    assert!(in_range(shared), "{shared}");
    assert!(in_range(FAST) && in_range(SLOW) && FAST < SLOW);
    let own_budget = std::time::Duration::from_millis(150);
    let budgeted = |own_budget, nominal_clock: Option<u32>| MeshOptions {
        own_only: true,
        own_budget: Some(own_budget),
        nominal_clock,
        ..MeshOptions::with_tolerance(1e-6, 2e-5)
    };
    // deterministic scaling: same geometry, tolerance, budget and clock cap, only the rate differs
    let nominal = |rate: f64| {
        let _rate = FinishRate::set(Some(rate));
        let (m, c) = tessellate(&text, &budgeted(own_budget, Some(NOMINAL_CAP))).unwrap();
        assert_eq!(
            (c.faces_failed, c.bodies_boxed, m.open_edges()),
            (0, 0, 0),
            "{}",
            c.report()
        );
        assert_eq!(c.budget_wall_cuts, 0, "wall-clock cap hit: {}", c.report());
        assert!(c.faces_cut > 0, "the budget must cut: {}", c.report());
        assert_eq!(finish::measured(), Some(rate), "nothing measured over it");
        (m.triangles(), c.faces_cut)
    };
    let (fast, fast_cut) = nominal(FAST);
    let (slow, slow_cut) = nominal(SLOW);
    eprintln!(
        "PERF nominal fine torus at 150 ms: 1 µs reserve {fast} triangles ({fast_cut} cut), \
         10 µs reserve {slow} triangles ({slow_cut} cut)"
    );
    assert!(slow < fast, "{slow} vs {fast}");
    // real time of the 150 ms own budget (×TR_PERF_SLACK, D-094) with the measured and a 10 µs reserve
    let wall = |rate: f64| {
        let _rate = FinishRate::set(Some(rate));
        let t = Instant::now();
        let (m, c) = tessellate(&text, &budgeted(tr_3d::perf::budget(own_budget), None)).unwrap();
        let ms = t.elapsed().as_secs_f64() * 1e3;
        assert_eq!(
            (c.faces_failed, c.bodies_boxed, m.open_edges()),
            (0, 0, 0),
            "{}",
            c.report()
        );
        (m.triangles(), ms)
    };
    let (fast, fast_ms) = wall(r);
    let (slow, slow_ms) = wall(SLOW);
    eprintln!("PERF fine torus at 150 ms: measured reserve {fast} triangles {fast_ms:.1} ms, 10 µs reserve {slow} triangles {slow_ms:.1} ms");
    budget(
        "fine torus at 150 ms with the measured reserve",
        fast_ms,
        180.0,
    );
    budget("fine torus at 150 ms with a 10 µs reserve", slow_ms, 180.0);
}

/// Set (via `Command::env` only) on the child process of
/// [`finishing_estimate_seeds_fresh_threads`].
const SEED_CHILD: &str = "TR_3D_PERF_SEED_CHILD";
const SEED_CHILD_DONE: &str = "seed child: fresh thread checked";

/// Run 19: the measured finishing estimate is shared process-wide, so a
/// fresh thread (each tessellation's truck worker) starts from it instead of
/// the constant.
///
/// Q-241: the other tests of this binary publish their measurements into the
/// same process-wide estimate, so the check runs once in a child process of
/// this binary that runs only this test (no other publisher); the parent
/// asserts that the child ran it and passed.
#[test]
fn finishing_estimate_seeds_fresh_threads() {
    use tr_3d::facemesh::finish;
    if std::env::var_os(SEED_CHILD).is_none() {
        // this file is a module of the test binary, so the test's full name is its path without the crate
        let module = module_path!().split_once("::").map_or("", |(_, m)| m);
        let name = format!("{module}::finishing_estimate_seeds_fresh_threads");
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([&name, "--exact", "--nocapture", "--test-threads=1"])
            .env(SEED_CHILD, "1")
            .output()
            .expect("the test binary runs as a child");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        let log = format!("{}\nstdout:\n{stdout}\nstderr:\n{stderr}", out.status);
        assert!(out.status.success(), "child failed: {log}");
        assert!(stdout.contains(SEED_CHILD_DONE), "check not run: {log}");
        assert!(stdout.contains(" 1 passed;"), "not exactly one test: {log}");
        return;
    }
    let _reset = FinishRate::set(None);
    assert_eq!(finish::shared_estimate(), None, "nothing published yet");
    let text = synth::revolved_torus(3.0, 1.0, true).to_string();
    let o = MeshOptions {
        own_only: true,
        ..MeshOptions::with_tolerance(1e-4, 2e-3)
    };
    tessellate(&text, &o).unwrap();
    let measured = finish::measured().expect("this thread measured a large face");
    let shared = finish::shared_estimate().expect("the measurement was published");
    assert_eq!(shared, measured);
    std::thread::spawn(move || {
        assert_eq!(finish::measured(), None, "the thread has no own estimate");
        assert_eq!(finish::shared_estimate(), Some(shared));
        assert_eq!(finish::per_vertex(), shared * finish::MARGIN);
    })
    .join()
    .unwrap();
    println!("{SEED_CHILD_DONE}");
}
