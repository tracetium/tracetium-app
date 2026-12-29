//! Q-456 – how far a pour stays from the board outline and from a board cut-out, against the values measured on boards
//! poured in RefEDA 26.10 (mil): the outline cuts a pour only through a `BoardOutlineClearance` rule above 0, a cut-out
//! always does, with the larger of that rule and the clearance rule. A KiCad board keeps ending at its outline.

use tr_geom::model::{from_model, pour_polygon, FillForm, ModelClearance, PourCache};
use tr_model::*;

/// A 2000 × 1000 mil board with a 400 mil square hole; the outline of the pour lies 500 mil outside the board.
fn board(clearance: f64, edge: Option<f64>, refeda: bool) -> (BoardBuilder, PolygonId) {
    let rect = |a: f64, b: f64, c: f64, d: f64| Rect::new(Point::mil(a, b), Point::mil(c, d));
    let mut b = Board::builder(2, mil(62.0));
    b.pours_pass_edge(refeda);
    b.outline_rect(rect(0.0, 0.0, 2000.0, 1000.0));
    b.add_cutout(Contour::rect(rect(800.0, 300.0, 1200.0, 700.0)));
    let gap = mil(clearance);
    let kind = RuleKind::Clearance { gap };
    b.add_rule("Clearance", 1, Scope::All, Scope::All, kind);
    if let Some(e) = edge {
        let kind = RuleKind::BoardOutlineClearance { gap: mil(e) };
        b.add_rule("Edge", 1, Scope::All, Scope::All, kind);
    }
    let outline = Contour::rect(rect(-500.0, -500.0, 2500.0, 1500.0));
    let settings = PourSettings {
        remove_dead_copper: false,
        ..PourSettings::default()
    };
    let p = b.add_polygon("P", Layer::Copper(0), outline, None, settings);
    (b, p)
}

/// The left end of the copper and the left end of the hole in it (mil).
fn ends(fill: &[Shape]) -> (f64, f64) {
    let left = |c: &Contour| c.bbox().min.x as f64 / mil(1.0) as f64;
    assert_eq!((fill.len(), fill[0].holes.len()), (1, 1));
    (left(&fill[0].outer), left(&fill[0].holes[0]))
}

fn poured(b: &Board, p: PolygonId) -> Vec<Shape> {
    pour_polygon(&from_model(b), b, p, &ModelClearance::new(b)).unwrap()
}

/// The gap is never below the rule, and above it by at most the 0.5 mil the pour allows for its arcs.
fn assert_gap(actual: f64, rule: f64, what: &str) {
    assert!(
        actual > rule - 0.01 && actual < rule + 0.5,
        "{what}: {actual} for {rule}"
    );
}

#[test]
fn a_pour_ends_at_the_edges_as_measured() {
    // clearance, board outline clearance, copper from the outline (None = not cut), copper from the cut-out
    let measured = [
        (10.0, None, None, 10.0),
        (10.0, Some(20.0), Some(20.0), 20.0),
        (10.0, Some(5.0), Some(5.0), 10.0),
        (20.0, Some(3.0), Some(3.0), 20.0),
        (10.0, Some(0.0), None, 10.0),
    ];
    for (clearance, edge, outline, cutout) in measured {
        let what = format!("clearance {clearance}, edge {edge:?}");
        let (b, p) = board(clearance, edge, true);
        let (left, hole) = ends(&poured(b.board(), p));
        match outline {
            Some(gap) => assert_gap(left, gap, &what),
            None => assert_eq!(left, -500.0, "{what}"),
        }
        assert_gap(800.0 - hole, cutout, &what);
    }
    // the straight sides measured: 10.195 for a rule of 10, 20.391 for 20
    for (rule, side) in [(10.0, 10.195), (20.0, 20.391)] {
        let (b, p) = board(rule, Some(rule), true);
        let (left, hole) = ends(&poured(b.board(), p));
        assert!((left - side).abs() < 0.01, "outline {rule}: {left}");
        assert!((800.0 - hole - side).abs() < 0.01, "cut-out {rule}: {hole}");
    }
}

