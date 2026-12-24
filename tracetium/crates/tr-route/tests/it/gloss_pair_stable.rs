//! Gloss of a differential pair: a second pass changes nothing, every track stays on 45°, ends at the pair's final
//! spacing and ends off a common 45° line are handled. Units in the tests: mil, width 10, gap 10.

use tr_route::diffpair::PairStyle;
use tr_route::gen::MM;
use tr_route::geom::{path_length, Pt};
use tr_route::gloss::{gloss_with, sections, GlossResult, GlossSettings, Skip};
use tr_route::item::{ConstClearance, Item, ItemId, NetId, Shape, NO_NET};
use tr_route::world::World;

fn mil(v: f64) -> i64 {
    (v * MM as f64 * 0.0254).round() as i64
}

fn pts(v: &[(f64, f64)]) -> Vec<Pt> {
    v.iter().map(|p| Pt::new(mil(p.0), mil(p.1))).collect()
}

fn track(a: Pt, b: Pt, net: NetId, width: i64) -> Item {
    Item {
        id: 0,
        net,
        shape: Shape::Track {
            a,
            b,
            width,
            layer: 0,
        },
        locked: false,
    }
}

fn add(w: &mut World, path: &[Pt], net: u64) -> Vec<ItemId> {
    path.windows(2)
        .map(|s| w.insert(track(s[0], s[1], NetId(net), mil(10.0))))
        .collect()
}

fn gloss(w: &World, ids: &[ItemId]) -> GlossResult {
    let st = PairStyle {
        net_p: NetId(1),
        net_n: NetId(2),
        width: mil(10.0),
        gap: mil(10.0),
        layer: 0,
        max_uncoupled: 0,
    };
    gloss_with(
        w,
        &ConstClearance(mil(10.0)),
        ids,
        &GlossSettings::default(),
        &|_| false,
        &|_, _, _| None,
        &|net, _| (net == NetId(1) || net == NetId(2)).then_some(st),
    )
}

/// All tracks of the pair on the board: (net, a, b), sorted.
fn copper(w: &World) -> Vec<(u64, Pt, Pt)> {
    let mut v: Vec<_> = w
        .iter()
        .filter_map(|i| match i.shape {
            Shape::Track { a, b, .. } if i.net != NO_NET => {
                let (a, b) = if (a.x, a.y) <= (b.x, b.y) {
                    (a, b)
                } else {
                    (b, a)
                };
                Some((i.net.0, a, b))
            }
            _ => None,
        })
        .collect();
    v.sort_by_key(|(n, a, b)| (*n, a.x, a.y, b.x, b.y));
    v
}

fn off_45(a: Pt, b: Pt) -> bool {
    let (dx, dy) = ((b.x - a.x).abs(), (b.y - a.y).abs());
    // 10 nm = 1000 units
    dx.min(dy).min((dx - dy).abs()) > 1000
}

