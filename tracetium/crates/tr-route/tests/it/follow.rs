//! Follow mode (DESIGN.md §3.101): the head runs along the contour of a picked object.

use tr_route::follow::{head, pick};
use tr_route::gen::MM;
use tr_route::geom::{dist_point_seg, path_length, Pt, PtExt};
use tr_route::item::{ConstClearance, Item, ItemId, NetId, Shape, FIXED_NET};
use tr_route::line::CornerMode;
use tr_route::walkaround::TrackStyle;
use tr_route::world::{Ring, World};

const CL: i64 = MM / 8;
const W: i64 = MM / 5;
const UM: i64 = MM / 1000;

fn track(a: (i64, i64), b: (i64, i64), net: u64, locked: bool) -> Item {
    Item {
        id: 0,
        net: NetId(net),
        shape: Shape::Track {
            a: Pt::new(a.0, a.1),
            b: Pt::new(b.0, b.1),
            width: W,
            layer: 0,
        },
        locked,
    }
}

fn via(p: (i64, i64), net: u64) -> Item {
    Item {
        id: 0,
        net: NetId(net),
        shape: Shape::Via {
            p: Pt::new(p.0, p.1),
            diameter: 3 * MM / 5,
            layers: (0, 1),
        },
        locked: false,
    }
}

fn style() -> TrackStyle {
    TrackStyle {
        width: W,
        layer: 0,
        net: NetId(1),
    }
}

const C45: CornerMode = CornerMode::Mitred45 {
    diagonal_first: false,
};

fn clean(w: &World, cp: &ConstClearance, path: &[Pt]) -> bool {
    let st = style();
    path.windows(2)
        .all(|p| w.is_clear(&st.segment(p[0], p[1]), cp))
}

/// Along a straight track of another net: the head keeps the rule clearance – never closer,
/// at most a micrometre further – and ends beside the cursor.
#[test]
fn along_a_track_at_the_clearance() {
    let cp = ConstClearance(CL);
    let mut w = World::new(MM);
    let t = w.insert(track((0, 0), (20 * MM, 0), 2, false));
    let anchor = Pt::new(2 * MM, 3 * MM);
    let f = pick(&w, &cp, &style(), t, anchor).expect("a track of another net can be followed");
    assert_eq!(f.target, t);
    let h = head(
        &w,
        &cp,
        &style(),
        C45,
        anchor,
        &f,
        Pt::new(15 * MM, MM),
        None,
    );
    assert!(h.reached && h.blocked_by.is_none());
    assert_eq!(h.path[0], anchor);
    assert!(clean(&w, &cp, &h.path), "{:?}", h.path);
    // the last point lies beside the cursor (x = 15 mm) at clearance + two half widths
    let end = *h.path.last().unwrap();
    let want = (CL + W) as f64;
    assert!((end.x - 15 * MM).abs() <= UM, "{end:?}");
    let d = dist_point_seg(end, Pt::new(0, 0), Pt::new(20 * MM, 0));
    assert!(
        d >= want && d <= want + UM as f64,
        "distance {d}, rule {want}"
    );
    // every point of the part along the track keeps that distance
    let along: Vec<&Pt> = h.path.iter().filter(|p| p.y < MM).collect();
    assert!(along.len() >= 2);
    for p in along {
        let d = dist_point_seg(*p, Pt::new(0, 0), Pt::new(20 * MM, 0));
        assert!(d >= want && d <= want + UM as f64, "{p:?}: {d}");
    }
    // copper of the routed net itself is not a contour
    let own = w.insert(track((0, 8 * MM), (20 * MM, 8 * MM), 1, false));
    assert!(pick(&w, &cp, &style(), own, anchor).is_none());
}

/// Round a via: the head goes round it on the side the cursor went first and does not jump to
/// the other way round when the cursor passes the half-way point.
#[test]
fn round_a_via_without_flipping_the_way() {
    let cp = ConstClearance(CL);
    let mut w = World::new(MM);
    let v = w.insert(via((10 * MM, 0), 2));
    let anchor = Pt::new(7 * MM, 0);
    let f = pick(&w, &cp, &style(), v, anchor).unwrap();
    let keep = (3 * MM / 10 + CL + W / 2) as f64;
    // the cursor goes round the via through +y, from the anchor's side to beyond the far side: 11 steps of 30°
    let (mut progress, mut last_len, mut signs) = (None, 0.0, Vec::new());
    for k in 1..=11 {
        let ang = std::f64::consts::PI - k as f64 * std::f64::consts::PI / 6.0;
        let c = Pt::new(
            10 * MM + (ang.cos() * 2.0 * MM as f64) as i64,
            (ang.sin() * 2.0 * MM as f64) as i64,
        );
        let h = head(&w, &cp, &style(), C45, anchor, &f, c, progress);
        assert!(h.reached, "step {k}");
        assert!(clean(&w, &cp, &h.path), "step {k}: {:?}", h.path);
        for p in &h.path[1..] {
            assert!(p.dist(Pt::new(10 * MM, 0)) >= keep, "step {k}: {p:?}");
        }
        let l = path_length(&h.path);
        assert!(
            l + 1.0 >= last_len,
            "step {k}: the head grows as the cursor goes on"
        );
        last_len = l;
        signs.push(h.progress.unwrap().signum());
        progress = h.progress;
    }
    assert!(
        signs.windows(2).all(|s| s[0] == s[1]),
        "one way round all the time: {signs:?}"
    );
    // without the carried progress the head would take the short way at the end
    let c = Pt::new(8 * MM + MM / 10, -MM);
    let fresh = head(&w, &cp, &style(), C45, anchor, &f, c, None);
    let carried = head(&w, &cp, &style(), C45, anchor, &f, c, progress);
    assert!(path_length(&fresh.path) < path_length(&carried.path));
    assert!(fresh.progress.unwrap().signum() != carried.progress.unwrap().signum());
    // a cursor over the via itself has not chosen a way: the head only goes to the contour, nothing is carried
    let over = head(
        &w,
        &cp,
        &style(),
        C45,
        anchor,
        &f,
        Pt::new(10 * MM, MM / 10),
        progress,
    );
    assert_eq!(over.progress, None);
    let end = *over.path.last().unwrap();
    assert!(
        over.path.len() == 2 && end.y == 0 && end.x < 10 * MM - 3 * MM / 10,
        "the head ends on the contour next to the anchor: {:?}",
        over.path
    );
}

