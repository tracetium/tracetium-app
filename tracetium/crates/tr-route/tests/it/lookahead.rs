//! `commit_to` (look-ahead routing): a commit cut at a corner of the previewed head places
//! exactly the previewed copper up to that corner – never a new route to the corner – for a
//! single net ([`Router::commit_to`]) and for a pair ([`PairRouter::commit_to`]).

use tr_model::mm;
use tr_route::diffpair::{PairError, PairMode, PairRouter, PairStyle};
use tr_route::gen::{dense_two_layer, DenseBoardSpec, Rng, MM};
use tr_route::geom::{Pt, PtExt};
use tr_route::item::{ConstClearance, Item, NetId, Shape};
use tr_route::line::CornerMode;
use tr_route::router::{
    Preview, RouteError, RouteMode, RouteSettings, Router, ShoveFallback, Transaction,
};
use tr_route::world::World;

const CL: i64 = MM / 8;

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

type Seg = (Pt, Pt, i64, u8);

fn seg(it: &Item) -> Option<Seg> {
    match it.shape {
        Shape::Track { a, b, width, layer } => Some((a, b, width, layer)),
        _ => None,
    }
}

fn sorted(mut v: Vec<Seg>) -> Vec<Seg> {
    v.sort_by_key(|s| (s.0.x, s.0.y, s.1.x, s.1.y, s.2, s.3));
    v
}

