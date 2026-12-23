//! Q-142: Gloss of a differential pair with staggered far-end pads, as measured in RefEDA (reports/refeda-session
//! Item 6g, Q142 scratch board): width 10, gap 10, P ends (2000,2100) / (3000,2100), N ends (2000,2000) / (3060,2000).

use tr_route::diffpair::PairStyle;
use tr_route::gen::MM;
use tr_route::geom::{path_length, Pt, PtExt};
use tr_route::gloss::{gloss_with, GlossSettings};
use tr_route::glosspair::gloss_pair;
use tr_route::item::{ConstClearance, Item, NetId, Shape};
use tr_route::world::World;

fn mil(v: f64) -> i64 {
    (v * MM as f64 * 0.0254).round() as i64
}

fn pts(v: &[(f64, f64)]) -> Vec<Pt> {
    v.iter().map(|p| Pt::new(mil(p.0), mil(p.1))).collect()
}

fn to_mil(v: f64) -> f64 {
    v / (MM as f64 * 0.0254)
}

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

fn before() -> (Vec<Pt>, Vec<Pt>) {
    (
        pts(&[
            (2000.0, 2100.0),
            (2040.0, 2060.0),
            (2960.0, 2060.0),
            (3000.0, 2100.0),
        ]),
        pts(&[
            (2000.0, 2000.0),
            (2040.0, 2040.0),
            (3020.0, 2040.0),
            (3060.0, 2000.0),
        ]),
    )
}

fn mismatch(a: &[Pt], b: &[Pt]) -> f64 {
    to_mil((path_length(a) - path_length(b)).abs())
}

/// Every segment along one of the eight 45° directions, every turn at most 45°, no segment shorter than the
/// 45° miter 2·tan 22.5°·width = 8.284 mil.
fn assert_mitred(m: &[Pt]) {
    for w in m.windows(2) {
        let (dx, dy) = ((w[1].x - w[0].x) as f64, (w[1].y - w[0].y) as f64);
        let k = dy.atan2(dx) / std::f64::consts::FRAC_PI_4;
        assert!((k - k.round()).abs() < 1e-4, "segment off 45°: {w:?}");
        assert!(
            to_mil(dx.hypot(dy)) >= 8.284 - 0.01,
            "segment shorter than the miter: {w:?}"
        );
    }
    for w in m.windows(3) {
        let (ax, ay) = ((w[1].x - w[0].x) as f64, (w[1].y - w[0].y) as f64);
        let (bx, by) = ((w[2].x - w[1].x) as f64, (w[2].y - w[1].y) as f64);
        let c = (ax * bx + ay * by) / (ax.hypot(ay) * bx.hypot(by));
        assert!(
            c >= std::f64::consts::FRAC_1_SQRT_2 - 1e-6,
            "turn sharper than 45°: {w:?}"
        );
    }
}

/// Length (mil) over which a segment of `a` runs parallel to one of `b` at centre distance `pitch` mil.
fn coupled(a: &[Pt], b: &[Pt], pitch: f64) -> f64 {
    let mut sum = 0.0;
    for s in a.windows(2) {
        for t in b.windows(2) {
            let (ux, uy) = ((s[1].x - s[0].x) as f64, (s[1].y - s[0].y) as f64);
            let l = ux.hypot(uy);
            let (ux, uy) = (ux / l, uy / l);
            let (vx, vy) = ((t[1].x - t[0].x) as f64, (t[1].y - t[0].y) as f64);
            if (ux * vy - uy * vx).abs() > 1e-6 * vx.hypot(vy) {
                continue;
            }
            let d = to_mil(((t[0].x - s[0].x) as f64 * uy - (t[0].y - s[0].y) as f64 * ux).abs());
            if (d - pitch).abs() > 0.01 {
                continue;
            }
            let proj = |p: Pt| (p.x - s[0].x) as f64 * ux + (p.y - s[0].y) as f64 * uy;
            let (t0, t1) = (proj(t[0]).min(proj(t[1])), proj(t[0]).max(proj(t[1])));
            sum += to_mil((t1.min(l) - t0.max(0.0)).max(0.0));
        }
    }
    sum
}

