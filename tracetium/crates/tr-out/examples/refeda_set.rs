//! Read a PcbDoc with tr-io-refeda and write the tr-out fabrication set:
//! `cargo run --example refeda_set -- <board.PcbDoc> <dir> [--package]` (reference comparison, DESIGN §7.4).
//! `--package` writes the whole output package (ODB++, IPC-2581, assembly, …) instead of the fabrication set.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let src = std::path::PathBuf::from(a.get(1).expect("PcbDoc"));
    let dir = std::path::PathBuf::from(a.get(2).expect("output dir"));
    let (b, stats) = tr_io_refeda::pcbdoc::read_pcbdoc(&src).expect("read");
    eprintln!("{stats:?}");
    std::fs::create_dir_all(&dir).unwrap();
    let files = if a.iter().any(|x| x == "--package") {
        tr_out::output_package(&b, &Default::default(), &Default::default())
    } else {
        tr_out::fabrication_set(&b, &Default::default())
    };
    for f in files {
        if !f.skipped.is_empty() {
            eprintln!("{}: skipped {:?}", f.name, f.skipped);
        }
        std::fs::write(dir.join(&f.name), &f.bytes).unwrap();
    }
}