/// The settled preview of a seeded session: a start on free board, three cursor moves.
fn single_session<'w>(
    w: &'w World,
    cp: &'w ConstClearance,
    seed: u64,
) -> Option<(Router<'w>, Preview, NetId)> {
    let mut rng = Rng::new(seed ^ 0x100C_A4EA);
    let corner = [
        CornerMode::Mitred45 {
            diagonal_first: false,
        },
        CornerMode::Mitred45 {
            diagonal_first: true,
        },
        CornerMode::Ortho90 { x_first: true },
        CornerMode::AnyAngle,
    ][(seed % 4) as usize];
    let mode = [
        RouteMode::Walkaround,
        RouteMode::Shove,
        RouteMode::Shove,
        RouteMode::Walkaround,
        RouteMode::HighlightCollisions,
    ][(seed % 5) as usize];
    let settings = RouteSettings {
        mode,
        corner,
        arc_radius: if rng.chance(50) { MM / 2 } else { 0 },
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
    let net = NetId(20_000 + seed);
    let p0 = Pt::new(rng.range(2 * MM, 38 * MM), rng.range(2 * MM, 38 * MM));
    r.start(p0, (seed % 2) as u8, net).ok()?;
    let mut cur = p0;
    let mut pv = None;
    for _ in 0..3 {
        cur = Pt::new(
            (cur.x + rng.range(-9 * MM, 9 * MM)).clamp(MM, 39 * MM),
            (cur.y + rng.range(-9 * MM, 9 * MM)).clamp(MM, 39 * MM),
        );
        pv = Some(r.update(cur).unwrap());
    }
    let mut idle = 0;
    while !r.is_settled() {
        idle += 1;
        assert!(idle < 1000, "seed {seed}: never settles");
        pv = Some(r.update(cur).unwrap());
    }
    Some((r, pv?, net))
}

#[test]
fn commit_to_places_exactly_the_previewed_prefix() {
    let w = dense_two_layer(&DenseBoardSpec {
        pads: 120,
        ..DenseBoardSpec::default()
    });
    let cp = ConstClearance(CL);
    assert_eq!(violations(&w, &cp), 0);
    let (mut sessions, mut cut, mut blocked, mut with_arcs, mut with_shove) = (0, 0, 0, 0, 0);
    // 200 seeded routes (seeds whose start point is on copper are skipped)
    for seed in 0u64.. {
        if sessions == 200 {
            break;
        }
        let Some((r, pv, net)) = single_session(&w, &cp, seed) else {
            continue;
        };
        sessions += 1;
        let mode = r.settings.mode;
        let head: Vec<Seg> = pv.items.iter().filter_map(seg).collect();
        assert!(!pv.corners.is_empty(), "seed {seed}: no corner");
        if let Some(first) = head.first() {
            assert_eq!(pv.corners[0], first.0, "seed {seed}: first corner = anchor");
            assert_eq!(
                *pv.corners.last().unwrap(),
                head.last().unwrap().1,
                "seed {seed}: last corner = head end"
            );
        }
        // every corner is a vertex of the head, in path order, and no corner lies inside an arc
        let mut at = 0;
        for c in &pv.corners[1..] {
            let k = head[at..]
                .iter()
                .position(|s| s.1 == *c)
                .unwrap_or_else(|| panic!("seed {seed}: corner {c:?} is not a head vertex"));
            at += k + 1;
            for a in &pv.arcs {
                let inside = *c != a.arc.start
                    && *c != a.arc.end
                    && (c.dist(a.arc.center) - a.arc.radius as f64).abs() < 4.0
                    && head.iter().any(|s| s.0 == a.arc.start)
                    && {
                        let i = head.iter().position(|s| s.0 == a.arc.start).unwrap();
                        let j = head.iter().position(|s| s.1 == a.arc.end).unwrap_or(0);
                        let ci = head.iter().position(|s| s.1 == *c).unwrap();
                        ci >= i && ci < j
                    };
                assert!(!inside, "seed {seed}: corner {c:?} inside an arc");
            }
        }
        // the whole head: `commit_to(last)` is `commit`
        {
            let (mut a, _, _) = single_session(&w, &cp, seed).unwrap();
            let (mut b, pvb, _) = single_session(&w, &cp, seed).unwrap();
            assert_eq!(pvb, pv, "seed {seed}: nondeterministic preview");
            assert_eq!(
                a.commit_to(pv.corners.len() - 1),
                b.commit(),
                "seed {seed}: commit_to(last) != commit"
            );
            assert_eq!(
                b.commit_to(0).err(),
                Some(RouteError::NotRouting),
                "seed {seed}"
            );
        }
        assert_eq!(
            single_session(&w, &cp, seed)
                .unwrap()
                .0
                .commit_to(pv.corners.len())
                .err(),
            Some(RouteError::NoSuchCorner),
            "seed {seed}"
        );
        if pv.corners.len() < 3 {
            continue;
        }
        // the look-ahead cut (everything but the last piece) and one seeded corner
        let la = pv.corners.len() - 2;
        let any = 1 + (seed as usize / 5) % (pv.corners.len() - 2);
        for k in [la, any] {
            let (mut r2, _, _) = single_session(&w, &cp, seed).unwrap();
            let end = pv.corners[k];
            // segments up to the k-th corner in path order (a head may pass a point twice)
            let mut n_pre = 0;
            let mut seen = 0;
            for (i, s) in head.iter().enumerate() {
                if pv.corners[seen + 1] == s.1 {
                    seen += 1;
                }
                if seen == k {
                    n_pre = i + 1;
                    break;
                }
            }
            assert!(n_pre > 0, "seed {seed} k {k}: corner not found");
            let want = sorted(head[..n_pre].to_vec());
            assert_eq!(head[n_pre - 1].1, end, "seed {seed} k {k}");
            match r2.commit_to(k) {
                Ok(tx) => {
                    cut += 1;
                    assert!(!r2.is_routing(), "seed {seed}: the session ended");
                    let got = sorted(
                        tx.added
                            .iter()
                            .filter(|it| it.net == net)
                            .filter_map(seg)
                            .collect(),
                    );
                    assert_eq!(
                        got, want,
                        "seed {seed} k {k} ({mode:?}): the committed copper is not the previewed prefix"
                    );
                    // its arcs: the previewed ones that lie wholly in the prefix
                    let in_pre = |p: Pt| want.iter().any(|s| s.0 == p || s.1 == p);
                    let mut arcs_want: Vec<_> = pv
                        .arcs
                        .iter()
                        .filter(|a| a.net == net && in_pre(a.arc.start) && in_pre(a.arc.end))
                        .map(|a| format!("{a:?}"))
                        .collect();
                    let mut arcs_got: Vec<_> = tx
                        .arcs
                        .iter()
                        .filter(|a| a.net == net)
                        .map(|a| format!("{a:?}"))
                        .collect();
                    arcs_want.sort();
                    arcs_got.sort();
                    assert_eq!(arcs_got, arcs_want, "seed {seed} k {k}: arcs of the prefix");
                    with_arcs += usize::from(!arcs_got.is_empty());
                    with_shove += usize::from(!tx.removed.is_empty());
                    if mode == RouteMode::Walkaround {
                        assert!(
                            tx.removed.is_empty(),
                            "seed {seed}: walkaround moved copper"
                        );
                    }
                    if mode != RouteMode::HighlightCollisions {
                        assert_eq!(
                            violations(&apply(&w, &tx), &cp),
                            0,
                            "seed {seed} k {k} ({mode:?}): dirty prefix commit"
                        );
                    }
                }
                Err(RouteError::PrefixBlocked) => {
                    blocked += 1;
                    assert_eq!(
                        mode,
                        RouteMode::Shove,
                        "seed {seed}: only a shove can block"
                    );
                    assert!(
                        !pv.removed.is_empty(),
                        "seed {seed}: blocked without a shove"
                    );
                    assert!(r2.is_routing(), "seed {seed}: the session goes on");
                    // … unchanged: the whole head still commits as previewed
                    let (mut r3, _, _) = single_session(&w, &cp, seed).unwrap();
                    assert_eq!(r2.commit(), r3.commit(), "seed {seed}: head changed");
                }
                Err(e) => panic!("seed {seed} k {k}: {e:?}"),
            }
        }
    }
    println!(
        "commit_to: sessions={sessions} prefix commits={cut} (with arcs {with_arcs}, with shove {with_shove}) blocked={blocked}"
    );
    assert!(cut >= 200, "prefix commits {cut}");
    assert!(with_arcs >= 10, "prefix commits with arcs {with_arcs}");
    assert!(with_shove >= 5, "prefix commits with a shove {with_shove}");
}

/// Why the cut must be the previewed prefix: the route to the corner alone can differ.
#[test]
fn the_prefix_is_the_previewed_path_not_a_new_route_to_the_corner() {
    let w = dense_two_layer(&DenseBoardSpec {
        pads: 120,
        ..DenseBoardSpec::default()
    });
    let cp = ConstClearance(CL);
    let mut differ = 0;
    for seed in 0..200u64 {
        let Some((mut r, pv, net)) = single_session(&w, &cp, seed) else {
            continue;
        };
        if pv.corners.len() < 4 || r.settings.mode != RouteMode::Walkaround {
            continue;
        }
        let k = pv.corners.len() - 2;
        let settings = r.settings.clone();
        let (p0, layer) = match pv.items[0].shape {
            Shape::Track { a, layer, .. } => (a, layer),
            _ => unreachable!(),
        };
        let mut fresh = Router::new(&w, &cp, settings);
        fresh.start(p0, layer, net).unwrap();
        fresh.update(pv.corners[k]).unwrap();
        let direct = fresh.commit().unwrap();
        let cut = r.commit_to(k).unwrap();
        differ += usize::from(direct != cut);
    }
    println!("routes to the corner that differ from the previewed prefix: {differ}");
    assert!(
        differ > 0,
        "no seed shows the difference – the test lost its point"
    );
}

fn pair_style(seed: u64) -> PairStyle {
    PairStyle {
        net_p: NetId(u64::MAX - 2 - 2 * seed),
        net_n: NetId(u64::MAX - 3 - 2 * seed),
        width: mm(0.15),
        gap: mm(0.2),
        layer: 0,
        max_uncoupled: mm(2.0),
    }
}

fn pair_session<'w>(
    w: &'w World,
    cp: &'w ConstClearance,
    seed: u64,
) -> Option<(PairRouter<'w>, Pt)> {
    let st = pair_style(seed);
    let mut rng = Rng::new(seed ^ 0xD1FF_9A12);
    let c = Pt::new(rng.range(mm(3.0), mm(37.0)), rng.range(mm(3.0), mm(37.0)));
    let e = Pt::new(
        (c.x + rng.range(-mm(12.0), mm(12.0))).clamp(mm(1.0), mm(39.0)),
        (c.y + rng.range(-mm(12.0), mm(12.0))).clamp(mm(1.0), mm(39.0)),
    );
    let (sp, sn) = if seed.is_multiple_of(2) {
        (c + Pt::new(0, mm(0.175)), c - Pt::new(0, mm(0.175)))
    } else {
        (c + Pt::new(mm(0.175), 0), c - Pt::new(mm(0.175), 0))
    };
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
    if !w.colliding(&probe(sp), cp).is_empty() || !w.colliding(&probe(sn), cp).is_empty() {
        return None;
    }
    let mut r = PairRouter::new(w, cp, st);
    r.mode = if seed.is_multiple_of(3) {
        PairMode::Shove
    } else {
        PairMode::Walkaround
    };
    r.shove_fallback = if seed.is_multiple_of(2) {
        ShoveFallback::Limit
    } else {
        ShoveFallback::Walkaround
    };
    r.arc_radius = if seed % 4 < 2 { mm(0.8) } else { 0 };
    r.start(sp, sn);
    r.update(e)?;
    let mut idle = 0;
    while !r.is_settled() {
        idle += 1;
        assert!(idle < 1000, "seed {seed}: never settles");
        r.update(e)?;
    }
    Some((r, e))
}

