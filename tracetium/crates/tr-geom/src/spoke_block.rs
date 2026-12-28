//! Which spokes of a thermal relief stand. A spoke is whole or it is not there (Q-449, measured in RefEDA on 940
//! spokes): the pour never narrows one. With the necks taken out of the copper, still without spokes, a spoke of width
//! `w` stands when
//!
//! * nothing the pour keeps clear of, and no edge of the zone, reaches into it between the land and the end of the gap,
//! * on every line along it, both sides included, copper starts at most `w / 2` behind the gap. It may end again.
//!
//! The answer is worked out in a small box around the spoke, from the whole zone, so every tile and every re-pour gives
//! the same one. The relief gaps of other lands and the holes of a hatched zone do not count (not measured).

use crate::board::{GeomBoard, NetId, Obj, Part};
use crate::boolean::{self, Shapes};
use crate::dist::{core_dist_below, Core, CoreKind};
use crate::drc::ClearanceRule;
use crate::index::LayerId;
use crate::pour::*;
use crate::shape::*;
use crate::spokes::SpokeLine;
use std::borrow::Cow;

/// How far a clearance may reach into a spoke before the spoke goes. Measured: 0.01 mil (254 nm) is enough.
const TOUCH: Coord = 100 * NM;
/// Where behind the gap, on the axis, a removed neck shows.
const BEHIND: f64 = UM as f64;

/// Longest spoke, corner to corner from the land to the end of its sides, that is judged: a spoke through a corner of
/// the relief is shorter. A longer one (it runs along the edge of a custom land, or out of a turned long land at a
/// slant) is left as it is, which bounds how far an edit is felt.
fn longest_spoke(gap: Coord, spoke_hw: Coord) -> Coord {
    gap.saturating_mul(3) / 2 + spoke_hw.saturating_mul(3)
}

/// What the pour reach has to grow by for the spokes of reliefs `mode`: an object at the far end of a spoke changes the
/// copper up to the land.
pub(crate) fn spoke_reach_of(mode: PadConnect) -> Coord {
    match mode {
        PadConnect::Thermal { gap, spoke_hw, .. } => longest_spoke(gap, spoke_hw),
        _ => 0,
    }
}

/// The spokes of one pour on one layer.
pub(crate) struct SpokeBlock<'a> {
    pub board: &'a GeomBoard,
    pub layer: LayerId,
    pub net: Option<NetId>,
    /// The zone's stand-in for the clearance rules.
    pub zrep: &'a Obj,
    /// The whole zone, not the part of a tile.
    pub zone: &'a Shapes,
    /// Edges of the zone near the poured part.
    pub edges: Vec<(Pt, Pt)>,
    pub rule: &'a dyn ClearanceRule,
    pub opts: &'a PourOpts,
}

/// Something the pour keeps clear of: `core` grown by `cl`.
struct Kept<'a> {
    core: Cow<'a, Core>,
    cl: Coord,
    part: &'a Part,
    /// The hole when it has a form of its own ([`kept_shape`]).
    shape: Option<Shapes>,
}

/// Edges of `zone` whose box meets `bb`.
pub(crate) fn zone_edges(zone: &Shapes, bb: BBox) -> Vec<(Pt, Pt)> {
    let mut out = Vec::new();
    for ring in zone.iter().flatten() {
        let Some(last) = ring.last() else { continue };
        let mut p = boolean::pt(*last);
        for q in ring {
            let q = boolean::pt(*q);
            if BBox::of_points(&[p, q]).intersects(&bb) {
                out.push((p, q));
            }
            p = q;
        }
    }
    out
}

