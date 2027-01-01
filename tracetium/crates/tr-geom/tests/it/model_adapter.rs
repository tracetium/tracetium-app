//! tr-model → tr-geom adapters: pad / via / track conversion, incremental
//! sync, rule-based clearance with overrides, polygon pour end-to-end.

use std::collections::BTreeMap;
use tr_geom::board::Kind;
use tr_geom::boolean;
use tr_geom::dist::{contains_point, distance};
use tr_geom::drc::{check_board, check_object, ClearanceRule};
use tr_geom::model::{from_model, gid, pad_shape, pour_polygon, sync, ModelClearance};
use tr_geom::shape::*;
use tr_model::*;

fn bb(s: &tr_geom::shape::Shape) -> BBox {
    s.bbox()
}

#[test]
fn pad_shapes_convert_with_rotation_and_offset() {
    let c = Point::new(10 * MM, 5 * MM);
    // rect 2 x 1 mm rotated 90° -> 1 x 2 mm
    let r = pad_shape(&PadShape::rect(2 * MM, MM), c, 90.0);
    let b = bb(&r);
    assert_eq!((b.max.x - b.min.x, b.max.y - b.min.y), (MM, 2 * MM));
    // obround 3 x 1 mm -> capsule, rotated 90°
    let o = PadShape::Simple {
        kind: PadShapeKind::Round,
        size_x: 3 * MM,
        size_y: MM,
        offset: Point::new(0, 0),
    };
    match pad_shape(&o, c, 90.0) {
        tr_geom::shape::Shape::Capsule { a, b, hw } => {
            assert_eq!(hw, MM / 2);
            assert_eq!((a.x, b.x), (c.x, c.x));
            assert_eq!((a.y - b.y).abs(), 2 * MM);
        }
        s => panic!("expected capsule, got {s:?}"),
    }
    // offset rotates with the pad
    let off = PadShape::Simple {
        kind: PadShapeKind::Round,
        size_x: MM,
        size_y: MM,
        offset: Point::new(MM, 0),
    };
    match pad_shape(&off, c, 90.0) {
        tr_geom::shape::Shape::Circle { c: q, r } => {
            assert_eq!(q, Point::new(c.x, c.y + MM));
            assert_eq!(r, MM / 2);
        }
        s => panic!("expected circle, got {s:?}"),
    }
    // chamfer only the top-right corner: area = full - k²/2
    let ch = PadShape::Simple {
        kind: PadShapeKind::Chamfered {
            chamfer_pct: 50,
            corners: 0b0010,
        },
        size_x: 2 * MM,
        size_y: 2 * MM,
        offset: Point::new(0, 0),
    };
    let s = pad_shape(&ch, c, 0.0);
    let a = boolean::area(&boolean::to_polys(&s, UM, false));
    let k = (MM / 2) as f64;
    assert!(
        (a - (4.0 * (MM as f64).powi(2) - k * k / 2.0)).abs() < 1e-6 * a,
        "{a}"
    );
    assert!(!contains_point(
        &s,
        Point::new(c.x + MM - UM, c.y + MM - UM)
    ));
    assert!(contains_point(&s, Point::new(c.x - MM + UM, c.y + MM - UM)));
    // rounded rect 100 % = stadium core
    let rr = PadShape::Simple {
        kind: PadShapeKind::RoundedRect { radius_pct: 100 },
        size_x: 2 * MM,
        size_y: MM,
        offset: Point::new(0, 0),
    };
    let d = distance(
        &pad_shape(&rr, c, 0.0),
        &tr_geom::shape::Shape::Circle {
            c: Point::new(c.x + 2 * MM, c.y),
            r: 0,
        },
    );
    assert!((d - MM as f64).abs() < 1.0, "{d}");
    // custom pad: L shape, rotated 180°
    let l = tr_model::Shape::new(Contour::from_points([
        Point::new(0, 0),
        Point::new(2 * MM, 0),
        Point::new(2 * MM, MM / 2),
        Point::new(MM / 2, MM / 2),
        Point::new(MM / 2, 2 * MM),
        Point::new(0, 2 * MM),
    ]));
    let s = pad_shape(&PadShape::Custom { shape: l }, c, 180.0);
    assert!(contains_point(&s, Point::new(c.x - MM, c.y - MM / 4)));
    assert!(!contains_point(&s, Point::new(c.x - MM, c.y - MM)));
}

#[test]
fn through_pad_and_via_get_per_layer_parts() {
    let mut b = Board::builder(4, MM * 16 / 10);
    let n = b.net("A");
    let p = b.add_th_pad(
        None,
        "1",
        Point::new(0, 0),
        PadShape::round(2 * MM),
        Hole::round(MM, true),
        Some(n),
    );
    if let PadStack::Through { per_layer, mid, .. } = &mut b.pad_mut(p).unwrap().stack {
        *mid = PadShape::round(1500 * UM);
        per_layer.insert(2, PadShape::rect(MM * 3 / 2, MM * 3 / 2));
    }
    let v = b.add_via(Point::new(5 * MM, 0), 600 * UM, 300 * UM, Some(n));
    let mut pl = BTreeMap::new();
    pl.insert(1u8, 500 * UM);
    b.via_mut(v).unwrap().per_layer = pl;
    let blind = b.add_via_span(Point::new(9 * MM, 0), 500 * UM, 200 * UM, 0, 1, None);
    let g = from_model(&b.build());
    let po = g.get(gid(p)).unwrap();
    assert_eq!(po.kind, Kind::Pad);
    assert_eq!(
        po.parts.len(),
        3,
        "{:?}",
        po.parts.iter().map(|x| x.layers).collect::<Vec<_>>()
    );
    assert_eq!(po.part_on(0).unwrap().layers.0, 0b1001);
    assert!(matches!(
        po.part_on(2).unwrap().shape,
        tr_geom::shape::Shape::Rect { .. }
    ));
    let vo = g.get(gid(v)).unwrap();
    assert_eq!(vo.parts.len(), 2);
    assert!(
        matches!(vo.part_on(1).unwrap().shape, tr_geom::shape::Shape::Circle { r, .. } if r == 250 * UM)
    );
    let bo = g.get(gid(blind)).unwrap();
    assert_eq!(bo.layers().0, 0b0011);
    assert_eq!(g.index.query_point(3, Point::new(9 * MM, 0)).count(), 0);
    assert_eq!(g.index.query_point(1, Point::new(9 * MM, 0)).count(), 1);
}

#[test]
fn sync_follows_model_edits() {
    let mut b = Board::builder(2, MM * 16 / 10);
    let a = b.net("A");
    let c = b.net("B");
    let t = b.add_track(
        Layer::Copper(0),
        Point::new(0, 0),
        Point::new(10 * MM, 0),
        200 * UM,
        Some(a),
    );
    let u = b.add_track(
        Layer::Copper(0),
        Point::new(0, 2 * MM),
        Point::new(10 * MM, 2 * MM),
        200 * UM,
        Some(c),
    );
    let mut g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    assert!(check_board(&g, &rule).is_empty());
    // move u close to t
    {
        let tr = b.track_mut(u).unwrap();
        tr.start.y = 300 * UM;
        tr.end.y = 300 * UM;
    }
    let ch = sync(&mut g, b.board(), u.into());
    assert_eq!(ch.len(), 2);
    let v = check_object(&g, gid(u), &rule);
    assert_eq!(v.len(), 1);
    assert!((v[0].actual - (100 * UM) as f64).abs() < 1.0);
    assert_eq!(v[0].required, mil(10.0));
    // net change to A: same net, no violation
    b.track_mut(u).unwrap().net = Some(a);
    sync(&mut g, b.board(), u.into());
    assert!(check_board(&g, &rule).is_empty());
    // add an arc of net B crossing t, then remove it
    let arc = b.add_arc(
        Layer::Copper(0),
        Point::new(5 * MM, 0),
        MM,
        0.0,
        180.0,
        200 * UM,
        Some(c),
    );
    sync(&mut g, b.board(), arc.into());
    assert_eq!(check_object(&g, gid(arc), &rule).len(), 2);
    b.remove(arc);
    assert_eq!(sync(&mut g, b.board(), arc.into()).len(), 1);
    assert!(g.get(gid(arc)).is_none());
    assert!(check_board(&g, &rule).is_empty());
    let _ = t;
}

