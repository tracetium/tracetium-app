//! Length tuning of a differential pair with round bends: one serpentine for both members (DESIGN.md §3.12).
//!
//! The rule was measured in RefEDA (width `w`, pitch `p`, space `G` between the turns): both members run in parallel
//! through the same serpentine. Its turns are half circles around a common centre with the radii `(G + w)/2` and
//! `(G + w)/2 + p`, so neighbouring legs of the centre line are `G + w + p` apart; the first and the last bend are
//! quarter circles with the radii `w` and `w + p`. The outer member is the amplitude away from its own straight line
//! at every peak, i.e. the centre line is the amplitude away from its own. All turns cancel out, so both members gain
//! the same length.
//!
//! Here the centre line is built and the members are its concentric offsets ([`crate::pairarc::member`]). A half circle is
//! stored as two quarter circles. Where copper is in the way a peak gets lower, on both sides of the line on its own;
//! where nothing fits the serpentine ends and a new one starts behind the obstacle. The last peaks are lowered so that the
//! length equals the target. Style: [`MeanderStyle::Trombone`] swings to both sides of the line (as measured),
//! [`MeanderStyle::Accordion`] to one side with the same bends (not measured).

use crate::diffpair::{PairRoute, PairStyle, MEMBER_MARGIN};
use crate::geom::{dist_seg_seg, simplify, Coord, Pt, PtExt};
use crate::item::{ClearanceProvider, Item, Shape};
use crate::line::CornerMode;
use crate::pairarc::{centre_arcs, joined_route, member, CentreArc, Member};
use crate::tune::{MeanderSettings, MeanderStyle};
use crate::world::Obstacles;
use std::f64::consts::PI;

type F = (f64, f64);

/// Peak heights tried where copper is in the way, as shares of the amplitude.
const HEIGHT_STEPS: usize = 16;

/// A rest of the length below this (0.1 µm) is not worth another turn.
pub(crate) const REST: f64 = 100.0 * tr_model::units::UNITS_PER_NM as f64;

/// A tuned pair.
pub(crate) struct Wave {
    /// The member left of the centre line, then the one right of it.
    pub members: (Member, Member),
    /// The centre line with square corners in place of the bends.
    pub centre: Vec<Pt>,
    /// Half circles in all serpentines.
    pub turns: usize,
}

impl Wave {
    /// The same copper seen from the other end.
    pub(crate) fn reversed(mut self) -> Wave {
        let turn = |(mut path, mut arcs): Member| {
            path.reverse();
            arcs.reverse();
            for a in &mut arcs {
                std::mem::swap(&mut a.start, &mut a.end);
                a.ccw = !a.ccw;
            }
            (path, arcs)
        };
        let (left, right) = self.members;
        self.members = (turn(right), turn(left));
        self.centre.reverse();
        self
    }
}

/// Radii of the centre line: the turns, the first / last bend.
#[derive(Clone, Copy)]
struct Bends {
    turn: f64,
    end: f64,
}

/// One serpentine on a straight leg: it leaves the line at `at` (along the leg) and turns at the heights `peaks`, by
/// turns on the first side (even index) and on the other side of the line, all ≥ 0.
struct Run {
    at: f64,
    peaks: Vec<f64>,
}

impl Run {
    /// Room along the leg.
    fn advance(&self, b: Bends) -> f64 {
        2.0 * b.end + 2.0 * b.turn * self.peaks.len() as f64
    }

    /// Length gained over the straight leg.
    fn gain(&self, b: Bends) -> f64 {
        if self.peaks.is_empty() {
            return 0.0;
        }
        // every peak is reached by the leg before it and left by the one after it
        let legs: f64 = self.peaks.iter().map(|h| 2.0 * h).sum();
        let n = self.peaks.len() as f64;
        // a leg loses the radius of the bend at either end; the bends themselves are arcs
        let legs = legs - 2.0 * b.end - 2.0 * b.turn * n;
        legs + PI * b.end + PI * b.turn * n - self.advance(b)
    }

