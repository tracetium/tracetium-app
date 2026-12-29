//! tr-model 0.4 rule semantics in tr-geom: object-level clearance rules
//! (component / kind scoped queries) against `Board::clearance_between`,
//! `PolygonConnectFull` (separate TH / SMD / via styles, spoke angle),
//! `pour_over_same_net = false`, `arc_tolerance` as pour chord tolerance.

use tr_geom::dist::contains_point;
use tr_geom::drc::ClearanceRule;
use tr_geom::model::{from_model, gid, pour_opts, pour_polygon, ModelClearance};
use tr_geom::pour::PadConnect;
use tr_geom::shape::*;
use tr_model::*;

fn rules_board() -> BoardBuilder {
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(40 * MM, 30 * MM)));
    let a = b.net("A");
    let c = b.net("B");
    let gnd = b.net("GND");
    let u1 = b.add_component("U1", "SO8", Point::new(10 * MM, 10 * MM), 0.0, Side::Top);
    let r5 = b.add_component("R5", "0603", Point::new(20 * MM, 10 * MM), 0.0, Side::Top);
    // net-level, component-level and kind-level rules, interleaved priorities
    b.add_rule(
        "u1",
        1,
        Scope::Query("InComponent('U1')".into()),
        Scope::All,
        RuleKind::Clearance { gap: 700 * UM },
    );
    b.add_rule(
        "via-trk",
        2,
        Scope::Query("IsVia".into()),
        Scope::Query("IsTrack".into()),
        RuleKind::Clearance { gap: 450 * UM },
    );
    b.add_rule(
        "ab",
        3,
        Scope::Net("A".into()),
        Scope::Net("B".into()),
        RuleKind::Clearance { gap: 350 * UM },
    );
    b.add_rule(
        "smd",
        4,
        Scope::Query("IsSMDPad and not InNet('GND')".into()),
        Scope::All,
        RuleKind::Clearance { gap: 320 * UM },
    );
    b.add_rule(
        "r5",
        5,
        Scope::Component("R5".into()),
        Scope::Query("InNet('B') or IsArc".into()),
        RuleKind::Clearance { gap: 280 * UM },
    );
    b.add_rule(
        "isonet",
        6,
        Scope::Query("InNet('IS_X')".into()),
        Scope::All,
        RuleKind::Clearance { gap: 5 * MM },
    );
    b.add_rule(
        "via-bot",
        0,
        Scope::Query("IsVia".into()),
        Scope::Layer(Layer::Copper(1)),
        RuleKind::Clearance { gap: 260 * UM },
    );
    b.add_rule(
        "bot",
        7,
        Scope::All,
        Scope::Layer(Layer::Copper(1)),
        RuleKind::Clearance { gap: 220 * UM },
    );
    for (i, comp) in [Some(u1), Some(r5), None].into_iter().enumerate() {
        let x = (5 + 10 * i as i64) * MM;
        for (k, net) in [Some(a), Some(c), Some(gnd), None].into_iter().enumerate() {
            let y = (3 + 5 * k as i64) * MM;
            b.add_smd_pad(
                comp,
                "1",
                Point::new(x, y),
                Layer::Copper(0),
                PadShape::rect(MM, MM),
                net,
            );
            b.add_th_pad(
                comp,
                "2",
                Point::new(x + 2 * MM, y),
                PadShape::round(1600 * UM),
                Hole::round(800 * UM, true),
                net,
            );
            let t = b.add_track(
                Layer::Copper(0),
                Point::new(x, y + 2 * MM),
                Point::new(x + 3 * MM, y + 2 * MM),
                200 * UM,
                net,
            );
            b.track_mut(t).unwrap().component = comp;
            b.add_track(
                Layer::Copper(1),
                Point::new(x, y + 2 * MM),
                Point::new(x + 3 * MM, y + 2 * MM),
                200 * UM,
                net,
            );
            b.add_arc(
                Layer::Copper(0),
                Point::new(x + 4 * MM, y),
                MM,
                0.0,
                90.0,
                200 * UM,
                net,
            );
            b.add_via(Point::new(x + 3 * MM, y + MM), 600 * UM, 300 * UM, net);
        }
    }
    b
}

