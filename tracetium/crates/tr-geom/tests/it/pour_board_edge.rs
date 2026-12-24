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
