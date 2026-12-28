//! How two versions are drawn over each other: the old one, the new one faded over it, a veil over what is the same,
//! and the objects that differ in the colour of their kind with a frame. The kinds are told apart without colours
//! too: a removed object has a dashed frame and `−`, an added one a plain frame and `+`, a changed one a double frame
//! and `≠`.

use super::{Comparison, Content, Version};
use egui::{Color32, Painter, Pos2, Shape, Stroke};
use std::collections::BTreeSet;
use tr_edit::versions::{Change, ObjRef};
use tr_model::layer::Layer;
use tr_model::sch::{SchId, Sheet};
use tr_model::{Board, ObjectId, Point, Rect};
use tr_render::board::BoardScene;
use tr_render::sheet::SheetImages;
use tr_render::{palette, View};

/// How much of what is the same the veil takes away.
const VEIL: f32 = 0.62;
/// Strength of a changed object where it was before.
const BEFORE: f32 = 0.45;
/// Share of the colour an area of a sheet object is filled with.
const AREA: f32 = 0.25;
/// Smallest side of a frame (points): a via on a whole board must still be found.
const MIN_FRAME: f32 = 14.0;
/// With more frames than this in the window the signs are left out, they would only cover the picture.
const MAX_SIGNS: usize = 150;

/// How the picture is shown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Look {
    /// 0 = the old version, 1 = the new one, between them both.
    pub fade: f32,
    /// What is the same in both versions is dimmed.
    pub dim: bool,
    /// The one layer shown (`None`: the usual layers of a board and those with a difference).
    pub layer: Option<Layer>,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            fade: 0.5,
            dim: true,
            layer: None,
        }
    }
}

impl Look {
    /// How strongly the objects of the old and of the new version show: both fully in the middle.
    pub(super) fn shares(&self) -> [f32; 2] {
        [
            (2.0 * (1.0 - self.fade)).clamp(0.0, 1.0),
            (2.0 * self.fade).clamp(0.0, 1.0),
        ]
    }
}

/// Where the object `r` is.
pub(super) fn box_of(v: &Content, r: ObjRef) -> Option<Rect> {
    let b = match (v, r) {
        (Content::Sheet(s), ObjRef::Sheet(id)) => {
            let o = s.get(id)?;
            // the place a record of a line carries is not used: only its points are
            let ends = o.points.iter().fold(Rect::EMPTY, |mut r, p| {
                r.include(*p);
                r
            });
            tr_render::pick::extent_box(s, o)
                .or((ends != Rect::EMPTY).then_some(ends))
                .unwrap_or_else(|| tr_render::pick::object_box(s, id))
        }
        (Content::Sheet(s), ObjRef::Additional(i)) => {
            tr_render::pick::own_box(s.additional.get(i)?)
        }
        (Content::Board(b, _), ObjRef::Board(id)) => board_box(b, id)?,
        (Content::Board(b, _), ObjRef::Dimension(i)) => {
            tr_render::board_pick::dimension_box(b.dimensions().get(i)?)
        }
        _ => return None,
    };
    (b != Rect::EMPTY).then_some(b)
}

fn board_box(b: &Board, id: ObjectId) -> Option<Rect> {
    if let Some(p) = b.polygon(tr_model::PolygonId(id.0)) {
        return Some(p.outline.bbox());
    }
    let r = tr_render::board_pick::object_box(b, id);
    if r != Rect::EMPTY {
        return Some(r);
    }
    // a component without a drawn part: its place
    let c = b.component(tr_model::ComponentId(id.0))?;
    Some(Rect::new(c.position, c.position))
}

/// The objects of one version that differ, ready to be drawn alone.
enum Marked {
    Sheet(Box<Sheet>),
    Board(Box<BoardScene>),
}

/// What the picture of a comparison needs beside the two versions.
pub(crate) struct Picture {
    /// Old version: the removed and the changed objects; new version: the added and the changed ones.
    marked: [Vec<(Change, Marked)>; 2],
    /// Layers of a board with an object that differs.
    pub(super) diff_layers: Vec<Layer>,
    /// The pictures embedded in the two sheets.
    images: [Option<std::sync::Arc<SheetImages>>; 2],
    /// They keep the textures of `images` alive.
    _textures: Vec<egui::TextureHandle>,
}

