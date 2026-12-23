//! Differential-pair routing.

use crate::common;
use crate::perf;

use std::time::Instant;

use tr_model::{mm, Board, Layer, PadShape, Point, Range3, Rect, RuleKind, Scope};
use tr_route::diffpair::{offset_path, route_pair, tune_skew, PairStyle};
use tr_route::gen::{dense_two_layer, DenseBoardSpec, Rng};
use tr_route::geom::{dist_seg_seg, Pt};
use tr_route::item::{ConstClearance, Item, NetId, Shape};
use tr_route::line::CornerMode;
use tr_route::model::{import, BoardRules};
use tr_route::tune::TuneStatus;
use tr_route::world::World;

/// Updates a pair tuning session at `c` until it is settled (run 32: an update may stop at the
/// effort cap and refine on the following idle frames); the settled result, the slowest frame
/// in ms and the frame count.
fn update_settled(
    ts: &mut tr_route::diffpair::PairTuneSession,
    c: Pt,
) -> (tr_route::diffpair::PairTune, f64, usize) {
    let mut max: f64 = 0.0;
    for frames in 1..=200 {
        // run 83: thread CPU time – a busy neighbour test thread does not count
        let (r, ms) = common::gate_timed(|| ts.update(c).unwrap().clone());
        max = max.max(ms);
        if ts.is_settled() {
            return (r, max, frames);
        }
    }
    panic!("pair tuning never settles");
}

const CORNER: CornerMode = CornerMode::Mitred45 {
    diagonal_first: false,
};
const CL: i64 = 12_500_000; // 0.125 mm

fn style() -> PairStyle {
    PairStyle {
        net_p: NetId(1),
        net_n: NetId(2),
        width: mm(0.15),
        gap: mm(0.2),
        layer: 0,
        max_uncoupled: mm(2.0),
    }
}

/// Minimum centre distance between the coupled parts (stubs excluded).
fn coupled_min_distance(p: &[Pt], n: &[Pt]) -> f64 {
    let mut m = f64::INFINITY;
    for a in p.windows(2).skip(1) {
        for b in n.windows(2).skip(1) {
            m = m.min(dist_seg_seg(a[0], a[1], b[0], b[1]));
        }
    }
    m
}

#[test]
fn offset_of_octilinear_path_keeps_distance() {
    let c = [
        Pt::new(0, 0),
        Pt::new(mm(5.0), 0),
        Pt::new(mm(8.0), mm(3.0)),
        Pt::new(mm(8.0), mm(9.0)),
    ];
    let d = mm(0.175) as f64;
    for side in [1.0, -1.0] {
        let o = offset_path(&c, side * d);
        for (a, b) in o.windows(2).zip(c.windows(2)) {
            // each offset segment is parallel to its source at distance d (±rounding)
            let e = tr_route::geom::dist_point_seg(
                Pt::new((a[0].x + a[1].x) / 2, (a[0].y + a[1].y) / 2),
                b[0],
                b[1],
            );
            assert!((e - d).abs() < 2.0, "{e} vs {d}");
        }
    }
}

#[test]
fn straight_pair_is_parallel_at_gap() {
    let w = World::new(mm(1.0));
    let st = style();
    let cp = ConstClearance(CL);
    let r = route_pair(
        &w,
        &cp,
        &st,
        Pt::new(0, mm(0.2)),
        Pt::new(0, -mm(0.2)),
        Pt::new(mm(10.0), 0),
        CORNER,
        64,
    );
    assert!(r.reached && r.clean && r.uncoupled_ok, "{r:?}");
    // never below the pitch (members offset by pitch / 2 + MEMBER_MARGIN, rounded)
    let m = 2.0 * tr_route::diffpair::MEMBER_MARGIN;
    let dmin = coupled_min_distance(&r.p, &r.n) - st.pitch() as f64;
    assert!(
        (m - 2.0..=m + 2.0).contains(&dmin),
        "centre distance pitch {dmin:+}"
    );
    assert!(
        r.p.iter().skip(1).all(|q| q.y > 0) && r.n.iter().skip(1).all(|q| q.y < 0),
        "P above, N below"
    );
    assert!(r.skew() < 1.0);
}

#[test]
fn pair_walks_around_a_via_and_stays_coupled() {
    let mut w = World::new(mm(1.0));
    w.insert(Item {
        id: 0,
        net: NetId(9),
        shape: Shape::Via {
            p: Pt::new(mm(5.0), 0),
            diameter: mm(0.6),
            layers: (0, 1),
        },
        locked: false,
    });
    let st = style();
    let cp = ConstClearance(CL);
    let r = route_pair(
        &w,
        &cp,
        &st,
        Pt::new(0, mm(0.2)),
        Pt::new(0, -mm(0.2)),
        Pt::new(mm(10.0), 0),
        CORNER,
        64,
    );
    assert!(r.reached, "{r:?}");
    assert!(r.clean, "{r:?}");
    assert!(r.centre.len() > 2, "detour");
    assert!(coupled_min_distance(&r.p, &r.n) >= st.pitch() as f64 - 2.0);
}

#[test]
fn skew_tuning_after_a_turn() {
    let w = World::new(mm(1.0));
    let st = style();
    let cp = ConstClearance(CL);
    let mut r = route_pair(
        &w,
        &cp,
        &st,
        Pt::new(0, mm(0.2)),
        Pt::new(0, -mm(0.2)),
        Pt::new(mm(12.0), mm(8.0)),
        CORNER,
        64,
    );
    assert!(r.reached && r.clean);
    let before = r.skew();
    assert!(
        before > mm(0.05) as f64,
        "a 45° turn creates skew: {before}"
    );
    let tol = mm(0.01) as f64;
    let status = tune_skew(&w, &cp, &st, &mut r, tol);
    assert_eq!(status, TuneStatus::Reached);
    assert!(r.skew() <= tol, "skew {} after tuning", r.skew());
    assert!(r.clean, "tuned pair is clean");
}

#[test]
fn style_from_rules() {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(20.0, 20.0)));
    let p = b.net("USB_P");
    let n = b.net("USB_N");
    b.add_diff_pair("USB", p, n);
    b.add_rule(
        "usb",
        1,
        Scope::DiffPair("USB".into()),
        Scope::All,
        RuleKind::DiffPair {
            width: Range3::fixed(mm(0.18)),
            gap: Range3::fixed(mm(0.15)),
            max_uncoupled: mm(1.0),
        },
    );
    let board = b.build();
    let pair = board.diff_pairs().iter().next().unwrap().clone();
    let st = PairStyle::from_rules(&board, &pair, 0);
    assert_eq!(
        (st.width, st.gap, st.max_uncoupled),
        (mm(0.18), mm(0.15), mm(1.0))
    );
    assert_eq!((st.net_p, st.net_n), (p, n));
}

/// Pair from two SMD pads on an tr-model board, rule clearance, other copper around.
#[test]
fn pair_from_pads_on_board() {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(30.0, 20.0)));
    let p = b.net("D_P");
    let n = b.net("D_N");
    let gnd = b.net("GND");
    b.add_diff_pair("D", p, n);
    b.add_smd_pad(
        None,
        "1",
        Point::mm(2.0, 10.25),
        Layer::Copper(0),
        PadShape::rect(mm(0.6), mm(0.3)),
        Some(p),
    );
    b.add_smd_pad(
        None,
        "2",
        Point::mm(2.0, 9.75),
        Layer::Copper(0),
        PadShape::rect(mm(0.6), mm(0.3)),
        Some(n),
    );
    b.add_via(Point::mm(12.0, 10.0), mm(0.6), mm(0.3), Some(gnd));
    b.add_track(
        Layer::Copper(0),
        Point::mm(20.0, 5.0),
        Point::mm(20.0, 9.0),
        mm(0.25),
        Some(gnd),
    );
    let board = b.build();
    let pair = board.diff_pairs().iter().next().unwrap().clone();
    let w = import(&board);
    let cp = BoardRules::new(&board);
    let mut st = PairStyle::from_rules(&board, &pair, 0);
    st.gap = mm(0.2);
    let r = route_pair(
        &w,
        &cp,
        &st,
        Point::mm(2.0, 10.25),
        Point::mm(2.0, 9.75),
        Point::mm(26.0, 10.0),
        CORNER,
        64,
    );
    assert!(r.reached && r.clean, "{r:?}");
    assert!(r.uncoupled.0 < mm(1.0) as f64 && r.uncoupled.1 < mm(1.0) as f64);
}

/// Budget: pair update < 16 ms p95 on the dense synthetic board (release).
#[test]
fn timing_perf_pair_update_p95() {
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(CL);
    let st = PairStyle {
        net_p: NetId(u64::MAX - 2),
        net_n: NetId(u64::MAX - 3),
        ..style()
    };
    let mut rng = Rng::new(11);
    let mut times = Vec::new();
    let mut reached = 0;
    let mut clean = 0;
    let n = 200;
    while times.len() < n {
        let c = Pt::new(rng.range(mm(2.0), mm(38.0)), rng.range(mm(2.0), mm(38.0)));
        let e = Pt::new(rng.range(mm(2.0), mm(38.0)), rng.range(mm(2.0), mm(38.0)));
        let (sp, sn) = (c + Pt::new(0, mm(0.175)), c - Pt::new(0, mm(0.175)));
        let probe = |q: Pt| Item {
            id: 0,
            net: st.net_p,
            shape: Shape::Track {
                a: q,
                b: q,
                width: st.width,
                layer: 0,
            },
            locked: false,
        };
        if !w.colliding(&probe(sp), &cp).is_empty() || !w.colliding(&probe(sn), &cp).is_empty() {
            continue;
        }
        let t0 = Instant::now();
        let r = route_pair(&w, &cp, &st, sp, sn, e, CORNER, 64);
        times.push(t0.elapsed().as_secs_f64() * 1e3);
        reached += r.reached as usize;
        clean += r.clean as usize;
    }
    times.sort_by(f64::total_cmp);
    let p95 = times[n * 95 / 100];
    println!(
        "pair update: n={n} p50={:.3} ms p95={:.3} ms max={:.3} ms reached={reached} clean={clean}",
        times[n / 2],
        p95,
        times[n - 1]
    );
    // random start axis vs cursor direction includes hairpins the pair cannot make; `clean`
    // reports them truthfully – regression guard on the rate
    assert!(clean * 100 >= 70 * n, "clean rate {clean}/{n}");
    if !cfg!(debug_assertions) {
        assert!(p95 < perf::slacked(16.0), "pair p95 {p95} ms over budget");
    }
}

#[test]
fn pair_router_session_commits_tuned_pair() {
    use tr_route::diffpair::PairRouter;
    let w = World::new(mm(1.0));
    let cp = ConstClearance(CL);
    let mut pr = PairRouter::new(&w, &cp, style());
    pr.skew_tolerance = mm(0.01) as f64;
    assert!(pr.update(Pt::new(mm(5.0), 0)).is_none(), "not routing yet");
    pr.start(Pt::new(0, mm(0.2)), Pt::new(0, -mm(0.2)));
    let pv = pr.update(Pt::new(mm(12.0), mm(8.0))).unwrap().clone();
    assert!(pv.reached && pv.clean);
    let tx = pr.commit().expect("clean pair");
    assert!(!pr.is_routing());
    let (mut lp, mut ln) = (0.0, 0.0);
    for it in &tx.added {
        let Shape::Track { a, b, .. } = it.shape else {
            panic!()
        };
        let l = tr_route::geom::path_length(&[a, b]);
        if it.net == style().net_p {
            lp += l
        } else {
            ln += l
        }
    }
    assert!(
        (lp - ln).abs() <= mm(0.01) as f64,
        "committed pair is skew-tuned: {lp} vs {ln}"
    );
}

#[test]
fn pair_length_tuning_grows_both_members() {
    use tr_route::diffpair::{pair_meander_settings, tune_pair};
    use tr_route::tune::MeanderStyle;
    let w = World::new(mm(1.0));
    let st = style();
    let cp = ConstClearance(CL);
    for style_ in [MeanderStyle::Accordion, MeanderStyle::Trombone] {
        let mut r = route_pair(
            &w,
            &cp,
            &st,
            Pt::new(0, mm(0.175)),
            Pt::new(0, -mm(0.175)),
            Pt::new(mm(20.0), 0),
            CORNER,
            64,
        );
        let (lp0, ln0) = r.lengths();
        let target = (lp0 + ln0) / 2.0 + mm(6.0) as f64;
        let ms = pair_meander_settings(&st, style_);
        let status = tune_pair(&w, &cp, &st, &mut r, target, &ms, CORNER);
        assert_eq!(status, TuneStatus::Reached, "{style_:?}");
        assert!(r.clean, "{style_:?}");
        let (lp, ln) = r.lengths();
        assert!(
            ((lp + ln) / 2.0 - target).abs() <= ms.tolerance,
            "{lp} {ln} {target}"
        );
        assert!(
            lp > lp0 + mm(5.0) as f64 && ln > ln0 + mm(5.0) as f64,
            "both grow"
        );
        assert!(
            (lp - ln).abs() < mm(0.3) as f64,
            "skew stays small: {}",
            lp - ln
        );
        assert!(r.centre.len() > 6, "meanders in the centreline");
        // members keep the pair gap where coupled
        assert!(coupled_min_distance(&r.p, &r.n) >= st.pitch() as f64 - 2.0);
    }
}

#[test]
fn pair_length_tuning_in_a_channel_is_short_but_clean() {
    use tr_route::diffpair::{pair_meander_settings, tune_pair};
    use tr_route::tune::MeanderStyle;
    let mut w = World::new(mm(1.0));
    for y in [mm(0.9), -mm(0.9)] {
        w.insert(Item {
            id: 0,
            net: NetId(9),
            shape: Shape::Track {
                a: Pt::new(-mm(5.0), y),
                b: Pt::new(mm(25.0), y),
                width: mm(0.2),
                layer: 0,
            },
            locked: false,
        });
    }
    let st = style();
    let cp = ConstClearance(CL);
    let mut r = route_pair(
        &w,
        &cp,
        &st,
        Pt::new(0, mm(0.175)),
        Pt::new(0, -mm(0.175)),
        Pt::new(mm(20.0), 0),
        CORNER,
        64,
    );
    assert!(r.clean);
    let (a, b) = r.lengths();
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    let status = tune_pair(
        &w,
        &cp,
        &st,
        &mut r,
        (a + b) / 2.0 + mm(5.0) as f64,
        &ms,
        CORNER,
    );
    assert!(matches!(status, TuneStatus::Short { .. }), "{status:?}");
    assert!(r.clean);
}

#[test]
fn pair_router_commit_tunes_length_and_skew() {
    use tr_route::diffpair::PairRouter;
    let w = World::new(mm(1.0));
    let cp = ConstClearance(CL);
    let mut pr = PairRouter::new(&w, &cp, style());
    pr.skew_tolerance = mm(0.01) as f64;
    pr.target_length = mm(30.0) as f64;
    pr.start(Pt::new(0, mm(0.2)), Pt::new(0, -mm(0.2)));
    pr.update(Pt::new(mm(14.0), mm(6.0))).unwrap();
    let tx = pr.commit().expect("clean pair");
    let (mut lp, mut ln) = (0.0, 0.0);
    for it in &tx.added {
        let Shape::Track { a, b, .. } = it.shape else {
            panic!()
        };
        let l = tr_route::geom::path_length(&[a, b]);
        if it.net == style().net_p {
            lp += l
        } else {
            ln += l
        }
    }
    assert!((lp - ln).abs() <= mm(0.01) as f64 + 1.0, "skew {lp} {ln}");
    let mean = (lp + ln) / 2.0;
    assert!(
        (mean - mm(30.0) as f64).abs() < mm(0.05) as f64,
        "mean {mean}"
    );
}

