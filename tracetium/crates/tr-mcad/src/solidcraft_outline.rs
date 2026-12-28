//! The outline of a board as it is in SolidCraft after somebody cut into the board body there, read from the edges
//! of that body (`model.edges`). Only a board that keeps its thickness and is cut straight through has an outline;
//! everything else is refused with a reason, never guessed.

use crate::snapshot::Transform4x4;
use serde_json::Value;
use tr_model::shape::{ArcEdge, Contour, Vertex};
use tr_model::units::UNITS_PER_MM;
use tr_model::Point;

/// Two points this close are the same corner, mm.
const JOIN: f64 = 2e-3;
/// Outlines this close are the same, mm.
const SAME: f64 = 1e-3;
/// Nothing the application places is further away, mm.
const LIMIT: f64 = 10_000.0;

const NOT_THROUGH: &str =
    "the cut does not go straight through the board, so there is no outline to take over";

/// What the body of a board has now, in the coordinates of the board.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Found {
    pub outline: Contour,
    /// Holes and cutouts of the body.
    pub holes: usize,
}

#[derive(Clone, Copy)]
struct Edge {
    a: [f64; 3],
    mid: [f64; 3],
    b: [f64; 3],
    length: f64,
}

/// `at`: where the component of the board is in the design; the edges are given in the design.
pub(crate) fn read(edges: &Value, at: &Transform4x4, thickness: f64) -> Result<Found, String> {
    let edges: Vec<Edge> = edges["edges"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|e| edge(e, at).ok_or("SolidCraft gave an edge of the board that cannot be read"))
        .collect::<Result<_, _>>()?;
    let on = |z: f64| {
        let level = move |p: &[f64; 3]| (p[2] - z).abs() < SAME;
        move |e: &&Edge| level(&e.a) && level(&e.mid) && level(&e.b)
    };
    for p in edges.iter().flat_map(|e| [e.a, e.mid, e.b]) {
        if p[2] < -SAME || p[2] > thickness + SAME {
            return Err(
                "something was joined to the board there; only its outline can be taken over"
                    .into(),
            );
        }
    }
    let level = |p: &[f64; 3]| p[2].abs() < SAME || (p[2] - thickness).abs() < SAME;
    if edges.iter().any(|e| !level(&e.a) || !level(&e.b)) {
        return Err(NOT_THROUGH.into());
    }
    let top = loops(edges.iter().filter(on(thickness)).copied().collect())?;
    let bottom = loops(edges.iter().filter(on(0.0)).copied().collect())?;
    let (top, bottom) = (outer(top)?, outer(bottom)?);
    if !same(&top.outline, &bottom.outline) {
        return Err(NOT_THROUGH.into());
    }
    Ok(top)
}

fn edge(e: &Value, at: &Transform4x4) -> Option<Edge> {
    let point = |k: &str| -> Option<[f64; 3]> {
        let mut p = [0.0; 3];
        for (i, v) in p.iter_mut().enumerate() {
            *v = e[k].get(i)?.as_f64()? - at[i][3];
        }
        // the inverse of a rotation is its transpose
        let p = [0, 1, 2].map(|c| (0..3).map(|r| at[r][c] * p[r]).sum::<f64>());
        p.iter().all(|v| v.abs() <= LIMIT).then_some(p)
    };
    Some(Edge {
        a: point("start")?,
        mid: point("mid")?,
        b: point("end")?,
        length: e["length"].as_f64().filter(|l| l.is_finite())?,
    })
}