#[test]
fn object_rules_match_board_clearance_between() {
    let b = rules_board();
    let g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    assert!(rule.has_object_rules());
    let objs: Vec<_> = g.iter().collect();
    let mut n = 0;
    let mut seen = std::collections::BTreeSet::new();
    for x in &objs {
        for y in &objs {
            if x.id == y.id {
                continue;
            }
            for l in 0..2u8 {
                if x.part_on(l).is_none() || y.part_on(l).is_none() {
                    continue;
                }
                let want =
                    b.board()
                        .clearance_between(ObjectId(x.id), ObjectId(y.id), Layer::Copper(l));
                let got = rule.required(x, y, l);
                if tr_geom::board::same_net(x.net, y.net) {
                    assert_eq!(got, None);
                } else {
                    assert_eq!(
                        got,
                        Some(want),
                        "{:?}/{:?} vs {:?}/{:?} on {l}",
                        x.kind,
                        x.comp,
                        y.kind,
                        y.comp
                    );
                    seen.insert(want);
                    n += 1;
                }
            }
        }
    }
    assert!(n > 1000);
    // every rule except the never-matching one is exercised
    for g in [
        260 * UM,
        700 * UM,
        450 * UM,
        350 * UM,
        320 * UM,
        280 * UM,
        220 * UM,
    ] {
        assert!(seen.contains(&g), "rule gap {g} never picked: {seen:?}");
    }
    assert!(!seen.contains(&(5 * MM)));
    // net-level look-up still equals Board::clearance
    for x in b.board().nets().iter().map(|n| Some(n.id)).chain([None]) {
        for y in b.board().nets().iter().map(|n| Some(n.id)).chain([None]) {
            for l in 0..2u8 {
                assert_eq!(
                    rule.between(x, y, l),
                    b.board().clearance(x, y, Layer::Copper(l))
                );
            }
        }
    }
    assert!(rule.max_rule() >= 700 * UM);
}

#[test]
fn object_rules_for_objects_added_later() {
    let mut b = rules_board();
    let rule = ModelClearance::new(b.board());
    // a new component and objects in contexts the rule cache has not seen
    let u9 = b.add_component("U9", "QFN", Point::new(30 * MM, 25 * MM), 0.0, Side::Top);
    let p = b.add_smd_pad(
        Some(u9),
        "1",
        Point::new(30 * MM, 25 * MM),
        Layer::Copper(0),
        PadShape::rect(MM, MM),
        None,
    );
    let u1 = b
        .board()
        .components()
        .iter()
        .find(|c| c.designator == "U1")
        .unwrap()
        .id;
    let a = b.board().nets().iter().find(|n| n.name == "A").unwrap().id;
    let t = b.add_track(
        Layer::Copper(0),
        Point::new(30 * MM, 27 * MM),
        Point::new(33 * MM, 27 * MM),
        200 * UM,
        Some(a),
    );
    b.track_mut(t).unwrap().component = Some(u1);
    let g = from_model(b.board());
    let (po, to) = (g.get(gid(p)).unwrap(), g.get(gid(t)).unwrap());
    // U9 is unknown to the cached designators → its pad matches no component rule;
    // the track of U1 in a new (net, kind, component) context is evaluated on the fly
    assert_eq!(rule.required(to, po, 0), Some(700 * UM));
    let fresh = ModelClearance::new(b.board());
    assert_eq!(
        fresh.required(to, po, 0),
        Some(
            b.board()
                .clearance_between(ObjectId(t.0), ObjectId(p.0), Layer::Copper(0))
        )
    );
}

fn pour_board(
    full: Option<RuleKind>,
    settings: PourSettings,
) -> (BoardBuilder, PolygonId, [ObjectId; 4]) {
    let mut b = Board::builder(2, MM * 16 / 10);
    b.outline_rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 20 * MM)));
    let gnd = b.net("GND");
    if let Some(k) = full {
        b.add_rule(
            "pc",
            1,
            Scope::All,
            Scope::All,
            RuleKind::PolygonConnect {
                style: ConnectStyle::Direct,
            },
        );
        b.add_rule("pcf", 1, Scope::All, Scope::All, k);
    }
    let th = b.add_th_pad(
        None,
        "1",
        Point::new(5 * MM, 10 * MM),
        PadShape::round(1600 * UM),
        Hole::round(800 * UM, true),
        Some(gnd),
    );
    let smd = b.add_smd_pad(
        None,
        "2",
        Point::new(12 * MM, 10 * MM),
        Layer::Copper(0),
        PadShape::rect(MM, MM),
        Some(gnd),
    );
    let via = b.add_via(Point::new(19 * MM, 10 * MM), 600 * UM, 300 * UM, Some(gnd));
    let trk = b.add_track(
        Layer::Copper(0),
        Point::new(23 * MM, 5 * MM),
        Point::new(23 * MM, 15 * MM),
        250 * UM,
        Some(gnd),
    );
    let poly = b.add_polygon(
        "GND",
        Layer::Copper(0),
        Contour::rect(Rect::new(Point::new(0, 0), Point::new(30 * MM, 20 * MM))),
        Some(gnd),
        settings,
    );
    (b, poly, [th.into(), smd.into(), via.into(), trk.into()])
}

fn inside(fill: &[tr_model::Shape], p: Point) -> bool {
    fill.iter().any(|s| {
        contains_point(
            &tr_geom::shape::Shape::Polygon(tr_geom::model::poly_of(s, UM)),
            p,
        )
    })
}

