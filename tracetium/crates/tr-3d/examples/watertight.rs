//! Debug aid: open edges of the own-only mesh per model.
use tr_3d::mesh::{tessellate, MeshOptions};
fn main() {
    let mut files: Vec<(String, String)> = tr_3d::synth::catalog()
        .into_iter()
        .map(|(n, f)| (n.to_string(), f.to_string()))
        .collect();
    for p in std::env::args().skip(1) {
        files.push((p.clone(), std::fs::read_to_string(&p).unwrap()));
    }
    for (n, t) in files {
        let (m, _) = tessellate(
            &t,
            &MeshOptions {
                own_only: true,
                ..MeshOptions::with_tolerance(0.001, 0.01)
            },
        )
        .unwrap();
        println!(
            "{n:50} open edges {:6} of {:7} tris",
            m.open_edges(),
            m.triangles()
        );
    }
}
