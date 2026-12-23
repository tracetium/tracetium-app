//! Closed outlines traced from the CENTRE LINES of tracks and arcs (Tools › Convert › Create … from Selected
//! Primitives, Design › Board Shape › Define Board Shape from Selected Objects – QUEUE Q-053 spec §4.2).
//!
//! [`trace`] joins segment ends that coincide within a tolerance and returns every closed chain as a [`Contour`]
//! (arcs stay arcs). It never guesses: an end without a partner, a point where more than two segments meet and a
//! chain that crosses itself are refused with the place ([`TraceError`]). No geometry library is needed here – the
//! outer-edge fallback of the same commands is `tr_geom::outline_ops::outer_edge`.

use crate::pcb::{Arc, Track};
use crate::shape::{ArcEdge, Contour, Vertex};
use crate::units::{Coord, Point};
use std::collections::HashMap;

/// One centre line: straight from `a` to `b`, or the circular arc from `a` to `b` around `arc.center` (`arc.ccw` =
/// counter-clockwise from `a` to `b`). An arc with `a == b` is the full circle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seg {
    pub a: Point,
    pub b: Point,
    pub arc: Option<ArcEdge>,
}

impl Seg {
    pub fn line(a: Point, b: Point) -> Seg {
        Seg { a, b, arc: None }
    }
    /// The centre line of a track.
    pub fn of_track(t: &Track) -> Seg {
        Seg::line(t.start, t.end)
    }
    /// The centre line of an arc track (counter-clockwise from its start angle to its end angle; equal angles = the
    /// full circle).
    pub fn of_arc(a: &Arc) -> Seg {
        let full = (a.end_angle - a.start_angle).rem_euclid(360.0) == 0.0;
        let s = a.start_point();
        Seg {
            a: s,
            b: if full { s } else { a.end_point() },
            arc: Some(ArcEdge {
                center: a.center,
                ccw: true,
            }),
        }
    }
    fn is_circle(&self) -> bool {
        self.arc.is_some() && self.a == self.b
    }
    /// The same curve whichever way it is stored (duplicate test).
    fn same_curve(&self, o: &Seg) -> bool {
        let flip = |e: ArcEdge| ArcEdge {
            center: e.center,
            ccw: !e.ccw,
        };
        (self.a == o.a && self.b == o.b && self.arc == o.arc)
            || (self.a == o.b && self.b == o.a && self.arc == o.arc.map(flip))
    }
}

/// Why [`trace`] made no outlines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TraceError {
    /// Nothing to trace (no segment, or only zero-length ones).
    Empty,
    /// An end with no partner within the tolerance: the first such end (input order) and the distance to the nearest
    /// other open end (`None` when it is the only one).
    Gap { at: Point, gap: Option<Coord> },
    /// More than two segment ends meet here – which way the outline goes is not defined.
    Branch { at: Point },
    /// A closed chain crosses or touches itself here.
    NotSimple { at: Point },
}

impl TraceError {
    /// The place the error names (the view centres on it).
    pub fn at(&self) -> Option<Point> {
        match self {
            TraceError::Empty => None,
            TraceError::Gap { at, .. }
            | TraceError::Branch { at }
            | TraceError::NotSimple { at } => Some(*at),
        }
    }
}

impl Contour {
    /// The same outline walked the other way (arc edges keep their circles and flip direction).
    pub fn reversed(&self) -> Contour {
        let n = self.vertices.len();
        Contour {
            vertices: (0..n)
                .rev()
                .map(|i| Vertex {
                    p: self.vertices[i].p,
                    arc: self.vertices[(i + n - 1) % n].arc.map(|a| ArcEdge {
                        center: a.center,
                        ccw: !a.ccw,
                    }),
                })
                .collect(),
        }
    }
    /// The outline counter-clockwise (positive area); a clockwise one is reversed.
    pub fn ccw(&self) -> Contour {
        if self.signed_area2() < 0 {
            self.reversed()
        } else {
            self.clone()
        }
    }
    /// The outline clockwise (the orientation region records store).
    pub fn cw(&self) -> Contour {
        if self.signed_area2() > 0 {
            self.reversed()
        } else {
            self.clone()
        }
    }
}

fn dist(a: Point, b: Point) -> f64 {
    (a - b).len()
}

