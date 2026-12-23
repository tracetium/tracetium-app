//! Write a synthetic fabrication set: `cargo run --release --example write_set -- <dir> [objects] [seed]`.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let dir = std::path::PathBuf::from(a.get(1).expect("output dir"));
    let n: usize = a.get(2).map(|s| s.parse().unwrap()).unwrap_or(2000);
    let seed: u64 = a.get(3).map(|s| s.parse().unwrap()).unwrap_or(1);
    let b = tr_out::synth::synth_board(seed, 6, n);
    std::fs::create_dir_all(&dir).unwrap();
    for f in tr_out::fabrication_set(&b, &Default::default()) {
        std::fs::write(dir.join(&f.name), &f.bytes).unwrap();
    }
}
