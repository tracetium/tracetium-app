//! Performance budgets from the lane goal, as timed tests on the synthetic
//! budget board (tr-model `Board`: 4 layers, 100 × 100 mm, 2 000 pads,
//! 10 000 tracks, 500 vias), using the model's clearance rules.
//! Run in release mode: `cargo test --release --test budgets -- --nocapture`.
//! (The test profile is opt-level 3 too, so plain `cargo test` also measures
//! optimized code.) Each measures the median of several runs.

use crate::perf;

use std::time::{Duration, Instant};
use tr_geom::board::{translate, GeomBoard};
use tr_geom::drc::{check_board, ClearanceRule};
use tr_geom::index::ObjId;
use tr_geom::model::{from_model, sync, ModelClearance};
use tr_geom::pour::{PourOpts, Zone};
use tr_geom::shape::*;
use tr_geom::synth::{generate, GenSpec, Synth};
use tr_model::{BoardBuilder, Layer, Point, RuleKind, Scope};

use crate::opening;

/// Budget tests run one at a time so they do not disturb each other's timing.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

/// Budget board with a small realistic rule set: default 0.15 mm, GND 0.2 mm,
/// 0.25 mm between N2..N9 and anything on the top layer.
fn budget_board() -> Synth {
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
    Synth {
        board: b.build(),
        gnd: s.gnd,
    }
}

#[test]
fn timing_budget_full_clearance_check_under_300ms() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let s = budget_board();
    let t0 = Instant::now();
    let g = from_model(&s.board);
    let rule = ModelClearance::new(&s.board);
    let build = t0.elapsed();
    let mut times = Vec::new();
    let mut n = 0;
    for _ in 0..5 {
        let t = Instant::now();
        n = check_board(&g, &rule).len();
        times.push(t.elapsed());
    }
    let m = median(times);
    let mut tp = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        let v = tr_geom::drc::check_board_par(&g, &rule);
        tp.push(t.elapsed());
        assert_eq!(v.len(), n);
    }
    let mp = median(tp);
    println!(
        "BUDGET clearance_full: {:.1} ms serial, {:.1} ms layer-parallel ({n} violations, {} objects; geometry+rules build {:.1} ms)",
        m.as_secs_f64() * 1e3,
        mp.as_secs_f64() * 1e3,
        g.len(),
        build.as_secs_f64() * 1e3
    );
    assert!(
        m < perf::budget(Duration::from_millis(300)),
        "full clearance check {m:?} >= 300 ms"
    );
    assert_eq!(
        tr_geom::drc::check_board_par(&g, &rule),
        check_board(&g, &rule)
    );
}

/// Same check with object-level rules (component and kind queries, tr-model
/// 0.4): the per-context mask path must stay inside the budget too.
#[test]
fn timing_budget_full_clearance_check_object_rules_under_300ms() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let s = budget_board();
    let mut b = BoardBuilder::from_board(s.board);
    b.add_rule(
        "u3",
        0,
        Scope::Query("InComponent('U3') or InComponent('U17')".into()),
        Scope::All,
        RuleKind::Clearance { gap: 300 * UM },
    );
    b.add_rule(
        "via-pad",
        1,
        Scope::Query("IsVia".into()),
        Scope::Query("IsPad".into()),
        RuleKind::Clearance { gap: 220 * UM },
    );
    b.add_rule(
        "smd",
        2,
        Scope::Query("IsSMDPad and not InNet('GND')".into()),
        Scope::Query("IsTrack".into()),
        RuleKind::Clearance { gap: 180 * UM },
    );
    let board = b.build();
    let t0 = Instant::now();
    let g = from_model(&board);
    let rule = ModelClearance::new(&board);
    let build = t0.elapsed();
    assert!(rule.has_object_rules());
    let mut times = Vec::new();
    let mut n = 0;
    for _ in 0..5 {
        let t = Instant::now();
        n = check_board(&g, &rule).len();
        times.push(t.elapsed());
    }
    let m = median(times);
    // spot-check against the model's own per-object resolver
    let v = check_board(&g, &rule);
    for x in v.iter().step_by(97) {
        let want = board.clearance_between(
            tr_model::ObjectId(x.a),
            tr_model::ObjectId(x.b),
            Layer::Copper(x.layer),
        );
        assert_eq!(x.required, want);
    }
    println!(
        "BUDGET clearance_full_object_rules: {:.1} ms serial ({n} violations; geometry+rules build {:.1} ms)",
        m.as_secs_f64() * 1e3,
        build.as_secs_f64() * 1e3
    );
    assert!(
        m < perf::budget(Duration::from_millis(300)),
        "full clearance check with object rules {m:?} >= 300 ms"
    );
}

#[test]
fn timing_budget_index_update_per_moved_object_under_50us() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let s = budget_board();
    let mut g = from_model(&s.board);
    let mut b = BoardBuilder::from_board(s.board);
    // model path: edit the model object, then sync the geometry board
    let tracks: Vec<_> = b.board().tracks().iter().map(|t| t.id).collect();
    let pads: Vec<_> = b.board().pads().iter().map(|p| p.id).collect();
    let vias: Vec<_> = b.board().vias().iter().map(|v| v.id).collect();
    let k = 3000;
    let d = Point::new(137 * UM, -91 * UM);
    let t = Instant::now();
    for i in 0..k {
        let j = i * 7919;
        let id: tr_model::ObjectId = match i % 3 {
            0 => {
                let id = tracks[j % tracks.len()];
                let tr = b.track_mut(id).unwrap();
                tr.start = tr.start + d;
                tr.end = tr.end + d;
                id.into()
            }
            1 => {
                let id = pads[j % pads.len()];
                let p = b.pad_mut(id).unwrap();
                p.position = p.position + d;
                id.into()
            }
            _ => {
                let id = vias[j % vias.len()];
                let v = b.via_mut(id).unwrap();
                v.position = v.position + d;
                id.into()
            }
        };
        sync(&mut g, b.board(), id);
    }
    let per_sync = t.elapsed() / k as u32;
    // raw index path (geometry already converted)
    let ids: Vec<ObjId> = g.iter().map(|o| o.id).collect();
    let t = Instant::now();
    for i in 0..k {
        let id = ids[(i * 7919) % ids.len()];
        let sh = translate(g.get(id).unwrap().shape(), 137 * UM, -91 * UM);
        g.set_shape(id, sh);
    }
    let per_raw = t.elapsed() / k as u32;
    println!(
        "BUDGET index_update: {:.2} us per moved object via model sync ({:.2} us geometry-only)",
        per_sync.as_secs_f64() * 1e6,
        per_raw.as_secs_f64() * 1e6
    );
    assert!(
        per_sync < perf::budget(Duration::from_micros(50)),
        "index update {per_sync:?} >= 50 us"
    );
}

fn board_zone(b: &GeomBoard) -> Zone {
    let o = b.outline.inflate(-MM / 2);
    Zone::from_poly(
        &Poly {
            outer: vec![
                o.min,
                Pt::new(o.max.x, o.min.y),
                o.max,
                Pt::new(o.min.x, o.max.y),
            ],
            holes: vec![],
        },
        UM,
    )
}

fn opts() -> PourOpts {
    PourOpts::default()
}

