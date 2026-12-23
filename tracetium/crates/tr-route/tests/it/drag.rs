//! Drag: segment / corner / via, with shove or motion limiting.

use crate::common;
use crate::perf;

use std::time::Instant;

use tr_model::mm;
use tr_route::diffpair::offset_path;
use tr_route::drag::{
    drag_corner, drag_pair_corner, drag_pair_segment, drag_pair_via, drag_segment, drag_via,
    DragError, DragResult, DragSession, DragSettings, DragTarget,
};
use tr_route::gen::{bus_board, BusBoardSpec, MM};
use tr_route::geom::{Pt, PtExt};
use tr_route::item::{ConstClearance, Item, ItemId, NetId, Shape};
use tr_route::line::is_octilinear;
use tr_route::router::RouteMode;
use tr_route::world::World;

const W: i64 = 20_000_000;
const CL: i64 = 12_500_000;

fn track(a: Pt, b: Pt, net: u64, layer: u8) -> Item {
    Item {
        id: 0,
        net: NetId(net),
        shape: Shape::Track {
            a,
            b,
            width: W,
            layer,
        },
        locked: false,
    }
}

fn via(p: Pt, net: u64, locked: bool) -> Item {
    Item {
        id: 0,
        net: NetId(net),
        shape: Shape::Via {
            p,
            diameter: mm(0.6),
            layers: (0, 1),
        },
        locked,
    }
}

fn insert_path(w: &mut World, path: &[Pt], net: u64) -> Vec<ItemId> {
    path.windows(2)
        .map(|s| w.insert(track(s[0], s[1], net, 0)))
        .collect()
}

/// Apply a drag result to a copy of the world.
fn applied(w: &World, r: &DragResult) -> World {
    let mut w = w.clone();
    for id in &r.removed {
        w.remove(*id);
    }
    for it in &r.added {
        w.insert(Item {
            id: 0,
            ..it.clone()
        });
    }
    w
}

fn violations(w: &World, cp: &ConstClearance) -> usize {
    w.iter().map(|it| w.colliding(it, cp).len()).sum()
}

fn net_path_ends(w: &World, net: u64) -> Vec<Pt> {
    let mut deg = std::collections::BTreeMap::new();
    for it in w.iter().filter(|i| i.net == NetId(net)) {
        if let Shape::Track { a, b, .. } = it.shape {
            *deg.entry(a).or_insert(0) += 1;
            *deg.entry(b).or_insert(0) += 1;
        }
    }
    deg.into_iter()
        .filter(|(_, d)| *d == 1)
        .map(|(p, _)| p)
        .collect()
}

fn path_of(r: &DragResult, net: u64) -> Vec<Pt> {
    let segs: Vec<(Pt, Pt)> = r
        .added
        .iter()
        .filter(|i| i.net == NetId(net))
        .filter_map(|i| {
            if let Shape::Track { a, b, .. } = i.shape {
                Some((a, b))
            } else {
                None
            }
        })
        .collect();
    let mut p = vec![segs[0].0];
    p.extend(segs.iter().map(|s| s.1));
    p
}

#[test]
fn drag_middle_segment_keeps_neighbour_directions() {
    let mut w = World::new(MM);
    let ids = insert_path(
        &mut w,
        &[
            Pt::new(0, 0),
            Pt::new(0, mm(5.0)),
            Pt::new(mm(10.0), mm(5.0)),
            Pt::new(mm(10.0), 0),
        ],
        1,
    );
    let cp = ConstClearance(CL);
    let r = drag_segment(
        &w,
        &cp,
        ids[1],
        Pt::new(mm(4.0), mm(7.0)),
        &DragSettings::default(),
    )
    .unwrap();
    assert_eq!(r.applied, 1.0);
    assert_eq!(r.removed, ids);
    let p = path_of(&r, 1);
    assert_eq!(
        p,
        vec![
            Pt::new(0, 0),
            Pt::new(0, mm(7.0)),
            Pt::new(mm(10.0), mm(7.0)),
            Pt::new(mm(10.0), 0)
        ]
    );
}

#[test]
fn drag_single_segment_gets_45_degree_connectors() {
    let mut w = World::new(MM);
    let ids = insert_path(&mut w, &[Pt::new(0, 0), Pt::new(mm(10.0), 0)], 1);
    // pads (locked, same net) at both ends
    w.insert(via(Pt::new(0, 0), 1, true));
    w.insert(via(Pt::new(mm(10.0), 0), 1, true));
    let cp = ConstClearance(CL);
    let r = drag_segment(
        &w,
        &cp,
        ids[0],
        Pt::new(mm(5.0), mm(2.0)),
        &DragSettings::default(),
    )
    .unwrap();
    let p = path_of(&r, 1);
    assert_eq!(p.first(), Some(&Pt::new(0, 0)));
    assert_eq!(p.last(), Some(&Pt::new(mm(10.0), 0)));
    assert_eq!(p.len(), 4);
    assert!(is_octilinear(&p));
    assert!(p[1].y == mm(2.0) && p[2].y == mm(2.0));
}

#[test]
fn drag_bus_track_shoves_the_rest_cleanly() {
    let s = BusBoardSpec {
        tracks: 12,
        cross_pitch: 0,
        ..BusBoardSpec::default()
    };
    let w = bus_board(&s);
    let cp = ConstClearance(s.clearance);
    // middle segment of the top bus track, dragged down 4 pitches
    let top: Vec<&Item> = w
        .iter()
        .filter(|i| i.net == w.iter().next().unwrap().net)
        .collect();
    let mid = top[1].id;
    let target = Pt::new(30 * MM, s.y_top - 4 * s.pitch() - s.pitch() / 3);
    let r = drag_segment(&w, &cp, mid, target, &DragSettings::default()).unwrap();
    assert_eq!(r.applied, 1.0, "{:?}", r.shove_fallback);
    assert!(r.removed.len() > 3, "other tracks were shoved");
    assert!(r.shove.moved_chains >= 3, "{:?}", r.shove);
    let after = applied(&w, &r);
    assert_eq!(violations(&after, &cp), 0);
    // every net keeps its two end points
    for it in w
        .iter()
        .filter(|i| matches!(i.shape, Shape::Track { a, .. } if a.x == s.x0))
    {
        let ends = net_path_ends(&after, it.net.0);
        assert_eq!(ends.len(), 2, "net {:?}", it.net);
        assert!(ends.iter().any(|p| p.x == s.x0) && ends.iter().any(|p| p.x == s.x1));
    }
}

#[test]
fn walkaround_mode_limits_motion_at_obstacle() {
    let mut w = World::new(MM);
    let ids = insert_path(
        &mut w,
        &[
            Pt::new(0, 0),
            Pt::new(0, mm(5.0)),
            Pt::new(mm(10.0), mm(5.0)),
            Pt::new(mm(10.0), 0),
        ],
        1,
    );
    w.insert(Item {
        locked: true,
        ..track(Pt::new(mm(2.0), mm(7.0)), Pt::new(mm(8.0), mm(7.0)), 2, 0)
    });
    let cp = ConstClearance(CL);
    for mode in [RouteMode::Walkaround, RouteMode::Shove] {
        let s = DragSettings {
            mode,
            ..DragSettings::default()
        };
        let r = drag_segment(&w, &cp, ids[1], Pt::new(mm(4.0), mm(9.0)), &s).unwrap();
        assert!(
            r.applied > 0.2 && r.applied < 1.0,
            "{mode:?}: {}",
            r.applied
        );
        assert_eq!(violations(&applied(&w, &r), &cp), 0, "{mode:?}");
        assert_eq!(r.shove_fallback.is_some(), mode == RouteMode::Shove);
    }
}

#[test]
fn highlight_mode_reports_collisions() {
    let mut w = World::new(MM);
    let ids = insert_path(
        &mut w,
        &[
            Pt::new(0, 0),
            Pt::new(0, mm(5.0)),
            Pt::new(mm(10.0), mm(5.0)),
            Pt::new(mm(10.0), 0),
        ],
        1,
    );
    let wall = w.insert(Item {
        locked: true,
        ..track(Pt::new(mm(2.0), mm(7.0)), Pt::new(mm(8.0), mm(7.0)), 2, 0)
    });
    let cp = ConstClearance(CL);
    let s = DragSettings {
        mode: RouteMode::HighlightCollisions,
        ..DragSettings::default()
    };
    let r = drag_segment(&w, &cp, ids[1], Pt::new(mm(4.0), mm(7.0)), &s).unwrap();
    assert_eq!(r.applied, 1.0);
    assert_eq!(r.collisions, vec![wall]);
    assert_eq!(r.shove, Default::default(), "no shove in highlight mode");
}

#[test]
fn drag_corner_reshapes_both_legs() {
    let mut w = World::new(MM);
    let ids = insert_path(
        &mut w,
        &[
            Pt::new(0, 0),
            Pt::new(mm(10.0), 0),
            Pt::new(mm(10.0), mm(10.0)),
        ],
        1,
    );
    let cp = ConstClearance(CL);
    let r = drag_corner(
        &w,
        &cp,
        ids[0],
        Pt::new(mm(10.0), 0),
        Pt::new(mm(7.0), mm(3.0)),
        &DragSettings::default(),
    )
    .unwrap();
    assert_eq!(r.applied, 1.0);
    let p = path_of(&r, 1);
    assert_eq!(p.first(), Some(&Pt::new(0, 0)));
    assert_eq!(p.last(), Some(&Pt::new(mm(10.0), mm(10.0))));
    assert!(p.contains(&Pt::new(mm(7.0), mm(3.0))));
    assert!(is_octilinear(&p));
}

#[test]
fn drag_via_moves_stubs_on_both_layers() {
    let mut w = World::new(MM);
    let v = w.insert(via(Pt::new(mm(5.0), mm(5.0)), 1, false));
    w.insert(track(Pt::new(0, mm(5.0)), Pt::new(mm(5.0), mm(5.0)), 1, 0));
    w.insert(track(
        Pt::new(mm(5.0), mm(5.0)),
        Pt::new(mm(5.0), mm(12.0)),
        1,
        1,
    ));
    let cp = ConstClearance(CL);
    let to = Pt::new(mm(7.0), mm(4.0));
    let r = drag_via(&w, &cp, v, to, &DragSettings::default()).unwrap();
    assert_eq!(r.applied, 1.0);
    assert_eq!(r.removed.len(), 3);
    let after = applied(&w, &r);
    assert!(after
        .iter()
        .any(|i| matches!(i.shape, Shape::Via { p, .. } if p == to)));
    for layer in [0u8, 1] {
        assert!(after.iter().any(
            |i| matches!(i.shape, Shape::Track { b, layer: l, .. } if b == to && l == layer)
                || matches!(i.shape, Shape::Track { a, layer: l, .. } if a == to && l == layer)
        ));
    }
    assert_eq!(violations(&after, &cp), 0);
}

#[test]
fn drag_via_stops_at_foreign_via() {
    let mut w = World::new(MM);
    let v = w.insert(via(Pt::new(mm(5.0), mm(5.0)), 1, false));
    w.insert(via(Pt::new(mm(8.0), mm(5.0)), 2, true));
    let cp = ConstClearance(CL);
    let r = drag_via(
        &w,
        &cp,
        v,
        Pt::new(mm(8.0), mm(5.0)),
        &DragSettings::default(),
    )
    .unwrap();
    assert!(r.applied > 0.5 && r.applied < 1.0, "{}", r.applied);
    assert_eq!(violations(&applied(&w, &r), &cp), 0);
}