impl Picture {
    pub(super) fn new(c: &Comparison) -> Picture {
        let of = |change: Change, old: bool| -> Vec<ObjRef> {
            let rows = c.rows.iter().filter(|r| r.diff.change == change);
            rows.filter_map(|r| if old { r.diff.old } else { r.diff.new })
                .collect()
        };
        let side = |v: &Version, kinds: [Change; 2], old: bool| {
            kinds
                .into_iter()
                .filter_map(|k| Some((k, marked(&v.content, &of(k, old))?)))
                .collect::<Vec<_>>()
        };
        let marked = [
            side(&c.old, [Change::Removed, Change::Changed], true),
            side(&c.new, [Change::Added, Change::Changed], false),
        ];
        let mut diff_layers = Vec::new();
        for (_, m) in marked.iter().flatten() {
            if let Marked::Board(s) = m {
                diff_layers.extend(s.layers.iter().map(|l| l.layer));
                diff_layers.extend(s.texts.iter().map(|t| t.0));
                diff_layers.extend(s.bodies.iter().map(|b| b.layer));
            }
        }
        diff_layers.sort();
        diff_layers.dedup();
        Picture {
            marked,
            diff_layers,
            images: [None, None],
            _textures: Vec::new(),
        }
    }

    /// Hand the embedded pictures of both sheets to the painter (first frame of the window).
    pub(super) fn load_images(&mut self, ctx: &egui::Context, c: &mut Comparison) {
        for (slot, v) in self.images.iter_mut().zip([&mut c.old, &mut c.new]) {
            if let Content::Sheet(s) = &v.content {
                tr_render::sheet_fonts::request_sheet(s);
            }
            let mut list = Vec::new();
            for image in std::mem::take(&mut v.images) {
                let (name, w, h, rgba) = &image;
                let size = [*w as usize, *h as usize];
                let pixels = egui::ColorImage::from_rgba_unmultiplied(size, rgba);
                let look = egui::TextureOptions::NEAREST;
                let tex = ctx.load_texture(format!("compare-image:{name}"), pixels, look);
                list.push((image, tex.id()));
                self._textures.push(tex);
            }
            let images = tr_render::sheet::register_sheet_images(list, &v.unreadable);
            *slot = Some(std::sync::Arc::new(images));
        }
    }

    /// The pictures of both sheets together, for whoever looks up what [`Picture::paint`] has drawn: the two sheets
    /// may use one name for different pictures.
    pub(super) fn all_images(&self) -> Option<std::sync::Arc<SheetImages>> {
        let all = self.images.iter().flatten().map(std::sync::Arc::as_ref);
        Some(std::sync::Arc::new(SheetImages::together(all)))
    }

    /// Draw the comparison. `selected`: the row whose frame stands out; `numbers`: the signs carry the number of the
    /// row (the picture of the report, its table has the same numbers).
    pub(super) fn paint(
        &self,
        painter: &Painter,
        view: &View,
        c: &Comparison,
        look: &Look,
        selected: Option<usize>,
        numbers: bool,
    ) {
        let visible = |l: Layer| match look.layer {
            Some(only) => l == only,
            None => tr_render::board::visible_by_default(l) || self.diff_layers.contains(&l),
        };
        let share = [1.0 - look.fade, look.fade];
        // the old version whole, the new one faded over it: what is the same in both does not change
        if share[0] > 0.0 {
            self.version(painter, view, &c.old, 0, &visible);
        }
        if share[1] > 0.0 {
            let mut over = painter.clone();
            over.multiply_opacity(share[1]);
            self.version(&over, view, &c.new, 1, &visible);
        }
        if look.dim && !c.rows.is_empty() {
            painter.rect_filled(view.screen, 0.0, ground(&c.new).gamma_multiply(VEIL));
        }
        let paper = on_paper(&c.new);
        for (i, side) in self.marked.iter().enumerate() {
            let alpha = look.shares()[i];
            if alpha <= 0.0 {
                continue;
            }
            for (change, m) in side {
                // a replaced picture covers the old one: it is as strong as the slider says
                let picture = match (i, change) {
                    (1, Change::Changed) => look.fade,
                    _ => alpha,
                };
                let before = i == 0 && *change == Change::Changed;
                let alpha = if before {
                    alpha * before_share(look)
                } else {
                    alpha
                };
                let col = colour(*change, paper).gamma_multiply(alpha);
                match m {
                    Marked::Board(s) => {
                        tr_render::board::paint_tinted(painter, view, s, &visible, col);
                    }
                    Marked::Sheet(s) => {
                        let mut shapes =
                            tr_render::sheet::with_sheet_images(self.images[i].clone(), || {
                                tr_render::sheet::object_shapes(painter, view, s).0
                            });
                        shapes.iter_mut().for_each(|s| tint(s, col, picture));
                        painter.extend(shapes);
                    }
                }
            }
        }
        frames(painter, view, c, look, selected, numbers);
    }

    fn version(
        &self,
        painter: &Painter,
        view: &View,
        v: &Version,
        side: usize,
        visible: &dyn Fn(Layer) -> bool,
    ) {
        match &v.content {
            Content::Sheet(s) => {
                tr_render::sheet::with_sheet_images(self.images[side].clone(), || {
                    tr_render::paint_sheet(painter, view, s)
                });
            }
            Content::Board(_, scene) => {
                tr_render::board::paint_board(painter, view, scene, visible, None);
            }
        }
    }
}

