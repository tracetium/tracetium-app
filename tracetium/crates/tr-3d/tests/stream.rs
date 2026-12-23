//! Streaming STEP export: generated layer parts written straight into the
//! output, shared points / directions / vectors, bounded memory.
use std::collections::BTreeMap;
use std::io::Write;
use std::sync::{Arc, Mutex};
use tr_3d::brep::Writer;
use tr_3d::check::{check_solids, check_syntax};
use tr_3d::from_model::{
    export_board_step_bodies, export_board_step_bodies_to, ModelExportOptions,
};
use tr_3d::layers::LayerArtOptions;
use tr_3d::mask::MaskOptions;
use tr_3d::synth;

/// Sink that keeps the bytes for the test.
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);
impl Write for Shared {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Sink that only counts.
#[derive(Clone, Default)]
struct Count(Arc<Mutex<u64>>);
impl Write for Count {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        *self.0.lock().unwrap() += b.len() as u64;
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct Broken;
impl Write for Broken {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("disk full"))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn mask_opts() -> ModelExportOptions {
    ModelExportOptions {
        layers: Some(LayerArtOptions {
            tol: 0.0005,
            mask: Some(MaskOptions::default()),
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[test]
fn sink_and_string_give_the_same_file() {
    let b = synth::artwork_board();
    let opts = mask_opts();
    let (text, rep) =
        export_board_step_bodies(&b, &BTreeMap::new(), &opts, "s.step", "2026-10-31T00:00:00")
            .unwrap();
    let sink = Shared::default();
    let rep2 = export_board_step_bodies_to(
        &b,
        &BTreeMap::new(),
        &opts,
        "s.step",
        "2026-10-31T00:00:00",
        Box::new(sink.clone()),
    )
    .unwrap();
    let bytes = sink.0.lock().unwrap().clone();
    assert_eq!(bytes, text.as_bytes());
    assert_eq!(rep2.bytes as usize, text.len());
    assert_eq!(
        (rep.entities, rep.generated, rep.shared),
        (rep2.entities, rep2.generated, rep2.shared)
    );
    assert!(rep.shared > 0);
    let syn = check_syntax(&text);
    assert!(syn.ok(), "{:?}", syn.errors);
    let f = tr_3d::p21::parse(&text).unwrap();
    assert_eq!(
        f.entities.len(),
        rep.entities,
        "every emitted record is in the file, ids unique"
    );
    for s in check_solids(&f) {
        assert!(s.errors.is_empty(), "solid #{}: {:?}", s.solid, s.errors);
    }
}

#[test]
fn sharing_keeps_geometry_and_saves_entities() {
    // the same extrusion with and without sharing: identical solids (topology,
    // point coordinates), fewer instances with sharing
    let loops = vec![
        tr_3d::brep::rounded_rect(0.0, 0.0, 4.0, 2.0, 0.5),
        tr_3d::brep::circle([1.0, 1.0], 0.3),
    ];
    let run = |share: bool| {
        let mut w = Writer::streaming(&tr_3d::p21::StepFile::ap214_header("x", "t"), None);
        w.share_geometry(share);
        let app = w.application_context();
        let ctx = w.context_mm(1e-7);
        let s = tr_3d::brep::extrude(
            &mut w,
            tr_3d::geom::Transform::IDENTITY,
            &loops,
            0.0,
            1.0,
            "s",
        );
        let s2 = tr_3d::brep::extrude(
            &mut w,
            tr_3d::geom::Transform::IDENTITY,
            &loops,
            1.0,
            2.0,
            "s2",
        );
        let o = w.axis2(Default::default(), tr_3d::geom::V3::Z, tr_3d::geom::V3::X);
        let rep = w.simple(
            "ADVANCED_BREP_SHAPE_REPRESENTATION",
            vec![
                tr_3d::p21::Param::text("x"),
                tr_3d::p21::Param::List(vec![
                    tr_3d::p21::Param::Ref(s),
                    tr_3d::p21::Param::Ref(s2),
                    tr_3d::p21::Param::Ref(o),
                ]),
                tr_3d::p21::Param::Ref(ctx),
            ],
        );
        w.product(app, "x", "x", rep, "part");
        w.finish_stream().unwrap()
    };
    let (plain, shared) = (run(false), run(true));
    assert_eq!(plain.shared, 0);
    assert!(
        shared.shared > 0 && shared.entities + shared.shared == plain.entities,
        "{} + {} vs {}",
        shared.entities,
        shared.shared,
        plain.entities
    );
    let (a, b) = (
        tr_3d::p21::parse(&plain.text).unwrap(),
        tr_3d::p21::parse(&shared.text).unwrap(),
    );
    let (ca, cb) = (check_solids(&a), check_solids(&b));
    assert_eq!(ca.len(), 2);
    for (x, y) in ca.iter().zip(&cb) {
        assert!(x.errors.is_empty() && y.errors.is_empty());
        assert_eq!(
            (x.faces, x.edges, x.vertices, x.genus),
            (y.faces, y.edges, y.vertices, y.genus)
        );
    }
    let opts = tr_3d::mesh::MeshOptions {
        own_only: true,
        ..tr_3d::mesh::MeshOptions::with_tolerance(0.0005, 0.002)
    };
    let (ma, _) = tr_3d::mesh::tessellate(&plain.text, &opts).unwrap();
    let (mb, _) = tr_3d::mesh::tessellate(&shared.text, &opts).unwrap();
    assert!(
        (ma.volume() - mb.volume()).abs() < 1e-9
            && (ma.volume() - 2.0 * tr_3d::brep::extrusion_volume(&loops, 1.0)).abs() < 1e-2
    );
}

#[test]
fn write_errors_are_reported() {
    let b = synth::artwork_board();
    let e = export_board_step_bodies_to(
        &b,
        &BTreeMap::new(),
        &mask_opts(),
        "e.step",
        "t",
        Box::new(Broken),
    )
    .unwrap_err();
    assert!(
        matches!(e, tr_3d::assembly::ExportError::Io(ref m) if m.contains("disk full")),
        "{e}"
    );
}

fn peak_rss_kb() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    s.lines()
        .find(|l| l.starts_with("VmHWM"))?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

/// Budget: the 1/10 layer-art budget board with mask (2.1 M entities, ~100 MB)
/// streams into a sink in < 3 s and the whole test process stays < 400 MB peak
/// (the in-memory graph needed 2.3 GB). Opt-in full board: ES3D_BIG=1
/// (≈ 22 M entities / 1.2 GB with mask; < 30 s, < 1 GB peak).
#[test]
fn timing_perf_stream_large_board_memory() {
    let big = std::env::var("ES3D_BIG").ok().as_deref() == Some("1");
    let div = if big { 1 } else { 10 };
    let b = synth::artwork_board_large(
        20_000 / div,
        5_000 / div,
        3_000 / div,
        2_000 / div,
        5_000 / div,
    );
    let opts = ModelExportOptions {
        layers: Some(LayerArtOptions {
            mask: Some(MaskOptions::default()),
            ..Default::default()
        }),
        ..Default::default()
    };
    let sink = Count::default();
    let t = std::time::Instant::now();
    let rep = export_board_step_bodies_to(
        &b,
        &BTreeMap::new(),
        &opts,
        "big.step",
        "t",
        Box::new(sink.clone()),
    )
    .unwrap();
    let ms = t.elapsed().as_secs_f64() * 1e3;
    let peak = peak_rss_kb();
    println!("stream 1/{div} board with mask: {ms:.0} ms, {:.1} MB, {} entities, {} shared, peak RSS {peak:?} kB", rep.bytes as f64 / 1e6, rep.entities, rep.shared);
    assert_eq!(*sink.0.lock().unwrap(), rep.bytes);
    assert!(rep.entities > 1_000_000 * 2 / div);
    let (budget_ms, budget_kb) = if big {
        (30_000.0, 1_000_000)
    } else {
        (3_000.0, 400_000)
    };
    assert!(
        ms < tr_3d::perf::budget_ms(budget_ms),
        "{ms:.0} ms (budget {budget_ms})"
    );
    if let Some(p) = peak {
        assert!(p < budget_kb, "peak RSS {p} kB (budget {budget_kb})");
    }
}