/// Two board outline clearance rules: the first that applies counts, chosen on its own for the outline and the cut-out.
#[test]
fn the_first_rule_by_priority_counts_at_each_edge() {
    let query = |q: &str| Scope::Query(q.into());
    let all = || Scope::All;
    let measured = [
        ((query("IsPolygon"), 30.0), (all(), 12.0), (30.0, 12.0)),
        ((query("InPolygon"), 30.0), (all(), 12.0), (12.0, 30.0)),
        ((all(), 12.0), (query("IsPolygon"), 30.0), (12.0, 12.0)),
        ((query("InNet('GND')"), 30.0), (all(), 12.0), (30.0, 30.0)),
        ((query("InNet('XN')"), 30.0), (all(), 12.0), (12.0, 12.0)),
    ];
    for (first, second, (outline, cutout)) in measured {
        let what = format!("{first:?}, {second:?}");
        let (mut b, p) = board(10.0, None, true);
        let net = b.net("GND");
        b.polygon_mut(p).unwrap().net = Some(net);
        // the second one is made first: the priority decides, not the order in the file
        for (name, priority, (scope, gap)) in [("Second", 2, second), ("First", 1, first)] {
            let kind = RuleKind::BoardOutlineClearance { gap: mil(gap) };
            b.add_rule(name, priority, scope, Scope::All, kind);
        }
        let (left, hole) = ends(&poured(b.board(), p));
        assert_gap(left, outline, &what);
        assert_gap(800.0 - hole, cutout, &what);
    }
}

#[test]
fn a_disabled_rule_does_not_cut_at_the_outline() {
    let (mut b, p) = board(10.0, Some(20.0), true);
    let edge = b.board().rules().iter().find(|r| r.name == "Edge");
    let id = edge.unwrap().id;
    b.rule_mut(id).unwrap().enabled = false;
    let (left, hole) = ends(&poured(b.board(), p));
    assert_eq!(left, -500.0);
    assert_gap(800.0 - hole, 10.0, "cut-out");
}

#[test]
fn a_pour_of_another_board_ends_at_the_outline_without_a_rule() {
    let (b, p) = board(10.0, None, false);
    let (left, hole) = ends(&poured(b.board(), p));
    assert!((0.0..0.05).contains(&left), "{left}");
    assert!((0.0..0.05).contains(&(800.0 - hole)), "{hole}");
}

/// The tiled pours of an open board follow a changed rule when they are poured again.
#[test]
fn a_changed_rule_moves_the_copper_of_the_open_board() {
    let (mut b, p) = board(10.0, Some(20.0), true);
    let mut g = from_model(b.board());
    let mut cache = PourCache::with_form(mil(500.0), FillForm::Merged);
    let rule = ModelClearance::new(b.board());
    cache.pour_all(&mut g, &mut b, &rule);
    let of = |b: &BoardBuilder| ends(b.board().polygon(p).unwrap().fill.as_ref().unwrap());
    let (left, hole) = of(&b);
    assert_gap(left, 20.0, "outline before");
    assert_gap(800.0 - hole, 20.0, "cut-out before");
    let id = |b: &BoardBuilder, name: &str| {
        let mut all = b.board().rules().iter();
        all.find(|r| r.name == name).unwrap().id
    };
    let (edge, clearance) = (id(&b, "Edge"), id(&b, "Clearance"));
    b.rule_mut(edge).unwrap().enabled = false;
    b.rule_mut(clearance).unwrap().kind = RuleKind::Clearance { gap: mil(15.0) };
    let rule = ModelClearance::new(b.board());
    cache.pour_all(&mut g, &mut b, &rule);
    let (left, hole) = of(&b);
    assert_eq!(left, -500.0, "outline after");
    assert_gap(800.0 - hole, 15.0, "cut-out after");
}

