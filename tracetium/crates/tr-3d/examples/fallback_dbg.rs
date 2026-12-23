//! Open edges of the own mesher, CDT vs forced fallback, for STEP files given as arguments.
use tr_3d::mesh::{tessellate, MeshOptions};
fn main() {
    for p in std::env::args().skip(1) {
        let t = std::fs::read_to_string(&p).unwrap();
        for ff in [false, true] {
            let o = MeshOptions {
                own_only: true,
                force_fallback: ff,
                ..MeshOptions::with_tolerance(0.001, 0.01)
            };
            let (m, c) = tessellate(&t, &o).unwrap();
            println!(
                "{p} fallback={ff}: open {} tris {} vol {:.4} failed {}",
                m.open_edges(),
                m.triangles(),
                m.volume(),
                c.faces_failed
            );
        }
    }
}