/// Pair-router commits on a pair that turns left with its shorter (inner) member running along
/// a locked wall over its whole length: the pair bumps go to the other side, and inside their
/// U the shorter member is only a gap wide – no room for skew meanders at the usual bump
/// spacing. Returns the committed member lengths (P, N) for `target` (0: untuned, no skew
/// tuning) and the untuned mean.
fn boxed_in_skew_commit(target_over: Option<f64>) -> (f64, f64, f64, f64) {
    use tr_route::diffpair::{offset_path, PairRouter};
    let st = style();
    let h = st.pitch() / 2;
    let cp = ConstClearance(CL);
    let (p0, n0, end) = (Pt::new(0, h), Pt::new(0, -h), Pt::new(mm(15.0), mm(5.0)));
    let members = |w: &World, target: f64, skew: bool| {
        let mut pr = PairRouter::new(w, &cp, st);
        if skew {
            pr.skew_tolerance = mm(0.01) as f64;
        }
        pr.target_length = target;
        pr.start(p0, n0);
        pr.update(end).unwrap();
        let tx = pr.commit().expect("clean pair");
        let mut after = w.clone();
        for id in &tx.removed {
            after.remove(*id);
        }
        let (mut ps, mut ns) = (Vec::new(), Vec::new());
        for it in &tx.added {
            after.insert(it.clone());
            if let Shape::Track { a, b, .. } = it.shape {
                if it.net == st.net_p {
                    ps.push((a, b));
                } else {
                    ns.push((a, b));
                }
            }
        }
        let bad: usize = after.iter().map(|it| after.colliding(it, &cp).len()).sum();
        assert_eq!(bad, 0);
        (ps, ns)
    };
    let len = |v: &[(Pt, Pt)]| -> f64 {
        v.iter()
            .map(|(a, b)| tr_route::geom::path_length(&[*a, *b]))
            .sum()
    };
    // the untuned pair: P is the inner member of the left turn
    let (ps, ns) = members(&World::new(mm(1.0)), 0.0, false);
    assert!(
        len(&ps) + (mm(0.05) as f64) < len(&ns),
        "{} {}",
        len(&ps),
        len(&ns)
    );
    let now = (len(&ps) + len(&ns)) / 2.0;
    // a locked wall along P's outer side, just clear of it
    let mut pp: Vec<Pt> = vec![ps[0].0];
    pp.extend(ps.iter().map(|s| s.1));
    let wall = offset_path(&pp, (st.width + CL + mm(0.02)) as f64);
    let mut w = World::new(mm(1.0));
    for s in wall.windows(2) {
        w.insert(Item {
            id: 0,
            net: NetId(9),
            shape: Shape::Track {
                a: s[0],
                b: s[1],
                width: st.width,
                layer: 0,
            },
            locked: true,
        });
    }
    let target = match target_over {
        Some(t) => now + t,
        // just under the longest pair the usual bump spacing reaches here (length only)
        None => {
            let (ps, ns) = members(&w, now + mm(40.0) as f64, false);
            (len(&ps) + len(&ns)) / 2.0 - mm(0.05) as f64
        }
    };
    let (ps, ns) = members(&w, target, true);
    (len(&ps), len(&ns), target, now)
}

/// Run 57: a boxed-in shorter member (see `boxed_in_skew_commit`) gets its skew meanders inside
/// wider pair bumps: the commit re-tunes with the bump spacing widened by two skew-bump
/// spacings when the skew meanders found no room – skew equalised, target reached. Before, the
/// commit kept the skew (run 52's fallback).
#[test]
fn pair_router_commit_widens_the_pair_bumps_for_a_boxed_in_skew() {
    let (lp, ln, target, _) = boxed_in_skew_commit(Some(mm(3.0) as f64));
    assert!((lp - ln).abs() <= mm(0.01) as f64 + 1.0, "skew {lp} {ln}");
    let mean = (lp + ln) / 2.0;
    assert!(
        (mean - target).abs() < mm(0.01) as f64,
        "mean {mean} target {target}"
    );
}

/// Run 57 (failing-first test for run 52's router-commit fallback): as above, but the target
/// lies just under what the usual bump spacing reaches – the wider bumps cannot reach it. The
/// commit takes the full-target length tune (target reached, skew kept) instead of the pair
/// aimed half the skew low for skew meanders that never get placed.
#[test]
fn pair_router_commit_reaches_the_target_when_the_skew_finds_no_room() {
    let (lp, ln, target, _) = boxed_in_skew_commit(None);
    // the skew found no room (else this test does not exercise the fallback)
    assert!(ln - lp > mm(0.05) as f64, "skew {lp} {ln}");
    let mean = (lp + ln) / 2.0;
    assert!(
        (mean - target).abs() < mm(0.01) as f64,
        "mean {mean} target {target} skew {}",
        ln - lp
    );
}

/// Run 57: the tuning session on a pair whose shorter member runs along a locked wall (pair
/// bumps to the other side, a gap inside every U): the skew meanders get wider pair bumps
/// (spacing + two skew-bump spacings) – skew equalised, target reached. Before, run 52's
/// target-first retry reached the length and kept the skew.
#[test]
fn pair_tune_widens_the_pair_bumps_for_a_boxed_in_skew() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::geom::path_length;
    use tr_route::tune::{MeanderStyle, TuneStatus};
    let st = style();
    let h = st.pitch() / 2;
    let p = [Pt::new(-mm(0.7), h), Pt::new(mm(12.0), h)];
    let n = [Pt::new(0, -h), Pt::new(mm(12.0), -h)];
    let mut w = World::new(mm(1.0));
    let seg = |a: Pt, b: Pt, net: NetId, locked: bool| Item {
        id: 0,
        net,
        shape: Shape::Track {
            a,
            b,
            width: st.width,
            layer: 0,
        },
        locked,
    };
    w.insert(seg(p[0], p[1], st.net_p, false));
    let nid = w.insert(seg(n[0], n[1], st.net_n, false));
    let y = -h - st.width - CL - mm(0.02);
    w.insert(seg(
        Pt::new(-mm(2.0), y),
        Pt::new(mm(14.0), y),
        NetId(9),
        true,
    ));
    let cp = ConstClearance(CL);
    let now = (path_length(&p) + path_length(&n)) / 2.0;
    let target = now + mm(3.0) as f64;
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    let tol = mm(0.02) as f64;
    let mut ts = PairTuneSession::new(&w, &cp, st, ms, target);
    ts.skew_tolerance = tol;
    ts.start(nid, Pt::new(mm(1.0), -h)).unwrap();
    let (r, _, _) = update_settled(&mut ts, Pt::new(mm(11.0), -h));
    let skew = (r.lengths.0 - r.lengths.1).abs();
    assert!(
        skew <= tol && r.status == TuneStatus::Reached,
        "skew {skew} {:?}",
        r.status
    );
    let tx = ts.commit().expect("committed");
    let mut after = w.clone();
    for id in &tx.removed {
        after.remove(*id);
    }
    for it in &tx.added {
        after.insert(it.clone());
    }
    let bad: usize = after.iter().map(|it| after.colliding(it, &cp).len()).sum();
    assert_eq!(bad, 0);
}

#[test]
fn timing_perf_pair_tune_p95() {
    use tr_route::diffpair::{pair_meander_settings, tune_pair};
    use tr_route::tune::MeanderStyle;
    let spec = DenseBoardSpec::default();
    let w = dense_two_layer(&spec);
    let st = style();
    let cp = ConstClearance(CL);
    let mut times = Vec::new();
    let mut rng = Rng::new(7);
    let mut reached = 0;
    while times.len() < 60 {
        let s0 = Pt::new(rng.range(mm(4.0), mm(30.0)), rng.range(mm(4.0), mm(30.0)));
        let e = Pt::new(
            s0.x + rng.range(mm(5.0), mm(10.0)),
            s0.y + rng.range(-mm(3.0), mm(3.0)),
        );
        let mut r = route_pair(
            &w,
            &cp,
            &st,
            Pt::new(s0.x, s0.y + mm(0.175)),
            Pt::new(s0.x, s0.y - mm(0.175)),
            e,
            CORNER,
            64,
        );
        if !r.clean || r.centre.len() < 2 {
            continue;
        }
        let (a, b) = r.lengths();
        let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
        let t = Instant::now();
        let status = tune_pair(
            &w,
            &cp,
            &st,
            &mut r,
            (a + b) / 2.0 + mm(2.0) as f64,
            &ms,
            CORNER,
        );
        times.push(t.elapsed().as_secs_f64() * 1e3);
        assert!(r.clean);
        if status == TuneStatus::Reached {
            reached += 1;
        }
    }
    times.sort_by(f64::total_cmp);
    let p95 = times[times.len() * 95 / 100];
    eprintln!(
        "pair tune (dense board, +2 mm): reached {reached}/60, p50 {:.3} ms p95 {p95:.3} ms",
        times[times.len() / 2]
    );
    if !cfg!(debug_assertions) {
        assert!(p95 < perf::slacked(16.0), "pair tune p95 {p95}");
    }
}

/// Gateway search: a via right in front of the pad pair blocks the default lead-in (one pitch
/// straight ahead); the router escapes sideways and still reaches the cursor cleanly.
#[test]
fn blocked_lead_in_finds_a_gateway() {
    let mut w = World::new(mm(1.0));
    w.insert(Item {
        id: 0,
        net: NetId(9),
        shape: Shape::Via {
            p: Pt::new(mm(1.0), 0),
            diameter: mm(0.6),
            layers: (0, 1),
        },
        locked: true,
    });
    let cp = ConstClearance(CL);
    let (sp, sn) = (Pt::new(0, mm(0.175)), Pt::new(0, -mm(0.175)));
    let t0 = Instant::now();
    let r = route_pair(
        &w,
        &cp,
        &style(),
        sp,
        sn,
        Pt::new(mm(10.0), mm(3.0)),
        CORNER,
        64,
    );
    let ms = t0.elapsed().as_secs_f64() * 1e3;
    assert!(r.clean && r.reached && r.uncoupled_ok, "{r:?}");
    assert_eq!(r.p[0], sp);
    assert_eq!(r.n[0], sn);
    eprintln!(
        "gateway: {ms:.2} ms, stubs {:.2}/{:.2} mm",
        r.uncoupled.0 / mm(1.0) as f64,
        r.uncoupled.1 / mm(1.0) as f64
    );
}

/// Interactive pair tuning on an existing pair (with pad stubs): meanders only in the dragged
/// coupled stretch, both members grow by the same length (skew unchanged), the pitch is kept,
/// ends fixed, clean next to a neighbour track, one transaction, deterministic.
#[test]
fn pair_tune_session_tunes_an_existing_pair() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneError, PairTuneSession};
    use tr_route::geom::path_length;
    use tr_route::tune::MeanderStyle;
    let st = style();
    let pitch = st.pitch();
    let mut w = World::new(mm(1.0));
    // centreline (0,0)→(40,0); members at ±pitch/2 with short stubs from pads 0.6 mm apart
    let centre = [Pt::new(mm(1.0), 0), Pt::new(mm(39.0), 0)];
    let (cp_, cn_) = (
        offset_path(&centre, pitch as f64 / 2.0),
        offset_path(&centre, -(pitch as f64) / 2.0),
    );
    let mut p = vec![Pt::new(0, mm(0.3))];
    p.extend(cp_.iter().copied());
    p.push(Pt::new(mm(40.0), mm(0.3)));
    let mut n = vec![Pt::new(0, -mm(0.3))];
    n.extend(cn_.iter().copied());
    n.push(Pt::new(mm(40.0), -mm(0.3)));
    // which offset side is +y?
    if p[1].y < 0 {
        std::mem::swap(&mut p, &mut n);
        p[0].y = mm(0.3);
        n[0].y = -mm(0.3);
        let l = p.len() - 1;
        p[l].y = mm(0.3);
        n[l].y = -mm(0.3);
    }
    let seg = |a: Pt, b: Pt, net: NetId| Item {
        id: 0,
        net,
        shape: Shape::Track {
            a,
            b,
            width: st.width,
            layer: 0,
        },
        locked: false,
    };
    for s in p.windows(2) {
        w.insert(seg(s[0], s[1], st.net_p));
    }
    for s in n.windows(2) {
        w.insert(seg(s[0], s[1], st.net_n));
    }
    // neighbour track 3 mm above
    w.insert(seg(
        Pt::new(0, mm(3.0)),
        Pt::new(mm(40.0), mm(3.0)),
        NetId(50),
    ));
    let cp = ConstClearance(CL);
    let skew0 = (path_length(&p) - path_length(&n)).abs();
    let mean0 = (path_length(&p) + path_length(&n)) / 2.0;
    let target = mean0 + mm(4.0) as f64;
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    let mut ts = PairTuneSession::new(&w, &cp, st, ms, target);
    assert_eq!(
        ts.update(Pt::new(0, 0)).err(),
        Some(PairTuneError::NotTuning)
    );
    // grab the middle segment of p at x = 10 mm, drag to x = 30 mm
    let grab = Pt::new(mm(10.0), p[1].y);
    let mid_id = w
        .iter()
        .find(|it| it.net == st.net_p && it.bbox().min.x < mm(10.0) && it.bbox().max.x > mm(10.0))
        .unwrap()
        .id;
    ts.start(mid_id, grab).unwrap();
    let t0 = Instant::now();
    let r = ts.update(Pt::new(mm(30.0), mm(0.5))).unwrap().clone();
    let ms_t = t0.elapsed().as_secs_f64() * 1e3;
    assert_eq!(r.status, TuneStatus::Reached, "{:?}", r.status);
    let mean = (r.lengths.0 + r.lengths.1) / 2.0;
    assert!(
        (mean - target).abs() <= ms.tolerance + 2.0,
        "{mean} vs {target}"
    );
    let skew = (r.lengths.0 - r.lengths.1).abs();
    assert!(
        (skew - skew0).abs() < mm(0.01) as f64,
        "skew {skew0} → {skew}"
    );
    // bumps inside the dragged stretch, ends fixed
    for q in r.p.iter().chain(&r.n).filter(|q| q.y.abs() > mm(0.3)) {
        assert!(
            q.x >= mm(10.0) - mm(0.5) && q.x <= mm(30.0) + mm(0.5),
            "{q:?}"
        );
    }
    assert_eq!((r.p[0], *r.p.last().unwrap()), (p[0], *p.last().unwrap()));
    assert_eq!((r.n[0], *r.n.last().unwrap()), (n[0], *n.last().unwrap()));
    // coupled: every vertex of one member within ~pitch of the other (stubs excluded)
    let near = |q: Pt, other: &[Pt]| {
        other
            .windows(2)
            .map(|s| tr_route::geom::dist_point_seg(q, s[0], s[1]))
            .fold(f64::MAX, f64::min)
    };
    for q in r.p.iter().filter(|q| q.x > mm(2.0) && q.x < mm(38.0)) {
        assert!(near(*q, &r.n) <= pitch as f64 * 1.1 + 2.0, "{q:?}");
    }
    // clean: board without the pair + new members
    let tx = {
        let again = ts.update(Pt::new(mm(30.0), mm(0.5))).unwrap().clone();
        assert_eq!(again, r, "deterministic");
        ts.commit().expect("transaction")
    };
    let mut after = w.clone();
    for id in &tx.removed {
        after.remove(*id);
    }
    for it in &tx.added {
        after.insert(it.clone());
    }
    let bad: usize = after.iter().map(|it| after.colliding(it, &cp).len()).sum();
    assert_eq!(bad, 0);
    eprintln!(
        "pair tune session {ms_t:.2} ms, {} bumps, mean +{:.2} mm",
        r.bumps,
        (mean - mean0) / mm(1.0) as f64
    );
}

/// Pair tuning session with skew tuning: a pair whose positive member has a longer stub is
/// tuned to the target mean length and equalised within the skew tolerance.
#[test]
fn pair_tune_session_also_fixes_skew() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::geom::path_length;
    use tr_route::tune::MeanderStyle;
    let st = style();
    let pitch = st.pitch();
    let h = pitch / 2;
    // p: start stub 1 mm long (from further left), n: short stub
    let p = vec![
        Pt::new(-mm(1.0), h),
        Pt::new(mm(1.0), h),
        Pt::new(mm(39.0), h),
        Pt::new(mm(40.0), h),
    ];
    let n = vec![
        Pt::new(0, -h),
        Pt::new(mm(1.0), -h),
        Pt::new(mm(39.0), -h),
        Pt::new(mm(40.0), -h),
    ];
    let mut w = World::new(mm(1.0));
    let seg = |a: Pt, b: Pt, net: NetId| Item {
        id: 0,
        net,
        shape: Shape::Track {
            a,
            b,
            width: st.width,
            layer: 0,
        },
        locked: false,
    };
    // one segment per member (collinear vertices merge into chains anyway)
    w.insert(seg(p[0], p[3], st.net_p));
    let nid = w.insert(seg(n[0], n[3], st.net_n));
    let cp = ConstClearance(CL);
    let (lp, ln) = (path_length(&p), path_length(&n));
    let target = (lp + ln) / 2.0 + mm(3.0) as f64;
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    let mut ts = PairTuneSession::new(&w, &cp, st, ms, target);
    ts.skew_tolerance = mm(0.02) as f64;
    ts.start(nid, Pt::new(mm(8.0), -h)).unwrap();
    let r = ts.update(Pt::new(mm(32.0), -h)).unwrap().clone();
    let (la, lb) = r.lengths;
    assert!(
        (la - lb).abs() <= mm(0.02) as f64 + 2.0,
        "skew {} ",
        (la - lb).abs()
    );
    let mean = (la + lb) / 2.0;
    assert!(
        (mean - target).abs() <= mm(0.05) as f64,
        "mean {mean} target {target} ({:?})",
        r.status
    );
    let tx = ts.commit().unwrap();
    let mut after = w.clone();
    for id in &tx.removed {
        after.remove(*id);
    }
    for it in &tx.added {
        after.insert(it.clone());
    }
    let bad: usize = after.iter().map(|it| after.colliding(it, &cp).len()).sum();
    assert_eq!(bad, 0);
}

