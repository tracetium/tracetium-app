//! Length tuning (meanders).

use crate::common;
use crate::perf;

use std::time::Instant;

use tr_model::{mm, Board, BoardBuilder, Layer, Point, Rect};
use tr_route::geom::{path_length, Pt};
use tr_route::item::{ConstClearance, Item, NetId, Shape};
use tr_route::line::is_octilinear;
use tr_route::model::{import, BoardRules};
use tr_route::tune::{
    length_for_delay, tune_chain, tune_path, MeanderSettings, MeanderStyle, TuneResult, TuneStatus,
};
use tr_route::world::World;

const W: i64 = 20_000_000; // 0.2 mm
const CL: i64 = 15_000_000; // 0.15 mm
const NET: NetId = NetId(7);

fn track(a: Pt, b: Pt, net: NetId) -> Item {
    Item {
        id: 0,
        net,
        shape: Shape::Track {
            a,
            b,
            width: W,
            layer: 0,
        },
        locked: false,
    }
}

fn world_with(path: &[Pt], extra: &[Item]) -> World {
    let mut w = World::new(mm(1.0));
    for s in path.windows(2) {
        w.insert(track(s[0], s[1], NET));
    }
    for it in extra {
        w.insert(it.clone());
    }
    w
}

fn clean(w: &World, path: &[Pt], cp: &ConstClearance) -> bool {
    path.windows(2)
        .all(|s| w.colliding(&track(s[0], s[1], NET), cp).is_empty())
}

/// Segments of the tuned path that are more than 2·spacing apart *along the path* keep at least
/// `spacing` between their centre lines (the track never folds back onto itself).
fn self_spacing_ok(path: &[Pt], spacing: f64) -> bool {
    let segs: Vec<_> = path.windows(2).map(|w| (w[0], w[1])).collect();
    for i in 0..segs.len() {
        let mut between = 0.0;
        for j in i + 1..segs.len() {
            if between < 2.0 * spacing {
                between += path_length(&[segs[j].0, segs[j].1]);
                continue;
            }
            let d = tr_route::geom::dist_seg_seg(segs[i].0, segs[i].1, segs[j].0, segs[j].1);
            if d < spacing - 2.0 {
                return false;
            }
        }
    }
    true
}

#[test]
fn accordion_reaches_target_on_straight_track() {
    let path = [Pt::new(0, 0), Pt::new(mm(20.0), 0)];
    let w = world_with(&path, &[]);
    let cp = ConstClearance(CL);
    let s = MeanderSettings::for_track(W, CL);
    let r = tune_path(&w, &cp, &path, W, NET, 0, mm(30.0) as f64, &s);
    assert_eq!(r.status, TuneStatus::Reached, "{r:?}");
    assert!((r.length - mm(30.0) as f64).abs() <= s.tolerance);
    assert!(r.bumps >= 2);
    assert_eq!(r.path[0], path[0]);
    assert_eq!(*r.path.last().unwrap(), path[1]);
    // single-sided, amplitude bounded
    assert!(r
        .path
        .iter()
        .all(|p| p.y >= 0 && p.y <= (s.max_amplitude as f64 * 1.5) as i64));
    assert!(self_spacing_ok(&r.path, s.spacing as f64));
    assert!(clean(&w, &r.path, &cp));
}

#[test]
fn square_bumps_on_axis_track_are_octilinear() {
    let path = [Pt::new(0, 0), Pt::new(mm(20.0), 0)];
    let w = world_with(&path, &[]);
    let cp = ConstClearance(CL);
    let s = MeanderSettings {
        chamfer: 0,
        ..MeanderSettings::for_track(W, CL)
    };
    let r = tune_path(&w, &cp, &path, W, NET, 0, mm(26.0) as f64, &s);
    assert_eq!(r.status, TuneStatus::Reached);
    assert!(is_octilinear(&r.path));
}

#[test]
fn trombone_uses_both_sides() {
    let path = [Pt::new(0, 0), Pt::new(mm(20.0), 0)];
    let w = world_with(&path, &[]);
    let cp = ConstClearance(CL);
    let s = MeanderSettings {
        style: MeanderStyle::Trombone,
        ..MeanderSettings::for_track(W, CL)
    };
    let r = tune_path(&w, &cp, &path, W, NET, 0, mm(30.0) as f64, &s);
    assert_eq!(r.status, TuneStatus::Reached);
    assert!(r.path.iter().any(|p| p.y > 0) && r.path.iter().any(|p| p.y < 0));
    assert!(self_spacing_ok(&r.path, s.spacing as f64));
}

#[test]
fn obstacle_on_one_side_moves_bumps_to_the_other() {
    let path = [Pt::new(0, 0), Pt::new(mm(20.0), 0)];
    // foreign track 0.5 mm above the line: no room for a left (upward) bump
    let wall = track(Pt::new(0, mm(0.5)), Pt::new(mm(20.0), mm(0.5)), NetId(99));
    let w = world_with(&path, &[wall]);
    let cp = ConstClearance(CL);
    let s = MeanderSettings::for_track(W, CL);
    let r = tune_path(&w, &cp, &path, W, NET, 0, mm(28.0) as f64, &s);
    assert_eq!(r.status, TuneStatus::Reached, "{r:?}");
    assert!(r.path.iter().all(|p| p.y <= 0), "all bumps below the line");
    assert!(clean(&w, &r.path, &cp));
}

#[test]
fn boxed_in_track_reports_short_and_long() {
    let path = [Pt::new(0, 0), Pt::new(mm(10.0), 0)];
    let walls = [
        track(Pt::new(0, mm(0.4)), Pt::new(mm(10.0), mm(0.4)), NetId(98)),
        track(Pt::new(0, -mm(0.4)), Pt::new(mm(10.0), -mm(0.4)), NetId(99)),
    ];
    let w = world_with(&path, &walls);
    let cp = ConstClearance(CL);
    let s = MeanderSettings::for_track(W, CL);
    let r = tune_path(&w, &cp, &path, W, NET, 0, mm(15.0) as f64, &s);
    assert!(matches!(r.status, TuneStatus::Short { .. }), "{r:?}");
    assert!(clean(&w, &r.path, &cp));
    let r = tune_path(&w, &cp, &path, W, NET, 0, mm(8.0) as f64, &s);
    assert!(matches!(r.status, TuneStatus::Long { .. }));
    assert_eq!(r.path, path.to_vec());
}

#[test]
fn small_residual_grows_last_bump() {
    let path = [Pt::new(0, 0), Pt::new(mm(20.0), 0)];
    let w = world_with(&path, &[]);
    let cp = ConstClearance(CL);
    let s = MeanderSettings::for_track(W, CL);
    for extra in [0.05, 0.13, 0.4, 1.0, 2.7, 6.1] {
        let r = tune_path(&w, &cp, &path, W, NET, 0, mm(20.0 + extra) as f64, &s);
        assert_eq!(r.status, TuneStatus::Reached, "extra {extra} mm: {r:?}");
    }
}

#[test]
fn l_shaped_track_keeps_self_spacing() {
    let path = [
        Pt::new(0, 0),
        Pt::new(mm(10.0), 0),
        Pt::new(mm(10.0), mm(10.0)),
    ];
    let w = world_with(&path, &[]);
    let cp = ConstClearance(CL);
    let s = MeanderSettings::for_track(W, CL);
    for left in [true, false] {
        let s = MeanderSettings {
            left_first: left,
            ..s
        };
        let r = tune_path(&w, &cp, &path, W, NET, 0, mm(28.0) as f64, &s);
        assert_eq!(r.status, TuneStatus::Reached, "{r:?}");
        assert!(
            self_spacing_ok(&r.path, s.spacing as f64),
            "left_first={left}"
        );
    }
}

#[test]
fn deterministic() {
    let path = [Pt::new(0, 0), Pt::new(mm(15.0), mm(15.0))];
    let w = world_with(&path, &[]);
    let cp = ConstClearance(CL);
    let s = MeanderSettings::for_track(W, CL);
    let a = tune_path(&w, &cp, &path, W, NET, 0, mm(30.0) as f64, &s);
    let b = tune_path(&w, &cp, &path, W, NET, 0, mm(30.0) as f64, &s);
    assert_eq!(a, b);
    assert_eq!(a.status, TuneStatus::Reached);
}

#[test]
fn delay_target_converts_to_length() {
    // 100 ps at εeff = 4 → 100 · 0.29979 / 2 = 14.99 mm
    let l = length_for_delay(100.0, 4.0);
    assert!((l / mm(1.0) as f64 - 14.989_6).abs() < 1e-3);
}

/// tune_chain on an tr-model board: chain of three segments, rule clearance, re-import clean.
#[test]
fn tune_chain_on_board() {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(40.0, 30.0)));
    let n = b.net("CLK");
    let other = b.net("D0");
    let t = b.add_track(
        Layer::Copper(0),
        Point::mm(2.0, 10.0),
        Point::mm(10.0, 10.0),
        mm(0.2),
        Some(n),
    );
    b.add_track(
        Layer::Copper(0),
        Point::mm(10.0, 10.0),
        Point::mm(20.0, 10.0),
        mm(0.2),
        Some(n),
    );
    b.add_track(
        Layer::Copper(0),
        Point::mm(20.0, 10.0),
        Point::mm(25.0, 15.0),
        mm(0.2),
        Some(n),
    );
    b.add_track(
        Layer::Copper(0),
        Point::mm(2.0, 11.0),
        Point::mm(20.0, 11.0),
        mm(0.2),
        Some(other),
    );
    let board = b.build();
    let w = import(&board);
    let cp = BoardRules::new(&board);
    let s = MeanderSettings::for_track(mm(0.2), cp_clear(&board));
    let ct = tune_chain(&w, &cp, t.0, mm(32.0) as f64, &s).expect("movable chain");
    assert_eq!(ct.removed.len(), 3);
    assert_eq!(ct.result.status, TuneStatus::Reached, "{:?}", ct.result);
    let mut bb = BoardBuilder::from_board(board);
    for id in &ct.removed {
        bb.remove(tr_model::ObjectId(*id));
    }
    for it in &ct.added {
        let Shape::Track {
            a,
            b: e,
            width,
            layer,
        } = it.shape
        else {
            panic!()
        };
        bb.add_track(Layer::Copper(layer), a, e, width, Some(n));
    }
    let after = bb.build();
    let w2 = import(&after);
    let cp2 = BoardRules::new(&after);
    for it in w2.iter() {
        assert!(w2.colliding(it, &cp2).is_empty(), "violation at {it:?}");
    }
    let len: f64 = after
        .tracks()
        .iter()
        .filter(|t| t.net == Some(n))
        .map(|t| path_length(&[t.start, t.end]))
        .sum();
    assert!((len - mm(32.0) as f64).abs() <= s.tolerance);
    // bumps went below (the D0 track is 1 mm above)
    assert!(after
        .tracks()
        .iter()
        .filter(|t| t.net == Some(n) && t.start.x < mm(20.0))
        .all(|t| t.start.y <= mm(10.0)));
}

fn cp_clear(b: &Board) -> i64 {
    b.defaults().clearance
}

/// Budget: tuning a 50 mm track to +50 % length < 16 ms (release).
#[test]
fn timing_perf_tune_p95() {
    let path = [
        Pt::new(0, 0),
        Pt::new(mm(25.0), 0),
        Pt::new(mm(50.0), mm(25.0)),
    ];
    let mut extra = Vec::new();
    for k in 0..60 {
        let y = mm(3.0) + k * mm(0.5);
        extra.push(track(
            Pt::new(0, y),
            Pt::new(mm(20.0), y),
            NetId(100 + k as u64),
        ));
        extra.push(track(
            Pt::new(0, -y),
            Pt::new(mm(20.0), -y),
            NetId(200 + k as u64),
        ));
    }
    let w = world_with(&path, &extra);
    let cp = ConstClearance(CL);
    let s = MeanderSettings::for_track(W, CL);
    let target = path_length(&path) * 1.5;
    let mut times = Vec::new();
    for _ in 0..40 {
        let t0 = Instant::now();
        let r = tune_path(&w, &cp, &path, W, NET, 0, target, &s);
        times.push(t0.elapsed().as_secs_f64() * 1e3);
        assert_eq!(r.status, TuneStatus::Reached);
    }
    times.sort_by(f64::total_cmp);
    let p95 = times[times.len() * 95 / 100];
    println!(
        "tune: p50={:.3} ms p95={:.3} ms",
        times[times.len() / 2],
        p95
    );
    if !cfg!(debug_assertions) {
        assert!(p95 < perf::slacked(16.0), "tune p95 {p95} ms over budget");
    }
}

