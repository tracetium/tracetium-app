//! Write SUBFACE variants of synthetic models (argument 1: output dir) for
//! black-box reader checks.
use tr_3d::synth;

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("output dir"));
    std::fs::create_dir_all(&dir).unwrap();
    for (n, f) in [
        ("box", synth::box_part(3.0, 2.0, 1.0)),
        ("cylinder", synth::cylinder_part(1.0, 2.0)),
        ("soic8", synth::soic(8)),
    ] {
        std::fs::write(
            dir.join(format!("sub_{n}.step")),
            synth::with_subfaces(&f).to_string(),
        )
        .unwrap();
    }
    for (c, split) in [(0u8, false), (2, true)] {
        let (f, _) = synth::pcurve_conic_patch(c, split);
        std::fs::write(
            dir.join(format!("conic{c}_deg.step")),
            synth::to_degrees(&f).to_string(),
        )
        .unwrap();
    }
}