#[test]
fn timing_budget_ground_pour_under_500ms() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    use tr_geom::pour::pour;
    let s = budget_board();
    let b = from_model(&s.board);
    let rule = ModelClearance::new(&s.board);
    let zone = board_zone(&b);
    for layer in [1u8, 0u8] {
        let mut times = Vec::new();
        let mut info = (0, 0, 0);
        for _ in 0..3 {
            let t = Instant::now();
            let r = pour(&b, layer, Some(s.gnd), &zone, &rule, &opts());
            times.push(t.elapsed());
            info = (r.obstacles, r.copper.len(), r.islands_removed);
        }
        let m = median(times);
        println!(
            "BUDGET pour_gnd layer {layer}: {:.1} ms (obstacles {}, pieces {}, islands removed {})",
            m.as_secs_f64() * 1e3,
            info.0,
            info.1,
            info.2
        );
        assert!(
            m < perf::budget(Duration::from_millis(500)),
            "pour {m:?} >= 500 ms"
        );
    }
}

#[test]
fn timing_budget_incremental_repour_under_50ms() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    use tr_geom::tiled::TiledPour;
    let s = budget_board();
    let rule = ModelClearance::new(&s.board);
    let mut g = from_model(&s.board);
    let mut b = BoardBuilder::from_board(s.board);
    let zone = board_zone(&g);
    let o = opts();
    // top layer = worst case (most obstacles and thermals)
    let layer = 0u8;
    let t0 = Instant::now();
    let mut tp = TiledPour::new(&g, layer, Some(s.gnd), &zone, &rule, &o, 12_500 * UM);
    let full = t0.elapsed();
    let tracks: Vec<_> = b
        .board()
        .tracks()
        .iter()
        .filter(|t| t.layer == Layer::Copper(0))
        .map(|t| t.id)
        .collect();
    let pads: Vec<_> = b
        .board()
        .pads()
        .iter()
        .filter(|p| p.shape_on(0, 4).is_some())
        .map(|p| p.id)
        .collect();
    let mut times = Vec::new();
    let mut tiles = Vec::new();
    let d = Point::new(450 * UM, -300 * UM);
    for i in 0..25 {
        let j = i * 7919 + 13;
        let id: tr_model::ObjectId = if i % 2 == 0 {
            let id = tracks[j % tracks.len()];
            let tr = b.track_mut(id).unwrap();
            tr.start = tr.start + d;
            tr.end = tr.end + d;
            id.into()
        } else {
            let id = pads[j % pads.len()];
            let p = b.pad_mut(id).unwrap();
            p.position = p.position + d;
            id.into()
        };
        let t = Instant::now();
        let changed = sync(&mut g, b.board(), id);
        tiles.push(tp.update(&g, &rule, &changed));
        times.push(t.elapsed());
    }
    let max_tiles = *tiles.iter().max().unwrap();
    let m = median(times.clone());
    let worst = *times.iter().max().unwrap();
    println!(
        "BUDGET repour_incremental layer {layer}: median {:.1} ms, worst {:.1} ms (tiles re-poured <= {max_tiles} of {}); tiled full pour {:.1} ms",
        m.as_secs_f64() * 1e3,
        worst.as_secs_f64() * 1e3,
        tp.tiles.len(),
        full.as_secs_f64() * 1e3
    );
    assert!(
        m < perf::budget(Duration::from_millis(50)),
        "incremental re-pour {m:?} >= 50 ms"
    );
}

#[test]
fn timing_budget_tiled_full_pour_under_500ms() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    use tr_geom::tiled::TiledPour;
    let s = budget_board();
    let b = from_model(&s.board);
    let rule = ModelClearance::new(&s.board);
    let zone = board_zone(&b);
    for layer in [1u8, 0u8] {
        let mut times = Vec::new();
        let mut info = (0, 0, 0);
        for _ in 0..3 {
            let t = Instant::now();
            let tp = TiledPour::new(&b, layer, Some(s.gnd), &zone, &rule, &opts(), 12_500 * UM);
            times.push(t.elapsed());
            info = (tp.obstacles(), tp.components, tp.islands_removed);
        }
        let m = median(times);
        println!(
            "BUDGET pour_gnd_tiled layer {layer}: {:.1} ms ({} threads; obstacle refs {}, components {}, islands removed {})",
            m.as_secs_f64() * 1e3,
            std::thread::available_parallelism().map(|t| t.get()).unwrap_or(1),
            info.0,
            info.1,
            info.2
        );
        assert!(
            m < perf::budget(Duration::from_millis(500)),
            "tiled pour {m:?} >= 500 ms"
        );
    }
}

#[test]
fn model_clearance_matches_board_resolver() {
    let s = budget_board();
    let rule = ModelClearance::new(&s.board);
    let nets: Vec<Option<tr_model::NetId>> = std::iter::once(None)
        .chain(s.board.nets().iter().take(30).map(|n| Some(n.id)))
        .collect();
    for &a in &nets {
        for &c in &nets {
            for l in 0..4u8 {
                assert_eq!(
                    rule.between(a, c, l),
                    s.board.clearance(a, c, Layer::Copper(l)),
                    "{a:?} {c:?} layer {l}"
                );
            }
        }
    }
    let _ = rule.max_rule();
}

/// Realistic variant: GND polygon pours on all four layers (poured through
/// the model path and stored in `Polygon::fill`), then the full clearance
/// check including the pour copper (large areas use the edge index).
#[test]
fn timing_budget_clearance_with_ground_pours_under_300ms() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    use tr_geom::board::Kind;
    use tr_geom::model::pour_polygon;
    use tr_model::{Contour, PourSettings, Rect};
    let s = budget_board();
    let mut b = BoardBuilder::from_board(s.board);
    let outline = Contour::rect(Rect::new(
        Point::new(MM / 2, MM / 2),
        Point::new(100 * MM - MM / 2, 100 * MM - MM / 2),
    ));
    let polys: Vec<_> = (0..4u8)
        .map(|l| {
            b.add_polygon(
                "GND",
                Layer::Copper(l),
                outline.clone(),
                Some(s.gnd),
                PourSettings::default(),
            )
        })
        .collect();
    let g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    let t = Instant::now();
    for &p in &polys {
        let fill = pour_polygon(&g, b.board(), p, &rule).unwrap();
        b.polygon_mut(p).unwrap().fill = Some(fill);
    }
    let pour_all = t.elapsed();
    let board = b.build();
    let g = from_model(&board);
    let n_pours = g.iter().filter(|o| o.kind == Kind::Pour).count();
    let mut times = Vec::new();
    let mut v = Vec::new();
    for _ in 0..3 {
        let t = Instant::now();
        v = check_board(&g, &rule);
        times.push(t.elapsed());
    }
    let m = median(times);
    let pour_ids: std::collections::HashSet<_> = polys.iter().map(|p| p.0).collect();
    let pour_viol = v
        .iter()
        .filter(|x| pour_ids.contains(&x.a) || pour_ids.contains(&x.b))
        .count();
    println!(
        "BUDGET clearance_with_pours: {:.1} ms ({} violations, {pour_viol} involving pours; {n_pours} pour objects; 4 pours via model path {:.1} ms)",
        m.as_secs_f64() * 1e3,
        v.len(),
        pour_all.as_secs_f64() * 1e3
    );
    for x in v
        .iter()
        .filter(|x| pour_ids.contains(&x.a) || pour_ids.contains(&x.b))
    {
        println!(
            "POURVIOL {x:?} kinds {:?} {:?}",
            g.get(x.a).map(|o| o.kind),
            g.get(x.b).map(|o| (o.kind, o.net))
        );
    }
    assert_eq!(pour_viol, 0, "poured copper must be DRC clean");
    assert!(
        m < perf::budget(Duration::from_millis(300)),
        "clearance check with pours {m:?} >= 300 ms"
    );
    // the on-demand stored-board check (build + rules + clearance + edge, parallel)
    let mut times = Vec::new();
    let mut r = Default::default();
    for _ in 0..3 {
        let t = Instant::now();
        r = tr_geom::stored::check_stored(&board, &Default::default());
        times.push(t.elapsed());
    }
    let ms = median(times);
    let r: tr_geom::stored::StoredDrc = r;
    println!(
        "BUDGET check_stored: {:.1} ms ({} clearance, {} edge, {} keep-out)",
        ms.as_secs_f64() * 1e3,
        r.clearance.len(),
        r.edge.len(),
        r.keepout.len()
    );
    assert!(r.clearance.len() <= v.len());
    assert!(
        ms < perf::budget(Duration::from_millis(300)),
        "check_stored {ms:?} >= 300 ms"
    );
}