#[test]
fn polygon_connect_full_styles_and_angle() {
    let relief = ConnectStyle::Relief {
        conductor_width: 300 * UM,
        entries: 4,
        air_gap: 400 * UM,
    };
    let full = RuleKind::PolygonConnectFull {
        th_pad: relief,
        smd_pad: ConnectStyle::NoConnect,
        via: ConnectStyle::Direct,
        th_pad_angle: 90.0,
        smd_pad_angle: 90.0,
        via_angle: 90.0,
        th_pad_auto: None,
        smd_pad_auto: None,
        via_auto: None,
    };
    let (b, poly, [_, _, _, _]) = pour_board(Some(full), PourSettings::default());
    let p = b.board().polygon(poly).unwrap();
    let o = pour_opts(b.board(), p);
    assert_eq!(
        o.connect,
        PadConnect::Thermal {
            gap: 400 * UM,
            spoke_hw: 150 * UM,
            spokes: 4,
            angle_deg: 90.0
        }
    );
    assert_eq!(o.smd_connect, PadConnect::None);
    assert_eq!(o.via_connect, PadConnect::Direct);
    assert_eq!(
        o.tol,
        tr_model::units::mil(0.5),
        "arc_tolerance is the chord tolerance"
    );
    let g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    let fill = pour_polygon(&g, b.board(), poly, &rule).unwrap();
    // TH pad: 90° spokes → copper straight right of the pad inside the gap, none on the diagonal
    let (cx, cy) = (5 * MM, 10 * MM);
    assert!(
        inside(&fill, Point::new(cx + 800 * UM + 200 * UM, cy)),
        "spoke at 0°"
    );
    assert!(
        !inside(&fill, Point::new(cx + 750 * UM, cy + 750 * UM)),
        "gap on the diagonal"
    );
    // SMD pad: no connect → cleared, not anchored, the pad itself not poured over
    assert!(!inside(&fill, Point::new(12 * MM, 10 * MM)));
    assert!(!inside(&fill, Point::new(12 * MM + 600 * UM, 10 * MM)));
    // via: direct → copper right at the via edge
    assert!(inside(&fill, Point::new(19 * MM + 310 * UM, 10 * MM)));
    // polygon settings override every kind
    let mut b2 = b;
    b2.polygon_mut(poly).unwrap().settings.connect = Some(ConnectStyle::Direct);
    let o2 = pour_opts(b2.board(), b2.board().polygon(poly).unwrap());
    assert_eq!(
        (o2.connect, o2.smd_connect, o2.via_connect),
        (PadConnect::Direct, PadConnect::Direct, PadConnect::Direct)
    );
}

#[test]
fn plain_polygon_connect_rule_still_applies_to_all_kinds() {
    let (mut b, poly, _) = pour_board(None, PourSettings::default());
    b.add_rule(
        "pc",
        1,
        Scope::All,
        Scope::All,
        RuleKind::PolygonConnect {
            style: ConnectStyle::Direct,
        },
    );
    let o = pour_opts(b.board(), b.board().polygon(poly).unwrap());
    assert_eq!(
        (o.connect, o.smd_connect, o.via_connect),
        (PadConnect::Direct, PadConnect::Direct, PadConnect::Direct)
    );
    assert_eq!(o.relief_angles, tr_geom::pour::ReliefAngles::all(45.0));
}

#[test]
fn pour_over_same_net_off_clears_same_net_tracks() {
    let s_on = PourSettings {
        connect: Some(ConnectStyle::Direct),
        ..PourSettings::default()
    };
    let s_off = PourSettings {
        pour_over_same_net: false,
        ..s_on
    };
    let mut fills = Vec::new();
    for s in [s_on, s_off] {
        let (b, poly, _) = pour_board(None, s);
        let g = from_model(b.board());
        let rule = ModelClearance::new(b.board());
        fills.push(pour_polygon(&g, b.board(), poly, &rule).unwrap());
    }
    let near_track = Point::new(23 * MM + 200 * UM, 10 * MM);
    assert!(
        inside(&fills[0], near_track),
        "poured over / onto the same-net track"
    );
    assert!(!inside(&fills[1], near_track), "track keeps its clearance");
    assert!(inside(&fills[1], Point::new(23 * MM + 2 * MM, 10 * MM)));
    // pads and vias still connect directly
    assert!(inside(&fills[1], Point::new(19 * MM + 310 * UM, 10 * MM)));
    assert!(inside(&fills[1], Point::new(5 * MM + 810 * UM, 10 * MM)));
}

