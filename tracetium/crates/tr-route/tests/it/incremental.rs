//! Incremental world update from the tr-model edit journal (`model::update`) vs a full
//! re-import, and the search raster kept across editor frames (`Router::with_search_cache`).

use crate::perf;
use std::time::Instant;

use tr_model::shape::{Contour, Shape as MShape};
use tr_model::{
    BoardBuilder, Change, KeepoutGeom, KeepoutRestrict, Layer, LayerSet, ObjKind, Rect, RegionKind,
};
use tr_route::gen::{dense_two_layer_board, DenseBoardSpec, Rng, MM};
use tr_route::geom::Pt;
use tr_route::item::net_of;
use tr_route::model::{import, update, BoardRules};
use tr_route::router::{RouteMode, RouteSettings, Router};
use tr_route::world::World;

/// Item content independent of the ids of objects without an id of their own.
fn canon(w: &World) -> Vec<String> {
    let mut v: Vec<String> = w
        .iter()
        .map(|it| {
            let o = w.origin(it.id);
            // tracks / vias keep their model id: compare it too
            let own = o.filter(|o| o.0 == it.id).map(|o| o.0);
            format!(
                "{:?}|{:?}|{:?}|{}|{:?}|{:?}",
                o,
                own,
                it.net,
                it.locked,
                it.shape,
                w.via_hole(it.id)
            )
        })
        .collect();
    v.sort();
    v
}

fn base_board(seed: u64) -> tr_model::Board {
    let spec = DenseBoardSpec {
        size: 30 * MM,
        pitch: MM,
        fill_percent: 40,
        vias: 40,
        pads: 40,
        seed,
        ..DenseBoardSpec::default()
    };
    dense_two_layer_board(&spec)
}

fn rand_pt(rng: &mut Rng) -> Pt {
    Pt::new(rng.range(1, 29) * MM, rng.range(1, 29) * MM)
}

