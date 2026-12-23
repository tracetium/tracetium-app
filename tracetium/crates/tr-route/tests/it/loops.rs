//! Loop removal after a re-route (DESIGN.md §3.100).

use tr_route::gen::MM;
use tr_route::geom::Pt;
use tr_route::item::{Item, ItemId, NetId, Shape};
use tr_route::loops::{remove_loop, Anchor, Kept, LoopEdit, LoopSettings};
use tr_route::world::World;

const W: i64 = MM / 5;

fn track_on(a: (i64, i64), b: (i64, i64), net: u64, width: i64, layer: u8, locked: bool) -> Item {
    Item {
        id: 0,
        net: NetId(net),
        shape: Shape::Track {
            a: Pt::new(a.0, a.1),
            b: Pt::new(b.0, b.1),
            width,
            layer,
        },
        locked,
    }
}

fn track(a: (i64, i64), b: (i64, i64)) -> Item {
    track_on(a, b, 1, W, 0, false)
}

fn via(p: (i64, i64), net: u64) -> Item {
    Item {
        id: 0,
        net: NetId(net),
        shape: Shape::Via {
            p: Pt::new(p.0, p.1),
            diameter: 3 * MM / 5,
            layers: (0, 1),
        },
        locked: false,
    }
}

/// A round pad: locked copper of the net.
fn pad(p: (i64, i64), net: u64) -> Item {
    Item {
        id: 0,
        net: NetId(net),
        shape: Shape::Track {
            a: Pt::new(p.0, p.1),
            b: Pt::new(p.0, p.1),
            width: MM,
            layer: 0,
        },
        locked: true,
    }
}

fn chain(w: &mut World, pts: &[(i64, i64)]) -> Vec<ItemId> {
    pts.windows(2)
        .map(|p| w.insert(track(p[0], p[1])))
        .collect()
}

fn at(p: (i64, i64)) -> Anchor {
    Anchor {
        at: Pt::new(p.0, p.1),
        layer: 0,
    }
}

fn run(w: &World, a: (i64, i64), b: (i64, i64)) -> LoopEdit {
    remove_loop(w, NetId(1), at(a), at(b), W, &LoopSettings::default())
}

fn ends(e: &LoopEdit) -> Vec<(Pt, Pt)> {
    let mut v: Vec<(Pt, Pt)> = e
        .added
        .iter()
        .map(|it| match it.shape {
            Shape::Track { a, b, .. } => (a.min_by_key_pt(b), a.max_by_key_pt(b)),
            _ => unreachable!(),
        })
        .collect();
    v.sort_by_key(|(a, b)| (a.x, a.y, b.x, b.y));
    v
}

trait PtOrd {
    fn min_by_key_pt(self, o: Pt) -> Pt;
    fn max_by_key_pt(self, o: Pt) -> Pt;
}

impl PtOrd for Pt {
    fn min_by_key_pt(self, o: Pt) -> Pt {
        if (self.x, self.y) <= (o.x, o.y) {
            self
        } else {
            o
        }
    }
    fn max_by_key_pt(self, o: Pt) -> Pt {
        if (self.x, self.y) <= (o.x, o.y) {
            o
        } else {
            self
        }
    }
}

/// Pad – three tracks – pad; a new route from pad to pad: the three old tracks go.
#[test]
fn the_old_route_between_two_pads_goes() {
    let mut w = World::new(MM);
    w.insert(pad((0, 0), 1));
    w.insert(pad((10 * MM, 0), 1));
    let old = chain(
        &mut w,
        &[(0, 0), (2 * MM, 2 * MM), (8 * MM, 2 * MM), (10 * MM, 0)],
    );
    // copper of another net and an unrelated branch of the same net elsewhere stay
    let other = w.insert(track_on((0, 5 * MM), (10 * MM, 5 * MM), 2, W, 0, false));
    let e = run(&w, (0, 0), (10 * MM, 0));
    assert_eq!(e.kept, None);
    assert_eq!(e.removed, old);
    assert!(e.added.is_empty() && e.antennas.is_empty());
    assert!((e.length - (2.0 * 2.0 * 2f64.sqrt() + 6.0) * MM as f64).abs() < 10.0);
    assert!(!e.removed.contains(&other));
    // the route is not a loop when one end touches nothing of the net
    assert!(run(&w, (0, 0), (10 * MM, 3 * MM)).is_empty());
    // nor when both ends are the same point
    assert!(run(&w, (0, 0), (0, 0)).is_empty());
    // copper without a net is never compared
    assert!(remove_loop(
        &w,
        tr_route::item::NO_NET,
        at((0, 0)),
        at((10 * MM, 0)),
        W,
        &LoopSettings::default()
    )
    .is_empty());
}

