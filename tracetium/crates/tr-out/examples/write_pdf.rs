//! Write the documentation PDF of a synthetic board: `cargo run --release --example write_pdf -- <file> [objects]`.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let path = a.get(1).expect("output file");
    let n: usize = a.get(2).map(|s| s.parse().unwrap()).unwrap_or(2000);
    let b = tr_out::synth::synth_board(1, 4, n);
    std::fs::write(path, tr_out::pdf::documentation_pdf(&b)).unwrap();
}