    /// The least height of peak `k` beside its neighbours: no leg shorter than its bends.
    fn least(&self, k: usize, b: Bends) -> f64 {
        let n = self.peaks.len();
        let mut least: f64 = 0.0;
        if k == 0 || k + 1 == n {
            least = b.end + b.turn;
        }
        if k > 0 {
            least = least.max(2.0 * b.turn - self.peaks[k - 1]);
        }
        if k + 1 < n {
            least = least.max(2.0 * b.turn - self.peaks[k + 1]);
        }
        least
    }

    /// Lower the last peaks until the run gains `by` less; returns what is left of `by`.
    fn lower(&mut self, mut by: f64, b: Bends) -> f64 {
        for k in (0..self.peaks.len()).rev() {
            let step = (self.peaks[k] - self.least(k, b)).clamp(0.0, (by / 2.0).max(0.0));
            self.peaks[k] -= step;
            by -= 2.0 * step;
        }
        by
    }
}

/// A straight leg of the centre line.
struct Leg {
    a: Pt,
    b: Pt,
    u: F,
    /// Towards the first side.
    v: F,
}

impl Leg {
    fn new(a: Pt, b: Pt, left_first: bool) -> Option<Leg> {
        let l = a.dist(b);
        if l < 1.0 {
            return None;
        }
        let u = ((b.x - a.x) as f64 / l, (b.y - a.y) as f64 / l);
        let v = if left_first { (-u.1, u.0) } else { (u.1, -u.0) };
        Some(Leg { a, b, u, v })
    }

    fn len(&self) -> f64 {
        self.a.dist(self.b)
    }

    fn at(&self, along: f64, up: f64) -> F {
        (
            self.a.x as f64 + self.u.0 * along + self.v.0 * up,
            self.a.y as f64 + self.u.1 * along + self.v.1 * up,
        )
    }
}

fn pt(q: F) -> Pt {
    Pt::new(q.0.round() as Coord, q.1.round() as Coord)
}

/// The square corners of `run` on `leg`, each with its bend.
fn corners(leg: &Leg, run: &Run, b: Bends) -> Vec<(Pt, CentreArc)> {
    // the way as (along, up): on the line, up and down at the legs' places, back on the line
    let mut way = vec![(run.at, 0.0)];
    let mut x = run.at + b.end;
    way.push((x, 0.0));
    for (k, h) in run.peaks.iter().enumerate() {
        let up = if k % 2 == 0 { *h } else { -*h };
        way.push((x, up));
        x += 2.0 * b.turn;
        way.push((x, up));
    }
    way.push((x, 0.0));
    way.push((x + b.end, 0.0));
    let last = way.len() - 2;
    let left = leg.u.0 * leg.v.1 - leg.u.1 * leg.v.0 > 0.0;
    (1..=last)
        .map(|k| {
            let r = if k == 1 || k == last { b.end } else { b.turn };
            let dir = |p: F, q: F| {
                let (dx, dy) = (q.0 - p.0, q.1 - p.1);
                // the legs run along one axis of the leg's frame
                (
                    if dx.abs() > dy.abs() {
                        dx.signum()
                    } else {
                        0.0
                    },
                    if dy.abs() >= dx.abs() {
                        dy.signum()
                    } else {
                        0.0
                    },
                )
            };
            let (d1, d2) = (dir(way[k - 1], way[k]), dir(way[k], way[k + 1]));
            let on = |d: F, t: f64| leg.at(way[k].0 + d.0 * t, way[k].1 + d.1 * t);
            let centre = leg.at(
                way[k].0 - d1.0 * r + d2.0 * r,
                way[k].1 - d1.1 * r + d2.1 * r,
            );
            let turns_left = d1.0 * d2.1 - d1.1 * d2.0 > 0.0;
            (
                pt(leg.at(way[k].0, way[k].1)),
                CentreArc {
                    c: centre,
                    r,
                    t1: on(d1, -r),
                    t2: on(d2, r),
                    ccw: turns_left == left,
                },
            )
        })
        .collect()
}