/// Interactive tuning session: meanders only between the grab point and the cursor, the
/// target reached, one transaction, deterministic; a short drag tunes the whole chain; on a
/// U-shaped track the meanders keep away from the other leg.
#[test]
fn tune_session_places_meanders_in_the_dragged_region() {
    use tr_route::tune::{TuneError, TuneSession};
    let cp = ConstClearance(CL);
    let ms = MeanderSettings::for_track(W, CL);
    let path = [Pt::new(0, 0), Pt::new(mm(50.0), 0)];
    let w = world_with(&path, &[]);
    let id = w.iter().next().unwrap().id;
    let target = mm(60.0) as f64;
    let mut ts = TuneSession::new(&w, &cp, ms, target);
    assert_eq!(ts.update(Pt::new(0, 0)).err(), Some(TuneError::NotTuning));
    ts.start(id, Pt::new(mm(10.0), 0)).unwrap();
    let t0 = Instant::now();
    let r = ts.update(Pt::new(mm(30.0), mm(1.0))).unwrap().clone();
    let ms_t = t0.elapsed().as_secs_f64() * 1e3;
    assert_eq!(r.result.status, TuneStatus::Reached, "{:?}", r.result);
    assert!((r.result.length - target).abs() <= ms.tolerance + 1.0);
    // every vertex off the axis lies in the region 10..30 mm
    for q in r.result.path.iter().filter(|q| q.y != 0) {
        assert!(
            q.x >= mm(10.0) && q.x <= mm(30.0),
            "bump outside the region: {q:?}"
        );
    }
    assert!(clean(&w_minus(&w, id), &r.result.path, &cp));
    assert!(self_spacing_ok(&r.result.path, ms.spacing as f64));
    assert_eq!(r.result.path.first(), Some(&path[0]));
    assert_eq!(r.result.path.last(), Some(&path[1]));
    // deterministic, and the same as a fresh session
    let again = ts.update(Pt::new(mm(30.0), mm(1.0))).unwrap().clone();
    assert_eq!(again, r);
    let tx = ts.commit().expect("one transaction");
    assert_eq!(tx.removed, vec![id]);
    assert!(!ts.is_tuning());
    eprintln!("tune session update {ms_t:.2} ms, {} bumps", r.result.bumps);
    // cursor next to the grab point: the whole chain is the region
    ts.start(id, Pt::new(mm(10.0), 0)).unwrap();
    let r = ts.update(Pt::new(mm(10.2), 0)).unwrap().clone();
    assert_eq!(r.result.status, TuneStatus::Reached);
    assert!(r
        .result
        .path
        .iter()
        .any(|q| q.y != 0 && (q.x < mm(9.0) || q.x > mm(11.0))));
    ts.cancel();
    assert!(ts.commit().is_none());
    // U-shaped track, legs 1.2 mm apart: meanders on the top leg never reach the bottom leg
    let u = [
        Pt::new(0, 0),
        Pt::new(mm(40.0), 0),
        Pt::new(mm(40.0), mm(1.2)),
        Pt::new(0, mm(1.2)),
    ];
    let w = world_with(&u, &[]);
    let id = w.iter().next().unwrap().id;
    let mut ts = TuneSession::new(&w, &cp, ms, path_length(&u) + mm(6.0) as f64);
    ts.start(id, Pt::new(mm(5.0), mm(1.2))).unwrap();
    let r = ts.update(Pt::new(mm(35.0), mm(1.2))).unwrap().clone();
    assert!(
        self_spacing_ok(&r.result.path, ms.spacing as f64),
        "{:?}",
        r.result.path
    );
    let bottom_gap = r
        .result
        .path
        .iter()
        .filter(|q| q.x > mm(1.0) && q.x < mm(39.0) && q.y != 0)
        .map(|q| q.y)
        .min()
        .unwrap();
    assert!(
        bottom_gap >= W + CL - 2,
        "meander too close to the other leg: {bottom_gap}"
    );
    eprintln!("U track: {:?}", r.result.status);
}

fn w_minus(w: &World, id: tr_route::item::ItemId) -> World {
    let mut w = w.clone();
    w.remove(id);
    w
}

/// Budget: tuning-session updates on the dense board (random movable tracks, cursor dragged
/// along the chain, +2 mm) < 16 ms p95; every result clean and deterministic.
#[test]
fn timing_perf_tune_session_dense_board() {
    use tr_route::gen::{dense_two_layer, DenseBoardSpec, Rng};
    use tr_route::tune::TuneSession;
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(MM8);
    let ms = MeanderSettings::for_track(W, MM8);
    let mut rng = Rng::new(17);
    let ids: Vec<_> = w
        .iter()
        .filter(|it| !it.locked && matches!(it.shape, Shape::Track { .. }))
        .map(|it| it.id)
        .collect();
    let (mut times, mut reached, mut n) = (Vec::new(), 0, 0);
    for _ in 0..80 {
        let id = ids[(rng.next_u64() % ids.len() as u64) as usize];
        let Shape::Track { a, b, .. } = w.get(id).unwrap().shape else {
            unreachable!()
        };
        let mut ts = TuneSession::new(&w, &cp, ms, 0.0);
        ts.start(id, a).unwrap();
        ts.target = ts.base_length().unwrap() + mm(2.0) as f64;
        let t0 = Instant::now();
        let r = ts.update(b).unwrap().clone();
        times.push(t0.elapsed().as_secs_f64() * 1e3);
        n += 1;
        if r.result.status == TuneStatus::Reached {
            reached += 1;
        }
        let again = ts.update(b).unwrap().clone();
        assert_eq!(r, again, "deterministic");
        if let Some(tx) = ts.commit() {
            let mut after = w.clone();
            for i in &tx.removed {
                after.remove(*i);
            }
            for it in &tx.added {
                after.insert(it.clone());
            }
            for it in &tx.added {
                assert!(after.colliding(it, &cp).is_empty(), "dirty tune");
            }
        }
    }
    times.sort_by(f64::total_cmp);
    let p95 = times[times.len() * 95 / 100];
    eprintln!("tune session (dense board): n={n} reached {reached}, p95 {p95:.3} ms");
    if !cfg!(debug_assertions) {
        assert!(p95 < perf::slacked(16.0), "p95 {p95:.3} ms over budget");
    }
}

const MM8: i64 = 12_500_000; // 0.125 mm (dense board clearance)

/// Length of an arc corner from a fine sampling of the circle (independent of the tuner's own
/// sweep arithmetic).
fn sampled_arc_len(a: &tr_route::line::ArcCorner) -> f64 {
    let ang = |q: Pt| ((q.y - a.center.y) as f64).atan2((q.x - a.center.x) as f64);
    let (a0, a1) = (ang(a.start), ang(a.end));
    let mut sweep = a1 - a0;
    let tau = std::f64::consts::TAU;
    if a.ccw && sweep < 0.0 {
        sweep += tau;
    }
    if !a.ccw && sweep > 0.0 {
        sweep -= tau;
    }
    let n = 2000;
    let r = a.radius as f64;
    let p = |t: f64| {
        let th = a0 + sweep * t;
        (
            a.center.x as f64 + r * th.cos(),
            a.center.y as f64 + r * th.sin(),
        )
    };
    (0..n)
        .map(|i| {
            let (x0, y0) = p(i as f64 / n as f64);
            let (x1, y1) = p((i + 1) as f64 / n as f64);
            (x1 - x0).hypot(y1 - y0)
        })
        .sum()
}

#[test]
fn arc_meanders_reach_target_with_tangent_quarter_arcs() {
    let cp = ConstClearance(CL);
    for (style, left) in [
        (MeanderStyle::Accordion, true),
        (MeanderStyle::Accordion, false),
        (MeanderStyle::Trombone, true),
    ] {
        for (path, target) in [
            (vec![Pt::new(0, 0), Pt::new(mm(20.0), 0)], mm(30.0)),
            (vec![Pt::new(0, 0), Pt::new(mm(14.0), mm(14.0))], mm(27.0)),
            (vec![Pt::new(0, 0), Pt::new(mm(-15.0), mm(3.0))], mm(19.3)),
        ] {
            let w = world_with(&path, &[]);
            let s = MeanderSettings {
                style,
                left_first: left,
                arcs: true,
                ..MeanderSettings::for_track(W, CL)
            };
            let r = tune_path(&w, &cp, &path, W, NET, 0, target as f64, &s);
            assert_eq!(r.status, TuneStatus::Reached, "{style:?} {path:?}: {r:?}");
            assert_eq!(
                r.arcs.len(),
                4 * r.bumps,
                "{style:?}: every bump corner is an arc"
            );
            assert!(r.bumps >= 1);
            // exact length: chords replaced by the sampled arcs
            let chord_len: f64 = r
                .arcs
                .iter()
                .map(|a| {
                    let i = r
                        .path
                        .iter()
                        .position(|q| *q == a.start)
                        .expect("start on path");
                    let j = r
                        .path
                        .iter()
                        .position(|q| *q == a.end)
                        .expect("end on path");
                    assert!(j > i);
                    path_length(&r.path[i..=j])
                })
                .sum();
            let exact =
                path_length(&r.path) - chord_len + r.arcs.iter().map(sampled_arc_len).sum::<f64>();
            assert!(
                (exact - r.length).abs() < 4.0 * r.arcs.len() as f64 + 1.0,
                "{style:?}: reported {} exact {exact}",
                r.length
            );
            assert!((exact - target as f64).abs() <= s.tolerance + 4.0 * r.arcs.len() as f64);
            for a in &r.arcs {
                // tangent points at the radius, quarter turns
                for q in [a.start, a.end] {
                    let d = ((q.x - a.center.x) as f64).hypot((q.y - a.center.y) as f64);
                    assert!((d - a.radius as f64).abs() <= 2.0, "{a:?}");
                }
                let v1 = (a.start.x - a.center.x, a.start.y - a.center.y);
                let v2 = (a.end.x - a.center.x, a.end.y - a.center.y);
                let dot = (v1.0 as f64 * v2.0 as f64 + v1.1 as f64 * v2.1 as f64)
                    / (a.radius as f64 * a.radius as f64);
                assert!(dot.abs() < 1e-3, "not a quarter arc: {a:?}");
                let cross = v1.0 as f64 * v2.1 as f64 - v1.1 as f64 * v2.0 as f64;
                assert_eq!(cross > 0.0, a.ccw, "turn direction {a:?}");
            }
            assert!(clean(&w, &r.path, &cp));
            assert!(self_spacing_ok(
                &r.path,
                s.spacing as f64 - 2.0 * tr_route::model::arc_tolerance() as f64
            ));
        }
    }
}

#[test]
fn arc_meanders_add_more_per_bump_than_chamfers() {
    // same amplitude budget: rounded corners are longer than chamfers (π/2 vs √2 per c), so
    // reaching the same target never needs more bumps
    let path = [Pt::new(0, 0), Pt::new(mm(30.0), 0)];
    let w = world_with(&path, &[]);
    let cp = ConstClearance(CL);
    let base = MeanderSettings::for_track(W, CL);
    for extra in [3.0, 7.0, 12.0, 21.0] {
        let t = mm(30.0 + extra) as f64;
        let ch = tune_path(&w, &cp, &path, W, NET, 0, t, &base);
        let ar = tune_path(
            &w,
            &cp,
            &path,
            W,
            NET,
            0,
            t,
            &MeanderSettings { arcs: true, ..base },
        );
        assert_eq!(ch.status, TuneStatus::Reached);
        assert_eq!(ar.status, TuneStatus::Reached, "{extra}: {ar:?}");
        assert!(
            ar.bumps <= ch.bumps,
            "{extra}: {} vs {}",
            ar.bumps,
            ch.bumps
        );
        assert!(ch.arcs.is_empty());
        // deterministic
        assert_eq!(
            ar,
            tune_path(
                &w,
                &cp,
                &path,
                W,
                NET,
                0,
                t,
                &MeanderSettings { arcs: true, ..base }
            )
        );
    }
}

