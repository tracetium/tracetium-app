use crate::perf;
use std::time::Instant;

use tr_route::gen::{bus_board, BusBoardSpec, MM};
use tr_route::geom::Pt;
use tr_route::item::{ConstClearance, Item, ItemId, NetId, Shape};
use tr_route::router::{Preview, RouteMode, RouteSettings, Router, Transaction};
use tr_route::shove::{chain_of, shove, Overlay, ShoveError, ShoveSettings};
use tr_route::world::World;

fn spec() -> BusBoardSpec {
    BusBoardSpec::default()
}

fn settings(s: &BusBoardSpec) -> RouteSettings {
    RouteSettings {
        mode: RouteMode::Shove,
        width: s.width,
        ..RouteSettings::default()
    }
}

/// Apply a transaction to a copy of the board.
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

/// Board after a direct `shove` call: moved copper + the head itself (width MM/5, layer 0).
fn apply_shove(w: &World, r: &tr_route::shove::ShoveResult, head: &[Pt]) -> World {
    let mut added = r.added.clone();
    for s in head.windows(2) {
        added.push(Item {
            id: 0,
            net: HEAD_NET,
            shape: Shape::Track {
                a: s[0],
                b: s[1],
                width: MM / 5,
                layer: 0,
            },
            locked: false,
        });
    }
    apply(
        w,
        &Transaction {
            added,
            removed: r.removed.clone(),
            modified: Vec::new(),
            arcs: Vec::new(),
        },
    )
}

/// All clearance violations of a board (pairs, ascending).
fn violations(w: &World, cp: &ConstClearance) -> Vec<(ItemId, ItemId)> {
    let mut v = Vec::new();
    for it in w.iter() {
        for o in w.colliding(it, cp) {
            if it.id < o {
                v.push((it.id, o));
            }
        }
    }
    v
}

fn preview_as_txn(p: &Preview) -> Transaction {
    let mut added = p.items.clone();
    added.extend(p.changed.iter().cloned());
    Transaction {
        added,
        removed: p.removed.clone(),
        modified: Vec::new(),
        arcs: Vec::new(),
    }
}

const HEAD_NET: NetId = NetId(u64::MAX - 1);

/// Cursor path: from above the bus diving `depth` tracks deep and back, with lateral wobble.
fn dive(s: &BusBoardSpec, n: usize, max_depth: usize) -> Vec<Pt> {
    let p = s.pitch();
    (0..n)
        .map(|k| {
            let ph = k as f64 / (n - 1) as f64;
            let depth = (1.0 - (2.0 * ph - 1.0).abs()) * max_depth as f64; // 0 → max → 0
            let y = s.y_top + 2 * MM - (depth * p as f64) as i64 - 2 * MM;
            let x = 25 * MM + ((k as i64 * 7_919) % 4_000) * 1_000;
            Pt::new(x, y + MM / 2)
        })
        .collect()
}

/// Item ids of the first bus net's three segments (board ids from tr-model).
fn first_bus_chain(w: &World) -> Vec<ItemId> {
    w.iter()
        .filter(|i| matches!(i.shape, Shape::Track { layer: 0, .. }))
        .take(3)
        .map(|i| i.id)
        .collect()
}

fn anchor(s: &BusBoardSpec) -> Pt {
    Pt::new(10 * MM, s.y_top + 3 * MM)
}

#[test]
fn chain_assembles_collinear_segments() {
    let s = spec();
    let w = bus_board(&s);
    let ov = Overlay::new(&w);
    let first = first_bus_chain(&w);
    let c = chain_of(&ov, first[0]).unwrap();
    assert_eq!(c.ids, first);
    assert_eq!(c.path.len(), 4);
}

#[test]
fn head_pushes_bus_and_result_is_clean() {
    let s = spec();
    let w = bus_board(&s);
    let cp = ConstClearance(s.clearance);
    let mut r = Router::new(&w, &cp, settings(&s));
    r.start(anchor(&s), 0, HEAD_NET).unwrap();
    let tip = Pt::new(30 * MM, s.y_top - 10 * s.pitch() - s.pitch() / 2);
    let pv = r.update(tip).unwrap();
    assert_eq!(pv.shove_fallback, None);
    assert!(pv.reached);
    assert_eq!(
        pv.removed.len(),
        3 * s.tracks,
        "all 50 chains move (cascade)"
    );
    // diagnostics for the status bar: one moved chain per bus net, effort recorded
    assert_eq!(pv.shove.moved_chains, s.tracks);
    assert!(pv.shove.steps >= s.tracks, "{:?}", pv.shove);
    let after = apply(&w, &preview_as_txn(&pv));
    assert_eq!(violations(&after, &cp), vec![]);
    let t = r.commit().unwrap();
    assert_eq!(violations(&apply(&w, &t), &cp), vec![]);
}

#[test]
fn spring_back_when_head_retreats() {
    let s = spec();
    let w = bus_board(&s);
    let cp = ConstClearance(s.clearance);
    let mut r = Router::new(&w, &cp, settings(&s));
    r.start(anchor(&s), 0, HEAD_NET).unwrap();
    let deep = r.update(Pt::new(30 * MM, s.y_top - 5 * s.pitch())).unwrap();
    assert!(!deep.changed.is_empty());
    assert!(deep.shove.moved_chains > 0);
    let back = r.update(Pt::new(30 * MM, s.y_top + MM)).unwrap();
    assert!(back.changed.is_empty() && back.removed.is_empty());
    assert_eq!(back.shove.moved_chains, 0, "spring-back clears the stats");
    assert!(back.reached);
}