#[test]
fn clearance_rules_and_pad_override() {
    let mut b = Board::builder(2, MM * 16 / 10);
    let a = b.net("A");
    let c = b.net("B");
    b.add_rule(
        "ab",
        1,
        Scope::Net("A".into()),
        Scope::Net("B".into()),
        RuleKind::Clearance { gap: MM },
    );
    b.add_rule(
        "bot",
        2,
        Scope::All,
        Scope::Layer(Layer::Copper(1)),
        RuleKind::Clearance { gap: 400 * UM },
    );
    let q = b.query_rule_check();
    let rule = ModelClearance::new(b.board());
    for (x, y) in [
        (Some(a), Some(c)),
        (Some(c), Some(a)),
        (None, Some(a)),
        (None, None),
        (Some(c), None),
    ] {
        for l in 0..2u8 {
            assert_eq!(
                rule.between(x, y, l),
                b.board().clearance(x, y, Layer::Copper(l))
            );
        }
    }
    assert_eq!(rule.between(Some(c), Some(a), 0), MM);
    assert_eq!(rule.between(None, Some(a), 1), 400 * UM);
    // the raw-query rule never matches, so it does not widen the search radius
    assert!(q > MM);
    assert_eq!(rule.max_rule(), MM);
    // per-pad override raises the requirement
    let p = b.add_smd_pad(
        None,
        "1",
        Point::new(0, 0),
        Layer::Copper(0),
        PadShape::round(MM),
        None,
    );
    b.pad_mut(p).unwrap().clearance = Some(2 * MM);
    let t = b.add_track(
        Layer::Copper(0),
        Point::new(2 * MM, -MM),
        Point::new(2 * MM, MM),
        200 * UM,
        None,
    );
    let g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    assert_eq!(rule.max_rule(), 2 * MM);
    let v = check_board(&g, &rule);
    assert_eq!(v.len(), 1);
    assert_eq!((v[0].a, v[0].b, v[0].required), (gid(p), gid(t), 2 * MM));
}

trait QueryRuleCheck {
    /// Adds a rule with a raw query scope (skipped by the model's resolver)
    /// and returns its gap.
    fn query_rule_check(&mut self) -> Coord;
}
impl QueryRuleCheck for BoardBuilder {
    fn query_rule_check(&mut self) -> Coord {
        // a predicate the model cannot evaluate (since tr-model 0.4 simple queries like InNet('A') do match)
        self.add_rule(
            "raw",
            0,
            Scope::Query("HasPad('X-1')".into()),
            Scope::All,
            RuleKind::Clearance { gap: 3 * MM },
        );
        3 * MM
    }
}

#[test]
fn polygon_pour_end_to_end() {
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(40 * MM, 30 * MM)));
    // Outline clipping requires an active edge rule; an unconstrained polygon may extend beyond the board.
    b.add_rule(
        "Edge",
        1,
        Scope::All,
        Scope::All,
        RuleKind::BoardOutlineClearance { gap: 250 * UM },
    );
    let gnd = b.net("GND");
    let sig = b.net("SIG");
    // a board cut-out, a polygon cut-out on top, a keepout restricting pours
    b.add_cutout(Contour::rect(Rect::new(
        Point::new(30 * MM, 20 * MM),
        Point::new(35 * MM, 25 * MM),
    )));
    b.add_region(
        Layer::Copper(0),
        tr_model::Shape::new(Contour::rect(Rect::new(
            Point::new(2 * MM, 20 * MM),
            Point::new(8 * MM, 26 * MM),
        ))),
        RegionKind::PolygonCutout,
        None,
    );
    b.add_keepout(
        LayerSet::One(Layer::Copper(0)),
        KeepoutGeom::Area(tr_model::Shape::new(Contour::circle(
            Point::new(20 * MM, 25 * MM),
            2 * MM,
        ))),
        KeepoutRestrict::default(),
    );
    let pad = b.add_smd_pad(
        None,
        "1",
        Point::new(10 * MM, 10 * MM),
        Layer::Copper(0),
        PadShape::rect(MM, MM),
        Some(gnd),
    );
    let other = b.add_track(
        Layer::Copper(0),
        Point::new(15 * MM, 5 * MM),
        Point::new(15 * MM, 15 * MM),
        250 * UM,
        Some(sig),
    );
    let settings = PourSettings {
        connect: Some(ConnectStyle::Relief {
            conductor_width: 300 * UM,
            entries: 4,
            air_gap: 300 * UM,
        }),
        ..PourSettings::default()
    };
    // outline larger than the board: clipped to the board
    let poly = b.add_polygon(
        "GND",
        Layer::Copper(0),
        Contour::rect(Rect::new(
            Point::new(-5 * MM, -5 * MM),
            Point::new(45 * MM, 35 * MM),
        )),
        Some(gnd),
        settings,
    );
    let g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    let fill = pour_polygon(&g, b.board(), poly, &rule).expect("poured");
    assert!(!fill.is_empty());
    let geo: Vec<Poly> = fill
        .iter()
        .map(|s| tr_geom::model::poly_of(s, UM))
        .collect();
    let inside = |p: Point| {
        geo.iter()
            .any(|q| contains_point(&tr_geom::shape::Shape::Polygon(q.clone()), p))
    };
    assert!(inside(Point::new(MM, MM)));
    assert!(!inside(Point::new(-MM, MM)), "outside the board");
    assert!(!inside(Point::new(100 * UM, MM)), "edge clearance margin");
    assert!(!inside(Point::new(32 * MM, 22 * MM)), "board cut-out");
    assert!(!inside(Point::new(5 * MM, 23 * MM)), "polygon cut-out");
    assert!(!inside(Point::new(20 * MM, 25 * MM)), "keepout");
    assert!(
        inside(Point::new(10 * MM, 10 * MM)),
        "pad centre connected through spokes"
    );
    assert!(
        !inside(Point::new(10 * MM + 650 * UM, 10 * MM)),
        "relief gap (spokes at 45°)"
    );
    // store the fill in the model; the geometry board picks it up as a pour object
    b.polygon_mut(poly).unwrap().fill = Some(fill);
    let mut g = from_model(b.board());
    let po = g.get(gid(poly)).expect("pour object");
    assert_eq!(po.kind, Kind::Pour);
    // poured copper respects the clearance to the other-net track (DRC clean)
    let rule = ModelClearance::new(b.board());
    let v = check_board(&g, &rule);
    assert!(v.is_empty(), "{v:?}");
    // moving the track into the pour is a violation; re-pour fixes it
    {
        let t = b.track_mut(other).unwrap();
        t.start.x = 25 * MM;
        t.end.x = 25 * MM;
    }
    sync(&mut g, b.board(), other.into());
    assert!(!check_object(&g, gid(other), &rule).is_empty());
    let fill = pour_polygon(&g, b.board(), poly, &rule).unwrap();
    b.polygon_mut(poly).unwrap().fill = Some(fill);
    sync(&mut g, b.board(), poly.into());
    assert!(check_board(&g, &rule).is_empty());
    let _ = pad;
}

#[test]
fn pour_all_respects_priority_and_is_stable() {
    use tr_geom::model::{pour_all, pour_order};
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 20 * MM)));
    let a = b.net("A");
    let c = b.net("B");
    b.add_via(Point::new(5 * MM, 10 * MM), 600 * UM, 300 * UM, Some(a));
    b.add_via(Point::new(25 * MM, 10 * MM), 600 * UM, 300 * UM, Some(c));
    let hatched = PourSettings {
        priority: 1,
        fill: PourFill::Hatched {
            track_width: 300 * UM,
            grid: MM,
            hatch_45: true,
            lines: Default::default(),
        },
        ..PourSettings::default()
    };
    // B (priority 1, hatched) is created first but pours after A (priority 0)
    let pb = b.add_polygon(
        "B",
        Layer::Copper(0),
        Contour::rect(Rect::new(
            Point::new(10 * MM, 0),
            Point::new(30 * MM, 20 * MM),
        )),
        Some(c),
        hatched,
    );
    let pa = b.add_polygon(
        "A",
        Layer::Copper(0),
        Contour::rect(Rect::new(Point::new(0, 0), Point::new(20 * MM, 20 * MM))),
        Some(a),
        PourSettings::default(),
    );
    assert_eq!(pour_order(b.board()), vec![pa, pb]);
    let mut g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    pour_all(&mut g, &mut b, &rule);
    let fa = b.board().polygon(pa).unwrap().fill.clone().unwrap();
    let fb = b.board().polygon(pb).unwrap().fill.clone().unwrap();
    // A owns the overlap; B keeps clearance from A's copper
    let in_fill = |f: &Vec<tr_model::Shape>, p: Point| {
        f.iter().any(|s| {
            contains_point(
                &tr_geom::shape::Shape::Polygon(tr_geom::model::poly_of(s, UM)),
                p,
            )
        })
    };
    assert!(in_fill(&fa, Point::new(15 * MM, 10 * MM)));
    assert!(!in_fill(&fb, Point::new(15 * MM, 10 * MM)));
    assert!(
        check_board(&g, &rule).is_empty(),
        "{:?}",
        check_board(&g, &rule)
    );
    // second run: A ignores B's (later) fill, so nothing changes
    pour_all(&mut g, &mut b, &rule);
    assert_eq!(b.board().polygon(pa).unwrap().fill.as_ref().unwrap(), &fa);
    assert_eq!(b.board().polygon(pb).unwrap().fill.as_ref().unwrap(), &fb);
}

