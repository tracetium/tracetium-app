//! Write the full output package of a synthetic board: `cargo run --release --example write_package -- <dir> [objects]`.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let dir = std::path::PathBuf::from(a.get(1).expect("output dir"));
    let n: usize = a.get(2).map(|s| s.parse().unwrap()).unwrap_or(3000);
    let (b, v) = tr_out::synth::synth_board_variant(8, 6, n);
    std::fs::create_dir_all(&dir).unwrap();
    for f in tr_out::output_package(&b, &v, &Default::default()) {
        std::fs::write(dir.join(&f.name), &f.bytes).unwrap();
    }
}