/// The new route starts and ends in the MIDDLE of old tracks: the tracks are cut there, the
/// parts between go, the parts outside stay as shorter tracks.
#[test]
fn tracks_joined_in_the_middle_are_cut() {
    let mut w = World::new(MM);
    w.insert(pad((0, 0), 1));
    w.insert(pad((20 * MM, 0), 1));
    let old = chain(
        &mut w,
        &[
            (0, 0),
            (6 * MM, 0),
            (10 * MM, 4 * MM),
            (14 * MM, 0),
            (20 * MM, 0),
        ],
    );
    // from (4, 0) on the first track to (16, 0) on the last
    let e = run(&w, (4 * MM, 0), (16 * MM, 0));
    assert_eq!(e.kept, None);
    assert_eq!(
        e.removed, old,
        "the two cut tracks are replaced, the two between go"
    );
    assert_eq!(
        ends(&e),
        vec![
            (Pt::new(0, 0), Pt::new(4 * MM, 0)),
            (Pt::new(16 * MM, 0), Pt::new(20 * MM, 0)),
        ]
    );
    assert!(e.antennas.is_empty());
    // a start a little off the centreline (inside the copper) still joins the track
    let e = run(&w, (4 * MM, W / 4), (16 * MM, -W / 4));
    assert_eq!(e.removed, old);
    assert_eq!(ends(&e)[0], (Pt::new(0, 0), Pt::new(4 * MM, 0)));
    // outside the copper: no loop
    assert!(run(&w, (4 * MM, W), (16 * MM, 0)).is_empty());
}

/// What keeps a loop: a branch, a pad, locked copper or wider copper on the old path.
#[test]
fn a_branch_a_pad_or_wider_copper_keeps_the_loop() {
    let base = |w: &mut World| {
        w.insert(pad((0, 0), 1));
        w.insert(pad((10 * MM, 0), 1));
        chain(
            w,
            &[(0, 0), (2 * MM, 2 * MM), (8 * MM, 2 * MM), (10 * MM, 0)],
        )
    };
    // a branch at (2, 2) leading to a third pad
    let mut w = World::new(MM);
    base(&mut w);
    w.insert(track((2 * MM, 2 * MM), (2 * MM, 6 * MM)));
    w.insert(pad((2 * MM, 6 * MM), 1));
    let e = run(&w, (0, 0), (10 * MM, 0));
    assert_eq!(e.kept, Some(Kept::Branch(Pt::new(2 * MM, 2 * MM))));
    assert!(e.is_empty() && e.added.is_empty());
    // a T-junction on the INSIDE of the middle track
    let mut w = World::new(MM);
    base(&mut w);
    w.insert(track((5 * MM, 2 * MM), (5 * MM, 6 * MM)));
    let e = run(&w, (0, 0), (10 * MM, 0));
    assert_eq!(e.kept, Some(Kept::Branch(Pt::new(5 * MM, 2 * MM))));
    assert!(e.is_empty());
    // a pad of the net in the middle of the old path
    let mut w = World::new(MM);
    base(&mut w);
    w.insert(pad((8 * MM, 2 * MM), 1));
    let e = run(&w, (0, 0), (10 * MM, 0));
    assert_eq!(e.kept, Some(Kept::Fixed(Pt::new(8 * MM, 2 * MM))));
    // the old path is wider than the new route
    let mut w = World::new(MM);
    w.insert(pad((0, 0), 1));
    w.insert(pad((10 * MM, 0), 1));
    w.insert(track_on((0, 0), (5 * MM, 3 * MM), 1, 2 * W, 0, false));
    w.insert(track_on((5 * MM, 3 * MM), (10 * MM, 0), 1, 2 * W, 0, false));
    let e = run(&w, (0, 0), (10 * MM, 0));
    assert!(matches!(e.kept, Some(Kept::Wider(_))) && e.is_empty());
    // … but not wider than a wide new route
    let e = remove_loop(
        &w,
        NetId(1),
        at((0, 0)),
        at((10 * MM, 0)),
        2 * W,
        &LoopSettings::default(),
    );
    assert_eq!(e.removed.len(), 2);
    // a locked track on the old path: fixed copper, the loop stays
    let mut w = World::new(MM);
    w.insert(pad((0, 0), 1));
    w.insert(pad((10 * MM, 0), 1));
    w.insert(track((0, 0), (5 * MM, 3 * MM)));
    w.insert(track_on((5 * MM, 3 * MM), (10 * MM, 0), 1, W, 0, true));
    let e = run(&w, (0, 0), (10 * MM, 0));
    assert!(e.is_empty(), "{e:?}");
    assert_eq!(e.kept, Some(Kept::Fixed(Pt::new(5 * MM, 3 * MM))));
}

