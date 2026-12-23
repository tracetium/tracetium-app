//! Regression: many remove+insert cycles on bulk-loaded per-layer trees.
//! rstar 0.13.0 panicked here at move #1525; 0.12.2 is fine.
use tr_geom::board::translate;
use tr_geom::index::ObjId;
use tr_geom::shape::UM;
use tr_geom::synth::{generate, GenSpec};

#[test]
fn index_survives_many_moves_and_stays_consistent() {
    let mut b = generate(&GenSpec::budget()).geom();
    let ids: Vec<ObjId> = b.iter().map(|o| o.id).collect();
    for i in 0..4000 {
        let id = ids[(i * 7919) % ids.len()];
        let s = translate(b.get(id).unwrap().shape(), 137 * UM, -91 * UM);
        b.set_shape(id, s);
    }
    // every object is found at its own bbox on all its layers, exactly once
    for o in b.iter() {
        for p in &o.parts {
            let bb = p.core.bbox();
            for l in p.layers.iter() {
                let hits = b.index.query_box(l, bb).filter(|x| *x == o.id).count();
                assert_eq!(hits, 1, "obj {} layer {l}", o.id);
            }
        }
    }
}

/// Random insert / remove / update walks on bulk-loaded and incrementally
/// built per-layer trees, checked against a brute-force list after every
/// step batch (box queries, point queries, nearest). Guards the rstar
/// upgrade (0.12.2 → 0.14.0, run 28): 0.13.0 corrupted its tree on
/// insert-after-remove.
#[test]
fn random_walks_match_brute_force() {
    use std::collections::BTreeMap;
    use tr_geom::index::{LayerMask, Placement, SpatialIndex};
    use tr_geom::shape::{BBox, Pt, MM};
    use tr_geom::synth::Rng;
    let rand_box = |r: &mut Rng| {
        let (x, y) = (r.range(0, 100 * MM), r.range(0, 100 * MM));
        let (w, h) = (r.range(0, 3 * MM), r.range(0, 3 * MM));
        BBox {
            min: Pt::new(x, y),
            max: Pt::new(x + w, y + h),
        }
    };
    let rand_place = |r: &mut Rng| {
        // (one bbox per layer: a placement lists each layer at most once)
        let l = r.range(0, 3) as u8;
        let mut v = vec![(LayerMask::single(l), rand_box(r))];
        if r.range(0, 3) == 0 {
            v.push((LayerMask(if l < 2 { 0b1100 } else { 0b0011 }), rand_box(r)));
        }
        Placement(v)
    };
    for seed in 0..6u64 {
        let mut r = Rng::new(1000 + seed);
        let mut truth: BTreeMap<u64, Placement> = BTreeMap::new();
        for id in 0..3000u64 {
            truth.insert(id, rand_place(&mut r));
        }
        let mut ix = if seed % 2 == 0 {
            SpatialIndex::bulk(4, truth.iter().map(|(k, v)| (*k, v.clone())))
        } else {
            let mut ix = SpatialIndex::new(4);
            for (k, v) in &truth {
                ix.insert(*k, v.clone());
            }
            ix
        };
        let mut next = 3000u64;
        for step in 0..20_000 {
            match r.range(0, 9) {
                0..=2 => {
                    let p = rand_place(&mut r);
                    ix.insert(next, p.clone());
                    truth.insert(next, p);
                    next += 1;
                }
                3..=5 if !truth.is_empty() => {
                    let k = *truth
                        .keys()
                        .nth(r.range(0, truth.len() as i64 - 1) as usize)
                        .unwrap();
                    assert!(ix.remove(k), "seed {seed} step {step}: remove {k}");
                    truth.remove(&k);
                }
                _ if !truth.is_empty() => {
                    let k = *truth
                        .keys()
                        .nth(r.range(0, truth.len() as i64 - 1) as usize)
                        .unwrap();
                    let p = rand_place(&mut r);
                    ix.update(k, p.clone());
                    truth.insert(k, p);
                }
                _ => {}
            }
            if step % 2000 == 1999 {
                assert_eq!(ix.len(), truth.len());
                for _ in 0..50 {
                    let q = rand_box(&mut r);
                    let l = r.range(0, 3) as u8;
                    let mut got: Vec<u64> = ix.query_box(l, q).collect();
                    got.sort_unstable();
                    let want: Vec<u64> = truth
                        .iter()
                        .filter(|(_, p)| p.0.iter().any(|(m, b)| m.has(l) && b.intersects(&q)))
                        .map(|(k, _)| *k)
                        .collect();
                    assert_eq!(got, want, "seed {seed} step {step} layer {l}");
                    let p = q.min;
                    let d2 = |b: &BBox| {
                        let dx = (b.min.x - p.x).max(0).max(p.x - b.max.x) as f64;
                        let dy = (b.min.y - p.y).max(0).max(p.y - b.max.y) as f64;
                        dx * dx + dy * dy
                    };
                    let best = truth
                        .values()
                        .flat_map(|p| p.0.iter())
                        .filter(|(m, _)| m.has(l))
                        .map(|(_, b)| d2(b))
                        .fold(f64::INFINITY, f64::min);
                    let near = ix
                        .nearest_iter(l, p)
                        .next()
                        .map(|x| x.1)
                        .unwrap_or(f64::INFINITY);
                    assert_eq!(near, best, "seed {seed} step {step}: nearest");
                }
            }
        }
    }
}
