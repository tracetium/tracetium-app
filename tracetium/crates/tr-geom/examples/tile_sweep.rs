//! Pour tile edge vs live-edit cost after the tile-spliced fill store
//! (DESIGN.md §6s, run 31). Budget board (4 layers, 100 × 100 mm, 2 000 pads,
//! 10 000 tracks, 500 vias) with a GND pour on every layer; per tile edge:
//! `pour_all`, `OnlineCheck::full`, 21 track moves and 21 component flips
//! (`apply` + live update), median / worst.
//! `cargo run --release --example tile_sweep [tile_um ...]`
use std::time::{Duration, Instant};
use tr_geom::check::{CheckOpts, OnlineCheck};
use tr_geom::model::{from_model, ModelClearance, PourCache};
use tr_geom::shape::*;
use tr_geom::synth::{generate, GenSpec, Rng};
use tr_model::{BoardBuilder, Contour, Layer, Point, PourSettings, Rect, RuleKind, Scope};

fn board() -> (BoardBuilder, tr_model::NetId) {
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
    (b, s.gnd)
}

fn stats(mut v: Vec<Duration>) -> (f64, f64) {
    v.sort();
    (
        v[v.len() / 2].as_secs_f64() * 1e3,
        v[v.len() - 1].as_secs_f64() * 1e3,
    )
}

fn main() {
    let tiles: Vec<Coord> = std::env::args()
        .skip(1)
        .filter_map(|a| a.parse().ok())
        .collect();
    let tiles = if tiles.is_empty() {
        vec![12_500, 8_333, 6_250, 5_000, 4_000]
    } else {
        tiles
    };
    for t in tiles {
        let (mut b, _) = board();
        let rule = ModelClearance::new(b.board());
        let mut g = from_model(b.board());
        let mut cache = PourCache::new(t * UM);
        let t0 = Instant::now();
        cache.pour_all(&mut g, &mut b, &rule);
        let t_pour = t0.elapsed().as_secs_f64() * 1e3;
        let _ = b.take_changes();
        let opts = CheckOpts::default();
        let t0 = Instant::now();
        let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
        let t_full = t0.elapsed().as_secs_f64() * 1e3;
        let tracks: Vec<_> = b.board().tracks().iter().map(|t| t.id).collect();
        let mut r = Rng::new(4);
        let mut moves = Vec::new();
        for _ in 0..21 {
            let id = tracks[r.range(0, tracks.len() as i64 - 1) as usize];
            let d = Point::new(
                r.range(-300, 300) * UM / 1000 * 1000,
                r.range(-300, 300) * UM / 1000 * 1000,
            );
            let tr = b.track_mut(id).unwrap();
            tr.start = tr.start + d;
            tr.end = tr.end + d;
            let t0 = Instant::now();
            let applied = cache.apply(&mut g, &mut b, &rule);
            oc.update(&g, b.board(), &rule, Some(&cache), &applied);
            moves.push(t0.elapsed());
        }
        let comps: Vec<_> = b.board().components().iter().map(|c| c.id).collect();
        let mut flips = Vec::new();
        for _ in 0..21 {
            let id = comps[r.range(0, comps.len() as i64 - 1) as usize];
            let x = b.board().component(id).unwrap().position.x;
            b.flip_component(id, x);
            let t0 = Instant::now();
            let applied = cache.apply(&mut g, &mut b, &rule);
            oc.update(&g, b.board(), &rule, Some(&cache), &applied);
            flips.push(t0.elapsed());
        }
        let (mm, mw) = stats(moves);
        let (fm, fw) = stats(flips);
        println!(
            "tile {:5.2} mm: pour_all {t_pour:6.1} ms, live full {t_full:6.1} ms, track move median {mm:5.2} worst {mw:5.2} ms, flip median {fm:5.2} worst {fw:5.2} ms",
            t as f64 / 1000.0
        );
    }
}
