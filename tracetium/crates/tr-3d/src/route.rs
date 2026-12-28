//! The ways of cables around placed solids and around each other ([`lay`]).
//!
//! * A cable leaves each of its connectors straight, then goes the straight way when that is free. Otherwise the
//!   shortest way over a grid is looked for (A*); what the grid adds to it is taken out again, then its corners are
//!   rounded.
//! * Free means [`GAP`] to everything: to every solid and to every other cable. Only the straight pieces at its ends
//!   may touch the connectors it is plugged into, and cables of one connector may touch each other right at it.
//! * A cable with points the user gave goes through each of them, and between two of them around what is there.
//! * Cables with such points are laid first, then the thick ones before the thin ones; each goes around those laid
//!   before it. The same input always gives the same ways.
//! * Where there is no way (or a point is inside something) the cable goes straight on and is not `free`.
//!
//! Licence: MIT OR Apache-2.0.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};

use crate::collide::{clearance, tubes_overlap, Box3, Placed, Tube};
use crate::geom::V3;

/// Free distance kept around a cable, mm.
pub const GAP: f64 = 0.5;
/// How far around everything else a cable may go, mm.
const MARGIN: f64 = 30.0;
/// The search gives up after this many places.
const MAX_PLACES: usize = 60_000;
/// The longest straight piece at a connector, mm.
pub const LEAD: f64 = 5.0;
/// Pieces a rounded corner has.
const ROUND: usize = 6;

/// One end of a cable.
#[derive(Clone, Debug, PartialEq)]
pub struct End {
    /// Where the cable may leave the connector, and the unit vector out of it there; the first free one is taken.
    pub exits: Vec<(V3, V3)>,
    /// Tells connectors apart: cables with the same key are plugged into the same one.
    pub key: u64,
    /// The obstacles that are this connector.
    pub own: Vec<usize>,
}

/// A cable to lay.
#[derive(Clone, Debug, PartialEq)]
pub struct Cable {
    pub ends: [End; 2],
    pub radius: f64,
    /// The points the user gave, from the first end to the second.
    pub via: Vec<V3>,
}

/// The way of a cable.
#[derive(Clone, Debug, PartialEq)]
pub struct Laid {
    /// The middle line.
    pub points: Vec<V3>,
    /// It runs into nothing.
    pub free: bool,
}

/// A cable that is in place: its line, and the boxes around its connectors.
struct Lying {
    tube: Tube,
    near: [(u64, Box3); 2],
}

struct Space<'a> {
    obstacles: &'a [Placed<'a>],
    boxes: Vec<Option<Box3>>,
    lying: Vec<Lying>,
}

fn around(p: V3, by: f64) -> Box3 {
    Box3 { min: p, max: p }.grown(by)
}

fn hull(a: Box3, b: Box3) -> Box3 {
    Box3 {
        min: V3 {
            x: a.min.x.min(b.min.x),
            y: a.min.y.min(b.min.y),
            z: a.min.z.min(b.min.z),
        },
        max: V3 {
            x: a.max.x.max(b.max.x),
            y: a.max.y.max(b.max.y),
            z: a.max.z.max(b.max.z),
        },
    }
}

fn around_both(a: V3, b: V3) -> Box3 {
    hull(around(a, 0.0), around(b, 0.0))
}

fn near(end: &End, radius: f64) -> (u64, Box3) {
    let reach = 3.0 * radius + LEAD;
    let places = end.exits.iter().map(|e| around(e.0, reach));
    let all = places.reduce(hull);
    (end.key, all.unwrap_or(around(V3::X, 0.0)))
}

