//! Thermal relief conductors moved by hand (Q-438): from the side and the place along it to the conductor's line.
//!
//! Measured in RefEDA 26.10.1 on 93 lands, every side of every shape: the order of the sides depends on the shape, and
//! for ovals and octagons on whether the land is wider than high. A place on a straight side grows with that order,
//! on a round corner always counter-clockwise. A conductor stands square to its side, on a round corner it points away
//! from the corner's centre. Exactly on a sharp corner it points between the two sides. All of it turns with the land;
//! a bottom pad is not mirrored.
use crate::shape::*;
use crate::spokes::SpokeLine;
use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2};
use tr_model::ConductorPoint;

/// How far inside the outline a conductor starts: RefEDA's end about 1.5 mil inside.
const INSIDE: Coord = 25 * UM;

/// A place this near an end of a side (as a part of it) is the corner: measured for 0.00001, while 0.001 is still on
/// the side. Where between them it changes is not measured. The reference tool writes 0 or 1 when a point snaps to a
/// corner.
const AT_CORNER: f64 = 0.0001;

/// Sides and corners counter-clockwise from the lower left corner.
#[derive(Clone, Copy)]
enum Edge {
    LowerLeft,
    Bottom,
    LowerRight,
    Right,
    UpperRight,
    Top,
    UpperLeft,
    Left,
}
use Edge::{Bottom, Left, LowerLeft, LowerRight, Right, Top, UpperLeft, UpperRight};

/// A land in its own frame: half extents, corner size, and its edges in RefEDA's order.
struct Land {
    centre: Pt,
    rot_deg: f64,
    half: (f64, f64),
    corner: f64,
    round: bool,
    clockwise: bool,
    edges: &'static [Edge],
}

const CLOCKWISE: [Edge; 8] = [
    LowerLeft, Left, UpperLeft, Top, UpperRight, Right, LowerRight, Bottom,
];
const COUNTER_CLOCKWISE: [Edge; 8] = [
    LowerLeft, Bottom, LowerRight, Right, UpperRight, Top, UpperLeft, Left,
];

/// `None` for a shape without a measured order. `rot_deg` is the rotation of the pad.
fn land(shape: &Shape, rot_deg: f64) -> Option<Land> {
    Some(match shape {
        Shape::Circle { c, r } => Land::round_ended(*c, rot_deg, *r as f64, *r as f64),
        Shape::Capsule { a, b, hw } => {
            let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
            let (long, short) = (dx.hypot(dy) / 2.0 + *hw as f64, *hw as f64);
            let c = Pt::new(a.x + (b.x - a.x) / 2, a.y + (b.y - a.y) / 2);
            // along the pad's own x axis, or across it
            let turned = (dy.atan2(dx).to_degrees() - rot_deg).rem_euclid(180.0);
            if (45.0..135.0).contains(&turned) {
                Land::round_ended(c, rot_deg, short, long)
            } else {
                Land::round_ended(c, rot_deg, long, short)
            }
        }
        // a rounded rectangle without straight ends counts as an oval, a square one as a circle (measured)
        Shape::Rect {
            c,
            hx,
            hy,
            rot_deg,
            corner: Corner::Round(r),
        } if r >= hx.min(hy) => Land::round_ended(*c, *rot_deg, *hx as f64, *hy as f64),
        Shape::Rect {
            c,
            hx,
            hy,
            rot_deg,
            corner,
        } => {
            let (corner, clockwise, edges): (_, _, &'static [Edge]) = match corner {
                Corner::Sharp => (0, false, &[Left, Bottom, Right, Top]),
                // the octagon's clockwise order, but from the left side
                Corner::Round(r) => (
                    *r,
                    true,
                    &[
                        Left, UpperLeft, Top, UpperRight, Right, LowerRight, Bottom, LowerLeft,
                    ],
                ),
                Corner::Chamfer(_) => return None,
            };
            Land {
                centre: *c,
                rot_deg: *rot_deg,
                half: (*hx as f64, *hy as f64),
                corner: corner as f64,
                round: true,
                clockwise,
                edges,
            }
        }
        Shape::Octagon { c, hx, hy, rot_deg } => Land {
            centre: *c,
            rot_deg: *rot_deg,
            half: (*hx as f64, *hy as f64),
            corner: Shape::octagon_leg(*hx, *hy) as f64,
            round: false,
            clockwise: hx >= hy,
            edges: if hx >= hy {
                &CLOCKWISE
            } else {
                &COUNTER_CLOCKWISE
            },
        },
        Shape::Arc { .. } | Shape::Polygon(_) => return None,
    })
}

