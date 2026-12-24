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