#[test]
fn board_edge_clearance_in_drc_and_pour() {
    use tr_geom::model::{check_board_edge, OUTLINE_ID};
    let mut b = Board::builder(2, MM * 16 / 10);
    let c0 = Point::new(15 * MM, 15 * MM);
    b.outline(Contour::circle(c0, 15 * MM));
    b.add_rule(
        "edge",
        1,
        Scope::All,
        Scope::All,
        RuleKind::BoardOutlineClearance { gap: 500 * UM },
    );
    let gnd = b.net("GND");
    let near = b.add_track(
        Layer::Copper(0),
        Point::new(15 * MM, 15 * MM + 14_600 * UM),
        Point::new(15 * MM - MM, 15 * MM + 14_550 * UM),
        100 * UM,
        Some(gnd),
    );
    let out = b.add_track(
        Layer::Copper(1),
        Point::new(15 * MM, 25 * MM),
        Point::new(15 * MM, 31 * MM),
        200 * UM,
        Some(gnd),
    );
    let fine = b.add_track(
        Layer::Copper(0),
        Point::new(10 * MM, 15 * MM),
        Point::new(20 * MM, 15 * MM),
        200 * UM,
        Some(gnd),
    );
    let poly = b.add_polygon(
        "GND",
        Layer::Copper(1),
        Contour::rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 30 * MM))),
        Some(gnd),
        PourSettings::default(),
    );
    let g = from_model(b.board());
    let v = check_board_edge(&g, b.board());
    let ids: Vec<_> = v.iter().map(|x| (x.a, x.b)).collect();
    assert!(ids.contains(&(gid(near), OUTLINE_ID)), "{v:?}");
    assert!(ids.contains(&(gid(out), OUTLINE_ID)));
    assert!(!ids.iter().any(|x| x.0 == gid(fine)));
    let o = v.iter().find(|x| x.a == gid(out)).unwrap();
    assert_eq!(o.actual, 0.0);
    let n = v.iter().find(|x| x.a == gid(near)).unwrap();
    assert!(
        n.actual > 300.0 * UM as f64 && n.actual < 450.0 * UM as f64,
        "{}",
        n.actual
    );
    // the pour keeps the edge clearance (the out-of-board track is cleared too)
    let rule = ModelClearance::new(b.board());
    let fill = pour_polygon(&g, b.board(), poly, &rule).unwrap();
    let rmax = fill
        .iter()
        .flat_map(|s| s.outer.vertices.iter())
        .map(|v| (v.p - c0).len())
        .fold(0.0f64, f64::max);
    assert!(
        rmax <= (14_500 * UM) as f64 + 2.0 * NM as f64,
        "pour reaches {rmax}"
    );
    assert!(rmax > (14_400 * UM) as f64);
    b.polygon_mut(poly).unwrap().fill = Some(fill);
    let g = from_model(b.board());
    assert!(!check_board_edge(&g, b.board())
        .iter()
        .any(|x| x.a == gid(poly)));
}

#[test]
fn pour_cache_incremental_equals_fresh() {
    use tr_geom::model::PourCache;
    use tr_geom::synth::{generate, GenSpec};
    let s = generate(&GenSpec {
        n_layers: 2,
        size: 30 * MM,
        pads: 200,
        tracks: 800,
        vias: 60,
        nets: 40,
        seed: 11,
    });
    let mut b = BoardBuilder::from_board(s.board);
    let n2 = b.board().net_by_name("N2").unwrap().id;
    // GND pour over the whole board (priority 0) and an N2 pour overlapping it (priority 1)
    let pa = b.add_polygon(
        "GND",
        Layer::Copper(0),
        Contour::rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 30 * MM))),
        Some(s.gnd),
        PourSettings::default(),
    );
    let pb = b.add_polygon(
        "N2",
        Layer::Copper(0),
        Contour::rect(Rect::new(
            Point::new(5 * MM, 5 * MM),
            Point::new(20 * MM, 20 * MM),
        )),
        Some(n2),
        PourSettings {
            priority: 1,
            ..PourSettings::default()
        },
    );
    let mut g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    let mut cache = PourCache::new(5 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    let tracks: Vec<_> = b
        .board()
        .tracks()
        .iter()
        .filter(|t| t.layer == Layer::Copper(0))
        .map(|t| t.id)
        .collect();
    for (k, i) in [5usize, 77, 140, 301].iter().enumerate() {
        let id = tracks[i % tracks.len()];
        {
            let t = b.track_mut(id).unwrap();
            let d = Point::new(800 * UM * (k as i64 + 1), -600 * UM);
            t.start = t.start + d;
            t.end = t.end + d;
        }
        let changed = sync(&mut g, b.board(), id.into());
        // may be empty: a move that changes no copper re-pours tiles but writes nothing
        let _done = cache.update(&mut g, &mut b, &rule, &changed);
        // fresh pours on the edited board
        let mut b2 = BoardBuilder::from_board(b.board().clone());
        let mut g2 = from_model(b2.board());
        let mut fresh = PourCache::new(5 * MM);
        fresh.pour_all(&mut g2, &mut b2, &rule);
        for p in [pa, pb] {
            assert_eq!(
                b.board().polygon(p).unwrap().fill,
                b2.board().polygon(p).unwrap().fill,
                "edit {k}, polygon {p:?}"
            );
        }
    }
    let v = check_board(&g, &rule);
    let pour_ids = [gid(pa), gid(pb)];
    let pv: Vec<_> = v
        .iter()
        .filter(|x| pour_ids.contains(&x.a) || pour_ids.contains(&x.b))
        .map(|x| {
            (
                x.clone(),
                g.get(x.a).map(|o| (o.kind, o.net)),
                g.get(x.b).map(|o| (o.kind, o.net)),
            )
        })
        .collect();
    assert!(pv.is_empty(), "pour copper DRC clean: {pv:#?}");
}

/// Same objects, kinds, nets and placements in both geometry boards.
fn assert_same_geom(a: &tr_geom::board::GeomBoard, b: &tr_geom::board::GeomBoard) {
    let ka: Vec<_> = a
        .iter()
        .map(|o| (o.id, o.kind, o.net, o.placement().0))
        .collect();
    let kb: Vec<_> = b
        .iter()
        .map(|o| (o.id, o.kind, o.net, o.placement().0))
        .collect();
    assert_eq!(ka.len(), kb.len(), "object count");
    for (x, y) in ka.iter().zip(&kb) {
        assert_eq!(x, y);
    }
    assert_eq!(a.len(), b.len(), "index size");
}