impl Space<'_> {
    /// Nothing within [`GAP`] of the piece `a`–`b` of `cable`; the obstacles `but` do not count.
    fn clear(&self, cable: &Cable, a: V3, b: V3, but: &[usize]) -> bool {
        let reach = around_both(a, b).grown(cable.radius + GAP);
        for (i, (o, bounds)) in self.obstacles.iter().zip(&self.boxes).enumerate() {
            if bounds.is_some_and(|x| x.meets(&reach))
                && !but.contains(&i)
                && clearance(a, b, cable.radius, std::slice::from_ref(o), GAP).is_some()
            {
                return false;
            }
        }
        if self.lying.is_empty() {
            return true;
        }
        let wide = Tube {
            points: vec![a, b],
            radius: cable.radius + GAP,
        };
        self.lying.iter().all(|l| {
            let far = !l
                .tube
                .points
                .windows(2)
                .any(|w| around_both(w[0], w[1]).grown(l.tube.radius).meets(&reach));
            far || {
                let shared: Vec<Box3> = cable
                    .ends
                    .iter()
                    .flat_map(|e| {
                        let mine = near(e, cable.radius.max(l.tube.radius));
                        l.near
                            .iter()
                            .filter(move |n| n.0 == mine.0)
                            .map(move |_| mine.1)
                    })
                    .collect();
                tubes_overlap(&wide, &l.tube, &shared).is_none()
            }
        })
    }

    fn all_clear(&self, cable: &Cable, points: &[V3]) -> bool {
        points
            .windows(2)
            .all(|w| self.clear(cable, w[0], w[1], &[]))
    }

    /// The straight piece of the cable at `end`: as far out as there is room.
    fn lead(&self, cable: &Cable, end: &End) -> Option<(V3, V3)> {
        let r = cable.radius;
        let long = [LEAD.max(3.0 * r), LEAD.max(1.5 * r), r + 2.0 * GAP];
        end.exits
            .iter()
            .flat_map(|(at, out)| long.map(|by| (*at, *at + *out * by)))
            .find(|(at, p)| self.clear(cable, *at, *p, &end.own) && self.clear(cable, *p, *p, &[]))
    }

    /// The shortest way over a grid from `from` to `to`, by steps to the 26 places around. A step is looked at when
    /// its turn comes, which is much less work than looking at every place.
    fn search(&self, cable: &Cable, from: V3, to: V3, space: Box3) -> Option<Vec<V3>> {
        let size = space.max - space.min;
        let longest = size.x.max(size.y).max(size.z);
        let step = cable.radius.clamp(1.5, 4.0).max(longest / 400.0);
        type Cell = [i32; 3];
        let at = |c: Cell| {
            from + V3 {
                x: f64::from(c[0]),
                y: f64::from(c[1]),
                z: f64::from(c[2]),
            } * step
        };
        // a little more than the free distance: far from the goal the search does not look at every equal way
        let ahead = |p: V3| (to - p).len() * 1.2;
        let mut moves: Vec<Cell> = Vec::new();
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    if [x, y, z] != [0, 0, 0] {
                        moves.push([x, y, z]);
                    }
                }
            }
        }
        let micro = |v: f64| (v * 1e3).round() as u64;
        /// Cost with what is ahead, order of finding, cell, the one before, cost so far.
        type Step = (u64, u64, Cell, Cell, u64);
        let mut open: BinaryHeap<Reverse<Step>> = BinaryHeap::new();
        let mut before: HashMap<Cell, Cell> = HashMap::new();
        let mut cheapest: HashMap<(Cell, Cell), u64> = HashMap::new();
        let mut seen: HashSet<Cell> = HashSet::new();
        let start = [0; 3];
        open.push(Reverse((0, 0, start, start, 0)));
        let mut n = 0;
        while let Some(Reverse((_, _, cell, prev, cost))) = open.pop() {
            if seen.contains(&cell) {
                continue;
            }
            let p = at(cell);
            if cell != prev && !self.clear(cable, at(prev), p, &[]) {
                continue;
            }
            seen.insert(cell);
            before.insert(cell, prev);
            if (to - p).len() <= 2.0 * step && self.clear(cable, p, to, &[]) {
                let mut way = vec![to, p];
                let mut c = cell;
                while c != start {
                    c = before[&c];
                    way.push(at(c));
                }
                way.reverse();
                return Some(way);
            }
            if seen.len() >= MAX_PLACES {
                return None;
            }
            for m in &moves {
                let next = [cell[0] + m[0], cell[1] + m[1], cell[2] + m[2]];
                let q = at(next);
                if seen.contains(&next) || !space.holds(q) {
                    continue;
                }
                let so_far = cost + micro((q - p).len());
                let old = cheapest.entry((next, cell)).or_insert(u64::MAX);
                if so_far < *old {
                    *old = so_far;
                    n += 1;
                    open.push(Reverse((so_far + micro(ahead(q)), n, next, cell, so_far)));
                }
            }
        }
        None
    }

    /// Leaves out every point the way does not need.
    fn pulled(&self, cable: &Cable, points: &[V3]) -> Vec<V3> {
        let mut out = vec![points[0]];
        let mut i = 0;
        while i + 1 < points.len() {
            let next = (i + 2..points.len())
                .rev()
                .find(|k| self.clear(cable, points[i], points[*k], &[]))
                .unwrap_or(i + 1);
            out.push(points[next]);
            i = next;
        }
        out
    }

    /// `points` with round corners, as round as there is room.
    fn rounded(&self, cable: &Cable, points: &[V3], check: bool) -> Vec<V3> {
        let n = points.len();
        if n < 3 {
            return points.to_vec();
        }
        let mut out = vec![points[0]];
        for i in 1..n - 1 {
            let (a, p, b) = (points[i - 1], points[i], points[i + 1]);
            let (back, on) = (a - p, b - p);
            let room = 0.45 * back.len().min(on.len());
            let straight = room < 1e-6 || back.norm().dot(on.norm()) < -0.9999;
            if straight {
                out.push(p);
                continue;
            }
            // tangent length of a bend with a radius of four times the cable's, shorter in a sharp corner
            let half = (back.norm().dot(on.norm())).clamp(-1.0, 1.0).acos() / 2.0;
            let want = (4.0 * cable.radius / half.tan().max(1.0)).min(room);
            let corner = |t: f64| -> Vec<V3> {
                let (s, e) = (p + back.norm() * t, p + on.norm() * t);
                (0..=ROUND)
                    .map(|k| {
                        let u = k as f64 / ROUND as f64;
                        s * ((1.0 - u) * (1.0 - u)) + p * (2.0 * u * (1.0 - u)) + e * (u * u)
                    })
                    .collect()
            };
            // the straight pieces at the connectors are checked on their own
            let bend = [1.0, 0.5, 0.25]
                .into_iter()
                .map(|k| corner(want * k))
                .find(|c| !check || self.all_clear(cable, c));
            match bend {
                Some(c) => out.extend(c),
                None => out.push(p),
            }
        }
        out.push(points[n - 1]);
        out
    }

    /// From `from` to `to`: straight, else around what is in between.
    fn leg(&self, cable: &Cable, from: V3, to: V3) -> Option<Vec<V3>> {
        if self.clear(cable, from, to, &[]) {
            return Some(vec![from, to]);
        }
        if !self.clear(cable, from, from, &[]) || !self.clear(cable, to, to, &[]) {
            return None;
        }
        // near the ends first, with small steps; a long way around everything is the exception
        let ends = around_both(from, to);
        let way = self
            .search(
                cable,
                from,
                to,
                ends.grown(MARGIN + (to - from).len() / 2.0),
            )
            .or_else(|| {
                let all = self.boxes.iter().flatten().fold(ends, |a, b| hull(a, *b));
                self.search(cable, from, to, all.grown(MARGIN + 4.0 * cable.radius))
            })?;
        // the second time from the other end: what the first one left at the far end goes too
        let mut way = self.pulled(cable, &way);
        way.reverse();
        let mut way = self.pulled(cable, &way);
        way.reverse();
        Some(way)
    }

    fn way(&self, cable: &Cable) -> Laid {
        let leads = [0, 1].map(|k| self.lead(cable, &cable.ends[k]));
        let far = LEAD.max(3.0 * cable.radius);
        let mut free = leads.iter().all(Option::is_some);
        // a blocked end leaves as if it were free
        let [a, b] = [0, 1].map(|k| {
            let e = &cable.ends[k];
            leads[k].unwrap_or_else(|| (e.exits[0].0, e.exits[0].0 + e.exits[0].1 * far))
        });
        let mut inner = vec![a.1];
        for to in cable.via.iter().copied().chain([b.1]) {
            let from = inner[inner.len() - 1];
            match self.leg(cable, from, to) {
                Some(leg) => inner.extend(&leg[1..]),
                None => {
                    free = false;
                    inner.push(to);
                }
            }
        }
        let line: Vec<V3> = [a.0].into_iter().chain(inner).chain([b.0]).collect();
        Laid {
            points: self.rounded(cable, &line, free),
            free,
        }
    }
}

