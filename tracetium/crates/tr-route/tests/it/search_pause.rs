//! Run 83: a router update's grid search pauses at `SearchSettings::frame_expansions` and the
//! following updates at the same cursor resume it; the settled preview and the commit equal the
//! uninterrupted search's. (Frame times with the default budget: the hostile router test in
//! tests/robust.rs.)

use crate::common;
use crate::perf;

use tr_route::gen::{dense_two_layer, DenseBoardSpec, Rng, MM};
use tr_route::geom::Pt;
use tr_route::item::{ConstClearance, NetId};
use tr_route::router::{RouteMode, RouteSettings, Router};
use tr_route::search::SearchSettings;

/// A small frame budget, so that many searches pause (several times).
const FRAME: usize = 3_000;

#[test]
fn timing_paused_searches_settle_on_the_uninterrupted_result() {
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(MM / 8);
    let settings = |frame: usize, mode: RouteMode| RouteSettings {
        mode,
        width: MM / 5,
        via_layers: (0, 1),
        search: Some(SearchSettings {
            frame_expansions: frame,
            ..SearchSettings::default()
        }),
        ..RouteSettings::default()
    };
    let mut rng = Rng::new(83_000);
    let (mut sessions, mut paused, mut max_frames) = (0, 0, 0);
    let (mut worst_ms, mut worst_free_ms): (f64, f64) = (0.0, 0.0);
    for k in 0..400 {
        let mode = if k % 2 == 0 {
            RouteMode::Walkaround
        } else {
            RouteMode::Shove
        };
        let p0 = Pt::new(rng.range(0, 40 * MM), rng.range(0, 40 * MM));
        let c = Pt::new(rng.range(0, 40 * MM), rng.range(0, 40 * MM));
        let net = NetId(40_000 + k);
        let layer = (k % 2) as u8;
        let mut free = Router::new(&w, &cp, settings(usize::MAX, mode));
        if free.start(p0, layer, net).is_err() {
            continue;
        }
        sessions += 1;
        let (want, ms) = common::gate_timed(|| free.update(c).unwrap());
        worst_free_ms = worst_free_ms.max(ms);
        assert!(free.is_settled());
        // a paused update shows a clean partial preview; idle updates settle
        let mut r = Router::new(&w, &cp, settings(FRAME, mode));
        r.start(p0, layer, net).unwrap();
        let mut frames = 0;
        let got = loop {
            frames += 1;
            let (pv, ms) = common::gate_timed(|| r.update(c).unwrap());
            worst_ms = worst_ms.max(ms);
            if r.is_settled() {
                break pv;
            }
            assert!(
                !pv.reached || frames > 1,
                "k {k}: a paused first frame does not reach"
            );
            assert!(frames < 80, "k {k}: never settles");
        };
        assert_eq!(got, want, "k {k}: settled preview == uninterrupted");
        if frames > 1 {
            paused += 1;
        }
        max_frames = max_frames.max(frames);
        // commit after a single (possibly paused) update settles first
        let mut r = Router::new(&w, &cp, settings(FRAME, mode));
        r.start(p0, layer, net).unwrap();
        r.update(c).unwrap();
        assert_eq!(r.commit().unwrap(), free.commit().unwrap(), "k {k}: commit");
        // a new cursor drops the paused search: the update is a fresh one
        let mut r = Router::new(&w, &cp, settings(FRAME, mode));
        r.start(p0, layer, net).unwrap();
        r.update(c).unwrap();
        let other = Pt::new(c.x + MM / 3, c.y);
        let a = r.update(other).unwrap();
        let mut f = Router::new(&w, &cp, settings(FRAME, mode));
        f.start(p0, layer, net).unwrap();
        assert_eq!(
            a,
            f.update(other).unwrap(),
            "k {k}: fresh search for a new cursor"
        );
        assert_eq!(r.is_settled(), f.is_settled());
    }
    eprintln!(
        "{sessions} sessions, {paused} paused, at most {max_frames} frames; frame max \
         {worst_ms:.2} ms, uninterrupted update max {worst_free_ms:.2} ms (thread CPU)"
    );
    assert!(sessions >= 200, "{sessions} sessions");
    assert!(paused >= 20, "{paused} searches paused");
    assert!(
        max_frames >= 4,
        "a search paused several times ({max_frames} frames)"
    );
    if !cfg!(debug_assertions) {
        // the small budget: every frame is far below one uninterrupted search
        assert!(worst_ms < perf::slacked(16.0), "frame {worst_ms:.2} ms");
    }
}

/// The editor's flow (tr-ui builds a router per frame): `Router::new(..).with_search_cache(..)`,
/// `start`, `update`, `take_search_cache` every frame – a paused search still resumes through
/// the carried cache and settles on the uninterrupted result; `is_settled` is false exactly
/// while it is paused.
#[test]
fn paused_searches_resume_through_a_carried_cache() {
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(MM / 8);
    let settings = |frame: usize| RouteSettings {
        mode: RouteMode::Walkaround,
        width: MM / 5,
        via_layers: (0, 1),
        search: Some(SearchSettings {
            frame_expansions: frame,
            ..SearchSettings::default()
        }),
        ..RouteSettings::default()
    };
    let mut rng = Rng::new(83_100);
    let (mut paused, mut sessions) = (0, 0);
    for k in 0..300 {
        let p0 = Pt::new(rng.range(0, 40 * MM), rng.range(0, 40 * MM));
        let c = Pt::new(rng.range(0, 40 * MM), rng.range(0, 40 * MM));
        let net = NetId(41_000 + k);
        let mut free = Router::new(&w, &cp, settings(usize::MAX));
        if free.start(p0, 0, net).is_err() {
            continue;
        }
        sessions += 1;
        let want = free.update(c).unwrap();
        let mut cache = tr_route::search::SearchCache::default();
        let mut frames = 0;
        let got = loop {
            frames += 1;
            let mut r = Router::new(&w, &cp, settings(FRAME)).with_search_cache(cache, 7);
            r.start(p0, 0, net).unwrap();
            assert!(r.is_settled(), "k {k}: settled before the frame's update");
            let pv = r.update(c).unwrap();
            let done = r.is_settled();
            cache = r.take_search_cache();
            if done {
                break pv;
            }
            assert!(frames < 80, "k {k}: never settles");
        };
        assert_eq!(got, want, "k {k}: frame {frames}");
        paused += (frames > 1) as usize;
    }
    eprintln!("{sessions} sessions, {paused} resumed through the carried cache");
    assert!(paused >= 15, "{paused}");
}

