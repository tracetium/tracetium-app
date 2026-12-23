//! Q-129: HugNPush for dragged vias and via pairs (the via pair of a differential pair moves like one via), and the
//! Hugging Style while sliding (45 Degree / Mixed / Rounded) on the copper a drag pushes.

use tr_route::drag::{drag_pair_via, drag_via, DragSession, DragSettings, DragTarget, Hugging};
use tr_route::gen::MM;
use tr_route::geom::{Pt, PtExt};
use tr_route::item::{ConstClearance, Item, ItemId, NetId, Shape};
use tr_route::router::RouteMode;
use tr_route::world::World;

const W: i64 = MM / 5;
const CL: i64 = MM / 8;
const D: i64 = MM / 2;

fn track(a: Pt, b: Pt, net: u64) -> Item {
    Item {
        id: 0,
        net: NetId(net),
        shape: Shape::Track {
            a,
            b,
            width: W,
            layer: 0,
        },
        locked: false,
    }
}

fn via(p: Pt, net: u64, locked: bool) -> Item {
    Item {
        id: 0,
        net: NetId(net),
        shape: Shape::Via {
            p,
            diameter: D,
            layers: (0, 1),
        },
        locked,
    }
}

/// A free track of net 3 at y = 3 mm between two locked vias of its net, and below it the via pair of nets 1 / 2
/// (x = 5 / 6 mm, y = 0) with a stub each coming up from y = −5 mm.
fn board() -> (World, ItemId, ItemId, ItemId) {
    let mut w = World::new(MM);
    let obstacle = w.insert(track(Pt::new(0, 3 * MM), Pt::new(11 * MM, 3 * MM), 3));
    for x in [0, 11 * MM] {
        w.insert(via(Pt::new(x, 3 * MM), 3, true));
    }
    let a = w.insert(via(Pt::new(5 * MM, 0), 1, false));
    let b = w.insert(via(Pt::new(6 * MM, 0), 2, false));
    w.insert(track(Pt::new(5 * MM, -5 * MM), Pt::new(5 * MM, 0), 1));
    w.insert(track(Pt::new(6 * MM, -5 * MM), Pt::new(6 * MM, 0), 2));
    (w, a, b, obstacle)
}

fn settings(mode: RouteMode) -> DragSettings {
    DragSettings {
        mode,
        ..DragSettings::default()
    }
}

/// First contact of the vias with the obstacle: via centre y = 3 mm − (½ diameter + clearance + ½ width).
fn contact() -> i64 {
    3 * MM - (D / 2 + CL + W / 2)
}

#[test]
fn hug_n_push_of_a_via_pair_hugs_first_and_pushes_beyond_the_hug_zone() {
    let (w, a, _b, obstacle) = board();
    let cp = ConstClearance(CL);
    let drag = |y: i64, mode: RouteMode| {
        drag_pair_via(
            &w,
            &cp,
            a,
            NetId(2),
            2 * MM,
            Pt::new(5 * MM, y),
            &settings(mode),
        )
        .unwrap()
    };
    // a quarter diameter past the contact: the pair hugs the obstacle (the Stop result), nothing is pushed
    let near = contact() + D / 4;
    let hug = drag(near, RouteMode::HugAndPush);
    let stop = drag(near, RouteMode::Walkaround);
    assert!(hug.applied < 1.0, "stopped at the obstacle");
    assert!(
        !hug.removed.contains(&obstacle),
        "the obstacle is not pushed"
    );
    assert_eq!(hug.added, stop.added);
    // two diameters past the contact: exactly the Push result – the obstacle moves
    let far = contact() + 2 * D;
    let hug = drag(far, RouteMode::HugAndPush);
    let push = drag(far, RouteMode::Shove);
    assert!(
        hug.removed.contains(&obstacle),
        "pushed: {:?}",
        push.removed
    );
    assert_eq!(hug.added, push.added);
    assert_eq!(hug.removed, push.removed);
    // nothing in the way: the full motion
    let free = drag(MM / 2, RouteMode::HugAndPush);
    assert_eq!(free.applied, 1.0);
}

#[test]
fn hug_n_push_of_a_single_via() {
    let (w, a, _b, obstacle) = board();
    let cp = ConstClearance(CL);
    let drag = |y: i64, mode: RouteMode| {
        drag_via(&w, &cp, a, Pt::new(5 * MM, y), &settings(mode)).unwrap()
    };
    let near = contact() + D / 4;
    let hug = drag(near, RouteMode::HugAndPush);
    assert!(!hug.removed.contains(&obstacle));
    assert_eq!(hug.added, drag(near, RouteMode::Walkaround).added);
    let far = contact() + 2 * D;
    let hug = drag(far, RouteMode::HugAndPush);
    assert!(hug.removed.contains(&obstacle));
    assert_eq!(hug.added, drag(far, RouteMode::Shove).added);
}