/// The values per object kind (measured): at the outline Poly–OutlineEdge counts, at a cut-out the larger of
/// Poly–CutoutEdge and the clearance rule's Poly–Region; a missing pair takes `GENERICCLEARANCE`, never `GAP`, and the
/// pairs of other kinds have no part in it.
#[test]
fn the_pairs_of_poured_copper_count_as_measured() {
    // (outline pair, cut-out pair), (clearance, its Poly–Region pair), copper from the outline and from the cut-out
    type Row = (
        (Option<i64>, Option<i64>),
        (i64, Option<i64>),
        (Option<f64>, f64),
    );
    let measured: [Row; 14] = [
        ((Some(44), Some(46)), (12, None), (Some(44.0), 46.0)),
        ((Some(44), None), (12, None), (Some(44.0), 13.0)),
        ((Some(44), None), (17, None), (Some(44.0), 17.0)),
        ((Some(44), None), (0, None), (Some(44.0), 13.0)),
        ((Some(44), Some(0)), (12, None), (Some(44.0), 12.0)),
        ((Some(44), Some(0)), (17, None), (Some(44.0), 17.0)),
        ((Some(44), Some(0)), (0, None), (Some(44.0), 0.0)),
        ((None, Some(46)), (12, None), (Some(13.0), 46.0)),
        ((Some(0), Some(46)), (12, None), (None, 46.0)),
        ((Some(44), Some(46)), (90, None), (Some(44.0), 90.0)),
        ((Some(44), Some(46)), (12, Some(90)), (Some(44.0), 90.0)),
        ((None, None), (12, None), (Some(13.0), 13.0)),
        ((None, None), (17, None), (Some(13.0), 17.0)),
        ((Some(0), Some(0)), (12, None), (None, 12.0)),
    ];
    for ((outline, cutout), (clearance, region), (at_outline, at_cutout)) in measured {
        let what = format!("{outline:?} {cutout:?}, clearance {clearance} {region:?}");
        let (mut b, p) = board(1.0, None, true);
        let old = b.board().rules().iter().next().unwrap().id;
        b.remove(old);
        // every other pair has a value of its own that would show
        let mut edge = String::new();
        for kind in ["Region", "Track", "Fill", "Arc"] {
            for side in ["OutlineEdge", "CutoutEdge"] {
                edge += &format!("ClearanceObj_{kind}-ClearanceObj_{side}:700000;");
            }
        }
        for (side, v) in [("OutlineEdge", outline), ("CutoutEdge", cutout)] {
            if let Some(v) = v {
                edge += &format!("ClearanceObj_Poly-ClearanceObj_{side}:{v}0000;");
            }
        }
        let pair = region.map(|v| format!("ClearanceObj_Poly-ClearanceObj_Region:{v}0000"));
        let rules = [
            ("BoardOutlineClearance", 13, edge),
            ("Clearance", clearance, pair.unwrap_or_default()),
        ];
        for (kind, generic, pairs) in rules {
            let raw = [
                ("RULEKIND", kind.to_string()),
                ("NAME", kind.to_string()),
                ("ENABLED", "TRUE".into()),
                ("PRIORITY", "1".into()),
                ("SCOPE1EXPRESSION", "All".into()),
                ("SCOPE2EXPRESSION", "All".into()),
                ("GAP", "111mil".into()),
                ("GENERICCLEARANCE", format!("{generic}mil")),
                ("OBJECTCLEARANCES", pairs),
            ];
            let raw = raw.map(|(k, v)| (k.to_string(), v));
            b.add_rule_record(None, raw.to_vec());
        }
        let (left, hole) = ends(&poured(b.board(), p));
        // a straight side lies up to 2 % further out: the pour cuts its arcs into corners
        let gap = |actual: f64, rule: f64| {
            let most = rule * 1.03 + 0.05;
            assert!(actual > rule - 0.01 && actual < most, "{what}: {actual}");
        };
        match at_outline {
            Some(rule) => gap(left, rule),
            None => assert_eq!(left, -500.0, "{what}"),
        }
        gap(800.0 - hole, at_cutout);
    }
}

/// A cavity (Q-520), measured: a ring of radius 150 mil with a square hole of 120, without a net, on the layer of the
/// pour, clearance 12 and board outline clearance 13 mil. RefEDA leaves the copper 162.2 to 162.5 mil from the centre
/// and a square of 95.5 in the hole: the clearance rule counts, the board edge rule does not.
#[test]
fn a_pour_keeps_the_clearance_from_a_cavity() {
    let (mut b, p) = board(12.0, Some(13.0), true);
    let net = b.net("GND");
    b.polygon_mut(p).unwrap().net = Some(net);
    let at = Point::mil(400.0, 500.0);
    let half = Point::mil(60.0, 60.0);
    let mut ring = Shape::new(Contour::circle(at, mil(150.0)));
    ring.holes = vec![Contour::rect(Rect::new(at - half, at + half))];
    b.add_region(Layer::Copper(0), ring, RegionKind::Cavity, None);
    let fill = poured(b.board(), p);
    // the piece in the hole, and the hole of the large piece around the ring
    let near = |c: &Contour| c.bbox().max.x < mil(600.0);
    let inner = fill.iter().find(|s| near(&s.outer)).unwrap();
    let inner = inner.outer.bbox();
    let side = (inner.max.x - inner.min.x) as f64 / mil(1.0) as f64;
    assert!((side - 95.5).abs() < 0.05, "{side}");
    let around = fill.iter().flat_map(|s| &s.holes);
    let around: Vec<_> = around.filter(|c| near(c)).collect();
    assert_eq!((fill.len(), around.len()), (2, 1));
    for q in around[0].flatten(mil(0.01)) {
        let r = ((q.x - at.x) as f64).hypot((q.y - at.y) as f64) / mil(1.0) as f64;
        assert!(r > 162.0 && r < 162.6, "{r}");
    }
}

