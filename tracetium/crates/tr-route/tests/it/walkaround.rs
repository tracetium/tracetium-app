use crate::perf;
use std::time::Instant;

use tr_route::gen::{dense_two_layer, DenseBoardSpec, Rng, MM};
use tr_route::geom::Pt;
use tr_route::item::{ConstClearance, Item, NetId, Shape};
use tr_route::line::{is_octilinear, shape, CornerMode};
use tr_route::router::{RouteError, RouteMode, RouteSettings, Router};
use tr_route::search::{walk_or_search, SearchSettings};
use tr_route::walkaround::{path_collisions, walkaround, TrackStyle, WalkPolicy, WalkStatus};
use tr_route::world::World;

const CL: i64 = MM / 8;

fn style(layer: u8) -> TrackStyle {
    TrackStyle {
        width: MM / 5,
        net: NetId(0),
        layer,
    }
}

#[test]
fn walks_around_single_via() {
    let mut w = World::new(MM);
    w.insert(Item {
        id: 0,
        net: NetId(7),
        shape: Shape::Via {
            p: Pt::new(5 * MM, 0),
            diameter: MM / 2,
            layers: (0, 1),
        },
        locked: false,
    });
    let cp = ConstClearance(CL);
    let st = style(0);
    let prop = shape(
        Pt::new(0, 0),
        Pt::new(10 * MM, 0),
        CornerMode::Mitred45 {
            diagonal_first: false,
        },
    );
    let r = walkaround(&w, &cp, &st, prop, WalkPolicy::Shortest, 32);
    assert_eq!(r.status, WalkStatus::Done, "{r:?}");
    assert_eq!(*r.path.last().unwrap(), Pt::new(10 * MM, 0));
    assert!(path_collisions(&w, &cp, &st, &r.path).is_empty());
    assert!(is_octilinear(&r.path), "{:?}", r.path);
    // Both directions are legal; shortest is either one but deterministic.
    let r2 = walkaround(
        &w,
        &cp,
        &st,
        shape(Pt::new(0, 0), Pt::new(10 * MM, 0), CornerMode::AnyAngle),
        WalkPolicy::Shortest,
        32,
    );
    assert_eq!(r.path, r2.path);
}

#[test]
fn ccw_and_cw_go_opposite_sides() {
    let mut w = World::new(MM);
    w.insert(Item {
        id: 0,
        net: NetId(7),
        shape: Shape::Track {
            a: Pt::new(5 * MM, -2 * MM),
            b: Pt::new(5 * MM, 2 * MM),
            width: MM / 5,
            layer: 0,
        },
        locked: false,
    });
    let cp = ConstClearance(CL);
    let st = style(0);
    let mk = |pol| {
        walkaround(
            &w,
            &cp,
            &st,
            vec![Pt::new(0, 0), Pt::new(10 * MM, 0)],
            pol,
            32,
        )
    };
    let a = mk(WalkPolicy::Ccw);
    let b = mk(WalkPolicy::Cw);
    assert_eq!(a.status, WalkStatus::Done);
    assert_eq!(b.status, WalkStatus::Done);
    let ya: i64 = a.path.iter().map(|p| p.y).sum();
    let yb: i64 = b.path.iter().map(|p| p.y).sum();
    assert!(ya.signum() == -yb.signum() && ya != 0, "{a:?} {b:?}");
}

#[test]
fn target_inside_obstacle_gives_clean_partial() {
    let mut w = World::new(MM);
    w.insert(Item {
        id: 0,
        net: NetId(7),
        shape: Shape::Via {
            p: Pt::new(5 * MM, 0),
            diameter: MM,
            layers: (0, 1),
        },
        locked: false,
    });
    let cp = ConstClearance(CL);
    let st = style(0);
    let r = walkaround(
        &w,
        &cp,
        &st,
        vec![Pt::new(0, 0), Pt::new(5 * MM, 0)],
        WalkPolicy::Shortest,
        32,
    );
    assert_eq!(r.status, WalkStatus::Partial);
    assert!(path_collisions(&w, &cp, &st, &r.path).is_empty());
}

struct Case {
    start: Pt,
    end: Pt,
    layer: u8,
}

