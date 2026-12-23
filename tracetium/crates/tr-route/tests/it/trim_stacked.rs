//! Q-178: `model::trim_stacked` – new copper never lies on top of a board track of its own net.
use tr_model::units::{mm, Point};
use tr_model::{BoardBuilder, Layer, ObjectId};
use tr_route::model::{trim_stacked, ModelEdit, NewCopper};

fn p(x: f64, y: f64) -> Point {
    Point::new(mm(x), mm(y))
}

fn track(a: (f64, f64), b: (f64, f64), w: f64, net: tr_model::NetId, layer: u8) -> NewCopper {
    NewCopper::Track {
        layer,
        start: p(a.0, a.1),
        end: p(b.0, b.1),
        width: mm(w),
        net: Some(net),
    }
}

fn ends(c: &NewCopper) -> ((i64, i64), (i64, i64), i64) {
    match c {
        NewCopper::Track {
            start, end, width, ..
        } => ((start.x, start.y), (end.x, end.y), *width),
        _ => panic!("not a track"),
    }
}

fn mmx(v: f64) -> i64 {
    mm(v)
}

/// The board: SIG from (0, 0) to (10, 0) mm, 0.25 mm wide, on the top layer; GND on the same line further right.
fn board() -> (tr_model::Board, tr_model::NetId, tr_model::NetId, ObjectId) {
    let mut b = BoardBuilder::new(2, 0);
    let sig = b.net("SIG");
    let gnd = b.net("GND");
    let id = b.add_track(
        Layer::Copper(0),
        p(0.0, 0.0),
        p(10.0, 0.0),
        mm(0.25),
        Some(sig),
    );
    b.add_track(
        Layer::Copper(0),
        p(20.0, 0.0),
        p(30.0, 0.0),
        mm(0.25),
        Some(gnd),
    );
    (b.build(), sig, gnd, ObjectId::from(id))
}

#[test]
fn the_stretch_an_old_track_of_the_net_covers_is_not_placed_again() {
    let (b, sig, gnd, _) = board();
    let mut e = ModelEdit {
        removed: vec![],
        added: vec![
            // along it and past its end
            track((2.0, 0.0), (14.0, 0.0), 0.25, sig, 0),
            // back over it, past its start
            track((8.0, 0.0), (-3.0, 0.0), 0.2, sig, 0),
            // wholly on it
            track((1.0, 0.0), (9.0, 0.0), 0.25, sig, 0),
            // other layer, other net, off the line: untouched
            track((1.0, 0.0), (9.0, 0.0), 0.25, sig, 1),
            track((1.0, 0.0), (9.0, 0.0), 0.25, gnd, 0),
            track((1.0, 0.5), (9.0, 0.5), 0.25, sig, 0),
            // a via is kept as it is
            NewCopper::Via {
                position: p(14.0, 0.0),
                diameter: mm(0.6),
                hole: mm(0.3),
                from: 0,
                to: 1,
                net: Some(sig),
                replaces: None,
            },
            // behind the lead (e.g. a piece loop removal added back): not looked at
            track((1.0, 0.0), (9.0, 0.0), 0.25, sig, 0),
        ],
    };
    let from = trim_stacked(&mut e, &b, 7, &|_| true).from;
    assert_eq!(from, [0, 1, 3, 4, 5, 6]);
    assert_eq!(e.added.len(), 7);
    assert_eq!(
        ends(&e.added[0]),
        ((mmx(10.0), 0), (mmx(14.0), 0), mm(0.25))
    );
    assert_eq!(ends(&e.added[1]), ((0, 0), (mmx(-3.0), 0), mm(0.2)));
    assert_eq!(ends(&e.added[2]).0, (mmx(1.0), 0));
    assert!(matches!(e.added[5], NewCopper::Via { .. }));
    assert_eq!(ends(&e.added[6]).0, (mmx(1.0), 0), "behind the lead");
    assert!(e.removed.is_empty());
}

#[test]
fn a_route_through_the_middle_keeps_both_outer_pieces_and_cuts_at_the_old_ends() {
    let (b, sig, _, _) = board();
    let mut e = ModelEdit {
        removed: vec![],
        added: vec![track((-2.0, 0.0), (12.0, 0.0), 0.25, sig, 0)],
    };
    let from = trim_stacked(&mut e, &b, 1, &|_| true).from;
    assert_eq!(from, [0, 0]);
    assert_eq!(ends(&e.added[0]), ((mmx(-2.0), 0), (0, 0), mm(0.25)));
    assert_eq!(
        ends(&e.added[1]),
        ((mmx(10.0), 0), (mmx(12.0), 0), mm(0.25))
    );
}

#[test]
fn a_wider_new_track_cuts_the_old_one_when_it_may_and_is_trimmed_when_it_may_not() {
    let (b, sig, _, old) = board();
    let mut e = ModelEdit {
        removed: vec![],
        added: vec![track((3.0, 0.0), (7.0, 0.0), 0.5, sig, 0)],
    };
    let from = trim_stacked(&mut e, &b, 1, &|_| true).from;
    assert_eq!(from, [0]);
    assert_eq!(e.removed, [old]);
    assert_eq!(ends(&e.added[0]), ((mmx(3.0), 0), (mmx(7.0), 0), mm(0.5)));
    assert_eq!(ends(&e.added[1]), ((0, 0), (mmx(3.0), 0), mm(0.25)));
    assert_eq!(ends(&e.added[2]), ((mmx(7.0), 0), (mmx(10.0), 0), mm(0.25)));
    // the old track cannot be removed (part of a component, a pour …): the new copper is trimmed instead
    let mut e = ModelEdit {
        removed: vec![],
        added: vec![track((3.0, 0.0), (7.0, 0.0), 0.5, sig, 0)],
    };
    let from = trim_stacked(&mut e, &b, 1, &|_| false).from;
    assert!(from.is_empty());
    assert!(e.added.is_empty() && e.removed.is_empty());
}

#[test]
fn an_old_track_the_edit_already_removes_does_not_count() {
    let (b, sig, _, old) = board();
    let mut e = ModelEdit {
        removed: vec![old],
        added: vec![track((1.0, 0.0), (9.0, 0.0), 0.25, sig, 0)],
    };
    assert_eq!(trim_stacked(&mut e, &b, 1, &|_| true).from, [0]);
    assert_eq!(ends(&e.added[0]), ((mmx(1.0), 0), (mmx(9.0), 0), mm(0.25)));
}

#[test]
fn every_stretch_left_out_is_returned_with_the_track_that_covers_it() {
    let (b, sig, _, old) = board();
    let mut e = ModelEdit {
        removed: vec![],
        added: vec![track((-2.0, 0.0), (4.0, 0.0), 0.25, sig, 0)],
    };
    let t = trim_stacked(&mut e, &b, 1, &|_| true);
    assert_eq!(t.from, [0]);
    assert_eq!(ends(&e.added[0]), ((mmx(-2.0), 0), (0, 0), mm(0.25)));
    assert_eq!(t.covered.len(), 1);
    assert_eq!(t.covered[0].0, old);
    assert_eq!(ends(&t.covered[0].1), ((0, 0), (mmx(4.0), 0), mm(0.25)));
}
