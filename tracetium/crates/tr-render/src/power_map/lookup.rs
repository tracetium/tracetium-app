//! Finds the triangles of a map mesh near a place without walking through all of them: a grid of squares, each with
//! the triangles whose bounding box touches it. Built once per scene, asked for every arrow in every frame.

use std::ops::RangeInclusive;

/// The grid over one mesh, in world units.
#[derive(Debug, Clone)]
pub(super) struct Lookup {
    min: [f64; 2],
    /// Side of a square.
    side: f64,
    size: [usize; 2],
    /// Where the triangles of a square start in `items`; one more entry than squares.
    start: Vec<usize>,
    items: Vec<u32>,
}

/// Smallest and largest coordinates of a triangle.
pub(super) fn bounds(p: &[[f64; 2]; 3]) -> ([f64; 2], [f64; 2]) {
    let low = |k: usize| p[0][k].min(p[1][k]).min(p[2][k]);
    let high = |k: usize| p[0][k].max(p[1][k]).max(p[2][k]);
    ([low(0), low(1)], [high(0), high(1)])
}

/// True when `q` lies in the triangle or on its border.
fn contains(p: &[[f64; 2]; 3], q: [f64; 2]) -> bool {
    let side =
        |a: [f64; 2], b: [f64; 2]| (b[0] - a[0]) * (q[1] - a[1]) - (b[1] - a[1]) * (q[0] - a[0]);
    let d = [side(p[0], p[1]), side(p[1], p[2]), side(p[2], p[0])];
    d.iter().all(|v| *v >= 0.0) || d.iter().all(|v| *v <= 0.0)
}

fn corners(pos: &[[f64; 2]], t: [u32; 3]) -> [[f64; 2]; 3] {
    t.map(|i| pos[i as usize])
}

