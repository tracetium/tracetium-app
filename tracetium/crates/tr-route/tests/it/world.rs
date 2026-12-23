//! `World` (shared base + delta) against a naive model: random inserts / removals /
//! replacements on a family of clones; every clone must answer `get`, `iter`, `len` and
//! `query_bbox` exactly like a plain map of its own items, and clones never see each other's
//! edits. Plus: cloning an imported board is O(delta).

use crate::perf;
use std::collections::BTreeMap;

use tr_route::gen::{dense_two_layer, DenseBoardSpec, Rng, MM};
use tr_route::geom::{BBox, Pt};
use tr_route::item::{net_of, Item, ItemId, Shape};
use tr_route::world::World;

fn track(rng: &mut Rng, id: ItemId) -> Item {
    let a = Pt::new(rng.range(0, 30 * MM), rng.range(0, 30 * MM));
    let b = Pt::new(
        a.x + rng.range(-5 * MM, 5 * MM),
        a.y + rng.range(-5 * MM, 5 * MM),
    );
    Item {
        id,
        net: net_of(None),
        shape: Shape::Track {
            a,
            b,
            width: MM / 5,
            layer: rng.range(0, 2) as u8,
        },
        locked: false,
    }
}

fn check(w: &World, m: &BTreeMap<ItemId, Item>, rng: &mut Rng) {
    assert_eq!(w.len(), m.len());
    let ids: Vec<ItemId> = w.iter().map(|it| it.id).collect();
    assert_eq!(ids, m.keys().copied().collect::<Vec<_>>());
    for (id, it) in m {
        assert_eq!(w.get(*id), Some(it));
    }
    for _ in 0..5 {
        let p = Pt::new(rng.range(-2 * MM, 32 * MM), rng.range(-2 * MM, 32 * MM));
        let s = rng.range(0, 12 * MM);
        let b = BBox::of_points(p, Pt::new(p.x + s, p.y + s));
        assert_query(&w.query_bbox(&b), m, &b, "query_bbox");
        assert_query(&visited(w, &b), m, &b, "any_in_bbox");
    }
}

/// Run 80: a box query answers every item whose copper reaches into the box and nothing whose
/// bounding box misses it (ascending, no duplicates). Slanted long tracks are indexed by the
/// cells their copper touches, so an item whose box only grazes the query may be left out.
fn assert_query(got: &[ItemId], m: &BTreeMap<ItemId, Item>, b: &BBox, what: &str) {
    assert!(
        got.windows(2).all(|w| w[0] < w[1]),
        "{what}: not ascending / unique"
    );
    for id in got {
        assert!(
            m[id].bbox().intersects(b),
            "{what}: {id} outside its box, {b:?}"
        );
    }
    for it in m.values() {
        if copper_in(it, b) {
            assert!(got.contains(&it.id), "{what}: {} missed, {b:?}", it.id);
        }
    }
}

/// The item's copper reaches into `b` (with a few nm to spare for rounding).
fn copper_in(it: &Item, b: &BBox) -> bool {
    let (a, c) = it.spine();
    let hw = it.half_width() as f64;
    let inside = |p: Pt| p.x >= b.min.x && p.x <= b.max.x && p.y >= b.min.y && p.y <= b.max.y;
    if inside(a) || inside(c) {
        return true;
    }
    let corners = [
        b.min,
        Pt::new(b.max.x, b.min.y),
        b.max,
        Pt::new(b.min.x, b.max.y),
    ];
    let mut d = f64::INFINITY;
    for i in 0..4 {
        let (p, q) = (corners[i], corners[(i + 1) % 4]);
        d = d.min(tr_route::geom::dist_seg_seg(a, c, p, q));
    }
    d < hw - 4.0
}

/// Run 65: the ids `World::any_in_bbox` hands to its test when no test passes – each live
/// item intersecting the box exactly once (ascending after sorting, no duplicates).
fn visited(w: &World, b: &BBox) -> Vec<ItemId> {
    let mut v = Vec::new();
    assert!(!w.any_in_bbox(b, &mut |it| {
        v.push(it.id);
        false
    }));
    let n = v.len();
    v.sort_unstable();
    v.dedup();
    assert_eq!(v.len(), n, "an item tested twice");
    v
}

