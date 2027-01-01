//! Distance / containment / intersection between any two shapes.
//!
//! Every shape is decomposed into a *core* (point, segment, polyline or filled
//! polygon) plus a non-negative radius (Minkowski sum with a disc). Then
//! `dist(A, B) = max(0, dist(core_a, core_b) - r_a - r_b)`, which is exact for
//! circles, capsules, rounded rectangles, sharp/chamfered rectangles, octagons,
//! polygons and arcs. Arcs have an exact circular-arc core ([`ArcG`]): point,
//! segment and arc distances to it are closed-form over a complete candidate
//! set (end points, the foot on the line through the centre, intersections),
//! evaluated in f64 (error far below 1 unit). Only the violation *location*
//! (witness) of an arc uses a fine polyline.

use crate::shape::*;
use std::cmp::Ordering;
use std::sync::Arc;

/// Areas with more edges than this get an edge R-tree (pour fills, planes,
/// large regions), making distance and point-in tests ~O(log n + k).
pub const EDGE_INDEX_MIN: usize = 64;

/// Uniform-grid bucket index over the edges of an area core (or one long
/// polyline). Built in O(n) (count, prefix sum, fill – no sorting), which
/// matters because pour fills are rebuilt on every edit; an R-tree bulk load
/// of the same ~25k edges cost ~5 ms, the grid ~0.5 ms. Each edge is listed
/// in every cell its bbox overlaps; queries report each edge once.
#[derive(Clone)]
pub struct EdgeGrid {
    /// Grid origin and cell size (model units).
    org: Pt,
    cs: Coord,
    nx: usize,
    ny: usize,
    /// CSR: edges of cell c = `items[start[c]..start[c + 1]]`.
    start: Vec<u32>,
    items: Vec<u32>,
    /// Per edge: bbox and (ring, index).
    edges: Vec<(BBox, u32, u32)>,
}

impl std::fmt::Debug for EdgeGrid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "EdgeGrid({} edges, {}x{} cells)",
            self.edges.len(),
            self.nx,
            self.ny
        )
    }
}

impl EdgeGrid {
    /// `closed`: rings (last vertex connects to the first) or one open polyline.
    fn build(rings: &[Vec<Pt>], closed: bool) -> Self {
        let mut edges = Vec::with_capacity(rings.iter().map(|r| r.len()).sum());
        for (ri, ring) in rings.iter().enumerate() {
            let n = ring.len();
            let m = if closed { n } else { n.saturating_sub(1) };
            for i in 0..m {
                let (p, q) = (ring[i], ring[if i + 1 == n { 0 } else { i + 1 }]);
                let b = BBox {
                    min: Pt::new(p.x.min(q.x), p.y.min(q.y)),
                    max: Pt::new(p.x.max(q.x), p.y.max(q.y)),
                };
                edges.push((b, ri as u32, i as u32));
            }
        }
        let n = edges.len().max(1);
        let bb = edges
            .iter()
            .map(|e| e.0)
            .reduce(|a, b| a.union(b))
            .unwrap_or(BBox {
                min: Pt::new(0, 0),
                max: Pt::new(0, 0),
            });
        let (wide, high) = (
            bb.max.x.abs_diff(bb.min.x).max(1),
            bb.max.y.abs_diff(bb.min.y).max(1),
        );
        let (w, h) = (wide as f64, high as f64);
        // ~2 edges per cell on average
        let cells = (n as f64 / 2.0).max(1.0);
        let cs = ((w * h / cells).sqrt().ceil() as Coord)
            .max(1)
            .max((w.max(h) / 4096.0).ceil() as Coord);
        let nx = (wide / cs as u64 + 1) as usize;
        let ny = (high / cs as u64 + 1) as usize;
        let mut ix = EdgeGrid {
            org: bb.min,
            cs,
            nx,
            ny,
            start: vec![0; nx * ny + 1],
            items: Vec::new(),
            edges,
        };
        // cell ranges once (two passes over them: count, then place)
        let ranges: Vec<(u32, u32, u32, u32)> = ix
            .edges
            .iter()
            .map(|e| {
                let (x0, y0, x1, y1) = ix.range(e.0);
                (x0 as u32, y0 as u32, x1 as u32, y1 as u32)
            })
            .collect();
        for &(x0, y0, x1, y1) in &ranges {
            for y in y0 as usize..=y1 as usize {
                for x in x0 as usize..=x1 as usize {
                    ix.start[y * nx + x + 1] += 1;
                }
            }
        }
        for c in 0..nx * ny {
            ix.start[c + 1] += ix.start[c];
        }
        let mut fill = ix.start.clone();
        ix.items = vec![0; ix.start[nx * ny] as usize];
        for (k, &(x0, y0, x1, y1)) in ranges.iter().enumerate() {
            for y in y0 as usize..=y1 as usize {
                for x in x0 as usize..=x1 as usize {
                    let c = y * nx + x;
                    ix.items[fill[c] as usize] = k as u32;
                    fill[c] += 1;
                }
            }
        }
        ix
    }

    #[inline]
    fn cell(&self, v: Coord, o: Coord, n: usize) -> usize {
        if v <= o {
            return 0;
        }
        (v.abs_diff(o) / self.cs as u64).min(n as u64 - 1) as usize
    }

    /// Cell range (inclusive) covered by a bbox, clamped to the grid.
    #[inline]
    fn range(&self, b: BBox) -> (usize, usize, usize, usize) {
        (
            self.cell(b.min.x, self.org.x, self.nx),
            self.cell(b.min.y, self.org.y, self.ny),
            self.cell(b.max.x, self.org.x, self.nx),
            self.cell(b.max.y, self.org.y, self.ny),
        )
    }

    /// Every edge whose bbox meets `q`, once: `f(ring, index)`.
    fn locate(&self, q: BBox, mut f: impl FnMut(u32, u32)) {
        let end = |o: Coord, n: usize| {
            let v = o as i128 + self.cs as i128 * n as i128;
            v.min(Coord::MAX as i128) as Coord
        };
        let gb = BBox {
            min: self.org,
            max: Pt::new(end(self.org.x, self.nx), end(self.org.y, self.ny)),
        };
        if !q.intersects(&gb) {
            return;
        }
        let (x0, y0, x1, y1) = self.range(q);
        for y in y0..=y1 {
            for x in x0..=x1 {
                let c = y * self.nx + x;
                for &k in &self.items[self.start[c] as usize..self.start[c + 1] as usize] {
                    let (eb, ri, i) = self.edges[k as usize];
                    if !eb.intersects(&q) {
                        continue;
                    }
                    // report in the first cell of (edge bbox ∩ query) only
                    let fx = self.cell(eb.min.x.max(q.min.x), self.org.x, self.nx);
                    let fy = self.cell(eb.min.y.max(q.min.y), self.org.y, self.ny);
                    if fx == x && fy == y {
                        f(ri, i);
                    }
                }
            }
        }
    }

    /// Minimum of `d2(ring, index)` over all edges, searching cells in rings
    /// of growing Chebyshev distance around `p` until no closer edge can exist
    /// (`d2` must be the squared distance from `p` to that edge).
    /// `best`: start bound (infinity, or the minimum found elsewhere).
    fn nearest2(&self, p: Pt, best: f64, mut d2: impl FnMut(u32, u32) -> f64) -> f64 {
        // the projection q of p onto the grid box: |p - x| >= |q - x| for x in the grid
        let cx = self.cell(p.x, self.org.x, self.nx) as isize;
        let cy = self.cell(p.y, self.org.y, self.ny) as isize;
        let mut best = best;
        let kmax = self.nx.max(self.ny) as isize;
        for k in 0..=kmax {
            let lb = ((k - 1).max(0) as f64) * self.cs as f64;
            if lb * lb > best {
                break;
            }
            let (ylo, yhi) = ((cy - k).max(0), (cy + k).min(self.ny as isize - 1));
            for y in ylo..=yhi {
                let edge_row = y == cy - k || y == cy + k;
                let xs: &mut dyn Iterator<Item = isize> = if edge_row {
                    &mut ((cx - k).max(0)..=(cx + k).min(self.nx as isize - 1))
                } else {
                    &mut [cx - k, cx + k].into_iter()
                };
                for x in xs {
                    if x < 0 || x >= self.nx as isize || (k > 0 && !edge_row && x == cx) {
                        continue;
                    }
                    let c = y as usize * self.nx + x as usize;
                    for &e in &self.items[self.start[c] as usize..self.start[c + 1] as usize] {
                        let (_, ri, i) = self.edges[e as usize];
                        let d = d2(ri, i);
                        if d < best {
                            best = d;
                        }
                    }
                }
            }
        }
        best
    }
}

/// One chunk of a [`EdgeIndex::Chunked`] index: rings
/// `ring0 .. ring0 + n` of the area, their bbox (`None` = no rings) and grid.
#[derive(Clone, Debug)]
pub struct Chunk {
    ring0: u32,
    n: u32,
    bb: Option<BBox>,
    grid: Option<Arc<EdgeGrid>>,
}

impl Chunk {
    fn build(ring0: u32, rings: &[Vec<Pt>]) -> Self {
        let bb = rings
            .iter()
            .filter(|r| !r.is_empty())
            .map(|r| BBox::of_points(r))
            .reduce(|a, b| a.union(b));
        let grid = bb.map(|_| Arc::new(EdgeGrid::build(rings, true)));
        Chunk {
            ring0,
            n: rings.len() as u32,
            bb,
            grid,
        }
    }
}

/// Edge index of an area core: one grid over all edges, or – for a tiled
/// pour fill (DESIGN.md §6s) – one grid per chunk (tile) of consecutive
/// rings, so that re-pouring a few tiles rebuilds only their grids
/// ([`Core::splice_chunks`]). Both report the same edges and the same
/// nearest distances; only the order in which edges are visited differs.
#[derive(Clone, Debug)]
pub enum EdgeIndex {
    Grid(EdgeGrid),
    Chunked(Vec<Chunk>),
}