/// Budget: segment drag with shove on the bus board (moves up to all 50 tracks) < 16 ms p95.
#[test]
fn timing_perf_drag_shove_p95() {
    let s = BusBoardSpec::default();
    let w = bus_board(&s);
    let cp = ConstClearance(s.clearance);
    let first_net = w.iter().next().unwrap().net;
    let mid = w.iter().filter(|i| i.net == first_net).nth(1).unwrap().id;
    let mut times = Vec::new();
    let mut max_removed = 0;
    let n = 100;
    for k in 0..n {
        let depth = (k % 25) as i64;
        let c = Pt::new(30 * MM, s.y_top - depth * s.pitch() - s.pitch() / 3);
        let t0 = Instant::now();
        let r = drag_segment(&w, &cp, mid, c, &DragSettings::default()).unwrap();
        times.push(t0.elapsed().as_secs_f64() * 1e3);
        max_removed = max_removed.max(r.removed.len());
        if k < 3 {
            assert_eq!(violations(&applied(&w, &r), &cp), 0);
        }
        let r2 = drag_segment(&w, &cp, mid, c, &DragSettings::default()).unwrap();
        assert_eq!(r, r2, "deterministic");
    }
    times.sort_by(f64::total_cmp);
    let p95 = times[n * 95 / 100];
    println!(
        "drag update: n={n} p50={:.3} ms p95={:.3} ms max={:.3} ms max items replaced={max_removed}",
        times[n / 2],
        p95,
        times[n - 1]
    );
    if !cfg!(debug_assertions) {
        assert!(p95 < perf::slacked(16.0), "drag p95 {p95} ms over budget");
    }
}

fn bus_with_via(tracks: usize, stub: bool) -> (BusBoardSpec, World, ItemId, i64) {
    let s = BusBoardSpec {
        tracks,
        cross_pitch: 0,
        ..BusBoardSpec::default()
    };
    let mut w = bus_board(&s);
    let bottom = s.y_top - (tracks as i64 - 1) * s.pitch();
    let at = Pt::new(30 * MM, bottom - 3 * MM);
    let v = w.insert(via(at, 900_001, false));
    if stub {
        w.insert(track(Pt::new(30 * MM, bottom - 8 * MM), at, 900_001, 0));
        w.insert(track(at, Pt::new(36 * MM, bottom - 3 * MM), 900_001, 1));
    }
    (s, w, v, bottom)
}

#[test]
fn drag_via_with_stubs_shoves_bus_tracks() {
    let (s, w, v, bottom) = bus_with_via(10, true);
    let cp = ConstClearance(s.clearance);
    for depth in [0i64, 2, 5] {
        let to = Pt::new(30 * MM, bottom + depth * s.pitch());
        let r = drag_via(&w, &cp, v, to, &DragSettings::default()).unwrap();
        assert_eq!(r.applied, 1.0, "depth {depth}: {:?}", r.shove_fallback);
        assert!(r.shove_fallback.is_none());
        // via + 2 stubs + ≥ depth+1 bus chains of 3 segments
        assert!(
            r.removed.len() >= 3 + 3 * (depth as usize + 1),
            "{}",
            r.removed.len()
        );
        let after = applied(&w, &r);
        assert_eq!(violations(&after, &cp), 0, "depth {depth}");
        assert!(after
            .iter()
            .any(|i| matches!(i.shape, Shape::Via { p, .. } if p == to)));
    }
}

#[test]
fn drag_lone_via_shoves_and_walkaround_mode_limits() {
    let (s, w, v, bottom) = bus_with_via(6, false);
    let cp = ConstClearance(s.clearance);
    let to = Pt::new(30 * MM, bottom + 2 * s.pitch());
    let r = drag_via(&w, &cp, v, to, &DragSettings::default()).unwrap();
    assert_eq!(r.applied, 1.0);
    assert_eq!(violations(&applied(&w, &r), &cp), 0);
    let lim = drag_via(
        &w,
        &cp,
        v,
        to,
        &DragSettings {
            mode: RouteMode::Walkaround,
            ..DragSettings::default()
        },
    )
    .unwrap();
    assert!(lim.applied > 0.5 && lim.applied < 1.0, "{}", lim.applied);
    assert_eq!(violations(&applied(&w, &lim), &cp), 0);
}

/// Budget: via drag (two stubs) with shove on the 50-track bus < 16 ms p95.
#[test]
fn timing_perf_drag_via_shove_p95() {
    let (s, w, v, bottom) = bus_with_via(50, true);
    let cp = ConstClearance(s.clearance);
    let mut times = Vec::new();
    let mut full = 0;
    let mut max_removed = 0;
    for k in 0..100i64 {
        let depth = (k % 40 - 20).abs();
        let to = Pt::new(30 * MM + (k % 5) * MM / 10, bottom + depth * s.pitch());
        let t0 = Instant::now();
        let r = drag_via(&w, &cp, v, to, &DragSettings::default()).unwrap();
        times.push(t0.elapsed().as_secs_f64() * 1e3);
        if r.applied == 1.0 {
            full += 1;
        }
        max_removed = max_removed.max(r.removed.len());
    }
    times.sort_by(f64::total_cmp);
    let p95 = times[times.len() * 95 / 100];
    eprintln!(
        "via drag: full {full}/100, max removed {max_removed}, p50 {:.3} ms p95 {p95:.3} ms max {:.3} ms",
        times[times.len() / 2],
        times[times.len() - 1]
    );
    assert!(full >= 95, "full {full}");
    if !cfg!(debug_assertions) {
        assert!(
            p95 < perf::slacked(16.0),
            "via drag p95 {p95:.3} ms over budget"
        );
    }
}

/// Diff-pair drag: the coupled middle segments of both members move together (pitch kept,
/// the members never push each other), a bus above is shoved, everything clean; the motion is
/// limited at a locked track; a lone track has no partner.
#[test]
fn drag_pair_segment_keeps_pitch_and_shoves() {
    let (np, nn) = (1u64, 2u64);
    let pitch = mm(0.35);
    let mut w = World::new(MM);
    // pair: 45° in, coupled middle, 45° out – true offsets of a centreline
    let centre = [
        Pt::new(0, 0),
        Pt::new(4 * MM, 0),
        Pt::new(5 * MM, MM),
        Pt::new(15 * MM, MM),
        Pt::new(16 * MM, 0),
        Pt::new(20 * MM, 0),
    ];
    let pp = offset_path(&centre, pitch as f64 / 2.0);
    let mut nn_path = offset_path(&centre, -(pitch as f64) / 2.0);
    let p_ids = insert_path(&mut w, &pp, np);
    // reversed partner orientation on purpose
    nn_path.reverse();
    insert_path(&mut w, &nn_path, nn);
    // bus above the pair
    for k in 0..5 {
        let y = mm(2.0) + k * mm(0.35);
        w.insert(track(
            Pt::new(-5 * MM, y),
            Pt::new(25 * MM, y),
            100 + k as u64,
            0,
        ));
    }
    let cp = ConstClearance(CL);
    assert_eq!(violations(&w, &cp), 0);
    let mid = p_ids[2];
    let s = DragSettings::default();
    let t0 = Instant::now();
    let r = drag_pair_segment(
        &w,
        &cp,
        mid,
        NetId(nn),
        mm(0.5),
        Pt::new(10 * MM, mm(3.0)),
        &s,
    )
    .unwrap();
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    assert!(r.applied > 0.99, "applied {}", r.applied);
    let after = applied(&w, &r);
    assert_eq!(violations(&after, &cp), 0);
    // both members moved, still `pitch` apart on the dragged stretch
    let (p2, n2) = (path_of(&r, np), path_of(&r, nn));
    let top = |path: &[Pt]| path.iter().map(|p| p.y).max().unwrap();
    assert!(top(&p2) > mm(2.5), "{p2:?}");
    assert!((top(&p2) - top(&n2) - pitch).abs() <= 2, "pitch kept");
    let shoved = r
        .removed
        .iter()
        .filter(|id| w.get(**id).is_some_and(|i| i.net.0 >= 100))
        .count();
    assert!(shoved >= 2, "bus shoved: {shoved}");
    // ends stay where they were
    assert_eq!(net_path_ends(&after, np), net_path_ends(&w, np));
    assert_eq!(net_path_ends(&after, nn), net_path_ends(&w, nn));
    eprintln!("pair drag + shove {ms:.2} ms, {shoved} bus tracks moved");

    // a locked track above limits the motion
    let mut w2 = w.clone();
    // (between the pair and the bus, clear of both)
    w2.insert(Item {
        locked: true,
        ..track(Pt::new(-5 * MM, mm(1.6)), Pt::new(25 * MM, mm(1.6)), 99, 0)
    });
    let r = drag_pair_segment(
        &w2,
        &cp,
        mid,
        NetId(nn),
        mm(0.5),
        Pt::new(10 * MM, mm(3.0)),
        &s,
    )
    .unwrap();
    assert!(
        r.applied < 0.9 && r.shove_fallback.is_some(),
        "{}",
        r.applied
    );
    assert_eq!(violations(&applied(&w2, &r), &cp), 0);

    // no partner
    let lone = w.insert(track(Pt::new(0, -5 * MM), Pt::new(5 * MM, -5 * MM), 7, 0));
    assert_eq!(
        drag_pair_segment(&w, &cp, lone, NetId(nn), mm(0.5), Pt::new(0, -4 * MM), &s),
        Err(DragError::NoPartner(lone))
    );
}

/// Dragged copper pushes free vias along the motion (incremental shove – no jumping over the
/// via); a locked via still limits the motion; with `push_vias = false` a free via limits too.
#[test]
fn drag_segment_pushes_free_via() {
    for (locked, push) in [(false, true), (true, true), (false, false)] {
        let mut w = World::new(MM);
        let ids = insert_path(
            &mut w,
            &[
                Pt::new(0, 0),
                Pt::new(5 * MM, 0),
                Pt::new(15 * MM, 0),
                Pt::new(20 * MM, 0),
            ],
            1,
        );
        let v = w.insert(via(Pt::new(10 * MM, 2 * MM), 9, locked));
        let cp = ConstClearance(CL);
        let s = DragSettings {
            push_vias: push,
            ..DragSettings::default()
        };
        let t0 = Instant::now();
        let r = drag_segment(&w, &cp, ids[1], Pt::new(10 * MM, 3 * MM), &s).unwrap();
        let ms = t0.elapsed().as_secs_f64() * 1e3;
        let after = applied(&w, &r);
        assert_eq!(violations(&after, &cp), 0, "locked {locked} push {push}");
        if locked || !push {
            assert!(r.applied < 0.6, "{}", r.applied);
            assert!(!r.removed.contains(&v));
        } else {
            assert!(r.applied > 0.99, "{}", r.applied);
            assert!(r.removed.contains(&v), "via pushed");
            // the via went up with the segment (carried along), not down through it
            let vy = after
                .iter()
                .find_map(|it| match it.shape {
                    Shape::Via { p, .. } if it.net == NetId(9) => Some(p.y),
                    _ => None,
                })
                .unwrap();
            assert!(vy > 3 * MM, "via carried along: y {vy}");
            eprintln!("drag pushing a via: {ms:.2} ms");
        }
    }
}