/// A changed object at its old place steps back behind the new one, unless only the old version is shown.
fn before_share(look: &Look) -> f32 {
    let new = look.shares()[1];
    1.0 - new * (1.0 - BEFORE)
}

/// The objects `refs` of a version alone; `None` when none of them can be drawn.
fn marked(v: &Content, refs: &[ObjRef]) -> Option<Marked> {
    if refs.is_empty() {
        return None;
    }
    match v {
        Content::Board(b, _) => {
            let ids: BTreeSet<u64> = refs
                .iter()
                .filter_map(|r| match r {
                    ObjRef::Board(id) => Some(id.0),
                    _ => None,
                })
                .collect();
            let scene = tr_render::board::build_id_scene(b, &ids);
            Some(Marked::Board(Box::new(scene)))
        }
        Content::Sheet(s) => {
            let ids: BTreeSet<SchId> = refs
                .iter()
                .filter_map(|r| match r {
                    ObjRef::Sheet(id) => Some(*id),
                    _ => None,
                })
                .collect();
            // the same list with all others marked as deleted: the ids of the owners stay right
            let mut only = Sheet::clone(s);
            for i in 0..only.objects.len() {
                let top = tr_render::pick::top_level(s, &s.objects[i]);
                only.objects[i].deleted |= !ids.contains(&top);
            }
            for (i, o) in only.additional.iter_mut().enumerate() {
                o.deleted |= !refs.contains(&ObjRef::Additional(i));
            }
            Some(Marked::Sheet(Box::new(only)))
        }
    }
}

/// The lines, texts and glyphs of a sheet shape in one colour. An area takes a breath of it, so that the text in a
/// component body stays readable.
/// Draw a shape in the colour of its change. An embedded picture keeps its colours and gets the opacity `picture`.
fn tint(s: &mut Shape, col: Color32, picture: f32) {
    let area = |fill: &mut Color32| {
        if fill.a() != 0 {
            *fill = col.gamma_multiply(AREA);
        }
    };
    let line = |st: &mut Stroke| {
        if !st.is_empty() {
            st.color = col;
        }
    };
    match s {
        Shape::Vec(v) => v.iter_mut().for_each(|s| tint(s, col, picture)),
        Shape::LineSegment { stroke, .. } => line(stroke),
        Shape::Circle(c) => {
            area(&mut c.fill);
            line(&mut c.stroke);
        }
        Shape::Ellipse(c) => {
            area(&mut c.fill);
            line(&mut c.stroke);
        }
        Shape::Rect(r) => {
            area(&mut r.fill);
            line(&mut r.stroke);
        }
        Shape::Path(p) => {
            area(&mut p.fill);
            p.stroke.color = egui::epaint::ColorMode::Solid(col);
        }
        Shape::Text(t) => t.override_text_color = Some(col),
        // glyphs
        Shape::Mesh(m) if m.texture_id == egui::TextureId::default() => {
            for v in &mut std::sync::Arc::make_mut(m).vertices {
                v.color = col.gamma_multiply(f32::from(v.color.a()) / 255.0);
            }
        }
        Shape::QuadraticBezier(b) => b.stroke.color = egui::epaint::ColorMode::Solid(col),
        Shape::CubicBezier(b) => b.stroke.color = egui::epaint::ColorMode::Solid(col),
        Shape::Mesh(m) => {
            for v in &mut std::sync::Arc::make_mut(m).vertices {
                v.color = v.color.gamma_multiply(picture);
            }
        }
        Shape::Noop | Shape::Callback(_) => {}
    }
}

/// The colour under the objects of a version.
pub(super) fn ground(v: &Version) -> Color32 {
    match &v.content {
        Content::Board(..) => tr_render::board::board_background(),
        Content::Sheet(s) => tr_render::sheet::paper_colour(s),
    }
}

/// True when the ground is light: the marks take the darker colours.
pub(super) fn on_paper(v: &Version) -> bool {
    let c = ground(v);
    299 * u32::from(c.r()) + 587 * u32::from(c.g()) + 114 * u32::from(c.b()) > 128_000
}

/// The colour of a kind of difference.
pub(super) fn colour(c: Change, paper: bool) -> Color32 {
    match (c, paper) {
        (Change::Removed, false) => palette::DIFF_REMOVED,
        (Change::Added, false) => palette::DIFF_ADDED,
        (Change::Changed, false) => palette::DIFF_CHANGED,
        (Change::Removed, true) => palette::DIFF_REMOVED_PAPER,
        (Change::Added, true) => palette::DIFF_ADDED_PAPER,
        (Change::Changed, true) => palette::DIFF_CHANGED_PAPER,
    }
}

