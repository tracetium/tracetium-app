//! Timing of the direct board mesher (cap triangulation vs walls).
use std::time::Instant;
use tr_3d::assembly::BoardSpec;
use tr_3d::brep;
fn main() {
    for holes in [100usize, 500, 2000, 8000] {
        let n = (holes as f64).sqrt().ceil() as usize;
        let h = (0..holes)
            .map(|i| {
                (
                    5.0 + 190.0 * (i % n) as f64 / n as f64,
                    5.0 + 140.0 * (i / n) as f64 / n as f64,
                    0.3,
                )
            })
            .collect();
        let b = BoardSpec {
            name: "B".into(),
            outline: brep::rounded_rect(0.0, 0.0, 200.0, 150.0, 5.0),
            cutouts: vec![],
            holes: h,
            slots: vec![],
            thickness: 1.6,
            color: None,
        };
        let t = Instant::now();
        let m = tr_3d::view::board_mesh(&b, 0.01);
        println!(
            "{holes} holes: {:.1} ms, {} triangles",
            t.elapsed().as_secs_f64() * 1e3,
            m.triangles()
        );
    }
}
