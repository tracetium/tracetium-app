use super::boards::*;
use std::collections::BTreeSet;
use tr_fanout::unroute::{find, Scope};
use tr_model::{Board, BoardBuilder, Layer, ObjectId, Point, Side, TrackId};

struct Net {
    board: Board,
    /// Objects by name.
    ids: std::collections::BTreeMap<&'static str, ObjectId>,
}

/// Three pads A1, B1, C1 of one net: A1 – t1 – via – t2 (bottom) – via2 – t3 – B1, and C1 – t4 onto the middle of t3's
/// neighbour t5, a second net with one track, a component track, copper without a net and a pour.
fn sample() -> Net {
    let mut b = board(&FINE);
    let mut ids = std::collections::BTreeMap::new();
    for (name, x, y) in [("A", 5.0, 5.0), ("B", 25.0, 5.0), ("C", 15.0, 15.0)] {
        let c = Placer::new(&mut b, name, at(x, y), 0.0, Side::Top);
        c.pad(&mut b, "1", 0.0, 0.0, (1.0, 1.0), Some("SIG"));
        c.pad(&mut b, "2", 0.0, 3.0, (1.0, 1.0), Some("GND"));
        ids.insert(name, ObjectId::from(c.id));
    }
    let sig = b.net("SIG");
    let gnd = b.net("GND");
    let w = um(200.0);
    let mut t = |b: &mut BoardBuilder, name, l, p: Point, q: Point, n| {
        ids.insert(name, b.add_track(Layer::Copper(l), p, q, w, n).into());
    };
    t(&mut b, "t1", 0, at(5.0, 5.0), at(8.0, 5.0), Some(sig));
    t(&mut b, "t2", 3, at(8.0, 5.0), at(12.0, 5.0), Some(sig));
    t(&mut b, "t3", 0, at(12.0, 5.0), at(15.0, 5.0), Some(sig));
    t(&mut b, "t5", 0, at(15.0, 5.0), at(25.0, 5.0), Some(sig));
    t(&mut b, "t4", 0, at(15.0, 15.0), at(15.0, 5.0), Some(sig));
    t(&mut b, "g1", 0, at(5.0, 8.0), at(25.0, 8.0), Some(gnd));
    t(&mut b, "bare", 0, at(30.0, 30.0), at(35.0, 30.0), None);
    let v1 = b.add_via(at(8.0, 5.0), um(450.0), um(200.0), Some(sig));
    let v2 = b.add_via(at(12.0, 5.0), um(450.0), um(200.0), Some(sig));
    ids.insert("v1", v1.into());
    ids.insert("v2", v2.into());
    b.add_polygon(
        "GND",
        Layer::Copper(1),
        tr_model::Contour::rect(tr_model::Rect::new(at(1.0, 1.0), at(39.0, 39.0))),
        Some(gnd),
        Default::default(),
    );
    Net {
        board: b.build(),
        ids,
    }
}

impl Net {
    fn set(&self, names: &str) -> Vec<ObjectId> {
        let mut v: Vec<ObjectId> = names.split_whitespace().map(|n| self.ids[n]).collect();
        v.sort();
        v
    }
}

#[test]
fn all_takes_routing_with_a_net_only() {
    let s = sample();
    let f = find(&s.board, &Scope::All);
    assert_eq!(f.remove, s.set("t1 t2 t3 t4 t5 g1 v1 v2"));
    assert!(f.locked.is_empty());
}

#[test]
fn a_net_takes_only_its_own_copper() {
    let s = sample();
    let gnd = s
        .board
        .pads()
        .iter()
        .find(|p| p.name == "2")
        .unwrap()
        .net
        .unwrap();
    assert_eq!(
        find(&s.board, &Scope::Nets(BTreeSet::from([gnd]))).remove,
        s.set("g1")
    );
}

#[test]
fn a_connection_ends_at_pads_and_branches() {
    let s = sample();
    let of = |n: &str| find(&s.board, &Scope::Connections(s.set(n))).remove;
    // across two vias, from any piece of it
    for n in ["t1", "t2", "t3", "v1", "v2"] {
        assert_eq!(of(n), s.set("t1 t2 t3 v1 v2"), "{n}");
    }
    assert_eq!(of("t5"), s.set("t5"));
    assert_eq!(of("t4"), s.set("t4"));
    // a pad or copper without a net is no routing
    assert!(of("bare").is_empty());
}

#[test]
fn a_track_with_a_branch_on_its_middle_stays_unless_picked() {
    let mut b = board(&FINE);
    let n = b.net("N");
    let mut t = |x0, y0, x1, y1| -> ObjectId {
        b.add_track(Layer::Copper(0), at(x0, y0), at(x1, y1), um(200.0), Some(n))
            .into()
    };
    let a = t(5.0, 5.0, 10.0, 5.0);
    let trunk = t(10.0, 5.0, 20.0, 5.0);
    let branch = t(15.0, 5.0, 15.0, 10.0);
    let b = b.build();
    assert_eq!(find(&b, &Scope::Connections(vec![a])).remove, vec![a]);
    assert_eq!(
        find(&b, &Scope::Connections(vec![branch])).remove,
        vec![branch]
    );
    assert!(find(&b, &Scope::Connections(vec![trunk]))
        .remove
        .contains(&trunk));
}