/// Cavities of a damaged file: no corner, one corner, no area, corners far outside every board. The pour is made; the
/// one that reaches over half of the board takes that half.
#[test]
fn damaged_cavities_do_not_stop_a_pour() {
    let far = 9e10;
    let points = |v: &[(f64, f64)]| {
        let v: Vec<_> = v.iter().map(|q| Point::mil(q.0, q.1)).collect();
        Shape::new(Contour::from_points(v))
    };
    let (mut b, p) = board(12.0, None, true);
    let on = Layer::Copper(0);
    let mut hole = points(&[(100.0, 100.0), (200.0, 100.0), (200.0, 200.0)]);
    hole.holes = vec![
        Contour::from_points([]),
        Contour::from_points([Point::mil(-far, far)]),
    ];
    for shape in [
        points(&[]),
        points(&[(1.0, 1.0)]),
        points(&[(1.0, 1.0), (9.0, 1.0)]),
        hole,
        points(&[(1500.0, -far), (far, -far), (far, far), (1500.0, far)]),
    ] {
        b.add_region(on, shape, RegionKind::Cavity, None);
    }
    let fill = poured(b.board(), p);
    let right = fill.iter().map(|s| s.outer.bbox().max.x).max().unwrap();
    assert_gap(1500.0 - right as f64 / mil(1.0) as f64, 12.0, "far away");
}

/// A clearance rule of 3 m, which a file can hold, at a cavity, at a board cut-out (r1-1 of the review of PR 329) and
/// at a cut-out with a retraced spike (r2-1): the pour is made, and no copper is left on a board this small. Dead
/// copper stays, so an empty pour is the obstacle's doing; 12 mil leaves copper with every obstacle (the control).
#[test]
fn a_cavity_under_a_clearance_of_metres_leaves_no_copper() {
    let rect = |a: f64, c: f64| Rect::new(Point::mil(a, a), Point::mil(c, c));
    let spiked = [
        (1500.0, 1500.0),
        (1600.0, 1500.0),
        (1600.0, 1600.0),
        (1500.0, 1600.0),
        (1500.0, 1500.0),
        (1300.0, 1300.0),
        (1500.0, 1500.0),
    ];
    for obstacle in ["cavity", "cut-out", "spiked cut-out"] {
        for (gap, copper) in [(mil(12.0), true), (mm(3000.0), false)] {
            let mut b = Board::builder(2, mil(62.0));
            b.pours_pass_edge(true);
            b.outline_rect(rect(0.0, 2000.0));
            match obstacle {
                "cavity" => {
                    let cavity = Shape::new(Contour::rect(rect(400.0, 600.0)));
                    b.add_region(Layer::Copper(0), cavity, RegionKind::Cavity, None);
                }
                "cut-out" => {
                    b.add_cutout(Contour::rect(rect(1500.0, 1600.0)));
                }
                _ => {
                    b.add_cutout(Contour::from_points(spiked.map(|(x, y)| Point::mil(x, y))));
                }
            }
            let kind = RuleKind::Clearance { gap };
            b.add_rule("Clearance", 1, Scope::All, Scope::All, kind);
            let outline = Contour::rect(rect(100.0, 1900.0));
            let settings = PourSettings {
                remove_dead_copper: false,
                ..PourSettings::default()
            };
            let p = b.add_polygon("P", Layer::Copper(0), outline, None, settings);
            let fill = poured(b.board(), p);
            assert_eq!(!fill.is_empty(), copper, "{obstacle} {gap}");
        }
    }
}