/// Along the board edge, inside: the ring of walls is offset to the side the route is on.
#[test]
fn along_the_board_edge_inside() {
    let cp = ConstClearance(CL);
    let mut w = World::new(MM);
    let pts = vec![
        Pt::new(0, 0),
        Pt::new(40 * MM, 0),
        Pt::new(40 * MM, 30 * MM),
        Pt::new(0, 30 * MM),
    ];
    let mut ring = Ring::new(pts.clone()).unwrap();
    let walls: Vec<ItemId> = (0..4)
        .map(|i| {
            w.insert(Item {
                id: 0,
                net: FIXED_NET,
                shape: Shape::Track {
                    a: pts[i],
                    b: pts[(i + 1) % 4],
                    width: 2 * UM,
                    layer: 0,
                },
                locked: true,
            })
        })
        .collect();
    ring.set_walls(0, walls.clone());
    w.add_ring(ring);
    let anchor = Pt::new(5 * MM, 5 * MM);
    let f = pick(&w, &cp, &style(), walls[0], anchor).expect("the board edge can be followed");
    assert!(
        f.contour
            .iter()
            .all(|p| p.x > 0 && p.x < 40 * MM && p.y > 0 && p.y < 30 * MM),
        "the contour lies inside the board: {:?}",
        f.contour
    );
    // along the lower edge and round the corner up the right edge
    let h = head(
        &w,
        &cp,
        &style(),
        C45,
        anchor,
        &f,
        Pt::new(39 * MM, 10 * MM),
        None,
    );
    assert!(h.reached, "{h:?}");
    assert!(clean(&w, &cp, &h.path), "{:?}", h.path);
    let want = (CL + W / 2 + UM) as f64;
    let end = *h.path.last().unwrap();
    assert!((end.y - 10 * MM).abs() <= UM);
    let d = (40 * MM - end.x) as f64;
    assert!(
        d >= want && d <= want + UM as f64,
        "distance to the edge {d}, rule {want}"
    );
    assert!(h
        .path
        .iter()
        .any(|p| (p.y as f64 - want).abs() <= UM as f64 && p.x > 20 * MM));
    // a route outside the board follows the outside of the same ring
    let out = pick(&w, &cp, &style(), walls[0], Pt::new(5 * MM, -5 * MM)).unwrap();
    assert!(out.contour.iter().any(|p| p.y < 0));
}

/// Another obstacle on the way: the head stops in front of it and says what stopped it.
#[test]
fn the_head_stops_at_the_next_obstacle() {
    let cp = ConstClearance(CL);
    let mut w = World::new(MM);
    let t = w.insert(track((0, 0), (20 * MM, 0), 2, false));
    let block = w.insert(via((10 * MM, CL + W), 3));
    let anchor = Pt::new(2 * MM, 3 * MM);
    let f = pick(&w, &cp, &style(), t, anchor).unwrap();
    let h = head(
        &w,
        &cp,
        &style(),
        C45,
        anchor,
        &f,
        Pt::new(15 * MM, MM),
        None,
    );
    assert!(!h.reached);
    assert_eq!(h.blocked_by, Some(block));
    assert!(clean(&w, &cp, &h.path), "{:?}", h.path);
    let end = *h.path.last().unwrap();
    // via radius 0.3 + clearance + half width from the via's centre, within 2 µm
    let gap = end.dist(Pt::new(10 * MM, CL + W)) - (3 * MM / 10 + W / 2) as f64;
    assert!(
        gap >= CL as f64 && gap <= (CL + 2 * UM) as f64,
        "the head ends at the clearance in front of the via: {gap}"
    );
    // a pad-like fixed object is followed by its hull
    let pad = w.insert(Item {
        id: 0,
        net: NetId(4),
        shape: Shape::Poly {
            pts: vec![
                Pt::new(30 * MM, 10 * MM),
                Pt::new(32 * MM, 10 * MM),
                Pt::new(32 * MM, 11 * MM),
                Pt::new(30 * MM, 11 * MM),
            ],
            r: 0,
            layer: 0,
        },
        locked: true,
    });
    let a2 = Pt::new(28 * MM, 10 * MM + MM / 2);
    let f = pick(&w, &cp, &style(), pad, a2).unwrap();
    let h = head(
        &w,
        &cp,
        &style(),
        C45,
        a2,
        &f,
        Pt::new(34 * MM, 10 * MM + MM / 2),
        None,
    );
    assert!(h.reached && clean(&w, &cp, &h.path), "{h:?}");
    assert!(h.path.len() > 3, "round the pad: {:?}", h.path);
}
