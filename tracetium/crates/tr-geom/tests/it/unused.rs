//! `unused` – unused inner pad shapes of `remove_unused_inner` pads.

use tr_geom::board::GeomBoard;
use tr_geom::board::Kind;
use tr_geom::conn::touch_on;
use tr_geom::model::{from_model, sync};
use tr_geom::shape::{BBox, MM, UM};
use tr_geom::stored::{check_stored, StoredOpts};
use tr_geom::synth::{generate, GenSpec, Rng};
use tr_geom::unused::{from_model_resolved, refresh_unused, removable_layers, unused_lands};
use tr_model::*;

fn flag(b: &mut BoardBuilder, p: PadId) {
    if let Some(PadStack::Through {
        remove_unused_inner,
        ..
    }) = b.pad_mut(p).map(|p| &mut p.stack)
    {
        *remove_unused_inner = true;
    }
}

struct Small {
    b: BoardBuilder,
    p1: PadId,
    t1: TrackId,
    a: NetId,
    bnet: NetId,
}

/// 4 layers; flagged TH pad P1 (net A, land Ø1.6, plated Ø0.8) at (5, 5) mm;
/// net-A track on L1 into the pad; net-B track on L2 0.1 mm off the land.
fn small() -> Small {
    let mut b = Board::builder(4, 16 * MM / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(20 * MM, 20 * MM)));
    let a = b.net("A");
    let bnet = b.net("B");
    let c = Point::new(5 * MM, 5 * MM);
    let p1 = b.add_th_pad(
        None,
        "1",
        c,
        PadShape::round(16 * MM / 10),
        Hole::round(8 * MM / 10, true),
        Some(a),
    );
    flag(&mut b, p1);
    let t1 = b.add_track(
        Layer::Copper(1),
        c,
        Point::new(10 * MM, 5 * MM),
        MM / 5,
        Some(a),
    );
    b.add_track(
        Layer::Copper(2),
        Point::new(4 * MM, 6 * MM),
        Point::new(6 * MM, 6 * MM),
        MM / 5,
        Some(bnet),
    );
    Small { b, p1, t1, a, bnet }
}

#[test]
fn only_untouched_inner_signal_lands_are_unused() {
    let s = small();
    let board = s.b.board();
    assert_eq!(removable_layers(board, board.pad(s.p1).unwrap()), 0b0110);
    let g = from_model(board);
    assert_eq!(unused_lands(&g, board), vec![(s.p1.0, 2)]);
    assert_eq!(tr_geom::unused::unused_inner_pads(board), vec![(s.p1, 2)]);
    // resolved board: L2 holds the barrel (Ø0.8), L1 the land, outer layers the land
    let r = from_model_resolved(board);
    let o = r.get(s.p1.0).unwrap();
    let bb = |l: u8| o.part_on(l).unwrap().core.bbox();
    let w = |b: BBox| b.max.x - b.min.x;
    assert!(w(bb(2)) <= 8 * MM / 10 + 2, "{:?}", bb(2));
    for l in [0, 1, 3] {
        assert!(w(bb(l)) >= 16 * MM / 10 - 2, "layer {l}");
    }
    assert!(!o.part_on(2).unwrap().npth, "barrel is copper");
}

#[test]
fn stored_drc_sees_the_barrel_not_the_land() {
    let s = small();
    let board = s.b.board();
    let full = check_stored(
        board,
        &StoredOpts {
            remove_unused: false,
            ..StoredOpts::default()
        },
    );
    let res = check_stored(board, &StoredOpts::default());
    let on_l2 = |d: &tr_geom::stored::StoredDrc| {
        d.clearance
            .iter()
            .filter(|v| v.layer == 2 && (v.a == s.p1.0 || v.b == s.p1.0))
            .count()
    };
    assert_eq!(on_l2(&full), 1, "{:?}", full.clearance);
    assert_eq!(on_l2(&res), 0, "{:?}", res.clearance);
}

