//! Neck evaluation of 4 GND pours on the budget board treated as stored fills
//! (`check::neck_findings` without a pour cache), at 8 mil.
//! `cargo run --release --example neck_time` (`SERIAL=1` one thread, `N` runs)
use std::time::Instant;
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
    cache.pour_all(&mut g, &mut b, &rule);
    let width = 8 * tr_model::units::UNITS_PER_MIL;
    let par = std::env::var("SERIAL").is_err();
    let n: usize = std::env::var("N")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3);
    if std::env::var("SITES").is_ok() {
        // every site of every polygon (block-wise, as check_all), fingerprinted
        use std::hash::{Hash, Hasher};
        for p in b.board().polygons() {
            let sites = tr_geom::neck::polygon_necks(p, width);
            let mut h = std::collections::hash_map::DefaultHasher::new();
            format!("{sites:?}").hash(&mut h);
            let th: Vec<i64> = sites.iter().map(|s| s.thickness).collect();
            println!(
                "{:?}: {} sites, hash {:016x}, thickness sum {}",
                p.layer,
                sites.len(),
                h.finish(),
                th.iter().sum::<i64>()
            );
            if let Ok(dir) = std::env::var("SITES_OUT") {
                let lines: Vec<String> = sites
                    .iter()
                    .map(|s| {
                        format!(
                            "{} {} {} {} {} {:.0} {} {} {} {}",
                            s.at.x,
                            s.at.y,
                            s.thickness,
                            s.contacts,
                            s.depth,
                            s.area,
                            s.bbox.min.x,
                            s.bbox.min.y,
                            s.bbox.max.x,
                            s.bbox.max.y
                        )
                    })
                    .collect();
                std::fs::write(format!("{dir}/{:?}.txt", p.layer), lines.join("\n")).unwrap();
            }
        }
        return;
    }
    let mut t = Vec::new();
    let mut nf = 0;
    for _ in 0..n {
        let t0 = Instant::now();
        let f = tr_geom::check::neck_findings(b.board(), None, width, par);
        t.push(t0.elapsed().as_secs_f64() * 1e3);
        nf = f.len();
        if std::env::var("HASH").is_ok() {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            format!("{f:?}").hash(&mut h);
            println!("hash {:016x}", h.finish());
        }
    }
    t.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!(
        "stored-fill necks: median {:.1} ms, min {:.1} ({nf} findings)",
        t[t.len() / 2],
        t[0]
    );
}
