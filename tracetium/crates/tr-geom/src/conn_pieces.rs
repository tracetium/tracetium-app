//! The separate pieces of a pour fill, for [`crate::conn`].
//!
//! A stored fill is one [`Kind::Pour`] object whose rings hold every piece of
//! its copper: each piece is an outer ring followed by its holes. Two pieces
//! with bare board between them are no connection although they are one
//! object, so connectivity gives every piece its own node. The tile pieces of
//! a tiled fill ([`crate::dist::Core::area_chunked`]) are nodes as well,
//! joined where they share a stretch of the seam: after an edit only the
//! nodes of the re-poured tiles are replaced.
//!
//! Plane copper needs none of this: [`crate::plane`] already makes one object
//! per connected piece.

use crate::board::{GeomBoard, Kind, Obj, Part};
use crate::boolean;
use crate::dist::{core_dist_below, ChunkKey, Core, CoreKind};
use crate::index::{LayerId, ObjId};
use crate::shape::{BBox, Coord, Pt};

/// Number of a piece within its pour, from 1 on; 0 stands for an object that
/// is one node as a whole.
pub(crate) type Sub = u32;

/// Pieces cut at a seam meet on it within this distance: the overlay may snap
/// a vertex next to the clip line by a grid unit (see `TiledPour`).
const SEAM_SNAP: Coord = 2 * boolean::GRID;

/// One tile of a chunked fill, or a whole unchunked one.
#[derive(Clone, Debug)]
struct Chunk {
    /// First ring of the chunk in the core, and the number of its rings.
    ring0: u32,
    n: u32,
    bb: Option<BBox>,
    /// Identity of the chunk's copper (`None`: not known, taken as changed).
    key: Option<ChunkKey>,
    /// Per piece: its outer ring (counted from `ring0`) and its number.
    pieces: Vec<(u32, Sub)>,
}

/// The pieces of one pour object.
#[derive(Clone, Debug)]
pub(crate) struct Pieces {
    pub layer: LayerId,
    chunks: Vec<Chunk>,
}

/// The part of `o` when it is a pour whose copper is counted by pieces.
pub(crate) fn pour_part(o: &Obj) -> Option<&Part> {
    let pour = o.kind == Kind::Pour && !crate::plane::is_plane_id(o.id);
    match o.parts.as_slice() {
        [p] if pour && matches!(p.core.kind, CoreKind::Area(_)) => Some(p),
        _ => None,
    }
}

/// Twice the signed area (counter-clockwise positive).
fn area2(ring: &[Pt]) -> i128 {
    let Some(o) = ring.first() else { return 0 };
    let v = |p: &Pt| ((p.x - o.x) as i128, (p.y - o.y) as i128);
    ring.windows(2)
        .map(|w| {
            let (a, b) = (v(&w[0]), v(&w[1]));
            a.0 * b.1 - b.0 * a.1
        })
        .sum()
}

/// `outer` counter-clockwise and `holes` clockwise, the order in which
/// [`Pieces`] tells a new piece from a hole of the last one.
pub(crate) fn orient(mut outer: Vec<Pt>, holes: impl Iterator<Item = Vec<Pt>>) -> Vec<Vec<Pt>> {
    if area2(&outer) < 0 {
        outer.reverse();
    }
    let mut out = vec![outer];
    out.extend(holes.map(|mut h| {
        if area2(&h) > 0 {
            h.reverse();
        }
        h
    }));
    out
}

fn rings_of(core: &Core) -> &[Vec<Pt>] {
    match &core.kind {
        CoreKind::Area(r) => r,
        _ => &[],
    }
}

impl Pieces {
    /// Pieces of `part` numbered from `next` on. The pieces of the tiles that
    /// `old` has with the same copper keep their numbers. Also returns the
    /// chunks whose pieces are new, and the numbers of `old` no longer used.
    pub fn new(
        layer: LayerId,
        part: &Part,
        old: Option<&Pieces>,
        next: &mut Sub,
    ) -> (Self, Vec<usize>, Vec<Sub>) {
        let rings = rings_of(&part.core);
        let spans = part.core.chunk_keys().unwrap_or_else(|| {
            let bb = Some(part.core.core_bbox());
            vec![(0, rings.len() as u32, bb, part.core.whole_key())]
        });
        let old = old.filter(|o| o.chunks.len() == spans.len() && o.layer == layer);
        let (mut fresh, mut gone) = (Vec::new(), Vec::new());
        let mut chunks = Vec::with_capacity(spans.len());
        for (k, (ring0, n, bb, key)) in spans.into_iter().enumerate() {
            let was = old.map(|o| &o.chunks[k]);
            if let Some(w) = was {
                let same = match (&w.key, &key) {
                    (Some(a), Some(b)) => a.same(b),
                    _ => w.n == 0 && n == 0,
                };
                if same {
                    chunks.push(Chunk { ring0, ..w.clone() });
                    continue;
                }
                gone.extend(w.pieces.iter().map(|p| p.1));
            }
            let mut pieces = Vec::new();
            let own = &rings[ring0 as usize..(ring0 + n) as usize];
            for (i, ring) in own.iter().enumerate() {
                if i == 0 || area2(ring) > 0 {
                    pieces.push((i as u32, *next));
                    *next += 1;
                }
            }
            fresh.push(k);
            chunks.push(Chunk {
                ring0,
                n,
                bb,
                key,
                pieces,
            });
        }
        (Pieces { layer, chunks }, fresh, gone)
    }