/// Union-find over segment ends.
struct Sets(Vec<usize>);
impl Sets {
    fn find(&mut self, mut i: usize) -> usize {
        while self.0[i] != i {
            self.0[i] = self.0[self.0[i]];
            i = self.0[i];
        }
        i
    }
    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            // the lower index stays the representative: results do not depend on hash order
            let (lo, hi) = (a.min(b), a.max(b));
            self.0[hi] = lo;
        }
    }
}

/// The closed outlines made by the centre lines `segs`: ends are joined when they lie within `tol` of each other,
/// every closed chain is one contour – counter-clockwise, normalised ([`Contour::normalised`]), arcs kept, in the
/// order of each chain's first segment. Zero-length lines and repeated segments are ignored. Every segment must be
/// part of a closed chain: see [`TraceError`] for what is refused.
pub fn trace(segs: &[Seg], tol: Coord) -> Result<Vec<Contour>, TraceError> {
    let tol = tol.max(0);
    // usable segments: no zero-length (or shorter than the tolerance) lines, no repeats
    let mut use_: Vec<Seg> = Vec::with_capacity(segs.len());
    for s in segs {
        if s.arc.is_none() && dist(s.a, s.b) <= tol as f64 {
            continue;
        }
        if use_.iter().any(|u| u.same_curve(s)) {
            continue;
        }
        use_.push(*s);
    }
    if use_.is_empty() {
        return Err(TraceError::Empty);
    }
    // ends: 2 i = start of segment i, 2 i + 1 = its end; full circles take no part in the joining
    let end = |i: usize| {
        let s = &use_[i / 2];
        if i.is_multiple_of(2) {
            s.a
        } else {
            s.b
        }
    };
    let n_ends = use_.len() * 2;
    let mut sets = Sets((0..n_ends).collect());
    let cell = tol.max(1);
    let key = |p: Point| (p.x.div_euclid(cell), p.y.div_euclid(cell));
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for i in 0..n_ends {
        if use_[i / 2].is_circle() {
            continue;
        }
        let p = end(i);
        let (kx, ky) = key(p);
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(others) = grid.get(&(kx + dx, ky + dy)) {
                    for &j in others {
                        if dist(p, end(j)) <= tol as f64 {
                            sets.join(i, j);
                        }
                    }
                }
            }
        }
        grid.entry((kx, ky)).or_default().push(i);
    }
    // ends per joint
    let mut joint: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..n_ends {
        if !use_[i / 2].is_circle() {
            joint.entry(sets.find(i)).or_default().push(i);
        }
    }
    // an arc whose two ends fall into one joint without being equal is a closed circle of its own
    let closes_itself = |i: usize, sets: &mut Sets| {
        use_[i].arc.is_some() && !use_[i].is_circle() && sets.find(2 * i) == sets.find(2 * i + 1)
    };
    let mut open: Vec<usize> = Vec::new();
    for i in 0..n_ends {
        if use_[i / 2].is_circle() {
            continue;
        }
        let ends = &joint[&sets.find(i)];
        let alone = closes_itself(i / 2, &mut sets) && ends.len() == 2;
        if ends.len() == 1 {
            open.push(i);
        } else if ends.len() > 2 && !alone {
            return Err(TraceError::Branch { at: end(i) });
        }
    }
    if let Some(&first) = open.first() {
        let at = end(first);
        let gap = open
            .iter()
            .filter(|&&j| j != first)
            .map(|&j| dist(at, end(j)))
            .fold(None, |m: Option<f64>, d| Some(m.map_or(d, |m| m.min(d))))
            .map(|d| d.round() as Coord);
        return Err(TraceError::Gap { at, gap });
    }
    // walk the chains
    let mut done = vec![false; use_.len()];
    let mut out: Vec<Contour> = Vec::new();
    for start in 0..use_.len() {
        if done[start] {
            continue;
        }
        let s0 = use_[start];
        if s0.is_circle() || closes_itself(start, &mut sets) {
            done[start] = true;
            let e = s0.arc.expect("an arc");
            let r = dist(s0.a, e.center).round() as Coord;
            if r <= 0 {
                return Err(TraceError::Empty);
            }
            out.push(Contour::circle(e.center, r));
            continue;
        }
        let mut vs: Vec<Vertex> = Vec::new();
        // (segment, walked from its start?)
        let (mut seg, mut forward) = (start, true);
        loop {
            done[seg] = true;
            let s = use_[seg];
            let (from, to_end) = if forward {
                (s.a, 2 * seg + 1)
            } else {
                (s.b, 2 * seg)
            };
            vs.push(Vertex {
                p: from,
                arc: s.arc.map(|a| ArcEdge {
                    center: a.center,
                    ccw: a.ccw == forward,
                }),
            });
            let ends = &joint[&sets.find(to_end)];
            let Some(&next) = ends.iter().find(|&&e| e != to_end) else {
                return Err(TraceError::Gap {
                    at: end(to_end),
                    gap: None,
                });
            };
            (seg, forward) = (next / 2, next.is_multiple_of(2));
            if seg == start {
                break;
            }
            if done[seg] {
                // cannot happen with two ends per joint; never loop for ever
                return Err(TraceError::Branch { at: end(next) });
            }
        }
        let c = Contour { vertices: vs }.normalised().ccw();
        let flat_tol = crate::units::UNITS_PER_UM * 10;
        if c.len() < 2 || !c.is_simple(flat_tol) {
            let at = c
                .bad_edges(flat_tol)
                .first()
                .and_then(|&i| c.vertices.get(i))
                .or(c.vertices.first())
                .map_or(s0.a, |v| v.p);
            return Err(TraceError::NotSimple { at });
        }
        out.push(c);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::{mm, UNITS_PER_UM};

    const TOL: Coord = UNITS_PER_UM;

    fn p(x: f64, y: f64) -> Point {
        Point::mm(x, y)
    }
    fn square_segs() -> Vec<Seg> {
        vec![
            Seg::line(p(0.0, 0.0), p(10.0, 0.0)),
            Seg::line(p(10.0, 0.0), p(10.0, 10.0)),
            Seg::line(p(10.0, 10.0), p(0.0, 10.0)),
            Seg::line(p(0.0, 10.0), p(0.0, 0.0)),
        ]
    }
    /// The contour starting at its lowest-left vertex (cyclic comparison).
    fn canon(c: &Contour) -> Contour {
        let k = (0..c.len())
            .min_by_key(|&i| (c.vertices[i].p.x, c.vertices[i].p.y))
            .unwrap_or(0);
        let mut v = c.vertices.clone();
        v.rotate_left(k);
        Contour { vertices: v }
    }

    #[test]
    fn square_whatever_the_order_and_direction() {
        let want = canon(&Contour::from_points([
            p(0.0, 0.0),
            p(10.0, 0.0),
            p(10.0, 10.0),
            p(0.0, 10.0),
        ]));
        let s = square_segs();
        assert_eq!(
            trace(&s, TOL)
                .unwrap()
                .iter()
                .map(canon)
                .collect::<Vec<_>>(),
            vec![want.clone()]
        );
        // shuffled, two of them stored backwards (a clockwise walk comes out counter-clockwise too)
        let back = |x: Seg| Seg::line(x.b, x.a);
        let mixed = vec![s[2], back(s[0]), s[3], back(s[1])];
        assert_eq!(
            trace(&mixed, TOL)
                .unwrap()
                .iter()
                .map(canon)
                .collect::<Vec<_>>(),
            vec![want]
        );
    }

    #[test]
    fn arc_corner_is_kept_as_an_arc() {
        // square 10 × 10 with the top-right corner rounded by r = 2: arc from (10, 8) to (8, 10) around (8, 8)
        let arc = Seg {
            a: p(10.0, 8.0),
            b: p(8.0, 10.0),
            arc: Some(ArcEdge {
                center: p(8.0, 8.0),
                ccw: true,
            }),
        };
        let segs = vec![
            Seg::line(p(0.0, 0.0), p(10.0, 0.0)),
            Seg::line(p(10.0, 0.0), p(10.0, 8.0)),
            arc,
            Seg::line(p(8.0, 10.0), p(0.0, 10.0)),
            Seg::line(p(0.0, 10.0), p(0.0, 0.0)),
        ];
        let c = &trace(&segs, TOL).unwrap()[0];
        assert_eq!(c.len(), 5);
        let v = c
            .vertices
            .iter()
            .find(|v| v.arc.is_some())
            .expect("the arc edge");
        assert_eq!(v.p, p(10.0, 8.0));
        assert_eq!(
            v.arc.unwrap(),
            ArcEdge {
                center: p(8.0, 8.0),
                ccw: true
            }
        );
        // area = 100 − (4 − π) mm²
        let want = 100.0 - (4.0 - std::f64::consts::PI);
        let got = c.signed_area() / (mm(1.0) as f64).powi(2);
        assert!((got - want).abs() < 1e-6, "{got} vs {want}");
        // the arc stored the other way round, the chain walked clockwise: same outline
        let mut rev: Vec<Seg> = segs.iter().rev().copied().collect();
        rev[2] = Seg {
            a: arc.b,
            b: arc.a,
            arc: Some(ArcEdge {
                center: p(8.0, 8.0),
                ccw: false,
            }),
        };
        assert_eq!(canon(&trace(&rev, TOL).unwrap()[0]), canon(c));
    }

    #[test]
    fn model_arcs_and_full_circles() {
        use crate::ids::ArcId;
        let arc = |sa: f64, ea: f64| Arc {
            id: ArcId(1),
            layer: crate::Layer::Copper(0),
            center: p(5.0, 5.0),
            radius: mm(2.0),
            start_angle: sa,
            end_angle: ea,
            width: mm(0.2),
            net: None,
            component: None,
            flags: Default::default(),
            union_index: 0,
        };
        // a full circle is an outline by itself
        let c = trace(&[Seg::of_arc(&arc(0.0, 360.0))], TOL).unwrap();
        assert_eq!(c, vec![Contour::circle(p(5.0, 5.0), mm(2.0))]);
        // two half circles make the same area
        let two = trace(
            &[Seg::of_arc(&arc(0.0, 180.0)), Seg::of_arc(&arc(180.0, 0.0))],
            TOL,
        )
        .unwrap();
        assert_eq!(two.len(), 1);
        assert!((two[0].signed_area() - c[0].signed_area()).abs() < 1e6);
        assert!(two[0].vertices.iter().all(|v| v.arc.is_some_and(|a| a.ccw)));
        // a half circle closed by a chord: a D of two edges
        let d = trace(
            &[
                Seg::of_arc(&arc(0.0, 180.0)),
                Seg::line(p(3.0, 5.0), p(7.0, 5.0)),
            ],
            TOL,
        )
        .unwrap();
        assert_eq!(d[0].len(), 2);
        assert!((d[0].signed_area() * 2.0 - c[0].signed_area()).abs() < 1e6);
    }

    #[test]
    fn two_loops_in_input_order() {
        let mut s = square_segs();
        let shifted: Vec<Seg> = square_segs()
            .iter()
            .map(|x| Seg::line(x.a + p(20.0, 0.0), x.b + p(20.0, 0.0)))
            .collect();
        // interleave them
        s = vec![
            shifted[0], s[0], s[1], shifted[1], shifted[2], s[2], s[3], shifted[3],
        ];
        let c = trace(&s, TOL).unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].bbox().min, p(20.0, 0.0));
        assert_eq!(c[1].bbox().min, p(0.0, 0.0));
    }

    #[test]
    fn a_t_is_refused_as_a_branch() {
        let mut s = square_segs();
        s.push(Seg::line(p(10.0, 10.0), p(15.0, 10.0)));
        s.push(Seg::line(p(15.0, 10.0), p(15.0, 0.0)));
        s.push(Seg::line(p(15.0, 0.0), p(10.0, 0.0)));
        assert!(matches!(trace(&s, TOL), Err(TraceError::Branch { .. })));
    }

    #[test]
    fn end_gaps_one_micron_joins_two_do_not() {
        let gap = |um: f64| {
            let mut s = square_segs();
            s[3] = Seg::line(p(0.0, 10.0), p(0.0, um / 1000.0));
            s
        };
        let c = trace(&gap(1.0), TOL).expect("1 µm is joined");
        assert_eq!(c[0].len(), 4);
        // every vertex is the START of its segment as walked: the joined corner is one of the two ends
        assert!(c[0]
            .vertices
            .iter()
            .any(|v| v.p == p(0.0, 0.0) || v.p == p(0.0, 0.001)));
        match trace(&gap(2.0), TOL) {
            Err(TraceError::Gap { at, gap }) => {
                assert!(at == p(0.0, 0.0) || at == p(0.0, 0.002), "{at:?}");
                assert_eq!(gap, Some(2 * UNITS_PER_UM));
            }
            other => panic!("{other:?}"),
        }
        // a 0.1 mm gap names its place and its size
        match trace(&gap(100.0), TOL) {
            Err(e @ TraceError::Gap { gap, .. }) => {
                assert_eq!(gap, Some(mm(0.1)));
                assert_eq!(e.at(), Some(p(0.0, 0.0)));
            }
            other => panic!("{other:?}"),
        }
        // one loose track: the only open ends are its own
        let mut s = square_segs();
        s.push(Seg::line(p(20.0, 0.0), p(30.0, 0.0)));
        assert_eq!(
            trace(&s, TOL),
            Err(TraceError::Gap {
                at: p(20.0, 0.0),
                gap: Some(mm(10.0))
            })
        );
    }

    #[test]
    fn zero_length_and_duplicate_segments_are_ignored() {
        let mut s = square_segs();
        s.insert(1, Seg::line(p(10.0, 0.0), p(10.0, 0.0)));
        s.push(s[0]);
        s.push(Seg::line(s[1].b, s[1].a));
        assert_eq!(trace(&s, TOL).unwrap()[0].len(), 4);
        assert_eq!(trace(&[], TOL), Err(TraceError::Empty));
        assert_eq!(
            trace(&[Seg::line(p(1.0, 1.0), p(1.0, 1.0))], TOL),
            Err(TraceError::Empty)
        );
    }

    #[test]
    fn a_chain_that_crosses_itself_is_refused() {
        // bow-tie: (0,0) → (10,10) → (10,0) → (0,10) → back
        let s = vec![
            Seg::line(p(0.0, 0.0), p(10.0, 10.0)),
            Seg::line(p(10.0, 10.0), p(10.0, 0.0)),
            Seg::line(p(10.0, 0.0), p(0.0, 10.0)),
            Seg::line(p(0.0, 10.0), p(0.0, 0.0)),
        ];
        assert!(matches!(trace(&s, TOL), Err(TraceError::NotSimple { .. })));
    }

    #[test]
    fn collinear_tracks_merge_into_one_edge() {
        let mut s = square_segs();
        s[0] = Seg::line(p(0.0, 0.0), p(4.0, 0.0));
        s.push(Seg::line(p(4.0, 0.0), p(10.0, 0.0)));
        assert_eq!(trace(&s, TOL).unwrap()[0].len(), 4);
    }

    #[test]
    fn reversed_keeps_the_shape() {
        let mut c = Contour::rect(crate::Rect::new(p(0.0, 0.0), p(10.0, 10.0)));
        assert!(c.set_edge_sweep(1, 60.0));
        let r = c.reversed();
        assert!((r.signed_area() + c.signed_area()).abs() < 1.0);
        assert_eq!(r.reversed(), c);
        assert_eq!(c.cw(), r);
        assert_eq!(r.ccw(), c);
        assert_eq!(c.ccw(), c);
    }

    /// Property: a random simple polygon cut into tracks, shuffled and partly reversed, traces back to itself.
    #[test]
    fn random_polygons_trace_back() {
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        let mut rnd = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for round in 0..300 {
            let n = 3 + (rnd() % 12) as usize;
            // star-shaped around the origin: strictly increasing angles, random radii – always simple
            let mut pts = Vec::new();
            for k in 0..n {
                let a = (k as f64 + 0.1 + 0.8 * (rnd() % 1000) as f64 / 1000.0) / n as f64
                    * std::f64::consts::TAU;
                let r = 2.0 + (rnd() % 8000) as f64 / 1000.0;
                pts.push(Point::new(
                    (r * a.cos() * 1e8).round() as Coord,
                    (r * a.sin() * 1e8).round() as Coord,
                ));
            }
            let want = Contour::from_points(pts.clone()).normalised().ccw();
            if !want.is_simple(TOL) {
                continue;
            }
            let mut segs: Vec<Seg> = (0..n)
                .map(|i| {
                    let (a, b) = (pts[i], pts[(i + 1) % n]);
                    if rnd() % 2 == 0 {
                        Seg::line(a, b)
                    } else {
                        Seg::line(b, a)
                    }
                })
                .collect();
            for i in (1..n).rev() {
                segs.swap(i, (rnd() % (i as u64 + 1)) as usize);
            }
            let got = trace(&segs, TOL).unwrap_or_else(|e| panic!("round {round}: {e:?}"));
            assert_eq!(got.len(), 1, "round {round}");
            assert_eq!(canon(&got[0]), canon(&want), "round {round}");
        }
    }
}
