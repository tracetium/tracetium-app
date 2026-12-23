//! The triangles of a map mesh in tiles, so that a frame hands on only the copper near the window. Whole tiles are
//! taken or left: sorting single triangles in every frame costs more than drawing a few too many.

use super::lookup::bounds;
use egui::epaint::{Mesh, Vertex};

/// Triangles per tile on average.
const TILE: usize = 1024;

/// Neighbouring triangles with their corners.
#[derive(Debug, Clone)]
pub(super) struct Tile {
    /// Box around the triangles, world units.
    min: [f64; 2],
    max: [f64; 2],
    /// Corners of the mesh this tile uses, each once.
    corners: Vec<u32>,
    /// Three entries per triangle: places in `corners`.
    indices: Vec<u32>,
    /// Triangles of the mesh above the limit.
    pub(super) above_limit: Vec<u32>,
}

impl Tile {
    /// Every triangle of the mesh in exactly one tile.
    pub(super) fn split(
        pos: &[[f64; 2]],
        triangles: &[[u32; 3]],
        above_limit: &[bool],
    ) -> Vec<Tile> {
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        for p in pos {
            for k in 0..2 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        if triangles.is_empty() {
            return Vec::new();
        }
        let extent = [0, 1].map(|k| (max[k] - min[k]).max(1.0));
        let count = triangles.len().div_ceil(TILE) as f64;
        // a long strip is cut along its length only
        let side = (extent[0] * extent[1] / count)
            .sqrt()
            .max(extent[0].max(extent[1]) / count);
        let columns = (extent[0] / side) as usize + 1;
        let square = |t: &[u32; 3]| {
            let p = t.map(|i| pos[i as usize]);
            // the middle lies inside the box around the mesh, so both are small and not negative
            let at = |k: usize| ((p[0][k] + p[1][k] + p[2][k]) / 3.0 - min[k]).max(0.0) / side;
            at(1) as usize * columns + at(0) as usize
        };
        let mut order: Vec<(usize, u32)> = triangles.iter().map(square).zip(0..).collect();
        order.sort_unstable();

        const NONE: u32 = u32::MAX;
        let mut number = vec![NONE; pos.len()];
        order
            .chunk_by(|a, b| a.0 == b.0)
            .map(|part| {
                let mut tile = Tile {
                    min: [f64::INFINITY; 2],
                    max: [f64::NEG_INFINITY; 2],
                    corners: Vec::new(),
                    indices: Vec::with_capacity(3 * part.len()),
                    above_limit: Vec::new(),
                };
                for (_, i) in part {
                    let t = triangles[*i as usize];
                    let (low, high) = bounds(&t.map(|k| pos[k as usize]));
                    for k in 0..2 {
                        tile.min[k] = tile.min[k].min(low[k]);
                        tile.max[k] = tile.max[k].max(high[k]);
                    }
                    for k in t {
                        let n = &mut number[k as usize];
                        if *n == NONE {
                            *n = tile.corners.len() as u32;
                            tile.corners.push(k);
                        }
                        tile.indices.push(*n);
                    }
                    if above_limit[*i as usize] {
                        tile.above_limit.push(*i);
                    }
                }
                for k in &tile.corners {
                    number[*k as usize] = NONE;
                }
                tile
            })
            .collect()
    }

    /// True when the tile reaches into the box from `a` to `b`.
    pub(super) fn reaches(&self, a: [f64; 2], b: [f64; 2]) -> bool {
        (0..2).all(|k| self.max[k] >= a[k] && self.min[k] <= b[k])
    }

    /// Number of triangles.
    pub(super) fn len(&self) -> usize {
        self.indices.len() / 3
    }

    /// Adds the triangles to `mesh`; `vertex` gives the vertex of a corner of the map mesh.
    pub(super) fn add_to(&self, mesh: &mut Mesh, vertex: impl Fn(usize) -> Vertex) {
        let first = mesh.vertices.len() as u32;
        mesh.vertices
            .extend(self.corners.iter().map(|k| vertex(*k as usize)));
        mesh.indices.extend(self.indices.iter().map(|i| first + i));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Color32, Pos2};

    #[test]
    fn the_tiles_together_are_the_mesh_and_each_is_small() {
        // a plate of 100 x 100 squares with two triangles each
        let w = 101u32;
        let pos: Vec<[f64; 2]> = (0..w * w)
            .map(|i| [f64::from(i % w), f64::from(i / w)])
            .collect();
        let mut triangles = Vec::new();
        for i in (0..w * (w - 1)).filter(|i| i % w != w - 1) {
            triangles.push([i, i + 1, i + w + 1]);
            triangles.push([i, i + w + 1, i + w]);
        }
        let above: Vec<bool> = (0..triangles.len()).map(|i| i % 5 == 0).collect();
        let tiles = Tile::split(&pos, &triangles, &above);
        assert!(tiles.len() > 10);
        let mut all = Vec::new();
        let mut marked: Vec<u32> = Vec::new();
        for t in &tiles {
            assert!(t.len() < 3 * TILE, "{}", t.len());
            let mut mesh = Mesh::default();
            t.add_to(&mut mesh, |k| Vertex {
                pos: Pos2::new(pos[k][0] as f32, pos[k][1] as f32),
                uv: Pos2::ZERO,
                color: Color32::WHITE,
            });
            for i in mesh.indices.chunks_exact(3) {
                all.push([i[0], i[1], i[2]].map(|i| {
                    let p = mesh.vertices[i as usize].pos;
                    p.y as u32 * w + p.x as u32
                }));
                let p = mesh.vertices[i[0] as usize].pos;
                let p = [f64::from(p.x), f64::from(p.y)];
                assert!(t.reaches(p, p));
            }
            marked.extend(&t.above_limit);
        }
        all.sort_unstable();
        triangles.sort_unstable();
        assert_eq!(all, triangles);
        marked.sort_unstable();
        assert!(marked.iter().enumerate().all(|(n, i)| *i == 5 * n as u32));
        assert_eq!(marked.len(), triangles.len() / 5);
    }
}
