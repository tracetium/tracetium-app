//! Keep-out primitives with some boxes cleared: the router goes around one only when it restricts tracks, and a via is
//! stopped only by one that restricts vias. The expected masks are measured in the reference tool.

use tr_geom::model::check_keepouts;
use tr_model::shape::{Contour, Shape as MShape};
use tr_model::{mil, mm, Board, BoardBuilder, Layer, NetId, Point, PrimFlags, Rect, RegionKind};
use tr_model::{RuleKind, Scope};
use tr_route::geom::Pt;
use tr_route::item::{Item, Shape};
use tr_route::model::{import, is_keepout_obj, update, BoardRules};
use tr_route::router::{RouteMode, RouteSettings, Router};

const VIA: u8 = PrimFlags::KEEPOUT_VIA;
const TRACK: u8 = PrimFlags::KEEPOUT_TRACK;

#[derive(Clone, Copy, Debug)]
enum Of {
    Track,
    Arc,
    Fill,
    Region,
}
const ALL: [Of; 4] = [Of::Track, Of::Arc, Of::Fill, Of::Region];

/// Four copper layers, clearance 10 mil and one keep-out that covers 900..1100 × 400..600 mil at least.
fn board(of: Of, layer: Layer, mask: u8) -> (BoardBuilder, NetId, tr_model::ObjectId) {
    let mut b = Board::builder(4, mm(1.6));
    b.outline_rect(Rect::new(Point::ORIGIN, Point::mil(2000.0, 1000.0)));
    let sig = b.net("SIG");
    let gap = mil(10.0);
    b.add_rule(
        "all",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap },
    );
    let (lo, hi) = (Point::mil(900.0, 400.0), Point::mil(1100.0, 600.0));
    let mut flags = PrimFlags {
        keepout: true,
        ..PrimFlags::default()
    };
    flags.set_keepout_restrictions(mask);
    let id = match of {
        Of::Track => {
            let (p, q) = (Point::mil(1000.0, 400.0), Point::mil(1000.0, 600.0));
            let id = b.add_track(layer, p, q, mil(200.0), None);
            b.track_mut(id).unwrap().flags = flags;
            id.into()
        }
        Of::Arc => {
            let c = Point::mil(1000.0, 500.0);
            let id = b.add_arc(layer, c, mil(75.0), 0.0, 360.0, mil(150.0), None);
            b.arc_mut(id).unwrap().flags = flags;
            id.into()
        }
        Of::Fill => {
            let id = b.add_fill(layer, lo, hi, 0.0, None);
            b.fill_mut(id).unwrap().flags = flags;
            id.into()
        }
        Of::Region => {
            let shape = MShape::new(Contour::rect(Rect::new(lo, hi)));
            let id = b.add_region(layer, shape, RegionKind::Copper, None);
            b.region_mut(id).unwrap().flags = flags;
            id.into()
        }
    };
    (b, sig, id)
}

/// Centre line of a 10 mil route on the top layer from x = 500 to x = 1500 mil across the keep-out.
fn route(b: &Board, sig: NetId, mode: RouteMode) -> Vec<(Pt, Pt)> {
    let w = import(b);
    let cp = BoardRules::with_overrides(b, &w);
    let mut s = RouteSettings::from_rules(b, Some(sig), 0, mode);
    s.width = mil(10.0);
    let mut r = Router::new(&w, &cp, s);
    r.start(Point::mil(500.0, 500.0), 0, sig).unwrap();
    let pv = r.update(Point::mil(1500.0, 500.0)).unwrap();
    assert!(pv.reached);
    let axis = |it: &Item| match it.shape {
        Shape::Track { a, b, .. } => Some((a, b)),
        _ => None,
    };
    pv.items.iter().filter_map(axis).collect()
}

fn is_straight(route: &[(Pt, Pt)]) -> bool {
    route.iter().all(|(a, b)| a.y == b.y)
}

#[test]
fn a_route_goes_around_a_keepout_only_when_it_restricts_tracks() {
    for of in ALL {
        for layer in [Layer::Copper(0), Layer::KeepOut] {
            for (mask, around) in [
                (31, true),
                (2, true),
                (4, false),
                (29, false),
                (1, false),
                (24, false),
                (0, false),
            ] {
                let (b, sig, id) = board(of, layer, mask);
                assert!(is_keepout_obj(b.board(), id));
                for mode in [RouteMode::Walkaround, RouteMode::Shove] {
                    let got = route(b.board(), sig, mode);
                    let what = format!("{of:?} on {layer:?}, mask {mask}, {mode:?}");
                    assert_eq!(!is_straight(&got), around, "{what}");
                }
            }
        }
    }
}

