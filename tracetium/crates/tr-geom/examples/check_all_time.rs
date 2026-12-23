//! Median `check_all` time over 15 runs on the budget board with 4 GND pours
//! (the `timing_budget_check_all_under_300ms` set-up). `cargo run --release --example check_all_time`
//! (`THERM=1` thermals only, `CLEAR=1` clearance only, `SERIAL=1` one thread, `PER=1` per pour, `PARTS=1` each check alone)
use std::time::Instant;
use tr_geom::check::{check_all, CheckOpts};
use tr_geom::model::{from_model, ModelClearance, PourCache};
use tr_geom::shape::{MM, UM};
use tr_geom::synth::{generate, GenSpec};
use tr_model::*;

fn main() {
    let s = generate(&GenSpec::budget());
    let mut b = BoardBuilder::from_board(s.board);
    b.add_rule(
        "all",
        3,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 150 * UM },
    );
    b.add_rule(
        "gnd",
        2,
        Scope::Net("GND".into()),
        Scope::All,
        RuleKind::Clearance { gap: 200 * UM },
    );
    let hv: Vec<_> = (2..10)
        .map(|k| b.board().net_by_name(&format!("N{k}")).unwrap().id)
        .collect();
    b.add_net_class("HV", hv);
    b.add_rule(
        "hv-top",
        1,
        Scope::NetClass("HV".into()),
        Scope::Layer(Layer::Copper(0)),
        RuleKind::Clearance { gap: 250 * UM },
    );
    b.add_rule(
        "h2h",
        1,
        Scope::All,
        Scope::All,
        RuleKind::HoleToHoleClearance { gap: 250 * UM },
    );
    b.add_rule(
        "ring",
        1,
        Scope::All,
        Scope::All,
        RuleKind::MinAnnularRing { ring: 100 * UM },
    );
    b.add_rule(
        "edge",
        1,
        Scope::All,
        Scope::All,
        RuleKind::BoardOutlineClearance { gap: 300 * UM },
    );
    let full = Contour::rect(Rect::new(
        Point::new(MM / 2, MM / 2),
        Point::new(100 * MM - MM / 2, 100 * MM - MM / 2),
    ));
    for l in 0..4u8 {
        b.add_polygon(
            "GND",
            Layer::Copper(l),
            full.clone(),
            Some(s.gnd),
            PourSettings::default(),
        );
    }
    let _ = b.take_changes();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(12_500 * UM);
    if std::env::var("NOPOUR").is_err() {
        cache.pour_all(&mut g, &mut b, &rule);
    }
    let serial = std::env::var("SERIAL").is_ok();
    let opts = if std::env::var("THERM").is_ok() {
        CheckOpts {
            thermals: true,
            ..CheckOpts::none()
        }
    } else if std::env::var("CLEAR").is_ok() {
        CheckOpts {
            clearance: true,
            parallel: !serial,
            ..CheckOpts::none()
        }
    } else {
        CheckOpts {
            parallel: !serial,
            ..CheckOpts::default()
        }
    };
    if std::env::var("PER").is_ok() {
        for p in b.board().polygons() {
            let mut best = f64::INFINITY;
            let mut n = 0;
            for _ in 0..5 {
                let t0 = Instant::now();
                n = cache.thermal_report(&g, p.id).len();
                best = best.min(t0.elapsed().as_secs_f64() * 1e3);
            }
            println!(
                "pour {:?}: thermal_report {best:.1} ms ({n} reliefs)",
                p.layer
            );
        }
        return;
    }
    if std::env::var("PARTS").is_ok() {
        // each check alone, one thread, median of 7
        let none = CheckOpts {
            parallel: false,
            ..CheckOpts::none()
        };
        let parts: [(&str, CheckOpts); 9] = [
            (
                "clearance",
                CheckOpts {
                    clearance: true,
                    ..none
                },
            ),
            (
                "board_edge",
                CheckOpts {
                    board_edge: true,
                    ..none
                },
            ),
            (
                "hole_to_hole",
                CheckOpts {
                    hole_to_hole: true,
                    ..none
                },
            ),
            (
                "annular_ring",
                CheckOpts {
                    annular_ring: true,
                    ..none
                },
            ),
            (
                "shorts",
                CheckOpts {
                    shorts: true,
                    ..none
                },
            ),
            (
                "opens",
                CheckOpts {
                    opens: true,
                    ..none
                },
            ),
            (
                "thermals",
                CheckOpts {
                    thermals: true,
                    ..none
                },
            ),
            (
                "widths",
                CheckOpts {
                    widths: true,
                    ..none
                },
            ),
            (
                "necks",
                CheckOpts {
                    necks: true,
                    ..none
                },
            ),
        ];
        for (name, o) in parts {
            let mut t: Vec<f64> = (0..7)
                .map(|_| {
                    let t0 = Instant::now();
                    std::hint::black_box(check_all(&g, b.board(), Some(&cache), &o));
                    t0.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            t.sort_by(|a, b| a.partial_cmp(b).unwrap());
            println!("{name:>13}: {:.1} ms", t[3]);
        }
        return;
    }
    if std::env::var("HASH").is_ok() {
        // fingerprint of the full report (compare two builds)
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let f = check_all(&g, b.board(), Some(&cache), &opts);
        format!("{f:?}").hash(&mut h);
        println!("{} findings, hash {:016x}", f.len(), h.finish());
        return;
    }
    let mut t = Vec::new();
    let mut n = 0;
    for _ in 0..std::env::var("N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(15)
    {
        let t0 = Instant::now();
        n = check_all(&g, b.board(), Some(&cache), &opts).len();
        t.push(t0.elapsed().as_secs_f64() * 1e3);
    }
    t.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "check_all: median {:.1} ms, min {:.1}, max {:.1} ({n} findings)",
        t[t.len() / 2],
        t[0],
        t[t.len() - 1]
    );
}