fn cases(w: &World, n: usize, seed: u64) -> Vec<Case> {
    let cp = ConstClearance(CL);
    let mut rng = Rng::new(seed);
    let mut v = Vec::new();
    while v.len() < n {
        let layer = (rng.next_u64() % 2) as u8;
        let s = Pt::new(rng.range(MM, 39 * MM), rng.range(MM, 39 * MM));
        let st = style(layer);
        if !w.colliding(&st.segment(s, s), &cp).is_empty() {
            continue;
        }
        let e = Pt::new(rng.range(MM, 39 * MM), rng.range(MM, 39 * MM));
        v.push(Case {
            start: s,
            end: e,
            layer,
        });
    }
    v
}

#[test]
fn dense_board_results_are_clean_and_deterministic() {
    let spec = DenseBoardSpec::default();
    let w = dense_two_layer(&spec);
    let w2 = dense_two_layer(&spec);
    assert_eq!(w.iter().collect::<Vec<_>>(), w2.iter().collect::<Vec<_>>());
    assert!(w.len() > 300, "board too sparse: {}", w.len());
    let cp = ConstClearance(CL);
    let (mut done, mut partial) = (0, 0);
    for c in cases(&w, 60, 42) {
        let st = style(c.layer);
        let prop = shape(
            c.start,
            c.end,
            CornerMode::Mitred45 {
                diagonal_first: true,
            },
        );
        let r1 = walkaround(&w, &cp, &st, prop.clone(), WalkPolicy::Shortest, 64);
        let r2 = walkaround(&w, &cp, &st, prop, WalkPolicy::Shortest, 64);
        assert_eq!(r1.path, r2.path, "nondeterministic");
        assert_eq!(r1.path[0], c.start);
        let bad = path_collisions(&w, &cp, &st, &r1.path);
        assert!(
            bad.is_empty(),
            "collisions {bad:?} in {:?} ({:?})",
            r1.path,
            r1.status
        );
        match r1.status {
            WalkStatus::Done => {
                done += 1;
                assert_eq!(*r1.path.last().unwrap(), c.end);
            }
            WalkStatus::Partial => partial += 1,
            WalkStatus::StartBlocked => panic!("start was checked free"),
        }
    }
    eprintln!(
        "dense board: {} items, done {done}, partial {partial}",
        w.len()
    );
}

#[test]
fn router_session_with_layer_change() {
    let w = World::new(MM);
    let cp = ConstClearance(CL);
    let mut r = Router::new(&w, &cp, RouteSettings::default());
    assert_eq!(r.update(Pt::new(0, 0)).unwrap_err(), RouteError::NotRouting);
    r.start(Pt::new(0, 0), 0, NetId(3)).unwrap();
    let p = r.update(Pt::new(5 * MM, 2 * MM)).unwrap();
    assert!(p.reached);
    assert_eq!(p.items.len(), 2);
    r.switch_layer(1).unwrap();
    let p = r.update(Pt::new(5 * MM, 9 * MM)).unwrap();
    assert_eq!(p.items.len(), 4); // 2 tracks + via + 1 track
    let tx = r.commit().unwrap();
    assert_eq!(tx.added.len(), 4);
    assert!(matches!(tx.added[2].shape, Shape::Via { .. }));
    assert!(!r.is_routing());
}

#[test]
fn highlight_mode_reports_collisions() {
    let mut w = World::new(MM);
    let id = w.insert(Item {
        id: 0,
        net: NetId(9),
        shape: Shape::Via {
            p: Pt::new(3 * MM, 0),
            diameter: MM / 2,
            layers: (0, 1),
        },
        locked: false,
    });
    let cp = ConstClearance(CL);
    let s = RouteSettings {
        mode: RouteMode::HighlightCollisions,
        ..RouteSettings::default()
    };
    let mut r = Router::new(&w, &cp, s);
    r.start(Pt::new(0, 0), 0, NetId(3)).unwrap();
    let p = r.update(Pt::new(6 * MM, 0)).unwrap();
    assert_eq!(p.collisions, vec![id]);
}

