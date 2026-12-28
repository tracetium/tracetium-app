//! Pour behaviour on small model boards (tr-model board → pour_polygon /
//! PourCache), checked against exact geometry:
//! * a hatched pour never puts copper into a polygon cut-out, a board cut-out
//!   or a pour keep-out, also when the clearance rule is 0;
//! * the gap between pour copper and other-net pads (rounded rectangle,
//!   custom shape) and the board edge equals the rule: never less, and not
//!   more than the chord tolerance of the outline above it;
//! * a re-pour after an edit (a track routed through the pour) keeps the
//!   clearance and equals a fresh pour; a piece cut off by a keep-out with no
//!   same-net object is removed as dead copper; with a neck width no copper
//!   is left in an acute corner where the pour would be narrower than it;
//! * a clearance rule scoped by net class is applied by the pour, other nets
//!   keep the general rule.

use tr_geom::boolean::{self, Shapes};
use tr_geom::dist::{contains_point, distance};
use tr_geom::model::{from_model, pad_shape, poly_of, pour_polygon, ModelClearance, PourCache};
use tr_geom::shape::{Shape as GShape, MM, UM};
use tr_geom::synth::Rng;
use tr_model::*;

/// Chord tolerance used to turn shapes into polygons for the checks.
const TOL: Coord = UM;
/// Allowed rounding of the overlay below the rule (nm grid).
const SLACK: f64 = 2.0 * UM as f64 / 1000.0;

fn gpoly(s: &tr_model::Shape) -> GShape {
    GShape::Polygon(poly_of(s, TOL))
}

fn polys(s: &tr_model::Shape) -> Shapes {
    boolean::to_polys(&gpoly(s), TOL, false)
}

fn copper(fill: &[tr_model::Shape]) -> Shapes {
    let mut all = Shapes::new();
    for s in fill {
        all = boolean::union(&all, &polys(s));
    }
    all
}

fn overlap_area(fill: &[tr_model::Shape], obstacle: &tr_model::Shape) -> f64 {
    boolean::area(&boolean::intersection(&copper(fill), &polys(obstacle)))
}

fn min_distance(fill: &[tr_model::Shape], s: &GShape) -> f64 {
    fill.iter()
        .map(|f| distance(&gpoly(f), s))
        .fold(f64::INFINITY, f64::min)
}

fn inside(fill: &[tr_model::Shape], p: Point) -> bool {
    fill.iter().any(|s| contains_point(&gpoly(s), p))
}

fn rect_shape(x0: Coord, y0: Coord, x1: Coord, y1: Coord) -> tr_model::Shape {
    tr_model::Shape::new(Contour::rect(Rect::new(
        Point::new(x0, y0),
        Point::new(x1, y1),
    )))
}

fn clearance_rule(b: &mut BoardBuilder, gap: Coord) {
    b.add_rule(
        "all",
        9,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap },
    );
}

fn solid() -> PourSettings {
    PourSettings {
        connect: Some(ConnectStyle::Direct),
        ..PourSettings::default()
    }
}

fn hatched() -> PourSettings {
    PourSettings {
        fill: PourFill::Hatched {
            track_width: 250 * UM,
            grid: MM,
            hatch_45: false,
            lines: HatchLines::default(),
        },
        ..solid()
    }
}

/// Board 40 × 30 mm, GND pour over all of it on the top layer, a GND via
/// at (2 mm, 2 mm) so the main copper is anchored.
fn base(gap: Coord, settings: PourSettings) -> (BoardBuilder, PolygonId, NetId) {
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(40 * MM, 30 * MM)));
    let gnd = b.net("GND");
    clearance_rule(&mut b, gap);
    b.add_via(Point::new(2 * MM, 2 * MM), 600 * UM, 300 * UM, Some(gnd));
    let poly = b.add_polygon(
        "GND",
        Layer::Copper(0),
        Contour::rect(Rect::new(Point::new(0, 0), Point::new(40 * MM, 30 * MM))),
        Some(gnd),
        settings,
    );
    (b, poly, gnd)
}