/// QUEUE Q-099 / KB-0245 (a pour does not reach same-net copper: Pour Over
/// mode): the three states of "Pour Over Same Net" against a same-net
/// track and a same-net pour poured earlier.
#[test]
fn pour_over_three_states() {
    let direct = PourSettings {
        connect: Some(ConnectStyle::Direct),
        ..PourSettings::default()
    };
    let mut seen = Vec::new();
    for over in [
        PourOver::AllSameNetObjects,
        PourOver::SameNetPolygonsOnly,
        PourOver::Nothing,
    ] {
        let mut s = PourSettings {
            priority: 1,
            ..direct
        };
        s.set_pour_over(over);
        assert_eq!(s.pour_over(), over);
        let (mut b, big, _) = pour_board(None, s);
        let gnd = b.board().polygon(big).unwrap().net;
        // an earlier pour of the same net, 4 × 4 mm, away from pads and the track
        let first = b.add_polygon(
            "GND_A",
            Layer::Copper(0),
            Contour::rect(Rect::new(
                Point::new(26 * MM, 2 * MM),
                Point::new(29 * MM + MM / 2, 6 * MM),
            )),
            gnd,
            PourSettings {
                priority: 0,
                remove_dead_copper: false,
                ..direct
            },
        );
        let rule = ModelClearance::new(b.board());
        let g = from_model(b.board());
        let f1 = pour_polygon(&g, b.board(), first, &rule).unwrap();
        assert!(inside(&f1, Point::new(27 * MM, 4 * MM)));
        b.polygon_mut(first).unwrap().fill = Some(f1);
        let g = from_model(b.board());
        let o = pour_opts(b.board(), b.board().polygon(big).unwrap());
        assert_eq!(
            (o.pour_over_same_net, o.pour_over_same_net_pours),
            (
                over == PourOver::AllSameNetObjects,
                over != PourOver::Nothing
            )
        );
        let f2 = pour_polygon(&g, b.board(), big, &rule).unwrap();
        let on_track = inside(&f2, Point::new(23 * MM + 200 * UM, 10 * MM));
        let on_pour = inside(&f2, Point::new(27 * MM, 4 * MM));
        let beside_pour = inside(&f2, Point::new(26 * MM - 50 * UM, 4 * MM));
        let free = inside(&f2, Point::new(15 * MM, 16 * MM));
        seen.push((on_track, on_pour, beside_pour, free));
    }
    assert_eq!(seen[0], (true, true, true, true), "All Same Net Objects");
    assert_eq!(seen[1], (false, true, true, true), "Same Net Polygons Only");
    assert_eq!(
        seen[2],
        (false, false, false, true),
        "Don't Pour Over Same Net Objects: the other pour keeps its clearance"
    );
}

/// QUEUE Q-099: Remove Necks "Obey Rules" – the neck threshold is the Min
/// Width of the Width rule of the pour's net; a 0.3 mm neck stays with
/// Min 0.2 mm and goes with Min 0.4 mm; no Width rule = the typed value.
#[test]
fn neck_width_from_the_width_rule() {
    let pour_with = |min: Option<i64>| {
        let mut b = Board::builder(2, MM * 16 / 10);
        b.outline_rect(Rect::new(Point::new(0, 0), Point::new(40 * MM, 20 * MM)));
        let gnd = b.net("GND");
        if let Some(m) = min {
            b.add_rule(
                "w",
                1,
                Scope::All,
                Scope::All,
                RuleKind::Width {
                    width: Range3 {
                        min: m,
                        preferred: m,
                        max: 2 * MM,
                    },
                },
            );
        }
        b.add_smd_pad(
            None,
            "1",
            Point::new(5 * MM, 10 * MM),
            Layer::Copper(0),
            PadShape::rect(MM, MM),
            Some(gnd),
        );
        // two 8 × 8 mm squares joined by a 0.3 mm wide, 4 mm long neck
        let (y0, y1) = (10 * MM - 150 * UM, 10 * MM + 150 * UM);
        let zone = Contour::from_points([
            Point::new(MM, 6 * MM),
            Point::new(9 * MM, 6 * MM),
            Point::new(9 * MM, y0),
            Point::new(13 * MM, y0),
            Point::new(13 * MM, 6 * MM),
            Point::new(21 * MM, 6 * MM),
            Point::new(21 * MM, 14 * MM),
            Point::new(13 * MM, 14 * MM),
            Point::new(13 * MM, y1),
            Point::new(9 * MM, y1),
            Point::new(9 * MM, 14 * MM),
            Point::new(MM, 14 * MM),
        ]);
        let s = PourSettings {
            neck_from_rule: true,
            min_neck: 123 * UM,
            remove_dead_copper: false,
            connect: Some(ConnectStyle::Direct),
            ..PourSettings::default()
        };
        let poly = b.add_polygon("GND", Layer::Copper(0), zone, Some(gnd), s);
        let p = b.board().polygon(poly).unwrap();
        let o = pour_opts(b.board(), p);
        let g = from_model(b.board());
        let rule = ModelClearance::new(b.board());
        let fill = pour_polygon(&g, b.board(), poly, &rule).unwrap();
        (
            o.min_width,
            tr_geom::model::width_rule_min(b.board(), p),
            inside(&fill, Point::new(11 * MM, 10 * MM)),
            inside(&fill, Point::new(17 * MM, 10 * MM)),
        )
    };
    assert_eq!(
        pour_with(Some(200 * UM)),
        (200 * UM, Some(200 * UM), true, true),
        "neck 0.3 mm ≥ Min Width 0.2 mm stays"
    );
    assert_eq!(
        pour_with(Some(400 * UM)),
        (400 * UM, Some(400 * UM), false, true),
        "neck 0.3 mm < Min Width 0.4 mm goes"
    );
    assert_eq!(
        pour_with(None).0,
        123 * UM,
        "no Width rule: the typed width"
    );
    assert_eq!(pour_with(None).1, None);
}

