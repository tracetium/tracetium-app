//! R2 RefEDA project compile R20261103T1909: dragging a part must not cut a T-junction that sits in the middle of a
//! stretched wire (synthetic geometry: a pin wire runs through a junction 100 mil from the pin that joins a branch;
//! the part moves 500 mil along the wire, past the junction).
use std::collections::BTreeSet;
use tr_edit::{stretch_keep_connections, stretch_orthogonal};
use tr_model::units::{mil, Point};

fn p(x: f64, y: f64) -> Point {
    Point::new(mil(x), mil(y))
}

fn on(pts: &[Point], q: Point) -> bool {
    pts.windows(2).any(|w| {
        let (a, b) = (w[0], w[1]);
        (b.x - a.x) as i128 * (q.y - a.y) as i128 == (b.y - a.y) as i128 * (q.x - a.x) as i128
            && q.x >= a.x.min(b.x)
            && q.x <= a.x.max(b.x)
            && q.y >= a.y.min(b.y)
            && q.y <= a.y.max(b.y)
    })
}

#[test]
fn moving_along_the_wire_past_a_junction_keeps_the_junction_on_the_wire() {
    let g = mil(100.0);
    let w = [p(0.0, 0.0), p(1000.0, 0.0)];
    let pinned: BTreeSet<(i64, i64)> = [(mil(100.0), mil(0.0)), (mil(1000.0), mil(0.0))]
        .into_iter()
        .collect();
    // the old behaviour (what RefEDA compiled into a split net)
    let plain = stretch_orthogonal(&w, &[0], p(500.0, 0.0), g, &pinned);
    assert!(!on(&plain, p(100.0, 0.0)), "{plain:?}");
    for ortho in [true, false] {
        let out = stretch_keep_connections(&w, &[0], p(500.0, 0.0), g, &pinned, ortho);
        assert_eq!(out[0], p(500.0, 0.0), "{out:?}");
        assert!(on(&out, p(100.0, 0.0)), "junction lost: {out:?}");
        assert_eq!(out.last(), Some(&p(1000.0, 0.0)));
    }
}

#[test]
fn perpendicular_move_routes_from_the_junction_and_untouched_wires_stay_identical() {
    let g = mil(100.0);
    let w = [p(0.0, 0.0), p(1000.0, 0.0)];
    let pinned: BTreeSet<(i64, i64)> = [(mil(100.0), mil(0.0))].into_iter().collect();
    let out = stretch_keep_connections(&w, &[0], p(0.0, 300.0), g, &pinned, true);
    assert!(on(&out, p(100.0, 0.0)), "{out:?}");
    assert_eq!(out[0], p(0.0, 300.0));
    assert!(
        out.windows(2).all(|s| s[0].x == s[1].x || s[0].y == s[1].y),
        "{out:?}"
    );
    // nothing pinned inside → same result as the plain rubber band
    let none = BTreeSet::new();
    assert_eq!(
        stretch_keep_connections(&w, &[0], p(200.0, 300.0), g, &none, true),
        stretch_orthogonal(&w, &[0], p(200.0, 300.0), g, &none)
    );
    // a pinned point that stays on the stretched wire changes nothing
    assert_eq!(
        stretch_keep_connections(&w, &[0], p(-300.0, 0.0), g, &pinned, true),
        vec![p(-300.0, 0.0), p(1000.0, 0.0)]
    );
}
