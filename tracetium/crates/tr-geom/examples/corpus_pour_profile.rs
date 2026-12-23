//! Where `timing_budget_model_repour_corpus_settings`'s `PourCache::pour_all` spends
//! its time (run 76): budget board with the budget rules (incl. HV class), GND
//! pour on top + inner layer, necks 5 mil, islands < 2.5 mil², dead copper
//! removed, pour over same net on / off. Per stage: CPU time summed over the
//! pour threads; `reps` repetitions, wall minimum reported.
//! `cargo run --release --features prof --example corpus_pour_profile [reps]`
#[cfg(feature = "prof")]
fn main() {
    use std::time::Instant;
    use tr_geom::model::{from_model, ModelClearance, PourCache};
    use tr_geom::prof;
    use tr_geom::shape::*;
    use tr_geom::synth::{generate, GenSpec};
    use tr_model::{BoardBuilder, Contour, Layer, Point, PourSettings, Rect, RuleKind, Scope};
    let reps: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(3);
    let mil = 254 * UM / 10;
    for pour_over in [true, false] {
        let mut best = f64::MAX;
        let mut acc: Vec<(&str, u64, u64)> = Vec::new();
        let mut fingerprint = 0u64;
        for _ in 0..reps {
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
            let full = Contour::rect(Rect::new(
                Point::new(MM / 2, MM / 2),
                Point::new(100 * MM - MM / 2, 100 * MM - MM / 2),
            ));
            let st = PourSettings {
                pour_over_same_net: pour_over,
                remove_dead_copper: true,
                min_neck: 5 * mil,
                min_island_area: 2.5 * (mil as f64) * (mil as f64),
                ..PourSettings::default()
            };
            for l in [0u8, 1] {
                b.add_polygon("GND", Layer::Copper(l), full.clone(), Some(s.gnd), st);
            }
            let rule = ModelClearance::new(b.board());
            let mut g = from_model(b.board());
            let mut cache = PourCache::new(PourCache::RECOMMENDED_TILE);
            let _ = prof::take();
            let t0 = Instant::now();
            cache.pour_all(&mut g, &mut b, &rule);
            best = best.min(t0.elapsed().as_secs_f64() * 1e3);
            // output fingerprint: a speed-up must not change the copper
            use std::hash::{Hash, Hasher};
            let mut hs = std::collections::hash_map::DefaultHasher::new();
            for p in b.board().polygons().iter() {
                format!("{:?}", p.fill).hash(&mut hs);
            }
            fingerprint = hs.finish();
            let p = prof::take();
            if acc.is_empty() {
                acc = p;
            } else {
                for (a, x) in acc.iter_mut().zip(p) {
                    a.1 += x.1;
                    a.2 += x.2;
                }
            }
        }
        let total: u64 = acc.iter().take(12).map(|x| x.1).sum();
        println!("pour over {pour_over}: pour_all wall min {best:.1} ms over {reps}, fill fingerprint {fingerprint:016x}");
        for (name, ns, calls) in acc {
            if calls > 0 {
                println!(
                    "  {name:10} {:8.2} ms CPU/rep {:5.1} % ({} calls/rep)",
                    ns as f64 / 1e6 / reps as f64,
                    100.0 * ns as f64 / total.max(1) as f64,
                    calls / reps as u64
                );
            }
        }
    }
}

#[cfg(not(feature = "prof"))]
fn main() {
    eprintln!("build with --features prof");
}
