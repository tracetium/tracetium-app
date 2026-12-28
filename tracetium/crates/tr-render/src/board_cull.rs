//! What of a layer mesh a frame hands on: only the triangles near the window (QUEUE Q-445).
//!
//! A layer mesh keeps a box around every tessellated shape ([`Piece`]: a track, a pad, one area of a pour). A shape
//! away from the window is skipped as a whole. An area of many triangles that is partly in the window, such as a pour
//! over the whole board, is sorted triangle by triangle. The order of the triangles stays.

use crate::board::LayerMesh;
use crate::view::View;
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{Color32, Pos2, Rect};
use std::ops::Range;
use std::sync::Arc;

/// Distance from the window (points) up to which triangles are kept: more than the rounding of a corner.
const MARGIN: f32 = 2.0;

/// From this many triangles on, the triangles of a shape are looked at one by one.
const MANY: usize = 256;

/// A box in world units.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Area {
    min: [f64; 2],
    max: [f64; 2],
}

impl Area {
    const EMPTY: Area = Area {
        min: [f64::INFINITY; 2],
        max: [f64::NEG_INFINITY; 2],
    };

    fn include(&mut self, p: &[f64; 2]) {
        let [x, y] = *p;
        self.min = [self.min[0].min(x), self.min[1].min(y)];
        self.max = [self.max[0].max(x), self.max[1].max(y)];
    }

    fn of<'a>(points: impl IntoIterator<Item = &'a [f64; 2]>) -> Area {
        let mut a = Area::EMPTY;
        points.into_iter().for_each(|p| a.include(p));
        a
    }

    /// The world box `clip` shows, with [`MARGIN`] around it.
    fn shown(view: &View, clip: Rect) -> Area {
        let (r, c) = (clip.expand(MARGIN), view.screen.center());
        let x = |s: f32| view.center.0 + f64::from(s - c.x) / view.scale;
        let y = |s: f32| view.center.1 - f64::from(s - c.y) / view.scale;
        Area {
            min: [x(r.min.x), y(r.max.y)],
            max: [x(r.max.x), y(r.min.y)],
        }
    }

    /// Is no point of `other` in this box? False when a number is no number: then nothing is left out.
    fn misses(&self, other: &Area) -> bool {
        (0..2).any(|k| other.max[k] < self.min[k] || other.min[k] > self.max[k])
    }

    /// The part of `other` that lies in `self`, 0 to 1 (0 for one without a size).
    fn part_of(&self, other: &Area) -> f64 {
        let along = |k: usize| {
            let common = self.max[k].min(other.max[k]) - self.min[k].max(other.min[k]);
            (common / (other.max[k] - other.min[k])).clamp(0.0, 1.0)
        };
        let part = along(0) * along(1);
        if part.is_finite() {
            part
        } else {
            0.0
        }
    }

    fn contains(&self, other: &Area) -> bool {
        (0..2).all(|k| other.min[k] >= self.min[k] && other.max[k] <= self.max[k])
    }
}

/// One tessellated shape of a layer mesh: the end of its corners and of its indices (it starts where the one before
/// it ends) and the box around it. `holes_end`: likewise the end of its entries in [`Pieces::holes`].
#[derive(Debug, Clone)]
struct Piece {
    pos_end: u32,
    idx_end: u32,
    holes_end: u32,
    area: Area,
}

/// The shapes of a layer mesh in the order of its corners.
#[derive(Debug, Clone)]
pub(crate) struct Pieces {
    list: Vec<Piece>,
    /// Where the holes of a shape start, counted from its first corner.
    holes: Vec<u32>,
    area: Area,
    token: Arc<()>,
}

impl Default for Pieces {
    fn default() -> Self {
        Pieces {
            list: Vec::new(),
            holes: Vec::new(),
            area: Area::EMPTY,
            token: Arc::new(()),
        }
    }
}

impl Pieces {
    pub(crate) fn token(&self) -> &Arc<()> {
        &self.token
    }

    pub(crate) fn bounds(&self) -> [[f64; 2]; 2] {
        [self.area.min, self.area.max]
    }

    /// About how many triangles [`mesh_in`] takes: of a large shape as many as its part in `clip`.
    pub(crate) fn shown_triangles(&self, view: &View, clip: Rect) -> usize {
        let shown = Area::shown(view, clip);
        let end = |p: &Piece| p.idx_end as usize;
        if shown.contains(&self.area) {
            return self.list.last().map_or(0, end) / 3;
        }
        let (mut from, mut n) = (0, 0);
        for p in &self.list {
            if !shown.misses(&p.area) {
                let count = (end(p) - from) / 3;
                n += if count >= MANY {
                    (count as f64 * shown.part_of(&p.area)) as usize
                } else {
                    count
                };
            }
            from = end(p);
        }
        n
    }

    /// Take the corners and indices added since the last call as one shape.
    pub(crate) fn close(&mut self, pos: &[[f64; 2]], idx: &[u32]) {
        self.close_with_holes(pos, idx, &[]);
    }

