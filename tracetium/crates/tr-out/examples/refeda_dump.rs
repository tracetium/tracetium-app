//! Debug dump of the pads of a PcbDoc as read by tr-io-refeda: `cargo run --example refeda_dump -- <board.PcbDoc>`.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(std::path::Path::new(&a[1])).expect("read");
    for p in b.pads() {
        println!(
            "{} {:?} {:?} {:?} mask={:?}",
            p.name, p.position, p.stack, p.hole, p.solder_mask
        );
    }
    for c in b.components() {
        println!(
            "comp {} {:?} {:?} {:?} footprint={:?} comment={:?} params={:?}",
            c.designator,
            c.position,
            tr_out::assembly::place_point(&b, c, tr_out::assembly::PlacePoint::PadCenter),
            c.rotation,
            c.footprint,
            c.comment,
            c.parameters
        );
    }
    for t in b.texts() {
        println!(
            "text {:?} {:?} role={:?} comp={:?} hidden={} {:?}",
            t.layer, t.text, t.role, t.component, t.hidden, t.position
        );
    }
    for r in b.rules() {
        let k = format!("{:?}", r.kind);
        println!(
            "rule {} {:?} {:?} {}",
            r.name,
            r.scope1,
            r.scope2,
            &k[..k.len().min(160)]
        );
    }
}