#[test]
fn shove_is_deterministic() {
    let s = spec();
    let w = bus_board(&s);
    let cp = ConstClearance(s.clearance);
    let run = || {
        let mut r = Router::new(&w, &cp, settings(&s));
        r.start(anchor(&s), 0, HEAD_NET).unwrap();
        dive(&s, 40, 25)
            .into_iter()
            .map(|c| r.update(c).unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(run(), run());
}

#[test]
fn every_dive_preview_is_clean() {
    let s = spec();
    let w = bus_board(&s);
    let cp = ConstClearance(s.clearance);
    let mut r = Router::new(&w, &cp, settings(&s));
    r.start(anchor(&s), 0, HEAD_NET).unwrap();
    let mut fallbacks = 0;
    for c in dive(&s, 60, 25) {
        let pv = r.update(c).unwrap();
        if pv.shove_fallback.is_some() {
            fallbacks += 1;
        }
        let after = apply(&w, &preview_as_txn(&pv));
        assert_eq!(violations(&after, &cp), vec![], "cursor {c:?}");
    }
    assert_eq!(fallbacks, 0);
}

#[test]
fn locked_track_stops_shove_and_falls_back_to_walkaround() {
    let s = BusBoardSpec {
        tracks: 3,
        cross_pitch: 0,
        ..spec()
    };
    let mut w = bus_board(&s);
    for id in first_bus_chain(&w) {
        let mut it = w.remove(id).unwrap();
        it.locked = true;
        w.insert(it);
    }
    let cp = ConstClearance(s.clearance);
    let head = [
        anchor(&s),
        Pt::new(30 * MM, s.y_top + 3 * MM),
        Pt::new(30 * MM, s.y_top - s.pitch() / 2),
    ];
    let e = shove(
        &w,
        &cp,
        &head,
        s.width,
        HEAD_NET,
        0,
        ShoveSettings::default(),
    )
    .unwrap_err();
    assert!(matches!(e, ShoveError::HitFixed(_)));
    let mut r = Router::new(&w, &cp, settings(&s));
    r.start(anchor(&s), 0, HEAD_NET).unwrap();
    let pv = r.update(Pt::new(30 * MM, s.y_top - s.pitch() / 2)).unwrap();
    assert!(pv.shove_fallback.is_some());
    assert!(pv.changed.is_empty());
}

#[test]
fn free_via_is_shoved_locked_via_is_fixed() {
    let s = BusBoardSpec {
        tracks: 0,
        cross_pitch: 0,
        ..spec()
    };
    let mut w = bus_board(&s);
    let v = w.insert(Item {
        id: 0,
        net: NetId(5),
        shape: Shape::Via {
            p: Pt::new(20 * MM, 0),
            diameter: MM / 2,
            layers: (0, 1),
        },
        locked: false,
    });
    let cp = ConstClearance(s.clearance);
    let e = shove(
        &w,
        &cp,
        &[Pt::new(0, 0), Pt::new(40 * MM, 0)],
        s.width,
        HEAD_NET,
        0,
        ShoveSettings::default(),
    );
    // a free via is pushed out of the way (below the head, the nearest side)
    let r = e.expect("via shoved");
    assert_eq!(r.removed, vec![v]);
    let Shape::Via { p, .. } = r.added[0].shape else {
        panic!()
    };
    assert_eq!(p.x, 20 * MM);
    assert!(p.y < 0);
    let gap = (-p.y) as f64 - (MM / 4 + s.width / 2) as f64;
    assert!(
        gap >= s.clearance as f64 && gap < s.clearance as f64 + 5000.0,
        "pushed just far enough: {gap}"
    );
    // a locked via stops the shove
    let mut it = w.remove(v).unwrap();
    it.locked = true;
    let v2 = w.insert(it);
    let e = shove(
        &w,
        &cp,
        &[Pt::new(0, 0), Pt::new(40 * MM, 0)],
        s.width,
        HEAD_NET,
        0,
        ShoveSettings::default(),
    );
    assert_eq!(e, Err(ShoveError::HitFixed(v2)));
}

#[test]
fn layer_change_after_shove_keeps_moved_chains() {
    let s = BusBoardSpec {
        tracks: 10,
        ..spec()
    };
    let w = bus_board(&s);
    let cp = ConstClearance(s.clearance);
    let mut r = Router::new(&w, &cp, settings(&s));
    r.start(anchor(&s), 0, HEAD_NET).unwrap();
    // dive into the gap between two layer-1 crossers so the via fits
    let tip = Pt::new(
        30 * MM + MM * 2 / 5,
        s.y_top - 3 * s.pitch() - s.pitch() / 2,
    );
    let pv = r.update(tip).unwrap();
    assert_eq!(pv.shove_fallback, None);
    assert!(!pv.changed.is_empty());
    // the via would sit on layer-0 bus copper only if shoving failed; it is on the head's tip
    match r.switch_layer(1) {
        Ok(_) => {
            let _ = r.update(Pt::new(tip.x, tip.y - 2 * MM)).unwrap();
            let t = r.commit().unwrap();
            let after = apply(&w, &t);
            assert_eq!(violations(&after, &cp), vec![]);
            assert!(t.removed.len() >= 3);
        }
        Err(e) => panic!("via blocked: {e:?}"),
    }
}

/// Budget: shove preview update < 16 ms p95 while moving up to 50 tracks on the dense
/// synthetic 2-layer bus board. Enforced in release builds (`cargo test --release`).
#[test]
fn timing_perf_shove_update_p95() {
    let s = spec();
    let w = bus_board(&s);
    let cp = ConstClearance(s.clearance);
    let mut r = Router::new(&w, &cp, settings(&s));
    r.start(anchor(&s), 0, HEAD_NET).unwrap();
    let mut times = Vec::new();
    let mut max_moved = 0;
    for c in dive(&s, 200, 30) {
        let t0 = Instant::now();
        let pv = r.update(c).unwrap();
        times.push(t0.elapsed().as_secs_f64() * 1e3);
        assert_eq!(pv.shove_fallback, None, "cursor {c:?}");
        max_moved = max_moved.max(pv.removed.len() / 3);
    }
    times.sort_by(f64::total_cmp);
    let p50 = times[times.len() / 2];
    let p95 = times[times.len() * 95 / 100];
    let max = *times.last().unwrap();
    eprintln!(
        "shove update: board items={} n={} max chains moved={max_moved} p50={p50:.3} ms p95={p95:.3} ms max={max:.3} ms",
        w.len(),
        times.len()
    );
    assert_eq!(max_moved, 50);
    if !cfg!(debug_assertions) {
        assert!(
            p95 < perf::slacked(16.0),
            "p95 {p95:.3} ms over 16 ms budget"
        );
    }
}

/// Random heads (anchor above the bus, random cursor inside/below it, all corner modes):
/// every successful shove must be clean; failures fall back to walkaround (also clean).
#[test]
fn random_heads_are_clean_and_mostly_shoved() {
    use tr_route::gen::Rng;
    use tr_route::line::CornerMode;
    let s = BusBoardSpec {
        tracks: 20,
        ..spec()
    };
    let w = bus_board(&s);
    let cp = ConstClearance(s.clearance);
    let mut rng = Rng::new(42);
    let modes = [
        CornerMode::Mitred45 {
            diagonal_first: false,
        },
        CornerMode::Mitred45 {
            diagonal_first: true,
        },
        CornerMode::Ortho90 { x_first: true },
        CornerMode::AnyAngle,
    ];
    let (mut ok, mut n) = (0, 0);
    for k in 0..120 {
        let corner = modes[k % modes.len()];
        let mut r = Router::new(
            &w,
            &cp,
            RouteSettings {
                corner,
                ..settings(&s)
            },
        );
        let a = Pt::new(rng.range(8 * MM, 50 * MM), s.y_top + rng.range(MM, 4 * MM));
        r.start(a, 0, HEAD_NET).unwrap();
        let c = Pt::new(
            rng.range(8 * MM, 50 * MM),
            s.y_top - rng.range(0, 25 * s.pitch()),
        );
        let pv = r.update(c).unwrap();
        n += 1;
        match &pv.shove_fallback {
            None => ok += 1,
            Some(e) => eprintln!("case {k}: fallback {e:?} ({a:?} -> {c:?}, {corner:?})"),
        }
        let after = apply(&w, &preview_as_txn(&pv));
        assert_eq!(
            violations(&after, &cp),
            vec![],
            "case {k}: {a:?} -> {c:?} {corner:?}"
        );
    }
    eprintln!("random heads: shoved {ok}/{n}");
    assert!(ok * 100 >= n * 90, "only {ok}/{n} shoved");
}

/// Via with stubs on both layers in front of the head: the via moves out, the stubs follow,
/// the far ends stay, the result is clean.
#[test]
fn via_with_stubs_is_shoved_and_stubs_follow() {
    let mut w = World::new(MM);
    let net = NetId(5);
    let tr = |a: Pt, b: Pt, layer: u8| Item {
        id: 0,
        net,
        shape: Shape::Track {
            a,
            b,
            width: MM / 5,
            layer,
        },
        locked: false,
    };
    let at = Pt::new(20 * MM, 2 * MM / 5);
    let v = w.insert(Item {
        id: 0,
        net,
        shape: Shape::Via {
            p: at,
            diameter: MM / 2,
            layers: (0, 1),
        },
        locked: false,
    });
    w.insert(tr(Pt::new(20 * MM, 6 * MM), at, 0));
    w.insert(tr(at, Pt::new(26 * MM, 2 * MM / 5), 1));
    let cp = ConstClearance(MM / 8);
    let r = shove(
        &w,
        &cp,
        &[Pt::new(0, 0), Pt::new(40 * MM, 0)],
        MM / 5,
        HEAD_NET,
        0,
        ShoveSettings::default(),
    )
    .expect("shoved");
    assert!(r.removed.contains(&v));
    assert_eq!(r.removed.len(), 3);
    let Some(nv) = r.added.iter().find_map(|i| {
        if let Shape::Via { p, .. } = i.shape {
            Some(p)
        } else {
            None
        }
    }) else {
        panic!()
    };
    assert!(nv.y > at.y, "pushed up, away from the head");
    // the stubs end at the new via and keep their far ends
    let ends: Vec<(Pt, Pt)> = r
        .added
        .iter()
        .filter_map(|i| {
            if let Shape::Track { a, b, .. } = i.shape {
                Some((a, b))
            } else {
                None
            }
        })
        .collect();
    assert!(ends
        .iter()
        .any(|(a, b)| *a == Pt::new(20 * MM, 6 * MM) || *b == Pt::new(20 * MM, 6 * MM)));
    assert!(ends
        .iter()
        .any(|(a, b)| *a == Pt::new(26 * MM, 2 * MM / 5) || *b == Pt::new(26 * MM, 2 * MM / 5)));
    assert!(ends.iter().filter(|(a, b)| *a == nv || *b == nv).count() >= 2);
    let after = apply_shove(&w, &r, &[Pt::new(0, 0), Pt::new(40 * MM, 0)]);
    assert!(
        violations(&after, &cp).is_empty(),
        "{:?}",
        violations(&after, &cp)
    );
}

/// A row of free vias (BGA-like field) in front of the head: cascade via → via, clean.
#[test]
fn via_field_cascade_is_clean() {
    let mut w = World::new(MM);
    for k in 0..12 {
        for row in 0..3 {
            let p = Pt::new(5 * MM + k * MM, 3 * MM / 10 + row * MM);
            w.insert(Item {
                id: 0,
                net: NetId(100 + (k * 3 + row) as u64),
                shape: Shape::Via {
                    p,
                    diameter: MM / 2,
                    layers: (0, 1),
                },
                locked: false,
            });
        }
    }
    let cp = ConstClearance(MM / 8);
    let head = [
        Pt::new(0, 0),
        Pt::new(10 * MM, 0),
        Pt::new(12 * MM, 2 * MM),
        Pt::new(20 * MM, 2 * MM),
    ];
    let r = shove(
        &w,
        &cp,
        &head,
        MM / 5,
        HEAD_NET,
        0,
        ShoveSettings::default(),
    )
    .expect("shoved");
    assert!(r.moved_chains >= 6, "{}", r.moved_chains);
    let after = apply_shove(&w, &r, &head);
    assert!(
        violations(&after, &cp).is_empty(),
        "{:?}",
        violations(&after, &cp)
    );
}

/// A via on a pad (locked same-net copper at its centre) cannot be shoved.
#[test]
fn via_in_pad_is_fixed() {
    let mut w = World::new(MM);
    let at = Pt::new(20 * MM, 2 * MM / 5);
    let v = w.insert(Item {
        id: 0,
        net: NetId(5),
        shape: Shape::Via {
            p: at,
            diameter: MM / 2,
            layers: (0, 1),
        },
        locked: false,
    });
    w.insert(Item {
        id: 0,
        net: NetId(5),
        shape: Shape::Track {
            a: at,
            b: at,
            width: MM,
            layer: 1,
        },
        locked: true,
    });
    let cp = ConstClearance(MM / 8);
    let e = shove(
        &w,
        &cp,
        &[Pt::new(0, 0), Pt::new(40 * MM, 0)],
        MM / 5,
        HEAD_NET,
        0,
        ShoveSettings::default(),
    );
    assert_eq!(e, Err(ShoveError::HitFixed(v)));
}

/// Random heads through a field of fanned-out vias (via + stub to a fixed pad): every
/// successful shove is clean; heads that do not hit a pad are mostly shoved.
#[test]
fn random_heads_through_fanout_field_are_clean() {
    let mut w = World::new(MM);
    let mut n = 1000u64;
    for i in 0..10 {
        for j in 0..6 {
            n += 1;
            let net = NetId(n);
            let pad = Pt::new(4 * MM + i * 2 * MM, 2 * MM + j * 2 * MM);
            let via = pad + Pt::new(7 * MM / 10, -7 * MM / 10);
            w.insert(Item {
                id: 0,
                net,
                shape: Shape::Track {
                    a: pad,
                    b: pad,
                    width: 3 * MM / 5,
                    layer: 0,
                },
                locked: true,
            });
            w.insert(Item {
                id: 0,
                net,
                shape: Shape::Track {
                    a: pad,
                    b: via,
                    width: MM / 5,
                    layer: 0,
                },
                locked: false,
            });
            w.insert(Item {
                id: 0,
                net,
                shape: Shape::Via {
                    p: via,
                    diameter: MM / 2,
                    layers: (0, 1),
                },
                locked: false,
            });
        }
    }
    let cp = ConstClearance(MM / 8);
    let mut rng = tr_route::gen::Rng::new(77);
    let (mut ok, mut err, mut unexplained) = (0, 0, 0);
    for _ in 0..80 {
        let a = Pt::new(rng.range(0, 2 * MM), rng.range(0, 14 * MM));
        let b = Pt::new(rng.range(6 * MM, 24 * MM), rng.range(0, 14 * MM));
        let head = tr_route::line::shape(
            a,
            b,
            tr_route::line::CornerMode::Mitred45 {
                diagonal_first: rng.chance(50),
            },
        );
        match shove(
            &w,
            &cp,
            &head,
            MM / 5,
            HEAD_NET,
            0,
            ShoveSettings::default(),
        ) {
            Ok(r) => {
                ok += 1;
                let after = apply_shove(&w, &r, &head);
                assert!(
                    violations(&after, &cp).is_empty(),
                    "head {head:?}: {:?}",
                    violations(&after, &cp)
                );
            }
            Err(e) => {
                err += 1;
                let fixed_hit = head.windows(2).any(|s| {
                    let probe = Item {
                        id: 0,
                        net: HEAD_NET,
                        shape: Shape::Track {
                            a: s[0],
                            b: s[1],
                            width: MM / 5,
                            layer: 0,
                        },
                        locked: false,
                    };
                    w.colliding(&probe, &cp)
                        .iter()
                        .any(|id| w.get(*id).unwrap().locked)
                });
                if !fixed_hit {
                    eprintln!("refused without touching a pad: {e:?}");
                    unexplained += 1;
                }
            }
        }
    }
    eprintln!("fan-out field: {ok} shoved, {err} refused ({unexplained} without a pad in the way)");
    // heads that run over a (locked) pad are refused by design; the rest must mostly shove
    assert!(
        ok >= 10 && unexplained * 4 <= ok,
        "{ok} shoved, {unexplained} refused without cause"
    );
}

/// Shove-limit fallback: a locked via below the bus stops the head; the head is cut back to
/// the longest prefix that still shoves (instead of walking around), everything stays clean.
#[test]
fn shove_limit_stops_head_before_locked_copper() {
    use tr_route::router::ShoveFallback;
    let s = BusBoardSpec {
        tracks: 8,
        cross_pitch: 0,
        ..spec()
    };
    let mut w = bus_board(&s);
    let bottom = s.y_top - 7 * s.pitch();
    let blocker = Pt::new(30 * MM, bottom - 2 * MM);
    w.insert(Item {
        id: 0,
        net: NetId(777),
        shape: Shape::Via {
            p: blocker,
            diameter: MM * 6 / 10,
            layers: (0, 1),
        },
        locked: true,
    });
    let cp = ConstClearance(s.clearance);
    let cursor = Pt::new(30 * MM, bottom - 3 * MM);
    let mut times = Vec::new();
    for fb in [ShoveFallback::Limit, ShoveFallback::Walkaround] {
        let mut r = Router::new(
            &w,
            &cp,
            RouteSettings {
                shove_fallback: fb,
                ..settings(&s)
            },
        );
        r.start(anchor(&s), 0, HEAD_NET).unwrap();
        let t0 = Instant::now();
        let pv = r.update(cursor).unwrap();
        times.push(t0.elapsed().as_secs_f64() * 1e3);
        assert!(pv.shove_fallback.is_some(), "{fb:?}");
        let after = apply(&w, &preview_as_txn(&pv));
        assert_eq!(violations(&after, &cp), vec![], "{fb:?}");
        if fb == ShoveFallback::Limit {
            assert!(!pv.reached);
            assert!(!pv.changed.is_empty(), "the bus is still shoved");
            let tip = match pv.items.last().unwrap().shape {
                Shape::Track { b, .. } => b,
                _ => panic!(),
            };
            assert!(tip.y > blocker.y, "head stops before the via: {tip:?}");
            // the wrapped bus needs room below the tip, so the head stops inside the bus
            assert!(tip.y < s.y_top, "head entered the bus: {tip:?}");
            let tx = r.commit().unwrap();
            assert_eq!(violations(&apply(&w, &tx), &cp), vec![]);
        }
    }
    eprintln!(
        "shove limit update {:.2} ms (walkaround fallback {:.2} ms)",
        times[0], times[1]
    );
}

/// Via shove-limit: the layer-change via at the head's end would hit a locked track on the
/// other layer; with `ShoveFallback::Limit` the head is cut back until the via fits, without
/// it the layer change is refused.
#[test]
fn via_limit_cuts_head_back_until_via_fits() {
    use tr_route::router::{RouteError, ShoveFallback};
    let mut w = World::new(MM);
    let x = 10 * MM;
    w.insert(Item {
        id: 0,
        net: NetId(5),
        shape: Shape::Track {
            a: Pt::new(x, -5 * MM),
            b: Pt::new(x, 5 * MM),
            width: MM / 5,
            layer: 1,
        },
        locked: true,
    });
    let cl = MM / 8;
    let cp = ConstClearance(cl);
    let net = NetId(1);
    let base = RouteSettings {
        mode: RouteMode::Shove,
        via_layers: (0, 1),
        ..RouteSettings::default()
    };
    // without limiting: refused
    let mut r = Router::new(&w, &cp, base.clone());
    r.start(Pt::new(0, 0), 0, net).unwrap();
    r.update(Pt::new(x, 0)).unwrap();
    assert_eq!(r.switch_layer(1).err(), Some(RouteError::ViaBlocked));
    // with limiting: the via lands before the locked track, everything clean
    let mut r = Router::new(
        &w,
        &cp,
        RouteSettings {
            shove_fallback: ShoveFallback::Limit,
            ..base.clone()
        },
    );
    r.start(Pt::new(0, 0), 0, net).unwrap();
    r.update(Pt::new(x, 0)).unwrap();
    let pv = r.switch_layer(1).expect("via fits after cutting back");
    let vp = pv
        .items
        .iter()
        .find_map(|it| match it.shape {
            Shape::Via { p, .. } => Some(p),
            _ => None,
        })
        .unwrap();
    let need = (base.via_diameter / 2 + cl + MM / 10) as f64;
    assert!(vp.y == 0 && ((x - vp.x) as f64) >= need, "via at {vp:?}");
    assert!(
        ((x - vp.x) as f64) < need + 0.1 * MM as f64,
        "cut back too far: {vp:?}"
    );
    r.update(Pt::new(vp.x, 3 * MM)).unwrap();
    let tx = r.commit().unwrap();
    assert_eq!(violations(&apply(&w, &tx), &cp), vec![]);
}

/// Arc corners + shove limit: the limited head keeps its whole arcs (tangent points on the
/// head, the cut never inside an arc), stays clean and commits with the arcs; the via limit
/// does the same for a rounded head.
#[test]
fn shove_limits_keep_arc_corners() {
    use tr_route::router::ShoveFallback;
    let on_path = |p: Pt, items: &[Item]| {
        items.iter().any(|it| match it.shape {
            Shape::Track { a, b, .. } => a == p || b == p,
            _ => false,
        })
    };
    // track limit: locked via below the bus
    let s = BusBoardSpec {
        tracks: 8,
        cross_pitch: 0,
        ..spec()
    };
    let mut w = bus_board(&s);
    let bottom = s.y_top - 7 * s.pitch();
    let blocker = Pt::new(30 * MM, bottom - 2 * MM);
    w.insert(Item {
        id: 0,
        net: NetId(777),
        shape: Shape::Via {
            p: blocker,
            diameter: MM * 6 / 10,
            layers: (0, 1),
        },
        locked: true,
    });
    let cp = ConstClearance(s.clearance);
    let mut r = Router::new(
        &w,
        &cp,
        RouteSettings {
            shove_fallback: ShoveFallback::Limit,
            arc_radius: MM,
            ..settings(&s)
        },
    );
    r.start(anchor(&s), 0, HEAD_NET).unwrap();
    let t0 = Instant::now();
    let pv = r.update(Pt::new(30 * MM, bottom - 3 * MM)).unwrap();
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    assert!(pv.shove_fallback.is_some() && !pv.reached);
    assert!(!pv.changed.is_empty(), "bus shoved");
    assert_eq!(pv.arcs.len(), 1, "the corner above the bus keeps its arc");
    for a in &pv.arcs {
        assert!(
            on_path(a.arc.start, &pv.items) && on_path(a.arc.end, &pv.items),
            "{a:?}"
        );
    }
    assert_eq!(violations(&apply(&w, &preview_as_txn(&pv)), &cp), vec![]);
    let tx = r.commit().unwrap();
    assert_eq!(tx.arcs.len(), 1);
    assert_eq!(violations(&apply(&w, &tx), &cp), vec![]);
    eprintln!("arc head shove limit {ms:.2} ms");

    // via limit with a rounded head: locked track on layer 1 at the head's end
    let mut w = World::new(MM);
    let x = 10 * MM;
    w.insert(Item {
        id: 0,
        net: NetId(5),
        shape: Shape::Track {
            a: Pt::new(x, -5 * MM),
            b: Pt::new(x, 10 * MM),
            width: MM / 5,
            layer: 1,
        },
        locked: true,
    });
    let cp = ConstClearance(MM / 8);
    let mut r = Router::new(
        &w,
        &cp,
        RouteSettings {
            mode: RouteMode::Shove,
            via_layers: (0, 1),
            shove_fallback: ShoveFallback::Limit,
            arc_radius: MM / 2,
            ..RouteSettings::default()
        },
    );
    r.start(Pt::new(0, 0), 0, NetId(1)).unwrap();
    // straight, then a 45° leg ending on the locked track: one rounded corner
    let pv = r.update(Pt::new(x, 3 * MM)).unwrap();
    assert_eq!(pv.arcs.len(), 1);
    let pv = r.switch_layer(1).expect("via fits after cutting back");
    let vp = pv
        .items
        .iter()
        .find_map(|it| match it.shape {
            Shape::Via { p, .. } => Some(p),
            _ => None,
        })
        .unwrap();
    assert!(vp.x < x, "via before the locked track: {vp:?}");
    assert_eq!(pv.arcs.len(), 1, "arc kept (the cut is on the last leg)");
    for a in &pv.arcs {
        assert!(
            on_path(a.arc.start, &pv.items) && on_path(a.arc.end, &pv.items),
            "{a:?}"
        );
    }
    r.update(Pt::new(vp.x, 8 * MM)).unwrap();
    let tx = r.commit().unwrap();
    assert_eq!(violations(&apply(&w, &tx), &cp), vec![]);
}

/// The post-shove optimiser (default on) only shortens moved copper and keeps it clean:
/// random diagonal heads into a bus, with and without it.
#[test]
fn optimiser_shortens_moved_chains_and_stays_clean() {
    use tr_route::gen::Rng;
    let s = BusBoardSpec {
        tracks: 16,
        ..spec()
    };
    let w = bus_board(&s);
    let cp = ConstClearance(s.clearance);
    let len = |r: &tr_route::shove::ShoveResult| -> f64 {
        r.added
            .iter()
            .map(|it| match it.shape {
                Shape::Track { a, b, .. } => tr_route::geom::path_length(&[a, b]),
                _ => 0.0,
            })
            .sum()
    };
    let mut rng = Rng::new(5);
    let (mut n, mut shorter, mut saved) = (0, 0, 0.0);
    for _ in 0..60 {
        let a = Pt::new(rng.range(10 * MM, 50 * MM), s.y_top + 2 * MM);
        let c = Pt::new(
            a.x + rng.range(-6 * MM, 6 * MM),
            s.y_top - rng.range(2 * s.pitch(), 12 * s.pitch()),
        );
        let head = tr_route::line::shape(
            a,
            c,
            tr_route::line::CornerMode::Mitred45 {
                diagonal_first: true,
            },
        );
        let on = ShoveSettings::default();
        let off = ShoveSettings {
            optimize: false,
            ..on
        };
        let (Ok(r_on), Ok(r_off)) = (
            shove(&w, &cp, &head, s.width, HEAD_NET, 0, on),
            shove(&w, &cp, &head, s.width, HEAD_NET, 0, off),
        ) else {
            continue;
        };
        n += 1;
        assert_eq!(violations(&apply_shove(&w, &r_on, &head), &cp), vec![]);
        assert_eq!(r_on.removed, r_off.removed, "same chains moved");
        let (l_on, l_off) = (len(&r_on), len(&r_off));
        assert!(
            l_on <= l_off + 1.0,
            "optimiser lengthened: {l_on} > {l_off}"
        );
        if l_on + 1.0 < l_off {
            shorter += 1;
            saved += l_off - l_on;
        }
    }
    eprintln!(
        "optimiser: {shorter}/{n} shoves shortened, {:.2} mm saved",
        saved / MM as f64
    );
    assert!(n >= 30);
}

/// End shove (run 14): a victim whose end lies inside the pusher's outline is movable when
/// that end is a junction of movable tracks (or a free end): the junction moves out and all
/// branches follow, clean and deterministic. The same junction on a pad of its net stays
/// unresolvable.
#[test]
fn junction_inside_the_outline_is_moved_with_its_branches() {
    let tr = |a: Pt, b: Pt| Item {
        id: 0,
        net: NetId(5),
        shape: Shape::Track {
            a,
            b,
            width: MM / 5,
            layer: 0,
        },
        locked: false,
    };
    let p = |x: f64, y: f64| Pt::new((x * MM as f64) as i64, (y * MM as f64) as i64);
    let cp = ConstClearance(MM / 8);
    let head = [Pt::new(0, 0), p(40.0, 0.0)];
    for jy in [0.15, 0.25, 0.3] {
        let j = p(20.0, jy);
        let mut w = World::new(MM);
        let ids = [
            w.insert(tr(j, p(24.0, jy + 4.0))),
            w.insert(tr(j, p(16.0, jy + 4.0))),
            w.insert(tr(j, p(20.0, 6.0))),
        ];
        let r = shove(
            &w,
            &cp,
            &head,
            MM / 5,
            HEAD_NET,
            0,
            ShoveSettings::default(),
        )
        .unwrap_or_else(|e| panic!("junction at {jy}: {e:?}"));
        for id in ids {
            assert!(r.removed.contains(&id), "branch {id} follows");
        }
        let after = apply_shove(&w, &r, &head);
        assert_eq!(violations(&after, &cp), vec![], "junction at {jy}");
        // the branches still meet in one point, now out of the head's clearance
        let mut ends = std::collections::BTreeMap::new();
        for it in after.iter().filter(|i| i.net == NetId(5)) {
            if let Shape::Track { a, b, .. } = it.shape {
                *ends.entry(a).or_insert(0) += 1;
                *ends.entry(b).or_insert(0) += 1;
            }
        }
        let jn: Vec<Pt> = ends
            .iter()
            .filter(|(_, d)| **d == 3)
            .map(|(q, _)| *q)
            .collect();
        assert_eq!(jn.len(), 1, "{ends:?}");
        assert!(jn[0].y >= MM / 8 + MM / 5, "{:?}", jn[0]);
        let r2 = shove(
            &w,
            &cp,
            &head,
            MM / 5,
            HEAD_NET,
            0,
            ShoveSettings::default(),
        )
        .unwrap();
        assert_eq!(r, r2, "deterministic");
        // a pad of the net at the junction: fixed, not moved
        let mut wp = w.clone();
        wp.insert(Item {
            id: 0,
            net: NetId(5),
            shape: Shape::Poly {
                pts: vec![
                    Pt::new(j.x - MM / 10, j.y - MM / 20),
                    Pt::new(j.x + MM / 10, j.y - MM / 20),
                    Pt::new(j.x + MM / 10, j.y + MM / 20),
                    Pt::new(j.x - MM / 10, j.y + MM / 20),
                ],
                r: 0,
                layer: 0,
            },
            locked: true,
        });
        assert!(shove(
            &wp,
            &cp,
            &head,
            MM / 5,
            HEAD_NET,
            0,
            ShoveSettings::default()
        )
        .is_err());
    }
}

/// A head with two bumps (a meander) under a bus of three free tracks: every bus track is
/// walked from its first entry to its last exit of the pusher's outline; without bridging the
/// tracks follow the outline down into the gap between the bumps and the cascade of folds
/// pushed the first track into the head (`NotClean`, run 17). The walked stretch is now
/// bridged at the bump tops, parallel to the track: clean, octilinear, no dips.
#[test]
fn bus_over_two_bumps_bridges_the_gap() {
    use tr_route::line::is_octilinear;
    use tr_route::shove::{shove_head, Head};
    let mut w = World::new(MM);
    let seg = |a: Pt, b: Pt, net: NetId, width: i64| Item {
        id: 0,
        net,
        shape: Shape::Track {
            a,
            b,
            width,
            layer: 0,
        },
        locked: false,
    };
    for k in 0..3 {
        let y = MM * 6 / 10 + k * MM / 2;
        w.insert(seg(
            Pt::new(-2 * MM, y),
            Pt::new(32 * MM, y),
            NetId(60 + k as u64),
            MM / 5,
        ));
    }
    let cp = ConstClearance(MM / 8);
    // two chamfered bumps (chamfer 0.25 mm, amplitude 0.75 mm, top 0.2 mm), 6.2 mm apart
    let bump = |x: i64| {
        let (c, a, t) = (MM / 4, MM * 3 / 4, MM / 5);
        vec![
            Pt::new(x, 0),
            Pt::new(x + c, c),
            Pt::new(x + c, a - c),
            Pt::new(x + 2 * c, a),
            Pt::new(x + 2 * c + t, a),
            Pt::new(x + 3 * c + t, a - c),
            Pt::new(x + 3 * c + t, c),
            Pt::new(x + 4 * c + t, 0),
        ]
    };
    let mut head = vec![Pt::new(5 * MM, 0)];
    head.extend(bump(57 * MM / 10));
    head.extend(bump(119 * MM / 10));
    head.push(Pt::new(25 * MM, 0));
    for width in [MM / 5, MM * 2 / 5, MM / 2] {
        let h = Head {
            path: &head,
            width,
            net: NetId(1),
            layer: 0,
            via: None,
            exclude: &[],
            anchored_end: true,
            free_ends: false,
            friendly: &[],
            discs: &[],
        };
        let r = shove_head(&w, &cp, &h, ShoveSettings::default())
            .unwrap_or_else(|e| panic!("width {width}: {e:?}"));
        assert_eq!(r.moved_chains, 3, "width {width}");
        let mut after = w.clone();
        for id in &r.removed {
            after.remove(*id);
        }
        for p in head.windows(2) {
            after.insert(seg(p[0], p[1], NetId(1), width));
        }
        for it in &r.added {
            after.insert(it.clone());
            assert!(after.colliding(it, &cp).is_empty(), "width {width}: dirty");
            if let Shape::Track { a, b, .. } = it.shape {
                assert!(is_octilinear(&[a, b]), "width {width}: {a:?} {b:?}");
                // between the bumps (x 7.0 .. 11.8 mm) the bus stays at the bridge height
                let mid = (a.x.max(7 * MM), b.x.min(118 * MM / 10));
                if a.y == b.y && mid.0 < mid.1 && it.net == NetId(60) {
                    assert!(a.y >= MM * 9 / 10, "width {width}: dip at {a:?}");
                }
            }
        }
    }
}

/// Run 19 – junction re-tidy: a T junction pushed out of the head's outline by an end shove is
/// moved as a whole to the point with the shortest total branch length (all branches re-joined
/// there), clean and deterministic; a blocker over the junction keeps it from moving into it.
#[test]
fn moved_junction_is_retidied_with_all_branches() {
    let net = NetId(5);
    let tr = |a: Pt, b: Pt, n: NetId| Item {
        id: 0,
        net: n,
        shape: Shape::Track {
            a,
            b,
            width: MM / 5,
            layer: 0,
        },
        locked: false,
    };
    let p = |x: f64, y: f64| Pt::new((x * MM as f64) as i64, (y * MM as f64) as i64);
    let cp = ConstClearance(MM / 8);
    let head = [Pt::new(0, 0), p(40.0, 0.0)];
    let total = |w: &World| -> f64 {
        w.iter()
            .filter(|i| i.net == net)
            .map(|i| match i.shape {
                Shape::Track { a, b, .. } => tr_route::geom::PtExt::dist(a, b),
                _ => 0.0,
            })
            .sum()
    };
    let junctions = |w: &World| -> Vec<Pt> {
        let mut ends = std::collections::BTreeMap::new();
        for it in w.iter().filter(|i| i.net == net) {
            if let Shape::Track { a, b, .. } = it.shape {
                *ends.entry(a).or_insert(0) += 1;
                *ends.entry(b).or_insert(0) += 1;
            }
        }
        ends.into_iter()
            .filter(|(_, d)| *d == 3)
            .map(|(q, _)| q)
            .collect()
    };
    for blocker in [false, true] {
        let j = p(20.0, 0.2);
        let mut w = World::new(MM);
        // a T: two branches along the head, one going up (all with free far ends)
        w.insert(tr(j, p(14.0, 2.2), net));
        w.insert(tr(j, p(26.0, 2.2), net));
        w.insert(tr(j, p(20.0, 8.0), net));
        if blocker {
            // a locked foreign track across the vertical branch, 1 mm above the head
            let mut b = tr(p(19.5, 1.6), p(20.5, 1.6), NetId(9));
            b.locked = true;
            // the vertical branch must cross it: move the branch end below it instead
            w = World::new(MM);
            w.insert(tr(j, p(14.0, 2.2), net));
            w.insert(tr(j, p(26.0, 2.2), net));
            w.insert(tr(j, p(20.0, 1.0), net));
            w.insert(b);
        }
        let on = ShoveSettings::default();
        let off = ShoveSettings {
            optimize: false,
            ..on
        };
        let r = shove(&w, &cp, &head, MM / 5, HEAD_NET, 0, on).unwrap();
        let r0 = shove(&w, &cp, &head, MM / 5, HEAD_NET, 0, off).unwrap();
        let (a, a0) = (apply_shove(&w, &r, &head), apply_shove(&w, &r0, &head));
        assert_eq!(violations(&a, &cp), vec![], "blocker {blocker}");
        assert_eq!(violations(&a0, &cp), vec![]);
        let (jn, jn0) = (junctions(&a), junctions(&a0));
        assert_eq!(jn.len(), 1, "one junction, blocker {blocker}");
        assert_eq!(jn0.len(), 1);
        let (l, l0) = (total(&a), total(&a0));
        eprintln!(
            "blocker {blocker}: junction {:?} → {:?}, length {:.3} → {:.3} mm",
            jn0[0],
            jn[0],
            l0 / MM as f64,
            l / MM as f64
        );
        if blocker {
            assert!(l <= l0 + 1.0, "never longer");
            assert!(jn[0].y < MM * 3 / 2, "stays below the blocker: {:?}", jn[0]);
        } else {
            assert!(l + 0.5 * MM as f64 <= l0, "{l} vs {l0}");
            assert!(jn[0].y > jn0[0].y, "moves up, away from the head");
        }
        let r2 = shove(&w, &cp, &head, MM / 5, HEAD_NET, 0, on).unwrap();
        assert_eq!(r, r2, "deterministic");
    }
}

/// Run 19 – random T / Y junctions next to a head, with foreign tracks around: with the
/// re-tidy every shove result is clean, deterministic and its junction net never longer than
/// without the tidy (the tidy only ever takes clean, shorter options). Reports how often a
/// junction was re-placed and the total length saved.
#[test]
fn random_junction_shoves_retidy_clean_and_shorter() {
    use tr_route::gen::Rng;
    use tr_route::geom::PtExt;
    let net = NetId(5);
    let tr = |a: Pt, b: Pt, n: NetId, w: i64| Item {
        id: 0,
        net: n,
        shape: Shape::Track {
            a,
            b,
            width: w,
            layer: 0,
        },
        locked: false,
    };
    let cp = ConstClearance(MM / 8);
    let len_of = |w: &World, n: NetId| -> f64 {
        w.iter()
            .filter(|i| i.net == n)
            .map(|i| match i.shape {
                Shape::Track { a, b, .. } => a.dist(b),
                _ => 0.0,
            })
            .sum()
    };
    let (mut ok, mut retidied, mut saved, mut invalid) = (0, 0, 0.0, 0);
    let mut errs = std::collections::BTreeMap::new();
    let um = MM / 1000;
    for seed in 0..300u64 {
        let mut rng = Rng::new(seed ^ 0x6a75_6e63);
        let mut w = World::new(MM);
        let j = Pt::new(20 * MM + rng.range(-500, 500) * um, rng.range(50, 300) * um);
        let nb = 3 + rng.range(0, 1) as usize;
        for b in 0..nb {
            // octilinear branch directions in the upper half plane, 1–3 legs
            let dirs = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0)];
            let (dx, dy) = dirs[(b * 2 + rng.range(0, 1) as usize) % 5];
            let l1 = rng.range(1_000, 4_000) * um;
            let mut a = j;
            let mut q = Pt::new(j.x + dx * l1, j.y + dy * l1);
            if dy == 0 {
                q.y += rng.range(300, 1_000) * um; // keep horizontal branches off the head
            }
            w.insert(tr(a, q, net, MM / 5));
            if rng.chance(50) {
                a = q;
                let l2 = rng.range(1_000, 3_000) * um;
                q = Pt::new(a.x + dx.signum() * l2 / 2, a.y + l2);
                w.insert(tr(a, q, net, MM / 5));
            }
        }
        // foreign tracks above the junction
        for k in 0..rng.range(0, 6) {
            let y = rng.range(1_200, 4_000) * um;
            let x = 20 * MM + rng.range(-3_000, 3_000) * um;
            let mut t = tr(
                Pt::new(x - MM, y),
                Pt::new(x + MM, y),
                NetId(100 + k as u64),
                MM / 5,
            );
            t.locked = rng.chance(50);
            // keep only foreign tracks that leave the start board clean
            let mut w2 = w.clone();
            w2.insert(t);
            if violations(&w2, &cp).is_empty() {
                w = w2;
            }
        }
        if !violations(&w, &cp).is_empty() {
            invalid += 1;
            continue; // generated copper overlaps: not a valid start board
        }
        let head = [Pt::new(0, 0), Pt::new(40 * MM, 0)];
        let on = ShoveSettings::default();
        let off = ShoveSettings {
            retidy_junctions: false,
            ..on
        };
        let r = match shove(&w, &cp, &head, MM / 5, HEAD_NET, 0, on) {
            Ok(r) => r,
            Err(e) => {
                let k = format!("{e:?}");
                *errs
                    .entry(k.split('(').next().unwrap().to_string())
                    .or_insert(0) += 1;
                continue;
            }
        };
        let a = apply_shove(&w, &r, &head);
        assert_eq!(violations(&a, &cp), vec![], "seed {seed}");
        assert_eq!(
            shove(&w, &cp, &head, MM / 5, HEAD_NET, 0, on).unwrap(),
            r,
            "deterministic, seed {seed}"
        );
        ok += 1;
        if let Ok(r0) = shove(&w, &cp, &head, MM / 5, HEAD_NET, 0, off) {
            let a0 = apply_shove(&w, &r0, &head);
            let (l, l0) = (len_of(&a, net), len_of(&a0, net));
            assert!(l <= l0 + 1.0, "seed {seed}: {l} > {l0}");
            if r.retidied > 0 {
                retidied += 1;
                saved += (l0 - l) / MM as f64;
            }
        }
    }
    eprintln!(
        "junction shoves: {ok} / 300 ok ({invalid} invalid boards, errors {errs:?}), \
         {retidied} re-tidied, {saved:.2} mm saved"
    );
    assert!(ok >= 200, "{ok}");
    assert!(retidied >= 50, "{retidied}");
}