/// Interactive model path: GND pours on the top and an inner layer kept in a
/// `PourCache`; each edit = model edit + `sync` + `PourCache::update` (re-pour
/// dirty tiles, merge, write `Polygon::fill`, sync the fill).
#[test]
fn timing_budget_model_repour_after_move_under_50ms() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    use tr_geom::model::PourCache;
    use tr_model::{Contour, PourSettings, Rect};
    let s = budget_board();
    let mut b = BoardBuilder::from_board(s.board);
    let outline = Contour::rect(Rect::new(
        Point::new(MM / 2, MM / 2),
        Point::new(100 * MM - MM / 2, 100 * MM - MM / 2),
    ));
    for l in [0u8, 1] {
        b.add_polygon(
            "GND",
            Layer::Copper(l),
            outline.clone(),
            Some(s.gnd),
            PourSettings::default(),
        );
    }
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(12_500 * UM);
    let t0 = Instant::now();
    cache.pour_all(&mut g, &mut b, &rule);
    let full = t0.elapsed();
    let tracks: Vec<_> = b
        .board()
        .tracks()
        .iter()
        .filter(|t| t.layer == Layer::Copper(0))
        .map(|t| t.id)
        .collect();
    let mut times = Vec::new();
    let d = Point::new(450 * UM, -300 * UM);
    for i in 0..15 {
        let id = tracks[(i * 7919 + 13) % tracks.len()];
        {
            let tr = b.track_mut(id).unwrap();
            tr.start = tr.start + d;
            tr.end = tr.end + d;
        }
        let t = Instant::now();
        let changed = sync(&mut g, b.board(), id.into());
        cache.update(&mut g, &mut b, &rule, &changed);
        times.push(t.elapsed());
    }
    let m = median(times.clone());
    let worst = *times.iter().max().unwrap();
    println!(
        "BUDGET model_repour (PourCache, top layer edit, 2 pours): median {:.1} ms, worst {:.1} ms; initial pour_all {:.1} ms",
        m.as_secs_f64() * 1e3,
        worst.as_secs_f64() * 1e3,
        full.as_secs_f64() * 1e3
    );
    assert!(
        m < perf::budget(Duration::from_millis(50)),
        "model re-pour {m:?} >= 50 ms"
    );
}

/// Overlapping pours of different nets on the top layer (an N2 island pour
/// poured first, the GND pour around it): GND tiles see the N2 fill as a big
/// obstacle (clipped per tile). Journal-driven `PourCache::apply` per edit.
#[test]
fn timing_budget_overlapping_pours_apply_under_50ms() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    use tr_geom::model::PourCache;
    use tr_model::{Contour, PourSettings, Rect};
    let s = budget_board();
    let mut b = BoardBuilder::from_board(s.board);
    let n2 = b.board().net_by_name("N2").unwrap().id;
    let full = Contour::rect(Rect::new(
        Point::new(MM / 2, MM / 2),
        Point::new(100 * MM - MM / 2, 100 * MM - MM / 2),
    ));
    let island = Contour::rect(Rect::new(
        Point::new(30 * MM, 30 * MM),
        Point::new(70 * MM, 70 * MM),
    ));
    b.add_polygon(
        "N2",
        Layer::Copper(0),
        island,
        Some(n2),
        PourSettings {
            priority: 0,
            ..PourSettings::default()
        },
    );
    b.add_polygon(
        "GND",
        Layer::Copper(0),
        full,
        Some(s.gnd),
        PourSettings {
            priority: 1,
            ..PourSettings::default()
        },
    );
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(12_500 * UM);
    let t0 = Instant::now();
    cache.pour_all(&mut g, &mut b, &rule);
    let t_full = t0.elapsed();
    b.take_changes();
    let tracks: Vec<_> = b
        .board()
        .tracks()
        .iter()
        .filter(|t| t.layer == Layer::Copper(0))
        .map(|t| t.id)
        .collect();
    let mut times = Vec::new();
    let d = Point::new(-350 * UM, 250 * UM);
    for i in 0..15 {
        let id = tracks[(i * 4801 + 7) % tracks.len()];
        {
            let tr = b.track_mut(id).unwrap();
            tr.start = tr.start + d;
            tr.end = tr.end + d;
        }
        let t = Instant::now();
        cache.apply(&mut g, &mut b, &rule);
        times.push(t.elapsed());
    }
    let m = median(times.clone());
    let worst = *times.iter().max().unwrap();
    println!(
        "BUDGET overlapping_pours (N2 island + GND around, top layer, apply): median {:.1} ms, worst {:.1} ms; initial pour_all {:.1} ms",
        m.as_secs_f64() * 1e3,
        worst.as_secs_f64() * 1e3,
        t_full.as_secs_f64() * 1e3
    );
    assert!(
        t_full < perf::budget(Duration::from_millis(1000)),
        "two overlapping pours {t_full:?}"
    );
    assert!(
        m < perf::budget(Duration::from_millis(50)),
        "apply {m:?} >= 50 ms"
    );
}

/// Hole-to-hole check over all drills of the budget board (vias + through pads).
#[test]
fn timing_budget_hole_to_hole_under_30ms() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let s = budget_board();
    let t = Instant::now();
    let n = tr_geom::holes::drills_of(&s.board).len();
    let v = tr_geom::holes::check_hole_to_hole(&s.board);
    let dt = t.elapsed();
    println!(
        "BUDGET hole_to_hole: {:.2} ms ({n} drills, {} violations)",
        dt.as_secs_f64() * 1e3,
        v.len()
    );
    assert!(n >= 500);
    assert!(
        dt < perf::budget(Duration::from_millis(30)),
        "hole-to-hole {dt:?}"
    );
}

