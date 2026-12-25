//! The board edge the clearance check measures to. RefEDA measures to the board regions of the file, not to the
//! outline of the board record: after a change of the outline alone its check still reported against the old region
//! (measured in 26.10.1). A board without regions – not from such a file, or its outline was edited since – has its
//! outline as the edge.
use crate::boolean::{self, Shapes, GRID};
use crate::check::short_of;
use crate::dist::{core_dist, core_witness, point_in_rings, Core, CoreKind};
use crate::index::ObjId;
use crate::model::{core_point, ring_of, EdgeChecker, CONTOUR_TOL, OUTLINE_SLITS};
use crate::shape::{Coord, Pt};
use tr_model::edge_clearance::EdgeGaps;
use tr_model::{Board, Contour};

/// Adjacent board regions of one board share their edge, each with its own rounded corners: gaps and overlaps up to
/// twice this (60 nm) between two regions are closed, so the shared edge is no board edge. RefEDA reports nothing at
/// a gap of 0.002 mil (50.8 nm) and takes one of 1 mil as a board edge (measured in 26.10.1).
const SEAM: Coord = 30 * GRID;

/// One edge of the board: its whole outside (one closed line, more with holes or separate parts) or one cut-out.
pub(crate) struct BoardEdge {
    /// [`crate::model::OUTLINE_ID`] or the id of the cut-out.
    pub(crate) id: ObjId,
    pub(crate) rings: Vec<Vec<Pt>>,
    /// The closed line of every ring.
    lines: Vec<Core>,
    /// How far flattened arcs may be off.
    pub(crate) slack: Coord,
}

impl BoardEdge {
    /// `None` when no ring is left that encloses anything.
    pub(crate) fn new(id: ObjId, rings: Vec<Vec<Pt>>, slack: Coord) -> Option<BoardEdge> {
        let rings: Vec<Vec<Pt>> = rings.into_iter().filter(|r| r.len() >= 3).collect();
        let closed = |r: &Vec<Pt>| {
            let line = r.iter().chain(r.first()).copied().collect();
            Core::new(CoreKind::Polyline(line), 0.0)
        };
        let lines: Vec<Core> = rings.iter().map(closed).collect();
        (!rings.is_empty()).then_some(BoardEdge {
            id,
            rings,
            lines,
            slack,
        })
    }

    pub(crate) fn contains(&self, p: Pt) -> bool {
        point_in_rings(p, &self.rings)
    }

    /// The closed line nearest to `c` and its distance.
    pub(crate) fn nearest(&self, c: &Core) -> (f64, &Core) {
        let first = (core_dist(c, &self.lines[0]), &self.lines[0]);
        self.lines[1..].iter().fold(first, |best, line| {
            let d = core_dist(c, line);
            if d < best.0 {
                (d, line)
            } else {
                best
            }
        })
    }
}

/// An edge of the board something is too close to.
pub struct ShortEdge {
    /// [`crate::model::OUTLINE_ID`] or the id of the cut-out.
    pub edge: ObjId,
    /// 0 for what crosses the edge or lies outside the board or in a cut-out.
    pub actual: f64,
    pub required: Coord,
    pub at: Pt,
}

impl EdgeChecker {
    /// Is `id` one of the cut-outs?
    pub fn is_edge(&self, id: ObjId) -> bool {
        self.edges.iter().any(|e| e.id == id)
    }

