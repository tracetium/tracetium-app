use super::boards::*;
use std::sync::atomic::AtomicBool;
use tr_fanout::fanout::{apply, plan, Direction, Options, Plan, Sizes, Stub};
use tr_model::{
    Board, BoardBuilder, ComponentId, Layer, Point, Range3, Rect, RuleKind, Scope, Side,
};

fn go(b: &Board, parts: &[ComponentId], f: impl FnOnce(&mut Options)) -> Plan {
    let mut o = Options::default();
    f(&mut o);
    plan(b, parts, &o, &AtomicBool::new(false))
}

fn with(b: &Board, p: &Plan) -> Board {
    let mut n = BoardBuilder::from_board(b.clone());
    apply(&mut n, &p.stubs);
    n.build()
}

/// The design rule check of the whole board finds the same with and without the stubs.
fn nothing_new(b: &Board, p: &Plan) {
    let after = with(b, p);
    let old = findings(b);
    let new: Vec<_> = findings(&after).difference(&old).cloned().collect();
    assert!(new.is_empty(), "{new:#?}");
}

/// Distance of two segments, sampled: an own calculation that shares nothing with the program (at most 2 µm too large).
fn distance(a: (Point, Point), b: (Point, Point)) -> f64 {
    let to = |p: Point, (u, v): (Point, Point)| {
        let (dx, dy) = ((v.x - u.x) as f64, (v.y - u.y) as f64);
        let l = dx * dx + dy * dy;
        let (px, py) = ((p.x - u.x) as f64, (p.y - u.y) as f64);
        let t = if l == 0.0 {
            0.0
        } else {
            ((px * dx + py * dy) / l).clamp(0.0, 1.0)
        };
        (px - t * dx).hypot(py - t * dy)
    };
    let cross = |o: Point, p: Point, q: Point| {
        (p.x - o.x) as f64 * (q.y - o.y) as f64 - (p.y - o.y) as f64 * (q.x - o.x) as f64
    };
    if cross(a.0, a.1, b.0) * cross(a.0, a.1, b.1) < 0.0
        && cross(b.0, b.1, a.0) * cross(b.0, b.1, a.1) < 0.0
    {
        return 0.0;
    }
    to(a.0, b).min(to(a.1, b)).min(to(b.0, a)).min(to(b.1, a))
}

/// Every stub keeps `gap` to every pad and every other stub of another net: measured here, not by the check.
fn keeps_away(b: &Board, p: &Plan, gap: f64) {
    let legs = |s: &Stub| {
        let mut v: Vec<((Point, Point), f64, Option<Layer>)> = s
            .path
            .windows(2)
            .map(|w| ((w[0], w[1]), s.width as f64 / 2.0, Some(s.layer)))
            .collect();
        v.push(((s.via, s.via), s.diameter as f64 / 2.0, None));
        v
    };
    let meet = |a: Option<Layer>, b: Option<Layer>| a.is_none() || b.is_none() || a == b;
    let need = um(gap) as f64 - 100.0;
    for (i, s) in p.stubs.iter().enumerate() {
        for (la, ra, on) in legs(s) {
            for t in &p.stubs[i + 1..] {
                for (lb, rb, other) in legs(t) {
                    if s.net != t.net && meet(on, other) {
                        let d = distance(la, lb) - ra - rb;
                        assert!(d >= need, "{s:?}\n{t:?}\n{d}");
                    }
                }
            }
            for pad in b.pads().iter() {
                let tr_model::PadStack::Smd { layer, shape } = &pad.stack else {
                    continue;
                };
                if pad.net == Some(s.net) || !meet(on, Some(*layer)) {
                    continue;
                }
                let (hx, hy, _) = shape.half_extent();
                if *shape == tr_model::PadShape::round(2 * hx) {
                    let d = distance(la, (pad.position, pad.position)) - ra - hx as f64;
                    assert!(d >= need, "{s:?} {} {d}", pad.name);
                    continue;
                }
                let c: Vec<Point> = [(-1, -1), (1, -1), (1, 1), (-1, 1)]
                    .iter()
                    .map(|(x, y)| {
                        (pad.position + Point::new(x * hx, y * hy))
                            .rotated(pad.position, pad.rotation)
                    })
                    .collect();
                for k in 0..4 {
                    let d = distance(la, (c[k], c[(k + 1) % 4])) - ra;
                    assert!(d >= need, "{s:?} {} {d}", pad.name);
                }
            }
        }
    }
}