#[test]
fn clones_behave_like_independent_maps() {
    let mut rng = Rng::new(42);
    let mut worlds: Vec<(World, BTreeMap<ItemId, Item>)> = vec![(World::new(MM), BTreeMap::new())];
    for step in 0..6000 {
        let k = rng.range(0, worlds.len() as i64) as usize;
        let op = rng.range(0, 100);
        if op < 3 && worlds.len() < 6 {
            let c = worlds[k].clone();
            worlds.push(c);
            continue;
        }
        if op < 5 && worlds.len() > 1 {
            worlds.swap_remove(k); // drop a clone: the others may fold into an unshared base
            continue;
        }
        let (w, m) = &mut worlds[k];
        if op < 60 || m.is_empty() {
            let id = w.insert(track(&mut rng, 0));
            m.insert(id, w.get(id).unwrap().clone());
        } else if op < 85 {
            let ids: Vec<ItemId> = m.keys().copied().collect();
            let id = ids[rng.range(0, ids.len() as i64) as usize];
            assert_eq!(w.remove(id).as_ref(), m.get(&id));
            m.remove(&id);
            assert!(w.remove(id).is_none());
        } else {
            // replace an existing id
            let ids: Vec<ItemId> = m.keys().copied().collect();
            let id = ids[rng.range(0, ids.len() as i64) as usize];
            let it = track(&mut rng, id);
            assert_eq!(w.insert(it.clone()), id);
            m.insert(id, it);
        }
        if step % 50 == 0 {
            for (w, m) in &worlds {
                check(w, m, &mut rng);
            }
        }
    }
    for (w, m) in &worlds {
        check(w, m, &mut rng);
    }
}

#[test]
fn timing_imported_board_clones_cheaply() {
    let w = dense_two_layer(&DenseBoardSpec {
        size: 100 * MM,
        pitch: MM / 2,
        ..DenseBoardSpec::default()
    });
    let n = w.len();
    let t = std::time::Instant::now();
    let mut copies = Vec::new();
    for _ in 0..100 {
        copies.push(w.clone());
    }
    let us = t.elapsed().as_secs_f64() * 1e6 / 100.0;
    eprintln!("{n} items: clone {us:.1} µs");
    assert!(n > 3000);
    if !cfg!(debug_assertions) {
        assert!(us < perf::slacked(200.0), "clone {us:.1} µs");
    }
    // a clone's edits stay private
    let mut c = copies.pop().unwrap();
    let first = w.iter().next().unwrap().id;
    c.remove(first);
    assert!(w.get(first).is_some() && c.get(first).is_none());
    assert_eq!(c.len() + 1, w.len());
}

#[test]
fn world_is_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<World>();
}

/// Run 60: `colliding_kept` (filter before the exact test) and the box prefilters of
/// `collides` / `seg_seg_dist_ge` give exactly the old answers.
#[test]
fn colliding_kept_and_box_prefilters_match_the_exact_tests() {
    use tr_route::geom::{dist_seg_seg, seg_seg_dist_ge};
    use tr_route::item::ConstClearance;
    use tr_route::world::Obstacles;
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(MM / 5);
    let mut rng = Rng::new(60);
    let keep = |it: &Item| matches!(it.shape, Shape::Via { .. }) || it.locked;
    for i in 0..400 {
        let probe = track(&mut rng, 1 << 40 | i);
        let mut old = w.colliding(&probe, &cp);
        old.retain(|id| keep(w.get(*id).unwrap()));
        assert_eq!(Obstacles::colliding_kept(&w, &probe, &cp, &keep), old);
        // run 65: the existence tests
        assert_eq!(
            Obstacles::clear_kept(&w, &probe, &cp, &keep),
            old.is_empty()
        );
        assert_eq!(w.is_clear(&probe, &cp), w.colliding(&probe, &cp).is_empty());
        let all: Vec<_> = w
            .query_bbox(&probe.bbox().inflate(MM / 5))
            .into_iter()
            .filter(|id| {
                w.get(*id).unwrap().gap_to(&probe) < (MM / 5) as f64
                    && w.get(*id).unwrap().shares_layer(&probe)
            })
            .collect();
        assert_eq!(w.colliding(&probe, &cp), all);
    }
    for _ in 0..20_000 {
        let p = |rng: &mut Rng| Pt::new(rng.range(0, 3 * MM), rng.range(0, 3 * MM));
        let (a, b, c, d) = (p(&mut rng), p(&mut rng), p(&mut rng), p(&mut rng));
        let r = rng.range(0, 2 * MM) as f64;
        assert_eq!(
            seg_seg_dist_ge(a, b, c, d, r),
            dist_seg_seg(a, b, c, d) >= r
        );
    }
}