/// RefEDA (Item 6g): Gloss of a pair whose far-end pads are staggered by 60 mil keeps the gap (centre distance 20 on the
/// coupled runs), uses only 45° corners with miters of 2·tan 22.5°·width, adds no hairpin or arc, keeps the fixed
/// ends, and brings the mismatch from 60 down to at most one 45° bend-pair residue (RefEDA 16.568 mil).
#[test]
fn a_staggered_pair_is_glossed_into_45_degree_ends_with_one_bend_pair_of_mismatch() {
    let (p, n) = before();
    assert!((mismatch(&p, &n) - 60.0).abs() < 0.01);
    let w = World::new(MM);
    let cp = ConstClearance(mil(10.0));
    let (a, b) = gloss_pair(&w, &cp, &style(), &p, &n, true, 200).expect("pair glossed");
    assert_eq!((a[0], *a.last().unwrap()), (p[0], *p.last().unwrap()));
    assert_eq!((b[0], *b.last().unwrap()), (n[0], *n.last().unwrap()));
    assert_mitred(&a);
    assert_mitred(&b);
    let m = mismatch(&a, &b);
    assert!(m <= 16.568 + 0.01, "mismatch {m} mil");
    // no hairpin: the pair still runs one way – the members' points advance along X (the pads' axis is Y)
    for mm in [&a, &b] {
        assert!(
            mm.windows(2).all(|w| w[1].x >= w[0].x - mil(0.01)),
            "member turns back: {mm:?}"
        );
    }
    let c = coupled(&a, &b, 20.0);
    assert!(c > 900.0, "coupled at pitch 20: {c} mil");
    // left end exactly as RefEDA: straight 34.142 stub out of the pad + one 8.284 miter into the coupled run
    assert!(
        (to_mil(a[0].dist(a[1])) - 34.142).abs() < 0.01
            && (to_mil(a[1].dist(a[2])) - 8.284).abs() < 0.01
    );
    assert!(
        (to_mil(b[0].dist(b[1])) - 34.142).abs() < 0.01
            && (to_mil(b[1].dist(b[2])) - 8.284).abs() < 0.01
    );
    // a second Gloss changes nothing (RefEDA: stable)
    assert!(gloss_pair(&w, &cp, &style(), &a, &b, true, 200).is_none());
}

/// The same through Route › Gloss Selected's engine call: both members selected, one transaction, clean afterwards.
#[test]
fn gloss_selected_takes_the_staggered_pair_as_a_pair() {
    let (p, n) = before();
    let mut w = World::new(MM);
    let mut ids = Vec::new();
    for (path, net) in [(&p, 1u64), (&n, 2u64)] {
        for s in path.windows(2) {
            ids.push(w.insert(Item {
                id: 0,
                net: NetId(net),
                shape: Shape::Track {
                    a: s[0],
                    b: s[1],
                    width: mil(10.0),
                    layer: 0,
                },
                locked: false,
            }));
        }
    }
    let cp = ConstClearance(mil(10.0));
    let st = style();
    let pair_of = |net: NetId, _l: u8| (net == NetId(1) || net == NetId(2)).then_some(st);
    let r = gloss_with(
        &w,
        &cp,
        &ids,
        &GlossSettings::default(),
        &|_| false,
        &|_, _, _| None,
        &pair_of,
    );
    assert_eq!(r.changed(), 2, "{:?}", r.sections);
    assert!(r.sections.iter().all(|s| s.pair), "{:?}", r.sections);
    let len = |net: u64| {
        to_mil(
            r.tx.added
                .iter()
                .filter(|i| i.net == NetId(net))
                .map(|i| match i.shape {
                    Shape::Track { a, b, .. } => a.dist(b),
                    _ => 0.0,
                })
                .sum::<f64>(),
        )
    };
    assert!(
        (len(1) - len(2)).abs() <= 16.568 + 0.01,
        "{} {}",
        len(1),
        len(2)
    );
    assert_eq!(r.tx.removed.len(), ids.len());
}

/// Q-142 on the sample board's geometry (tr-ui route_q142, ui-script q142gloss): pads 1.6 mm apart, width 0.254, gap
/// 0.254, DP_N's far end 1.5 mm beyond DP_P's - the pad offset at one end alone cannot take 1.5 mm, the pair moved
/// sideways uses both ends: mismatch 1.83 mm down to at most one bend-pair residue (0.4208 mm), ends kept, 45° only.
#[test]
fn a_pair_staggered_more_than_its_pad_offset_uses_both_ends() {
    let mm = |v: f64| (v * MM as f64).round() as i64;
    let q = |v: &[(f64, f64)]| {
        v.iter()
            .map(|p| Pt::new(mm(p.0), mm(p.1)))
            .collect::<Vec<_>>()
    };
    let p = q(&[
        (6.4, 8.2),
        (7.4, 8.2),
        (7.7, 7.9),
        (32.0, 7.9),
        (32.3, 8.2),
        (33.0, 8.2),
    ]);
    let n = q(&[(6.4, 6.6), (7.4, 6.6), (8.1, 7.3), (33.8, 7.3), (34.5, 6.6)]);
    let st = PairStyle {
        width: mm(0.254),
        gap: mm(0.254),
        ..style()
    };
    let w = World::new(MM);
    let cp = ConstClearance(mm(0.254));
    let (a, b) = gloss_pair(&w, &cp, &st, &p, &n, true, 200).expect("pair glossed");
    assert_eq!((a[0], *a.last().unwrap()), (p[0], *p.last().unwrap()));
    assert_eq!((b[0], *b.last().unwrap()), (n[0], *n.last().unwrap()));
    let m = (path_length(&a) - path_length(&b)).abs() / MM as f64;
    assert!(m <= 0.4208 + 0.001, "mismatch {m} mm: {a:?} {b:?}");
    for w in a.windows(2).chain(b.windows(2)) {
        let (dx, dy) = ((w[1].x - w[0].x) as f64, (w[1].y - w[0].y) as f64);
        let k = dy.atan2(dx) / std::f64::consts::FRAC_PI_4;
        assert!((k - k.round()).abs() < 1e-4, "segment off 45°: {w:?}");
    }
}
