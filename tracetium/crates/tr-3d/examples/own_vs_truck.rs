//! Compare own-only vs truck meshing: time, triangles, volume (debug aid).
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
        let mut row = format!("{n:50}");
        for own in [false, true] {
            let o = MeshOptions {
                own_only: own,
                ..MeshOptions::default()
            };
            let t0 = std::time::Instant::now();
            let (m, _) = tessellate(&t, &o).unwrap();
            row += &format!(
                " | {} {:7.1} ms {:7} tris vol {:10.4}",
                if own { "own" } else { "trk" },
                t0.elapsed().as_secs_f64() * 1e3,
                m.triangles(),
                m.volume()
            );
        }
        println!("{row}");
    }
}