/// The serpentines on `leg` that gain `need` together, or as much as fits. `fits` tells whether the pair may run along
/// a polyline of (along, up) points.
fn place(
    leg: &Leg,
    need: f64,
    amplitude: f64,
    both_sides: bool,
    b: Bends,
    fits: &dyn Fn(&[F]) -> bool,
) -> Vec<Run> {
    // a straight piece before, between and behind the serpentines
    let lead = b.end;
    let len = leg.len();
    // the greatest height of a turn between the legs at `x` and `x + 2·turn`
    let height = |x: f64, side: f64| {
        (0..=HEIGHT_STEPS)
            .map(|i| amplitude * (1.0 - i as f64 / HEIGHT_STEPS as f64))
            .find(|h| {
                let (up, far) = (side * h, x + 2.0 * b.turn);
                *h <= 0.0 || fits(&[(x, 0.0), (x, up), (far, up), (far, 0.0)])
            })
            .unwrap_or(0.0)
    };
    let mut runs: Vec<Run> = Vec::new();
    let mut gained = 0.0;
    let mut at = lead;
    while at + 2.0 * b.end + 2.0 * b.turn + lead <= len {
        let mut run = Run {
            at,
            peaks: Vec::new(),
        };
        // peaks up to the last one the run may end with
        let mut good = 0;
        while at + run.advance(b) + 2.0 * b.turn + lead <= len {
            let k = run.peaks.len();
            let h = match k % 2 {
                0 => height(at + b.end + 2.0 * b.turn * k as f64, 1.0),
                _ if both_sides => height(at + b.end + 2.0 * b.turn * k as f64, -1.0),
                _ => 0.0,
            };
            if (k == 0 && h < b.end + b.turn) || (k > 0 && run.peaks[k - 1] + h < 2.0 * b.turn) {
                break;
            }
            run.peaks.push(h);
            if h >= b.end + b.turn {
                good = k + 1;
                if gained + run.gain(b) >= need - REST {
                    break;
                }
            }
        }
        run.peaks.truncate(good);
        if good == 0 {
            at += b.turn;
            continue;
        }
        let gain = run.gain(b);
        if gained + gain >= need - REST {
            let full = run.peaks.clone();
            if run.lower(gained + gain - need, b) > 1.0 {
                // the rest is smaller than what the last turn adds at least: stay short of the target
                run.peaks = full;
                run.peaks.pop();
                while run.peaks.last().is_some_and(|h| *h < b.end + b.turn) {
                    run.peaks.pop();
                }
            }
            if !run.peaks.is_empty() {
                runs.push(run);
            }
            break;
        }
        gained += gain;
        at += run.advance(b) + lead;
        runs.push(run);
    }
    runs
}