#[test]
fn journal_sync_equals_rebuild() {
    use tr_geom::model::sync_changes;
    use tr_geom::synth::{generate, GenSpec};
    let s = generate(&GenSpec {
        n_layers: 4,
        size: 30 * MM,
        pads: 150,
        tracks: 600,
        vias: 50,
        nets: 30,
        seed: 5,
    });
    let mut b = BoardBuilder::from_board(s.board);
    b.take_changes();
    let mut g = from_model(b.board());
    let tracks: Vec<_> = b.board().tracks().iter().map(|t| t.id).collect();
    let pads: Vec<_> = b.board().pads().iter().map(|p| p.id).collect();
    let n2 = b.board().net_by_name("N2").unwrap().id;
    // move, re-net, remove, add, and a mutable hand-out without change
    {
        let t = b.track_mut(tracks[3]).unwrap();
        t.start = t.start + Point::new(MM, 0);
    }
    b.track_mut(tracks[9]).unwrap().net = Some(n2);
    b.track_mut(tracks[9]).unwrap().width += 50 * UM;
    b.remove(pads[4]);
    b.remove(tracks[20]);
    let v = b.add_via(Point::new(12 * MM, 13 * MM), 600 * UM, 300 * UM, Some(n2));
    b.add_track(
        Layer::Copper(2),
        Point::new(MM, MM),
        Point::new(9 * MM, MM),
        200 * UM,
        None,
    );
    let _ = b.pad_mut(pads[7]);
    {
        let p = b.pad_mut(pads[8]).unwrap();
        p.position = p.position + Point::new(-300 * UM, 200 * UM);
    }
    let ch = b.take_changes();
    assert!(ch.len() >= 9, "journal holds the edits: {ch:?}");
    let touched = sync_changes(&mut g, b.board(), &ch);
    assert!(!touched.is_empty());
    assert!(g.get(gid(v)).is_some());
    assert!(g.get(gid(pads[4])).is_none());
    assert_same_geom(&g, &from_model(b.board()));
    let rule = ModelClearance::new(b.board());
    assert_eq!(
        check_board(&g, &rule).len(),
        check_board(&from_model(b.board()), &rule).len()
    );
}

fn two_pour_board(seed: u64) -> (BoardBuilder, PolygonId, PolygonId) {
    use tr_geom::synth::{generate, GenSpec};
    let s = generate(&GenSpec {
        n_layers: 2,
        size: 30 * MM,
        pads: 200,
        tracks: 800,
        vias: 60,
        nets: 40,
        seed,
    });
    let mut b = BoardBuilder::from_board(s.board);
    let n2 = b.board().net_by_name("N2").unwrap().id;
    let pa = b.add_polygon(
        "GND",
        Layer::Copper(0),
        Contour::rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 30 * MM))),
        Some(s.gnd),
        PourSettings::default(),
    );
    let pb = b.add_polygon(
        "N2",
        Layer::Copper(0),
        Contour::rect(Rect::new(
            Point::new(5 * MM, 5 * MM),
            Point::new(20 * MM, 20 * MM),
        )),
        Some(n2),
        PourSettings {
            priority: 1,
            ..PourSettings::default()
        },
    );
    (b, pa, pb)
}

#[test]
fn pour_cache_apply_from_journal_equals_fresh() {
    use tr_geom::model::PourCache;
    let (mut b, pa, pb) = two_pour_board(13);
    let mut g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    let mut cache = PourCache::new(5 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    b.take_changes();
    let tracks: Vec<_> = b
        .board()
        .tracks()
        .iter()
        .filter(|t| t.layer == Layer::Copper(0))
        .map(|t| t.id)
        .collect();
    let fresh_eq = |b: &BoardBuilder, g: &tr_geom::board::GeomBoard, what: &str| {
        let mut b2 = BoardBuilder::from_board(b.board().clone());
        let mut g2 = from_model(b2.board());
        let mut fresh = PourCache::new(5 * MM);
        fresh.pour_all(&mut g2, &mut b2, &rule);
        for p in [pa, pb] {
            assert_eq!(
                b.board().polygon(p).unwrap().fill,
                b2.board().polygon(p).unwrap().fill,
                "{what}, polygon {p:?}"
            );
        }
        assert_same_geom(g, &g2);
    };
    // 1: two track moves in one edit
    for i in [11usize, 230] {
        let t = b.track_mut(tracks[i % tracks.len()]).unwrap();
        t.start = t.start + Point::new(700 * UM, 400 * UM);
        t.end = t.end + Point::new(700 * UM, 400 * UM);
    }
    assert!(!cache.apply(&mut g, &mut b, &rule).repoured.is_empty());
    assert!(
        b.take_changes().is_empty(),
        "apply drains its own fill writes"
    );
    fresh_eq(&b, &g, "track moves");
    // 2: reshape the earlier pour (GND): full re-pour of it, later N2 pour follows
    b.polygon_mut(pa).unwrap().outline =
        Contour::rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 22 * MM)));
    let done = cache.apply(&mut g, &mut b, &rule).repoured;
    assert!(done.contains(&pa));
    fresh_eq(&b, &g, "outline change");
    // 3: remove a track, add a via of another net inside both pours
    b.remove(tracks[40]);
    let n3 = b.board().net_by_name("N3").unwrap().id;
    b.add_via(Point::new(10 * MM, 10 * MM), 800 * UM, 400 * UM, Some(n3));
    cache.apply(&mut g, &mut b, &rule);
    fresh_eq(&b, &g, "remove + add");
    // 4: mutable hand-out of a polygon without change: no re-pour
    let _ = b.polygon_mut(pb);
    let done = cache.apply(&mut g, &mut b, &rule).repoured;
    assert!(done.is_empty(), "untouched polygon not re-poured: {done:?}");
    // 5: a pour keepout on layer 0: both pours re-zone locally
    let ko = b.add_keepout(
        LayerSet::One(Layer::Copper(0)),
        KeepoutGeom::Area(tr_model::Shape {
            outer: Contour::rect(Rect::new(
                Point::new(12 * MM, 3 * MM),
                Point::new(16 * MM, 8 * MM),
            )),
            holes: vec![],
        }),
        KeepoutRestrict {
            pours: true,
            ..KeepoutRestrict::default()
        },
    );
    let a = cache.apply(&mut g, &mut b, &rule);
    assert!(a.repoured.contains(&pa) && !a.rules_changed);
    fresh_eq(&b, &g, "keepout");
    b.remove(ko);
    cache.apply(&mut g, &mut b, &rule);
    fresh_eq(&b, &g, "keepout removed");
    // 6: priority flip: N2 pours before GND now (GND keeps clear of the N2 fill)
    b.polygon_mut(pb).unwrap().settings.priority = 0;
    b.polygon_mut(pa).unwrap().settings.priority = 1;
    cache.apply(&mut g, &mut b, &rule);
    fresh_eq(&b, &g, "priority flip");
    // 7: a new pour of another net, poured last, and a rule change is reported
    let n7 = b.board().net_by_name("N7").unwrap().id;
    let pc = b.add_polygon(
        "N7",
        Layer::Copper(0),
        Contour::rect(Rect::new(
            Point::new(20 * MM, 20 * MM),
            Point::new(28 * MM, 28 * MM),
        )),
        Some(n7),
        PourSettings {
            priority: 5,
            ..PourSettings::default()
        },
    );
    let a = cache.apply(&mut g, &mut b, &rule);
    assert!(a.repoured.contains(&pc));
    {
        let mut b2 = BoardBuilder::from_board(b.board().clone());
        let mut g2 = from_model(b2.board());
        PourCache::new(5 * MM).pour_all(&mut g2, &mut b2, &rule);
        for p in [pa, pb, pc] {
            assert_eq!(
                b.board().polygon(p).unwrap().fill,
                b2.board().polygon(p).unwrap().fill,
                "new pour, polygon {p:?}"
            );
        }
    }
    b.add_rule(
        "extra",
        9,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 300 * UM },
    );
    assert!(cache.apply(&mut g, &mut b, &rule).rules_changed);
    // 8: remove the N2 pour – cache forgets it
    b.remove(pb);
    cache.apply(&mut g, &mut b, &rule);
    assert!(!cache.is_cached(pb));
    assert!(g.get(gid(pb)).is_none());
}

