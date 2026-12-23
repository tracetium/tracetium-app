//! `check::OnlineCheck`: the live DRC report kept per edit equals a fresh
//! `check_all` after every edit on the routed synthetic board (track moves,
//! removals, re-nets, via moves – shorts, opens, clearance, thermals), and its
//! per-edit cost on the budget-size routed board (`--nocapture`).

use crate::perf;

use std::time::{Duration, Instant};
use tr_geom::check::{check_all, CheckOpts, Finding, OnlineCheck};
use tr_geom::model::{from_model, ModelClearance, PourCache};
use tr_geom::routed::{generate_routed, RoutedSpec, G};
use tr_geom::shape::*;
use tr_model::{BoardBuilder, Point};

/// One random edit through the builder's journal; returns what it was.
fn edit(b: &mut BoardBuilder, r: &mut tr_geom::synth::Rng, step: usize) -> &'static str {
    let tracks: Vec<_> = b.board().tracks().iter().map(|t| t.id).collect();
    let id = tracks[r.range(0, tracks.len() as i64 - 1) as usize];
    let d = if r.chance(0.5) { G } else { -G };
    match step % 5 {
        0 | 1 => {
            let t = b.track_mut(id).unwrap();
            let dv = if t.start.y == t.end.y {
                Point::new(0, d)
            } else {
                Point::new(d, 0)
            };
            t.start = t.start + dv;
            t.end = t.end + dv;
            "move track"
        }
        2 => {
            b.remove(id);
            "remove track"
        }
        3 => {
            let vias: Vec<_> = b.board().vias().iter().map(|v| v.id).collect();
            if vias.is_empty() {
                return "none";
            }
            let v = b
                .via_mut(vias[r.range(0, vias.len() as i64 - 1) as usize])
                .unwrap();
            v.position = v.position
                + if r.chance(0.5) {
                    Point::new(d, 0)
                } else {
                    Point::new(0, d)
                };
            "move via"
        }
        _ => {
            let nets: Vec<_> = b.board().nets().iter().map(|n| n.id).collect();
            let n = nets[r.range(0, nets.len() as i64 - 1) as usize];
            b.track_mut(id).unwrap().net = Some(n);
            "re-net track"
        }
    }
}

fn same(got: &[Finding], want: &[Finding]) -> Result<(), String> {
    if got.len() != want.len() {
        return Err(format!(
            "{} findings, fresh check_all {}",
            got.len(),
            want.len()
        ));
    }
    for (x, y) in got.iter().zip(want) {
        let eq = x.kind == y.kind
            && x.layer == y.layer
            && x.objs == y.objs
            && x.nets == y.nets
            && x.required == y.required
            && (x.actual - y.actual).abs() < 1e-6;
        if !eq {
            return Err(format!("online {x:?}\nfresh  {y:?}"));
        }
    }
    Ok(())
}

#[test]
fn online_check_equals_check_all() {
    equals_check_all(false);
}

/// Same with strict hole-to-hole, annular-ring and board-edge rules added, so
/// every finding kind occurs and changes during the edits.
#[test]
fn online_check_equals_check_all_every_kind() {
    equals_check_all(true);
}