/// Meanders that shove: on the dense board the walkaround placement mostly falls short (no
/// room between the neighbours); with `TuneSession::shove` the meanders push the other nets'
/// tracks aside. Every result clean against the board (tuned chain and moved chains),
/// deterministic, never further from the target than the walkaround result; updates < 16 ms
/// p95 (release).
#[test]
fn timing_tune_session_shoves_neighbours_on_dense_board() {
    use tr_route::gen::{dense_two_layer, DenseBoardSpec, Rng};
    use tr_route::shove::ShoveSettings;
    use tr_route::tune::{ChainTune, TuneSession};
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(MM8);
    let ms = MeanderSettings::for_track(W, MM8);
    let mut rng = Rng::new(23);
    let mut attempts = 0;
    let ids: Vec<_> = w
        .iter()
        .filter(|it| !it.locked && matches!(it.shape, Shape::Track { .. }))
        .map(|it| it.id)
        .collect();
    let missing = |r: &TuneStatus| match r {
        TuneStatus::Short { missing } => *missing,
        _ => 0.0,
    };
    let (mut times, mut n) = (Vec::new(), 0);
    let (mut reached_walk, mut reached_shove, mut shoved, mut moved) = (0, 0, 0, 0);
    let (mut miss_walk, mut miss_shove) = (0.0, 0.0);
    for k in 0..120 {
        let id = ids[(rng.next_u64() % ids.len() as u64) as usize];
        let Shape::Track { a, b, .. } = w.get(id).unwrap().shape else {
            unreachable!()
        };
        let mut walk = TuneSession::new(&w, &cp, ms, 0.0);
        walk.start(id, a).unwrap();
        walk.target = walk.base_length().unwrap() + mm([2.0, 4.0, 6.0][k % 3]) as f64;
        let rw = walk.update(b).unwrap().clone();
        let mut ts = TuneSession::new(&w, &cp, ms, walk.target);
        ts.shove = Some(ShoveSettings::default());
        ts.start(id, a).unwrap();
        let sw = tr_route::tune::EffortKind::ShoveWork as usize;
        let (k0, w0) = (
            tr_route::tune::effort_by_kind()[sw],
            tr_route::shove::shove_work(),
        );
        let t0 = Instant::now();
        let r = ts.update(b).unwrap().clone();
        times.push(t0.elapsed().as_secs_f64() * 1e3);
        // run 82: the shove attempts are charged by the pusher segments they examined
        let (k1, w1) = (
            tr_route::tune::effort_by_kind()[sw],
            tr_route::shove::shove_work(),
        );
        assert_eq!(k1 - k0, w1 - w0, "every examined segment charged once");
        assert_eq!(r.shove_attempts > 0, w1 > w0, "work iff a shove was tried");
        n += 1;
        reached_walk += (rw.result.status == TuneStatus::Reached) as usize;
        reached_shove += (r.result.status == TuneStatus::Reached) as usize;
        miss_walk += missing(&rw.result.status);
        miss_shove += missing(&r.result.status);
        assert!(
            missing(&r.result.status) <= missing(&rw.result.status) + 1.0,
            "shove result further from the target"
        );
        assert_eq!(r.shove.moved_chains, r.shoved_chains, "stats");
        attempts += r.shove_attempts;
        if r.shoved_chains > 0 {
            shoved += 1;
            moved += r.shoved_chains;
            assert!(
                r.shove_attempts >= 1 && r.shove.steps >= 1,
                "shove diagnostics"
            );
        } else {
            assert_eq!(r.shove, Default::default());
            let rn = ChainTune {
                shove_attempts: 0,
                ..r.clone()
            };
            assert_eq!(rn, rw, "no shove: same as the walkaround result");
        }
        if rw.result.status == TuneStatus::Reached {
            assert_eq!(r.shove_attempts, 0, "walkaround reached, no shove tried");
        }
        let again = ts.update(b).unwrap().clone();
        assert_eq!(r, again, "deterministic");
        if let Some(tx) = ts.commit() {
            let mut after = w.clone();
            for i in &tx.removed {
                after.remove(*i);
            }
            for it in &tx.added {
                after.insert(it.clone());
            }
            for it in &tx.added {
                assert!(after.colliding(it, &cp).is_empty(), "dirty shoved tune");
            }
        }
    }
    times.sort_by(f64::total_cmp);
    let p95 = times[times.len() * 95 / 100];
    eprintln!(
        "tune session with shove (dense board): n={n} reached {reached_walk} → {reached_shove}, \
         {shoved} sessions moved {moved} chains, missing {:.1} → {:.1} mm in total, \
         {attempts} shove attempts, p95 {p95:.3} ms",
        miss_walk / 1e8,
        miss_shove / 1e8
    );
    assert!(
        reached_shove > reached_walk,
        "shove reaches the target more often"
    );
    // failed full-target shoves retry with lower goals (fewer / lower bumps)
    // (run 59: 0.25 → 0.15 – a failed shove is retried with the bumps on the other side first:
    // 11.4 → 7.5 mm of 56.6 mm left, reached 115 → 117; run 63, ¾- / ½-chamfer retry:
    // walkaround 56.6 → 39.7 mm, reached 100 → 102; shove 7.5 → 1.4 mm, reached 117 → 119)
    assert!(
        reached_walk >= 102 && reached_shove >= 118,
        "{reached_walk} / {reached_shove}"
    );
    assert!(
        miss_walk < 41.5e8,
        "walkaround missing {:.1} mm",
        miss_walk / 1e8
    );
    assert!(
        miss_shove < 0.08 * miss_walk,
        "shove with retries closes most of the missing length"
    );
    if !cfg!(debug_assertions) {
        assert!(p95 < perf::slacked(16.0), "p95 {p95:.3} ms over budget");
    }
}

/// Meanders that shove free vias: a row of vias of another net (each with a layer-1 stub
/// leading away) sits beside the tuned track, too close for a bump. Shoving tracks only cannot
/// help (the vias are obstacles); the second stage leaves free vias to the shove, which moves
/// them out of the meanders' way and drags their stubs along. Clean, deterministic, budget.
#[test]
fn timing_tune_session_shoves_free_vias() {
    use tr_route::shove::ShoveSettings;
    use tr_route::tune::TuneSession;
    let path = [Pt::new(0, 0), Pt::new(mm(30.0), 0)];
    let mut extra = Vec::new();
    for k in 0..30 {
        let x = mm(0.5) + k * mm(1.0);
        let at = Pt::new(x, mm(0.55));
        extra.push(Item {
            id: 0,
            net: NetId(40 + k as u64),
            shape: Shape::Via {
                p: at,
                diameter: mm(0.6),
                layers: (0, 1),
            },
            locked: false,
        });
        extra.push(Item {
            shape: Shape::Track {
                a: at,
                b: Pt::new(x, mm(6.0)),
                width: W,
                layer: 1,
            },
            ..track(at, at, NetId(40 + k as u64))
        });
    }
    // the other side is blocked by locked copper
    extra.push(Item {
        locked: true,
        ..track(
            Pt::new(-mm(1.0), -mm(0.45)),
            Pt::new(mm(31.0), -mm(0.45)),
            NetId(90),
        )
    });
    let w = world_with(&path, &extra);
    let cp = ConstClearance(CL);
    let mut ms = MeanderSettings::for_track(W, CL);
    ms.style = MeanderStyle::Trombone;
    let target = mm(30.0) as f64 + mm(4.0) as f64;
    let id = w.iter().find(|it| it.net == NET).map(|it| it.id).unwrap();
    let mut walk = TuneSession::new(&w, &cp, ms, target);
    walk.start(id, path[0]).unwrap();
    let rw = walk.update(path[1]).unwrap().clone();
    assert!(
        matches!(rw.result.status, TuneStatus::Short { .. }) && rw.result.bumps == 0,
        "walkaround: no room between the vias"
    );
    let mut ts = TuneSession::new(&w, &cp, ms, target);
    ts.shove = Some(ShoveSettings::default());
    ts.start(id, path[0]).unwrap();
    let mut times = Vec::new();
    let mut r = None;
    let mut settled = 0;
    for _ in 0..200 {
        if settled == 15 {
            break;
        }
        // run 83: thread CPU time for the max-frame gate
        let (x, ms) = common::gate_timed(|| ts.update(path[1]).unwrap().clone());
        times.push(ms);
        // run 31: the first updates may stop at the effort cap (pending) and refine
        if !ts.is_settled() {
            continue;
        }
        settled += 1;
        if let Some(prev) = &r {
            assert_eq!(prev, &x, "deterministic");
        }
        r = Some(x);
    }
    assert_eq!(settled, 15, "refines to a settled result");
    let r = r.unwrap();
    times.sort_by(f64::total_cmp);
    let p50 = times[times.len() / 2];
    let max = times[times.len() - 1];
    assert_eq!(r.result.status, TuneStatus::Reached);
    assert!(r.shoved_chains >= 1, "vias moved");
    assert_eq!(r.shove.moved_chains, r.shoved_chains);
    assert!(r.shove_attempts >= 1);
    let tx = ts.commit().expect("tuned");
    let mut after = w.clone();
    for i in &tx.removed {
        after.remove(*i);
    }
    for it in &tx.added {
        after.insert(it.clone());
    }
    let moved_vias = tx
        .added
        .iter()
        .filter(|it| matches!(it.shape, Shape::Via { .. }))
        .count();
    assert!(moved_vias >= 1, "a via moved");
    for it in after.iter() {
        assert!(
            after.colliding(it, &cp).is_empty(),
            "{it:?} collides after the via shove"
        );
    }
    // every via keeps its stub attached
    for v in after.iter() {
        if let Shape::Via { p, .. } = v.shape {
            assert!(
                after.iter().any(|t| t.net == v.net
                    && matches!(t.shape, Shape::Track { a, b, .. } if a == p || b == p)),
                "via {v:?} lost its stub"
            );
        }
    }
    eprintln!(
        "tune shove vias: {} bumps, {} chains / {moved_vias} vias moved, update p50 {p50:.2} ms max {max:.2} ms",
        r.result.bumps, r.shoved_chains
    );
    if !cfg!(debug_assertions) {
        assert!(max < perf::slacked(16.0), "max {max:.2} ms");
    }
}

/// Stroke coherence of the tuning tool (DESIGN §3.23): the cursor is swept along the chain in
/// 20 steps; with `anchor_bumps` (default) the next update keeps ≥ 95 % of the previous
/// update's tuned vertices (walkaround; ≥ 93 % with shove) and far fewer updates replace more
/// than half of them than with the bumps spread over the region; the final results reach the
/// target as often. Deterministic.
#[test]
fn tune_session_bumps_stay_put_while_the_cursor_moves() {
    use tr_route::gen::{dense_two_layer, DenseBoardSpec, Rng};
    use tr_route::shove::ShoveSettings;
    use tr_route::tune::TuneSession;
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(MM8);
    let ms = MeanderSettings::for_track(W, MM8);
    let ids: Vec<_> = w
        .iter()
        .filter(|it| !it.locked && matches!(it.shape, Shape::Track { .. }))
        .map(|it| it.id)
        .collect();
    let mut stats = Vec::new();
    for shove in [false, true] {
        for anchor in [true, false] {
            let mut rng = Rng::new(23);
            let (mut kept, mut prev_n, mut jumps, mut reached) = (0usize, 0usize, 0usize, 0usize);
            for k in 0..120 {
                let id = ids[(rng.next_u64() % ids.len() as u64) as usize];
                let Shape::Track { a, b, .. } = w.get(id).unwrap().shape else {
                    unreachable!()
                };
                let mut ts = TuneSession::new(&w, &cp, ms, 0.0);
                ts.anchor_bumps = anchor;
                if shove {
                    ts.shove = Some(ShoveSettings::default());
                }
                ts.start(id, a).unwrap();
                ts.target = ts.base_length().unwrap() + mm([2.0, 4.0, 6.0][k % 3]) as f64;
                let mut last: Option<Vec<Pt>> = None;
                for j in 1..=20 {
                    let c = Pt::new(a.x + (b.x - a.x) * j / 20, a.y + (b.y - a.y) * j / 20);
                    let r = ts.update(c).unwrap().clone();
                    if j == 20 {
                        reached += (r.result.status == TuneStatus::Reached) as usize;
                        assert_eq!(&r, ts.update(c).unwrap(), "deterministic");
                    }
                    if r.result.bumps == 0 {
                        continue;
                    }
                    let p = r.result.path.clone();
                    if let Some(q) = &last {
                        let set: std::collections::BTreeSet<Pt> = p.iter().copied().collect();
                        let n = q.iter().filter(|v| set.contains(v)).count();
                        kept += n;
                        prev_n += q.len();
                        jumps += (n * 2 < q.len()) as usize;
                        if n * 2 < q.len() && std::env::var("TR_ROUTE_DIAG").is_ok() {
                            eprintln!("jump: shove {shove} anchor {anchor} k {k} step {j}: kept {n}/{}, bumps {}, {:?}", q.len(), r.result.bumps, r.result.status);
                        }
                    }
                    last = Some(p);
                }
            }
            let share = kept as f64 / prev_n.max(1) as f64;
            eprintln!(
                "stroke coherence (shove {shove}, anchored {anchor}): kept {:.1} % of the previous vertices, {jumps} updates replaced more than half, {reached}/120 reached",
                100.0 * share
            );
            stats.push((share, jumps, reached));
        }
    }
    let (walk_on, walk_off, shove_on, shove_off) = (stats[0], stats[1], stats[2], stats[3]);
    // run 22 (packed from the grab point until the region holds the bumps, walkaround on
    // every stretch before a shove, residual on an earlier bump, shortest reaching stretch,
    // look-ahead for full bumps): 99.7 / 99.7 % kept, 4 / 4 jumps – each the one switch from
    // the fallback to the cursor stretch (spread: 81.6 / 76.1 %, 306 / 393 jumps; run 21:
    // 98.0 / 96.7 %, 25 / 60)
    // run 23 (packed to the chain end first in the scan): 100.0 / 100.0 %, 0 / 0 jumps
    // run 25 (residuals split over two bumps): 98 -> 100 of 120 reached without shove
    assert!(walk_on.0 >= 0.995 && shove_on.0 >= 0.995, "{stats:?}");
    assert!(walk_on.2 >= 100, "{stats:?}");
    assert!(walk_on.1 <= 1 && shove_on.1 <= 1, "{stats:?}");
    assert!(
        walk_on.2 >= walk_off.2 && shove_on.2 >= shove_off.2,
        "{stats:?}"
    );
}

