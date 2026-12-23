//! Diagnostic (local only – prints private text; never commit its output): every text of a PcbDoc on a layer whose
//! debug name contains the filter, with position (raw units / 1e6), height, font kind and the text lines.
//! `probe_text_lines <file.PcbDoc> <layer filter>`
fn main() {
    let mut a = std::env::args().skip(1);
    let p = std::path::PathBuf::from(a.next().expect("PcbDoc"));
    let filt = a.next().unwrap_or_default();
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&p).expect("read");
    for t in b.texts() {
        let l = format!("{:?}", t.layer);
        if !l.contains(&filt) {
            continue;
        }
        println!(
            "{l}\t{:?}\tx={:.3}\ty={:.3}\th={:.3}\trot={:?}\tcomp={}\trole={:?}\thidden={}\t{:?}",
            matches!(t.font, tr_model::pcb::Font::TrueType { .. }),
            t.position.x as f64 / 1e6,
            t.position.y as f64 / 1e6,
            t.height as f64 / 1e6,
            t.rotation,
            t.component.is_some(),
            t.role,
            t.hidden,
            t.text
        );
    }
}