/// Stress + budget: random segment drags with shove on the dense 2-layer board (free vias
/// everywhere, so the incremental via push runs often): never a violation, p95 < 16 ms.
#[test]
fn timing_perf_drag_dense_board_with_via_push() {
    use tr_route::gen::{dense_two_layer, DenseBoardSpec, Rng};
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(MM / 8);
    let tracks: Vec<(ItemId, Pt, Pt)> = w
        .iter()
        .filter_map(|it| match it.shape {
            Shape::Track { a, b, .. } if !it.locked && a.dist(b) > (2 * MM) as f64 => {
                Some((it.id, a, b))
            }
            _ => None,
        })
        .collect();
    let mut rng = Rng::new(5);
    let (mut times, mut moved, mut pushed_vias) = (Vec::new(), 0, 0);
    for _ in 0..120 {
        let (id, a, b) = tracks[rng.range(0, tracks.len() as i64) as usize];
        let m = Pt::new((a.x + b.x) / 2, (a.y + b.y) / 2);
        let d = rng.range(MM / 4, 2 * MM) * if rng.chance(50) { 1 } else { -1 };
        let cursor = if a.y == b.y {
            Pt::new(m.x, m.y + d)
        } else {
            Pt::new(m.x + d, m.y)
        };
        let t0 = Instant::now();
        let r = drag_segment(&w, &cp, id, cursor, &DragSettings::default()).unwrap();
        times.push(t0.elapsed().as_secs_f64() * 1e3);
        if times.len() <= 20 {
            let again = drag_segment(&w, &cp, id, cursor, &DragSettings::default()).unwrap();
            assert_eq!(r, again, "deterministic");
        }
        if r.applied > 0.0 {
            moved += 1;
        }
        pushed_vias += r
            .removed
            .iter()
            .filter(|i| matches!(w.get(**i).map(|x| &x.shape), Some(Shape::Via { .. })))
            .count();
        assert_eq!(
            violations(&applied(&w, &r), &cp),
            0,
            "drag of {id} to {cursor:?}"
        );
    }
    times.sort_by(f64::total_cmp);
    let p95 = times[times.len() * 95 / 100];
    eprintln!(
        "dense drag + via push: n={} moved {moved}, vias pushed {pushed_vias}, p50 {:.2} ms p95 {p95:.2} ms max {:.2} ms",
        times.len(),
        times[times.len() / 2],
        times.last().unwrap()
    );
    if !cfg!(debug_assertions) {
        assert!(p95 < perf::slacked(16.0), "p95 {p95:.2} ms");
    }
}

/// Diff-pair corner drag: the centreline corner follows the cursor, both members are
/// re-offset locally (pitch kept, members clean against each other), a bus nearby is shoved,
/// the member ends stay; a corner without two legs on either side is refused.
#[test]
fn drag_pair_corner_keeps_pitch_and_shoves() {
    use tr_route::geom::dist_point_seg;
    let (np, nn) = (1u64, 2u64);
    let pitch = mm(0.35);
    let mut w = World::new(MM);
    let centre = [
        Pt::new(0, 0),
        Pt::new(4 * MM, 0),
        Pt::new(5 * MM, MM),
        Pt::new(15 * MM, MM),
        Pt::new(16 * MM, 0),
        Pt::new(20 * MM, 0),
    ];
    let pp = offset_path(&centre, pitch as f64 / 2.0);
    let mut npth = offset_path(&centre, -(pitch as f64) / 2.0);
    let p_ids = insert_path(&mut w, &pp, np);
    npth.reverse();
    insert_path(&mut w, &npth, nn);
    for k in 0..4 {
        let y = mm(2.4) + k * mm(0.35);
        w.insert(track(
            Pt::new(-5 * MM, y),
            Pt::new(25 * MM, y),
            100 + k as u64,
            0,
        ));
    }
    let cp = ConstClearance(CL);
    assert_eq!(violations(&w, &cp), 0);
    let s = DragSettings::default();
    let grab = pp[2];
    let cursor = Pt::new(7 * MM, mm(2.5));
    let t0 = Instant::now();
    let r = drag_pair_corner(&w, &cp, p_ids[0], NetId(nn), mm(0.5), grab, cursor, &s).unwrap();
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    assert!(
        r.applied > 0.99,
        "applied {} {:?}",
        r.applied,
        r.shove_fallback
    );
    let after = applied(&w, &r);
    assert_eq!(violations(&after, &cp), 0);
    let (p2, n2) = (path_of(&r, np), path_of(&r, nn));
    assert!(p2.iter().any(|q| q.y > mm(2.4)), "corner moved up: {p2:?}");
    // coupled: every vertex of one member within ~pitch of the other member
    let near = |q: Pt, other: &[Pt]| {
        other
            .windows(2)
            .map(|s| dist_point_seg(q, s[0], s[1]))
            .fold(f64::MAX, f64::min)
    };
    for q in &p2 {
        assert!(near(*q, &n2) <= pitch as f64 * 1.1, "{q:?} far from n");
    }
    for q in &n2 {
        assert!(near(*q, &p2) <= pitch as f64 * 1.1, "{q:?} far from p");
    }
    assert_eq!(net_path_ends(&after, np), net_path_ends(&w, np));
    assert_eq!(net_path_ends(&after, nn), net_path_ends(&w, nn));
    let shoved = r
        .removed
        .iter()
        .filter(|id| w.get(**id).is_some_and(|i| i.net.0 >= 100))
        .count();
    assert!(shoved >= 1, "bus shoved");
    eprintln!("pair corner drag + shove {ms:.2} ms, {shoved} bus tracks moved");
}

/// Corners next to a member end: the end legs keep their lines, both members still end at
/// their fixed ends, the pitch is kept; staggered ends work, mismatched corners are refused.
#[test]
fn drag_pair_corner_next_to_end() {
    use tr_route::geom::dist_point_seg;
    let (np, nn) = (1u64, 2u64);
    let pitch = mm(0.35);
    let cp = ConstClearance(CL);
    let s = DragSettings::default();
    let near = |q: Pt, other: &[Pt]| {
        other
            .windows(2)
            .map(|s| dist_point_seg(q, s[0], s[1]))
            .fold(f64::MAX, f64::min)
    };
    // single-corner pair (both sides are end legs), plain and with staggered ends
    for stagger in [0, mm(0.2)] {
        let mut w = World::new(MM);
        let c3 = [Pt::new(0, 0), Pt::new(5 * MM, 0), Pt::new(10 * MM, 5 * MM)];
        let mut pp = offset_path(&c3, pitch as f64 / 2.0);
        pp[0].x += stagger;
        let p3 = insert_path(&mut w, &pp, np);
        insert_path(&mut w, &offset_path(&c3, -(pitch as f64) / 2.0), nn);
        assert_eq!(violations(&w, &cp), 0);
        let cursor = Pt::new(5 * MM, 2 * MM);
        let t0 = Instant::now();
        let r = drag_pair_corner(
            &w,
            &cp,
            p3[0],
            NetId(nn),
            mm(0.5),
            Pt::new(5 * MM, 0),
            cursor,
            &s,
        )
        .unwrap();
        let ms = t0.elapsed().as_secs_f64() * 1e3;
        assert!(r.applied > 0.99, "stagger {stagger}: applied {}", r.applied);
        let after = applied(&w, &r);
        assert_eq!(violations(&after, &cp), 0);
        assert_eq!(net_path_ends(&after, np), net_path_ends(&w, np));
        assert_eq!(net_path_ends(&after, nn), net_path_ends(&w, nn));
        let (p2, n2) = (path_of(&r, np), path_of(&r, nn));
        assert!(p2.iter().any(|q| q.y > MM), "corner moved up: {p2:?}");
        // coupled except for the staggered stub
        for q in p2.iter().filter(|q| q.x > MM) {
            assert!(
                near(*q, &n2) <= pitch as f64 * 1.1,
                "{q:?} far from n {n2:?}"
            );
        }
        for q in n2.iter().filter(|q| q.x > MM) {
            assert!(
                near(*q, &p2) <= pitch as f64 * 1.1,
                "{q:?} far from p {p2:?}"
            );
        }
        // end legs keep their lines (first leg horizontal on both)
        assert_eq!(p2[0].y, p2[1].y, "{p2:?}");
        assert_eq!(n2[0].y, n2[1].y, "{n2:?}");
        eprintln!("pair end-corner drag (stagger {stagger}) {ms:.2} ms");
    }
    // the corner next to one end of a longer pair, with a bus to shove
    let mut w = World::new(MM);
    let centre = [
        Pt::new(0, 0),
        Pt::new(4 * MM, 0),
        Pt::new(5 * MM, MM),
        Pt::new(15 * MM, MM),
        Pt::new(16 * MM, 0),
        Pt::new(20 * MM, 0),
    ];
    let pp = offset_path(&centre, pitch as f64 / 2.0);
    let p_ids = insert_path(&mut w, &pp, np);
    insert_path(&mut w, &offset_path(&centre, -(pitch as f64) / 2.0), nn);
    for k in 0..3 {
        let y = -mm(1.4) - k * mm(0.35);
        w.insert(track(
            Pt::new(-5 * MM, y),
            Pt::new(25 * MM, y),
            100 + k as u64,
            0,
        ));
    }
    assert_eq!(violations(&w, &cp), 0);
    let r = drag_pair_corner(
        &w,
        &cp,
        p_ids[0],
        NetId(nn),
        mm(0.5),
        pp[1],
        Pt::new(4 * MM, -mm(1.5)),
        &s,
    )
    .unwrap();
    assert!(r.applied > 0.99, "applied {}", r.applied);
    let after = applied(&w, &r);
    assert_eq!(violations(&after, &cp), 0);
    assert_eq!(net_path_ends(&after, np), net_path_ends(&w, np));
    assert_eq!(net_path_ends(&after, nn), net_path_ends(&w, nn));
    assert!(
        r.removed
            .iter()
            .any(|id| w.get(*id).is_some_and(|i| i.net.0 >= 100)),
        "bus shoved"
    );
    // deterministic
    let r2 = drag_pair_corner(
        &w,
        &cp,
        p_ids[0],
        NetId(nn),
        mm(0.5),
        pp[1],
        Pt::new(4 * MM, -mm(1.5)),
        &s,
    )
    .unwrap();
    assert_eq!(r.added, r2.added);
    // a member with an extra stub vertex at the end: corner indices differ -> refused
    let mut w4 = World::new(MM);
    let c3 = [Pt::new(0, 0), Pt::new(5 * MM, 0), Pt::new(10 * MM, 5 * MM)];
    let mut p4 = offset_path(&c3, pitch as f64 / 2.0);
    p4.insert(0, Pt::new(-MM, mm(0.6)));
    let ids4 = insert_path(&mut w4, &p4, np);
    insert_path(&mut w4, &offset_path(&c3, -(pitch as f64) / 2.0), nn);
    assert_eq!(
        drag_pair_corner(
            &w4,
            &cp,
            ids4[0],
            NetId(nn),
            mm(0.5),
            Pt::new(5 * MM, 0),
            Pt::new(5 * MM, 2 * MM),
            &s
        ),
        Err(DragError::NotMovable(ids4[0]))
    );
}

/// Pair corner drag on a pair drawn by the pair router (stubs, lead-in, two corners).
#[test]
fn drag_pair_corner_on_routed_pair() {
    use tr_route::diffpair::{PairRouter, PairStyle};
    let st = PairStyle {
        net_p: NetId(1),
        net_n: NetId(2),
        width: W,
        gap: mm(0.15),
        layer: 0,
        max_uncoupled: mm(2.0),
    };
    // a locked via in the way: the walkaround pair detours around it (several corners)
    let mut base = World::new(MM);
    base.insert(Item {
        id: 0,
        net: NetId(50),
        shape: Shape::Via {
            p: Pt::new(10 * MM, 0),
            diameter: MM,
            layers: (0, 1),
        },
        locked: true,
    });
    let cp = ConstClearance(CL);
    let mut pr = PairRouter::new(&base, &cp, st);
    pr.start(Pt::new(0, mm(0.175)), Pt::new(0, -mm(0.175)));
    pr.update(Pt::new(20 * MM, 0));
    let tx = pr.commit().expect("clean");
    let mut w = base.clone();
    for it in &tx.added {
        w.insert(it.clone());
    }
    assert_eq!(violations(&w, &cp), 0);
    let p_path = {
        let r = DragResult {
            added: tx.added.clone(),
            ..Default::default()
        };
        path_of(&r, 1)
    };
    assert!(p_path.len() >= 5, "{p_path:?}");
    let pid = w
        .iter()
        .find(|it| it.net == NetId(1))
        .map(|it| it.id)
        .unwrap();
    let mut ok = 0;
    for (k, grab) in p_path[2..p_path.len() - 2].iter().enumerate() {
        let cursor = Pt::new(grab.x + MM, grab.y - MM);
        let r = drag_pair_corner(
            &w,
            &cp,
            pid,
            NetId(2),
            mm(0.6),
            *grab,
            cursor,
            &DragSettings::default(),
        )
        .unwrap_or_else(|e| panic!("corner {k}: {e:?}"));
        assert_eq!(violations(&applied(&w, &r), &cp), 0, "corner {k}");
        if r.applied > 0.99 {
            ok += 1;
        }
    }
    eprintln!(
        "routed pair corner drags: {ok}/{} full motion, all clean",
        p_path.len() - 4
    );
    assert!(ok >= 1, "at least one corner moved fully");
    // the corners next to the member ends (pad stubs): clean result or a clean refusal
    for grab in [p_path[1], p_path[p_path.len() - 2]] {
        let cursor = Pt::new(grab.x, grab.y - MM);
        match drag_pair_corner(
            &w,
            &cp,
            pid,
            NetId(2),
            mm(0.6),
            grab,
            cursor,
            &DragSettings::default(),
        ) {
            Ok(r) => {
                assert_eq!(violations(&applied(&w, &r), &cp), 0);
                eprintln!("end corner {grab:?}: applied {:.2}", r.applied);
            }
            Err(e) => eprintln!("end corner {grab:?}: {e:?}"),
        }
    }
}

