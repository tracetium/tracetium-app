//! `cargo run --release --example mask_time` – split timing of the solder mask on the layer art budget board.
fn main() {
    let b = tr_3d::synth::artwork_board_large(20_000, 5_000, 3_000, 2_000, 5_000);
    let spec = tr_3d::from_model::board_spec(&b, &Default::default()).0;
    let o = tr_3d::layers::LayerArtOptions {
        mask: Some(Default::default()),
        ..Default::default()
    };
    for _ in 0..1 {
        let t = std::time::Instant::now();
        let (sh, _) = tr_3d::layers::layer_shapes_on(&b, &spec.loops(), 1.6, &o);
        let t1 = t.elapsed();
        for l in &sh {
            let t2 = std::time::Instant::now();
            let m = l.mesh(o.tol);
            let pts: usize = l
                .items
                .iter()
                .flat_map(|i| i.0.iter())
                .map(|p| p.len())
                .sum();
            println!(
                "  {:28} {:6} items {:8} pts {:8} tris {:?}",
                l.name,
                l.items.len(),
                pts,
                m.triangles(),
                t2.elapsed()
            );
        }
        println!("shapes {:?}, total {:?}", t1, t.elapsed());
    }
}