/// The centre line keeps the clearance and half the width: 15 mil from the edge.
#[test]
fn the_clearance_to_a_keepout_for_tracks_is_that_of_the_rule() {
    for mask in [31, 2] {
        let (b, sig, _) = board(Of::Fill, Layer::Copper(0), mask);
        let got = route(b.board(), sig, RouteMode::Walkaround);
        let (lo, hi) = (Point::mil(900.0, 400.0), Point::mil(1100.0, 600.0));
        let away = |v: i64, lo: i64, hi: i64| (lo - v).max(v - hi).max(0) as f64;
        let distance = got
            .iter()
            .flat_map(|(a, b)| {
                (0..=1000).map(move |k| {
                    Pt::new(a.x + (b.x - a.x) / 1000 * k, a.y + (b.y - a.y) / 1000 * k)
                })
            })
            .map(|p| away(p.x, lo.x, hi.x).hypot(away(p.y, lo.y, hi.y)))
            .fold(f64::MAX, f64::min);
        let distance = distance / mil(1.0) as f64;
        assert!(
            (14.99..15.2).contains(&distance),
            "mask {mask}: {distance} mil"
        );
    }
}

fn probe(net: NetId, shape: Shape) -> Item {
    Item {
        id: u64::MAX / 2,
        net,
        shape,
        locked: false,
    }
}

/// Every mask, every kind of keep-out on the Keep-Out layer and on two copper layers: the router refuses a track, a
/// through via and a blind via exactly where the design rule check reports it.
#[test]
fn the_router_and_the_check_agree_for_every_mask() {
    let at = Pt::new(mil(1000.0), mil(500.0));
    let to = Pt::new(mil(1010.0), mil(500.0));
    for of in ALL {
        for layer in [Layer::KeepOut, Layer::Copper(0), Layer::Copper(2)] {
            for mask in 0..=31 {
                let (b, sig, _) = board(of, layer, mask);
                let w = import(b.board());
                let cp = BoardRules::with_overrides(b.board(), &w);
                let on_top = layer != Layer::Copper(2);
                for (what, layers) in [
                    ("track", None),
                    ("via", Some((0, 3))),
                    ("blind", Some((0, 1))),
                ] {
                    let (bit, reached) = match what {
                        "track" => (TRACK, on_top),
                        "via" => (VIA, true),
                        _ => (VIA, on_top),
                    };
                    let expected = mask & bit != 0 && reached;
                    let mut c = b.clone();
                    let shape = match layers {
                        None => {
                            c.add_track(Layer::Copper(0), at, to, mil(10.0), Some(sig));
                            Shape::Track {
                                a: at,
                                b: to,
                                width: mil(10.0),
                                layer: 0,
                            }
                        }
                        Some(layers) => {
                            let id = c.add_via(at, mil(24.0), mil(12.0), Some(sig));
                            let v = c.via_mut(id).unwrap();
                            (v.from, v.to) = layers;
                            Shape::Via {
                                p: at,
                                diameter: mil(24.0),
                                layers,
                            }
                        }
                    };
                    let case = format!("{what}: {of:?} on {layer:?}, mask {mask}");
                    let hits = w.colliding(&probe(sig, shape), &cp);
                    assert_eq!(!hits.is_empty(), expected, "router, {case}");
                    let c = c.build();
                    let reported = check_keepouts(&tr_geom::model::from_model(&c), &c);
                    assert_eq!(!reported.is_empty(), expected, "check, {case}");
                }
            }
        }
    }
}

/// A box ticked or cleared while the board is open reaches the router with the next change.
#[test]
fn a_changed_mask_reaches_an_imported_world() {
    for of in ALL {
        let (b, _, _) = board(of, Layer::KeepOut, 31);
        let mut w = import(b.board());
        for mask in [2, 1, 28, 0, 31] {
            let (next, _, id) = board(of, Layer::KeepOut, mask);
            let kind = next.board().kind_of(id).unwrap();
            let change = tr_model::Change::Modified(id, kind);
            assert!(update(&mut w, next.board(), &[change]));
            let canon = |w: &tr_route::world::World| {
                let item = |it: &Item| format!("{:?} {:?} {:?}", w.origin(it.id), it.net, it.shape);
                let mut v: Vec<_> = w.iter().map(item).collect();
                v.sort();
                v
            };
            assert_eq!(
                canon(&w),
                canon(&import(next.board())),
                "{of:?} mask {mask}"
            );
        }
    }
}