/// Distance of two segments that do not cross, computed here from the four end points.
fn seg_dist(a: Pt, b: Pt, c: Pt, d: Pt) -> f64 {
    let point = |p: Pt, a: Pt, b: Pt| {
        let (ux, uy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let (vx, vy) = ((p.x - a.x) as f64, (p.y - a.y) as f64);
        let t = ((vx * ux + vy * uy) / (ux * ux + uy * uy)).clamp(0.0, 1.0);
        (vx - t * ux).hypot(vy - t * uy)
    };
    let side = |p: Pt, a: Pt, b: Pt| {
        let v = i128::from(b.x - a.x) * i128::from(p.y - a.y)
            - i128::from(b.y - a.y) * i128::from(p.x - a.x);
        v.signum()
    };
    if side(a, c, d) * side(b, c, d) < 0 && side(c, a, b) * side(d, a, b) < 0 {
        return 0.0;
    }
    point(a, c, d)
        .min(point(b, c, d))
        .min(point(c, a, b))
        .min(point(d, a, b))
}

/// Gloss the pair twice. The rules: the ends stay joined, no track off 45°, no turn above 45°, the members keep the gap
/// (or their ends' distance where that is smaller) and the clearance to `walls`, and the second pass changes nothing,
/// skips nothing and notes nothing. Returns the members' lengths after the first pass (None = unchanged).
fn check(p: &[Pt], n: &[Pt], walls: &[(Pt, Pt)], ctx: &str) -> Option<(f64, f64)> {
    let mut w = World::new(MM);
    add(&mut w, p, 1);
    add(&mut w, n, 2);
    for (a, b) in walls {
        w.insert(track(*a, *b, NetId(9), mil(10.0)));
    }
    let given = |w: &World| -> Vec<ItemId> {
        w.iter()
            .filter(|i| i.net == NetId(1) || i.net == NetId(2))
            .map(|i| i.id)
            .collect()
    };
    let ids = given(&w);
    let r = gloss(&w, &ids);
    assert_eq!(r.skipped, vec![], "{ctx}: first pass skips");
    let changed = r.changed() > 0;
    for id in &r.tx.removed {
        w.remove(*id);
    }
    // the app stores the ends on the file grid of 2.54 nm: every point moves by up to 1.27 nm
    let on_grid = |p: Pt| {
        Pt::new(
            (p.x + 127).div_euclid(254) * 254,
            (p.y + 127).div_euclid(254) * 254,
        )
    };
    for it in &r.tx.added {
        let mut it = it.clone();
        if let Shape::Track { a, b, .. } = &mut it.shape {
            (*a, *b) = (on_grid(*a), on_grid(*b));
        }
        w.insert(it);
    }
    if changed {
        let ends = |m: &[Pt]| (m[0], *m.last().unwrap());
        let dist = |a: Pt, b: Pt| ((a.x - b.x) as f64).hypot((a.y - b.y) as f64);
        let ((ps, pe), (ns, ne)) = (ends(p), ends(n));
        let gap = (mil(10.0) as f64)
            .min(dist(ps, ns) - mil(10.0) as f64)
            .min(dist(pe, ne) - mil(10.0) as f64);
        for (net, s, e) in [(1, ps, pe), (2, ns, ne)] {
            let m: Vec<(Pt, Pt)> =
                r.tx.added
                    .iter()
                    .filter(|i| i.net == NetId(net))
                    .filter_map(|i| match i.shape {
                        Shape::Track { a, b, .. } => Some((a, b)),
                        _ => None,
                    })
                    .collect();
            let (first, last) = (m[0].0, m.last().unwrap().1);
            assert!(
                (first, last) == (s, e) || (first, last) == (e, s),
                "{ctx}: ends moved"
            );
            assert!(m.windows(2).all(|x| x[0].1 == x[1].0), "{ctx}: open member");
            for (a, b) in &m {
                assert!(!off_45(*a, *b), "{ctx}: track off 45°: {a:?} {b:?}");
            }
            for x in m.windows(2) {
                let d = |s: (Pt, Pt)| ((s.1.x - s.0.x) as f64, (s.1.y - s.0.y) as f64);
                let (u, v) = (d(x[0]), d(x[1]));
                let cos = (u.0 * v.0 + u.1 * v.1) / (u.0.hypot(u.1) * v.0.hypot(v.1));
                assert!(cos > 0.7, "{ctx}: turn above 45°: {x:?}");
            }
        }
        let c = copper(&w);
        for (i, x) in c.iter().enumerate() {
            for y in &c[i + 1..] {
                let need = match (x.0, y.0) {
                    (1, 2) => gap,
                    (1 | 2, 9) => mil(10.0) as f64,
                    _ => continue,
                };
                let got = seg_dist(x.1, x.2, y.1, y.2) - mil(10.0) as f64;
                assert!(got >= need - 4.0, "{ctx}: gap {got} < {need}: {x:?} {y:?}");
            }
        }
    }
    let before = copper(&w);
    let r2 = gloss(&w, &given(&w));
    assert_eq!(r2.skipped, vec![], "{ctx}: second pass skips");
    assert_eq!(r2.changed(), 0, "{ctx}: second pass changes");
    assert!(r2.sections.iter().all(|s| s.note.is_none()), "{ctx}");
    assert_eq!(copper(&w), before, "{ctx}");
    changed.then(|| {
        let len = |net| {
            before
                .iter()
                .filter(|t| t.0 == net)
                .map(|t| path_length(&[t.1, t.2]))
                .sum::<f64>()
        };
        (len(1), len(2))
    })
}

// ---- the four reported errors ---------------------------------------------------------------------------------

/// A pair with staggered ends: the first pass makes 45° corner pieces 8.28 mil long at width 10, beside which the
/// neighbouring tracks touch. That is no branch.
#[test]
fn a_second_pass_changes_nothing() {
    let p = pts(&[
        (2000., 2100.),
        (2040., 2060.),
        (2960., 2060.),
        (3000., 2100.),
    ]);
    let n = pts(&[
        (2000., 2000.),
        (2040., 2040.),
        (3020., 2040.),
        (3060., 2000.),
    ]);
    check(&p, &n, &[], "staggered").expect("glossed");
}

/// Both starts level (no mismatch) and wider than the pair: the ends are joined at 45°, not by a slanted piece.
#[test]
fn level_ends_are_joined_at_45_degrees() {
    let p = pts(&[
        (2000., 2050.),
        (2200., 2250.),
        (2800., 2250.),
        (3000., 2050.),
    ]);
    let n = pts(&[
        (2000., 1950.),
        (2220., 2170.),
        (2780., 2170.),
        (3000., 1950.),
    ]);
    check(&p, &n, &[], "level").expect("glossed");
}

/// The middle line between the ends runs at 28°: the pair takes a straight and a diagonal leg.
#[test]
fn ends_off_a_common_45_degree_line_give_no_slanted_track() {
    let p = pts(&[
        (2000., 2050.),
        (2000., 2900.),
        (2750., 2900.),
        (3100., 2550.),
    ]);
    let n = pts(&[
        (2000., 1950.),
        (2100., 1850.),
        (3000., 1850.),
        (3100., 1950.),
        (3100., 2450.),
    ]);
    check(&p, &n, &[], "slanted").expect("glossed");
}

/// Ends exactly at the pair's spacing: the run goes straight into them.
#[test]
fn ends_at_the_final_spacing_are_glossed() {
    let p = pts(&[
        (2000., 2010.),
        (2200., 2010.),
        (2300., 2110.),
        (2700., 2110.),
        (2800., 2010.),
        (3000., 2010.),
    ]);
    let n = pts(&[
        (2000., 1990.),
        (2208., 1990.),
        (2308., 2090.),
        (2692., 2090.),
        (2792., 1990.),
        (3060., 1990.),
    ]);
    let before = path_length(&p) + path_length(&n);
    let (lp, ln) = check(&p, &n, &[], "spaced").expect("glossed");
    assert!(lp + ln < before - mil(100.0) as f64, "{lp} {ln}");
    // level at the far end too: two straight tracks
    let end = |m: &[Pt]| {
        let mut m = m.to_vec();
        m.last_mut().unwrap().x = mil(3000.0);
        m
    };
    let got = check(&end(&p), &end(&n), &[], "spaced, level").expect("glossed");
    assert_eq!(got, (mil(1000.0) as f64, mil(1000.0) as f64));
}

/// A track that ends on the inside of a member is still a branch, also right beside a short corner piece.
#[test]
fn a_real_branch_stays_a_branch() {
    let mut w = World::new(MM);
    let p = pts(&[(0., 0.), (100., 0.), (105.8579, 5.8579), (105.8579, 100.)]);
    let ids = add(&mut w, &p, 1);
    let (secs, skipped) = sections(&w, &ids, true, &|_| false);
    assert_eq!(
        (secs.len(), skipped.len()),
        (1, 0),
        "a corner alone is none"
    );
    for x in [50.0, 90.0] {
        let mut w = w.clone();
        let mut given = ids.clone();
        given.extend(add(&mut w, &pts(&[(x, 0.), (x, -80.)]), 1));
        let (_, skipped) = sections(&w, &given, true, &|_| false);
        assert!(
            skipped.contains(&(ids[0], Skip::Branch)),
            "branch at {x}: {skipped:?}"
        );
    }
}

/// A pair of which one member touches a pad of its net from the side: that track stays, and so does the rest of the
/// pair – the members are not glossed one by one out of the pair.
#[test]
fn a_pair_beside_a_pad_is_not_taken_apart() {
    let mut w = World::new(MM);
    // 45° corner pieces of 8.28 mil; P could go straight between its ends on its own
    let p = pts(&[
        (0., 30.),
        (0., 15.8579),
        (5.8579, 10.),
        (994.1421, 10.),
        (1000., 15.8579),
        (1000., 30.),
    ]);
    let n = pts(&[(0., -10.), (1000., -10.)]);
    let mut ids = add(&mut w, &p, 1);
    ids.extend(add(&mut w, &n, 2));
    let (x, y, h) = (mil(500.), mil(-25.), mil(12.));
    w.insert(Item {
        id: 0,
        net: NetId(2),
        shape: Shape::Poly {
            pts: vec![
                Pt::new(x - h, y - h),
                Pt::new(x + h, y - h),
                Pt::new(x + h, y + h),
                Pt::new(x - h, y + h),
            ],
            r: 0,
            layer: 0,
        },
        locked: true,
    });
    let r = gloss(&w, &ids);
    assert_eq!(r.skipped, vec![(ids[5], Skip::Branch)]);
    assert_eq!(r.changed(), 0);
}

// ---- random end positions -------------------------------------------------------------------------------------

struct Rng(u64);

impl Rng {
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        lo + (self.0 % ((hi - lo) as u64 + 1)) as i64
    }
}