/// Interactive edit loop on the budget board with two GND pours: model edit →
/// `PourCache::apply` (journal sync + re-pour) → `OnlineDrc` update (touched
/// objects + changed pour regions). The DRC part alone must stay far below a
/// frame; the whole loop below the 50 ms re-pour budget.
#[test]
fn timing_budget_online_drc_per_edit() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    use tr_geom::drc::OnlineDrc;
    use tr_geom::model::{gid, PourCache};
    use tr_model::{Contour, PourSettings, Rect};
    let s = budget_board();
    let mut b = BoardBuilder::from_board(s.board);
    let outline = Contour::rect(Rect::new(
        Point::new(MM / 2, MM / 2),
        Point::new(100 * MM - MM / 2, 100 * MM - MM / 2),
    ));
    for l in [0u8, 1] {
        b.add_polygon(
            "GND",
            Layer::Copper(l),
            outline.clone(),
            Some(s.gnd),
            PourSettings::default(),
        );
    }
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(12_500 * UM);
    cache.pour_all(&mut g, &mut b, &rule);
    b.take_changes();
    let t0 = Instant::now();
    let mut drc = OnlineDrc::full(&g, &rule);
    let t_full = t0.elapsed();
    let tracks: Vec<_> = b
        .board()
        .tracks()
        .iter()
        .filter(|t| t.layer == Layer::Copper(0))
        .map(|t| t.id)
        .collect();
    let (mut t_drc, mut t_all) = (Vec::new(), Vec::new());
    for i in 0..15 {
        let id = tracks[(i * 3571 + 11) % tracks.len()];
        let t = Instant::now();
        {
            let tr = b.track_mut(id).unwrap();
            tr.start = tr.start + Point::new(200 * UM, 300 * UM);
            tr.end = tr.end + Point::new(200 * UM, 300 * UM);
        }
        let applied = cache.apply(&mut g, &mut b, &rule);
        let td = Instant::now();
        drc.update(&g, &rule, &applied.synced);
        for (p, regions) in cache.dirty() {
            drc.update_region(&g, &rule, gid(*p), regions);
        }
        t_drc.push(td.elapsed());
        t_all.push(t.elapsed());
    }
    assert_eq!(drc.len(), check_board(&g, &rule).len());
    let (md, ma) = (median(t_drc.clone()), median(t_all.clone()));
    println!(
        "BUDGET online_drc: per edit DRC median {:.2} ms (worst {:.2}), edit+apply+DRC median {:.1} ms (worst {:.1}); full DRC {:.1} ms, {} violations",
        md.as_secs_f64() * 1e3,
        t_drc.iter().max().unwrap().as_secs_f64() * 1e3,
        ma.as_secs_f64() * 1e3,
        t_all.iter().max().unwrap().as_secs_f64() * 1e3,
        t_full.as_secs_f64() * 1e3,
        drc.len()
    );
    assert!(
        md < perf::budget(Duration::from_millis(5)),
        "online DRC {md:?}"
    );
    assert!(
        ma < perf::budget(Duration::from_millis(50)),
        "edit loop {ma:?}"
    );
}

/// Connectivity (touching copper components, shorts, opens) of the budget board.
#[test]
fn timing_budget_connectivity_under_300ms() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let s = budget_board();
    let g = from_model(&s.board);
    let t = Instant::now();
    let c = tr_geom::conn::Connectivity::build(&g);
    let dt = t.elapsed();
    let (shorts, opens) = (c.shorts().len(), c.opens().len());
    println!(
        "BUDGET connectivity: {:.1} ms ({} components, {shorts} shorts, {opens} open nets)",
        dt.as_secs_f64() * 1e3,
        c.components.len()
    );
    assert!(
        dt < perf::budget(Duration::from_millis(300)),
        "connectivity {dt:?}"
    );
}

/// Outline edit of the top-layer GND pour (a notch in one side) and a pour
/// keepout added: only tiles whose zone part changed are re-poured.
#[test]
fn timing_budget_outline_edit_rezone() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    use tr_geom::model::PourCache;
    use tr_model::{Contour, KeepoutGeom, KeepoutRestrict, LayerSet, PourSettings, Rect};
    let s = budget_board();
    let mut b = BoardBuilder::from_board(s.board);
    let full = Contour::rect(Rect::new(
        Point::new(MM / 2, MM / 2),
        Point::new(100 * MM - MM / 2, 100 * MM - MM / 2),
    ));
    let p = b.add_polygon(
        "GND",
        Layer::Copper(0),
        full,
        Some(s.gnd),
        PourSettings::default(),
    );
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(12_500 * UM);
    let t0 = Instant::now();
    cache.pour_all(&mut g, &mut b, &rule);
    let t_full = t0.elapsed();
    b.take_changes();
    // notch: outline with the right edge pulled in by 4 mm between y = 40..60 mm
    let pts = [
        (0.5, 0.5),
        (99.5, 0.5),
        (99.5, 40.0),
        (95.5, 40.0),
        (95.5, 60.0),
        (99.5, 60.0),
        (99.5, 99.5),
        (0.5, 99.5),
    ];
    let notch = Contour::from_points(
        pts.iter()
            .map(|(x, y)| Point::new((x * MM as f64) as i64, (y * MM as f64) as i64)),
    );
    let t = Instant::now();
    b.polygon_mut(p).unwrap().outline = notch;
    cache.apply(&mut g, &mut b, &rule);
    let t_notch = t.elapsed();
    let t = Instant::now();
    b.add_keepout(
        LayerSet::One(Layer::Copper(0)),
        KeepoutGeom::Area(tr_model::Shape {
            outer: Contour::rect(Rect::new(
                Point::new(30 * MM, 30 * MM),
                Point::new(36 * MM, 34 * MM),
            )),
            holes: vec![],
        }),
        KeepoutRestrict {
            pours: true,
            ..KeepoutRestrict::default()
        },
    );
    cache.apply(&mut g, &mut b, &rule);
    let t_ko = t.elapsed();
    println!(
        "BUDGET outline_edit: notch {:.1} ms, pour keepout {:.1} ms (full tiled pour {:.1} ms)",
        t_notch.as_secs_f64() * 1e3,
        t_ko.as_secs_f64() * 1e3,
        t_full.as_secs_f64() * 1e3
    );
    assert!(
        t_notch < perf::budget(Duration::from_millis(50))
            && t_ko < perf::budget(Duration::from_millis(50)),
        "outline edits {t_notch:?} {t_ko:?}"
    );
}

/// Thermal relief report (spokes connected vs asked) for the top-layer GND pour.
#[test]
fn timing_budget_thermal_report() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    use tr_geom::model::PourCache;
    use tr_model::{Contour, PourSettings, Rect};
    let s = budget_board();
    let mut b = BoardBuilder::from_board(s.board);
    let full = Contour::rect(Rect::new(
        Point::new(MM / 2, MM / 2),
        Point::new(100 * MM - MM / 2, 100 * MM - MM / 2),
    ));
    let p = b.add_polygon(
        "GND",
        Layer::Copper(0),
        full,
        Some(s.gnd),
        PourSettings::default(),
    );
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(12_500 * UM);
    cache.pour_all(&mut g, &mut b, &rule);
    let t = Instant::now();
    let rep = cache.thermal_report(&g, p);
    let dt = t.elapsed();
    let starved = rep.iter().filter(|r| r.starved()).count();
    let none = rep.iter().filter(|r| r.connected == 0).count();
    println!(
        "BUDGET thermal_report: {:.1} ms ({} thermals, {starved} starved, {none} unconnected)",
        dt.as_secs_f64() * 1e3,
        rep.len()
    );
    assert!(rep.len() > 300);
    // cross-check: a thermal with connected spokes touches the pour copper
    // (an unconnected one may still touch a spoke stub cut off from the pour)
    for r in &rep {
        if r.connected > 0 {
            assert!(
                tr_geom::conn::touch_on(&g, 0, r.id, tr_geom::model::gid(p)),
                "{r:?} reported connected but does not touch the pour"
            );
        }
    }
    assert!(
        dt < perf::budget(Duration::from_millis(1000)),
        "thermal report {dt:?}"
    );
}