#[test]
fn tile_and_merged_fill_forms_give_same_copper() {
    use tr_geom::model::{FillForm, PourCache};
    let (mut b, pa, pb) = two_pour_board(17);
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut tiles = PourCache::with_form(5 * MM, FillForm::Tiles);
    tiles.pour_all(&mut g, &mut b, &rule);
    let (mut b2, ..) = two_pour_board(17);
    let mut g2 = from_model(b2.board());
    let mut merged = PourCache::with_form(5 * MM, FillForm::Merged);
    merged.pour_all(&mut g2, &mut b2, &rule);
    let ca = |c: &Contour| -> f64 {
        let v = &c.vertices;
        let mut a: i128 = 0;
        for i in 0..v.len() {
            let (p, q) = (v[i].p, v[(i + 1) % v.len()].p);
            a += p.x as i128 * q.y as i128 - q.x as i128 * p.y as i128;
        }
        (a as f64 / 2.0).abs()
    };
    let area = |sh: &[tr_model::Shape]| -> f64 {
        sh.iter()
            .map(|s| ca(&s.outer) - s.holes.iter().map(&ca).sum::<f64>())
            .sum()
    };
    for p in [pa, pb] {
        let ft = b.board().polygon(p).unwrap().fill.clone().unwrap();
        let fm = b2.board().polygon(p).unwrap().fill.clone().unwrap();
        assert!(ft.len() > fm.len(), "tiles split the fill");
        let (at, am) = (area(&ft), area(&fm));
        assert!((at - am).abs() <= 1e-9 * am, "{p:?}: {at} vs {am}");
    }
    // DRC: identical violation set (pour seams are interior)
    let key = |v: &tr_geom::drc::Violation| {
        (
            v.a.min(v.b),
            v.a.max(v.b),
            v.layer,
            (v.actual / NM as f64).round() as i64,
        )
    };
    let mut v1: Vec<_> = check_board(&g, &rule).iter().map(key).collect();
    let mut v2: Vec<_> = check_board(&g2, &rule).iter().map(key).collect();
    v1.sort();
    v2.sort();
    assert_eq!(v1, v2);
    // merge_fills turns the tile form into the merged form
    tiles.merge_fills(&mut g, &mut b);
    for p in [pa, pb] {
        assert_eq!(
            b.board().polygon(p).unwrap().fill,
            b2.board().polygon(p).unwrap().fill
        );
    }
}

#[test]
fn tiled_cache_equals_untiled_with_other_net_pour_obstacle() {
    use tr_geom::model::{pour_all, FillForm, PourCache};
    // N2 pour first (priority 0), GND pour over the whole board after it: the
    // GND tiles see the N2 fill as a big clipped obstacle
    let (mut b, pa, pb) = two_pour_board(23);
    b.polygon_mut(pa).unwrap().settings.priority = 2;
    let rule = ModelClearance::new(b.board());
    let mut b2 = BoardBuilder::from_board(b.board().clone());
    let mut g = from_model(b.board());
    let mut cache = PourCache::with_form(4 * MM, FillForm::Merged);
    cache.pour_all(&mut g, &mut b, &rule);
    let mut g2 = from_model(b2.board());
    pour_all(&mut g2, &mut b2, &rule);
    let area = |f: &[tr_model::Shape]| boolean::area(&f.iter().map(poly_rings).collect());
    for p in [pa, pb] {
        let (f1, f2) = (
            b.board().polygon(p).unwrap().fill.clone().unwrap(),
            b2.board().polygon(p).unwrap().fill.clone().unwrap(),
        );
        assert_eq!(f1.len(), f2.len(), "{p:?}: component count");
        let (a1, a2) = (area(&f1), area(&f2));
        assert!(
            (a1 - a2).abs() <= 1e-7 * a2,
            "{p:?}: tiled {a1} vs untiled {a2}"
        );
    }
    let v = check_board(&g, &rule);
    assert!(
        !v.iter()
            .any(|x| [gid(pa), gid(pb)].contains(&x.a) || [gid(pa), gid(pb)].contains(&x.b)),
        "pour copper clean"
    );
}

fn poly_rings(s: &tr_model::Shape) -> Vec<Vec<boolean::IP>> {
    std::iter::once(&s.outer)
        .chain(s.holes.iter())
        .map(|c| c.vertices.iter().map(|v| boolean::ip(v.p)).collect())
        .collect()
}

#[test]
fn hole_to_hole_clearance() {
    use tr_geom::holes::{check_hole_to_hole, drills_of};
    let mut b = Board::builder(4, MM * 16 / 10);
    let a = b.net("A");
    let c = b.net("C");
    b.add_rule(
        "h2h",
        1,
        Scope::All,
        Scope::All,
        RuleKind::HoleToHoleClearance { gap: 250 * UM },
    );
    // two through vias: holes 300 µm, centres 0.5 mm apart -> gap 200 µm < 250 (same net counts too)
    let v1 = b.add_via(Point::new(0, 0), 600 * UM, 300 * UM, Some(a));
    let v2 = b.add_via(Point::new(500 * UM, 0), 600 * UM, 300 * UM, Some(a));
    // a third one exactly at the rule: gap 250 µm -> OK
    b.add_via(
        Point::new(500 * UM + 550 * UM, 0),
        600 * UM,
        300 * UM,
        Some(c),
    );
    // stacked blind vias 0-1 and 1-2 at the same xy: share only copper layer 1 -> no violation
    b.add_via_span(Point::new(10 * MM, 0), 400 * UM, 150 * UM, 0, 1, None);
    b.add_via_span(Point::new(10 * MM, 0), 400 * UM, 150 * UM, 1, 2, None);
    // slot pad rotated 90°: slot 2 mm x 0.8 mm along the pad's y axis after rotation
    let mut h = Hole::round(800 * UM, false);
    h.kind = HoleKind::Slot {
        length: 2 * MM,
        rotation: 0.0,
    };
    let p = b.add_th_pad(
        None,
        "M",
        Point::new(20 * MM, 0),
        PadShape::round(2500 * UM),
        h,
        None,
    );
    b.pad_mut(p).unwrap().rotation = 90.0;
    // via above the slot end: slot reaches y = 1 mm; via hole edge at y = 1.2 mm -> gap 200 µm
    let v4 = b.add_via(
        Point::new(20 * MM, 1200 * UM + 150 * UM),
        600 * UM,
        300 * UM,
        Some(c),
    );
    let board = b.build();
    assert_eq!(drills_of(&board).len(), 7);
    let v = check_hole_to_hole(&board);
    let pairs: Vec<_> = v.iter().map(|x| (x.a, x.b)).collect();
    assert_eq!(pairs, vec![(gid(v1), gid(v2)), (gid(p), gid(v4))], "{v:#?}");
    assert!((v[0].actual - (200 * UM) as f64).abs() < 1.0);
    assert!(
        (v[1].actual - (200 * UM) as f64).abs() < 2.0,
        "slot gap {}",
        v[1].actual
    );
    assert_eq!(v[0].required, 250 * UM);
    assert_eq!(v[0].at, Point::new(250 * UM, 0));
}

/// Pours on a board with many arc tracks: no poured copper closer than the
/// rule to any arc (exact check), tiled == untiled.
#[test]
fn pour_around_arcs_is_drc_clean() {
    use tr_geom::model::{pour_all, FillForm, PourCache};
    use tr_geom::synth::{generate, with_arcs, GenSpec};
    let s = with_arcs(
        generate(&GenSpec {
            n_layers: 2,
            size: 30 * MM,
            pads: 120,
            tracks: 300,
            vias: 40,
            nets: 30,
            seed: 3,
        }),
        250,
        3,
    );
    let mut b = BoardBuilder::from_board(s.board);
    assert!(b.board().arcs().len() == 250);
    let pa = b.add_polygon(
        "GND",
        Layer::Copper(0),
        Contour::rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 30 * MM))),
        Some(s.gnd),
        PourSettings::default(),
    );
    b.add_rule(
        "arcs",
        1,
        Scope::All,
        Scope::All,
        RuleKind::Clearance { gap: 230 * UM },
    );
    let rule = ModelClearance::new(b.board());
    let mut b2 = BoardBuilder::from_board(b.board().clone());
    let mut g = from_model(b.board());
    pour_all(&mut g, &mut b, &rule);
    let mut g2 = from_model(b2.board());
    PourCache::with_form(6 * MM, FillForm::Merged).pour_all(&mut g2, &mut b2, &rule);
    for (g, b) in [(&g, &b), (&g2, &b2)] {
        let v: Vec<_> = check_object(g, gid(pa), &rule).into_iter().collect();
        assert!(v.is_empty(), "pour violations: {:#?}", &v[..v.len().min(5)]);
        let _ = b;
    }
    let (f1, f2) = (
        b.board().polygon(pa).unwrap().fill.clone().unwrap(),
        b2.board().polygon(pa).unwrap().fill.clone().unwrap(),
    );
    assert_eq!(f1.len(), f2.len());
}