fn fill_of(b: &BoardBuilder, poly: PolygonId) -> Vec<tr_model::Shape> {
    let g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    pour_polygon(&g, b.board(), poly, &rule).expect("pour gives copper")
}

#[test]
fn hatched_pour_stays_out_of_cutouts_and_keepouts_also_at_clearance_zero() {
    for gap in [0, 250 * UM] {
        for seed in 1..=12u64 {
            let mut r = Rng::new(seed);
            let at = |r: &mut Rng| {
                let x = r.range(6 * MM, 30 * MM);
                let y = r.range(6 * MM, 22 * MM);
                let w = r.range(2 * MM, 6 * MM);
                let h = r.range(2 * MM, 6 * MM);
                (x, y, x + w, y + h)
            };
            let (b_cut, p_cut, k_out) = (at(&mut r), at(&mut r), at(&mut r));
            for fill in [hatched(), solid()] {
                let (mut b, poly, _) = base(gap, fill);
                let board_cut = rect_shape(b_cut.0, b_cut.1, b_cut.2, b_cut.3);
                b.add_cutout(board_cut.outer.clone());
                let poly_cut = rect_shape(p_cut.0, p_cut.1, p_cut.2, p_cut.3);
                b.add_region(
                    Layer::Copper(0),
                    poly_cut.clone(),
                    RegionKind::PolygonCutout,
                    None,
                );
                let keep = rect_shape(k_out.0, k_out.1, k_out.2, k_out.3);
                b.add_keepout(
                    LayerSet::One(Layer::Copper(0)),
                    KeepoutGeom::Area(keep.clone()),
                    KeepoutRestrict::default(),
                );
                let f = fill_of(&b, poly);
                assert!(
                    boolean::area(&copper(&f)) > (10 * MM) as f64 * (10 * MM) as f64,
                    "gap {gap} seed {seed}: the pour gives copper"
                );
                for (what, s) in [
                    ("board cut-out", &board_cut),
                    ("polygon cut-out", &poly_cut),
                    ("keep-out", &keep),
                ] {
                    let a = overlap_area(&f, s);
                    assert!(
                        a <= (UM as f64) * (UM as f64),
                        "gap {gap} seed {seed} {:?}: {a} units² of copper inside the {what}",
                        fill.fill
                    );
                }
            }
        }
    }
}