/// Whole geometric DRC report (`check::check_all`: clearance incl. GND pours on
/// all 4 layers, board edge, hole-to-hole, annular ring, shorts, opens,
/// starved thermals) on the budget board.
#[test]
fn timing_budget_check_all_under_300ms() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    use tr_geom::check::{check_all, CheckOpts, FindingKind};
    use tr_geom::model::PourCache;
    use tr_model::{Contour, PourSettings, Rect};
    let s = budget_board();
    let mut b = BoardBuilder::from_board(s.board);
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
    // 16 keep-out regions (3 mm squares on the Keep-Out layer, run 35): pours
    // keep clear, the copper ↔ keep-out check reports what they cover
    for i in 0..4 {
        for j in 0..4 {
            let (x, y) = (10 * MM + i * 25 * MM, 10 * MM + j * 25 * MM);
            let sq = Contour::rect(Rect::new(
                Point::new(x, y),
                Point::new(x + 3 * MM, y + 3 * MM),
            ));
            b.add_region(
                Layer::KeepOut,
                tr_model::Shape::new(sq),
                tr_model::RegionKind::Copper,
                None,
            );
        }
    }
    let _ = b.take_changes();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(12_500 * UM);
    cache.pour_all(&mut g, &mut b, &rule);
    let opts = CheckOpts::default();
    let mut times = Vec::new();
    let mut f = Vec::new();
    for _ in 0..3 {
        let t = Instant::now();
        f = check_all(&g, b.board(), Some(&cache), &opts);
        times.push(t.elapsed());
    }
    let m = median(times);
    let count = |k: FindingKind| f.iter().filter(|x| x.kind == k).count();
    // per-kind timing (one run each)
    let mut parts = String::new();
    for (name, o) in [
        (
            "clearance",
            CheckOpts {
                clearance: true,
                ..CheckOpts::none()
            },
        ),
        (
            "edge",
            CheckOpts {
                board_edge: true,
                ..CheckOpts::none()
            },
        ),
        (
            "holes",
            CheckOpts {
                hole_to_hole: true,
                annular_ring: true,
                ..CheckOpts::none()
            },
        ),
        (
            "conn",
            CheckOpts {
                shorts: true,
                opens: true,
                ..CheckOpts::none()
            },
        ),
        (
            "thermals",
            CheckOpts {
                thermals: true,
                ..CheckOpts::none()
            },
        ),
        (
            "keepouts",
            CheckOpts {
                keepouts: true,
                ..CheckOpts::none()
            },
        ),
    ] {
        let t = Instant::now();
        let _ = check_all(&g, b.board(), Some(&cache), &o);
        parts += &format!(" {name} {:.1}", t.elapsed().as_secs_f64() * 1e3);
    }
    println!(
        "BUDGET check_all: {:.1} ms ({} findings: clearance {}, edge {}, h2h {}, ring {}, short {}, open {}, thermal {}, keepout {}; per kind ms:{parts})",
        m.as_secs_f64() * 1e3,
        f.len(),
        count(FindingKind::Clearance),
        count(FindingKind::BoardEdge),
        count(FindingKind::HoleToHole),
        count(FindingKind::AnnularRing),
        count(FindingKind::Short),
        count(FindingKind::Open),
        count(FindingKind::StarvedThermal),
        count(FindingKind::Keepout),
    );
    assert!(
        count(FindingKind::Keepout) > 0,
        "keep-out regions over routed copper report nothing"
    );
    assert!(
        m < perf::budget(Duration::from_millis(300)),
        "check_all {m:?} >= 300 ms"
    );
}

/// Live report on the budget board with 4 GND pours (~69 000 findings):
/// `PourCache::apply` + `OnlineCheck::update` per moved track, median
/// < 50 ms; the deltas stay small and the report equals `check_all` at the end.
#[test]
fn timing_budget_online_check_per_edit() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    use tr_geom::check::{check_all, CheckOpts, OnlineCheck};
    use tr_geom::model::PourCache;
    use tr_model::{Contour, PourSettings, Rect};
    let s = budget_board();
    let mut b = BoardBuilder::from_board(s.board);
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
    cache.pour_all(&mut g, &mut b, &rule);
    let _ = b.take_changes();
    let opts = CheckOpts::default();
    let t = Instant::now();
    let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
    let t_full = t.elapsed();
    let n0 = oc.len();
    let tracks: Vec<_> = b.board().tracks().iter().map(|t| t.id).collect();
    let mut r = tr_geom::synth::Rng::new(4);
    let (mut times, mut deltas) = (Vec::new(), Vec::new());
    for _ in 0..21 {
        let id = tracks[r.range(0, tracks.len() as i64 - 1) as usize];
        let d = Point::new(
            r.range(-300, 300) * UM / 1000 * 1000,
            r.range(-300, 300) * UM / 1000 * 1000,
        );
        let tr = b.track_mut(id).unwrap();
        tr.start = tr.start + d;
        tr.end = tr.end + d;
        let t = Instant::now();
        let applied = cache.apply(&mut g, &mut b, &rule);
        let delta = oc.update(&g, b.board(), &rule, Some(&cache), &applied);
        times.push(t.elapsed());
        deltas.push(delta.removed.len() + delta.upserted.len());
    }
    let fresh = check_all(&g, b.board(), Some(&cache), &opts);
    let got = oc.findings();
    assert_eq!(got.len(), fresh.len());
    for (x, y) in got.iter().zip(&fresh) {
        assert_eq!(x.key(), y.key());
        assert!(
            (x.actual - y.actual).abs() < 1e-6 && x.at == y.at && x.nets == y.nets,
            "{x:?} vs {y:?}"
        );
    }
    deltas.sort_unstable();
    let m = median(times.clone());
    let worst = times.iter().max().unwrap();
    println!(
        "BUDGET online check: full {:.1} ms ({n0} findings); per moved track apply + update median {:.2} ms worst {:.2} ms; delta median {} max {} entries",
        t_full.as_secs_f64() * 1e3,
        m.as_secs_f64() * 1e3,
        worst.as_secs_f64() * 1e3,
        deltas[10],
        deltas[20]
    );
    assert!(
        m < perf::budget(Duration::from_millis(50)),
        "apply + update median {m:?}"
    );
}

/// Run 25: a component flip (tr-model 0.11.0) – ten pads change layer at once
/// – with the live report; same 50 ms as a moved object.
#[test]
fn timing_budget_online_check_per_component_flip() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    use tr_geom::check::{check_all, CheckOpts, OnlineCheck};
    use tr_geom::model::PourCache;
    use tr_model::{Contour, PourSettings, Rect};
    let s = budget_board();
    let mut b = BoardBuilder::from_board(s.board);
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
    cache.pour_all(&mut g, &mut b, &rule);
    let _ = b.take_changes();
    let opts = CheckOpts::default();
    let t = Instant::now();
    let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
    let t_full = t.elapsed();
    let n0 = oc.len();
    let comps: Vec<_> = b.board().components().iter().map(|c| c.id).collect();
    let mut r = tr_geom::synth::Rng::new(4);
    let (mut times, mut deltas) = (Vec::new(), Vec::new());
    for _ in 0..21 {
        let id = comps[r.range(0, comps.len() as i64 - 1) as usize];
        let x = b.board().component(id).unwrap().position.x;
        assert!(b.flip_component(id, x));
        let t = Instant::now();
        let applied = cache.apply(&mut g, &mut b, &rule);
        let delta = oc.update(&g, b.board(), &rule, Some(&cache), &applied);
        times.push(t.elapsed());
        deltas.push(delta.removed.len() + delta.upserted.len());
    }
    let fresh = check_all(&g, b.board(), Some(&cache), &opts);
    let got = oc.findings();
    assert_eq!(got.len(), fresh.len());
    for (x, y) in got.iter().zip(&fresh) {
        assert_eq!(x.key(), y.key());
        assert!(
            (x.actual - y.actual).abs() < 1e-6 && x.at == y.at && x.nets == y.nets,
            "{x:?} vs {y:?}"
        );
    }
    deltas.sort_unstable();
    let m = median(times.clone());
    let worst = times.iter().max().unwrap();
    println!(
        "BUDGET online check per component flip (10 pads + their copper to the other side): full {:.1} ms ({n0} findings); per flip apply + update median {:.2} ms worst {:.2} ms; delta median {} max {} entries",
        t_full.as_secs_f64() * 1e3,
        m.as_secs_f64() * 1e3,
        worst.as_secs_f64() * 1e3,
        deltas[10],
        deltas[20]
    );
    assert!(
        m < perf::budget(Duration::from_millis(50)),
        "apply + update median {m:?}"
    );
}

