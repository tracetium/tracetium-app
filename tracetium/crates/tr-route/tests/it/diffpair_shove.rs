//! Differential pairs: push & shove with the fat centreline, via pair on layer change.

use crate::perf;
use std::time::Instant;

use tr_model::mm;
use tr_route::diffpair::{shove_pair, PairMode, PairRouter, PairStyle, PairVia};
use tr_route::gen::{bus_board, BusBoardSpec, MM};
use tr_route::geom::{path_length, Pt};
use tr_route::item::{ConstClearance, Item, ItemId, NetId, Shape};
use tr_route::line::CornerMode;
use tr_route::router::Transaction;
use tr_route::shove::ShoveSettings;
use tr_route::world::World;

const CORNER: CornerMode = CornerMode::Mitred45 {
    diagonal_first: false,
};
const NET_P: NetId = NetId(1_000_001);
const NET_N: NetId = NetId(1_000_002);

fn style(layer: u8) -> PairStyle {
    PairStyle {
        net_p: NET_P,
        net_n: NET_N,
        width: mm(0.15),
        gap: mm(0.2),
        layer,
        max_uncoupled: mm(2.0),
    }
}

fn bus(tracks: usize) -> (BusBoardSpec, World) {
    let s = BusBoardSpec {
        tracks,
        cross_pitch: 0,
        ..BusBoardSpec::default()
    };
    let w = bus_board(&s);
    (s, w)
}

