//! Write the synthetic entity-type variants to a directory (debug aid for the OCC black box).
use tr_3d::synth;
fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("out dir"));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, f) in synth::catalog() {
        std::fs::write(
            dir.join(format!("{name}_trimmed.step")),
            synth::with_trimmed_curves(&f, false).to_string(),
        )
        .unwrap();
        std::fs::write(
            dir.join(format!("{name}_composite.step")),
            synth::with_trimmed_curves(&f, true).to_string(),
        )
        .unwrap();
        std::fs::write(
            dir.join(format!("{name}_recttrim.step")),
            synth::with_rect_trimmed_surfaces(&f).to_string(),
        )
        .unwrap();
        std::fs::write(
            dir.join(format!("{name}_offset.step")),
            synth::with_offset_surfaces(&f, 0.1).to_string(),
        )
        .unwrap();
    }
}