#[test]
fn octagon_matches_model_convention() {
    // tr-model 0.4: corners cut by (1 − 1/√2) × shorter side
    let s = tr_geom::model::pad_shape(
        &PadShape::Simple {
            kind: PadShapeKind::Octagon,
            size_x: 3 * MM,
            size_y: 2 * MM,
            offset: Point::new(0, 0),
        },
        Point::new(0, 0),
        0.0,
    );
    let cut = (2.0 * MM as f64 * (1.0 - 1.0 / 2f64.sqrt())) as i64;
    let probe = |x: i64, y: i64| contains_point(&s, Point::new(x, y));
    // just inside / outside the corner cut on the top-right corner, along the long edge
    assert!(probe(3 * MM / 2 - cut - 2 * UM, MM - UM));
    assert!(!probe(3 * MM / 2 - cut + 20 * UM, MM - UM));
    assert!(probe(3 * MM / 2 - UM, MM - cut - 2 * UM));
    assert!(!probe(3 * MM / 2 - UM, MM - cut + 20 * UM));
}

/// Rule-context edits through the journal: a component move keeps the rule,
/// a designator edit (object-level `InComponent` rule) or a net-class edit
/// makes `Applied::needs_rebuild` true, and the rebuilt rule equals a
/// fresh one; the online report rebuilt with it equals `check_all`.
#[test]
fn context_edits_flag_rebuild() {
    use tr_geom::check::{check_all, CheckOpts, OnlineCheck};
    use tr_geom::model::PourCache;
    let mut b = rules_board();
    let _ = b.take_changes();
    let mut rule = ModelClearance::new(b.board());
    let mut g = from_model(b.board());
    let mut cache = PourCache::new(5 * MM);
    cache.pour_all(&mut g, &mut b, &rule);
    let _ = b.take_changes();
    let opts = CheckOpts {
        parallel: false,
        ..CheckOpts::default()
    };
    let mut oc = OnlineCheck::full(&g, b.board(), &rule, Some(&cache), &opts);
    let u1 = b
        .board()
        .components()
        .iter()
        .find(|c| c.designator == "U1")
        .unwrap()
        .id;
    let a = b.board().nets().iter().find(|n| n.name == "A").unwrap().id;
    // 1. moving a component (no designator change) keeps the rule
    b.component_mut(u1).unwrap().position = Point::new(11 * MM, 10 * MM);
    let ap = cache.apply(&mut g, &mut b, &rule);
    assert!(!ap.ctx_changes.is_empty());
    assert!(!ap.needs_rebuild(&rule, b.board()));
    // 2. designator edit: the InComponent('U1') rule no longer matches
    b.component_mut(u1).unwrap().designator = "U9".into();
    let ap = cache.apply(&mut g, &mut b, &rule);
    assert!(ap.needs_rebuild(&rule, b.board()));
    // 3. net class edit: net A joins a new class (class scopes may match now)
    b.add_net_class("HS", vec![a]);
    let ap = cache.apply(&mut g, &mut b, &rule);
    assert!(ap.needs_rebuild(&rule, b.board()));
    assert!(ap.nets_changed());
    rule = ModelClearance::new(b.board());
    cache.pour_all(&mut g, &mut b, &rule);
    let _ = b.take_changes();
    oc.update(&g, b.board(), &rule, Some(&cache), &ap);
    let fresh = check_all(&g, b.board(), Some(&cache), &opts);
    assert_eq!(oc.findings(), fresh);
    // the rebuilt rule is current
    assert!(!ap.needs_rebuild(&rule, b.board()) || ap.rules_changed);
    let x = ModelClearance::new(b.board());
    for o in g.iter() {
        for p in g.iter() {
            assert_eq!(rule.required(o, p, 0), x.required(o, p, 0));
        }
    }
}

/// Run 15: connect rules are resolved per (land kind, polygon) pair, so
/// kind-scoped rules (`IsVia` against `IsPoly`, either order) pick the style.
#[test]
fn kind_scoped_polygon_connect_rules() {
    let (mut b, poly, _) = pour_board(None, PourSettings::default());
    let relief = ConnectStyle::Relief {
        conductor_width: 300 * UM,
        entries: 2,
        air_gap: 250 * UM,
    };
    b.add_rule(
        "all",
        2,
        Scope::All,
        Scope::All,
        RuleKind::PolygonConnect { style: relief },
    );
    // reversed order on purpose: polygon first, via second
    b.add_rule(
        "via",
        1,
        Scope::Query("IsPoly".into()),
        Scope::Query("IsVia".into()),
        RuleKind::PolygonConnect {
            style: ConnectStyle::Direct,
        },
    );
    b.add_rule(
        "smd",
        0,
        Scope::Query("IsSMDPad".into()),
        Scope::Query("IsPolygon".into()),
        RuleKind::PolygonConnect {
            style: ConnectStyle::NoConnect,
        },
    );
    let o = pour_opts(b.board(), b.board().polygon(poly).unwrap());
    let th = PadConnect::Thermal {
        gap: 250 * UM,
        spoke_hw: 150 * UM,
        spokes: 2,
        angle_deg: 45.0,
    };
    assert_eq!(o.connect, th);
    assert_eq!(o.smd_connect, PadConnect::None);
    assert_eq!(o.via_connect, PadConnect::Direct);
    // a kind query the land never matches leaves the rule out
    let mut b2 = b;
    b2.add_rule(
        "trk",
        0,
        Scope::Query("IsTrack".into()),
        Scope::All,
        RuleKind::PolygonConnect {
            style: ConnectStyle::Direct,
        },
    );
    let o2 = pour_opts(b2.board(), b2.board().polygon(poly).unwrap());
    assert_eq!(
        (o2.connect, o2.smd_connect, o2.via_connect),
        (th, PadConnect::None, PadConnect::Direct)
    );
}

