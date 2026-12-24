//! Debug helper: tessellate every face of every shell of a STEP file separately
//! with truck; print time, success, surface kind and the face's signed volume
//! contribution relative to an optional centre point (args 3..5): for a convex
//! solid and an interior centre every contribution must be positive.
use truck_meshalgo::prelude::*;
use truck_stepio::r#in::*;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let text = std::fs::read_to_string(&a[1]).unwrap();
    let only: Option<usize> = a.get(2).and_then(|s| s.parse().ok());
    let c: [f64; 3] =
        [a.get(3), a.get(4), a.get(5)].map(|x| x.and_then(|s| s.parse().ok()).unwrap_or(0.0));
    let table = Table::from_step(&text).unwrap();
    for (id, sh) in &table.shell {
        let shell = table.to_compressed_shell(sh).unwrap();
        for (i, f) in shell.faces.iter().enumerate() {
            if only.is_some_and(|o| o != i) {
                continue;
            }
            let one = truck_topology::compress::CompressedShell {
                vertices: shell.vertices.clone(),
                edges: shell.edges.clone(),
                faces: vec![f.clone()],
            };
            let t = std::time::Instant::now();
            let m = one.robust_triangulation(0.01);
            let ok = m.faces[0].surface.is_some();
            let poly = m.to_polygon();
            let pos = poly.positions();
            let mut vol = 0.0;
            for tri in poly.faces().triangle_iter() {
                let p: Vec<[f64; 3]> = tri
                    .iter()
                    .map(|v| {
                        let q = pos[v.pos];
                        [q.x - c[0], q.y - c[1], q.z - c[2]]
                    })
                    .collect();
                vol += (p[0][0] * (p[1][1] * p[2][2] - p[1][2] * p[2][1])
                    - p[0][1] * (p[1][0] * p[2][2] - p[1][2] * p[2][0])
                    + p[0][2] * (p[1][0] * p[2][1] - p[1][1] * p[2][0]))
                    / 6.0;
            }
            let kind = format!("{:?}", f.surface);
            let kind: String = kind.chars().take(50).collect();
            println!(
                "shell {id} face {i}: {:?} ok={ok} orient={} vol={vol:.4} {kind}",
                t.elapsed(),
                f.orientation
            );
        }
    }
}