/// Pair tuning on a pair that starts at fine-pitch pads closer than the clearance rule (the
/// board's own pre-existing conflict): the tune is not refused for it, and adds no new conflict.
#[test]
fn pair_tune_session_tolerates_preexisting_pad_conflicts() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::tune::MeanderStyle;
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(40.0, 20.0)));
    let p = b.net("D_P");
    let n = b.net("D_N");
    b.add_diff_pair("D", p, n);
    for (y, net) in [(10.25, p), (9.75, n)] {
        b.add_smd_pad(
            None,
            "1",
            Point::mm(2.0, y),
            Layer::Copper(0),
            PadShape::rect(mm(0.6), mm(0.3)),
            Some(net),
        );
    }
    let board = b.build();
    let pair = board.diff_pairs().iter().next().unwrap().clone();
    let w0 = import(&board);
    let cp = BoardRules::new(&board);
    let mut st = PairStyle::from_rules(&board, &pair, 0);
    // pair gap ≥ the board clearance (10 mil), pads 0.2 mm apart (closer than it)
    st.gap = mm(0.26);
    let r = route_pair(
        &w0,
        &cp,
        &st,
        Point::mm(2.0, 10.25),
        Point::mm(2.0, 9.75),
        Point::mm(36.0, 10.0),
        CORNER,
        64,
    );
    assert!(r.reached && r.clean, "{r:?}");
    let mut w = w0.clone();
    for it in r.items(&st) {
        w.insert(it);
    }
    let before: Vec<_> = w.iter().map(|it| (it.id, w.colliding(it, &cp))).collect();
    let pid = w
        .iter()
        .find(|it| it.net == p && matches!(it.shape, Shape::Track { .. }))
        .unwrap()
        .id;
    let mean0 = (r.lengths().0 + r.lengths().1) / 2.0;
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    let mut ts = PairTuneSession::new(&w, &cp, st, ms, mean0 + mm(3.0) as f64);
    ts.start(pid, Point::mm(8.0, 10.0)).unwrap();
    let t = ts.update(Point::mm(30.0, 10.0)).unwrap().clone();
    assert_eq!(t.status, TuneStatus::Reached, "{:?}", t.status);
    let tx = ts.commit().unwrap();
    let mut after = w.clone();
    for id in &tx.removed {
        after.remove(*id);
    }
    for it in &tx.added {
        after.insert(it.clone());
    }
    // only conflicts the board already had (the pads with each other)
    let pre: usize = before
        .iter()
        .filter(|(id, _)| {
            w.get(*id)
                .is_some_and(|it| !matches!(it.shape, Shape::Track { .. }))
        })
        .map(|(_, c)| c.len())
        .sum();
    let post: usize = after
        .iter()
        .filter(|it| !matches!(it.shape, Shape::Track { .. }))
        .map(|it| after.colliding(it, &cp).len())
        .sum();
    assert!(post <= pre, "new conflicts with pads: {post} > {pre}");
}

/// Gateway work budget: pads boxed in by a ring of foreign vias (every gateway candidate
/// fails) – the route is refused deterministically and the worst case stays well inside the
/// preview budget (release; the candidates share `GATEWAY_BUDGET × max_iter` walk iterations).
#[test]
fn timing_boxed_in_pair_start_is_bounded() {
    let mut w = World::new(mm(1.0));
    // ring of vias, radius 1.2 mm, 0.7 mm pitch: no gap for the fat track
    let n = 12;
    for k in 0..n {
        let id = k as u64;
        let a = std::f64::consts::TAU * k as f64 / n as f64;
        w.insert(Item {
            id,
            net: NetId(9),
            shape: Shape::Via {
                p: Pt::new(
                    (a.cos() * mm(1.2) as f64) as i64,
                    (a.sin() * mm(1.2) as f64) as i64,
                ),
                diameter: mm(0.6),
                layers: (0, 1),
            },
            locked: true,
        });
    }
    let cp = ConstClearance(CL);
    let (sp, sn) = (Pt::new(0, mm(0.175)), Pt::new(0, -mm(0.175)));
    let mut times = Vec::new();
    let mut first = None;
    for i in 0..40 {
        let a = std::f64::consts::TAU * i as f64 / 40.0;
        let cursor = Pt::new(
            (a.cos() * mm(8.0) as f64) as i64,
            (a.sin() * mm(8.0) as f64) as i64,
        );
        let t0 = Instant::now();
        let r = route_pair(&w, &cp, &style(), sp, sn, cursor, CORNER, 64);
        times.push(t0.elapsed().as_secs_f64() * 1e3);
        assert!(!(r.clean && r.reached), "escaped a closed ring: {r:?}");
        if i == 0 {
            first = Some(r);
        }
    }
    let again = route_pair(&w, &cp, &style(), sp, sn, Pt::new(mm(8.0), 0), CORNER, 64);
    assert_eq!(first.unwrap(), again, "nondeterministic");
    times.sort_by(f64::total_cmp);
    let (p95, max) = (times[times.len() * 95 / 100], *times.last().unwrap());
    eprintln!("boxed-in pair start: p95 {p95:.2} ms max {max:.2} ms");
    if !cfg!(debug_assertions) {
        assert!(p95 < perf::slacked(16.0), "p95 {p95:.2} ms");
    }
}

/// The pair router caches the search raster per leg; its routes must equal the uncached
/// `route_pair` exactly (walkaround mode on the dense board, random cursor walks).
#[test]
fn cached_pair_search_equals_uncached() {
    use tr_route::diffpair::{PairMode, PairRouter};
    let spec = DenseBoardSpec::default();
    let board = tr_route::gen::dense_two_layer_board(&spec);
    let w = import(&board);
    let cp = ConstClearance(CL);
    let (mut checked, mut sessions, mut hits) = (0, 0, 0);
    for seed in common::fuzz_range(40) {
        let mut rng = Rng::new(7000 + seed);
        let net = 30_000 + 2 * seed;
        let st = PairStyle {
            net_p: NetId(net),
            net_n: NetId(net + 1),
            ..style()
        };
        let p0 = Pt::new(rng.range(mm(3.0), mm(37.0)), rng.range(mm(3.0), mm(37.0)));
        let h = (st.width + st.gap) / 2;
        let (sp, sn) = (Pt::new(p0.x, p0.y + h), Pt::new(p0.x, p0.y - h));
        let free = |p: Pt, n: u64| {
            let probe = Item {
                id: 0,
                net: NetId(n),
                shape: Shape::Track {
                    a: p,
                    b: p,
                    width: st.width,
                    layer: 0,
                },
                locked: false,
            };
            w.colliding(&probe, &cp).is_empty()
        };
        if !free(sp, net) || !free(sn, net + 1) {
            continue;
        }
        sessions += 1;
        let mut pr = PairRouter::new(&w, &cp, st);
        pr.mode = PairMode::Walkaround;
        pr.start(sp, sn);
        for _ in 0..6 {
            let c = Pt::new(
                (p0.x + rng.range(mm(-12.0), mm(12.0))).clamp(mm(1.0), mm(39.0)),
                (p0.y + rng.range(mm(-12.0), mm(12.0))).clamp(mm(1.0), mm(39.0)),
            );
            let cached = pr.update(c).cloned();
            let plain = route_pair(&w, &cp, &st, sp, sn, c, pr.corner, pr.max_iter);
            assert_eq!(
                cached.as_ref(),
                Some(&plain),
                "seed {seed}: cached route differs"
            );
            checked += 1;
        }
        hits += pr.search_cache_stats().0;
    }
    eprintln!(
        "cached pair search: {sessions} sessions, {checked} routes == uncached, {hits} tile hits"
    );
    assert!(checked >= 60);
}

/// The editor builds a pair router per frame: `with_search_cache` / `take_search_cache` keep
/// the raster across frames (same world stamp, tag and pair), results equal cold frames.
#[test]
fn pair_search_cache_across_frames() {
    use tr_route::diffpair::{PairMode, PairRouter};
    use tr_route::search::SearchCache;
    let board = tr_route::gen::dense_two_layer_board(&DenseBoardSpec::default());
    let w = import(&board);
    let cp = ConstClearance(CL);
    let (mut frames, mut kept) = (0, 0);
    for seed in common::fuzz_range(30) {
        let mut rng = Rng::new(7100 + seed);
        let net = 40_000 + 2 * seed;
        let st = PairStyle {
            net_p: NetId(net),
            net_n: NetId(net + 1),
            ..style()
        };
        let p0 = Pt::new(rng.range(mm(3.0), mm(37.0)), rng.range(mm(3.0), mm(37.0)));
        let h = (st.width + st.gap) / 2;
        let (sp, sn) = (Pt::new(p0.x, p0.y + h), Pt::new(p0.x, p0.y - h));
        let mut cache = SearchCache::default();
        for _ in 0..5 {
            let c = Pt::new(
                (p0.x + rng.range(mm(-12.0), mm(12.0))).clamp(mm(1.0), mm(39.0)),
                (p0.y + rng.range(mm(-12.0), mm(12.0))).clamp(mm(1.0), mm(39.0)),
            );
            let had = cache.has_raster();
            let mut pr = PairRouter::new(&w, &cp, st).with_search_cache(cache, 3);
            let c0 = pr.take_search_cache();
            assert_eq!(
                had,
                c0.has_raster(),
                "same tag, world and pair keep the raster"
            );
            kept += had as usize;
            let mut pr = pr.with_search_cache(c0, 3);
            pr.mode = PairMode::Walkaround;
            pr.start(sp, sn);
            let warm = pr.update(c).cloned();
            cache = pr.take_search_cache();
            let mut cold = PairRouter::new(&w, &cp, st);
            cold.mode = PairMode::Walkaround;
            cold.start(sp, sn);
            assert_eq!(
                warm.as_ref(),
                cold.update(c),
                "seed {seed}: warm frame differs"
            );
            frames += 1;
        }
        // another tag or another pair drops the raster
        if cache.has_raster() {
            let mut pr = PairRouter::new(&w, &cp, st).with_search_cache(cache, 4);
            assert!(
                !pr.take_search_cache().has_raster(),
                "other tag drops the raster"
            );
            let mut pr = PairRouter::new(&w, &cp, st).with_search_cache(SearchCache::default(), 3);
            pr.start(sp, sn);
            pr.update(Pt::new(p0.x + mm(5.0), p0.y));
            let c2 = pr.take_search_cache();
            let other = PairStyle {
                net_n: NetId(net + 7),
                ..st
            };
            if c2.has_raster() {
                let mut pr = PairRouter::new(&w, &cp, other).with_search_cache(c2, 3);
                assert!(
                    !pr.take_search_cache().has_raster(),
                    "other pair drops the raster"
                );
            }
        }
    }
    eprintln!("pair search cache: {frames} frames == cold, raster kept into {kept} frames");
    assert!(frames >= 100);
}

/// Pair meanders that shove (`PairTuneSession::shove`): a long coupled pair between two buses
/// of free tracks (three on each side, 0.5 mm apart, the nearest 0.6 mm from the centreline –
/// no room for a meander). Walkaround only: `Short` with nothing placed; with shove the
/// meanders push the bus aside and reach the target. Clean (members, moved bus tracks),
/// deterministic, both members grown by the same length, update < 16 ms (release).
#[test]
fn timing_pair_tune_session_shoves_a_bus_aside() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::geom::path_length;
    use tr_route::shove::ShoveSettings;
    use tr_route::tune::MeanderStyle;
    let st = style();
    let h = st.pitch() / 2;
    let mut w = World::new(mm(1.0));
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
    let (x0, x1) = (mm(0.0), mm(30.0));
    w.insert(seg(Pt::new(x0, h), Pt::new(x1, h), st.net_p, st.width));
    w.insert(seg(Pt::new(x0, -h), Pt::new(x1, -h), st.net_n, st.width));
    for k in 0..3 {
        let y = mm(0.6) + k * mm(0.5);
        for (i, s) in [1, -1].into_iter().enumerate() {
            w.insert(seg(
                Pt::new(x0 - mm(2.0), s * y),
                Pt::new(x1 + mm(2.0), s * y),
                NetId(60 + 2 * k as u64 + i as u64),
                mm(0.2),
            ));
        }
    }
    let cp = ConstClearance(CL);
    let target = (x1 - x0) as f64 + mm(3.0) as f64;
    let mut ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    ms.max_amplitude = mm(1.0);
    for style_ in [MeanderStyle::Accordion, MeanderStyle::Trombone] {
        ms.style = style_;
        let mut walk = PairTuneSession::new(&w, &cp, st, ms, target);
        walk.start(1, Pt::new(mm(5.0), h)).unwrap();
        let rw = walk.update(Pt::new(mm(25.0), h)).unwrap().clone();
        assert!(
            matches!(rw.status, TuneStatus::Short { .. }) && rw.bumps == 0,
            "{style_:?}: walkaround has no room: {:?}",
            rw.status
        );
        let mut ts = PairTuneSession::new(&w, &cp, st, ms, target);
        ts.shove = Some(ShoveSettings::default());
        ts.start(1, Pt::new(mm(5.0), h)).unwrap();
        let (r, ms_t, _) = update_settled(&mut ts, Pt::new(mm(25.0), h));
        assert_eq!(r.status, TuneStatus::Reached, "{style_:?}");
        assert!(r.shoved_chains >= 1, "{style_:?}");
        assert_eq!(r.shove.moved_chains, r.shoved_chains, "{style_:?}");
        assert!(r.shove_attempts >= 1 && r.shove.steps >= 1, "{style_:?}");
        assert_eq!(
            &r,
            ts.update(Pt::new(mm(25.0), h)).unwrap(),
            "deterministic"
        );
        // both members grow alike (skew unchanged: 0)
        let (lp, ln) = (path_length(&r.p), path_length(&r.n));
        assert!(
            (lp - ln).abs() < mm(0.01) as f64,
            "{style_:?}: skew {lp} {ln}"
        );
        let tx = ts.commit().expect("tuned");
        let mut after = w.clone();
        for id in &tx.removed {
            after.remove(*id);
        }
        for it in &tx.added {
            after.insert(it.clone());
        }
        for it in after.iter() {
            let bad: Vec<_> = after
                .colliding(it, &cp)
                .into_iter()
                .filter(|o| {
                    // the members meet each other at the pitch (friendly within the pair)
                    let n = after.get(*o).unwrap().net;
                    !([st.net_p, st.net_n].contains(&n) && [st.net_p, st.net_n].contains(&it.net))
                })
                .collect();
            assert!(bad.is_empty(), "{style_:?}: {it:?} collides with {bad:?}");
        }
        // the members keep the pitch to each other
        let pn = coupled_min_distance(&r.p, &r.n);
        assert!(
            pn + 2.0 >= st.pitch() as f64,
            "{style_:?}: member distance {pn}"
        );
        eprintln!(
            "pair tune with shove ({style_:?}): {} bumps, {} bus tracks moved, {ms_t:.2} ms",
            r.bumps, r.shoved_chains
        );
        if !cfg!(debug_assertions) {
            assert!(ms_t < perf::slacked(16.0), "{ms_t:.2} ms");
        }
    }
}

