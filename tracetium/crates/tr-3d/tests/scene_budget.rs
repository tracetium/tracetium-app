//! Budget: 3D view (.glb) of the layer-art budget board with solder mask
//! (2 × 20 000 tracks, 5 000 pads, 3 000 vias, 2 000 arcs, 5 000 silk segments;
//! 7 M triangles, ~300 MB .glb) streamed to a file: < 8 s and < 1.0 GB peak RSS
//! (own test binary – the peak is per process). Run 8: 9.7 s / 1.9 GB → 4.1 s /
//! 1.06 GB in memory; run 9: streamed to a buffered file (see REPORT.md).
use std::io::Read;
use tr_3d::from_model::{bodies_scene_layers_to, ModelExportOptions};

#[test]
fn timing_perf_scene_large_board_with_mask() {
    let b = tr_3d::synth::artwork_board_large(20_000, 5_000, 3_000, 2_000, 5_000);
    let lo = tr_3d::layers::LayerArtOptions {
        mask: Some(Default::default()),
        ..Default::default()
    };
    let dir = std::env::temp_dir().join(format!("es3d_scene_budget_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("board.glb");
    let t = std::time::Instant::now();
    let mut w = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
    let (rep, _) = bodies_scene_layers_to(
        &b,
        &Default::default(),
        &ModelExportOptions::default(),
        Some(&lo),
        0.01,
        &mut w,
    )
    .unwrap();
    drop(w);
    let ms = t.elapsed().as_secs_f64() * 1e3;
    let peak: Option<u64> = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmHWM"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse().ok())
        });
    let len = std::fs::metadata(&path).unwrap().len();
    let mut head = [0u8; 4];
    std::fs::File::open(&path)
        .unwrap()
        .read_exact(&mut head)
        .unwrap();
    std::fs::remove_dir_all(&dir).ok();
    println!(
        "scene: {ms:.0} ms, {:.0} MB, {} triangles drawn, {} dropped, peak {peak:?} kB",
        len as f64 / 1e6,
        rep.triangles_drawn,
        rep.dropped_triangles
    );
    assert_eq!(&head, b"glTF");
    assert_eq!(len, rep.bytes);
    assert!(rep.triangles_drawn > 6_000_000);
    assert!(
        ms < tr_3d::perf::budget_ms(8000.0),
        "{ms:.0} ms (budget 8000)"
    );
    if let Some(p) = peak {
        assert!(p < 1_000_000, "peak {p} kB (budget 1.0 GB)");
    }
}