#[test]
fn pour_gap_to_rounded_rect_and_custom_pads_and_board_edge_equals_the_rule() {
    const GAP: Coord = 300 * UM;
    const EDGE: Coord = 500 * UM;
    let (mut b, poly, _) = base(GAP, solid());
    b.add_rule(
        "edge",
        1,
        Scope::All,
        Scope::All,
        RuleKind::BoardOutlineClearance { gap: EDGE },
    );
    let sig = b.net("SIG");
    let mut pads = Vec::new();
    for (k, pct) in [25u8, 50, 100].into_iter().enumerate() {
        let pos = Point::new((8 + 8 * k as i64) * MM, 10 * MM);
        let ps = PadShape::Simple {
            kind: PadShapeKind::RoundedRect { radius_pct: pct },
            size_x: 3 * MM,
            size_y: 1500 * UM,
            offset: Point::ORIGIN,
        };
        let id = b.add_smd_pad(None, "1", pos, Layer::Copper(0), ps.clone(), Some(sig));
        pads.push((format!("rounded rect {pct} %"), id, ps, pos));
    }
    // custom shape: an L with a concave corner, relative to the pad centre
    let l = tr_model::Shape::new(Contour::from_points([
        Point::new(-1500 * UM, -1500 * UM),
        Point::new(1500 * UM, -1500 * UM),
        Point::new(1500 * UM, -500 * UM),
        Point::new(-500 * UM, -500 * UM),
        Point::new(-500 * UM, 1500 * UM),
        Point::new(-1500 * UM, 1500 * UM),
    ]));
    let pos = Point::new(20 * MM, 20 * MM);
    let ps = PadShape::Custom { shape: l };
    let id = b.add_smd_pad(None, "2", pos, Layer::Copper(0), ps.clone(), Some(sig));
    pads.push(("custom shape".into(), id, ps, pos));
    let f = fill_of(&b, poly);
    let tol = tr_geom::model::pour_tol(PourSettings::default().arc_tolerance);
    for (what, _id, ps, pos) in &pads {
        let s = pad_shape(ps, *pos, 0.0);
        let d = min_distance(&f, &s);
        assert!(
            d >= GAP as f64 - SLACK,
            "{what}: pour {d} from the pad, rule {GAP}"
        );
        assert!(
            d <= (GAP + 2 * tol + UM) as f64,
            "{what}: pour {d} from the pad, more than the rule {GAP} + chord tolerance"
        );
    }
    // board edge: the outline as four thin edges
    let edges = [
        (Point::new(0, 0), Point::new(40 * MM, 0)),
        (Point::new(40 * MM, 0), Point::new(40 * MM, 30 * MM)),
        (Point::new(40 * MM, 30 * MM), Point::new(0, 30 * MM)),
        (Point::new(0, 30 * MM), Point::new(0, 0)),
    ];
    for (k, (a, z)) in edges.into_iter().enumerate() {
        let e = GShape::Capsule { a, b: z, hw: 0 };
        let d = min_distance(&f, &e);
        assert!(
            d >= EDGE as f64 - SLACK,
            "edge {k}: pour {d} from the board edge, rule {EDGE}"
        );
        assert!(
            d <= (EDGE + 2 * tol + UM) as f64,
            "edge {k}: pour {d} from the board edge, more than the rule {EDGE} + chord tolerance"
        );
    }
}