/// One random edit; returns false for an edit only a full import handles.
fn random_edit(b: &mut BoardBuilder, rng: &mut Rng) {
    let net = {
        let nets: Vec<_> = b.board().nets().iter().map(|n| n.id).collect();
        if nets.is_empty() || rng.range(0, 4) == 0 {
            None
        } else {
            Some(nets[rng.range(0, nets.len() as i64) as usize])
        }
    };
    let layer = Layer::Copper(rng.range(0, 2) as u8);
    let nth = |n: usize, rng: &mut Rng| {
        if n == 0 {
            None
        } else {
            Some(rng.range(0, n as i64) as usize)
        }
    };
    match rng.range(0, 14) {
        0 | 1 => {
            let a = rand_pt(rng);
            let e = a + Pt::new(rng.range(-3, 4) * MM, rng.range(-3, 4) * MM);
            if a != e {
                b.add_track(layer, a, e, MM / 5, net);
            }
        }
        2 => {
            let ids: Vec<_> = b.board().tracks().iter().map(|t| t.id).collect();
            if let Some(k) = nth(ids.len(), rng) {
                b.remove(ids[k]);
            }
        }
        3 => {
            let ids: Vec<_> = b.board().tracks().iter().map(|t| t.id).collect();
            if let Some(k) = nth(ids.len(), rng) {
                let d = Pt::new(rng.range(-2, 3) * MM / 2, rng.range(-2, 3) * MM / 2);
                if let Some(t) = b.track_mut(ids[k]) {
                    t.start = t.start + d;
                    t.end = t.end + d;
                }
            }
        }
        4 => {
            b.add_via(rand_pt(rng), MM * 3 / 5, MM / 3, net);
        }
        5 => {
            let ids: Vec<_> = b.board().vias().iter().map(|v| v.id).collect();
            if let Some(k) = nth(ids.len(), rng) {
                if rng.range(0, 2) == 0 {
                    b.remove(ids[k]);
                } else if let Some(v) = b.via_mut(ids[k]) {
                    v.position = v.position + Pt::new(MM / 4, 0);
                    v.hole += 1000;
                }
            }
        }
        6 => {
            b.add_arc(
                layer,
                rand_pt(rng),
                rng.range(1, 4) * MM,
                rng.range(0, 360) as f64,
                rng.range(0, 360) as f64,
                MM / 5,
                net,
            );
        }
        7 => {
            let ids: Vec<_> = b.board().arcs().iter().map(|a| a.id).collect();
            if let Some(k) = nth(ids.len(), rng) {
                if rng.range(0, 2) == 0 {
                    b.remove(ids[k]);
                } else if let Some(a) = b.arc_mut(ids[k]) {
                    a.radius += MM / 2;
                }
            }
        }
        8 => {
            let ids: Vec<_> = b.board().pads().iter().map(|p| p.id).collect();
            if let Some(k) = nth(ids.len(), rng) {
                if let Some(p) = b.pad_mut(ids[k]) {
                    p.position = p.position + Pt::new(MM / 3, -MM / 3);
                    p.rotation += 30.0;
                }
            }
        }
        9 => {
            let a = rand_pt(rng);
            b.add_fill(layer, a, a + Pt::new(MM, MM * 2), 15.0, net);
        }
        10 => {
            let a = rand_pt(rng);
            b.add_region(
                layer,
                MShape::new(Contour::rect(Rect::new(a, a + Pt::new(2 * MM, MM)))),
                RegionKind::Copper,
                net,
            );
        }
        11 => {
            let a = rand_pt(rng);
            b.add_keepout(
                LayerSet::One(layer),
                KeepoutGeom::Track {
                    start: a,
                    end: a + Pt::new(MM * 2, 0),
                    width: MM / 4,
                },
                KeepoutRestrict::default(),
            );
        }
        12 => {
            // remove a random fill / region / keep-out
            let mut ids: Vec<tr_model::ObjectId> =
                b.board().fills().iter().map(|f| f.id.into()).collect();
            ids.extend(
                b.board()
                    .regions()
                    .iter()
                    .map(|r| tr_model::ObjectId::from(r.id)),
            );
            ids.extend(
                b.board()
                    .keepouts()
                    .iter()
                    .map(|k| tr_model::ObjectId::from(k.id)),
            );
            if let Some(k) = nth(ids.len(), rng) {
                b.remove(ids[k]);
            }
        }
        _ => {
            // copper-free edits: a net and a rule
            let name = format!("N{}", rng.range(0, 1000));
            b.net(&name);
        }
    }
}