fn far(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn point(x: f64, y: f64) -> Point {
    let c = |v: f64| (v * UNITS_PER_MM as f64).round() as i64;
    Point::new(c(x), c(y))
}

/// Joins the edges of one face to closed loops.
fn loops(edges: Vec<Edge>) -> Result<Vec<Contour>, String> {
    let n = edges.len();
    let mut used = vec![false; n];
    let mut out = Vec::new();
    for first in 0..n {
        if std::mem::replace(&mut used[first], true) {
            continue;
        }
        let mut contour = Contour::default();
        put(&mut contour, &edges[first])?;
        let (start, mut end, mut last) = (edges[first].a, edges[first].b, first);
        while far(start, end) > JOIN {
            // the next edge of a loop is mostly the next one of the list
            let next = (1..n)
                .map(|k| (last + k) % n)
                .find(|&i| !used[i] && far(edges[i].a, end).min(far(edges[i].b, end)) <= JOIN)
                .ok_or("the edge of the board is not closed there")?;
            used[next] = true;
            let mut e = edges[next];
            if far(e.a, end) > far(e.b, end) {
                std::mem::swap(&mut e.a, &mut e.b);
            }
            put(&mut contour, &e)?;
            (end, last) = (e.b, next);
        }
        out.push(contour);
    }
    Ok(out)
}

/// Adds the edge to the contour: its start, and the centre when it is an arc.
fn put(contour: &mut Contour, e: &Edge) -> Result<(), String> {
    let (a, m, b) = (e.a, e.mid, e.b);
    let chord = far(a, b);
    let start = point(a[0], a[1]);
    if chord <= JOIN && e.length <= 2.0 * JOIN {
        return Ok(()); // no longer than the tolerance
    }
    let half_way = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0, 0.0];
    if far(m, half_way) < SAME / 2.0 && (e.length - chord).abs() < SAME {
        contour.vertices.push(Vertex::line(start));
        return Ok(());
    }
    let arc = |cx: f64, cy: f64, ccw: bool| {
        Some(ArcEdge {
            center: point(cx, cy),
            ccw,
        })
    };
    let fits = |length: f64| (length - e.length).abs() < SAME.max(e.length * 1e-5);
    const CURVE: &str =
        "the new edge has a free curve; only straight edges and arcs can be taken over";
    if chord <= JOIN {
        // a whole circle
        let r = far(a, m) / 2.0;
        if !fits(std::f64::consts::TAU * r) {
            return Err(CURVE.into());
        }
        let arc = arc((a[0] + m[0]) / 2.0, (a[1] + m[1]) / 2.0, true);
        contour.vertices.push(Vertex { p: start, arc });
        contour.vertices.push(Vertex {
            p: point(m[0], m[1]),
            arc,
        });
        return Ok(());
    }
    // the circle through the three points, seen from the first
    let (mx, my, bx, by) = (m[0] - a[0], m[1] - a[1], b[0] - a[0], b[1] - a[1]);
    let d = 2.0 * (mx * by - my * bx);
    let (m2, b2) = (mx * mx + my * my, bx * bx + by * by);
    let (cx, cy) = ((by * m2 - my * b2) / d, (mx * b2 - bx * m2) / d);
    let r = cx.hypot(cy);
    let half = (m2.sqrt() / (2.0 * r)).min(1.0).asin() * 2.0;
    if !r.is_finite() || r > LIMIT || !fits(2.0 * half * r) {
        return Err(CURVE.into());
    }
    contour.vertices.push(Vertex {
        p: start,
        arc: arc(a[0] + cx, a[1] + cy, d > 0.0),
    });
    Ok(())
}

/// The loop around all others.
fn outer(mut loops: Vec<Contour>) -> Result<Found, String> {
    loops.retain(|c| !c.is_empty());
    let size = |c: &Contour| c.signed_area().abs();
    let most = (0..loops.len()).max_by(|&a, &b| size(&loops[a]).total_cmp(&size(&loops[b])));
    let outline = loops.swap_remove(most.ok_or("the board has no edge left there")?);
    if loops.iter().any(|c| !inside(&outline, c.vertices[0].p)) {
        return Err("the board is cut into more than one piece".into());
    }
    Ok(Found {
        outline,
        holes: loops.len(),
    })
}

fn inside(c: &Contour, p: Point) -> bool {
    let pts = c.flatten(UNITS_PER_MM / 50);
    let mut odd = false;
    for (i, a) in pts.iter().enumerate() {
        let b = pts[(i + 1) % pts.len()];
        if (a.y > p.y) != (b.y > p.y) {
            let x = a.x as f64 + (p.y - a.y) as f64 * (b.x - a.x) as f64 / (b.y - a.y) as f64;
            odd ^= (p.x as f64) < x;
        }
    }
    odd
}

/// Whether two outlines are the same line, wherever their corners are on it.
pub fn same(a: &Contour, b: &Contour) -> bool {
    let near = |c: &Contour, p: Point| {
        c.nearest_edge(p)
            .is_some_and(|(_, _, d)| d <= SAME * UNITS_PER_MM as f64)
    };
    let on = |c: &Contour, other: &Contour| {
        let n = c.vertices.len();
        (0..n).all(|i| {
            let mid = c.edge_mid(i);
            near(other, c.vertices[i].p) && near(other, mid)
        })
    };
    on(a, b) && on(b, a)
}

