//! 3D bodies in the 2D board view (QUEUE Q-437), as measured in the reference tool: the stored outline of the body
//! as a thin line and a 45° hatch inside it, both in the colour of the body's layer and see-through, so what lies
//! below stays visible. The outline comes from the file ([`tr_model::pcb::ComponentBody::outline`]: the contour of
//! an extruded body, the turned rectangle of a model); the body's own 3D colour and opacity have no effect here.
//!
//! Line width and hatch period are constant on the screen (device pixels), so a body cannot be a mesh in board units
//! like the other objects ([`crate::board::LayerMesh`]): it is laid out for the view in every frame.

use crate::board::LayerMesh;
use crate::view::View;
use crate::viewcfg::{ObjClass, ViewStyle};
use crate::PaintStats;
use egui::epaint::{Mesh, Vertex};
use egui::{Color32, Painter, Pos2, Shape, Stroke};
use tr_model::layer::{Layer, Side};
use tr_model::pcb::ComponentBody;

/// Distance of the hatch lines, horizontally and vertically (device pixels).
pub const HATCH_PERIOD: f64 = 8.0;
/// Width of the outline (device pixels).
pub const LINE_PX: f32 = 1.0;
/// Share of the layer colour the hatch lines are drawn with (measured peak 154 of 255).
pub const HATCH_STRENGTH: f32 = 154.0 / 255.0;
/// Share of the layer colour the outline is drawn with (measured 195 of 255; 175 at 10 %, 97 at 50 % transparency).
pub const OUTLINE_STRENGTH: f32 = 195.0 / 255.0;

/// One body of a board scene.
#[derive(Debug, Clone, PartialEq)]
pub struct BodyShape {
    /// Raw id of the body.
    pub id: u64,
    pub layer: Layer,
    /// Outline in board units, closed (the first point is not repeated).
    pub ring: Vec<[f64; 2]>,
}

/// The 2D shape of a body; `None` when the file stores no outline for it (nothing is invented from the model).
pub(crate) fn shape_of(body: &ComponentBody) -> Option<BodyShape> {
    let mut ring: Vec<[f64; 2]> = body
        .outline
        .flatten(tr_model::units::um(5.0))
        .into_iter()
        .map(|p| [p.x as f64, p.y as f64])
        .collect();
    ring.dedup();
    if ring.len() > 1 && ring.first() == ring.last() {
        ring.pop();
    }
    (ring.len() >= 3).then_some(BodyShape {
        id: body.id.0,
        layer: body.layer,
        ring,
    })
}

/// A mesh drawn over the bodies of the active layer `current`: what lies on that layer itself, the pads, and
/// everything the scene draws above the copper (multi-layer, top overlay …). In the paint order of
/// [`crate::board::paint_layers`] these meshes are the last ones. The copper below stays under the body.
pub(crate) fn over_active_body(m: &LayerMesh, current: Option<Layer>) -> bool {
    Some(m.layer) == current
        || match m.layer {
            Layer::Copper(0) => m.kind == Some(ObjClass::Pads),
            Layer::MultiLayer
            | Layer::Paste(Side::Top)
            | Layer::SolderMask(Side::Top)
            | Layer::Overlay(Side::Top)
            | Layer::KeepOut => true,
            Layer::Copper(_)
            | Layer::Paste(Side::Bottom)
            | Layer::SolderMask(Side::Bottom)
            | Layer::Overlay(Side::Bottom)
            | Layer::Mechanical(_)
            | Layer::DrillGuide
            | Layer::DrillDrawing => false,
        }
}

/// How the bodies of one frame are drawn.
pub(crate) struct BodyPainter<'a> {
    pub painter: &'a Painter,
    pub view: &'a View,
    pub visible: &'a dyn Fn(Layer) -> bool,
    pub current: Option<Layer>,
    pub style: &'a ViewStyle,
    /// Colour of a layer.
    pub color: &'a dyn Fn(Layer) -> Color32,
}