#[test]
fn repour_after_routing_a_track_through_keeps_the_clearance_and_equals_a_fresh_pour() {
    const GAP: Coord = 300 * UM;
    let (mut b, poly, _) = base(GAP, solid());
    let sig = b.net("SIG");
    let _ = b.take_changes();
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(5 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    let _ = b.take_changes();
    let before = b.board().polygon(poly).unwrap().fill.clone().unwrap();
    let probe = Point::new(20 * MM, 15 * MM);
    assert!(inside(&before, probe), "copper where the track will go");
    // route a signal track across the pour, then repour incrementally
    let (a, z, w) = (
        Point::new(5 * MM, 15 * MM),
        Point::new(35 * MM, 15 * MM),
        250 * UM,
    );
    b.add_track(Layer::Copper(0), a, z, w, Some(sig));
    let _ = cache.apply(&mut g, &mut b, &rule);
    let after = b.board().polygon(poly).unwrap().fill.clone().unwrap();
    assert!(!inside(&after, probe), "the repour cleared the new track");
    let trk = GShape::Capsule { a, b: z, hw: w / 2 };
    let d = min_distance(&after, &trk);
    assert!(
        d >= GAP as f64 - SLACK,
        "repour {d} from the track, rule {GAP}"
    );
    // a fresh pour of the edited board gives the same copper
    let fresh = fill_of(&b, poly);
    let x = boolean::area(&boolean::xor(&copper(&after), &copper(&fresh)));
    assert!(
        x <= (10 * UM) as f64 * (10 * UM) as f64,
        "incremental repour differs from a fresh pour by {x} units²"
    );
}

#[test]
fn piece_cut_off_by_a_keepout_without_a_same_net_object_is_removed() {
    let walled = |remove: bool| {
        let mut s = solid();
        s.remove_dead_copper = remove;
        let (mut b, poly, _) = base(300 * UM, s);
        // a keep-out wall across the board at x = 30..31 mm: the right part has no GND object
        let wall = rect_shape(30 * MM, -MM, 31 * MM, 31 * MM);
        b.add_keepout(
            LayerSet::One(Layer::Copper(0)),
            KeepoutGeom::Area(wall),
            KeepoutRestrict::default(),
        );
        fill_of(&b, poly)
    };
    let f = walled(true);
    assert!(
        inside(&f, Point::new(15 * MM, 15 * MM)),
        "anchored part kept"
    );
    assert!(
        !inside(&f, Point::new(35 * MM, 15 * MM)),
        "dead copper beyond the keep-out removed"
    );
    // without dead-copper removal the piece is there (the probe is valid)
    let f = walled(false);
    assert!(inside(&f, Point::new(35 * MM, 15 * MM)), "piece exists");
}

#[test]
fn acute_corner_leaves_no_copper_narrower_than_the_neck_width() {
    const GAP: Coord = 200 * UM;
    const NECK: Coord = 500 * UM;
    for neck in [0, NECK] {
        let mut s = solid();
        s.min_neck = neck;
        let (mut b, poly, _) = base(GAP, s);
        let sig = b.net("SIG");
        // two signal tracks from (10, 15) mm opening at about 20° to the right
        let apex = Point::new(10 * MM, 15 * MM);
        let w = 200 * UM;
        b.add_track(
            Layer::Copper(0),
            apex,
            Point::new(30 * MM, 18 * MM + 500 * UM),
            w,
            Some(sig),
        );
        b.add_track(
            Layer::Copper(0),
            apex,
            Point::new(30 * MM, 11 * MM + 500 * UM),
            w,
            Some(sig),
        );
        let f = fill_of(&b, poly);
        // on the bisector y = 15 mm: half opening ≈ 10°, the copper between the tracks at
        // x is about 2·((x − 10 mm)·tan 10° − (w/2 + GAP)/cos 10°) wide
        // ≈ 0.39 mm wide, below the neck, and left of the round end the opening leaves (12.975 mm: half the neck
        // before the place where the copper is as wide as it)
        let narrow = Point::new(12_900 * UM, 15 * MM);
        let wide = Point::new(25 * MM, 15 * MM); // ≈ 4.5 mm wide
        assert!(
            inside(&f, wide),
            "neck {neck}: wide part of the corner poured"
        );
        if neck == 0 {
            assert!(
                inside(&f, narrow),
                "without neck removal the thin part is poured"
            );
        } else {
            assert!(
                !inside(&f, narrow),
                "neck {neck}: copper left where the corner is narrower than the neck width"
            );
        }
    }
}

#[test]
fn net_class_scoped_clearance_is_applied_by_the_pour() {
    const GAP: Coord = 200 * UM;
    const HV_GAP: Coord = MM;
    let (mut b, poly, _) = base(GAP, solid());
    let hv = b.net("HV");
    let sig = b.net("SIG");
    b.add_net_class("HighVoltage", vec![hv]);
    b.add_rule(
        "hv",
        1,
        Scope::NetClass("HighVoltage".into()),
        Scope::All,
        RuleKind::Clearance { gap: HV_GAP },
    );
    let w = 250 * UM;
    let t_hv = (Point::new(5 * MM, 10 * MM), Point::new(35 * MM, 10 * MM));
    let t_sig = (Point::new(5 * MM, 20 * MM), Point::new(35 * MM, 20 * MM));
    b.add_track(Layer::Copper(0), t_hv.0, t_hv.1, w, Some(hv));
    b.add_track(Layer::Copper(0), t_sig.0, t_sig.1, w, Some(sig));
    let f = fill_of(&b, poly);
    let d_hv = min_distance(
        &f,
        &GShape::Capsule {
            a: t_hv.0,
            b: t_hv.1,
            hw: w / 2,
        },
    );
    let d_sig = min_distance(
        &f,
        &GShape::Capsule {
            a: t_sig.0,
            b: t_sig.1,
            hw: w / 2,
        },
    );
    assert!(
        d_hv >= HV_GAP as f64 - SLACK,
        "class-scoped rule: pour {d_hv} from the HighVoltage track, rule {HV_GAP}"
    );
    assert!(
        d_sig >= GAP as f64 - SLACK && d_sig < (HV_GAP / 2) as f64,
        "other nets keep the general rule: pour {d_sig} from the signal track, rule {GAP}"
    );
}