/// Stroke coherence along whole chains (run 22): strokes from a grab point at 1/3 of a
/// multi-segment chain forward to its end and backward to its start, the cursor following the
/// chain (around its corners) in 20 steps. Anchored bumps keep the previous update's vertices.
#[test]
fn timing_tune_session_strokes_along_whole_chains() {
    use tr_route::gen::{dense_two_layer, DenseBoardSpec, Rng};
    use tr_route::geom::{along_path, sub_path};
    use tr_route::shove::{chain_of, Overlay, ShoveSettings};
    use tr_route::tune::TuneSession;
    // a sparse board plus random octilinear chains of 3–5 legs (2–6 mm each) on
    // layer 0, placed where clear
    let mut w = dense_two_layer(&DenseBoardSpec {
        fill_percent: 15,
        vias: 60,
        ..DenseBoardSpec::default()
    });
    let cp = ConstClearance(MM8);
    let ms = MeanderSettings::for_track(W, MM8);
    let mut rng = Rng::new(77);
    let dirs = [
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
        (-1, -1),
        (0, -1),
        (1, -1),
    ];
    let mut chain_nets = Vec::new();
    for t in 0..3000 {
        let mut p = Pt::new(rng.range(mm(2.0), mm(38.0)), rng.range(mm(2.0), mm(38.0)));
        let mut d = (rng.next_u64() % 8) as usize;
        let legs = 3 + (rng.next_u64() % 3) as usize;
        let net = NetId(30_000 + t);
        let mut segs = Vec::new();
        for _ in 0..legs {
            let l = rng.range(20, 60) * mm(0.1);
            let (dx, dy) = dirs[d];
            let l = if dx != 0 && dy != 0 { l * 7 / 10 } else { l };
            let q = Pt::new(p.x + dx * l, p.y + dy * l);
            segs.push(track(p, q, net));
            p = q;
            // turn by ±45° or ±90°
            d = (d + [1, 2, 6, 7][(rng.next_u64() % 4) as usize]) % 8;
        }
        let inside = segs.iter().all(|s| {
            let b = s.bbox();
            b.min.x > mm(1.0) && b.min.y > mm(1.0) && b.max.x < mm(39.0) && b.max.y < mm(39.0)
        });
        if inside && segs.iter().all(|s| w.colliding(s, &cp).is_empty()) {
            for s in segs {
                w.insert(s);
            }
            chain_nets.push(net);
        }
    }
    // chains with at least three legs, each once (by its first item)
    let ov = Overlay::new(&w);
    let mut seen = std::collections::BTreeSet::new();
    let mut chains = Vec::new();
    for it in w.iter() {
        if it.locked
            || !matches!(it.shape, Shape::Track { .. })
            || seen.contains(&it.id)
            || !chain_nets.contains(&it.net)
        {
            continue;
        }
        let Some(c) = chain_of(&ov, it.id) else {
            continue;
        };
        seen.extend(c.ids.iter().copied());
        if c.path.len() >= 4 && path_length(&c.path) > mm(6.0) as f64 {
            chains.push((it.id, c.path.clone()));
        }
    }
    assert!(chains.len() >= 20, "{} chains", chains.len());
    let mut stats = Vec::new();
    let mut times = Vec::new();
    for shove in [false, true] {
        for anchor in [true, false] {
            let (mut kept, mut prev_n, mut jumps, mut reached, mut n) = (0, 0, 0, 0, 0);
            for (k, (id, path)) in chains.iter().enumerate() {
                let total = path_length(path);
                let g = total / 3.0;
                let at = |s: f64| {
                    sub_path(path, s, s)
                        .first()
                        .copied()
                        .unwrap_or(if s <= 0.0 {
                            path[0]
                        } else {
                            path[path.len() - 1]
                        })
                };
                let grab = at(g);
                for forward in [true, false] {
                    let mut ts = TuneSession::new(&w, &cp, ms, 0.0);
                    ts.anchor_bumps = anchor;
                    if shove {
                        ts.shove = Some(ShoveSettings::default());
                    }
                    ts.start(*id, grab).unwrap();
                    assert!((along_path(path, grab) - g).abs() < 2.0);
                    ts.target = total + mm([2.0, 4.0, 6.0][k % 3]) as f64;
                    let end = if forward { total } else { 0.0 };
                    let mut last: Option<Vec<Pt>> = None;
                    n += 1;
                    for j in 1..=20 {
                        let s = g + (end - g) * j as f64 / 20.0;
                        let c = at(s);
                        let t0 = std::time::Instant::now();
                        let r = ts.update(c).unwrap().clone();
                        times.push(t0.elapsed().as_secs_f64() * 1e3);
                        if j == 20 {
                            reached += (r.result.status == TuneStatus::Reached) as usize;
                            assert_eq!(&r, ts.update(c).unwrap(), "deterministic");
                            let mut after = w.clone();
                            for i in &r.removed {
                                after.remove(*i);
                            }
                            for it in &r.added {
                                after.insert(it.clone());
                            }
                            for it in &r.added {
                                assert!(after.colliding(it, &cp).is_empty(), "dirty tune");
                            }
                        }
                        if r.result.bumps == 0 {
                            continue;
                        }
                        let p = r.result.path.clone();
                        if let Some(q) = &last {
                            let set: std::collections::BTreeSet<Pt> = p.iter().copied().collect();
                            let m = q.iter().filter(|v| set.contains(v)).count();
                            kept += m;
                            prev_n += q.len();
                            jumps += (m * 2 < q.len()) as usize;
                            if m * 2 < q.len() && std::env::var("TR_ROUTE_DIAG").is_ok() {
                                eprintln!(
                                    "jump: shove {shove} anchor {anchor} chain {k} forward {forward} step {j}: kept {m}/{}, bumps {}, {:?}",
                                    q.len(),
                                    r.result.bumps,
                                    r.result.status
                                );
                            }
                        }
                        last = Some(p);
                    }
                }
            }
            let share = kept as f64 / prev_n.max(1) as f64;
            eprintln!(
                "whole-chain strokes (shove {shove}, anchored {anchor}): kept {:.1} % of the previous vertices, {jumps} updates replaced more than half, {reached}/{n} reached",
                100.0 * share
            );
            stats.push((share, jumps, reached));
        }
    }
    let (walk_on, walk_off, shove_on, shove_off) = (stats[0], stats[1], stats[2], stats[3]);
    times.sort_by(f64::total_cmp);
    let p95 = times[times.len() * 95 / 100];
    eprintln!(
        "whole-chain stroke updates: p50 {:.2} ms, p95 {p95:.2} ms, max {:.2} ms (n = {})",
        times[times.len() / 2],
        times[times.len() - 1],
        times.len()
    );
    if !cfg!(debug_assertions) {
        assert!(
            p95 < perf::slacked(16.0),
            "stroke update p95 {p95:.2} ms over budget"
        );
    }
    // run 22: 98.9 / 98.9 % kept, 9 / 9 jumps, 56 / 58 of 60 reached (spread: 89.3 /
    // 85.6 %, 86 / 113 jumps, 39 / 41 reached); remaining jumps: the switch from the fallback
    // (packed to the chain end, or the whole chain) to the cursor stretch, once per stroke
    // run 23 (own-track rule `spacing`, packed to the chain end first in the scan): 100.0 /
    // 100.0 % kept, 0 / 0 jumps, 60 / 60 of 60 reached
    assert!(walk_on.0 >= 0.99 && shove_on.0 >= 0.99, "{stats:?}");
    assert!(walk_on.1 <= 2 && shove_on.1 <= 2, "{stats:?}");
    assert!(
        walk_on.1 * 4 <= walk_off.1 && shove_on.1 * 4 <= shove_off.1,
        "{stats:?}"
    );
    assert!(
        walk_on.2 >= walk_off.2 && shove_on.2 >= shove_off.2,
        "{stats:?}"
    );
}

/// Placement cache of the tuning session (run 23, DESIGN §3.28): every update of a stroke gives
/// exactly what a fresh session (no earlier updates) gives for the same cursor, while placing
/// far fewer stretches; strokes also go back towards the grab point and the target changes
/// mid-stroke (the cache starts over).
#[test]
fn timing_tune_session_memo_matches_fresh_placements() {
    use tr_route::gen::{dense_two_layer, DenseBoardSpec, Rng};
    use tr_route::shove::ShoveSettings;
    use tr_route::tune::TuneSession;
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(MM8);
    let ms = MeanderSettings::for_track(W, MM8);
    let ids: Vec<_> = w
        .iter()
        .filter(|it| !it.locked && matches!(it.shape, Shape::Track { .. }))
        .map(|it| it.id)
        .collect();
    let (mut placed_memo, mut placed_fresh, mut updates) = (0usize, 0usize, 0usize);
    let (mut t_memo, mut t_fresh) = (Vec::new(), Vec::new());
    for shove in [false, true] {
        let mut rng = Rng::new(31);
        for k in 0..40 {
            let id = ids[(rng.next_u64() % ids.len() as u64) as usize];
            let Shape::Track { a, b, .. } = w.get(id).unwrap().shape else {
                unreachable!()
            };
            let mk = || {
                let mut ts = TuneSession::new(&w, &cp, ms, 0.0);
                if shove {
                    ts.shove = Some(ShoveSettings::default());
                }
                ts
            };
            let mut ts = mk();
            ts.start(id, a).unwrap();
            let base = ts.base_length().unwrap();
            ts.target = base + mm([2.0, 4.0, 6.0][k % 3]) as f64;
            // forward in 24 steps, back to 1/2, the target raised at step 30
            let steps: Vec<i64> = (1..=24).chain((12..24).rev()).collect();
            for (j, &f) in steps.iter().enumerate() {
                if j == 30 {
                    ts.target += mm(1.0) as f64;
                }
                let c = Pt::new(a.x + (b.x - a.x) * f / 24, a.y + (b.y - a.y) * f / 24);
                let before = ts.memo_stats().1;
                let t0 = Instant::now();
                ts.update(c).unwrap();
                t_memo.push(t0.elapsed().as_secs_f64() * 1e3);
                // run 31: an update may stop at the effort cap; settled, it is exact
                let r = ts.settle().unwrap().clone();
                placed_memo += ts.memo_stats().1 - before;
                let mut fresh = mk();
                fresh.start(id, a).unwrap();
                fresh.target = ts.target;
                let t0 = Instant::now();
                fresh.update(c).unwrap();
                t_fresh.push(t0.elapsed().as_secs_f64() * 1e3);
                let q = fresh.settle().unwrap().clone();
                placed_fresh += fresh.memo_stats().1;
                updates += 1;
                assert_eq!(
                    r, q,
                    "shove {shove} stroke {k} step {j}: memo differs from fresh"
                );
            }
        }
    }
    let p95 = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() * 95 / 100]
    };
    let (pm, pf) = (p95(&mut t_memo), p95(&mut t_fresh));
    eprintln!(
        "tune memo: {updates} updates, {placed_memo} placements (fresh {placed_fresh}), update p95 {pm:.2} ms (fresh {pf:.2} ms)"
    );
    assert!(
        placed_memo * 2 <= placed_fresh,
        "{placed_memo} vs {placed_fresh}"
    );
    if !cfg!(debug_assertions) {
        assert!(pm < perf::slacked(16.0), "p95 {pm:.2} ms");
    }
}

/// Meanders keep off the tuned net's own pads (run 23): same-net copper never "collides", so
/// bumps used to start on a large pad (a 2 mm pad held a whole bump). Pads, vias and locked
/// copper of the own net now count like foreign copper for the bumps.
#[test]
fn meanders_keep_off_their_own_pads() {
    for pad_mm in [0.6, 1.0, 1.5, 2.0] {
        let mut b = Board::builder(2, mm(1.6));
        b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(40.0, 20.0)));
        let net = b.net("X");
        for x in [5.0, 15.0] {
            b.add_smd_pad(
                None,
                "1",
                Point::mm(x, 10.0),
                Layer::Copper(0),
                tr_model::PadShape::rect(mm(pad_mm), mm(pad_mm)),
                Some(net),
            );
        }
        b.add_track(
            Layer::Copper(0),
            Point::mm(5.0, 10.0),
            Point::mm(15.0, 10.0),
            mm(0.2),
            Some(net),
        );
        let board = b.build();
        let w = import(&board);
        let cp = BoardRules::new(&board);
        let id = w
            .iter()
            .find(|it| matches!(it.shape, Shape::Track { .. }) && !it.locked)
            .unwrap()
            .id;
        let ms = MeanderSettings::for_track(mm(0.2), mm(0.2));
        let t = tune_chain(&w, &cp, id, mm(18.0) as f64, &ms).unwrap();
        assert_eq!(t.result.status, TuneStatus::Reached, "pad {pad_mm}");
        // every vertex off the track's axis lies outside both pads + clearance
        let h = mm(pad_mm) / 2 + mm(0.2);
        for q in &t.result.path {
            if q.y == mm(10.0) {
                continue;
            }
            for x in [5.0, 15.0] {
                assert!(
                    (q.x - mm(x)).abs() >= h || (q.y - mm(10.0)).abs() >= h,
                    "pad {pad_mm}: meander vertex {q:?} over the pad at x = {x} mm"
                );
            }
        }
    }
}

/// Run 24: legs too short for a straight bump take a bump across the corner – the corner
/// offset outwards, entered and left at right angles. Zig-zag tracks of short 45° / 90° legs:
/// before, no bump at all; now the target is reached, octilinear, clean and self-spaced.
#[test]
fn short_legs_take_bumps_across_the_corners() {
    let cp = ConstClearance(CL);
    let s = MeanderSettings::for_track(W, CL);
    let sp = s.spacing as f64;
    let mut reached = 0;
    let mut cases = 0;
    for leg in [0.5, 0.6, 0.7] {
        for kind in 0..2 {
            let l = mm(leg);
            // staircase: 90° (kind 0) or 45° (kind 1) turns, alternating left / right
            let mut path = vec![Pt::new(-l, 0), Pt::new(0, 0)];
            for i in 0..6 {
                let q = *path.last().unwrap();
                let d = if kind == 0 {
                    if i % 2 == 0 {
                        (0, l)
                    } else {
                        (l, 0)
                    }
                } else if i % 2 == 0 {
                    (l, l)
                } else {
                    (l, 0)
                };
                path.push(Pt::new(q.x + d.0, q.y + d.1));
            }
            let q = *path.last().unwrap();
            path.push(Pt::new(q.x + l, q.y));
            let w = world_with(&path, &[]);
            let base = path_length(&path);
            for extra in [1.0, 2.0] {
                let r = tune_path(&w, &cp, &path, W, NET, 0, base + mm(extra) as f64, &s);
                cases += 1;
                let ok = r.status == TuneStatus::Reached;
                reached += ok as usize;
                if !ok {
                    assert!(leg < 0.6, "leg {leg} kind {kind} +{extra}: {:?}", r.status);
                    eprintln!(
                        "leg {leg} kind {kind} +{extra}: {:?}, {} bumps",
                        r.status, r.bumps
                    );
                    continue;
                }
                assert!(
                    is_octilinear(&r.path),
                    "leg {leg} kind {kind}: not octilinear"
                );
                assert!(clean(&w, &r.path, &cp));
                assert!(
                    self_spacing_ok(&r.path, sp),
                    "leg {leg} kind {kind} +{extra}: folds {:?} from {path:?}",
                    r.path
                );
                let again = tune_path(&w, &cp, &path, W, NET, 0, base + mm(extra) as f64, &s);
                assert_eq!(again.path, r.path, "deterministic");
            }
        }
    }
    eprintln!("short-leg corner bumps: {reached}/{cases} reached");
    // 0.5 mm legs: the staircase's neighbouring legs are closer than a spacing to any bump
    // run 49 (quarter-spacing end margins): 10
    assert!(reached >= 10, "{reached}/{cases}");
}

