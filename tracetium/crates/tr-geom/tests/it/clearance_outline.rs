//! The outline of the hole a pour cuts around copper of another net (Q-449): vertices of stored fills poured by RefEDA
//! around 18 tracks, 7 pads and 4 arcs. The numbers are the measured ones in mil.

use tr_geom::model::{from_model, ModelClearance, PourCache};
use tr_geom::shape::{Poly, Pt, Shape as Geo};
use tr_model::*;

/// Largest difference between the measured and the calculated outline in the measurement.
const NEAR: f64 = 0.006;

struct Hole {
    fill: Vec<Geo>,
}

/// A polygon with the clearance `gap` and the arc tolerance `tol` over the object that `add` puts near the origin.
fn hole(gap: f64, tol: f64, add: impl Fn(&mut BoardBuilder, NetId)) -> Hole {
    let mut b = Board::builder(2, mm(1.6));
    let corner = |v: f64| Point::new(mil(v), mil(v));
    b.outline_rect(Rect::new(corner(-900.0), corner(900.0)));
    let gnd = b.net("GND");
    let sig = b.net("SIG");
    b.add_rule(
        "Clearance",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: mil(gap) },
    );
    add(&mut b, sig);
    let settings = PourSettings {
        min_neck: 0,
        remove_dead_copper: false,
        arc_tolerance: mil(tol),
        ..PourSettings::default()
    };
    let area = Contour::rect(Rect::new(corner(-400.0), corner(400.0)));
    let id = b.add_polygon("P", Layer::Copper(0), area, Some(gnd), settings);
    let g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    let fill = PourCache::new(mil(2000.0))
        .pour(&g, b.board(), id, &rule)
        .unwrap();
    let ring = |c: &Contour| c.flatten(mil(0.001));
    let area = |s: &Shape| {
        Geo::Polygon(Poly {
            outer: ring(&s.outer),
            holes: s.holes.iter().map(ring).collect(),
        })
    };
    Hole {
        fill: fill.iter().map(area).collect(),
    }
}

impl Hole {
    fn copper(&self, (x, y): (f64, f64)) -> bool {
        let p = Pt::new(mil(x), mil(y));
        self.fill
            .iter()
            .any(|s| tr_geom::dist::contains_point(s, p))
    }