impl Land {
    /// A circle or an oval.
    fn round_ended(centre: Pt, rot_deg: f64, hx: f64, hy: f64) -> Land {
        let edges: &'static [Edge] = if hx == hy {
            &[LowerLeft, UpperLeft, UpperRight, LowerRight]
        } else if hx > hy {
            &[LowerLeft, UpperLeft, Top, UpperRight, LowerRight, Bottom]
        } else {
            &[LowerLeft, LowerRight, Right, UpperRight, UpperLeft, Left]
        };
        Land {
            centre,
            rot_deg,
            half: (hx, hy),
            corner: hx.min(hy),
            round: true,
            clockwise: hx >= hy,
            edges,
        }
    }

    /// The point on the outline and the direction (radians) of a conductor, in the land's frame.
    fn at(&self, edge: Edge, at: f64) -> ((f64, f64), f64) {
        let (hx, hy) = self.half;
        let k = self.corner;
        // 0 to 1 along a straight side or a cut corner, counter-clockwise; exactly there on a sharp corner
        let ccw = if self.clockwise { 1.0 - at } else { at };
        let turn = self.corner_turn(at);
        let ccw = if turn == 0.0 { ccw } else { ccw.round() };
        let along = 2.0 * ccw - 1.0;
        let (sx, sy, quarter) = match edge {
            Bottom => return ((along * (hx - k), -hy), turn - FRAC_PI_2),
            Right => return ((hx, along * (hy - k)), turn),
            Top => return ((-along * (hx - k), hy), turn + FRAC_PI_2),
            Left => return ((-hx, -along * (hy - k)), turn + 2.0 * FRAC_PI_2),
            UpperRight => (1.0, 1.0, 0.0),
            UpperLeft => (-1.0, 1.0, 1.0),
            LowerLeft => (-1.0, -1.0, 2.0),
            LowerRight => (1.0, -1.0, 3.0),
        };
        let centre = (sx * (hx - k), sy * (hy - k));
        let on = |angle: f64| (centre.0 + k * angle.cos(), centre.1 + k * angle.sin());
        let from = quarter * FRAC_PI_2;
        if self.round {
            let angle = from + at * FRAC_PI_2;
            return (on(angle), angle);
        }
        let (a, b) = (on(from), on(from + FRAC_PI_2));
        let point = (a.0 + (b.0 - a.0) * ccw, a.1 + (b.1 - a.1) * ccw);
        (point, from + FRAC_PI_2 / 2.0 + turn)
    }

    /// How far (radians, counter-clockwise) a conductor at `at` of a side turns from the direction square to it: half
    /// way to the next side on a sharp corner, else 0.
    fn corner_turn(&self, at: f64) -> f64 {
        let half = match (self.round, self.corner == 0.0) {
            (true, true) => FRAC_PI_2 / 2.0,
            (true, false) => return 0.0,
            // an octagon has a corner every 45 degrees
            (false, _) => FRAC_PI_2 / 4.0,
        };
        let ccw = if self.clockwise { 1.0 - at } else { at };
        if ccw <= AT_CORNER {
            -half
        } else if ccw >= 1.0 - AT_CORNER {
            half
        } else {
            0.0
        }
    }

    /// How far a conductor `hw` to each side at `at` has to start behind the outline to lie in the land with its whole
    /// width.
    fn depth(&self, edge: Edge, at: f64, hw: f64) -> f64 {
        let straight = matches!(edge, Bottom | Right | Top | Left);
        let behind = if straight || !self.round {
            // on a sharp corner both sides run back from the point
            hw * self.corner_turn(at).abs().tan()
        } else {
            self.corner - (self.corner.powi(2) - hw.powi(2)).max(0.0).sqrt()
        };
        let (hx, hy) = self.half;
        (behind + INSIDE as f64).min(hx.min(hy) * FRAC_1_SQRT_2)
    }
}

