//! Diagnostic (local only, prints no text content): TrueType texts of a PcbDoc with font flags, layer, position (mm),
//! height and rotation – `probe_tt_texts <file.PcbDoc>`. Used to check which faces a board's TrueType texts need.
use tr_model::pcb::Font;

fn main() {
    let p = std::path::PathBuf::from(std::env::args().nth(1).expect("PcbDoc"));
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&p).expect("read");
    for t in b.texts() {
        if let Font::TrueType { name, bold, italic } = &t.font {
            println!(
                "{:?}\t{}\tbold={}\titalic={}\tx={:.3}\ty={:.3}\th={:.3}\trot={:?}\tmir={}\tinv={}\tchars={}\twords={}\tlines={}\thidden={}",
                t.layer,
                name,
                bold,
                italic,
                t.position.x as f64 / 1e6,
                t.position.y as f64 / 1e6,
                t.height as f64 / 1e6,
                t.rotation,
                t.mirrored,
                t.inverted.is_some(),
                t.text.chars().count(),
                t.text.split_whitespace().count(),
                t.text.lines().count(),
                t.hidden
            );
        }
    }
}