/// Width and neck findings on the budget board (run 16): every track against
/// a `Width` rule; the 4 GND pours checked against an 8 mil min width – once
/// poured without a min neck (thin bridges between pads: findings), once
/// poured with it (must be clean: the pour's opening is idempotent up to the
/// band, DESIGN.md §6e). Pours made by the `PourCache` with the width are
/// skipped (< 5 ms); the same fills checked as stored fills and the
/// 2 500-site override case are regression guards.
#[test]
fn timing_budget_width_and_neck_check() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    use tr_geom::check::{check_all, CheckOpts, FindingKind};
    use tr_geom::model::PourCache;
    use tr_model::{Contour, PourSettings, Range3, Rect};
    let mil = tr_model::units::UNITS_PER_MIL;
    let s = budget_board();
    let mut b = BoardBuilder::from_board(s.board);
    b.add_rule(
        "W",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Width {
            width: Range3 {
                min: 8 * mil,
                preferred: 10 * mil,
                max: 0,
            },
        },
    );
    let full = Contour::rect(Rect::new(
        Point::new(MM / 2, MM / 2),
        Point::new(100 * MM - MM / 2, 100 * MM - MM / 2),
    ));
    let polys: Vec<_> = (0..4u8)
        .map(|l| {
            b.add_polygon(
                "GND",
                Layer::Copper(l),
                full.clone(),
                Some(s.gnd),
                PourSettings::default(),
            )
        })
        .collect();
    let _ = b.take_changes();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(12_500 * UM);
    cache.pour_all(&mut g, &mut b, &rule);
    let t = Instant::now();
    let wf = check_all(
        &g,
        b.board(),
        Some(&cache),
        &CheckOpts {
            widths: true,
            ..CheckOpts::none()
        },
    );
    let tw = t.elapsed();
    let width = 8 * mil;
    let o = CheckOpts {
        necks: true,
        neck_width: width,
        ..CheckOpts::none()
    };
    let mut times = Vec::new();
    let mut nf = Vec::new();
    for _ in 0..3 {
        let t = Instant::now();
        nf = check_all(&g, b.board(), Some(&cache), &o);
        times.push(t.elapsed());
    }
    let tn = median(times);
    let sites: usize = polys
        .iter()
        .map(|p| tr_geom::neck::polygon_necks(b.board().polygon(*p).unwrap(), width).len())
        .sum();
    // poured with the min neck: no neck left
    for p in &polys {
        b.polygon_mut(*p).unwrap().settings.min_neck = width;
    }
    let _ = b.take_changes();
    let mut cache = PourCache::new(12_500 * UM);
    cache.pour_all(&mut g, &mut b, &rule);
    let t = Instant::now();
    let clean = check_all(
        &g,
        b.board(),
        Some(&cache),
        &CheckOpts {
            necks: true,
            ..CheckOpts::none()
        },
    );
    let tc = t.elapsed();
    // the same fills as stored fills (no pour cache: no shortcut) – must be clean too
    let t = Instant::now();
    let stored = tr_geom::check::neck_findings(b.board(), None, 0, true);
    let ts = t.elapsed();
    println!(
        "BUDGET width/neck: widths {:.1} ms ({} findings); necks at 8 mil {:.1} ms ({} polygons, {sites} sites, thinnest {:.1} µm); re-poured with min neck {:.1} ms ({} findings; same fills checked as stored {:.1} ms, {} findings)",
        tw.as_secs_f64() * 1e3,
        wf.len(),
        tn.as_secs_f64() * 1e3,
        nf.len(),
        nf.iter().map(|f| f.actual).fold(f64::INFINITY, f64::min) / UM as f64,
        tc.as_secs_f64() * 1e3,
        clean.len(),
        ts.as_secs_f64() * 1e3,
        stored.len()
    );
    assert!(wf
        .iter()
        .all(|f| f.kind == FindingKind::Width && f.actual < width as f64));
    assert!(!nf.is_empty() && nf.iter().all(|f| f.actual < width as f64));
    assert!(
        clean.is_empty() && stored.is_empty(),
        "{clean:#?} {stored:#?}"
    );
    // live / check_all on pours made here: the shortcut
    assert!(
        tc < perf::budget(Duration::from_millis(5)),
        "neck check of min-neck pours {tc:?} >= 5 ms"
    );
    // stored fills (one opening per pour) and the 2 500-site override case:
    // regression guards (no hard budget in the lane goal)
    assert!(
        ts < perf::budget(Duration::from_millis(2_500)),
        "stored-fill neck check {ts:?} >= 2.5 s"
    );
    assert!(
        tn < perf::budget(Duration::from_millis(10_000)),
        "neck check with 2 500 sites {tn:?} >= 10 s"
    );
}

