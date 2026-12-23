//! Where a tile re-pour spends its time (DESIGN.md §6t, run 32). Budget board
//! (4 layers, 100 × 100 mm, 2 000 pads, 10 000 tracks, 500 vias), GND pour on
//! every layer, `PourCache` at each tile edge; 21 component flips and 21 track
//! moves (`apply` only, no live report). Per stage: CPU time summed over the
//! pour threads (stages inside `pour_tile` run in parallel) per edit and per
//! re-poured tile.
//! `cargo run --release --features prof --example repour_profile [tile_um ...]`
#[cfg(feature = "prof")]
fn main() {
    use std::time::Instant;
    use tr_geom::model::{from_model, ModelClearance, PourCache};
    use tr_geom::prof;
    use tr_geom::shape::*;
    use tr_geom::synth::{generate, GenSpec, Rng};
    use tr_model::{BoardBuilder, Contour, Layer, Point, PourSettings, Rect, RuleKind, Scope};

    let tiles: Vec<Coord> = std::env::args()
        .skip(1)
        .filter_map(|a| a.parse().ok())
        .collect();
    let tiles = if tiles.is_empty() {
        vec![12_500, 6_250]
    } else {
        tiles
    };
    for t in tiles {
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
        let mut cache = PourCache::new(t * UM);
        cache.pour_all(&mut g, &mut b, &rule);
        let _ = b.take_changes();
        let _ = prof::take();
        let tracks: Vec<_> = b.board().tracks().iter().map(|t| t.id).collect();
        let comps: Vec<_> = b.board().components().iter().map(|c| c.id).collect();
        let mut r = Rng::new(4);
        for kind in ["track move", "flip"] {
            let mut wall = 0.0;
            for _ in 0..21 {
                if kind == "flip" {
                    let id = comps[r.range(0, comps.len() as i64 - 1) as usize];
                    let x = b.board().component(id).unwrap().position.x;
                    b.flip_component(id, x);
                } else {
                    let id = tracks[r.range(0, tracks.len() as i64 - 1) as usize];
                    let d = Point::new(r.range(-300, 300) * UM, r.range(-300, 300) * UM);
                    let tr = b.track_mut(id).unwrap();
                    tr.start = tr.start + d;
                    tr.end = tr.end + d;
                }
                let t0 = Instant::now();
                let _ = cache.apply(&mut g, &mut b, &rule);
                wall += t0.elapsed().as_secs_f64() * 1e3;
            }
            let p = prof::take();
            let tiles = p[0].2.max(1) as f64;
            let total: u64 = p.iter().take(11).map(|x| x.1).sum();
            println!(
                "tile {:.2} mm, {kind}: apply wall {:.2} ms/edit, {:.1} tiles/edit, pour_tile CPU {:.2} ms/tile",
                t as f64 / 1000.0,
                wall / 21.0,
                tiles / 21.0,
                total as f64 / 1e6 / tiles
            );
            for (name, ns, calls) in p {
                println!(
                    "  {name:10} {:7.3} ms/edit {:6.3} ms/tile {:5.1} % ({calls} calls)",
                    ns as f64 / 1e6 / 21.0,
                    ns as f64 / 1e6 / tiles,
                    100.0 * ns as f64 / total.max(1) as f64
                );
            }
        }
    }
}

#[cfg(not(feature = "prof"))]
fn main() {
    eprintln!("build with --features prof");
}