impl BodyPainter<'_> {
    /// Draw the bodies on the active layer (`active`) or those on all other layers.
    pub(crate) fn paint(&self, bodies: &[BodyShape], active: bool, st: &mut PaintStats) {
        let mut shown = bodies
            .iter()
            .filter(|b| (Some(b.layer) == self.current) == active && (self.visible)(b.layer))
            .peekable();
        if shown.peek().is_none() {
            return;
        }
        if !self.style.shown(ObjClass::Bodies) {
            st.hidden_kinds += 1;
            return;
        }
        let opacity = self.style.opacity(ObjClass::Bodies);
        if opacity < 1.0 {
            st.see_through += 1;
        }
        let draft = self.style.look(ObjClass::Bodies).draft;
        let ppp = self.painter.ctx().pixels_per_point() as f64;
        let phase = hatch_phase(self.view, ppp);
        let clip = self.view.screen.intersect(self.painter.clip_rect());
        for b in shown {
            st.bodies += 1;
            let px: Vec<[f64; 2]> = b.ring.iter().map(|p| to_px(self.view, *p, ppp)).collect();
            let at = |p: &[f64; 2]| Pos2::new((p[0] / ppp) as f32, (p[1] / ppp) as f32);
            let ring: Vec<Pos2> = px.iter().map(at).collect();
            if !egui::Rect::from_points(&ring).expand(2.0).intersects(clip) {
                st.culled += 1;
                continue;
            }
            let col = (self.color)(b.layer);
            if !draft {
                st.hatched_bodies += 1;
                let lines = hatch(
                    &px,
                    phase,
                    [
                        clip.left() as f64 * ppp,
                        clip.top() as f64 * ppp,
                        clip.right() as f64 * ppp,
                        clip.bottom() as f64 * ppp,
                    ],
                );
                let m = hatch_mesh(&lines, ppp, col.gamma_multiply(HATCH_STRENGTH * opacity));
                if !m.is_empty() {
                    self.painter.add(Shape::mesh(m));
                }
            }
            self.painter.add(Shape::closed_line(
                ring,
                Stroke::new(
                    LINE_PX / ppp as f32,
                    col.gamma_multiply(OUTLINE_STRENGTH * opacity),
                ),
            ));
        }
    }
}

/// Board point → device pixels.
fn to_px(view: &View, p: [f64; 2], ppp: f64) -> [f64; 2] {
    let c = view.screen.center();
    [
        (c.x as f64 + (p[0] - view.center.0) * view.scale) * ppp,
        (c.y as f64 - (p[1] - view.center.1) * view.scale) * ppp,
    ]
}

/// The `x − y` of one hatch line in device pixels: the line nearest to the board origin, on whole pixels – one
/// lattice for every body, it moves with the board and its lines run through pixel centres.
fn hatch_phase(view: &View, ppp: f64) -> f64 {
    let o = to_px(view, [0.0, 0.0], ppp);
    (o[0] - o[1]).round().rem_euclid(HATCH_PERIOD)
}

/// The hatch lines inside `ring` (even-odd, device pixels): lines down to the right at 45°, `x − y = phase + n ·`
/// [`HATCH_PERIOD`], cut to `clip` (left, top, right, bottom).
pub fn hatch(ring: &[[f64; 2]], phase: f64, clip: [f64; 4]) -> Vec<[[f64; 2]; 2]> {
    let [left, top, right, bottom] = clip;
    // in u = x − y, v = x + y a hatch line is a line of constant u
    let uv = |p: &[f64; 2]| (p[0] - p[1], p[0] + p[1]);
    let (lo, hi) = (left - bottom, right - top);
    let mut cuts: Vec<(i64, f64)> = Vec::new();
    for (i, p) in ring.iter().enumerate() {
        let ((u0, v0), (u1, v1)) = (uv(p), uv(&ring[(i + 1) % ring.len()]));
        // half open: a corner on a line counts once per side change
        let (a, b) = (u0.min(u1), u0.max(u1));
        let first = ((a.max(lo) - phase) / HATCH_PERIOD).ceil() as i64;
        let last = ((b.min(hi) - phase) / HATCH_PERIOD).floor() as i64;
        for k in first..=last {
            let u = phase + k as f64 * HATCH_PERIOD;
            if u < b {
                cuts.push((k, v0 + (u - u0) / (u1 - u0) * (v1 - v0)));
            }
        }
    }
    cuts.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut out = Vec::new();
    for c in cuts.chunks_exact(2) {
        let u = phase + c[0].0 as f64 * HATCH_PERIOD;
        let v0 = c[0].1.max(2.0 * left - u).max(2.0 * top + u);
        let v1 = c[1].1.min(2.0 * right - u).min(2.0 * bottom + u);
        if v1 > v0 {
            let at = |v: f64| [(u + v) / 2.0, (v - u) / 2.0];
            out.push([at(v0), at(v1)]);
        }
    }
    out
}

/// The hatch lines as one mesh: full colour on the line, fading to nothing one device pixel beside it.
fn hatch_mesh(lines: &[[[f64; 2]; 2]], ppp: f64, color: Color32) -> Mesh {
    let mut m = Mesh::default();
    let n = std::f64::consts::FRAC_1_SQRT_2;
    let clear = color.gamma_multiply(0.0);
    for l in lines {
        let base = m.vertices.len() as u32;
        for (side, col) in [(-n, clear), (0.0, color), (n, clear)] {
            for p in l {
                m.vertices.push(Vertex {
                    pos: Pos2::new(((p[0] + side) / ppp) as f32, ((p[1] - side) / ppp) as f32),
                    uv: egui::epaint::WHITE_UV,
                    color: col,
                });
            }
        }
        for q in [0, 2] {
            let b = base + q;
            m.indices
                .extend_from_slice(&[b, b + 1, b + 2, b + 1, b + 2, b + 3]);
        }
    }
    m
}
