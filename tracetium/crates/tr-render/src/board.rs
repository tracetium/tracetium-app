//! Board painter (R1 v0). The board is tessellated ONCE into world-space triangles per layer ([`BoardScene`]); a frame
//! only transforms vertices and hands one mesh per layer to the GPU (egui-wgpu).

use crate::board_cull::{mesh_in, Pieces};
use crate::board_cuts::Cuts;
use crate::view::View;
use crate::PaintStats;
use egui::epaint::{Mesh, Vertex as EVertex};
use egui::{Color32, Painter, Pos2, Shape, Stroke};
use tr_model::layer::{Layer, Side};
use tr_model::pcb::{PadShape, PadShapeKind, PadStack};
use tr_model::shape::{Contour, Shape as WShape};
use tr_model::units::{Coord, Point};
use tr_model::Board;

/// One drawing layer: world triangles.
#[derive(Debug, Clone)]
pub struct LayerMesh {
    pub layer: Layer,
    pub color: Color32,
    /// Object kind of the mesh (View Configuration › Object Visibility, Q-146); `None` = holes, ghosts.
    pub kind: Option<crate::viewcfg::ObjClass>,
    pub pos: Vec<[f64; 2]>,
    pub idx: Vec<u32>,
    /// The shapes `pos` and `idx` are made of, so that a frame leaves out what is not near the window (Q-445).
    pub(crate) pieces: Pieces,
}

impl LayerMesh {
    /// A mesh without triangles: the layer is there, nothing is drawn.
    pub fn empty(
        layer: Layer,
        color: Color32,
        kind: Option<crate::viewcfg::ObjClass>,
    ) -> LayerMesh {
        LayerMesh {
            layer,
            color,
            kind,
            pos: Vec::new(),
            idx: Vec::new(),
            pieces: Pieces::default(),
        }
    }

    /// The identity of the mesh's triangles: the same for clones, and gone ([`std::sync::Weak`]) with the last one.
    /// A mesh is not changed after it was built.
    pub fn token(&self) -> &std::sync::Arc<()> {
        self.pieces.token()
    }

    /// The smallest and the largest corner of the box around all triangles.
    pub fn bounds(&self) -> [[f64; 2]; 2] {
        self.pieces.bounds()
    }
}

/// Pre-tessellated board.
/// Line width a polygon pour cutout's outline is drawn with (it has no copper of its own).
pub const CUTOUT_LINE: Coord = 5_080_000; // 2 mil

/// What a board placeholder stands for (QUEUE Q-227 phase 5c): an object the 2D view has no look for. The words are
/// ours – they name the state, not a look of the reference tool.
pub const PLACEHOLDER_KEEPOUT: &str = "keepout";
/// A polygon pour that carries no copper: never poured, its fill taken away by an edit, or poured to nothing.
pub const PLACEHOLDER_POUR: &str = "polygon pour without copper";
/// A polygon pour that has no copper because it has no net ([`dead_without_net`]).
pub const PLACEHOLDER_NO_NET: &str = "polygon pour without net and copper";

/// This pour has no copper as it is set up: without a net all its copper is dead copper, which it removes.
pub fn dead_without_net(p: &tr_model::Polygon) -> bool {
    let empty = p.fill.as_ref().is_none_or(|f| f.is_empty());
    p.net.is_none() && p.settings.remove_dead_copper && empty && !p.shelved
}

/// The visible stand-in of a board object the 2D view has no look for (QUEUE Q-227, D-112: never dropped silently,
/// never an invented shape): a small square on the object's anchor and a text beside it ([`BoardPlaceholder::label`]),
/// in the ink of the sheet placeholder ([`crate::sheet::UNSUPPORTED_INK`]). It follows the visibility of `layer`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardPlaceholder {
    /// Raw id of the object it stands for.
    pub id: u64,
    pub layer: Layer,
    /// The anchor: the first vertex of the object's outline (a keepout track: its start, a keepout arc: its centre).
    pub at: Point,
    /// [`PLACEHOLDER_KEEPOUT`] / [`PLACEHOLDER_POUR`] / [`PLACEHOLDER_NO_NET`].
    pub what: &'static str,
}

impl BoardPlaceholder {
    /// The text drawn beside the square. A pour without copper is a state of the board, not something unsupported.
    pub fn label(&self) -> String {
        match self.what {
            PLACEHOLDER_POUR | PLACEHOLDER_NO_NET => self.what.to_string(),
            what => format!("unsupported: {what}"),
        }
    }
}

/// Half the side of a board placeholder's square.
pub const PLACEHOLDER_HALF: Coord = 50_800_000; // 20 mil
/// Height of a board placeholder's text.
pub const PLACEHOLDER_TEXT: Coord = 101_600_000; // 40 mil

#[derive(Debug, Clone)]
pub struct BoardScene {
    /// Objects without a look, shown as placeholders (whole-board scenes only; QUEUE Q-227 phase 5c).
    pub placeholders: Vec<BoardPlaceholder>,
    /// Bottom → top draw order.
    pub layers: Vec<LayerMesh>,
    /// 3D bodies with a stored outline, laid out per frame ([`crate::board_body`], Q-437).
    pub bodies: Vec<crate::board_body::BodyShape>,
    pub holes: LayerMesh,
    pub outline: Vec<Vec<Point>>,
    pub primitives: usize,
    /// Texts (layer, anchor, height, rotation, mirrored, resolved string) – drawn with the UI font for now (the
    /// stroke font comes with R4 outputs).
    pub texts: Vec<(Layer, Point, Coord, f64, bool, String)>,
    /// Texts from this index on are dimension values (Object Visibility › Dimensions, Q-146).
    pub dim_text_start: usize,
    pub copper_count: u8,
}

impl BoardScene {
    /// The layers of the layer tabs, in RefEDA's layer-tab order: copper top → bottom, overlays, mechanical,
    /// keep-out, multi-layer. Every copper layer of the stack-up is there even while it is empty (QUEUE Q-099: on a
    /// board made from nothing the Bottom Layer must be reachable to draw on it), and so are the two overlays (the
    /// outline of a new footprint is drawn there); the other layers when they carry something.
    pub fn present_layers(&self) -> Vec<Layer> {
        // one entry per layer (a layer has one mesh per object kind since Q-146)
        let mut v: Vec<Layer> = Vec::new();
        let carried = self.layers.iter().map(|l| l.layer);
        for l in carried.chain(self.bodies.iter().map(|b| b.layer)) {
            if !v.contains(&l) {
                v.push(l);
            }
        }
        for i in 0..self.copper_count {
            if !v.contains(&Layer::Copper(i)) {
                v.push(Layer::Copper(i));
            }
        }
        for side in [Side::Top, Side::Bottom] {
            if !v.contains(&Layer::Overlay(side)) {
                v.push(Layer::Overlay(side));
            }
        }
        for t in &self.texts {
            if !v.contains(&t.0) {
                v.push(t.0);
            }
        }
        v.sort_by_key(|l| tab_rank(*l));
        v
    }
}

