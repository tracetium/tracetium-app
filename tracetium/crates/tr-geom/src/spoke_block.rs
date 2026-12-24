//! Which spokes of a thermal relief stand. A spoke is whole or it is not there (Q-449, measured in RefEDA on 96 lands):
//! the pour never narrows one. It stands when
//!
//! * nothing the pour keeps clear of reaches into it, from the land to the outer edge of the gap, and
//! * the copper it joins behind the gap is still there after the neck removal. The edge of the zone counts like a
//!   clearance there.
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
/// Depth of the strip behind the gap that has to be copper.
const LANDING: Coord = 2 * UM;
/// Part of that strip that may be missing. A removed neck takes all of it; the neck removal also cuts the tip where a
/// clearance meets a round gap at a sharp angle, which is no reason to drop the spoke.
const LANDING_LOSS: f64 = 0.5;

/// Longest spoke, corner to corner in its gap, that is judged: a spoke through a corner of the relief is shorter. A
/// longer one (it runs along the edge of a custom land) is left as it is, which bounds how far an edit is felt.
fn longest_spoke(gap: Coord, spoke_hw: Coord) -> Coord {
    gap.saturating_mul(3) / 2 + spoke_hw.saturating_mul(3) + LANDING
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
    /// The hole of a text box, which has square corners.
    text: Option<Shapes>,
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
        let relief = pad.bbox().inflate(gap + gap / 2 + LANDING + 2 * o.tol);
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
        let ring = boolean::difference(&closed, &boolean::to_polys(pad, o.tol, false));
        let landing = relief_ring(pad, gap + LANDING, o.tol, true, o.relief_shape);
        let landing = boolean::difference(&landing, &closed);
        let longest = longest_spoke(gap, spoke_hw) as f64;
        lines
            .into_iter()
            .filter(|line| {
                let channel = spoke_channel(pad, gap, spoke_hw - TOUCH, *line, o.relief_shape);
                let channel = vec![vec![channel]];
                let spoke = boolean::intersection(&ring, &channel);
                let strip = boolean::intersection(&landing, &channel);
                let Some(bb) = bbox_of(spoke.iter().chain(&strip)) else {
                    return true;
                };
                let size = ((bb.max.x - bb.min.x) as f64).hypot((bb.max.y - bb.min.y) as f64);
                if strip.is_empty() || size > longest {
                    return true;
                }
                !self.reached(&spoke, &near, &edges)
                    && self.lands(&closed, &strip, &near, &edges, around)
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
        match &k.text {
            Some(t) => t.clone(),
            None => obstacle(k.part, k.cl, self.opts.tol, bb.inflate(k.cl + 10 * UM)),
        }
    }

    /// Is `strip` copper once the necks are gone?
    fn lands(
        &self,
        closed: &Shapes,
        strip: &Shapes,
        near: &[Kept],
        edges: &[(Pt, Pt)],
        around: Coord,
    ) -> bool {
        let o = self.opts;
        let core = core_of_shapes(strip);
        // free of everything by the neck limit: the strip is wide enough
        let free = (o.min_width + 2 * o.tol) as f64;
        let near_edge = edges
            .iter()
            .any(|e| core_dist_below(&core, &edge_core(e), free).is_some());
        if !near_edge
            && !near
                .iter()
                .any(|k| core_dist_below(&core, &k.core, k.cl as f64 + k.core.r + free).is_some())
        {
            return true;
        }
        let Some(bb) = bbox_of(strip.iter()) else {
            return true;
        };
        let bb = bb.inflate(around);
        let mut copper = vec![vec![box_ring(bb)]];
        if edges
            .iter()
            .any(|(p, q)| BBox::of_points(&[*p, *q]).intersects(&bb))
        {
            copper = boolean::intersection(self.zone, &copper);
        }
        let mut clips = closed.clone();
        for k in near {
            if k.core.bbox().inflate(k.cl).intersects(&bb) {
                clips.extend(self.clip(k, bb));
            }
        }
        copper = boolean::difference(&copper, &clips);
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
        boolean::area(&boolean::difference(strip, &copper)) <= LANDING_LOSS * boolean::area(strip)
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
                let text = kept_text(obj, part, cl, self.net);
                let (core, cl) = match &text {
                    Some(t) => (Cow::Owned(core_of_shapes(t)), 0),
                    None => (Cow::Borrowed(&part.core), cl),
                };
                let reaches = core.bbox().inflate(cl).intersects(&bb);
                reaches.then_some(Kept {
                    core,
                    cl,
                    part,
                    text,
                })
            })
            .collect()
    }
}

fn bbox_of<'a>(shapes: impl Iterator<Item = &'a Vec<Vec<boolean::IP>>>) -> Option<BBox> {
    shapes
        .flatten()
        .flatten()
        .map(|p| BBox::of_points(&[boolean::pt(*p)]))
        .reduce(BBox::union)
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