/// Pair meanders that shove, retry with lower bumps: one free bus track on each side of the
/// pair, a locked wall 1.6 mm from the centreline. The full-amplitude meanders cannot be
/// shoved (the bus track would have to cross the wall: `HitFixed`); the session retries with
/// lower bumps (`tune::retry_shove`) and still reaches +10 mm with more of them. Clean,
/// deterministic, skew unchanged, update < 16 ms (release).
#[test]
fn timing_pair_tune_shove_retries_lower_bumps() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::geom::path_length;
    use tr_route::shove::ShoveSettings;
    use tr_route::tune::MeanderStyle;
    let st = style();
    let h = st.pitch() / 2;
    let mut w = World::new(mm(1.0));
    let seg = |a: Pt, b: Pt, net: NetId, width: i64, locked: bool| Item {
        id: 0,
        net,
        shape: Shape::Track {
            a,
            b,
            width,
            layer: 0,
        },
        locked,
    };
    let (x0, x1) = (mm(0.0), mm(30.0));
    w.insert(seg(
        Pt::new(x0, h),
        Pt::new(x1, h),
        st.net_p,
        st.width,
        false,
    ));
    w.insert(seg(
        Pt::new(x0, -h),
        Pt::new(x1, -h),
        st.net_n,
        st.width,
        false,
    ));
    for (i, s) in [1, -1].into_iter().enumerate() {
        for (y, net, locked) in [(mm(0.6), 60, false), (mm(1.6), 70, true)] {
            w.insert(seg(
                Pt::new(x0 - mm(2.0), s * y),
                Pt::new(x1 + mm(2.0), s * y),
                NetId(net + i as u64),
                mm(0.2),
                locked,
            ));
        }
    }
    let cp = ConstClearance(CL);
    let target = (x1 - x0) as f64 + mm(10.0) as f64;
    let mut ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    ms.max_amplitude = mm(1.0);
    let mut walk = PairTuneSession::new(&w, &cp, st, ms, target);
    walk.start(1, Pt::new(mm(5.0), h)).unwrap();
    let rw = walk.update(Pt::new(mm(25.0), h)).unwrap().clone();
    assert!(
        matches!(rw.status, TuneStatus::Short { .. }) && rw.bumps == 0,
        "walkaround has no room: {:?}",
        rw.status
    );
    let mut ts = PairTuneSession::new(&w, &cp, st, ms, target);
    ts.shove = Some(ShoveSettings::default());
    ts.start(1, Pt::new(mm(5.0), h)).unwrap();
    let (r, ms_t, _) = update_settled(&mut ts, Pt::new(mm(25.0), h));
    assert_eq!(
        r.status,
        TuneStatus::Reached,
        "lower bumps reach the target"
    );
    assert!(r.shoved_chains >= 1);
    assert_eq!(
        &r,
        ts.update(Pt::new(mm(25.0), h)).unwrap(),
        "deterministic"
    );
    // lower than the setting: the members stay below the wall's reach
    let top = r.p.iter().chain(&r.n).map(|p| p.y.abs()).max().unwrap();
    assert!(top < h + mm(1.0), "bumps lowered: top {top}");
    let (lp, ln) = (path_length(&r.p), path_length(&r.n));
    assert!((lp - ln).abs() < mm(0.01) as f64, "skew {lp} {ln}");
    let tx = ts.commit().expect("tuned");
    let mut after = w.clone();
    for id in &tx.removed {
        after.remove(*id);
    }
    for it in &tx.added {
        after.insert(it.clone());
    }
    for it in after.iter() {
        let bad: Vec<_> = after
            .colliding(it, &cp)
            .into_iter()
            .filter(|o| {
                let n = after.get(*o).unwrap().net;
                !([st.net_p, st.net_n].contains(&n) && [st.net_p, st.net_n].contains(&it.net))
            })
            .collect();
        assert!(bad.is_empty(), "{it:?} collides with {bad:?}");
    }
    eprintln!(
        "pair tune shove retry: {} bumps, top {:.2} mm, {} moved, {ms_t:.2} ms",
        r.bumps,
        top as f64 / 1e8,
        r.shoved_chains
    );
    if !cfg!(debug_assertions) {
        assert!(ms_t < perf::slacked(16.0), "{ms_t:.2} ms");
    }
}

/// Pair meanders that shove free vias: a dense row of vias of other nets (each with a layer-1
/// stub leading away) beside the pair, locked copper on the other side. Tracks-only shoving
/// finds no room; the second stage leaves the free vias to the shove, which moves them aside
/// with their stubs. Clean, deterministic, update < 16 ms (release).
#[test]
fn timing_pair_tune_shoves_free_vias() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::shove::ShoveSettings;
    use tr_route::tune::MeanderStyle;
    let st = style();
    let h = st.pitch() / 2;
    let mut w = World::new(mm(1.0));
    let seg = |a: Pt, b: Pt, net: NetId, layer: u8, locked: bool| Item {
        id: 0,
        net,
        shape: Shape::Track {
            a,
            b,
            width: st.width,
            layer: layer as _,
        },
        locked,
    };
    let (x0, x1) = (mm(0.0), mm(30.0));
    w.insert(seg(Pt::new(x0, h), Pt::new(x1, h), st.net_p, 0, false));
    w.insert(seg(Pt::new(x0, -h), Pt::new(x1, -h), st.net_n, 0, false));
    for k in 0..34 {
        let at = Pt::new(mm(0.3) + k * mm(0.9), mm(0.65));
        let net = NetId(100 + k as u64);
        w.insert(Item {
            id: 0,
            net,
            shape: Shape::Via {
                p: at,
                diameter: mm(0.5),
                layers: (0, 1),
            },
            locked: false,
        });
        w.insert(seg(at, Pt::new(at.x, mm(6.0)), net, 1, false));
    }
    w.insert(seg(
        Pt::new(x0 - mm(1.0), -mm(0.6)),
        Pt::new(x1 + mm(1.0), -mm(0.6)),
        NetId(90),
        0,
        true,
    ));
    let cp = ConstClearance(CL);
    let target = (x1 - x0) as f64 + mm(3.0) as f64;
    let mut ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    ms.max_amplitude = mm(1.0);
    let mut walk = PairTuneSession::new(&w, &cp, st, ms, target);
    walk.start(1, Pt::new(mm(2.0), h)).unwrap();
    let rw = walk.update(Pt::new(mm(28.0), h)).unwrap().clone();
    let mut ts = PairTuneSession::new(&w, &cp, st, ms, target);
    ts.shove = Some(ShoveSettings::default());
    ts.start(1, Pt::new(mm(2.0), h)).unwrap();
    let (r, ms_t, _) = update_settled(&mut ts, Pt::new(mm(28.0), h));
    assert!(
        matches!(rw.status, TuneStatus::Short { .. }) && rw.bumps == 0,
        "walkaround: no room"
    );
    assert_eq!(r.status, TuneStatus::Reached, "free vias pushed aside");
    assert!(r.shoved_chains >= 1);
    assert_eq!(
        &r,
        ts.update(Pt::new(mm(28.0), h)).unwrap(),
        "deterministic"
    );
    let tx = ts.commit().expect("tuned");
    let mut after = w.clone();
    for id in &tx.removed {
        after.remove(*id);
    }
    for it in &tx.added {
        after.insert(it.clone());
    }
    let pair = [st.net_p, st.net_n];
    for it in after.iter() {
        let bad: Vec<_> = after
            .colliding(it, &cp)
            .into_iter()
            .filter(|o| !(pair.contains(&after.get(*o).unwrap().net) && pair.contains(&it.net)))
            .collect();
        assert!(bad.is_empty(), "{it:?} collides with {bad:?}");
        if let Shape::Via { p, .. } = it.shape {
            assert!(
                after.iter().any(|t| t.net == it.net
                    && matches!(t.shape, Shape::Track { a, b, .. } if a == p || b == p)),
                "via {it:?} lost its stub"
            );
        }
    }
    let moved_vias = tx
        .added
        .iter()
        .filter(|it| matches!(it.shape, Shape::Via { .. }))
        .count();
    assert!(moved_vias >= 1);
    eprintln!(
        "pair tune shove vias: {} bumps, {} chains / {moved_vias} vias moved, {ms_t:.2} ms",
        r.bumps, r.shoved_chains
    );
    if !cfg!(debug_assertions) {
        assert!(ms_t < perf::slacked(16.0), "{ms_t:.2} ms");
    }
}

/// Synthetic pair-tuning scene (seeded): one pair along x (0..40 mm) with an optional 45° jog,
/// other-net tracks above and below at random distances, a few free vias. Returns the world,
/// the positive member's id at the grab point and the grab / end points of the stroke.
fn pair_tune_scene(seed: u64) -> (World, tr_route::item::ItemId, Pt, Pt) {
    let st = style();
    let pitch = st.pitch();
    let mut rng = Rng::new(seed);
    let jog = mm([0.0, 1.0, -1.0, 2.0, -2.0][(rng.next_u64() % 5) as usize]);
    let x1 = mm(12.0) + rng.range(0, mm(10.0) / 100_000) * 100_000;
    let mut centre = vec![Pt::new(mm(1.0), 0), Pt::new(x1, 0)];
    if jog != 0 {
        centre.push(Pt::new(x1 + jog.abs(), jog));
    }
    centre.push(Pt::new(mm(39.0), jog));
    let mut p = offset_path(&centre, pitch as f64 / 2.0);
    let mut n = offset_path(&centre, -(pitch as f64) / 2.0);
    if p[0].y < n[0].y {
        std::mem::swap(&mut p, &mut n);
    }
    let mut w = World::new(mm(1.0));
    let seg = |a: Pt, b: Pt, net: NetId, width| Item {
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
    let mut p_ids = Vec::new();
    for s in p.windows(2) {
        p_ids.push(w.insert(seg(s[0], s[1], st.net_p, st.width)));
    }
    for s in n.windows(2) {
        w.insert(seg(s[0], s[1], st.net_n, st.width));
    }
    // neighbours: a full-length track above and below, 0.4–1.6 mm from the members (bumps
    // low enough to need several, or a shove)
    let top = jog.max(0) + pitch / 2 + mm(0.4) + rng.range(0, 12) * mm(0.1);
    let bot = jog.min(0) - pitch / 2 - mm(0.4) - rng.range(0, 12) * mm(0.1);
    w.insert(seg(
        Pt::new(0, top),
        Pt::new(mm(40.0), top),
        NetId(50),
        st.width,
    ));
    w.insert(seg(
        Pt::new(0, bot),
        Pt::new(mm(40.0), bot),
        NetId(51),
        st.width,
    ));
    // free vias between the pair and the neighbours where they fit
    let cp = ConstClearance(CL);
    for k in 0..4 {
        let v = Item {
            id: 0,
            net: NetId(60 + k),
            shape: Shape::Via {
                p: Pt::new(
                    mm(4.0) + rng.range(0, 320) * mm(0.1),
                    bot + rng.range(0, (top - bot) / mm(0.1)) * mm(0.1),
                ),
                diameter: mm(0.5),
                layers: (0, 1),
            },
            locked: false,
        };
        if w.colliding(&v, &cp).is_empty() {
            w.insert(v);
        }
    }
    // stroke from x = 6 mm to x = 34 mm along the positive member (odd seeds: backwards)
    let (grab_x, end_x) = if seed % 2 == 1 {
        (mm(34.0), mm(6.0))
    } else {
        (mm(6.0), mm(34.0))
    };
    let on_p = |x: i64| {
        let i = p
            .windows(2)
            .position(|s| s[0].x <= x && x <= s[1].x)
            .unwrap();
        let (a, b) = (p[i], p[i + 1]);
        let y = if b.x == a.x {
            a.y
        } else {
            a.y + (b.y - a.y) * (x - a.x) / (b.x - a.x)
        };
        (i, Pt::new(x, y))
    };
    let (gi, grab) = on_p(grab_x);
    let (_, end) = on_p(end_x);
    (w, p_ids[gi], grab, end)
}

/// Pair-tune stroke coherence (run 22): the cursor sweeps along the pair in 20 steps; with
/// anchored bumps (default) the members' vertices of one update stay in the next.
#[test]
fn timing_pair_tune_stroke_coherence_sweep() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::geom::path_length;
    use tr_route::shove::ShoveSettings;
    use tr_route::tune::MeanderStyle;
    let st = style();
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    let cp = ConstClearance(CL);
    const N: u64 = 40;
    let mut stats = Vec::new();
    let mut times = Vec::new();
    for shove in [false, true] {
        for anchor in [true, false] {
            let (mut kept, mut prev_n, mut jumps, mut reached) = (0usize, 0usize, 0usize, 0usize);
            for seed in 0..N {
                let (w, id, grab, end) = pair_tune_scene(seed);
                let base = {
                    let ps: Vec<f64> = w
                        .iter()
                        .filter(|it| it.net == st.net_p || it.net == st.net_n)
                        .map(|it| match it.shape {
                            Shape::Track { a, b, .. } => path_length(&[a, b]),
                            _ => 0.0,
                        })
                        .collect();
                    ps.iter().sum::<f64>() / 2.0
                };
                let target = base + mm([2.0, 4.0, 6.0][(seed % 3) as usize]) as f64;
                let mut ts = PairTuneSession::new(&w, &cp, st, ms, target);
                ts.anchor_bumps = anchor;
                if shove {
                    ts.shove = Some(ShoveSettings::default());
                }
                ts.start(id, grab).unwrap();
                let mut last: Option<Vec<Pt>> = None;
                for j in 1..=20 {
                    let c = Pt::new(
                        grab.x + (end.x - grab.x) * j / 20,
                        grab.y + (end.y - grab.y) * j / 20,
                    );
                    let t0 = Instant::now();
                    let r = ts.update(c).unwrap().clone();
                    times.push(t0.elapsed().as_secs_f64() * 1e3);
                    if j == 20 {
                        // the last cursor at rest: idle frames until settled
                        let (r, t, _) = update_settled(&mut ts, c);
                        times.push(t);
                        reached += (r.status == TuneStatus::Reached) as usize;
                        assert_eq!(&r, ts.update(c).unwrap(), "deterministic");
                        // clean on the board without the replaced copper
                        let mut after = w.clone();
                        for i in &r.removed {
                            after.remove(*i);
                        }
                        for it in &r.added {
                            after.insert(it.clone());
                        }
                        for it in after.iter() {
                            assert!(
                                after.colliding(it, &cp).is_empty(),
                                "seed {seed} shove {shove} anchor {anchor}: dirty"
                            );
                        }
                    }
                    if r.bumps == 0 {
                        continue;
                    }
                    let mut v = r.p.clone();
                    v.extend_from_slice(&r.n);
                    if let Some(q) = &last {
                        let set: std::collections::BTreeSet<Pt> = v.iter().copied().collect();
                        let k = q.iter().filter(|x| set.contains(x)).count();
                        kept += k;
                        prev_n += q.len();
                        jumps += (k * 2 < q.len()) as usize;
                        if k * 2 < q.len() && std::env::var("TR_ROUTE_DIAG").is_ok() {
                            eprintln!(
                                "jump: shove {shove} anchor {anchor} seed {seed} step {j}: kept {k}/{}, bumps {}, shoved {}, {:?}",
                                q.len(),
                                r.bumps,
                                r.shoved_chains,
                                r.status
                            );
                        }
                    }
                    last = Some(v);
                }
            }
            let share = kept as f64 / prev_n.max(1) as f64;
            eprintln!(
                "pair stroke coherence (shove {shove}, anchored {anchor}): kept {:.1} % of the previous vertices, {jumps} updates replaced more than half, {reached}/{N} reached",
                100.0 * share
            );
            stats.push((share, jumps, reached));
        }
    }
    times.sort_by(f64::total_cmp);
    eprintln!(
        "pair stroke updates: p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms (n = {})",
        times[times.len() / 2],
        times[times.len() * 95 / 100],
        times[times.len() - 1],
        times.len()
    );
    if !cfg!(debug_assertions) {
        assert!(
            times[times.len() * 95 / 100] < perf::slacked(16.0),
            "pair stroke update p95 over budget"
        );
    }
    let (walk_on, walk_off, shove_on, shove_off) = (stats[0], stats[1], stats[2], stats[3]);
    // run 22 (half the strokes backwards): 99.4 / 99.2 % kept, no jumps, 31 / 40 of 40 reached
    // (spread: 87.9 / 85.0 %, 47 / 62 jumps, 29 / 40); forward strokes only, before the packed
    // fallback and the walkaround-first order: 93.2 / 92.3 %, 38 / 46 jumps
    // run 25 (residuals split over two bumps): 32 -> 36 of 40 reached without shove
    assert!(walk_on.0 >= 0.985 && shove_on.0 >= 0.985, "{stats:?}");
    assert!(walk_on.2 >= 35, "{stats:?}");
    assert!(walk_on.1 <= 1 && shove_on.1 <= 1, "{stats:?}");
    assert!(
        walk_on.2 >= walk_off.2 && shove_on.2 >= shove_off.2,
        "{stats:?}"
    );
}