    /// The edges `c` is closer to than `need`, on the wrong side of, or across. `slack` = how far the gap may be
    /// short of the limit. The gap of `text` is measured from the centre line of its strokes less their whole
    /// width, not half of it, as RefEDA does (measured: 24 mil reported where 27 are free).
    pub fn short_edges(
        &self,
        c: &Core,
        text: bool,
        need: EdgeGaps,
        slack: impl Fn() -> Coord,
    ) -> Vec<ShortEdge> {
        use rstar::AABB;
        let ink = if text { c.r } else { 0.0 };
        let bb = c.bbox().inflate(need.max() + ink.ceil() as Coord);
        let env = AABB::from_corners(
            [bb.min.x as f64, bb.min.y as f64],
            [bb.max.x as f64, bb.max.y as f64],
        );
        let near: std::collections::BTreeSet<usize> = self
            .tree
            .locate_in_envelope_intersecting(env)
            .map(|s| s.data as usize)
            .collect();
        let rep = core_point(c);
        let mut out = Vec::new();
        for (k, edge) in self.edges.iter().enumerate() {
            let is_outline = Some(k) == self.outline_k;
            let limit = if is_outline {
                need.outline
            } else {
                need.cutout
            };
            let Some(required) = limit else { continue };
            let mut short = |actual: f64, at: Pt| {
                out.push(ShortEdge {
                    edge: edge.id,
                    actual,
                    required,
                    at,
                })
            };
            let wrong_side = edge.contains(rep) != is_outline;
            if !near.contains(&k) {
                // no edge within reach: entirely inside or outside this contour
                if wrong_side {
                    short(0.0, rep);
                }
                continue;
            }
            let (distance, line) = edge.nearest(c);
            let gap = distance - c.r;
            // copper crossing the outline / sitting in a cut-out counts as 0
            if gap <= 0.0 || wrong_side {
                short(0.0, core_witness(c, line));
            } else if short_of(gap - ink, required, slack() + edge.slack) {
                short((gap - ink).max(0.0), core_witness(c, line));
            }
        }
        out
    }
}

/// The outside of the board as rings (even-odd) and how far their flattened arcs may be off.
pub(crate) fn outside(b: &Board) -> (Vec<Vec<Pt>>, Coord) {
    let ring = |c: &Contour| {
        let ring = ring_of(c, CONTOUR_TOL);
        // the outline's zero-width slits are no board edge when pours ignore them (RefEDA probe P3 outline half,
        // run 59)
        if OUTLINE_SLITS {
            ring
        } else {
            boolean::drop_ring_spikes(&ring)
        }
    };
    let slack = |c: &Contour| if c.has_arcs() { CONTOUR_TOL } else { 0 };
    let outline = || (vec![ring(b.outline())], slack(b.outline()));
    let regions = &b.shape().regions;
    let rings: Vec<Vec<Pt>> = regions.iter().map(ring).collect();
    // regions that cannot be the board (one without area) leave the outline: an edge that is gone reports nothing
    if rings.is_empty() || rings.iter().any(|r| boolean::ring_is_flat(r)) {
        return outline();
    }
    let slack = regions.iter().map(slack).max().unwrap_or(0);
    if rings.len() == 1 {
        return (rings, slack);
    }
    match joined(&rings) {
        Some(rings) if !rings.is_empty() => (rings, slack),
        _ => outline(),
    }
}

/// The union of the board regions, computed about their middle: a board may lie anywhere on the sheet. `None` when
/// they span more than the overlay can hold (over a metre; the reader of a file reports that).
fn joined(rings: &[Vec<Pt>]) -> Option<Vec<Vec<Pt>>> {
    let limit = (1i64 << 29) * GRID;
    let middle = |of: fn(&Pt) -> Coord| -> Option<Coord> {
        let (lo, hi) = (
            rings.iter().flatten().map(of).min()?,
            rings.iter().flatten().map(of).max()?,
        );
        // on the grid, so the shift moves no corner
        Some((lo + (hi - lo) / 2) / GRID * GRID)
    };
    let (mx, my) = (middle(|p| p.x)?, middle(|p| p.y)?);
    let near = |p: &Pt| Pt::new(p.x - mx, p.y - my);
    let fits = |p: Pt| p.x.abs() < limit && p.y.abs() < limit;
    if !rings.iter().flatten().map(near).all(fits) {
        return None;
    }
    let area = |r: &Vec<Pt>| -> Shapes {
        boolean::normalize(vec![vec![r.iter().map(|p| boolean::ip(near(p))).collect()]])
    };
    let areas: Vec<Shapes> = rings.iter().map(area).collect();
    let all = boolean::union_all(areas.iter());
    let miter = || boolean::Join::Miter(0.5);
    let closed = boolean::offset(&boolean::offset(&all, SEAM, miter()), -SEAM, miter());
    let back = |ring: &Vec<boolean::IP>| {
        let far = |p: Pt| Pt::new(p.x + mx, p.y + my);
        ring.iter().map(|p| far(boolean::pt(*p))).collect()
    };
    Some(closed.iter().flatten().map(back).collect())
}