/// A diff pair's via pair below the bus: vias `vp` (net 900_001) and `vn` (net 900_002) 1 mm
/// apart, each with a stub on layer 0 (from below) and one on layer 1 (outwards: left / right).
fn bus_with_via_pair(tracks: usize) -> (BusBoardSpec, World, ItemId, ItemId, i64) {
    let s = BusBoardSpec {
        tracks,
        cross_pitch: 0,
        ..BusBoardSpec::default()
    };
    let mut w = bus_board(&s);
    let bottom = s.y_top - (tracks as i64 - 1) * s.pitch();
    let mut ids = Vec::new();
    for (k, net) in [(0i64, 900_001u64), (1, 900_002)] {
        let at = Pt::new(30 * MM + k * MM, bottom - 3 * MM);
        ids.push(w.insert(via(at, net, false)));
        w.insert(track(Pt::new(at.x, bottom - 8 * MM), at, net, 0));
        w.insert(track(at, Pt::new(at.x + (12 * k - 6) * MM, at.y), net, 1));
    }
    assert_eq!(violations(&w, &ConstClearance(s.clearance)), 0);
    (s, w, ids[0], ids[1], bottom)
}

fn via_centre(w: &World, net: u64) -> Vec<Pt> {
    w.iter()
        .filter(|i| i.net == NetId(net))
        .filter_map(|i| match i.shape {
            Shape::Via { p, .. } => Some(p),
            _ => None,
        })
        .collect()
}

/// Via-pair drag: both vias move by the cursor's vector (spacing kept), all four stubs follow,
/// the bus is shoved, nothing collides (also not the pair's own vias / stubs with each other),
/// results are deterministic; walkaround limits; a via without a partner is refused.
#[test]
fn drag_pair_via_moves_both_vias_and_shoves() {
    let (s, w, vp, vn, bottom) = bus_with_via_pair(10);
    let cp = ConstClearance(s.clearance);
    let p0 = via_centre(&w, 900_001)[0];
    let n0 = via_centre(&w, 900_002)[0];
    for depth in [0i64, 2, 5] {
        let to = Pt::new(30 * MM, bottom + depth * s.pitch());
        let r = drag_pair_via(
            &w,
            &cp,
            vp,
            NetId(900_002),
            2 * MM,
            to,
            &DragSettings::default(),
        )
        .unwrap();
        assert_eq!(r.applied, 1.0, "depth {depth}: {:?}", r.shove_fallback);
        let after = applied(&w, &r);
        assert_eq!(violations(&after, &cp), 0, "depth {depth}");
        let (p1, n1) = (via_centre(&after, 900_001), via_centre(&after, 900_002));
        assert_eq!(p1, vec![to]);
        assert_eq!(n1, vec![n0 + (to - p0)], "partner moved by the same vector");
        // both vias, four stubs and ≥ depth+1 bus chains replaced
        assert!(
            r.removed.len() >= 6 + 3 * (depth as usize + 1),
            "{}",
            r.removed.len()
        );
        for net in [900_001u64, 900_002] {
            let v = via_centre(&after, net)[0];
            for layer in [0u8, 1] {
                assert!(after.iter().any(|i| i.net == NetId(net)
                    && matches!(i.shape, Shape::Track { a, b, layer: l, .. }
                        if (a == v || b == v) && l == layer)));
            }
        }
        let r2 = drag_pair_via(
            &w,
            &cp,
            vp,
            NetId(900_002),
            2 * MM,
            to,
            &DragSettings::default(),
        )
        .unwrap();
        assert_eq!(r, r2, "deterministic");
    }
    // the partner drives the same pair drag from its side
    let to = Pt::new(31 * MM, bottom + s.pitch());
    let r = drag_pair_via(
        &w,
        &cp,
        vn,
        NetId(900_001),
        2 * MM,
        to,
        &DragSettings::default(),
    )
    .unwrap();
    let after = applied(&w, &r);
    assert_eq!(violations(&after, &cp), 0);
    assert_eq!(via_centre(&after, 900_001), vec![p0 + (to - n0)]);
    // walkaround: limited before the bus, clean
    let lim = drag_pair_via(
        &w,
        &cp,
        vp,
        NetId(900_002),
        2 * MM,
        Pt::new(30 * MM, bottom + 2 * s.pitch()),
        &DragSettings {
            mode: RouteMode::Walkaround,
            ..DragSettings::default()
        },
    )
    .unwrap();
    assert!(lim.applied > 0.3 && lim.applied < 1.0, "{}", lim.applied);
    assert_eq!(violations(&applied(&w, &lim), &cp), 0);
    // no partner within reach / wrong net
    assert_eq!(
        drag_pair_via(
            &w,
            &cp,
            vp,
            NetId(900_002),
            MM / 2,
            to,
            &DragSettings::default()
        ),
        Err(DragError::NoPartner(vp))
    );
    assert_eq!(
        drag_pair_via(&w, &cp, vp, NetId(77), 2 * MM, to, &DragSettings::default()),
        Err(DragError::NoPartner(vp))
    );
    // session: start checks the partner, commit returns one transaction
    let mut ds = DragSession::new(&w, &cp, DragSettings::default());
    assert!(ds
        .start(DragTarget::PairVia {
            id: vp,
            partner: NetId(77),
            max_dist: 2 * MM,
        })
        .is_err());
    ds.start(DragTarget::PairVia {
        id: vp,
        partner: NetId(900_002),
        max_dist: 2 * MM,
    })
    .unwrap();
    ds.update(Pt::new(30 * MM, bottom)).unwrap();
    let tx = ds.commit().unwrap();
    assert!(tx.removed.contains(&vp) && tx.removed.contains(&vn));
}

/// The vias / stubs of a dragged via pair keep clearance to each other: dragging the pair
/// so far sideways that the partner's layer-1 stub would sweep over the dragged via's stub is
/// limited (no shove between the members), the result is clean.
#[test]
fn drag_pair_via_members_never_collide() {
    let mut w = World::new(MM);
    let cp = ConstClearance(CL);
    let vp = w.insert(via(Pt::new(mm(10.0), mm(10.0)), 1, false));
    let vn = w.insert(via(Pt::new(mm(11.0), mm(10.0)), 2, false));
    // stubs on layer 0 of both vias run to fixed ends on opposite sides
    w.insert(track(
        Pt::new(mm(10.0), mm(20.0)),
        Pt::new(mm(10.0), mm(10.0)),
        1,
        0,
    ));
    w.insert(track(
        Pt::new(mm(11.0), mm(0.0)),
        Pt::new(mm(11.0), mm(10.0)),
        2,
        0,
    ));
    let mut moved = 0;
    for k in 0..40i64 {
        let to = Pt::new(
            mm(10.0) + (k - 20) * mm(0.5),
            mm(10.0) + (k % 7 - 3) * mm(1.0),
        );
        let r = drag_pair_via(&w, &cp, vp, NetId(2), 2 * MM, to, &DragSettings::default()).unwrap();
        let after = applied(&w, &r);
        assert_eq!(violations(&after, &cp), 0, "k {k}: {:?}", r.applied);
        if r.applied > 0.0 {
            moved += 1;
            let (p, n) = (via_centre(&after, 1)[0], via_centre(&after, 2)[0]);
            assert_eq!(n - p, Pt::new(mm(1.0), 0), "spacing kept");
        }
    }
    assert!(moved >= 30, "moved {moved}");
    let _ = vn;
}

/// Budget: via-pair drag (two vias, four stubs) with shove on the 50-track bus < 16 ms p95.
#[test]
fn timing_perf_drag_pair_via_shove_p95() {
    let (s, w, vp, _, bottom) = bus_with_via_pair(50);
    let cp = ConstClearance(s.clearance);
    let mut times = Vec::new();
    let (mut full, mut max_removed) = (0, 0);
    for k in 0..100i64 {
        let depth = (k % 40 - 20).abs();
        let to = Pt::new(30 * MM + (k % 5) * MM / 10, bottom + depth * s.pitch());
        let t0 = Instant::now();
        let r = drag_pair_via(
            &w,
            &cp,
            vp,
            NetId(900_002),
            2 * MM,
            to,
            &DragSettings::default(),
        )
        .unwrap();
        times.push(t0.elapsed().as_secs_f64() * 1e3);
        if r.applied == 1.0 {
            full += 1;
        }
        max_removed = max_removed.max(r.removed.len());
        if k < 5 {
            assert_eq!(violations(&applied(&w, &r), &cp), 0);
        }
    }
    times.sort_by(f64::total_cmp);
    let p95 = times[times.len() * 95 / 100];
    eprintln!(
        "pair via drag: full {full}/100, max removed {max_removed}, p50 {:.3} ms p95 {p95:.3} ms max {:.3} ms",
        times[times.len() / 2],
        times[times.len() - 1]
    );
    assert!(full >= 90, "full {full}");
    if !cfg!(debug_assertions) {
        assert!(
            p95 < perf::slacked(16.0),
            "pair via drag p95 {p95:.3} ms over budget"
        );
    }
}

/// A coupled pair arriving at its via pair (fan-out at the end), the via pair dragged across
/// the arrival direction: the last coupled stretch is re-routed as a pair – new legs of the
/// two members run parallel at the original pitch (not at the via spacing), the drag gets the
/// full motion, the result is clean and deterministic, the vias keep their spacing.
#[test]
fn drag_pair_via_reroutes_the_coupled_stretch_at_the_pitch() {
    let cp = ConstClearance(CL);
    let pitch = mm(0.4);
    let mut w = World::new(MM);
    let pt = |x: f64, y: f64| Pt::new(mm(x), mm(y));
    let vp = w.insert(via(pt(10.0, 10.0), 1, false));
    w.insert(via(pt(11.0, 10.0), 2, false));
    for (net, x, vx, out) in [(1u64, 10.3, 10.0, 4.0), (2, 10.7, 11.0, 17.0)] {
        let path = [
            pt(x, 0.0),
            pt(x, 8.0),
            pt(vx, 8.0 + (x - vx).abs()),
            pt(vx, 10.0),
        ];
        for s in path.windows(2) {
            w.insert(track(s[0], s[1], net, 0));
        }
        w.insert(track(pt(vx, 10.0), pt(out, 10.0), net, 1));
    }
    assert_eq!(violations(&w, &cp), 0);
    let legs = |r: &DragResult, net: u64| -> Vec<(Pt, Pt)> {
        r.added
            .iter()
            .filter(|i| i.net == NetId(net))
            .filter_map(|i| match i.shape {
                Shape::Track { a, b, layer: 0, .. } => Some((a, b)),
                _ => None,
            })
            .collect()
    };
    let nm = tr_model::units::UNITS_PER_NM;
    for (dx, dy) in [(3.0, 1.0), (-2.0, 1.5), (2.0, 3.0), (-3.0, 0.5)] {
        let to = pt(10.0 + dx, 10.0 + dy);
        let r = drag_pair_via(&w, &cp, vp, NetId(2), 2 * MM, to, &DragSettings::default()).unwrap();
        assert_eq!(r.applied, 1.0, "({dx}, {dy}): {:?}", r.shove_fallback);
        let after = applied(&w, &r);
        assert_eq!(violations(&after, &cp), 0, "({dx}, {dy})");
        assert_eq!(
            via_centre(&after, 2)[0] - via_centre(&after, 1)[0],
            Pt::new(mm(1.0), 0)
        );
        // a new, non-vertical leg of each member, parallel and exactly one pitch apart
        let coupled = legs(&r, 1).iter().any(|&(a, b)| {
            a.x != b.x
                && legs(&r, 2).iter().any(|&(c, d)| {
                    let cross = (b.x - a.x) as f64 * (d.y - c.y) as f64
                        - (b.y - a.y) as f64 * (d.x - c.x) as f64;
                    let par = cross.abs() <= 1e-6 * a.dist(b) * c.dist(d);
                    let gap = tr_route::geom::dist_seg_seg(a, b, c, d);
                    par && (gap - pitch as f64).abs() <= 3.0 * nm as f64
                })
        });
        assert!(
            coupled,
            "({dx}, {dy}): {:?} / {:?}",
            legs(&r, 1),
            legs(&r, 2)
        );
        let r2 =
            drag_pair_via(&w, &cp, vp, NetId(2), 2 * MM, to, &DragSettings::default()).unwrap();
        assert_eq!(r, r2, "deterministic");
    }
}