/// Placement cache of the pair tuning session (run 23, DESIGN §3.28): every stroke update equals
/// a fresh session's update for the same cursor and target, with far fewer placements.
#[test]
fn timing_pair_tune_memo_matches_fresh_placements() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::geom::path_length;
    use tr_route::shove::ShoveSettings;
    use tr_route::tune::MeanderStyle;
    let st = style();
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    let cp = ConstClearance(CL);
    let (mut placed_memo, mut placed_fresh, mut updates) = (0usize, 0usize, 0usize);
    let (mut t_memo, mut t_fresh) = (Vec::new(), Vec::new());
    for shove in [false, true] {
        for seed in common::fuzz_range(20) {
            let (w, id, grab, end) = pair_tune_scene(seed);
            let base = w
                .iter()
                .filter(|it| it.net == st.net_p || it.net == st.net_n)
                .map(|it| match it.shape {
                    Shape::Track { a, b, .. } => path_length(&[a, b]),
                    _ => 0.0,
                })
                .sum::<f64>()
                / 2.0;
            let mut target = base + mm([2.0, 4.0, 6.0][(seed % 3) as usize]) as f64;
            let mk = |target: f64| {
                let mut ts = PairTuneSession::new(&w, &cp, st, ms, target);
                if shove {
                    ts.shove = Some(ShoveSettings::default());
                }
                ts
            };
            let mut ts = mk(target);
            ts.start(id, grab).unwrap();
            let steps: Vec<i64> = (1..=24).chain((12..24).rev()).collect();
            for (j, &f) in steps.iter().enumerate() {
                if j == 30 {
                    target += mm(1.0) as f64;
                    ts.target = target;
                }
                let c = Pt::new(
                    grab.x + (end.x - grab.x) * f / 24,
                    grab.y + (end.y - grab.y) * f / 24,
                );
                let before = ts.memo_stats().1;
                let t0 = Instant::now();
                ts.update(c).unwrap();
                // run 32: compared settled (a capped update refines from the cache)
                let r = ts.settle().unwrap().clone();
                t_memo.push(t0.elapsed().as_secs_f64() * 1e3);
                placed_memo += ts.memo_stats().1 - before;
                let mut fresh = mk(target);
                fresh.start(id, grab).unwrap();
                let t0 = Instant::now();
                fresh.update(c).unwrap();
                let q = fresh.settle().unwrap().clone();
                t_fresh.push(t0.elapsed().as_secs_f64() * 1e3);
                placed_fresh += fresh.memo_stats().1;
                updates += 1;
                assert_eq!(
                    r, q,
                    "shove {shove} seed {seed} step {j}: memo differs from fresh"
                );
            }
        }
    }
    let p95 = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() * 95 / 100]
    };
    let (pm, pf) = (p95(&mut t_memo), p95(&mut t_fresh));
    eprintln!(
        "pair tune memo: {updates} updates, {placed_memo} placements (fresh {placed_fresh}), update p95 {pm:.2} ms (fresh {pf:.2} ms)"
    );
    assert!(
        placed_memo * 2 <= placed_fresh,
        "{placed_memo} vs {placed_fresh}"
    );
    if !cfg!(debug_assertions) {
        assert!(pm < perf::slacked(16.0), "p95 {pm:.2} ms");
    }
}

/// Short legs between corners (run 23, DESIGN §3.29): a pair whose straight stretch is only
/// 2.5–5 mm long between two 45° or 90° corners still takes meanders on the outside of the
/// corners (the own-track rule keeps `spacing` from the other stretches, as between bumps; bumps
/// start half a spacing from a corner). Before: legs < 3.5 mm (45°) / < 4 mm (90°) took no bump.
#[test]
fn pair_tune_short_legs_between_corners() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::geom::path_length;
    use tr_route::tune::MeanderStyle;
    let st = style();
    let cp = ConstClearance(CL);
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    let mut reached = 0;
    let mut cases = 0;
    for leg in [1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 5.0] {
        for kind in 0..2 {
            let l = mm(leg);
            let c: Vec<Pt> = if kind == 0 {
                vec![
                    Pt::new(-mm(2.0), -mm(2.0)),
                    Pt::new(0, 0),
                    Pt::new(l, 0),
                    Pt::new(l + mm(2.0), mm(2.0)),
                ]
            } else {
                vec![
                    Pt::new(0, -mm(2.0)),
                    Pt::new(0, 0),
                    Pt::new(l, 0),
                    Pt::new(l, mm(2.0)),
                ]
            };
            let p = offset_path(&c, st.pitch() as f64 / 2.0);
            let n = offset_path(&c, -(st.pitch() as f64) / 2.0);
            let mut w = World::new(mm(1.0));
            let seg = |a: Pt, b: Pt, net| Item {
                id: 0,
                net,
                shape: Shape::Track {
                    a,
                    b,
                    width: st.width,
                    layer: 0,
                },
                locked: false,
            };
            let mut ids = Vec::new();
            for s in p.windows(2) {
                ids.push(w.insert(seg(s[0], s[1], st.net_p)));
            }
            for s in n.windows(2) {
                w.insert(seg(s[0], s[1], st.net_n));
            }
            let total = path_length(&c);
            for extra in [0.5, 1.0, 2.0] {
                let mut ts = PairTuneSession::new(&w, &cp, st, ms, total + mm(extra) as f64);
                ts.start(ids[0], p[0]).unwrap();
                let r = ts.update(*p.last().unwrap()).unwrap().clone();
                cases += 1;
                let ok = r.status == TuneStatus::Reached;
                if std::env::var("TR_ROUTE_DIAG").is_ok() {
                    eprintln!(
                        "leg {leg} kind {kind} +{extra}: {} bumps {:?}",
                        r.bumps, r.status
                    );
                }
                reached += ok as usize;
                // 45° and 90° corners from 2.5 mm (run 23: bumps half a spacing from a corner);
                // shorter legs: 45° corners, and 90° corners when the target needs at least a
                // corner bump (run 24: ≈ 1.4 mm for this pair)
                let expect = leg >= 2.5 || kind == 0 || extra >= 2.0;
                assert!(
                    ok || !expect,
                    "leg {leg} kind {kind} +{extra}: {} bumps, {:?}",
                    r.bumps,
                    r.status
                );
                // clean: both members against each other (gap) and as tracks
                let mut after = w.clone();
                for i in &r.removed {
                    after.remove(*i);
                }
                for it in &r.added {
                    after.insert(it.clone());
                }
                for it in after.iter() {
                    assert!(
                        after.colliding(it, &cp).is_empty(),
                        "leg {leg} kind {kind}: dirty"
                    );
                }
                if ok {
                    let pts: Vec<Pt> = r.p.iter().chain(&r.n).copied().collect();
                    let mut gap_min = f64::INFINITY;
                    for a in r.p.windows(2) {
                        for b in r.n.windows(2) {
                            gap_min = gap_min.min(dist_seg_seg(a[0], a[1], b[0], b[1]));
                        }
                    }
                    assert!(
                        gap_min >= (st.width + st.gap) as f64 - 2.0,
                        "leg {leg} kind {kind}: members {gap_min} apart"
                    );
                    // the meanders bulge to the outside (below the leg, y < 0)
                    assert!(
                        pts.iter().any(|q| q.y < -(st.pitch() + mm(0.3))),
                        "leg {leg} kind {kind}: no bump outside"
                    );
                }
            }
        }
    }
    eprintln!("pair short legs: {reached}/{cases} reached");
    assert!(reached >= 42, "{reached}/{cases}");
}

/// Finding from main (R3 pair routing UI): pads placed in mil (P 8.2 / N 6.6 mm, ≈ 1 nm off the
/// 0.1 mm grid), cursor on the grid exactly on the pair's centre line extension → a final centre
/// leg of a few nm, whose ±pitch/2 offsets folded both member ends back into a 4 mil jog (dirty,
/// replaced by a gateway detour). Now the short end leg is merged into the previous one: the
/// pair runs straight, clean, its ends on the centre line; cursors a little off the line
/// (within half a pitch) merge too, cursors further off keep their jog.
#[test]
fn pair_end_leg_shorter_than_half_a_pitch_is_merged() {
    let mil4 = |v: f64| (v * 10_000.0).round() as i64 * 254; // 1/10000 mil in 10 pm units
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(40.0, 20.0)));
    let p = b.net("DP_P");
    let n = b.net("DP_N");
    b.add_diff_pair("DP", p, n);
    let sp = Point::new(mil4(251.9685), mil4(322.8346));
    let sn = Point::new(mil4(251.9685), mil4(259.8425));
    for (at, net) in [(sp, p), (sn, n)] {
        b.add_smd_pad(
            None,
            "1",
            at,
            Layer::Copper(0),
            PadShape::rect(mil4(30.0), mil4(30.0)),
            Some(net),
        );
    }
    let board = b.build();
    let pair = board.diff_pairs().iter().next().unwrap().clone();
    let w = import(&board);
    let cp = BoardRules::new(&board);
    let st = PairStyle::from_rules(&board, &pair, 0);
    let centre_y = (sp.y + sn.y) / 2;
    for (cy, on_line) in [
        (7.4, true),
        (7.3, true),
        (7.5, true),
        (7.401, true),
        (7.0, false),
        (7.8, false),
    ] {
        for cx in [20.0, 25.4, 30.0] {
            let cursor = Point::mm(cx, cy);
            let r = route_pair(&w, &cp, &st, sp, sn, cursor, CORNER, 64);
            assert!(
                r.clean && r.reached && r.uncoupled_ok,
                "cursor ({cx}, {cy}): {r:?}"
            );
            // members run forward only (no fold-back at the end)
            for m in [&r.p, &r.n] {
                for s in m.windows(2).skip(1) {
                    assert!(s[1].x >= s[0].x, "cursor ({cx}, {cy}): fold-back in {m:?}");
                }
            }
            let end = *r.centre.last().unwrap();
            if on_line {
                assert_eq!(r.centre.len(), 2, "cursor ({cx}, {cy}): {:?}", r.centre);
                assert!((end.y - centre_y).abs() <= 1, "{end:?}");
                assert_eq!(end.x, cursor.x);
            } else {
                assert_eq!(end, cursor, "cursor ({cx}, {cy}): jog kept");
            }
        }
    }
}

/// Pair meanders keep off the members' own pads (run 23, DESIGN §3.32): long pads (4 mm along
/// the pair) at both ends; tuned with the session and with `tune_pair`, no member vertex of a
/// bump lies over a pad.
#[test]
fn pair_meanders_keep_off_their_own_pads() {
    use tr_route::diffpair::{pair_meander_settings, tune_pair, PairTuneSession};
    use tr_route::tune::MeanderStyle;
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(40.0, 20.0)));
    let p = b.net("D_P");
    let n = b.net("D_N");
    b.add_diff_pair("D", p, n);
    // (x, y, length along the pair, net): long pads on the positive member only (the negative
    // member's short pads do not keep the meanders away on their own)
    let pads = [
        (3.0, 10.3, 4.0, p),
        (17.0, 10.3, 4.0, p),
        (1.2, 9.7, 0.6, n),
        (18.8, 9.7, 0.6, n),
    ];
    for (x, y, len, net) in pads {
        b.add_smd_pad(
            None,
            "1",
            Point::mm(x, y),
            Layer::Copper(0),
            PadShape::rect(mm(len), mm(0.3)),
            Some(net),
        );
    }
    let board = b.build();
    let pair = board.diff_pairs().iter().next().unwrap().clone();
    let w0 = import(&board);
    let cp = BoardRules::new(&board);
    let mut st = PairStyle::from_rules(&board, &pair, 0);
    st.gap = mm(0.3);
    st.width = mm(0.2);
    let mut r = route_pair(
        &w0,
        &cp,
        &st,
        Point::mm(1.2, 10.3),
        Point::mm(1.2, 9.7),
        Point::mm(18.8, 10.0),
        CORNER,
        64,
    );
    assert!(r.clean, "{r:?}");
    let over_pad = |m: &[Pt]| -> Option<Pt> {
        m.iter().copied().find(|q| {
            (q.y - mm(10.3)).abs() > 2
                && (q.y - mm(9.7)).abs() > 2
                && (q.y - mm(10.0)).abs() > mm(0.35)
                && pads.iter().filter(|pd| pd.3 == p).any(|&(x, y, _, _)| {
                    (q.x - mm(x)).abs() < mm(2.0) && (q.y - mm(y)).abs() < mm(0.15) + mm(0.1)
                })
        })
    };
    let mean0 = (r.lengths().0 + r.lengths().1) / 2.0;
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    let mut w = w0.clone();
    for it in r.items(&st) {
        w.insert(it);
    }
    let pid = w
        .iter()
        .find(|it| it.net == p && matches!(it.shape, Shape::Track { .. }) && !it.locked)
        .unwrap()
        .id;
    let mut ts = PairTuneSession::new(&w, &cp, st, ms, mean0 + mm(2.0) as f64);
    ts.start(pid, Point::mm(1.5, 10.3)).unwrap();
    let t = ts.update(Point::mm(18.5, 10.3)).unwrap().clone();
    assert!(t.bumps > 0, "{:?}", t.status);
    if std::env::var("TR_ROUTE_DIAG").is_ok() {
        eprintln!("route p {:?}\nsession p {:?} {:?}", r.p, t.p, t.status);
    }
    assert_eq!(over_pad(&t.p), None, "session: P meander over a pad");
    assert_eq!(over_pad(&t.n), None, "session: N meander over a pad");
    let status = tune_pair(&w0, &cp, &st, &mut r, mean0 + mm(2.0) as f64, &ms, CORNER);
    assert!(!matches!(status, TuneStatus::Long { .. }));
    assert_eq!(over_pad(&r.p), None, "tune_pair: P meander over a pad");
    assert_eq!(over_pad(&r.n), None, "tune_pair: N meander over a pad");
}

/// Run 25: the offset of an exactly octilinear path is exactly octilinear (whole steps along
/// each leg's normal, exact corner intersections) and still a distance `d` (± 1 unit) from it.
#[test]
fn offset_of_octilinear_path_is_exactly_octilinear() {
    let dirs = [
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
        (-1, -1),
        (0, -1),
        (1, -1),
    ];
    let mut checked = 0;
    for seed in 0..400u64 {
        let mut rng = Rng::new(seed * 31 + 7);
        let mut dir = rng.range(0, 8) as usize;
        let mut c = vec![Pt::new(
            rng.range(-mm(1.0), mm(1.0)),
            rng.range(-mm(1.0), mm(1.0)),
        )];
        for _ in 0..rng.range(1, 7) {
            let q = *c.last().unwrap();
            let k = mm(1.0) + rng.range(0, mm(4.0));
            let (dx, dy) = dirs[dir];
            c.push(Pt::new(q.x + dx * k, q.y + dy * k));
            dir = (dir + [1usize, 2, 6, 7][rng.range(0, 4) as usize]) % 8;
        }
        // odd half-pitches too (0.175 mm + a few units)
        let d = (mm(0.175) + rng.range(0, 7)) as f64;
        for side in [1.0, -1.0] {
            let o = offset_path(&c, side * d);
            assert_eq!(o.len(), c.len(), "seed {seed}: legs kept");
            assert!(
                tr_route::line::is_octilinear(&o),
                "seed {seed}: offset not exactly octilinear {o:?} of {c:?}"
            );
            for (a, b) in o.windows(2).zip(c.windows(2)) {
                let e = tr_route::geom::dist_point_seg(
                    Pt::new((a[0].x + a[1].x) / 2, (a[0].y + a[1].y) / 2),
                    b[0],
                    b[1],
                );
                assert!((e - d).abs() < 2.0, "seed {seed}: {e} vs {d}");
            }
            checked += 1;
        }
    }
    assert_eq!(checked, 800);
}

/// Run 25: a pair routed and tuned along a diagonal keeps both members exactly octilinear
/// (they were up to one unit off 45° – every offset corner rounded on its own).
#[test]
fn diagonal_pair_members_are_exactly_octilinear() {
    use tr_route::diffpair::{pair_meander_settings, tune_pair};
    use tr_route::tune::MeanderStyle;
    let w = World::new(mm(1.0));
    let cp = ConstClearance(CL);
    let mut bad_before = 0;
    for (g, gap_extra) in [0, 3, 7, 1234].into_iter().enumerate() {
        let st = PairStyle {
            gap: mm(0.2) + gap_extra,
            ..style()
        };
        let h = st.pitch() / 2;
        for (k, end) in [
            Pt::new(mm(14.0), mm(14.0)),
            Pt::new(mm(14.0), -mm(14.0)),
            Pt::new(mm(10.0), mm(15.0)),
        ]
        .into_iter()
        .enumerate()
        {
            for style_ in [MeanderStyle::Accordion, MeanderStyle::Trombone] {
                let mut r =
                    route_pair(&w, &cp, &st, Pt::new(0, h), Pt::new(0, -h), end, CORNER, 64);
                assert!(r.clean, "case {k}");
                let (lp0, ln0) = r.lengths();
                let target = (lp0 + ln0) / 2.0 + mm(3.0) as f64;
                let ms = pair_meander_settings(&st, style_);
                let status = tune_pair(&w, &cp, &st, &mut r, target, &ms, CORNER);
                assert_eq!(status, TuneStatus::Reached, "case {k} {style_:?}");
                assert!(r.clean);
                assert!(
                    tr_route::line::is_octilinear(&r.centre),
                    "case {k}: centre {:?}",
                    r.centre
                );
                for m in [&r.p, &r.n] {
                    assert!(
                        tr_route::line::is_octilinear(m),
                        "case {k} {style_:?}: member not exactly octilinear {m:?}"
                    );
                }
                assert!(coupled_min_distance(&r.p, &r.n) >= st.pitch() as f64 - 2.0);
                // what the per-corner rounding gave (run 24): count members off 45°
                let c = &r.centre;
                let d = st.pitch() as f64 / 2.0;
                for side in [1.0, -1.0] {
                    if !tr_route::line::is_octilinear(&old_offset(c, side * d)) {
                        bad_before += 1;
                    }
                }
                let _ = g;
            }
        }
    }
    eprintln!("per-corner rounding: {bad_before} of 48 members off 45°");
}