/// Run 54 – a free track wrapped around the far end of an anchored head (both arms at exactly
/// the clearance, as the pair router leaves a shoved victim around a pair): heads pushing it
/// with bumps on one or both sides. The single walk from the first entry to the last exit
/// passes an anchored cap either way (`Unresolvable`), and with two heads the arm moved by the
/// first head was pushed into the second (`NotClean`). Each inside interval of the victim is
/// now walked on its own (arms only grazing the outline margin stay), and a head hit by a chain
/// another head moved pushes again.
#[test]
fn wrapped_victim_is_pushed_arm_by_arm() {
    use tr_route::shove::{shove_heads, Head};
    let seg = |a: Pt, b: Pt, net: NetId| Item {
        id: 0,
        net,
        shape: Shape::Track {
            a,
            b,
            width: MM / 5,
            layer: 0,
        },
        locked: false,
    };
    let cp = ConstClearance(MM / 8);
    let s = MM / 8 + MM / 5; // centre distance at exactly the clearance
    let low = -2 * MM / 5; // the second head's line
                           // a chamfered bump of amplitude `amp` (negative: downwards) at x
    let bump = |x: i64, y: i64, amp: i64| {
        let c = amp.signum() * MM / 4;
        vec![
            Pt::new(x, y),
            Pt::new(x + c.abs(), y + c),
            Pt::new(x + c.abs(), y + amp - c),
            Pt::new(x + 2 * c.abs(), y + amp),
            Pt::new(x + 3 * c.abs(), y + amp - c),
            Pt::new(x + 3 * c.abs(), y + c),
            Pt::new(x + 4 * c.abs(), y),
        ]
    };
    let line = |y: i64, b: Vec<Pt>| {
        let mut p = vec![Pt::new(0, y)];
        p.extend(b);
        p.push(Pt::new(20 * MM, y));
        p
    };
    let up = line(0, bump(8 * MM, 0, 3 * MM / 4));
    let down = line(low, bump(12 * MM, low, -3 * MM / 4));
    for two in [false, true] {
        let bottom = if two { low - s } else { -s };
        let mut w = World::new(MM);
        let u = [
            Pt::new(-3 * MM, s),
            Pt::new(24 * MM, s),
            Pt::new(24 * MM, bottom),
            Pt::new(-3 * MM, bottom),
        ];
        for p in u.windows(2) {
            w.insert(seg(p[0], p[1], NetId(9)));
        }
        let mut heads = vec![Head {
            path: &up,
            width: MM / 5,
            net: NetId(1),
            layer: 0,
            via: None,
            exclude: &[],
            anchored_end: true,
            free_ends: false,
            friendly: &[NetId(2)],
            discs: &[],
        }];
        if two {
            heads.push(Head {
                path: &down,
                net: NetId(2),
                friendly: &[NetId(1)],
                ..heads[0]
            });
        }
        let r = shove_heads(&w, &cp, &heads, ShoveSettings::default())
            .unwrap_or_else(|e| panic!("two heads {two}: {e:?}"));
        assert_eq!(r.moved_chains, 1, "two heads {two}");
        let mut after = w.clone();
        for id in &r.removed {
            after.remove(*id);
        }
        let lower: &[Pt] = if two { &down } else { &[] };
        for (path, net) in [(&up[..], NetId(1)), (lower, NetId(2))] {
            for p in path.windows(2) {
                after.insert(seg(p[0], p[1], net));
            }
        }
        for it in &r.added {
            after.insert(it.clone());
        }
        assert!(
            violations(&after, &cp)
                .iter()
                .all(|(a, b)| after.get(*a).unwrap().net.0 < 3 && after.get(*b).unwrap().net.0 < 3),
            "two heads {two}: dirty"
        );
        // deterministic
        assert_eq!(
            r,
            shove_heads(&w, &cp, &heads, ShoveSettings::default()).unwrap()
        );
    }
}
