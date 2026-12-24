//! Length tuning of a differential pair with round bends, against values measured in the reference tool.
//! Units in the tests: mil.

use tr_route::diffpair::{
    pair_meander_settings, route_pair, tune_pair_arcs, PairRoute, PairStyle, PairTuneSession,
    MEMBER_MARGIN,
};
use tr_route::gen::MM;
use tr_route::geom::Pt;
use tr_route::item::{ConstClearance, Item, NetId, Shape};
use tr_route::line::CornerMode;
use tr_route::pairarc::member_length;
use tr_route::tune::{MeanderSettings, MeanderStyle, TuneStatus};
use tr_route::world::World;

const CORNER: CornerMode = CornerMode::Mitred45 {
    diagonal_first: false,
};

/// Accepted rest of the length: 0.1 µm.
const REST: f64 = 10_000.0;

fn mil(v: f64) -> i64 {
    (v * MM as f64 * 0.0254).round() as i64
}

fn track(a: (f64, f64), b: (f64, f64), net: u64) -> Item {
    Item {
        id: 0,
        net: NetId(net),
        shape: Shape::Track {
            a: Pt::new(mil(a.0), mil(a.1)),
            b: Pt::new(mil(b.0), mil(b.1)),
            width: mil(10.0),
            layer: 0,
        },
        locked: true,
    }
}

/// Width 10, pitch 20, a straight pair of 3000 mil.
fn style() -> PairStyle {
    PairStyle {
        net_p: NetId(1),
        net_n: NetId(2),
        width: mil(10.0),
        gap: mil(10.0),
        layer: 0,
        max_uncoupled: 0,
    }
}

const CP: ConstClearance = ConstClearance(2_540_000 * 10);

fn straight(w: &World) -> PairRoute {
    let r = route_pair(
        w,
        &CP,
        &style(),
        Pt::new(0, mil(10.0)),
        Pt::new(0, -mil(10.0)),
        Pt::new(mil(3000.0), 0),
        CORNER,
        64,
    );
    assert!(r.reached && r.centre.len() == 2, "{:?}", r.centre);
    r
}

/// The measured pattern: legs 37.874 mil apart, amplitude 80.
fn settings(style_: MeanderStyle) -> MeanderSettings {
    MeanderSettings {
        max_amplitude: mil(80.0),
        spacing: mil(37.874),
        ..pair_meander_settings(&style(), style_)
    }
}

/// Points on the true shape (arcs, not their chords) every mil.
fn sampled(path: &[Pt], arcs: &[tr_route::line::ArcCorner]) -> Vec<(f64, f64)> {
    let f = |p: Pt| (p.x as f64, p.y as f64);
    let step = mil(1.0) as f64;
    let mut out = Vec::new();
    let mut i = 0;
    while i + 1 < path.len() {
        if let Some(a) = arcs.iter().find(|a| a.start == path[i]) {
            let (c, s, e) = (f(a.center), f(a.start), f(a.end));
            let a0 = (s.1 - c.1).atan2(s.0 - c.0);
            let mut sweep = (e.1 - c.1).atan2(e.0 - c.0) - a0;
            if a.ccw && sweep < 0.0 {
                sweep += std::f64::consts::TAU;
            } else if !a.ccw && sweep > 0.0 {
                sweep -= std::f64::consts::TAU;
            }
            let n = (sweep.abs() * a.radius as f64 / step).ceil().max(1.0);
            for k in 0..=n as usize {
                let t = a0 + sweep * k as f64 / n;
                let r = a.radius as f64;
                out.push((c.0 + r * t.cos(), c.1 + r * t.sin()));
            }
            i += path[i..].iter().position(|p| *p == a.end).unwrap();
        } else {
            let (s, e) = (f(path[i]), f(path[i + 1]));
            let n = ((e.0 - s.0).hypot(e.1 - s.1) / step).ceil().max(1.0);
            for k in 0..=n as usize {
                let t = k as f64 / n;
                out.push((s.0 + (e.0 - s.0) * t, s.1 + (e.1 - s.1) * t));
            }
            i += 1;
        }
    }
    out
}

