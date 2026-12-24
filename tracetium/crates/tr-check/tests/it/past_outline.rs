//! Q-456 – poured copper past the board outline is said: as a violation while the board edge type is ticked, also
//! without a rule, and as a warning when it is not.
use std::sync::atomic::AtomicBool;
use tr_check::batch::{run_batch, BatchOptions, BatchResult};
use tr_check::past_outline::{pours_past_outline, warning};
use tr_check::violation::ViolationKind;
use tr_model::{
    mm, Board, BoardBuilder, Contour, Layer, Point, PourSettings, Rect, RuleType, Shape,
};

fn rect(a: f64, b: f64, c: f64, d: f64) -> Contour {
    Contour::rect(Rect::new(Point::mm(a, b), Point::mm(c, d)))
}

/// A 40 × 20 mm board with a notch 10 mm wide in its top edge.
fn notched() -> BoardBuilder {
    let mut b = Board::builder(2, mm(1.6));
    let corners = [
        (0.0, 0.0),
        (40.0, 0.0),
        (40.0, 20.0),
        (25.0, 20.0),
        (25.0, 10.0),
        (15.0, 10.0),
        (15.0, 20.0),
        (0.0, 20.0),
    ];
    b.outline(Contour::from_points(corners.map(|(x, y)| Point::mm(x, y))));
    b
}

fn pour(b: &mut BoardBuilder, name: &str, copper: Contour) {
    let outline = rect(-5.0, -5.0, 45.0, 25.0);
    let id = b.add_polygon(
        name,
        Layer::Copper(0),
        outline,
        None,
        PourSettings::default(),
    );
    b.polygon_mut(id).unwrap().fill = Some(vec![Shape::new(copper)]);
}

fn check(b: &Board, ticked: bool) -> BatchResult {
    let mut opts = BatchOptions::default();
    if !ticked {
        opts.types.remove(&RuleType::BoardOutlineClearance);
    }
    run_batch(b, &opts, &AtomicBool::new(false), &mut |_| {})
}

#[test]
fn copper_past_the_outline_is_named() {
    let mut b = notched();
    pour(&mut b, "on the edge", rect(0.0, 0.0, 40.0, 10.0));
    pour(&mut b, "rounding", rect(-0.005, 0.0, 40.005, 10.0));
    assert_eq!(warning(b.board()), None);
    pour(&mut b, "past", rect(-0.05, 0.0, 5.0, 10.0));
    // all its corners lie on the board, the copper crosses the notch
    pour(&mut b, "notch", rect(10.0, 5.0, 30.0, 15.0));
    let b = b.build();
    assert_eq!(pours_past_outline(&b), ["past", "notch"]);
    let line = warning(&b).unwrap();
    assert!(line.starts_with("Copper past the board outline: polygon pours past, notch."));
}

#[test]
fn a_board_without_an_outline_has_no_outside() {
    let mut b = Board::builder(2, mm(1.6));
    pour(&mut b, "P", rect(0.0, 0.0, 40.0, 10.0));
    assert_eq!(warning(b.board()), None);
}

#[test]
fn the_rule_check_says_it_with_and_without_the_type() {
    let mut b = notched();
    pour(&mut b, "past", rect(-1.0, 0.0, 5.0, 10.0));
    let b = b.build();
    assert_eq!(b.rules().iter().count(), 0);
    let said = |r: &BatchResult| r.warnings.iter().any(|w| w.contains("polygon pour past."));
    let ticked = check(&b, true);
    assert_eq!(ticked.count(ViolationKind::BoardEdge), 1);
    assert!(!said(&ticked));
    let not = check(&b, false);
    assert_eq!(not.count(ViolationKind::BoardEdge), 0);
    assert!(said(&not), "{:?}", not.warnings);
}
