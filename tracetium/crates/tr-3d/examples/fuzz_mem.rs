//! `fuzz_mem file.step`: tessellate (deadline 1 s), then keep the process alive 8 s and print its RSS (leaked truck jobs).
use std::time::Duration;
use tr_3d::mesh::{tessellate, MeshOptions};
fn rss() -> u64 {
    std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|s| {
            s.split_whitespace()
                .nth(1)
                .and_then(|x| x.parse::<u64>().ok())
        })
        .unwrap_or(0)
        * 4096
        / (1 << 20)
}
fn main() {
    let text = std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap();
    let o = MeshOptions {
        deadline: Some(Duration::from_secs(1)),
        own_budget: Some(Duration::from_secs(1)),
        ..MeshOptions::default()
    };
    let r = tessellate(&text, &o);
    println!(
        "{:?}",
        r.map(|x| x.1.report().lines().next().unwrap_or("").to_string())
    );
    for _ in 0..4 {
        std::thread::sleep(Duration::from_secs(2));
        println!(
            "rss {} MB, abandoned {}",
            rss(),
            tr_3d::mesh::abandoned_truck_jobs()
        );
    }
}
