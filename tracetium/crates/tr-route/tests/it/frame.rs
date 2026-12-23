//! The editor's per-frame pattern (tr-ui Interactive Routing, R3): every frame builds
//! `BoardRules::with_overrides` + `RouteSettings::from_rules` + a fresh `Router`, then
//! `start` + `update`. This measures that cold frame on a large synthetic board (100 × 100 mm,
//! pads with clearance overrides, object-kind rules) – the case the editor reported at
//! 6–16 ms per frame on real boards.

use crate::perf;
use std::time::Instant;

use tr_model::{RuleKind, Scope};
use tr_route::gen::{dense_two_layer_board, DenseBoardSpec, Rng, MM};
use tr_route::geom::Pt;
use tr_route::item::net_of;
use tr_route::model::{import, BoardRules};
use tr_route::router::{RouteMode, RouteSettings, Router};

fn big_board() -> tr_model::Board {
    big_board_with(false)
}

/// `kind_tables`: the pads rule and a plain rule carry RefEDA per-kind tables with a 2× gap
/// for every kind ↔ "Hole" pair (as the corpus boards do): the per-kind resolver, drills of
/// every via and plated pad.
fn big_board_with(kind_tables: bool) -> tr_model::Board {
    let spec = DenseBoardSpec {
        size: 100 * MM,
        pitch: MM,
        fill_percent: 60,
        vias: 600,
        pads: 600,
        seed: 11,
        ..DenseBoardSpec::default()
    };
    let mut b = tr_model::BoardBuilder::from_board(dense_two_layer_board(&spec));
    b.add_rule(
        "pads",
        1,
        Scope::Query("IsPad".into()),
        Scope::All,
        RuleKind::Clearance { gap: MM / 8 },
    );
    if kind_tables {
        let kinds = [
            "Arc", "Track", "SMDPad", "THPad", "Via", "Fill", "Poly", "Region",
        ];
        let pairs: Vec<(String, String, tr_model::Coord)> = kinds
            .iter()
            .map(|k| (k.to_string(), "Hole".to_string(), MM / 4))
            .collect();
        b.add_rule(
            "pads",
            1,
            Scope::Query("IsPad".into()),
            Scope::All,
            RuleKind::ClearanceObjects {
                pairs: pairs.clone(),
            },
        );
        b.add_rule(
            "plain",
            2,
            Scope::All,
            Scope::All,
            RuleKind::Clearance { gap: MM / 8 },
        );
        b.add_rule(
            "plain",
            2,
            Scope::All,
            Scope::All,
            RuleKind::ClearanceObjects { pairs },
        );
    }
    // a hatched pour stripe (y 80..100 mm, both layers) as many short tracks, like the
    // polygon-fill tracks of real boards: ≈ 13 k extra items
    let gnd = b.net("GND");
    for layer in 0..2u8 {
        for row in 0..80 {
            let y = 80 * MM + row * MM / 4;
            for col in 0..80 {
                let x = col * MM * 5 / 4;
                b.add_track(
                    tr_model::Layer::Copper(layer),
                    Pt::new(x, y),
                    Pt::new(x + MM * 5 / 4, y),
                    MM / 8,
                    Some(gnd),
                );
            }
        }
    }
    b.build()
}

fn p95(mut v: Vec<f64>) -> (f64, f64, f64) {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let q = |f: f64| v[((v.len() - 1) as f64 * f) as usize];
    (q(0.5), q(0.95), *v.last().unwrap())
}

#[test]
fn timing_editor_cold_frame_budget() {
    cold_frames(&big_board(), "");
}

/// The same with RefEDA per-kind clearance tables (tr-model 0.12.0 `ClearanceObjects`).
#[test]
fn timing_editor_cold_frame_budget_with_kind_tables() {
    cold_frames(&big_board_with(true), " (kind tables)");
}

fn cold_frames(board: &tr_model::Board, label: &str) {
    let board = board.clone();
    let t0 = Instant::now();
    let world = import(&board);
    let import_ms = t0.elapsed().as_secs_f64() * 1e3;
    let n_items = world.iter().count();
    // start points: free spots between the grid lines (pitch 1 mm, tracks on integer mm)
    let mut rng = Rng::new(5);
    let (mut rules_t, mut frame_t) = (Vec::new(), Vec::new());
    let mut frames = 0;
    for _ in 0..60 {
        let s = Pt::new(
            rng.range(5, 95) * MM + MM / 2,
            rng.range(5, 75) * MM + MM / 2,
        );
        let layer = rng.range(0, 2) as u8;
        for k in 0..6 {
            let c = Pt::new(
                s.x + rng.range(-8 * MM, 8 * MM) * (k + 1) / 6,
                s.y + rng.range(-8 * MM, 8 * MM) * (k + 1) / 6,
            );
            tr_route::prof::take();
            let t = Instant::now();
            let rules = BoardRules::with_overrides(&board, &world);
            let settings = RouteSettings::from_rules(&board, None, layer, RouteMode::Walkaround);
            let rt = t.elapsed().as_secs_f64() * 1e3;
            let mut r = Router::new(&world, &rules, settings);
            if r.start(s, layer, net_of(None)).is_err() {
                break;
            }
            let _ = r.update(c);
            let ms = t.elapsed().as_secs_f64() * 1e3;
            if std::env::var("TR_ROUTE_SLOW_MS")
                .ok()
                .and_then(|v| v.parse::<f64>().ok())
                .is_some_and(|lim| ms > lim)
            {
                eprintln!(
                    "slow frame {frames}: {ms:.2} ms {:?}",
                    tr_route::prof::take()
                );
            }
            frame_t.push(ms);
            rules_t.push(rt);
            frames += 1;
        }
    }
    let (r50, r95, rmax) = p95(rules_t);
    let (f50, f95, fmax) = p95(frame_t);
    println!(
        "editor cold frame{label}: {n_items} items, import {import_ms:.1} ms, {frames} frames; \
         rules p50 {r50:.2} p95 {r95:.2} max {rmax:.2} ms; \
         frame p50 {f50:.2} p95 {f95:.2} max {fmax:.2} ms"
    );
    assert!(frames > 100, "too few frames: {frames}");
    if !cfg!(debug_assertions) {
        assert!(
            f95 < perf::slacked(16.0),
            "cold editor frame p95 {f95:.2} ms over budget"
        );
    }
}

