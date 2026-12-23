//! Uniform-grid edge index for the pour's per-tile existence / winding
//! queries (run 76). Building an rstar tree of a tile's copper or opened
//! edges (bulk load: recursive partition + sort) was ~10 % of a corpus-settings
//! pour's CPU, for a few dozen queries per tile. The grid is built in two
//! linear passes (count, fill – CSR layout, no reallocation).
//!
//! Exactness: every query selects exactly the items the corresponding rstar
//! query selects – the same `rstar` predicates (`distance_2_if_less_or_equal`,
//! `AABB::intersects`) decide on the candidates, the grid only narrows them
//! (an item lies in every cell its envelope's clamped cell range covers, and
//! the cell mapping is monotone). [`EdgeGrid::within`] and
//! [`EdgeGrid::intersecting`] may yield an item more than once and in another
//! order than rstar – callers use them for `any` / `next().is_some()` only;
//! [`EdgeGrid::ray_right`] and [`EdgeGrid::intersecting_unique`] yield each
//! item once (for winding sums / counts). [`EdgeGrid::nearest_within`] is the
//! nearest item when it is unique (rstar's own choice among tied items depends
//! on its tree layout – callers fall back to their rstar tree on
//! [`Nearest::Tie`]).

use rstar::primitives::{GeomWithData, Line};
use rstar::{Envelope, PointDistance, RTreeObject, AABB};

type L = Line<[f64; 2]>;

/// Result of [`EdgeGrid::nearest_within`].
pub enum Nearest<'a, T> {
    /// No item within the radius.
    None,
    /// The nearest item, at least a relative [`TIE_REL`] nearer than any other.
    One(&'a T),
    /// Two or more items (nearly) equally near: ask rstar.
    Tie,
}

/// Relative squared-distance margin under which two items count as tied.
pub const TIE_REL: f64 = 1e-9;

/// Edges (with data `D`) in a uniform grid over their envelopes' bbox.
pub struct EdgeGrid<D> {
    items: Vec<GeomWithData<L, D>>,
    envs: Vec<AABB<[f64; 2]>>,
    x0: f64,
    y0: f64,
    inv_sx: f64,
    inv_sy: f64,
    nx: usize,
    ny: usize,
    start: Vec<u32>,
    idx: Vec<u32>,
}

impl<D> EdgeGrid<D> {
    /// Average items per cell the grid is sized for.
    const PER_CELL: usize = 4;
    const MAX_SIDE: usize = 512;

    pub fn new(items: Vec<GeomWithData<L, D>>) -> Self {
        let envs: Vec<AABB<[f64; 2]>> = items.iter().map(|e| e.envelope()).collect();
        let (mut lo, mut hi) = ([f64::MAX, f64::MAX], [f64::MIN, f64::MIN]);
        for e in &envs {
            let (a, b) = (e.lower(), e.upper());
            lo = [lo[0].min(a[0]), lo[1].min(a[1])];
            hi = [hi[0].max(b[0]), hi[1].max(b[1])];
        }
        let n = items.len();
        let (w, h) = if n == 0 {
            (1.0, 1.0)
        } else {
            ((hi[0] - lo[0]).max(1.0), (hi[1] - lo[1]).max(1.0))
        };
        if n == 0 {
            lo = [0.0, 0.0];
        }
        // cells ≈ n / PER_CELL, aspect of the bbox
        let cells = (n / Self::PER_CELL).max(1) as f64;
        let side = (cells * w / h).sqrt();
        let nx = (side.ceil() as usize).clamp(1, Self::MAX_SIDE);
        let ny = ((cells / nx as f64).ceil() as usize).clamp(1, Self::MAX_SIDE);
        let mut g = EdgeGrid {
            items,
            envs,
            x0: lo[0],
            y0: lo[1],
            inv_sx: nx as f64 / w,
            inv_sy: ny as f64 / h,
            nx,
            ny,
            start: vec![0; nx * ny + 1],
            idx: Vec::new(),
        };
        for e in &g.envs {
            let (cx0, cx1, cy0, cy1) = g.range(e.lower(), e.upper());
            for cy in cy0..=cy1 {
                for cx in cx0..=cx1 {
                    g.start[cy * nx + cx + 1] += 1;
                }
            }
        }
        for k in 0..nx * ny {
            g.start[k + 1] += g.start[k];
        }
        let mut fill: Vec<u32> = g.start[..nx * ny].to_vec();
        g.idx = vec![0; g.start[nx * ny] as usize];
        for (i, e) in g.envs.iter().enumerate() {
            let (cx0, cx1, cy0, cy1) = g.range(e.lower(), e.upper());
            for cy in cy0..=cy1 {
                for cx in cx0..=cx1 {
                    let c = cy * nx + cx;
                    g.idx[fill[c] as usize] = i as u32;
                    fill[c] += 1;
                }
            }
        }
        g
    }