/// Whether the pour has copper in the relief gap of the land at `at`, in direction `deg`.
fn spoke_at(fill: &[tr_model::Shape], at: Point, r: Coord, deg: f64) -> bool {
    let (s, c) = deg.to_radians().sin_cos();
    inside(
        fill,
        Point::new(
            at.x + (r as f64 * c) as Coord,
            at.y + (r as f64 * s) as Coord,
        ),
    )
}

/// Q-438: every land kind has its own spoke angle in the file (measured: THPAD 135, SMDPAD 90 in one rule); the pour
/// used the through-hole angle for all of them. The polygon's own connect style and a pad's own relief carry no
/// angle and take the one of the land's kind.
#[test]
fn every_land_kind_gets_its_own_spoke_angle() {
    let record = |angles: [&str; 3]| -> Vec<(String, String)> {
        let kinds = ["THPAD", "SMDPAD", "VIA"].into_iter().zip(angles);
        let keys = kinds.flat_map(|(k, a)| {
            [
                ("CONNECTSTYLE", "Relief"),
                ("RELIEFCONDUCTORWIDTH", "0.3mm"),
                ("RELIEFENTRIES", "4"),
                ("AIRGAPWIDTH", "0.4mm"),
                ("POLYGONRELIEFANGLE", a),
            ]
            .map(|(key, v)| (format!("{k}.{key}"), v.to_string()))
        });
        let head = [
            ("RULEKIND", "PolygonConnect"),
            ("NAME", "pc"),
            ("PRIORITY", "1"),
        ];
        let head = head.map(|(k, v)| (k.to_string(), v.to_string()));
        head.into_iter().chain(keys).collect()
    };
    let own = ConnectStyle::Relief {
        conductor_width: 300 * UM,
        entries: 4,
        air_gap: 400 * UM,
    };
    for (angles, straight) in [
        (["135 Angle", "90 Angle", "45 Angle"], [false, true, false]),
        (["90 Angle", "45 Angle", "90 Angle"], [true, false, true]),
    ] {
        for connect in [None, Some(own)] {
            let settings = PourSettings {
                connect,
                ..PourSettings::default()
            };
            let (mut b, poly, _) = pour_board(None, settings);
            b.add_rule_record(None, record(angles));
            let g = from_model(b.board());
            let rule = ModelClearance::new(b.board());
            let fill = pour_polygon(&g, b.board(), poly, &rule).unwrap();
            // radius of a point in the gap, straight right of the land and on its diagonal
            let lands = [
                (5, 1000 * UM, 1000 * UM),
                (12, 700 * UM, 950 * UM),
                (19, 500 * UM, 500 * UM),
            ];
            for ((x, r, diagonal), straight) in lands.into_iter().zip(straight) {
                let at = Point::new(x * MM, 10 * MM);
                let got = (
                    spoke_at(&fill, at, r, 0.0),
                    spoke_at(&fill, at, diagonal, 45.0),
                );
                let ctx = format!("land at {x} mm, angles {angles:?}, polygon style {connect:?}");
                assert_eq!(got, (straight, !straight), "{ctx}");
            }
        }
    }
}

