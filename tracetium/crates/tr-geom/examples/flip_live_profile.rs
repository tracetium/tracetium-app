//! Where the live report of a component flip spends its time (DESIGN.md §6u,
//! run 33). Budget board as in `tests/budgets.rs::timing_budget_online_check_per_component_flip`
//! (4 layers, 2 000 pads, 10 000 tracks, 500 vias, GND pour on every layer,
//! 12.5 mm tiles, ring + edge rules); 41 flips. Per flip: `apply` (re-pour) and
//! `OnlineCheck::update` wall time, and the update's phases from
//! `OnlineCheck::last_times` (medians and sums over all flips).
//! `cargo run --release --example flip_live_profile [n_flips]`
fn main() {
    use std::time::Instant;
    use tr_geom::check::{CheckOpts, OnlineCheck, UpdateTimes};
    use tr_geom::model::{from_model, ModelClearance, PourCache};
    use tr_geom::shape::*;
    use tr_geom::synth::{generate, GenSpec, Rng};
    use tr_model::{BoardBuilder, Contour, Layer, Point, PourSettings, Rect, RuleKind, Scope};

    let n: usize = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(41);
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
    let mut cache = PourCache::new(PourCache::RECOMMENDED_TILE);
    cache.pour_all(&mut g, &mut b, &rule);
    let _ = b.take_changes();
    let opts = CheckOpts::default();
    let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
    let comps: Vec<_> = b.board().components().iter().map(|c| c.id).collect();
    let mut r = Rng::new(4);
    let (mut apply, mut update, mut phases): (Vec<f64>, Vec<f64>, Vec<UpdateTimes>) =
        (vec![], vec![], vec![]);
    for _ in 0..n {
        let id = comps[r.range(0, comps.len() as i64 - 1) as usize];
        let x = b.board().component(id).unwrap().position.x;
        assert!(b.flip_component(id, x));
        let t = Instant::now();
        let applied = cache.apply(&mut g, &mut b, &rule);
        apply.push(t.elapsed().as_secs_f64() * 1e3);
        let t = Instant::now();
        let _ = oc.update(&g, b.board(), &rule, Some(&cache), &applied);
        update.push(t.elapsed().as_secs_f64() * 1e3);
        phases.push(oc.last_times());
    }
    let med = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let sum = |v: &[f64]| v.iter().sum::<f64>();
    println!("{n} flips, tile {} µm", PourCache::RECOMMENDED_TILE / UM);
    println!(
        "apply   median {:7.2} ms  sum {:8.1} ms",
        med(apply.clone()),
        sum(&apply)
    );
    println!(
        "update  median {:7.2} ms  sum {:8.1} ms",
        med(update.clone()),
        sum(&update)
    );
    let tot_us = sum(&update) * 1e3;
    type F = fn(&UpdateTimes) -> f64;
    let cols: [(&str, F); 10] = [
        ("clearance", |t| t.clearance),
        ("conn", |t| t.conn),
        ("edge", |t| t.edge),
        ("holes", |t| t.holes),
        ("thermals", |t| t.thermals),
        ("widths", |t| t.widths),
        ("necks", |t| t.necks),
        ("plane_necks", |t| t.plane_necks),
        ("merge", |t| t.merge),
        ("rebuild", |t| t.rebuild),
    ];
    let mut known = 0.0;
    for (name, f) in cols {
        let v: Vec<f64> = phases.iter().map(f).collect();
        let s = sum(&v);
        known += s;
        println!(
            "  {name:<11} median {:7.3} ms  sum {:8.2} ms  {:5.1} %",
            med(v.clone()) / 1e3,
            s / 1e3,
            100.0 * s / tot_us
        );
    }
    println!(
        "  {:<11} {:>32.1} %",
        "unattributed",
        100.0 * (tot_us - known) / tot_us
    );
}