#[test]
#[ignore]
fn import_split() {
    let board = if std::env::var("POUR").is_ok() {
        pour_board()
    } else {
        big_board()
    };
    let t = Instant::now();
    let w = import(&board);
    let a = t.elapsed().as_secs_f64() * 1e3;
    let items: Vec<_> = w.iter().cloned().collect();
    let t = Instant::now();
    let mut w2 = tr_route::world::World::new(MM);
    for it in items {
        w2.insert(it);
    }
    let b = t.elapsed().as_secs_f64() * 1e3;
    let t = Instant::now();
    let w3 = w.clone();
    let c = t.elapsed().as_secs_f64() * 1e3;
    println!(
        "import {a:.2} ms, re-insert {b:.2} ms, clone {c:.2} ms ({})",
        w3.len()
    );
}

/// A solid pour on layer 1 (60 × 60 mm) with 400 round anti-pads (holes), as RefEDA stores
/// poured polygons: one copper region with holes.
fn pour_board() -> tr_model::Board {
    use tr_model::shape::{Contour, Shape as MShape};
    let spec = DenseBoardSpec {
        size: 100 * MM,
        pitch: MM,
        fill_percent: 50,
        vias: 300,
        pads: 300,
        seed: 12,
        ..DenseBoardSpec::default()
    };
    let mut b = tr_model::BoardBuilder::from_board(dense_two_layer_board(&spec));
    let gnd = b.net("GND");
    let mut shape = MShape::new(Contour::rect(tr_model::Rect::new(
        Pt::new(20 * MM, 20 * MM),
        Pt::new(80 * MM, 80 * MM),
    )));
    for i in 0..20 {
        for j in 0..20 {
            shape.holes.push(Contour::circle(
                Pt::new(21 * MM + MM / 2 + i * 3 * MM, 21 * MM + MM / 2 + j * 3 * MM),
                MM * 3 / 5,
            ));
        }
    }
    b.add_region(
        tr_model::Layer::Copper(1),
        shape,
        tr_model::RegionKind::Copper,
        Some(gnd),
    );
    b.build()
}

#[test]
fn timing_pour_board_import_and_frame_budget() {
    let board = pour_board();
    let t = Instant::now();
    let world = import(&board);
    let import_ms = t.elapsed().as_secs_f64() * 1e3;
    let polys = world
        .iter()
        .filter(|it| matches!(it.shape, tr_route::item::Shape::Poly { .. }))
        .count();
    let mut rng = Rng::new(9);
    let mut ft = Vec::new();
    for _ in 0..60 {
        let s = Pt::new(
            21 * MM + MM / 2 + rng.range(0, 20) * 3 * MM,
            21 * MM + MM / 2 + rng.range(0, 20) * 3 * MM,
        );
        for k in 0..6 {
            let c = Pt::new(
                s.x + rng.range(-8 * MM, 8 * MM) * (k + 1) / 6,
                s.y + rng.range(-8 * MM, 8 * MM) * (k + 1) / 6,
            );
            let t = Instant::now();
            let rules = BoardRules::with_overrides(&board, &world);
            let settings = RouteSettings::from_rules(&board, None, 1, RouteMode::Walkaround);
            let mut r = Router::new(&world, &rules, settings);
            if r.start(s, 1, net_of(None)).is_err() {
                break;
            }
            let _ = r.update(c);
            ft.push(t.elapsed().as_secs_f64() * 1e3);
        }
    }
    let (f50, f95, fmax) = p95(ft.clone());
    println!(
        "pour: import {import_ms:.1} ms, {polys} poly pieces, {} frames, \
         p50 {f50:.2} p95 {f95:.2} max {fmax:.2} ms",
        ft.len()
    );
    assert!(ft.len() > 100, "too few frames");
    if !cfg!(debug_assertions) {
        // 400-hole pour: was 2.3 s import / p95 11 ms before the split decomposition
        assert!(
            import_ms < perf::slacked(500.0),
            "pour import {import_ms:.1} ms"
        );
        assert!(f95 < perf::slacked(16.0), "pour frame p95 {f95:.2} ms");
    }
}