/// Both members as long as each other within 1 nm, their copper the gap apart everywhere, `walls` (as points) kept clear.
fn check(r: &PairRoute, walls: &[(f64, f64)]) -> f64 {
    let (lp, ln) = r.lengths();
    assert!((lp - ln).abs() < 100.0, "lengths {lp} {ln}");
    assert_eq!(lp, member_length(&r.p, &r.arcs_p));
    let (p, n) = (sampled(&r.p, &r.arcs_p), sampled(&r.n, &r.arcs_n));
    let least = |a: &[(f64, f64)], b: &[(f64, f64)]| {
        a.iter()
            .flat_map(|x| b.iter().map(move |y| (x.0 - y.0).hypot(x.1 - y.1)))
            .fold(f64::MAX, f64::min)
    };
    // the way between two sample points can come nearer by a hair
    let hair = mil(0.01) as f64;
    assert!(
        least(&p, &n) >= mil(20.0) as f64 - hair,
        "{}",
        least(&p, &n)
    );
    if !walls.is_empty() {
        for m in [&p, &n] {
            assert!(least(m, walls) >= mil(20.0) as f64 - hair, "wall");
        }
    }
    (lp + ln) / 2.0
}

/// Measured: 3000 → 5282.741 mil on both nets, radii 8.937 / 28.937 in the turns, 10 / 30 in the first and last bend, the
/// outer member 80 mil from its own line at the peaks.
#[test]
fn the_measured_serpentine() {
    let w = World::new(MM);
    let mut r = straight(&w);
    let ms = settings(MeanderStyle::Trombone);
    let target = 5282.741 * mil(1.0) as f64;
    let status = tune_pair_arcs(&w, &CP, &style(), &mut r, target, &ms, CORNER, mil(10.0));
    assert_eq!(status, TuneStatus::Reached);
    let mean = check(&r, &[]);
    assert!((mean - target).abs() < REST, "{mean} {target}");
    let margin = MEMBER_MARGIN / mil(1.0) as f64;
    for arcs in [&r.arcs_p, &r.arcs_n] {
        let radii: Vec<f64> = arcs
            .iter()
            .map(|a| a.radius as f64 / mil(1.0) as f64)
            .collect();
        // 16 half circles of two arcs each and the two end bends
        assert_eq!(radii.len(), 34);
        for (k, q) in radii.iter().enumerate() {
            let want: [f64; 2] = if k == 0 || k == 33 {
                [10.0, 30.0]
            } else {
                [8.937, 28.937]
            };
            assert!(
                want.iter().any(|v| (v - q).abs() < 2.0 * margin + 1e-5),
                "arc {k}: {q}"
            );
        }
        // inner and outer turns alternate
        assert!(radii[1..33]
            .chunks(2)
            .collect::<Vec<_>>()
            .windows(2)
            .all(|x| (x[0][0] - x[1][0]).abs() > 19.0));
    }
    let top = r.p.iter().map(|q| q.y).max().unwrap() as f64 / mil(1.0) as f64;
    let bottom = r.n.iter().map(|q| q.y).min().unwrap() as f64 / mil(1.0) as f64;
    // the outer member's chords lie outside its arc by at most the chord tolerance
    let tol = tr_route::model::arc_tolerance() as f64 / mil(1.0) as f64 + 0.01;
    assert!((90.0..=90.0 + tol).contains(&top), "{top}");
    assert!((-90.0 - tol..=-90.0).contains(&bottom), "{bottom}");
}

/// The amplitude must have room for the bends; the measured tool draws nothing at 19.685 mil either.
#[test]
fn a_too_small_amplitude_draws_no_round_serpentine() {
    let w = World::new(MM);
    let mut r = straight(&w);
    let ms = MeanderSettings {
        min_amplitude: mil(19.685),
        max_amplitude: mil(19.685),
        ..settings(MeanderStyle::Trombone)
    };
    tune_pair_arcs(
        &w,
        &CP,
        &style(),
        &mut r,
        mil(3500.0) as f64,
        &ms,
        CORNER,
        mil(10.0),
    );
    assert!(r.arcs_p.is_empty() && r.arcs_n.is_empty());
}