impl EdgeIndex {
    fn build(rings: &[Vec<Pt>], closed: bool) -> Self {
        EdgeIndex::Grid(EdgeGrid::build(rings, closed))
    }

    fn locate(&self, q: BBox, mut f: impl FnMut(u32, u32)) {
        match self {
            EdgeIndex::Grid(g) => g.locate(q, f),
            EdgeIndex::Chunked(cs) => {
                for c in cs {
                    let (Some(bb), Some(g)) = (c.bb, &c.grid) else {
                        continue;
                    };
                    if bb.intersects(&q) {
                        g.locate(q, |ri, i| f(ri + c.ring0, i));
                    }
                }
            }
        }
    }

    fn nearest2(&self, p: Pt, mut d2: impl FnMut(u32, u32) -> f64) -> f64 {
        match self {
            EdgeIndex::Grid(g) => g.nearest2(p, f64::INFINITY, d2),
            EdgeIndex::Chunked(cs) => {
                // chunks by distance of their bbox from p; stop at the first
                // chunk that cannot hold a closer edge
                let mut order: Vec<(f64, usize)> = cs
                    .iter()
                    .enumerate()
                    .filter_map(|(k, c)| {
                        let bb = c.bb?;
                        let gap = |lo: Coord, hi: Coord, v: Coord| {
                            lo.saturating_sub(v).max(v.saturating_sub(hi)).max(0) as f64
                        };
                        let dx = gap(bb.min.x, bb.max.x, p.x);
                        let dy = gap(bb.min.y, bb.max.y, p.y);
                        Some((dx * dx + dy * dy, k))
                    })
                    .collect();
                order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                let mut best = f64::INFINITY;
                for (lb, k) in order {
                    if lb > best {
                        break;
                    }
                    let c = &cs[k];
                    let g = c.grid.as_ref().expect("chunk with a bbox has a grid");
                    best = g.nearest2(p, best, |ri, i| d2(ri + c.ring0, i));
                }
                best
            }
        }
    }
}

/// Identity of the copper of a chunk or of a whole indexed area: the edge
/// index is built anew whenever the rings change, and holding it keeps its
/// address from being used again.
#[derive(Clone, Debug)]
pub(crate) enum ChunkKey {
    Tile(Arc<EdgeGrid>),
    Whole(Arc<EdgeIndex>),
}