/// The rules, layers and nets of a cavity (Q-520), measured on a square cavity of 200 mil with a hole of 120: the
/// copper keeps the pair Poly–Region of the clearance rule outside and in the hole, 0 lets it touch.
#[test]
fn a_cavity_counts_by_the_clearance_rule_and_its_layer() {
    let top = Layer::Copper(0);
    let multi = Layer::MultiLayer;
    let mech = Layer::Mechanical(1);
    let pairs = "ClearanceObj_Arc-ClearanceObj_Poly:220000;ClearanceObj_Poly-ClearanceObj_Region:300000;ClearanceObj_Poly-ClearanceObj_Track:340000";
    let edge = "ClearanceObj_CavityEdge-ClearanceObj_Poly:500000";
    let hatch = PourFill::Hatched {
        track_width: mil(8.0),
        grid: mil(20.0),
        hatch_45: false,
        lines: HatchLines::Both,
    };
    // clearance and its pairs, pairs of the board edge rule, layer and net of the cavity, fill, gap (None = no gap)
    let solid = PourFill::Solid;
    let measured = [
        (12, "", "", top, None, solid, Some(12.24)),
        (12, pairs, "", top, None, solid, Some(30.26)),
        (12, "", edge, top, None, solid, Some(12.24)),
        (0, "", edge, top, None, solid, Some(0.0)),
        (12, "", "", top, Some("GND"), solid, Some(12.24)),
        (12, "", "", top, Some("VCC"), solid, Some(12.24)),
        (12, "", "", multi, None, solid, Some(12.24)),
        (12, "", "", mech, None, solid, None),
        (12, "", "", Layer::Copper(1), None, solid, None),
        // the axis of the outermost track at 16.31 and 34.29, half its width nearer the copper
        (12, "", "", top, None, hatch, Some(12.31)),
        (12, pairs, "", top, None, hatch, Some(30.29)),
    ];
    for (clearance, pairs, edges, layer, net, form, gap) in measured {
        let what = format!("{clearance} {pairs} {edges} {layer:?} {net:?} {form:?}");
        let (mut b, p) = board(1.0, None, true);
        let old = b.board().rules().iter().next().unwrap().id;
        b.remove(old);
        for (kind, generic, pairs) in [
            ("BoardOutlineClearance", 13, edges),
            ("Clearance", clearance, pairs),
        ] {
            let generic = format!("{generic}mil");
            let raw = [
                ("RULEKIND", kind),
                ("NAME", kind),
                ("ENABLED", "TRUE"),
                ("PRIORITY", "1"),
                ("SCOPE1EXPRESSION", "All"),
                ("SCOPE2EXPRESSION", "All"),
                ("GAP", &generic),
                ("GENERICCLEARANCE", &generic),
                ("OBJECTCLEARANCES", pairs),
            ];
            b.add_rule_record(None, raw.map(|(k, v)| (k.into(), v.into())).to_vec());
        }
        let gnd = b.net("GND");
        let pour = b.polygon_mut(p).unwrap();
        (pour.net, pour.settings.fill) = (Some(gnd), form);
        let net = net.map(|n| b.net(n));
        let at = Point::mil(400.0, 500.0);
        let square = |half: f64| {
            let d = Point::mil(half, half);
            Contour::rect(Rect::new(at - d, at + d))
        };
        let mut ring = Shape::new(square(100.0));
        ring.holes = vec![square(60.0)];
        b.add_region(layer, ring, RegionKind::Cavity, net);
        let fill = poured(b.board(), p);
        let rings: Vec<Vec<_>> = fill
            .iter()
            .map(|s| [&s.outer].into_iter().chain(&s.holes))
            .map(|all| all.map(|c| c.flatten(mil(0.01))).collect())
            .collect();
        // the copper on the row of the centre, in steps of 0.01 mil from the edge of the cavity
        let copper = |x: f64, y: f64| {
            let q = at + Point::mil(x, y);
            rings.iter().any(|r| tr_geom::dist::point_in_rings(q, r))
        };
        let Some(gap) = gap else {
            assert!(copper(80.0, 0.0), "{what}");
            continue;
        };
        assert!(!copper(80.0, 0.0), "{what}");
        let from = |edge: f64, sign: f64| {
            let steps = (0..6000).map(|i| f64::from(i) * 0.01);
            let mut steps = steps.filter(|d| copper(edge + sign * d, 0.0));
            steps.next().unwrap()
        };
        let outside = from(100.0, 1.0);
        assert!((outside - gap).abs() < 0.1, "{what}: {outside}");
        if gap < 20.0 {
            let hole = from(60.0, -1.0);
            assert!((hole - gap).abs() < 0.1, "{what}: {hole} in the hole");
        }
    }
}