    /// The numbers of all pieces.
    pub fn subs(&self) -> impl Iterator<Item = Sub> + '_ {
        self.chunks
            .iter()
            .flat_map(|c| c.pieces.iter().map(|p| p.1))
    }

    /// The numbers of the pieces of chunk `k`.
    pub fn subs_of(&self, k: usize) -> impl Iterator<Item = Sub> + '_ {
        self.chunks[k].pieces.iter().map(|p| p.1)
    }

    /// Bbox of the copper of chunk `k`.
    pub fn bbox_of(&self, k: usize) -> Option<BBox> {
        self.chunks[k].bb
    }

    pub fn len(&self) -> usize {
        self.chunks.len()
    }

    /// The piece ring `ri` of the core belongs to; `None` when the rings are
    /// not the ones these pieces were made of.
    fn sub_of(&self, ri: u32) -> Option<Sub> {
        let k = self.chunks.partition_point(|c| c.ring0 <= ri);
        let c = &self.chunks[k.checked_sub(1)?];
        let i = ri - c.ring0;
        if i >= c.n {
            return None;
        }
        let p = c.pieces.partition_point(|p| p.0 <= i);
        Some(c.pieces[p.checked_sub(1)?].1)
    }

    /// Pieces of `core` holding `p`, without the piece `skip`.
    fn holding(&self, core: &Core, p: Pt, skip: Option<Sub>, out: &mut Vec<Sub>) {
        let mut odd: Vec<Sub> = Vec::new();
        core.cast(p, |ri| {
            if let Some(s) = self.sub_of(ri).filter(|s| Some(*s) != skip) {
                match odd.iter().position(|x| *x == s) {
                    Some(i) => {
                        odd.swap_remove(i);
                    }
                    None => odd.push(s),
                }
            }
        });
        // two around one point: no copper there (even-odd)
        if odd.len() % 2 == 1 {
            out.append(&mut odd);
        }
    }

    /// Pieces of the pour `core` that the copper of `other` touches.
    fn touched(&self, core: &Core, other: &Core, out: &mut Vec<Sub>) {
        let from = out.len();
        let limit = (core.r + other.r).next_up();
        let near = other.core_bbox().inflate(limit.ceil() as Coord);
        core.edges_near(near, |ri, p, q| {
            let Some(s) = self.sub_of(ri) else { return };
            if out[from..].contains(&s) {
                return;
            }
            let edge = Core::new(CoreKind::Seg(p, q), 0.0);
            if core_dist_below(&edge, other, limit).is_some() {
                out.push(s);
            }
        });
        if out.len() == from {
            if let Some(p) = other.any_point() {
                self.holding(core, p, None, out);
            }
        }
    }

    /// Pairs of pieces joined across a seam or by overlapping, where one of
    /// the two is a piece of a chunk in `fresh` (ascending).
    pub fn joints(&self, core: &Core, fresh: &[usize]) -> Vec<(Sub, Sub)> {
        let mut out = Vec::new();
        for &c in fresh {
            let Some(cb) = self.chunks[c].bb else {
                continue;
            };
            for d in 0..self.chunks.len() {
                if d == c || (d < c && fresh.binary_search(&d).is_ok()) {
                    continue; // itself, or done from the other side
                }
                let Some(db) = self.chunks[d].bb else {
                    continue;
                };
                let (a, b) = (cb.inflate(SEAM_SNAP), db.inflate(SEAM_SNAP));
                if !a.intersects(&b) {
                    continue;
                }
                let seam = BBox {
                    min: Pt::new(a.min.x.max(b.min.x), a.min.y.max(b.min.y)),
                    max: Pt::new(a.max.x.min(b.max.x), a.max.y.min(b.max.y)),
                };
                self.join_edges(core, c, seam, d, &mut out);
            }
            // a fill read from a file or merged is one chunk: its pieces may
            // be tile pieces, or outlines drawn over each other
            if self.chunks.len() == 1 && self.chunks[0].pieces.len() > 1 {
                self.join_edges(core, 0, cb, 0, &mut out);
                self.join_nested(core, &mut out);
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Joints between the edges of chunk `c` inside `within` and chunk `d`.
    fn join_edges(&self, core: &Core, c: usize, within: BBox, d: usize, out: &mut Vec<(Sub, Sub)>) {
        let own = |k: usize, ri: u32| {
            let ch = &self.chunks[k];
            ri >= ch.ring0 && ri - ch.ring0 < ch.n
        };
        let mut edges = Vec::new();
        core.edges_near(within, |ri, p, q| {
            if own(c, ri) {
                edges.extend(self.sub_of(ri).map(|s| (s, p, q)));
            }
        });
        for (s, p, q) in edges {
            let bb = BBox::of_points(&[p, q]).inflate(SEAM_SNAP);
            core.edges_near(bb, |ri, u, v| {
                if !own(d, ri) {
                    return;
                }
                let Some(t) = self.sub_of(ri).filter(|t| *t != s) else {
                    return;
                };
                let k = (s.min(t), s.max(t));
                if !out.contains(&k) && edges_join((p, q), (u, v)) {
                    out.push(k);
                }
            });
        }
    }

    /// Joints of pieces drawn wholly on the copper of another one.
    fn join_nested(&self, core: &Core, out: &mut Vec<(Sub, Sub)>) {
        let rings = rings_of(core);
        let mut on = Vec::new();
        for (i, s) in &self.chunks[0].pieces {
            // a vertex away from the outlines of the other pieces
            let clear = rings[*i as usize].iter().find(|p| {
                let mut free = true;
                core.edges_near(BBox { min: **p, max: **p }, |ri, _, _| {
                    free &= self.sub_of(ri) == Some(*s);
                });
                free
            });
            if let Some(p) = clear {
                on.clear();
                self.holding(core, *p, Some(*s), &mut on);
                out.extend(on.iter().map(|t| (*s.min(t), *s.max(t))));
            }
        }
    }
}

/// Two outlines share copper across these edges: they cross, or run along
/// each other over some length. Meeting in a point has no width.
fn edges_join(e: (Pt, Pt), f: (Pt, Pt)) -> bool {
    let cross = |a: Pt, b: Pt, c: Pt| {
        (b.x - a.x) as i128 * (c.y - a.y) as i128 - (b.y - a.y) as i128 * (c.x - a.x) as i128
    };
    let apart = |x: i128, y: i128| x.signum() * y.signum() < 0;
    if apart(cross(e.0, e.1, f.0), cross(e.0, e.1, f.1))
        && apart(cross(f.0, f.1, e.0), cross(f.0, f.1, e.1))
    {
        return true;
    }
    // along the longer direction of `e`: a common stretch over which both
    // stay within the snap of each other
    let steep = (e.1.x - e.0.x).abs() < (e.1.y - e.0.y).abs();
    let uv = |p: Pt| if steep { (p.y, p.x) } else { (p.x, p.y) };
    let sorted = |(a, b): (Pt, Pt)| {
        let (a, b) = (uv(a), uv(b));
        if a.0 <= b.0 {
            (a, b)
        } else {
            (b, a)
        }
    };
    let (e, f) = (sorted(e), sorted(f));
    let (lo, hi) = (e.0 .0.max(f.0 .0), e.1 .0.min(f.1 .0));
    if lo >= hi {
        return false;
    }
    let at = |s: ((Coord, Coord), (Coord, Coord)), u: Coord| {
        let (a, b) = s;
        a.1 as f64 + (b.1 - a.1) as f64 * ((u - a.0) as f64 / (b.0 - a.0) as f64)
    };
    [lo, hi]
        .iter()
        .all(|u| (at(e, *u) - at(f, *u)).abs() <= SEAM_SNAP as f64)
}

/// Where the copper of `a` and `b` touches on `layer`, as pairs of piece
/// numbers (0: the whole object). `pa` / `pb`: the pieces of a pour.
pub(crate) fn contacts(
    g: &GeomBoard,
    layer: LayerId,
    (a, pa): (ObjId, Option<&Pieces>),
    (b, pb): (ObjId, Option<&Pieces>),
) -> Vec<(Sub, Sub)> {
    let (Some(x), Some(y)) = (
        g.get(a).and_then(|o| o.part_on(layer)),
        g.get(b).and_then(|o| o.part_on(layer)),
    ) else {
        return Vec::new();
    };
    if x.npth || y.npth {
        return Vec::new(); // a non-plated hole is no copper
    }
    let (ca, cb) = (&x.core, &y.core);
    let mut out = Vec::new();
    let mut subs = Vec::new();
    match (pa, pb) {
        (None, None) => {
            if crate::conn::touch_on(g, layer, a, b) {
                out.push((0, 0));
            }
        }
        (Some(p), None) => {
            p.touched(ca, cb, &mut subs);
            out.extend(subs.iter().map(|s| (*s, 0)));
        }
        (None, Some(p)) => {
            p.touched(cb, ca, &mut subs);
            out.extend(subs.iter().map(|s| (0, *s)));
        }
        (Some(p), Some(q)) => {
            if !crate::conn::touch_on(g, layer, a, b) {
                return out;
            }
            ca.edges_near(cb.core_bbox(), |ri, u, v| {
                let Some(s) = p.sub_of(ri) else { return };
                subs.clear();
                q.touched(cb, &Core::new(CoreKind::Seg(u, v), 0.0), &mut subs);
                out.extend(subs.iter().map(|t| (s, *t)));
            });
            // pieces of `b` wholly on copper of `a`
            let rings = rings_of(cb);
            for c in &q.chunks {
                for (i, t) in &c.pieces {
                    let Some(v) = rings.get((c.ring0 + i) as usize).and_then(|r| r.first()) else {
                        continue;
                    };
                    subs.clear();
                    p.holding(ca, *v, None, &mut subs);
                    out.extend(subs.iter().map(|s| (*s, *t)));
                }
            }
            out.sort_unstable();
            out.dedup();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::LayerMask;
    use crate::shape::{Poly, Shape, MM};

    fn p(x: Coord, y: Coord) -> Pt {
        Pt::new(x * MM, y * MM)
    }

    fn sq(x0: Coord, y0: Coord, x1: Coord, y1: Coord) -> Vec<Pt> {
        vec![p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)]
    }

    fn part(rings: Vec<Vec<Pt>>) -> Part {
        let mut it = rings.into_iter();
        let outer = it.next().unwrap();
        let holes = it.collect();
        Part::new(LayerMask::single(0), Shape::Polygon(Poly { outer, holes }))
    }

    /// Joints and the pieces touched by a disc of 0.5 mm at each point.
    fn look(rings: Vec<Vec<Pt>>, at: &[Pt]) -> (Vec<(Sub, Sub)>, Vec<Vec<Sub>>) {
        let part = part(rings);
        let (ps, fresh, _) = Pieces::new(0, &part, None, &mut 1);
        let touched = at.iter().map(|c| {
            let mut v = Vec::new();
            let disc = Core::new(CoreKind::Point(*c), 0.5 * MM as f64);
            ps.touched(&part.core, &disc, &mut v);
            v
        });
        let touched = touched.collect();
        (ps.joints(&part.core, &fresh), touched)
    }

    #[test]
    fn an_island_in_a_hole_is_a_piece_of_its_own() {
        let rings = [
            orient(sq(0, 0, 20, 20), [sq(5, 5, 15, 15)].into_iter()),
            orient(sq(8, 8, 12, 12), std::iter::empty()),
        ];
        let at = [p(2, 2), p(10, 10), p(6, 10), p(5, 10), p(12, 10)];
        let (joints, touched) = look(rings.concat(), &at);
        assert!(joints.is_empty());
        assert_eq!(touched, vec![vec![1], vec![2], vec![], vec![1], vec![2]]);
    }

    /// A hole drawn the other way round is still no copper, and no piece cut
    /// off from the outline it lies in.
    #[test]
    fn a_hole_of_the_wrong_turn_changes_nothing() {
        let rings = vec![sq(0, 0, 20, 20), sq(5, 5, 15, 15)];
        let (joints, touched) = look(rings, &[p(2, 2), p(10, 10)]);
        assert_eq!(joints, vec![(1, 2)]);
        assert_eq!(touched, vec![vec![1], vec![]]);
    }

    #[test]
    fn pieces_join_along_an_edge_but_not_in_a_point() {
        let cases = [
            ("side by side", sq(10, 2, 20, 8), true),
            ("in a corner", sq(10, 10, 20, 20), false),
            ("drawn over each other", sq(9, 2, 20, 8), true),
            ("one on the other", sq(2, 2, 8, 8), true),
            ("apart", sq(11, 0, 20, 10), false),
        ];
        for (what, other, want) in cases {
            for (a, b) in [
                (sq(0, 0, 10, 10), other.clone()),
                (other.clone(), sq(0, 0, 10, 10)),
            ] {
                let (joints, _) = look(vec![a, b], &[]);
                assert_eq!(!joints.is_empty(), want, "{what}");
            }
        }
        // a seam snapped by a grid unit on one side
        let off = |g| {
            let mut s = sq(10, 0, 20, 10);
            s[0].x += g;
            s[3].x += g;
            look(vec![sq(0, 0, 10, 10), s], &[]).0.len()
        };
        assert_eq!([off(SEAM_SNAP), off(2 * SEAM_SNAP)], [1, 0]);
    }
}