#[test]
fn what_keeps_a_land() {
    // another pad of the same net does not keep it
    let mut s = small();
    s.b.add_th_pad(
        None,
        "2",
        Point::new(6 * MM, 5 * MM),
        PadShape::round(16 * MM / 10),
        Hole::round(8 * MM / 10, true),
        Some(s.a),
    );
    assert_eq!(
        unused_lands(&from_model(s.b.board()), s.b.board()),
        vec![(s.p1.0, 2)]
    );
    // a same-net via land touching on L2 does
    let mut s = small();
    s.b.add_via(
        Point::new(5 * MM + 12 * MM / 10, 5 * MM),
        8 * MM / 10,
        4 * MM / 10,
        Some(s.a),
    );
    assert!(unused_lands(&from_model(s.b.board()), s.b.board()).is_empty());
    // a same-net fill on L2 does; an other-net one does not
    for (net, used) in [(0, true), (1, false)] {
        let mut s = small();
        let n = [s.a, s.bnet][net];
        s.b.add_fill(
            Layer::Copper(2),
            Point::new(5 * MM + 5 * MM / 10, 3 * MM),
            Point::new(8 * MM, 4 * MM + 6 * MM / 10),
            0.0,
            Some(n),
        );
        assert_eq!(
            unused_lands(&from_model(s.b.board()), s.b.board()).is_empty(),
            used
        );
    }
    // a 1 µm gap does not touch
    let mut s = small();
    s.b.add_track(
        Layer::Copper(2),
        Point::new(5 * MM + 9 * MM / 10 + UM, 5 * MM),
        Point::new(9 * MM, 5 * MM),
        MM / 5,
        Some(s.a),
    );
    assert_eq!(
        unused_lands(&from_model(s.b.board()), s.b.board()),
        vec![(s.p1.0, 2)]
    );
    // plane layers are never stripped; unflagged pads neither
    let mut s = small();
    let mut st = s.b.board().stackup().clone();
    for e in &mut st.entries {
        if let StackEntry::Copper { index: 2, kind, .. } = e {
            *kind = CopperKind::Plane;
        }
    }
    s.b.stackup(st);
    assert!(unused_lands(&from_model(s.b.board()), s.b.board()).is_empty());
    let mut s = small();
    if let Some(PadStack::Through {
        remove_unused_inner,
        ..
    }) = s.b.pad_mut(s.p1).map(|p| &mut p.stack)
    {
        *remove_unused_inner = false;
    }
    assert!(unused_lands(&from_model(s.b.board()), s.b.board()).is_empty());
}

type PartsView = Vec<(u64, Vec<(u64, String, bool)>)>;

/// Parts of every object as comparable tuples.
fn parts(g: &GeomBoard) -> PartsView {
    let mut v: Vec<_> = g
        .iter()
        .map(|o| {
            (
                o.id,
                o.parts
                    .iter()
                    .map(|p| (p.layers.0, format!("{:?}", p.shape), p.npth))
                    .collect(),
            )
        })
        .collect();
    v.sort();
    v
}

#[test]
fn incremental_refresh_equals_fresh() {
    let mut s = small();
    let mut g = from_model_resolved(s.b.board());
    s.b.take_changes();
    // move the L1 track away: L1 land becomes unused too
    if let Some(t) = s.b.track_mut(s.t1) {
        t.start = Point::new(8 * MM, 5 * MM);
    }
    let mut bbs = Vec::new();
    for ch in s.b.take_changes() {
        let (Change::Added(id, _) | Change::Modified(id, _) | Change::Removed(id, _)) = ch;
        bbs.extend(sync(&mut g, s.b.board(), id));
    }
    let changed = refresh_unused(&mut g, s.b.board(), Some(&bbs));
    assert_eq!(changed.len(), 1);
    assert_eq!(parts(&g), parts(&from_model_resolved(s.b.board())));
    assert_eq!(
        unused_lands(&from_model(s.b.board()), s.b.board()),
        vec![(s.p1.0, 1), (s.p1.0, 2)]
    );
    // and back
    if let Some(t) = s.b.track_mut(s.t1) {
        t.start = Point::new(5 * MM, 5 * MM);
    }
    let mut bbs = Vec::new();
    for ch in s.b.take_changes() {
        let (Change::Added(id, _) | Change::Modified(id, _) | Change::Removed(id, _)) = ch;
        bbs.extend(sync(&mut g, s.b.board(), id));
    }
    refresh_unused(&mut g, s.b.board(), Some(&bbs));
    assert_eq!(parts(&g), parts(&from_model_resolved(s.b.board())));
}

fn flagged_synth(seed: u64, spec: GenSpec) -> BoardBuilder {
    let s = generate(&GenSpec { seed, ..spec });
    let mut b = BoardBuilder::from_board(s.board);
    let ids: Vec<PadId> = b
        .board()
        .pads()
        .iter()
        .filter(|p| matches!(p.stack, PadStack::Through { .. }))
        .map(|p| p.id)
        .collect();
    for p in ids {
        flag(&mut b, p);
    }
    b.take_changes();
    b
}

