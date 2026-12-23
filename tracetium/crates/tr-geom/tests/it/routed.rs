//! The routed synthetic board (`routed::generate_routed`): correct by
//! construction, so tr-geom must find no clearance violations and no shorts
//! on it – before and after pouring its GND planes – and the opens must be
//! exactly the unrouted connections' nets. Also gives realistic check / pour
//! numbers (`--nocapture`).

use crate::perf;

use std::time::Instant;
use tr_geom::check::{check_all, CheckOpts, FindingKind};
use tr_geom::drc::check_board;
use tr_geom::model::{from_model, ModelClearance, PourCache};
use tr_geom::routed::{generate_routed, RoutedSpec};
use tr_geom::shape::*;

#[test]
fn small_routed_board_is_clean() {
    let spec = RoutedSpec {
        size: 50 * MM,
        pads: 200,
        seed: 7,
        ..RoutedSpec::budget()
    };
    let (s, st) = generate_routed(&spec);
    let (s2, st2) = generate_routed(&spec);
    assert_eq!(s.board, s2.board, "deterministic");
    assert_eq!(st, st2);
    assert!(
        st.pads == 200 && st.routed > st.connections * 8 / 10,
        "{st:?}"
    );
    let g = from_model(&s.board);
    let rule = ModelClearance::new(&s.board);
    let v = check_board(&g, &rule);
    assert!(
        v.is_empty(),
        "{} violations, first {:?}",
        v.len(),
        &v[..v.len().min(3)]
    );
}

#[test]
fn budget_routed_board_checks_and_pours() {
    let t0 = Instant::now();
    let (s, st) = generate_routed(&RoutedSpec::budget());
    let gen = t0.elapsed();
    println!(
        "ROUTED stats: {st:?} (generated in {:.0} ms)",
        gen.as_secs_f64() * 1e3
    );
    assert_eq!(st.pads, 2000);
    assert!(st.routed > st.connections * 3 / 4, "{st:?}");
    let mut b = tr_model::BoardBuilder::from_board(s.board);
    let _ = b.take_changes();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let t = Instant::now();
    let v = check_board(&g, &rule);
    let t_cl = t.elapsed();
    assert!(
        v.is_empty(),
        "{} violations before pour, first {:?}",
        v.len(),
        &v[..v.len().min(3)]
    );
    let mut cache = PourCache::new(5 * MM);
    let t = Instant::now();
    cache.pour_all(&mut g, &mut b, &rule);
    let t_pour = t.elapsed();
    let board = b.board();
    let t = Instant::now();
    let f = check_all(&g, board, Some(&cache), &CheckOpts::default());
    let t_all = t.elapsed();
    let count = |k: FindingKind| f.iter().filter(|x| x.kind == k).count();
    println!(
        "ROUTED BUDGET: clearance {:.1} ms (no pours), pour 3 GND planes {:.1} ms, check_all {:.1} ms: clearance {} short {} open {} thermal {} h2h {} ring {} edge {}",
        t_cl.as_secs_f64() * 1e3,
        t_pour.as_secs_f64() * 1e3,
        t_all.as_secs_f64() * 1e3,
        count(FindingKind::Clearance),
        count(FindingKind::Short),
        count(FindingKind::Open),
        count(FindingKind::StarvedThermal),
        count(FindingKind::HoleToHole),
        count(FindingKind::AnnularRing),
        count(FindingKind::BoardEdge),
    );
    assert_eq!(
        count(FindingKind::Clearance),
        0,
        "{:?}",
        f.iter().find(|x| x.kind == FindingKind::Clearance)
    );
    assert_eq!(count(FindingKind::Short), 0);
    // the open nets are exactly the nets with a failed connection (each
    // leaves its pad isolated), plus GND if a GND pad found no fan-out
    let gnd_open = f
        .iter()
        .any(|x| x.kind == FindingKind::Open && x.nets == vec![s.gnd]);
    assert_eq!(
        count(FindingKind::Open),
        st.failed_nets + gnd_open as usize,
        "{st:?}"
    );
}

