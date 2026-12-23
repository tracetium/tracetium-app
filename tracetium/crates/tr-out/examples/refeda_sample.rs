//! Write tr-io-refeda's synthetic sample PcbDoc: `cargo run --example refeda_sample -- <out.PcbDoc>`.
fn main() {
    let p = std::env::args().nth(1).expect("out path");
    tr_io_refeda::sample::write_sample_pcbdoc(std::path::Path::new(&p)).unwrap();
}
