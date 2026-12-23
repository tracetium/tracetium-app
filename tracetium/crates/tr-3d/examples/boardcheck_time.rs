//! Time of `boardcheck::sanitize` on the perf board (2000 drills).
use std::time::Instant;
use tr_3d::assembly::BoardSpec;
use tr_3d::{boardcheck, brep};

fn main() {
    let holes: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(2000);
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
        name: "BIG".into(),
        outline: brep::rounded_rect(0.0, 0.0, 200.0, 150.0, 5.0),
        cutouts: vec![],
        holes: h,
        slots: vec![],
        thickness: 1.6,
        color: None,
    };
    for _ in 0..3 {
        let t = Instant::now();
        let (o, w) = boardcheck::sanitize(&b).unwrap();
        println!(
            "sanitize {holes} drills: {:.1} ms, kept {}, warnings {}",
            t.elapsed().as_secs_f64() * 1e3,
            o.holes.len(),
            w.len()
        );
    }
}