/// Budget: preview update (walkaround) < 16 ms p95 on the dense synthetic board.
/// Enforced only in release builds (`cargo test --release`).
#[test]
fn timing_perf_walkaround_update_p95() {
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(CL);
    let mut times = Vec::new();
    for c in cases(&w, 300, 7) {
        let mut r = Router::new(&w, &cp, RouteSettings::default());
        r.start(c.start, c.layer, NetId(0)).unwrap();
        let t0 = Instant::now();
        let _ = r.update(c.end).unwrap();
        times.push(t0.elapsed().as_secs_f64() * 1e3);
    }
    times.sort_by(f64::total_cmp);
    let p50 = times[times.len() / 2];
    let p95 = times[times.len() * 95 / 100];
    let max = *times.last().unwrap();
    eprintln!(
        "walkaround update: n={} p50={p50:.3} ms p95={p95:.3} ms max={max:.3} ms",
        times.len()
    );
    if !cfg!(debug_assertions) {
        assert!(
            p95 < perf::slacked(16.0),
            "p95 {p95:.3} ms over 16 ms budget"
        );
    }
}

/// Reachability oracle: free-space grid (true capsule clearance, resolution `g`) on one layer,
/// 8-connected flood fill from `start`.
struct Oracle {
    g: i64,
    n: usize,
    comp: Vec<u32>,
}

impl Oracle {
    fn new(w: &World, layer: u8, size: i64, g: i64, width: i64, cl: i64) -> Oracle {
        let n = (size / g) as usize + 1;
        let mut free = vec![true; n * n];
        for it in w.iter().filter(|i| i.on_layer(layer)) {
            let (a, b) = it.spine();
            let r = (it.half_width() + cl + width / 2) as f64;
            let ri = it.half_width() + cl + width / 2;
            let (x0, x1) = (
                ((a.x.min(b.x) - ri) / g).max(0),
                ((a.x.max(b.x) + ri) / g + 1).min(n as i64 - 1),
            );
            let (y0, y1) = (
                ((a.y.min(b.y) - ri) / g).max(0),
                ((a.y.max(b.y) + ri) / g + 1).min(n as i64 - 1),
            );
            for i in x0..=x1 {
                for j in y0..=y1 {
                    let p = Pt::new(i * g, j * g);
                    if tr_route::geom::dist_point_seg(p, a, b) < r {
                        free[i as usize * n + j as usize] = false;
                    }
                }
            }
        }
        let mut comp = vec![0u32; n * n];
        let mut next = 1;
        for s in 0..n * n {
            if !free[s] || comp[s] != 0 {
                continue;
            }
            let mut stack = vec![s];
            comp[s] = next;
            while let Some(c) = stack.pop() {
                let (i, j) = ((c / n) as i64, (c % n) as i64);
                for (di, dj) in [
                    (-1, -1),
                    (-1, 0),
                    (-1, 1),
                    (0, -1),
                    (0, 1),
                    (1, -1),
                    (1, 0),
                    (1, 1),
                ] {
                    let (a, b) = (i + di, j + dj);
                    if a < 0 || b < 0 || a >= n as i64 || b >= n as i64 {
                        continue;
                    }
                    let k = a as usize * n + b as usize;
                    if free[k] && comp[k] == 0 {
                        comp[k] = next;
                        stack.push(k);
                    }
                }
            }
            next += 1;
        }
        Oracle { g, n, comp }
    }
    fn cell(&self, p: Pt) -> Option<u32> {
        let (i, j) = ((p.x + self.g / 2) / self.g, (p.y + self.g / 2) / self.g);
        if i < 0 || j < 0 || i >= self.n as i64 || j >= self.n as i64 {
            return None;
        }
        let c = self.comp[i as usize * self.n + j as usize];
        (c != 0).then_some(c)
    }
    fn reachable(&self, a: Pt, b: Pt) -> bool {
        matches!((self.cell(a), self.cell(b)), (Some(x), Some(y)) if x == y)
    }
}

