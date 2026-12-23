//! R-Q-129 (review of Q-129, S1-1): Mixed hugging on polylines that wrap MORE than one round obstacle, on a corner
//! that wraps the bend where two tracks of another net meet, and on a pushed bump with short diagonal legs.
//! Each case calls [`hug_corners`] on a transaction whose new polyline lies at the hug distance of the obstacles.

use tr_route::gen::MM;
use tr_route::geom::{Pt, PtExt};
use tr_route::item::{ConstClearance, Item, NetId, Shape};
use tr_route::reround::hug_corners;
use tr_route::router::{NewArc, Transaction};
use tr_route::world::World;

const W: i64 = MM / 5;
const CL: i64 = MM / 8;
const D: i64 = MM / 2;
const UM: i64 = MM / 1000;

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

fn via(p: Pt, net: u64) -> Item {
    Item {
        id: 0,
        net: NetId(net),
        shape: Shape::Via {
            p,
            diameter: D,
            layers: (0, 1),
        },
        locked: true,
    }
}

fn p(x: f64, y: f64) -> Pt {
    Pt::new(x.round() as i64, y.round() as i64)
}

/// The new polyline `pts` of net 3 as a transaction.
fn tx_of(pts: &[Pt]) -> Transaction {
    Transaction {
        added: pts.windows(2).map(|w| track(w[0], w[1], 3)).collect(),
        removed: Vec::new(),
        modified: Vec::new(),
        arcs: Vec::new(),
    }
}

/// Every new track of `out` keeps the clearance to every obstacle (give or take the chord tolerance).
fn assert_clean(out: &Transaction, obstacles: &[Item]) {
    let cp = ConstClearance(CL);
    let tol = tr_route::model::arc_tolerance() as f64;
    for it in &out.added {
        for o in obstacles {
            let gap = it.gap_to(o);
            assert!(
                gap >= (CL as f64) - tol - 2.0,
                "{:?} is {gap} from {:?} (clearance {})",
                it.shape,
                o.shape,
                tr_route::item::ClearanceProvider::clearance(&cp, it, o)
            );
        }
    }
}

fn assert_centred(a: &NewArc, c: Pt, h: i64) {
    assert!(
        a.arc.center.dist(c) < (20 * UM) as f64,
        "arc centre {:?} is not on the obstacle {:?}",
        a.arc.center,
        c
    );
    assert!(
        (a.arc.radius - h).abs() < 20 * UM,
        "arc radius {} vs hug distance {h}",
        a.arc.radius
    );
}

/// A track of net 3 over the tops of two vias of net 1 (x = 5 / 6 mm, y = 0): up a 45° leg along the first via, a
/// level leg at the hug distance over both, down a 45° leg along the second – each corner wraps one via. Both corners
/// are arcs centred on their via (before the fix the second arc's chords made every arc of the first corner fail).
#[test]
fn mixed_rounds_both_corners_of_a_polyline_wrapping_two_vias() {
    let h = (D / 2 + CL + W / 2) as f64;
    let (c1, c2) = (Pt::new(5 * MM, 0), Pt::new(6 * MM, 0));
    let mut w = World::new(MM);
    let v1 = via(c1, 1);
    let v2 = via(c2, 1);
    w.insert(v1.clone());
    w.insert(v2.clone());
    let s2 = std::f64::consts::SQRT_2;
    let (x1, x2) = (5.0 * MM as f64, 6.0 * MM as f64);
    let path = [
        p(x1 - h * s2 - MM as f64, -(MM as f64)),
        p(x1 - h * (s2 - 1.0), h),
        p(x2 + h * (s2 - 1.0), h),
        p(x2 + h * s2 + MM as f64, -(MM as f64)),
    ];
    let cp = ConstClearance(CL);
    let out = hug_corners(&tx_of(&path), &w, &cp, false);
    assert_eq!(out.arcs.len(), 2, "both corners are arcs: {:?}", out.arcs);
    let mut arcs = out.arcs.clone();
    arcs.sort_by_key(|a| a.arc.center.x);
    assert_centred(&arcs[0], c1, h as i64);
    assert_centred(&arcs[1], c2, h as i64);
    assert_clean(&out, &[v1, v2]);
}

/// Two tracks of net 2 meet in an L at (5, 0) mm (one comes up from below, one leaves to the left); a track of net 3
/// passes over the bend and turns down beside it at the hug distance of the bend's round end. The corner is an arc
/// centred on the bend although its chords come close to BOTH tracks of the bend.
#[test]
fn mixed_rounds_a_corner_round_the_bend_of_two_tracks() {
    let c = Pt::new(5 * MM, 0);
    let t1 = track(Pt::new(5 * MM, -3 * MM), c, 2);
    let t2 = track(c, Pt::new(2 * MM, 0), 2);
    let mut w = World::new(MM);
    w.insert(t1.clone());
    w.insert(t2.clone());
    let h = W / 2 + CL + W / 2;
    let path = [
        Pt::new(MM, h),
        Pt::new(5 * MM + h, h),
        Pt::new(5 * MM + h, -3 * MM),
    ];
    let cp = ConstClearance(CL);
    let out = hug_corners(&tx_of(&path), &w, &cp, false);
    assert_eq!(out.arcs.len(), 1, "the corner is an arc: {:?}", out.added);
    assert_centred(&out.arcs[0], c, h);
    assert_clean(&out, &[t1, t2]);
}

/// A track of net 3 along y = 0 pushed into a shallow bump over a via of net 1 whose centre lies below the line: the
/// bump is only 0.4 hug distances high, so its 45° legs are shorter than twice a corner's tangent length. The outer
/// corners (where the bump leaves the line) stay 45° in Mixed, so the two corners round the via may use their legs
/// fully: both arcs are centred on the via at the hug distance (before the fix they shrank and moved off the via).
#[test]
fn mixed_arcs_of_a_shallow_bump_stay_centred_on_the_via() {
    let h = (D / 2 + CL + W / 2) as f64;
    let bump = 0.4 * h;
    let yc = bump - h; // via centre below the track's line
    let cx = 13.0 * MM as f64;
    let c = p(cx, yc);
    let mut w = World::new(MM);
    let v = via(c, 1);
    w.insert(v.clone());
    let s2 = std::f64::consts::SQRT_2;
    // the 45° legs tangent to the hug circle: x − y = cx − yc − h√2 (left), x + y = cx + yc + h√2 (right)
    let kl = cx - yc - h * s2;
    let kr = cx + yc + h * s2;
    let path = [
        p(0.0, 0.0),
        p(kl, 0.0),
        p(kl + bump, bump),
        p(kr - bump, bump),
        p(kr, 0.0),
        p(26.0 * MM as f64, 0.0),
    ];
    let cp = ConstClearance(CL);
    let out = hug_corners(&tx_of(&path), &w, &cp, false);
    assert_eq!(
        out.arcs.len(),
        2,
        "the two corners round the via: {:?}",
        out.arcs
    );
    for a in &out.arcs {
        assert_centred(a, c, h as i64);
    }
    assert_clean(&out, &[v]);
}