/// Q-438: a connection set on the pad or via itself replaces the rule for that land only – style, spoke angle,
/// Conductors Auto and the width of a closed gap (measured in RefEDA).
#[test]
fn a_land_with_its_own_connection_does_not_follow_the_rule() {
    let rule_style = ConnectStyle::Relief {
        conductor_width: 300 * UM,
        entries: 4,
        air_gap: 400 * UM,
    };
    let own = |entries| ConnectStyle::Relief {
        conductor_width: 300 * UM,
        entries,
        air_gap: 400 * UM,
    };
    let detail = |angle, auto| tr_model::ConnectDetail {
        angle,
        auto,
        closed_gap: None,
    };
    let closed = tr_model::ConnectDetail {
        closed_gap: Some(700 * UM),
        ..Default::default()
    };
    // (style, detail, copper right of the land, on its diagonal); the rule has four spokes at 90
    type Case = (ConnectStyle, tr_model::ConnectDetail, bool, bool);
    let cases: [Case; 6] = [
        (own(4), detail(Some(45.0), None), false, true),
        (own(4), detail(None, None), true, false),
        // Auto: round lands have their spokes on the diagonals, the square pad on its sides (below)
        (own(4), detail(Some(90.0), Some(0)), false, true),
        (own(2), detail(Some(45.0), None), false, true),
        (ConnectStyle::Direct, Default::default(), true, true),
        (ConnectStyle::NoConnect, closed, false, false),
    ];
    for (style, detail, right, diagonal) in cases {
        let (mut b, poly, _) = pour_board(None, PourSettings::default());
        b.add_rule(
            "pc",
            1,
            Scope::All,
            Scope::All,
            RuleKind::PolygonConnectFull {
                th_pad: rule_style,
                smd_pad: rule_style,
                via: rule_style,
                th_pad_angle: 90.0,
                smd_pad_angle: 90.0,
                via_angle: 90.0,
                th_pad_auto: None,
                smd_pad_auto: None,
                via_auto: None,
            },
        );
        let (pads, via) = {
            let b = b.board();
            let pads: Vec<_> = b.pads().iter().map(|p| p.id).collect();
            (pads, b.vias().iter().next().unwrap().id)
        };
        let ctx = format!("{style:?} {detail:?}");
        let check = |b: &BoardBuilder, set: [bool; 3]| {
            let g = from_model(b.board());
            let rule = ModelClearance::new(b.board());
            let fill = pour_polygon(&g, b.board(), poly, &rule).unwrap();
            let lands = [
                (5, 1000 * UM, 1000 * UM),
                (12, 700 * UM, 950 * UM),
                (19, 500 * UM, 500 * UM),
            ];
            for ((x, r, diag), set) in lands.into_iter().zip(set) {
                let at = Point::new(x * MM, 10 * MM);
                let got = (spoke_at(&fill, at, r, 0.0), spoke_at(&fill, at, diag, 45.0));
                let rectangle = detail.auto.is_some() && x == 12;
                let want = match set {
                    true if rectangle => (true, false),
                    true => (right, diagonal),
                    false => (true, false),
                };
                assert_eq!(got, want, "land at {x} mm: {ctx}");
            }
            fill
        };
        check(&b, [false; 3]);
        {
            let v = b.via_mut(via).unwrap();
            (v.connect, v.connect_detail) = (Some(style), detail);
        }
        let fill = check(&b, [false, false, true]);
        if style == ConnectStyle::NoConnect {
            // the gap has the land's own width, not the clearance of the rules
            let r = b.board().via(via).unwrap().diameter / 2;
            let at = Point::new(19 * MM, 10 * MM);
            assert!(!spoke_at(&fill, at, r + 690 * UM, 0.0));
            assert!(spoke_at(&fill, at, r + 710 * UM, 0.0));
        }
        for p in pads {
            let p = b.pad_mut(p).unwrap();
            (p.connect, p.connect_detail) = (Some(style), detail);
        }
        check(&b, [true; 3]);
    }
}

/// Q-438: a pad with its own shape per layer has its own connection per layer; a layer without one follows the rule.
#[test]
fn a_connection_for_one_layer_leaves_the_others_to_the_rule() {
    let own = tr_model::LayerConnect {
        style: ConnectStyle::NoConnect,
        detail: tr_model::ConnectDetail {
            closed_gap: Some(700 * UM),
            ..Default::default()
        },
    };
    for (on_top, open) in [(true, false), (false, true)] {
        let (mut b, poly, [th, ..]) = pour_board(None, PourSettings::default());
        let style = ConnectStyle::Direct;
        b.add_rule(
            "pc",
            1,
            Scope::All,
            Scope::All,
            RuleKind::PolygonConnect { style },
        );
        let layers = &mut b.pad_mut(tr_model::PadId(th.0)).unwrap().layer_connects;
        *(if on_top {
            &mut layers.top
        } else {
            &mut layers.bottom
        }) = Some(own);
        let g = from_model(b.board());
        let rule = ModelClearance::new(b.board());
        let fill = pour_polygon(&g, b.board(), poly, &rule).unwrap();
        // the pour is on the top layer; the pad has a radius of 0.8 mm
        let at = Point::new(5 * MM, 10 * MM);
        assert_eq!(spoke_at(&fill, at, 1400 * UM, 0.0), open, "top: {on_top}");
        assert!(spoke_at(&fill, at, 1600 * UM, 0.0));
    }
}

/// The closed gap around a rectangular pad has square corners like a relief (measured on a poured board, Q-438).
#[test]
fn the_closed_gap_of_a_square_pad_has_square_corners() {
    let (mut b, poly, [_, smd, ..]) = pour_board(None, PourSettings::default());
    let p = b.pad_mut(tr_model::PadId(smd.0)).unwrap();
    p.connect = Some(ConnectStyle::NoConnect);
    p.connect_detail.closed_gap = Some(500 * UM);
    let g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    let fill = pour_polygon(&g, b.board(), poly, &rule).unwrap();
    // pad 1 x 1 mm at (12, 10), so the gap ends 1 mm from its middle on both axes
    let corner = |d| Point::new(12 * MM + d, 10 * MM + d);
    assert!(!inside(&fill, corner(990 * UM)));
    assert!(inside(&fill, corner(1010 * UM)));
}

