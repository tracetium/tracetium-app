//! Exploratory mutation run: `cargo run --release --example fuzz_run -- <seeds> [model-filter] [first-seed] [stacked]`
//! (`ES3D_FUZZ_V2=1`: mutation set `ALL_V2`, corpus `corpus_v2`).
//! Prints panics (with location), defects and hung cases (> 10 s); failing
//! inputs are written to the scratch directory given by `ES3D_FUZZ_OUT` (with `ES3D_FUZZ_SLOW=<ms>` also
//! the cases slower than that).
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tr_3d::fuzz::{corpus, corpus_v2, mutate, pipeline, Rng, ALL, ALL_V2};
use tr_3d::mesh::MeshOptions;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let seeds: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(20);
    let first: u64 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(0);
    // number of extra random mutations stacked on top of the named one
    let stack: usize = args.get(4).and_then(|s| s.parse().ok()).unwrap_or(0);
    let filter = args.get(2).cloned().unwrap_or_default();
    let out = std::env::var("ES3D_FUZZ_OUT").ok();
    let last_panic: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
    let lp = last_panic.clone();
    std::panic::set_hook(Box::new(move |info| {
        let loc = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        let msg = info
            .payload()
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| info.payload().downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_default();
        *lp.lock().unwrap() = format!("{loc}: {msg}");
    }));
    let opts = MeshOptions {
        deadline: Some(Duration::from_secs(1)),
        own_budget: Some(Duration::from_secs(1)),
        ..MeshOptions::default()
    };
    let (mut n, mut bad) = (0, 0);
    let mut worst = (Duration::ZERO, String::new());
    let v2 = std::env::var("ES3D_FUZZ_V2").is_ok();
    for (name, text) in if v2 { corpus_v2() } else { corpus() } {
        if !name.contains(&filter) {
            continue;
        }
        // ES3D_FUZZ_V2=1: the mutation set with the run-13 additions (other seeding)
        let kinds: &[tr_3d::fuzz::Mutation] = if std::env::var("ES3D_FUZZ_V2").is_ok() {
            &ALL_V2
        } else {
            &ALL
        };
        for (k, m) in kinds.iter().enumerate() {
            for s in first..first + seeds {
                let mut rng = Rng::new(s * 1000 + k as u64 * 7 + name.len() as u64);
                let mut t = mutate(&text, *m, &mut rng);
                for _ in 0..stack {
                    let extra = kinds[rng.below(kinds.len())];
                    if extra != tr_3d::fuzz::Mutation::Truncate {
                        t = mutate(&t, extra, &mut rng);
                    }
                }
                n += 1;
                let (tx, rx) = mpsc::channel();
                let tt = t.clone();
                let t0 = Instant::now();
                std::thread::spawn(move || {
                    let _ = tx.send(std::panic::catch_unwind(|| pipeline(&tt, &opts)));
                });
                let tag = format!("{name} {m:?} seed {s}");
                if std::env::var("ES3D_FUZZ_TRACE").is_ok() {
                    let rss = std::fs::read_to_string("/proc/self/statm")
                        .ok()
                        .and_then(|s| {
                            s.split_whitespace()
                                .nth(1)
                                .and_then(|x| x.parse::<u64>().ok())
                        })
                        .unwrap_or(0)
                        * 4096
                        / (1 << 20);
                    eprintln!(
                        "START {tag} rss {rss} MB abandoned {}",
                        tr_3d::mesh::abandoned_truck_jobs()
                    );
                }
                let failed = match rx.recv_timeout(Duration::from_secs(10)) {
                    Ok(Ok(Ok(_))) => false,
                    Ok(Ok(Err(e))) => {
                        println!("DEFECT {tag}: {e}");
                        true
                    }
                    Ok(Err(_)) => {
                        println!("PANIC {tag}: {}", last_panic.lock().unwrap());
                        true
                    }
                    Err(_) => {
                        println!("HANG {tag} (> 10 s)");
                        true
                    }
                };
                if failed {
                    bad += 1;
                    if let Some(dir) = &out {
                        let _ = std::fs::write(format!("{dir}/fuzz_{name}_{m:?}_{s}.step"), &t);
                    }
                }
                let dt = t0.elapsed();
                // ES3D_FUZZ_SLOW=<ms>: also keep cases slower than that
                if let (Some(dir), Some(ms)) = (
                    &out,
                    std::env::var("ES3D_FUZZ_SLOW")
                        .ok()
                        .and_then(|v| v.parse::<u64>().ok()),
                ) {
                    if !failed && dt > Duration::from_millis(ms) {
                        println!("SLOW {tag}: {dt:?}");
                        let _ = std::fs::write(format!("{dir}/slow_{name}_{m:?}_{s}.step"), &t);
                    }
                }
                if dt > worst.0 {
                    worst = (dt, tag);
                }
            }
        }
    }
    println!(
        "cases {n}, defects {bad}, slowest {:?} ({})",
        worst.0, worst.1
    );
}
