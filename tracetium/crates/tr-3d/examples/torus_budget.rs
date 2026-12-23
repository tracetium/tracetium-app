use std::time::{Duration, Instant};
use tr_3d::mesh::{tessellate, MeshOptions};
use tr_3d::synth;
fn main() {
    let text = synth::revolved_torus(3.0, 1.0, true).to_string();
    for b in [None, Some(40u64), Some(80), Some(150), Some(300)] {
        let o = MeshOptions {
            own_only: true,
            own_budget: b.map(Duration::from_millis),
            ..MeshOptions::with_tolerance(1e-6, 2e-5)
        };
        let t = Instant::now();
        let (m, c) = tessellate(&text, &o).unwrap();
        println!(
            "{b:?} {:?} open {} | {}",
            t.elapsed(),
            m.open_edges(),
            c.report().lines().next().unwrap()
        );
    }
}