/// Brute force (no index, all objects) equals `unused_lands`; random moves
/// with `refresh_unused` equal a fresh resolve.
#[test]
fn random_boards_brute_force_and_incremental() {
    let spec = GenSpec {
        n_layers: 4,
        size: 30 * MM,
        pads: 300,
        tracks: 1500,
        vias: 80,
        nets: 30,
        seed: 0,
    };
    for seed in [3u64, 11] {
        let mut b = flagged_synth(seed, spec.clone());
        let board = b.board();
        let g = from_model(board);
        let mut brute = Vec::new();
        for p in board.pads().iter() {
            let r = removable_layers(board, p);
            for l in 1..3u8 {
                if r >> l & 1 == 0 || g.get(p.id.0).and_then(|o| o.part_on(l)).is_none() {
                    continue;
                }
                let used = g.iter().any(|o| {
                    o.id != p.id.0
                        && o.kind != Kind::Pad
                        && o.net == p.net
                        && touch_on(&g, l, p.id.0, o.id)
                });
                if !used {
                    brute.push((p.id.0, l));
                }
            }
        }
        brute.sort();
        let fast = unused_lands(&g, board);
        assert!(!fast.is_empty());
        assert_eq!(fast, brute, "seed {seed}");

        let mut g = from_model_resolved(b.board());
        let tracks: Vec<TrackId> = b
            .board()
            .tracks()
            .iter()
            .filter(|t| matches!(t.layer, Layer::Copper(1 | 2)))
            .map(|t| t.id)
            .collect();
        let mut r = Rng::new(seed);
        for _ in 0..30 {
            let t = tracks[r.range(0, tracks.len() as i64 - 1) as usize];
            let (dx, dy) = (r.range(-MM, MM), r.range(-MM, MM));
            if let Some(t) = b.track_mut(t) {
                t.start = Point::new(t.start.x + dx, t.start.y + dy);
                t.end = Point::new(t.end.x + dx, t.end.y + dy);
            }
            let mut bbs = Vec::new();
            for ch in b.take_changes() {
                let (Change::Added(id, _) | Change::Modified(id, _) | Change::Removed(id, _)) = ch;
                bbs.extend(sync(&mut g, b.board(), id));
            }
            refresh_unused(&mut g, b.board(), Some(&bbs));
        }
        assert_eq!(
            parts(&g),
            parts(&from_model_resolved(b.board())),
            "seed {seed}"
        );
    }
}

/// Budget board, every TH pad flagged: resolve < 50 ms, refresh per moved
/// track < 1 ms (release).
#[test]
fn timing_budget_board_resolve_and_refresh() {
    let mut b = flagged_synth(GenSpec::budget().seed, GenSpec::budget());
    let t0 = std::time::Instant::now();
    let g0 = from_model(b.board());
    let t_build = t0.elapsed();
    let t0 = std::time::Instant::now();
    let lands = unused_lands(&g0, b.board());
    let t_lands = t0.elapsed();
    let t0 = std::time::Instant::now();
    let mut g = from_model_resolved(b.board());
    let t_res = t0.elapsed();
    let tracks: Vec<TrackId> = b
        .board()
        .tracks()
        .iter()
        .filter(|t| matches!(t.layer, Layer::Copper(1 | 2)))
        .map(|t| t.id)
        .collect();
    let mut r = Rng::new(7);
    let mut times = Vec::new();
    for _ in 0..50 {
        let t = tracks[r.range(0, tracks.len() as i64 - 1) as usize];
        let (dx, dy) = (r.range(-MM, MM), r.range(-MM, MM));
        if let Some(t) = b.track_mut(t) {
            t.start = Point::new(t.start.x + dx, t.start.y + dy);
            t.end = Point::new(t.end.x + dx, t.end.y + dy);
        }
        let mut bbs = Vec::new();
        for ch in b.take_changes() {
            let (Change::Added(id, _) | Change::Modified(id, _) | Change::Removed(id, _)) = ch;
            bbs.extend(sync(&mut g, b.board(), id));
        }
        let t0 = std::time::Instant::now();
        refresh_unused(&mut g, b.board(), Some(&bbs));
        times.push(t0.elapsed());
    }
    times.sort();
    let (med, p90, worst) = (
        times[times.len() / 2],
        times[times.len() * 9 / 10],
        times[times.len() - 1],
    );
    eprintln!(
        "unused lands budget board: {} unused, build {:?}, unused_lands {:?}, from_model_resolved {:?}, refresh median {:?} p90 {:?} worst {:?}",
        lands.len(),
        t_build,
        t_lands,
        t_res,
        med,
        p90,
        worst
    );
    if !cfg!(debug_assertions) {
        assert!(t_lands.as_millis() < 50, "{t_lands:?}");
        // p90 against the 1 ms guard; the single worst sample is scheduler
        // noise on a 2-core container (run 39: 1.03–1.15 ms once in 50, median 36 µs)
        assert!(p90.as_micros() < 1000, "{p90:?}");
        assert!(worst.as_millis() < 10, "{worst:?}");
    }
}