/// Run 61: the base store answers through a flat cell array after enough queries since its
/// last change. Queries before and after it is built, and after further edits of an
/// unshared base (which drop the flat copy), match the naive model; boxes reaching past
/// the occupied cells (negative coordinates, far outside) too.
#[test]
fn flat_base_index_matches_the_naive_queries() {
    let mut rng = Rng::new(61);
    let mut w = World::new(MM);
    let mut m = BTreeMap::new();
    for _ in 0..400 {
        let id = w.insert(track(&mut rng, 0));
        m.insert(id, w.get(id).unwrap().clone());
    }
    let query = |w: &World, m: &BTreeMap<ItemId, Item>, rng: &mut Rng| {
        let p = Pt::new(rng.range(-40 * MM, 40 * MM), rng.range(-40 * MM, 40 * MM));
        let (sx, sy) = (rng.range(0, 50 * MM), rng.range(0, 50 * MM));
        let b = BBox::of_points(p, Pt::new(p.x + sx, p.y + sy));
        assert_query(&w.query_bbox(&b), m, &b, "query_bbox");
        assert_query(&visited(w, &b), m, &b, "any_in_bbox");
    };
    for round in 0..4 {
        // a shared base (clone alive), then the unshared one edited in between
        let c = w.clone();
        for _ in 0..300 {
            query(&c, &m, &mut rng);
        }
        drop(c);
        for _ in 0..300 {
            query(&w, &m, &mut rng);
        }
        for _ in 0..(20 + 40 * round) {
            if rng.chance(50) {
                let id = w.insert(track(&mut rng, 0));
                m.insert(id, w.get(id).unwrap().clone());
            } else {
                let ids: Vec<ItemId> = m.keys().copied().collect();
                let id = ids[rng.range(0, ids.len() as i64) as usize];
                assert!(w.remove(id).is_some());
                m.remove(&id);
            }
        }
    }
}

/// Run 65: `Obstacles::clear_kept` / `is_clear` of a shove overlay (base items removed, items
/// added) equal the emptiness of its `colliding_kept` / `colliding`.
#[test]
fn overlay_existence_tests_match_the_id_lists() {
    use tr_route::item::ConstClearance;
    use tr_route::shove::Overlay;
    use tr_route::world::Obstacles;
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(MM / 5);
    let mut rng = Rng::new(65);
    let ids: Vec<ItemId> = w.iter().map(|it| it.id).collect();
    let mut ov = Overlay::new(&w);
    for _ in 0..60 {
        ov.remove(ids[rng.range(0, ids.len() as i64) as usize]);
        ov.add(track(&mut rng, 0));
    }
    let keep = |it: &Item| !it.locked;
    let (mut clear, mut blocked) = (0, 0);
    for i in 0..400 {
        let probe = track(&mut rng, 1 << 40 | i);
        let c = Obstacles::colliding_kept(&ov, &probe, &cp, &keep);
        assert_eq!(Obstacles::clear_kept(&ov, &probe, &cp, &keep), c.is_empty());
        assert_eq!(
            ov.is_clear(&probe, &cp),
            ov.colliding(&probe, &cp).is_empty()
        );
        if c.is_empty() {
            clear += 1
        } else {
            blocked += 1
        }
    }
    assert!(clear > 0 && blocked > 0, "{clear} {blocked}");
}
