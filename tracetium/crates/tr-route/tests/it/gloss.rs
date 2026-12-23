//! Gloss and retrace of placed copper (DESIGN.md §3.99).

use tr_route::gen::{dense_two_layer, DenseBoardSpec, Rng, MM};
use tr_route::geom::{path_length, Pt};
use tr_route::gloss::{
    gloss, retrace, sections, Effort, GlossSettings, RetraceNote, Skip, WidthTarget,
};
use tr_route::item::{ConstClearance, Item, ItemId, NetId, Shape};
use tr_route::line::CornerMode;
use tr_route::router::{RouteMode, RouteSettings, Router, Transaction};
use tr_route::world::World;

const CL: i64 = MM / 8;
const W: i64 = MM / 5;

fn track(a: (i64, i64), b: (i64, i64), net: u64, width: i64, locked: bool) -> Item {
    Item {
        id: 0,
        net: NetId(net),
        shape: Shape::Track {
            a: Pt::new(a.0, a.1),
            b: Pt::new(b.0, b.1),
            width,
            layer: 0,
        },
        locked,
    }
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

fn chain(w: &mut World, pts: &[(i64, i64)], net: u64) -> Vec<ItemId> {
    pts.windows(2)
        .map(|p| w.insert(track(p[0], p[1], net, W, false)))
        .collect()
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

fn no_pair(_: NetId) -> bool {
    false
}

fn added_path(t: &Transaction) -> Vec<Pt> {
    let mut out = Vec::new();
    for it in &t.added {
        if let Shape::Track { a, b, .. } = it.shape {
            if out.is_empty() {
                out.push(a);
            }
            assert_eq!(*out.last().unwrap(), a, "added copper is one run");
            out.push(b);
        }
    }
    out
}

/// A detour (up, along, down) between two fixed ends becomes the straight track; the ends and
/// the copper outside the selection do not move.
#[test]
fn a_free_detour_becomes_the_direct_track() {
    let cp = ConstClearance(CL);
    let mut w = World::new(MM);
    let ids = chain(
        &mut w,
        &[
            (0, 0),
            (2 * MM, 0),
            (4 * MM, 2 * MM),
            (8 * MM, 2 * MM),
            (10 * MM, 0),
            (12 * MM, 0),
        ],
        1,
    );
    // select the three middle tracks only: (2,0) and (10,0) are the fixed ends
    let r = gloss(&w, &cp, &ids[1..4], &GlossSettings::default(), &no_pair);
    assert_eq!(r.changed(), 1);
    assert_eq!(r.tx.removed, ids[1..4].to_vec());
    assert_eq!(
        added_path(&r.tx),
        vec![Pt::new(2 * MM, 0), Pt::new(10 * MM, 0)]
    );
    let s = &r.sections[0];
    assert!(s.after < s.before && s.corners_before == 2 && s.corners_after == 0);
    assert_eq!(s.width_after, W);
    let after = apply(&w, &r.tx);
    assert_eq!(violations(&after, &cp), 0);
    assert!(after.get(ids[0]).is_some() && after.get(ids[4]).is_some());
    // glossing the result again changes nothing
    let new: Vec<ItemId> = after
        .iter()
        .filter(|i| i.net == NetId(1))
        .map(|i| i.id)
        .collect();
    let again = gloss(&after, &cp, &new, &GlossSettings::default(), &no_pair);
    assert_eq!(again.changed(), 0);
    assert!(again.tx.added.is_empty() && again.tx.removed.is_empty());
}

/// An obstacle in the pocket of the detour: the result is shorter than the detour, clean, and
/// not the straight line (that would cross the obstacle). Weak effort stays on the old side.
#[test]
fn an_obstacle_in_the_pocket_is_kept_clear() {
    let cp = ConstClearance(CL);
    let mut w = World::new(MM);
    let ids = chain(
        &mut w,
        &[
            (0, 0),
            (2 * MM, 0),
            (5 * MM, 3 * MM),
            (9 * MM, 3 * MM),
            (12 * MM, 0),
            (14 * MM, 0),
        ],
        1,
    );
    let other = w.insert(via((7 * MM, 0), 2));
    // Weak (corner cutting along the old path) finds nothing shorter here: every cut is as long
    // as the trapezoid it replaces or crosses the via – the section stays as it is
    let weak = gloss(
        &w,
        &cp,
        &ids,
        &GlossSettings {
            effort: Effort::Weak,
            ..GlossSettings::default()
        },
        &no_pair,
    );
    assert_eq!(weak.changed(), 0);
    assert!(weak.tx.added.is_empty() && weak.tx.removed.is_empty());
    // Strong walks around the via: shorter, hugging it at the clearance, clean
    let r = gloss(&w, &cp, &ids, &GlossSettings::default(), &no_pair);
    assert_eq!(r.changed(), 1);
    let s = &r.sections[0];
    assert!(
        s.after + (MM as f64) < s.before,
        "shorter by more than 1 mm"
    );
    let p = added_path(&r.tx);
    assert_eq!(p[0], Pt::new(0, 0));
    assert_eq!(*p.last().unwrap(), Pt::new(14 * MM, 0));
    assert!(p.len() > 2, "not the straight line through the via");
    let top = p.iter().map(|q| q.y.abs()).max().unwrap();
    assert!(
        top < MM,
        "the route hugs the via instead of the old 3 mm plateau: {p:?}"
    );
    let after = apply(&w, &r.tx);
    assert_eq!(violations(&after, &cp), 0);
    assert!(after.get(other).is_some());
}

/// What is skipped, and where sections end: locked tracks, pairs, tracks off the 45° raster,
/// a via in the run, a branch on the inside of a track.
#[test]
fn skipped_items_and_section_ends() {
    let cp = ConstClearance(CL);
    let mut w = World::new(MM);
    let a = chain(
        &mut w,
        &[(0, 0), (2 * MM, 2 * MM), (4 * MM, 0), (6 * MM, 0)],
        1,
    );
    let locked = w.insert(track((6 * MM, 0), (8 * MM, 2 * MM), 1, W, true));
    let odd = w.insert(track((8 * MM, 2 * MM), (11 * MM, 3 * MM), 1, W, false));
    let pair = chain(
        &mut w,
        &[(0, 10 * MM), (2 * MM, 12 * MM), (4 * MM, 10 * MM)],
        7,
    );
    let v = w.insert(via((0, 20 * MM), 3));
    // a run through a via: two sections
    let b = chain(
        &mut w,
        &[(-4 * MM, 20 * MM), (-2 * MM, 22 * MM), (0, 20 * MM)],
        3,
    );
    let c = chain(
        &mut w,
        &[(0, 20 * MM), (2 * MM, 22 * MM), (4 * MM, 20 * MM)],
        3,
    );
    // a branch on the inside of a track
    let d = chain(
        &mut w,
        &[(0, 30 * MM), (2 * MM, 32 * MM), (6 * MM, 32 * MM)],
        4,
    );
    let stub = w.insert(track((4 * MM, 32 * MM), (4 * MM, 35 * MM), 4, W, false));
    let mut given: Vec<ItemId> = Vec::new();
    for g in [&a, &pair, &b, &c, &d] {
        given.extend(g.iter().copied());
    }
    given.extend([locked, odd, v]);
    let is_pair = |n: NetId| n == NetId(7);
    let (secs, skipped) = sections(&w, &given, true, &is_pair);
    let why = |id: ItemId| skipped.iter().find(|s| s.0 == id).map(|s| s.1);
    assert_eq!(why(locked), Some(Skip::Immovable));
    assert_eq!(why(odd), Some(Skip::NotOctilinear));
    assert_eq!(why(v), Some(Skip::NotTrack));
    assert!(pair.iter().all(|id| why(*id) == Some(Skip::Pair)));
    assert_eq!(why(d[1]), Some(Skip::Branch));
    let of = |ids: &[ItemId]| secs.iter().find(|s| s.ids == ids).is_some();
    assert!(of(&a), "the run up to the locked track: {secs:?}");
    assert!(of(&b) && of(&c), "the via ends a section");
    assert!(
        of(&d[..1]),
        "the track before the branch is its own section"
    );
    assert_eq!(secs.len(), 4);
    // retrace takes tracks at any angle
    let (secs, skipped) = sections(&w, &[odd], false, &is_pair);
    assert!(skipped.is_empty() && secs.len() == 1);
    // gloss leaves the skipped copper alone and the via connected
    let r = gloss(&w, &cp, &given, &GlossSettings::default(), &is_pair);
    let after = apply(&w, &r.tx);
    for id in [locked, odd, v, stub, d[1], pair[0], pair[1]] {
        assert!(after.get(id).is_some(), "item {id} stays");
    }
    // both sections at the via still end on it
    let ends_at_via = after
        .iter()
        .filter(|i| {
            i.net == NetId(3)
                && matches!(i.shape, Shape::Track { a, b, .. } if a == Pt::new(0, 20 * MM) || b == Pt::new(0, 20 * MM))
        })
        .count();
    assert_eq!(ends_at_via, 2);
}

/// Retrace: the preferred width where it fits, the largest fitting width between two
/// neighbours, nothing when not even the minimum fits; narrowing always applies.
#[test]
fn retrace_gives_the_largest_width_that_fits() {
    let cp = ConstClearance(CL);
    let um = MM / 1000;
    let mut w = World::new(MM);
    // free track
    let free = chain(&mut w, &[(0, 0), (10 * MM, 0)], 1);
    // a track between two neighbours 0.5 mm away (centre to centre), all 0.1 mm wide:
    // room for width w: 0.5 − 0.05 − w/2 ≥ 0.125 (+ 3 nm margin) → w ≤ 0.65 mm − margin
    let mid = chain(&mut w, &[(0, 10 * MM), (10 * MM, 10 * MM)], 2);
    w.insert(track(
        (0, 10 * MM + MM / 2),
        (10 * MM, 10 * MM + MM / 2),
        3,
        MM / 10,
        false,
    ));
    w.insert(track(
        (0, 10 * MM - MM / 2),
        (10 * MM, 10 * MM - MM / 2),
        4,
        MM / 10,
        false,
    ));
    // a track squeezed at the clearance already: nothing wider fits
    let tight = chain(&mut w, &[(0, 20 * MM), (10 * MM, 20 * MM)], 5);
    w.insert(track(
        (0, 20 * MM + W + CL + 10),
        (10 * MM, 20 * MM + W + CL + 10),
        6,
        W,
        false,
    ));
    let want =
        |target: i64, min: i64| move |_: NetId, _: u8, _: i64| Some(WidthTarget { min, target });
    let r = retrace(&w, &cp, &free, &want(MM / 2, MM / 10), &no_pair);
    assert_eq!(r.sections[0].width_after, MM / 2);
    assert_eq!(r.sections[0].note, None);
    assert_eq!(violations(&apply(&w, &r.tx), &cp), 0);
    let r = retrace(&w, &cp, &mid, &want(MM, MM / 10), &no_pair);
    let got = r.sections[0].width_after;
    assert_eq!(r.sections[0].note, Some(RetraceNote::Reduced));
    assert!(
        got <= 650 * um && got >= 648 * um && got % um == 0,
        "largest fitting width on the 1 µm grid: {got}"
    );
    assert_eq!(violations(&apply(&w, &r.tx), &cp), 0);
    let r = retrace(&w, &cp, &tight, &want(MM / 2, W), &no_pair);
    assert!(!r.sections[0].changed);
    assert_eq!(r.sections[0].note, Some(RetraceNote::NoRoom));
    assert!(r.tx.added.is_empty());
    // narrower always applies
    let r = retrace(&w, &cp, &tight, &want(MM / 10, MM / 10), &no_pair);
    assert_eq!(r.sections[0].width_after, MM / 10);
    // no rule: kept, said
    let none = |_: NetId, _: u8, _: i64| None;
    let r = retrace(&w, &cp, &free, &none, &no_pair);
    assert_eq!(r.sections[0].note, Some(RetraceNote::NoRule));
    assert!(!r.sections[0].changed);
    // already at the target: nothing to do
    let r = retrace(&w, &cp, &free, &want(W, MM / 10), &no_pair);
    assert!(!r.sections[0].changed && r.tx.added.is_empty());
}

/// Routes laid by the walkaround router on the dense board, then glossed: never longer, ends
/// unmoved, the board stays clean, and a second gloss of the result changes nothing.
#[test]
fn glossed_router_output_is_shorter_or_equal_clean_and_stable() {
    let base = dense_two_layer(&DenseBoardSpec {
        pads: 60,
        ..DenseBoardSpec::default()
    });
    let cp = ConstClearance(CL);
    assert_eq!(violations(&base, &cp), 0);
    let (mut routes, mut improved, mut saved) = (0, 0, 0.0);
    for seed in 0..200u64 {
        let mut rng = Rng::new(seed);
        let p0 = Pt::new(rng.range(2 * MM, 38 * MM), rng.range(2 * MM, 38 * MM));
        let layer = (rng.next_u64() % 2) as u8;
        let net = NetId(10_000 + seed);
        let mut r = Router::new(
            &base,
            &cp,
            RouteSettings {
                mode: RouteMode::Walkaround,
                corner: CornerMode::Mitred45 {
                    diagonal_first: seed.is_multiple_of(2),
                },
                width: W,
                // a raw walk: the gloss has something to do
                optimize: false,
                ..RouteSettings::default()
            },
        );
        if r.start(p0, layer, net).is_err() {
            continue;
        }
        let c = Pt::new(
            (p0.x + rng.range(-8 * MM, 8 * MM)).clamp(MM, 39 * MM),
            (p0.y + rng.range(-8 * MM, 8 * MM)).clamp(MM, 39 * MM),
        );
        let mut pv = r.update(c).unwrap();
        while !r.is_settled() {
            pv = r.update(c).unwrap();
        }
        if !pv.reached || pv.items.len() < 2 {
            continue;
        }
        let Ok(tx) = r.commit() else { continue };
        let mut w = base.clone();
        let ids: Vec<ItemId> = tx.added.iter().map(|it| w.insert(it.clone())).collect();
        if violations(&w, &cp) > 0 {
            continue;
        }
        routes += 1;
        let before: f64 = tx
            .added
            .iter()
            .map(|it| match it.shape {
                Shape::Track { a, b, .. } => path_length(&[a, b]),
                _ => 0.0,
            })
            .sum();
        let g = gloss(&w, &cp, &ids, &GlossSettings::default(), &no_pair);
        let after = apply(&w, &g.tx);
        assert_eq!(
            violations(&after, &cp),
            0,
            "seed {seed}: gloss made a violation"
        );
        let net_len = |w: &World| -> f64 {
            w.iter()
                .filter(|i| i.net == net)
                .map(|i| match i.shape {
                    Shape::Track { a, b, .. } => path_length(&[a, b]),
                    _ => 0.0,
                })
                .sum()
        };
        let l1 = net_len(&after);
        assert!(l1 <= before + 1.0, "seed {seed}: longer after gloss");
        // the two ends of the route still carry copper
        let touches = |w: &World, p: Pt| {
            w.iter().any(|i| {
                i.net == net && matches!(i.shape, Shape::Track { a, b, .. } if a == p || b == p)
            })
        };
        let (Shape::Track { a: s0, .. }, Shape::Track { b: e0, .. }) = (
            tx.added[0].shape.clone(),
            tx.added.last().unwrap().shape.clone(),
        ) else {
            unreachable!()
        };
        assert!(
            touches(&after, s0) && touches(&after, e0),
            "seed {seed}: an end moved"
        );
        if g.changed() > 0 {
            improved += 1;
            saved += before - l1;
        }
        let ids2: Vec<ItemId> = after
            .iter()
            .filter(|i| i.net == net)
            .map(|i| i.id)
            .collect();
        let g2 = gloss(&after, &cp, &ids2, &GlossSettings::default(), &no_pair);
        assert_eq!(
            g2.changed(),
            0,
            "seed {seed}: the second gloss still changes something"
        );
    }
    eprintln!(
        "gloss: {routes} routes, {improved} improved, {:.3} mm saved",
        saved / MM as f64
    );
    assert!(
        routes >= 40 && improved >= 10,
        "the board must exercise the gloss"
    );
}

/// Copper on the editor's file grid: the ends of 45° tracks are a few nanometres off the exact
/// diagonal. Such a run is glossed like an exact one and the result has no nanometre jogs.
#[test]
fn tracks_a_few_nanometres_off_the_raster_are_glossed_without_jogs() {
    let cp = ConstClearance(CL);
    let nm = MM / 1_000_000;
    let mut w = World::new(MM);
    // the detour of the first test with every point moved by up to 2 nm
    let ids = chain(
        &mut w,
        &[
            (0, 0),
            (2 * MM + nm, -nm),
            (4 * MM - 2 * nm, 2 * MM + nm),
            (8 * MM + nm, 2 * MM - nm),
            (10 * MM - nm, 2 * nm),
            (12 * MM, 0),
        ],
        1,
    );
    let (secs, skipped) = sections(&w, &ids, true, &no_pair);
    assert!(skipped.is_empty(), "{skipped:?}");
    assert_eq!(secs.len(), 1);
    let r = gloss(&w, &cp, &ids[1..4], &GlossSettings::default(), &no_pair);
    assert_eq!(r.changed(), 1);
    let p = added_path(&r.tx);
    assert_eq!(
        p,
        vec![Pt::new(2 * MM + nm, -nm), Pt::new(10 * MM - nm, 2 * nm)],
        "one track between the fixed ends, no jog"
    );
    // a track 1 µm off over 2 mm is not on the raster
    let odd = w.insert(track(
        (0, 5 * MM),
        (2 * MM, 5 * MM + MM / 1000),
        2,
        W,
        false,
    ));
    let (_, skipped) = sections(&w, &[odd], true, &no_pair);
    assert_eq!(skipped, vec![(odd, Skip::NotOctilinear)]);
}

/// Copper without a net: touching is its only connection, so the tracks that continue a run
/// beyond its fixed ends do not block the new copper (they would, as "another net").
#[test]
fn a_run_without_a_net_is_glossed_between_its_touching_neighbours() {
    let cp = ConstClearance(CL);
    let none = tr_route::item::NO_NET.0;
    let mut w = World::new(MM);
    let ids = chain(
        &mut w,
        &[
            (0, 0),
            (2 * MM, 0),
            (4 * MM, 2 * MM),
            (8 * MM, 2 * MM),
            (10 * MM, 0),
            (12 * MM, 0),
        ],
        none,
    );
    // another no-net track nearby (not touching the run)
    let far = w.insert(track((5 * MM, MM), (7 * MM, MM), none, W, false));
    let r = gloss(&w, &cp, &ids[1..4], &GlossSettings::default(), &no_pair);
    assert_eq!(r.changed(), 1);
    let p = added_path(&r.tx);
    assert_eq!(p[0], Pt::new(2 * MM, 0));
    assert_eq!(*p.last().unwrap(), Pt::new(10 * MM, 0));
    // 1 mm centre distance to the other track leaves 0.8 mm: the straight line is clean
    assert_eq!(p.len(), 2);
    let after = apply(&w, &r.tx);
    assert!(after.get(far).is_some());
    // retrace widens it although the neighbours touch its ends
    let want = |_: NetId, _: u8, _: i64| {
        Some(WidthTarget {
            min: W,
            target: 2 * W,
        })
    };
    let r = retrace(&w, &cp, &ids[1..4], &want, &no_pair);
    assert_eq!(r.changed(), 1);
    assert_eq!(r.sections[0].width_after, 2 * W);
}

/// What Place › Line leaves on a board with a file grid: a jog of a few nanometres between two
/// tracks. With the tracks on both sides given, the jog joins the run and goes with it.
#[test]
fn nanometre_jogs_between_given_tracks_join_the_run() {
    let cp = ConstClearance(CL);
    let j = MM / 1_000_000 * 3; // 3 nm
    let mut w = World::new(MM);
    let a = w.insert(track((0, 0), (2 * MM, 0), 1, W, false));
    let b = w.insert(track((2 * MM, 0), (4 * MM, 2 * MM), 1, W, false));
    let c = w.insert(track((4 * MM, 2 * MM), (8 * MM, 2 * MM), 1, W, false));
    let jog = w.insert(track((8 * MM, 2 * MM), (8 * MM, 2 * MM + j), 1, W, false));
    let d = w.insert(track((8 * MM, 2 * MM + j), (10 * MM, j), 1, W, false));
    let e = w.insert(track((10 * MM, j), (12 * MM, j), 1, W, false));
    let (secs, skipped) = sections(&w, &[b, c, d], true, &no_pair);
    assert!(skipped.is_empty());
    assert_eq!(secs.len(), 1);
    assert_eq!(secs[0].ids, vec![b, c, jog, d]);
    let r = gloss(&w, &cp, &[b, c, d], &GlossSettings::default(), &no_pair);
    assert_eq!(r.changed(), 1);
    assert_eq!(r.tx.removed, vec![b, c, jog, d]);
    assert_eq!(
        added_path(&r.tx),
        vec![Pt::new(2 * MM, 0), Pt::new(10 * MM, j)],
        "one track between the ends that were not given"
    );
    assert_eq!(
        (r.sections[0].corners_before, r.sections[0].corners_after),
        (2, 0),
        "the jog is not a corner"
    );
    let after = apply(&w, &r.tx);
    assert!(after.get(a).is_some() && after.get(e).is_some());
    // a jog next to only ONE given track is not taken
    let (secs, _) = sections(&w, &[c], true, &no_pair);
    assert_eq!(secs[0].ids, vec![c]);
}