#[test]
fn online_drc_follows_edits_and_pours() {
    use tr_geom::drc::OnlineDrc;
    use tr_geom::model::PourCache;
    let (mut b, pa, _pb) = two_pour_board(29);
    let rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(5 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    b.take_changes();
    // a stricter DRC rule than the pour clearance: pour copper violates it near
    // many objects, so pour pairs are exercised by update_region
    let strict = tr_geom::drc::UniformClearance(450 * UM);
    let mut drc = OnlineDrc::full(&g, &strict);
    assert!(drc.involving(gid(pa)).count() > 10);
    let tracks: Vec<_> = b.board().tracks().iter().map(|t| t.id).collect();
    let n5 = b.board().net_by_name("N5").unwrap().id;
    let mut r = tr_geom::synth::Rng::new(4);
    for step in 0..12 {
        match step % 4 {
            0 | 1 => {
                let id = tracks[r.range(0, tracks.len() as i64 - 1) as usize];
                if let Some(t) = b.track_mut(id) {
                    let d = Point::new(r.range(-MM, MM), r.range(-MM, MM));
                    t.start = t.start + d;
                    t.end = t.end + d;
                }
            }
            2 => {
                b.add_via(
                    Point::new(r.range(2 * MM, 28 * MM), r.range(2 * MM, 28 * MM)),
                    700 * UM,
                    300 * UM,
                    Some(n5),
                );
            }
            _ => {
                b.remove(tracks[r.range(0, tracks.len() as i64 - 1) as usize]);
            }
        }
        if step == 7 {
            b.polygon_mut(pa).unwrap().outline =
                Contour::rect(Rect::new(Point::new(MM, 0), Point::new(29 * MM, 30 * MM)));
        }
        let applied = cache.apply(&mut g, &mut b, &rule);
        drc.update(&g, &strict, &applied.synced);
        for (p, regions) in cache.dirty() {
            drc.update_region(&g, &strict, gid(*p), regions);
        }
        let fresh = check_board(&g, &strict);
        let got: Vec<_> = drc.violations().cloned().collect();
        let mut want = fresh.clone();
        want.sort_by_key(|v| (v.a, v.b, v.layer));
        assert_eq!(got.len(), want.len(), "step {step}");
        for (x, y) in got.iter().zip(&want) {
            assert_eq!(
                (x.a, x.b, x.layer, x.required),
                (y.a, y.b, y.layer, y.required),
                "step {step}"
            );
            assert!((x.actual - y.actual).abs() < 1e-6, "step {step}");
        }
    }
}

/// Random edit sequences through `PourCache::apply` (moves, adds, removes,
/// outline edits, keepouts, priority flips) on solid / hatched / min-width
/// pours over two layers: after every step the fills equal a fresh pour.
#[test]
fn pour_cache_apply_fuzz() {
    use tr_geom::model::PourCache;
    use tr_geom::synth::{generate, Rng};
    // TR_GEOM_FUZZ_SEEDS=n runs n seeds (default 2)
    let n_seeds: u64 = std::env::var("TR_GEOM_FUZZ_SEEDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2);
    for seed in 41..41 + n_seeds {
        let s = generate(&tr_geom::synth::GenSpec {
            n_layers: 2,
            size: 24 * MM,
            pads: 100,
            tracks: 400,
            vias: 40,
            nets: 20,
            seed,
        });
        let mut b = BoardBuilder::from_board(s.board);
        let n3 = b.board().net_by_name("N3").unwrap().id;
        let rect = |x0: i64, y0: i64, x1: i64, y1: i64| {
            Contour::rect(Rect::new(
                Point::new(x0 * MM, y0 * MM),
                Point::new(x1 * MM, y1 * MM),
            ))
        };
        let hatched = PourSettings {
            fill: PourFill::Hatched {
                track_width: 300 * UM,
                grid: 1200 * UM,
                hatch_45: seed % 2 == 0,
                lines: Default::default(),
            },
            ..PourSettings::default()
        };
        let necked = PourSettings {
            min_neck: 250 * UM,
            priority: 1,
            ..PourSettings::default()
        };
        let polys = vec![
            b.add_polygon(
                "G0",
                Layer::Copper(0),
                rect(0, 0, 24, 24),
                Some(s.gnd),
                PourSettings::default(),
            ),
            b.add_polygon("N3", Layer::Copper(0), rect(4, 4, 14, 12), Some(n3), necked),
            b.add_polygon(
                "G1",
                Layer::Copper(1),
                rect(1, 1, 23, 23),
                Some(s.gnd),
                hatched,
            ),
        ];
        let rule = ModelClearance::new(b.board());
        let mut g = from_model(b.board());
        let mut cache = PourCache::new(4 * MM);
        cache.pour_all(&mut g, &mut b, &rule);
        b.take_changes();
        let mut r = Rng::new(seed);
        let mut keepouts = Vec::new();
        for step in 0..14 {
            let tracks: Vec<_> = b.board().tracks().iter().map(|t| t.id).collect();
            match r.range(0, 6) {
                0 | 1 => {
                    for _ in 0..r.range(1, 3) {
                        let id = tracks[r.range(0, tracks.len() as i64 - 1) as usize];
                        let t = b.track_mut(id).unwrap();
                        let d = Point::new(r.range(-MM, MM), r.range(-MM, MM));
                        t.start = t.start + d;
                        t.end = t.end + d;
                    }
                }
                2 => {
                    let l = r.range(0, 1) as u8;
                    b.add_via(
                        Point::new(r.range(2 * MM, 22 * MM), r.range(2 * MM, 22 * MM)),
                        700 * UM,
                        300 * UM,
                        Some(n3),
                    );
                    b.add_track(
                        Layer::Copper(l),
                        Point::new(r.range(2 * MM, 22 * MM), 3 * MM),
                        Point::new(r.range(2 * MM, 22 * MM), 20 * MM),
                        200 * UM,
                        None,
                    );
                }
                3 => {
                    let p = polys[r.range(0, 2) as usize];
                    let (x0, y0) = (r.range(0, 5), r.range(0, 5));
                    let (x1, y1) = (r.range(x0 + 8, 24), r.range(y0 + 8, 24));
                    b.polygon_mut(p).unwrap().outline = rect(x0, y0, x1, y1);
                }
                4 => {
                    if keepouts.len() < 2 || r.chance(0.5) {
                        let (x, y) = (r.range(2, 18), r.range(2, 18));
                        let ko = b.add_keepout(
                            LayerSet::AllCopper,
                            KeepoutGeom::Area(tr_model::Shape {
                                outer: rect(x, y, x + 3, y + 2),
                                holes: vec![],
                            }),
                            KeepoutRestrict {
                                pours: true,
                                ..KeepoutRestrict::default()
                            },
                        );
                        keepouts.push(ko);
                    } else {
                        b.remove(keepouts.remove(0));
                    }
                }
                _ => {
                    let (a, c) = (polys[0], polys[1]);
                    let (pa, pc) = (
                        b.board().polygon(a).unwrap().settings.priority,
                        b.board().polygon(c).unwrap().settings.priority,
                    );
                    b.polygon_mut(a).unwrap().settings.priority = pc;
                    b.polygon_mut(c).unwrap().settings.priority = pa;
                }
            }
            cache.apply(&mut g, &mut b, &rule);
            let mut b2 = BoardBuilder::from_board(b.board().clone());
            let mut g2 = from_model(b2.board());
            PourCache::new(4 * MM).pour_all(&mut g2, &mut b2, &rule);
            for p in &polys {
                assert_eq!(
                    b.board().polygon(*p).unwrap().fill,
                    b2.board().polygon(*p).unwrap().fill,
                    "seed {seed} step {step} polygon {p:?}"
                );
            }
            assert_same_geom(&g, &g2);
        }
    }
}

/// Drills on layers without a land (DESIGN.md §6b): non-plated holes clear
/// every copper incl. their own net, never connect and keep pours away;
/// plated barrels on land-less layers are copper of the pad's net.
#[test]
fn drills_without_land_are_clearance_parts() {
    use tr_geom::conn::touching;
    use tr_geom::model::PourCache;
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 30 * MM)));
    let gnd = b.net("GND");
    let sig = b.net("SIG");
    // mounting hole, no land, no net
    let m1 = b.add_th_pad(
        None,
        "M1",
        Point::new(8 * MM, 8 * MM),
        PadShape::round(0),
        Hole::round(3 * MM, false),
        None,
    );
    // GND npth with land = hole: no copper either
    let m2 = b.add_th_pad(
        None,
        "M2",
        Point::new(22 * MM, 8 * MM),
        PadShape::round(3 * MM),
        Hole::round(3 * MM, false),
        Some(gnd),
    );
    // plated SIG pad without a bottom land: barrel on layer 1
    let p3 = b.add_th_pad(
        None,
        "3",
        Point::new(15 * MM, 22 * MM),
        PadShape::round(2 * MM),
        Hole::round(MM, true),
        Some(sig),
    );
    if let PadStack::Through { bottom, .. } = &mut b.pad_mut(p3).unwrap().stack {
        *bottom = PadShape::round(0);
    }
    let g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    for (id, l) in [(gid(m1), 0u8), (gid(m1), 1), (gid(m2), 0), (gid(m2), 1)] {
        let part = g.get(id).unwrap().part_on(l).expect("hole part");
        assert!(part.npth, "{id} layer {l}");
    }
    let bar = g.get(gid(p3)).unwrap().part_on(1).unwrap();
    assert!(!bar.npth);
    assert_eq!(
        bar.shape,
        tr_geom::shape::Shape::Circle {
            c: Point::new(15 * MM, 22 * MM),
            r: MM / 2
        }
    );
    // same-net track through the GND npth hole: violation (own net)
    let t1 = b.add_track(
        Layer::Copper(0),
        Point::new(18 * MM, 8 * MM),
        Point::new(26 * MM, 8 * MM),
        300 * UM,
        Some(gnd),
    );
    // GND track over the no-net mounting hole edge: violation, and no connection
    let t2 = b.add_track(
        Layer::Copper(1),
        Point::new(8 * MM + 1500 * UM + 100 * UM, 2 * MM),
        Point::new(9 * MM + 600 * UM, 14 * MM),
        300 * UM,
        Some(gnd),
    );
    // GND track on layer 1 near the SIG barrel (gap 50 µm): violation
    let t3 = b.add_track(
        Layer::Copper(1),
        Point::new(15 * MM + MM / 2 + 200 * UM, 18 * MM),
        Point::new(15 * MM + MM / 2 + 200 * UM, 26 * MM),
        300 * UM,
        Some(gnd),
    );
    let g = from_model(b.board());
    let v = check_board(&g, &rule);
    let pairs: Vec<_> = v.iter().map(|x| (x.layer, x.a, x.b)).collect();
    assert!(pairs.contains(&(0, gid(m2), gid(t1))), "{pairs:?}");
    assert!(pairs.contains(&(1, gid(m1), gid(t2))), "{pairs:?}");
    assert!(pairs.contains(&(1, gid(p3), gid(t3))), "{pairs:?}");
    assert!(touching(&g, gid(t2)).is_empty() && touching(&g, gid(t1)).is_empty());
    // remove the tracks, pour GND on both layers: holes cleared, DRC clean
    for t in [t1, t2, t3] {
        b.remove(ObjectId::from(t));
    }
    let full = Contour::rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 30 * MM)));
    b.add_polygon(
        "G0",
        Layer::Copper(0),
        full.clone(),
        Some(gnd),
        PourSettings::default(),
    );
    b.add_polygon(
        "G1",
        Layer::Copper(1),
        full,
        Some(gnd),
        PourSettings::default(),
    );
    let _ = b.take_changes();
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(5 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    let v = check_board(&g, &rule);
    assert!(v.is_empty(), "{v:?}");
    for l in 0..2u8 {
        for p in [Point::new(8 * MM, 8 * MM), Point::new(22 * MM, 8 * MM)] {
            let covered = g.index.query_box(l, BBox::around(p, 0, 0)).any(|id| {
                let o = g.get(id).unwrap();
                o.kind == Kind::Pour
                    && tr_geom::dist::contains_point(&o.part_on(l).unwrap().shape, p)
            });
            assert!(!covered, "pour over hole at {p:?} layer {l}");
        }
    }
}

