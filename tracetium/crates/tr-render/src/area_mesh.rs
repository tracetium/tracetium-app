//! Areas with holes as triangles that are made once and drawn at any zoom, seen from the top or from the bottom – the
//! layers of the fabrication file viewer. The triangles are kept in tiles, so a close view of a large layer only
//! handles what is near the window.

use crate::board::{shape_pts, Tess};
use crate::View;
use egui::epaint::Vertex;
use egui::{Color32, Mesh, Pos2, Rect};
use tr_model::units::{Point, Rect as WRect};
use tr_model::Shape;

/// A tile is closed when it holds this many points.
const TILE_POINTS: usize = 4096;

#[derive(Debug, Clone)]
struct Tile {
    bbox: WRect,
    pos: Vec<[f64; 2]>,
    idx: Vec<u32>,
}

/// Triangles of a set of areas.
#[derive(Debug, Clone)]
pub struct AreaMesh {
    tiles: Vec<Tile>,
    bbox: WRect,
}

impl Default for AreaMesh {
    fn default() -> Self {
        AreaMesh {
            tiles: Vec::new(),
            bbox: WRect::EMPTY,
        }
    }
}

/// The view as seen from the top (`flip` = false) or from the bottom: left and right change places.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SideView {
    /// Pan and zoom, in the mirrored coordinates when `flip` is set.
    pub view: View,
    pub flip: bool,
}

impl SideView {
    /// A board point in the coordinates of [`SideView::view`], and back.
    pub fn mirror(&self, p: Point) -> Point {
        if self.flip {
            Point::new(-p.x, p.y)
        } else {
            p
        }
    }
    pub fn to_screen(&self, p: Point) -> Pos2 {
        self.view.to_screen(self.mirror(p))
    }
    pub fn to_board(&self, s: Pos2) -> Point {
        self.mirror(self.view.to_world(s))
    }
    /// A board rectangle in the coordinates of [`SideView::view`].
    pub fn mirror_rect(&self, r: WRect) -> WRect {
        if r.is_empty() {
            return r;
        }
        WRect::new(self.mirror(r.min), self.mirror(r.max))
    }
    /// The part of the board the window shows.
    pub fn visible(&self) -> WRect {
        self.mirror_rect(self.view.visible())
    }
}

impl AreaMesh {
    pub fn new(shapes: &[Shape]) -> AreaMesh {
        let mut out = AreaMesh::default();
        let cuts = crate::board_cuts::Cuts::default();
        let mut tess = Tess::new(&cuts);
        for s in shapes {
            let (outer, holes) = shape_pts(s);
            tess.polygon(&outer, &holes);
            if tess.pos.len() >= TILE_POINTS {
                out.close(&mut tess);
            }
        }
        out.close(&mut tess);
        out
    }

    fn close(&mut self, tess: &mut Tess<'_>) {
        let (pos, idx, _) = tess.take();
        if idx.is_empty() {
            return;
        }
        let mut bbox = WRect::EMPTY;
        for p in &pos {
            bbox.include(Point::new(p[0] as i64, p[1] as i64));
        }
        self.bbox = self.bbox.union(bbox);
        self.tiles.push(Tile { bbox, pos, idx });
    }

    /// Box around every area; empty for a layer without any.
    pub fn bbox(&self) -> WRect {
        self.bbox
    }

    pub fn triangles(&self) -> usize {
        self.tiles.iter().map(|t| t.idx.len() / 3).sum()
    }

    /// The triangles near the window in screen coordinates.
    pub fn on_screen(&self, side: &SideView, colour: Color32) -> Mesh {
        let mut m = Mesh::default();
        let window = side.visible();
        let c = side.view.screen.center();
        let (cx, cy, s) = (side.view.center.0, side.view.center.1, side.view.scale);
        let sx = if side.flip { -1.0 } else { 1.0 };
        for t in self.tiles.iter().filter(|t| t.bbox.intersects(&window)) {
            let base = m.vertices.len() as u32;
            m.vertices.extend(t.pos.iter().map(|p| Vertex {
                pos: Pos2::new(
                    c.x + ((p[0] * sx - cx) * s) as f32,
                    c.y - ((p[1] - cy) * s) as f32,
                ),
                uv: egui::epaint::WHITE_UV,
                color: colour,
            }));
            m.indices.extend(t.idx.iter().map(|i| base + i));
        }
        m
    }

    /// Does an area cover this screen point? For tests.
    pub fn covers(&self, side: &SideView, at: Pos2) -> bool {
        let m = self.on_screen(side, crate::palette::ACCENT);
        let p = |i: u32| m.vertices[i as usize].pos;
        m.indices.chunks_exact(3).any(|t| {
            let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
            if !Rect::from_points(&[a, b, c]).contains(at) {
                return false;
            }
            let side_of = |a: Pos2, b: Pos2| (b - a).x * (at - a).y - (b - a).y * (at - a).x;
            let d = [side_of(a, b), side_of(b, c), side_of(c, a)];
            d.iter().all(|v| *v >= 0.0) || d.iter().all(|v| *v <= 0.0)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::Contour;

    fn square(x: f64, y: f64, r: f64) -> Contour {
        Contour::from_points(
            [(-r, -r), (r, -r), (r, r), (-r, r)].map(|(a, b)| Point::mm(x + a, y + b)),
        )
    }

    fn view() -> View {
        let mut v = View::new(Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 400.0)));
        v.fit(
            WRect::new(Point::mm(-20.0, -20.0), Point::mm(20.0, 20.0)),
            0.0,
        );
        v
    }

    #[test]
    fn a_hole_stays_open_and_the_bottom_view_is_mirrored() {
        let ring = Shape {
            outer: square(10.0, 5.0, 4.0),
            holes: vec![square(10.0, 5.0, 2.0)],
        };
        let m = AreaMesh::new(&[ring]);
        for flip in [false, true] {
            let side = SideView { view: view(), flip };
            let at = |x, y| m.covers(&side, side.to_screen(Point::mm(x, y)));
            assert!(at(7.0, 5.0) && !at(10.0, 5.0) && !at(-7.0, 5.0));
            let s = side.to_screen(Point::mm(7.0, 5.0));
            assert_eq!(s.x > 200.0, !flip, "left and right change places");
            assert!((side.to_board(s) - Point::mm(7.0, 5.0)).len() < 1e5);
        }
    }

    #[test]
    fn only_tiles_near_the_window_are_drawn() {
        let far: Vec<Shape> = (0..4000)
            .map(|k| Shape::new(square(k as f64 * 3.0, 0.0, 1.0)))
            .collect();
        let m = AreaMesh::new(&far);
        assert_eq!(m.triangles(), 8000);
        let side = SideView {
            view: view(),
            flip: false,
        };
        let drawn = m.on_screen(&side, Color32::WHITE).indices.len() / 3;
        assert!(drawn > 0 && drawn < 4000, "{drawn}");
        assert!(AreaMesh::new(&[]).bbox().is_empty());
    }
}
