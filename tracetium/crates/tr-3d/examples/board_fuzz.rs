//! Degenerate board specs: `cargo run --release --example board_fuzz -- <cases>`.
use std::collections::BTreeMap;
use tr_3d::assembly::{export_assembly, BoardSpec};
use tr_3d::brep::{self, Seg};
use tr_3d::check::{check_solids, check_syntax};
use tr_3d::fuzz::Rng;
fn f(rng: &mut Rng) -> f64 {
    match rng.below(12) {
        0 => 0.0,
        1 => f64::NAN,
        2 => 1e300,
        3 => -5.0,
        _ => (rng.below(4000) as f64) / 100.0,
    }
}
fn main() {
    let n: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(500);
    let mut stats: BTreeMap<String, usize> = BTreeMap::new();
    for s in 0..n {
        let mut rng = Rng::new(s);
        let mut outline: Vec<Seg> = match rng.below(4) {
            0 => brep::rounded_rect(0.0, 0.0, 40.0, 30.0, 2.0),
            1 => brep::polygon(
                &(0..3 + rng.below(6))
                    .map(|_| [f(&mut rng), f(&mut rng)])
                    .collect::<Vec<_>>(),
            ),
            2 => brep::circle([20.0, 15.0], f(&mut rng)),
            _ => vec![
                Seg::Line { start: [0.0, 0.0] },
                Seg::Line { start: [0.0, 0.0] },
                Seg::Line { start: [10.0, 0.0] },
                Seg::Line {
                    start: [10.0, 10.0],
                },
            ],
        };
        if rng.below(5) == 0 {
            outline.reverse();
        }
        let holes: Vec<(f64, f64, f64)> = (0..rng.below(5))
            .map(|_| (f(&mut rng), f(&mut rng), f(&mut rng) / 4.0))
            .collect();
        let slots: Vec<_> = (0..rng.below(3))
            .map(|_| {
                (
                    f(&mut rng),
                    f(&mut rng),
                    f(&mut rng),
                    f(&mut rng),
                    f(&mut rng) / 8.0,
                )
            })
            .collect();
        let cutouts: Vec<_> = (0..rng.below(3))
            .map(|_| {
                brep::rounded_rect(
                    f(&mut rng),
                    f(&mut rng),
                    f(&mut rng),
                    f(&mut rng),
                    f(&mut rng) / 10.0,
                )
            })
            .collect();
        let thickness = if rng.below(6) == 0 { f(&mut rng) } else { 1.6 };
        let b = BoardSpec {
            name: "B".into(),
            outline,
            cutouts,
            holes,
            slots,
            thickness,
            color: None,
        };
        let r = std::panic::catch_unwind(|| {
            export_assembly(&b, &BTreeMap::new(), &[], "b.step", "2026-10-31T00:00:00")
        });
        let key = match r {
            Err(_) => format!("PANIC seed {s}"),
            Ok(Err(e)) => format!("err {}", e.to_string().chars().take(60).collect::<String>()),
            Ok(Ok((t, _))) => {
                let sy = check_syntax(&t);
                if !sy.ok() {
                    format!(
                        "BADSYNTAX {:?}",
                        sy.errors
                            .first()
                            .map(|e| e.chars().take(50).collect::<String>())
                    )
                } else {
                    let f = tr_3d::p21::parse(&t).unwrap();
                    let bad = check_solids(&f).iter().any(|c| !c.errors.is_empty());
                    if bad {
                        format!(
                            "INVALID-SOLID {:?}",
                            check_solids(&f)
                                .iter()
                                .flat_map(|c| c.errors.clone())
                                .next()
                                .map(|e| e.chars().take(40).collect::<String>())
                        )
                    } else {
                        "ok".into()
                    }
                }
            }
        };
        if key.starts_with("PANIC") || key.starts_with("BADSYNTAX") || key.starts_with("INVALID") {
            println!("seed {s}: {key}");
        }
        *stats
            .entry(key.split(" seed").next().unwrap().to_string())
            .or_default() += 1;
    }
    for (k, v) in stats {
        println!("{v:6} {k}");
    }
}