fn tab_rank(l: Layer) -> (u8, u16) {
    match l {
        Layer::Copper(i) => (0, i as u16),
        Layer::Overlay(Side::Top) => (1, 0),
        Layer::Overlay(Side::Bottom) => (1, 1),
        Layer::Paste(Side::Top) => (2, 0),
        Layer::Paste(Side::Bottom) => (2, 1),
        Layer::SolderMask(Side::Top) => (3, 0),
        Layer::SolderMask(Side::Bottom) => (3, 1),
        Layer::Mechanical(n) => (4, n),
        Layer::DrillGuide => (5, 0),
        Layer::KeepOut => (6, 0),
        Layer::DrillDrawing => (7, 0),
        Layer::MultiLayer => (8, 0),
    }
}

/// Layer colour: the brand palette (BRAND.md §2, default) or the reference tool's defaults (View › Theme ›
/// Document Colours).
pub fn layer_color(l: Layer, copper_count: u8) -> Color32 {
    // Q-146: a colour set in View Configuration (screen only – outputs keep the defaults)
    if !crate::palette::in_output() {
        if let Some(c) = crate::viewcfg::current().layer_color(l, copper_count) {
            return c;
        }
    }
    if crate::palette::board_brand() {
        return brand_layer_color(l, copper_count);
    }
    refeda_layer_color(l, copper_count)
}

/// tokens.json `pcb_layers` (inner layers alternate the two inner colours).
pub fn brand_layer_color(l: Layer, copper_count: u8) -> Color32 {
    use crate::palette::*;
    match l {
        Layer::Copper(0) => PCB_TOP,
        Layer::Copper(i) if i + 1 == copper_count => PCB_BOTTOM,
        Layer::Copper(i) => [PCB_IN1, PCB_IN2][(i as usize - 1) % 2],
        Layer::Overlay(Side::Top) => PCB_TOP_OVERLAY,
        Layer::Overlay(Side::Bottom) => PCB_BOTTOM_OVERLAY,
        Layer::Paste(_) => PCB_PASTE,
        Layer::SolderMask(_) => PCB_SOLDER,
        Layer::Mechanical(n) => mechanical(n, PCB_MECH_BLACK),
        Layer::KeepOut => PCB_KEEPOUT,
        Layer::MultiLayer => PCB_MULTI,
        Layer::DrillGuide | Layer::DrillDrawing => PCB_PASTE,
    }
}

/// RefEDA-like default colours.
pub fn refeda_layer_color(l: Layer, copper_count: u8) -> Color32 {
    match l {
        Layer::Copper(0) => Color32::from_rgb(255, 0, 0),
        Layer::Copper(i) if i + 1 == copper_count => Color32::from_rgb(0, 0, 255),
        Layer::Copper(i) => [
            Color32::from_rgb(188, 142, 0),
            Color32::from_rgb(112, 219, 250),
            Color32::from_rgb(0, 204, 102),
            Color32::from_rgb(153, 51, 255),
        ][(i as usize - 1) % 4],
        Layer::Overlay(Side::Top) => Color32::from_rgb(255, 255, 0),
        Layer::Overlay(Side::Bottom) => Color32::from_rgb(128, 128, 0),
        Layer::Paste(_) => Color32::from_rgb(128, 128, 128),
        Layer::SolderMask(Side::Top) => Color32::from_rgb(128, 0, 128),
        Layer::SolderMask(Side::Bottom) => Color32::from_rgb(255, 0, 255),
        Layer::Mechanical(n) => crate::palette::mechanical(n, Color32::BLACK),
        Layer::KeepOut => Color32::from_rgb(255, 0, 255),
        Layer::MultiLayer => Color32::from_rgb(192, 192, 192),
        Layer::DrillGuide | Layer::DrillDrawing => Color32::from_rgb(160, 60, 60),
    }
}

/// Layers drawn by default (paste / mask hidden like a typical 2D view).
pub fn visible_by_default(l: Layer) -> bool {
    !matches!(
        l,
        Layer::Paste(_) | Layer::SolderMask(_) | Layer::DrillGuide | Layer::DrillDrawing
    )
}

pub(crate) struct Tess<'a> {
    /// Areas that need no new cut.
    cuts: &'a Cuts<'a>,
    pub(crate) pos: Vec<[f64; 2]>,
    idx: Vec<u32>,
    pieces: Pieces,
    ec: earcut::Earcut<f64>,
    tmp: Vec<u32>,
}

impl<'a> Tess<'a> {
    pub(crate) fn new(cuts: &'a Cuts<'a>) -> Tess<'a> {
        Tess {
            cuts,
            pos: Vec::new(),
            idx: Vec::new(),
            pieces: Pieces::default(),
            ec: earcut::Earcut::new(),
            tmp: Vec::new(),
        }
    }
    /// Convex polygon by a fan.
    fn convex(&mut self, pts: &[[f64; 2]]) {
        if pts.len() < 3 {
            return;
        }
        let b = self.pos.len() as u32;
        self.pos.extend_from_slice(pts);
        for k in 1..pts.len() as u32 - 1 {
            self.idx.extend_from_slice(&[b, b + k, b + k + 1]);
        }
        self.pieces.close(&self.pos, &self.idx);
    }
    /// Any polygon with holes.
    pub(crate) fn polygon(&mut self, outer: &[[f64; 2]], holes: &[Vec<[f64; 2]>]) {
        if outer.len() < 3 {
            return;
        }
        let mut data: Vec<[f64; 2]> = outer.to_vec();
        let mut hi: Vec<u32> = Vec::new();
        for h in holes {
            if h.len() >= 3 {
                hi.push(data.len() as u32);
                data.extend_from_slice(h);
            }
        }
        let b = self.pos.len() as u32;
        if let Some((cut, first)) = self.cuts.find(&data, &hi) {
            self.idx.extend(cut.iter().map(|i| i - first + b));
        } else if let Some(cut) = crate::triangulate::many_holes(&data, &hi) {
            self.idx.extend(cut.iter().map(|i| b + i));
        } else {
            self.ec.earcut(data.iter().copied(), &hi, &mut self.tmp);
            self.idx.extend(self.tmp.iter().map(|i| b + i));
        }
        self.pos.extend_from_slice(&data);
        self.pieces.close_with_holes(&self.pos, &self.idx, &hi);
    }
    fn circle(&mut self, c: Point, r: f64) {
        let n = 20;
        let pts: Vec<[f64; 2]> = (0..n)
            .map(|k| {
                let t = std::f64::consts::TAU * k as f64 / n as f64;
                [c.x as f64 + r * t.cos(), c.y as f64 + r * t.sin()]
            })
            .collect();
        self.convex(&pts);
    }
    /// The hole of a pad: round, square or a slot, turned with the pad.
    fn hole(&mut self, p: &tr_model::Pad, h: &tr_model::Hole) {
        let c = (p.position + h.offset).rotated(p.position, p.rotation);
        let turned = |v: Coord, deg: f64| {
            let (s, k) = deg.to_radians().sin_cos();
            Point::new(
                (v as f64 * k).round() as Coord,
                (v as f64 * s).round() as Coord,
            )
        };
        match h.kind {
            tr_model::HoleKind::Round => self.circle(c, h.diameter as f64 / 2.0),
            tr_model::HoleKind::Square => {
                let x = turned(h.diameter / 2, p.rotation);
                let y = turned(h.diameter / 2, p.rotation + 90.0);
                let at = |q: Point| [q.x as f64, q.y as f64];
                self.convex(&[at(c - x - y), at(c + x - y), at(c + x + y), at(c - x + y)]);
            }
            tr_model::HoleKind::Slot { length, rotation } => {
                let half = turned((length - h.diameter).max(0) / 2, p.rotation + rotation);
                self.stadium(c - half, c + half, h.diameter);
            }
        }
    }
    /// Line with round ends.
    fn stadium(&mut self, a: Point, b: Point, w: Coord) {
        let r = (w.max(1) as f64) / 2.0;
        let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
        let ang = (by - ay).atan2(bx - ax);
        let n = 8;
        let mut pts = Vec::with_capacity(2 * n + 2);
        for k in 0..=n {
            let t = ang - std::f64::consts::FRAC_PI_2 + std::f64::consts::PI * k as f64 / n as f64;
            pts.push([bx + r * t.cos(), by + r * t.sin()]);
        }
        for k in 0..=n {
            let t = ang + std::f64::consts::FRAC_PI_2 + std::f64::consts::PI * k as f64 / n as f64;
            pts.push([ax + r * t.cos(), ay + r * t.sin()]);
        }
        self.convex(&pts);
    }
    pub(crate) fn take(&mut self) -> (Vec<[f64; 2]>, Vec<u32>, Pieces) {
        (
            std::mem::take(&mut self.pos),
            std::mem::take(&mut self.idx),
            std::mem::take(&mut self.pieces),
        )
    }
}

