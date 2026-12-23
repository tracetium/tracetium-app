//! World (internal units, Y up) ↔ screen (points, Y down) transform with pan / zoom.

use egui::{Pos2, Rect, Vec2};
use tr_model::units::{Coord, Point, Rect as WRect};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    /// Screen points per internal unit.
    pub scale: f64,
    /// World point shown at the screen rect's centre.
    pub center: (f64, f64),
    /// Screen rect of the canvas.
    pub screen: Rect,
}

impl View {
    pub fn new(screen: Rect) -> View {
        View {
            scale: 1e-7,
            center: (0.0, 0.0),
            screen,
        }
    }
    pub fn to_screen(&self, p: Point) -> Pos2 {
        let c = self.screen.center();
        Pos2::new(
            c.x + ((p.x as f64 - self.center.0) * self.scale) as f32,
            c.y - ((p.y as f64 - self.center.1) * self.scale) as f32,
        )
    }
    pub fn to_world(&self, s: Pos2) -> Point {
        let c = self.screen.center();
        Point::new(
            (self.center.0 + (s.x - c.x) as f64 / self.scale).round() as Coord,
            (self.center.1 - (s.y - c.y) as f64 / self.scale).round() as Coord,
        )
    }
    pub fn len(&self, l: Coord) -> f32 {
        (l as f64 * self.scale) as f32
    }
    /// Fit a world rectangle into the screen with a margin (fraction of the screen).
    pub fn fit(&mut self, r: WRect, margin: f32) {
        if r.is_empty() || r.width() <= 0 || r.height() <= 0 {
            return;
        }
        let sw = (self.screen.width() * (1.0 - 2.0 * margin)).max(10.0) as f64;
        let sh = (self.screen.height() * (1.0 - 2.0 * margin)).max(10.0) as f64;
        self.scale = (sw / r.width() as f64).min(sh / r.height() as f64);
        let c = r.center();
        self.center = (c.x as f64, c.y as f64);
    }
    /// Zoom by `factor` keeping the world point under `anchor` (screen) fixed.
    pub fn zoom_at(&mut self, anchor: Pos2, factor: f64) {
        let w = self.to_world(anchor);
        self.scale = (self.scale * factor).clamp(1e-10, 1e-3);
        let after = self.to_world(anchor);
        self.center.0 += (w.x - after.x) as f64;
        self.center.1 += (w.y - after.y) as f64;
    }
    /// Pan by a screen delta.
    pub fn pan(&mut self, d: Vec2) {
        self.center.0 -= d.x as f64 / self.scale;
        self.center.1 += d.y as f64 / self.scale;
    }
    /// Visible world rectangle.
    pub fn visible(&self) -> WRect {
        WRect::new(
            self.to_world(self.screen.left_top()),
            self.to_world(self.screen.right_bottom()),
        )
    }
}