/// Quality + budget: walkaround-then-search `Done` rate among targets the grid oracle says are
/// reachable (≥ 95 %), p95 < 16 ms (release).
#[test]
fn timing_walkaround_success_on_reachable_targets() {
    let spec = DenseBoardSpec::default();
    let w = dense_two_layer(&spec);
    let cp = ConstClearance(CL);
    let oracles = [0u8, 1].map(|l| Oracle::new(&w, l, spec.size, MM / 20, MM / 5, CL));
    let (mut reachable, mut done, mut done_unreachable) = (0, 0, 0);
    let mut times = Vec::new();
    for c in cases(&w, 200, 4242) {
        let st = style(c.layer);
        let prop = shape(
            c.start,
            c.end,
            CornerMode::Mitred45 {
                diagonal_first: true,
            },
        );
        let t0 = Instant::now();
        let r = walk_or_search(
            &w,
            &cp,
            &st,
            prop,
            WalkPolicy::Shortest,
            64,
            &SearchSettings::default(),
        );
        times.push(t0.elapsed().as_secs_f64() * 1e3);
        assert!(
            path_collisions(&w, &cp, &st, &r.path).is_empty(),
            "result not clean"
        );
        let reach = oracles[c.layer as usize].reachable(c.start, c.end);
        reachable += reach as usize;
        if r.status == WalkStatus::Done {
            if reach {
                done += 1
            } else {
                done_unreachable += 1
            }
        }
    }
    times.sort_by(f64::total_cmp);
    eprintln!(
        "walk+search quality: reachable {reachable}/200, done {done}/{reachable} (+{done_unreachable} the grid oracle missed); p50 {:.2} ms p95 {:.2} ms max {:.2} ms",
        times[100], times[190], times[199]
    );
    assert!(
        done * 100 >= 95 * reachable,
        "walk+search reaches only {done}/{reachable} reachable targets"
    );
    if !cfg!(debug_assertions) {
        assert!(
            times[190] < perf::slacked(16.0),
            "walk+search p95 {} ms over budget",
            times[190]
        );
    }
}

/// A routing session: the cursor wanders towards the target in small steps (as a mouse does).
/// The search raster is cached per session; previews must equal the uncached result exactly.
#[test]
fn timing_perf_walkaround_session_with_search_cache() {
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(CL);
    let mut times = Vec::new();
    let mut rng = Rng::new(99);
    let (mut hits, mut misses) = (0, 0);
    let mut checked = 0;
    for c in cases(&w, 24, 11) {
        // compared with the raw walk below: no tidying
        let settings = RouteSettings {
            optimize: false,
            ..RouteSettings::default()
        };
        let mut r = Router::new(&w, &cp, settings);
        r.start(c.start, c.layer, NetId(0)).unwrap();
        let steps = 40;
        for k in 1..=steps {
            let f = k as f64 / steps as f64;
            let cur = Pt::new(
                c.start.x + ((c.end.x - c.start.x) as f64 * f) as i64 + rng.range(-MM / 4, MM / 4),
                c.start.y + ((c.end.y - c.start.y) as f64 * f) as i64 + rng.range(-MM / 4, MM / 4),
            );
            let t0 = Instant::now();
            let pv = r.update(cur).unwrap();
            times.push(t0.elapsed().as_secs_f64() * 1e3);
            if k % 8 == 0 {
                // same result without cache
                let direct = walk_or_search(
                    &w,
                    &cp,
                    &style(c.layer),
                    shape(c.start, cur, RouteSettings::default().corner),
                    WalkPolicy::Shortest,
                    RouteSettings::default().max_walk_iterations,
                    &SearchSettings::default(),
                );
                let mut path = vec![c.start];
                for it in &pv.items {
                    if let Shape::Track { b, .. } = it.shape {
                        path.push(b);
                    }
                }
                let mut dp = direct.path.clone();
                tr_route::geom::simplify(&mut dp);
                tr_route::geom::simplify(&mut path);
                if dp.len() >= 2 {
                    assert_eq!(path, dp, "cached preview differs");
                    checked += 1;
                }
            }
        }
        let (h, m) = r.search_cache_stats();
        hits += h;
        misses += m;
    }
    times.sort_by(f64::total_cmp);
    let p50 = times[times.len() / 2];
    let p95 = times[times.len() * 95 / 100];
    let max = *times.last().unwrap();
    eprintln!(
        "walkaround session: n={} p50={p50:.3} ms p95={p95:.3} ms max={max:.3} ms, raster cache hits {hits} misses {misses}, {checked} previews == uncached",
        times.len()
    );
    assert!(checked > 20);
    if !cfg!(debug_assertions) {
        assert!(
            p95 < perf::slacked(16.0),
            "p95 {p95:.3} ms over 16 ms budget"
        );
    }
}