#[test]
fn annular_ring_check() {
    use tr_geom::holes::check_annular_ring;
    let mut b = Board::builder(4, MM * 16 / 10);
    let a = b.net("A");
    b.add_rule(
        "ring",
        1,
        Scope::All,
        Scope::All,
        RuleKind::MinAnnularRing { ring: 100 * UM },
    );
    // via 600 / 300: ring 150 OK; via 450 / 300: ring 75 -> violation on all 4 layers
    b.add_via(Point::new(0, 0), 600 * UM, 300 * UM, Some(a));
    let v2 = b.add_via(Point::new(5 * MM, 0), 450 * UM, 300 * UM, Some(a));
    // pad 1.6 mm round, hole 1 mm offset 0.25 mm: ring 0.3 - 0.25 = 50 µm
    let mut h = Hole::round(MM, true);
    h.offset = Point::new(250 * UM, 0);
    let p = b.add_th_pad(
        None,
        "1",
        Point::new(10 * MM, 0),
        PadShape::round(1600 * UM),
        h,
        Some(a),
    );
    // rect pad 2 x 1.2 mm, slot 1.6 x 0.8 mm along x: ring min(0.2, 0.2) = 200 µm OK
    let mut h = Hole::round(800 * UM, true);
    h.kind = HoleKind::Slot {
        length: 1600 * UM,
        rotation: 0.0,
    };
    b.add_th_pad(
        None,
        "2",
        Point::new(15 * MM, 0),
        PadShape::rect(2 * MM, 1200 * UM),
        h,
        Some(a),
    );
    // same slot rotated 90° relative to the pad: breaks out -> ring 0
    h.kind = HoleKind::Slot {
        length: 1600 * UM,
        rotation: 90.0,
    };
    let p4 = b.add_th_pad(
        None,
        "3",
        Point::new(20 * MM, 0),
        PadShape::rect(2 * MM, 1200 * UM),
        h,
        Some(a),
    );
    let board = b.build();
    let v = check_annular_ring(&board);
    let got: Vec<_> = v.iter().map(|x| (x.layer, x.a)).collect();
    let mut want = Vec::new();
    for l in 0..4u8 {
        want.extend([(l, gid(v2)), (l, gid(p)), (l, gid(p4))]);
    }
    want.sort();
    assert_eq!(got, want, "{v:#?}");
    assert!(
        (v[0].actual - (75 * UM) as f64).abs() < 1.0,
        "{}",
        v[0].actual
    );
    assert!(
        (v[1].actual - (50 * UM) as f64).abs() < 1.0,
        "{}",
        v[1].actual
    );
    assert_eq!(v[2].actual, 0.0);
    assert_eq!(v[1].at, Point::new(10 * MM + 250 * UM, 0));
}

/// Main's R3 finding 1 (run 15): `BoardOutlineClearance` rules scoped
/// `IsElectrical or IsPoly` (how the reference's own files scope them) need the
/// object kind; with it unknown the rule was skipped and the gap was 0.
#[test]
fn board_edge_rule_with_a_kind_query_scope() {
    use tr_geom::model::{check_board_edge, edge_clearance, edge_clearance_for, OUTLINE_ID};
    use tr_model::edge_clearance::EdgeGaps;
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 30 * MM)));
    b.add_rule(
        "edge",
        1,
        Scope::Query("IsElectrical or IsPoly".into()),
        Scope::All,
        RuleKind::BoardOutlineClearance { gap: 500 * UM },
    );
    // a second, text-only rule: must not apply to copper of other kinds
    b.add_rule(
        "edge-text",
        0,
        Scope::Query("IsText".into()),
        Scope::All,
        RuleKind::BoardOutlineClearance { gap: 2 * MM },
    );
    let gnd = b.net("GND");
    let near = b.add_track(
        Layer::Copper(0),
        Point::new(5 * MM, 300 * UM),
        Point::new(10 * MM, 300 * UM),
        100 * UM,
        Some(gnd),
    );
    let poly = b.add_polygon(
        "GND",
        Layer::Copper(1),
        Contour::rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 30 * MM))),
        Some(gnd),
        PourSettings {
            remove_dead_copper: false,
            ..PourSettings::default()
        },
    );
    assert_eq!(
        edge_clearance(b.board(), Some(gnd), Layer::Copper(0)),
        0,
        "kind unknown: rule not evaluated"
    );
    assert_eq!(
        edge_clearance_for(b.board(), Some(gnd), Layer::Copper(0), Some("Track")),
        EdgeGaps::both(500 * UM)
    );
    assert_eq!(
        edge_clearance_for(b.board(), Some(gnd), Layer::Copper(0), Some("Polygon")),
        EdgeGaps::both(500 * UM)
    );
    let g = from_model(b.board());
    let v = check_board_edge(&g, b.board());
    let n = v
        .iter()
        .find(|x| x.a == gid(near) && x.b == OUTLINE_ID)
        .expect("track near the edge reported");
    assert_eq!(n.required, 500 * UM);
    let rule = ModelClearance::new(b.board());
    let fill = pour_polygon(&g, b.board(), poly, &rule).unwrap();
    let (mut lo, mut hi) = (Coord::MAX, Coord::MIN);
    for v in fill.iter().flat_map(|s| s.outer.vertices.iter()) {
        lo = lo.min(v.p.x.min(v.p.y));
        hi = hi.max(v.p.x.max(v.p.y));
    }
    // RefEDA's N-gon edge offset (vertex at 0°, N = 16 for 500 µm at 0.5 mil):
    // axis-parallel edges keep rule / cos(π/16) ≈ 509.8 µm
    let want = (500 * UM) as f64 / (std::f64::consts::PI / 16.0).cos();
    assert!(
        (lo as f64 - want).abs() < 50.0 * NM as f64,
        "pour starts {lo} from the edge, want {want}"
    );
    assert!(
        ((30 * MM - hi) as f64 - want).abs() < 50.0 * NM as f64,
        "{hi}"
    );
}