pub(crate) fn ring(c: &Contour) -> Vec<[f64; 2]> {
    c.flatten(tr_model::units::um(5.0))
        .into_iter()
        .map(|p| [p.x as f64, p.y as f64])
        .collect()
}

pub(crate) fn shape_pts(s: &WShape) -> (Vec<[f64; 2]>, Vec<Vec<[f64; 2]>>) {
    (ring(&s.outer), s.holes.iter().map(ring).collect())
}

/// Pad copper outline (world), rotated + placed.
pub(crate) fn pad_outline(shape: &PadShape, at: Point, rot: f64) -> Vec<[f64; 2]> {
    let local: Vec<(f64, f64)> = match shape {
        PadShape::Custom { shape } => ring(&shape.outer)
            .into_iter()
            .map(|p| (p[0], p[1]))
            .collect(),
        PadShape::Simple {
            kind,
            size_x,
            size_y,
            offset,
        } => {
            let (hx, hy) = (*size_x as f64 / 2.0, *size_y as f64 / 2.0);
            let (ox, oy) = (offset.x as f64, offset.y as f64);
            let corner = |r: f64| -> Vec<(f64, f64)> {
                let r = r.min(hx).min(hy);
                let mut v = Vec::new();
                for (cx, cy, a0) in [
                    (hx - r, hy - r, 0.0),
                    (-hx + r, hy - r, 90.0),
                    (-hx + r, -hy + r, 180.0),
                    (hx - r, -hy + r, 270.0f64),
                ] {
                    for k in 0..=6 {
                        let t = (a0 + 90.0 * k as f64 / 6.0).to_radians();
                        v.push((ox + cx + r * t.cos(), oy + cy + r * t.sin()));
                    }
                }
                v
            };
            match kind {
                PadShapeKind::Rect => vec![
                    (ox - hx, oy - hy),
                    (ox + hx, oy - hy),
                    (ox + hx, oy + hy),
                    (ox - hx, oy + hy),
                ],
                PadShapeKind::Round => corner(hx.min(hy)),
                PadShapeKind::RoundedRect { radius_pct } => {
                    corner(hx.min(hy) * *radius_pct as f64 / 100.0)
                }
                PadShapeKind::Octagon | PadShapeKind::Chamfered { .. } => {
                    let cc = hx.min(hy) * 0.5;
                    vec![
                        (ox - hx + cc, oy - hy),
                        (ox + hx - cc, oy - hy),
                        (ox + hx, oy - hy + cc),
                        (ox + hx, oy + hy - cc),
                        (ox + hx - cc, oy + hy),
                        (ox - hx + cc, oy + hy),
                        (ox - hx, oy + hy - cc),
                        (ox - hx, oy - hy + cc),
                    ]
                }
            }
        }
    };
    let (s, c) = rot.to_radians().sin_cos();
    local
        .into_iter()
        .map(|(x, y)| [at.x as f64 + x * c - y * s, at.y as f64 + x * s + y * c])
        .collect()
}

/// Tessellate the whole board.
pub fn build_scene(board: &Board) -> BoardScene {
    scene_of(board, None, &[], &Cuts::default(), None)
}

/// Share of its colour a ghosted pour is drawn with ([`paint_ghosts`]).
pub const GHOST_ALPHA: f32 = 0.3;

/// [`build_scene`] without the copper of the pours `ghost`, and that copper as one mesh per pour – drawn ghosted
/// over the board while the pour's outline is being edited or the pour is moved (QUEUE Q-099, [`paint_ghosts`]).
pub fn build_scene_ghosted(
    board: &Board,
    ghost: &[tr_model::PolygonId],
) -> (BoardScene, Vec<LayerMesh>) {
    with_cuts(board, ghost, &Cuts::default())
}

/// [`build_scene_ghosted`] after an edit: areas of copper that are the same in the scene before it (`shown`, and its
/// ghosted pours `ghosts`) are not cut into triangles again. The result is the same as without them.
pub fn rebuild_scene(
    board: &Board,
    ghost: &[tr_model::PolygonId],
    shown: &BoardScene,
    ghosts: &[LayerMesh],
) -> (BoardScene, Vec<LayerMesh>) {
    use crate::viewcfg::ObjClass::{Polygons, Regions};
    let areas = |m: &&LayerMesh| matches!(m.kind, Some(Polygons | Regions));
    let cuts = Cuts::of(shown.layers.iter().filter(areas).chain(ghosts));
    with_cuts(board, ghost, &cuts)
}

