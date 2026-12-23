//! `OnlineConn` with incremental component labels: equal to a fresh build
//! after random edits on boards with giant shorted components (the random
//! budget board), and the per-edit cost no longer walks those components.

use crate::perf;

use std::time::{Duration, Instant};
use tr_geom::conn::{Connectivity, OnlineConn};
use tr_geom::model::{from_model, gid, ModelClearance, PourCache};
use tr_geom::shape::{MM, UM};
use tr_geom::synth::{generate, GenSpec, Rng};
use tr_model::*;

fn same(a: &OnlineConn, b: &OnlineConn, nets: &[NetId], ctx: &str) {
    assert_eq!(a.opens(), b.opens(), "{ctx}");
    assert_eq!(a.short_pairs(), b.short_pairs(), "{ctx}");
    for n in nets {
        assert_eq!(a.islands(*n), b.islands(*n), "{ctx} net {n:?}");
    }
}

/// Random moves, removals, net changes and re-adds (tracks, vias) on a
/// random board with pours; regions path for the pours.
#[test]
fn online_conn_equals_fresh_on_random_boards() {
    for seed in [5u64, 17] {
        let s = generate(&GenSpec {
            n_layers: 4,
            size: 40 * MM,
            pads: 400,
            tracks: 2000,
            vias: 100,
            nets: 60,
            seed,
        });
        let mut b = BoardBuilder::from_board(s.board);
        let full = Contour::rect(Rect::new(Point::new(MM, MM), Point::new(39 * MM, 39 * MM)));
        b.add_polygon(
            "GND",
            Layer::Copper(1),
            full,
            Some(s.gnd),
            PourSettings::default(),
        );
        let _ = b.take_changes();
        let rule = ModelClearance::new(b.board());
        let mut g = from_model(b.board());
        let mut cache = PourCache::new(5 * MM);
        cache.pour_all(&mut g, &mut b, &rule);
        let _ = b.take_changes();
        let nets: Vec<NetId> = b.board().nets().iter().map(|n| n.id).collect();
        let mut oc = OnlineConn::full(&g);
        let (c0, p0) = Connectivity::build_with_shorts(&g);
        assert_eq!(oc.opens(), c0.opens());
        assert_eq!(oc.short_pairs(), p0);
        let mut r = Rng::new(seed);
        for step in 0..120 {
            let tracks: Vec<TrackId> = b.board().tracks().iter().map(|t| t.id).collect();
            let id = tracks[r.range(0, tracks.len() as i64 - 1) as usize];
            match step % 6 {
                0..=2 => {
                    let d = Point::new(r.range(-800, 800) * UM, r.range(-800, 800) * UM);
                    let t = b.track_mut(id).unwrap();
                    t.start = t.start + d;
                    t.end = t.end + d;
                }
                3 => {
                    b.remove(id);
                }
                4 => {
                    let n = nets[r.range(0, nets.len() as i64 - 1) as usize];
                    b.track_mut(id).unwrap().net = Some(n);
                }
                _ => {
                    let p = Point::new(r.range(2, 38) * MM, r.range(2, 38) * MM);
                    let q = Point::new(p.x + r.range(-3, 3) * MM, p.y + r.range(-3, 3) * MM);
                    let n = nets[r.range(0, nets.len() as i64 - 1) as usize];
                    b.add_track(Layer::Copper(r.range(0, 3) as u8), p, q, 200 * UM, Some(n));
                    if r.chance(0.5) {
                        b.add_via(q, 600 * UM, 300 * UM, Some(n));
                    }
                }
            }
            let applied = cache.apply(&mut g, &mut b, &rule);
            let regions: Vec<_> = cache
                .dirty()
                .iter()
                .map(|(p, rr)| (gid(*p), rr.clone()))
                .collect();
            oc.update_with_regions(&g, &applied.synced, &regions);
            if step % 10 == 9 {
                same(
                    &oc,
                    &OnlineConn::full(&g),
                    &nets,
                    &format!("seed {seed} step {step}"),
                );
            }
        }
        same(
            &oc,
            &OnlineConn::full(&g),
            &nets,
            &format!("seed {seed} end"),
        );
    }
}