#[test]
fn a_component_loses_the_connections_of_its_pads() {
    let s = sample();
    let a = tr_model::ComponentId(s.ids["A"].0);
    let f = find(&s.board, &Scope::Components(BTreeSet::from([a])));
    assert_eq!(f.remove, s.set("t1 t2 t3 v1 v2 g1"));
}

#[test]
fn locked_pieces_stay_and_are_named() {
    let s = sample();
    let mut b = BoardBuilder::from_board(s.board.clone());
    b.track_mut(TrackId(s.ids["t2"].0)).unwrap().flags.locked = true;
    let b = b.build();
    let f = find(&b, &Scope::Connections(s.set("t1")));
    assert_eq!(f.locked, s.set("t2"));
    assert_eq!(f.remove, s.set("t1 t3 v1 v2"));
}

/// Tracks of `width` µm through `points` between a pad of A at the first and one of B at the last point.
fn chain(points: &[(f64, f64)], width: f64) -> (Board, Vec<ObjectId>, tr_model::ComponentId) {
    let mut b = board(&FINE);
    let ends = [("A", points[0]), ("B", points[points.len() - 1])];
    let parts = ends.map(|(name, (x, y))| {
        let c = Placer::new(&mut b, name, at(x, y), 0.0, Side::Top);
        c.pad(&mut b, "1", 0.0, 0.0, (1.0, 1.0), Some("N"));
        c.id
    });
    let n = b.net("N");
    let steps = points.windows(2).map(|w| {
        let (p, q) = (at(w[0].0, w[0].1), at(w[1].0, w[1].1));
        ObjectId::from(b.add_track(Layer::Copper(0), p, q, um(width), Some(n)))
    });
    let ids = steps.collect();
    (b.build(), ids, parts[0])
}

/// Every piece picked alone, and the component at the start, give the whole chain.
fn all_of(points: &[(f64, f64)], width: f64, what: &str) {
    let (b, ids, part) = chain(points, width);
    for (i, s) in ids.iter().enumerate() {
        let f = find(&b, &Scope::Connections(vec![*s]));
        assert_eq!(f.remove, ids, "{what}: piece {i}");
    }
    let f = find(&b, &Scope::Components(BTreeSet::from([part])));
    assert_eq!(f.remove, ids, "{what}: component");
}

/// A track with a jog of `j` mm in it, in four shapes.
fn jogs(j: f64) {
    let slant = [
        (5.0, 5.0),
        (10.0, 5.0),
        (10.0 + j, 5.0 + j),
        (15.0, 5.0 + j),
    ];
    all_of(&slant, 250.0, &format!("slant {j}"));
    let step = [(5.0, 5.0), (10.0, 5.0), (10.0, 5.0 + j), (15.0, 5.0 + j)];
    all_of(&step, 250.0, &format!("step {j}"));
    let corner = [
        (5.0, 5.0),
        (10.0, 5.0),
        (10.0 + j, 5.0 + j),
        (10.0 + j, 15.0),
    ];
    all_of(&corner, 250.0, &format!("corner {j}"));
    // the last piece leads into the middle of the pad
    let pad = [
        (5.0, 5.0),
        (10.0, 5.0),
        (15.0 - j, 5.0),
        (15.0, 5.0 + j / 2.0),
    ];
    all_of(&pad, 250.0, &format!("pad {j}"));
}

#[test]
fn a_jog_shorter_than_the_track_is_wide_does_not_end_the_connection() {
    for j in [1.0, 0.3, 0.2, 0.1, 0.05, 0.01] {
        jogs(j);
    }
}

/// Review tracetium-app#242 r1-4: 0.000508 mm is a jog of 0.02 mil per axis, 0.00000254 mm one step of the board file,
/// 0.00000002 mm two steps of a coordinate.
#[test]
fn a_jog_far_below_a_micrometre_does_not_end_the_connection() {
    for j in [0.001, 0.000508, 0.0001, 0.00000254, 0.00000002] {
        jogs(j);
    }
}

/// Review tracetium-app#242 r1-1: a track of net B that meets the end of a track of net A is a short, not a part of
/// the connection of A.
#[test]
fn a_short_to_another_net_does_not_carry_the_connection_on() {
    let mut b = board(&FINE);
    let c = Placer::new(&mut b, "A", at(5.0, 5.0), 0.0, Side::Top);
    c.pad(&mut b, "1", 0.0, 0.0, (1.0, 1.0), Some("A"));
    let (na, nb) = (b.net("A"), b.net("B"));
    let w = um(200.0);
    let top = Layer::Copper(0);
    let own: ObjectId = b
        .add_track(top, at(5.0, 5.0), at(10.0, 5.0), w, Some(na))
        .into();
    let foreign: ObjectId = b
        .add_track(top, at(10.0, 5.0), at(15.0, 5.0), w, Some(nb))
        .into();
    let next: ObjectId = b
        .add_track(top, at(15.0, 5.0), at(15.0, 9.0), w, Some(nb))
        .into();
    let b = b.build();
    let of = |seed: ObjectId| find(&b, &Scope::Connections(vec![seed])).remove;
    assert_eq!(of(own), [own]);
    assert_eq!(of(foreign), [foreign, next]);
    let part = find(&b, &Scope::Components(BTreeSet::from([c.id])));
    assert_eq!(part.remove, [own]);
}