#[test]
fn random_end_positions_keep_the_rules() {
    let mut r = Rng(0x9E37_79B9_7F4A_7C15);
    let (mut glossed, mut total) = (0, 0);
    for case in 0..400 {
        // the spacing of the ends: often exactly the pair's 20 mil, else up to 80
        let spacing = |r: &mut Rng| match r.range(0, 3) {
            0 => 20.0,
            1 => r.range(200, 400) as f64 / 10.0,
            _ => r.range(20, 80) as f64,
        };
        let (d0, d1) = (spacing(&mut r), spacing(&mut r));
        let (x1, y1) = (r.range(600, 1500) as f64, r.range(-300, 300) as f64);
        let y1 = if case % 4 == 0 { 0.0 } else { y1 };
        let stagger = if case % 2 == 0 {
            0.0
        } else {
            r.range(-60, 60) as f64
        };
        // a detour far outside on both sides, 45° corners only
        let h = 200.0 + y1.abs();
        let member = |side: f64, x1: f64| {
            let (s, e) = (side * d0 / 2.0, y1 + side * d1 / 2.0);
            let (a, b) = ((side * h - s).abs(), (side * h - e).abs());
            pts(&[(0.0, s), (a, side * h), (x1 - b, side * h), (x1, e)])
        };
        if x1 - 2.0 * h - y1.abs() - 60.0 < 50.0 {
            continue;
        }
        let (p, n) = (member(1.0, x1), member(-1.0, x1 + stagger));
        // a wall in the middle, across the direct way, in every third case
        let walls: Vec<(Pt, Pt)> = (case % 3 == 0)
            .then(|| {
                let (x, y) = (x1 / 2.0, y1 / 2.0 + r.range(-40, 40) as f64);
                (
                    Pt::new(mil(x), mil(y - 20.0)),
                    Pt::new(mil(x), mil(y + 20.0)),
                )
            })
            .into_iter()
            .collect();
        total += 1;
        let ctx = format!("case {case}: d {d0} {d1}, end {x1} {y1}, stagger {stagger}, {walls:?}");
        glossed += usize::from(check(&p, &n, &walls, &ctx).is_some());
    }
    println!("{glossed} of {total} pairs glossed");
    assert!(
        total > 150 && glossed * 10 >= total * 9,
        "{glossed} of {total}"
    );
}