impl Lookup {
    /// About two triangles per square; larger squares when long thin triangles would fill the grid.
    pub(super) fn new(pos: &[[f64; 2]], triangles: &[[u32; 3]]) -> Lookup {
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        for p in pos {
            for k in 0..2 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        if triangles.is_empty() || pos.is_empty() {
            (min, max) = ([0.0; 2], [0.0; 2]);
        }
        let extent = [0, 1].map(|k| (max[k] - min[k]).max(1.0));
        let squares = (triangles.len() / 2).max(1) as f64;
        // not smaller than the longer side / squares: a thin strip must not get millions of squares along it
        let mut side = (extent[0] * extent[1] / squares)
            .sqrt()
            .max(extent[0].max(extent[1]) / squares);
        loop {
            let size = extent.map(|e| (e / side) as usize + 1);
            let mut grid = Lookup {
                min,
                side,
                size,
                start: vec![0; size[0] * size[1] + 1],
                items: Vec::new(),
            };
            let mut total = 0usize;
            for t in triangles {
                let (a, b) = bounds(&corners(pos, *t));
                for i in grid.squares(a, b) {
                    grid.start[i + 1] += 1;
                    total += 1;
                }
                if total > 16 * triangles.len() {
                    break;
                }
            }
            if total > 16 * triangles.len() && size != [1, 1] {
                side *= 2.0;
                continue;
            }
            for i in 1..grid.start.len() {
                grid.start[i] += grid.start[i - 1];
            }
            let mut next = grid.start.clone();
            grid.items = vec![0; total];
            for (k, t) in (0u32..).zip(triangles) {
                let (a, b) = bounds(&corners(pos, *t));
                for i in grid.squares(a, b) {
                    grid.items[next[i]] = k;
                    next[i] += 1;
                }
            }
            return grid;
        }
    }

    /// Columns (`k` = 0) or rows (`k` = 1) between two coordinates; a coordinate outside counts as the border.
    fn span(&self, k: usize, a: f64, b: f64) -> RangeInclusive<usize> {
        // float → integer casts saturate, negative values become 0
        let at = |v: f64| (((v - self.min[k]) / self.side) as usize).min(self.size[k] - 1);
        at(a)..=at(b)
    }

    fn squares(&self, a: [f64; 2], b: [f64; 2]) -> impl Iterator<Item = usize> {
        let (columns, w) = (self.span(0, a[0], b[0]), self.size[0]);
        self.span(1, a[1], b[1])
            .flat_map(move |y| columns.clone().map(move |x| y * w + x))
    }

    /// The part of the box from `a` to `b` that the grid covers.
    fn overlaps(&self, a: [f64; 2], b: [f64; 2]) -> bool {
        (0..2).all(|k| b[k] >= self.min[k] && a[k] <= self.min[k] + self.side * self.size[k] as f64)
    }

    /// The triangle that contains `q`.
    pub(super) fn at(
        &self,
        pos: &[[f64; 2]],
        triangles: &[[u32; 3]],
        q: [f64; 2],
    ) -> Option<usize> {
        if !self.overlaps(q, q) {
            return None;
        }
        let square = self.squares(q, q).next()?;
        self.items[self.start[square]..self.start[square + 1]]
            .iter()
            .map(|i| *i as usize)
            .find(|i| contains(&corners(pos, triangles[*i]), q))
    }

    /// The triangle whose middle lies in the box from `a` to `b` and nearest to the middle of that box, with that
    /// middle and its squared distance.
    pub(super) fn nearest_in(
        &self,
        pos: &[[f64; 2]],
        triangles: &[[u32; 3]],
        a: [f64; 2],
        b: [f64; 2],
    ) -> Option<(usize, [f64; 2], f64)> {
        if !self.overlaps(a, b) {
            return None;
        }
        let c = [0, 1].map(|k| (a[k] + b[k]) / 2.0);
        let mut best: Option<(usize, [f64; 2], f64)> = None;
        for y in self.span(1, a[1], b[1]) {
            let columns = self.span(0, a[0], b[0]);
            // the squares of one row lie side by side in `items`
            let row = y * self.size[0];
            let items = self.start[row + columns.start()]..self.start[row + columns.end() + 1];
            for i in &self.items[items] {
                let p = corners(pos, triangles[*i as usize]);
                let g = [0, 1].map(|k| (p[0][k] + p[1][k] + p[2][k]) / 3.0);
                if (0..2).any(|k| g[k] < a[k] || g[k] >= b[k]) {
                    continue;
                }
                let d = (g[0] - c[0]).powi(2) + (g[1] - c[1]).powi(2);
                if best.is_none_or(|x| d < x.2) {
                    best = Some((*i as usize, g, d));
                }
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A square plate of `n` x `n` squares of side 100, split in two triangles each.
    fn plate(n: u32) -> (Vec<[f64; 2]>, Vec<[u32; 3]>) {
        let w = n + 1;
        let pos = (0..w * w)
            .map(|i| [f64::from(i % w) * 100.0, f64::from(i / w) * 100.0])
            .collect();
        let mut t = Vec::new();
        for y in 0..n {
            for x in 0..n {
                let a = y * w + x;
                t.push([a, a + 1, a + w + 1]);
                t.push([a, a + w + 1, a + w]);
            }
        }
        (pos, t)
    }

    #[test]
    fn the_grid_finds_what_a_walk_through_all_triangles_finds() {
        let (pos, t) = plate(13);
        let grid = Lookup::new(&pos, &t);
        for i in 0..400 {
            // places inside, on the border and outside
            let q = [
                f64::from(i % 20) * 77.0 - 60.0,
                f64::from(i / 20) * 77.0 - 60.0,
            ];
            let walk = t.iter().any(|t| contains(&corners(&pos, *t), q));
            let found = grid.at(&pos, &t, q);
            assert_eq!(found.is_some(), walk, "{q:?}");
            assert!(found.is_none_or(|f| contains(&corners(&pos, t[f]), q)));

            let (a, b) = (q, [q[0] + 250.0, q[1] + 130.0]);
            let c = [q[0] + 125.0, q[1] + 65.0];
            let walk = t
                .iter()
                .map(|t| {
                    let p = corners(&pos, *t);
                    [0, 1].map(|k| (p[0][k] + p[1][k] + p[2][k]) / 3.0)
                })
                .filter(|g| (0..2).all(|k| g[k] >= a[k] && g[k] < b[k]))
                .map(|g| (g[0] - c[0]).powi(2) + (g[1] - c[1]).powi(2))
                .min_by(f64::total_cmp);
            assert_eq!(grid.nearest_in(&pos, &t, a, b).map(|x| x.2), walk);
        }
    }

    #[test]
    fn long_thin_triangles_do_not_fill_the_grid() {
        let n = 3000u32;
        let mut pos = vec![[0.0, 0.0]];
        pos.extend((0..=n).map(|i| [1e9, f64::from(i) * 1e6]));
        let t: Vec<[u32; 3]> = (1..=n).map(|i| [0, i, i + 1]).collect();
        let grid = Lookup::new(&pos, &t);
        assert!(grid.items.len() <= 16 * t.len());
        assert!(grid.at(&pos, &t, [0.9e9, 1e9]).is_some());
    }

    #[test]
    fn an_empty_mesh_has_nothing_anywhere() {
        let grid = Lookup::new(&[], &[]);
        assert_eq!(grid.at(&[], &[], [0.0, 0.0]), None);
        assert!(grid
            .nearest_in(&[], &[], [-1.0, -1.0], [1.0, 1.0])
            .is_none());
    }
}
