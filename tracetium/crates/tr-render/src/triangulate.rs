//! Areas with many holes cut into triangles. Ear clipping joins every hole to the border one after the other and looks
//! at all corners each time: 10 000 holes take seconds. Here the corners are joined to triangles first (constrained
//! Delaunay) and those outside the area are left out afterwards.
//!
//! Only the corners of the area are used, and the result is checked: its triangles have exactly the size of the border
//! less its holes. Borders that cross each other and holes that overlap or lie outside get `None`, and the caller cuts
//! them the slow way.

use spade::{ConstrainedDelaunayTriangulation, Point2, Triangulation};

/// From about this many holes on it is the faster way.
const MANY_HOLES: usize = 256;

/// The triangles of the area with the border and holes `corners`; `holes` = where each hole starts. The corner numbers
/// count from 0. `None`: few holes, or an area this way cannot cut.
pub(crate) fn many_holes(corners: &[[f64; 2]], holes: &[u32]) -> Option<Vec<u32>> {
    (holes.len() >= MANY_HOLES)
        .then(|| cut(corners, holes))
        .flatten()
}

fn cut(corners: &[[f64; 2]], holes: &[u32]) -> Option<Vec<u32>> {
    let exact = |v: f64| v.fract() == 0.0 && v.abs() < 1e15;
    if !corners.iter().flatten().all(|v| exact(*v)) {
        return None;
    }
    // one by one in their order, not spade's bulk load: that takes some of them in an order that differs from one run
    // of the program to the next, and the triangles with it
    let mut mesh = ConstrainedDelaunayTriangulation::<Point2<f64>>::new();
    let mut vertex = Vec::with_capacity(corners.len());
    // the corner a vertex stands for: the first one where holes touch in a corner
    let mut corner = Vec::with_capacity(corners.len());
    for (i, [x, y]) in corners.iter().enumerate() {
        let v = mesh.insert(Point2::new(*x, *y)).ok()?;
        if v.index() == corner.len() {
            corner.push(i as u32);
        }
        vertex.push(v);
    }
    // the sides; where two of them lie on each other, both sides of the line are inside or both outside
    let mut border = vec![false; mesh.num_undirected_edges()];
    let mut size = 0;
    for (k, ring) in rings(corners.len(), holes).enumerate() {
        let ring = ring?;
        size += if k == 0 { 1 } else { -1 }
            * doubled_area(corners, ring.clone().map(|i| i as u32)).abs();
        let ends = ring.clone().skip(1).chain([ring.start]);
        for (a, b) in ring.zip(ends) {
            if vertex[a] == vertex[b] {
                continue;
            }
            let sides = mesh.try_add_constraint(vertex[a], vertex[b]);
            if sides.is_empty() {
                return None;
            }
            for s in sides {
                let e = &mut border[s.as_undirected().index()];
                *e = !*e;
            }
        }
    }
    let out = inside(&mesh, &border, &corner);
    let made: i128 = (out.chunks_exact(3))
        .map(|t| doubled_area(corners, t.iter().copied()).abs())
        .sum();
    (made == size).then_some(out)
}

/// The corners of the border and of every hole; `None` for one that `holes` does not describe properly.
fn rings(
    corners: usize,
    holes: &[u32],
) -> impl Iterator<Item = Option<std::ops::Range<usize>>> + '_ {
    let starts = [0].into_iter().chain(holes.iter().map(|h| *h as usize));
    let ends = holes.iter().map(|h| *h as usize).chain([corners]);
    starts
        .zip(ends)
        .map(move |(a, b)| (a < b && b <= corners).then_some(a..b))
}

/// Twice the area of a ring, positive when it runs counter-clockwise.
fn doubled_area(corners: &[[f64; 2]], ring: impl Iterator<Item = u32>) -> i128 {
    let at = |i: u32| corners[i as usize].map(|v| v as i128);
    let mut ring = ring.map(at);
    let Some(o) = ring.next() else {
        return 0;
    };
    let mut before = [0, 0];
    let mut sum = 0;
    for p in ring {
        let p = [p[0] - o[0], p[1] - o[1]];
        sum += before[0] * p[1] - before[1] * p[0];
        before = p;
    }
    sum
}