/// The run-24 offset (every corner rounded on its own) – for the comparison above.
fn old_offset(path: &[Pt], d: f64) -> Vec<Pt> {
    let n = path.len();
    let normal = |a: Pt, b: Pt| {
        let l = ((b.x - a.x) as f64).hypot((b.y - a.y) as f64);
        (-((b.y - a.y) as f64) / l, (b.x - a.x) as f64 / l)
    };
    (0..n)
        .map(|i| {
            let (nx, ny) = if i == 0 {
                normal(path[0], path[1])
            } else if i == n - 1 {
                normal(path[n - 2], path[n - 1])
            } else {
                let (ax, ay) = normal(path[i - 1], path[i]);
                let (bx, by) = normal(path[i], path[i + 1]);
                let (mx, my) = (ax + bx, ay + by);
                let ml = mx.hypot(my);
                let (ux, uy) = (mx / ml, my / ml);
                let ch = ux * ax + uy * ay;
                (ux / ch, uy / ch)
            };
            Pt::new(
                (path[i].x as f64 + nx * d).round() as i64,
                (path[i].y as f64 + ny * d).round() as i64,
            )
        })
        .collect()
}

/// Run 52: the centreline aims half the skew short of the target for the skew meanders; when
/// those find no room (a foreign track along the shorter member), the pair used to stop short by
/// that half. It now reaches the target (the skew stays), clean.
#[test]
fn pair_tune_reaches_the_target_when_the_skew_meanders_find_no_room() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::geom::path_length;
    use tr_route::tune::MeanderStyle;
    let st = style();
    let h = st.pitch() / 2;
    // p: start stub 1 mm longer than n's (skew 1 mm)
    let p = [Pt::new(-mm(1.0), h), Pt::new(mm(40.0), h)];
    let n = [Pt::new(0, -h), Pt::new(mm(40.0), -h)];
    let mut w = World::new(mm(1.0));
    let seg = |a: Pt, b: Pt, net: NetId| Item {
        id: 0,
        net,
        shape: Shape::Track {
            a,
            b,
            width: st.width,
            layer: 0,
        },
        locked: false,
    };
    w.insert(seg(p[0], p[1], st.net_p));
    let nid = w.insert(seg(n[0], n[1], st.net_n));
    // a foreign track along n, just clear of it: no room for meanders on n's outside
    let y = -h - st.width - CL - mm(0.1);
    w.insert(seg(Pt::new(-mm(2.0), y), Pt::new(mm(42.0), y), NetId(9)));
    let cp = ConstClearance(CL);
    let target = (path_length(&p) + path_length(&n)) / 2.0 + mm(3.0) as f64;
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    let mut ts = PairTuneSession::new(&w, &cp, st, ms, target);
    ts.skew_tolerance = mm(0.02) as f64;
    ts.start(nid, Pt::new(mm(8.0), -h)).unwrap();
    let (r, _, _) = update_settled(&mut ts, Pt::new(mm(32.0), -h));
    let (la, lb) = r.lengths;
    assert!(r.bumps > 0, "{:?}", r.status);
    assert_eq!(r.status, TuneStatus::Reached, "skew {}", (la - lb).abs());
    let tx = ts.commit().unwrap();
    let mut after = w.clone();
    for id in &tx.removed {
        after.remove(*id);
    }
    for it in &tx.added {
        after.insert(it.clone());
    }
    let bad: usize = after.iter().map(|it| after.colliding(it, &cp).len()).sum();
    assert_eq!(bad, 0);
}

/// Run 54: the skew meanders were placed on the tuned window's stretch only; with a foreign
/// track along the shorter member over the whole window, the skew stayed although the member's
/// rest outside the window had room. They now fall back to the whole shorter member: the skew
/// is equalised and the target still reached, clean.
#[test]
fn pair_tune_skew_meanders_use_the_member_outside_the_window() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::geom::path_length;
    use tr_route::tune::MeanderStyle;
    let st = style();
    let h = st.pitch() / 2;
    // p: start stub 0.4 mm longer than n's (skew 0.4 mm)
    let p = [Pt::new(-mm(0.4), h), Pt::new(mm(40.0), h)];
    let n = [Pt::new(0, -h), Pt::new(mm(40.0), -h)];
    let mut w = World::new(mm(1.0));
    let seg = |a: Pt, b: Pt, net: NetId| Item {
        id: 0,
        net,
        shape: Shape::Track {
            a,
            b,
            width: st.width,
            layer: 0,
        },
        locked: false,
    };
    w.insert(seg(p[0], p[1], st.net_p));
    let nid = w.insert(seg(n[0], n[1], st.net_n));
    // a foreign track along n from 2.5 mm on (the tuned window and its spread to the far
    // end), just clear of it: room for skew meanders on n's first 2.5 mm only
    let y = -h - st.width - CL - mm(0.1);
    w.insert(seg(Pt::new(mm(2.5), y), Pt::new(mm(42.0), y), NetId(9)));
    let cp = ConstClearance(CL);
    let target = (path_length(&p) + path_length(&n)) / 2.0 + mm(3.0) as f64;
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    let mut ts = PairTuneSession::new(&w, &cp, st, ms, target);
    ts.skew_tolerance = mm(0.02) as f64;
    ts.start(nid, Pt::new(mm(8.0), -h)).unwrap();
    let (r, _, _) = update_settled(&mut ts, Pt::new(mm(32.0), -h));
    let (la, lb) = r.lengths;
    assert!(r.bumps > 0, "{:?}", r.status);
    assert_eq!(r.status, TuneStatus::Reached, "skew {}", (la - lb).abs());
    assert!(
        (la - lb).abs() <= ts.skew_tolerance,
        "skew left {} mm",
        (la - lb).abs() / mm(1.0) as f64
    );
    let tx = ts.commit().unwrap();
    let mut after = w.clone();
    for id in &tx.removed {
        after.remove(*id);
    }
    for it in &tx.added {
        after.insert(it.clone());
    }
    let bad: usize = after.iter().map(|it| after.colliding(it, &cp).len()).sum();
    assert_eq!(bad, 0);
}

/// Run 55: the length is reached without shove but the skew meanders of the shorter member
/// find no room – a free foreign track runs along its outside, closer than a skew bump needs.
/// With shove the session shoves for the skew too: the foreign track is pushed aside, the skew
/// equalised, the target still reached; clean and deterministic. (Before: the walkaround's
/// result – skew kept, nothing shoved – was taken as soon as it reached the length.)
#[test]
fn timing_pair_tune_shoves_for_the_skew_when_the_length_is_reached() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::shove::ShoveSettings;
    use tr_route::tune::MeanderStyle;
    let st = style();
    let h = st.pitch() / 2;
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
    // p: 1 mm longer start stub, n the shorter member below it
    let mut w = World::new(mm(1.0));
    w.insert(seg(
        Pt::new(-mm(1.0), h),
        Pt::new(mm(40.0), h),
        st.net_p,
        st.width,
    ));
    let nid = w.insert(seg(
        Pt::new(0, -h),
        Pt::new(mm(40.0), -h),
        st.net_n,
        st.width,
    ));
    // the foreign track along n's outside, 0.05 mm over the clearance
    let fw = mm(0.2);
    let fy = -h - st.width / 2 - CL - fw / 2 - mm(0.05);
    w.insert(seg(
        Pt::new(-mm(3.0), fy),
        Pt::new(mm(43.0), fy),
        NetId(70),
        fw,
    ));
    let cp = ConstClearance(CL);
    let (lp, ln) = (mm(41.0) as f64, mm(40.0) as f64);
    let target = (lp + ln) / 2.0 + mm(2.0) as f64; // (run 62: was +3 mm – see the next test)
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    let tol = mm(0.02) as f64;
    let run = |shove: bool| {
        let mut ts = PairTuneSession::new(&w, &cp, st, ms, target);
        ts.skew_tolerance = tol;
        if shove {
            ts.shove = Some(ShoveSettings::default());
        }
        ts.start(nid, Pt::new(mm(8.0), -h)).unwrap();
        let (r, max_ms, _) = update_settled(&mut ts, Pt::new(mm(32.0), -h));
        assert_eq!(
            &r,
            ts.update(Pt::new(mm(32.0), -h)).unwrap(),
            "deterministic"
        );
        let tx = ts.commit();
        (r, max_ms, tx)
    };
    let skew = |r: &tr_route::diffpair::PairTune| (r.lengths.0 - r.lengths.1).abs();
    let (rw, _, _) = run(false);
    eprintln!("P {:?}\nN {:?}", rw.p, rw.n);
    eprintln!(
        "walkaround: {:?}, skew {:.3} mm, bumps {}",
        rw.status,
        skew(&rw) / mm(1.0) as f64,
        rw.bumps
    );
    assert_eq!(
        rw.status,
        TuneStatus::Reached,
        "walkaround reaches the length"
    );
    assert!(skew(&rw) > tol, "walkaround keeps the skew (no room)");
    let (r, max_ms, tx) = run(true);
    eprintln!(
        "with shove: {:?}, skew {:.3} mm, bumps {}, shoved {}, {max_ms:.2} ms",
        r.status,
        skew(&r) / mm(1.0) as f64,
        r.bumps,
        r.shoved_chains
    );
    assert_eq!(r.status, TuneStatus::Reached);
    assert!(skew(&r) <= tol + 2.0, "skew {}", skew(&r));
    assert!(r.shoved_chains >= 1);
    let tx = tx.expect("tuned");
    let mut after = w.clone();
    for id in &tx.removed {
        after.remove(*id);
    }
    for it in &tx.added {
        after.insert(it.clone());
    }
    for it in after.iter() {
        let bad: Vec<_> = after
            .colliding(it, &cp)
            .into_iter()
            .filter(|o| {
                let n = after.get(*o).unwrap().net;
                !([st.net_p, st.net_n].contains(&n) && [st.net_p, st.net_n].contains(&it.net))
            })
            .collect();
        assert!(bad.is_empty(), "{it:?} collides with {bad:?}");
    }
    if !cfg!(debug_assertions) {
        assert!(max_ms < perf::slacked(16.0), "{max_ms:.2} ms");
    }
}

/// Run 62: the case above with a 3 mm longer target – the pair bump is tall enough that the
/// shorter (inner) member takes the skew in a taller skew bump inside the bump's U (the small
/// skew bumps had no room on either side). The walkaround reaches the length with the skew
/// equalised, clean and deterministic, without shoving.
#[test]
fn timing_pair_tune_takes_the_skew_in_a_taller_bump_inside_the_pair_bump() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::shove::ShoveSettings;
    use tr_route::tune::MeanderStyle;
    let st = style();
    let h = st.pitch() / 2;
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
    // p: 1 mm longer start stub, n the shorter member below it
    let mut w = World::new(mm(1.0));
    w.insert(seg(
        Pt::new(-mm(1.0), h),
        Pt::new(mm(40.0), h),
        st.net_p,
        st.width,
    ));
    let nid = w.insert(seg(
        Pt::new(0, -h),
        Pt::new(mm(40.0), -h),
        st.net_n,
        st.width,
    ));
    // the foreign track along n's outside, 0.05 mm over the clearance
    let fw = mm(0.2);
    let fy = -h - st.width / 2 - CL - fw / 2 - mm(0.05);
    w.insert(seg(
        Pt::new(-mm(3.0), fy),
        Pt::new(mm(43.0), fy),
        NetId(70),
        fw,
    ));
    let cp = ConstClearance(CL);
    let (lp, ln) = (mm(41.0) as f64, mm(40.0) as f64);
    let target = (lp + ln) / 2.0 + mm(3.0) as f64;
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    let tol = mm(0.02) as f64;
    let run = |shove: bool| {
        let mut ts = PairTuneSession::new(&w, &cp, st, ms, target);
        ts.skew_tolerance = tol;
        if shove {
            ts.shove = Some(ShoveSettings::default());
        }
        ts.start(nid, Pt::new(mm(8.0), -h)).unwrap();
        let (r, max_ms, _) = update_settled(&mut ts, Pt::new(mm(32.0), -h));
        assert_eq!(
            &r,
            ts.update(Pt::new(mm(32.0), -h)).unwrap(),
            "deterministic"
        );
        let tx = ts.commit();
        (r, max_ms, tx)
    };
    let skew = |r: &tr_route::diffpair::PairTune| (r.lengths.0 - r.lengths.1).abs();
    let (rw, max_ms, tx) = run(false);
    assert_eq!(rw.status, TuneStatus::Reached);
    assert!(skew(&rw) <= tol + 2.0, "skew {}", skew(&rw));
    assert_eq!(rw.shoved_chains, 0);
    let tx = tx.expect("tuned");
    let mut after = w.clone();
    for id in &tx.removed {
        after.remove(*id);
    }
    for it in &tx.added {
        after.insert(it.clone());
    }
    for it in after.iter() {
        let bad: Vec<_> = after
            .colliding(it, &cp)
            .into_iter()
            .filter(|o| {
                let n = after.get(*o).unwrap().net;
                !([st.net_p, st.net_n].contains(&n) && [st.net_p, st.net_n].contains(&it.net))
            })
            .collect();
        assert!(bad.is_empty(), "{it:?} collides with {bad:?}");
    }
    if !cfg!(debug_assertions) {
        assert!(max_ms < perf::slacked(16.0), "{max_ms:.2} ms");
    }
}

/// Run 56: a pair too short for a pair bump kept its skew – the skew meanders were placed only
/// after a pair bump. Now the shorter member alone is meandered (whole member): the skew is
/// equalised, the length stays short (closer by half the skew), clean, committed.
#[test]
fn timing_short_pair_without_a_pair_bump_still_equalises_the_skew() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::geom::path_length;
    use tr_route::tune::MeanderStyle;
    let st = style();
    let h = st.pitch() / 2;
    // p: start stub 0.7 mm longer than n's (skew 0.7 mm), coupled for 0.8 mm
    let p = [Pt::new(-mm(0.7), h), Pt::new(mm(0.8), h)];
    let n = [Pt::new(0, -h), Pt::new(mm(0.8), -h)];
    let mut w = World::new(mm(1.0));
    let seg = |a: Pt, b: Pt, net: NetId| Item {
        id: 0,
        net,
        shape: Shape::Track {
            a,
            b,
            width: st.width,
            layer: 0,
        },
        locked: false,
    };
    w.insert(seg(p[0], p[1], st.net_p));
    let nid = w.insert(seg(n[0], n[1], st.net_n));
    let cp = ConstClearance(CL);
    let now = (path_length(&p) + path_length(&n)) / 2.0;
    let target = now + mm(2.0) as f64;
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    for shove in [false, true] {
        let mut ts = PairTuneSession::new(&w, &cp, st, ms, target);
        ts.skew_tolerance = mm(0.02) as f64;
        if shove {
            ts.shove = Some(tr_route::shove::ShoveSettings::default());
        }
        ts.start(nid, Pt::new(mm(0.1), -h)).unwrap();
        let (r, max_ms, _) = update_settled(&mut ts, Pt::new(mm(0.7), -h));
        let (la, lb) = r.lengths;
        assert!(
            (la - lb).abs() <= ts.skew_tolerance,
            "skew {} ({:?})",
            la - lb,
            r.status
        );
        let TuneStatus::Short { missing } = r.status else {
            panic!("{:?}", r.status)
        };
        assert!(missing < target - now - mm(0.3) as f64, "missing {missing}");
        assert!(
            max_ms < perf::slacked(16.0) || cfg!(debug_assertions),
            "frame {max_ms} ms"
        );
        let tx = ts.commit().expect("skew meanders committed");
        let mut after = w.clone();
        for id in &tx.removed {
            after.remove(*id);
        }
        for it in &tx.added {
            after.insert(it.clone());
        }
        let bad: usize = after.iter().map(|it| after.colliding(it, &cp).len()).sum();
        assert_eq!(bad, 0);
    }
}

