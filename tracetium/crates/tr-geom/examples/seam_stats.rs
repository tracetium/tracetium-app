//! Tile seams of the 4 GND pours on the budget board (tile form, 12.5 mm
//! tiles): fill vertices within 1..=`NEAR` nm of a tile line (off the seam by
//! the clip's snapping) and a fingerprint of the fills.
//! `cargo run --release --example seam_stats`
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
    let t = 12_500 * UM;
    let near: i64 = std::env::var("NEAR")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5);
    use std::hash::{Hash, Hasher};
    for p in b.board().polygons() {
        let fill = p.fill.as_ref().unwrap();
        let (mut on, mut off, mut nv) = (0usize, 0usize, 0usize);
        for sh in fill {
            for c in std::iter::once(&sh.outer).chain(sh.holes.iter()) {
                for v in &c.vertices {
                    nv += 1;
                    for q in [v.p.x, v.p.y] {
                        let d = (q - (q as f64 / t as f64).round() as i64 * t).abs();
                        if d == 0 {
                            on += 1;
                        } else if d <= near * tr_geom::shape::NM {
                            off += 1;
                        }
                    }
                }
            }
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        fill.hash(&mut h);
        println!("{:?}: {} shapes, {nv} vertices, {on} coords on a tile line, {off} within {near} nm off it, hash {:016x}", p.layer, fill.len(), h.finish());
    }
}