/// The ways of all `cables` (module text), in their order.
pub fn lay(cables: &[Cable], obstacles: &[Placed]) -> Vec<Laid> {
    let mut space = Space {
        obstacles,
        boxes: obstacles
            .iter()
            .map(|o| o.solid.bounds().map(|b| b.placed(o.at)))
            .collect(),
        lying: Vec::new(),
    };
    let mut order: Vec<usize> = (0..cables.len()).collect();
    order.sort_by(|a, b| {
        let (x, y) = (&cables[*a], &cables[*b]);
        x.via
            .is_empty()
            .cmp(&y.via.is_empty())
            .then(y.radius.total_cmp(&x.radius))
            .then(a.cmp(b))
    });
    let mut out: Vec<Option<Laid>> = vec![None; cables.len()];
    for i in order {
        let cable = &cables[i];
        let laid = space.way(cable);
        space.lying.push(Lying {
            tube: Tube {
                points: laid.points.clone(),
                radius: cable.radius,
            },
            near: [0, 1].map(|k| near(&cable.ends[k], cable.radius)),
        });
        out[i] = Some(laid);
    }
    out.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collide::{tube_overlap, Solid};
    use crate::geom::{v3, Transform};

    const HERE: Transform = Transform::IDENTITY;

    fn block(min: [f64; 3], max: [f64; 3]) -> Solid {
        let c = |i: usize| {
            let k = |b: usize| if i >> b & 1 == 0 { min[b] } else { max[b] };
            v3(k(0), k(1), k(2))
        };
        let faces = [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ];
        Solid::new(
            faces
                .iter()
                .flat_map(|f| [[f[0], f[1], f[2]], [f[0], f[2], f[3]]])
                .map(|t| t.map(c)),
        )
    }

    fn end(at: [f64; 3], key: u64) -> End {
        End {
            exits: vec![(v3(at[0], at[1], at[2]), V3::Z)],
            key,
            own: Vec::new(),
        }
    }

    fn cable(a: [f64; 3], b: [f64; 3], radius: f64, key: u64) -> Cable {
        Cable {
            ends: [end(a, 2 * key), end(b, 2 * key + 1)],
            radius,
            via: Vec::new(),
        }
    }

    fn placed(solids: &[Solid]) -> Vec<Placed<'_>> {
        solids
            .iter()
            .map(|solid| Placed { solid, at: &HERE })
            .collect()
    }

    fn length(points: &[V3]) -> f64 {
        points.windows(2).map(|w| (w[1] - w[0]).len()).sum()
    }

    /// The distance of two lines by sampling: shares nothing with the search.
    fn apart(a: &[V3], b: &[V3]) -> f64 {
        let dots = |l: &[V3]| -> Vec<V3> {
            l.windows(2)
                .flat_map(|w| {
                    let n = ((w[1] - w[0]).len() / 0.2).ceil().max(1.0) as usize;
                    let (p, d) = (w[0], w[1] - w[0]);
                    (0..=n).map(move |i| p + d * (i as f64 / n as f64))
                })
                .collect()
        };
        let (a, b) = (dots(a), dots(b));
        let each = a.iter().flat_map(|p| b.iter().map(|q| (*p - *q).len()));
        each.fold(f64::INFINITY, f64::min)
    }

    #[test]
    fn nothing_in_the_way_is_straight_on() {
        let laid = lay(&[cable([0.0; 3], [50.0, 0.0, 0.0], 1.0, 0)], &[]);
        assert!(laid[0].free);
        assert_eq!(laid[0].points[0], v3(0.0, 0.0, 0.0));
        assert_eq!(*laid[0].points.last().unwrap(), v3(50.0, 0.0, 0.0));
        assert!(laid[0].points.iter().all(|p| p.y == 0.0 && p.z <= 5.0));
        assert!(length(&laid[0].points) < 61.0);
    }

    #[test]
    fn a_wall_is_passed_around_or_over() {
        let wall = [block([20.0, -40.0, -10.0], [22.0, 15.0, 60.0])];
        let c = cable([0.0; 3], [50.0, 0.0, 0.0], 2.0, 0);
        let laid = lay(std::slice::from_ref(&c), &placed(&wall));
        assert!(laid[0].free, "{laid:?}");
        let tube = Tube {
            points: laid[0].points.clone(),
            radius: 2.0,
        };
        let hit = tube_overlap(&tube, placed(&wall)[0], &[]);
        assert_eq!(hit, None);
        // around the near edge at y = 15 + radius + gap: not much longer than the shortest way there
        let least = 2.0 * 5.0 + 20f64.hypot(17.5) + 2.0 + 28f64.hypot(17.5);
        let is = length(&laid[0].points);
        assert!(is < 1.1 * least, "{is} mm, least {least}");
        assert_eq!(laid, lay(&[c], &placed(&wall)), "the same every time");
    }

    #[test]
    fn cables_pass_each_other() {
        let all = [
            cable([0.0, 0.0, 0.0], [40.0, 40.0, 0.0], 2.0, 0),
            cable([0.0, 40.0, 0.0], [40.0, 0.0, 0.0], 1.0, 1),
            cable([20.0, -10.0, 0.0], [20.0, 50.0, 0.0], 1.5, 2),
        ];
        let laid = lay(&all, &[]);
        for i in 0..3 {
            assert!(laid[i].free, "{i}");
            for k in 0..i {
                let d = apart(&laid[i].points, &laid[k].points);
                assert!(d >= all[i].radius + all[k].radius, "{i} and {k}: {d}");
            }
        }
        // the thick one is laid first and goes straight on
        assert!(laid[0].points.iter().all(|p| (p.x - p.y).abs() < 1e-9));
    }

    #[test]
    fn a_closed_box_has_no_way_out() {
        let shell = [
            block([-10.0, -10.0, -10.0], [10.0, 10.0, -8.0]),
            block([-10.0, -10.0, 12.0], [10.0, 10.0, 14.0]),
            block([-10.0, -10.0, -10.0], [-8.0, 10.0, 14.0]),
            block([8.0, -10.0, -10.0], [10.0, 10.0, 14.0]),
            block([-10.0, -10.0, -10.0], [10.0, -8.0, 14.0]),
            block([-10.0, 8.0, -10.0], [10.0, 10.0, 14.0]),
        ];
        let c = cable([0.0; 3], [50.0, 0.0, 0.0], 1.0, 0);
        let laid = lay(&[c], &placed(&shell));
        assert!(!laid[0].free);
        assert!(laid[0].points.len() >= 4);
    }

    #[test]
    fn its_own_connector_is_not_in_the_way_and_given_points_are_kept() {
        let solids = [
            block([-3.0, -3.0, -5.0], [3.0, 3.0, 0.0]),
            block([20.0, -40.0, -10.0], [22.0, 40.0, 60.0]),
        ];
        let mut c = cable([0.0; 3], [50.0, 0.0, 0.0], 1.0, 0);
        c.ends[0].own = vec![0];
        assert!(lay(std::slice::from_ref(&c), &placed(&solids))[0].free);
        let up = v3(21.0, 0.0, 70.0);
        c.via = vec![up];
        let over = lay(std::slice::from_ref(&c), &placed(&solids));
        assert!(over[0].free && length(&over[0].points) > 130.0);
        assert!(over[0].points.iter().any(|p| (*p - up).len() < 3.0));
        c.via = vec![v3(21.0, 0.0, 30.0)];
        let inside = lay(std::slice::from_ref(&c), &placed(&solids));
        assert!(!inside[0].free, "the point is in the wall");
        // the point is on this side: from there it still goes around the wall
        c.via = vec![v3(10.0, 30.0, 0.0)];
        let around = lay(std::slice::from_ref(&c), &placed(&solids));
        assert!(around[0].free);
        // closed above: it leaves to the side
        let lid = block([-3.0, -3.0, 1.0], [3.0, 3.0, 2.0]);
        let [low, wall] = solids;
        let solids = [low, wall, lid];
        assert!(!lay(std::slice::from_ref(&c), &placed(&solids))[0].free);
        c.ends[0].exits.push((v3(-3.0, 0.0, -2.0), V3::X * -1.0));
        let aside = lay(&[c], &placed(&solids));
        assert!(aside[0].free);
        assert_eq!(aside[0].points[0], v3(-3.0, 0.0, -2.0));
    }

    #[test]
    fn two_cables_of_one_connector() {
        let mut all = [
            cable([0.0; 3], [50.0, 0.0, 0.0], 1.5, 0),
            cable([1.0, 0.0, 0.0], [50.0, 30.0, 0.0], 1.5, 1),
        ];
        all[1].ends[0].key = all[0].ends[0].key;
        assert!(lay(&all, &[]).iter().all(|l| l.free));
    }
}
