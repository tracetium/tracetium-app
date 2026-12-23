//! `cargo run --release --example mask_step_size [scale] [out_dir]` – STEP size / time of the layer art budget board
//! (1/scale of it, default 10) with and without mask, streamed into files.
use std::collections::BTreeMap;
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let scale: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(10);
    let dir = std::path::PathBuf::from(
        args.get(2)
            .cloned()
            .unwrap_or_else(|| std::env::temp_dir().to_string_lossy().into_owned()),
    );
    let b = tr_3d::synth::artwork_board_large(
        20_000 / scale,
        5_000 / scale,
        3_000 / scale,
        2_000 / scale,
        5_000 / scale,
    );
    for mask in [false, true] {
        let lo = tr_3d::layers::LayerArtOptions {
            mask: mask.then(Default::default),
            ..Default::default()
        };
        let opts = tr_3d::from_model::ModelExportOptions {
            layers: Some(lo),
            ..Default::default()
        };
        let t = std::time::Instant::now();
        let path = dir.join(format!("big_{scale}_{mask}.step"));
        let out = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
        let rep = tr_3d::from_model::export_board_step_bodies_to(
            &b,
            &BTreeMap::new(),
            &opts,
            "big.step",
            "2026-10-31T00:00:00",
            Box::new(out),
        )
        .unwrap();
        println!(
            "mask {mask}: {:.1} MB, {} entities, {} shared, {:?} → {}",
            rep.bytes as f64 / 1e6,
            rep.entities,
            rep.shared,
            t.elapsed(),
            path.display()
        );
    }
    let hwm = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmHWM"))
                .map(str::to_string)
        });
    println!("peak RSS: {}", hwm.unwrap_or_default());
}