/// The frame of a box on the screen.
pub(super) fn frame_rect(view: &View, b: Rect) -> egui::Rect {
    let r = egui::Rect::from_two_pos(view.to_screen(b.min), view.to_screen(b.max)).expand(4.0);
    let grow = |side: f32| ((MIN_FRAME - side) / 2.0).max(0.0);
    r.expand2(egui::vec2(grow(r.width()), grow(r.height())))
}

/// The frames of all differences, the selected one last and stronger.
fn frames(
    painter: &Painter,
    view: &View,
    c: &Comparison,
    look: &Look,
    selected: Option<usize>,
    numbers: bool,
) {
    let paper = on_paper(&c.new);
    let shares = look.shares();
    let seen = |r: &super::Row| {
        [r.old_box, r.new_box]
            .into_iter()
            .flatten()
            .any(|b| frame_rect(view, b).intersects(view.screen))
    };
    let mut shown: Vec<usize> = (0..c.rows.len()).filter(|i| seen(&c.rows[*i])).collect();
    let signs = numbers || shown.len() <= MAX_SIGNS;
    if let Some(at) = shown.iter().position(|i| Some(*i) == selected) {
        shown.remove(at);
        shown.extend(selected);
    }
    for i in shown {
        let row = &c.rows[i];
        let change = row.diff.change;
        let strong = Some(i) == selected;
        let w = if strong || numbers { 2.5 } else { 1.25 };
        let base = colour(change, paper);
        let mut sign_at = None;
        if let Some(b) = row.old_box.filter(|_| shares[0] > 0.0) {
            // of a changed object the old place matters only when it is another one
            let moved = row.new_box != Some(b);
            let r = frame_rect(view, b);
            if change == Change::Removed || moved || shares[1] <= 0.0 {
                dashed(painter, r, Stroke::new(w, base.gamma_multiply(shares[0])));
                sign_at = Some((r, shares[0]));
            }
        }
        if let Some(b) = row.new_box.filter(|_| shares[1] > 0.0) {
            let st = Stroke::new(w, base.gamma_multiply(shares[1]));
            let r = frame_rect(view, b);
            let outside = egui::StrokeKind::Middle;
            painter.rect_stroke(r, 0.0, st, outside);
            if change == Change::Changed {
                painter.rect_stroke(r.expand(w + 2.0), 0.0, st, outside);
            }
            if let Some((from, _)) = sign_at.filter(|_| change == Change::Changed) {
                way(painter, from.center(), r.center(), st);
            }
            sign_at = Some((r, shares[1]));
        }
        if let Some((r, share)) = sign_at.filter(|_| signs || strong) {
            let text = if numbers {
                format!("{} {}", change.sign(), i + 1)
            } else {
                change.sign().to_string()
            };
            let size = if numbers { 26.0 } else { 13.0 };
            let col = base.gamma_multiply(share);
            sign(painter, r.left_top(), &text, size, col, ground(&c.new));
        }
    }
}

fn dashed(painter: &Painter, r: egui::Rect, st: Stroke) {
    let ring = [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
        r.left_top(),
    ];
    // a frame far larger than the window would be cut into very many dashes
    let around = painter.clip_rect().expand(4000.0);
    if around.contains_rect(r) {
        painter.extend(Shape::dashed_line(&ring, st, 6.0, 4.0));
    } else {
        painter.add(Shape::line(ring.to_vec(), st));
    }
}

/// The line from the old to the new place of a moved object, with a dot at its end.
fn way(painter: &Painter, from: Pos2, to: Pos2, st: Stroke) {
    if from.distance(to) > MIN_FRAME {
        painter.line_segment([from, to], st);
        painter.circle_filled(to, 2.0 + st.width, st.color);
    }
}

fn sign(painter: &Painter, at: Pos2, text: &str, size: f32, col: Color32, ground: Color32) {
    let font = egui::FontId::new(size, crate::theme::semibold());
    let galley = painter.layout_no_wrap(text.to_string(), font, ground);
    let r = egui::Rect::from_min_size(
        at - egui::vec2(0.0, galley.size().y + 2.0),
        galley.size() + egui::vec2(8.0, 2.0),
    );
    painter.rect_filled(r, 0.0, col);
    painter.galley(r.min + egui::vec2(4.0, 1.0), galley, ground);
}

/// What the whole picture shows: both versions.
pub(super) fn whole(c: &Comparison) -> Rect {
    let of = |v: &Version| match &v.content {
        Content::Sheet(s) => Rect::new(Point::ORIGIN, Point::new(s.width, s.height)),
        Content::Board(b, _) => b.bbox(),
    };
    of(&c.old).union(of(&c.new))
}