fn with_cuts(
    board: &Board,
    ghost: &[tr_model::PolygonId],
    cuts: &Cuts,
) -> (BoardScene, Vec<LayerMesh>) {
    let scene = scene_of(board, None, ghost, cuts, None);
    let n = board.copper_count();
    let mut meshes = Vec::new();
    for id in ghost {
        let Some(p) = board.polygon(*id) else {
            continue;
        };
        let mut t = Tess::new(cuts);
        for s in p.fill.iter().flatten() {
            let (o, h) = shape_pts(s);
            t.polygon(&o, &h);
        }
        let (pos, idx, pieces) = t.take();
        if !idx.is_empty() {
            meshes.push(LayerMesh {
                layer: p.layer,
                color: layer_color(p.layer, n),
                kind: None,
                pos,
                idx,
                pieces,
            });
        }
    }
    (scene, meshes)
}

/// Draw the ghosted pours of [`build_scene_ghosted`]: their copper at [`GHOST_ALPHA`] of the layer colour.
pub fn paint_ghosts(
    painter: &Painter,
    view: &View,
    meshes: &[LayerMesh],
    visible: &dyn Fn(Layer) -> bool,
    copper_count: u8,
) {
    for lm in meshes.iter().filter(|m| visible(m.layer)) {
        let col = layer_color(lm.layer, copper_count).gamma_multiply(GHOST_ALPHA);
        add_mesh(painter, view, lm, col);
    }
}

/// Tessellate only the copper of the nets in `nets` (tracks, arcs, fills, regions, pour fills, pads, vias and their
/// holes) – the bright copy drawn over the dimmed board while nets are highlighted. No outline, texts or dimensions.
pub fn build_net_scene(
    board: &Board,
    nets: &std::collections::BTreeSet<tr_model::NetId>,
) -> BoardScene {
    scene_of(board, Some(Only::Nets(nets)), &[], &Cuts::default(), None)
}

/// Tessellate only the objects in `ids` (raw object ids) and the primitives of the components in `ids` – the bright
/// copy drawn over the dimmed board while a Find Similar Objects / Filter result is masked or dimmed (QUEUE Q-097).
/// No outline, texts or dimensions.
pub fn build_id_scene(board: &Board, ids: &std::collections::BTreeSet<u64>) -> BoardScene {
    scene_of(board, Some(Only::Ids(ids)), &[], &Cuts::default(), None)
}

