//! Whole router sessions on the dense board (pads, vias, broken tracks): random cursor
//! sequences with layer changes, all corner modes, arc corners on and off, walkaround and
//! shove (+ limit). Every preview and every commit must be clean, the same input must give the
//! same transaction, and the preview update stays within the 16 ms budget (p95, release).

#[path = "../../tr-geom/tests/common/perf.rs"]
mod perf;
use std::time::Instant;

use tr_route::gen::{dense_two_layer, DenseBoardSpec, Rng, MM};
use tr_route::geom::{Pt, PtExt};
use tr_route::item::{ConstClearance, Item, NetId, Shape};
use tr_route::line::CornerMode;
use tr_route::router::{RouteMode, RouteSettings, Router, ShoveFallback, Transaction};
use tr_route::world::World;

const CL: i64 = MM / 8;

/// First fuzz seed (`TR_ROUTE_FUZZ_FIRST`, default 0) – to replay one failing seed.
fn fuzz_first() -> u64 {
    std::env::var("TR_ROUTE_FUZZ_FIRST")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

/// `TR_ROUTE_SLOW_MS`: print updates slower than this (profiling aid).
fn slow_ms() -> Option<f64> {
    std::env::var("TR_ROUTE_SLOW_MS")
        .ok()
        .and_then(|v| v.parse().ok())
}

/// Number of fuzz seeds: `default`, or `TR_ROUTE_FUZZ_SEEDS` for longer local runs.
fn fuzz_seeds(default: u64) -> u64 {
    std::env::var("TR_ROUTE_FUZZ_SEEDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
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

struct Outcome {
    tx: Option<Transaction>,
    times: Vec<f64>,
    layer_changes: usize,
    dirty_previews: usize,
}

/// One session: start at a free point, 4 cursor moves, maybe a layer change, 3 more moves,
/// commit. `None` if the start point is blocked.
fn session(w: &World, cp: &ConstClearance, seed: u64, mode: RouteMode) -> Option<Outcome> {
    let mut rng = Rng::new(seed);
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
    let corner = modes[(seed % 4) as usize];
    let arc_radius = if rng.chance(50) { MM / 2 } else { 0 };
    let settings = RouteSettings {
        mode,
        corner,
        arc_radius,
        shove_fallback: if rng.chance(50) {
            ShoveFallback::Limit
        } else {
            ShoveFallback::Walkaround
        },
        width: MM / 5,
        via_layers: (0, 1),
        ..RouteSettings::default()
    };
    let mut r = Router::new(w, cp, settings);
    let net = NetId(10_000 + seed);
    let p0 = Pt::new(rng.range(2 * MM, 38 * MM), rng.range(2 * MM, 38 * MM));
    let layer = (rng.next_u64() % 2) as u8;
    if r.start(p0, layer, net).is_err() {
        return None;
    }
    let mut out = Outcome {
        tx: None,
        times: Vec::new(),
        layer_changes: 0,
        dirty_previews: 0,
    };
    let mut cur = p0;
    let mut layer = layer;
    let mut last = None;
    let mut last_cursor = None;
    for step in 0..8 {
        let c = Pt::new(
            (cur.x + rng.range(-8 * MM, 8 * MM)).clamp(MM, 39 * MM),
            (cur.y + rng.range(-8 * MM, 8 * MM)).clamp(MM, 39 * MM),
        );
        tr_route::prof::take();
        let t0 = Instant::now();
        let pv = r.update(c).unwrap();
        let ms = t0.elapsed().as_secs_f64() * 1e3;
        last_cursor = Some(c);
        out.times.push(ms);
        if slow_ms().is_some_and(|t| ms > t) {
            eprintln!(
                "slow update: seed {seed} step {step} {ms:.2} ms {:?}",
                tr_route::prof::take()
            );
        }
        // preview check: the board with this preview applied is clean
        let tx = Transaction {
            added: pv.items.clone(),
            removed: pv.removed.clone(),
            modified: Vec::new(),
            arcs: Vec::new(),
        };
        let mut added = tx.added.clone();
        added.extend(pv.changed.iter().cloned());
        let after = apply(w, &Transaction { added, ..tx });
        if violations(&after, cp) > 0 {
            out.dirty_previews += 1;
        }
        if let Some(Shape::Track { b, .. }) = pv.items.last().map(|i: &Item| i.shape.clone()) {
            cur = b;
        }
        last = Some(pv);
        if step == 3 && rng.chance(60) {
            let to = 1 - layer;
            if r.switch_layer(to).is_ok() {
                layer = to;
                out.layer_changes += 1;
            }
        }
    }
    // run 90 (arc-board seed 5059): a paused grid search is finished by `commit`; the editor
    // keeps updating on idle frames until settled – the last preview is the settled one
    let mut idle = 0;
    while !r.is_settled() && idle < 1000 {
        idle += 1;
        let c = last_cursor.expect("updated");
        last = Some(r.update(c).unwrap());
    }
    assert!(
        r.is_settled(),
        "seed {seed}: no settle in {idle} idle frames"
    );
    out.tx = r.commit().ok();
    // the last preview shows exactly what the commit does (base-relative, all stretches)
    if let (Some(pv), Some(tx)) = (&last, &out.tx) {
        let mut removed = tx.removed.clone();
        removed.sort_unstable();
        assert_eq!(
            pv.removed, removed,
            "seed {seed}: preview removed != commit removed"
        );
        let key = |it: &Item| format!("{:?}{:?}", it.net, it.shape);
        let mut a: Vec<String> = pv.items.iter().chain(&pv.changed).map(key).collect();
        let mut b: Vec<String> = tx.added.iter().map(key).collect();
        a.sort();
        b.sort();
        if a != b {
            for x in a.iter().filter(|x| !b.contains(x)) {
                eprintln!("seed {seed}: only in preview: {x}");
            }
            for x in b.iter().filter(|x| !a.contains(x)) {
                eprintln!("seed {seed}: only in commit: {x}");
            }
        }
        assert_eq!(a, b, "seed {seed}: preview copper != commit copper");
    }
    Some(out)
}

#[test]
fn timing_random_sessions_are_clean_deterministic_and_fast() {
    let spec = DenseBoardSpec {
        pads: 120,
        ..DenseBoardSpec::default()
    };
    let w = dense_two_layer(&spec);
    let cp = ConstClearance(CL);
    assert_eq!(violations(&w, &cp), 0);
    let mut times = Vec::new();
    let (mut sessions, mut commits, mut changes, mut dirty) = (0, 0, 0, 0);
    let (mut tunes, mut tuned) = (0, 0);
    // + regression seeds found by long runs (673: a later stretch's shove moved the session's
    // own via; 1057: a re-rounded squared corner's straight legs passed a neighbour, run 90)
    let regress: &[u64] = if fuzz_first() == 0 { &[673, 1057] } else { &[] };
    for seed in (fuzz_first()..fuzz_seeds(160)).chain(regress.iter().copied()) {
        let mode = if seed % 3 == 0 {
            RouteMode::Walkaround
        } else {
            RouteMode::Shove
        };
        let Some(o) = session(&w, &cp, seed, mode) else {
            continue;
        };
        sessions += 1;
        changes += o.layer_changes;
        dirty += o.dirty_previews;
        times.extend(o.times.iter().copied());
        let again = session(&w, &cp, seed, mode).unwrap();
        assert_eq!(o.tx, again.tx, "seed {seed}: nondeterministic");
        if let Some(tx) = &o.tx {
            commits += 1;
            let after = apply(&w, tx);
            assert_eq!(
                violations(&after, &cp),
                0,
                "seed {seed} ({mode:?}): dirty commit"
            );
            // length-tune the routed track interactively (+2 mm over its first leg's chain)
            if let Some(first) = after.iter().find(|it| {
                it.net == NetId(10_000 + seed) && matches!(it.shape, Shape::Track { .. })
            }) {
                let Shape::Track { a, b, .. } = first.shape else {
                    unreachable!()
                };
                let ms = tr_route::tune::MeanderSettings::for_track(MM / 5, CL);
                let mut ts = tr_route::tune::TuneSession::new(&after, &cp, ms, 0.0);
                if ts.start(first.id, a).is_ok() {
                    ts.target = ts.base_length().unwrap() + (2 * MM) as f64;
                    ts.update(b).unwrap();
                    tunes += 1;
                    if let Some(t2) = ts.commit() {
                        tuned += 1;
                        assert_eq!(
                            violations(&apply(&after, &t2), &cp),
                            0,
                            "seed {seed}: dirty tune"
                        );
                    }
                }
            }
            // every arc's tangent points are on the committed chords
            for a in &tx.arcs {
                let on = |p: Pt| {
                    tx.added
                        .iter()
                        .any(|it| matches!(it.shape, Shape::Track { a, b, .. } if a == p || b == p))
                };
                assert!(
                    on(a.arc.start) && on(a.arc.end),
                    "seed {seed}: loose arc {a:?}"
                );
            }
        }
    }
    times.sort_by(f64::total_cmp);
    let p95 = times[times.len() * 95 / 100];
    let max = *times.last().unwrap();
    eprintln!(
        "sessions {sessions}, commits {commits}, layer changes {changes}, dirty previews {dirty}, \
         updates {} p95 {p95:.2} ms max {max:.2} ms; tunes {tuned}/{tunes} with meanders",
        times.len()
    );
    assert!(
        sessions >= 40 || fuzz_first() > 0,
        "too few free starts: {sessions}"
    );
    assert_eq!(commits, sessions, "every session commits");
    assert_eq!(dirty, 0, "dirty previews");
    if !cfg!(debug_assertions) {
        assert!(p95 < perf::slacked(16.0), "p95 {p95:.2} ms over budget");
    }
}

/// Diff-pair sessions: random cursor moves, a via-pair layer change, walkaround and shove, on
/// the dense board and on a sparser one (where via pairs fit). Every preview marked clean is
/// clean on the board (base-relative), every commit is clean and deterministic, update p95
/// within budget.
#[test]
fn timing_random_pair_sessions_are_clean_and_deterministic() {
    let dense = DenseBoardSpec {
        pads: 120,
        ..DenseBoardSpec::default()
    };
    let sparse = DenseBoardSpec {
        pitch: 2 * MM,
        fill_percent: 40,
        vias: 40,
        pads: 40,
        ..DenseBoardSpec::default()
    };
    // (run 57: a fourth row tunes the arc board's pairs with arc meanders)
    for (label, spec, min_changes, arc_meanders) in [
        ("dense", dense, 0, false),
        ("sparse", sparse, 3, false),
        ("arcs", arc_board_spec(), 0, false),
        ("arc meanders", arc_board_spec(), 0, true),
    ] {
        // profiling aid: `TR_ROUTE_ROWS=arc` runs only the rows whose label contains it
        if std::env::var("TR_ROUTE_ROWS").is_ok_and(|r| !label.contains(r.as_str())) {
            continue;
        }
        let st = pair_sessions(&spec, arc_meanders, fuzz_first()..fuzz_seeds(120));
        eprintln!(
            "{label}: pair sessions {}, commits {}, via-pair changes {}, dirty clean-previews {}, \
             updates {} p95 {:.2} ms max {:.2} ms; pair tunes {}/{} reached +2 mm \
             ({} with shove, {} shoved, tune p95 {:.2} ms, settled in ≤ {} frames); skew equalised {}/{} ({} with shove); \
             {} commits re-rounded arcs",
            st.sessions,
            st.commits,
            st.changes,
            st.dirty,
            st.times.len(),
            st.p95,
            st.times.last().copied().unwrap_or(0.0),
            st.tuned,
            st.tunes,
            st.tuned_shove,
            st.shoved,
            st.tune_times
                .get(st.tune_times.len() * 95 / 100)
                .copied()
                .unwrap_or(0.0),
            st.max_tune_frames,
            st.equalised,
            st.skewed,
            st.equalised_shove,
            st.with_arcs
        );
        // (run 56: per pair, see `shove_not_worse` – a shoving tune may trade a skew-only
        // equalisation for the pair bumps' length; it never loses both)
        let shove_mismatch: f64 = st.shove_results.iter().map(|r| r.1 + r.2).sum();
        // diagnosis aid (run 71): `TR_ROUTE_DUMP=1` prints every pair tune (seed, missing,
        // skew in internal units), walkaround (`WALK`) and shoving (`SHOVE`), for A/B diffs
        if std::env::var("TR_ROUTE_DUMP").is_ok() {
            for r in &st.shove_results {
                eprintln!("SHOVE {label} {} {:.0} {:.0}", r.0, r.1, r.2);
            }
        }
        eprintln!(
            "{label}: length missing + skew, summed over the pair tunes: {:.2} mm ({:.2} mm with shove)",
            st.walk_mismatch / MM as f64,
            shove_mismatch / MM as f64
        );
        // run 61 (walkaround pair bumps on the other side when the skew is left): 52.2 → 51.6
        // dense, 53.5 → 53.1 arcs
        // run 59 (pad-entry stubs no longer shrink the stretch; skew-room retry): the summed
        // mismatch was 64.7 / 14.6 / 63.3 / 64.4 mm before
        // run 60 (square pair bumps for very short stretches; now 52.2 / 14.6 / 53.5 / 55.4 mm,
        // 33.9 / 9.4 / 36.8 / 43.8 with shove): 56.6 / 14.6 / 55.5 / 57.5 mm
        // before (walkaround), 43.4 / 9.4 / 39.3 / 46.3 mm with shove
        // run 63 (single-track ¾-chamfer retry, also in the skew passes; ¾-chamfer pair bumps
        // with shove): 48.5 / 14.6 / 50.8 / 53.2 mm → 48.5 / 14.3 / 50.5 / 51.2 mm, with shove
        // 31.9 / 9.4 / 36.2 / 43.6 → 31.8 / 9.1 / 36.2 / 41.3 mm
        // run 69 (square bumps flush with an outside corner): 48.5 / 14.3 / 50.5 / 51.2 mm →
        // 47.4 / 13.4 / 42.7 / 45.8 mm, with shove 31.8 / 9.1 / 36.2 / 41.3 → 29.4 / 8.6 / 26.4 /
        // 35.6 mm
        // run 70 (arc pair bumps on half their end legs when the skew is left, walkaround):
        // arc meanders 45.8 / 35.6 → 44.5 / 34.5 mm; unrounded first pass taken as it is:
        // 44.5 / 32.9 mm
        // run 71 (tightest member arcs as a third stage): arc meanders 44.5 → 44.2 mm
        let (bound, shove_bound) = match label {
            "dense" => (48.0, 30.0),
            "sparse" => (13.8, 9.0),
            "arcs" => (43.5, 27.0),
            _ => (44.8, 33.5),
        };
        // the summed bounds hold for the default seed set only (long fuzz runs from another
        // first seed check the per-session invariants below)
        let default_seeds = fuzz_first() == 0 && fuzz_seeds(120) == 120;
        assert!(
            !default_seeds || st.walk_mismatch / (MM as f64) < bound,
            "{label}: summed length missing + skew {:.2} mm",
            st.walk_mismatch / MM as f64
        );
        assert!(
            !default_seeds || shove_mismatch / (MM as f64) < shove_bound,
            "{label}: summed length missing + skew with shove {:.2} mm",
            shove_mismatch / MM as f64
        );
        assert_eq!(st.shove_worse, 0, "{label}: shove lost length and skew");
        assert!(
            st.tuned_shove >= st.tuned,
            "{label}: shove reaches at least as often"
        );
        assert!(
            st.sessions >= 20 || fuzz_first() > 0,
            "{label}: too few free starts"
        );
        assert!(
            st.commits * 2 >= st.sessions,
            "{label}: most sessions commit"
        );
        assert!(
            st.changes >= min_changes,
            "{label}: layer changes {}",
            st.changes
        );
        assert_eq!(st.dirty, 0, "{label}");
        // run 78 (skew results replayed across the window placements of a stretch): the
        // default seeds settle in ≤ 2 / 4 / 3 / 11 frames (were 3 / 5 / 4 / 13); effort is
        // counted, not timed, so the frame count is deterministic
        assert!(
            !default_seeds || st.max_tune_frames <= 12,
            "{label}: shoving pair tunes settle in {} frames",
            st.max_tune_frames
        );
        if !cfg!(debug_assertions) {
            assert!(
                st.p95 < perf::slacked(16.0),
                "{label}: p95 {:.2} ms over budget",
                st.p95
            );
            // run 57: the tune frames too (every frame until settled, shoving tunes)
            let tt = &st.tune_times;
            let tp95 = tt.get(tt.len() * 95 / 100).copied().unwrap_or(0.0);
            assert!(
                tp95 < perf::slacked(16.0),
                "{label}: tune p95 {tp95:.2} ms over budget"
            );
        }
    }
}

/// Run 59 regressions on the arc board (fail without the run 59 changes):
/// seed 90 – the pair bump against fixed copper always took the preferred side, whose shove
/// cannot clear a neighbour; the other side shoves and reaches the target with the skew
/// equalised (was 1.4 mm short, 0.29 mm skew).
/// seed 25 (arc meanders) – the other-side shove places a pair bump that leaves the pair short
/// and skewed (1.0 mm, 0.86 mm); the skew-only result (1.6 mm short, skew equalised) gives up
/// less length than the skew it removes and is kept.
#[test]
fn pair_tune_shoves_on_the_other_side_and_keeps_the_skew() {
    let tol = (MM / 50) as f64;
    let st = pair_sessions(&arc_board_spec(), false, 90..91);
    let &(_, miss, skew) = st.shove_results.first().expect("seed 90 tuned");
    assert!(
        miss <= tol && skew <= tol,
        "seed 90: missing {miss}, skew {skew}"
    );
    let st = pair_sessions(&arc_board_spec(), true, 25..26);
    let &(_, miss, skew) = st.shove_results.first().expect("seed 25 tuned");
    assert!(skew <= tol, "seed 25: missing {miss}, skew {skew}");
}

/// Run 61 regression (dense board, seed 109, walkaround): the pair bump on the preferred side
/// leaves the shorter member inside the U and no room for its skew meanders (0.2 mm short,
/// 0.41 mm skew); on the other side the shorter member runs outside and the bump itself takes
/// the skew – length reached, skew equalised, nothing shoved.
#[test]
fn walkaround_pair_bump_takes_the_side_that_lengthens_the_shorter_member() {
    let dense = DenseBoardSpec {
        pads: 120,
        ..DenseBoardSpec::default()
    };
    let st = pair_sessions(&dense, false, 109..110);
    assert_eq!(st.tunes, 1, "seed 109 tuned");
    let tol = (MM / 50) as f64;
    assert!(
        st.walk_mismatch <= 2.0 * tol,
        "seed 109: walkaround length missing + skew {}",
        st.walk_mismatch
    );
}

/// Run 69: short L-shaped pairs on the arc board (seeds 61 / 71 / 119, open since run 58) – the
/// long leg (≈ 1.05 mm, 1.5 spacings) held no bump between the corner margin and the end margin;
/// a square bump flush with the outside corner fits (61 / 119 alone and on the board; 71 was
/// room-limited and now reaches with shove). Was 1.65 mm missing each.
#[test]
fn short_l_shaped_pairs_take_a_bump_flush_with_the_corner() {
    let tol = (MM / 50) as f64;
    for seed in [61, 119] {
        let st = pair_sessions(&arc_board_spec(), false, seed..seed + 1);
        assert_eq!(st.tunes, 1, "seed {seed} tuned");
        assert!(
            st.walk_mismatch <= tol,
            "seed {seed}: walkaround length missing + skew {}",
            st.walk_mismatch
        );
    }
    let st = pair_sessions(&arc_board_spec(), false, 71..72);
    assert_eq!(st.tunes, 1, "seed 71 tuned");
    let (_, short, skew) = st.shove_results[0];
    assert!(
        short + skew <= tol,
        "seed 71 with shove: short {short}, skew {skew}"
    );
}

/// Run 70: the same short pairs with arc meanders (arc board seeds 46 / 61 / 119) – the pair
/// bump's arc corners next to the stretch ends took their whole end leg, the shorter member kept
/// no straight room for its skew meanders (skew 0.70 → 0.55 mm left on 61 / 119, 0.15 mm on 46
/// with 0.08 mm missing); with those corners on half their end leg the skew is equalised and
/// the length reached, walking around.
#[test]
fn arc_pair_bumps_leave_the_shorter_member_room_for_its_skew() {
    let tol = (MM / 50) as f64;
    for seed in [46, 61, 119] {
        let st = pair_sessions(&arc_board_spec(), true, seed..seed + 1);
        assert_eq!(st.tunes, 1, "seed {seed} tuned");
        assert!(
            st.walk_mismatch <= tol,
            "seed {seed}: walkaround length missing + skew {}",
            st.walk_mismatch
        );
    }
}

/// Run 70: arc board seed 72 with arc meanders and shove – the first pass's bump takes no member
/// arc (too tight), the further passes aimed for rounded corners moved it and the shoving tune
/// stayed 1.71 mm short; the unrounded first pass is now taken as the chamfered tune would be
/// (0.02 mm short).
#[test]
fn unrounded_first_pass_is_taken_as_it_is() {
    let st = pair_sessions(&arc_board_spec(), true, 72..73);
    let &(_, miss, skew) = st.shove_results.first().expect("seed 72 tuned");
    assert!(
        miss <= (MM / 20) as f64,
        "seed 72 with shove: missing {miss}, skew {skew}"
    );
}

/// Run 62: dense seed 23 (a pair hooking around a foreign track's end, open since run 40) –
/// the skew left after the small skew bumps fits in taller ones on the shorter member's leg;
/// was 0.12 mm short with 0.25 mm skew after the shove, 0.37 mm missing + skew walking around.
#[test]
fn taller_skew_bumps_take_a_skew_the_small_ones_leave() {
    let dense = DenseBoardSpec {
        pads: 120,
        ..DenseBoardSpec::default()
    };
    let st = pair_sessions(&dense, false, 23..24);
    assert_eq!(st.tunes, 1, "seed 23 tuned");
    let tol = (MM / 50) as f64;
    assert!(
        st.walk_mismatch <= tol,
        "seed 23: walkaround length missing + skew {}",
        st.walk_mismatch
    );
    let (_, short, skew) = st.shove_results[0];
    assert!(
        short + skew <= tol,
        "seed 23 with shove: short {short}, skew {skew}"
    );
}

/// Run 71: arc-board seed 100 with arc meanders, walking around – the 4-spacing member arcs
/// (full or half end legs) left the shorter member little straight room for its skew meanders
/// (0.84 mm short, 0.32 mm skew); the tightest member arcs leave 0.72 mm short, 0.12 mm skew.
#[test]
fn tightest_member_arcs_leave_the_skew_meanders_room() {
    let st = pair_sessions(&arc_board_spec(), true, 100..101);
    assert_eq!(st.tunes, 1, "seed 100 tuned");
    assert!(
        st.walk_mismatch <= 0.95 * MM as f64,
        "seed 100: walkaround length missing + skew {}",
        st.walk_mismatch
    );
}

/// Run 72 (owner policy switch `PairTuneSession::skew_trade`): arc-board seed 116 with arc
/// meanders, walking around – length first keeps the reached length with 0.70 mm skew; allowed
/// to give up 0.1 mm, the wider-spacing skew retry ends 0.08 mm short with the skew equalised.
#[test]
fn skew_trade_gives_up_a_little_length_for_a_large_skew() {
    let first = pair_sessions(&arc_board_spec(), true, 116..117);
    SKEW_TRADE.with(|c| c.set((MM / 10) as f64));
    let traded = pair_sessions(&arc_board_spec(), true, 116..117);
    SKEW_TRADE.with(|c| c.set(0.0));
    assert_eq!((first.tunes, traded.tunes), (1, 1), "seed 116 tuned");
    if std::env::var("TR_ROUTE_SKEW_TRADE").is_err() {
        assert!(
            first.walk_mismatch > 0.5 * MM as f64,
            "length first: missing + skew {}",
            first.walk_mismatch
        );
    }
    assert!(
        traded.walk_mismatch < 0.15 * MM as f64,
        "skew trade: missing + skew {}",
        traded.walk_mismatch
    );
}

/// Run 62: arc-board seeds 46 / 113 – the walkaround's pair bumps fell short (0.13 / 1.11 mm
/// missing + skew); with ¾ of the chamfer the bumps fit the room and reach the length without
/// shoving.
#[test]
fn pair_bumps_with_a_smaller_chamfer_reach_the_length() {
    let tol = (MM / 50) as f64;
    for seed in [46, 113] {
        let st = pair_sessions(&arc_board_spec(), false, seed..seed + 1);
        assert_eq!(st.tunes, 1, "seed {seed} tuned");
        assert!(
            st.walk_mismatch <= tol,
            "seed {seed}: walkaround length missing + skew {}",
            st.walk_mismatch
        );
    }
}

/// Run 63: still short with shove, the ¾-chamfer pair bumps are shoved too (kept when clearly
/// longer without giving up skew): dense seed 93 (0.08 mm short) and arc-meander seed 110
/// (0.14 mm short, 0.27 mm skew) reach the length with the skew within tolerance.
#[test]
fn shoved_pair_bumps_with_a_smaller_chamfer_reach_the_length() {
    let tol = (MM / 50) as f64;
    let dense = DenseBoardSpec {
        pads: 120,
        ..DenseBoardSpec::default()
    };
    for (spec, arcs, seed) in [(dense, false, 93u64), (arc_board_spec(), true, 110)] {
        let st = pair_sessions(&spec, arcs, seed..seed + 1);
        assert_eq!(st.shove_results.len(), 1, "seed {seed} tuned");
        let (_, short, skew) = st.shove_results[0];
        assert!(
            short <= tol && skew <= tol,
            "seed {seed}: short {short}, skew {skew}"
        );
    }
}

thread_local! {
    /// run 64: `MeanderSettings::chamfer_fallback` of the pair sessions' tunes (default on)
    static CHAMFER_FALLBACK: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    /// Run 72: `PairTuneSession::skew_trade` of the pair sessions (0: length first) –
    /// `TR_ROUTE_SKEW_TRADE` (mm) sets it for every row (measurement aid).
    static SKEW_TRADE: std::cell::Cell<f64> = std::cell::Cell::new(
        std::env::var("TR_ROUTE_SKEW_TRADE")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .map_or(0.0, |mm| mm * MM as f64),
    );
}

/// Run 64: with `chamfer_fallback` off the ¾-chamfer pair bumps are not tried – the walkaround
/// cases of `pair_bumps_with_a_smaller_chamfer_reach_the_length` stay short (the editor
/// option "keep my chamfer" works), and with it on again they reach.
#[test]
fn chamfer_fallback_off_keeps_the_pair_chamfer() {
    let tol = (MM / 50) as f64;
    for seed in [46, 113] {
        CHAMFER_FALLBACK.with(|c| c.set(false));
        let off = pair_sessions(&arc_board_spec(), false, seed..seed + 1);
        CHAMFER_FALLBACK.with(|c| c.set(true));
        assert_eq!(off.tunes, 1, "seed {seed} tuned");
        assert!(
            off.walk_mismatch > tol,
            "seed {seed}: reached without the fallback ({})",
            off.walk_mismatch
        );
    }
}

struct PairStats {
    with_arcs: usize,
    tunes: usize,
    tuned: usize,
    tuned_shove: usize,
    shoved: usize,
    /// pair tunes starting with skew over the tolerance; of those equalised (walkaround,
    /// with shove)
    skewed: usize,
    /// pair tunes whose shove result is both shorter and more skewed than the walkaround's
    shove_worse: usize,
    equalised: usize,
    equalised_shove: usize,
    tune_times: Vec<f64>,
    /// most frames a shoving pair tune took to settle (run 73)
    max_tune_frames: usize,
    sessions: usize,
    commits: usize,
    changes: usize,
    dirty: usize,
    times: Vec<f64>,
    p95: f64,
    /// per tuned pair: (seed, length missing with shove, skew with shove), in base units
    shove_results: Vec<(u64, f64, f64)>,
    /// run 59: sum over the tuned pairs of length missing + skew (walkaround), base units
    walk_mismatch: f64,
}

fn pair_sessions(
    spec: &DenseBoardSpec,
    arc_meanders: bool,
    seeds: std::ops::Range<u64>,
) -> PairStats {
    use tr_route::diffpair::{
        pair_meander_settings, PairMode, PairRouter, PairStyle, PairTuneSession, PairVia,
    };
    use tr_route::tune::MeanderStyle;
    let board = tr_route::gen::dense_two_layer_board(spec);
    let w = tr_route::model::import(&board);
    let cp = ConstClearance(CL);
    assert_eq!(violations(&w, &cp), 0);
    let style = |net: u64| PairStyle {
        net_p: NetId(net),
        net_n: NetId(net + 1),
        width: MM * 3 / 20,
        gap: MM / 5,
        layer: 0,
        max_uncoupled: 2 * MM,
    };
    let via = PairVia {
        diameter: MM * 3 / 5,
        layers: (0, 1),
    };
    let free = |p: Pt, layer: u8, net: NetId| {
        let probe = Item {
            id: 0,
            net,
            shape: Shape::Track {
                a: p,
                b: p,
                width: MM * 3 / 20,
                layer,
            },
            locked: false,
        };
        w.colliding(&probe, &cp).is_empty()
    };
    let run = |seed: u64| -> Option<(Option<Transaction>, Vec<f64>, usize, usize)> {
        let mut rng = Rng::new(1000 + seed);
        let net = 20_000 + 2 * seed;
        let p0 = Pt::new(rng.range(3 * MM, 37 * MM), rng.range(3 * MM, 37 * MM));
        let h = (MM * 3 / 20 + MM / 5) / 2;
        let (sp, sn) = (Pt::new(p0.x, p0.y + h), Pt::new(p0.x, p0.y - h));
        if !free(sp, 0, NetId(net)) || !free(sn, 0, NetId(net + 1)) {
            return None;
        }
        let mut pr = PairRouter::new(&w, &cp, style(net));
        pr.mode = if seed.is_multiple_of(2) {
            PairMode::Shove
        } else {
            PairMode::Walkaround
        };
        pr.start(sp, sn);
        let (mut times, mut changes, mut dirty) = (Vec::new(), 0, 0);
        let mut cur = p0;
        for step in 0..6 {
            let c = Pt::new(
                (cur.x + rng.range(-8 * MM, 8 * MM)).clamp(MM, 39 * MM),
                (cur.y + rng.range(-8 * MM, 8 * MM)).clamp(MM, 39 * MM),
            );
            tr_route::prof::take();
            let t0 = Instant::now();
            let reached = pr.update(c).map(|r| r.reached);
            let ms = t0.elapsed().as_secs_f64() * 1e3;
            times.push(ms);
            if slow_ms().is_some_and(|t| ms > t) {
                eprintln!(
                    "slow pair update: seed {seed} step {step} {ms:.2} ms {:?}",
                    tr_route::prof::take()
                );
            }
            if reached == Some(true) {
                cur = c;
            }
            let pv = pr.preview();
            if pv.clean {
                let mut shown = w.clone();
                for id in &pv.removed {
                    assert!(
                        shown.remove(*id).is_some(),
                        "seed {seed}: preview removes unknown {id}"
                    );
                }
                for it in pv.items.iter().chain(&pv.changed) {
                    shown.insert(it.clone());
                }
                if violations(&shown, &cp) > 0 {
                    dirty += 1;
                }
            }
            if step == 2 && rng.chance(70) && pr.switch_layer(1, via).is_ok() {
                changes += 1;
            }
        }
        Some((pr.commit(), times, changes, dirty))
    };
    let mut st = PairStats {
        with_arcs: 0,
        tunes: 0,
        tuned: 0,
        tuned_shove: 0,
        shoved: 0,
        skewed: 0,
        shove_worse: 0,
        equalised: 0,
        equalised_shove: 0,
        tune_times: Vec::new(),
        max_tune_frames: 0,
        sessions: 0,
        commits: 0,
        changes: 0,
        dirty: 0,
        times: Vec::new(),
        p95: 0.0,
        shove_results: Vec::new(),
        walk_mismatch: 0.0,
    };
    for seed in seeds {
        let Some((tx, t, ch, d)) = run(seed) else {
            continue;
        };
        st.sessions += 1;
        st.changes += ch;
        st.dirty += d;
        st.times.extend(t);
        let again = run(seed).unwrap();
        assert_eq!(tx, again.0, "seed {seed}: nondeterministic");
        if let Some(tx) = tx {
            st.commits += 1;
            let after = apply(&w, &tx);
            assert_eq!(violations(&after, &cp), 0, "seed {seed}: dirty commit");
            if !tx.arcs.is_empty() {
                st.with_arcs += 1;
                assert!(
                    export_clean(&board, &w, &tx),
                    "seed {seed}: exported pair commit with arcs not clean"
                );
            }
            // then length-tune the routed pair interactively (+2 mm, with skew): clean
            let net = 20_000 + 2 * seed;
            let pst = style(net);
            let p_tracks: Vec<(u64, Pt, Pt)> = after
                .iter()
                .filter_map(|it| match it.shape {
                    Shape::Track { a, b, layer: 0, .. } if it.net == NetId(net) => {
                        Some((it.id, a, b))
                    }
                    _ => None,
                })
                .collect();
            if let (Some(first), Some(last)) = (p_tracks.first(), p_tracks.last()) {
                let ms = tr_route::tune::MeanderSettings {
                    arcs: arc_meanders,
                    chamfer_fallback: CHAMFER_FALLBACK.with(|c| c.get()),
                    ..pair_meander_settings(&pst, MeanderStyle::Accordion)
                };
                let mut ts = PairTuneSession::new(&after, &cp, pst, ms, 0.0);
                ts.skew_tolerance = (MM / 50) as f64;
                ts.skew_trade = SKEW_TRADE.with(|c| c.get());
                if ts.start(first.0, first.1).is_ok() {
                    // run 32: capped updates compared settled
                    ts.update(first.1).unwrap();
                    let r0 = ts.settle().unwrap().clone();
                    ts.target = (r0.lengths.0 + r0.lengths.1) / 2.0 + (2 * MM) as f64;
                    ts.update(last.2).unwrap();
                    let r = ts.settle().unwrap().clone();
                    if std::env::var("TR_ROUTE_DIAG").is_ok() {
                        // the same tune with only the pair on the board: geometry vs room
                        let mut alone = World::new(MM);
                        for it in after.iter() {
                            if it.net == NetId(net) || it.net == NetId(net + 1) {
                                alone.insert(it.clone());
                            }
                        }
                        let mut ta = PairTuneSession::new(
                            &alone,
                            &cp,
                            pst,
                            pair_meander_settings(&pst, MeanderStyle::Accordion),
                            ts.target,
                        );
                        ta.skew_tolerance = ts.skew_tolerance;
                        let alone_r = ta
                            .start(first.0, first.1)
                            .ok()
                            .map(|_| ta.update(last.2).unwrap().clone());
                        let alone_status = alone_r.as_ref().map(|r| r.status.clone());
                        // and with the board's foreign tracks removed (pads / vias kept)
                        let mut fixed_only = World::new(MM);
                        for it in after.iter() {
                            if it.net == NetId(net)
                                || it.net == NetId(net + 1)
                                || !matches!(it.shape, Shape::Track { .. })
                            {
                                fixed_only.insert(it.clone());
                            }
                        }
                        let mut tf = PairTuneSession::new(
                            &fixed_only,
                            &cp,
                            pst,
                            pair_meander_settings(&pst, MeanderStyle::Accordion),
                            ts.target,
                        );
                        tf.skew_tolerance = ts.skew_tolerance;
                        let fixed_status = tf
                            .start(first.0, first.1)
                            .ok()
                            .map(|_| tf.update(last.2).unwrap().status.clone());
                        eprintln!(
                            "pair tune diag seed {seed} without foreign tracks: {fixed_status:?}"
                        );
                        if let (Ok(dir), Some(ar)) = (std::env::var("TR_ROUTE_DIAG_SVG"), &alone_r)
                        {
                            diag_svg(
                                &dir,
                                &format!("{}_{}_{seed}", spec.pitch / (MM / 10), spec.vias),
                                &alone,
                                ar,
                            );
                            // and the board around the pair (`r`: tuned on the board)
                            let both: Vec<Pt> = r.p.iter().chain(&r.n).copied().collect();
                            let bb = tr_route::geom::BBox::of_all(&both).inflate(2 * MM);
                            let mut near = World::new(MM);
                            for it in after.iter() {
                                if it.on_layer(0) && it.bbox().intersects(&bb) {
                                    near.insert(it.clone());
                                }
                            }
                            diag_svg(
                                &dir,
                                &format!("board_{}_{}_{seed}", spec.pitch / (MM / 10), spec.vias),
                                &near,
                                &r,
                            );
                        }
                        let legs: Vec<f64> = p_tracks
                            .iter()
                            .map(|(_, a, b)| a.dist(*b) / MM as f64)
                            .collect();
                        let longest = legs.iter().copied().fold(0.0, f64::max);
                        eprintln!(
                            "pair tune diag seed {seed}: {} p tracks, length {:.2} mm, longest leg {longest:.2} mm, bumps {}, skew {:.3} -> {:.3} mm, {:?}; alone {:?}",
                            p_tracks.len(),
                            r0.lengths.0 / MM as f64,
                            r.bumps,
                            (r0.lengths.0 - r0.lengths.1).abs() / MM as f64,
                            (r.lengths.0 - r.lengths.1).abs() / MM as f64,
                            r.status,
                            alone_status
                        );
                    }
                    if std::env::var("TR_ROUTE_DUMP").is_ok() {
                        eprintln!(
                            "WALK {} {seed} {:?} {:.0}",
                            spec.pitch,
                            r.status,
                            (r.lengths.0 - r.lengths.1).abs()
                        );
                    }
                    st.tunes += 1;
                    st.walk_mismatch += match r.status {
                        tr_route::tune::TuneStatus::Short { missing } => missing,
                        _ => 0.0,
                    } + (r.lengths.0 - r.lengths.1).abs();
                    if r.status == tr_route::tune::TuneStatus::Reached {
                        st.tuned += 1;
                    }
                    // the same session with meanders that shove the neighbours (committed)
                    let target = ts.target;
                    ts.cancel();
                    ts.shove = Some(tr_route::shove::ShoveSettings::default());
                    ts.start(first.0, first.1).unwrap();
                    ts.target = target;
                    // every frame timed until the update is settled (idle frames)
                    let mut frames = 0;
                    // profiling aid (run 74): `TR_ROUTE_TAIL=<frames>` prints the phase totals
                    // of every shoving pair tune that took more frames to settle (feature prof)
                    let mut acc: Vec<(&'static str, f64, u32)> = Vec::new();
                    tr_route::prof::take();
                    let rs = loop {
                        let e0 = tr_route::tune::effort_now();
                        let k0 = tr_route::tune::effort_by_kind();
                        frames += 1;
                        let t0 = Instant::now();
                        let rs = ts.update(last.2).unwrap().clone();
                        let ms = t0.elapsed().as_secs_f64() * 1e3;
                        st.tune_times.push(ms);
                        let ph = tr_route::prof::take();
                        if slow_ms().is_some_and(|t| ms > t) {
                            eprintln!(
                                "slow pair tune frame: seed {seed} arcs {arc_meanders} {ms:.2} ms effort {} {ph:?}",
                                tr_route::tune::effort_now() - e0,
                            );
                        }
                        for (n, t, c) in ph {
                            match acc.iter_mut().find(|e| e.0 == n) {
                                Some(e) => {
                                    e.1 += t;
                                    e.2 += c;
                                }
                                None => acc.push((n, t, c)),
                            }
                        }
                        if std::env::var("TR_ROUTE_EFFORT_CSV").is_ok() {
                            let k1 = tr_route::tune::effort_by_kind();
                            let d: Vec<String> =
                                (0..k1.len()).map(|i| (k1[i] - k0[i]).to_string()).collect();
                            eprintln!(
                                "EFFCSV,pair{arc_meanders},{seed},{frames},{ms:.4},{}",
                                d.join(",")
                            );
                        }
                        if ts.is_settled() {
                            break rs;
                        }
                    };
                    st.max_tune_frames = st.max_tune_frames.max(frames);
                    if std::env::var("TR_ROUTE_TAIL")
                        .ok()
                        .and_then(|v| v.parse::<usize>().ok())
                        .is_some_and(|n| frames > n)
                    {
                        eprintln!("TAIL seed {seed} arcs {arc_meanders}: {frames} frames {acc:?}");
                    }
                    // run 73 (skew meanders replayed from the session cache across capped
                    // updates): the settled shoving tune is the unbudgeted one
                    if frames > 1 {
                        let mut tu = PairTuneSession::new(&after, &cp, pst, ms, target);
                        tu.skew_tolerance = ts.skew_tolerance;
                        tu.skew_trade = ts.skew_trade;
                        tu.shove = ts.shove;
                        tu.effort_budget = None;
                        tu.start(first.0, first.1).unwrap();
                        let u = tu.update(last.2).unwrap();
                        assert_eq!(
                            (&u.p, &u.n, &u.status, &u.added),
                            (&rs.p, &rs.n, &rs.status, &rs.added),
                            "seed {seed}: settled shoving pair tune != unbudgeted"
                        );
                        // run 80: the frames do not depend on the effort the thread counted
                        // before (the same capped session on a fresh thread settles alike)
                        let (tol, trade, shove) = (ts.skew_tolerance, ts.skew_trade, ts.shove);
                        let after = &after;
                        let fresh_frames = std::thread::scope(|sc| {
                            sc.spawn(move || {
                                let cp = ConstClearance(CL);
                                let mut tf = PairTuneSession::new(after, &cp, pst, ms, target);
                                tf.skew_tolerance = tol;
                                tf.skew_trade = trade;
                                tf.shove = shove;
                                tf.start(first.0, first.1).unwrap();
                                let mut n = 0;
                                loop {
                                    let _ = tf.update(last.2).unwrap();
                                    n += 1;
                                    if tf.is_settled() {
                                        break n;
                                    }
                                }
                            })
                            .join()
                            .unwrap()
                        });
                        assert_eq!(
                            fresh_frames, frames,
                            "seed {seed}: pair tune frames depend on the thread's earlier effort"
                        );
                    }
                    st.shove_results.push((
                        seed,
                        match rs.status {
                            tr_route::tune::TuneStatus::Short { missing } => missing,
                            _ => 0.0,
                        },
                        (rs.lengths.0 - rs.lengths.1).abs(),
                    ));
                    if rs.status == tr_route::tune::TuneStatus::Reached {
                        st.tuned_shove += 1;
                    }
                    let tol = ts.skew_tolerance;
                    {
                        let miss = |t: &tr_route::diffpair::PairTune| match t.status {
                            tr_route::tune::TuneStatus::Short { missing } => missing,
                            _ => 0.0,
                        };
                        let sk =
                            |t: &tr_route::diffpair::PairTune| (t.lengths.0 - t.lengths.1).abs();
                        let longer = miss(&rs) < miss(&r) - tol;
                        let straighter = sk(&rs) <= sk(&r).max(tol) + tol / 2.0;
                        // run 73: the run 59 skew-only rule takes an equalised pair that gives
                        // up no more length than the skew it removes – with shove it may find
                        // one where the walkaround does not (arc meanders seed 805, 1000-seed
                        // sweep: 0.47 mm short + 0.94 mm skew → 1.22 mm short, skew 0)
                        let traded =
                            sk(&rs) <= tol && miss(&rs) + sk(&rs) <= miss(&r) + sk(&r) + tol;
                        if !(longer || traded || (straighter && miss(&rs) <= miss(&r) + tol)) {
                            eprintln!("seed {seed}: shove worse than walkaround: {:?} skew {} vs {:?} skew {}", rs.status, sk(&rs), r.status, sk(&r));
                            st.shove_worse += 1;
                        }
                    }
                    if (r0.lengths.0 - r0.lengths.1).abs() > tol {
                        st.skewed += 1;
                        st.equalised += ((r.lengths.0 - r.lengths.1).abs() <= tol) as usize;
                        st.equalised_shove += ((rs.lengths.0 - rs.lengths.1).abs() <= tol) as usize;
                    }
                    if std::env::var("TR_ROUTE_DIAG").is_ok() {
                        eprintln!(
                            "pair tune diag seed {seed} with shove: {:?}, bumps {}, attempts {}, shoved {}, skew {:.3} mm",
                            rs.status, rs.bumps, rs.shove_attempts, rs.shoved_chains,
                            (rs.lengths.0 - rs.lengths.1).abs() / MM as f64
                        );
                    }
                    let short = |t: &tr_route::diffpair::PairTune| match t.status {
                        tr_route::tune::TuneStatus::Short { missing } => missing,
                        _ => 0.0,
                    };
                    if rs.shoved_chains > 0 {
                        st.shoved += 1;
                    } else {
                        // a lower-goal retry placed against fixed copper may fit without
                        // moving anything: then it must be closer than the walkaround
                        let same = tr_route::diffpair::PairTune {
                            shove_attempts: r.shove_attempts,
                            ..rs.clone()
                        } == r;
                        assert!(
                            same || short(&rs) < short(&r),
                            "seed {seed}: no shove, same or closer result"
                        );
                    }
                    assert_eq!(
                        &rs,
                        ts.update(last.2).unwrap(),
                        "seed {seed}: deterministic"
                    );
                    if let Some(t2) = ts.commit() {
                        assert_eq!(
                            violations(&apply(&after, &t2), &cp),
                            0,
                            "seed {seed}: dirty pair tune"
                        );
                    }
                }
            }
        }
    }
    st.times.sort_by(f64::total_cmp);
    // (run 57: sorted – the printed tune p95 before was an unsorted sample)
    st.tune_times.sort_by(f64::total_cmp);
    st.p95 = st
        .times
        .get(st.times.len() * 95 / 100)
        .copied()
        .unwrap_or(0.0);
    st
}

/// Drag sessions on the dense board (+ pads, vias): random segment / corner / via targets,
/// shove and walkaround, several cursor moves each. Every preview applied to the board is
/// clean, the same input gives the same result, every commit is clean, p95 within budget.
#[test]
fn timing_random_drag_sessions_are_clean_and_deterministic() {
    drag_sessions(
        "dense",
        &DenseBoardSpec {
            pads: 120,
            ..DenseBoardSpec::default()
        },
    );
    drag_sessions("arcs", &arc_board_spec());
}

/// Dense board with rounded corners (imported arcs) for the re-rounding fuzz.
fn arc_board_spec() -> DenseBoardSpec {
    DenseBoardSpec {
        fill_percent: 30,
        vias: 100,
        pads: 30,
        arcs: 200,
        seed: 5,
        ..DenseBoardSpec::default()
    }
}

/// The transaction exported to tr-model and applied to `board` gives a clean board
/// (rules from the board, arcs exact).
fn export_clean(board: &tr_model::Board, w: &World, tx: &Transaction) -> bool {
    use tr_route::model::{apply as apply_edit, import, to_model_edit, BoardRules};
    let edit = to_model_edit(tx, w, MM * 3 / 10);
    let mut bb = tr_model::BoardBuilder::from_board(board.clone());
    apply_edit(&edit, &mut bb);
    let after = bb.build();
    let wa = import(&after);
    let rules = BoardRules::new(&after);
    let clean = wa.iter().all(|it| wa.colliding(it, &rules).is_empty());
    clean
}

fn drag_sessions(label: &str, spec: &DenseBoardSpec) {
    use tr_route::drag::{DragSession, DragSettings, DragTarget};
    use tr_route::geom::PtExt;
    let board = tr_route::gen::dense_two_layer_board(spec);
    let w = tr_route::model::import(&board);
    let cp = ConstClearance(CL);
    let tracks: Vec<(u64, Pt, Pt)> = w
        .iter()
        .filter_map(|it| match it.shape {
            Shape::Track { a, b, .. } if !it.locked && a.dist(b) > MM as f64 => Some((it.id, a, b)),
            _ => None,
        })
        .collect();
    let vias: Vec<(u64, Pt)> = w
        .iter()
        .filter_map(|it| match it.shape {
            Shape::Via { p, .. } if !it.locked => Some((it.id, p)),
            _ => None,
        })
        .collect();
    let (mut n, mut commits, mut times, mut with_arcs) = (0, 0, Vec::new(), 0);
    for seed in fuzz_first()..fuzz_seeds(150) {
        let mut rng = Rng::new(5000 + seed);
        let settings = DragSettings {
            mode: if seed % 3 == 0 {
                RouteMode::Walkaround
            } else {
                RouteMode::Shove
            },
            ..DragSettings::default()
        };
        let (target, base) = match seed % 3 {
            0 | 1 if seed % 2 == 0 || vias.is_empty() => {
                let (id, a, b) = tracks[rng.range(0, tracks.len() as i64) as usize];
                (
                    DragTarget::Segment(id),
                    Pt::new((a.x + b.x) / 2, (a.y + b.y) / 2),
                )
            }
            1 => {
                let (id, a, _) = tracks[rng.range(0, tracks.len() as i64) as usize];
                (DragTarget::Corner { id, grab: a }, a)
            }
            _ => {
                let (id, p) = vias[rng.range(0, vias.len() as i64) as usize];
                (DragTarget::Via(id), p)
            }
        };
        let mut ds = DragSession::new(&w, &cp, settings);
        if ds.start(target).is_err() {
            continue;
        }
        n += 1;
        let mut last = None;
        for _ in 0..4 {
            let c = Pt::new(
                base.x + rng.range(-2 * MM, 2 * MM),
                base.y + rng.range(-2 * MM, 2 * MM),
            );
            let t0 = Instant::now();
            let Ok(r) = ds.update(c).cloned() else {
                break;
            };
            times.push(t0.elapsed().as_secs_f64() * 1e3);
            let again = ds.update(c).unwrap().clone();
            assert_eq!(r, again, "seed {seed}: nondeterministic");
            let mut after = w.clone();
            for id in &r.removed {
                assert!(after.remove(*id).is_some(), "seed {seed}: unknown id {id}");
            }
            for it in &r.added {
                after.insert(it.clone());
            }
            assert_eq!(
                violations(&after, &cp),
                0,
                "seed {seed}: dirty drag preview {target:?} → {c:?}"
            );
            last = Some(after);
        }
        if let Some(tx) = ds.commit() {
            commits += 1;
            assert_eq!(
                violations(&apply(&w, &tx), &cp),
                0,
                "{label} seed {seed}: dirty commit"
            );
            assert!(last.is_some());
            if !tx.arcs.is_empty() {
                with_arcs += 1;
                assert!(
                    export_clean(&board, &w, &tx),
                    "{label} seed {seed}: exported drag with arcs not clean"
                );
            }
        }
    }
    times.sort_by(f64::total_cmp);
    let p95 = times[times.len() * 95 / 100];
    eprintln!(
        "{label}: drag sessions {n}, commits {commits} ({with_arcs} with re-rounded arcs), \
         updates {} p95 {p95:.2} ms max {:.2} ms",
        times.len(),
        times.last().unwrap()
    );
    assert!(n >= 50 || fuzz_first() > 0);
    if !cfg!(debug_assertions) {
        assert!(p95 < perf::slacked(16.0), "p95 {p95:.2} ms");
    }
}

/// Router sessions on a dense board with rounded corners (imported arcs): shoved arcs are
/// re-rounded in preview and commit (preview == commit is checked inside `session`), every
/// commit is clean and deterministic, every arc's tangent points are on committed chords,
/// and the commit exports to a clean tr-model board.
#[test]
fn timing_random_sessions_on_a_board_with_arcs() {
    use tr_route::model::{apply as apply_edit, arc_tolerance, import, to_model_edit, BoardRules};
    let spec = arc_board_spec();
    let board = tr_route::gen::dense_two_layer_board(&spec);
    let w = import(&board);
    let cp = ConstClearance(CL);
    assert_eq!(violations(&w, &cp), 0);
    let chord_w = MM / 5 + 2 * arc_tolerance();
    let mut times = Vec::new();
    let (mut sessions, mut commits, mut rerounded, mut arcs_moved) = (0, 0, 0, 0);
    let mut straight = 0;
    // + regression seeds (4535: a shove's sub-micron jog kept a corner sharp, run 90)
    let regress: &[u64] = if fuzz_first() == 0 { &[4535] } else { &[] };
    for seed in (fuzz_first()..fuzz_seeds(200)).chain(regress.iter().copied()) {
        let mode = if seed % 4 == 0 {
            RouteMode::Walkaround
        } else {
            RouteMode::Shove
        };
        let Some(o) = session(&w, &cp, 50_000 + seed, mode) else {
            continue;
        };
        sessions += 1;
        times.extend(o.times.iter().copied());
        let again = session(&w, &cp, 50_000 + seed, mode).unwrap();
        assert_eq!(o.tx, again.tx, "seed {seed}: nondeterministic");
        let Some(tx) = &o.tx else { continue };
        commits += 1;
        assert_eq!(
            violations(&apply(&w, tx), &cp),
            0,
            "seed {seed}: dirty commit"
        );
        let n = tx.arcs.iter().filter(|a| a.width == chord_w).count();
        rerounded += n;
        let edit = to_model_edit(tx, &w, MM * 3 / 10);
        let moved = edit
            .removed
            .iter()
            .filter(|id| {
                board
                    .arcs()
                    .iter()
                    .any(|a| tr_model::ObjectId::from(a.id) == **id)
            })
            .count();
        arcs_moved += moved;
        if moved > 0 && n == 0 {
            // no arc left: only when the tidied shove cut every moved arc to one straight
            // chord between its fixed ends (no interior corner to round)
            let chords = tx
                .added
                .iter()
                .filter(|it| matches!(it.shape, Shape::Track { width, .. } if width == chord_w))
                .count();
            assert!(
                chords <= moved,
                "seed {seed}: shoved arcs not re-rounded ({chords} chords)"
            );
            straight += moved;
        }
        for a in &tx.arcs {
            let on = |p: Pt| {
                tx.added
                    .iter()
                    .any(|it| matches!(it.shape, Shape::Track { a, b, .. } if a == p || b == p))
            };
            assert!(
                on(a.arc.start) && on(a.arc.end),
                "seed {seed}: loose arc {a:?}"
            );
        }
        if moved > 0 {
            let mut bb = tr_model::BoardBuilder::from_board(board.clone());
            apply_edit(&edit, &mut bb);
            let after = bb.build();
            let wa = import(&after);
            let rules = BoardRules::new(&after);
            let v: usize = wa.iter().map(|it| wa.colliding(it, &rules).len()).sum();
            assert_eq!(v, 0, "seed {seed}: exported board not clean");
        }
    }
    times.sort_by(f64::total_cmp);
    let p95 = times[times.len() * 95 / 100];
    eprintln!(
        "arc board: {} arcs; sessions {sessions}, commits {commits}, arcs shoved {arcs_moved}, \
         re-rounded arcs {rerounded}, cut straight {straight}; updates {} p95 {p95:.2} ms max {:.2} ms",
        board.arcs().len(),
        times.len(),
        times.last().unwrap()
    );
    assert!(
        board.arcs().len() >= 30,
        "generator placed {} arcs",
        board.arcs().len()
    );
    assert!(
        fuzz_first() > 0 || arcs_moved >= 10,
        "too few shoved arcs: {arcs_moved}"
    );
    if !cfg!(debug_assertions) {
        assert!(p95 < perf::slacked(16.0), "p95 {p95:.2} ms over budget");
    }
}

/// Diagnostic SVG of a pair tune with only the pair on the board (`TR_ROUTE_DIAG_SVG=<dir>`).
fn diag_svg(dir: &str, seed: &str, w: &World, r: &tr_route::diffpair::PairTune) {
    use std::fmt::Write;
    let mut pts: Vec<Pt> = r.p.iter().chain(r.n.iter()).copied().collect();
    for it in w.iter() {
        if let Shape::Track { a, b, .. } = it.shape {
            pts.push(a);
            pts.push(b);
        }
    }
    let (x0, y0) = (
        pts.iter().map(|p| p.x).min().unwrap() - 2 * MM,
        pts.iter().map(|p| p.y).min().unwrap() - 2 * MM,
    );
    let (x1, y1) = (
        pts.iter().map(|p| p.x).max().unwrap() + 2 * MM,
        pts.iter().map(|p| p.y).max().unwrap() + 2 * MM,
    );
    let f = |v: i64| v as f64 / MM as f64;
    let mut s = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='{} {} {} {}' width='800'>\n",
        f(x0),
        f(y0),
        f(x1 - x0),
        f(y1 - y0)
    );
    for it in w.iter() {
        match it.shape {
            Shape::Track { a, b, width, .. } => {
                let _ = writeln!(
                    s,
                    "<line x1='{}' y1='{}' x2='{}' y2='{}' stroke='#bbb' stroke-width='{}' stroke-linecap='round'/>",
                    f(a.x), f(a.y), f(b.x), f(b.y), f(width)
                );
            }
            _ => {
                let bb = it.bbox();
                let _ =
                    writeln!(
                    s,
                    "<rect x='{}' y='{}' width='{}' height='{}' fill='#e88' fill-opacity='0.5'/>",
                    f(bb.min.x), f(bb.min.y), f(bb.max.x - bb.min.x), f(bb.max.y - bb.min.y)
                );
            }
        }
    }
    for (path, col) in [(&r.p, "#c00"), (&r.n, "#00c")] {
        let d: Vec<String> = path
            .iter()
            .map(|p| format!("{},{}", f(p.x), f(p.y)))
            .collect();
        let _ = writeln!(
            s,
            "<polyline points='{}' fill='none' stroke='{col}' stroke-width='0.03'/>",
            d.join(" ")
        );
    }
    s.push_str("</svg>\n");
    let _ = std::fs::write(format!("{dir}/pair_tune_{seed}.svg"), s);
}