#[test]
fn incremental_update_matches_full_import() {
    let seeds: u64 = std::env::var("TR_ROUTE_FUZZ_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(20);
    let mut steps = 0;
    for seed in 0..seeds {
        let mut board = base_board(100 + seed);
        let mut world = import(&board);
        let mut rng = Rng::new(seed);
        for step in 0..30 {
            let mut b = BoardBuilder::from_board(board);
            for _ in 0..rng.range(1, 6) {
                random_edit(&mut b, &mut rng);
            }
            let changes = b.take_changes();
            board = b.build();
            assert!(
                update(&mut world, &board, &changes),
                "seed {seed} step {step}: update refused {changes:?}"
            );
            assert_eq!(
                canon(&world),
                canon(&import(&board)),
                "seed {seed} step {step}: {changes:?}"
            );
            steps += 1;
        }
    }
    println!("incremental update: {steps} edit batches equal to a full import");
}

#[test]
fn incremental_update_refuses_what_it_cannot_do() {
    let board = base_board(3);
    let mut world = import(&board);
    let cid = tr_model::ObjectId(5);
    for k in [
        ObjKind::Component,
        ObjKind::Polygon,
        ObjKind::Cutout,
        ObjKind::Outline,
    ] {
        assert!(!update(&mut world, &board, &[Change::Modified(cid, k)]));
    }
    // a different copper layer count
    let four = BoardBuilder::new(4, MM).build();
    let mut w = import(&board);
    assert!(!update(&mut w, &four, &[]));
    // copper-free changes are accepted and change nothing
    let mut w = import(&board);
    let before = canon(&w);
    assert!(update(
        &mut w,
        &board,
        &[
            Change::Modified(cid, ObjKind::Rule),
            Change::Added(cid, ObjKind::Net)
        ]
    ));
    assert_eq!(canon(&w), before);
}

/// A 15 k item board: one routed commit applied incrementally must be far cheaper than the
/// full re-import (the editor re-imported after every click: ≈ 10 ms).
#[test]
fn timing_incremental_update_is_cheap_on_a_big_board() {
    let spec = DenseBoardSpec {
        size: 100 * MM,
        pitch: MM,
        fill_percent: 60,
        vias: 600,
        pads: 600,
        seed: 11,
        ..DenseBoardSpec::default()
    };
    // plus a hatched pour stripe as ≈ 13 k short tracks (like tests/frame.rs)
    let mut hb = BoardBuilder::from_board(dense_two_layer_board(&spec));
    let gnd = hb.net("GND");
    for layer in 0..2u8 {
        for row in 0..80 {
            let y = 80 * MM + row * MM / 4;
            for col in 0..80 {
                let x = col * MM * 5 / 4;
                hb.add_track(
                    Layer::Copper(layer),
                    Pt::new(x, y),
                    Pt::new(x + MM * 5 / 4, y),
                    MM / 8,
                    Some(gnd),
                );
            }
        }
    }
    let mut board = hb.build();
    let mut world = import(&board);
    let mut rng = Rng::new(4);
    let (mut inc, mut full) = (Vec::new(), Vec::new());
    for _ in 0..40 {
        let mut b = BoardBuilder::from_board(board);
        // a router-like commit: a few tracks and a via added, two tracks removed
        let a = Pt::new(rng.range(5, 95) * MM, rng.range(5, 95) * MM);
        for k in 0..4 {
            b.add_track(
                Layer::Copper(0),
                a + Pt::new(k * MM, 0),
                a + Pt::new((k + 1) * MM, 0),
                MM / 5,
                None,
            );
        }
        b.add_via(a, MM / 2, MM / 4, None);
        let ids: Vec<_> = b.board().tracks().iter().map(|t| t.id).collect();
        for _ in 0..2 {
            b.remove(ids[rng.range(0, ids.len() as i64) as usize]);
        }
        let ch = b.take_changes();
        board = b.build();
        let t = Instant::now();
        assert!(update(&mut world, &board, &ch));
        inc.push(t.elapsed().as_secs_f64() * 1e3);
        let t = Instant::now();
        let w2 = import(&board);
        full.push(t.elapsed().as_secs_f64() * 1e3);
        assert_eq!(world.len(), w2.len());
    }
    inc.sort_by(|a, b| a.partial_cmp(b).unwrap());
    full.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let (i95, f50) = (inc[inc.len() * 95 / 100], full[full.len() / 2]);
    println!(
        "incremental update {} items: p95 {i95:.3} ms, full import p50 {f50:.2} ms",
        world.len()
    );
    assert_eq!(canon(&world), canon(&import(&board)));
    if !cfg!(debug_assertions) {
        assert!(
            i95 < perf::slacked(2.0),
            "incremental update p95 {i95:.3} ms"
        );
    }
}

/// Frames that carry the search raster over give exactly the cold frames' previews, and the
/// raster is dropped when the world or the rules tag changes.
#[test]
fn search_cache_across_frames_is_exact() {
    let spec = DenseBoardSpec {
        size: 60 * MM,
        pitch: MM,
        fill_percent: 70,
        vias: 200,
        pads: 200,
        seed: 21,
        ..DenseBoardSpec::default()
    };
    let board = dense_two_layer_board(&spec);
    let world = import(&board);
    let rules = BoardRules::with_overrides(&board, &world);
    let mut rng = Rng::new(8);
    let mut cache = tr_route::search::SearchCache::default();
    let (mut cold_t, mut warm_t, mut cold_later) = (Vec::new(), Vec::new(), Vec::new());
    let mut frames = 0;
    for _ in 0..40 {
        let s = Pt::new(
            rng.range(5, 55) * MM + MM / 2,
            rng.range(5, 55) * MM + MM / 2,
        );
        let layer = rng.range(0, 2) as u8;
        for k in 0..8 {
            let c = Pt::new(
                s.x + rng.range(-12 * MM, 12 * MM) * (k + 1) / 8,
                s.y + rng.range(-12 * MM, 12 * MM) * (k + 1) / 8,
            );
            let settings = RouteSettings::from_rules(&board, None, layer, RouteMode::Walkaround);
            let t = Instant::now();
            let mut cold = Router::new(&world, &rules, settings.clone());
            if cold.start(s, layer, net_of(None)).is_err() {
                break;
            }
            let pc = cold.update(c);
            cold_t.push(t.elapsed().as_secs_f64() * 1e3);
            let t = Instant::now();
            let mut warm = Router::new(&world, &rules, settings).with_search_cache(cache, 7);
            warm.start(s, layer, net_of(None)).unwrap();
            let pw = warm.update(c);
            cache = warm.take_search_cache();
            if k > 0 {
                // later frames of a stroke (the first one is cold either way)
                warm_t.push(t.elapsed().as_secs_f64() * 1e3);
                cold_later.push(*cold_t.last().unwrap());
            }
            assert_eq!(pc, pw, "frame {frames}: cached preview differs");
            // run 80: the cursor rests – the next frame's router answers its searches from the
            // cache's result memo, with the same preview
            let mut rest = Router::new(
                &world,
                &rules,
                RouteSettings::from_rules(&board, None, layer, RouteMode::Walkaround),
            )
            .with_search_cache(cache, 7);
            rest.start(s, layer, net_of(None)).unwrap();
            assert_eq!(
                rest.update(c),
                pw,
                "frame {frames}: resting-cursor preview differs"
            );
            cache = rest.take_search_cache();
            frames += 1;
        }
    }
    assert!(
        cache.memo_hits > 0,
        "a resting cursor never reused a search result"
    );
    eprintln!("search memo hits: {}", cache.memo_hits);
    let (hits, misses) = cache.stats();
    assert!(hits > 0, "the raster was never reused");
    // another world content or rules tag drops it
    let mut w2 = world.clone();
    w2.insert(tr_route::item::Item {
        id: 0,
        net: net_of(None),
        shape: tr_route::item::Shape::Via {
            p: Pt::new(MM, MM),
            diameter: MM / 2,
            layers: (0, 1),
        },
        locked: false,
    });
    let settings = RouteSettings::from_rules(&board, None, 0, RouteMode::Walkaround);
    let mut r = Router::new(&w2, &rules, settings.clone()).with_search_cache(cache, 7);
    assert_eq!(
        r.search_cache_stats(),
        (hits, misses),
        "stats survive the reset"
    );
    let c2 = r.take_search_cache();
    assert!(!c2.has_raster(), "a changed world kept the raster");
    let mut r = Router::new(&world, &rules, settings).with_search_cache(c2, 8);
    assert!(!r.take_search_cache().has_raster());
    let q = |mut v: Vec<f64>| {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        (v[v.len() * 95 / 100], *v.last().unwrap())
    };
    let ((a95, amax), (c95, cmax), (w95, wmax)) = (q(cold_t), q(cold_later), q(warm_t));
    println!(
        "search cache across frames: {frames} frames, tiles hit {hits} / rasterised {misses}; \
         all cold p95 {a95:.2} max {amax:.2} ms; later frames of a stroke: cold p95 {c95:.2} \
         max {cmax:.2} ms, warm p95 {w95:.2} max {wmax:.2} ms"
    );
}