/// The pair router: an update's centreline searches share one frame budget; paused updates
/// settle on the uninterrupted route, `commit` settles first. (Several searches per update –
/// gateways, fallbacks – may pause; each resumes by its own input.)
/// Pair centreline searches are mostly short: a tiny budget makes them pause.
const PAIR_FRAME: usize = 200;

#[test]
fn paused_pair_searches_settle_on_the_uninterrupted_route() {
    use tr_route::diffpair::{PairMode, PairRouter, PairStyle};
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(MM / 8);
    let mut rng = Rng::new(83_200);
    let (mut sessions, mut paused, mut max_frames) = (0, 0, 0);
    for k in 0..160u64 {
        let style = PairStyle {
            net_p: NetId(50_000 + 2 * k),
            net_n: NetId(50_001 + 2 * k),
            width: MM * 3 / 20,
            gap: MM / 5,
            layer: 0,
            max_uncoupled: 2 * MM,
        };
        let p0 = Pt::new(rng.range(3 * MM, 37 * MM), rng.range(3 * MM, 37 * MM));
        let c = Pt::new(rng.range(0, 40 * MM), rng.range(0, 40 * MM));
        let h = style.pitch() / 2;
        let make = |frame: usize| {
            let mut pr = PairRouter::new(&w, &cp, style);
            pr.mode = if k % 2 == 0 {
                PairMode::Shove
            } else {
                PairMode::Walkaround
            };
            pr.search = SearchSettings {
                frame_expansions: frame,
                ..SearchSettings::default()
            };
            pr.start(Pt::new(p0.x, p0.y + h), Pt::new(p0.x, p0.y - h));
            pr
        };
        let mut free = make(usize::MAX);
        let Some(want) = free.update(c).cloned() else {
            continue;
        };
        assert!(free.is_settled());
        sessions += 1;
        let mut pr = make(PAIR_FRAME);
        let mut frames = 0;
        let got = loop {
            frames += 1;
            let r = pr.update(c).cloned();
            if pr.is_settled() {
                break r;
            }
            assert!(frames <= 40, "k {k}: never settles");
        };
        assert_eq!(got.as_ref(), Some(&want), "k {k}: settled == uninterrupted");
        assert_eq!(pr.preview(), free.preview(), "k {k}: preview");
        paused += (frames > 1) as usize;
        max_frames = max_frames.max(frames);
        let mut pr = make(PAIR_FRAME);
        pr.update(c);
        assert_eq!(pr.commit(), free.commit(), "k {k}: commit");
    }
    eprintln!("pair: {sessions} sessions, {paused} paused, at most {max_frames} frames");
    assert!(sessions >= 100, "{sessions}");
    assert!(paused >= 10, "{paused} paused");
}

/// The guaranteed end: at a resting cursor, from `MAX_REFINES` paused updates in a row an
/// update searches without a budget (a 1-expansion budget settles in `MAX_REFINES + 1` frames);
/// a cursor that keeps moving never gets such an unbudgeted (slow) frame.
#[test]
fn refine_limit_counts_only_a_resting_cursor() {
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(MM / 8);
    let settings = RouteSettings {
        mode: RouteMode::Walkaround,
        width: MM / 5,
        via_layers: (0, 1),
        search: Some(SearchSettings {
            frame_expansions: 1,
            ..SearchSettings::default()
        }),
        ..RouteSettings::default()
    };
    // a start and two cursors whose searches pause at once
    let mut rng = Rng::new(83_300);
    let mut found = None;
    for k in 0..400 {
        let p0 = Pt::new(rng.range(0, 40 * MM), rng.range(0, 40 * MM));
        let a = Pt::new(rng.range(0, 40 * MM), rng.range(0, 40 * MM));
        let b = Pt::new(rng.range(0, 40 * MM), rng.range(0, 40 * MM));
        let mut r = Router::new(&w, &cp, settings.clone());
        if r.start(p0, 0, NetId(42_000 + k)).is_err() {
            continue;
        }
        r.update(a).unwrap();
        let pa = !r.is_settled();
        r.update(b).unwrap();
        if pa && !r.is_settled() {
            found = Some((p0, a, b, NetId(42_000 + k)));
            break;
        }
    }
    let (p0, a, b, net) = found.expect("two pausing cursors");
    let max = tr_route::search::MAX_REFINES as usize;
    let mut r = Router::new(&w, &cp, settings.clone());
    r.start(p0, 0, net).unwrap();
    for k in 0..3 * max {
        r.update(if k % 2 == 0 { a } else { b }).unwrap();
        assert!(
            !r.is_settled(),
            "update {k}: a moving cursor is never searched unbudgeted"
        );
    }
    let mut r = Router::new(&w, &cp, settings);
    r.start(p0, 0, net).unwrap();
    let mut frames = 0;
    while {
        frames += 1;
        r.update(a).unwrap();
        !r.is_settled()
    } {}
    assert_eq!(
        frames,
        max + 1,
        "resting cursor: settled after the refine limit"
    );
}