    /// [`Pieces::close`] for a shape whose holes start at the corners `holes`, counted from its first one.
    pub(crate) fn close_with_holes(&mut self, pos: &[[f64; 2]], idx: &[u32], holes: &[u32]) {
        self.holes.extend_from_slice(holes);
        let start = self.list.last().map_or(0, |p| p.pos_end as usize);
        let area = Area::of(&pos[start..]);
        self.area.include(&area.min);
        self.area.include(&area.max);
        self.list.push(Piece {
            pos_end: pos.len() as u32,
            idx_end: idx.len() as u32,
            holes_end: self.holes.len() as u32,
            area,
        });
    }

    /// The shapes one after the other.
    pub(crate) fn iter(&self) -> impl Iterator<Item = Part<'_>> {
        let (mut p0, mut i0, mut h0) = (0, 0, 0);
        self.list.iter().map(move |p| {
            let (p1, i1, h1) = (p.pos_end as usize, p.idx_end as usize, p.holes_end as usize);
            let part = Part {
                corners: p0..p1,
                idx: i0..i1,
                holes: &self.holes[h0..h1],
            };
            (p0, i0, h0) = (p1, i1, h1);
            part
        })
    }
}

/// Where one shape lies in its layer mesh.
pub(crate) struct Part<'a> {
    pub(crate) corners: Range<usize>,
    pub(crate) idx: Range<usize>,
    /// Where its holes start, counted from its first corner.
    pub(crate) holes: &'a [u32],
}

/// The shapes of `lm` that `keep` names (one entry per shape, in their order) as a mesh of their own; `None` when there
/// are none, or when `keep` does not belong to this mesh.
pub(crate) fn part_of_mesh(lm: &LayerMesh, keep: &[bool]) -> Option<LayerMesh> {
    if keep.len() != lm.pieces.list.len() {
        return None;
    }
    let mut out = LayerMesh::empty(lm.layer, lm.color, lm.kind);
    for (part, keep) in lm.pieces.iter().zip(keep) {
        if *keep {
            let (from, to) = (part.corners.start as u32, out.pos.len() as u32);
            out.pos.extend_from_slice(&lm.pos[part.corners]);
            out.idx
                .extend(lm.idx[part.idx].iter().map(|i| i - from + to));
            out.pieces.close_with_holes(&out.pos, &out.idx, part.holes);
        }
    }
    (!out.idx.is_empty()).then_some(out)
}

/// The triangles of `lm` that reach into `clip` as a screen mesh; `None` when there are none.
pub(crate) fn mesh_in(view: &View, clip: Rect, lm: &LayerMesh, color: Color32) -> Option<Mesh> {
    let c = view.screen.center();
    let (cx, cy, s) = (view.center.0, view.center.1, view.scale);
    let vertex = |p: &[f64; 2]| Vertex {
        pos: Pos2::new(
            c.x + ((p[0] - cx) * s) as f32,
            c.y - ((p[1] - cy) * s) as f32,
        ),
        uv: WHITE_UV,
        color,
    };
    let shown = Area::shown(view, clip);
    let mut m = Mesh::default();
    if shown.contains(&lm.pieces.area) {
        m.vertices = lm.pos.iter().map(vertex).collect();
        m.indices = lm.idx.clone();
    } else {
        let mut number: Vec<u32> = Vec::new();
        let (mut p0, mut i0) = (0, 0);
        for piece in &lm.pieces.list {
            let corners = p0..piece.pos_end as usize;
            let idx = &lm.idx[i0..piece.idx_end as usize];
            (p0, i0) = (corners.end, piece.idx_end as usize);
            if shown.misses(&piece.area) {
                continue;
            }
            if idx.len() / 3 >= MANY && !shown.contains(&piece.area) {
                add_near(&mut m, &mut number, &shown, lm, corners, idx, &vertex);
                continue;
            }
            // the corners of the piece move from `corners.start` to the end of the mesh made so far
            let (from, to) = (corners.start as u32, m.vertices.len() as u32);
            m.vertices.extend(lm.pos[corners].iter().map(vertex));
            m.indices.extend(idx.iter().map(|i| i - from + to));
        }
    }
    (!m.indices.is_empty()).then_some(m)
}

/// Add the triangles `idx` of one shape that reach into `shown`, each of its `corners` once. `number` is scratch
/// space: the place of a corner in `m` plus one, 0 = not used yet.
fn add_near(
    m: &mut Mesh,
    number: &mut Vec<u32>,
    shown: &Area,
    lm: &LayerMesh,
    corners: Range<usize>,
    idx: &[u32],
    vertex: &impl Fn(&[f64; 2]) -> Vertex,
) {
    number.clear();
    number.resize(corners.len(), 0);
    for t in idx.chunks_exact(3) {
        if shown.misses(&Area::of(t.iter().map(|i| &lm.pos[*i as usize]))) {
            continue;
        }
        for i in t {
            let n = &mut number[*i as usize - corners.start];
            if *n == 0 {
                m.vertices.push(vertex(&lm.pos[*i as usize]));
                *n = m.vertices.len() as u32;
            }
            m.indices.push(*n - 1);
        }
    }
}
