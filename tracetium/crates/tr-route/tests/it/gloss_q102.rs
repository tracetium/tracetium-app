//! Q-102 additions to gloss / retrace (DESIGN.md §3.104): pair mode, Hugging Style Rounded, Pad Entry Stability.

use tr_route::diffpair::{offset_path, PairStyle};
use tr_route::gen::MM;
use tr_route::geom::{path_length, Pt};
use tr_route::gloss::{gloss_with, retrace_with, GlossSettings, PadEntry, WidthTarget};
use tr_route::item::{collides, ConstClearance, Item, ItemId, NetId, Shape};
use tr_route::router::Transaction;
use tr_route::world::World;

const CL: i64 = MM / 8;
const W: i64 = MM / 5;

fn track(a: Pt, b: Pt, net: u64, width: i64) -> Item {
    Item {
        id: 0,
        net: NetId(net),
        shape: Shape::Track {
            a,
            b,
            width,
            layer: 0,
        },
        locked: false,
    }
}

fn chain(w: &mut World, pts: &[Pt], net: u64, width: i64) -> Vec<ItemId> {
    pts.windows(2)
        .map(|p| w.insert(track(p[0], p[1], net, width)))
        .collect()
}

fn pts(v: &[(i64, i64)]) -> Vec<Pt> {
    v.iter().map(|p| Pt::new(p.0, p.1)).collect()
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

fn no_pair(_: NetId) -> bool {
    false
}

fn style() -> PairStyle {
    PairStyle {
        net_p: NetId(1),
        net_n: NetId(2),
        width: W,
        gap: MM / 4,
        layer: 0,
        max_uncoupled: 0,
    }
}

fn net_len(w: &World, net: u64) -> f64 {
    w.iter()
        .filter(|i| i.net == NetId(net))
        .map(|i| match i.shape {
            Shape::Track { a, b, .. } => path_length(&[a, b]),
            _ => 0.0,
        })
        .sum()
}

/// Both members of a pair detour selected: glossed TOGETHER – both shorter, the fixed ends stay, the members keep the
/// pair's pitch on the new straight part, nothing violates. One member selected alone: glossed single-ended (no skip).
#[test]
fn a_pair_detour_is_glossed_as_a_pair() {
    let cp = ConstClearance(CL);
    let st = style();
    let centre = pts(&[
        (0, 0),
        (2 * MM, 0),
        (4 * MM, 2 * MM),
        (8 * MM, 2 * MM),
        (10 * MM, 0),
        (12 * MM, 0),
    ]);
    let off = st.member_offset();
    let p = offset_path(&centre, off);
    let n = offset_path(&centre, -off);
    let mut w = World::new(MM);
    let ip = chain(&mut w, &p, 1, W);
    let inn = chain(&mut w, &n, 2, W);
    let pair_of = |net: NetId, _l: u8| (net == NetId(1) || net == NetId(2)).then_some(st);
    let mut given = ip[1..4].to_vec();
    given.extend_from_slice(&inn[1..4]);
    let (lp, ln) = (net_len(&w, 1), net_len(&w, 2));
    let r = gloss_with(
        &w,
        &cp,
        &given,
        &GlossSettings::default(),
        &no_pair,
        &|_, _, _| None,
        &pair_of,
    );
    assert_eq!(r.changed(), 2, "{:?}", r.sections);
    assert!(r.sections.iter().all(|s| s.pair && s.changed));
    let after = apply(&w, &r.tx);
    assert_eq!(violations(&after, &cp), 0);
    assert!(net_len(&after, 1) < lp - MM as f64 && net_len(&after, 2) < ln - MM as f64);
    // the lead-in tracks (not given) are untouched
    for id in [ip[0], ip[4], inn[0], inn[4]] {
        assert_eq!(after.get(id), w.get(id));
    }
    // on the straight middle the members are a pitch (+ the 2 nm member margin) apart
    let mid = |net: u64| {
        after
            .iter()
            .filter(|i| i.net == NetId(net))
            .filter_map(|i| match i.shape {
                Shape::Track { a, b, .. } if a.y == b.y && (a.x - b.x).abs() > 4 * MM => Some(a.y),
                _ => None,
            })
            .next()
            .expect("a long straight member piece")
    };
    let pitch = (mid(1) - mid(2)).abs();
    assert!((pitch - st.pitch()).abs() <= 1000, "pitch {pitch}");
    // one member alone: single-ended gloss, not skipped
    let one = gloss_with(
        &w,
        &cp,
        &ip[1..4],
        &GlossSettings::default(),
        &no_pair,
        &|_, _, _| None,
        &pair_of,
    );
    assert!(one.skipped.is_empty());
    assert!(one.sections.iter().all(|s| !s.pair));
}

/// Pair retrace: the centre line stays, the members get the new gap; the fixed ends stay where they were.
#[test]
fn a_pair_retrace_sets_the_new_gap() {
    let cp = ConstClearance(CL);
    let st = style();
    let centre = pts(&[(0, 0), (4 * MM, 0), (6 * MM, 2 * MM), (12 * MM, 2 * MM)]);
    let off = st.member_offset();
    let p = offset_path(&centre, off);
    let n = offset_path(&centre, -off);
    let mut w = World::new(MM);
    let ip = chain(&mut w, &p, 1, W);
    let inn = chain(&mut w, &n, 2, W);
    let wide = PairStyle { gap: MM / 2, ..st };
    let pair_for = |net: NetId, _l: u8| (net == NetId(1) || net == NetId(2)).then_some(wide);
    let width_for = |_: NetId, _: u8, _: i64| {
        Some(WidthTarget {
            min: MM / 10,
            target: W,
        })
    };
    let mut given = ip.clone();
    given.extend_from_slice(&inn);
    let r = retrace_with(&w, &cp, &given, &width_for, &no_pair, false, &pair_for);
    assert_eq!(r.changed(), 2, "{:?}", r.sections);
    let after = apply(&w, &r.tx);
    assert_eq!(violations(&after, &cp), 0);
    // the members are now the wider pitch apart along the centre line's first leg
    let ys = |net: u64| -> Vec<i64> {
        after
            .iter()
            .filter(|i| i.net == NetId(net))
            .filter_map(|i| match i.shape {
                Shape::Track { a, b, .. } if a.y == b.y && (a.x - b.x).abs() > 2 * MM => Some(a.y),
                _ => None,
            })
            .collect()
    };
    let (yp, yn) = (ys(1), ys(2));
    assert!(!yp.is_empty() && !yn.is_empty());
    assert!(yp.iter().any(|a| yn
        .iter()
        .any(|b| ((a - b).abs() - wide.pitch()).abs() <= 1000)));
    // a pair whose members are not zipped (different corner counts – a 1 nm kink would not count) keeps its copper
    // with a note
    let mut w2 = World::new(MM);
    let a = chain(
        &mut w2,
        &pts(&[(0, off as i64), (12 * MM, off as i64)]),
        1,
        W,
    );
    let b = chain(
        &mut w2,
        &pts(&[
            (0, -(off as i64)),
            (6 * MM, -(off as i64)),
            (12 * MM, -(off as i64) - MM / 10),
        ]),
        2,
        W,
    );
    let mut g2 = a.clone();
    g2.extend_from_slice(&b);
    let r2 = retrace_with(&w2, &cp, &g2, &width_for, &no_pair, false, &pair_for);
    assert_eq!(r2.changed(), 0);
    assert!(r2.sections.iter().all(|s| s.note.is_some()));
}

/// Hugging Style Rounded: the corners of the glossed section become tangent arcs (exported in `tx.arcs`), the result
/// stays clean; also a section gloss cannot shorten gets its corners rounded.
#[test]
fn rounded_hugging_rounds_the_corners() {
    let cp = ConstClearance(CL);
    let mut w = World::new(MM);
    // an L: gloss cannot make it shorter (the corner is the shortest 45° path's corner)
    let ids = chain(
        &mut w,
        &pts(&[(0, 0), (6 * MM, 0), (10 * MM, 4 * MM)]),
        1,
        W,
    );
    let plain = gloss_with(
        &w,
        &cp,
        &ids,
        &GlossSettings::default(),
        &no_pair,
        &|_, _, _| None,
        &|_, _| None,
    );
    assert_eq!(plain.changed(), 0);
    let s = GlossSettings {
        rounded: true,
        ..GlossSettings::default()
    };
    let r = gloss_with(&w, &cp, &ids, &s, &no_pair, &|_, _, _| None, &|_, _| None);
    assert_eq!(r.changed(), 1);
    assert_eq!(r.tx.arcs.len(), 1);
    assert_eq!(r.sections[0].arcs, 1);
    for a in &r.tx.arcs {
        assert_eq!(a.arc.radius, 2 * W);
        assert_eq!(a.width, W);
    }
    let after = apply(&w, &r.tx);
    assert_eq!(violations(&after, &cp), 0);
    // the ends stay
    let ends: Vec<Pt> =
        r.tx.added
            .iter()
            .flat_map(|i| match i.shape {
                Shape::Track { a, b, .. } => vec![a, b],
                _ => vec![],
            })
            .collect();
    assert!(ends.contains(&Pt::new(0, 0)) && ends.contains(&Pt::new(10 * MM, 4 * MM)));
}

/// Pad Entry Stability: a route that leaves a pad centre along the pad's axis and then detours – stability 0 lets
/// gloss shorten the entry segment, stability 10 keeps the whole entry segment.
#[test]
fn pad_entry_stability_keeps_a_centred_entry() {
    let cp = ConstClearance(CL);
    let mut w = World::new(MM);
    let ids = chain(
        &mut w,
        &pts(&[
            (0, 0),
            (3 * MM, 0),
            (3 * MM, 3 * MM),
            (8 * MM, 3 * MM),
            (8 * MM, 6 * MM),
        ]),
        1,
        W,
    );
    let entry = |p: Pt, _n: NetId, _l: u8| {
        (p == Pt::new(0, 0)).then_some(PadEntry {
            centre: Pt::new(0, 0),
            angle: 0.0,
        })
    };
    let first_piece = |r: &tr_route::gloss::GlossResult| -> (Pt, Pt) {
        r.tx.added
            .iter()
            .find_map(|i| match i.shape {
                Shape::Track { a, b, .. } if a == Pt::new(0, 0) => Some((a, b)),
                Shape::Track { a, b, .. } if b == Pt::new(0, 0) => Some((b, a)),
                _ => None,
            })
            .expect("a piece at the pad")
    };
    let off = gloss_with(
        &w,
        &cp,
        &ids,
        &GlossSettings::default(),
        &no_pair,
        &entry,
        &|_, _| None,
    );
    assert_eq!(off.changed(), 1);
    let (_, b0) = first_piece(&off);
    assert_eq!(
        b0,
        Pt::new(2 * MM, 0),
        "stability 0: the entry is cut short"
    );
    let s = GlossSettings {
        entry_stability: 10,
        ..GlossSettings::default()
    };
    let on = gloss_with(&w, &cp, &ids, &s, &no_pair, &entry, &|_, _| None);
    assert_eq!(on.changed(), 1);
    let (_, b1) = first_piece(&on);
    assert_eq!(b1, Pt::new(3 * MM, 0), "stability 10 keeps the whole entry");
    let after = apply(&w, &on.tx);
    assert_eq!(violations(&after, &cp), 0);
    // members of a pair never collide with each other after a pair gloss (sanity of `collides`)
    let a = track(Pt::new(0, 0), Pt::new(MM, 0), 1, W);
    let b = track(Pt::new(0, MM), Pt::new(MM, MM), 2, W);
    assert!(!collides(&a, &b, &cp));
}