    #[inline]
    fn cx(&self, x: f64) -> usize {
        let v = ((x - self.x0) * self.inv_sx).floor();
        if v.is_nan() || v < 0.0 {
            0
        } else {
            (v as usize).min(self.nx - 1)
        }
    }

    #[inline]
    fn cy(&self, y: f64) -> usize {
        let v = ((y - self.y0) * self.inv_sy).floor();
        if v.is_nan() || v < 0.0 {
            0
        } else {
            (v as usize).min(self.ny - 1)
        }
    }

    #[inline]
    fn range(&self, lo: [f64; 2], hi: [f64; 2]) -> (usize, usize, usize, usize) {
        (
            self.cx(lo[0]),
            self.cx(hi[0]),
            self.cy(lo[1]),
            self.cy(hi[1]),
        )
    }

    fn cell(&self, cx: usize, cy: usize) -> &[u32] {
        let c = cy * self.nx + cx;
        &self.idx[self.start[c] as usize..self.start[c + 1] as usize]
    }

    fn candidates(&self, lo: [f64; 2], hi: [f64; 2]) -> impl Iterator<Item = usize> + '_ {
        let (cx0, cx1, cy0, cy1) = self.range(lo, hi);
        (cy0..=cy1).flat_map(move |cy| {
            (cx0..=cx1).flat_map(move |cx| self.cell(cx, cy).iter().map(|&i| i as usize))
        })
    }

    /// Items rstar's `locate_within_distance(p, r2)` selects (repeats possible).
    pub fn within(&self, p: [f64; 2], r2: f64) -> impl Iterator<Item = &GeomWithData<L, D>> + '_ {
        // every selected item's envelope lies within sqrt(r2) of p; pad the
        // box for the rounding of the square root
        let r = if r2 > 0.0 {
            r2.sqrt() * (1.0 + 1e-9) + 1e-9
        } else {
            1e-9
        };
        let none = self.items.is_empty();
        self.candidates([p[0] - r, p[1] - r], [p[0] + r, p[1] + r])
            .filter(move |_| !none)
            .filter(move |&i| self.items[i].distance_2_if_less_or_equal(&p, r2).is_some())
            .map(move |i| &self.items[i])
    }

    /// rstar's `nearest_neighbor(p)` when that lies within `r2` (squared) of
    /// `p` and is unique; `Nearest::None` when no item lies within `r2`.
    pub fn nearest_within(&self, p: [f64; 2], r2: f64) -> Nearest<'_, GeomWithData<L, D>> {
        if self.items.is_empty() {
            return Nearest::None;
        }
        let r = if r2 > 0.0 {
            r2.sqrt() * (1.0 + 1e-9) + 1e-9
        } else {
            1e-9
        };
        let mut best: Option<(f64, usize)> = None;
        let mut second = f64::MAX;
        for i in self.candidates([p[0] - r, p[1] - r], [p[0] + r, p[1] + r]) {
            let Some(d) = self.items[i].distance_2_if_less_or_equal(&p, r2) else {
                continue;
            };
            match best {
                Some((_, bi)) if bi == i => {}
                Some((bd, _)) if d < bd => {
                    second = bd;
                    best = Some((d, i));
                }
                Some(_) => second = second.min(d),
                None => best = Some((d, i)),
            }
        }
        match best {
            None => Nearest::None,
            Some((bd, _)) if second <= bd + bd * TIE_REL + 1e-18 => Nearest::Tie,
            Some((_, bi)) => Nearest::One(&self.items[bi]),
        }
    }

    /// Items rstar's `locate_in_envelope_intersecting(q)` selects, each once
    /// (ascending item order).
    pub fn intersecting_unique(&self, q: AABB<[f64; 2]>) -> Vec<&GeomWithData<L, D>> {
        if self.items.is_empty() {
            return Vec::new();
        }
        let mut v: Vec<usize> = self
            .candidates(q.lower(), q.upper())
            .filter(|&i| self.envs[i].intersects(&q))
            .collect();
        v.sort_unstable();
        v.dedup();
        v.into_iter().map(|i| &self.items[i]).collect()
    }

    /// Items rstar's `locate_in_envelope_intersecting(q)` selects (repeats possible).
    pub fn intersecting(
        &self,
        q: AABB<[f64; 2]>,
    ) -> impl Iterator<Item = &GeomWithData<L, D>> + '_ {
        let none = self.items.is_empty();
        self.candidates(q.lower(), q.upper())
            .filter(move |_| !none)
            .filter(move |&i| self.envs[i].intersects(&q))
            .map(move |i| &self.items[i])
    }

    /// Items whose envelope meets the ray from `c` to +x (rstar:
    /// `locate_in_envelope_intersecting(AABB::from_corners(c, [f64::MAX, c[1]]))`),
    /// each once.
    pub fn ray_right(&self, c: [f64; 2]) -> impl Iterator<Item = &GeomWithData<L, D>> + '_ {
        let ray = AABB::from_corners(c, [f64::MAX, c[1]]);
        let k0 = self.cx(c[0]);
        let cy = self.cy(c[1]);
        let none = self.items.is_empty();
        (k0..self.nx)
            .filter(move |_| !none)
            .flat_map(move |cx| self.cell(cx, cy).iter().map(move |&i| (cx, i as usize)))
            .filter(move |&(cx, i)| {
                let e = &self.envs[i];
                // counted in the first scanned cell of its range only
                e.intersects(&ray) && cx == self.cx(e.lower()[0]).max(k0)
            })
            .map(move |(_, i)| &self.items[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstar::RTree;

    fn rng(seed: &mut u64) -> f64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        (*seed >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Same selections as rstar on random segments (short, long, degenerate,
    /// axis-parallel) and random queries, incl. queries outside the bbox.
    #[test]
    fn matches_rstar() {
        let mut s = 0x9e37_79b9_7f4a_7c15u64;
        for round in 0..40 {
            let n = [0, 1, 2, 7, 50, 400][round % 6];
            let mut items = Vec::new();
            for k in 0..n {
                let a = [rng(&mut s) * 1e6, rng(&mut s) * 1e6];
                let len = [0.0, 10.0, 1e3, 1e5, 9e5][k % 5];
                let ang = rng(&mut s) * 6.3;
                let b = match k % 7 {
                    0 => [a[0] + len, a[1]],
                    1 => [a[0], a[1] + len],
                    _ => [a[0] + len * ang.cos(), a[1] + len * ang.sin()],
                };
                items.push(GeomWithData::new(Line::new(a, b), k));
            }
            let tree = RTree::bulk_load(items.clone());
            let grid = EdgeGrid::new(items.clone());
            let ids = |v: Vec<usize>| {
                let mut v = v;
                v.sort();
                v.dedup();
                v
            };
            for _ in 0..200 {
                let p = [rng(&mut s) * 1.4e6 - 2e5, rng(&mut s) * 1.4e6 - 2e5];
                // exact grid-line / vertex hits too
                let p = if rng(&mut s) < 0.2 && n > 0 {
                    items[(rng(&mut s) * n as f64) as usize].geom().from
                } else {
                    p
                };
                let r = [0.0, 1.0, 1e3, 5e4, 3e5][(rng(&mut s) * 5.0) as usize];
                let r2 = r * r;
                assert_eq!(
                    ids(tree.locate_within_distance(p, r2).map(|e| e.data).collect()),
                    ids(grid.within(p, r2).map(|e| e.data).collect())
                );
                let q = AABB::from_corners(p, [p[0] + r, p[1] + r * 0.5]);
                assert_eq!(
                    ids(tree
                        .locate_in_envelope_intersecting(q)
                        .map(|e| e.data)
                        .collect()),
                    ids(grid.intersecting(q).map(|e| e.data).collect())
                );
                let mut want: Vec<usize> = tree
                    .locate_in_envelope_intersecting(q)
                    .map(|e| e.data)
                    .collect();
                want.sort();
                assert_eq!(
                    want,
                    grid.intersecting_unique(q)
                        .iter()
                        .map(|e| e.data)
                        .collect::<Vec<_>>()
                );
                match grid.nearest_within(p, r2) {
                    Nearest::None => assert!(tree
                        .nearest_neighbor(p)
                        .is_none_or(|e| e.distance_2(&p) > r2)),
                    Nearest::One(e) => {
                        assert_eq!(tree.nearest_neighbor(p).map(|t| t.data), Some(e.data))
                    }
                    Nearest::Tie => {
                        let d = tree.nearest_neighbor(p).unwrap().distance_2(&p);
                        assert!(
                            tree.locate_within_distance(p, d * (1.0 + 2.0 * TIE_REL) + 1e-18)
                                .count()
                                >= 2
                        );
                    }
                }
                let mut want: Vec<usize> = tree
                    .locate_in_envelope_intersecting(AABB::from_corners(p, [f64::MAX, p[1]]))
                    .map(|e| e.data)
                    .collect();
                let mut got: Vec<usize> = grid.ray_right(p).map(|e| e.data).collect();
                want.sort();
                got.sort();
                assert_eq!(want, got, "ray from {p:?}");
            }
        }
    }
}