#[test]
fn an_arc_drawn_as_short_tracks_is_one_connection() {
    for (radius, step) in [(1.0, 6.0f64), (1.0, 3.0), (0.5, 5.0), (3.0, 1.0)] {
        let mut points = vec![(20.0 + radius, 5.0)];
        for k in 0..=(180.0 / step) as i32 {
            let a = (k as f64 * step).to_radians();
            points.push((20.0 + radius * a.cos(), 20.0 + radius * a.sin()));
        }
        points.push((20.0 - radius, 5.0));
        all_of(&points, 250.0, &format!("radius {radius}, {step} degrees"));
    }
}

#[test]
fn a_branch_at_a_short_piece_still_ends_the_connection() {
    for j in [0.3, 0.1, 0.05] {
        // the branch starts at either end of the jog or on its middle
        for along in [0.0, 0.5, 1.0] {
            let points = [
                (5.0, 5.0),
                (10.0, 5.0),
                (10.0 + j, 5.0 + j),
                (15.0, 5.0 + j),
            ];
            let (b, ids, _) = chain(&points, 250.0);
            let mut b = BoardBuilder::from_board(b);
            let n = b.net("N");
            let p = at(10.0 + j * along, 5.0 + j * along);
            let q = at(10.0 + j * along, 12.0);
            let branch = b.add_track(Layer::Copper(0), p, q, um(250.0), Some(n));
            let b = b.build();
            let first = find(&b, &Scope::Connections(vec![ids[0]])).remove;
            let last = find(&b, &Scope::Connections(vec![ids[2]])).remove;
            assert!(!first.contains(&ids[2]), "{j} {along}: {first:?}");
            assert!(!last.contains(&ids[0]), "{j} {along}: {last:?}");
            for f in [first, last] {
                assert!(!f.contains(&branch.into()), "{j} {along}: {f:?}");
            }
        }
    }
}

#[test]
fn a_via_is_passed_on_one_layer_and_with_short_tracks_at_it() {
    for (layer, j) in [(0, 1.0), (0, 0.1), (3, 1.0), (3, 0.1), (3, 0.05)] {
        let mut b = board(&FINE);
        let n = b.net("N");
        let mut t = |l, x0, x1, y0, y1| -> ObjectId {
            let (p, q) = (at(x0, y0), at(x1, y1));
            b.add_track(Layer::Copper(l), p, q, um(200.0), Some(n))
                .into()
        };
        let mut all = vec![
            t(0, 5.0, 10.0 - j, 5.0, 5.0),
            t(0, 10.0 - j, 10.0, 5.0, 5.0),
            t(layer, 10.0, 10.0, 5.0, 5.0 + j),
            t(layer, 10.0, 15.0, 5.0 + j, 5.0 + j),
        ];
        all.push(
            b.add_via(at(10.0, 5.0), um(450.0), um(200.0), Some(n))
                .into(),
        );
        let third = b.add_track(
            Layer::Copper(1),
            at(10.0, 5.0),
            at(5.0, 9.0),
            um(200.0),
            Some(n),
        );
        let branched = b.build();
        let mut b = BoardBuilder::from_board(branched.clone());
        b.remove(third);
        let b = b.build();
        all.sort();
        for s in &all {
            let f = find(&b, &Scope::Connections(vec![*s]));
            assert_eq!(f.remove, all, "layer {layer}, {j}: {s:?}");
        }
        // a third connection at the via ends all of them there
        let f = find(&branched, &Scope::Connections(vec![all[0]]));
        assert_eq!(f.remove.len(), 2, "layer {layer}, {j}: {f:?}");
    }
}

#[test]
fn short_pieces_inside_a_pad_do_not_lead_into_the_next_connection() {
    let mut b = board(&FINE);
    let c = Placer::new(&mut b, "A", at(10.0, 10.0), 0.0, Side::Top);
    c.pad(&mut b, "1", 0.0, 0.0, (1.0, 1.0), Some("N"));
    let n = b.net("N");
    let mut t = |x0, y0, x1, y1| -> ObjectId {
        b.add_track(Layer::Copper(0), at(x0, y0), at(x1, y1), um(250.0), Some(n))
            .into()
    };
    // left and right, each with a piece from the edge of the pad to its middle
    let left = vec![t(5.0, 10.0, 9.6, 10.0), t(9.6, 10.0, 10.0, 10.0)];
    let right = vec![t(15.0, 10.0, 10.4, 10.0), t(10.4, 10.0, 10.0, 10.0)];
    let b = b.build();
    for side in [left, right] {
        for s in &side {
            assert_eq!(find(&b, &Scope::Connections(vec![*s])).remove, side);
        }
    }
}
