//! `cargo run --release --example step_info -- model.step [out.glb]`
//! Prints the syntax check, solid topology summary and mesh coverage report
//! for a STEP file and optionally writes the mesh as .glb.
use tr_3d::{check, glb, mesh, p21};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("usage: step_info model.step [out.glb]");
    let text = std::fs::read_to_string(&path).expect("read");
    let syn = check::check_syntax(&text);
    println!(
        "syntax: {} entities, {} errors, {} warnings",
        syn.entities,
        syn.errors.len(),
        syn.warnings.len()
    );
    for e in syn.errors.iter().chain(syn.warnings.iter()).take(20) {
        println!("  {e}");
    }
    let Ok(f) = p21::parse(&text) else { return };
    for s in check::check_solids(&f).iter().take(50) {
        println!(
            "solid #{}: F={} L={} E={} V={} genus={:?} {}",
            s.solid,
            s.faces,
            s.loops,
            s.edges,
            s.vertices,
            s.genus,
            if s.errors.is_empty() {
                "ok".to_string()
            } else {
                s.errors.join("; ")
            }
        );
    }
    let t = std::time::Instant::now();
    let o = mesh::MeshOptions {
        reseam: std::env::var("ES3D_NO_RESEAM").is_err(),
        own_faces: std::env::var("ES3D_NO_OWN").is_err(),
        ..Default::default()
    };
    match mesh::tessellate_parsed(&text, &f, &o) {
        Ok((m, cov)) => {
            println!("mesh in {:?}: {}", t.elapsed(), cov.report());
            println!(
                "mesh volume {:.4} mm³ (signed; exact only for watertight meshes)",
                m.volume()
            );
            if let Some(out) = args.next() {
                std::fs::write(&out, glb::write_glb(&m)).expect("write glb");
                println!("wrote {out}");
            }
        }
        Err(e) => println!("mesh failed: {e}"),
    }
}