/// Run 24: bumps on diagonal legs are built in whole diagonal steps – exactly octilinear (every
/// point used to be rounded on its own: segments 10 pm off 45°), and the length still exact.
#[test]
fn diagonal_meanders_are_exactly_octilinear() {
    let cp = ConstClearance(CL);
    for (i, d) in [(1, 1), (-1, 1), (1, -1), (-1, -1)].into_iter().enumerate() {
        for style in [MeanderStyle::Accordion, MeanderStyle::Trombone] {
            let s = MeanderSettings {
                style,
                left_first: i % 2 == 0,
                ..MeanderSettings::for_track(W, CL)
            };
            let path = [
                Pt::new(0, 0),
                Pt::new(d.0 * mm(7.0), d.1 * mm(7.0)),
                Pt::new(d.0 * mm(7.0) + mm(5.0), d.1 * mm(7.0)),
            ];
            let w = world_with(&path, &[]);
            for extra in [0.7, 3.0, 9.0] {
                let target = path_length(&path) + mm(extra) as f64;
                let r = tune_path(&w, &cp, &path, W, NET, 0, target, &s);
                assert_eq!(r.status, TuneStatus::Reached, "{d:?} {style:?} +{extra}");
                assert!(
                    is_octilinear(&r.path),
                    "{d:?} {style:?} +{extra}: {:?}",
                    r.path
                );
                assert!((path_length(&r.path) - r.length).abs() < 1.0);
                assert!(clean(&w, &r.path, &cp));
                assert!(self_spacing_ok(&r.path, s.spacing as f64));
            }
        }
    }
}

/// Run 24 fuzz: random octilinear zig-zag tracks (short and long legs, 45° / 90° turns) with
/// random foreign vias – every tuned path clean, self-spaced, exactly octilinear, deterministic,
/// never longer than the target; corner bumps measured (results with vs. without them are
/// compared on the reach only).
#[test]
fn random_zigzags_tune_clean_and_octilinear() {
    let (reached, n) = zigzag_fuzz(false);
    eprintln!("random zig-zags: {reached}/{n} reached");
    assert_eq!(n, 200);
    // run 23 (no corner bumps): 156; run 25: 165; run 26 (short end legs): 172; run 28
    // (inside bumps at blocked 45° turns): 173; run 49 (quarter-spacing end margins): 182; run 50
    // (the room's end as an entry): 184; run 63 (¾- then ½-chamfer retry): 189 → 194, summed
    // missing 10.15 → 7.52 mm
    assert!(reached >= 193, "{reached}/{n}");
}

/// Run 25: the same zig-zags with arc meanders (straight and corner bumps rounded) – clean,
/// tangent quarter arcs, exact length, self-spaced, deterministic.
#[test]
fn random_zigzags_tune_clean_with_arcs() {
    let (reached, n) = zigzag_fuzz(true);
    eprintln!("random zig-zags (arcs): {reached}/{n} reached");
    assert_eq!(n, 200);
    // run 26: 166; run 28 (inside bumps): 168; run 49 (end margins): 177; run 50 (room's end):
    // 181; run 63 (¾- then ½-chamfer retry): 185 → 192, summed missing 16.33 → 10.38 mm
    assert!(reached >= 191, "{reached}/{n}");
}

/// The random zig-zag case of `seed` (path, foreign vias, world, target), `None` when the
/// path folds onto itself.
fn zigzag_case(
    seed: u64,
    s: &MeanderSettings,
    cp: &ConstClearance,
) -> Option<(Vec<Pt>, Vec<Item>, World, f64)> {
    use tr_route::gen::Rng;
    let dirs = [
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
        (-1, -1),
        (0, -1),
        (1, -1),
    ];
    let mut rng = Rng::new(seed * 7919 + 13);
    let mut dir = rng.range(0, 8) as usize;
    let mut path = vec![Pt::new(0, 0)];
    let legs = rng.range(2, 8);
    for _ in 0..legs {
        let q = *path.last().unwrap();
        let len = mm(0.3) + rng.range(0, mm(3.0));
        let (dx, dy) = dirs[dir];
        let k = if dx != 0 && dy != 0 {
            len * 7 / 10
        } else {
            len
        };
        path.push(Pt::new(q.x + dx * k, q.y + dy * k));
        // turn by ±45° or ±90°
        let t = [1usize, 2, 6, 7][rng.range(0, 4) as usize];
        dir = (dir + t) % 8;
    }
    // the input must not fold onto itself already (meanders keep a spacing from it)
    let room = 2.0 * (s.max_amplitude as f64) + s.spacing as f64;
    let folds = (0..path.len() - 1).any(|i| {
        (i + 2..path.len() - 1).any(|j| {
            tr_route::geom::dist_seg_seg(path[i], path[i + 1], path[j], path[j + 1]) < room
        })
    });
    if folds {
        return None;
    }
    let bb = tr_route::geom::BBox::of_all(&path).inflate(mm(1.5));
    let mut extra = Vec::new();
    for _ in 0..rng.range(0, 12) {
        let p = Pt::new(
            rng.range(bb.min.x, bb.max.x + 1),
            rng.range(bb.min.y, bb.max.y + 1),
        );
        let via = Item {
            id: 0,
            net: NetId(9),
            shape: Shape::Via {
                p,
                diameter: mm(0.5),
                layers: (0, 1),
            },
            locked: false,
        };
        // keep only vias clear of the untuned track
        let probe = world_with(&path, &[]);
        if probe.colliding(&via, cp).is_empty() {
            extra.push(via);
        }
    }
    let w = world_with(&path, &extra);
    let base = path_length(&path);
    let target = base + mm(0.5 + rng.range(0, 30) as f64 / 10.0) as f64;
    Some((path, extra, w, target))
}

fn zigzag_fuzz(arcs: bool) -> (usize, usize) {
    let cp = ConstClearance(CL);
    let s = MeanderSettings {
        arcs,
        ..MeanderSettings::for_track(W, CL)
    };
    let tol = if arcs {
        2.0 * tr_route::model::arc_tolerance() as f64
    } else {
        0.0
    };
    let (mut reached, mut n) = (0, 0);
    let mut missing = 0.0;
    for seed in 0..5000u64 {
        if n == 200 {
            break;
        }
        let Some((path, extra, w, target)) = zigzag_case(seed, &s, &cp) else {
            continue;
        };
        let base = path_length(&path);
        let r = tune_path(&w, &cp, &path, W, NET, 0, target, &s);
        n += 1;
        reached += (r.status == TuneStatus::Reached) as usize;
        missing += (target - r.length).max(0.0);
        if std::env::var("ZZ_DIAG").is_ok() && r.status != TuneStatus::Reached {
            let legs: Vec<String> = path
                .windows(2)
                .map(|w| format!("{:.2}", path_length(w) / mm(1.0) as f64))
                .collect();
            let alone = tune_path(&world_with(&path, &[]), &cp, &path, W, NET, 0, target, &s);
            eprintln!(
                "seed {seed}: need {:.2} mm, {:?}, bumps {}, legs {legs:?}, vias {}, alone {:?}",
                (target - base) / mm(1.0) as f64,
                r.status,
                r.bumps,
                extra.len(),
                alone.status
            );
        }
        assert!(
            r.length <= target + s.tolerance,
            "seed {seed}: longer than the target"
        );
        assert!(clean(&w, &r.path, &cp), "seed {seed}: dirty");
        if arcs {
            check_arc_result(&r, &format!("seed {seed}"));
        } else {
            assert!(
                is_octilinear(&r.path),
                "seed {seed}: not octilinear {:?}",
                r.path
            );
        }
        assert!(
            self_spacing_ok(&r.path, s.spacing as f64 - tol),
            "seed {seed}: folds {:?} from {path:?} ({} bumps)",
            r.path,
            r.bumps
        );
        assert_eq!(r.path[0], path[0]);
        assert_eq!(r.path.last(), path.last());
        let again = tune_path(&w, &cp, &path, W, NET, 0, target, &s);
        assert_eq!(again.path, r.path, "seed {seed}: not deterministic");
    }
    eprintln!(
        "zig-zags (arcs {arcs}): summed missing {:.2} mm",
        missing / mm(1.0) as f64
    );
    (reached, n)
}

/// Every arc of an arc-meander result is a tangent quarter arc on the path, and the reported
/// length is the exact length (chords replaced by the sampled arcs).
fn check_arc_result(r: &tr_route::tune::TuneResult, what: &str) {
    let mut chord_len = 0.0;
    let mut last = 0;
    for a in &r.arcs {
        let i = r
            .path
            .iter()
            .position(|q| *q == a.start)
            .expect("start on path");
        let j = r
            .path
            .iter()
            .position(|q| *q == a.end)
            .expect("end on path");
        assert!(j > i, "{what}: arc backwards {a:?}");
        assert!(i >= last, "{what}: arcs out of path order");
        last = j;
        chord_len += path_length(&r.path[i..=j]);
        for q in [a.start, a.end] {
            let d = ((q.x - a.center.x) as f64).hypot((q.y - a.center.y) as f64);
            assert!((d - a.radius as f64).abs() <= 2.0, "{what}: {a:?}");
        }
        let v1 = (a.start.x - a.center.x, a.start.y - a.center.y);
        let v2 = (a.end.x - a.center.x, a.end.y - a.center.y);
        let rr = a.radius as f64 * a.radius as f64;
        let dot = (v1.0 as f64 * v2.0 as f64 + v1.1 as f64 * v2.1 as f64) / rr;
        assert!(dot.abs() < 1e-3, "{what}: not a quarter arc {a:?}");
        let cross = v1.0 as f64 * v2.1 as f64 - v1.1 as f64 * v2.0 as f64;
        assert_eq!(cross > 0.0, a.ccw, "{what}: turn direction {a:?}");
        // tangent: the path arrives at the start along the tangent (perpendicular to the radius)
        if i > 0 {
            let p = r.path[i - 1];
            let t = ((a.start.x - p.x) as f64, (a.start.y - p.y) as f64);
            let tl = t.0.hypot(t.1);
            let along = (t.0 * v1.0 as f64 + t.1 * v1.1 as f64) / (tl * a.radius as f64);
            assert!(
                along.abs() < 2e-2,
                "{what}: not tangent at the start {a:?} from {p:?}"
            );
        }
    }
    let exact = path_length(&r.path) - chord_len + r.arcs.iter().map(sampled_arc_len).sum::<f64>();
    assert!(
        (exact - r.length).abs() < 4.0 * r.arcs.len() as f64 + 1.0,
        "{what}: reported {} exact {exact}",
        r.length
    );
}

/// Run 25: arc meanders take corner bumps too – the four chamfers of a bump across a corner are
/// tangent quarter arcs (the offset corner stays a corner, like the input's).
#[test]
fn arc_meanders_take_bumps_across_the_corners() {
    let cp = ConstClearance(CL);
    let tol = tr_route::model::arc_tolerance() as f64;
    let s = MeanderSettings {
        arcs: true,
        ..MeanderSettings::for_track(W, CL)
    };
    let sp = s.spacing as f64;
    let (mut reached, mut cases, mut chamfer_reached) = (0, 0, 0);
    for leg in [0.5, 0.6, 0.7] {
        for kind in 0..2 {
            let l = mm(leg);
            let mut path = vec![Pt::new(-l, 0), Pt::new(0, 0)];
            for i in 0..6 {
                let q = *path.last().unwrap();
                let d = match (kind, i % 2) {
                    (0, 0) => (0, l),
                    (0, _) => (l, 0),
                    (_, 0) => (l, l),
                    _ => (l, 0),
                };
                path.push(Pt::new(q.x + d.0, q.y + d.1));
            }
            let q = *path.last().unwrap();
            path.push(Pt::new(q.x + l, q.y));
            let w = world_with(&path, &[]);
            let base = path_length(&path);
            for extra in [1.0, 2.0] {
                let target = base + mm(extra) as f64;
                let what = format!("leg {leg} kind {kind} +{extra}");
                let r = tune_path(&w, &cp, &path, W, NET, 0, target, &s);
                let ch = tune_path(
                    &w,
                    &cp,
                    &path,
                    W,
                    NET,
                    0,
                    target,
                    &MeanderSettings { arcs: false, ..s },
                );
                chamfer_reached += (ch.status == TuneStatus::Reached) as usize;
                cases += 1;
                assert!(r.length <= target + s.tolerance, "{what}: too long");
                check_arc_result(&r, &what);
                assert!(clean(&w, &r.path, &cp), "{what}: dirty");
                assert!(
                    self_spacing_ok(&r.path, sp - 2.0 * tol),
                    "{what}: folds {:?}",
                    r.path
                );
                let again = tune_path(&w, &cp, &path, W, NET, 0, target, &s);
                assert_eq!(again.path, r.path, "{what}: not deterministic");
                if r.status == TuneStatus::Reached {
                    reached += 1;
                    assert!(!r.arcs.is_empty(), "{what}: no arcs");
                } else {
                    // 0.6 mm legs at 90°: the entry and exit arcs bulge towards each other –
                    // the entry moves back by more than the next leg leaves room for
                    assert!(
                        leg < 0.6 || (leg < 0.7 && kind == 0),
                        "{what}: {:?}",
                        r.status
                    );
                }
            }
        }
    }
    eprintln!("arc corner bumps: {reached}/{cases} reached (chamfers {chamfer_reached})");
    assert!(reached >= 6, "{reached}/{cases}");
}

