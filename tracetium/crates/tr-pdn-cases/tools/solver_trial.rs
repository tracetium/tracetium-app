//! Runs the DC solver of `tr-pdn` against the reference cases and prints every value. It is no test of this crate yet,
//! because the solver is not on `main`: on a branch with `tr_pdn::solve_dc` copy it to `tests/solver_trial.rs`, then
//!
//! `cargo test --release -p tr-pdn-cases --test solver_trial -- --nocapture`
//!
//! Environment: `ONLY` = part of a case id, `MAXE` / `MINE` = largest / smallest mesh edge in metres.

use std::time::Instant;

use tr_pdn::{solve_dc, MeshSettings};
use tr_pdn_cases::{all, compare_dc, compare_error, Expected, Model};

fn edge(name: &str, default: f64) -> f64 {
    let set = std::env::var(name).ok();
    set.map_or(default, |v| v.parse().expect("a mesh edge in metres"))
}

#[test]
fn the_dc_solver_passes_the_reference_cases() {
    let mesh = MeshSettings {
        max_edge_m: edge("MAXE", 2.5e-4),
        min_edge_m: edge("MINE", 2e-5),
    };
    let only = std::env::var("ONLY").unwrap_or_default();
    let mut failed = Vec::new();
    for mut case in all().expect("every case file parses") {
        let Model::Dc(model) = case.model.clone() else {
            continue;
        };
        if !case.id.contains(&only) {
            continue;
        }
        let start = Instant::now();
        let answer = solve_dc(&model.problem(mesh));
        let ms = start.elapsed().as_millis();
        let bad = match &answer {
            Ok(result) => compare_dc(&case, result),
            Err(error) => compare_error(&case, error).into_iter().collect(),
        };
        let state = if bad.is_empty() { "PASS" } else { "FAIL" };
        println!("{state} {} ({ms} ms)", case.id);
        for d in &bad {
            println!("     {}: {}", d.what, d.detail);
        }
        if !bad.is_empty() {
            failed.push(case.id.clone());
        }
        // a negative tolerance makes the comparison list every value with its deviation
        for e in &mut case.expected {
            if let Expected::Real(v) = e {
                (v.rel_tol, v.abs_tol) = (-1.0, -1.0);
            }
        }
        if let Ok(result) = &answer {
            for d in compare_dc(&case, result) {
                let values = d.detail.split(" ±").next().unwrap_or_default();
                println!("       {}: {values}", d.what);
            }
        }
    }
    assert!(failed.is_empty(), "failed: {failed:?}");
}
