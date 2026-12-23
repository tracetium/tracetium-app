//! Automatic length tuning (DESIGN.md §3.102).

use tr_route::autotune::{auto_tune, NetState, TuneJob};
use tr_route::gen::MM;
use tr_route::geom::{path_length, Pt};
use tr_route::item::{ConstClearance, Item, ItemId, NetId, Shape};
use tr_route::router::Transaction;
use tr_route::tune::MeanderSettings;
use tr_route::world::World;

const CL: i64 = MM / 8;
const W: i64 = MM / 5;
// 1 unit = 10 pm: the documented engine convergence bound is 5 um.
const MIDPOINT_TOLERANCE: f64 = 500_000.0;

fn at_midpoint(length: f64, midpoint: f64) -> bool {
    (length - midpoint).abs() <= MIDPOINT_TOLERANCE
}

fn track(a: (i64, i64), b: (i64, i64), net: u64, locked: bool) -> Item {
    Item {
        id: 0,
        net: NetId(net),
        shape: Shape::Track {
            a: Pt::new(a.0, a.1),
            b: Pt::new(b.0, b.1),
            width: W,
            layer: 0,
        },
        locked,
    }
}

fn apply(w: &World, t: &Transaction) -> World {
    assert!(
        t.arcs.is_empty(),
        "track-only copper measurement requires no arcs"
    );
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

fn net_length(w: &World, net: u64) -> f64 {
    w.iter()
        .filter(|i| i.net == NetId(net))
        .map(|i| match i.shape {
            Shape::Track { a, b, .. } => path_length(&[a, b]),
            _ => 0.0,
        })
        .sum()
}

fn settings(_: NetId, width: i64) -> MeanderSettings {
    let s = MeanderSettings::for_track(width, CL);
    assert_eq!(s.tolerance, 500_000.0);
    s
}

fn job(w: &World, net: u64, min: i64, max: i64) -> TuneJob {
    TuneJob {
        net: NetId(net),
        length: net_length(w, net),
        min: min as f64,
        max: max as f64,
    }
}

/// Three parallel nets of 20, 24 and 30 mm, matched to the longest within 0.5 mm: the two short
/// ones reach its midpoint within 5 um, the longest is left alone, the board is clean.
#[test]
fn a_group_of_three_is_matched_to_the_longest() {
    let cp = ConstClearance(CL);
    let mut w = World::new(MM);
    let a = w.insert(track((0, 0), (20 * MM, 0), 1, false));
    let b = w.insert(track((0, 10 * MM), (24 * MM, 10 * MM), 2, false));
    let c = w.insert(track((0, 20 * MM), (30 * MM, 20 * MM), 3, false));
    let (min, max) = (30 * MM - MM / 2, 30 * MM);
    let jobs = [
        job(&w, 1, min, max),
        job(&w, 2, min, max),
        job(&w, 3, min, max),
    ];
    let r = auto_tune(&w, &cp, &jobs, &settings);
    assert_eq!(r.nets.len(), 3);
    for (k, n) in r.nets.iter().enumerate() {
        assert_eq!(n.state, NetState::Inside, "net {k}: {n:?}");
    }
    assert!(r.nets[0].patterns == 1 && r.nets[1].patterns == 1 && r.nets[2].patterns == 0);
    assert_eq!(r.nets[2].after, r.nets[2].before);
    assert_eq!(r.tx.removed, vec![a, b]);
    let after = apply(&w, &r.tx);
    assert!(after.get(c).is_some());
    assert_eq!(net_length(&after, 3), (30 * MM) as f64);
    assert_eq!(violations(&after, &cp), 0);
    for (net, n) in [(1u64, &r.nets[0]), (2, &r.nets[1])] {
        let l = net_length(&after, net);
        // the reported length is the copper's length (mitred patterns: chords = copper)
        assert!(
            (l - n.after).abs() < 1000.0,
            "net {net}: {l} vs {}",
            n.after
        );
        assert!(l >= min as f64 - 100.0 && l <= max as f64, "net {net}: {l}");
        // the tuner aims at the middle of the window
        assert!(at_midpoint(l, (min + max) as f64 / 2.0), "net {net}: {l}");
        assert!(at_midpoint(n.after, (min + max) as f64 / 2.0));
    }
    // the same input gives the same result
    let again = auto_tune(&w, &cp, &jobs, &settings);
    assert_eq!(again.nets, r.nets);
    assert_eq!(again.tx.added, r.tx.added);
}

#[test]
fn a_short_net_reaches_the_documented_window_midpoint() {
    let cp = ConstClearance(CL);
    let mut w = World::new(MM);
    let original = w.insert(track((0, 0), (8 * MM, 0), 1, false));
    let r = auto_tune(&w, &cp, &[job(&w, 1, 889_800_000, 939_800_000)], &settings);
    assert_eq!(r.nets.len(), 1);
    assert_eq!(r.nets[0].state, NetState::Inside);
    assert_eq!(r.nets[0].patterns, 1);
    assert_eq!(r.tx.removed, vec![original]);
    let after = apply(&w, &r.tx);
    let copper = net_length(&after, 1);
    assert_eq!(violations(&after, &cp), 0);
    // Independent literal: (8.898 + 9.398) / 2 = 9.148 mm.
    assert!(at_midpoint(copper, 914_800_000.0), "copper {copper}");
    assert!(at_midpoint(r.nets[0].after, 914_800_000.0));
    assert!((copper - r.nets[0].after).abs() < 1000.0);
}

#[test]
fn midpoint_check_rejects_window_endpoints_and_six_micrometre_misses() {
    for length in [889_800_000.0, 939_800_000.0, 914_200_000.0, 915_400_000.0] {
        assert!(!at_midpoint(length, 914_800_000.0), "accepted {length}");
    }
    for length in [914_300_000.0, 914_800_000.0, 915_300_000.0] {
        assert!(at_midpoint(length, 914_800_000.0), "rejected {length}");
    }
}

/// No room, too long, locked, no copper: each is said with its amount, nothing wrong is placed.
#[test]
fn nets_that_cannot_be_helped_are_reported() {
    let cp = ConstClearance(CL);
    let mut w = World::new(MM);
    // net 1: a short track boxed in by locked walls of other nets 0.45 mm away on both sides
    let boxed = w.insert(track((0, 0), (3 * MM, 0), 1, false));
    w.insert(track(
        (-MM, 45 * MM / 100),
        (4 * MM, 45 * MM / 100),
        8,
        true,
    ));
    w.insert(track(
        (-MM, -45 * MM / 100),
        (4 * MM, -45 * MM / 100),
        9,
        true,
    ));
    // net 2: longer than its window
    let long = w.insert(track((0, 10 * MM), (30 * MM, 10 * MM), 2, false));
    // net 3: only a locked track
    let locked = w.insert(track((0, 20 * MM), (10 * MM, 20 * MM), 3, true));
    let jobs = [
        job(&w, 1, 10 * MM, 11 * MM),
        job(&w, 2, 20 * MM, 25 * MM),
        job(&w, 3, 20 * MM, 25 * MM),
        // net 4 has no copper at all
        TuneJob {
            net: NetId(4),
            length: 0.0,
            min: (5 * MM) as f64,
            max: (6 * MM) as f64,
        },
    ];
    let r = auto_tune(&w, &cp, &jobs, &settings);
    let after = apply(&w, &r.tx);
    let missing = (10 * MM) as f64 - net_length(&after, 1);
    assert_eq!(r.nets[0].patterns, 0);
    assert_eq!(after.get(boxed), w.get(boxed));
    assert!((missing - 700_000_000.0).abs() <= 1.0);
    match r.nets[0].state {
        // A sum of a few integer segments permits at most one unit of f64 rounding.
        NetState::Short(m) => assert!(
            (m - missing).abs() <= 1.0,
            "missing {m}, copper deficit {missing}"
        ),
        s => panic!("boxed net: {s:?}"),
    }
    assert_eq!(r.nets[1].state, NetState::Long((5 * MM) as f64));
    assert_eq!(r.nets[2].state, NetState::NoTrack);
    assert_eq!(r.nets[3].state, NetState::NoTrack);
    assert_eq!(violations(&after, &cp), 0);
    for id in [long, locked] {
        assert!(after.get(id).is_some());
    }
}

/// A later net sees the pattern of an earlier one: two tracks 1 mm apart both get their length
/// without colliding with each other.
#[test]
fn later_nets_see_the_patterns_of_earlier_ones() {
    let cp = ConstClearance(CL);
    let mut w = World::new(MM);
    w.insert(track((0, 0), (20 * MM, 0), 1, false));
    w.insert(track((0, MM), (20 * MM, MM), 2, false));
    let jobs = [
        job(&w, 1, 24 * MM, 24 * MM + MM / 2),
        job(&w, 2, 24 * MM, 24 * MM + MM / 2),
    ];
    let r = auto_tune(&w, &cp, &jobs, &settings);
    assert_eq!(r.nets[0].state, NetState::Inside);
    assert_eq!(r.nets[1].state, NetState::Inside, "{:?}", r.nets[1]);
    let after = apply(&w, &r.tx);
    assert_eq!(
        violations(&after, &cp),
        0,
        "the two patterns keep their clearance"
    );
    let ids: Vec<ItemId> = after.iter().map(|i| i.id).collect();
    assert!(ids.len() > 6);
}