/// The pair along `centre` with serpentines on its straight legs, longer by `extra`, or by as much as fits (never by
/// more). `corner_radius`: arcs at the corners `centre` has already (0 = mitred). None when there is no room or the
/// amplitude is too small for the bends. The caller checks the members' clearance.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pair_wave(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &PairStyle,
    centre: &[Pt],
    extra: f64,
    ms: &MeanderSettings,
    corner_radius: Coord,
) -> Option<Wave> {
    let mut base = centre.to_vec();
    simplify(&mut base);
    let b = Bends {
        turn: ms.spacing as f64 / 2.0 + MEMBER_MARGIN,
        end: st.width as f64 + st.pitch() as f64 / 2.0 + MEMBER_MARGIN,
    };
    let amplitude = ms.max_amplitude as f64;
    if base.len() < 2 || extra <= 0.0 || amplitude < b.end + b.turn || b.turn <= st.member_offset()
    {
        return None;
    }
    let tol = crate::model::arc_tolerance();
    let clear = |p: Pt, q: Pt| {
        crate::tune::effort_add(1);
        obs.is_clear(
            &Item {
                id: 0,
                net: st.net_p,
                shape: Shape::Track {
                    a: p,
                    b: q,
                    width: st.fat_width() + 2 * tol,
                    layer: st.layer,
                },
                locked: false,
            },
            cp,
        )
    };
    let one_way = |left_first: bool| {
        // the new centre line: its corners with the bends of the serpentines
        let mut way: Vec<(Pt, Option<CentreArc>)> = vec![(base[0], None)];
        let (mut left, mut turns) = (extra, 0);
        for i in 0..base.len() - 1 {
            if let Some(leg) = Leg::new(base[i], base[i + 1], left_first).filter(|_| left > REST) {
                let fits = |line: &[F]| {
                    let line: Vec<Pt> = line.iter().map(|q| pt(leg.at(q.0, q.1))).collect();
                    let apart = |p: Pt, q: Pt| {
                        line.windows(2)
                            .all(|w| dist_seg_seg(w[0], w[1], p, q) >= ms.spacing as f64)
                    };
                    // the serpentines before this leg (with their way to it) and the legs after it
                    way[..way.len()].windows(2).all(|w| apart(w[0].0, w[1].0))
                        && base[i + 1..].windows(2).all(|w| apart(w[0], w[1]))
                        && line.windows(2).all(|w| clear(w[0], w[1]))
                };
                let both = ms.style == MeanderStyle::Trombone;
                for run in place(&leg, left, amplitude, both, b, &fits) {
                    left -= run.gain(b);
                    turns += run.peaks.len();
                    way.extend(
                        corners(&leg, &run, b)
                            .into_iter()
                            .map(|(p, a)| (p, Some(a))),
                    );
                }
            }
            way.push((base[i + 1], None));
        }
        (left, turns, way)
    };
    let first = one_way(ms.left_first);
    let (_, turns, way) = if first.0 > REST {
        let other = one_way(!ms.left_first);
        if other.0 < first.0 - 1.0 {
            other
        } else {
            first
        }
    } else {
        first
    };
    if turns == 0 {
        return None;
    }
    let centre: Vec<Pt> = way.iter().map(|w| w.0).collect();
    let d = st.member_offset();
    let width = st.width as f64;
    let mut arcs = if corner_radius > 0 {
        centre_arcs(&centre, corner_radius as f64, d + width, &|_| false, true)
    } else {
        vec![None; centre.len()]
    };
    for (a, w) in arcs.iter_mut().zip(&way) {
        if w.1.is_some() {
            *a = w.1;
        }
    }
    Some(Wave {
        members: (
            member(&centre, &arcs, d, 1.0, tol)?,
            member(&centre, &arcs, -d, 1.0, tol)?,
        ),
        centre,
        turns,
    })
}

/// `route` tuned with one round serpentine for both members ([`pair_wave`]): the target, or as near below it as the
/// room allows.
#[allow(clippy::too_many_arguments)]
pub(crate) fn wave_route(
    obs: &dyn Obstacles,
    free: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &PairStyle,
    route: &PairRoute,
    target: f64,
    ms: &MeanderSettings,
    corner: CornerMode,
    corner_radius: Coord,
) -> Option<PairRoute> {
    let short = |r: &PairRoute| target - (r.lengths().0 + r.lengths().1) / 2.0;
    let mut extra = short(route);
    let mut best: Option<PairRoute> = None;
    // the stubs and rounded corners shift the mean a little: aim again by the rest
    for _ in 0..3 {
        let Some(w) = pair_wave(free, cp, st, &route.centre, extra, ms, corner_radius) else {
            break;
        };
        let Some(mut r) = joined_route(obs, cp, st, route, w.members, corner) else {
            break;
        };
        r.centre = w.centre;
        let left = short(&r);
        if best.as_ref().is_none_or(|b| left.abs() < short(b).abs()) {
            best = Some(r);
        }
        if left.abs() <= REST {
            break;
        }
        extra += left;
    }
    best
}
