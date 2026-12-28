//! A pad whose copper stands beside its hole, in the checks and in a pour. The annular rings were measured in the
//! reference tool (mil): the shortest way from the edge of the hole to the edge of the shifted copper.
use std::sync::atomic::AtomicBool;
use tr_check::{run_batch, BatchOptions, ViolationKind};
use tr_model::units::mil;
use tr_model::{
    Board, BoardBuilder, Contour, Hole, HoleKind, Layer, PadShape, PadShapeKind, Point,
    PourSettings, Rect, RuleKind, RuleType, Scope,
};

const ROUND: HoleKind = HoleKind::Round;

fn slot(rotation: f64) -> HoleKind {
    HoleKind::Slot {
        length: mil(50.0),
        rotation,
    }
}

/// One pad 100 × 60 mil with a 24 mil hole at 1000 / 1000 mil.
fn board(shift: (f64, f64), angle: f64, kind: HoleKind) -> BoardBuilder {
    let mut b = Board::builder(2, mil(63.0));
    b.outline_rect(Rect::new(
        Point::ORIGIN,
        Point::new(mil(2000.0), mil(2000.0)),
    ));
    let net = b.net("GND");
    let shape = PadShape::Simple {
        kind: PadShapeKind::Rect,
        size_x: mil(100.0),
        size_y: mil(60.0),
        offset: Point::new(mil(shift.0), mil(shift.1)),
    };
    let mut hole = Hole::round(mil(24.0), true);
    hole.kind = kind;
    let at = Point::new(mil(1000.0), mil(1000.0));
    let id = b.add_th_pad(None, "1", at, shape, hole, Some(net));
    b.pad_mut(id).unwrap().rotation = angle;
    b
}

/// The ring the check reports under a rule of `limit` mil, `None` = the pad keeps the rule.
fn ring(limit: f64, shift: (f64, f64), angle: f64, kind: HoleKind) -> Option<f64> {
    let mut b = board(shift, angle, kind);
    let ring = mil(limit);
    b.add_rule(
        "Ring",
        1,
        Scope::All,
        Scope::All,
        RuleKind::MinAnnularRing { ring },
    );
    let o = BatchOptions {
        types: [RuleType::MinimumAnnularRing].into_iter().collect(),
        polygon_necks: false,
        ..BatchOptions::default()
    };
    let r = run_batch(&b.build(), &o, &AtomicBool::new(false), &mut |_| {});
    r.violations
        .iter()
        .filter(|v| v.detail == ViolationKind::AnnularRing)
        .map(|v| v.actual.unwrap() as f64 / mil(1.0) as f64)
        .next()
}

#[test]
fn the_annular_ring_is_measured_to_the_shifted_copper() {
    for (shift, angle, kind, want) in [
        ((15.0, 7.0), 0.0, ROUND, 11.0),
        ((-12.0, 9.0), 30.0, ROUND, 9.0),
        ((15.0, 7.0), 0.0, HoleKind::Square, 11.0),
        ((0.0, 0.0), 0.0, slot(90.0), 5.0),
        ((15.0, 7.0), 30.0, slot(30.0), 4.5),
        // no ring at all: the hole crosses the edge of the copper, or lies outside
        ((15.0, 7.0), 0.0, slot(90.0), 0.0),
        ((60.0, 0.0), 0.0, ROUND, 0.0),
    ] {
        let got = ring(12.0, shift, angle, kind).expect("a ring under 12 mil");
        assert!(
            (got - want).abs() < 0.05,
            "{shift:?} {angle} {kind:?}: {got} mil, measured {want}"
        );
    }
    assert_eq!(ring(12.0, (0.0, 0.0), 0.0, ROUND), None);
    assert_eq!(ring(10.9, (15.0, 7.0), 0.0, ROUND), None);
}

/// The relief of a pour goes around the shifted copper and its spokes meet in the middle of it, not in the hole.
#[test]
fn a_thermal_relief_follows_the_shifted_copper() {
    let mut b = board((15.0, 7.0), 30.0, ROUND);
    let net = b.net("GND");
    let whole = Rect::new(
        Point::new(mil(500.0), mil(500.0)),
        Point::new(mil(1500.0), mil(1500.0)),
    );
    let top = Layer::Copper(0);
    let settings = PourSettings::default();
    let id = b.add_polygon("P", top, Contour::rect(whole), Some(net), settings);
    let rule = tr_geom::model::ModelClearance::new(b.board());
    let mut g = tr_geom::model::from_model(b.board());
    tr_geom::model::pour_all(&mut g, &mut b, &rule);
    let b = b.build();
    let fill = b.polygon(id).unwrap().fill.clone().unwrap();
    // the gaps between the spokes are holes of the pour; their common box stands around the copper
    let gaps: Vec<&Contour> = fill.iter().flat_map(|s| &s.holes).collect();
    assert_eq!(gaps.len(), 4, "four spokes");
    let boxes = gaps.iter().map(|c| c.bbox());
    let all = boxes.reduce(|a, c| a.union(c)).unwrap();
    let mid = all.center();
    // measured: 15 / 7 at 30° puts the copper 9.49 / 13.56 mil from the hole
    let want = Point::new(mil(1009.49), mil(1013.56));
    assert!(
        (mid.x - want.x).abs() < mil(0.1) && (mid.y - want.y).abs() < mil(0.1),
        "{mid:?} {want:?}"
    );
    // and the four gaps are the same two pairs seen from that middle
    let mut around: Vec<(i64, i64)> = gaps
        .iter()
        .map(|c| c.bbox().center())
        .map(|p| (p.x - want.x, p.y - want.y))
        .collect();
    around.sort_unstable();
    for (a, z) in [(0, 3), (1, 2)] {
        let sum = (around[a].0 + around[z].0, around[a].1 + around[z].1);
        assert!(
            sum.0.abs() < mil(0.5) && sum.1.abs() < mil(0.5),
            "{around:?}"
        );
    }
}