/// Live neck report (run 17): the 4 GND pours poured without a min neck,
/// checked at 8 mil (~2 400 sites), one track moved per edit. The neck sites
/// of a re-poured polygon are updated around the pour cache's dirty regions
/// only (`neck::update_sites`); the report must equal a fresh `check_all`
/// exactly, and the per-edit time stays in the live budget.
#[test]
fn timing_budget_online_neck_per_edit() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    use tr_geom::check::{check_all, CheckOpts, FindingKind, OnlineCheck};
    use tr_geom::model::PourCache;
    use tr_model::{Contour, PourSettings, Rect};
    let mil = tr_model::units::UNITS_PER_MIL;
    let s = budget_board();
    let mut b = BoardBuilder::from_board(s.board);
    let full = Contour::rect(Rect::new(
        Point::new(MM / 2, MM / 2),
        Point::new(100 * MM - MM / 2, 100 * MM - MM / 2),
    ));
    let polys: Vec<_> = (0..4u8)
        .map(|l| {
            b.add_polygon(
                "GND",
                Layer::Copper(l),
                full.clone(),
                Some(s.gnd),
                PourSettings::default(),
            )
        })
        .collect();
    let _ = b.take_changes();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(12_500 * UM);
    cache.pour_all(&mut g, &mut b, &rule);
    let _ = b.take_changes();
    let opts = CheckOpts {
        necks: true,
        neck_width: 8 * mil,
        ..CheckOpts::none()
    };
    let t = Instant::now();
    let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
    let t_full = t.elapsed();
    // block-wise (the report's path) vs one opening per pour (reference):
    // the same sites up to the overlay's vertex snapping
    let (mut t_one, mut t_blk, mut sites0, mut off) =
        (Duration::ZERO, Duration::ZERO, 0usize, 0usize);
    for p in &polys {
        let poly = b.board().polygon(*p).unwrap();
        let tol = tr_geom::model::pour_tol(poly.settings.arc_tolerance);
        let t = Instant::now();
        let one = tr_geom::neck::neck_sites(
            &tr_geom::diag::fill_shapes(poly.fill.as_ref().unwrap(), tol),
            8 * mil,
            tol,
        );
        t_one += t.elapsed();
        let t = Instant::now();
        let blk = tr_geom::neck::polygon_necks(poly, 8 * mil);
        t_blk += t.elapsed();
        // matched within 1 µm (location, depth) and one bisection step
        let mut used = vec![false; blk.len()];
        for w in &one {
            let k = blk.iter().enumerate().position(|(i, g)| {
                !used[i]
                    && (g.at.x - w.at.x).abs() <= UM
                    && (g.at.y - w.at.y).abs() <= UM
                    && (g.thickness - w.thickness).abs() <= 8 * mil / 128
                    && g.contacts == w.contacts
            });
            match k {
                Some(i) => used[i] = true,
                None => {
                    off += 1;
                    if std::env::var("NECK_DIFF").is_ok() {
                        let near: Vec<_> =
                            blk.iter().filter(|g| g.bbox.intersects(&w.bbox)).collect();
                        eprintln!("one {w:?}\n  blk {near:?}");
                    }
                }
            }
        }
        off += used.iter().filter(|u| !**u).count();
        sites0 += blk.len();
    }
    println!("BUDGET neck sites of 4 stored pours: one opening each {:.1} ms, block-wise {:.1} ms; {off} of {sites0} sites differ (> 1 µm or topology)", t_one.as_secs_f64() * 1e3, t_blk.as_secs_f64() * 1e3);
    // (borderline topology: residual pieces touching at a vertex are one
    // component or two depending on the overlay's snapping; DESIGN.md §6f)
    assert!(
        off * 100 <= 3 * sites0,
        "{off} of {sites0} block-wise sites differ from the one-opening reference"
    );
    let tracks: Vec<_> = b.board().tracks().iter().map(|t| t.id).collect();
    let mut r = tr_geom::synth::Rng::new(17);
    let mut times = Vec::new();
    let mut neck_times = Vec::new();
    let mut repoured = 0usize;
    for _ in 0..21 {
        let id = tracks[r.range(0, tracks.len() as i64 - 1) as usize];
        let d = Point::new(
            r.range(-300, 300) * UM / 1000 * 1000,
            r.range(-300, 300) * UM / 1000 * 1000,
        );
        let tr = b.track_mut(id).unwrap();
        tr.start = tr.start + d;
        tr.end = tr.end + d;
        let t = Instant::now();
        let applied = cache.apply(&mut g, &mut b, &rule);
        let tu = Instant::now();
        let _ = oc.update(&g, b.board(), &rule, Some(&cache), &applied);
        neck_times.push(tu.elapsed());
        times.push(t.elapsed());
        repoured += applied.repoured.len();
    }
    let fresh = check_all(&g, b.board(), Some(&cache), &opts);
    let got = oc.findings();
    assert_eq!(got.len(), fresh.len());
    for (x, y) in got.iter().zip(&fresh) {
        assert_eq!(x.key(), y.key());
        assert!(
            x.kind == FindingKind::Neck && x.actual == y.actual && x.at == y.at,
            "{x:?} vs {y:?}"
        );
    }
    let m = median(times.clone());
    let worst = times.iter().max().unwrap();
    println!(
        "BUDGET online neck: full {:.1} ms ({} findings, {sites0} sites); per moved track apply + update median {:.2} ms worst {:.2} ms ({repoured} re-pours); neck update alone median {:.2} ms worst {:.2} ms",
        t_full.as_secs_f64() * 1e3,
        got.len(),
        m.as_secs_f64() * 1e3,
        worst.as_secs_f64() * 1e3,
        median(neck_times.clone()).as_secs_f64() * 1e3,
        neck_times.iter().max().unwrap().as_secs_f64() * 1e3
    );
    assert!(repoured > 0);
    assert!(
        m < perf::budget(Duration::from_millis(50)),
        "apply + update median {m:?}"
    );
}

use crate::blocks;

/// Run 27: block edits (selection move / rotate / flip / delete, DESIGN.md
/// §6o) on the budget board with four GND pours – apply + live update in one
/// step, tens of objects at once. No stated budget; the guards (median
/// < 150 ms, < 300 ms with the neck check) catch regressions. A second pass with the neck check on
/// (8 mil) shows its share; the live report equals `check_all` at the end.
#[test]
fn timing_budget_board_block_edits_live() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    use tr_geom::check::{check_all, CheckOpts, OnlineCheck};
    use tr_geom::model::PourCache;
    use tr_model::{Contour, PourSettings, Rect};
    for neck in [0, 8 * tr_model::units::UNITS_PER_MIL] {
        let s = budget_board();
        let mut b = BoardBuilder::from_board(s.board);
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
        let _ = b.take_changes();
        let opts = CheckOpts {
            neck_width: neck,
            ..CheckOpts::default()
        };
        let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
        let mut r = tr_geom::synth::Rng::new(27);
        let (mut times, mut objs, mut necks) = (Vec::new(), Vec::new(), 0.0);
        while times.len() < 15 {
            let (w, h) = (r.range(5 * MM, 15 * MM), r.range(5 * MM, 15 * MM));
            let (x0, y0) = (r.range(MM, 99 * MM - w), r.range(MM, 99 * MM - h));
            let rect = Rect::new(Point::new(x0, y0), Point::new(x0 + w, y0 + h));
            let sel = blocks::select(b.board(), &rect);
            if sel.len() == 0 {
                continue;
            }
            blocks::block_edit(&mut b, &sel, Point::new(x0 + w / 2, y0 + h / 2), &mut r);
            let t = Instant::now();
            let applied = cache.apply(&mut g, &mut b, &rule);
            oc.update(&g, b.board(), &rule, Some(&cache), &applied);
            times.push(t.elapsed());
            objs.push(sel.len());
            necks += oc.last_times().necks;
        }
        let fresh = check_all(&g, b.board(), Some(&cache), &opts);
        let got = oc.findings();
        assert_eq!(got.len(), fresh.len());
        for (x, y) in got.iter().zip(&fresh) {
            assert_eq!(x.key(), y.key());
            assert!(
                (x.actual - y.actual).abs() < 1e-6 && x.at == y.at,
                "{x:?} vs {y:?}"
            );
        }
        let m = median(times.clone());
        let worst = times.iter().max().unwrap();
        let total: f64 = times.iter().map(|t| t.as_secs_f64() * 1e3).sum();
        println!(
            "BUDGET-BOARD block edits (neck {} mil): {} edits, {}..{} objects; apply + live update median {:.1} ms worst {:.1} ms; necks {:.0} % of the total",
            neck / tr_model::units::UNITS_PER_MIL,
            times.len(),
            objs.iter().min().unwrap(),
            objs.iter().max().unwrap(),
            m.as_secs_f64() * 1e3,
            worst.as_secs_f64() * 1e3,
            100.0 * necks / 1e3 / total
        );
        let guard = if neck > 0 { 300 } else { 150 };
        assert!(
            m < perf::budget(Duration::from_millis(guard)),
            "block edit median {m:?}"
        );
    }
}

/// Per-tile opening cache, measured only (run 29): on the top-layer GND pour
/// of the budget board at the 8 mil check radius, a block window's opening
/// assembled from cached tile openings vs opened directly (DESIGN.md §6h).
/// The budget board with GND pours on top + inner 1, its fills as
/// `FillCells`, 24 block windows (5 mm) and the 8 mil check radius.
fn gnd_block_windows() -> (
    Vec<tr_geom::neck::FillCells>,
    Vec<(usize, BBox)>,
    Coord,
    Coord,
) {
    use tr_geom::model::PourCache;
    use tr_geom::neck::{check_radius, FillCells};
    use tr_model::{Contour, PourSettings, Rect};
    let mil = tr_model::units::UNITS_PER_MIL;
    let s = budget_board();
    let mut b = BoardBuilder::from_board(s.board);
    let full = Contour::rect(Rect::new(
        Point::new(MM / 2, MM / 2),
        Point::new(100 * MM - MM / 2, 100 * MM - MM / 2),
    ));
    let polys: Vec<_> = [0u8, 1]
        .iter()
        .map(|&l| {
            b.add_polygon(
                "GND",
                Layer::Copper(l),
                full.clone(),
                Some(s.gnd),
                PourSettings::default(),
            )
        })
        .collect();
    let _ = b.take_changes();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(12_500 * UM);
    cache.pour_all(&mut g, &mut b, &rule);
    let mut cells = Vec::new();
    let mut tol = 0;
    for p in &polys {
        let poly = b.board().polygon(*p).unwrap();
        tol = tr_geom::model::pour_tol(poly.settings.arc_tolerance);
        cells.push(FillCells::of_model_fill(poly.fill.as_ref().unwrap(), tol));
    }
    let h = check_radius(8 * mil, tol);
    let mut blocks = Vec::new();
    for ci in 0..cells.len() {
        for k in 0..12i64 {
            let (bx, by) = (5 + (k * 37) % 85, 5 + (k * 53) % 85);
            blocks.push((
                ci,
                BBox {
                    min: Point::new(bx * MM, by * MM),
                    max: Point::new((bx + 5) * MM, (by + 5) * MM),
                },
            ));
        }
    }
    (cells, blocks, h, tol)
}

