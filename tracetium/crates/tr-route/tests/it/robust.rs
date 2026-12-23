//! Hostile editor input (run 80): the router lives in the editor's process, so a panic is a
//! crash of the whole application. Cursor positions far outside the board (up to a metre), the
//! same position again and again, jumps between the board's corners, layer changes on every
//! event, commits without an update, updates after commit / cancel. Nothing may panic, every
//! preview and commit must stay clean, and far-off cursors must not blow the frame budget.

use crate::common;
use crate::perf;

use std::time::Instant;

use tr_route::drag::{DragSession, DragSettings, DragTarget};
use tr_route::gen::{dense_two_layer, DenseBoardSpec, Rng, MM};
use tr_route::geom::{Pt, PtExt};
use tr_route::item::{ConstClearance, NetId, Shape};
use tr_route::line::CornerMode;
use tr_route::router::{RouteMode, RouteSettings, Router, ShoveFallback, Transaction};
use tr_route::tune::{MeanderSettings, TuneSession};
use tr_route::world::World;

const CL: i64 = MM / 8;

/// First fuzz seed (`TR_ROUTE_FUZZ_FIRST`, default 0) – to replay one failing seed (count
/// assertions at the end of a test may then fail; the per-seed checks run first).
fn fuzz_first() -> u64 {
    std::env::var("TR_ROUTE_FUZZ_FIRST")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

fn seeds(default: u64) -> u64 {
    std::env::var("TR_ROUTE_FUZZ_SEEDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn apply(w: &World, t: &Transaction) -> World {
    let mut w = w.clone();
    for id in &t.removed {
        assert!(w.remove(*id).is_some(), "removed id {id} not on board");
    }
    for it in &t.added {
        w.insert(it.clone());
    }
    w
}

fn violations(w: &World, cp: &ConstClearance) -> usize {
    w.iter().map(|it| w.colliding(it, cp).len()).sum()
}

/// A hostile cursor near `cur` on the 40 mm board: far outside (up to 1 m), on a board corner,
/// the same point, a 1 nm step, or an ordinary move.
fn hostile(rng: &mut Rng, cur: Pt) -> Pt {
    match rng.range(0, 6) {
        0 => Pt::new(
            rng.range(-1000 * MM, 1000 * MM),
            rng.range(-1000 * MM, 1000 * MM),
        ),
        1 => Pt::new(rng.range(-60 * MM, 100 * MM), rng.range(-60 * MM, 100 * MM)),
        2 => {
            let c = [0, 40 * MM];
            Pt::new(c[rng.range(0, 2) as usize], c[rng.range(0, 2) as usize])
        }
        3 => cur,
        4 => Pt::new(cur.x + 1, cur.y - 1),
        _ => Pt::new(
            cur.x + rng.range(-5 * MM, 5 * MM),
            cur.y + rng.range(-5 * MM, 5 * MM),
        ),
    }
}

/// `TR_ROUTE_SLOW_MS=<ms>`: report frames slower than that (with the phase profile when the
/// `prof` feature is on).
fn slow(ms: f64, what: impl Fn() -> String) {
    if std::env::var("TR_ROUTE_SLOW_MS")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .is_some_and(|l| ms > l)
    {
        eprintln!("slow {ms:.1} ms: {} {:?}", what(), tr_route::prof::take());
    }
}

fn p95(mut v: Vec<f64>) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    v[((v.len() as f64 * 0.95) as usize).min(v.len() - 1)]
}

#[test]
fn timing_router_survives_hostile_cursors() {
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(CL);
    assert_eq!(violations(&w, &cp), 0);
    let corners = [
        CornerMode::Mitred45 {
            diagonal_first: false,
        },
        CornerMode::Mitred45 {
            diagonal_first: true,
        },
        CornerMode::Ortho90 { x_first: false },
        CornerMode::AnyAngle,
    ];
    let modes = [
        RouteMode::Walkaround,
        RouteMode::Shove,
        RouteMode::HighlightCollisions,
    ];
    let (mut times, mut commits, mut sessions) = (Vec::new(), 0, 0);
    let mut worst = (0.0, 0);
    let mut gate_worst: f64 = 0.0;
    for seed in fuzz_first()..seeds(60) {
        let mut rng = Rng::new(90_000 + seed);
        let mode = modes[(seed % 3) as usize];
        let settings = RouteSettings {
            mode,
            corner: corners[(seed / 3 % 4) as usize],
            arc_radius: if rng.chance(50) { MM / 2 } else { 0 },
            shove_fallback: if rng.chance(50) {
                ShoveFallback::Limit
            } else {
                ShoveFallback::Walkaround
            },
            width: MM / 5,
            via_layers: (0, 1),
            ..RouteSettings::default()
        };
        let mut r = Router::new(&w, &cp, settings.clone());
        // update / commit before start: errors, not panics
        assert!(r.update(Pt::new(0, 0)).is_err());
        assert!(r.commit().is_err());
        r.cancel();
        let net = NetId(20_000 + seed);
        // start anywhere, also off the board and on top of copper
        let p0 = if rng.chance(25) {
            Pt::new(rng.range(-50 * MM, 90 * MM), rng.range(-50 * MM, 90 * MM))
        } else {
            Pt::new(rng.range(MM, 39 * MM), rng.range(MM, 39 * MM))
        };
        let mut layer = (rng.next_u64() % 2) as u8;
        if r.start(p0, layer, net).is_err() {
            continue;
        }
        sessions += 1;
        // commit straight after start (nothing drawn): no panic, clean
        if rng.chance(15) {
            if let Ok(tx) = r.commit() {
                assert_eq!(
                    violations(&apply(&w, &tx), &cp),
                    0,
                    "seed {seed}: empty commit"
                );
            }
            continue;
        }
        let mut cur = p0;
        for step in 0..10 {
            if rng.chance(20) {
                layer = 1 - layer;
                let _ = r.switch_layer(layer);
                continue;
            }
            let c = hostile(&mut rng, cur);
            tr_route::prof::take();
            let clock = common::FrameClock::start();
            let pv = r.update(c);
            let ms = clock.wall_ms();
            gate_worst = gate_worst.max(clock.gate_ms());
            times.push(ms);
            if ms > worst.0 {
                worst = (ms, seed);
            }
            if std::env::var("TR_ROUTE_SLOW_MS")
                .ok()
                .and_then(|v| v.parse::<f64>().ok())
                .is_some_and(|l| ms > l)
            {
                eprintln!(
                    "slow hostile update seed {seed} step {step} {mode:?} {:?}: {cur:?} -> {c:?} {ms:.1} ms {:?}",
                    settings.corner,
                    tr_route::prof::take()
                );
            }
            let Ok(pv) = pv else { continue };
            if mode != RouteMode::HighlightCollisions {
                // the preview (new copper + shoved copper) is clean
                let mut after = w.clone();
                for id in &pv.removed {
                    after.remove(*id);
                }
                for it in pv.changed.iter().chain(&pv.items) {
                    after.insert(it.clone());
                }
                assert_eq!(
                    violations(&after, &cp),
                    0,
                    "seed {seed} step {step}: dirty preview at {c:?}"
                );
            }
            cur = c;
        }
        match r.commit() {
            Ok(tx) => {
                commits += 1;
                if mode != RouteMode::HighlightCollisions {
                    assert_eq!(
                        violations(&apply(&w, &tx), &cp),
                        0,
                        "seed {seed}: dirty commit"
                    );
                }
            }
            Err(_) => r.cancel(),
        }
        // after commit / cancel: no session
        assert!(r.update(cur).is_err());
        r.cancel();
    }
    let p = p95(times.clone());
    eprintln!(
        "hostile router: {sessions} sessions, {commits} commits, {} updates p95 {p:.2} ms, worst {:.2} ms (seed {})",
        times.len(),
        worst.0,
        worst.1
    );
    assert!(sessions > 20);
    if !cfg!(debug_assertions) {
        assert!(
            p < perf::slacked(16.0),
            "hostile cursor p95 {p:.2} ms over the 16 ms budget"
        );
        // run 83: long grid searches pause at the frame budget (were up to 18 ms per frame)
        assert!(
            gate_worst < perf::slacked(16.0),
            "hostile router frame {gate_worst:.2} ms"
        );
    }
}

#[test]
fn timing_drag_and_tune_survive_hostile_cursors() {
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(CL);
    let tracks: Vec<(u64, Pt, Pt)> = w
        .iter()
        .filter_map(|it| match it.shape {
            Shape::Track { a, b, .. } if !it.locked && a.dist(b) > MM as f64 => Some((it.id, a, b)),
            _ => None,
        })
        .collect();
    let vias: Vec<(u64, Pt)> = w
        .iter()
        .filter_map(|it| match it.shape {
            Shape::Via { p, .. } if !it.locked => Some((it.id, p)),
            _ => None,
        })
        .collect();
    assert!(!tracks.is_empty() && !vias.is_empty());
    let mut times = Vec::new();
    let (mut drags, mut tunes) = (0, 0);
    for seed in fuzz_first()..seeds(60) {
        let mut rng = Rng::new(95_000 + seed);
        // drag
        let settings = DragSettings {
            mode: if seed % 2 == 0 {
                RouteMode::Shove
            } else {
                RouteMode::Walkaround
            },
            ..DragSettings::default()
        };
        let (target, base) = match seed % 3 {
            0 => {
                let (id, a, b) = tracks[rng.range(0, tracks.len() as i64) as usize];
                (
                    DragTarget::Segment(id),
                    Pt::new((a.x + b.x) / 2, (a.y + b.y) / 2),
                )
            }
            1 => {
                let (id, a, _) = tracks[rng.range(0, tracks.len() as i64) as usize];
                (DragTarget::Corner { id, grab: a }, a)
            }
            _ => {
                let (id, p) = vias[rng.range(0, vias.len() as i64) as usize];
                (DragTarget::Via(id), p)
            }
        };
        let mut ds = DragSession::new(&w, &cp, settings);
        assert!(ds.update(base).is_err());
        assert!(ds.commit().is_none());
        if ds.start(target).is_ok() {
            drags += 1;
            let mut cur = base;
            for _ in 0..8 {
                let c = hostile(&mut rng, cur);
                tr_route::prof::take();
                let t0 = Instant::now();
                let r = ds.update(c).cloned();
                times.push(t0.elapsed().as_secs_f64() * 1e3);
                slow(*times.last().unwrap(), || {
                    format!("seed {seed} drag {cur:?} -> {c:?}")
                });
                if let Ok(r) = r {
                    let mut after = w.clone();
                    for id in &r.removed {
                        after.remove(*id);
                    }
                    for it in &r.added {
                        after.insert(it.clone());
                    }
                    assert_eq!(
                        violations(&after, &cp),
                        0,
                        "seed {seed}: dirty drag at {c:?}"
                    );
                    cur = c;
                }
            }
            if let Some(tx) = ds.commit() {
                assert_eq!(
                    violations(&apply(&w, &tx), &cp),
                    0,
                    "seed {seed}: dirty drag commit"
                );
            }
            assert!(ds.update(cur).is_err());
            ds.cancel();
        }
        // length tuning: cursor anywhere, targets from below the base length to far above
        let (id, a, b) = tracks[rng.range(0, tracks.len() as i64) as usize];
        let ms = MeanderSettings::for_track(MM / 5, CL);
        let mut ts = TuneSession::new(&w, &cp, ms, 0.0);
        if seed % 2 == 0 {
            ts.shove = Some(tr_route::shove::ShoveSettings::default());
        }
        assert!(ts.update(a).is_err());
        if ts.start(id, a).is_err() {
            continue;
        }
        tunes += 1;
        let base_len = ts.base_length().unwrap();
        ts.target = match rng.range(0, 4) {
            0 => 0.0,
            1 => base_len * 50.0,
            _ => base_len + rng.range(MM, 8 * MM) as f64,
        };
        let mut cur = b;
        for _ in 0..6 {
            let c = hostile(&mut rng, cur);
            tr_route::prof::take();
            let t0 = Instant::now();
            let r = ts.update(c).cloned();
            times.push(t0.elapsed().as_secs_f64() * 1e3);
            slow(*times.last().unwrap(), || {
                format!("seed {seed} tune {cur:?} -> {c:?}")
            });
            if r.is_ok() {
                cur = c;
            }
        }
        // settle at the last cursor, then commit
        let mut n = 0;
        while !ts.is_settled() && n < 100 {
            let _ = ts.update(cur);
            n += 1;
        }
        if let Some(tx) = ts.commit() {
            assert_eq!(
                violations(&apply(&w, &tx), &cp),
                0,
                "seed {seed}: dirty tune commit"
            );
        }
        ts.cancel();
        assert!(ts.update(cur).is_err());
    }
    let p = p95(times.clone());
    eprintln!(
        "hostile drag / tune: {drags} drags, {tunes} tunes, {} updates p95 {p:.2} ms, max {:.2} ms",
        times.len(),
        times.iter().cloned().fold(0.0, f64::max)
    );
    assert!(drags > 20 && tunes > 20);
    if !cfg!(debug_assertions) {
        assert!(
            p < perf::slacked(16.0),
            "hostile drag / tune p95 {p:.2} ms over the 16 ms budget"
        );
    }
}

/// Run 80: a slanted track a metre long (a head drawn to a cursor far off the board) is indexed
/// by the cells its copper touches, not by every cell of its box (≈ 400 000 of 1 mm) – insert,
/// queries along it and removal stay cheap, and queries still find it.
#[test]
fn timing_long_slanted_tracks_are_cheap_to_index() {
    let mut w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(CL);
    let t0 = Instant::now();
    for i in 0..20 {
        let a = Pt::new(-400 * MM - i * MM, -840 * MM);
        let b = Pt::new(40 * MM, i * MM / 10);
        let id = w.insert(tr_route::item::Item {
            id: 0,
            net: NetId(30_000),
            shape: Shape::Track {
                a,
                b,
                width: MM / 5,
                layer: 0,
            },
            locked: false,
        });
        // a probe on the track's middle finds it
        let m = Pt::new((a.x + b.x) / 2, (a.y + b.y) / 2);
        let probe = tr_route::item::Item {
            id: 0,
            net: NetId(30_001),
            shape: Shape::Via {
                p: m,
                diameter: MM / 2,
                layers: (0, 1),
            },
            locked: false,
        };
        assert!(w.colliding(&probe, &cp).contains(&id));
        assert!(w.remove(id).is_some());
        assert!(w.colliding(&probe, &cp).is_empty());
    }
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    eprintln!("20 metre-long slanted tracks inserted, queried, removed: {ms:.2} ms");
    if !cfg!(debug_assertions) {
        assert!(ms < perf::slacked(50.0), "{ms:.2} ms");
    }
}

/// Run 80: the diff-pair router under the same hostile cursors (both modes, layer changes on
/// any event, commit before update, update after commit / cancel).
#[test]
fn timing_pair_router_survives_hostile_cursors() {
    use tr_route::diffpair::{PairMode, PairRouter, PairStyle, PairVia};
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(CL);
    let via = PairVia {
        diameter: MM * 3 / 5,
        layers: (0, 1),
    };
    let (mut times, mut sessions, mut commits, mut clean_previews) = (Vec::new(), 0, 0, 0);
    let mut gate_worst: f64 = 0.0;
    for seed in fuzz_first()..seeds(60) {
        let mut rng = Rng::new(97_000 + seed);
        let net = 40_000 + 2 * seed;
        let style = PairStyle {
            net_p: NetId(net),
            net_n: NetId(net + 1),
            width: MM * 3 / 20,
            gap: MM / 5,
            layer: 0,
            max_uncoupled: 2 * MM,
        };
        let mut pr = PairRouter::new(&w, &cp, style);
        pr.mode = if seed % 2 == 0 {
            PairMode::Shove
        } else {
            PairMode::Walkaround
        };
        // before start: nothing to update or commit
        assert!(pr.update(Pt::new(0, 0)).is_none());
        assert!(pr.commit().is_none());
        pr.cancel();
        let p0 = if rng.chance(25) {
            Pt::new(rng.range(-50 * MM, 90 * MM), rng.range(-50 * MM, 90 * MM))
        } else {
            Pt::new(rng.range(3 * MM, 37 * MM), rng.range(3 * MM, 37 * MM))
        };
        let h = style.pitch() / 2;
        pr.start(Pt::new(p0.x, p0.y + h), Pt::new(p0.x, p0.y - h));
        sessions += 1;
        let mut cur = p0;
        let mut layer = 0;
        for _ in 0..8 {
            if rng.chance(20) {
                layer = 1 - layer;
                let _ = pr.switch_layer(layer, via);
                continue;
            }
            let c = hostile(&mut rng, cur);
            tr_route::prof::take();
            let clock = common::FrameClock::start();
            let reached = pr.update(c).map(|r| r.reached);
            times.push(clock.wall_ms());
            gate_worst = gate_worst.max(clock.gate_ms());
            slow(*times.last().unwrap(), || {
                format!("seed {seed} pair route {cur:?} -> {c:?}")
            });
            if reached.is_some() {
                cur = c;
            }
            let pv = pr.preview();
            if pv.clean {
                clean_previews += 1;
                let mut shown = w.clone();
                for id in &pv.removed {
                    assert!(shown.remove(*id).is_some(), "seed {seed}: unknown id {id}");
                }
                for it in pv.items.iter().chain(&pv.changed) {
                    shown.insert(it.clone());
                }
                if std::env::var("TR_ROUTE_DIAG").is_ok() && violations(&shown, &cp) > 0 {
                    for it in shown.iter() {
                        for o in shown.colliding(it, &cp) {
                            eprintln!(
                                "  {:?} {:?}\n   x {:?} {:?}",
                                it.net,
                                it.shape,
                                shown.get(o).map(|x| x.net),
                                shown.get(o).map(|x| &x.shape)
                            );
                        }
                    }
                    for it in &pv.items {
                        eprintln!("  item {:?} {:?}", it.net, it.shape);
                    }
                }
                assert_eq!(
                    violations(&shown, &cp),
                    0,
                    "seed {seed}: dirty clean-preview at {c:?}"
                );
            }
        }
        if let Some(tx) = pr.commit() {
            commits += 1;
            assert_eq!(
                violations(&apply(&w, &tx), &cp),
                0,
                "seed {seed}: dirty pair commit"
            );
        }
        pr.cancel();
        assert!(pr.update(cur).is_none());
    }
    let p = p95(times.clone());
    eprintln!(
        "hostile pair router: {sessions} sessions, {commits} commits, {clean_previews} clean previews, {} updates p95 {p:.2} ms, max {:.2} ms",
        times.len(),
        times.iter().cloned().fold(0.0, f64::max)
    );
    if !cfg!(debug_assertions) {
        assert!(
            p < perf::slacked(16.0),
            "hostile pair p95 {p:.2} ms over the 16 ms budget"
        );
        // run 83: the centreline searches share a frame budget (were up to 19 ms per frame)
        assert!(
            gate_worst < perf::slacked(16.0),
            "hostile pair frame {gate_worst:.2} ms"
        );
    }
}

/// Run 81: pair tuning and the pair drags (segment, corner, via pair) under hostile cursors, on
/// pairs the pair router just laid on the dense board (some with a layer change: via pairs).
/// No panic, every result and commit clean, update p95 within the budget.
#[test]
fn timing_pair_tune_and_pair_drags_survive_hostile_cursors() {
    use tr_route::diffpair::{
        pair_meander_settings, PairMode, PairRouter, PairStyle, PairTuneSession, PairVia,
    };
    use tr_route::tune::MeanderStyle;
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(CL);
    let via = PairVia {
        diameter: MM * 3 / 5,
        layers: (0, 1),
    };
    let (mut times, mut pairs, mut tunes, mut drags, mut via_drags) = (Vec::new(), 0, 0, 0, 0);
    // run 85: thread-CPU maximum of the pair-tune frames (hostile and settling updates)
    let mut tune_gate: f64 = 0.0;
    for seed in fuzz_first()..seeds(60) {
        let mut rng = Rng::new(98_000 + seed);
        let net = 50_000 + 2 * seed;
        let style = PairStyle {
            net_p: NetId(net),
            net_n: NetId(net + 1),
            width: MM * 3 / 20,
            gap: MM / 5,
            layer: 0,
            max_uncoupled: 2 * MM,
        };
        // lay a pair: a few ordinary moves, maybe a layer change in between
        let mut pr = PairRouter::new(&w, &cp, style);
        pr.mode = PairMode::Shove;
        let p0 = Pt::new(rng.range(5 * MM, 35 * MM), rng.range(5 * MM, 35 * MM));
        let h = style.pitch() / 2;
        pr.start(Pt::new(p0.x, p0.y + h), Pt::new(p0.x, p0.y - h));
        let mut cur = p0;
        for k in 0..4 {
            if k == 2 && rng.chance(50) {
                let _ = pr.switch_layer(1, via);
            }
            let c = Pt::new(
                (cur.x + rng.range(-6 * MM, 10 * MM)).clamp(2 * MM, 38 * MM),
                (cur.y + rng.range(-6 * MM, 6 * MM)).clamp(2 * MM, 38 * MM),
            );
            if pr.update(c).is_some() {
                cur = c;
            }
        }
        let Some(tx) = pr.commit() else { continue };
        let w2 = apply(&w, &tx);
        assert_eq!(violations(&w2, &cp), 0, "seed {seed}: dirty pair");
        let tracks: Vec<(u64, Pt, Pt)> = w2
            .iter()
            .filter(|it| it.net == style.net_p)
            .filter_map(|it| match it.shape {
                Shape::Track { a, b, .. } if a.dist(b) > MM as f64 / 2.0 => Some((it.id, a, b)),
                _ => None,
            })
            .collect();
        if tracks.is_empty() {
            continue;
        }
        pairs += 1;
        let (id, a, b) = tracks[rng.range(0, tracks.len() as i64) as usize];
        let mid = Pt::new((a.x + b.x) / 2, (a.y + b.y) / 2);

        // pair tuning
        let ms = pair_meander_settings(&style, MeanderStyle::Accordion);
        let mut ts = PairTuneSession::new(&w2, &cp, style, ms, 0.0);
        if seed % 2 == 0 {
            ts.shove = Some(tr_route::shove::ShoveSettings::default());
        }
        assert!(ts.update(mid).is_err());
        assert!(ts.commit().is_none());
        if ts.start(id, mid).is_ok() {
            tunes += 1;
            let (lp, ln) = ts.base_lengths().unwrap();
            let base = (lp + ln) / 2.0;
            ts.target = match rng.range(0, 4) {
                0 => 0.0,
                1 => base * 50.0,
                _ => base + rng.range(MM, 8 * MM) as f64,
            };
            let mut cur = mid;
            for _ in 0..6 {
                let c = hostile(&mut rng, cur);
                tr_route::prof::take();
                let clock = common::FrameClock::start();
                let r = ts.update(c).cloned();
                times.push(clock.wall_ms());
                tune_gate = tune_gate.max(clock.gate_ms());
                slow(*times.last().unwrap(), || {
                    format!("seed {seed} pair tune {cur:?} -> {c:?}")
                });
                if let Ok(r) = r {
                    let mut after = w2.clone();
                    for i in &r.removed {
                        after.remove(*i);
                    }
                    for it in &r.added {
                        after.insert(it.clone());
                    }
                    assert_eq!(
                        violations(&after, &cp),
                        0,
                        "seed {seed}: dirty pair tune at {c:?}"
                    );
                    cur = c;
                }
            }
            let mut n = 0;
            while !ts.is_settled() && n < 200 {
                let (_, ms) = common::gate_timed(|| ts.update(cur).is_ok());
                tune_gate = tune_gate.max(ms);
                slow(ms, || {
                    format!("seed {seed} pair tune settling frame {n} at {cur:?}")
                });
                n += 1;
            }
            if let Some(tx) = ts.commit() {
                assert_eq!(
                    violations(&apply(&w2, &tx), &cp),
                    0,
                    "seed {seed}: dirty pair tune commit"
                );
            }
            ts.cancel();
            assert!(ts.update(cur).is_err());
        }

        // pair drags: segment / corner, and the via pair when the pair changed layers
        let pvia = w2.iter().find_map(|it| match it.shape {
            Shape::Via { .. } if it.net == style.net_p => Some(it.id),
            _ => None,
        });
        let mut targets = vec![
            (
                DragTarget::PairSegment {
                    id,
                    partner: style.net_n,
                    max_pitch: 2 * style.pitch(),
                },
                mid,
            ),
            (
                DragTarget::PairCorner {
                    id,
                    partner: style.net_n,
                    max_pitch: 2 * style.pitch(),
                    grab: a,
                },
                a,
            ),
        ];
        if let Some(v) = pvia {
            let Shape::Via { p, .. } = w2.get(v).unwrap().shape else {
                unreachable!()
            };
            targets.push((
                DragTarget::PairVia {
                    id: v,
                    partner: style.net_n,
                    max_dist: 2 * MM,
                },
                p,
            ));
        }
        for (k, (target, base)) in targets.into_iter().enumerate() {
            let settings = DragSettings {
                mode: if (seed + k as u64).is_multiple_of(2) {
                    RouteMode::Shove
                } else {
                    RouteMode::Walkaround
                },
                ..DragSettings::default()
            };
            let is_via = matches!(target, DragTarget::PairVia { .. });
            let mut ds = DragSession::new(&w2, &cp, settings);
            assert!(ds.update(base).is_err());
            if ds.start(target).is_err() {
                continue;
            }
            drags += 1;
            via_drags += is_via as usize;
            let mut cur = base;
            for _ in 0..8 {
                let c = hostile(&mut rng, cur);
                tr_route::prof::take();
                let t0 = Instant::now();
                let r = ds.update(c).cloned();
                times.push(t0.elapsed().as_secs_f64() * 1e3);
                slow(*times.last().unwrap(), || {
                    format!("seed {seed} pair drag {k} {cur:?} -> {c:?}")
                });
                if let Ok(r) = r {
                    let mut after = w2.clone();
                    for i in &r.removed {
                        after.remove(*i);
                    }
                    for it in &r.added {
                        after.insert(it.clone());
                    }
                    assert_eq!(
                        violations(&after, &cp),
                        0,
                        "seed {seed}: dirty pair drag at {c:?}"
                    );
                    cur = c;
                }
            }
            if rng.chance(30) {
                ds.cancel();
                assert!(ds.commit().is_none());
                continue;
            }
            if let Some(tx) = ds.commit() {
                assert_eq!(
                    violations(&apply(&w2, &tx), &cp),
                    0,
                    "seed {seed}: dirty pair drag commit"
                );
            }
            assert!(ds.update(cur).is_err());
        }
    }
    let p = p95(times.clone());
    eprintln!(
        "hostile pair tune / drags: {pairs} pairs, {tunes} tunes, {drags} drags ({via_drags} via pairs), {} updates p95 {p:.2} ms, max {:.2} ms; pair-tune frame max {tune_gate:.2} ms (thread CPU)",
        times.len(),
        times.iter().cloned().fold(0.0, f64::max)
    );
    assert!(pairs > 15 && tunes > 10 && drags > 20);
    if !cfg!(debug_assertions) {
        assert!(
            p < perf::slacked(16.0),
            "hostile pair tune / drag p95 {p:.2} ms over the 16 ms budget"
        );
        // run 85: corner checks reordered (≈ 6 ms worst on 1000 seeds); 12 ms leaves room for
        // slower machines while catching a return of the 15 – 25 ms corner-phase frames
        assert!(
            tune_gate < 12.0,
            "hostile pair-tune frame {tune_gate:.2} ms (thread CPU)"
        );
    }
}

/// Run 84: `drag::pick_target` on pairs the pair router just laid on the dense board (with and
/// without a via pair): a grabbed via pair is a `PairVia`, grabbed members are mostly pair
/// drags; far-off and empty points pick nothing; every picked target survives hostile drag
/// updates with clean previews and a clean, settled commit.
#[test]
fn picks_on_router_made_pairs_start_clean_pair_drags() {
    use tr_route::diffpair::{PairMode, PairRouter, PairStyle, PairVia};
    use tr_route::drag::{pick_target, PickPair};
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(CL);
    let via = PairVia {
        diameter: MM * 3 / 5,
        layers: (0, 1),
    };
    let (mut pairs, mut pair_picks, mut plain, mut via_pairs) = (0, 0, 0, 0);
    for seed in fuzz_first()..seeds(150) {
        let mut rng = Rng::new(84_000 + seed);
        let net = 60_000 + 2 * seed;
        let style = PairStyle {
            net_p: NetId(net),
            net_n: NetId(net + 1),
            width: MM * 3 / 20,
            gap: MM / 5,
            layer: 0,
            max_uncoupled: 2 * MM,
        };
        let mut pr = PairRouter::new(&w, &cp, style);
        pr.mode = PairMode::Shove;
        let p0 = Pt::new(rng.range(5 * MM, 35 * MM), rng.range(5 * MM, 35 * MM));
        let h = style.pitch() / 2;
        pr.start(Pt::new(p0.x, p0.y + h), Pt::new(p0.x, p0.y - h));
        let mut cur = p0;
        for k in 0..4 {
            if k == 2 && rng.chance(50) {
                let _ = pr.switch_layer(1, via);
            }
            let c = Pt::new(
                (cur.x + rng.range(-6 * MM, 10 * MM)).clamp(2 * MM, 38 * MM),
                (cur.y + rng.range(-6 * MM, 6 * MM)).clamp(2 * MM, 38 * MM),
            );
            if pr.update(c).is_some() {
                cur = c;
            }
        }
        let Some(tx) = pr.commit() else { continue };
        let w2 = apply(&w, &tx);
        pairs += 1;
        let ctx = |n: NetId| {
            let partner = if n == style.net_p {
                style.net_n
            } else if n == style.net_n {
                style.net_p
            } else {
                return None;
            };
            Some(PickPair {
                partner,
                max_pitch: 2 * style.pitch(),
                max_via_dist: 2 * MM,
            })
        };
        let mut grabs: Vec<(Pt, u8)> = Vec::new();
        for it in w2.iter().filter(|it| it.net == style.net_p) {
            match it.shape {
                Shape::Via { p, .. } => {
                    let t = pick_target(&w2, p, 0, &ctx);
                    assert!(
                        matches!(t, Some(DragTarget::PairVia { partner, .. }) if partner == style.net_n),
                        "seed {seed}: via pair picked as {t:?}"
                    );
                    via_pairs += 1;
                    grabs.push((p, 0));
                }
                Shape::Track { a, b, layer, .. } if a.dist(b) > MM as f64 => {
                    grabs.push((Pt::new((a.x + b.x) / 2, (a.y + b.y) / 2), layer));
                }
                _ => {}
            }
        }
        // far off / empty: nothing
        assert_eq!(pick_target(&w2, Pt::new(-900 * MM, 5), 0, &ctx), None);
        for (g, layer) in grabs {
            let Some(t) = pick_target(&w2, g, layer, &ctx) else {
                panic!("seed {seed}: nothing picked on a member at {g:?}");
            };
            match t {
                DragTarget::PairSegment { .. }
                | DragTarget::PairCorner { .. }
                | DragTarget::PairVia { .. } => pair_picks += 1,
                _ => plain += 1,
            }
            let mut ds = DragSession::new(&w2, &cp, DragSettings::default());
            ds.start(t)
                .unwrap_or_else(|e| panic!("seed {seed}: {t:?} {e:?}"));
            let mut c = g;
            for _ in 0..4 {
                c = hostile(&mut rng, c);
                if let Ok(r) = ds.update(c) {
                    let mut after = w2.clone();
                    for i in &r.removed {
                        after.remove(*i);
                    }
                    for it in &r.added {
                        after.insert(it.clone());
                    }
                    assert_eq!(violations(&after, &cp), 0, "seed {seed}: {t:?} at {c:?}");
                }
            }
            if let Some(tx) = ds.commit() {
                assert_eq!(violations(&apply(&w2, &tx), &cp), 0, "seed {seed}: commit");
            }
        }
    }
    eprintln!(
        "picks on router pairs: {pairs} pairs, {pair_picks} pair drags ({via_pairs} via pairs), \
         {plain} single-member drags"
    );
    assert!(
        pairs > 25 && pair_picks > plain,
        "{pairs}: {pair_picks} vs {plain}"
    );
}