/// Via pair dragged back against the arrival direction of its coupled legs: the pair pass pulls
/// the centreline vertex back along the incoming legs (shorter coupled stretch), so the drag
/// reaches full motion with the members coupled at the pitch (DESIGN §3.15).
#[test]
fn drag_pair_via_back_against_the_arrival_pulls_the_turn_back() {
    let cp = ConstClearance(CL);
    let mut w = World::new(MM);
    let pt = |x: f64, y: f64| Pt::new(mm(x), mm(y));
    let vp = w.insert(via(pt(10.0, 10.0), 1, false));
    w.insert(via(pt(11.0, 10.0), 2, false));
    for (net, x, vx, out) in [(1u64, 10.3, 10.0, 4.0), (2, 10.7, 11.0, 17.0)] {
        let path = [
            pt(x, 0.0),
            pt(x, 8.0),
            pt(vx, 8.0 + (x - vx).abs()),
            pt(vx, 10.0),
        ];
        for s in path.windows(2) {
            w.insert(track(s[0], s[1], net, 0));
        }
        w.insert(track(pt(vx, 10.0), pt(out, 10.0), net, 1));
    }
    assert_eq!(violations(&w, &cp), 0);
    for (dx, dy) in [
        (3.0, -2.0),
        (-3.0, -2.0),
        (4.0, -3.0),
        (2.5, -4.0),
        (-4.0, -4.0),
    ] {
        let to = pt(10.0 + dx, 10.0 + dy);
        let r = drag_pair_via(&w, &cp, vp, NetId(2), 2 * MM, to, &DragSettings::default()).unwrap();
        let legs = |net: u64| -> Vec<(Pt, Pt)> {
            r.added
                .iter()
                .filter(|i| i.net == NetId(net))
                .filter_map(|i| match i.shape {
                    Shape::Track { a, b, layer: 0, .. } => Some((a, b)),
                    _ => None,
                })
                .collect()
        };
        let nm = tr_model::units::UNITS_PER_NM;
        let pitch = mm(0.4);
        let coupled = legs(1).iter().any(|&(a, b)| {
            a.x != b.x
                && legs(2).iter().any(|&(c, d)| {
                    let cross = (b.x - a.x) as f64 * (d.y - c.y) as f64
                        - (b.y - a.y) as f64 * (d.x - c.x) as f64;
                    let par = cross.abs() <= 1e-6 * a.dist(b) * c.dist(d);
                    let gap = tr_route::geom::dist_seg_seg(a, b, c, d);
                    par && (gap - pitch as f64).abs() <= 3.0 * nm as f64
                })
        });
        // the run-14 code reached these with the per-member pass only (members uncoupled)
        assert_eq!(r.applied, 1.0, "({dx}, {dy}): {:?}", r.shove_fallback);
        assert!(coupled, "({dx}, {dy}): {:?} / {:?}", legs(1), legs(2));
        let after = applied(&w, &r);
        assert_eq!(violations(&after, &cp), 0, "({dx}, {dy})");
        assert_eq!(
            via_centre(&after, 2)[0] - via_centre(&after, 1)[0],
            Pt::new(mm(1.0), 0)
        );
        let r2 =
            drag_pair_via(&w, &cp, vp, NetId(2), 2 * MM, to, &DragSettings::default()).unwrap();
        assert_eq!(r, r2, "deterministic");
    }
}

/// Via pair dragged sideways and ahead of its coupled legs: the pair pass turns the coupled
/// centreline before the vias and enters the via pair straight, at right angles to the via
/// axis (approach leg, DESIGN §3.16) – full motion, coupled at the pitch on the approach.
#[test]
fn drag_pair_via_sideways_enters_the_vias_straight() {
    let cp = ConstClearance(CL);
    let mut w = World::new(MM);
    let pt = |x: f64, y: f64| Pt::new(mm(x), mm(y));
    let vp = w.insert(via(pt(10.0, 10.0), 1, false));
    w.insert(via(pt(11.0, 10.0), 2, false));
    for (net, x, vx, out) in [(1u64, 10.3, 10.0, 4.0), (2, 10.7, 11.0, 17.0)] {
        let path = [
            pt(x, 0.0),
            pt(x, 8.0),
            pt(vx, 8.0 + (x - vx).abs()),
            pt(vx, 10.0),
        ];
        for s in path.windows(2) {
            w.insert(track(s[0], s[1], net, 0));
        }
        w.insert(track(pt(vx, 10.0), pt(out, 10.0), net, 1));
    }
    assert_eq!(violations(&w, &cp), 0);
    let mut report = Vec::new();
    for (dx, dy) in [
        (3.0, 2.0),
        (-3.0, 2.0),
        (4.0, 1.0),
        (-5.0, 3.0),
        (2.0, 4.0),
        (6.0, 2.5),
    ] {
        let to = pt(10.0 + dx, 10.0 + dy);
        let r = drag_pair_via(&w, &cp, vp, NetId(2), 2 * MM, to, &DragSettings::default()).unwrap();
        let legs = |net: u64| -> Vec<(Pt, Pt)> {
            r.added
                .iter()
                .filter(|i| i.net == NetId(net))
                .filter_map(|i| match i.shape {
                    Shape::Track { a, b, layer: 0, .. } => Some((a, b)),
                    _ => None,
                })
                .collect()
        };
        let nm = tr_model::units::UNITS_PER_NM;
        let pitch = mm(0.4);
        let vy = to.y;
        // coupled vertical legs at the pitch that end close in front of the moved vias
        let approach = legs(1).iter().any(|&(a, b)| {
            a.x == b.x
                && a.y.max(b.y) <= vy
                && (vy - a.y.max(b.y)) <= mm(1.0)
                && legs(2).iter().any(|&(c, d)| {
                    c.x == d.x
                        && ((c.x - a.x).abs() - pitch).abs() <= 3 * nm
                        && c.y.max(d.y) == a.y.max(b.y)
                })
        });
        report.push((dx, dy, r.applied, approach));
        assert_eq!(r.applied, 1.0, "({dx}, {dy}): {:?}", r.shove_fallback);
        assert!(approach, "({dx}, {dy}): {:?} / {:?}", legs(1), legs(2));
        let after = applied(&w, &r);
        assert_eq!(violations(&after, &cp), 0, "({dx}, {dy})");
        assert_eq!(
            via_centre(&after, 2)[0] - via_centre(&after, 1)[0],
            Pt::new(mm(1.0), 0)
        );
        let r2 =
            drag_pair_via(&w, &cp, vp, NetId(2), 2 * MM, to, &DragSettings::default()).unwrap();
        assert_eq!(r, r2, "deterministic");
    }
}

/// A coupled pair changes layer at a via pair and continues coupled in the same direction; the
/// via pair is dragged forward *into its own outgoing pair* (along the layer-1 members): the
/// layer-1 members are cut back along themselves (no fold, no hook), the layer-0 members are
/// extended, the drag gets the full motion, the result is clean and deterministic and the
/// layer-1 copper gets shorter by about the motion (DESIGN §3.22).
#[test]
fn drag_pair_via_into_its_own_outgoing_pair_cuts_it_back() {
    let cp = ConstClearance(CL);
    let mut w = World::new(MM);
    let pt = |x: f64, y: f64| Pt::new(mm(x), mm(y));
    let vp = w.insert(via(pt(10.0, 10.0), 1, false));
    w.insert(via(pt(11.0, 10.0), 2, false));
    for (net, x, vx) in [(1u64, 10.3f64, 10.0f64), (2, 10.7, 11.0)] {
        let d = (x - vx).abs();
        let inc = [pt(x, 0.0), pt(x, 8.0), pt(vx, 8.0 + d), pt(vx, 10.0)];
        let out = [pt(vx, 10.0), pt(vx, 12.0 - d), pt(x, 12.0), pt(x, 20.0)];
        for s in inc.windows(2) {
            w.insert(track(s[0], s[1], net, 0));
        }
        for s in out.windows(2) {
            w.insert(track(s[0], s[1], net, 1));
        }
    }
    assert_eq!(violations(&w, &cp), 0);
    let len_on = |w: &World, layer: u8| -> f64 {
        w.iter()
            .filter_map(|i| match i.shape {
                Shape::Track { a, b, layer: l, .. } if l == layer => Some(a.dist(b)),
                _ => None,
            })
            .sum()
    };
    let l1 = len_on(&w, 1);
    for (dx, dy) in [(0.0, 1.0), (0.0, 2.5), (0.0, 4.5), (0.2, 3.0), (-0.1, 6.0)] {
        let to = pt(10.0 + dx, 10.0 + dy);
        let r = drag_pair_via(&w, &cp, vp, NetId(2), 2 * MM, to, &DragSettings::default()).unwrap();
        assert_eq!(r.applied, 1.0, "({dx}, {dy}): {:?}", r.shove_fallback);
        let after = applied(&w, &r);
        assert_eq!(violations(&after, &cp), 0, "({dx}, {dy})");
        assert_eq!(
            via_centre(&after, 2)[0] - via_centre(&after, 1)[0],
            Pt::new(mm(1.0), 0)
        );
        let short = l1 - len_on(&after, 1);
        assert!(
            short > 2.0 * (mm(dy) as f64) * 0.8,
            "({dx}, {dy}): layer 1 shorter by {:.2} mm only",
            short / MM as f64
        );
        // every layer-1 member keeps its far end and ends at its via
        for (net, x) in [(1u64, 10.3), (2, 10.7)] {
            let ends = net_path_ends(&after, net);
            assert!(
                ends.contains(&pt(x, 20.0)),
                "({dx}, {dy}) net {net}: {ends:?}"
            );
        }
        let r2 =
            drag_pair_via(&w, &cp, vp, NetId(2), 2 * MM, to, &DragSettings::default()).unwrap();
        assert_eq!(r, r2, "deterministic");
    }
}