/// What a partial scene keeps.
#[derive(Clone, Copy)]
pub(crate) enum Only<'a> {
    Nets(&'a std::collections::BTreeSet<tr_model::NetId>),
    Ids(&'a std::collections::BTreeSet<u64>),
}

/// What [`scene_of`] made a shape for – filled only for the inventory ([`inventory`]): the raw ids of the objects
/// whose tessellation added at least one triangle (or, for a board cut-out, an outline) and the indices of the
/// dimensions with graphics.
#[derive(Debug, Default)]
pub(crate) struct SceneTrace {
    pub(crate) ids: std::collections::BTreeSet<u64>,
    pub(crate) dims: std::collections::BTreeSet<usize>,
    /// The raw ids of the objects shown as a placeholder.
    pub(crate) placeholders: std::collections::BTreeSet<u64>,
}

/// The string a board text shows: the designator / comment of its component for those two roles, else its own text.
pub(crate) fn shown_text(board: &Board, t: &tr_model::Text) -> String {
    let owner = t.component.and_then(|c| board.component(c));
    match (t.role, owner) {
        (tr_model::TextRole::Designator, Some(c)) => c.designator.clone(),
        (tr_model::TextRole::Comment, Some(c)) => c.comment.clone(),
        _ => t.text.clone(),
    }
}

/// The layers of a board scene, bottom → top: every layer of the stack-up the 2D view lists, and every other layer
/// an object of the board lies on (QUEUE Q-227 phase 5b: Paste, Solder Mask, Drill Guide, Drill Drawing, a mechanical
/// layer the stack-up does not name – an object on such a layer had no place in the scene and could never be seen).
/// Each layer once. Order: mechanical (stack-up order, then the unnamed ones by number), drill drawing, drill guide,
/// then the board from below as it is built – bottom overlay, bottom solder mask, bottom paste, copper bottom → top,
/// multi-layer, top paste, top solder mask, top overlay – and keep-out on top.
pub(crate) fn draw_order(board: &Board) -> Vec<Layer> {
    let n = board.copper_count();
    let mut used: std::collections::BTreeSet<(u8, u16)> = Default::default();
    let mut carried: Vec<Layer> = Vec::new();
    let mut carry = |l: Layer| {
        if used.insert(tab_rank(l)) {
            carried.push(l);
        }
    };
    board.tracks().iter().for_each(|x| carry(x.layer));
    board.arcs().iter().for_each(|x| carry(x.layer));
    board.fills().iter().for_each(|x| carry(x.layer));
    board.regions().iter().for_each(|x| carry(x.layer));
    board.polygons().iter().for_each(|x| carry(x.layer));
    board.dimensions().iter().for_each(|x| carry(x.layer));
    for p in board.pads() {
        if let PadStack::Smd { layer, .. } = &p.stack {
            carry(*layer);
        }
    }
    let has = |l: Layer| carried.contains(&l);
    let mut order: Vec<Layer> = Vec::new();
    for m in board.stackup().mechanical.iter() {
        if !order.contains(&Layer::Mechanical(m.0)) {
            order.push(Layer::Mechanical(m.0));
        }
    }
    let mut unnamed: Vec<u16> = carried
        .iter()
        .filter_map(|l| match l {
            Layer::Mechanical(k) if !order.contains(l) => Some(*k),
            _ => None,
        })
        .collect();
    unnamed.sort_unstable();
    order.extend(unnamed.into_iter().map(Layer::Mechanical));
    for l in [
        Layer::DrillDrawing,
        Layer::DrillGuide,
        Layer::Overlay(Side::Bottom),
        Layer::SolderMask(Side::Bottom),
        Layer::Paste(Side::Bottom),
    ] {
        if has(l) || l == Layer::Overlay(Side::Bottom) {
            order.push(l);
        }
    }
    // a copper layer beyond the stack-up's count (a damaged file) is still a layer with objects: below the others
    let mut extra: Vec<u8> = carried
        .iter()
        .filter_map(|l| match l {
            Layer::Copper(i) if *i >= n => Some(*i),
            _ => None,
        })
        .collect();
    extra.sort_unstable();
    for i in extra.into_iter().rev().chain((0..n).rev()) {
        order.push(Layer::Copper(i));
    }
    order.push(Layer::MultiLayer);
    for l in [Layer::Paste(Side::Top), Layer::SolderMask(Side::Top)] {
        if has(l) {
            order.push(l);
        }
    }
    order.extend([Layer::Overlay(Side::Top), Layer::KeepOut]);
    order
}

pub(crate) fn scene_of(
    board: &Board,
    only: Option<Only>,
    skip_fills: &[tr_model::PolygonId],
    cuts: &Cuts,
    mut trace: Option<&mut SceneTrace>,
) -> BoardScene {
    // `drew!(before, id)`: the object `id` added triangles since the index count `before`
    macro_rules! drew {
        ($t:expr, $before:expr, $id:expr) => {
            if let Some(tr) = trace.as_deref_mut() {
                if $t.idx.len() > $before {
                    tr.ids.insert($id);
                }
            }
        };
    }
    // `keep(net, id, component)`: the whole board, only objects of the wanted nets, or only the wanted objects (an
    // object of a wanted component too); `skip_fills` = pours whose copper is drawn ghosted instead (Q-099)
    let keep =
        |net: Option<tr_model::NetId>, id: u64, comp: Option<tr_model::ComponentId>| match only {
            None => true,
            Some(Only::Nets(s)) => net.is_some_and(|n| s.contains(&n)),
            Some(Only::Ids(s)) => s.contains(&id) || comp.is_some_and(|c| s.contains(&c.0)),
        };
    let all = only.is_none();
    let n = board.copper_count();
    let order = draw_order(board);
    let mut t = Tess::new(cuts);
    let mut layers = Vec::new();
    let mut placeholders: Vec<BoardPlaceholder> = Vec::new();
    let mut prims = 0usize;
    use crate::viewcfg::ObjClass as K;
    for l in order {
        // one mesh per object kind on the layer, in the draw order below (Q-146: Object Visibility hides / fades a kind)
        macro_rules! flush {
            ($k:expr) => {{
                let (pos, idx, pieces) = t.take();
                if !idx.is_empty() {
                    layers.push(LayerMesh {
                        layer: l,
                        color: layer_color(l, n),
                        kind: Some($k),
                        pos,
                        idx,
                        pieces,
                    });
                }
            }};
        }
        for tr in board
            .tracks()
            .iter()
            .filter(|x| x.layer == l && keep(x.net, x.id.0, x.component))
        {
            let b0 = t.idx.len();
            t.stadium(tr.start, tr.end, tr.width);
            drew!(t, b0, tr.id.0);
            prims += 1;
        }
        flush!(K::Tracks);
        // dimension graphics (generated by the reader from the dimension objects, not tracks of the board)
        for (di, dm) in board
            .dimensions()
            .iter()
            .enumerate()
            .filter(|(_, x)| all && x.layer == l)
        {
            let b0 = t.idx.len();
            for ln in &dm.lines {
                t.stadium(ln.start, ln.end, ln.width);
            }
            for a in &dm.arcs {
                for w in a.points(10.0).windows(2) {
                    t.stadium(w[0], w[1], a.width);
                }
            }
            if let Some(tr) = trace.as_deref_mut() {
                if t.idx.len() > b0 {
                    tr.dims.insert(di);
                }
            }
            prims += 1;
        }
        flush!(K::Dimensions);
        for a in board
            .arcs()
            .iter()
            .filter(|x| x.layer == l && keep(x.net, x.id.0, x.component))
        {
            let mut sweep = (a.end_angle - a.start_angle).rem_euclid(360.0);
            if sweep == 0.0 {
                sweep = 360.0;
            }
            let k = ((sweep / 10.0).ceil() as usize).max(2);
            let pts: Vec<Point> = (0..=k)
                .map(|j| a.point_at(a.start_angle + sweep * j as f64 / k as f64))
                .collect();
            let b0 = t.idx.len();
            for w in pts.windows(2) {
                t.stadium(w[0], w[1], a.width);
            }
            drew!(t, b0, a.id.0);
            prims += 1;
        }
        flush!(K::Arcs);
        for f in board
            .fills()
            .iter()
            .filter(|x| x.layer == l && keep(x.net, x.id.0, x.component))
        {
            let b0 = t.idx.len();
            t.convex(&ring(&f.contour()));
            drew!(t, b0, f.id.0);
            prims += 1;
        }
        flush!(K::Fills);
        for r in board.regions().iter().filter(|x| {
            x.layer == l
                && x.kind == tr_model::RegionKind::Copper
                && keep(x.net, x.id.0, x.component)
        }) {
            let (o, h) = shape_pts(&r.shape);
            let b0 = t.idx.len();
            t.polygon(&o, &h);
            drew!(t, b0, r.id.0);
            prims += 1;
        }
        flush!(K::Regions);
        // polygon pour cutouts (Q-053): no copper – the outline alone, a thin line on the cutout's layer (board
        // cutouts are drawn with the board outline, see `outline` below)
        if all {
            for r in board
                .regions()
                .iter()
                .filter(|x| x.layer == l && x.kind == tr_model::RegionKind::PolygonCutout)
            {
                let pts = r.shape.outer.flatten(tr_model::units::um(5.0));
                let b0 = t.idx.len();
                for i in 0..pts.len() {
                    t.stadium(pts[i], pts[(i + 1) % pts.len()], CUTOUT_LINE);
                }
                drew!(t, b0, r.id.0);
                prims += 1;
            }
        }
        // cavity regions (Q-109) and named regions (Q-520): no copper – a dashed outline on their layer
        if all {
            for r in board.regions().iter().filter(|x| {
                x.layer == l
                    && matches!(
                        x.kind,
                        tr_model::RegionKind::Cavity | tr_model::RegionKind::Named
                    )
            }) {
                let pts = r.shape.outer.flatten(tr_model::units::um(5.0));
                let dash = tr_model::units::mm(0.4) as f64;
                let b0 = t.idx.len();
                for i in 0..pts.len() {
                    let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
                    let len = (b - a).len();
                    let n = ((len / dash).ceil() as i64).max(1);
                    for k in (0..n).step_by(2) {
                        let f0 = k as f64 / n as f64;
                        let f1 = ((k + 1) as f64 / n as f64).min(1.0);
                        let at = |f: f64| {
                            tr_model::Point::new(
                                a.x + ((b.x - a.x) as f64 * f) as tr_model::Coord,
                                a.y + ((b.y - a.y) as f64 * f) as tr_model::Coord,
                            )
                        };
                        t.stadium(at(f0), at(f1), CUTOUT_LINE);
                    }
                }
                drew!(t, b0, r.id.0);
                prims += 1;
            }
        }
        flush!(K::Cutouts);
        for p in board
            .polygons()
            .iter()
            .filter(|x| x.layer == l && keep(x.net, x.id.0, None) && !skip_fills.contains(&x.id))
        {
            let b0 = t.idx.len();
            if let Some(fill) = &p.fill {
                for s in fill {
                    let (o, h) = shape_pts(s);
                    t.polygon(&o, &h);
                }
            }
            drew!(t, b0, p.id.0);
            // Q-227 phase 5c: a pour that carries no copper (not shelved – that one the file itself hides) has
            // nothing to show; its look in the reference tool is not measured, so it gets the placeholder
            if all && !p.shelved && t.idx.len() == b0 {
                if let Some(at) = p.outline.flatten(tr_model::units::um(5.0)).first() {
                    placeholders.push(BoardPlaceholder {
                        id: p.id.0,
                        layer: l,
                        at: *at,
                        what: if dead_without_net(p) {
                            PLACEHOLDER_NO_NET
                        } else {
                            PLACEHOLDER_POUR
                        },
                    });
                }
            }
            prims += 1;
        }
        flush!(K::Polygons);
        for p in board
            .pads()
            .iter()
            .filter(|p| keep(p.net, p.id.0, p.component))
        {
            let shape = match (&p.stack, l) {
                (PadStack::Smd { layer, shape }, _) if *layer == l => Some(shape),
                (PadStack::Through { top, .. }, Layer::MultiLayer) => Some(top),
                _ => None,
            };
            if let Some(s) = shape {
                let b0 = t.idx.len();
                t.convex(&pad_outline(s, p.position, p.rotation));
                drew!(t, b0, p.id.0);
                prims += 1;
            }
        }
        flush!(K::Pads);
        if l == Layer::MultiLayer {
            for v in board
                .vias()
                .iter()
                .filter(|v| keep(v.net, v.id.0, v.component))
            {
                let b0 = t.idx.len();
                t.circle(v.position, v.diameter as f64 / 2.0);
                drew!(t, b0, v.id.0);
                prims += 1;
            }
        }
        flush!(K::Vias);
    }
    for p in board
        .pads()
        .iter()
        .filter(|p| keep(p.net, p.id.0, p.component))
    {
        if let Some(h) = p.hole {
            if h.diameter > 0 {
                let b0 = t.idx.len();
                t.hole(p, &h);
                drew!(t, b0, p.id.0);
            }
        }
    }
    for v in board
        .vias()
        .iter()
        .filter(|v| keep(v.net, v.id.0, v.component))
    {
        let b0 = t.idx.len();
        t.circle(v.position, v.hole as f64 / 2.0);
        drew!(t, b0, v.id.0);
    }
    let bodies: Vec<crate::board_body::BodyShape> = board
        .bodies()
        .iter()
        .filter(|b| keep(None, b.id.0, b.component))
        .filter_map(crate::board_body::shape_of)
        .collect();
    if let Some(tr) = trace.as_deref_mut() {
        tr.ids.extend(bodies.iter().map(|b| b.id));
    }
    prims += bodies.len();
    let (pos, idx, pieces) = t.take();
    let holes = LayerMesh {
        layer: Layer::DrillDrawing,
        color: HOLE_COLOR,
        kind: None,
        pos,
        idx,
        pieces,
    };
    if !all {
        // a masked / dimmed result shows its free strings and the strings of its parts (Q-097)
        let texts = match only {
            Some(Only::Ids(_)) => board
                .texts()
                .iter()
                .filter(|t| !t.hidden && keep(None, t.id.0, t.component))
                .map(|t| {
                    let s = shown_text(board, t);
                    (t.layer, t.position, t.height, t.rotation, t.mirrored, s)
                })
                .collect(),
            _ => Vec::new(),
        };
        let dim_text_start = texts.len();
        return BoardScene {
            placeholders: Vec::new(),
            layers,
            bodies,
            holes,
            outline: Vec::new(),
            primitives: prims,
            texts,
            dim_text_start,
            copper_count: n,
        };
    }
    let mut outline = vec![board.outline().flatten(tr_model::units::um(5.0))];
    // board cut-outs of both homes (Q-053): the contours of the board shape and the Board Cutout regions
    for (id, c) in board.board_cutouts() {
        let pts = c.flatten(tr_model::units::um(5.0));
        if let Some(tr) = trace.as_deref_mut() {
            if pts.len() >= 2 {
                tr.ids.insert(id.0);
            }
        }
        outline.push(pts);
    }
    // Q-227 phase 5c: a keepout object has no look in the 2D view (a rule area of a KiCad board; its look in the
    // reference tool is not measured) – the placeholder on its first layer
    for k in board.keepouts().iter() {
        use tr_model::layer::LayerSet;
        let layer = match &k.layers {
            LayerSet::One(l) => *l,
            LayerSet::AllCopper => Layer::Copper(0),
            LayerSet::CopperSpan { from, to } => Layer::Copper(*from.min(to)),
            LayerSet::List(v) => v.first().copied().unwrap_or(Layer::KeepOut),
        };
        let at = match &k.geom {
            tr_model::KeepoutGeom::Area(s) => {
                s.outer.flatten(tr_model::units::um(5.0)).first().copied()
            }
            tr_model::KeepoutGeom::Track { start, .. } => Some(*start),
            tr_model::KeepoutGeom::Arc { center, .. } => Some(*center),
        };
        placeholders.push(BoardPlaceholder {
            id: k.id.0,
            layer,
            at: at.unwrap_or(Point::ORIGIN),
            what: PLACEHOLDER_KEEPOUT,
        });
    }
    if let Some(tr) = trace {
        tr.placeholders = placeholders.iter().map(|p| p.id).collect();
    }
    let dim_text_start = board.texts().iter().filter(|t| !t.hidden).count();
    let texts = board
        .texts()
        .iter()
        .filter(|t| !t.hidden)
        .map(|t| {
            let s = shown_text(board, t);
            (t.layer, t.position, t.height, t.rotation, t.mirrored, s)
        })
        // dimension texts (generated by the reader from the dimension objects) draw like every board text
        .chain(board.dimensions().iter().flat_map(|dm| {
            dm.texts().map(|t| {
                (
                    dm.layer,
                    t.position,
                    t.height,
                    t.rotation,
                    false,
                    t.text.clone(),
                )
            })
        }))
        .collect();
    BoardScene {
        placeholders,
        layers,
        bodies,
        holes,
        outline,
        primitives: prims,
        texts,
        dim_text_start,
        copper_count: n,
    }
}

/// Default colour of pad and via holes (System Colours › Pad and Via Holes).
pub const HOLE_COLOR: Color32 = Color32::from_rgb(30, 30, 30);

/// Add the triangles of `lm` near the window of `painter` in `color`; a large mesh may be drawn by the sink instead.
pub(crate) fn add_mesh(painter: &Painter, view: &View, lm: &LayerMesh, color: Color32) {
    if crate::board_sink::offer(painter, view, lm, color) {
        return;
    }
    if let Some(m) = mesh_in(view, painter.clip_rect(), lm, color) {
        painter.add(Shape::mesh(m));
    }
}

/// Paint a pre-tessellated board; `visible` filters layers, `current` (the active layer tab) is drawn on top of the
/// others like in RefEDA.
pub fn paint_board(
    painter: &Painter,
    view: &View,
    scene: &BoardScene,
    visible: &dyn Fn(Layer) -> bool,
    current: Option<Layer>,
) -> PaintStats {
    paint_board_over(painter, view, scene, visible, current, &|_| {})
}

/// [`paint_board`] with `under` drawn right after the background, below every layer (the visible snap grid).
pub fn paint_board_over(
    painter: &Painter,
    view: &View,
    scene: &BoardScene,
    visible: &dyn Fn(Layer) -> bool,
    current: Option<Layer>,
    under: &dyn Fn(&Painter),
) -> PaintStats {
    let mut st = PaintStats::default();
    painter.rect_filled(view.screen, 0.0, board_background());
    under(painter);
    paint_layers(painter, view, scene, visible, current, &mut st);
    let line = board_line_color();
    for o in &scene.outline {
        if o.len() >= 2 {
            let pts: Vec<Pos2> = o.iter().map(|p| view.to_screen(*p)).collect();
            painter.add(Shape::closed_line(pts, Stroke::new(1.5, line)));
        }
    }
    paint_texts(painter, view, scene, visible, &mut st);
    paint_placeholders(painter, view, scene, visible, &mut st);
    st
}

/// The placeholders of a scene whose layer is shown ([`BoardPlaceholder`]): the square always, the text once it is
/// tall enough to read. `PaintStats::unsupported` counts them (also those outside the window – what is counted is
/// what the board shows, not what the window cuts out).
fn paint_placeholders(
    painter: &Painter,
    view: &View,
    scene: &BoardScene,
    visible: &dyn Fn(Layer) -> bool,
    st: &mut PaintStats,
) {
    if scene.placeholders.is_empty() {
        return;
    }
    let ink = crate::sheet::UNSUPPORTED_INK;
    let tex = painter.ctx().fonts(|f| f.font_image_size());
    let d = PLACEHOLDER_HALF;
    for p in scene.placeholders.iter().filter(|p| visible(p.layer)) {
        st.unsupported += 1;
        let c = view.to_screen(p.at);
        let px = view.len(PLACEHOLDER_TEXT);
        let label = p.label();
        if !view
            .screen
            .expand(view.len(d) + px * (label.len() as f32 + 3.0))
            .contains(c)
        {
            continue;
        }
        let corners: Vec<Pos2> = [(-d, -d), (d, -d), (d, d), (-d, d)]
            .into_iter()
            .map(|(x, y)| view.to_screen(p.at + Point::new(x, y)))
            .collect();
        painter.add(Shape::closed_line(corners, Stroke::new(1.0, ink)));
        if px < 4.0 {
            continue;
        }
        let galley = painter.layout_no_wrap(label, egui::FontId::monospace(TEXT_REF_PX), ink);
        let m = text_mesh(
            &galley,
            view.to_screen(p.at + Point::new(2 * d, -d)),
            0.0,
            false,
            tex,
            px * 1.15 / TEXT_REF_PX,
        );
        if !m.is_empty() {
            painter.add(Shape::mesh(m));
        }
    }
}

/// A partial scene ([`build_id_scene`]) over the dimmed board: its layer meshes, holes and strings (QUEUE Q-097).
pub fn paint_partial(
    painter: &Painter,
    view: &View,
    scene: &BoardScene,
    visible: &dyn Fn(Layer) -> bool,
    current: Option<Layer>,
) -> PaintStats {
    let mut st = PaintStats::default();
    paint_layers(painter, view, scene, visible, current, &mut st);
    paint_texts(painter, view, scene, visible, &mut st);
    st
}

/// Background of the board canvas: View Configuration › System Colours › Board Area Background (Q-146), else the
/// brand canvas colour (black in outputs).
pub fn board_background() -> Color32 {
    let def = if crate::palette::board_brand() {
        crate::palette::PCB_BG
    } else {
        Color32::from_rgb(0, 0, 0)
    };
    crate::viewcfg::system_or(crate::viewcfg::SysColor::Background, def)
}

/// Colour of the board outline: System Colours › Board Line (Q-146), else the default.
pub fn board_line_color() -> Color32 {
    let def = if crate::palette::board_brand() {
        crate::palette::PCB_OUTLINE
    } else {
        Color32::from_rgb(255, 255, 255)
    };
    crate::viewcfg::system_or(crate::viewcfg::SysColor::BoardOutline, def)
}

/// Grey of a masked board at mask level `level` (0.1 … 1): the stronger the mask, the darker (QUEUE Q-124).
pub fn mask_grey(level: f32) -> Color32 {
    let l = level.clamp(0.0, 1.0);
    let v = (40.0 + (1.0 - l) * 150.0).round() as u8;
    Color32::from_rgb(v, v, v)
}

/// The whole board in ONE grey over its background – the masked objects of a Find Similar / Filter result in Mask
/// mode (reference: "others monochrome", QUEUE Q-124); the matched objects are drawn over it in colour
/// ([`paint_partial`]). Layers, holes, outline and texts all take `grey`, so no layer colour is left.
pub fn paint_mono(
    painter: &Painter,
    view: &View,
    scene: &BoardScene,
    visible: &dyn Fn(Layer) -> bool,
    current: Option<Layer>,
    grey: Color32,
) -> PaintStats {
    let mut st = PaintStats::default();
    let bg = board_background();
    painter.rect_filled(view.screen, 0.0, bg);
    let style = crate::viewcfg::current();
    let mut prev: Option<Layer> = None;
    let order = scene
        .layers
        .iter()
        .filter(|l| Some(l.layer) != current)
        .chain(scene.layers.iter().filter(|l| Some(l.layer) == current));
    // the masked look of a body is not measured: like every other object, in the one grey of this mode
    let bodies = crate::board_body::BodyPainter {
        painter,
        view,
        visible,
        current,
        style: &style,
        color: &|_| grey,
    };
    bodies.paint(&scene.bodies, false, &mut st);
    let mut active_bodies = true;
    for lm in order {
        if active_bodies && crate::board_body::over_active_body(lm, current) {
            bodies.paint(&scene.bodies, true, &mut st);
            active_bodies = false;
        }
        if !visible(lm.layer) || lm.kind.is_some_and(|k| !style.shown(k)) {
            continue;
        }
        add_mesh(painter, view, lm, grey);
        if prev != Some(lm.layer) {
            st.shapes += 1;
            prev = Some(lm.layer);
        }
        st.objects += lm.idx.len() / 3;
    }
    if active_bodies {
        bodies.paint(&scene.bodies, true, &mut st);
    }
    if !scene.holes.idx.is_empty() {
        add_mesh(painter, view, &scene.holes, bg);
    }
    for o in &scene.outline {
        if o.len() >= 2 {
            let pts: Vec<Pos2> = o.iter().map(|p| view.to_screen(*p)).collect();
            painter.add(Shape::closed_line(pts, Stroke::new(1.5, grey)));
        }
    }
    paint_texts_in(painter, view, scene, visible, Some(grey), &mut st);
    st
}

fn paint_texts(
    painter: &Painter,
    view: &View,
    scene: &BoardScene,
    visible: &dyn Fn(Layer) -> bool,
    st: &mut PaintStats,
) {
    paint_texts_in(painter, view, scene, visible, None, st);
}

/// [`paint_texts`] with every text in `colour` instead of its layer colour (a masked board, Q-124).
fn paint_texts_in(
    painter: &Painter,
    view: &View,
    scene: &BoardScene,
    visible: &dyn Fn(Layer) -> bool,
    colour: Option<Color32>,
    st: &mut PaintStats,
) {
    let tex = painter.ctx().fonts(|f| f.font_image_size());
    let style = crate::viewcfg::current();
    for (i, (layer, at, h, rot, mirrored, s)) in scene.texts.iter().enumerate() {
        if !visible(*layer) || s.is_empty() {
            continue;
        }
        // Q-146: board strings follow Object Visibility › Texts, dimension values › Dimensions
        let kind = if i >= scene.dim_text_start {
            crate::viewcfg::ObjClass::Dimensions
        } else {
            crate::viewcfg::ObjClass::Texts
        };
        if !style.shown(kind) {
            st.hidden_kinds += 1;
            continue;
        }
        let alpha = style.opacity(kind);
        let px = view.len(*h);
        if px < 4.0 {
            continue;
        }
        let mut col = colour.unwrap_or_else(|| layer_color(*layer, scene.copper_count));
        if alpha < 1.0 {
            col = col.gamma_multiply(alpha);
        }
        let pos = view.to_screen(*at);
        // cull: a text never extends further than ~len × height from its anchor
        let reach = px * (s.len() as f32 + 1.0);
        if !view.screen.expand(reach).contains(pos) {
            st.culled += 1;
            continue;
        }
        // laid out ONCE at a fixed reference size (egui keeps the galley cached while it is used) and scaled as a
        // mesh – zooming must not re-layout and re-rasterise every text in every frame
        let galley = painter.layout_no_wrap(s.clone(), egui::FontId::monospace(TEXT_REF_PX), col);
        let m = text_mesh(
            &galley,
            pos,
            *rot as f32,
            *mirrored,
            tex,
            px * 1.15 / TEXT_REF_PX,
        );
        if !m.is_empty() {
            painter.add(Shape::mesh(m));
        }
        st.texts += 1;
    }
}

/// The layer meshes of a scene (current layer last = on top), its 3D bodies (below everything; those of the current
/// layer over the copper, Q-437) and its holes – without background, outline or
/// texts. [`paint_board_over`] draws the board with it; a net scene ([`build_net_scene`]) is drawn with it alone.
pub fn paint_layers(
    painter: &Painter,
    view: &View,
    scene: &BoardScene,
    visible: &dyn Fn(Layer) -> bool,
    current: Option<Layer>,
    st: &mut PaintStats,
) {
    let order = scene
        .layers
        .iter()
        .filter(|l| Some(l.layer) != current)
        .chain(scene.layers.iter().filter(|l| Some(l.layer) == current));
    let style = crate::viewcfg::current();
    let bodies = crate::board_body::BodyPainter {
        painter,
        view,
        visible,
        current,
        style: &style,
        color: &|l| layer_color(l, scene.copper_count),
    };
    bodies.paint(&scene.bodies, false, st);
    let mut active_bodies = true;
    let mut prev: Option<Layer> = None;
    // Q-483: the copper of coloured nets, each layer right over its own meshes
    let nets = crate::net_colours::board();
    let coloured = |l: Layer| {
        for (net, scene) in nets.iter().flat_map(|n| n.iter()) {
            for lm in scene.layers.iter().filter(|m| m.layer == l) {
                let alpha = lm.kind.map_or(1.0, |k| {
                    if style.shown(k) {
                        style.opacity(k)
                    } else {
                        0.0
                    }
                });
                if alpha > 0.0 {
                    let col = crate::net_colours::copper(*net, layer_color(l, scene.copper_count));
                    add_mesh(painter, view, lm, col.gamma_multiply(alpha));
                }
            }
        }
    };
    let mut under: Option<Layer> = None;
    for lm in order {
        if let Some(l) = under.filter(|l| *l != lm.layer) {
            coloured(l);
        }
        under = Some(lm.layer).filter(|l| visible(*l));
        if active_bodies && crate::board_body::over_active_body(lm, current) {
            bodies.paint(&scene.bodies, true, st);
            active_bodies = false;
        }
        if !visible(lm.layer) {
            continue;
        }
        // Q-146: View Configuration › Object Visibility – a hidden kind is left out, a see-through one faded
        let mut alpha = 1.0;
        if let Some(k) = lm.kind {
            if !style.shown(k) {
                st.hidden_kinds += 1;
                continue;
            }
            alpha = style.opacity(k);
        }
        // colour at paint time: View › Theme › Document Colours and View Configuration switch without a rebuild
        let mut col = layer_color(lm.layer, scene.copper_count);
        if style.layer_color(lm.layer, scene.copper_count).is_some() {
            st.recoloured += 1;
        }
        if alpha < 1.0 {
            col = col.gamma_multiply(alpha);
            st.see_through += 1;
        }
        add_mesh(painter, view, lm, col);
        // `shapes` counts the layers drawn (one layer is one mesh per object kind since Q-146)
        if prev != Some(lm.layer) {
            st.shapes += 1;
            prev = Some(lm.layer);
        }
        st.objects += lm.idx.len() / 3;
    }
    if let Some(l) = under {
        coloured(l);
    }
    if active_bodies {
        bodies.paint(&scene.bodies, true, st);
    }
    if !scene.holes.idx.is_empty() {
        let col = crate::viewcfg::system_or(crate::viewcfg::SysColor::Holes, scene.holes.color);
        add_mesh(painter, view, &scene.holes, col);
    }
}

/// Font size board texts are laid out at before scaling (see [`text_mesh`]).
pub const TEXT_REF_PX: f32 = 32.0;

/// Glyph mesh of a laid-out text placed like a board text (glyphs scaled by `scale`): the anchor is the bottom-left corner of the text box,
/// rotation CCW in degrees; `mirrored` (bottom-side text, read from below) flips the text about the anchor's vertical
/// axis before the rotation, so it runs to the left of the anchor.
pub fn text_mesh(
    galley: &egui::Galley,
    anchor: Pos2,
    rot_deg: f32,
    mirrored: bool,
    tex_size: [usize; 2],
    scale: f32,
) -> Mesh {
    let mut m = Mesh::with_texture(egui::TextureId::default());
    let (sn, cs) = (-rot_deg.to_radians()).sin_cos();
    let h = galley.size().y;
    let (iu, iv) = (1.0 / tex_size[0] as f32, 1.0 / tex_size[1] as f32);
    for row in &galley.rows {
        let base = m.vertices.len() as u32;
        for v in &row.visuals.mesh.vertices {
            // galley space: y down, (0, 0) = top-left → anchor space: bottom-left at (0, 0)
            let mut x = (row.pos.x + v.pos.x) * scale;
            let y = (row.pos.y + v.pos.y - h) * scale;
            if mirrored {
                x = -x;
            }
            m.vertices.push(EVertex {
                pos: Pos2::new(anchor.x + x * cs - y * sn, anchor.y + x * sn + y * cs),
                uv: Pos2::new(v.uv.x * iu, v.uv.y * iv),
                color: v.color,
            });
        }
        m.indices
            .extend(row.visuals.mesh.indices.iter().map(|i| base + i));
    }
    m
}