/// The triangles that a way from the outside reaches over an odd number of `border` lines.
fn inside(
    mesh: &ConstrainedDelaunayTriangulation<Point2<f64>>,
    border: &[bool],
    corner: &[u32],
) -> Vec<u32> {
    let mut state = vec![None; mesh.num_all_faces()];
    let outer = mesh.outer_face().fix();
    state[outer.index()] = Some(false);
    let mut next: Vec<_> = mesh.convex_hull().map(|e| e.fix()).collect();
    while let Some(e) = next.pop() {
        let e = mesh.directed_edge(e);
        let to = e.rev().face();
        if state[to.fix().index()].is_some() {
            continue;
        }
        let from = state[e.face().fix().index()] == Some(true);
        state[to.fix().index()] = Some(from != border[e.fix().as_undirected().index()]);
        if let Some(t) = to.as_inner() {
            next.extend(t.adjacent_edges().iter().map(|e| e.fix()));
        }
    }
    (mesh.inner_faces())
        .filter(|f| state[f.fix().index()] == Some(true))
        .flat_map(|f| f.vertices().map(|v| corner[v.fix().index()]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    type Ring = Vec<[f64; 2]>;

    fn rect(x0: i32, y0: i32, x1: i32, y1: i32) -> Ring {
        let p = |x, y| [f64::from(x), f64::from(y)];
        vec![p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)]
    }

    /// A circle of 24 rounded corners, as a flattened arc.
    fn circle(x: f64, y: f64, r: f64) -> Ring {
        let turn = |k: i32| std::f64::consts::TAU * f64::from(k) / 24.0;
        (0..24)
            .map(|k| [x + r * turn(k).cos(), y + r * turn(k).sin()].map(f64::round))
            .collect()
    }

    fn joined(rings: &[Ring]) -> (Ring, Vec<u32>) {
        let mut corners = rings[0].clone();
        let mut holes = Vec::new();
        for r in &rings[1..] {
            holes.push(corners.len() as u32);
            corners.extend(r);
        }
        (corners, holes)
    }

    /// In how many of the triangles `p` lies.
    fn covers(corners: &[[f64; 2]], triangles: &[u32], p: [f64; 2]) -> usize {
        let side = |a: [f64; 2], b: [f64; 2]| {
            (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]) > 0.0
        };
        (triangles.chunks_exact(3))
            .filter(|t| {
                let [a, b, c] = [0, 1, 2].map(|k| corners[t[k] as usize]);
                side(a, b) == side(b, c) && side(b, c) == side(c, a)
            })
            .count()
    }

    /// Is `p` inside the border and in no hole (a line to the right crosses the rings an odd number of times)?
    fn is_copper(rings: &[Ring], p: [f64; 2]) -> bool {
        let sides = rings.iter().flat_map(|r| {
            let ends = r.iter().skip(1).chain(r.first());
            r.iter().zip(ends)
        });
        let crossed = sides.filter(|(a, b)| {
            (a[1] > p[1]) != (b[1] > p[1])
                && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
        });
        crossed.count() % 2 == 1
    }

    /// The area is covered once and nothing else is, as by ear clipping.
    fn check(name: &str, rings: &[Ring]) {
        let (corners, holes) = joined(rings);
        let new = cut(&corners, &holes).unwrap_or_else(|| panic!("{name}: not cut"));
        assert_eq!(cut(&corners, &holes).as_ref(), Some(&new), "{name}: again");
        let mut old: Vec<u32> = Vec::new();
        earcut::Earcut::new().earcut(corners.iter().copied(), &holes, &mut old);
        // between the whole numbers of the corners, so that no point lies on a level side
        for i in 0..60 {
            for k in 0..60 {
                let p = [-49.63 + 18.37 * f64::from(i), -49.71 + 18.41 * f64::from(k)];
                let copper = is_copper(rings, p);
                assert_eq!(
                    covers(&corners, &new, p),
                    usize::from(copper),
                    "{name} {p:?}"
                );
                assert_eq!(covers(&corners, &old, p) > 0, copper, "{name}, ears {p:?}");
            }
        }
    }

    #[test]
    fn the_area_is_covered_once_and_nothing_else_is() {
        let border = || rect(0, 0, 1000, 1000);
        check("no hole", &[border()]);
        let grid = (0..36).map(|i| (f64::from(i % 6 * 160 + 100), f64::from(i / 6 * 160 + 100)));
        let round: Vec<Ring> = grid.map(|(x, y)| circle(x, y, 61.0)).collect();
        check("round holes", &[vec![border()], round].concat());
        let round_border = circle(500.0, 500.0, 500.0);
        check("round border", &[round_border, circle(480.0, 520.0, 200.0)]);
        let mut back = rect(200, 200, 400, 400);
        back.reverse();
        check("a hole the other way round", &[border(), back]);
    }

    #[test]
    fn holes_that_touch_are_cut_too() {
        let border = || rect(0, 0, 1000, 1000);
        let a = || rect(200, 200, 400, 400);
        check(
            "a common corner",
            &[border(), a(), rect(400, 400, 600, 600)],
        );
        check("a common side", &[border(), a(), rect(400, 200, 600, 400)]);
        check(
            "a part of a side",
            &[border(), a(), rect(400, 300, 600, 700)],
        );
        let tip = vec![[400.0, 300.0], [600.0, 250.0], [600.0, 350.0]];
        check("a corner on a side", &[border(), a(), tip]);
        let round = [circle(300.0, 300.0, 100.0), circle(500.0, 300.0, 100.0)];
        check("two arcs", &[vec![border()], round.to_vec()].concat());
        let tip = vec![[0.0, 500.0], [300.0, 400.0], [300.0, 600.0]];
        check("a corner on the border", &[border(), tip]);
        // four holes around a piece of copper that hangs on nothing else
        let around = [
            rect(300, 300, 600, 400),
            rect(600, 300, 700, 600),
            rect(400, 600, 700, 700),
            rect(300, 400, 400, 700),
        ];
        check("an island", &[vec![border()], around.to_vec()].concat());
    }

    #[test]
    fn an_area_that_is_none_is_left_to_the_other_way() {
        let border = || rect(0, 0, 1000, 1000);
        let a = || rect(200, 200, 400, 400);
        let none = |rings: &[Ring]| {
            let (corners, holes) = joined(rings);
            assert_eq!(cut(&corners, &holes), None);
        };
        none(&[border(), a(), rect(300, 300, 600, 600)]);
        none(&[border(), a(), rect(250, 250, 300, 300)]);
        none(&[border(), a(), a()]);
        none(&[border(), rect(900, 200, 1100, 400)]);
        none(&[border(), rect(1100, 200, 1200, 400)]);
        // a border that crosses itself
        let bow = vec![[0.0, 0.0], [100.0, 100.0], [100.0, 0.0], [0.0, 100.0]];
        none(&[bow]);
        let (corners, _) = joined(&[border(), a()]);
        assert_eq!(cut(&corners, &[9]), None);
        assert_eq!(cut(&corners, &[6, 5]), None);
        assert_eq!(cut(&[[0.0, f64::NAN]; 3], &[]), None);
        assert_eq!(cut(&[[0.0, 0.5]; 3], &[]), None);
    }

    #[test]
    fn few_holes_are_left_to_the_other_way() {
        let at = |i: usize| ((i % 20 * 40 + 10) as i32, (i / 20 * 40 + 10) as i32);
        for (n, cut) in [(MANY_HOLES - 1, false), (MANY_HOLES, true)] {
            let holes = (0..n).map(at).map(|(x, y)| rect(x, y, x + 20, y + 20));
            let rings: Vec<Ring> = [rect(0, 0, 1000, 1000)].into_iter().chain(holes).collect();
            let (corners, starts) = joined(&rings);
            assert_eq!(many_holes(&corners, &starts).is_some(), cut);
        }
    }
}