/// Run 81: a repeated cursor (same settings) returns the last result without recomputing; any
/// other cursor or setting recomputes, and every answer equals a fresh session's.
#[test]
fn timing_drag_session_repeats_the_last_result_for_a_resting_cursor() {
    use tr_route::drag::{DragSession, DragTarget};
    use tr_route::gen::{dense_two_layer, DenseBoardSpec, Rng};
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(MM / 8);
    let tracks: Vec<(ItemId, Pt, Pt)> = w
        .iter()
        .filter_map(|it| match it.shape {
            Shape::Track { a, b, .. } if !it.locked && a.dist(b) > MM as f64 => Some((it.id, a, b)),
            _ => None,
        })
        .collect();
    let mut rng = Rng::new(8181);
    let fresh = |id: ItemId, s: DragSettings, c: Pt| {
        let mut ds = DragSession::new(&w, &cp, s);
        ds.start(DragTarget::Segment(id)).unwrap();
        ds.update(c).ok().cloned()
    };
    let (mut repeats, mut fast) = (0, 0);
    for _ in 0..30 {
        let (id, a, b) = tracks[rng.range(0, tracks.len() as i64) as usize];
        let mid = Pt::new((a.x + b.x) / 2, (a.y + b.y) / 2);
        let s = DragSettings::default();
        let mut ds = DragSession::new(&w, &cp, s);
        ds.start(DragTarget::Segment(id)).unwrap();
        let c1 = Pt::new(
            mid.x + rng.range(-2 * MM, 2 * MM),
            mid.y + rng.range(-2 * MM, 2 * MM),
        );
        let c2 = Pt::new(
            mid.x + rng.range(-2 * MM, 2 * MM),
            mid.y + rng.range(-2 * MM, 2 * MM),
        );
        let t0 = std::time::Instant::now();
        let Ok(r1) = ds.update(c1).cloned() else {
            continue;
        };
        let cold = t0.elapsed();
        let t0 = std::time::Instant::now();
        let again = ds.update(c1).unwrap().clone();
        let warm = t0.elapsed();
        assert_eq!(again, r1);
        repeats += 1;
        fast += (warm <= cold) as usize;
        assert_eq!(Some(r1.clone()), fresh(id, s, c1));
        // another cursor, then back: recomputed, equal to fresh sessions
        assert_eq!(ds.update(c2).ok().cloned(), fresh(id, s, c2));
        assert_eq!(ds.update(c1).unwrap(), &r1);
        // another setting at the same cursor: recomputed
        ds.settings.mode = RouteMode::Walkaround;
        let s2 = ds.settings;
        assert_eq!(ds.update(c1).ok().cloned(), fresh(id, s2, c1));
        // after commit / cancel: no session
        let _ = ds.commit();
        assert!(ds.update(c1).is_err());
    }
    assert!(repeats > 20, "{repeats}");
    assert!(
        fast * 10 >= repeats * 9,
        "{fast} / {repeats} repeats were faster"
    );
}

/// Run 83: the fallback shove attempts of one drag update stop once the shove work spent in
/// it reaches `DragSettings::shove_work_cap` (the attempt at the sweep's reachable fraction is
/// always made); a `DragSession` refines a capped preview on the following updates at the same
/// cursor and settles on exactly the uncapped result. Deep via-pair drags into the 50-track
/// bus: capped work between the cap-0 and the uncapped work, the cap bites on some cursors,
/// every frame's work bounded, every preview clean, commit == the uncapped result.
#[test]
fn timing_drag_shove_work_cap_refines_to_the_uncapped_result() {
    let (s, w, vp, _, bottom) = bus_with_via_pair(50);
    let cp = ConstClearance(s.clearance);
    let target = DragTarget::PairVia {
        id: vp,
        partner: NetId(900_002),
        max_dist: 2 * MM,
    };
    let work_of = |f: &mut dyn FnMut()| {
        let w0 = tr_route::shove::shove_work();
        f();
        tr_route::shove::shove_work() - w0
    };
    let (mut bites, mut max_frames, mut worst_frame, mut worst_free) = (0, 0, 0u64, 0u64);
    let (mut worst_ms, mut free_ms): (f64, f64) = (0.0, 0.0);
    for k in 0..60i64 {
        let to = Pt::new(
            26 * MM + (k % 9) * MM,
            bottom + (k % 30) * s.pitch() * 2 - 6 * MM,
        );
        let mut work = Vec::new();
        let mut res = Vec::new();
        for cap in [0, tr_route::drag::SHOVE_WORK_CAP, u64::MAX] {
            let st = DragSettings {
                shove_work_cap: cap,
                ..DragSettings::default()
            };
            let mut r = None;
            let c = common::FrameClock::start();
            work.push(work_of(&mut || {
                r = Some(drag_pair_via(&w, &cp, vp, NetId(900_002), 2 * MM, to, &st).unwrap());
            }));
            if cap == u64::MAX {
                free_ms = free_ms.max(c.gate_ms());
            }
            let r = r.unwrap();
            assert_eq!(violations(&applied(&w, &r), &cp), 0, "k {k} cap {cap}");
            res.push(r);
        }
        assert!(work[0] <= work[1] && work[1] <= work[2], "k {k}: {work:?}");
        worst_free = worst_free.max(work[2]);
        // the session: capped frames refine to the uncapped result (frame work uncapped:
        // run 84's frame cap is checked by `timing_drag_frame_work_cap_bounds_every_frame`)
        let run83 = DragSettings {
            frame_work_cap: u64::MAX,
            ..DragSettings::default()
        };
        let mut ds = DragSession::new(&w, &cp, run83);
        ds.start(target).unwrap();
        let mut frames = 0;
        let r = loop {
            frames += 1;
            let mut r = None;
            let c = common::FrameClock::start();
            let fw = work_of(&mut || r = Some(ds.update(to).unwrap().clone()));
            worst_ms = worst_ms.max(c.gate_ms());
            worst_frame = worst_frame.max(fw);
            let r = r.unwrap();
            assert_eq!(violations(&applied(&w, &r), &cp), 0, "k {k} frame {frames}");
            if frames == 1 {
                assert_eq!(r, res[1], "k {k}: first frame == the capped result");
            }
            if ds.is_settled() {
                break r;
            }
            assert!(frames < 20, "k {k}: never settles");
        };
        assert_eq!(r.applied, res[2].applied, "k {k}");
        assert_eq!(r.added, res[2].added, "k {k}");
        assert_eq!(r.removed, res[2].removed, "k {k}");
        assert_eq!(ds.update(to).unwrap(), &r, "settled: repeated");
        if work[1] < work[2] {
            bites += 1;
            assert!(frames > 1, "k {k}: a capped result is not settled");
        } else {
            assert_eq!(frames, 1, "k {k}");
        }
        max_frames = max_frames.max(frames);
        // commit refines a capped preview first
        let mut ds = DragSession::new(&w, &cp, run83);
        ds.start(target).unwrap();
        ds.update(to).unwrap();
        let tx = ds.commit().expect("moved");
        assert_eq!(tx.removed, res[2].removed, "k {k}: commit");
    }
    eprintln!(
        "cap bites on {bites}/60 cursors, at most {max_frames} frames to settle, frame work \
         max {worst_frame} (uncapped update max {worst_free})"
    );
    eprintln!(
        "session frame max {worst_ms:.2} ms, uncapped update max {free_ms:.2} ms (thread CPU)"
    );
    assert!(bites >= 10, "the cap bites on {bites} cursors");
    if !cfg!(debug_assertions) {
        assert!(worst_ms < perf::slacked(16.0), "frame {worst_ms:.2} ms");
    }
    assert!(
        worst_frame * 2 < worst_free,
        "frame work {worst_frame} vs {worst_free}"
    );
}

/// Run 84: a `DragSession` update stops at `DragSettings::frame_work_cap` (shove work plus the
/// drag's own variant builds, member checks and sweep collision checks) before its next
/// uncarried check and keeps showing the last preview; the next updates at the same cursor
/// continue from the carried checks and settle on exactly the stateless (never cut) result.
/// Deep via-pair drags into the 50-track bus, the cursor jumping between far targets and
/// resting: every preview clean, the frame cap bites, frames bounded well below the
/// run-83 session's frames, settled result and commit == stateless.
#[test]
fn timing_drag_frame_work_cap_bounds_every_frame() {
    let (s, w, vp, _, bottom) = bus_with_via_pair(50);
    let cp = ConstClearance(s.clearance);
    let target = DragTarget::PairVia {
        id: vp,
        partner: NetId(900_002),
        max_dist: 2 * MM,
    };
    let run83 = DragSettings {
        frame_work_cap: u64::MAX,
        ..DragSettings::default()
    };
    let (mut aborted, mut max_frames) = (0, 0);
    let (mut worst, mut worst83): (f64, f64) = (0.0, 0.0);
    let (mut work, mut work83) = (0u64, 0u64);
    for (settings, worst_ms, worst_work) in [
        (DragSettings::default(), &mut worst, &mut work),
        (run83, &mut worst83, &mut work83),
    ] {
        let mut ds = DragSession::new(&w, &cp, settings);
        ds.start(target).unwrap();
        let mut prev: Option<tr_route::drag::DragResult> = None;
        for k in 0..40i64 {
            let to = Pt::new(
                26 * MM + (k * 5 % 9) * MM,
                bottom + (k * 7 % 30) * s.pitch() * 2 - 6 * MM,
            );
            let mut frames = 0;
            let r = loop {
                frames += 1;
                let c = common::FrameClock::start();
                let w0 = tr_route::drag::drag_work();
                let r = ds.update(to).unwrap().clone();
                *worst_work = (*worst_work).max(tr_route::drag::drag_work() - w0);
                *worst_ms = worst_ms.max(c.gate_ms());
                assert_eq!(violations(&applied(&w, &r), &cp), 0, "k {k} frame {frames}");
                if settings.frame_work_cap != u64::MAX
                    && frames == 1
                    && !ds.is_settled()
                    && prev.as_ref() == Some(&r)
                {
                    aborted += 1; // the last preview stayed
                }
                if ds.is_settled() {
                    break r;
                }
                assert!(frames < 40, "k {k}: never settles");
            };
            max_frames = max_frames.max(frames);
            // the session settles on the stateless result without the shove work cap
            let st = DragSettings {
                shove_work_cap: u64::MAX,
                ..settings
            };
            let free = drag_pair_via(&w, &cp, vp, NetId(900_002), 2 * MM, to, &st).unwrap();
            assert_eq!(r.applied, free.applied, "k {k}");
            assert_eq!(r.added, free.added, "k {k}");
            assert_eq!(r.removed, free.removed, "k {k}");
            prev = Some(r);
        }
        let tx = ds.commit();
        assert!(tx.is_some());
    }
    eprintln!(
        "frame cap: {aborted}/40 jumps kept the last preview, at most {max_frames} frames to \
         settle; session frame max {worst:.2} ms, work {work} (run-83 session {worst83:.2} ms, \
         work {work83}; thread CPU)"
    );
    assert!(aborted >= 5, "the frame cap bites on {aborted} jumps");
    // the work is a count: deterministic gates (the frame times are noisy on 2 cores)
    assert!(
        work < tr_route::drag::FRAME_WORK_CAP * 3 / 2,
        "frame work {work} vs cap {}",
        tr_route::drag::FRAME_WORK_CAP
    );
    assert!(
        work * 3 < work83 * 2,
        "frame work {work} vs run 83 {work83}"
    );
    if !cfg!(debug_assertions) {
        assert!(worst < perf::slacked(16.0), "frame {worst:.2} ms");
    }
}

