//! Shapes a damaged file can hold: corners at the ends of the coordinate range, sizes beyond it, no corner at all.
//! Every public function of `shape` and `dist` answers without a panic, and the answers that have one value are right.

use tr_geom::dist::*;
use tr_geom::shape::*;

const LO: Coord = Coord::MIN;
const HI: Coord = Coord::MAX;
/// The whole coordinate range, 2^64.
const SPAN: f64 = 18_446_744_073_709_551_616.0;
const VALUES: [Coord; 9] = [LO, LO + 1, LO / 2, -MM, 0, MM, HI / 2, HI - 1, HI];

fn near(got: f64, want: f64) -> bool {
    (got - want).abs() <= want.abs() * 1e-12
}

fn rect(x0: Coord, y0: Coord, x1: Coord, y1: Coord) -> Vec<Pt> {
    vec![
        Pt::new(x0, y0),
        Pt::new(x1, y0),
        Pt::new(x1, y1),
        Pt::new(x0, y1),
    ]
}

/// The rectangle with `n` corners on each side of its lower and upper edge: over 64 edges get an edge index.
fn rect_of_many(x0: Coord, y0: Coord, x1: Coord, y1: Coord, n: i128) -> Vec<Pt> {
    let at = |k: i128| (x0 as i128 + (x1 as i128 - x0 as i128) * k / n) as Coord;
    let lower = (0..=n).map(|k| Pt::new(at(k), y0));
    let upper = (0..=n).rev().map(|k| Pt::new(at(k), y1));
    lower.chain(upper).collect()
}

fn area(outer: Vec<Pt>) -> Shape {
    Shape::Polygon(Poly {
        outer,
        holes: Vec::new(),
    })
}

fn shapes() -> Vec<Shape> {
    let hole_only = Poly {
        outer: Vec::new(),
        holes: vec![Vec::new(), rect(-MM, -MM, MM, MM)],
    };
    let mut v = vec![
        area(Vec::new()),
        area(vec![Pt::ORIGIN]),
        Shape::Polygon(hole_only),
        area(rect(LO, LO, HI, HI)),
        area(rect(HI - MM, HI - MM, HI, HI)),
        area(rect_of_many(LO, LO, HI, HI, 100)),
        area(rect_of_many(LO, LO, LO + MM, LO + MM, 100)),
        area(rect_of_many(HI - MM, LO, HI, HI, 100)),
        area(rect_of_many(-MM, -MM, MM, MM, 100)),
        Shape::Capsule {
            a: Pt::new(LO, HI),
            b: Pt::new(HI, LO),
            hw: HI,
        },
    ];
    for x in [LO, LO / 2, 0, HI] {
        for size in [LO, MM, HI] {
            let c = Pt::new(x, HI - x.saturating_abs());
            v.push(Shape::Circle { c, r: size });
            v.push(Shape::Capsule {
                a: c,
                b: Pt::ORIGIN,
                hw: size,
            });
            for sweep_deg in [-90.0, 1e300] {
                v.push(Shape::Arc {
                    c,
                    // a radius of the range takes 65,536 witness edges: `a_huge_arc_answers` has it
                    radius: size.min(MM),
                    start_deg: 30.0,
                    sweep_deg,
                    hw: size,
                });
            }
            for corner in [
                Corner::Sharp,
                Corner::Round(HI),
                Corner::Round(MM),
                Corner::Chamfer(HI),
            ] {
                v.push(Shape::Rect {
                    c,
                    hx: size,
                    hy: MM,
                    rot_deg: 30.0,
                    corner,
                });
            }
            v.push(Shape::Octagon {
                c,
                hx: MM,
                hy: size,
                rot_deg: 45.0,
            });
        }
    }
    v
}

#[test]
fn no_shape_makes_a_distance_panic() {
    let cores: Vec<Core> = shapes()
        .iter()
        .map(|s| {
            s.bbox();
            core_of(s, DEFAULT_CHORD_TOL)
        })
        .collect();
    for a in &cores {
        for b in &cores {
            assert!(core_distance(a, b) >= 0.0, "{a:?} {b:?}");
            for limit in [MM as f64, f64::INFINITY] {
                core_dist_below(a, b, limit);
            }
            core_witness(a, b);
            core_closest_points(a, b);
            annular_ring(a, b);
        }
        for x in VALUES {
            for y in VALUES {
                let p = Pt::new(x, y);
                a.area_contains(p);
                a.point_dist2_ub(p);
                depth_in(a, p);
            }
        }
        a.bbox();
    }
}

#[test]
fn a_huge_arc_answers() {
    for x in [LO, 0, HI] {
        for sweep_deg in [1e-9, 90.0, 1e300] {
            let arc = Shape::Arc {
                c: Pt::new(x, 0),
                radius: HI,
                start_deg: 30.0,
                sweep_deg,
                hw: MM,
            };
            arc.bbox();
            let a = core_of(&arc, DEFAULT_CHORD_TOL);
            for other in shapes().iter().take(10) {
                let b = core_of(other, DEFAULT_CHORD_TOL);
                assert!(core_distance(&a, &b) >= 0.0);
                core_witness(&a, &b);
                core_closest_points(&b, &a);
                contains(other, &arc);
            }
        }
    }
}