/// Run 25: a residual below the smallest bump that the last bump cannot take (walls on both
/// sides cap the amplitude) is split – the bump is lowered and a second one added, both at
/// least the minimum amplitude.
#[test]
fn residual_below_a_minimum_bump_is_split_over_two_bumps() {
    let cp = ConstClearance(CL);
    let s = MeanderSettings::for_track(W, CL);
    let path = [Pt::new(0, 0), Pt::new(mm(10.0), 0)];
    // walls of another net 1.15 mm either side: amplitude ≤ 0.8 mm
    let walls = [
        track(
            Pt::new(-mm(1.0), mm(1.15)),
            Pt::new(mm(11.0), mm(1.15)),
            NetId(9),
        ),
        track(
            Pt::new(-mm(1.0), -mm(1.15)),
            Pt::new(mm(11.0), -mm(1.15)),
            NetId(9),
        ),
    ];
    let w = world_with(&path, &walls);
    let base = path_length(&path);
    let mut split = 0;
    for extra in [1.40, 1.45, 1.50, 1.55] {
        let target = base + mm(extra) as f64;
        let r = tune_path(&w, &cp, &path, W, NET, 0, target, &s);
        assert_eq!(r.status, TuneStatus::Reached, "+{extra}: {r:?}");
        assert!(clean(&w, &r.path, &cp), "+{extra}: dirty");
        assert!(is_octilinear(&r.path));
        assert!(self_spacing_ok(&r.path, s.spacing as f64));
        // inside the walls; every bump top at least the minimum amplitude
        let highest = r
            .path
            .iter()
            .filter(|q| q.y != 0)
            .map(|q| q.y.abs())
            .max()
            .unwrap();
        assert!(highest <= mm(0.8));
        let tops: Vec<i64> = r
            .path
            .windows(2)
            .filter(|w| w[0].y == w[1].y && w[0].y != 0)
            .map(|w| w[0].y.abs())
            .collect();
        assert!(
            tops.iter().all(|&t| t >= s.min_amplitude - 1),
            "+{extra}: a bump below the minimum {tops:?}"
        );
        split += (r.bumps >= 2) as usize;
    }
    assert!(split >= 1, "no split");
}

/// Checks of a tuned zig-zag: reached, clean, octilinear, self-spaced, ends kept,
/// deterministic.
fn check_zigzag_reached(seed: u64) -> TuneResult {
    let cp = ConstClearance(CL);
    let s = MeanderSettings::for_track(W, CL);
    let (path, _, w, target) = zigzag_case(seed, &s, &cp).expect("case folds");
    let r = tune_path(&w, &cp, &path, W, NET, 0, target, &s);
    assert_eq!(r.status, TuneStatus::Reached, "seed {seed}: {:?}", r.status);
    assert!(clean(&w, &r.path, &cp), "seed {seed}: dirty");
    assert!(is_octilinear(&r.path), "seed {seed}: not octilinear");
    assert!(
        self_spacing_ok(&r.path, s.spacing as f64 - 2.0),
        "seed {seed}: folds"
    );
    assert_eq!(r.path[0], path[0]);
    assert_eq!(r.path.last(), path.last());
    let again = tune_path(&w, &cp, &path, W, NET, 0, target, &s);
    assert_eq!(again.path, r.path, "seed {seed}: not deterministic");
    r
}

/// Run 26: two-leg zig-zags whose end leg is too short for a corner bump with a full spacing
/// to the stretch's end – the bump rejoins half a spacing from it (clearance still checked).
#[test]
fn short_end_leg_takes_a_corner_bump() {
    for seed in [7u64, 156, 235, 699] {
        let r = check_zigzag_reached(seed);
        assert!(r.bumps >= 1);
    }
}

/// Run 26: a straight bump capped by a foreign via leaves less than the lowest corner bump –
/// the straight bump is lowered and the rest taken across a corner.
#[test]
fn capped_straight_bump_splits_into_a_corner_bump() {
    for seed in [3375u64, 6858] {
        let r = check_zigzag_reached(seed);
        assert!(r.bumps >= 2, "seed {seed}: {} bumps", r.bumps);
    }
}

/// Staircase `path` with every interior corner rounded by a tangent arc of `radius`, the arc
/// given as its chords (as a board's arc tracks reach the router).
fn round_corners(path: &[Pt], radius: f64) -> Vec<Pt> {
    let tol = tr_route::model::arc_tolerance();
    let mut out = vec![path[0]];
    for i in 1..path.len() - 1 {
        let (a, v, b) = (path[i - 1], path[i], path[i + 1]);
        let unit = |p: Pt, q: Pt| {
            let l = path_length(&[p, q]);
            ((q.x - p.x) as f64 / l, (q.y - p.y) as f64 / l)
        };
        let (d1, d2) = (unit(a, v), unit(v, b));
        let cross = d1.0 * d2.1 - d1.1 * d2.0;
        let theta = (d1.0 * d2.0 + d1.1 * d2.1).clamp(-1.0, 1.0).acos();
        if cross.abs() < 1e-9 {
            out.push(v);
            continue;
        }
        let t = radius * (theta / 2.0).tan();
        let p = |o: Pt, d: (f64, f64), k: f64| {
            Pt::new(
                (o.x as f64 + k * d.0).round() as i64,
                (o.y as f64 + k * d.1).round() as i64,
            )
        };
        let (t1, t2) = (p(v, d1, -t), p(v, d2, t));
        let n = if cross > 0.0 {
            (-d1.1, d1.0)
        } else {
            (d1.1, -d1.0)
        };
        let c = p(t1, n, radius);
        out.push(t1);
        out.extend(tr_model::shape::arc_points(c, t1, t2, cross > 0.0, tol));
        out.push(t2);
    }
    out.push(*path.last().unwrap());
    out.dedup();
    out
}

/// Run 27: corners rounded by arcs (chords turning less than a corner bump's turn each) take
/// corner bumps across the whole arc; the arcs that take none keep their chords.
#[test]
fn arc_rounded_corners_take_corner_bumps() {
    let cp = ConstClearance(CL);
    let (mut reached, mut cases, mut sharp_reached) = (0, 0, 0);
    let (mut squared, mut rescaled) = (0, 0);
    for leg in [0.6, 0.7, 0.8] {
        for kind in 0..2 {
            for arcs in [false, true] {
                let s = MeanderSettings {
                    arcs,
                    ..MeanderSettings::for_track(W, CL)
                };
                let sp = s.spacing as f64;
                let l = mm(leg);
                let mut sharp = vec![Pt::new(-l, 0), Pt::new(0, 0)];
                for i in 0..6 {
                    let q = *sharp.last().unwrap();
                    let d = match (kind, i % 2) {
                        (0, 0) => (0, l),
                        (0, _) => (l, 0),
                        (_, 0) => (l, l),
                        _ => (l, 0),
                    };
                    sharp.push(Pt::new(q.x + d.0, q.y + d.1));
                }
                let q = *sharp.last().unwrap();
                sharp.push(Pt::new(q.x + l, q.y));
                let path = round_corners(&sharp, mm(0.15) as f64);
                assert!(path.len() > sharp.len() + 6, "chords expected");
                let w = world_with(&path, &[]);
                let base = path_length(&path);
                for extra in [1.0, 1.25, 1.5, 2.0, 3.0] {
                    let target = base + mm(extra) as f64;
                    let what = format!("leg {leg} kind {kind} arcs {arcs} +{extra}");
                    let r = tune_path(&w, &cp, &path, W, NET, 0, target, &s);
                    let sh = tune_path(
                        &world_with(&sharp, &[]),
                        &cp,
                        &sharp,
                        W,
                        NET,
                        0,
                        path_length(&sharp) + mm(extra) as f64,
                        &s,
                    );
                    sharp_reached += (sh.status == TuneStatus::Reached) as usize;
                    if r.status != TuneStatus::Reached {
                        // below the lowest corner bump once the arcs' chords are gone (+1 mm
                        // is a lowest 90° bump on the sharp staircase), or the sharp staircase
                        // misses too
                        assert!(
                            sh.status != TuneStatus::Reached || (extra == 1.0 && kind == 0),
                            "{what}: {:?}",
                            r.status
                        );
                    }
                    cases += 1;
                    // sharp corners left in the result (a squared arc that is neither bumped
                    // nor rounded again)
                    squared += sharp[1..sharp.len() - 1]
                        .iter()
                        .filter(|p| r.path.contains(p))
                        .count();
                    assert!(r.length <= target + s.tolerance, "{what}: too long");
                    assert!(clean(&w, &r.path, &cp), "{what}: dirty");
                    // run 30: re-rounded corners are arc corners of their own (without meander
                    // arcs every arc is one): on their circle, tangent points on the path, and
                    // the length counts them as arcs
                    if !arcs {
                        rescaled += r.arcs.len();
                    }
                    for a in &r.arcs {
                        for q in [a.start, a.end] {
                            assert!(r.path.contains(&q), "{what}: arc end off the path");
                            assert!(
                                (tr_route::geom::PtExt::dist(q, a.center) - a.radius as f64).abs()
                                    <= 3.0,
                                "{what}: arc end off its circle"
                            );
                        }
                    }
                    assert!(
                        (tr_route::tune::length_with_arcs(&r.path, &r.arcs) - r.length).abs() < 2.0,
                        "{what}: length without the arcs"
                    );
                    assert!(
                        self_spacing_ok(
                            &r.path,
                            sp - 4.0 * tr_route::model::arc_tolerance() as f64
                        ),
                        "{what}: folds {:?}",
                        r.path
                    );
                    let again = tune_path(&w, &cp, &path, W, NET, 0, target, &s);
                    assert_eq!(again.path, r.path, "{what}: not deterministic");
                    if r.status == TuneStatus::Reached {
                        reached += 1;
                        // untouched rounded corners keep their chords: the result has more
                        // vertices with small turns than meander corners alone give
                        let kept = path[1..path.len() - 1]
                            .iter()
                            .filter(|p| r.path.contains(p))
                            .count();
                        assert!(kept > 0, "{what}: every arc squared");
                    }
                }
            }
        }
    }
    eprintln!(
        "arc-rounded corners: {reached}/{cases} reached (sharp corners {sharp_reached}), \
         {squared} squared corners left, {rescaled} re-rounded as arcs (chamfer runs)"
    );
    assert!(rescaled > 0, "re-rounded corners exported as arcs");
    // run 63 (¾- / ½-chamfer retry): 53 → 55
    assert!(reached >= 54, "{reached}/{cases}");
    // run 29: blocked squared corners are re-rounded with a smaller arc
    assert_eq!(squared, 0, "squared corners left");
}

/// Run 28: a 45° turn between legs too short for straight bumps whose outside is blocked by a
/// foreign via takes a corner bump inside the turn – clean, self-spaced, octilinear, exact
/// length, deterministic, with chamfers and with arcs.
#[test]
fn blocked_45_degree_corner_takes_an_inside_bump() {
    let cp = ConstClearance(CL);
    let path = vec![
        Pt::new(0, 0),
        Pt::new(mm(0.9), 0),
        Pt::new(mm(0.9) + mm(0.65), mm(0.65)),
    ];
    let via = |x: f64, y: f64| Item {
        id: 0,
        net: NetId(9),
        shape: Shape::Via {
            p: Pt::new(mm(x), mm(y)),
            diameter: mm(0.5),
            layers: (0, 1),
        },
        locked: false,
    };
    let extra = vec![via(1.17, -0.64)];
    let w = world_with(&path, &extra);
    assert!(clean(&w, &path, &cp));
    let base = path_length(&path);
    for arcs in [false, true] {
        let s = MeanderSettings {
            arcs,
            ..MeanderSettings::for_track(W, CL)
        };
        for add in [0.3, 0.4, 0.5] {
            let target = base + mm(add) as f64;
            let r = tune_path(&w, &cp, &path, W, NET, 0, target, &s);
            eprintln!("arcs {arcs} +{add}: {:?} bumps {}", r.status, r.bumps);
            assert_eq!(r.status, TuneStatus::Reached, "arcs {arcs} +{add}");
            assert!(clean(&w, &r.path, &cp));
            let tol = if arcs {
                2.0 * tr_route::model::arc_tolerance() as f64
            } else {
                0.0
            };
            assert!(self_spacing_ok(&r.path, s.spacing as f64 - tol));
            if arcs {
                check_arc_result(&r, "inside bump");
            } else {
                assert!(is_octilinear(&r.path));
            }
            // inside the turn: some point lies left of leg 1 and left of leg 2's line
            let left = |a: Pt, b: Pt, p: Pt| {
                ((b.x - a.x) as i128) * ((p.y - a.y) as i128)
                    - ((b.y - a.y) as i128) * ((p.x - a.x) as i128)
                    > 0
            };
            assert!(r
                .path
                .iter()
                .any(|&p| left(path[0], path[1], p) && left(path[1], path[2], p)));
            let again = tune_path(&w, &cp, &path, W, NET, 0, target, &s);
            assert_eq!(again.path, r.path);
        }
    }
}

