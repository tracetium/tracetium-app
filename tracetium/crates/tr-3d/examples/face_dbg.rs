//! Debug aid: own-mesh every face of a STEP file and report failures.
fn main() {
    let p = std::env::args().nth(1).expect("file");
    let t = std::fs::read_to_string(p).unwrap();
    let f = tr_3d::p21::parse(&t).unwrap();
    for id in f.ids_of("ADVANCED_FACE").collect::<Vec<_>>() {
        let s = f.get(id).unwrap().params()[2].as_ref_id().unwrap();
        let kind = f.get(s).unwrap().type_names().join("+");
        let t0 = std::time::Instant::now();
        let m = tr_3d::facemesh::mesh_face(&f, id, 0.01);
        println!(
            "face #{id} {kind}: {} ({:.1} ms)",
            m.map_or("FAILED".to_string(), |m| format!("{} tris", m.triangles())),
            t0.elapsed().as_secs_f64() * 1e3
        );
    }
}