/// A short free track of net 3 (x = 4 … 6 mm, y = 3 mm, between two locked vias of its net) pushed by the via of net
/// 1 moved from y = 0 to y = 3.5 mm (Push) in a `DragSession` with `hugging`: the pushed track wraps the via's top
/// (an octagon: two diagonal legs and a top leg at the hug distance). Returns the arcs of the result and the moved
/// via's centre.
fn push_with(hugging: Hugging) -> (Vec<tr_route::router::NewArc>, Pt) {
    let mut w = World::new(MM);
    w.insert(track(Pt::new(4 * MM, 3 * MM), Pt::new(6 * MM, 3 * MM), 3));
    for x in [4 * MM, 6 * MM] {
        w.insert(via(Pt::new(x, 3 * MM), 3, true));
    }
    let a = w.insert(via(Pt::new(5 * MM, 0), 1, false));
    w.insert(track(Pt::new(5 * MM, -5 * MM), Pt::new(5 * MM, 0), 1));
    let cp = ConstClearance(CL);
    let s = DragSettings {
        hugging,
        ..settings(RouteMode::Shove)
    };
    let mut ses = DragSession::new(&w, &cp, s);
    ses.start(DragTarget::Via(a)).unwrap();
    let to = Pt::new(5 * MM, 3 * MM + MM / 2);
    let r = ses.update(to).unwrap().clone();
    assert_eq!(r.applied, 1.0);
    let tx = ses.commit().unwrap();
    assert_eq!(tx.arcs, r.arcs);
    // every arc's chords are in the transaction: the board stays clean
    (r.arcs, to)
}

#[test]
fn hugging_45_degree_keeps_the_pushed_corners_sharp() {
    let (arcs, _) = push_with(Hugging::Deg45);
    assert!(arcs.is_empty());
}

#[test]
fn hugging_mixed_wraps_the_pushed_track_round_the_via_in_arcs() {
    let (arcs, at) = push_with(Hugging::Mixed);
    assert_eq!(
        arcs.len(),
        2,
        "the two pushed corners round the via are arcs"
    );
    let um = MM / 1000;
    let hug = D / 2 + CL + W / 2;
    for na in &arcs {
        assert_eq!(na.net, NetId(3), "only the pushed track");
        // centred on the via, at its hug distance (the pushed copper's own margin is a few nanometres)
        assert!(
            na.arc.center.dist(at) < 20.0 * um as f64,
            "centre {:?} far from the via {:?}",
            na.arc.center,
            at
        );
        assert!(
            (na.arc.radius - hug).abs() < 20 * um,
            "radius {} vs hug distance {}",
            na.arc.radius,
            hug
        );
    }
}

#[test]
fn hugging_rounded_puts_an_arc_on_every_pushed_corner() {
    let (mixed, _) = push_with(Hugging::Mixed);
    let (arcs, _) = push_with(Hugging::Rounded);
    assert!(!arcs.is_empty());
    for na in &arcs {
        assert!(na.arc.radius <= 2 * W + 1, "radius {}", na.arc.radius);
    }
    // Rounded also rounds the corners away from the via (where the pushed track leaves the anchors' line)
    assert!(
        arcs.len() > mixed.len(),
        "rounded {} mixed {}",
        arcs.len(),
        mixed.len()
    );
}

/// A long track of net 3 between two fixed square pads of its net, pushed by a LONE via (no tracks) of net 1 dragged
/// through it: with Mixed the pushed bump's corners round the via are arcs centred on the via; the corners where the
/// bump leaves the track's line (away from the via) stay 45°.
#[test]
fn mixed_on_a_long_track_pushed_by_a_lone_via() {
    let mut w = World::new(MM);
    w.insert(track(Pt::new(0, 0), Pt::new(26 * MM, 0), 3));
    for x in [0, 26 * MM] {
        let h = MM / 2;
        w.insert(Item {
            id: 0,
            net: NetId(3),
            shape: Shape::Poly {
                pts: vec![
                    Pt::new(x - h, -h),
                    Pt::new(x + h, -h),
                    Pt::new(x + h, h),
                    Pt::new(x - h, h),
                ],
                r: 0,
                layer: 0,
            },
            locked: true,
        });
    }
    let v = w.insert(via(Pt::new(13 * MM, -2 * MM), 1, false));
    let cp = ConstClearance(CL);
    let s = DragSettings {
        hugging: Hugging::Mixed,
        ..settings(RouteMode::Shove)
    };
    let mut ses = DragSession::new(&w, &cp, s);
    ses.start(DragTarget::Via(v)).unwrap();
    let to = Pt::new(13 * MM, MM / 5);
    let r = ses.update(to).unwrap().clone();
    assert_eq!(r.applied, 1.0);
    assert!(!r.arcs.is_empty(), "{:?}", r.added);
    for na in &r.arcs {
        assert_eq!(na.net, NetId(3));
        assert!(na.arc.center.dist(to) < (MM / 50) as f64, "{:?}", na.arc);
    }
}
