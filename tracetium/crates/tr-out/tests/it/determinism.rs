//! Reproducible outputs: the same board written twice (fresh hash-map seeds every time) gives byte-identical files,
//! and a board rebuilt from the same synthetic seed does too. Fabs diff re-releases; noise from iteration order or
//! clocks would hide real changes.

use tr_out::{gerber::GerberOptions, output_package, synth::synth_board_variant};

#[test]
fn output_package_is_byte_reproducible() {
    let (b1, v1) = synth_board_variant(8, 6, 3000);
    let (b2, v2) = synth_board_variant(8, 6, 3000);
    let o = GerberOptions::default();
    let a = output_package(&b1, &v1, &o);
    // cross a second boundary so clock-stamped metadata (e.g. an XLSX creation time) would show up
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let b = output_package(&b1, &v1, &o);
    let c = output_package(&b2, &v2, &o);
    assert_eq!(a.len(), b.len());
    let mut differ = Vec::new();
    for ((x, y), z) in a.iter().zip(&b).zip(&c) {
        assert_eq!(x.name, y.name);
        assert_eq!(x.name, z.name);
        if x.bytes != y.bytes || x.bytes != z.bytes {
            differ.push(x.name.clone());
        }
    }
    assert!(differ.is_empty(), "not reproducible: {differ:?}");
}