/// Budget board (2 000 pads, 10 000 tracks, 500 vias, 4 GND pours): giant
/// shorted components. Per moved track the connectivity update must not walk
/// them: median < 1 ms (release).
#[test]
fn timing_budget_online_conn_per_edit() {
    let s = generate(&GenSpec::budget());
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
    let t = Instant::now();
    let mut oc = OnlineConn::full(&g);
    let t_full = t.elapsed();
    let nets: Vec<NetId> = b.board().nets().iter().map(|n| n.id).collect();
    let tracks: Vec<TrackId> = b.board().tracks().iter().map(|t| t.id).collect();
    let mut r = Rng::new(4);
    let mut times = Vec::new();
    for _ in 0..41 {
        let id = tracks[r.range(0, tracks.len() as i64 - 1) as usize];
        let d = Point::new(r.range(-300, 300) * UM, r.range(-300, 300) * UM);
        let tr = b.track_mut(id).unwrap();
        tr.start = tr.start + d;
        tr.end = tr.end + d;
        let applied = cache.apply(&mut g, &mut b, &rule);
        let regions: Vec<_> = cache
            .dirty()
            .iter()
            .map(|(p, rr)| (gid(*p), rr.clone()))
            .collect();
        let t = Instant::now();
        oc.update_with_regions(&g, &applied.synced, &regions);
        times.push(t.elapsed());
    }
    same(&oc, &OnlineConn::full(&g), &nets, "budget");
    times.sort();
    let (m, w) = (times[times.len() / 2], times[times.len() - 1]);
    println!(
        "BUDGET online conn: full {:.1} ms; per moved track update median {:.3} ms worst {:.3} ms",
        t_full.as_secs_f64() * 1e3,
        m.as_secs_f64() * 1e3,
        w.as_secs_f64() * 1e3
    );
    if !cfg!(debug_assertions) {
        assert!(m < perf::budget(Duration::from_millis(1)), "median {m:?}");
    }
}

/// Run 25 regression: two changed objects in a chain W – X – Y – Z (ids
/// ascending) both move away. Step 1 used to drop X from Y's neighbour list
/// before Y's old neighbours were taken, so Y left with one neighbour, seeded
/// no split, and W and Z stayed one piece.
#[test]
fn chain_of_changed_objects_splits() {
    let mut b = BoardBuilder::new(2, 1600 * UM);
    b.outline(Contour::rect(Rect::new(
        Point::new(0, 0),
        Point::new(60 * MM, 20 * MM),
    )));
    let n = b.net("A");
    let l = Layer::Copper(0);
    let w = 200 * UM;
    let p = |x: i64| Point::new(x * MM, 10 * MM);
    let _tw = b.add_track(l, p(1), p(5), w, Some(n));
    let tx = b.add_track(l, p(5), p(10), w, Some(n));
    let ty = b.add_track(l, p(10), p(15), w, Some(n));
    let _tz = b.add_track(l, p(15), p(20), w, Some(n));
    let mut g = from_model(b.board());
    let _ = b.take_changes();
    let mut oc = OnlineConn::full(&g);
    assert_eq!(oc.islands(n).map(|v| v.len()), Some(1));
    for (id, y) in [(tx, 2), (ty, 18)] {
        let t = b.track_mut(id).unwrap();
        t.start.y = y * MM;
        t.end.y = y * MM;
    }
    let ch = b.take_changes();
    tr_geom::model::sync_changes(&mut g, b.board(), &ch);
    let ids: Vec<u64> = tr_geom::model::changed_ids(&ch)
        .into_iter()
        .map(|x| x.0 .0)
        .collect();
    oc.update(&g, &ids);
    let fresh = OnlineConn::full(&g);
    assert_eq!(fresh.islands(n).map(|v| v.len()), Some(4));
    same(&oc, &fresh, &[n], "chain");
}

/// Several objects changed per update (like a component move or flip):
/// random groups of 2–6 tracks moved / removed / re-netted together.
#[test]
fn online_conn_equals_fresh_with_multi_object_edits() {
    for seed in [3u64, 29] {
        let s = generate(&GenSpec {
            n_layers: 4,
            size: 30 * MM,
            pads: 250,
            tracks: 1500,
            vias: 80,
            nets: 40,
            seed,
        });
        let mut b = BoardBuilder::from_board(s.board);
        let g0 = from_model(b.board());
        let mut g = g0;
        let _ = b.take_changes();
        let nets: Vec<NetId> = b.board().nets().iter().map(|n| n.id).collect();
        let mut oc = OnlineConn::full(&g);
        let mut r = Rng::new(seed);
        for step in 0..150 {
            let tracks: Vec<TrackId> = b.board().tracks().iter().map(|t| t.id).collect();
            let k = r.range(2, 6) as usize;
            // a connected-ish group: a random track and its id neighbours (routed in sequence)
            let i0 = r.range(0, tracks.len() as i64 - 1 - k as i64) as usize;
            let d = Point::new(r.range(-1500, 1500) * UM, r.range(-1500, 1500) * UM);
            for &id in &tracks[i0..i0 + k] {
                match r.range(0, 5) {
                    0 => {
                        b.remove(id);
                    }
                    1 => {
                        b.track_mut(id).unwrap().net =
                            Some(nets[r.range(0, nets.len() as i64 - 1) as usize])
                    }
                    _ => {
                        let t = b.track_mut(id).unwrap();
                        t.start = t.start + d;
                        t.end = t.end + d;
                    }
                }
            }
            let ch = b.take_changes();
            tr_geom::model::sync_changes(&mut g, b.board(), &ch);
            let ids: Vec<u64> = tr_geom::model::changed_ids(&ch)
                .into_iter()
                .map(|x| x.0 .0)
                .collect();
            oc.update(&g, &ids);
            if step % 5 == 4 {
                same(
                    &oc,
                    &OnlineConn::full(&g),
                    &nets,
                    &format!("seed {seed} step {step}"),
                );
            }
        }
    }
}