impl ChunkKey {
    pub fn same(&self, o: &ChunkKey) -> bool {
        match (self, o) {
            (ChunkKey::Tile(a), ChunkKey::Tile(b)) => Arc::ptr_eq(a, b),
            (ChunkKey::Whole(a), ChunkKey::Whole(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// First ring, number of rings, bbox and identity of a chunk.
pub(crate) type ChunkSpan = (u32, u32, Option<BBox>, Option<ChunkKey>);

/// Circular arc core: centre, radius, start angle and CCW sweep (radians,
/// 0 < sweep <= 2π), plus a fine polyline used for witness locations only.
#[derive(Clone, Debug)]
pub struct ArcG {
    pub c: Pt,
    pub r: f64,
    pub a0: f64,
    pub sw: f64,
    pub poly: Vec<Pt>,
}

const TAU: f64 = std::f64::consts::TAU;

impl ArcG {
    pub fn new(c: Pt, radius: Coord, start_deg: f64, sweep_deg: f64, tol: Coord) -> Self {
        let (mut a0, mut sw) = (start_deg.to_radians(), sweep_deg.to_radians());
        if sw < 0.0 {
            a0 += sw;
            sw = -sw;
        }
        let sw = sw.min(TAU);
        let a0 = a0.rem_euclid(TAU);
        let n = segments_for(radius as f64, tol as f64, sw);
        let poly = (0..=n)
            .map(|i| {
                let a = a0 + sw * i as f64 / n as f64;
                Pt::new(
                    c.x.saturating_add((radius as f64 * a.cos()).round() as Coord),
                    c.y.saturating_add((radius as f64 * a.sin()).round() as Coord),
                )
            })
            .collect();
        ArcG {
            c,
            r: radius as f64,
            a0,
            sw,
            poly,
        }
    }

    /// Angle (any value) lies on the arc.
    #[inline]
    pub fn has_angle(&self, th: f64) -> bool {
        self.sw >= TAU || (th - self.a0).rem_euclid(TAU) <= self.sw
    }

    #[inline]
    fn at(&self, th: f64) -> (f64, f64) {
        (
            self.c.x as f64 + self.r * th.cos(),
            self.c.y as f64 + self.r * th.sin(),
        )
    }

    pub fn ends(&self) -> [(f64, f64); 2] {
        [self.at(self.a0), self.at(self.a0 + self.sw)]
    }

    /// Exact bbox (end points and the axis extremes the arc passes), rounded outwards.
    pub fn bbox(&self) -> BBox {
        let mut pts: Vec<(f64, f64)> = self.ends().to_vec();
        for k in 0..4 {
            let th = k as f64 * std::f64::consts::FRAC_PI_2;
            if self.has_angle(th) {
                pts.push(self.at(th));
            }
        }
        let (mut lo, mut hi) = (
            (f64::INFINITY, f64::INFINITY),
            (f64::NEG_INFINITY, f64::NEG_INFINITY),
        );
        for (x, y) in pts {
            lo = (lo.0.min(x), lo.1.min(y));
            hi = (hi.0.max(x), hi.1.max(y));
        }
        BBox {
            min: Pt::new(lo.0.floor() as Coord, lo.1.floor() as Coord),
            max: Pt::new(hi.0.ceil() as Coord, hi.1.ceil() as Coord),
        }
    }
}

#[inline]
fn d2f(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)
}

/// Squared distance from a point to an arc (centreline).
pub fn pt_arc_d2(p: (f64, f64), a: &ArcG) -> f64 {
    let (dx, dy) = (p.0 - a.c.x as f64, p.1 - a.c.y as f64);
    let l = dx.hypot(dy);
    if l > 0.0 && a.has_angle(dy.atan2(dx)) {
        return (l - a.r).powi(2);
    }
    if l == 0.0 {
        return a.r * a.r;
    }
    let [e0, e1] = a.ends();
    d2f(p, e0).min(d2f(p, e1))
}

/// Squared distance from point to segment, f64 inputs.
fn pt_seg_d2f(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    let t = if l2 == 0.0 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0)
    };
    d2f(p, (a.0 + t * dx, a.1 + t * dy))
}

/// Squared distance between a segment and an arc. Candidates: segment ends to
/// the arc, arc ends to the segment, segment ∩ circle on the arc (0), and the
/// foot F of the centre on the segment paired with the circle points on the
/// line CF (the only interior–interior critical pairs).
pub fn seg_arc_d2(p: Pt, q: Pt, a: &ArcG) -> f64 {
    let (pf, qf) = (p.f(), q.f());
    let mut best = pt_arc_d2(pf, a).min(pt_arc_d2(qf, a));
    for e in a.ends() {
        best = best.min(pt_seg_d2f(e, pf, qf));
    }
    if best == 0.0 {
        return 0.0;
    }
    let c = (a.c.x as f64, a.c.y as f64);
    let (dx, dy) = (qf.0 - pf.0, qf.1 - pf.1);
    let l2 = dx * dx + dy * dy;
    if l2 > 0.0 {
        // foot of the centre
        let t = ((c.0 - pf.0) * dx + (c.1 - pf.1) * dy) / l2;
        if (0.0..=1.0).contains(&t) {
            let f = (pf.0 + t * dx, pf.1 + t * dy);
            let (fx, fy) = (f.0 - c.0, f.1 - c.1);
            if fx != 0.0 || fy != 0.0 {
                let th = fy.atan2(fx);
                for th in [th, th + std::f64::consts::PI] {
                    if a.has_angle(th) {
                        best = best.min(d2f(f, a.at(th)));
                    }
                }
            }
        }
        // intersections with the circle: |p + t d - c|^2 = r^2
        let (ox, oy) = (pf.0 - c.0, pf.1 - c.1);
        let bq = ox * dx + oy * dy;
        let cq = ox * ox + oy * oy - a.r * a.r;
        let disc = bq * bq - l2 * cq;
        if disc >= 0.0 {
            let sq = disc.sqrt();
            for t in [(-bq - sq) / l2, (-bq + sq) / l2] {
                if (0.0..=1.0).contains(&t) {
                    let (x, y) = (ox + t * dx, oy + t * dy);
                    if a.has_angle(y.atan2(x)) {
                        return 0.0;
                    }
                }
            }
        }
    }
    best
}

/// Squared distance between two arcs. Candidates: ends to the other arc,
/// circle intersections on both arcs (0), the points of both circles on the
/// line of centres (interior–interior critical pairs), concentric overlap.
pub fn arc_arc_d2(a: &ArcG, b: &ArcG) -> f64 {
    let mut best = f64::INFINITY;
    for e in a.ends() {
        best = best.min(pt_arc_d2(e, b));
    }
    for e in b.ends() {
        best = best.min(pt_arc_d2(e, a));
    }
    if best == 0.0 {
        return 0.0;
    }
    let (ca, cb) = ((a.c.x as f64, a.c.y as f64), (b.c.x as f64, b.c.y as f64));
    let (dx, dy) = (cb.0 - ca.0, cb.1 - ca.1);
    let d = dx.hypot(dy);
    if d == 0.0 {
        // concentric: radial gap wherever the angle ranges overlap
        let overlap = a.has_angle(b.a0) || b.has_angle(a.a0);
        if overlap {
            best = best.min((a.r - b.r).powi(2));
        }
        return best;
    }
    let th = dy.atan2(dx);
    for ta in [th, th + std::f64::consts::PI] {
        if !a.has_angle(ta) {
            continue;
        }
        for tb in [th, th + std::f64::consts::PI] {
            if b.has_angle(tb) {
                best = best.min(d2f(a.at(ta), b.at(tb)));
            }
        }
    }
    // circle intersections
    if d <= a.r + b.r && d >= (a.r - b.r).abs() {
        let x = (d * d + a.r * a.r - b.r * b.r) / (2.0 * d);
        let h = (a.r * a.r - x * x).max(0.0).sqrt();
        let (ux, uy) = (dx / d, dy / d);
        for s in [-1.0, 1.0] {
            let p = (ca.0 + x * ux - s * h * uy, ca.1 + x * uy + s * h * ux);
            let (pa, pb) = (
                (p.1 - ca.1).atan2(p.0 - ca.0),
                (p.1 - cb.1).atan2(p.0 - cb.0),
            );
            if a.has_angle(pa) && b.has_angle(pb) {
                return 0.0;
            }
        }
    }
    best
}

#[derive(Clone, Debug)]
pub enum CoreKind {
    Point(Pt),
    Seg(Pt, Pt),
    Polyline(Vec<Pt>),
    /// Exact circular arc (centreline).
    Arc(ArcG),
    /// Filled region with even-odd rings (outer first).
    Area(Vec<Vec<Pt>>),
}

#[derive(Clone, Debug)]
pub struct Core {
    pub kind: CoreKind,
    pub r: f64,
    /// Edge index for large areas (see [`EDGE_INDEX_MIN`]).
    pub edges: Option<Arc<EdgeIndex>>,
    /// Bbox of the core geometry (without `r`), cached.
    cbb: BBox,
}

impl Core {
    pub fn new(kind: CoreKind, r: f64) -> Self {
        let edges = match &kind {
            CoreKind::Area(rings)
                if rings.iter().map(|r| r.len()).sum::<usize>() > EDGE_INDEX_MIN =>
            {
                Some(Arc::new(EdgeIndex::build(rings, true)))
            }
            CoreKind::Polyline(v) if v.len() > EDGE_INDEX_MIN => {
                Some(Arc::new(EdgeIndex::build(std::slice::from_ref(v), false)))
            }
            _ => None,
        };
        let cbb = match &kind {
            CoreKind::Point(p) => BBox { min: *p, max: *p },
            CoreKind::Seg(a, b) => BBox::of_points(&[*a, *b]),
            CoreKind::Polyline(v) => BBox::of_points(v),
            CoreKind::Arc(a) => a.bbox(),
            // all rings: a pour fill may hold several outer rings (even-odd)
            // (an area without a corner, from a damaged file, has no edge and no inside: any box will do)
            CoreKind::Area(rings) => BBox::of_rings(rings),
        };
        Core {
            kind,
            r,
            edges,
            cbb,
        }
    }

    /// Area core over rings given in chunks (one per pour tile, DESIGN.md
    /// §6s): the rings are the chunks' rings in order, the edge index is
    /// [`EdgeIndex::Chunked`]. `None` when there is no ring at all.
    pub fn area_chunked(chunks: Vec<Vec<Vec<Pt>>>) -> Option<Self> {
        let mut rings = Vec::with_capacity(chunks.iter().map(|c| c.len()).sum());
        let mut cs = Vec::with_capacity(chunks.len());
        for c in chunks {
            cs.push(Chunk::build(rings.len() as u32, &c));
            rings.extend(c);
        }
        let cbb = cs.iter().filter_map(|c| c.bb).reduce(|a, b| a.union(b))?;
        Some(Core {
            kind: CoreKind::Area(rings),
            r: 0.0,
            edges: Some(Arc::new(EdgeIndex::Chunked(cs))),
            cbb,
        })
    }

    /// Ring ranges `(first ring, count)` of the chunks of a chunked area
    /// core (`None` for any other core).
    pub fn chunk_ranges(&self) -> Option<Vec<(usize, usize)>> {
        match (&self.kind, self.edges.as_deref()) {
            (CoreKind::Area(_), Some(EdgeIndex::Chunked(cs))) => Some(
                cs.iter()
                    .map(|c| (c.ring0 as usize, c.n as usize))
                    .collect(),
            ),
            _ => None,
        }
    }

    /// Replace the rings of some chunks of a chunked area core (`changes`:
    /// chunk index → its new rings; indices distinct and in range) and
    /// rebuild only their grids. `false` (nothing changed) when this is not
    /// a chunked area, an index is out of range, or no ring with a corner would be left.
    pub fn splice_chunks(&mut self, mut changes: Vec<(usize, Vec<Vec<Pt>>)>) -> bool {
        let Some(ranges) = self.chunk_ranges() else {
            return false;
        };
        if changes.iter().any(|(k, _)| *k >= ranges.len()) {
            return false;
        }
        let Some(EdgeIndex::Chunked(old)) = self.edges.as_deref() else {
            return false;
        };
        let kept = |(k, c): (usize, &Chunk)| c.bb.is_some() && !changes.iter().any(|x| x.0 == k);
        let new_ring = changes.iter().any(|(_, r)| r.iter().any(|r| !r.is_empty()));
        if !new_ring && !old.iter().enumerate().any(kept) {
            return false;
        }
        changes.sort_by_key(|c| std::cmp::Reverse(c.0));
        let CoreKind::Area(rings) = &mut self.kind else {
            unreachable!()
        };
        let Some(EdgeIndex::Chunked(cs)) = self.edges.as_mut().map(Arc::make_mut) else {
            unreachable!()
        };
        // back to front: earlier ring offsets stay valid while splicing
        for (k, new) in changes {
            let (r0, n) = ranges[k];
            cs[k] = Chunk::build(r0 as u32, &new);
            rings.splice(r0..r0 + n, new);
        }
        let mut r0 = 0u32;
        for c in cs.iter_mut() {
            c.ring0 = r0;
            r0 += c.n;
        }
        self.cbb = cs
            .iter()
            .filter_map(|c| c.bb)
            .reduce(|a, b| a.union(b))
            .expect("rings left");
        true
    }

    /// Chunks of a chunked area core: first ring, number of rings, bbox and
    /// the identity of their copper (`None` for any other core).
    pub(crate) fn chunk_keys(&self) -> Option<Vec<ChunkSpan>> {
        match self.edges.as_deref() {
            Some(EdgeIndex::Chunked(cs)) => Some(
                cs.iter()
                    .map(|c| (c.ring0, c.n, c.bb, c.grid.clone().map(ChunkKey::Tile)))
                    .collect(),
            ),
            _ => None,
        }
    }

    /// Identity of the copper of an indexed core.
    pub(crate) fn whole_key(&self) -> Option<ChunkKey> {
        self.edges.clone().map(ChunkKey::Whole)
    }

    /// Area edges whose bbox meets `b`, with their ring.
    pub(crate) fn edges_near(&self, b: BBox, mut f: impl FnMut(u32, Pt, Pt)) {
        let CoreKind::Area(rings) = &self.kind else {
            return;
        };
        if let Some(ix) = &self.edges {
            ix.locate(b, |ri, i| {
                let (p, q) = self.area_edge(ri, i);
                f(ri, p, q);
            });
            return;
        }
        for (ri, ring) in rings.iter().enumerate() {
            for i in 0..ring.len() {
                let (p, q) = (ring[i], ring[(i + 1) % ring.len()]);
                if BBox::of_points(&[p, q]).intersects(&b) {
                    f(ri as u32, p, q);
                }
            }
        }
    }

    fn n_edges(&self) -> usize {
        match &self.kind {
            CoreKind::Point(_) | CoreKind::Seg(..) => 1,
            CoreKind::Polyline(v) => v.len().saturating_sub(1).max(1),
            CoreKind::Arc(a) => a.poly.len().saturating_sub(1).max(1),
            CoreKind::Area(r) => r.iter().map(|x| x.len()).sum(),
        }
    }

    /// Edge (ring, i) of an indexed area or polyline core.
    #[inline]
    fn area_edge(&self, ri: u32, i: u32) -> (Pt, Pt) {
        let i = i as usize;
        match &self.kind {
            CoreKind::Area(rings) => {
                let ring = &rings[ri as usize];
                (ring[i], ring[(i + 1) % ring.len()])
            }
            CoreKind::Polyline(v) => (v[i], v[i + 1]),
            _ => unreachable!(),
        }
    }

    /// Edges whose bbox meets `b` (all edges when not indexed).
    pub(crate) fn edges_in(&self, b: BBox, mut f: impl FnMut(Pt, Pt)) {
        match &self.edges {
            Some(ix) => {
                ix.locate(b, |ri, i| {
                    let (p, q) = self.area_edge(ri, i);
                    f(p, q);
                });
            }
            None => self.for_each_edge(f),
        }
    }

    /// Bbox of the core geometry without the radius.
    pub fn core_bbox(&self) -> BBox {
        self.cbb
    }

    /// Even-odd point-in-area test (false for non-area cores). Indexed
    /// cores cast the ray towards the nearest bbox side (±x / ±y), so only
    /// the edges near that short ray are tested.
    pub fn area_contains(&self, p: Pt) -> bool {
        let mut inside = false;
        self.cast(p, |_| inside = !inside);
        inside
    }

    /// The ray behind [`Core::area_contains`]: calls `hit` with the ring of
    /// every area edge that a ray from `p` crosses.
    pub(crate) fn cast(&self, p: Pt, mut hit: impl FnMut(u32)) {
        let CoreKind::Area(rings) = &self.kind else {
            return;
        };
        let Some(ix) = &self.edges else {
            for (ri, ring) in rings.iter().enumerate() {
                let n = ring.len();
                for i in 0..n {
                    if crossing_right(p, ring[(i + 1) % n], ring[i]) {
                        hit(ri as u32);
                    }
                }
            }
            return;
        };
        let bb = self.core_bbox();
        if p.x < bb.min.x || p.x > bb.max.x || p.y < bb.min.y || p.y > bb.max.y {
            return;
        }
        // ray direction: 0 = +x, 1 = -x, 2 = +y, 3 = -y; map to the +x case (`!v` = -v - 1, defined for every value)
        let dists = [
            bb.max.x.abs_diff(p.x),
            p.x.abs_diff(bb.min.x),
            bb.max.y.abs_diff(p.y),
            p.y.abs_diff(bb.min.y),
        ];
        let dir = (0..4).min_by_key(|&i| (dists[i], i)).unwrap();
        let (seg, map): (BBox, fn(Pt) -> Pt) = match dir {
            0 => (
                BBox {
                    min: p,
                    max: Pt::new(bb.max.x, p.y),
                },
                |q| q,
            ),
            1 => (
                BBox {
                    min: Pt::new(bb.min.x, p.y),
                    max: p,
                },
                |q| Pt::new(!q.x, q.y),
            ),
            2 => (
                BBox {
                    min: p,
                    max: Pt::new(p.x, bb.max.y),
                },
                |q| Pt::new(q.y, q.x),
            ),
            _ => (
                BBox {
                    min: Pt::new(p.x, bb.min.y),
                    max: p,
                },
                |q| Pt::new(!q.y, q.x),
            ),
        };
        let mp = map(p);
        ix.locate(seg, |ri, i| {
            let (a, b) = self.area_edge(ri, i);
            if crossing_right(mp, map(a), map(b)) {
                hit(ri);
            }
        });
    }

    /// Upper bound of the core distance from point `p` to this (indexed) core's edges.
    pub fn point_dist2_ub(&self, p: Pt) -> f64 {
        let Some(ix) = &self.edges else {
            return f64::INFINITY;
        };
        ix.nearest2(p, |ri, i| {
            let (a, b) = self.area_edge(ri, i);
            pt_seg_dist2(p, a, b)
        })
    }

    pub fn bbox(&self) -> BBox {
        self.cbb.inflate(self.r.max(0.0).ceil() as Coord)
    }

    pub(crate) fn for_each_edge(&self, mut f: impl FnMut(Pt, Pt)) {
        match &self.kind {
            CoreKind::Point(p) => f(*p, *p),
            CoreKind::Seg(a, b) => f(*a, *b),
            // arcs: the witness polyline (distances use the exact arc)
            CoreKind::Polyline(v) | CoreKind::Arc(ArcG { poly: v, .. }) => {
                if v.len() == 1 {
                    f(v[0], v[0]);
                }
                for w in v.windows(2) {
                    f(w[0], w[1]);
                }
            }
            CoreKind::Area(rings) => {
                for ring in rings {
                    let n = ring.len();
                    for i in 0..n {
                        f(ring[i], ring[(i + 1) % n]);
                    }
                }
            }
        }
    }

    /// `None`: an area or a line without a corner.
    pub(crate) fn any_point(&self) -> Option<Pt> {
        Some(match &self.kind {
            CoreKind::Point(p) => *p,
            CoreKind::Seg(a, _) => *a,
            CoreKind::Polyline(v) => return v.first().copied(),
            CoreKind::Arc(a) => return a.poly.first().copied(),
            CoreKind::Area(r) => return r.iter().flatten().next().copied(),
        })
    }

    pub(crate) fn contains_point_of(&self, o: &Core) -> bool {
        o.any_point().is_some_and(|p| self.area_contains(p))
    }
}

fn rot(c: Pt, dx: f64, dy: f64, cs: f64, sn: f64) -> Pt {
    Pt::new(
        c.x.saturating_add((dx * cs - dy * sn).round() as Coord),
        c.y.saturating_add((dx * sn + dy * cs).round() as Coord),
    )
}

fn rect_ring(c: Pt, hx: f64, hy: f64, rot_deg: f64, chamfer: f64) -> Vec<Pt> {
    let (sn, cs) = rot_deg.to_radians().sin_cos();
    let local: Vec<(f64, f64)> = if chamfer <= 0.0 {
        vec![(-hx, -hy), (hx, -hy), (hx, hy), (-hx, hy)]
    } else {
        let k = chamfer;
        vec![
            (-hx + k, -hy),
            (hx - k, -hy),
            (hx, -hy + k),
            (hx, hy - k),
            (hx - k, hy),
            (-hx + k, hy),
            (-hx, hy - k),
            (-hx, -hy + k),
        ]
    };
    local
        .into_iter()
        .map(|(x, y)| rot(c, x, y, cs, sn))
        .collect()
}

/// Polyline approximation of an arc centreline plus its max deviation (model units).
pub fn arc_polyline(
    c: Pt,
    radius: Coord,
    start_deg: f64,
    sweep_deg: f64,
    tol: Coord,
) -> (Vec<Pt>, f64) {
    let sweep = sweep_deg.to_radians();
    let n = segments_for(radius as f64, tol as f64, sweep);
    let step = sweep / n as f64;
    // Vertices on radius R' = 2R/(1+cos h) so the polyline deviates from the
    // true arc by at most e = R(1-cos h)/(1+cos h) (~ sagitta/2) on both sides.
    let ch = (step / 2.0).cos();
    let r = 2.0 * radius as f64 / (1.0 + ch);
    let sag = radius as f64 * (1.0 - ch) / (1.0 + ch);
    let a0 = start_deg.to_radians();
    let pts = (0..=n)
        .map(|i| {
            let a = a0 + step * i as f64;
            Pt::new(
                c.x.saturating_add((r * a.cos()).round() as Coord),
                c.y.saturating_add((r * a.sin()).round() as Coord),
            )
        })
        .collect();
    (pts, sag + 1.0) // +1 unit for vertex rounding
}

pub fn core_of(s: &Shape, tol: Coord) -> Core {
    match s {
        Shape::Circle { c, r } => Core::new(CoreKind::Point(*c), *r as f64),
        Shape::Capsule { a, b, hw } => Core::new(CoreKind::Seg(*a, *b), *hw as f64),
        Shape::Arc {
            c,
            radius,
            start_deg,
            sweep_deg,
            hw,
        } => Core::new(
            CoreKind::Arc(ArcG::new(*c, *radius, *start_deg, *sweep_deg, tol)),
            *hw as f64,
        ),
        Shape::Rect {
            c,
            hx,
            hy,
            rot_deg,
            corner,
        } => {
            let m = (*hx).min(*hy).max(0);
            match corner {
                Corner::Sharp => Core::new(
                    CoreKind::Area(vec![rect_ring(*c, *hx as f64, *hy as f64, *rot_deg, 0.0)]),
                    0.0,
                ),
                Corner::Chamfer(k) => {
                    let k = (*k).clamp(0, m) as f64;
                    Core::new(
                        CoreKind::Area(vec![rect_ring(*c, *hx as f64, *hy as f64, *rot_deg, k)]),
                        0.0,
                    )
                }
                Corner::Round(rc) => {
                    let rc = (*rc).clamp(0, m);
                    let ix = (*hx - rc) as f64;
                    let iy = (*hy - rc) as f64;
                    let (sn, cs) = rot_deg.to_radians().sin_cos();
                    let kind = if ix == 0.0 && iy == 0.0 {
                        CoreKind::Point(*c)
                    } else if ix == 0.0 || iy == 0.0 {
                        CoreKind::Seg(rot(*c, -ix, -iy, cs, sn), rot(*c, ix, iy, cs, sn))
                    } else {
                        CoreKind::Area(vec![rect_ring(*c, ix, iy, *rot_deg, 0.0)])
                    };
                    Core::new(kind, rc as f64)
                }
            }
        }
        Shape::Octagon { c, hx, hy, rot_deg } => {
            let leg = Shape::octagon_leg(*hx, *hy) as f64;
            Core::new(
                CoreKind::Area(vec![rect_ring(*c, *hx as f64, *hy as f64, *rot_deg, leg)]),
                0.0,
            )
        }
        Shape::Polygon(p) => {
            let mut rings = vec![p.outer.clone()];
            rings.extend(p.holes.iter().cloned());
            Core::new(CoreKind::Area(rings), 0.0)
        }
    }
}

/// Side of `c` seen along `a` → `b`: `Greater` = left, exact for every coordinate.
#[inline]
fn orient(a: Pt, b: Pt, c: Pt) -> Ordering {
    cmp_products((b.x, a.x), (c.y, a.y), (b.y, a.y), (c.x, a.x))
}

/// Compares (a.0 - a.1)·(b.0 - b.1) with (c.0 - c.1)·(d.0 - d.1), exact for every coordinate.
#[inline]
fn cmp_products(
    a: (Coord, Coord),
    b: (Coord, Coord),
    c: (Coord, Coord),
    d: (Coord, Coord),
) -> Ordering {
    let sub = |v: (Coord, Coord)| v.0.checked_sub(v.1);
    match (sub(a), sub(b), sub(c), sub(d)) {
        (Some(a), Some(b), Some(c), Some(d)) => {
            (a as i128 * b as i128).cmp(&(c as i128 * d as i128))
        }
        _ => cmp_far_products(a, b, c, d),
    }
}

/// [`cmp_products`] for differences beyond i64 (a damaged file): sign and size of each product apart.
#[cold]
fn cmp_far_products(
    a: (Coord, Coord),
    b: (Coord, Coord),
    c: (Coord, Coord),
    d: (Coord, Coord),
) -> Ordering {
    let product = |p: (Coord, Coord), q: (Coord, Coord)| {
        let size = p.0.abs_diff(p.1) as u128 * q.0.abs_diff(q.1) as u128;
        let below = (p.0 < p.1) != (q.0 < q.1);
        (below && size > 0, size)
    };
    let ((neg0, size0), (neg1, size1)) = (product(a, b), product(c, d));
    match (neg0, neg1) {
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => size0.cmp(&size1),
        (true, true) => size1.cmp(&size0),
    }
}

/// `a - b`, for every coordinate.
#[inline]
fn diff(a: Coord, b: Coord) -> f64 {
    (a as i128 - b as i128) as f64
}

#[inline]
fn on_seg(a: Pt, b: Pt, p: Pt) -> bool {
    p.x >= a.x.min(b.x) && p.x <= a.x.max(b.x) && p.y >= a.y.min(b.y) && p.y <= a.y.max(b.y)
}

/// Exact segment intersection test (closed segments).
pub fn segs_intersect(a: Pt, b: Pt, c: Pt, d: Pt) -> bool {
    let d1 = orient(c, d, a);
    let d2 = orient(c, d, b);
    let d3 = orient(a, b, c);
    let d4 = orient(a, b, d);
    // on opposite sides, neither on the line
    let apart = |m: Ordering, n: Ordering| m.is_ne() && m == n.reverse();
    if apart(d1, d2) && apart(d3, d4) {
        return true;
    }
    (d1.is_eq() && on_seg(c, d, a))
        || (d2.is_eq() && on_seg(c, d, b))
        || (d3.is_eq() && on_seg(a, b, c))
        || (d4.is_eq() && on_seg(a, b, d))
}

pub fn pt_seg_dist2(p: Pt, a: Pt, b: Pt) -> f64 {
    let (px, py) = p.f();
    let (ax, ay) = a.f();
    let (bx, by) = b.f();
    let (dx, dy) = (bx - ax, by - ay);
    let l2 = dx * dx + dy * dy;
    let t = if l2 == 0.0 {
        0.0
    } else {
        (((px - ax) * dx + (py - ay) * dy) / l2).clamp(0.0, 1.0)
    };
    let (qx, qy) = (ax + t * dx - px, ay + t * dy - py);
    qx * qx + qy * qy
}

pub fn seg_seg_dist2(a: Pt, b: Pt, c: Pt, d: Pt) -> f64 {
    if segs_intersect(a, b, c, d) {
        return 0.0;
    }
    pt_seg_dist2(a, c, d)
        .min(pt_seg_dist2(b, c, d))
        .min(pt_seg_dist2(c, a, b))
        .min(pt_seg_dist2(d, a, b))
}

/// Does the ray from `p` to +x cross edge (a, b)? Half-open in y, exact.
#[inline]
fn crossing_right(p: Pt, a: Pt, b: Pt) -> bool {
    if (a.y > p.y) == (b.y > p.y) {
        return false;
    }
    // x of intersection > p.x ?
    let side = cmp_products((p.x, a.x), (b.y, a.y), (b.x, a.x), (p.y, a.y));
    if b.y > a.y {
        side.is_lt()
    } else {
        side.is_gt()
    }
}

/// Even-odd point-in-rings (boundary counts as inside only via the edge test elsewhere).
pub fn point_in_rings(p: Pt, rings: &[Vec<Pt>]) -> bool {
    let mut inside = false;
    for ring in rings.iter().filter(|r| !r.is_empty()) {
        let n = ring.len();
        let mut j = n - 1;
        for i in 0..n {
            if crossing_right(p, ring[i], ring[j]) {
                inside = !inside;
            }
            j = i;
        }
    }
    inside
}

/// Distance between the cores (0 if they touch/overlap).
/// Depth of `q` inside the shape `land` (core + radius): distance from `q` to
/// the shape's boundary, negative outside. Lands are point / segment / area
/// cores (pads, via lands).
pub fn depth_in(land: &Core, q: Pt) -> f64 {
    let sd = match &land.kind {
        CoreKind::Point(p) => pt_seg_dist2(q, *p, *p).sqrt(),
        CoreKind::Seg(a, b) => pt_seg_dist2(q, *a, *b).sqrt(),
        CoreKind::Area(rings) => {
            let mut m = f64::INFINITY;
            land.for_each_edge(|a, b| m = m.min(pt_seg_dist2(q, a, b)));
            if point_in_rings(q, rings) {
                -m.sqrt()
            } else {
                m.sqrt()
            }
        }
        _ => {
            // other cores never come up as lands: distance to the skeleton
            core_dist(land, &Core::new(CoreKind::Point(q), 0.0))
        }
    };
    land.r - sd
}

/// Annular ring: smallest copper width between the hole and the land edge
/// (negative when the hole breaks out). Exact for convex lands (the depth is
/// concave there, so its minimum over the hole skeleton is at a vertex);
/// non-convex lands are sampled along hole segments (8 steps).
pub fn annular_ring(land: &Core, hole: &Core) -> f64 {
    let mut pts: Vec<Pt> = Vec::new();
    match &hole.kind {
        CoreKind::Point(p) => pts.push(*p),
        CoreKind::Seg(a, b) => {
            for k in 0..=8 {
                let t = k as f64 / 8.0;
                let at = |a: Coord, b: Coord| {
                    let v = a as i128 + (diff(b, a) * t).round() as i128;
                    v.clamp(a.min(b) as i128, a.max(b) as i128) as Coord
                };
                pts.push(Pt::new(at(a.x, b.x), at(a.y, b.y)));
            }
        }
        CoreKind::Area(rings) => pts.extend(rings.iter().flatten().copied()),
        CoreKind::Polyline(v) => pts.extend(v.iter().copied()),
        CoreKind::Arc(a) => pts.extend(a.poly.iter().copied()),
    }
    pts.into_iter()
        .map(|q| depth_in(land, q))
        .fold(f64::INFINITY, f64::min)
        - hole.r
}

pub fn core_dist(a: &Core, b: &Core) -> f64 {
    if a.contains_point_of(b) || b.contains_point_of(a) {
        return 0.0;
    }
    if let CoreKind::Arc(x) = &a.kind {
        return arc_core_d2(x, b).sqrt();
    }
    if let CoreKind::Arc(y) = &b.kind {
        return arc_core_d2(y, a).sqrt();
    }
    if a.edges.is_some() || b.edges.is_some() {
        return indexed_dist2(a, b).sqrt();
    }
    let mut best = f64::INFINITY;
    a.for_each_edge(|p, q| {
        if best == 0.0 {
            return;
        }
        b.for_each_edge(|s, t| {
            if best == 0.0 {
                return;
            }
            let d = seg_seg_dist2(p, q, s, t);
            if d < best {
                best = d;
            }
        });
    });
    best.sqrt()
}

/// Squared distance from an arc core to any core (containment already checked).
fn arc_core_d2(x: &ArcG, o: &Core) -> f64 {
    match &o.kind {
        CoreKind::Point(p) => pt_arc_d2(p.f(), x),
        CoreKind::Seg(p, q) => seg_arc_d2(*p, *q, x),
        CoreKind::Arc(y) => arc_arc_d2(x, y),
        CoreKind::Polyline(_) | CoreKind::Area(_) => {
            let mut best = f64::INFINITY;
            if o.edges.is_some() {
                // an upper bound from one arc point limits the edges to test
                let reach = (o.point_dist2_ub(x.poly[0]).sqrt().ceil() as Coord).saturating_add(2);
                o.edges_in(x.bbox().inflate(reach), |p, q| {
                    if best > 0.0 {
                        best = best.min(seg_arc_d2(p, q, x));
                    }
                });
            } else {
                o.for_each_edge(|p, q| {
                    if best > 0.0 {
                        best = best.min(seg_arc_d2(p, q, x));
                    }
                });
            }
            best
        }
    }
}

/// Core distance when it is below `limit`, `None` otherwise (the pair is at
/// least `limit` apart). Below the limit the value equals [`core_dist`];
/// a clearance check only needs the distance of violating pairs, so an
/// indexed area (pour fill, plane) searches only edges within `limit` of the
/// other core and skips the nearest-edge upper bound.
pub fn core_dist_below(a: &Core, b: &Core, limit: f64) -> Option<f64> {
    if limit.is_nan() || limit <= 0.0 {
        return None;
    }
    let d = if (a.edges.is_some() || b.edges.is_some())
        && !matches!(a.kind, CoreKind::Arc(_))
        && !matches!(b.kind, CoreKind::Arc(_))
    {
        if a.contains_point_of(b) || b.contains_point_of(a) {
            return Some(0.0);
        }
        // a slightly generous start bound: the true minimum (if below the
        // limit) is always found, the exact comparison is the one below
        let d2 = indexed_dist2_from(a, b, limit * limit * (1.0 + 1e-9) + f64::MIN_POSITIVE);
        if d2.is_infinite() {
            return None;
        }
        d2.sqrt()
    } else {
        core_dist(a, b)
    };
    (d < limit).then_some(d)
}

/// Big (indexed) core `x` vs any core `y`: an upper bound from one point of
/// `y` limits the edges of `x` that can hold the minimum; those are checked
/// against `y`'s edges near them.
fn indexed_dist2(a: &Core, b: &Core) -> f64 {
    let (x, y) = indexed_order(a, b);
    let Some(p) = y.any_point() else {
        return f64::INFINITY; // nothing there
    };
    let best = x.point_dist2_ub(p);
    if best == 0.0 {
        return 0.0;
    }
    indexed_search(x, y, best)
}

/// [`indexed_dist2`] with a given start bound instead of the nearest-edge
/// one: the minimum when it is below `bound2`, else infinity.
fn indexed_dist2_from(a: &Core, b: &Core, bound2: f64) -> f64 {
    let (x, y) = indexed_order(a, b);
    let d2 = indexed_search(x, y, bound2);
    if d2 < bound2 {
        d2
    } else {
        f64::INFINITY
    }
}

#[inline]
fn indexed_order<'a>(a: &'a Core, b: &'a Core) -> (&'a Core, &'a Core) {
    if a.edges.is_some() && (b.edges.is_none() || a.n_edges() >= b.n_edges()) {
        (a, b)
    } else {
        (b, a)
    }
}

/// Squared distance between the bboxes of segments (p, q) and (s, t): a lower
/// bound of their squared distance.
#[inline]
fn seg_bbox_d2(p: Pt, q: Pt, s: Pt, t: Pt) -> f64 {
    let gap = |a0: Coord, a1: Coord, b0: Coord, b1: Coord| -> f64 {
        let (lo_a, hi_a, lo_b, hi_b) = (a0.min(a1), a0.max(a1), b0.min(b1), b0.max(b1));
        if hi_a < lo_b {
            lo_b.abs_diff(hi_a) as f64
        } else if hi_b < lo_a {
            lo_a.abs_diff(hi_b) as f64
        } else {
            0.0
        }
    };
    let (dx, dy) = (gap(p.x, q.x, s.x, t.x), gap(p.y, q.y, s.y, t.y));
    dx * dx + dy * dy
}

/// Edges of indexed `x` near `y`, each against `y`'s edges near it, starting
/// from the bound `best` (squared).
fn indexed_search(x: &Core, y: &Core, mut best: f64) -> f64 {
    let reach = |d2: f64| (d2.sqrt().ceil() as Coord).saturating_add(1);
    let yb = y.core_bbox();
    x.edges_in(yb.inflate(reach(best)), |p, q| {
        if best == 0.0 {
            return;
        }
        let eb = BBox::of_points(&[p, q]).inflate(reach(best));
        if !eb.intersects(&yb) {
            return;
        }
        y.edges_in(eb, |s, t| {
            if seg_bbox_d2(p, q, s, t) >= best {
                return;
            }
            let d = seg_seg_dist2(p, q, s, t);
            if d < best {
                best = d;
            }
        });
    });
    best
}

fn midpoint(p: Pt, q: Pt) -> (f64, f64) {
    let mid = |a: Coord, b: Coord| (a as i128 + b as i128) as f64 / 2.0;
    (mid(p.x, q.x), mid(p.y, q.y))
}

fn closest_on_seg(p: (f64, f64), a: Pt, b: Pt) -> (f64, f64) {
    let (ax, ay) = a.f();
    let (dx, dy) = (diff(b.x, a.x), diff(b.y, a.y));
    let l2 = dx * dx + dy * dy;
    let t = if l2 == 0.0 {
        0.0
    } else {
        (((p.0 - ax) * dx + (p.1 - ay) * dy) / l2).clamp(0.0, 1.0)
    };
    (ax + t * dx, ay + t * dy)
}

/// Witness location of the minimum gap between two shapes' cores: the
/// midpoint of the closest pair of core points (for violation markers).
pub fn core_witness(a: &Core, b: &Core) -> Pt {
    core_witness_at(a, b, core_dist(a, b))
}

/// [`core_witness`] for a pair whose core distance `d` is already known
/// (`core_dist(a, b)`); the same point.
pub fn core_witness_at(a: &Core, b: &Core, d: f64) -> Pt {
    let mut best = (f64::INFINITY, (0.0, 0.0));
    // restrict to edges within the actual core distance of the other core
    let d = (d.ceil() as Coord).saturating_add(2);
    let (ab, bb) = (a.core_bbox().inflate(d), b.core_bbox().inflate(d));
    a.edges_in(bb, |p, q| {
        b.edges_in(ab, |s, t| {
            if segs_intersect(p, q, s, t) {
                let m = midpoint(p, q);
                if best.0 > 0.0 {
                    best = (0.0, m);
                }
                return;
            }
            for (x, (u, v)) in [
                (p.f(), (s, t)),
                (q.f(), (s, t)),
                (s.f(), (p, q)),
                (t.f(), (p, q)),
            ] {
                let c = closest_on_seg(x, u, v);
                let d = (c.0 - x.0).powi(2) + (c.1 - x.1).powi(2);
                if d < best.0 {
                    best = (d, ((c.0 + x.0) / 2.0, (c.1 + x.1) / 2.0));
                }
            }
        });
    });
    Pt::new(best.1 .0.round() as Coord, best.1 .1.round() as Coord)
}

/// The closest points of two shapes (on `a`, on `b`): the ends of the line a marker draws between them. Points on
/// the shapes' outlines – a core's radius is taken off along the line; overlapping shapes give one point twice.
pub fn core_closest_points(a: &Core, b: &Core) -> (Pt, Pt) {
    let d0 = core_dist(a, b);
    let mut best = (f64::INFINITY, (0.0, 0.0), (0.0, 0.0));
    let d = (d0.ceil() as Coord).saturating_add(2);
    let (ab, bb) = (a.core_bbox().inflate(d), b.core_bbox().inflate(d));
    a.edges_in(bb, |p, q| {
        b.edges_in(ab, |s, t| {
            if segs_intersect(p, q, s, t) {
                let m = midpoint(p, q);
                if best.0 > 0.0 {
                    best = (0.0, m, m);
                }
                return;
            }
            for (x, (u, v), on_a) in [
                (p.f(), (s, t), true),
                (q.f(), (s, t), true),
                (s.f(), (p, q), false),
                (t.f(), (p, q), false),
            ] {
                let c = closest_on_seg(x, u, v);
                let d = (c.0 - x.0).powi(2) + (c.1 - x.1).powi(2);
                if d < best.0 {
                    best = if on_a { (d, x, c) } else { (d, c, x) };
                }
            }
        });
    });
    let (mut pa, mut pb) = (best.1, best.2);
    let len = best.0.sqrt();
    if len > a.r + b.r && len > 0.0 {
        let (ux, uy) = ((pb.0 - pa.0) / len, (pb.1 - pa.1) / len);
        pa = (pa.0 + ux * a.r, pa.1 + uy * a.r);
        pb = (pb.0 - ux * b.r, pb.1 - uy * b.r);
    } else if len > 0.0 {
        let m = ((pa.0 + pb.0) / 2.0, (pa.1 + pb.1) / 2.0);
        pa = m;
        pb = m;
    }
    let r = |p: (f64, f64)| Pt::new(p.0.round() as Coord, p.1.round() as Coord);
    (r(pa), r(pb))
}

pub fn core_distance(a: &Core, b: &Core) -> f64 {
    (core_dist(a, b) - a.r - b.r).max(0.0)
}

/// Clearance between two shapes in model units (0 when touching or overlapping).
pub fn distance(a: &Shape, b: &Shape) -> f64 {
    core_distance(
        &core_of(a, DEFAULT_CHORD_TOL),
        &core_of(b, DEFAULT_CHORD_TOL),
    )
}

pub fn intersects(a: &Shape, b: &Shape) -> bool {
    let (ca, cb) = (core_of(a, DEFAULT_CHORD_TOL), core_of(b, DEFAULT_CHORD_TOL));
    core_dist(&ca, &cb) <= ca.r + cb.r
}

pub fn contains_point(s: &Shape, p: Pt) -> bool {
    intersects(s, &Shape::Circle { c: p, r: 0 })
}

fn core_bbox(s: &Shape) -> BBox {
    core_of(s, DEFAULT_CHORD_TOL).bbox()
}

/// True if `outer` fully contains `inner`. Exact for area-like outers with r=0
/// (polygons, sharp/chamfered rects, octagons); for round-cornered outers it
/// uses a conservative polygonal inner approximation. False for shapes over 2 m, which the overlay cannot hold.
pub fn contains(outer: &Shape, inner: &Shape) -> bool {
    use crate::boolean::{place_of, Place};
    // Approach: inner ⊆ outer  <=>  inner ∩ complement(outer) = ∅.
    // Use booleans for generality; beyond the engine's range near the origin.
    let moved;
    let (outer, inner) = match place_of([core_bbox(outer), core_bbox(inner)]) {
        Place::InRange => (outer, inner),
        Place::Move(d) => {
            moved = [outer, inner].map(|s| crate::board::translate(s, d.x, d.y));
            (&moved[0], &moved[1])
        }
        Place::TooLarge => return false,
    };
    let a = crate::boolean::to_polys(outer, DEFAULT_CHORD_TOL, false);
    let b = crate::boolean::to_polys(inner, DEFAULT_CHORD_TOL, true);
    let diff = crate::boolean::difference(&b, &a);
    crate::boolean::area(&diff) <= 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn circle_circle() {
        let a = Shape::Circle {
            c: Pt::new(0, 0),
            r: 500,
        };
        let b = Shape::Circle {
            c: Pt::new(3000, 4000),
            r: 1500,
        };
        assert!(close(distance(&a, &b), 3000.0, 1e-6));
        let c = Shape::Circle {
            c: Pt::new(1000, 0),
            r: 500,
        };
        assert_eq!(distance(&a, &c), 0.0);
        assert!(intersects(&a, &c));
    }

    #[test]
    fn capsules_parallel_and_crossing() {
        let a = Shape::Capsule {
            a: Pt::new(0, 0),
            b: Pt::new(10 * MM, 0),
            hw: 100 * UM,
        };
        let b = Shape::Capsule {
            a: Pt::new(0, 500 * UM),
            b: Pt::new(10 * MM, 500 * UM),
            hw: 100 * UM,
        };
        assert!(close(distance(&a, &b), (300 * UM) as f64, 1e-6));
        let c = Shape::Capsule {
            a: Pt::new(5 * MM, -MM),
            b: Pt::new(5 * MM, MM),
            hw: 1,
        };
        assert_eq!(distance(&a, &c), 0.0);
    }

    #[test]
    fn rect_rect_rotated() {
        let a = Shape::Rect {
            c: Pt::new(0, 0),
            hx: MM,
            hy: MM,
            rot_deg: 0.0,
            corner: Corner::Sharp,
        };
        // 45° rotated square with half extent 1 mm: corner reaches sqrt2 mm
        let b = Shape::Rect {
            c: Pt::new(4 * MM, 0),
            hx: MM,
            hy: MM,
            rot_deg: 45.0,
            corner: Corner::Sharp,
        };
        let expect = 3.0 * MM as f64 - std::f64::consts::SQRT_2 * MM as f64;
        assert!(close(distance(&a, &b), expect, 2.0));
    }

    #[test]
    fn rounded_rect_corner() {
        let a = Shape::Rect {
            c: Pt::new(0, 0),
            hx: MM,
            hy: MM,
            rot_deg: 0.0,
            corner: Corner::Round(MM / 2),
        };
        let p = Shape::Circle {
            c: Pt::new(2 * MM, 2 * MM),
            r: 0,
        };
        // inner square corner at (0.5,0.5) mm, distance to (2,2) = 1.5*sqrt2, minus 0.5
        let expect = 1.5 * std::f64::consts::SQRT_2 * MM as f64 - 0.5 * MM as f64;
        assert!(close(distance(&a, &p), expect, 1.0));
    }

    #[test]
    fn octagon_is_regular() {
        let leg = Shape::octagon_leg(MM, MM) as f64;
        let side = 2.0 * MM as f64 - 2.0 * leg;
        let diag = leg * std::f64::consts::SQRT_2;
        assert!(close(side, diag, 2.0), "side {side} diag {diag}");
    }

    #[test]
    fn arc_distance_exact() {
        // quarter arc radius 5 mm, point at the centre: distance = 5mm - hw
        let a = Shape::Arc {
            c: Pt::new(0, 0),
            radius: 5 * MM,
            start_deg: 0.0,
            sweep_deg: 90.0,
            hw: 100 * UM,
        };
        let p = Shape::Circle {
            c: Pt::new(0, 0),
            r: 0,
        };
        assert!(close(distance(&a, &p), (5 * MM - 100 * UM) as f64, 1e-6));
        // point outside the arc on the bisector
        let q = Pt::new(
            (7.0 * MM as f64 / 2f64.sqrt()) as Coord,
            (7.0 * MM as f64 / 2f64.sqrt()) as Coord,
        );
        let truth2 =
            (7.0 * MM as f64 / 2f64.sqrt()).floor() * 2f64.sqrt() - (5 * MM + 100 * UM) as f64;
        assert!(close(
            distance(&a, &Shape::Circle { c: q, r: 0 }),
            truth2,
            1.0
        ));
        // point beyond the end (angle outside the sweep): distance to the end cap
        let e = Pt::new(-MM, 5 * MM);
        assert!(close(
            distance(&a, &Shape::Circle { c: e, r: 0 }),
            (MM - 100 * UM) as f64,
            1e-6
        ));
        // track tangent to the arc's outer side at 45°: segment at distance 1 mm
        let d = 6.0 * MM as f64 / 2f64.sqrt();
        let t = Shape::Capsule {
            a: Pt::new(
                (d + 3.0 * MM as f64) as Coord,
                (d - 3.0 * MM as f64) as Coord,
            ),
            b: Pt::new(
                (d - 3.0 * MM as f64) as Coord,
                (d + 3.0 * MM as f64) as Coord,
            ),
            hw: 0,
        };
        assert!(
            close(distance(&a, &t), (MM - 100 * UM) as f64, 2.0),
            "{}",
            distance(&a, &t)
        );
        // concentric arcs 1 mm apart radially with overlapping angles; disjoint angles -> ends
        let b = Shape::Arc {
            c: Pt::new(0, 0),
            radius: 6 * MM,
            start_deg: 45.0,
            sweep_deg: 90.0,
            hw: 100 * UM,
        };
        assert!(close(distance(&a, &b), (MM - 200 * UM) as f64, 1e-6));
        let c = Shape::Arc {
            c: Pt::new(0, 0),
            radius: 5 * MM,
            start_deg: 180.0,
            sweep_deg: 90.0,
            hw: 100 * UM,
        };
        assert!(close(
            distance(&a, &c),
            5.0 * MM as f64 * 2f64.sqrt() - (200 * UM) as f64,
            1.0
        ));
    }

    #[test]
    fn polygon_with_hole() {
        let p = Shape::Polygon(Poly {
            outer: vec![
                Pt::new(0, 0),
                Pt::new(10 * MM, 0),
                Pt::new(10 * MM, 10 * MM),
                Pt::new(0, 10 * MM),
            ],
            holes: vec![vec![
                Pt::new(2 * MM, 2 * MM),
                Pt::new(2 * MM, 8 * MM),
                Pt::new(8 * MM, 8 * MM),
                Pt::new(8 * MM, 2 * MM),
            ]],
        });
        let inside_hole = Shape::Circle {
            c: Pt::new(5 * MM, 5 * MM),
            r: MM,
        };
        assert!(close(distance(&p, &inside_hole), 2.0 * MM as f64, 1e-6));
        let in_copper = Shape::Circle {
            c: Pt::new(MM, MM),
            r: 10,
        };
        assert_eq!(distance(&p, &in_copper), 0.0);
        assert!(contains_point(&p, Pt::new(MM, 5 * MM)));
        assert!(!contains_point(&p, Pt::new(5 * MM, 5 * MM)));
    }

    #[test]
    fn containment() {
        let big = Shape::Rect {
            c: Pt::new(0, 0),
            hx: 5 * MM,
            hy: 5 * MM,
            rot_deg: 0.0,
            corner: Corner::Sharp,
        };
        let small = Shape::Circle {
            c: Pt::new(MM, MM),
            r: MM,
        };
        assert!(contains(&big, &small));
        let poking = Shape::Circle {
            c: Pt::new(4 * MM + MM / 2, 0),
            r: MM,
        };
        assert!(!contains(&big, &poking));
    }

    /// DESIGN.md §6s: a chunked area core (one edge grid per tile) answers
    /// like the one-grid core over the same rings, also after splicing
    /// chunks, and a spliced core equals one built from the new chunks.
    #[test]
    fn chunked_core_matches_grid_core_and_splices() {
        use crate::synth::Rng;
        let mut r = Rng::new(0xC4u64);
        // random squares and diamonds per 2 mm tile of a 4 x 4 lattice
        let tile_rings = |r: &mut Rng, t: usize| -> Vec<Vec<Pt>> {
            let (x0, y0) = ((t % 4) as Coord * 2 * MM, (t / 4) as Coord * 2 * MM);
            (0..r.range(0, 3))
                .map(|_| {
                    let (cx, cy, h) = (
                        x0 + r.range(300 * UM, 1700 * UM),
                        y0 + r.range(300 * UM, 1700 * UM),
                        r.range(50 * UM, 300 * UM),
                    );
                    if r.chance(0.5) {
                        vec![
                            Pt::new(cx - h, cy - h),
                            Pt::new(cx + h, cy - h),
                            Pt::new(cx + h, cy + h),
                            Pt::new(cx - h, cy + h),
                        ]
                    } else {
                        (0..24)
                            .map(|k| {
                                let a = k as f64 * std::f64::consts::TAU / 24.0;
                                Pt::new(
                                    cx + (h as f64 * a.cos()) as Coord,
                                    cy + (h as f64 * a.sin()) as Coord,
                                )
                            })
                            .collect()
                    }
                })
                .collect()
        };
        let check = |chunks: &Vec<Vec<Vec<Pt>>>, c: &Core, r: &mut Rng| {
            let flat: Vec<Vec<Pt>> = chunks.iter().flatten().cloned().collect();
            let mut grid = Core::new(CoreKind::Area(flat.clone()), 0.0);
            if grid.edges.is_none() {
                grid.edges = Some(Arc::new(EdgeIndex::build(&flat, true)));
            }
            let CoreKind::Area(rings) = &c.kind else {
                panic!("area")
            };
            assert_eq!(rings, &flat);
            assert_eq!(c.core_bbox(), grid.core_bbox());
            for _ in 0..300 {
                let p = Pt::new(r.range(-MM, 9 * MM), r.range(-MM, 9 * MM));
                assert_eq!(c.area_contains(p), grid.area_contains(p), "{p:?}");
                assert_eq!(c.point_dist2_ub(p), grid.point_dist2_ub(p), "{p:?}");
                let q = BBox {
                    min: p,
                    max: Pt::new(p.x + r.range(0, 3 * MM), p.y + r.range(0, 3 * MM)),
                };
                let (mut a, mut b) = (Vec::new(), Vec::new());
                c.edges_in(q, |s, t| a.push((s, t)));
                grid.edges_in(q, |s, t| b.push((s, t)));
                a.sort_by_key(|e| (e.0.x, e.0.y, e.1.x, e.1.y));
                b.sort_by_key(|e| (e.0.x, e.0.y, e.1.x, e.1.y));
                assert_eq!(a, b);
            }
        };
        for _ in 0..20 {
            let mut chunks: Vec<Vec<Vec<Pt>>> = (0..16).map(|t| tile_rings(&mut r, t)).collect();
            if chunks.iter().all(|c| c.is_empty()) {
                chunks[0] = tile_rings(&mut r, 0);
                chunks[0].push(vec![Pt::new(0, 0), Pt::new(MM, 0), Pt::new(MM, MM)]);
            }
            let mut c = Core::area_chunked(chunks.clone()).expect("rings");
            check(&chunks, &c, &mut r);
            for _ in 0..5 {
                let mut ks: Vec<usize> = (0..r.range(1, 5))
                    .map(|_| r.range(0, 15) as usize)
                    .collect();
                ks.sort_unstable();
                ks.dedup();
                let changes: Vec<(usize, Vec<Vec<Pt>>)> =
                    ks.iter().map(|&k| (k, tile_rings(&mut r, k))).collect();
                let mut next = chunks.clone();
                for (k, v) in &changes {
                    next[*k] = v.clone();
                }
                let ok = c.splice_chunks(changes);
                assert_eq!(ok, next.iter().any(|x| !x.is_empty()));
                if ok {
                    chunks = next;
                    check(&chunks, &c, &mut r);
                    let fresh = Core::area_chunked(chunks.clone()).unwrap();
                    assert_eq!(fresh.chunk_ranges(), c.chunk_ranges());
                }
            }
        }
        // not chunked: no splice
        let mut plain = Core::new(
            CoreKind::Area(vec![vec![Pt::new(0, 0), Pt::new(MM, 0), Pt::new(0, MM)]]),
            0.0,
        );
        assert!(plain.chunk_ranges().is_none());
        assert!(!plain.splice_chunks(vec![(0, Vec::new())]));
    }

    #[test]
    fn edge_index_matches_brute_force() {
        use crate::synth::Rng;
        // star-shaped ring with 400 vertices and a hole: indexed
        let n = 400;
        let ring: Vec<Pt> = (0..n)
            .map(|i| {
                let a = i as f64 * std::f64::consts::TAU / n as f64;
                let r = if i % 2 == 0 { 10.0 } else { 7.0 } * MM as f64;
                Pt::new((r * a.cos()) as Coord, (r * a.sin()) as Coord)
            })
            .collect();
        let hole: Vec<Pt> = (0..100)
            .map(|i| {
                let a = -(i as f64) * std::f64::consts::TAU / 100.0;
                Pt::new(
                    (3.0 * MM as f64 * a.cos()) as Coord,
                    (3.0 * MM as f64 * a.sin()) as Coord,
                )
            })
            .collect();
        let big = core_of(
            &Shape::Polygon(Poly {
                outer: ring,
                holes: vec![hole],
            }),
            DEFAULT_CHORD_TOL,
        );
        assert!(big.edges.is_some());
        let mut brute = big.clone();
        brute.edges = None;
        let mut r = Rng::new(42);
        for k in 0..400 {
            let c = Pt::new(r.range(-13 * MM, 13 * MM), r.range(-13 * MM, 13 * MM));
            let s = match k % 3 {
                0 => Shape::Circle {
                    c,
                    r: r.range(0, MM),
                },
                1 => Shape::Capsule {
                    a: c,
                    b: Pt::new(
                        c.x + r.range(-2 * MM, 2 * MM),
                        c.y + r.range(-2 * MM, 2 * MM),
                    ),
                    hw: 100 * UM,
                },
                _ => Shape::Rect {
                    c,
                    hx: 300 * UM,
                    hy: 700 * UM,
                    rot_deg: 30.0,
                    corner: Corner::Sharp,
                },
            };
            let small = core_of(&s, DEFAULT_CHORD_TOL);
            let (d1, d2) = (core_dist(&big, &small), core_dist(&brute, &small));
            assert!((d1 - d2).abs() < 1e-6, "case {k}: {d1} vs {d2}");
            assert_eq!(big.area_contains(c), brute.area_contains(c), "case {k}");
            if d1 > 0.0 {
                let (w1, w2) = (core_witness(&big, &small), core_witness(&brute, &small));
                assert!(
                    (w1.x - w2.x).abs() <= 1 && (w1.y - w2.y).abs() <= 1,
                    "witness {k}: {w1:?} {w2:?}"
                );
            }
        }
        // big vs big (shifted copy)
        let other = core_of(
            &crate::board::translate(
                &Shape::Polygon(Poly {
                    outer: big_ring(&big),
                    holes: vec![],
                }),
                21 * MM,
                0,
            ),
            DEFAULT_CHORD_TOL,
        );
        let mut other_b = other.clone();
        other_b.edges = None;
        assert!((core_dist(&big, &other) - core_dist(&brute, &other_b)).abs() < 1e-6);
    }

    #[test]
    fn dist_below_equals_core_dist_under_the_limit() {
        use crate::synth::Rng;
        // a pour-like indexed area: square with 300 round-ish cut-outs (many edges)
        let mut r = Rng::new(77);
        let mut rings = vec![vec![
            Pt::new(0, 0),
            Pt::new(40 * MM, 0),
            Pt::new(40 * MM, 40 * MM),
            Pt::new(0, 40 * MM),
        ]];
        for k in 0..300 {
            let c = Pt::new((k % 20) * 2 * MM + MM, (k / 20) * 2 * MM + 5 * MM);
            let rad = r.range(200 * UM, 700 * UM) as f64;
            rings.push(
                (0..24)
                    .map(|i| {
                        let a = -(i as f64) * std::f64::consts::TAU / 24.0;
                        Pt::new(
                            c.x + (rad * a.cos()) as Coord,
                            c.y + (rad * a.sin()) as Coord,
                        )
                    })
                    .collect(),
            );
        }
        let big = Core::new(CoreKind::Area(rings), 0.0);
        assert!(big.edges.is_some());
        let (mut hits, mut misses) = (0, 0);
        for k in 0..3000 {
            let c = Pt::new(r.range(-MM, 41 * MM), r.range(-MM, 41 * MM));
            let s = match k % 5 {
                0 => Shape::Circle {
                    c,
                    r: r.range(0, 500 * UM),
                },
                1 => Shape::Capsule {
                    a: c,
                    b: Pt::new(
                        c.x + r.range(-3 * MM, 3 * MM),
                        c.y + r.range(-3 * MM, 3 * MM),
                    ),
                    hw: 100 * UM,
                },
                2 => Shape::Rect {
                    c,
                    hx: 300 * UM,
                    hy: 700 * UM,
                    rot_deg: 30.0,
                    corner: Corner::Sharp,
                },
                3 => Shape::Octagon {
                    c,
                    hx: 400 * UM,
                    hy: 300 * UM,
                    rot_deg: 15.0,
                },
                _ => Shape::Arc {
                    c,
                    radius: r.range(MM / 2, 2 * MM),
                    start_deg: 10.0,
                    sweep_deg: 200.0,
                    hw: 80 * UM,
                },
            };
            let small = core_of(&s, DEFAULT_CHORD_TOL);
            let d = core_dist(&big, &small);
            let limit = match k % 7 {
                0 => d,           // exactly at the distance: not below
                1 => d.next_up(), // just above: found (touch tests use this)
                _ if d == 0.0 => r.range(1, 100) as f64,
                _ => d * r.range(600, 1400) as f64 / 1000.0,
            };
            for (x, y) in [(&big, &small), (&small, &big)] {
                match core_dist_below(x, y, limit) {
                    Some(v) => {
                        assert!(d < limit, "case {k}: {v} reported, true {d} >= {limit}");
                        assert_eq!(v, d, "case {k}");
                        hits += 1;
                    }
                    None => {
                        assert!(d >= limit, "case {k}: true {d} < {limit} missed");
                        misses += 1;
                    }
                }
            }
            assert_eq!(core_witness_at(&big, &small, d), core_witness(&big, &small));
        }
        assert!(hits > 500 && misses > 500, "{hits} / {misses}");
        let p = core_of(
            &Shape::Circle {
                c: Pt::new(MM, MM),
                r: 0,
            },
            DEFAULT_CHORD_TOL,
        );
        assert_eq!(core_dist_below(&big, &p, 0.0), None);
    }

    #[test]
    fn edge_grid_nearest_and_abutting_pieces() {
        use crate::synth::Rng;
        let mut r = Rng::new(9);
        // thin zigzag polyline (degenerate grid height) and far query points
        let zig: Vec<Pt> = (0..300)
            .map(|i| Pt::new(i * 100 * UM, if i % 2 == 0 { 0 } else { 50 * UM }))
            .collect();
        let c = Core::new(CoreKind::Polyline(zig.clone()), 0.0);
        assert!(c.edges.is_some());
        for _ in 0..300 {
            let p = Pt::new(r.range(-40 * MM, 70 * MM), r.range(-40 * MM, 40 * MM));
            let brute = zig
                .windows(2)
                .map(|w| pt_seg_dist2(p, w[0], w[1]))
                .fold(f64::INFINITY, f64::min);
            assert_eq!(c.point_dist2_ub(p), brute, "{p:?}");
        }
        // 8x8 abutting square pieces (tile form of a pour fill), every 3rd removed:
        // even-odd over all rings = union of the pieces; seams are interior
        let mut rings = Vec::new();
        let mut present = Vec::new();
        for j in 0..8i64 {
            for i in 0..8i64 {
                let on = (i + 3 * j) % 3 != 0;
                present.push(on);
                if on {
                    let (x, y) = (i * MM, j * MM);
                    for k in 0..3 {
                        // split each square into 3 vertical strips (more edges)
                        let (x0, x1) = (
                            x + k * MM / 3,
                            if k == 2 { x + MM } else { x + (k + 1) * MM / 3 },
                        );
                        rings.push(vec![
                            Pt::new(x0, y),
                            Pt::new(x1, y),
                            Pt::new(x1, y + MM),
                            Pt::new(x0, y + MM),
                        ]);
                    }
                }
            }
        }
        let a = Core::new(CoreKind::Area(rings), 0.0);
        assert!(a.edges.is_some());
        for _ in 0..2000 {
            let p = Pt::new(r.range(-MM, 9 * MM), r.range(-MM, 9 * MM));
            let (i, j) = (p.x.div_euclid(MM), p.y.div_euclid(MM));
            let inside =
                (0..8).contains(&i) && (0..8).contains(&j) && present[(j * 8 + i) as usize];
            // skip points exactly on piece edges
            if p.x % (MM / 3) == 0 || p.y % MM == 0 || p.x % MM == 0 {
                continue;
            }
            assert_eq!(a.area_contains(p), inside, "{p:?}");
        }
        // points on interior seams count as inside (x on a strip seam, y inside)
        assert!(a.area_contains(Pt::new(MM + MM / 3, MM / 2)));
    }

    fn big_ring(c: &Core) -> Vec<Pt> {
        match &c.kind {
            CoreKind::Area(r) => r[0].clone(),
            _ => unreachable!(),
        }
    }
}