/// Run 15: hole rules see the drill's kind ("Pad" / "Via"), so kind-scoped
/// hole-to-hole and annular-ring rules apply only where they should.
#[test]
fn kind_scoped_hole_rules() {
    use tr_geom::holes::{check_annular_ring, check_hole_to_hole};
    let mut b = Board::builder(2, MM * 16 / 10);
    let a = b.net("A");
    b.add_rule(
        "h2h-vias",
        1,
        Scope::Query("IsVia".into()),
        Scope::Query("IsVia".into()),
        RuleKind::HoleToHoleClearance { gap: 250 * UM },
    );
    b.add_rule(
        "ring-vias",
        1,
        Scope::Query("IsVia".into()),
        Scope::All,
        RuleKind::MinAnnularRing { ring: 100 * UM },
    );
    // two vias 200 µm apart (edge to edge), thin rings (75 µm)
    let v1 = b.add_via(Point::new(0, 0), 450 * UM, 300 * UM, Some(a));
    let v2 = b.add_via(Point::new(500 * UM, 0), 450 * UM, 300 * UM, Some(a));
    // two pads, same gap and thin rings: no rule for pads
    b.add_th_pad(
        None,
        "1",
        Point::new(10 * MM, 0),
        PadShape::round(450 * UM),
        Hole::round(300 * UM, true),
        Some(a),
    );
    b.add_th_pad(
        None,
        "2",
        Point::new(10 * MM + 500 * UM, 0),
        PadShape::round(450 * UM),
        Hole::round(300 * UM, true),
        Some(a),
    );
    // a pad next to a via: the rule needs both to be vias
    b.add_th_pad(
        None,
        "3",
        Point::new(-500 * UM, 0),
        PadShape::round(600 * UM),
        Hole::round(300 * UM, true),
        Some(a),
    );
    let board = b.build();
    let h = check_hole_to_hole(&board);
    assert_eq!(
        h.iter().map(|x| (x.a, x.b)).collect::<Vec<_>>(),
        vec![(gid(v1), gid(v2))],
        "{h:#?}"
    );
    let r = check_annular_ring(&board);
    let ids: std::collections::BTreeSet<_> = r.iter().map(|x| x.a).collect();
    assert_eq!(ids, [gid(v1), gid(v2)].into_iter().collect(), "{r:#?}");
    assert_eq!(r.len(), 4, "two vias × two layers");
}

/// Run 15: N-gon edge erosion on a round board with a round cut-out and a
/// kind-scoped edge rule – tiled (merged) = untiled, the board-edge DRC finds
/// nothing on the pour, and the pour comes no farther in than
/// rule / cos(π/N) + chord tolerance.
#[test]
fn ngon_edge_on_a_round_board_tiled_equals_untiled() {
    use tr_geom::model::{check_board_edge, pour_all, FillForm, PourCache};
    let mut b = Board::builder(2, MM * 16 / 10);
    let c0 = Point::new(20 * MM, 20 * MM);
    b.outline(Contour::circle(c0, 20 * MM));
    b.add_cutout(Contour::circle(Point::new(12 * MM, 20 * MM), 3 * MM));
    b.add_rule(
        "edge",
        1,
        Scope::Query("IsElectrical or IsPoly".into()),
        Scope::All,
        RuleKind::BoardOutlineClearance { gap: 350 * UM },
    );
    let gnd = b.net("GND");
    let pa = b.add_polygon(
        "GND",
        Layer::Copper(0),
        Contour::rect(Rect::new(Point::new(0, 0), Point::new(40 * MM, 40 * MM))),
        Some(gnd),
        PourSettings {
            remove_dead_copper: false,
            ..PourSettings::default()
        },
    );
    let rule = ModelClearance::new(b.board());
    let mut b2 = BoardBuilder::from_board(b.board().clone());
    let mut g = from_model(b.board());
    pour_all(&mut g, &mut b, &rule);
    let mut g2 = from_model(b2.board());
    PourCache::with_form(7 * MM, FillForm::Merged).pour_all(&mut g2, &mut b2, &rule);
    let shapes = |f: &Vec<tr_model::Shape>| tr_geom::diag::fill_shapes(f, UM);
    let (f1, f2) = (
        b.board().polygon(pa).unwrap().fill.clone().unwrap(),
        b2.board().polygon(pa).unwrap().fill.clone().unwrap(),
    );
    let (s1, s2) = (shapes(&f1), shapes(&f2));
    let x = boolean::area(&boolean::xor(&s1, &s2));
    // vertex rounding on tile seams: well under 1 nm × the ~150 mm of boundary
    assert!(x < 20.0 * (UM * UM) as f64, "tiled vs untiled XOR {x}");
    for (g, bb) in [(&g, b.board()), (&g2, b2.board())] {
        assert!(
            !check_board_edge(g, bb).iter().any(|v| v.a == gid(pa)),
            "pour copper too close to the edge"
        );
    }
    // outer edge: every copper vertex within rule / cos(π/N) + tol of the circle
    let tol = tr_geom::model::pour_tol(PourSettings::default().arc_tolerance);
    let rho = (350 * UM) as f64;
    let n = tr_geom::shape::ngon_count(rho, tol as f64);
    let far = rho / (std::f64::consts::PI / n as f64).cos() + tol as f64 + 50.0 * NM as f64;
    let rmax = f1
        .iter()
        .flat_map(|s| s.outer.vertices.iter())
        .map(|v| (v.p - c0).len())
        .fold(0.0f64, f64::max);
    assert!(
        rmax >= (20 * MM) as f64 - far && rmax <= (20 * MM) as f64 - rho,
        "rmax {rmax}"
    );
}

/// Pad rotation reaches the geometry object (relief spoke frame, probe P6):
/// a round pad's rotation is not in its shape, so `Obj::rot_deg` carries it;
/// vias and pours stay at 0. Model pours keep the board frame until P6.
#[test]
fn pad_rotation_reaches_the_geometry_object() {
    use tr_geom::model::{pad_obj, SPOKE_FRAME};
    use tr_geom::pour::SpokeFrame;
    let mut b = Board::builder(2, MM * 16 / 10);
    let n = b.net("GND");
    let p = b.add_th_pad(
        None,
        "1",
        Point::new(0, 0),
        PadShape::round(1500 * UM),
        Hole::round(700 * UM, true),
        Some(n),
    );
    b.pad_mut(p).unwrap().rotation = 30.0;
    b.add_via(Point::new(5 * MM, 0), 600 * UM, 300 * UM, Some(n));
    let board = b.build();
    let o = pad_obj(board.pad(p).unwrap(), 2, 0).expect("pad object");
    assert_eq!(o.rot_deg, 30.0);
    let g = from_model(&board);
    assert_eq!(g.iter().count(), 2);
    for o in g.iter() {
        assert_eq!(o.rot_deg, if o.kind == Kind::Pad { 30.0 } else { 0.0 });
    }
    // probe P6 answered (R20261105T2309): spokes turn with the pad (run 59)
    assert_eq!(SPOKE_FRAME, SpokeFrame::Pad);
}