/// Run 56: the skew-only meanders of a short pair push a foreign track that leaves no room
/// along the shorter member (shove mode); the walkaround keeps the skew. Clean, committed.
#[test]
fn short_pair_skew_meanders_shove_the_neighbour() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::geom::path_length;
    use tr_route::tune::MeanderStyle;
    let st = style();
    let h = st.pitch() / 2;
    let p = [Pt::new(-mm(0.7), h), Pt::new(mm(0.8), h)];
    let n = [Pt::new(0, -h), Pt::new(mm(0.8), -h)];
    let mut w = World::new(mm(1.0));
    let seg = |a: Pt, b: Pt, net: NetId| Item {
        id: 0,
        net,
        shape: Shape::Track {
            a,
            b,
            width: st.width,
            layer: 0,
        },
        locked: false,
    };
    w.insert(seg(p[0], p[1], st.net_p));
    let nid = w.insert(seg(n[0], n[1], st.net_n));
    // a foreign track along n, just clear of it (0.05 mm over the clearance)
    let y = -h - st.width - CL - mm(0.05);
    w.insert(seg(Pt::new(-mm(3.0), y), Pt::new(mm(4.0), y), NetId(9)));
    let cp = ConstClearance(CL);
    let now = (path_length(&p) + path_length(&n)) / 2.0;
    let target = now + mm(2.0) as f64;
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    let mut skews = Vec::new();
    for shove in [false, true] {
        let mut ts = PairTuneSession::new(&w, &cp, st, ms, target);
        ts.skew_tolerance = mm(0.02) as f64;
        if shove {
            ts.shove = Some(tr_route::shove::ShoveSettings::default());
        }
        ts.start(nid, Pt::new(mm(0.1), -h)).unwrap();
        let (r, _, _) = update_settled(&mut ts, Pt::new(mm(0.7), -h));
        skews.push(((r.lengths.0 - r.lengths.1).abs(), r.shoved_chains));
        if let Some(tx) = ts.commit() {
            let mut after = w.clone();
            for id in &tx.removed {
                after.remove(*id);
            }
            for it in &tx.added {
                after.insert(it.clone());
            }
            let bad: usize = after.iter().map(|it| after.colliding(it, &cp).len()).sum();
            assert_eq!(bad, 0, "shove {shove}");
        }
    }
    let tol = mm(0.02) as f64;
    assert!(skews[0].0 > tol, "walkaround found room: {skews:?}");
    assert!(skews[1].0 <= tol && skews[1].1 > 0, "{skews:?}");
}

/// Run 57: the skew-only meanders of a short pair push free vias too (`FixedOnly { vias:
/// true }` placement, the via shove moves them) when tracks alone cannot make room – the pads /
/// vias blocked pairs of the dense board. Before, free vias stayed obstacles of the placement.
#[test]
fn short_pair_skew_meanders_push_free_vias() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::geom::path_length;
    use tr_route::tune::MeanderStyle;
    let st = style();
    let h = st.pitch() / 2;
    let p = [Pt::new(-mm(0.7), h), Pt::new(mm(0.8), h)];
    let n = [Pt::new(0, -h), Pt::new(mm(0.8), -h)];
    let mut w = World::new(mm(1.0));
    let seg = |a: Pt, b: Pt, net: NetId| Item {
        id: 0,
        net,
        shape: Shape::Track {
            a,
            b,
            width: st.width,
            layer: 0,
        },
        locked: false,
    };
    w.insert(seg(p[0], p[1], st.net_p));
    let nid = w.insert(seg(n[0], n[1], st.net_n));
    // free vias of a foreign net along n, just clear of it (0.05 mm over the clearance)
    let dia = mm(0.45);
    let y = -h - st.width / 2 - CL - dia / 2 - mm(0.05);
    for x in [mm(0.2), mm(0.6)] {
        w.insert(Item {
            id: 0,
            net: NetId(9),
            shape: Shape::Via {
                p: Pt::new(x, y),
                diameter: dia,
                layers: (0, 1),
            },
            locked: false,
        });
    }
    let cp = ConstClearance(CL);
    let now = (path_length(&p) + path_length(&n)) / 2.0;
    let target = now + mm(2.0) as f64;
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    let mut skews = Vec::new();
    for shove in [false, true] {
        let mut ts = PairTuneSession::new(&w, &cp, st, ms, target);
        ts.skew_tolerance = mm(0.02) as f64;
        if shove {
            ts.shove = Some(tr_route::shove::ShoveSettings::default());
        }
        ts.start(nid, Pt::new(mm(0.1), -h)).unwrap();
        let (r, _, _) = update_settled(&mut ts, Pt::new(mm(0.7), -h));
        skews.push(((r.lengths.0 - r.lengths.1).abs(), r.shoved_chains));
        if let Some(tx) = ts.commit() {
            let mut after = w.clone();
            for id in &tx.removed {
                after.remove(*id);
            }
            for it in &tx.added {
                after.insert(it.clone());
            }
            let bad: usize = after.iter().map(|it| after.colliding(it, &cp).len()).sum();
            assert_eq!(bad, 0, "shove {shove}");
        }
    }
    let tol = mm(0.02) as f64;
    assert!(skews[0].0 > tol, "walkaround found room: {skews:?}");
    assert!(skews[1].0 <= tol && skews[1].1 > 0, "{skews:?}");
}

/// Run 57: with a pair bump placed, the skew meanders of a shoving tune push free vias too in
/// the second (`vias`) stage – a row of free vias along the shorter member left no room for
/// them, a shove of tracks only cannot move a via. Before, the skew meanders were placed
/// against free vias as fixed copper in both stages and the skew stayed.
#[test]
fn pair_skew_meanders_push_free_vias() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::geom::path_length;
    use tr_route::tune::{MeanderStyle, TuneStatus};
    let st = style();
    let h = st.pitch() / 2;
    let p = [Pt::new(-mm(0.7), h), Pt::new(mm(10.0), h)];
    let n = [Pt::new(0, -h), Pt::new(mm(10.0), -h)];
    let mut w = World::new(mm(1.0));
    let seg = |a: Pt, b: Pt, net: NetId| Item {
        id: 0,
        net,
        shape: Shape::Track {
            a,
            b,
            width: st.width,
            layer: 0,
        },
        locked: false,
    };
    w.insert(seg(p[0], p[1], st.net_p));
    let nid = w.insert(seg(n[0], n[1], st.net_n));
    let dia = mm(0.45);
    let y = -h - st.width / 2 - CL - dia / 2 - mm(0.05);
    for k in 0..19 {
        w.insert(Item {
            id: 0,
            net: NetId(9),
            shape: Shape::Via {
                p: Pt::new(-mm(0.6) + k * mm(0.6), y),
                diameter: dia,
                layers: (0, 1),
            },
            locked: false,
        });
    }
    let cp = ConstClearance(CL);
    let now = (path_length(&p) + path_length(&n)) / 2.0;
    let target = now + mm(2.0) as f64;
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    let tol = mm(0.02) as f64;
    let mut out = Vec::new();
    for shove in [false, true] {
        let mut ts = PairTuneSession::new(&w, &cp, st, ms, target);
        ts.skew_tolerance = tol;
        if shove {
            ts.shove = Some(tr_route::shove::ShoveSettings::default());
        }
        ts.start(nid, Pt::new(mm(1.0), -h)).unwrap();
        let (r, _, _) = update_settled(&mut ts, Pt::new(mm(9.0), -h));
        out.push((
            (r.lengths.0 - r.lengths.1).abs(),
            r.status.clone(),
            r.shoved_chains,
        ));
        if let Some(tx) = ts.commit() {
            let mut after = w.clone();
            for id in &tx.removed {
                after.remove(*id);
            }
            for it in &tx.added {
                after.insert(it.clone());
            }
            let bad: usize = after.iter().map(|it| after.colliding(it, &cp).len()).sum();
            assert_eq!(bad, 0, "shove {shove}");
        }
    }
    assert!(out[0].0 > tol, "walkaround found room: {out:?}");
    assert!(
        out[1].0 <= tol && out[1].1 == TuneStatus::Reached && out[1].2 > 0,
        "{out:?}"
    );
}

/// Run 56: the skew-only meanders also run when the pair spans an imported arc (the longer
/// member starts with a quarter arc): lengths count the arc as an arc, its chords keep their
/// widened width, the commit gives the arc back. Before, any spanned arc switched them off.
#[test]
fn short_pair_with_an_imported_arc_equalises_the_skew() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::tune::MeanderStyle;
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(20.0, 20.0)));
    let p = b.net("S_P");
    let n = b.net("S_N");
    // (gap over the board's default clearance of 0.254 mm)
    let st0 = PairStyle {
        gap: mm(0.3),
        ..style()
    };
    let h = st0.pitch() / 2;
    let (x0, y0) = (mm(8.0), mm(10.0));
    let r = mm(0.5);
    // P: quarter arc from (x0 - r, y0 + h + r) down into (x0, y0 + h), then 0.8 mm straight
    b.add_arc(
        Layer::Copper(0),
        Point::new(x0, y0 + h + r),
        r,
        180.0,
        270.0,
        st0.width,
        Some(p),
    );
    b.add_track(
        Layer::Copper(0),
        Point::new(x0, y0 + h),
        Point::new(x0 + mm(0.8), y0 + h),
        st0.width,
        Some(p),
    );
    let tn = b.add_track(
        Layer::Copper(0),
        Point::new(x0, y0 - h),
        Point::new(x0 + mm(0.8), y0 - h),
        st0.width,
        Some(n),
    );
    let board = b.build();
    let w = import(&board);
    let cp = BoardRules::new(&board);
    let st = PairStyle {
        net_p: p,
        net_n: n,
        ..st0
    };
    let nid = w
        .iter()
        .find(|it| it.net == n && matches!(it.shape, Shape::Track { .. }))
        .map(|it| it.id)
        .unwrap();
    let _ = tn;
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    let mut ts = PairTuneSession::new(&w, &cp, st, ms, 0.0);
    ts.skew_tolerance = mm(0.02) as f64;
    ts.start(nid, Point::new(x0 + mm(0.1), y0 - h)).unwrap();
    // (started on N: the member first)
    let (ln, lp) = ts.base_lengths().unwrap();
    // the arc counts as an arc (π r / 2), not as its chords
    let arc = std::f64::consts::FRAC_PI_2 * r as f64;
    assert!((lp - ln - arc).abs() < mm(0.005) as f64, "{lp} {ln}");
    ts.target = (lp + ln) / 2.0 + mm(2.0) as f64;
    let (res, _, _) = update_settled(&mut ts, Point::new(x0 + mm(0.7), y0 - h));
    let (la, lb) = res.lengths;
    assert!(
        (la - lb).abs() <= ts.skew_tolerance,
        "skew {} ({:?})",
        la - lb,
        res.status
    );
    let tx = ts.commit().expect("skew meanders committed");
    // the arc comes back as an arc, the board stays clean
    assert_eq!(tx.arcs.len(), 1, "{:?}", tx.arcs);
    let mut after = w.clone();
    for id in &tx.removed {
        after.remove(*id);
    }
    for it in &tx.added {
        after.insert(it.clone());
    }
    let bad: usize = after.iter().map(|it| after.colliding(it, &cp).len()).sum();
    assert_eq!(bad, 0);
}

/// Run 56: the run 54 whole-member skew (the window's stretch has no room, the member's first
/// legs have) also runs when the pair spans an imported arc (the longer member starts with a
/// quarter arc): lengths as exported, the partner's chords at their widened width, the arc
/// given back on commit. Before, any spanned arc switched it off and the skew stayed.
#[test]
fn whole_member_skew_with_an_imported_arc() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::tune::MeanderStyle;
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(60.0, 20.0)));
    let p = b.net("W_P");
    let n = b.net("W_N");
    let gnd = b.net("GND");
    // (gap over the board's default clearance of 0.254 mm)
    let st0 = PairStyle {
        gap: mm(0.3),
        ..style()
    };
    let h = st0.pitch() / 2;
    let (x0, y0) = (mm(8.0), mm(10.0));
    let r = mm(0.5);
    let l = mm(40.0);
    b.add_arc(
        Layer::Copper(0),
        Point::new(x0, y0 + h + r),
        r,
        180.0,
        270.0,
        st0.width,
        Some(p),
    );
    b.add_track(
        Layer::Copper(0),
        Point::new(x0, y0 + h),
        Point::new(x0 + l, y0 + h),
        st0.width,
        Some(p),
    );
    b.add_track(
        Layer::Copper(0),
        Point::new(x0, y0 - h),
        Point::new(x0 + l, y0 - h),
        st0.width,
        Some(n),
    );
    // a foreign track along N from 2.5 mm on, just clear of it: room for skew meanders on
    // N's first 2.5 mm only
    let y = y0 - h - st0.width - mm(0.254) - mm(0.1);
    b.add_track(
        Layer::Copper(0),
        Point::new(x0 + mm(2.5), y),
        Point::new(x0 + l + mm(2.0), y),
        st0.width,
        Some(gnd),
    );
    let board = b.build();
    let w = import(&board);
    let cp = BoardRules::new(&board);
    let st = PairStyle {
        net_p: p,
        net_n: n,
        ..st0
    };
    let nid = w
        .iter()
        .find(|it| it.net == n && matches!(it.shape, Shape::Track { .. }))
        .map(|it| it.id)
        .unwrap();
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    let mut ts = PairTuneSession::new(&w, &cp, st, ms, 0.0);
    ts.skew_tolerance = mm(0.02) as f64;
    ts.start(nid, Point::new(x0 + mm(8.0), y0 - h)).unwrap();
    let (ln, lp) = ts.base_lengths().unwrap();
    let arc = std::f64::consts::FRAC_PI_2 * r as f64;
    assert!((lp - ln - arc).abs() < mm(0.005) as f64, "{lp} {ln}");
    ts.target = (lp + ln) / 2.0 + mm(3.0) as f64;
    let (res, _, _) = update_settled(&mut ts, Point::new(x0 + mm(32.0), y0 - h));
    let (la, lb) = res.lengths;
    assert_eq!(res.status, TuneStatus::Reached, "skew {}", la - lb);
    assert!((la - lb).abs() <= ts.skew_tolerance, "skew {}", la - lb);
    let tx = ts.commit().expect("committed");
    assert_eq!(tx.arcs.len(), 1, "{:?}", tx.arcs);
    let mut after = w.clone();
    for id in &tx.removed {
        after.remove(*id);
    }
    for it in &tx.added {
        after.insert(it.clone());
    }
    let bad: usize = after.iter().map(|it| after.colliding(it, &cp).len()).sum();
    assert_eq!(bad, 0);
}

/// Run 57: the run 54 whole-member skew meanders (straight) on a pair tuned with arc
/// meanders (`arcs_on`): the shorter member keeps the arc corners its pair bumps got where the
/// skew meanders leave them alone. Before, arc meanders switched the whole-member skew off.
#[test]
fn whole_member_skew_with_arc_meanders() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::tune::MeanderStyle;
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(60.0, 20.0)));
    let p = b.net("W_P");
    let n = b.net("W_N");
    let gnd = b.net("GND");
    // (gap over the board's default clearance of 0.254 mm)
    let st0 = PairStyle {
        gap: mm(0.3),
        ..style()
    };
    let h = st0.pitch() / 2;
    let (x0, y0) = (mm(8.0), mm(10.0));
    let r = mm(0.5);
    let l = mm(40.0);
    b.add_arc(
        Layer::Copper(0),
        Point::new(x0, y0 + h + r),
        r,
        180.0,
        270.0,
        st0.width,
        Some(p),
    );
    b.add_track(
        Layer::Copper(0),
        Point::new(x0, y0 + h),
        Point::new(x0 + l, y0 + h),
        st0.width,
        Some(p),
    );
    b.add_track(
        Layer::Copper(0),
        Point::new(x0, y0 - h),
        Point::new(x0 + l, y0 - h),
        st0.width,
        Some(n),
    );
    // a foreign track along N from 2.5 mm on, just clear of it: room for skew meanders on
    // N's first 2.5 mm only
    let y = y0 - h - st0.width - mm(0.254) - mm(0.1);
    b.add_track(
        Layer::Copper(0),
        Point::new(x0 + mm(2.5), y),
        Point::new(x0 + l + mm(2.0), y),
        st0.width,
        Some(gnd),
    );
    let board = b.build();
    let w = import(&board);
    let cp = BoardRules::new(&board);
    let st = PairStyle {
        net_p: p,
        net_n: n,
        ..st0
    };
    let nid = w
        .iter()
        .find(|it| it.net == n && matches!(it.shape, Shape::Track { .. }))
        .map(|it| it.id)
        .unwrap();
    let mut ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    ms.arcs = true;
    let mut ts = PairTuneSession::new(&w, &cp, st, ms, 0.0);
    ts.skew_tolerance = mm(0.02) as f64;
    ts.start(nid, Point::new(x0 + mm(8.0), y0 - h)).unwrap();
    let (ln, lp) = ts.base_lengths().unwrap();
    let arc = std::f64::consts::FRAC_PI_2 * r as f64;
    assert!((lp - ln - arc).abs() < mm(0.005) as f64, "{lp} {ln}");
    ts.target = (lp + ln) / 2.0 + mm(3.0) as f64;
    let (res, _, _) = update_settled(&mut ts, Point::new(x0 + mm(32.0), y0 - h));
    let (la, lb) = res.lengths;
    assert_eq!(res.status, TuneStatus::Reached, "skew {}", la - lb);
    assert!((la - lb).abs() <= ts.skew_tolerance, "skew {}", la - lb);
    let tx = ts.commit().expect("committed");
    // the imported arc and the arc corners of the pair meanders
    assert!(tx.arcs.len() > 1, "{:?}", tx.arcs);
    let mut after = w.clone();
    for id in &tx.removed {
        after.remove(*id);
    }
    for it in &tx.added {
        after.insert(it.clone());
    }
    let bad: usize = after.iter().map(|it| after.colliding(it, &cp).len()).sum();
    assert_eq!(bad, 0);
}