#[test]
fn a_qfn_gets_a_via_for_every_lead() {
    let mut b = board(&FINE);
    let u = qfn(&mut b, "U1", at(20.0, 20.0), 0.0, Side::Top);
    let b = b.build();
    let p = go(&b, &[u], |_| {});
    assert_eq!(p.stubs.len(), 32, "{:#?}", p.no_place);
    // the middle pad has no way out
    assert_eq!(p.no_place.len(), 1);
    assert_eq!(p.no_place[0].name, "U1-33 (GND)");
    assert!(
        p.no_place[0].reason.contains("in the way"),
        "{}",
        p.no_place[0].reason
    );
    for s in &p.stubs {
        let mid = at(20.0, 20.0);
        assert!((s.via - mid).len() > (s.path[0] - mid).len(), "outwards");
        assert_eq!(
            (s.width, s.diameter, s.hole),
            (um(200.0), um(450.0), um(200.0))
        );
    }
    keeps_away(&b, &p, FINE.gap);
    nothing_new(&b, &p);
}

#[test]
fn turned_and_bottom_parts_fan_out_like_the_straight_one() {
    for (deg, side) in [
        (90.0, Side::Top),
        (30.0, Side::Top),
        (45.0, Side::Bottom),
        (180.0, Side::Bottom),
    ] {
        let mut b = board(&FINE);
        let u = qfn(&mut b, "U1", at(20.0, 20.0), deg, side);
        let b = b.build();
        let p = go(&b, &[u], |_| {});
        assert_eq!(p.stubs.len(), 32, "{deg}: {:#?}", p.no_place);
        let layer = if side == Side::Top {
            Layer::Copper(0)
        } else {
            Layer::Copper(3)
        };
        assert!(p.stubs.iter().all(|s| s.layer == layer));
        keeps_away(&b, &p, FINE.gap);
        nothing_new(&b, &p);
    }
}

#[test]
fn balls_go_to_the_middle_between_four_balls() {
    for deg in [0.0, 45.0] {
        let mut b = board(&FINE);
        let u = bga(&mut b, "U2", at(20.0, 20.0), deg, 10);
        let b = b.build();
        let p = go(&b, &[u], |_| {});
        assert_eq!(p.stubs.len(), 100, "{:#?}", p.no_place);
        for s in &p.stubs {
            let l = (s.via - s.path[0]).len() / um(1.0) as f64;
            assert!((l - 400.0 * std::f64::consts::SQRT_2).abs() < 0.1, "{l}");
        }
        keeps_away(&b, &p, FINE.gap);
        nothing_new(&b, &p);
    }
}

#[test]
fn alternate_uses_both_sides_of_a_row() {
    // vias of 0.6 mm at 0.5 mm pitch need more room than one side of the row gives in one line
    let r = Rules {
        via: (600.0, 600.0),
        hole: (300.0, 300.0),
        ..FINE
    };
    let mut b = board(&r);
    let c = Placer::new(&mut b, "J1", at(20.0, 20.0), 0.0, Side::Top);
    for i in 0..10 {
        let net = format!("N{i}");
        c.pad(
            &mut b,
            &format!("A{i}"),
            0.5 * i as f64,
            3.0,
            (0.25, 1.0),
            Some(&net),
        );
        let net = format!("M{i}");
        c.pad(
            &mut b,
            &format!("B{i}"),
            0.5 * i as f64,
            -3.0,
            (0.25, 1.0),
            Some(&net),
        );
    }
    let b = b.build();
    let p = go(&b, &[c.id], |o| {
        o.direction = Direction::Alternate;
        o.sizes = Sizes::Minimum;
    });
    assert_eq!(p.stubs.len(), 20, "{:#?}", p.no_place);
    let out = |s: &Stub| (s.via.y - at(0.0, 20.0).y).abs() > (s.path[0].y - at(0.0, 20.0).y).abs();
    assert_eq!(p.stubs.iter().filter(|s| out(s)).count(), 10);
    assert!(p.stubs.iter().all(|s| s.path.len() == 2), "all straight");
    nothing_new(&b, &p);
}