impl SpokeBlock<'_> {
    /// The spokes among `lines` that stand on land `pad` with the air gap `gap`.
    pub fn standing(
        &self,
        pad: &Shape,
        gap: Coord,
        spoke_hw: Coord,
        lines: Vec<SpokeLine>,
    ) -> Vec<SpokeLine> {
        if lines.is_empty() || gap <= 0 || spoke_hw <= TOUCH {
            return lines;
        }
        let o = self.opts;
        // what the neck removal looks at around the strip behind the gap
        let around = neck_reach(o.min_width) + 2 * o.tol + 10 * UM;
        let relief = pad.bbox().inflate(gap + gap / 2 + spoke_hw + 2 * o.tol);
        let near = self.kept_near(relief.inflate(around));
        let edges: Vec<(Pt, Pt)> = self
            .edges
            .iter()
            .copied()
            .filter(|(p, q)| BBox::of_points(&[*p, *q]).intersects(&relief.inflate(around)))
            .collect();
        if near.is_empty() && edges.is_empty() {
            return lines;
        }
        let closed = relief_ring(pad, gap, o.tol, true, o.relief_shape);
        let land = boolean::to_polys(pad, o.tol, false);
        let longest = longest_spoke(gap, spoke_hw) as f64;
        lines
            .into_iter()
            .filter(|line| {
                let Some(sp) = Spoke::new(*line, spoke_hw - TOUCH, &closed) else {
                    return true;
                };
                let body = vec![vec![sp.rect(0.0, sp.end + sp.hw)]];
                let body = boolean::intersection(&boolean::difference(&body, &land), &closed);
                let start = sp.start_of(&body);
                if body.is_empty() || (sp.end + sp.hw - start).hypot(2.0 * sp.hw) > longest {
                    return true;
                }
                !self.reached(&body, &near, &edges)
                    && self.lands(&sp, &closed, &near, &edges, around)
            })
            .collect()
    }

    /// Does the hole the pour cuts around something, or the edge of the zone or of a cut-out, reach into `spoke`? The
    /// hole counts as it is cut, with the corners of its rounded parts.
    fn reached(&self, spoke: &Shapes, near: &[Kept], edges: &[(Pt, Pt)]) -> bool {
        let core = core_of_shapes(spoke);
        let bb = core.bbox();
        let o = self.opts;
        edges
            .iter()
            .any(|e| core_dist_below(&core, &edge_core(e), 1.0).is_some())
            || near.iter().any(|k| {
                let within = (k.cl + 2 * o.tol + UM) as f64 + k.core.r;
                core_dist_below(&core, &k.core, within).is_some()
                    && !boolean::intersection(spoke, &self.clip(k, bb)).is_empty()
            })
    }

    /// The hole the pour cuts around `k`, exact inside `bb`.
    fn clip(&self, k: &Kept, bb: BBox) -> Shapes {
        match &k.shape {
            Some(t) => t.clone(),
            None => obstacle(k.part, k.cl, self.opts.tol, bb.inflate(k.cl + 10 * UM)),
        }
    }

    /// Does `sp` meet the copper behind the gap once the necks are gone?
    fn lands(
        &self,
        sp: &Spoke,
        closed: &Shapes,
        near: &[Kept],
        edges: &[(Pt, Pt)],
        around: Coord,
    ) -> bool {
        let o = self.opts;
        // where copper has to start: the gap moved on by half the width
        let strip = vec![vec![sp.rect(0.0, sp.end + 2.0 * sp.hw)]];
        let strip = boolean::intersection(&strip, &sp.moved(closed));
        let strip = boolean::difference(&strip, closed);
        if strip.is_empty() {
            return true;
        }
        let behind = core_of_shapes(&strip);
        let bb = behind.bbox().inflate(around);
        let at_edge = edges
            .iter()
            .any(|(p, q)| BBox::of_points(&[*p, *q]).intersects(&bb));
        // nothing within the neck limit: solid copper
        let free = (o.min_width + 2 * o.tol) as f64;
        let free_of =
            |k: &Kept| core_dist_below(&behind, &k.core, k.cl as f64 + k.core.r + free).is_none();
        if !at_edge && near.iter().all(free_of) {
            return true;
        }
        let mut copper = vec![vec![box_ring(bb)]];
        if at_edge {
            copper = boolean::intersection(self.zone, &copper);
        }
        let mut clips = closed.clone();
        for k in near {
            if k.core.bbox().inflate(k.cl).intersects(&bb) {
                clips.extend(self.clip(k, bb));
            }
        }
        copper = boolean::difference(&copper, &clips);
        if copper.is_empty() {
            return false;
        }
        if o.min_width > 0 {
            copper = remove_necks_cuts(
                &copper,
                o.min_width / 2,
                o.tol,
                Some(bb),
                o.neck_erosion,
                crate::model::CUSP_CUT,
            )
            .0;
        }
        if copper.is_empty() {
            return false;
        }
        // the neck removal gives back all but the rim of a strip a hair too narrow behind a round gap: the rim tells.
        // Without a neck removal nothing is given back, and copper that starts behind a cut-out or a hole right at
        // the gap is judged by the lines along the spoke alone. With one, such a spoke still goes: the final neck
        // removal would narrow it beside the cut-out (review of PR 143, r1-1).
        let rim = sp.at(sp.end + BEHIND, 0.0);
        if o.min_width > 0 && !core_of_shapes(&copper).area_contains(rim) {
            return false;
        }
        sp.covered(&boolean::intersection(&copper, &strip))
    }

    /// Everything the pour keeps clear of whose clearance reaches `bb`.
    fn kept_near(&self, bb: BBox) -> Vec<Kept<'_>> {
        let most = self.rule.max_rule().max(self.opts.clearance.unwrap_or(0));
        // the square corners of a text box reach farther
        let query = bb.inflate(most + most / 2);
        let mut ids: Vec<_> = self.board.index.query_box(self.layer, query).collect();
        ids.sort_unstable();
        ids.into_iter()
            .filter(|id| self.opts.skip.binary_search(id).is_err())
            .filter_map(|id| {
                let obj = self.board.get(id)?;
                let part = obj.part_on(self.layer)?;
                let cl = kept_clearance(
                    self.rule, obj, part, self.zrep, self.net, self.layer, self.opts,
                )?;
                let shape = kept_shape(obj, part, cl, self.net, self.layer, self.opts);
                let (core, cl) = match &shape {
                    Some(t) => (Cow::Owned(core_of_shapes(t)), 0),
                    None => (Cow::Borrowed(&part.core), cl),
                };
                let reaches = core.bbox().inflate(cl).intersects(&bb);
                reaches.then_some(Kept {
                    core,
                    cl,
                    part,
                    shape,
                })
            })
            .collect()
    }
}