/// A via on the old path: removed with it when the option is on and nothing else uses it.
#[test]
fn a_loop_through_vias_goes_with_its_vias_when_allowed() {
    let build = |extra: bool| {
        let mut w = World::new(MM);
        w.insert(pad((0, 0), 1));
        w.insert(pad((10 * MM, 0), 1));
        let a = w.insert(track((0, 0), (3 * MM, 3 * MM)));
        let v1 = w.insert(via((3 * MM, 3 * MM), 1));
        let b = w.insert(track_on((3 * MM, 3 * MM), (7 * MM, 3 * MM), 1, W, 1, false));
        let v2 = w.insert(via((7 * MM, 3 * MM), 1));
        let c = w.insert(track((7 * MM, 3 * MM), (10 * MM, 0)));
        if extra {
            // another track of the net leaves the second via on the other layer
            w.insert(track_on((7 * MM, 3 * MM), (7 * MM, 8 * MM), 1, W, 1, false));
        }
        (w, vec![a, v1, b, v2, c])
    };
    let (w, all) = build(false);
    let mut want = all.clone();
    want.sort_unstable();
    let e = run(&w, (0, 0), (10 * MM, 0));
    assert_eq!(e.removed, want, "tracks on both layers and the two vias");
    let off = LoopSettings {
        with_vias: false,
        ..LoopSettings::default()
    };
    let e = remove_loop(&w, NetId(1), at((0, 0)), at((10 * MM, 0)), W, &off);
    assert_eq!(e.kept, Some(Kept::Via(Pt::new(3 * MM, 3 * MM))));
    assert!(e.is_empty());
    // a via something else hangs on keeps the loop
    let (w, _) = build(true);
    let e = run(&w, (0, 0), (10 * MM, 0));
    assert_eq!(e.kept, Some(Kept::Via(Pt::new(7 * MM, 3 * MM))));
}

/// Antennas: the dead end left beside the start of the new route goes with the loop; a stub
/// that ends in a via stays; with the option off everything but the loop stays.
#[test]
fn dead_ends_at_the_ends_of_the_removed_path_go_as_antennas() {
    let mut w = World::new(MM);
    w.insert(pad((20 * MM, 0), 1));
    // a track from a dead end at x = 0 to the pad, in three pieces with a bump
    let t = chain(
        &mut w,
        &[
            (0, 0),
            (8 * MM, 0),
            (12 * MM, 4 * MM),
            (16 * MM, 0),
            (20 * MM, 0),
        ],
    );
    // the new route leaves the first track at x = 5 and ends on the pad
    let e = run(&w, (5 * MM, 0), (20 * MM, 0));
    assert_eq!(e.kept, None);
    assert_eq!(e.removed, t, "the loop and the cut track");
    assert_eq!(
        e.antennas,
        Vec::<ItemId>::new(),
        "the cut track is not all antenna"
    );
    assert!(
        e.added.is_empty(),
        "the dead end 0 … 5 mm is gone: {:?}",
        e.added
    );
    assert_eq!(e.dead_ends, 1);
    let keep = LoopSettings {
        antennas: false,
        ..LoopSettings::default()
    };
    let e = remove_loop(&w, NetId(1), at((5 * MM, 0)), at((20 * MM, 0)), W, &keep);
    assert_eq!(ends(&e), vec![(Pt::new(0, 0), Pt::new(5 * MM, 0))]);
    // the dead end carries a via: it stays
    w.insert(via((0, 0), 1));
    let e = run(&w, (5 * MM, 0), (20 * MM, 0));
    assert_eq!(ends(&e), vec![(Pt::new(0, 0), Pt::new(5 * MM, 0))]);
    assert!(e.antennas.is_empty());
    // a whole dead-end track hanging at the START node goes and is named as antenna
    let mut w = World::new(MM);
    w.insert(pad((20 * MM, 0), 1));
    let stub = w.insert(track((5 * MM, 0), (0, 0)));
    let l = chain(&mut w, &[(5 * MM, 0), (12 * MM, 4 * MM), (20 * MM, 0)]);
    let e = run(&w, (5 * MM, 0), (20 * MM, 0));
    let mut want = l.clone();
    want.push(stub);
    want.sort_unstable();
    assert_eq!(e.removed, want);
    assert_eq!(e.antennas, vec![stub]);
    assert_eq!(e.dead_ends, 1);
}

/// The same input gives the same edit, and of two old paths the shorter one is the loop.
#[test]
fn the_shortest_old_path_is_the_loop_and_the_result_is_deterministic() {
    let mut w = World::new(MM);
    w.insert(pad((0, 0), 1));
    w.insert(pad((10 * MM, 0), 1));
    let short = chain(&mut w, &[(0, 0), (5 * MM, 2 * MM), (10 * MM, 0)]);
    let long = chain(&mut w, &[(0, 0), (5 * MM, -6 * MM), (10 * MM, 0)]);
    let e = run(&w, (0, 0), (10 * MM, 0));
    assert_eq!(e.removed, short);
    assert!(long.iter().all(|id| !e.removed.contains(id)));
    assert_eq!(run(&w, (0, 0), (10 * MM, 0)), e);
    assert_eq!(run(&w, (10 * MM, 0), (0, 0)).removed, e.removed);
}