#[test]
fn pair_commit_to_places_exactly_the_previewed_prefix() {
    let w = dense_two_layer(&DenseBoardSpec::default());
    let cp = ConstClearance(CL);
    let (mut sessions, mut cut, mut blocked, mut with_arcs, mut with_shove) = (0, 0, 0, 0, 0);
    // 200 seeded routes (seeds with a blocked start or a pair that is not clean are skipped)
    for seed in 0u64.. {
        if sessions == 200 {
            break;
        }
        let Some((r, _)) = pair_session(&w, &cp, seed) else {
            continue;
        };
        let pv = r.preview();
        if !pv.clean {
            continue;
        }
        sessions += 1;
        let st = r.style;
        let d = st.member_offset();
        let nc = pv.corners.len();
        assert!(nc >= 2, "seed {seed}: corners {nc}");
        assert_eq!(
            pair_session(&w, &cp, seed).unwrap().0.commit_to(nc).err(),
            Some(PairError::NoSuchCorner),
            "seed {seed}"
        );
        // the previewed members as paths
        let member = |net: NetId| -> Vec<Pt> {
            let segs: Vec<Seg> = pv
                .items
                .iter()
                .filter(|it| it.net == net)
                .filter_map(seg)
                .collect();
            let mut p = vec![segs[0].0];
            p.extend(segs.iter().map(|s| s.1));
            p
        };
        let (mp, mn) = (member(st.net_p), member(st.net_n));
        // the whole route: the same copper as `commit` without tuning
        {
            let (mut a, _) = pair_session(&w, &cp, seed).unwrap();
            let (mut b, _) = pair_session(&w, &cp, seed).unwrap();
            assert_eq!(
                a.commit_to(nc - 1).ok(),
                b.commit(),
                "seed {seed}: last corner"
            );
        }
        // corner 1 is the end of the lead-in (about one pitch in front of the start points):
        // the members may have no leg beside it – a cut there commits or is refused, cleanly
        if nc >= 3 {
            let (mut r1, _) = pair_session(&w, &cp, seed).unwrap();
            match r1.commit_to(1) {
                Ok(tx) => assert_eq!(violations(&apply(&w, &tx), &cp), 0, "seed {seed}: k 1"),
                Err(e) => {
                    assert_eq!(e, PairError::PrefixBlocked, "seed {seed}: k 1");
                    assert!(r1.is_routing());
                }
            }
        }
        if nc < 4 {
            continue;
        }
        for k in [nc - 2, 2 + (seed as usize / 3) % (nc - 3)] {
            let (mut r2, _) = pair_session(&w, &cp, seed).unwrap();
            let ends = r2.ends_at(k);
            match r2.commit_to(k) {
                Ok(tx) => {
                    cut += 1;
                    assert!(!r2.is_routing());
                    let (ep, en) = ends.expect("ends of a prefix that commits");
                    let corner = pv.corners[k];
                    let prev = pv.corners[k - 1];
                    for (net, path, end) in [(st.net_p, &mp, ep), (st.net_n, &mn, en)] {
                        let got: Vec<Seg> = tx
                            .added
                            .iter()
                            .filter(|it| it.net == net)
                            .filter_map(seg)
                            .collect();
                        assert!(!got.is_empty(), "seed {seed} k {k}: no copper of a member");
                        assert_eq!(got[0].0, path[0], "seed {seed}: the member's start");
                        assert_eq!(got.last().unwrap().1, end, "seed {seed}: the member's end");
                        // every committed segment but the last is a previewed segment, in order
                        for (i, s) in got.iter().enumerate().take(got.len() - 1) {
                            assert_eq!(
                                (s.0, s.1),
                                (path[i], path[i + 1]),
                                "seed {seed} k {k}: segment {i} is not the previewed one"
                            );
                        }
                        // the last one runs along the previewed leg's line (past the mitre
                        // point on the inside of the turn, short of it on the outside)
                        let last = got.last().unwrap();
                        assert_eq!(last.0, path[got.len() - 1], "seed {seed} k {k}");
                        let leg = (path[got.len() - 1], path[got.len()]);
                        let line = {
                            let (dx, dy) = ((leg.1.x - leg.0.x) as f64, (leg.1.y - leg.0.y) as f64);
                            let l = dx.hypot(dy);
                            ((last.1.x - leg.0.x) as f64 * dy - (last.1.y - leg.0.y) as f64 * dx)
                                .abs()
                                / l
                        };
                        assert!(
                            line <= 100.0,
                            "seed {seed} k {k}: end {line} off the leg's line"
                        );
                        // … and ends square: `d` beside the centreline corner, on the line
                        // across the leg that runs into it (or at the arc's start)
                        let (ux, uy) = {
                            let l = prev.dist(corner);
                            (
                                (corner.x - prev.x) as f64 / l,
                                (corner.y - prev.y) as f64 / l,
                            )
                        };
                        let side =
                            (ux * (end.y - corner.y) as f64 - uy * (end.x - corner.x) as f64).abs();
                        assert!(
                            (side - d).abs() <= 100.0,
                            "seed {seed} k {k}: end {side} beside the centreline, want {d}"
                        );
                        let along = (end.x - corner.x) as f64 * ux + (end.y - corner.y) as f64 * uy;
                        let rounded = pv.arcs.iter().any(|a| a.arc.start == end);
                        assert!(
                            along.abs() <= 100.0 || (rounded && along < 0.0),
                            "seed {seed} k {k}: end {along} along the leg from the corner"
                        );
                    }
                    // the two ends are side by side, one pitch apart
                    assert!(
                        (ep.dist(en) - 2.0 * d).abs() <= 200.0,
                        "seed {seed} k {k}: ends {} apart",
                        ep.dist(en)
                    );
                    // arcs: previewed arcs only
                    for a in &tx.arcs {
                        assert!(
                            a.net != st.net_p && a.net != st.net_n || pv.arcs.contains(a),
                            "seed {seed} k {k}: an arc the preview did not show"
                        );
                    }
                    with_arcs += usize::from(tx.arcs.iter().any(|a| a.net == st.net_p));
                    with_shove += usize::from(!tx.removed.is_empty());
                    assert_eq!(
                        violations(&apply(&w, &tx), &cp),
                        0,
                        "seed {seed} k {k}: dirty pair prefix"
                    );
                    // a session can go on from the two ends
                    let after = apply(&w, &tx);
                    let mut next = PairRouter::new(&after, &cp, st);
                    next.start(ep, en);
                    assert!(next.is_routing());
                }
                Err(PairError::PrefixBlocked) => {
                    blocked += 1;
                    assert!(r2.is_routing(), "seed {seed}: the session goes on");
                    let (mut r3, _) = pair_session(&w, &cp, seed).unwrap();
                    assert_eq!(r2.commit(), r3.commit(), "seed {seed}: route changed");
                }
                Err(e) => panic!("seed {seed} k {k}: {e:?}"),
            }
        }
    }
    println!(
        "pair commit_to: sessions={sessions} prefix commits={cut} (with arcs {with_arcs}, with shove {with_shove}) blocked={blocked}"
    );
    assert!(cut >= 200, "prefix commits {cut}");
    assert!(blocked * 10 <= cut, "blocked {blocked} of {cut}");
    assert!(with_arcs >= 10, "with arcs {with_arcs}");
}