fn equals_check_all(strict: bool) {
    use tr_model::{RuleKind, Scope};
    let spec = RoutedSpec {
        size: 60 * MM,
        pads: 500,
        seed: 33,
        ..RoutedSpec::budget()
    };
    let (s, _) = generate_routed(&spec);
    let mut b = BoardBuilder::from_board(s.board);
    if strict {
        b.add_rule(
            "h2h",
            1,
            Scope::All,
            Scope::All,
            RuleKind::HoleToHoleClearance { gap: 1500 * UM },
        );
        b.add_rule(
            "ring",
            1,
            Scope::All,
            Scope::All,
            RuleKind::MinAnnularRing { ring: 200 * UM },
        );
        b.add_rule(
            "edge",
            1,
            Scope::All,
            Scope::All,
            RuleKind::BoardOutlineClearance { gap: 4 * MM },
        );
    }
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(5 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    let _ = b.take_changes();
    let opts = CheckOpts {
        parallel: false,
        ..CheckOpts::default()
    };
    let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
    same(
        &oc.findings(),
        &check_all(&g, b.board(), Some(&cache), &opts),
    )
    .unwrap();
    // a panel's copy of the report, patched with the deltas only
    let mut panel: std::collections::BTreeMap<_, _> =
        oc.findings().into_iter().map(|f| (f.key(), f)).collect();
    let mut r = tr_geom::synth::Rng::new(77 + strict as u64);
    let mut kinds = std::collections::BTreeSet::new();
    for step in 0..60 {
        let what = edit(&mut b, &mut r, step);
        let applied = cache.apply(&mut g, &mut b, &rule);
        let delta = oc.update(&g, b.board(), &rule, Some(&cache), &applied);
        for k in &delta.removed {
            assert!(
                panel.remove(k).is_some(),
                "step {step}: removed key not in the report"
            );
        }
        for f in delta.upserted {
            panel.insert(f.key(), f);
        }
        let want = check_all(&g, b.board(), Some(&cache), &opts);
        let got = oc.findings();
        if let Err(e) = same(&got, &want) {
            panic!("step {step} ({what}): {e}");
        }
        let patched: Vec<Finding> = panel.values().cloned().collect();
        if let Err(e) = same(&patched, &want) {
            panic!("step {step} ({what}) – delta-patched report: {e}");
        }
        assert_eq!(oc.len(), want.len());
        kinds.extend(want.iter().map(|f| f.kind));
    }
    use tr_geom::check::FindingKind::*;
    println!("ONLINE CHECK kinds seen: {kinds:?}");
    let mut need = vec![Clearance, Short, Open, StarvedThermal];
    if strict {
        need.extend([BoardEdge, HoleToHole, AnnularRing]);
    }
    for k in need {
        assert!(
            kinds.contains(&k),
            "edits must produce {k:?} findings ({kinds:?})"
        );
    }
}

/// Per-edit cost of the live report on the budget-size routed board
/// (4 layers, 100 × 100 mm, 2 000 pads, GND planes): `PourCache::apply` +
/// `OnlineCheck::update`, median < 50 ms (the incremental re-pour budget).
#[test]
fn timing_online_check_budget_board() {
    let (s, _) = generate_routed(&RoutedSpec::budget());
    let mut b = BoardBuilder::from_board(s.board);
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(5 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    let _ = b.take_changes();
    let opts = CheckOpts::default();
    let t0 = Instant::now();
    let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
    let t_full = t0.elapsed();
    let mut r = tr_geom::synth::Rng::new(78);
    let (mut t_apply, mut t_upd, mut delta_sizes) = (Vec::new(), Vec::new(), Vec::new());
    for step in 0..40 {
        edit(&mut b, &mut r, step);
        let t = Instant::now();
        let applied = cache.apply(&mut g, &mut b, &rule);
        t_apply.push(t.elapsed());
        let t = Instant::now();
        let d = oc.update(&g, b.board(), &rule, Some(&cache), &applied);
        t_upd.push(t.elapsed());
        delta_sizes.push(d.removed.len() + d.upserted.len());
    }
    let t = Instant::now();
    let fresh = check_all(&g, b.board(), Some(&cache), &opts);
    let t_check = t.elapsed();
    same(&oc.findings(), &fresh).unwrap();
    t_apply.sort();
    t_upd.sort();
    let ms = |d: Duration| d.as_secs_f64() * 1e3;
    println!(
        "ONLINE CHECK budget routed board: full {:.1} ms; per edit apply median {:.2} worst {:.2} ms, update median {:.3} worst {:.3} ms; fresh check_all {:.1} ms ({} findings); delta per edit max {} entries",
        ms(t_full),
        ms(t_apply[20]),
        ms(t_apply[39]),
        ms(t_upd[20]),
        ms(t_upd[39]),
        ms(t_check),
        fresh.len(),
        delta_sizes.iter().max().unwrap()
    );
    assert!(
        t_upd[20] < perf::budget(Duration::from_millis(10)),
        "update median {:?}",
        t_upd[20]
    );
    assert!(t_apply[20] + t_upd[20] < perf::budget(Duration::from_millis(50)));
}

/// Board shape edits: a cut-out added in the middle of the board and removed
/// again (journaled: pours re-zone, edge findings re-checked), and an outline
/// shrink (not journaled: `pour_all` + `OnlineCheck::rebuild`); the
/// delta-patched report equals `check_all` after each.
#[test]
fn online_check_board_shape_edits() {
    use tr_model::{Contour, Rect, RuleKind, Scope};
    let spec = RoutedSpec {
        size: 50 * MM,
        pads: 200,
        seed: 9,
        ..RoutedSpec::budget()
    };
    let (s, _) = generate_routed(&spec);
    let mut b = BoardBuilder::from_board(s.board);
    b.add_rule(
        "edge",
        1,
        Scope::All,
        Scope::All,
        RuleKind::BoardOutlineClearance { gap: 500 * UM },
    );
    let _ = b.take_changes();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(5 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    let _ = b.take_changes();
    let opts = CheckOpts {
        parallel: false,
        ..CheckOpts::default()
    };
    let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
    let mut panel: std::collections::BTreeMap<_, _> =
        oc.findings().into_iter().map(|f| (f.key(), f)).collect();
    let patch = |panel: &mut std::collections::BTreeMap<_, _>, d: tr_geom::check::FindingDelta| {
        for k in &d.removed {
            assert!(panel.remove(k).is_some());
        }
        for f in d.upserted {
            panel.insert(f.key(), f);
        }
    };
    let edge_count = |f: &[Finding]| {
        f.iter()
            .filter(|x| x.kind == tr_geom::check::FindingKind::BoardEdge)
            .count()
    };
    let n0 = edge_count(&oc.findings());
    // 1. cut-out in the middle
    let c = b.add_cutout(Contour::rect(Rect::new(
        Point::new(20 * MM, 20 * MM),
        Point::new(30 * MM, 30 * MM),
    )));
    let ap = cache.apply(&mut g, &mut b, &rule);
    let d = oc.update(&g, b.board(), &rule, Some(&cache), &ap);
    patch(&mut panel, d);
    let want = check_all(&g, b.board(), Some(&cache), &opts);
    same(&oc.findings(), &want).unwrap();
    same(&panel.values().cloned().collect::<Vec<_>>(), &want).unwrap();
    let n1 = edge_count(&want);
    assert!(
        n1 > n0,
        "copper in / near the cut-out must be reported ({n0} -> {n1})"
    );
    // 2. cut-out removed
    b.remove(c);
    let ap = cache.apply(&mut g, &mut b, &rule);
    let d = oc.update(&g, b.board(), &rule, Some(&cache), &ap);
    patch(&mut panel, d);
    let want = check_all(&g, b.board(), Some(&cache), &opts);
    same(&oc.findings(), &want).unwrap();
    same(&panel.values().cloned().collect::<Vec<_>>(), &want).unwrap();
    // 3. outline shrunk by 10 mm on the right – journaled since tr-model 0.7
    b.outline_rect(Rect::new(
        Point::new(0, 0),
        Point::new(spec.size - 10 * MM, spec.size),
    ));
    let ap = cache.apply(&mut g, &mut b, &rule);
    assert!(ap.outline_changed);
    let d = oc.update(&g, b.board(), &rule, Some(&cache), &ap);
    patch(&mut panel, d);
    let want = check_all(&g, b.board(), Some(&cache), &opts);
    same(&oc.findings(), &want).unwrap();
    same(&panel.values().cloned().collect::<Vec<_>>(), &want).unwrap();
    assert!(edge_count(&want) > n0, "copper outside the shrunk outline");
    // the re-zoned pours equal a fresh pour of the edited board
    let mut fb = BoardBuilder::from_board(b.board().clone());
    let mut fg = from_model(fb.board());
    PourCache::new(5 * MM).pour_all(&mut fg, &mut fb, &rule);
    for p in b.board().polygons().iter() {
        let area = |f: &Option<Vec<tr_model::Shape>>| -> f64 {
            let s: tr_geom::boolean::Shapes = f
                .iter()
                .flatten()
                .map(|sh| {
                    std::iter::once(&sh.outer)
                        .chain(sh.holes.iter())
                        .map(|c| {
                            tr_geom::model::ring_of(c, UM)
                                .into_iter()
                                .map(tr_geom::boolean::ip)
                                .collect()
                        })
                        .collect()
                })
                .collect();
            tr_geom::boolean::area(&tr_geom::boolean::union_all(std::iter::once(&s)))
        };
        let (x, y) = (area(&p.fill), area(&fb.board().polygon(p.id).unwrap().fill));
        assert!(
            (x - y).abs() <= 1e-6 * y.max(1.0),
            "pour {:?}: {x} vs fresh {y}",
            p.id
        );
    }
}
