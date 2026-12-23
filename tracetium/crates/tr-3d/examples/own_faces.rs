//! Debug helper: mesh every elementary face with tr-3d's own face mesher and
//! print its signed volume contribution about a centre (args 2..4).
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let f = tr_3d::p21::parse(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
    let c: [f32; 3] =
        [a.get(2), a.get(3), a.get(4)].map(|x| x.and_then(|s| s.parse().ok()).unwrap_or(0.0));
    for id in f.ids_of("ADVANCED_FACE").collect::<Vec<_>>() {
        let surf = f.get(id).unwrap().params()[2].as_ref_id().unwrap();
        let name = f.get(surf).unwrap().name().unwrap_or("?").to_string();
        match tr_3d::facemesh::mesh_face(&f, id, 0.01) {
            Some(mut m) => {
                for p in m.positions.iter_mut() {
                    for k in 0..3 {
                        p[k] -= c[k];
                    }
                }
                println!(
                    "#{id} {name}: tris {} vol {:.4} own={}",
                    m.triangles(),
                    m.volume(),
                    tr_3d::facemesh::prefers_own(&f, id)
                );
            }
            None => println!("#{id} {name}: unsupported"),
        }
    }
}