/// Run 84: `pick_target` – what the editor drags when copper is grabbed at a point: a via (with
/// its pair via when the pair context names a partner in reach), a corner within one track
/// width of a chain corner, else the segment (pair segment with a partner in reach); nothing on
/// empty board, locked copper or another layer. Every picked target starts a session whose
/// update is clean.
#[test]
fn pick_target_classifies_grabbed_copper() {
    use tr_route::drag::{pick_target, PickPair};
    let (s, mut w, vp, _, bottom) = bus_with_via_pair(10);
    let cp = ConstClearance(s.clearance);
    // an L-shaped chain away from the bus, and a locked track
    let (c0, c1, c2) = (
        Pt::new(-20 * MM, -20 * MM),
        Pt::new(-10 * MM, -20 * MM),
        Pt::new(-10 * MM, -10 * MM),
    );
    let l0 = w.insert(track(c0, c1, 77, 0));
    w.insert(track(c1, c2, 77, 0));
    let mut lk = track(
        Pt::new(-20 * MM, -5 * MM),
        Pt::new(-10 * MM, -5 * MM),
        78,
        0,
    );
    lk.locked = true;
    w.insert(lk);
    let pair = |n: NetId| match n.0 {
        900_001 => Some(PickPair {
            partner: NetId(900_002),
            max_pitch: 2 * MM,
            max_via_dist: 2 * MM,
        }),
        900_002 => Some(PickPair {
            partner: NetId(900_001),
            max_pitch: 2 * MM,
            max_via_dist: 2 * MM,
        }),
        _ => None,
    };
    let none = |_: NetId| None;
    let p0 = via_centre(&w, 900_001)[0];
    let stub = Pt::new(30 * MM, bottom - 5 * MM - MM / 2);
    let stub_id = w
        .iter()
        .find(|it| it.net == NetId(900_001) && matches!(it.shape, Shape::Track { layer: 0, .. }))
        .unwrap()
        .id;
    type PairOf<'a> = &'a dyn Fn(NetId) -> Option<PickPair>;
    let cases: Vec<(Pt, u8, PairOf, Option<DragTarget>)> = vec![
        (
            p0,
            0,
            &pair,
            Some(DragTarget::PairVia {
                id: vp,
                partner: NetId(900_002),
                max_dist: 2 * MM,
            }),
        ),
        (p0 + Pt::new(W / 4, 0), 1, &none, Some(DragTarget::Via(vp))),
        (
            stub,
            0,
            &pair,
            Some(DragTarget::PairSegment {
                id: stub_id,
                partner: NetId(900_002),
                max_pitch: 2 * MM,
            }),
        ),
        (stub, 0, &none, Some(DragTarget::Segment(stub_id))),
        (stub, 1, &none, None),
        (
            Pt::new(-15 * MM, -20 * MM),
            0,
            &none,
            Some(DragTarget::Segment(l0)),
        ),
        (
            Pt::new(-10 * MM - W / 2, -20 * MM + W / 3),
            0,
            &none,
            Some(DragTarget::Corner { id: l0, grab: c1 }),
        ),
        (Pt::new(-15 * MM, -5 * MM), 0, &none, None),
        (Pt::new(-30 * MM, -30 * MM), 0, &none, None),
    ];
    for (k, (p, layer, pf, want)) in cases.into_iter().enumerate() {
        let got = pick_target(&w, p, layer, pf);
        let got = match got {
            // the corner pick names the corner's own track or its neighbour: same chain
            Some(DragTarget::Corner { grab, .. }) if grab == c1 => {
                Some(DragTarget::Corner { id: l0, grab })
            }
            g => g,
        };
        assert_eq!(got, want, "case {k}");
        if let Some(t) = got {
            let mut ds = DragSession::new(&w, &cp, DragSettings::default());
            ds.start(t).unwrap_or_else(|e| panic!("case {k}: {e:?}"));
            let r = ds.update(p + Pt::new(MM / 2, MM / 3)).unwrap().clone();
            assert_eq!(violations(&applied(&w, &r), &cp), 0, "case {k}");
        }
    }
}

/// Run 84: random grabs on the dense board – the pick is deterministic, every picked target
/// starts a session, its update is clean; segments and vias are picked.
#[test]
fn random_picks_on_the_dense_board_start_clean_drags() {
    use tr_route::drag::pick_target;
    use tr_route::gen::{dense_two_layer, DenseBoardSpec, Rng};
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(CL);
    let mut rng = Rng::new(84);
    let (mut seg, mut cor, mut vias, mut nothing) = (0, 0, 0, 0);
    for k in 0..1500 {
        let p = Pt::new(rng.range(0, 40 * MM), rng.range(0, 40 * MM));
        let layer = rng.range(0, 2) as u8;
        let t = pick_target(&w, p, layer, &|_| None);
        assert_eq!(t, pick_target(&w, p, layer, &|_| None), "k {k}");
        let Some(t) = t else {
            nothing += 1;
            continue;
        };
        match t {
            DragTarget::Segment(_) => seg += 1,
            DragTarget::Corner { .. } => cor += 1,
            DragTarget::Via(_) => vias += 1,
            _ => unreachable!("no pair context"),
        }
        let mut ds = DragSession::new(&w, &cp, DragSettings::default());
        ds.start(t).unwrap_or_else(|e| panic!("k {k}: {e:?}"));
        let to = p + Pt::new(rng.range(-MM, MM), rng.range(-MM, MM));
        let r = ds.update(to).unwrap().clone();
        assert_eq!(violations(&applied(&w, &r), &cp), 0, "k {k}");
    }
    // (the dense board's chains are straight: corners are covered by the test above)
    eprintln!("picks: {seg} segments, {cor} corners, {vias} vias, {nothing} empty");
    assert!(
        seg > 50 && vias > 10 && nothing > 50,
        "{seg} / {cor} / {vias} / {nothing}"
    );
}

/// Run 84: an editor that builds a `DragSession` per frame carries a `DragCache`; the per-frame
/// sessions give exactly the previews (and settledness) of one long-lived session – also
/// across frame-capped far jumps of a via pair – and the same commit. A cache taken for
/// another target or another world content is ignored.
#[test]
fn drag_cache_carries_previews_across_per_frame_sessions() {
    use tr_route::drag::DragCache;
    let (s, w, vp, vn, bottom) = bus_with_via_pair(50);
    let cp = ConstClearance(s.clearance);
    let target = DragTarget::PairVia {
        id: vp,
        partner: NetId(900_002),
        max_dist: 2 * MM,
    };
    let mut long = DragSession::new(&w, &cp, DragSettings::default());
    long.start(target).unwrap();
    let mut cache = DragCache::default();
    let (mut unsettled, mut frames) = (0, 0);
    for k in 0..24i64 {
        let to = Pt::new(
            26 * MM + (k * 5 % 9) * MM,
            bottom + (k * 7 % 30) * s.pitch() * 2 - 6 * MM,
        );
        // the cursor rests a few frames, sometimes too few to settle
        for _ in 0..(1 + k % 4) {
            frames += 1;
            let a = long.update(to).unwrap().clone();
            let mut fr = DragSession::new(&w, &cp, DragSettings::default())
                .with_cache(std::mem::take(&mut cache), 7);
            fr.start(target).unwrap();
            let b = fr.update(to).unwrap().clone();
            assert_eq!(a, b, "k {k}: per-frame preview");
            assert_eq!(long.is_settled(), fr.is_settled(), "k {k}");
            unsettled += !fr.is_settled() as usize;
            cache = fr.take_cache();
        }
    }
    assert!(unsettled >= 5, "{unsettled} / {frames} unsettled frames");
    // commit through a per-frame session == the long-lived commit
    let mut fr = DragSession::new(&w, &cp, DragSettings::default()).with_cache(cache.clone(), 7);
    fr.start(target).unwrap();
    assert_eq!(fr.commit(), long.commit());
    // a cache of another target / another tag / another world is not adopted
    let other = DragTarget::PairVia {
        id: vn,
        partner: NetId(900_001),
        max_dist: 2 * MM,
    };
    let mut w2 = w.clone();
    w2.insert(track(
        Pt::new(-9 * MM, -9 * MM),
        Pt::new(-8 * MM, -9 * MM),
        5,
        0,
    ));
    for (world, t, tag) in [(&w, other, 7), (&w, target, 8), (&w2, target, 7)] {
        let mut fr =
            DragSession::new(world, &cp, DragSettings::default()).with_cache(cache.clone(), tag);
        fr.start(t).unwrap();
        assert!(fr.take_cache().is_empty(), "foreign cache adopted");
    }
    eprintln!("drag cache: {unsettled} / {frames} per-frame previews unsettled, all identical");
}

/// Run 86: the incremental via push's steps (`push_incremental`) are charged to the frame cap
/// and carried like the fallback attempts: a segment drag pushes a row of free vias into a
/// 30-track bus, the cursor stepping up and sideways. Every preview clean; the frame cap bites
/// inside the push (an update keeps the last preview); the refining updates settle on exactly
/// the stateless result; the session's worst frame work stays below the uncapped one and
/// within 1.5 × the cap.
#[test]
fn drag_via_push_steps_obey_the_frame_cap() {
    let mut w = World::new(MM);
    let ids = insert_path(
        &mut w,
        &[
            Pt::new(0, 0),
            Pt::new(5 * MM, 0),
            Pt::new(25 * MM, 0),
            Pt::new(30 * MM, 0),
        ],
        1,
    );
    for t in 0..30 {
        let y = 3 * MM + t * mm(0.45);
        insert_path(
            &mut w,
            &[Pt::new(-10 * MM, y), Pt::new(40 * MM, y)],
            500 + t as u64,
        );
    }
    for col in 0..18 {
        w.insert(via(
            Pt::new(6 * MM + col * mm(1.0), 2 * MM),
            101 + col as u64,
            false,
        ));
    }
    let cp = ConstClearance(CL);
    let (mut worst, mut worst_free, mut kept) = (0u64, 0u64, 0);
    for cap in [tr_route::drag::FRAME_WORK_CAP, u64::MAX] {
        let s = DragSettings {
            frame_work_cap: cap,
            ..DragSettings::default()
        };
        let mut ds = DragSession::new(&w, &cp, s);
        ds.start(DragTarget::Segment(ids[1])).unwrap();
        let mut prev: Option<DragResult> = None;
        for k in 0..10i64 {
            let to = Pt::new(15 * MM + (k % 3 - 1) * 2 * MM, (1 + k) * MM);
            let mut frames = 0;
            let r = loop {
                frames += 1;
                let w0 = tr_route::drag::drag_work();
                let r = ds.update(to).unwrap().clone();
                let wk = tr_route::drag::drag_work() - w0;
                if cap == u64::MAX {
                    worst_free = worst_free.max(wk);
                } else {
                    worst = worst.max(wk);
                    if frames == 1 && !ds.is_settled() && prev.as_ref() == Some(&r) {
                        kept += 1;
                    }
                }
                assert_eq!(violations(&applied(&w, &r), &cp), 0, "k {k} frame {frames}");
                if ds.is_settled() {
                    break r;
                }
                assert!(frames < 20, "k {k}: never settles");
            };
            let free = drag_segment(&w, &cp, ids[1], to, &s).unwrap();
            assert_eq!(r, free, "cap {cap} k {k}: settled != stateless");
            prev = Some(r);
        }
        assert!(ds.commit().is_some());
    }
    eprintln!(
        "via push into a bus: frame work max {worst} (uncapped session {worst_free}), \
         {kept}/10 cursor steps kept the last preview"
    );
    assert!(kept >= 1, "the frame cap bites inside the via push");
    assert!(
        worst < worst_free,
        "frame work {worst} vs uncapped {worst_free}"
    );
    assert!(
        worst < tr_route::drag::FRAME_WORK_CAP * 3 / 2,
        "frame work {worst} vs cap {}",
        tr_route::drag::FRAME_WORK_CAP
    );
}