/// Run 58: as [`pair_tune_widens_the_pair_bumps_for_a_boxed_in_skew`] with a free foreign track
/// above the pair: the widened pair bumps (fewer, so taller) do not fit below it, the normal ones
/// do (walkaround: target reached, skew kept). With shove the session takes the widened bumps and
/// pushes the track – skew equalised, target reached, the committed board clean. Before, the
/// widened retry was walkaround only (the skew stayed with shove too).
#[test]
fn pair_tune_shoves_for_widened_pair_bumps() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::geom::path_length;
    use tr_route::tune::{MeanderStyle, TuneStatus};
    let st = style();
    let h = st.pitch() / 2;
    let p = [Pt::new(-mm(0.7), h), Pt::new(mm(12.0), h)];
    let n = [Pt::new(0, -h), Pt::new(mm(12.0), -h)];
    let mut w = World::new(mm(1.0));
    let seg = |a: Pt, b: Pt, net: NetId, locked: bool| Item {
        id: 0,
        net,
        shape: Shape::Track {
            a,
            b,
            width: st.width,
            layer: 0,
        },
        locked,
    };
    w.insert(seg(p[0], p[1], st.net_p, false));
    let nid = w.insert(seg(n[0], n[1], st.net_n, false));
    let y = -h - st.width - CL - mm(0.02);
    w.insert(seg(
        Pt::new(-mm(2.0), y),
        Pt::new(mm(14.0), y),
        NetId(9),
        true,
    ));
    // free copper above the pair: room for the normal pair bumps only
    w.insert(seg(
        Pt::new(-mm(2.0), mm(1.6)),
        Pt::new(mm(14.0), mm(1.6)),
        NetId(10),
        false,
    ));
    let cp = ConstClearance(CL);
    let now = (path_length(&p) + path_length(&n)) / 2.0;
    let target = now + mm(8.0) as f64;
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    let tol = mm(0.02) as f64;
    let session = |shove: bool| {
        let mut ts = PairTuneSession::new(&w, &cp, st, ms, target);
        ts.skew_tolerance = tol;
        if shove {
            ts.shove = Some(tr_route::shove::ShoveSettings::default());
        }
        ts.start(nid, Pt::new(mm(1.0), -h)).unwrap();
        let (r, _, _) = update_settled(&mut ts, Pt::new(mm(11.0), -h));
        (r, ts)
    };
    let (walk, _) = session(false);
    assert!(
        walk.status == TuneStatus::Reached && (walk.lengths.0 - walk.lengths.1).abs() > tol,
        "walkaround: {:?}",
        walk.status
    );
    let (r, mut ts) = session(true);
    let skew = (r.lengths.0 - r.lengths.1).abs();
    assert!(
        skew <= tol && r.status == TuneStatus::Reached && r.shoved_chains > 0,
        "skew {skew} {:?} shoved {}",
        r.status,
        r.shoved_chains
    );
    let tx = ts.commit().expect("committed");
    let mut after = w.clone();
    for id in &tx.removed {
        after.remove(*id);
    }
    for it in &tx.added {
        after.insert(it.clone());
    }
    let bad: usize = after.iter().map(|it| after.colliding(it, &cp).len()).sum();
    assert_eq!(bad, 0);
}

/// Run 59: a 1.8 mm pair whose members start with a 2 µm pad-entry stub (as the pair router
/// leaves them) takes a pair bump like the same pair without the stubs. Before, the stubs made
/// the coupled-run check shrink both stretch ends by half a spacing (1.8 mm → 1.1 mm: no bump),
/// so every pair shorter than 2.4 mm stayed untuned.
#[test]
fn timing_short_pair_with_pad_entry_stubs_takes_a_pair_bump() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::tune::MeanderStyle;
    let st = style();
    let h = st.pitch() / 2;
    let l = mm(1.8);
    let stub = 200; // 2 µm
    let seg = |a: Pt, b: Pt, net: NetId| Item {
        id: 0,
        net,
        shape: Shape::Track {
            a,
            b,
            width: st.width,
            layer: 0,
        },
        locked: false,
    };
    let mut w = World::new(mm(1.0));
    w.insert(seg(Pt::new(0, h + stub), Pt::new(0, h), st.net_p));
    w.insert(seg(Pt::new(0, -h - stub), Pt::new(0, -h), st.net_n));
    w.insert(seg(Pt::new(0, h), Pt::new(l, h), st.net_p));
    let nid = w.insert(seg(Pt::new(0, -h), Pt::new(l, -h), st.net_n));
    let cp = ConstClearance(CL);
    let target = (l + stub) as f64 + mm(2.0) as f64;
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    let mut ts = PairTuneSession::new(&w, &cp, st, ms, target);
    ts.start(nid, Pt::new(0, -h)).unwrap();
    let (r, max_ms, _) = update_settled(&mut ts, Pt::new(l, -h));
    assert_eq!(r.status, TuneStatus::Reached, "{} bumps", r.bumps);
    assert!(
        max_ms < perf::slacked(16.0) || cfg!(debug_assertions),
        "frame {max_ms} ms"
    );
    let tx = ts.commit().expect("committed");
    let mut after = w.clone();
    for id in &tx.removed {
        after.remove(*id);
    }
    for it in &tx.added {
        after.insert(it.clone());
    }
    let bad: usize = after.iter().map(|it| after.colliding(it, &cp).len()).sum();
    assert_eq!(bad, 0);
}

/// Run 60: a straight pair of 1.05 … 1.3 mm (1.5 … 1.86 meander spacings, shorter than one
/// chamfered bump with its end margins) takes one square-cornered pair bump in the last-resort
/// pass and reaches +2 mm; the result is clean, with the full own-track spacing kept, and
/// deterministic. Below 1.5 spacings nothing is placed.
#[test]
fn very_short_pair_takes_a_square_pair_bump() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneSession};
    use tr_route::tune::MeanderStyle;
    let st = style();
    let h = st.pitch() / 2;
    let seg = |a: Pt, b: Pt, net: NetId| Item {
        id: 0,
        net,
        shape: Shape::Track {
            a,
            b,
            width: st.width,
            layer: 0,
        },
        locked: false,
    };
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    for (l, reach) in [
        (mm(1.0), false),
        (mm(1.05), true),
        (mm(1.15), true),
        (mm(1.25), true),
    ] {
        let mut w = World::new(mm(1.0));
        w.insert(seg(Pt::new(0, h), Pt::new(l, h), st.net_p));
        let nid = w.insert(seg(Pt::new(0, -h), Pt::new(l, -h), st.net_n));
        let cp = ConstClearance(CL);
        let target = l as f64 + mm(2.0) as f64;
        let mut ts = PairTuneSession::new(&w, &cp, st, ms, target);
        ts.start(nid, Pt::new(0, -h)).unwrap();
        let (r, _, _) = update_settled(&mut ts, Pt::new(l, -h));
        assert_eq!(&r, ts.update(Pt::new(l, -h)).unwrap(), "deterministic");
        if !reach {
            assert_eq!(r.bumps, 0, "l {l}");
            continue;
        }
        assert_eq!(r.status, TuneStatus::Reached, "l {l}: {} bumps", r.bumps);
        assert_eq!(r.bumps, 1, "l {l}");
        // parallel legs of each member keep the meander spacing minus the pitch (centre
        // distance of the inner members of the two bump legs)
        for m in [&r.p, &r.n] {
            for i in 0..m.len() - 1 {
                for j in i + 2..m.len() - 1 {
                    let d = tr_route::geom::dist_seg_seg(m[i], m[i + 1], m[j], m[j + 1]);
                    assert!(
                        d >= (ms.spacing - st.pitch() - mm(0.001)) as f64,
                        "l {l}: legs {i} / {j} at {d}"
                    );
                }
            }
        }
        let tx = ts.commit().expect("committed");
        let mut after = w.clone();
        for id in &tx.removed {
            after.remove(*id);
        }
        for it in &tx.added {
            after.insert(it.clone());
        }
        let bad: usize = after.iter().map(|it| after.colliding(it, &cp).len()).sum();
        assert_eq!(bad, 0, "l {l}");
    }
}

/// Run 65: `PairRouter::chamfer_fallback` / [`tr_route::diffpair::tune_skew_with`] – the pair
/// router's skew tune (layer changes, `commit`) can keep the configured chamfer. A turned pair
/// between random foreign vias (seed 225 of a 300-scene sweep, the one scene where the fallback
/// changes the result): with the fallback the skew is equalised, without it the skew bumps
/// keep their chamfer and some skew stays; `tune_skew_biased` is the fallback-on variant.
#[test]
fn pair_router_skew_tune_can_keep_the_chamfer() {
    use tr_route::diffpair::{tune_skew_biased, tune_skew_with, PairRouter};
    let st = style();
    let cp = ConstClearance(CL);
    let tol = mm(0.01) as f64;
    let mut rng = Rng::new(225);
    let mut w = World::new(mm(1.0));
    let end = Pt::new(
        mm(6.0) + rng.range(0, mm(10.0)),
        rng.range(-mm(9.0), mm(9.0)),
    );
    for _ in 0..rng.range(4, 30) {
        let p = Pt::new(rng.range(mm(1.0), end.x), rng.range(-mm(10.0), mm(10.0)));
        w.insert(Item {
            id: 0,
            net: NetId(9),
            shape: Shape::Via {
                p,
                diameter: mm(0.6),
                layers: (0, 1),
            },
            locked: false,
        });
    }
    let (p0, n0) = (Pt::new(0, mm(0.2)), Pt::new(0, -mm(0.2)));
    let r = route_pair(&w, &cp, &st, p0, n0, end, CORNER, 64);
    assert!(r.reached && r.clean && r.skew() > tol);
    let (mut on, mut off, mut old) = (r.clone(), r.clone(), r.clone());
    assert_eq!(
        tune_skew_with(&w, &cp, &st, &mut on, tol, 0.0, true),
        TuneStatus::Reached
    );
    assert!(matches!(
        tune_skew_with(&w, &cp, &st, &mut off, tol, 0.0, false),
        TuneStatus::Short { .. }
    ));
    assert!(off.clean && off.skew() > tol);
    tune_skew_biased(&w, &cp, &st, &mut old, tol, 0.0);
    assert_eq!((&old.p, &old.n), (&on.p, &on.n));
    // the router's commit follows its switch
    let skew = |fallback: bool| {
        let mut pr = PairRouter::new(&w, &cp, st);
        pr.skew_tolerance = tol;
        pr.chamfer_fallback = fallback;
        pr.start(p0, n0);
        pr.update(end).unwrap();
        let tx = pr.commit().expect("clean pair");
        let (mut lp, mut ln) = (0.0, 0.0);
        for it in &tx.added {
            if let Shape::Track { a, b, .. } = it.shape {
                let l = tr_route::geom::path_length(&[a, b]);
                if it.net == st.net_p {
                    lp += l
                } else {
                    ln += l
                }
            }
        }
        (lp - ln).abs()
    };
    assert!(skew(true) <= tol + 1.0, "{}", skew(true));
    assert!(skew(false) > tol, "{}", skew(false));
}

/// Run 81: `PairTuneCache` – fresh pair-tune sessions per frame (as the editor builds them)
/// repeat a capped frame forever without it, and settle on exactly the unbudgeted result with
/// it; a changed setting or another rules tag drops it.
#[test]
fn pair_tune_cache_carries_placements_across_fresh_sessions() {
    use tr_route::diffpair::{pair_meander_settings, PairTuneCache, PairTuneSession};
    use tr_route::geom::path_length;
    use tr_route::shove::ShoveSettings;
    use tr_route::tune::MeanderStyle;
    let st = style();
    let ms = pair_meander_settings(&st, MeanderStyle::Accordion);
    let cp = ConstClearance(CL);
    const BUDGET: u64 = 20;
    let (mut capped, mut max_frames) = (0, 0);
    for seed in 0..60 {
        let (w, id, grab, end) = pair_tune_scene(seed);
        let base = w
            .iter()
            .filter(|it| it.net == st.net_p || it.net == st.net_n)
            .map(|it| match it.shape {
                Shape::Track { a, b, .. } => path_length(&[a, b]),
                _ => 0.0,
            })
            .sum::<f64>()
            / 2.0;
        let target = base + mm([2.0, 4.0, 6.0][(seed % 3) as usize]) as f64;
        let skew_tol = if seed % 2 == 0 { mm(0.05) as f64 } else { 0.0 };
        let session = |budget: Option<u64>, skew: f64| {
            let mut ts = PairTuneSession::new(&w, &cp, st, ms, target);
            ts.shove = Some(ShoveSettings::default());
            ts.skew_tolerance = skew;
            ts.effort_budget = budget;
            ts
        };
        let mut reference = session(None, skew_tol);
        reference.start(id, grab).unwrap();
        let want = reference.update(end).unwrap().clone();
        let frame = |cache: Option<PairTuneCache>, tag: u64, skew: f64| {
            let mut ts = session(Some(BUDGET), skew);
            if let Some(c) = cache {
                ts = ts.with_cache(c, tag);
            }
            ts.start(id, grab).unwrap();
            let r = ts.update(end).unwrap().clone();
            (r, ts.is_settled(), ts.take_cache())
        };
        let (r0, s0, _) = frame(None, 0, skew_tol);
        if s0 {
            assert_eq!(r0, want, "seed {seed}");
            continue;
        }
        capped += 1;
        let (r1, s1, _) = frame(None, 0, skew_tol);
        assert_eq!((&r1, s1), (&r0, false), "seed {seed}: fresh frames repeat");
        let mut cache = None;
        let mut frames = 0;
        let r = loop {
            frames += 1;
            assert!(frames < 300, "seed {seed}: never settles with the cache");
            let (r, s, c) = frame(cache.take(), 3, skew_tol);
            cache = Some(c);
            if s {
                break r;
            }
        };
        assert_eq!(r, want, "seed {seed}: settled with the cache == unbudgeted");
        max_frames = max_frames.max(frames);
        let full = cache.unwrap();
        assert!(!full.is_empty());
        // another tag: dropped (capped again)
        let (_, s_tag, full) = frame(Some(full), 4, skew_tol);
        assert!(!s_tag, "seed {seed}: cache kept across a rules tag change");
        // another setting: dropped at start
        let mut ts = session(Some(BUDGET), skew_tol + mm(0.01) as f64).with_cache(full, 4);
        ts.start(id, grab).unwrap();
        assert!(
            ts.take_cache().is_empty(),
            "seed {seed}: cache kept across a setting change"
        );
    }
    eprintln!(
        "pair tune cache: {capped} capped sessions settled with the cache in ≤ {max_frames} frames"
    );
    assert!(capped >= 5, "{capped} capped sessions");
}

/// Run 84: the pair context of `drag::pick_target` from the board's diff pairs and rules.
#[test]
fn pick_pair_of_reads_the_board_pairs() {
    let mut b = Board::builder(2, mm(1.6));
    b.outline_rect(Rect::new(Point::mm(0.0, 0.0), Point::mm(20.0, 20.0)));
    let p = b.net("USB_P");
    let n = b.net("USB_N");
    let other = b.net("GND");
    b.add_diff_pair("USB", p, n);
    b.add_rule(
        "usb",
        1,
        Scope::DiffPair("USB".into()),
        Scope::All,
        RuleKind::DiffPair {
            width: Range3::fixed(mm(0.18)),
            gap: Range3::fixed(mm(0.15)),
            max_uncoupled: mm(1.0),
        },
    );
    let board = b.build();
    let f = tr_route::model::pick_pair_of(&board, 0);
    let (d, _) = board.via_style(Some(p));
    let pp = f(p).unwrap();
    assert_eq!(pp.partner, n);
    assert_eq!(pp.max_pitch, 2 * mm(0.33));
    assert_eq!(pp.max_via_dist, 2 * (d.preferred + mm(0.33)));
    assert_eq!(f(n).unwrap().partner, p);
    assert_eq!(f(other), None);
}
