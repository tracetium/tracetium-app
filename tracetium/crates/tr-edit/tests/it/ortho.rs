//! Owner click-test #2 item 2: the rubber band keeps wires orthogonal while a part is dragged.
use std::collections::BTreeSet;
use tr_edit::stretch_orthogonal;
use tr_model::units::{mil, Point};

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn orthogonal(pts: &[Point]) -> bool {
    pts.windows(2).all(|w| w[0].x == w[1].x || w[0].y == w[1].y)
}

#[test]
fn straight_wire_gets_a_z_with_its_middle_leg_on_the_grid() {
    let g = mil(100.0);
    // horizontal wire 0..1000, its right end (on a pin) moves 300 up and 200 right
    let w = [p(0.0, 0.0), p(1000.0, 0.0)];
    let out = stretch_orthogonal(&w, &[1], p(200.0, 300.0), g, &BTreeSet::new());
    assert_eq!(
        out,
        vec![
            p(0.0, 0.0),
            p(600.0, 0.0),
            p(600.0, 300.0),
            p(1200.0, 300.0)
        ]
    );
    assert!(orthogonal(&out));
    // its left end moves instead – the order of the vertices is kept
    let out = stretch_orthogonal(&w, &[0], p(0.0, -200.0), g, &BTreeSet::new());
    assert_eq!(
        out,
        vec![
            p(0.0, -200.0),
            p(500.0, -200.0),
            p(500.0, 0.0),
            p(1000.0, 0.0)
        ]
    );
    // a short run gets an L
    let w = [p(0.0, 0.0), p(100.0, 0.0)];
    let out = stretch_orthogonal(&w, &[1], p(0.0, 300.0), g, &BTreeSet::new());
    assert!(orthogonal(&out), "{out:?}");
    assert_eq!(out.first(), Some(&p(0.0, 0.0)));
    assert_eq!(out.last(), Some(&p(100.0, 300.0)));
    // moving along the wire keeps it straight
    let w = [p(0.0, 0.0), p(1000.0, 0.0)];
    let out = stretch_orthogonal(&w, &[1], p(300.0, 0.0), g, &BTreeSet::new());
    assert_eq!(out, vec![p(0.0, 0.0), p(1300.0, 0.0)]);
}

#[test]
fn l_shaped_wire_slides_its_corner_unless_something_holds_it() {
    let g = mil(100.0);
    // L: pin end (0,0) → corner (500,0) → (500,-800); the pin moves 200 up
    let w = [p(0.0, 0.0), p(500.0, 0.0), p(500.0, -800.0)];
    let out = stretch_orthogonal(&w, &[0], p(0.0, 200.0), g, &BTreeSet::new());
    assert_eq!(out, vec![p(0.0, 200.0), p(500.0, 200.0), p(500.0, -800.0)]);
    assert!(orthogonal(&out));
    // a junction on the corner pins it → corners are inserted instead, the corner stays
    let pinned: BTreeSet<(i64, i64)> = [(mil(500.0), 0)].into_iter().collect();
    let out = stretch_orthogonal(&w, &[0], p(0.0, 200.0), g, &pinned);
    assert!(orthogonal(&out), "{out:?}");
    assert!(out.contains(&p(500.0, 0.0)));
    assert_eq!(out[0], p(0.0, 200.0));
}

#[test]
fn both_ends_moving_moves_the_whole_wire_and_diagonals_stay_any_angle() {
    let g = mil(100.0);
    let w = [p(0.0, 0.0), p(500.0, 0.0), p(500.0, 500.0)];
    let out = stretch_orthogonal(&w, &[0, 2], p(100.0, 100.0), g, &BTreeSet::new());
    assert_eq!(out, vec![p(100.0, 100.0), p(600.0, 100.0), p(600.0, 600.0)]);
    let w = [p(0.0, 0.0), p(500.0, 500.0)];
    let out = stretch_orthogonal(&w, &[1], p(100.0, 0.0), g, &BTreeSet::new());
    assert_eq!(out, vec![p(0.0, 0.0), p(600.0, 500.0)]);
}