fn bottom(s: &BusBoardSpec) -> i64 {
    s.y_top - (s.tracks as i64 - 1) * s.pitch()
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

fn starts(s: &BusBoardSpec) -> (Pt, Pt) {
    let y = bottom(s) - 5 * MM;
    (
        Pt::new(30 * MM - mm(0.175), y),
        Pt::new(30 * MM + mm(0.175), y),
    )
}

#[test]
fn pair_shoves_bus_tracks_and_stays_clean() {
    let (s, w) = bus(12);
    let cp = ConstClearance(s.clearance);
    let st = style(0);
    let (sp, sn) = starts(&s);
    for depth in [0, 1, 3, 6] {
        let cursor = Pt::new(30 * MM, bottom(&s) + depth * s.pitch());
        let (r, res) = shove_pair(
            &w,
            &cp,
            &st,
            sp,
            sn,
            cursor,
            CORNER,
            ShoveSettings::default(),
        )
        .unwrap_or_else(|e| panic!("depth {depth}: {e:?}"));
        assert!(r.clean && r.reached);
        assert!(
            res.moved_chains > depth as usize,
            "depth {depth}: {}",
            res.moved_chains
        );
        let mut added = res.added.clone();
        added.extend(r.items(&st));
        let after = apply(
            &w,
            &Transaction {
                added,
                removed: res.removed.clone(),
                ..Default::default()
            },
        );
        assert_eq!(violations(&after, &cp), vec![], "depth {depth}");
    }
}

#[test]
fn pair_session_shove_mode_commits_one_transaction() {
    let (s, w) = bus(8);
    let cp = ConstClearance(s.clearance);
    let mut pr = PairRouter::new(&w, &cp, style(0));
    pr.mode = PairMode::Shove;
    let (sp, sn) = starts(&s);
    pr.start(sp, sn);
    pr.update(Pt::new(30 * MM, bottom(&s) + 2 * s.pitch()));
    let pv = pr.preview();
    assert!(pv.shove_fallback.is_none(), "{:?}", pv.shove_fallback);
    assert!(pv.clean && pv.reached && !pv.changed.is_empty() && !pv.removed.is_empty());
    assert!(pv.shove.moved_chains > 0, "{:?}", pv.shove);
    let tx = pr.commit().expect("clean");
    let after = apply(&w, &tx);
    assert_eq!(violations(&after, &cp), vec![]);
}

#[test]
fn pair_shove_falls_back_to_walkaround_on_locked_copper() {
    let mut w = World::new(MM);
    w.insert(Item {
        id: 0,
        net: NetId(7),
        shape: Shape::Track {
            a: Pt::new(5 * MM, -5 * MM),
            b: Pt::new(5 * MM, 5 * MM),
            width: mm(0.2),
            layer: 0,
        },
        locked: true,
    });
    let cp = ConstClearance(mm(0.125));
    let mut pr = PairRouter::new(&w, &cp, style(0));
    pr.mode = PairMode::Shove;
    pr.start(Pt::new(0, mm(0.175)), Pt::new(0, -mm(0.175)));
    pr.update(Pt::new(10 * MM, 0));
    let pv = pr.preview();
    assert!(pv.shove_fallback.is_some());
    assert!(
        pv.clean && pv.changed.is_empty(),
        "walkaround result, nothing moved"
    );
}

#[test]
fn via_pair_layer_change_and_skew_over_both_legs() {
    let w = World::new(MM);
    let cp = ConstClearance(mm(0.125));
    let mut pr = PairRouter::new(&w, &cp, style(0));
    pr.skew_tolerance = mm(0.01) as f64;
    let via = PairVia {
        diameter: mm(0.6),
        layers: (0, 1),
    };
    pr.start(Pt::new(0, mm(0.175)), Pt::new(0, -mm(0.175)));
    pr.update(Pt::new(10 * MM, 0));
    let pv = pr.switch_layer(1, via).expect("vias fit");
    assert_eq!(
        pv.items
            .iter()
            .filter(|it| matches!(it.shape, Shape::Via { .. }))
            .count(),
        2
    );
    // second leg turns left on layer 1: the outer member gets longer, commit tunes the total
    let r = pr.update(Pt::new(16 * MM, 8 * MM)).unwrap().clone();
    assert!(r.clean && r.reached, "{r:?}");
    let tx = pr.commit().expect("clean");
    let after = apply(&w, &tx);
    assert_eq!(violations(&after, &cp), vec![]);
    let (mut lp, mut ln) = (0.0, 0.0);
    let mut on1 = 0;
    for it in &tx.added {
        if let Shape::Track { a, b, layer, .. } = it.shape {
            let l = path_length(&[a, b]);
            if layer == 1 {
                on1 += 1;
            }
            if it.net == NET_P {
                lp += l
            } else {
                ln += l
            }
        }
    }
    assert!(on1 >= 2, "second leg on layer 1");
    assert!(
        (lp - ln).abs() <= mm(0.01) as f64,
        "total skew {lp} vs {ln}"
    );
}

#[test]
fn via_pair_blocked_by_foreign_via() {
    let mut w = World::new(MM);
    let cp = ConstClearance(mm(0.125));
    let mut pr0 = PairRouter::new(&w, &cp, style(0));
    pr0.start(Pt::new(0, mm(0.175)), Pt::new(0, -mm(0.175)));
    let r = pr0.update(Pt::new(10 * MM, 0)).unwrap().clone();
    let via = PairVia {
        diameter: mm(0.6),
        layers: (0, 1),
    };
    let (vp, _) = tr_route::diffpair::via_pair_positions(&cp, &style(0), &r, via);
    // a foreign via on layer 1 right where the positive via goes (only on layer 1, so the
    // first leg on layer 0 is unaffected)
    w.insert(Item {
        id: 0,
        net: NetId(9),
        shape: Shape::Via {
            p: Pt::new(vp.x + mm(0.3), vp.y),
            diameter: mm(0.5),
            layers: (1, 1),
        },
        locked: false,
    });
    let mut pr = PairRouter::new(&w, &cp, style(0));
    pr.start(Pt::new(0, mm(0.175)), Pt::new(0, -mm(0.175)));
    pr.update(Pt::new(10 * MM, 0));
    assert!(pr.switch_layer(1, via).is_err());
    assert!(pr.is_routing(), "session survives a refused via pair");
}

#[test]
fn pair_shove_deterministic() {
    let (s, w) = bus(20);
    let cp = ConstClearance(s.clearance);
    let (sp, sn) = starts(&s);
    let cursor = Pt::new(31 * MM, bottom(&s) + 7 * s.pitch());
    let a = shove_pair(
        &w,
        &cp,
        &style(0),
        sp,
        sn,
        cursor,
        CORNER,
        ShoveSettings::default(),
    );
    let b = shove_pair(
        &w,
        &cp,
        &style(0),
        sp,
        sn,
        cursor,
        CORNER,
        ShoveSettings::default(),
    );
    assert_eq!(a, b);
    assert!(a.is_ok());
}

/// Budget: pair shove update on the 50-track bus (+ layer-1 crosser field), diving up to 20
/// tracks deep from below (deeper dives run the bus into the board outline: `HitFixed`).
#[test]
fn timing_perf_pair_shove_update_p95() {
    let s = BusBoardSpec::default();
    let w = bus_board(&s);
    let cp = ConstClearance(s.clearance);
    let st = style(0);
    let (sp, sn) = starts(&s);
    let mut times = Vec::new();
    let mut ok = 0;
    let mut max_moved = 0;
    for k in 0..120i64 {
        let depth = (k % 40 - 20).abs();
        let cursor = Pt::new(30 * MM + (k % 7) * MM / 10, bottom(&s) + depth * s.pitch());
        let t = Instant::now();
        let r = shove_pair(
            &w,
            &cp,
            &st,
            sp,
            sn,
            cursor,
            CORNER,
            ShoveSettings::default(),
        );
        times.push(t.elapsed().as_secs_f64() * 1e3);
        if let Ok((_, res)) = r {
            ok += 1;
            max_moved = max_moved.max(res.moved_chains);
        }
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let p95 = times[times.len() * 95 / 100];
    println!(
        "pair shove: ok {ok}/120, max moved {max_moved}, p50 {:.2} ms, p95 {p95:.2} ms, max {:.2} ms",
        times[times.len() / 2],
        times[times.len() - 1]
    );
    assert_eq!(ok, 120, "every dive shoves");
    assert_eq!(max_moved, 50);
    if !cfg!(debug_assertions) {
        assert!(
            p95 < perf::slacked(16.0),
            "pair shove p95 {p95} ms over budget"
        );
    }
}

/// Shove-limit for pairs: a locked via below the bus stops the fat head; the pair is cut back
/// to the longest centreline prefix that still shoves, the bus is shoved, everything clean.
#[test]
fn pair_shove_limit_stops_before_locked_copper() {
    use tr_route::router::ShoveFallback;
    let (s, mut w) = bus(8);
    let blocker = Pt::new(30 * MM, bottom(&s) - 2 * MM);
    // the via sits above the pair start, the pair dives up through the bus towards it
    let (sp, sn) = (
        Pt::new(30 * MM - mm(0.175), s.y_top + 5 * MM),
        Pt::new(30 * MM + mm(0.175), s.y_top + 5 * MM),
    );
    w.insert(Item {
        id: 0,
        net: NetId(777),
        shape: Shape::Via {
            p: blocker,
            diameter: mm(0.6),
            layers: (0, 1),
        },
        locked: true,
    });
    let cp = ConstClearance(s.clearance);
    let cursor = Pt::new(30 * MM, bottom(&s) - 3 * MM);
    let mut times = Vec::new();
    for fb in [ShoveFallback::Limit, ShoveFallback::Walkaround] {
        let mut pr = PairRouter::new(&w, &cp, style(0));
        pr.mode = PairMode::Shove;
        pr.shove_fallback = fb;
        pr.start(sp, sn);
        let t0 = Instant::now();
        pr.update(cursor);
        times.push(t0.elapsed().as_secs_f64() * 1e3);
        let pv = pr.preview();
        assert!(pv.shove_fallback.is_some(), "{fb:?}");
        if fb == ShoveFallback::Limit {
            assert!(pv.clean && !pv.reached, "{pv:?}");
            assert!(!pv.changed.is_empty(), "the bus is shoved");
            let lowest = pv
                .items
                .iter()
                .filter_map(|it| match it.shape {
                    Shape::Track { a, b, .. } => Some(a.y.min(b.y)),
                    _ => None,
                })
                .min()
                .unwrap();
            assert!(lowest > blocker.y, "pair stops before the via: {lowest}");
            assert!(lowest < s.y_top, "pair entered the bus: {lowest}");
            let tx = pr.commit().expect("clean limited pair commits");
            assert_eq!(violations(&apply(&w, &tx), &cp), vec![]);
        } else {
            assert!(pv.changed.is_empty(), "walkaround fallback moves nothing");
        }
    }
    eprintln!(
        "pair shove limit update {:.2} ms (walkaround fallback {:.2} ms)",
        times[0], times[1]
    );
}

/// Via-pair shove: a free track on the via layer where the via pair lands; walkaround mode
/// refuses the layer change, shove mode pushes the track out of both vias (the members push
/// as two heads ending in their vias) and the session commits clean.
#[test]
fn via_pair_shoves_track_on_other_layer() {
    let via = PairVia {
        diameter: mm(0.6),
        layers: (0, 1),
    };
    let (sp, sn) = (Pt::new(0, mm(0.175)), Pt::new(0, -mm(0.175)));
    let cursor = Pt::new(10 * MM, 0);
    // where the vias land on an empty board
    let empty = World::new(MM);
    let cp = ConstClearance(mm(0.125));
    let mut pr = PairRouter::new(&empty, &cp, style(0));
    pr.start(sp, sn);
    pr.update(cursor);
    let pv = pr.switch_layer(1, via).unwrap();
    let vp = pv
        .items
        .iter()
        .find_map(|it| match it.shape {
            Shape::Via { p, .. } if it.net == NET_P => Some(p),
            _ => None,
        })
        .unwrap();
    let mut w = World::new(MM);
    let blocker = w.insert(Item {
        id: 0,
        net: NetId(9),
        shape: Shape::Track {
            // across the positive via, on the far side from the negative one
            a: Pt::new(vp.x - 5 * MM, vp.y + vp.y.signum() * mm(0.2)),
            b: Pt::new(vp.x + 5 * MM, vp.y + vp.y.signum() * mm(0.2)),
            width: mm(0.2),
            layer: 1,
        },
        locked: false,
    });
    for mode in [PairMode::Walkaround, PairMode::Shove] {
        let mut pr = PairRouter::new(&w, &cp, style(0));
        pr.mode = mode;
        pr.start(sp, sn);
        pr.update(cursor);
        let res = pr.switch_layer(1, via);
        if mode == PairMode::Walkaround {
            assert_eq!(res.err(), Some(tr_route::diffpair::PairError::ViaBlocked));
            continue;
        }
        let pv = res.expect("vias shove the track");
        // previews are relative to the board passed in: the pushed track shows as removed
        assert_eq!(pv.removed, vec![blocker]);
        assert!(!pv.changed.is_empty());
        pr.update(Pt::new(20 * MM, 0));
        let tx = pr.commit().expect("clean");
        assert!(tx.removed.contains(&blocker), "track on layer 1 was pushed");
        assert_eq!(violations(&apply(&w, &tx), &cp), vec![]);
    }
}

/// Via-pair shove with a victim on the new layer running along the via axis (through both
/// vias): the bar between the vias has free ends there, so the victim is walked around a via.
#[test]
fn via_pair_shove_pushes_collinear_victim() {
    let via = PairVia {
        diameter: mm(0.6),
        layers: (0, 1),
    };
    let (sp, sn) = (Pt::new(0, mm(0.175)), Pt::new(0, -mm(0.175)));
    let cursor = Pt::new(10 * MM, 0);
    let cp = ConstClearance(mm(0.125));
    let empty = World::new(MM);
    let mut pr = PairRouter::new(&empty, &cp, style(0));
    pr.start(sp, sn);
    pr.update(cursor);
    let pv = pr.switch_layer(1, via).unwrap();
    let vx = pv
        .items
        .iter()
        .find_map(|it| match it.shape {
            Shape::Via { p, .. } => Some(p.x),
            _ => None,
        })
        .unwrap();
    let mut w = World::new(MM);
    w.insert(Item {
        id: 0,
        net: NetId(9),
        shape: Shape::Track {
            a: Pt::new(vx, -5 * MM),
            b: Pt::new(vx, 5 * MM),
            width: mm(0.2),
            layer: 1,
        },
        locked: false,
    });
    let mut pr = PairRouter::new(&w, &cp, style(0));
    pr.mode = PairMode::Shove;
    pr.start(sp, sn);
    pr.update(cursor);
    // the bar off the arriving layer has free ends: the victim is walked around one via
    pr.switch_layer(1, via).expect("collinear victim pushed");
    pr.update(Pt::new(20 * MM, 0));
    // the preview on the new layer still shows the victim moved by the via pair (base ids)
    let pv = pr.preview();
    let victim = w.iter().next().unwrap().id;
    assert_eq!(pv.removed, vec![victim]);
    let mut shown = w.clone();
    shown.remove(victim);
    for it in pv.items.iter().chain(&pv.changed) {
        shown.insert(it.clone());
    }
    assert_eq!(violations(&shown, &cp), vec![]);
    let tx = pr.commit().expect("clean");
    assert_eq!(violations(&apply(&w, &tx), &cp), vec![]);
    assert!(
        tx.removed.contains(&w.iter().next().unwrap().id),
        "victim moved"
    );
}