#[test]
fn pads_without_room_are_listed_and_nothing_else_is_harmed() {
    // the rules are far too wide for the part
    let r = Rules {
        gap: 250.0,
        width: (250.0, 250.0),
        via: (1200.0, 1200.0),
        hole: (600.0, 600.0),
    };
    let mut b = board(&r);
    let u = bga(&mut b, "U2", at(20.0, 20.0), 0.0, 6);
    let b = b.build();
    let p = go(&b, &[u], |_| {});
    assert!(p.stubs.is_empty());
    assert_eq!(p.no_place.len(), 36);
    assert!(
        p.no_place.iter().all(|n| n.reason.contains("pad U2-")),
        "{:?}",
        p.no_place[0]
    );
}

#[test]
fn walls_keep_outs_and_foreign_copper_are_respected() {
    let mut b = board(&FINE);
    let u = qfn(&mut b, "U1", at(3.6, 20.0), 0.0, Side::Top);
    let other = b.net("OTHER");
    // a foreign track on the bottom under the right side of the part, a keep-out above it
    b.add_track(
        Layer::Copper(3),
        at(7.2, 10.0),
        at(7.2, 30.0),
        um(500.0),
        Some(other),
    );
    b.add_keepout(
        tr_model::LayerSet::AllCopper,
        tr_model::KeepoutGeom::Area(tr_model::Shape::new(tr_model::Contour::rect(Rect::new(
            at(2.0, 23.4),
            at(5.0, 30.0),
        )))),
        Default::default(),
    );
    let b = b.build();
    let p = go(&b, &[u], |_| {});
    assert!(
        p.no_place.len() > 1 && p.stubs.len() > 10,
        "{} {}",
        p.stubs.len(),
        p.no_place.len()
    );
    for s in &p.stubs {
        assert!(s.via.x >= at(0.0, 0.0).x + s.diameter / 2 + um(299.9));
    }
    nothing_new(&b, &p);
}

#[test]
fn pads_with_a_track_and_pads_without_a_net_are_left_alone() {
    let mut b = board(&FINE);
    let c = Placer::new(&mut b, "R1", at(20.0, 20.0), 0.0, Side::Top);
    c.pad(&mut b, "1", -0.8, 0.0, (0.8, 0.9), Some("A"));
    c.pad(&mut b, "2", 0.8, 0.0, (0.8, 0.9), Some("B"));
    c.pad(&mut b, "3", 0.0, 0.0, (0.3, 0.3), None);
    let net = b.net("A");
    b.add_track(
        Layer::Copper(0),
        at(19.2, 20.0),
        at(15.0, 20.0),
        um(200.0),
        Some(net),
    );
    let b = b.build();
    let p = go(&b, &[c.id], |_| {});
    assert_eq!((p.routed, p.no_net, p.stubs.len()), (1, 1, 1));
    let s = &p.stubs[0];
    assert!(
        s.via.x > at(20.8, 0.0).x && (s.via.y - at(0.0, 20.0).y).abs() < 200,
        "{s:?}"
    );
}

#[test]
fn a_stopped_plan_is_empty() {
    let mut b = board(&FINE);
    let u = bga(&mut b, "U2", at(20.0, 20.0), 0.0, 6);
    let p = plan(
        &b.build(),
        &[u],
        &Options::default(),
        &AtomicBool::new(true),
    );
    assert!(p.stopped && p.stubs.is_empty() && p.no_place.is_empty());
}

#[test]
#[ignore = "prints times, run by hand in release"]
fn times() {
    for n in [10, 20, 30] {
        let mut b = board(&FINE);
        let u = bga(&mut b, "U2", at(20.0, 20.0), 0.0, n);
        let b = b.build();
        let t = std::time::Instant::now();
        let p = go(&b, &[u], |_| {});
        println!(
            "{n}: {} {} {:?}",
            p.stubs.len(),
            p.no_place.len(),
            t.elapsed()
        );
    }
}