/// Run 49: an own-net branch (a T-junction on the tuned track) is copper the meanders keep the
/// clearance from – before, unlocked own tracks were transparent and bumps ran over the branch.
#[test]
fn meanders_keep_clear_of_own_branches() {
    let cp = ConstClearance(CL);
    let s = MeanderSettings::for_track(W, CL);
    let path = [Pt::new(0, 0), Pt::new(mm(8.0), 0)];
    for (bx, side) in [(mm(2.0), 1), (mm(4.0), 1), (mm(4.0), -1), (mm(6.5), -1)] {
        let branch = track(Pt::new(bx, 0), Pt::new(bx, side * mm(2.5)), NET);
        let w = world_with(&path, std::slice::from_ref(&branch));
        for extra in [1.0, 2.5, 4.0] {
            let target = mm(8.0 + extra) as f64;
            let r = tune_path(&w, &cp, &path, W, NET, 0, target, &s);
            assert_eq!(r.status, TuneStatus::Reached, "branch {bx} {side} +{extra}");
            let Shape::Track { a, b, .. } = branch.shape else {
                unreachable!()
            };
            // every segment off the base line keeps width + clearance from the branch
            for q in r.path.windows(2) {
                if q[0].y == 0 && q[1].y == 0 {
                    continue;
                }
                let d = tr_route::geom::dist_seg_seg(q[0], q[1], a, b);
                assert!(
                    d >= (W + CL) as f64 - 2.0,
                    "branch {bx} {side} +{extra}: {d} from {q:?}"
                );
            }
        }
    }
}

/// Run 49: two-leg zig-zags (legs ≈ 0.4–1.3 mm) that missed with nothing else on the board –
/// a full spacing at the path's ends left no room for any bump. With a quarter spacing there
/// (when a full one does not fit) they reach, clean, octilinear and self-spaced.
#[test]
fn two_leg_zigzags_use_short_end_legs() {
    let cp = ConstClearance(CL);
    let s = MeanderSettings::for_track(W, CL);
    for seed in [104u64, 207, 382, 873, 917, 1126] {
        let (path, _, _, target) = zigzag_case(seed, &s, &cp).expect("case");
        assert_eq!(path.len(), 3, "seed {seed}: two legs");
        let w = world_with(&path, &[]);
        let r = tune_path(&w, &cp, &path, W, NET, 0, target, &s);
        assert_eq!(r.status, TuneStatus::Reached, "seed {seed}");
        assert!(clean(&w, &r.path, &cp), "seed {seed}: dirty");
        assert!(is_octilinear(&r.path), "seed {seed}");
        assert!(
            self_spacing_ok(&r.path, s.spacing as f64),
            "seed {seed}: folds"
        );
        assert_eq!(r.path[0], path[0]);
        assert_eq!(r.path.last(), path.last());
    }
}

/// Run 50: two-leg zig-zags with a 45° turn whose corner bump was refused at every entry –
/// the chamfers face each other closer than `s_min` assumes, and the eighths grid stopped
/// short of the leg's room (or the full end margin left room only for refused entries). The
/// room's end and the end-margin entries now follow the grid: all three reach, clean,
/// octilinear and self-spaced, with and without arcs.
#[test]
fn two_leg_45_zigzags_take_the_rooms_end() {
    let cp = ConstClearance(CL);
    for arcs in [false, true] {
        let s = MeanderSettings {
            arcs,
            ..MeanderSettings::for_track(W, CL)
        };
        for seed in [362u64, 525, 587] {
            let (path, _, _, target) = zigzag_case(seed, &s, &cp).expect("case");
            assert_eq!(path.len(), 3, "seed {seed}: two legs");
            let w = world_with(&path, &[]);
            let r = tune_path(&w, &cp, &path, W, NET, 0, target, &s);
            assert_eq!(r.status, TuneStatus::Reached, "seed {seed} arcs {arcs}");
            assert!(clean(&w, &r.path, &cp), "seed {seed}: dirty");
            if arcs {
                check_arc_result(&r, &format!("seed {seed}"));
            } else {
                assert!(is_octilinear(&r.path), "seed {seed}");
                assert!(
                    self_spacing_ok(&r.path, s.spacing as f64),
                    "seed {seed}: folds"
                );
            }
            assert_eq!(r.path[0], path[0]);
            assert_eq!(r.path.last(), path.last());
        }
    }
}

/// Run 50: a corner bump whose full growth to the residual is blocked by foreign vias grows as
/// far as it clears (bisected between the placed and the needed height) instead of staying at
/// the first height that cleared – three zig-zags of the random set, each closer to the target
/// than before (missing 2.15 → 1.74, 0.40 → 0.30, 0.85 → 0.05 mm), clean and octilinear.
#[test]
fn blocked_corner_bumps_grow_as_far_as_they_clear() {
    let cp = ConstClearance(CL);
    let s = MeanderSettings::for_track(W, CL);
    for (seed, was) in [(207u64, 2.146), (587, 0.403), (1126, 0.853)] {
        let (path, _, w, target) = zigzag_case(seed, &s, &cp).expect("case");
        let r = tune_path(&w, &cp, &path, W, NET, 0, target, &s);
        let missing = (target - r.length) / mm(1.0) as f64;
        assert!(
            missing < was - 0.05,
            "seed {seed}: missing {missing:.3} mm (was {was})"
        );
        assert!(r.length <= target + s.tolerance, "seed {seed}: too long");
        assert!(clean(&w, &r.path, &cp), "seed {seed}: dirty");
        assert!(is_octilinear(&r.path), "seed {seed}");
        assert!(
            self_spacing_ok(&r.path, s.spacing as f64),
            "seed {seed}: folds"
        );
    }
}

/// Run 51: a leg whose half-spacing entry grid overshoots its room by less than half a spacing
/// takes the room's end (and an end leg the end-margin room's end; the first leg the end-margin
/// start). The paths are a routed pair's centreline (sparse-board pair session, fat track):
/// before, a 2.5 mm diagonal end leg after a short leg placed nothing although the diagonal
/// alone takes the bump.
#[test]
fn legs_take_the_rooms_end_after_the_grid() {
    use tr_route::diffpair::{pair_meander_settings, PairStyle};
    use tr_route::tune::{tune_path_placed, Placement};
    const MM: i64 = tr_route::gen::MM;
    let st = PairStyle {
        net_p: NetId(1),
        net_n: NetId(2),
        layer: 0,
        width: MM * 3 / 20,
        gap: MM / 5,
        max_uncoupled: 0,
    };
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    let f = |x: f64, y: f64| Pt::new((x * MM as f64) as i64, (y * MM as f64) as i64);
    let full = [
        f(3.798_241_68, 9.230_537_76),
        f(3.798_241_68, 9.412_514_85),
        f(3.388_912_66, 9.821_843_87),
        f(3.388_912_66, 11.510_577_36),
        f(3.102_215_52, 11.797_274_5),
        f(3.102_215_52, 12.096_420_79),
        f(1.307_474_75, 13.891_161_56),
    ];
    let w = World::new(MM);
    let cp = ConstClearance(MM / 8);
    let mut cases = 0;
    for k in [0, 2, 3, 4] {
        let fwd = full[k..].to_vec();
        let back: Vec<Pt> = fwd.iter().rev().copied().collect();
        for p in [fwd, back] {
            let l = path_length(&p);
            for pl in [Placement::Packed, Placement::Spread] {
                let r = tune_path_placed(
                    &w,
                    &cp,
                    &p,
                    st.fat_width(),
                    NetId(1),
                    0,
                    l + 2.0 * MM as f64,
                    &ms,
                    pl,
                );
                assert_eq!(
                    r.status,
                    TuneStatus::Reached,
                    "from {k}, {pl:?}, {} pts",
                    p.len()
                );
                cases += 1;
            }
        }
    }
    assert_eq!(cases, 16);
}

/// Run 51: last resort – a short leg between the path's start and a 45° turn, its outside
/// blocked by a foreign via, takes no full-chamfer bump (the inside one comes closer than a
/// spacing to the next leg by a few µm); with half the chamfer the footprint fits (zig-zag seed
/// 306: before nothing placed, 1.2 mm missing). Results that reach with full chamfers keep them.
#[test]
fn half_chamfer_last_resort_takes_blocked_short_legs() {
    let cp = ConstClearance(CL);
    let s = MeanderSettings::for_track(W, CL);
    let (path, _extra, w, target) = zigzag_case(306, &s, &cp).unwrap();
    let r = tune_path(&w, &cp, &path, W, NET, 0, target, &s);
    assert_eq!(r.status, TuneStatus::Reached);
    assert!(clean(&w, &r.path, &cp));
    assert!(is_octilinear(&r.path));
    assert!(self_spacing_ok(&r.path, s.spacing as f64));
    // the chamfers of the bump are below the setting
    let short = r
        .path
        .windows(2)
        .map(path_length)
        .filter(|&l| l > 1.0 && l < s.chamfer as f64 * std::f64::consts::SQRT_2 * 0.75)
        .count();
    assert!(short >= 2, "half chamfers expected: {:?}", r.path);
    // alone on the board the full chamfer fits: unchanged
    let alone = tune_path(&world_with(&path, &[]), &cp, &path, W, NET, 0, target, &s);
    assert_eq!(alone.status, TuneStatus::Reached);
    assert!(alone.path.windows(2).all(|q| path_length(q) < 1.0
        || path_length(q) > s.chamfer as f64 * std::f64::consts::SQRT_2 * 0.75));
}

/// Run 53: a short leg between two corners whose outsides face the same way (a pair member's
/// first leg: a 2 µm start stub, the leg, a 45° turn into the pair bump) – too short for a bump
/// with half a spacing kept from each corner and a spacing from the neighbouring legs. The
/// last-resort pass places one on the outside: no margin there, the neighbouring legs (in the
/// inside half-plane) keep half a track width of centre distance.
#[test]
fn short_leg_takes_a_bump_on_the_outside_of_its_corners() {
    let mm = |v: f64| (v * 1e8).round() as i64;
    let at = |x: i64, y: i64| Pt::new(x - 568_674_522, y - 1_653_693_345);
    let p: Vec<Pt> = [
        (568_674_522, 1_688_693_545),
        (568_674_522, 1_688_693_745),
        (613_925_502, 1_688_693_745),
        (615_340_789, 1_690_109_032),
        (615_340_789, 1_780_444_048),
        (637_258_836, 1_802_362_095),
        (698_423_143, 1_802_362_095),
        (720_341_190, 1_780_444_048),
        (720_341_190, 1_690_109_032),
        (721_756_477, 1_688_693_745),
        (780_646_149, 1_688_693_745),
        (823_224_701, 1_646_115_193),
    ]
    .iter()
    .map(|&(x, y)| at(x, y))
    .collect();
    let n: Vec<Pt> = [
        (568_674_522, 1_653_693_545),
        (568_674_522, 1_653_693_345),
        (628_423_142, 1_653_693_345),
        (650_341_189, 1_675_611_392),
        (650_341_189, 1_765_946_408),
        (651_756_476, 1_767_361_695),
        (683_925_503, 1_767_361_695),
        (685_340_790, 1_765_946_408),
        (685_340_790, 1_675_611_392),
        (707_258_837, 1_653_693_345),
        (766_148_509, 1_653_693_345),
        (798_475_681, 1_621_366_173),
    ]
    .iter()
    .map(|&(x, y)| at(x, y))
    .collect();
    let (width, gap) = (mm(0.15), mm(0.2));
    let mut w = World::new(mm(1.0));
    for (path, net) in [(&p, NetId(1)), (&n, NetId(2))] {
        for s in path.windows(2) {
            w.insert(Item {
                id: 0,
                net,
                shape: Shape::Track {
                    a: s[0],
                    b: s[1],
                    width,
                    layer: 0,
                },
                locked: false,
            });
        }
    }
    let cp = ConstClearance(mm(0.125));
    let spacing = width + gap;
    let skew = path_length(&p) - path_length(&n);
    for left_first in [true, false] {
        let sm = MeanderSettings {
            arcs: false,
            style: MeanderStyle::Accordion,
            min_amplitude: spacing / 2,
            max_amplitude: 3 * spacing / 2,
            spacing,
            chamfer: spacing / 4,
            tolerance: mm(0.02) as f64,
            left_first,
            chamfer_fallback: true,
        };
        let r = tune_path(&w, &cp, &n, width, NetId(2), 0, path_length(&n) + skew, &sm);
        assert_eq!(r.status, TuneStatus::Reached, "left_first {left_first}");
        assert_eq!(r.bumps, 1);
        // clean against the partner, and the bump lies on the outside (above the leg)
        let mut after = World::new(mm(1.0));
        for it in w.iter().filter(|it| it.net == NetId(1)) {
            after.insert(it.clone());
        }
        for s in r.path.windows(2) {
            let probe = Item {
                id: 0,
                net: NetId(2),
                shape: Shape::Track {
                    a: s[0],
                    b: s[1],
                    width,
                    layer: 0,
                },
                locked: false,
            };
            assert!(after.colliding(&probe, &cp).is_empty());
        }
        assert!(r.path.iter().all(|q| q.y <= n[3].y || q.x >= n[3].x));
        assert!(r.path.iter().any(|q| q.y < -spacing / 2));
    }
}