#[test]
fn containment_of_far_and_empty_shapes_answers() {
    let all = shapes();
    for a in all.iter().step_by(7).chain(&all[..10]) {
        for b in all.iter().step_by(11).chain(&all[..10]) {
            contains(a, b);
        }
    }
}

/// The two confirmed cases: an area without a corner against an area with an edge index, and shapes at the end of
/// the range.
#[test]
fn an_empty_area_is_nowhere_near_a_large_one() {
    let empty = area(Vec::new());
    for large in [
        area(rect_of_many(-MM, -MM, MM, MM, 100)),
        area(rect_of_many(LO, LO, HI, HI, 100)),
        area(rect(-MM, -MM, MM, MM)),
        Shape::Circle {
            c: Pt::ORIGIN,
            r: MM,
        },
    ] {
        assert_eq!(distance(&empty, &large), f64::INFINITY);
        assert_eq!(distance(&large, &empty), f64::INFINITY);
        assert!(!intersects(&empty, &large));
        let (e, l) = (core_of(&empty, UM), core_of(&large, UM));
        assert_eq!(core_dist_below(&e, &l, f64::INFINITY), None);
    }
    let b = BBox::of_points(&[]);
    assert_eq!((b.min, b.max, empty.bbox()), (Pt::ORIGIN, Pt::ORIGIN, b));
}

#[test]
fn distances_across_the_whole_range_are_right() {
    let dot = |x, y| Shape::Circle {
        c: Pt::new(x, y),
        r: 0,
    };
    assert!(near(distance(&dot(LO, 0), &dot(HI, 0)), SPAN));
    assert!(near(
        distance(&dot(LO, LO), &dot(HI, HI)),
        SPAN * 2f64.sqrt()
    ));
    for n in [3, 100] {
        let left = area(rect_of_many(LO, LO, LO + MM, HI, n));
        let right = area(rect_of_many(HI - MM, LO, HI, HI, n));
        assert!(near(distance(&left, &right), SPAN - 2.0 * MM as f64), "{n}");
        assert!(near(distance(&dot(HI, HI), &left), SPAN - MM as f64), "{n}");
        assert_eq!(distance(&dot(LO, 0), &left), 0.0);
        // everything lies in the area that fills the range
        let all = area(rect_of_many(LO, LO, HI, HI, n));
        for x in VALUES {
            for y in VALUES {
                assert!(contains_point(&all, Pt::new(x, y)), "{n}: {x} {y}");
            }
        }
        assert_eq!(distance(&all, &left), 0.0);
        assert!(!contains_point(&left, Pt::new(HI / 2, 0)));
        let depth = depth_in(&core_of(&all, UM), Pt::ORIGIN);
        assert!(near(depth, SPAN / 2.0), "{n}: {depth}");
    }
    // the diagonals of the range cross, two parallel sides do not
    let (a, b, c, d) = (
        Pt::new(LO, LO),
        Pt::new(HI, HI),
        Pt::new(LO, HI),
        Pt::new(HI, LO),
    );
    assert!(segs_intersect(a, b, c, d));
    assert!(!segs_intersect(a, d, c, b));
    assert!(!segs_intersect(a, Pt::new(-2, -1), c, Pt::new(-1, 0)));
}

#[test]
fn a_box_ends_at_the_end_of_the_range() {
    let c = Shape::Circle {
        c: Pt::new(HI, LO),
        r: MM,
    };
    let b = c.bbox();
    assert_eq!(
        (b.min.x, b.max.x, b.min.y, b.max.y),
        (HI - MM, HI, LO, LO + MM)
    );
    assert_eq!(core_of(&c, UM).bbox(), b);
    assert_eq!(b.inflate(HI).min.x, -MM);
    assert_eq!(b.inflate(HI).max.x, HI);
}

/// Chunks (pour tiles) that keep rings but no corner count as empty: the area stays as it was.
#[test]
fn a_chunked_area_never_loses_its_last_corner() {
    let mut a = Core::area_chunked(vec![vec![rect(0, 0, MM, MM)], vec![Vec::new()]]).unwrap();
    assert!(!a.splice_chunks(vec![(0, vec![Vec::new()])]));
    assert!(a.area_contains(Pt::new(UM, UM)));
    assert!(a.splice_chunks(vec![(0, Vec::new()), (1, vec![rect(HI - MM, LO, HI, HI)])]));
    assert!(!a.area_contains(Pt::new(UM, UM)));
    assert!(a.area_contains(Pt::new(HI - UM, 0)));
    let far = core_of(
        &Shape::Circle {
            c: Pt::new(LO, 0),
            r: 0,
        },
        UM,
    );
    assert!(near(core_dist(&a, &far), SPAN - MM as f64));
}