/// Budget + correctness with exact pad obstacles: the dense board plus 150 rotated rectangular
/// SMD pads; walkaround update p95 < 16 ms (release) and every preview clear of all copper.
#[test]
fn timing_perf_walkaround_with_rect_pads() {
    let w = dense_two_layer(&DenseBoardSpec {
        pads: 150,
        ..DenseBoardSpec::default()
    });
    let npads = w
        .iter()
        .filter(|it| matches!(it.shape, Shape::Poly { .. }))
        .count();
    assert!(npads >= 100, "{npads} pads placed");
    let cp = ConstClearance(CL);
    let mut times = Vec::new();
    let mut dirty = 0;
    for c in cases(&w, 300, 11) {
        let mut r = Router::new(&w, &cp, RouteSettings::default());
        r.start(c.start, c.layer, NetId(0)).unwrap();
        let t0 = Instant::now();
        let pv = r.update(c.end).unwrap();
        times.push(t0.elapsed().as_secs_f64() * 1e3);
        if pv.items.iter().any(|it| !w.colliding(it, &cp).is_empty()) {
            dirty += 1;
        }
    }
    times.sort_by(f64::total_cmp);
    let p95 = times[times.len() * 95 / 100];
    eprintln!(
        "walkaround with {npads} rect pads: n={} p50={:.3} ms p95={p95:.3} ms max={:.3} ms, dirty {dirty}",
        times.len(),
        times[times.len() / 2],
        times.last().unwrap()
    );
    assert_eq!(dirty, 0);
    if !cfg!(debug_assertions) {
        assert!(
            p95 < perf::slacked(16.0),
            "p95 {p95:.3} ms over 16 ms budget"
        );
    }
}

/// Walk tidying (`RouteSettings.optimize`, default on): on the dense board the router's
/// walkaround heads get shorter, stay clean and keep the corner mode's directions.
#[test]
fn optimised_walks_are_shorter_clean_and_keep_corner_mode() {
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(CL);
    let (mut n, mut shorter, mut raw_len, mut opt_len) = (0, 0, 0.0, 0.0);
    for (k, c) in cases(&w, 120, 77).into_iter().enumerate() {
        let corner = [
            CornerMode::Mitred45 {
                diagonal_first: false,
            },
            CornerMode::Ortho90 { x_first: true },
            CornerMode::AnyAngle,
        ][k % 3];
        let run = |optimize: bool| {
            let mut r = Router::new(
                &w,
                &cp,
                RouteSettings {
                    corner,
                    optimize,
                    ..RouteSettings::default()
                },
            );
            r.start(c.start, c.layer, NetId(0)).unwrap();
            r.update(c.end).unwrap()
        };
        let (raw, opt) = (run(false), run(true));
        assert_eq!(raw.reached, opt.reached, "same reach");
        let path = |pv: &tr_route::router::Preview| {
            let mut v = vec![c.start];
            v.extend(pv.items.iter().filter_map(|it| match it.shape {
                Shape::Track { b, .. } => Some(b),
                _ => None,
            }));
            v
        };
        let (pr, po) = (path(&raw), path(&opt));
        assert_eq!(pr.last(), po.last(), "same end");
        assert!(path_collisions(&w, &cp, &style(c.layer), &po).is_empty());
        // tidying never adds a leg the corner mode would not draw (the walk itself may wrap
        // octagon hulls diagonally, also in 90° mode)
        let off_mode = |p: &[Pt]| {
            p.windows(2)
                .filter(|s| {
                    let (dx, dy) = ((s[1].x - s[0].x).abs(), (s[1].y - s[0].y).abs());
                    match corner {
                        CornerMode::Ortho90 { .. } => !(dx == 0 || dy == 0),
                        CornerMode::Mitred45 { .. } => !(dx == 0 || dy == 0 || dx == dy),
                        CornerMode::AnyAngle => false,
                    }
                })
                .count()
        };
        assert!(off_mode(&po) <= off_mode(&pr), "{pr:?} -> {po:?}");
        let (lr, lo) = (
            tr_route::geom::path_length(&pr),
            tr_route::geom::path_length(&po),
        );
        assert!(lo <= lr + 1.0, "longer: {lo} > {lr}");
        n += 1;
        raw_len += lr;
        opt_len += lo;
        if lo + 1.0 < lr {
            shorter += 1;
        }
    }
    eprintln!(
        "walk tidying: {shorter}/{n} heads shorter, total {:.1} → {:.1} mm",
        raw_len / MM as f64,
        opt_len / MM as f64
    );
    assert!(shorter > 0);
}