/// `found` written like `old`: the same direction and first corner, and what did not change exactly as it was.
pub(crate) fn like(found: &Contour, old: &Contour) -> Contour {
    let mut c = found.clone();
    if (c.signed_area() < 0.0) != (old.signed_area() < 0.0) {
        c = reversed(&c);
    }
    let near = |a: Point, b: Point| (a - b).len() <= JOIN * UNITS_PER_MM as f64;
    for v in &mut c.vertices {
        if let Some(o) = old.vertices.iter().find(|o| near(o.p, v.p)) {
            v.p = o.p;
        }
        if let Some(arc) = &mut v.arc {
            let centers = old.vertices.iter().filter_map(|o| o.arc);
            if let Some(o) = centers.map(|o| o.center).find(|o| near(*o, arc.center)) {
                arc.center = o;
            }
        }
    }
    let first = old
        .vertices
        .iter()
        .find_map(|o| c.vertices.iter().position(|v| v.p == o.p));
    c.vertices.rotate_left(first.unwrap_or(0));
    c
}

fn reversed(c: &Contour) -> Contour {
    let n = c.vertices.len();
    let one = |i: usize| {
        // the edge that ended here starts here now
        let before = c.vertices[(i + n - 1) % n];
        Vertex {
            p: c.vertices[i].p,
            arc: before.arc.map(|a| ArcEdge {
                center: a.center,
                ccw: !a.ccw,
            }),
        }
    };
    Contour {
        vertices: (0..n).rev().map(one).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const TOP: f64 = 1.6;

    /// The edges of a plate as SolidCraft lists them: the face on top, the one below, the upright ones. A piece is its
    /// start, its middle when it is an arc, its end and its length. The plate is turned by 90° and moved.
    type Piece = ([f64; 2], Option<[f64; 2]>, [f64; 2], f64);

    fn plate(top: &[Piece], bottom: &[Piece]) -> Value {
        let there = |p: [f64; 2], z: f64| json!([-p[1] + 100.0, p[0] + 7.0, z + 20.0]);
        let mut edges = Vec::new();
        for (pieces, z) in [(top, TOP), (bottom, 0.0)] {
            for (a, mid, b, length) in pieces {
                let half = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
                edges.push(
                    json!({"start": there(*a, z), "mid": there(mid.unwrap_or(half), z),
                    "end": there(*b, z), "length": length}),
                );
            }
        }
        for (a, ..) in top {
            edges.push(
                json!({"start": there(*a, 0.0), "mid": there(*a, TOP / 2.0), "end": there(*a, TOP),
                "length": TOP}),
            );
        }
        json!({"body": "PCB", "edges": edges})
    }

    const AT: Transform4x4 = [
        [0.0, -1.0, 0.0, 100.0],
        [1.0, 0.0, 0.0, 7.0],
        [0.0, 0.0, 1.0, 20.0],
        [0.0, 0.0, 0.0, 1.0],
    ];

    fn line(a: [f64; 2], b: [f64; 2]) -> Piece {
        (a, None, b, (a[0] - b[0]).hypot(a[1] - b[1]))
    }

    fn corners(points: &[[f64; 2]]) -> Vec<Piece> {
        let n = points.len();
        (0..n)
            .map(|i| line(points[i], points[(i + 1) % n]))
            .collect()
    }

    fn at(x: f64, y: f64) -> Point {
        point(x, y)
    }

    const PLATE: [[f64; 2]; 4] = [[0.0, 0.0], [50.0, 0.0], [50.0, 30.0], [0.0, 30.0]];

    fn old() -> Contour {
        Contour::from_points(PLATE.map(|p| at(p[0], p[1])))
    }

    #[test]
    fn a_corner_cut_off() {
        // listed in no order and in both directions, with a hole of two half circles
        let half = std::f64::consts::PI * 1.5;
        let mut pieces = corners(&[
            [0.0, 0.0],
            [50.0, 0.0],
            [50.0, 25.0],
            [44.0, 25.0],
            [44.0, 30.0],
            [0.0, 30.0],
        ]);
        pieces.swap(1, 4);
        let (a, _, b, l) = pieces[2];
        pieces[2] = (b, None, a, l);
        pieces.push(([11.5, 10.0], Some([10.0, 11.5]), [8.5, 10.0], half));
        pieces.push(([8.5, 10.0], Some([10.0, 8.5]), [11.5, 10.0], half));
        let found = read(&plate(&pieces, &pieces), &AT, TOP).unwrap();
        assert_eq!(found.holes, 1);
        assert!(!same(&found.outline, &old()));
        let new = like(&found.outline, &old());
        let want = [
            (0.0, 0.0),
            (50.0, 0.0),
            (50.0, 25.0),
            (44.0, 25.0),
            (44.0, 30.0),
            (0.0, 30.0),
        ];
        assert_eq!(new, Contour::from_points(want.map(|(x, y)| at(x, y))));
    }

    #[test]
    fn a_plate_that_was_not_cut_is_the_same() {
        // a corner in the middle of an edge and numbers off by less than the tolerance are no change
        let pieces = corners(&[
            [0.0, 0.0],
            [20.0, 0.0002],
            [50.0, 0.0],
            [50.0, 30.0],
            [0.0, 30.0],
        ]);
        let found = read(&plate(&pieces, &pieces), &AT, TOP).unwrap();
        assert!(same(&found.outline, &old()));
    }

    #[test]
    fn a_rounded_corner_is_an_arc() {
        let r = 5.0_f64;
        let s = r * std::f64::consts::FRAC_1_SQRT_2;
        for turned in [false, true] {
            let mut pieces = corners(&[
                [0.0, 0.0],
                [50.0, 0.0],
                [50.0, 25.0],
                [45.0, 30.0],
                [0.0, 30.0],
            ]);
            let arc = (
                [50.0, 25.0],
                Some([45.0 + s, 25.0 + s]),
                [45.0, 30.0],
                r * std::f64::consts::FRAC_PI_2,
            );
            pieces[2] = if turned {
                (arc.2, arc.1, arc.0, arc.3)
            } else {
                arc
            };
            let new = like(
                &read(&plate(&pieces, &pieces), &AT, TOP).unwrap().outline,
                &old(),
            );
            let arcs: Vec<_> = new.vertices.iter().filter(|v| v.arc.is_some()).collect();
            assert_eq!(arcs.len(), 1);
            let arc = arcs[0].arc.unwrap();
            assert_eq!(
                (arcs[0].p, arc.center, arc.ccw),
                (at(50.0, 25.0), at(45.0, 25.0), true)
            );
            let missing = (1.0 - std::f64::consts::FRAC_PI_4) * r * r;
            let area = new.signed_area() / (UNITS_PER_MM as f64).powi(2);
            assert!((area - (1500.0 - missing)).abs() < 1e-6, "{area}");
            // written in the other direction it is the same line
            assert!(same(&reversed(&new), &new) && reversed(&reversed(&new)) == new);
        }
    }

    #[test]
    fn a_round_board_of_one_edge() {
        let pieces = [(
            [10.0, 0.0],
            Some([-10.0, 0.0]),
            [10.0, 0.0],
            std::f64::consts::TAU * 10.0,
        )];
        let found = read(&plate(&pieces, &pieces), &AT, TOP).unwrap();
        assert!(same(
            &found.outline,
            &Contour::circle(at(0.0, 0.0), 10 * UNITS_PER_MM)
        ));
    }

    #[test]
    fn what_has_no_outline_is_refused() {
        let whole = corners(&PLATE);
        let cut = corners(&[[0.0, 0.0], [50.0, 0.0], [50.0, 25.0], [0.0, 25.0]]);
        let why = |v: Value| read(&v, &AT, TOP).unwrap_err();
        // a step in the edge
        assert!(why(plate(&cut, &whole)).contains("straight through"));
        // a pocket: a face between top and bottom
        let mut pocket = plate(&whole, &whole);
        let list = pocket["edges"].as_array_mut().unwrap();
        list.push(json!({"start": [90, 10, 20.8], "mid": [90, 12, 20.8], "end": [90, 14, 20.8], "length": 4}));
        assert!(why(pocket).contains("straight through"));
        // a post on the board
        let mut post = plate(&whole, &whole);
        let list = post["edges"].as_array_mut().unwrap();
        list.push(
            json!({"start": [90, 10, 30], "mid": [90, 12, 30], "end": [90, 14, 30], "length": 4}),
        );
        assert!(why(post).contains("joined"));
        // cut in two
        let mut two = corners(&[[0.0, 0.0], [20.0, 0.0], [20.0, 30.0], [0.0, 30.0]]);
        two.extend(corners(&[
            [30.0, 0.0],
            [50.0, 0.0],
            [50.0, 30.0],
            [30.0, 30.0],
        ]));
        assert!(why(plate(&two, &two)).contains("more than one piece"));
        // a wave: the middle is on the chord, the edge is longer
        let mut wave = whole.clone();
        wave[0].3 = 51.0;
        assert!(why(plate(&wave, &wave)).contains("free curve"));
        // damaged answers
        assert!(read(&json!({"edges": []}), &AT, TOP).is_err());
        assert!(read(&json!({"edges": [{"start": [1, 2]}]}), &AT, TOP).is_err());
        assert!(read(&Value::Null, &AT, TOP).is_err());
        let open = &whole[..3];
        assert!(why(plate(open, open)).contains("not closed"));
    }
}