    /// Where the copper starts (or, from copper, ends) on the way from `from` in the direction `deg`, at most `far`
    /// away.
    fn edge(&self, from: (f64, f64), deg: f64, far: f64) -> f64 {
        let (s, c) = deg.to_radians().sin_cos();
        let at = |d: f64| self.copper((from.0 + d * c, from.1 + d * s));
        let (mut lo, mut hi) = (0.0, far);
        let start = at(lo);
        assert_ne!(start, at(hi), "no edge within {far}");
        for _ in 0..40 {
            let mid = (lo + hi) / 2.0;
            if at(mid) == start {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo
    }
}

fn track(deg: f64, width: f64) -> impl Fn(&mut BoardBuilder, NetId) {
    move |b, net| {
        let (s, c) = deg.to_radians().sin_cos();
        let end = |d: f64| Point::mil(d * c, d * s);
        b.add_track(
            Layer::Copper(0),
            end(-100.0),
            end(100.0),
            mil(width),
            Some(net),
        );
    }
}

#[test]
fn the_side_along_a_track_lies_on_the_corner_of_the_polygon() {
    for (r, side) in [
        (6.0, 6.494),
        (6.05, 6.549),
        (6.09, 6.209),
        (8.0, 8.157),
        (13.0, 13.255),
        (25.0, 25.490),
        (25.45, 25.949),
        (25.6, 25.821),
        (30.0, 30.259),
        (57.5, 57.996),
        (58.4, 58.683),
    ] {
        let h = hole(r - 5.0, 0.5, track(0.0, 10.0));
        for x in [-90.0, 0.0, 37.0] {
            for deg in [90.0, 270.0] {
                let got = h.edge((x, 0.0), deg, 100.0);
                assert!((got - side).abs() < NEAR, "r {r}: {got}, measured {side}");
            }
        }
        // the end: a corner in the direction of the track
        let got = h.edge((100.0, 0.0), 0.0, 100.0);
        assert!((got - side).abs() < NEAR, "end, r {r}: {got}");
    }
    for (tol, side) in [(0.1, 15.073), (0.5, 15.294), (2.0, 16.236)] {
        let got = hole(10.0, tol, track(0.0, 10.0)).edge((0.0, 0.0), 90.0, 100.0);
        assert!((got - side).abs() < NEAR, "tolerance {tol}: {got}");
    }
    for deg in [0.0, 10.0, 11.25, 22.5, 30.0, 45.0, 90.0] {
        let got = hole(10.0, 0.5, track(deg, 10.0)).edge((0.0, 0.0), deg + 90.0, 100.0);
        assert!((got - 15.294).abs() < NEAR, "{deg} degrees: {got}");
    }
}

#[test]
fn the_hole_of_a_pad_turns_with_it_and_a_sharp_one_has_square_corners() {
    let land = |kind| PadShape::Simple {
        kind,
        size_x: mil(80.0),
        size_y: mil(40.0),
        offset: Point::ORIGIN,
    };
    for (shape, side) in [
        (land(PadShapeKind::Round), 10.259),
        (land(PadShapeKind::RoundedRect { radius_pct: 50 }), 10.392),
        (land(PadShapeKind::Rect), 10.0),
    ] {
        for rot in [0.0, 30.0] {
            let h = hole(10.0, 0.5, |b, net| {
                let layer = Layer::Copper(0);
                let p = b.add_smd_pad(None, "1", Point::ORIGIN, layer, shape.clone(), Some(net));
                b.pad_mut(p).unwrap().rotation = rot;
            });
            let got = h.edge((0.0, 0.0), rot + 90.0, 200.0) - 20.0;
            assert!(
                (got - side).abs() < NEAR,
                "{shape:?} {rot}: {got}, measured {side}"
            );
            if side == 10.0 {
                let corner = 50f64.hypot(30.0);
                let got = h.edge((0.0, 0.0), rot + 30f64.atan2(50.0).to_degrees(), 200.0);
                assert!((got - corner).abs() < NEAR, "corner at {rot}: {got}");
            }
        }
    }
}

#[test]
fn the_sides_of_an_arc_stand_at_fixed_board_angles() {
    for start in [0.0, 13.0] {
        let h = hole(10.0, 0.5, |b, net| {
            b.add_arc(
                Layer::Copper(0),
                Point::ORIGIN,
                mil(100.0),
                start,
                start + 120.0,
                mil(10.0),
                Some(net),
            );
        });
        // outside: 40 corners, inside 32
        let half = |n: f64| (180.0 / n).to_radians().cos();
        for k in 3..=12 {
            let deg = f64::from(k) * 9.0;
            for (deg, want) in [(deg, 115.356), (deg + 4.5, 115.356 * half(40.0))] {
                let got = 100.0
                    + h.edge(
                        (
                            100.0 * deg.to_radians().cos(),
                            100.0 * deg.to_radians().sin(),
                        ),
                        deg,
                        60.0,
                    );
                assert!(
                    (got - want).abs() < NEAR,
                    "outside at {deg}: {got}, measured {want}"
                );
            }
        }
        for k in 2..=9 {
            let deg = f64::from(k) * 11.25;
            for (deg, want) in [(deg, 84.909), (deg + 5.625, 84.909 * half(32.0))] {
                let got = h.edge((0.0, 0.0), deg, 100.0);
                assert!(
                    (got - want).abs() < NEAR,
                    "inside at {deg}: {got}, measured {want}"
                );
            }
        }
    }
}

/// Vias, drilled pads, fills and free regions follow the same polygon.
#[test]
fn other_copper_follows_the_same_polygon() {
    let near = |got: f64, want: f64, what: &str| {
        assert!((got - want).abs() < NEAR, "{what}: {got}, measured {want}");
    };
    for (size, want) in [(24.0, 22.431), (50.0, 35.302)] {
        let via = hole(10.0, 0.5, |b, net| {
            b.add_via(Point::ORIGIN, mil(size), mil(10.0), Some(net));
        });
        let pad = hole(10.0, 0.5, |b, net| {
            let h = tr_model::Hole::round(mil(10.0), true);
            b.add_th_pad(
                None,
                "1",
                Point::ORIGIN,
                PadShape::round(mil(size)),
                h,
                Some(net),
            );
        });
        // a hole wider than its land counts itself
        let bare = hole(10.0, 0.5, |b, net| {
            let h = tr_model::Hole::round(mil(size), true);
            b.add_th_pad(
                None,
                "1",
                Point::ORIGIN,
                PadShape::round(mil(12.0)),
                h,
                Some(net),
            );
        });
        for (what, h) in [("via", via), ("pad", pad), ("hole", bare)] {
            for deg in [0.0, 90.0, 180.0, 270.0] {
                near(
                    h.edge((0.0, 0.0), deg, 100.0),
                    want,
                    &format!("{what} {size} at {deg}"),
                );
            }
        }
    }
    let square = |x0: f64, y0: f64, x1: f64, y1: f64| {
        Contour::rect(Rect::new(Point::mil(x0, y0), Point::mil(x1, y1)))
    };
    let fill = hole(10.0, 0.5, |b, net| {
        let (a, z) = (Point::mil(-40.0, -20.0), Point::mil(40.0, 20.0));
        b.add_fill(Layer::Copper(0), a, z, 0.0, Some(net));
    });
    let region = hole(10.0, 0.5, |b, net| {
        let s = Shape {
            outer: square(-40.0, -20.0, 40.0, 20.0),
            holes: vec![],
        };
        b.add_region(Layer::Copper(0), s, RegionKind::Copper, Some(net));
    });
    for (what, h) in [("fill", fill), ("region", region)] {
        for x in [-35.0, 0.0, 35.0] {
            near(h.edge((x, 0.0), 90.0, 100.0), 20.0 + 10.196, what);
        }
        assert!(h.copper((49.0, 29.0)), "{what}: the corner is round");
    }
    // holes wider than the land: a square one is sharp, an oval one has round ends
    for turn in [0.0, 30.0] {
        for (kind, d, ends) in [
            (HoleKind::Square, 40.0, [30.0, 30.0]),
            (
                HoleKind::Slot {
                    length: mil(60.0),
                    rotation: 0.0,
                },
                30.0,
                [15.0 + 25.490, 25.490],
            ),
        ] {
            let h = hole(10.0, 0.5, |b, net| {
                let mut h = tr_model::Hole::round(mil(d), true);
                h.kind = kind;
                let land = PadShape::round(mil(12.0));
                let p = b.add_th_pad(None, "1", Point::ORIGIN, land, h, Some(net));
                b.pad_mut(p).unwrap().rotation = turn;
            });
            for (deg, want) in [(0.0, ends[0]), (90.0, ends[1])] {
                let what = format!("{kind:?} turned {turn} at {deg}");
                near(h.edge((0.0, 0.0), turn + deg, 100.0), want, &what);
            }
        }
    }
    // a notch: closed at 10 mil, a tongue of 19.6 mil left in 40
    for (notch, tongue) in [(10.0, 0.0), (40.0, 19.6)] {
        let h = hole(10.0, 0.5, |b, net| {
            let n = notch / 2.0;
            let at = [
                (-80.0, -60.0),
                (80.0, -60.0),
                (80.0, 60.0),
                (n, 60.0),
                (n, 0.0),
                (-n, 0.0),
                (-n, 60.0),
                (-80.0, 60.0),
            ];
            let outer = Contour::from_points(at.map(|(x, y)| Point::mil(x, y)));
            let s = Shape {
                outer,
                holes: vec![],
            };
            b.add_region(Layer::Copper(0), s, RegionKind::Copper, Some(net));
        });
        if tongue == 0.0 {
            assert!(!h.copper((0.0, 40.0)), "the notch is closed");
            continue;
        }
        let half = h.edge((0.0, 40.0), 0.0, 20.0);
        assert!((2.0 * half - tongue).abs() < 0.05, "tongue {half}");
        near(
            h.edge((0.0, 40.0), 270.0, 40.0),
            40.0 - 10.196,
            "end of the tongue",
        );
        // the inner corner is sharp
        assert!(h.copper((9.7, 10.3)), "inner corner");
    }
}

/// Only the sides near a tile are looked at: the tiles together still cut the hole of the whole region.
#[test]
fn a_region_over_many_tiles_gets_the_same_hole_in_each() {
    let mut b = Board::builder(2, mm(1.6));
    let at = |x: f64, y: f64| Point::new(mil(x), mil(y));
    b.outline_rect(Rect::new(at(-900.0, -900.0), at(900.0, 900.0)));
    let (gnd, sig) = (b.net("GND"), b.net("SIG"));
    let gap = mil(10.0);
    b.add_rule("c", 1, Scope::All, Scope::All, RuleKind::Clearance { gap });
    // a star of 120 sides with a round hole
    let ring = |n: u32, near: f64, far: f64| {
        let corner = |k: u32| {
            let (s, c) = (f64::from(k) / f64::from(n) * std::f64::consts::TAU).sin_cos();
            let r = if k.is_multiple_of(2) { far } else { near };
            at(r * c, r * s)
        };
        Contour::from_points((0..n).map(corner).collect::<Vec<_>>())
    };
    let star = Shape {
        outer: ring(120, 600.0, 700.0),
        holes: vec![ring(24, 200.0, 200.0)],
    };
    b.add_region(Layer::Copper(0), star, RegionKind::Copper, Some(sig));
    let area = Contour::rect(Rect::new(at(-800.0, -800.0), at(800.0, 800.0)));
    let settings = PourSettings {
        remove_dead_copper: false,
        ..PourSettings::default()
    };
    let id = b.add_polygon("P", Layer::Copper(0), area, Some(gnd), settings);
    let g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    let copper = |tile: f64| -> f64 {
        let fill = PourCache::new(mil(tile))
            .pour(&g, b.board(), id, &rule)
            .unwrap();
        let area = |s: &Shape| {
            let s = Geo::Polygon(tr_geom::model::poly_of(s, 100));
            tr_geom::boolean::area(&tr_geom::boolean::to_polys(&s, tr_geom::shape::UM, false))
        };
        fill.iter().map(area).sum()
    };
    let whole = copper(4000.0);
    for tile in [47.0, 130.0, 500.0] {
        let tiled = copper(tile);
        assert!(
            (tiled - whole).abs() < 1e-6 * whole,
            "{tile}: {tiled}, whole {whole}"
        );
    }
}
