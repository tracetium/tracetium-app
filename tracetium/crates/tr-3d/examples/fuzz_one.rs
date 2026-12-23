//! `cargo run --release --example fuzz_one -- file.step`: stage timings of one (mutated) file.
use std::time::{Duration, Instant};
use tr_3d::check::{check_solids, check_syntax};
use tr_3d::mesh::{tessellate_parsed, MeshOptions};
use tr_3d::{p21, scene};
fn main() {
    let path = std::env::args().nth(1).unwrap();
    let text = std::fs::read_to_string(path).unwrap();
    let t = Instant::now();
    let _ = check_syntax(&text);
    eprintln!("syntax {:?}", t.elapsed());
    let f = p21::parse(&text).unwrap();
    eprintln!("parse {:?}", t.elapsed());
    let _ = check_solids(&f);
    eprintln!("solids {:?}", t.elapsed());
    let b = scene::bodies(&f);
    eprintln!("bodies {} {:?}", b.len(), t.elapsed());
    let ms = |k: &str, d: u64| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(d)
    };
    // ES3D_DEADLINE_MS / ES3D_BUDGET_MS (defaults 2000 / 4000)
    let o = MeshOptions {
        deadline: Some(Duration::from_millis(ms("ES3D_DEADLINE_MS", 2000))),
        own_budget: Some(Duration::from_millis(ms("ES3D_BUDGET_MS", 4000))),
        ..MeshOptions::default()
    };
    let r = tessellate_parsed(&text, &f, &o);
    eprintln!(
        "mesh {:?}\n{:?}",
        r.as_ref().map(|x| x.1.report()),
        t.elapsed()
    );
    let t = Instant::now();
    let r = tr_3d::fuzz::pipeline(&text, &o);
    eprintln!("pipeline {:?} {:?}", r, t.elapsed());
}