/// The grid search grows its window (1×, 4×, 12× margin) as one continued A*: a wall 30 mm
/// wide between two points 2 mm apart is passed only in the 12× window; a wall wider than that
/// window is not; both deterministic, the found path clean.
#[test]
fn timing_search_grows_its_window_past_a_long_wall() {
    use tr_route::geom::PtExt as _;
    use tr_route::search::search_route;
    let wall = |half: i64| {
        let mut w = World::new(MM);
        w.insert(Item {
            id: 0,
            net: NetId(7),
            shape: Shape::Track {
                a: Pt::new(-half, MM),
                b: Pt::new(half, MM),
                width: MM / 4,
                layer: 0,
            },
            locked: false,
        });
        w
    };
    let cp = ConstClearance(CL);
    let st = style(0);
    let s = SearchSettings::default();
    let (a, b) = (Pt::new(0, 0), Pt::new(0, 2 * MM));
    let w = wall(15 * MM);
    let p = search_route(&w, &cp, &st, a, b, &s).expect("path around the 30 mm wall");
    assert!(path_collisions(&w, &cp, &st, &p).is_empty());
    assert_eq!((p[0], *p.last().unwrap()), (a, b));
    let len: f64 = p.windows(2).map(|q| q[0].dist(q[1])).sum();
    assert!(len > 30.0 * MM as f64, "detour around the wall end: {len}");
    assert_eq!(Some(p), search_route(&w, &cp, &st, a, b, &s));
    // 2 × 30 mm: beyond the 12× window (24 mm margin) – no path, and quickly so
    let w = wall(30 * MM);
    let t0 = Instant::now();
    assert_eq!(search_route(&w, &cp, &st, a, b, &s), None);
    assert!(t0.elapsed().as_secs_f64() < perf::slacked(0.5));
}

/// A head towards a cursor a few nm off the start's axis (cursor on the 0.1 mm grid, start on a
/// pad placed in mil, run 23) runs straight to the cursor's projection – no micro-segment that
/// the file grid would collapse; a jog of 10 nm and more keeps its 45° tail.
#[test]
fn head_drops_a_jog_of_a_few_nm() {
    use tr_model::mm;
    use tr_route::geom::PtExt;
    let w = World::new(mm(1.0));
    let cp = ConstClearance(mm(0.2));
    let start = Pt::new(639_999_990, 819_999_884); // (251.9685, 322.8346) mil
    for (cursor, straight) in [
        (Pt::new(mm(20.0), mm(8.2)), true),
        (Pt::new(mm(20.0), mm(8.2) + 2_000), false),
        (Pt::new(mm(6.4), mm(20.0)), true),
    ] {
        let mut r = Router::new(&w, &cp, RouteSettings::default());
        r.start(start, 0, NetId(1)).unwrap();
        let p = r.update(cursor).unwrap();
        let segs: Vec<(Pt, Pt)> = p
            .items
            .iter()
            .filter_map(|it| match it.shape {
                Shape::Track { a, b, .. } => Some((a, b)),
                _ => None,
            })
            .collect();
        let end = segs.last().unwrap().1;
        assert!(end.dist(cursor) <= 1_000.0, "{cursor:?}: ends at {end:?}");
        if straight {
            assert_eq!(segs.len(), 1, "{cursor:?}: {segs:?}");
        } else {
            assert_eq!(end, cursor, "{segs:?}");
            assert!(segs.iter().all(|(a, b)| a.dist(*b) > 1_000.0), "{segs:?}");
        }
    }
}