/// One spoke: its axis from a point of the land on, half its width, and how far along the axis the gap ends.
struct Spoke {
    from: Pt,
    dir: (f64, f64),
    hw: f64,
    end: f64,
}

impl Spoke {
    /// `None` when the axis does not leave the relief `closed`.
    fn new((from, angle): SpokeLine, hw: Coord, closed: &Shapes) -> Option<Self> {
        let mut sp = Spoke {
            from,
            dir: (angle.cos(), angle.sin()),
            hw: hw as f64,
            end: f64::INFINITY,
        };
        for ring in closed.iter().flatten() {
            let mut last = sp.along(boolean::pt(*ring.last()?));
            for q in ring {
                let next = sp.along(boolean::pt(*q));
                if (last.1 > 0.0) != (next.1 > 0.0) {
                    let t = last.0 + (next.0 - last.0) * last.1 / (last.1 - next.1);
                    if t > 0.0 {
                        sp.end = sp.end.min(t);
                    }
                }
                last = next;
            }
        }
        sp.end.is_finite().then_some(sp)
    }

    /// `p` along the axis and beside it.
    fn along(&self, p: Pt) -> (f64, f64) {
        let (x, y) = ((p.x - self.from.x) as f64, (p.y - self.from.y) as f64);
        let (c, s) = self.dir;
        (x * c + y * s, y * c - x * s)
    }

    /// The point `along` the axis, `side` beside it.
    fn at(&self, along: f64, side: f64) -> Pt {
        let (c, s) = self.dir;
        Pt::new(
            self.from.x + (along * c - side * s).round() as Coord,
            self.from.y + (along * s + side * c).round() as Coord,
        )
    }

    /// The spoke between two places of its axis.
    fn rect(&self, a: f64, b: f64) -> Vec<boolean::IP> {
        let w = self.hw;
        [(a, -w), (b, -w), (b, w), (a, w)]
            .map(|(t, side)| boolean::ip(self.at(t, side)))
            .to_vec()
    }

    /// Where on the axis `body` starts.
    fn start_of(&self, body: &Shapes) -> f64 {
        let points = body.iter().flatten().flatten();
        points
            .map(|p| self.along(boolean::pt(*p)).0)
            .fold(self.end, f64::min)
    }

    /// `shapes` moved along the axis by half the width.
    fn moved(&self, shapes: &Shapes) -> Shapes {
        let by = self.at(self.hw, 0.0) - self.from;
        let mut out = shapes.clone();
        for p in out.iter_mut().flatten().flatten() {
            *p = boolean::ip(boolean::pt(*p) + by);
        }
        out
    }

    /// Does every line along the spoke cross `copper`?
    fn covered(&self, copper: &Shapes) -> bool {
        let mut spans: Vec<(f64, f64)> = Vec::new();
        for piece in copper {
            let sides = piece
                .iter()
                .flatten()
                .map(|p| self.along(boolean::pt(*p)).1);
            spans.push(sides.fold((f64::INFINITY, f64::NEG_INFINITY), |s, v| {
                (s.0.min(v), s.1.max(v))
            }));
        }
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut to = -self.hw;
        for (lo, hi) in spans {
            if lo > to + TOUCH as f64 {
                return false;
            }
            to = to.max(hi);
        }
        to >= self.hw - TOUCH as f64
    }
}

fn edge_core(&(a, b): &(Pt, Pt)) -> Core {
    Core::new(CoreKind::Seg(a, b), 0.0)
}

/// The filled area of `s`.
fn core_of_shapes(s: &Shapes) -> Core {
    let rings = s
        .iter()
        .flatten()
        .map(|r| r.iter().map(|p| boolean::pt(*p)).collect());
    Core::new(CoreKind::Area(rings.collect()), 0.0)
}

fn box_ring(b: BBox) -> Vec<boolean::IP> {
    [
        b.min,
        Pt::new(b.max.x, b.min.y),
        b.max,
        Pt::new(b.min.x, b.max.y),
    ]
    .map(boolean::ip)
    .to_vec()
}