/// The spokes of `shape` at `points`; `None` = this shape has no measured order of sides, or none of the points lies on
/// one. A point on a side the shape does not have is left out, as RefEDA does. Of two conductors at most a conductor
/// width apart only the later one is made (measured).
pub(crate) fn moved_spokes(
    shape: &Shape,
    rot_deg: f64,
    points: &[ConductorPoint],
    spoke_hw: Coord,
) -> Option<Vec<SpokeLine>> {
    let land = land(shape, rot_deg)?;
    let hw = spoke_hw as f64;
    let mut kept: Vec<((f64, f64), SpokeLine)> = Vec::with_capacity(points.len());
    let (sn, cs) = land.rot_deg.to_radians().sin_cos();
    for p in points.iter().rev() {
        let Some(&edge) = land.edges.get(usize::from(p.edge)) else {
            continue;
        };
        let along = p.at.clamp(0.0, 1.0);
        let (on, dir) = land.at(edge, along);
        let near = |q: &(f64, f64)| (q.0 - on.0).hypot(q.1 - on.1) <= 2.0 * hw;
        if kept.iter().any(|(q, _)| near(q)) {
            continue;
        }
        let depth = land.depth(edge, along, hw);
        let (x, y) = (on.0 - depth * dir.cos(), on.1 - depth * dir.sin());
        let start = Pt::new(
            land.centre.x + (x * cs - y * sn).round() as Coord,
            land.centre.y + (x * sn + y * cs).round() as Coord,
        );
        kept.push((on, (start, dir + land.rot_deg.to_radians())));
    }
    let lines: Vec<SpokeLine> = kept.into_iter().rev().map(|(_, line)| line).collect();
    (!lines.is_empty()).then_some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// x, y and direction in degrees.
    type Measured = (f64, f64, f64);

    /// Places (mil from the centre) and directions measured in RefEDA with 0.25 along every side.
    #[test]
    fn every_side_of_every_shape_is_where_it_was_measured() {
        let mil = tr_model::units::mil;
        let c = Pt::new(0, 0);
        let oval = |x: f64, y: f64, hw: f64| Shape::Capsule {
            a: Pt::new(mil(-x), mil(-y)),
            b: Pt::new(mil(x), mil(y)),
            hw: mil(hw),
        };
        let rect = |hx: f64, hy: f64, corner| Shape::Rect {
            c,
            hx: mil(hx),
            hy: mil(hy),
            rot_deg: 0.0,
            corner,
        };
        let octagon = |hx: f64, hy: f64| Shape::Octagon {
            c,
            hx: mil(hx),
            hy: mil(hy),
            rot_deg: 0.0,
        };
        let round = Corner::Round(mil(15.0));
        let cases: [(Shape, &[Measured]); 8] = [
            (
                oval(30.0, 0.0, 30.0),
                &[
                    (-57.72, -11.48, 202.5),
                    (-41.48, 27.72, 112.5),
                    (-15.0, 30.0, 90.0),
                    (57.72, 11.48, 22.5),
                    (41.48, -27.72, 292.5),
                    (15.0, -30.0, 270.0),
                ],
            ),
            (
                oval(0.0, 30.0, 30.0),
                &[
                    (-27.72, -41.48, 202.5),
                    (11.48, -57.72, 292.5),
                    (30.0, -15.0, 0.0),
                    (27.72, 41.48, 22.5),
                    (-11.48, 57.72, 112.5),
                    (-30.0, 15.0, 180.0),
                ],
            ),
            (
                octagon(40.0, 40.0),
                &[
                    (-25.0, -35.0, 225.0),
                    (-40.0, -10.0, 180.0),
                    (-35.0, 25.0, 135.0),
                    (-10.0, 40.0, 90.0),
                    (25.0, 35.0, 45.0),
                    (40.0, 10.0, 0.0),
                    (35.0, -25.0, 315.0),
                    (10.0, -40.0, 270.0),
                ],
            ),
            (
                octagon(60.0, 30.0),
                &[
                    (-48.75, -26.25, 225.0),
                    (-60.0, -7.5, 180.0),
                    (-56.25, 18.75, 135.0),
                    (-22.5, 30.0, 90.0),
                    (48.75, 26.25, 45.0),
                    (60.0, 7.5, 0.0),
                    (56.25, -18.75, 315.0),
                    (22.5, -30.0, 270.0),
                ],
            ),
            (
                octagon(30.0, 60.0),
                &[
                    (-26.25, -48.75, 225.0),
                    (-7.5, -60.0, 270.0),
                    (18.75, -56.25, 315.0),
                    (30.0, -22.5, 0.0),
                    (26.25, 48.75, 45.0),
                    (7.5, 60.0, 90.0),
                    (-18.75, 56.25, 135.0),
                    (-30.0, 22.5, 180.0),
                ],
            ),
            (
                rect(60.0, 30.0, round),
                &[
                    (-60.0, -7.5, 180.0),
                    (-50.74, 28.86, 112.5),
                    (-22.5, 30.0, 90.0),
                    (58.86, 20.74, 22.5),
                    (60.0, 7.5, 0.0),
                    (50.74, -28.86, 292.5),
                    (22.5, -30.0, 270.0),
                    (-58.86, -20.74, 202.5),
                ],
            ),
            (
                rect(30.0, 60.0, round),
                &[
                    (-30.0, -22.5, 180.0),
                    (-20.74, 58.86, 112.5),
                    (-7.5, 60.0, 90.0),
                    (28.86, 50.74, 22.5),
                    (30.0, 22.5, 0.0),
                    (20.74, -58.86, 292.5),
                    (7.5, -60.0, 270.0),
                    (-28.86, -50.74, 202.5),
                ],
            ),
            (
                rect(40.0, 40.0, Corner::Sharp),
                &[
                    (-40.0, 20.0, 180.0),
                    (-20.0, -40.0, 270.0),
                    (40.0, -20.0, 0.0),
                    (20.0, 40.0, 90.0),
                ],
            ),
        ];
        for (shape, want) in cases {
            let mut land = land(&shape, 0.0).unwrap();
            if !land.round {
                // the measured octagons cut a quarter of the shorter side, whatever `octagon_leg` says
                land.corner = land.half.0.min(land.half.1) / 2.0;
            }
            assert_eq!(land.edges.len(), want.len());
            for (i, &(x, y, dir)) in want.iter().enumerate() {
                let (p, d) = land.at(land.edges[i], 0.25);
                let of = |v: f64| v / mil(1.0) as f64;
                let off = (of(p.0) - x).hypot(of(p.1) - y);
                let turn = (d.to_degrees() - dir).rem_euclid(360.0);
                assert!(
                    off < 0.01 && turn.min(360.0 - turn) < 1e-6,
                    "{shape:?} side {i}: {} {} {d}",
                    of(p.0),
                    of(p.1)
                );
            }
        }
        // a round land: 0.204833 on side 2 is 18.4°, on side 1 108.4°; side 0 runs from 180° to 270°
        let circle = Shape::Circle { c, r: mil(30.0) };
        for (edge, at, want) in [
            (2, 0.204833, 18.435),
            (1, 0.204833, 108.435),
            (0, 0.0, 180.0),
            (0, 1.0, 270.0),
        ] {
            let points = [ConductorPoint { edge, at }];
            let turned = moved_spokes(&circle, 30.0, &points, mil(5.0)).unwrap();
            assert!((turned[0].1.to_degrees() - want - 30.0).abs() < 1e-3);
        }
    }

    /// On a sharp corner a conductor points between the two sides (measured on rectangles, squares and octagons).
    #[test]
    fn a_conductor_on_a_sharp_corner_points_between_its_sides() {
        let mil = tr_model::units::mil;
        let c = Pt::new(0, 0);
        let sizes = [(60.0, 30.0), (30.0, 60.0), (40.0, 40.0)];
        for (cut, (x, y)) in [false, true]
            .into_iter()
            .flat_map(|o| sizes.map(|s| (o, s)))
        {
            let (hx, hy, rot_deg) = (mil(x), mil(y), 30.0);
            let (shape, sides, turn) = if cut {
                (Shape::Octagon { c, hx, hy, rot_deg }, 8, 22.5)
            } else {
                let corner = Corner::Sharp;
                let rect = Shape::Rect {
                    c,
                    hx,
                    hy,
                    rot_deg,
                    corner,
                };
                (rect, 4, 45.0)
            };
            let one = |edge, at| {
                let points = [ConductorPoint { edge, at }];
                let line = moved_spokes(&shape, 30.0, &points, mil(5.0)).unwrap()[0];
                (line.0, (line.1.to_degrees() - 30.0).rem_euclid(360.0))
            };
            let mut found = Vec::new();
            for edge in 0..sides {
                let square = one(edge, 0.5).1;
                for (at, near) in [(0.0, 0.00001), (1.0, 0.99999)] {
                    let (start, dir) = one(edge, at);
                    assert_eq!(one(edge, near), (start, dir));
                    let off = (dir - square).rem_euclid(360.0);
                    assert!(
                        (off.min(360.0 - off) - turn).abs() < 1e-6,
                        "{shape:?} {edge}"
                    );
                    let steps = (dir - turn) / (2.0 * turn);
                    assert!((steps - steps.round()).abs() < 1e-6, "{dir}");
                    found.push((steps.round() as i64, start));
                    // a thousandth of the side away it is square to the side again
                    let beside = (one(edge, (at - 0.001_f64).abs()).1 - square).rem_euclid(360.0);
                    assert!(beside.min(360.0 - beside) < 1e-6);
                }
            }
            // every corner once from each of its two sides, with one start
            found.sort_by_key(|f| f.0);
            assert_eq!(found.len(), 2 * usize::from(sides));
            for (k, pair) in found.chunks(2).enumerate() {
                assert_eq!((pair[0].0, pair[1].0), (k as i64, k as i64));
                let (a, b) = (pair[0].1, pair[1].1);
                assert!((a.x - b.x).abs() <= 1 && (a.y - b.y).abs() <= 1);
            }
        }
        // the whole width of the conductor starts in the land: 5 mil and the 25 um behind the corner of a square
        let corner = Corner::Sharp;
        let square = Shape::Rect {
            c,
            hx: mil(40.0),
            hy: mil(40.0),
            rot_deg: 0.0,
            corner,
        };
        let points = [ConductorPoint { edge: 2, at: 1.0 }];
        let (start, dir) = moved_spokes(&square, 0.0, &points, mil(5.0)).unwrap()[0];
        assert!((dir.to_degrees() - 45.0).abs() < 1e-9);
        let back = (mil(5.0) + INSIDE) as f64 * FRAC_1_SQRT_2;
        let want = mil(40.0) - back.round() as Coord;
        assert!((start.x - want).abs() <= 1 && (start.y - want).abs() <= 1);
    }

    #[test]
    fn of_two_overlapping_conductors_the_later_one_stays() {
        let mil = tr_model::units::mil;
        let square = Shape::Rect {
            c: Pt::new(0, 0),
            hx: mil(40.0),
            hy: mil(40.0),
            rot_deg: 0.0,
            corner: Corner::Sharp,
        };
        let point = |at| ConductorPoint { edge: 3, at };
        let x = |points: &[ConductorPoint]| -> Vec<i64> {
            let lines = moved_spokes(&square, 0.0, points, mil(5.0)).unwrap();
            lines.iter().map(|l| l.0.x / mil(0.1)).collect()
        };
        // the side is 80 mil long and runs to the left: 10 mil apart, then 11.2
        assert_eq!(x(&[point(0.5), point(0.375)]), [100]);
        assert_eq!(x(&[point(0.375), point(0.5)]), [0]);
        assert_eq!(x(&[point(0.5), point(0.36)]), [0, 112]);
        // a side the shape does not have
        let none = ConductorPoint { edge: 4, at: 0.5 };
        assert_eq!(moved_spokes(&square, 0.0, &[none], mil(5.0)), None);
        assert_eq!(x(&[point(0.5), none]), [0]);
        // corners as large as they can be: numbered like the oval or the circle
        for (hx, hy) in [(60.0, 30.0), (30.0, 60.0), (30.0, 30.0)] {
            let rounded = Shape::Rect {
                c: Pt::new(0, 0),
                hx: mil(hx),
                hy: mil(hy),
                rot_deg: 0.0,
                corner: Corner::Round(mil(30.0)),
            };
            let long = mil(hx.max(hy)) - mil(30.0);
            let end = if hx > hy {
                Pt::new(long, 0)
            } else {
                Pt::new(0, long)
            };
            let oval = Shape::Capsule {
                a: Pt::new(-end.x, -end.y),
                b: end,
                hw: mil(30.0),
            };
            let oval = match long {
                0 => Shape::Circle {
                    c: end,
                    r: mil(30.0),
                },
                _ => oval,
            };
            let all: Vec<_> = (0..8)
                .map(|edge| ConductorPoint { edge, at: 0.25 })
                .collect();
            let lines = moved_spokes(&rounded, 0.0, &all, mil(5.0)).unwrap();
            assert_eq!(lines.len(), if long == 0 { 4 } else { 6 });
            assert_eq!(moved_spokes(&oval, 0.0, &all, mil(5.0)), Some(lines));
        }
    }
}