/// Main runner R20261113T0508 (Q-042 step 4): a pair routed at a gap that EQUALS the clearance
/// rule – offsetting the centreline rounds the diagonal legs a few picometres too close, the
/// strict board check counts that – still drags as a pair (`PAIR_SLACK`): pitch kept, clean
/// against all other copper; without the slack no drag of such a pair verifies.
#[test]
fn pair_at_a_gap_equal_to_the_clearance_drags_as_a_pair() {
    let (np, nn) = (1u64, 2u64);
    let (width, gap) = (mm(0.254), mm(0.254));
    let pitch = width + gap;
    let mut w = World::new(MM);
    let centre = [
        Pt::new(0, 0),
        Pt::new(4 * MM, 0),
        Pt::new(5 * MM, MM),
        Pt::new(15 * MM, MM),
        Pt::new(16 * MM, 0),
        Pt::new(20 * MM, 0),
    ];
    let mk = |a: Pt, b: Pt, net: u64| Item {
        id: 0,
        net: NetId(net),
        shape: Shape::Track {
            a,
            b,
            width,
            layer: 0,
        },
        locked: false,
    };
    let mut p_ids = Vec::new();
    for s in offset_path(&centre, pitch as f64 / 2.0).windows(2) {
        p_ids.push(w.insert(mk(s[0], s[1], np)));
    }
    for s in offset_path(&centre, -(pitch as f64) / 2.0).windows(2) {
        w.insert(mk(s[0], s[1], nn));
    }
    // a foreign track above, in reach of the drag
    let other = w.insert(mk(Pt::new(-5 * MM, mm(2.2)), Pt::new(25 * MM, mm(2.2)), 9));
    let cp = ConstClearance(gap);
    // the rounding the slack is for: the strict check sees the members too close …
    let strict = violations(&w, &cp);
    assert!(
        strict > 0,
        "the scene lost its point: no rounding violation"
    );
    // … by far less than the slack
    let near = ConstClearance(gap - tr_route::drag::PAIR_SLACK);
    assert_eq!(violations(&w, &near), 0);
    let s = DragSettings::default();
    let r = drag_pair_segment(
        &w,
        &cp,
        p_ids[2],
        NetId(nn),
        2 * pitch,
        Pt::new(10 * MM, mm(1.9)),
        &s,
    )
    .unwrap();
    assert!(
        r.applied > 0.99,
        "applied {} {:?}",
        r.applied,
        r.shove_fallback
    );
    assert!(r.removed.contains(&other), "the foreign track is pushed");
    let after = applied(&w, &r);
    // clean against everything else at the full clearance, the members as close as before
    let foreign: usize = after
        .iter()
        .map(|it| {
            after
                .colliding(it, &cp)
                .into_iter()
                .filter(|o| {
                    let o = after.get(*o).unwrap();
                    !(it.net.0 <= 2 && o.net.0 <= 2)
                })
                .count()
        })
        .sum();
    assert_eq!(foreign, 0, "clearance to other copper is kept in full");
    assert_eq!(violations(&after, &near), 0, "the members keep their gap");
}

/// Run 92: seeded drag fuzz (sweepable with `TR_ROUTE_FUZZ_FIRST` / `TR_ROUTE_FUZZ_SEEDS`) –
/// segment, corner and via drags with shove on small dense boards with pads, arcs and
/// junctions (a new board per seed): every accepted result is clean, deterministic, and a
/// drag session idled until settled shows the stateless result at the same cursor.
#[test]
fn drag_fuzz_is_clean_and_deterministic() {
    use tr_route::gen::{dense_two_layer, DenseBoardSpec, Rng};
    let cp = ConstClearance(MM / 8);
    let s = DragSettings::default();
    let (mut tried, mut moved, mut session_checked) = (0usize, 0usize, 0usize);
    let mut rerounded = 0usize;
    let mut worst = (0.0f64, 0u64);
    // + the seed of the run 92 finding (a shoved neighbour's arc is re-rounded by the session)
    let regress: &[u64] = if std::env::var("TR_ROUTE_FUZZ_FIRST").is_ok() {
        &[]
    } else {
        &[71]
    };
    for seed in common::fuzz_range(12).chain(regress.iter().copied()) {
        let w = dense_two_layer(&DenseBoardSpec {
            seed: seed + 1,
            size: 20 * MM,
            vias: 60,
            pads: 8,
            arcs: 8,
            junctions: 6,
            ..Default::default()
        });
        assert_eq!(violations(&w, &cp), 0, "seed {seed}: board clean");
        let tracks: Vec<(ItemId, Pt, Pt)> = w
            .iter()
            .filter_map(|it| match it.shape {
                Shape::Track { a, b, .. } if !it.locked && a.dist(b) > MM as f64 => {
                    Some((it.id, a, b))
                }
                _ => None,
            })
            .collect();
        let vias: Vec<(ItemId, Pt)> = w
            .iter()
            .filter_map(|it| match it.shape {
                Shape::Via { p, .. } if !it.locked => Some((it.id, p)),
                _ => None,
            })
            .collect();
        let mut rng = Rng::new(seed ^ 0x6472_6167);
        for k in 0..6 {
            let jitter = |rng: &mut Rng, p: Pt| {
                Pt::new(
                    p.x + rng.range(-2 * MM, 2 * MM),
                    p.y + rng.range(-2 * MM, 2 * MM),
                )
            };
            let (target, cursor) = match k % 3 {
                2 if !vias.is_empty() => {
                    let (id, p) = vias[rng.range(0, vias.len() as i64) as usize];
                    (DragTarget::Via(id), jitter(&mut rng, p))
                }
                1 => {
                    let (id, a, _) = tracks[rng.range(0, tracks.len() as i64) as usize];
                    (DragTarget::Corner { id, grab: a }, jitter(&mut rng, a))
                }
                _ => {
                    let (id, a, b) = tracks[rng.range(0, tracks.len() as i64) as usize];
                    let m = Pt::new((a.x + b.x) / 2, (a.y + b.y) / 2);
                    (DragTarget::Segment(id), jitter(&mut rng, m))
                }
            };
            let run = || match target {
                DragTarget::Segment(id) => drag_segment(&w, &cp, id, cursor, &s),
                DragTarget::Corner { id, grab } => drag_corner(&w, &cp, id, grab, cursor, &s),
                DragTarget::Via(id) => drag_via(&w, &cp, id, cursor, &s),
                _ => unreachable!(),
            };
            let t0 = Instant::now();
            let r = run();
            let ms = t0.elapsed().as_secs_f64() * 1e3;
            if ms > worst.0 {
                worst = (ms, seed);
            }
            tried += 1;
            let what = || format!("seed {seed} drag {k}: {target:?} to {cursor:?}");
            assert_eq!(r, run(), "{} – deterministic", what());
            let Ok(r) = r else { continue };
            if r.applied > 0.0 {
                moved += 1;
            }
            assert_eq!(violations(&applied(&w, &r), &cp), 0, "{}", what());
            // the session at the same cursor, idled until settled, matches
            if k < 2 {
                // (main runner R20261113T0508, the run 92 "seed 71" finding: the stateless drags
                // never re-round moved imported arcs, the session does by default – its
                // re-rounded chords of a shoved neighbour's arc are no mismatch. The equality is
                // checked without re-rounding; the re-rounding session is checked on its own.)
                let settled = |settings: DragSettings| {
                    let mut ds = DragSession::new(&w, &cp, settings);
                    ds.start(target).unwrap();
                    let mut last = ds.update(cursor).ok().cloned();
                    for _ in 0..50 {
                        if ds.is_settled() {
                            break;
                        }
                        last = ds.update(cursor).ok().cloned();
                    }
                    assert!(ds.is_settled(), "{} – session settles", what());
                    last
                };
                let last = settled(DragSettings {
                    reround_arcs: false,
                    ..s
                });
                assert!(s.reround_arcs, "the default session re-rounds");
                if let (Some(rr), Some(plain)) = (settled(s), &last) {
                    assert_eq!(
                        rr.applied,
                        plain.applied,
                        "{} – re-rounded: applied",
                        what()
                    );
                    assert_eq!(
                        rr.removed,
                        plain.removed,
                        "{} – re-rounded: removed",
                        what()
                    );
                    assert_eq!(
                        violations(&applied(&w, &rr), &cp),
                        0,
                        "{} – re-rounded session result is clean",
                        what()
                    );
                    if rr.added != plain.added {
                        rerounded += 1;
                        assert!(
                            !rr.arcs.is_empty(),
                            "{} – other copper without an arc",
                            what()
                        );
                    }
                }
                // (the documented contract, run 83 / 84: settled == stateless without the
                // shove work cap)
                let free = DragSettings {
                    shove_work_cap: u64::MAX,
                    ..s
                };
                let f = match target {
                    DragTarget::Segment(id) => drag_segment(&w, &cp, id, cursor, &free),
                    DragTarget::Corner { id, grab } => {
                        drag_corner(&w, &cp, id, grab, cursor, &free)
                    }
                    _ => unreachable!(),
                }
                .ok();
                let key = |r: &DragResult| (r.applied, r.added.clone(), r.removed.clone());
                if std::env::var("TR_ROUTE_DIAG").is_ok() {
                    if let (Some(a), Some(b)) = (&last, &f) {
                        eprintln!(
                            "added {} vs {}, removed {} vs {}",
                            a.added.len(),
                            b.added.len(),
                            a.removed.len(),
                            b.removed.len()
                        );
                        for (i, (x, y)) in a.added.iter().zip(&b.added).enumerate() {
                            if x != y {
                                eprintln!("diff at {i}:\n {x:?}\n {y:?}");
                            }
                        }
                        eprintln!("removed {:?}\n vs {:?}", a.removed, b.removed);
                    }
                }
                assert_eq!(
                    last.as_ref().map(key),
                    f.as_ref().map(key),
                    "{} – session == stateless",
                    what()
                );
                session_checked += 1;
            }
        }
    }
    eprintln!(
        "drag fuzz: {tried} drags, {moved} moved, {session_checked} session checks ({rerounded} re-rounded by the session), worst {:.2} ms (seed {})",
        worst.0, worst.1
    );
    assert!(tried > 0);
    if regress == [71] {
        assert!(rerounded >= 1, "seed 71 no longer re-rounds a shoved arc");
    }
}

/// Q-125: the end handle of a selected track – the chain's end moves, the last leg is re-shaped
/// with 45° pieces, the other end stays; a corner end is a corner drag; Smooth puts arcs on the
/// corners of a corner drag.
#[test]
fn end_handle_moves_the_chain_end_and_smooth_rounds_corners() {
    use tr_route::drag::{drag_end, end_target};
    let mut w = World::new(MM);
    let a = Pt::new(0, 0);
    let m = Pt::new(10 * MM, 0);
    let e = Pt::new(20 * MM, 0);
    let ids = insert_path(&mut w, &[a, m, e], 1);
    let cp = ConstClearance(CL);
    // end of the chain → End, the shared vertex → Corner, elsewhere → nothing
    assert_eq!(
        end_target(&w, ids[1], e),
        Some(DragTarget::End {
            id: ids[1],
            grab: e
        })
    );
    assert_eq!(
        end_target(&w, ids[1], m),
        Some(DragTarget::Corner {
            id: ids[1],
            grab: m
        })
    );
    assert_eq!(end_target(&w, ids[1], Pt::new(15 * MM, 0)), None);
    let to = Pt::new(25 * MM, 3 * MM);
    let r = drag_end(&w, &cp, ids[1], e, to, &DragSettings::default()).unwrap();
    assert_eq!(r.applied, 1.0);
    let after = applied(&w, &r);
    let ends = net_path_ends(&after, 1);
    assert!(ends.contains(&a) && ends.contains(&to), "{ends:?}");
    assert!(!ends.contains(&e));
    for it in after.iter() {
        if let Shape::Track { a, b, .. } = it.shape {
            assert!(is_octilinear(&[a, b]), "45° pieces: {a:?} {b:?}");
        }
    }
    // the session drags the end the same way
    let mut ds = DragSession::new(&w, &cp, DragSettings::default());
    ds.start(DragTarget::End {
        id: ids[1],
        grab: e,
    })
    .unwrap();
    assert_eq!(ds.update(to).unwrap().added, r.added);
    // Smooth: a corner drag gets tangent arcs on the corners of the re-shaped legs
    let s = DragSettings {
        smooth_radius: 2 * W,
        ..DragSettings::default()
    };
    let mut ds = DragSession::new(&w, &cp, s);
    ds.start(DragTarget::Corner {
        id: ids[0],
        grab: m,
    })
    .unwrap();
    let r = ds.update(Pt::new(10 * MM, 4 * MM)).unwrap().clone();
    assert!(r.arcs.len() >= 2, "arcs: {:?}", r.arcs);
    assert!(r
        .arcs
        .iter()
        .all(|x| x.arc.radius <= 2 * W && x.net == NetId(1)));
    let tx = ds.commit().unwrap();
    assert_eq!(tx.arcs.len(), r.arcs.len());
}