/// Any target is met exactly, on both sides or on one, and copper beside the pair keeps its clearance.
#[test]
fn targets_and_obstacles() {
    for style_ in [MeanderStyle::Trombone, MeanderStyle::Accordion] {
        for walled in [false, true] {
            for extra in [60.0, 101.5, 250.0, 333.3, 700.0, 1100.0] {
                let mut w = World::new(MM);
                let mut walls = Vec::new();
                if walled {
                    // above and below, at different places and distances
                    for (x0, x1, y) in [
                        (200.0, 500.0, 75.0),
                        (900.0, 1300.0, -60.0),
                        (1500.0, 1520.0, 45.0),
                    ] {
                        w.insert(track((x0, y), (x1, y), 9));
                        let mut x = x0;
                        while x <= x1 {
                            walls.push((mil(x) as f64, mil(y) as f64));
                            x += 0.5;
                        }
                    }
                }
                let mut r = straight(&w);
                let target = mil(3000.0 + extra) as f64;
                let status = tune_pair_arcs(
                    &w,
                    &CP,
                    &style(),
                    &mut r,
                    target,
                    &settings(style_),
                    CORNER,
                    mil(10.0),
                );
                assert_eq!(status, TuneStatus::Reached, "{style_:?} {walled} {extra}");
                assert!(!r.arcs_p.is_empty(), "{style_:?} {walled} {extra}");
                let mean = check(&r, &walls);
                assert!(
                    (mean - target).abs() < 100.0,
                    "{style_:?} {walled} {extra}: {mean}"
                );
            }
        }
    }
}

/// A route with corners: the serpentines keep away from the other legs and both members still gain the same.
#[test]
fn a_route_with_corners() {
    for style_ in [MeanderStyle::Trombone, MeanderStyle::Accordion] {
        for (x, y) in [(2000.0, 1200.0), (900.0, -700.0), (600.0, 1500.0)] {
            let w = World::new(MM);
            let route = |target: Option<f64>| {
                let mut r = route_pair(
                    &w,
                    &CP,
                    &style(),
                    Pt::new(0, mil(10.0)),
                    Pt::new(0, -mil(10.0)),
                    Pt::new(mil(x), mil(y)),
                    CORNER,
                    64,
                );
                assert!(r.centre.len() > 2);
                if let Some(t) = target {
                    let ms = settings(style_);
                    let s = tune_pair_arcs(&w, &CP, &style(), &mut r, t, &ms, CORNER, mil(40.0));
                    assert_eq!(s, TuneStatus::Reached, "{style_:?} {x} {y}");
                }
                r
            };
            let (p0, n0) = route(None).lengths();
            let target = (p0 + n0) / 2.0 + mil(900.0) as f64;
            let r = route(Some(target));
            let (p, n) = r.lengths();
            assert!(((p + n) / 2.0 - target).abs() < REST, "{style_:?} {x} {y}");
            let (a, b) = (sampled(&r.p, &r.arcs_p), sampled(&r.n, &r.arcs_n));
            let least = a
                .iter()
                .flat_map(|q| b.iter().map(move |z| (q.0 - z.0).hypot(q.1 - z.1)))
                .fold(f64::MAX, f64::min);
            assert!(least >= mil(19.99) as f64, "{style_:?} {x} {y}: {least}");
            // no member comes near itself: points further apart along it than one bend
            for m in [&a, &b] {
                for i in 0..m.len() {
                    for j in i + 80..m.len() {
                        let d = (m[i].0 - m[j].0).hypot(m[i].1 - m[j].1);
                        assert!(d >= mil(17.8) as f64, "{style_:?} {x} {y}: {d}");
                    }
                }
            }
        }
    }
}

/// The editor's session on a placed pair takes the same serpentine, from either end.
#[test]
fn a_placed_pair_gets_the_same_serpentine() {
    let st = style();
    for back in [false, true] {
        let mut w = World::new(MM);
        let place = |w: &mut World, y: f64, net: u64| {
            let mut t = track((0.0, y), (3000.0, y), net);
            t.locked = false;
            w.insert(t)
        };
        place(&mut w, 10.0, 1);
        let nid = place(&mut w, -10.0, 2);
        let ms = MeanderSettings {
            arcs: true,
            ..settings(MeanderStyle::Trombone)
        };
        let mut ts = PairTuneSession::new(&w, &CP, st, ms, 0.0);
        let (from, to) = if back { (3000.0, 0.0) } else { (0.0, 3000.0) };
        let at = |x: f64| Pt::new(mil(x), mil(-10.0));
        ts.start(nid, at(from)).unwrap();
        ts.target = mil(5282.741) as f64;
        let res = (0..200)
            .find_map(|_| {
                let r = ts.update(at(to)).unwrap().clone();
                ts.is_settled().then_some(r)
            })
            .expect("settles");
        assert_eq!(res.status, TuneStatus::Reached, "back {back}");
        let (a, b) = res.lengths;
        assert!((a - b).abs() < 100.0, "back {back}: {a} {b}");
        let arcs = &res.arcs;
        assert_eq!(arcs.len(), 68, "back {back}");
        let small = arcs.iter().filter(|x| x.arc.radius < mil(9.0)).count();
        assert_eq!(small, 32, "back {back}: turns of 8.937 mil");
    }
}