/// Two pads of a differential pair 4 mm apart and the pair rule with the uncoupled length `max_um`.
fn pair(max_um: f64) -> (Board, ComponentId) {
    let mut b = board(&FINE);
    let c = Placer::new(&mut b, "J1", at(20.0, 20.0), 0.0, Side::Top);
    c.pad(&mut b, "1", -2.0, 0.0, (0.8, 0.9), Some("D_P"));
    c.pad(&mut b, "2", 2.0, 0.0, (0.8, 0.9), Some("D_N"));
    let (dp, dn) = (b.net("D_P"), b.net("D_N"));
    b.add_diff_pair("D", dp, dn);
    let kind = RuleKind::DiffPair {
        width: Range3::fixed(um(200.0)),
        gap: Range3::fixed(um(150.0)),
        max_uncoupled: um(max_um),
    };
    b.add_rule("Pair", 1, Scope::All, Scope::All, kind);
    (b.build(), c.id)
}

/// Review tracetium-app#242 r1-2. A stub runs alone from the pad edge to the far side of its via: 0.4 mm half pad,
/// 0.127 mm clearance and 0.225 mm via radius = 0.752 mm at least, more than the 0.05 mm the rule allows.
#[test]
fn a_pair_is_not_fanned_out_past_its_uncoupled_length() {
    let (b, part) = pair(50.0);
    assert!(findings(&b).is_empty(), "the board is clean before");
    let p = go(&b, &[part], |_| {});
    nothing_new(&b, &p);
    assert!(p.stubs.is_empty(), "{:?}", p.stubs);
    assert_eq!(p.no_place.len(), 2);
    for n in &p.no_place {
        let said = n.reason.starts_with("Differential Pairs Routing: net D_");
        assert!(said, "{}: {}", n.name, n.reason);
    }
}

/// The same pair with 5 mm allowed: both pads get their stub and the check stays silent.
#[test]
fn a_pair_within_its_uncoupled_length_is_fanned_out() {
    let (b, part) = pair(5000.0);
    let p = go(&b, &[part], |_| {});
    assert_eq!(p.stubs.len(), 2, "{:?}", p.no_place);
    nothing_new(&b, &p);
}

/// Review tracetium-app#242 r1-3: a pour whose outline begins 0.05 mm beside the new via – outside the box of the via,
/// inside its clearance of 0.127 mm – is out of date; a pour 10 mm away is not.
#[test]
fn a_pour_within_the_clearance_of_new_copper_is_out_of_date() {
    let mut b = board(&FINE);
    let c = Placer::new(&mut b, "R1", at(10.0, 10.0), 0.0, Side::Top);
    c.pad(&mut b, "1", 0.0, 0.0, (0.8, 0.9), Some("SIG"));
    let base = b.build();
    let first = go(&base, &[c.id], |_| {});
    assert_eq!(first.stubs.len(), 1);
    let s = &first.stubs[0];
    let edge = s.via.x + s.diameter / 2 + um(50.0);
    let mut b = BoardBuilder::from_board(base);
    let gnd = b.net("GND");
    let pour = |b: &mut BoardBuilder, r: Rect| {
        let outline = tr_model::Contour::rect(r);
        let top = Layer::Copper(0);
        let id = b.add_polygon("GND", top, outline.clone(), Some(gnd), Default::default());
        b.polygon_mut(id).unwrap().fill = Some(vec![tr_model::Shape::new(outline)]);
        id
    };
    let near = pour(
        &mut b,
        Rect::new(Point::new(edge, um(9000.0)), at(13.0, 11.0)),
    );
    let far = pour(&mut b, Rect::new(at(23.0, 9.0), at(26.0, 11.0)));
    let before = b.build();
    assert!(findings(&before).is_empty(), "the board is clean before");
    let p = go(&before, &[c.id], |_| {});
    assert_eq!(p.stubs.len(), 1, "{:?}", p.no_place);
    assert_eq!(
        p.stubs[0].via, s.via,
        "the via stands where the pour was laid beside it"
    );
    let mut b = BoardBuilder::from_board(before);
    let ids = apply(&mut b, &p.stubs);
    let hit = tr_check::fit::Fit::pours_hit(&b.build(), &ids);
    assert_eq!(hit, [near], "not {far:?}");
}
