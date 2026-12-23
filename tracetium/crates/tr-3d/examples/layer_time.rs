//! `cargo run --release --example layer_time` – split timing of the layer art budget board.
fn main() {
    let b = tr_3d::synth::artwork_board_large(20_000, 5_000, 3_000, 2_000, 5_000);
    let o = tr_3d::layers::LayerArtOptions::default();
    for _ in 0..3 {
        let t = std::time::Instant::now();
        let (sh, _) = tr_3d::layers::layer_shapes(&b, 1.6, &o);
        let t1 = t.elapsed();
        let tris: usize = sh.iter().map(|l| l.mesh(o.tol).triangles()).sum();
        println!("shapes {:?}, total {:?}, {tris} triangles", t1, t.elapsed());
    }
}