/// Run 63: a single-track placement still short retries with ¾ (then ½) of the chamfer (more
/// length per bump height, a shorter footprint). Zig-zag seed 26 (two legs; chamfers and arc
/// meanders) and arc seeds 235 / 306 / 472 fall short with the full chamfer and reach the
/// target with the retry – clean, self-spaced, octilinear / tangent arcs.
#[test]
fn three_quarter_chamfer_retry_reaches_the_target() {
    let cp = ConstClearance(CL);
    for (arcs, seed) in [
        (false, 26u64),
        (true, 26),
        (true, 235),
        (true, 306),
        (true, 472),
    ] {
        let s = MeanderSettings {
            arcs,
            ..MeanderSettings::for_track(W, CL)
        };
        let (path, _extra, w, target) = zigzag_case(seed, &s, &cp).expect("case");
        let full = tr_route::tune::tune_path_placed(
            &w,
            &cp,
            &path,
            W,
            NET,
            0,
            target,
            &s,
            tr_route::tune::Placement::Spread,
        );
        assert!(
            matches!(full.status, TuneStatus::Short { .. }),
            "arcs {arcs} seed {seed}: full chamfer {:?}",
            full.status
        );
        let r = tune_path(&w, &cp, &path, W, NET, 0, target, &s);
        assert_eq!(r.status, TuneStatus::Reached, "arcs {arcs} seed {seed}");
        assert!(clean(&w, &r.path, &cp), "arcs {arcs} seed {seed}: dirty");
        if arcs {
            check_arc_result(&r, &format!("seed {seed}"));
        } else {
            assert!(is_octilinear(&r.path));
        }
        let tol = if arcs {
            2.0 * tr_route::model::arc_tolerance() as f64
        } else {
            0.0
        };
        assert!(self_spacing_ok(&r.path, s.spacing as f64 - tol));
    }
}

/// Run 64: `chamfer_fallback = false` (the editor option "keep my chamfer") turns the ¾ / ½
/// retries off – `tune_path` then equals one placement with the configured chamfer, and the
/// cases the retry reaches stay short.
#[test]
fn chamfer_fallback_off_keeps_the_configured_chamfer() {
    let cp = ConstClearance(CL);
    for (arcs, seed) in [(false, 26u64), (true, 235), (true, 306)] {
        let on = MeanderSettings {
            arcs,
            ..MeanderSettings::for_track(W, CL)
        };
        let off = MeanderSettings {
            chamfer_fallback: false,
            ..on
        };
        let (path, _extra, w, target) = zigzag_case(seed, &on, &cp).expect("case");
        let one = tr_route::tune::tune_path_placed(
            &w,
            &cp,
            &path,
            W,
            NET,
            0,
            target,
            &off,
            tr_route::tune::Placement::Spread,
        );
        let r = tune_path(&w, &cp, &path, W, NET, 0, target, &off);
        assert_eq!(r, one, "arcs {arcs} seed {seed}");
        assert!(matches!(r.status, TuneStatus::Short { .. }), "seed {seed}");
        let r_on = tune_path(&w, &cp, &path, W, NET, 0, target, &on);
        assert_eq!(r_on.status, TuneStatus::Reached, "seed {seed}");
    }
}

/// Run 69: an L whose long leg is 1.5 spacings and whose short leg is half a spacing took no
/// bump (the corner margin plus the end margin left less than a square bump's footprint);
/// a square bump flush with the outside corner – its first or last leg continues the short
/// leg through the vertex – fits, in both turn directions and both path directions, on 90° and
/// 45° turns.
#[test]
fn short_l_takes_a_square_bump_flush_with_the_outside_corner() {
    let cp = ConstClearance(CL);
    let s = MeanderSettings::for_track(W, CL);
    let sp = s.spacing as f64;
    let (lv, lh) = ((1.53 * sp) as i64, (0.5 * sp) as i64);
    for (mirror, rev, turn45) in (0..8).map(|k| (1 - 2 * (k & 1), k & 2 != 0, k & 4 != 0)) {
        let mut path = vec![Pt::new(0, mirror * lv), Pt::new(0, 0), Pt::new(lh, 0)];
        if turn45 {
            path[2] = Pt::new(lh * 7 / 10, -mirror * lh * 7 / 10);
        }
        if rev {
            path.reverse();
        }
        let w = world_with(&path, &[]);
        let len = path_length(&path);
        let r = tune_path(&w, &cp, &path, W, NET, 0, len + 2.0 * sp, &s);
        assert_eq!(
            r.status,
            TuneStatus::Reached,
            "mirror {mirror} rev {rev}: {r:?}"
        );
        assert_eq!(r.path[0], path[0]);
        assert_eq!(*r.path.last().unwrap(), path[2]);
        assert!(
            self_spacing_ok(&r.path, sp),
            "mirror {mirror} rev {rev}: {:?}",
            r.path
        );
        assert!(clean(&w, &r.path, &cp));
    }
}

/// Run 81: the editor builds a fresh `TuneSession` every frame. Without a carried cache a
/// frame stopped at the effort cap is followed by an identical one (a resting cursor never
/// settles); with `take_cache` / `with_cache` the fresh sessions continue from the placements
/// and settle on exactly the unbudgeted result. A cache from another chain, another world
/// content or another rules tag is dropped.
#[test]
fn tune_cache_carries_placements_across_fresh_sessions() {
    use tr_route::gen::{dense_two_layer, DenseBoardSpec, Rng};
    use tr_route::shove::ShoveSettings;
    use tr_route::tune::{TuneCache, TuneSession};
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(MM8);
    let ms = MeanderSettings::for_track(W, MM8);
    let mut rng = Rng::new(81);
    let ids: Vec<_> = w
        .iter()
        .filter(|it| !it.locked && matches!(it.shape, Shape::Track { .. }))
        .map(|it| it.id)
        .collect();
    const BUDGET: u64 = 60;
    let (mut capped, mut stuck, mut max_frames) = (0, 0, 0);
    for k in 0..150 {
        let id = ids[(rng.next_u64() % ids.len() as u64) as usize];
        let Shape::Track { a, b, .. } = w.get(id).unwrap().shape else {
            unreachable!()
        };
        let session = |budget: Option<u64>| {
            let mut ts = TuneSession::new(&w, &cp, ms, 0.0);
            ts.shove = Some(ShoveSettings::default());
            ts.effort_budget = budget;
            ts
        };
        let mut reference = session(None);
        reference.start(id, a).unwrap();
        let target = reference.base_length().unwrap() + mm([4.0, 8.0, 12.0][k % 3]) as f64;
        reference.target = target;
        let want = reference.update(b).unwrap().clone();
        // fresh session per frame, no cache: the same capped frame again and again
        let frame = |cache: Option<TuneCache>, tag: u64| {
            let mut ts = session(Some(BUDGET));
            if let Some(c) = cache {
                ts = ts.with_cache(c, tag);
            }
            ts.target = target;
            ts.start(id, a).unwrap();
            let r = ts.update(b).unwrap().clone();
            (r, ts.is_settled(), ts.take_cache())
        };
        let (r0, settled0, _) = frame(None, 0);
        if settled0 {
            assert_eq!(r0, want, "k {k}: settled at once == unbudgeted");
            continue;
        }
        capped += 1;
        let (r1, settled1, _) = frame(None, 0);
        assert_eq!((&r1, settled1), (&r0, false), "k {k}: fresh frames repeat");
        stuck += 1;
        // carried cache: converges to the unbudgeted result
        let mut cache = None;
        let mut frames = 0;
        let r = loop {
            frames += 1;
            assert!(frames < 200, "k {k}: never settles with the cache");
            let (r, settled, c) = frame(cache.take(), 5);
            cache = Some(c);
            if settled {
                break r;
            }
        };
        assert_eq!(r, want, "k {k}: settled with the cache == unbudgeted");
        max_frames = max_frames.max(frames);
        // the full cache answers the next frame settled
        let c = cache.unwrap();
        assert!(!c.is_empty());
        // a different rules tag drops it: capped again
        let (_, settled_tag, c) = frame(Some(c), 6);
        assert!(!settled_tag, "k {k}: cache kept across a rules tag change");
        // rebuild the full cache, then offer it to another world content / another chain
        let mut c = c;
        loop {
            let (_, s, c2) = frame(Some(c), 6);
            c = c2;
            if s {
                break;
            }
        }
        let mut w2 = w.clone();
        let far = w2.insert(Item {
            id: 0,
            net: NetId(999_999),
            shape: Shape::Via {
                p: Pt::new(-mm(30.0), -mm(30.0)),
                diameter: mm(0.5),
                layers: (0, 1),
            },
            locked: false,
        });
        assert!(far > 0);
        let mut ts = TuneSession::new(&w2, &cp, ms, target).with_cache(c, 6);
        ts.start(id, a).unwrap();
        assert!(
            ts.take_cache().is_empty(),
            "k {k}: cache kept across a world edit"
        );
        let other = ids.iter().copied().find(|&o| {
            let mut s = TuneSession::new(&w, &cp, ms, 0.0);
            s.start(o, a).is_ok() && s.start(id, a).is_ok() && {
                let (mut x, mut y) = (
                    TuneSession::new(&w, &cp, ms, 0.0),
                    TuneSession::new(&w, &cp, ms, 0.0),
                );
                x.start(o, a).is_ok()
                    && y.start(id, a).is_ok()
                    && x.base_length() != y.base_length()
            }
        });
        if let Some(o) = other {
            let (_, _, full) = frame(None, 6);
            let mut ts = session(Some(BUDGET)).with_cache(full, 6);
            ts.start(o, a).unwrap();
            assert!(
                ts.take_cache().is_empty(),
                "k {k}: cache kept for another chain"
            );
        }
    }
    eprintln!("tune cache: {capped} capped sessions, {stuck} stuck without the cache, settled with it in ≤ {max_frames} frames");
    assert!(capped >= 5, "{capped} capped sessions");
}

/// Run 89: a single-track tune's shove never moves other copper of the tuned net (a victim
/// pushed on into a second branch of the net moved that branch – legal copper, but its
/// length change was not in the tune's figure). The branch is fixed for the shove.
#[test]
fn tune_shove_keeps_the_tuned_nets_other_copper() {
    use tr_route::geom::PtExt;
    use tr_route::shove::ShoveSettings;
    use tr_route::tune::TuneSession;
    let path = [Pt::new(0, 0), Pt::new(mm(30.0), 0)];
    // a branch over the whole track (nothing to tune) and one over its middle only (the
    // meanders shove the victim beside it)
    for (x0, x1, must_tune) in [(-1.0, 31.0, false), (12.0, 18.0, true)] {
        let branch = [Pt::new(mm(x0), mm(0.9)), Pt::new(mm(x1), mm(0.9))];
        let extra = vec![
            // the victim between the tuned track and the branch
            track(
                Pt::new(-mm(1.0), mm(0.45)),
                Pt::new(mm(31.0), mm(0.45)),
                NetId(41),
            ),
            track(branch[0], branch[1], NET),
            // the other side is blocked by locked copper
            Item {
                locked: true,
                ..track(
                    Pt::new(-mm(1.0), -mm(0.45)),
                    Pt::new(mm(31.0), -mm(0.45)),
                    NetId(90),
                )
            },
        ];
        let w = world_with(&path, &extra);
        let cp = ConstClearance(CL);
        let branch_ids: Vec<_> = w
            .iter()
            .filter(|it| it.net == NET && matches!(it.shape, Shape::Track { a, .. } if a.y > 0))
            .map(|it| it.id)
            .collect();
        assert_eq!(branch_ids.len(), 1);
        let id = w
            .iter()
            .find(|it| it.net == NET && !branch_ids.contains(&it.id))
            .map(|it| it.id)
            .unwrap();
        for style in [MeanderStyle::Trombone, MeanderStyle::Accordion] {
            let mut ms = MeanderSettings::for_track(W, CL);
            ms.style = style;
            let target = mm(30.0) as f64 + mm(3.0) as f64;
            let mut ts = TuneSession::new(&w, &cp, ms, target);
            ts.shove = Some(ShoveSettings::default());
            ts.start(id, path[0]).unwrap();
            let mut r = None;
            for _ in 0..200 {
                r = Some(ts.update(path[1]).unwrap().clone());
                if ts.is_settled() {
                    break;
                }
            }
            let r = r.unwrap();
            let Some(tx) = ts.commit() else {
                assert!(!must_tune, "{style:?}: nothing tuned beside a short branch");
                continue;
            };
            for b in &branch_ids {
                assert!(
                    !tx.removed.contains(b),
                    "{style:?}: the branch moved ({} chains shoved)",
                    r.shoved_chains
                );
            }
            let mut after = w.clone();
            for i in &tx.removed {
                after.remove(*i);
            }
            for it in &tx.added {
                after.insert(it.clone());
            }
            for it in after.iter() {
                assert!(
                    after.colliding(it, &cp).is_empty(),
                    "{style:?}: {it:?} collides"
                );
            }
            // the tuned figure is the net's whole length change
            let net_len = |w: &World| {
                w.iter()
                    .filter(|it| it.net == NET)
                    .map(|it| match it.shape {
                        Shape::Track { a, b, .. } => a.dist(b),
                        _ => 0.0,
                    })
                    .sum::<f64>()
            };
            let grown = net_len(&after) - net_len(&w);
            let tuned = path_length(&r.result.path) - mm(30.0) as f64;
            assert!(
                (grown - tuned).abs() < 1.0,
                "{style:?}: net grew {grown} but the tune added {tuned}"
            );
            if must_tune {
                assert!(r.shoved_chains >= 1, "{style:?}: the victim is shoved");
            }
            eprintln!(
                "branch {x0}..{x1} mm, {style:?}: {:?}, {} bumps, {} chains shoved",
                r.result.status, r.result.bumps, r.shoved_chains
            );
        }
    }
}