#[test]
fn budget_opening_profile_measured() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (cells, blocks, h, tol) = gnd_block_windows();
    let p = opening::opening_profile(&cells, &blocks, h, tol);
    println!(
        "BUDGET opening profile (h {:.1} um, tol {:.1} um): {p}",
        h as f64 / UM as f64,
        tol as f64 / UM as f64
    );
    assert!(p.v_out > 0);
}

#[test]
fn budget_tiled_opening_measured() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (cells, blocks, h, tol) = gnd_block_windows();
    for tile in [1250 * UM, 2500 * UM] {
        let r = opening::tiled_opening(&cells, &blocks, h, tol, tile);
        println!(
            "BUDGET tiled opening (GND top + inner, h {:.1} um): {r}",
            h as f64 / UM as f64
        );
        assert!(r.worst < h as f64);
    }
}

/// tr-model 0.14.1 reads the polygon flags (REMOVENECKS / REMOVEISLANDSBYAREA /
/// POUROVER / REMOVEDEAD) correctly, so corpus polygons now pour with neck
/// removal and island-by-area removal switched on. Same interactive path as
/// `timing_budget_model_repour_after_move_under_50ms`, with RefEDA's default values
/// for those options (necks < 5 mil, islands < 2.5 mil²) and both pour-over
/// modes: full pour < 500 ms, re-pour per move < 50 ms.
#[test]
fn timing_budget_model_repour_corpus_settings() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    use tr_geom::model::PourCache;
    use tr_model::{Contour, PourSettings, Rect};
    let mil = 254 * UM / 10;
    for (pour_over, neck) in [(true, 0), (true, 5 * mil), (false, 5 * mil)] {
        let s = budget_board();
        let mut b = BoardBuilder::from_board(s.board);
        let outline = Contour::rect(Rect::new(
            Point::new(MM / 2, MM / 2),
            Point::new(100 * MM - MM / 2, 100 * MM - MM / 2),
        ));
        let st = PourSettings {
            pour_over_same_net: pour_over,
            remove_dead_copper: true,
            min_neck: neck,
            min_island_area: 2.5 * (mil as f64) * (mil as f64),
            ..PourSettings::default()
        };
        for l in [0u8, 1] {
            b.add_polygon("GND", Layer::Copper(l), outline.clone(), Some(s.gnd), st);
        }
        let rule = ModelClearance::new(b.board());
        // run 79: the full pour is timed twice from scratch and the faster
        // run counts (as the other budgets take a median of several runs) –
        // on the shared 2-core containers one run swung by up to ~200 ms,
        // and the 2 × 500 ms guard failed by < 1 ms on unchanged code
        let b0 = b.clone();
        let mut full = Duration::MAX;
        let (mut g, mut cache) = (
            from_model(b.board()),
            PourCache::new(PourCache::RECOMMENDED_TILE),
        );
        for _ in 0..2 {
            b = b0.clone();
            g = from_model(b.board());
            cache = PourCache::new(PourCache::RECOMMENDED_TILE);
            let t0 = Instant::now();
            cache.pour_all(&mut g, &mut b, &rule);
            full = full.min(t0.elapsed());
        }
        let pieces: usize = b
            .board()
            .polygons()
            .iter()
            .map(|p| p.fill.as_ref().map_or(0, |f| f.len()))
            .sum();
        assert!(pieces > 0, "pours empty");
        let tracks: Vec<_> = b
            .board()
            .tracks()
            .iter()
            .filter(|t| t.layer == Layer::Copper(0))
            .map(|t| t.id)
            .collect();
        let mut times = Vec::new();
        let d = Point::new(450 * UM, -300 * UM);
        for i in 0..15 {
            let id = tracks[(i * 7919 + 13) % tracks.len()];
            {
                let tr = b.track_mut(id).unwrap();
                tr.start = tr.start + d;
                tr.end = tr.end + d;
            }
            let t = Instant::now();
            let changed = sync(&mut g, b.board(), id.into());
            cache.update(&mut g, &mut b, &rule, &changed);
            times.push(t.elapsed());
        }
        let m = median(times.clone());
        let worst = *times.iter().max().unwrap();
        println!(
            "BUDGET model_repour corpus settings (necks {:.0} mil, islands 2.5 mil², pour over same net {pour_over}): pour_all 2 pours {:.1} ms ({pieces} pieces), re-pour median {:.1} ms, worst {:.1} ms",
            neck as f64 / mil as f64,
            full.as_secs_f64() * 1e3,
            m.as_secs_f64() * 1e3,
            worst.as_secs_f64() * 1e3
        );
        assert!(
            full < perf::budget(Duration::from_millis(1000)),
            "pour_all of 2 pours {full:?} >= 2 x 500 ms"
        );
        assert!(
            m < perf::budget(Duration::from_millis(50)),
            "re-pour {m:?} >= 50 ms"
        );
    }
}

/// Rule areas in a big pour: only the copper near an area is compared, not the whole outline of the fill again for
/// each.
#[test]
fn timing_budget_keepout_areas_in_a_big_pour() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    use tr_geom::model::{check_keepouts, pour_all};
    use tr_model::{
        Board, Contour, KeepoutGeom, KeepoutRestrict, LayerSet, PourSettings, Rect, Shape,
    };
    let top = Layer::Copper(0);
    let all = Contour::rect(Rect::new(Point::new(0, 0), Point::new(200 * MM, 200 * MM)));
    let mut b = Board::builder(2, 1_600 * UM);
    b.outline(all.clone());
    let (gnd, sig) = (b.net("GND"), b.net("SIG"));
    for i in 0..3600 {
        let at = Point::new((3 + 3 * (i / 60)) * MM, (3 + 3 * (i % 60)) * MM);
        b.add_via(at, 600 * UM, 300 * UM, Some(sig));
    }
    // the pour keeps the piece that reaches its net
    b.add_via(Point::new(MM, MM), 600 * UM, 300 * UM, Some(gnd));
    b.add_polygon("P", top, all, Some(gnd), PourSettings::default());
    for i in 0..40 {
        let at = Point::new((10 + 4 * i) * MM, (10 + 4 * i) * MM);
        b.add_keepout(
            LayerSet::One(top),
            KeepoutGeom::Area(Shape::new(Contour::circle(at, MM))),
            KeepoutRestrict {
                vias: false,
                ..KeepoutRestrict::default()
            },
        );
    }
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    pour_all(&mut g, &mut b, &rule);
    let t = Instant::now();
    let found = check_keepouts(&g, b.board());
    let t = t.elapsed();
    println!("BUDGET keepout areas: {:.1} ms", t.as_secs_f64() * 1e3);
    assert!(found.is_empty(), "{found:?}");
    assert!(t < perf::budget(Duration::from_millis(300)), "{t:?}");
}