/// Q-438: conductors moved by hand stand where the land says, turned with it, instead of at the angle of the setting.
#[test]
fn moved_conductors_replace_the_ones_of_the_setting() {
    let (mut b, poly, [_, smd, via, _]) = pour_board(None, PourSettings::default());
    let relief = ConnectStyle::Relief {
        conductor_width: 200 * UM,
        entries: 4,
        air_gap: 300 * UM,
    };
    let point = |edge, at| tr_model::ConductorPoint { edge, at };
    let p = b.pad_mut(tr_model::PadId(smd.0)).unwrap();
    p.connect = Some(relief);
    p.rotation = 90.0;
    // unturned: the right side a quarter from its lower end, and the middle of the top
    p.conductor_points = vec![point(2, 0.25), point(3, 0.5)];
    let v = b.via_mut(tr_model::ViaId(via.0)).unwrap();
    v.connect = Some(relief);
    // the middle of the quarter from 90 to 180 degrees
    v.conductor_points = vec![point(1, 0.5)];
    let g = from_model(b.board());
    let rule = ModelClearance::new(b.board());
    let mut cache = tr_geom::model::PourCache::new(200 * MM);
    let tiled = cache.pour(&g, b.board(), poly, &rule).unwrap();
    let whole = pour_polygon(&g, b.board(), poly, &rule).unwrap();
    for fill in [&tiled, &whole] {
        // 0.65 mm from the middle of the 1 mm pad at (12, 10): the middle of its gap
        let at = |x: Coord, y: Coord| inside(fill, Point::new(12 * MM + x * UM, 10 * MM + y * UM));
        assert!(at(250, 650) && at(-650, 0));
        assert!(!at(0, 650) && !at(650, 0) && !at(0, -650) && !at(-250, 650));
        // 0.45 mm from the middle of the 0.6 mm via at (19, 10)
        for (turn, open) in [(135.0, true), (45.0, false), (225.0, false), (90.0, false)] {
            let at = Point::new(19 * MM, 10 * MM);
            assert_eq!(spoke_at(fill, at, 450 * UM, turn), open, "{turn}");
        }
    }
    let of = |id: u64| {
        let report = cache.thermal_report(&g, poly);
        let check = report.into_iter().find(|c| c.id == id).unwrap();
        (check.expected, check.connected)
    };
    assert_eq!((of(smd.0), of(via.0)), ((2, 2), (1, 1)));
}

/// Q-438: a conductor on a sharp corner of a rectangle or an octagon runs between the two sides, through the whole gap.
#[test]
fn a_moved_conductor_on_a_corner_reaches_the_pour() {
    let relief = ConnectStyle::Relief {
        conductor_width: 200 * UM,
        entries: 4,
        air_gap: 300 * UM,
    };
    let leg = tr_geom::shape::Shape::octagon_leg(500 * UM, 500 * UM);
    // (kind, side, place, corner of the land, direction): the right side of the rectangle at its upper end; of the
    // octagon, whose sides run clockwise, at its lower end
    let cases = [
        (tr_model::PadShapeKind::Rect, 2, 1.0, 500 * UM, 45.0_f64),
        (
            tr_model::PadShapeKind::Octagon,
            5,
            1.0,
            leg - 500 * UM,
            -22.5,
        ),
    ];
    for (kind, edge, at, y, dir) in cases {
        for rotation in [0.0, 30.0] {
            let (mut b, poly, [_, smd, ..]) = pour_board(None, PourSettings::default());
            let p = b.pad_mut(tr_model::PadId(smd.0)).unwrap();
            p.connect = Some(relief);
            p.rotation = rotation;
            let tr_model::PadStack::Smd { shape, .. } = &mut p.stack else {
                panic!("a surface pad")
            };
            *shape = tr_model::PadShape::Simple {
                kind,
                size_x: MM,
                size_y: MM,
                offset: Point::ORIGIN,
            };
            p.conductor_points = vec![tr_model::ConductorPoint { edge, at }];
            let g = from_model(b.board());
            let rule = ModelClearance::new(b.board());
            let mut cache = tr_geom::model::PourCache::new(200 * MM);
            let tiled = cache.pour(&g, b.board(), poly, &rule).unwrap();
            let whole = pour_polygon(&g, b.board(), poly, &rule).unwrap();
            for fill in [&tiled, &whole] {
                // `d` um from the corner along the conductor and `side` um beside it
                let on = |d: f64, side: f64| {
                    let (s, c) = dir.to_radians().sin_cos();
                    let um = UM as f64;
                    let x = 500.0 * um + (d * c - side * s) * um;
                    let y = y as f64 + (d * s + side * c) * um;
                    let q = Point::new(12 * MM + x.round() as Coord, 10 * MM + y.round() as Coord);
                    inside(fill, q.rotated(Point::new(12 * MM, 10 * MM), rotation))
                };
                for d in [60.0, 150.0, 250.0, 330.0, 420.0] {
                    assert!(on(d, 0.0) && on(d, 90.0) && on(d, -90.0), "{kind:?} {d}");
                }
                assert!(!on(150.0, 115.0) && !on(150.0, -115.0), "{kind:?}");
            }
            let check = cache.thermal_report(&g, poly);
            let check = check.into_iter().find(|c| c.id == smd.0).unwrap();
            assert_eq!((check.expected, check.connected), (1, 1));
        }
    }
}