/// Edit loop on the routed board with its three GND pours: move random tracks
/// by one grid cell, re-pour incrementally (`PourCache::apply`) and keep an
/// online DRC; per-edit budget < 50 ms, online DRC == full check at the end.
#[test]
fn timing_budget_routed_edit_loop() {
    use tr_geom::drc::OnlineDrc;
    use tr_geom::model::gid;
    let (s, _) = generate_routed(&RoutedSpec::budget());
    let mut b = tr_model::BoardBuilder::from_board(s.board);
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(5 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    let _ = b.take_changes();
    let mut drc = OnlineDrc::full(&g, &rule);
    assert_eq!(drc.violations().count(), 0);
    let tracks: Vec<_> = b.board().tracks().iter().map(|t| t.id).collect();
    let mut r = tr_geom::synth::Rng::new(11);
    let (mut t_apply, mut t_drc) = (Vec::new(), Vec::new());
    for _ in 0..40 {
        let id = tracks[r.range(0, tracks.len() as i64 - 1) as usize];
        let t = b.track_mut(id).unwrap();
        let horizontal = t.start.y == t.end.y;
        let d = if r.chance(0.5) {
            tr_geom::routed::G
        } else {
            -tr_geom::routed::G
        };
        let dv = if horizontal {
            tr_model::Point::new(0, d)
        } else {
            tr_model::Point::new(d, 0)
        };
        t.start = t.start + dv;
        t.end = t.end + dv;
        let t0 = Instant::now();
        let applied = cache.apply(&mut g, &mut b, &rule);
        t_apply.push(t0.elapsed());
        let t1 = Instant::now();
        drc.update(&g, &rule, &applied.synced);
        for (p, regions) in cache.dirty() {
            drc.update_region(&g, &rule, gid(*p), regions);
        }
        t_drc.push(t1.elapsed());
    }
    let fresh = check_board(&g, &rule);
    let mut want: Vec<_> = fresh
        .iter()
        .map(|v| (v.a, v.b, v.layer, v.required))
        .collect();
    let mut got: Vec<_> = drc
        .violations()
        .map(|v| (v.a, v.b, v.layer, v.required))
        .collect();
    want.sort_unstable();
    got.sort_unstable();
    assert_eq!(got, want);
    assert!(
        !fresh.is_empty(),
        "one-cell moves next to other nets must violate somewhere"
    );
    t_apply.sort();
    t_drc.sort();
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
    println!(
        "ROUTED BUDGET edit loop: apply (sync + re-pour) median {:.2} ms worst {:.2} ms; online DRC median {:.3} ms worst {:.3} ms; {} violations after 40 moves",
        ms(t_apply[20]),
        ms(t_apply[39]),
        ms(t_drc[20]),
        ms(t_drc[39]),
        fresh.len()
    );
    assert!(
        t_apply[20] < perf::budget(std::time::Duration::from_millis(50)),
        "median re-pour {:?}",
        t_apply[20]
    );
}

/// Online connectivity on the routed board: random one-cell moves (shorts),
/// removals (opens) and re-adds through `PourCache::apply`; after every step
/// `OnlineConn` equals a fresh `Connectivity::build_with_shorts`.
#[test]
fn timing_online_connectivity_equals_fresh_build() {
    use tr_geom::conn::{Connectivity, OnlineConn};
    use tr_geom::model::gid;
    let spec = RoutedSpec {
        size: 60 * MM,
        pads: 500,
        seed: 21,
        ..RoutedSpec::budget()
    };
    let (s, _) = generate_routed(&spec);
    let mut b = tr_model::BoardBuilder::from_board(s.board);
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(5 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    let _ = b.take_changes();
    let mut oc = OnlineConn::full(&g);
    let mut oc_full = oc.clone();
    let (c0, p0) = Connectivity::build_with_shorts(&g);
    assert_eq!(oc.opens(), c0.opens());
    assert_eq!(oc.short_pairs(), p0);
    assert!(p0.is_empty());
    let mut r = tr_geom::synth::Rng::new(5);
    let (mut times, mut times_full) = (Vec::new(), Vec::new());
    let (mut max_shorts, mut max_opens) = (0, 0);
    for step in 0..60 {
        let tracks: Vec<_> = b.board().tracks().iter().map(|t| t.id).collect();
        let id = tracks[r.range(0, tracks.len() as i64 - 1) as usize];
        match step % 3 {
            0 | 1 => {
                let t = b.track_mut(id).unwrap();
                let d = if r.chance(0.5) {
                    tr_geom::routed::G
                } else {
                    -tr_geom::routed::G
                };
                let dv = if t.start.y == t.end.y {
                    tr_model::Point::new(0, d)
                } else {
                    tr_model::Point::new(d, 0)
                };
                t.start = t.start + dv;
                t.end = t.end + dv;
            }
            _ => {
                b.remove(id);
            }
        }
        let applied = cache.apply(&mut g, &mut b, &rule);
        // region path: pours re-tested only in their dirty tiles
        let regions: Vec<_> = cache
            .dirty()
            .iter()
            .map(|(p, r)| (gid(*p), r.clone()))
            .collect();
        let t = Instant::now();
        oc.update_with_regions(&g, &applied.synced, &regions);
        times.push(t.elapsed());
        // full path: re-poured pours as changed objects
        let mut ch = applied.synced.clone();
        ch.extend(applied.repoured.iter().map(|p| gid(*p)));
        let t = Instant::now();
        oc_full.update(&g, &ch);
        times_full.push(t.elapsed());
        let (c, p) = Connectivity::build_with_shorts(&g);
        assert_eq!(oc.opens(), c.opens(), "step {step}");
        assert_eq!(oc.short_pairs(), p, "step {step}");
        assert_eq!(oc_full.opens(), c.opens(), "step {step} (full path)");
        assert_eq!(oc_full.short_pairs(), p, "step {step} (full path)");
        max_shorts = max_shorts.max(p.len());
        max_opens = max_opens.max(c.opens().len());
    }
    assert!(
        max_shorts > 0 && max_opens > 0,
        "the edits must create shorts and opens ({max_shorts}, {max_opens})"
    );
    times.sort();
    times_full.sort();
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
    println!(
        "ROUTED online connectivity per edit: regions median {:.3} ms worst {:.3} ms; full-pour path median {:.3} ms worst {:.3} ms (max {max_shorts} short pairs, {max_opens} open nets)",
        ms(times[30]),
        ms(times[59]),
        ms(times_full[30]),
        ms(times_full[59])
    );
    assert!(
        times[30] < perf::budget(std::time::Duration::from_millis(5)),
        "online connectivity median {:?}",
        times[30]
    );
}

/// The dense routed board (runs split into ≤ 0.4 mm tracks, > 10 000 track
/// segments – the lane goal's board): still clean, and the budgets hold on
/// it – full clearance check < 300 ms, GND pours < 500 ms, per-edit apply +
/// live check < 50 ms (median).
#[test]
fn timing_dense_routed_board_budgets() {
    use tr_geom::check::OnlineCheck;
    let t0 = Instant::now();
    let (s, st) = generate_routed(&RoutedSpec::dense());
    let gen = t0.elapsed();
    let (_, st0) = generate_routed(&RoutedSpec::budget());
    assert_eq!(
        (st.routed, st.vias, st.failed_nets),
        (st0.routed, st0.vias, st0.failed_nets),
        "same routing as the budget board"
    );
    assert!(st.tracks >= 10_000, "{st:?}");
    let mut b = tr_model::BoardBuilder::from_board(s.board);
    let _ = b.take_changes();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let t = Instant::now();
    let v = check_board(&g, &rule);
    let t_cl = t.elapsed();
    assert!(v.is_empty(), "{} violations", v.len());
    let mut cache = PourCache::new(5 * MM);
    let t = Instant::now();
    cache.pour_all(&mut g, &mut b, &rule);
    let t_pour = t.elapsed();
    let _ = b.take_changes();
    let t = Instant::now();
    let f = check_all(&g, b.board(), Some(&cache), &CheckOpts::default());
    let t_all = t.elapsed();
    assert_eq!(
        f.iter()
            .filter(|x| matches!(x.kind, FindingKind::Clearance | FindingKind::Short))
            .count(),
        0
    );
    let gnd_open = f
        .iter()
        .any(|x| x.kind == FindingKind::Open && x.nets == vec![s.gnd]);
    assert_eq!(
        f.iter().filter(|x| x.kind == FindingKind::Open).count(),
        st.failed_nets + gnd_open as usize
    );
    let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &CheckOpts::default());
    let tracks: Vec<_> = b.board().tracks().iter().map(|t| t.id).collect();
    let mut r = tr_geom::synth::Rng::new(12);
    let mut times = Vec::new();
    for _ in 0..40 {
        let id = tracks[r.range(0, tracks.len() as i64 - 1) as usize];
        let t = b.track_mut(id).unwrap();
        let d = if r.chance(0.5) {
            tr_geom::routed::G
        } else {
            -tr_geom::routed::G
        };
        let dv = if t.start.y == t.end.y {
            tr_model::Point::new(0, d)
        } else {
            tr_model::Point::new(d, 0)
        };
        t.start = t.start + dv;
        t.end = t.end + dv;
        let t = Instant::now();
        let applied = cache.apply(&mut g, &mut b, &rule);
        oc.update(&g, b.board(), &rule, Some(&cache), &applied);
        times.push(t.elapsed());
    }
    times.sort();
    let fresh = check_all(&g, b.board(), Some(&cache), &CheckOpts::default());
    assert_eq!(oc.len(), fresh.len());
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
    println!(
        "ROUTED DENSE: {} tracks, {} vias, {} pads (generated {:.0} ms); clearance {:.1} ms, pour 3 GND planes {:.1} ms, check_all {:.1} ms; edit apply + live check median {:.2} ms worst {:.2} ms ({} findings after 40 moves)",
        st.tracks,
        st.vias,
        st.pads,
        ms(gen),
        ms(t_cl),
        ms(t_pour),
        ms(t_all),
        ms(times[20]),
        ms(times[39]),
        fresh.len()
    );
    assert!(t_cl < perf::budget(std::time::Duration::from_millis(300)));
    assert!(
        t_pour < perf::budget(std::time::Duration::from_millis(500 * 3)),
        "3 pours, 500 ms each"
    );
    assert!(times[20] < perf::budget(std::time::Duration::from_millis(50)));
}
