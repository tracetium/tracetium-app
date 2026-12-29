//! Board 3D view (brand item 4: the layer bar's 2D / 3D switch; RefEDA View › 3D Layout Mode, keys 2 / 3).
//!
//! The scene comes from tr-3d (L3D lane): board solid from the outline + cut-outs, outer copper, solder mask and
//! silkscreen art,
//! extruded component bodies and the board's embedded STEP models (tessellated by tr-3d, fallback boxes when a model
//! cannot be meshed). It is built on a worker thread (never on the UI thread) and drawn as flat-shaded triangles
//! through the egui painter: orthographic camera orbiting a target point, triangles sorted back to front (painter's
//! algorithm – no depth buffer is needed). Units: mm.
//!
//! Shading uses the mesh's per-vertex normals where it has them (STEP surface normals, the arc walls of extruded
//! bodies) and interpolates the shade across the triangle, so a curved surface looks round instead of striped
//! (QUEUE Q-226, owner report 18e). A vertex normal that is missing, not finite, or more than 60° away from its
//! triangle's own normal (sign ignored – shading is two-sided) is replaced by the triangle normal.
//!
//! Solder mask (QUEUE Q-226, owner report 18d: copper was drawn bare on the laminate): each outer side gets the mask
//! sheet of tr-3d's layer art – dark green on bare laminate, lighter green over copper, copper visible in the finish
//! colour only where the mask is opened (pads, untented vias, mask-layer primitives), silkscreen on top of the mask –
//! the look of RefEDA's 3D layout mode. The painter path orders art triangles by their height above the board side
//! (the art is a stack of flat sheets 15–35 µm apart), so a large mask triangle never covers the copper it lies under.

use std::path::{Path, PathBuf};

use crate::board_models::{BoardModels, KicadModels, Missing};

/// One world triangle (mm) with its linear RGB colour.
#[derive(Debug, Clone, Copy)]
pub struct Tri {
    pub p: [[f32; 3]; 3],
    pub color: [f32; 3],
    /// Draw group: [`BOARD`], [`TOP_ART`], [`BOTTOM_ART`], [`TOP_BODY`], [`BOTTOM_BODY`].
    pub group: u8,
    /// Per-vertex unit normals (world, snorm8: component · 127) or [`FLAT`] = shade by the triangle's own normal.
    pub n: [[i8; 3]; 3],
}

/// [`Tri::n`] of a flat-shaded triangle.
pub const FLAT: [[i8; 3]; 3] = [[0; 3]; 3];

/// A vertex normal is used when it is within 60° of the triangle normal (|cos| ≥ 0.5, sign ignored).
const MAX_NORMAL_COS: f32 = 0.5;

impl Tri {
    /// The per-vertex normals as unit vectors, or `None` for a flat-shaded triangle.
    pub fn vertex_normals(&self) -> Option<[[f32; 3]; 3]> {
        if self.n == FLAT {
            return None;
        }
        Some(self.n.map(|v| {
            let f = v.map(|c| c as f32 / 127.0);
            let l = (f[0] * f[0] + f[1] * f[1] + f[2] * f[2]).sqrt().max(1e-6);
            f.map(|c| c / l)
        }))
    }
}

/// Unit normal of the triangle `p` (counter-clockwise = towards the viewer), `None` when degenerate.
fn face_normal(p: &[[f32; 3]; 3]) -> Option<[f32; 3]> {
    let e1 = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
    let e2 = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
    let n = [
        e1[1] * e2[2] - e1[2] * e2[1],
        e1[2] * e2[0] - e1[0] * e2[2],
        e1[0] * e2[1] - e1[1] * e2[0],
    ];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    (len > 1e-12 && len.is_finite()).then(|| n.map(|c| c / len))
}

/// Quantized vertex normals of a triangle with face normal `f`: each candidate is normalized and kept when it is
/// finite and within 60° of `f` (sign ignored), otherwise `f` takes its place; all three equal to `f` → [`FLAT`].
fn vertex_normals_for(f: [f32; 3], cand: [Option<[f32; 3]>; 3]) -> [[i8; 3]; 3] {
    let q = |v: [f32; 3]| v.map(|c| (c * 127.0).round().clamp(-127.0, 127.0) as i8);
    let mut any = false;
    let n = cand.map(|c| {
        let ok = c.and_then(|v| {
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            if !(l > 1e-6 && l.is_finite()) {
                return None;
            }
            let u = v.map(|x| x / l);
            let cos = u[0] * f[0] + u[1] * f[1] + u[2] * f[2];
            (cos.abs() >= MAX_NORMAL_COS).then_some(u)
        });
        match ok {
            Some(u) if q(u) != q(f) && q(u) != q(f.map(|x| -x)) => {
                any = true;
                q(u)
            }
            _ => q(f),
        }
    });
    if any {
        n
    } else {
        FLAT
    }
}

/// Shade factor of a unit view-space normal: light fixed in view space from the upper left, two-sided.
fn shade(n: [f32; 3]) -> f32 {
    let l = [-0.35f32, 0.45, 1.0];
    let ll = (l[0] * l[0] + l[1] * l[1] + l[2] * l[2]).sqrt();
    0.35 + 0.65
        * ((n[0] * l[0] + n[1] * l[1] + n[2] * l[2]) / ll)
            .abs()
            .min(1.0)
}

/// Board solid (closed, outward winding → back faces culled).
pub const BOARD: u8 = 0;
/// Copper / silkscreen art on the top / bottom surface.
pub const TOP_ART: u8 = 1;
pub const BOTTOM_ART: u8 = 2;
/// Component bodies on the top / bottom side.
pub const TOP_BODY: u8 = 3;
pub const BOTTOM_BODY: u8 = 4;

/// Triangles of a board's 3D view + what went into it.
#[derive(Debug, Clone, Default)]
pub struct Scene3d {
    pub tris: Vec<Tri>,
    /// Placed component bodies drawn (extruded + STEP).
    pub bodies: usize,
    /// Those of [`Scene3d::bodies`] mounted on the bottom side (QUEUE Q-249).
    pub bottom_bodies: usize,
    /// Embedded STEP models meshed / not readable.
    pub models_ok: usize,
    pub models_failed: usize,
    /// Models the board names that are not on this computer (KiCad boards).
    pub missing: Vec<Missing>,
    /// Triangles shaded by per-vertex normals (curved surfaces); the rest are flat (QUEUE Q-226).
    pub smooth: usize,
    /// Triangles of the solder-mask sheets of both sides (QUEUE Q-226, 18d).
    pub mask: usize,
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// The boards of a scene made of several placed boards (multi-board assembly, `assembly_3d`); empty = the
    /// scene is one board lying in the XY plane with its top side towards +Z.
    pub parts: Vec<Part>,
    /// The board and the bodies on it, each as a range of `tris` (scene of one board).
    pub solids: Vec<SceneSolid>,
    /// Parts of the board nothing is drawn for.
    pub without: Vec<String>,
}

/// `Scene3d::tris[start..end]` are the board (`part` is `None`) or a body of a part.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneSolid {
    pub part: Option<String>,
    pub start: usize,
    pub end: usize,
}

/// One placed board of a scene of several boards: its triangles and where its top side points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Part {
    /// `Scene3d::tris[start..end]` are the triangles of this board.
    pub start: usize,
    pub end: usize,
    /// Unit vector out of the board's top side, in the scene.
    pub normal: [f32; 3],
    /// Centre of the board's bounds, in the scene (the painter path draws the farther board first).
    pub center: [f32; 3],
    /// How opaque it is drawn, 0 to 1.
    pub alpha: f32,
}

impl Scene3d {
    fn push_mesh(&mut self, m: &tr_3d::mesh::Mesh, t: &tr_3d::geom::Transform, group: u8) {
        for tri in m.indices.chunks_exact(3) {
            let mut p = [[0f32; 3]; 3];
            for (k, &i) in tri.iter().enumerate() {
                let q = m.positions[i as usize];
                let w = t.apply(tr_3d::geom::v3(q[0] as f64, q[1] as f64, q[2] as f64));
                p[k] = [w.x as f32, w.y as f32, w.z as f32];
            }
            let c = m
                .colors
                .get(tri[0] as usize)
                .copied()
                .unwrap_or([0.6, 0.6, 0.6]);
            let n = match face_normal(&p) {
                Some(f) if m.normals.len() == m.positions.len() => {
                    let cand = [0, 1, 2].map(|k| {
                        let q = m.normals[tri[k] as usize];
                        let w = t.apply_vec(tr_3d::geom::v3(q[0] as f64, q[1] as f64, q[2] as f64));
                        Some([w.x as f32, w.y as f32, w.z as f32])
                    });
                    vertex_normals_for(f, cand)
                }
                _ => FLAT,
            };
            self.tris.push(Tri {
                p,
                color: c,
                group,
                n,
            });
        }
    }

    /// Sets the bounds and the smooth-shaded count from the triangles.
    pub(crate) fn finish(&mut self) {
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        for t in &self.tris {
            for p in &t.p {
                for k in 0..3 {
                    lo[k] = lo[k].min(p[k]);
                    hi[k] = hi[k].max(p[k]);
                }
            }
        }
        if self.tris.is_empty() {
            lo = [0.0; 3];
            hi = [0.0; 3];
        }
        self.min = lo;
        self.max = hi;
        self.smooth = self.tris.iter().filter(|t| t.n != FLAT).count();
    }
}

/// The colours of a STEP model as the scene has them. The file holds them as the author saw them on the screen
/// (sRGB), the scene computes light in linear RGB; taken as they are, a full orange came out as a pale one.
pub(crate) fn linear_colours(mesh: &mut tr_3d::mesh::Mesh) {
    for v in mesh.colors.iter_mut().flatten() {
        *v = linear(*v);
    }
}

/// A component of an sRGB colour in linear RGB.
pub(crate) fn linear(v: f32) -> f32 {
    let c = v.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// The scene of one body that is no board (a mechanical part of an assembly).
pub(crate) fn scene_of_mesh(mesh: &tr_3d::mesh::Mesh) -> Scene3d {
    let mut s = Scene3d::default();
    s.push_mesh(mesh, &tr_3d::geom::Transform::IDENTITY, TOP_BODY);
    s.solids.push(SceneSolid {
        part: None,
        start: 0,
        end: s.tris.len(),
    });
    s.finish();
    s
}

/// Build the 3D scene of `board` (`path` = its PcbDoc, for the embedded model streams).
pub fn build_scene(board: &tr_model::Board, path: Option<&Path>) -> Scene3d {
    build_scene_of(&BoardModels::of(board, path, None))
}

/// Build the 3D scene of a board and its models.
pub fn build_scene_of(models: &BoardModels) -> Scene3d {
    let board = &models.board;
    use tr_3d::from_model as fm;
    let tol = 0.05;
    let opts = fm::ModelExportOptions::default();
    let (spec, _) = fm::board_spec(board, &opts);
    let mut s = Scene3d::default();
    let id = tr_3d::geom::Transform::IDENTITY;
    s.push_mesh(&tr_3d::view::board_mesh(&spec, tol), &id, BOARD);
    s.solids.push(SceneSolid {
        part: None,
        start: 0,
        end: s.tris.len(),
    });
    let lo = tr_3d::layers::LayerArtOptions {
        mask: Some(tr_3d::mask::MaskOptions::default()),
        ..Default::default()
    };
    let (art, _) = tr_3d::layers::layer_art_on(board, &spec.loops(), spec.thickness, &lo);
    let mid = (spec.thickness / 2.0) as f32;
    for l in &art {
        let top = l.mesh.positions.first().is_none_or(|p| p[2] >= mid);
        if matches!(l.layer, tr_model::Layer::SolderMask(_)) {
            s.mask += l.mesh.indices.len() / 3;
        }
        s.push_mesh(&l.mesh, &id, if top { TOP_ART } else { BOTTOM_ART });
    }
    // extruded bodies (generated, board frame) and STEP models (embedded streams, model frame)
    let mut meshes: std::collections::BTreeMap<String, tr_3d::mesh::Mesh> = Default::default();
    for body in board.bodies().iter() {
        if body.model != tr_model::BodyModel::Extruded {
            continue;
        }
        let (z0, z1) = (
            tr_model::units::to_mm(body.standoff),
            tr_model::units::to_mm(body.overall),
        );
        if body.outline.vertices.is_empty() || z1 <= z0 {
            continue;
        }
        let (a, b) = match body.side {
            tr_model::Side::Top => (spec.thickness + z0, spec.thickness + z1),
            tr_model::Side::Bottom => (-z1, -z0),
        };
        let mut m = tr_3d::view::extrusion_mesh(&[fm::contour_profile(&body.outline)], a, b, tol);
        m.paint([0.25, 0.25, 0.25]);
        meshes.insert(fm::extruded_key(body), m);
    }
    let (step, failed) = models.meshes();
    s.models_ok = step.len();
    s.models_failed = failed.len();
    s.missing = models.missing.iter().cloned().chain(failed).collect();
    let (pls, _, _) = fm::placed_bodies(board, spec.thickness);
    for (side, pl) in &pls {
        if let Some(m) = meshes
            .get(&pl.model)
            .or_else(|| step.get(&pl.model).map(|m| &**m))
        {
            // the body's own side: the painter path draws the far side's bodies before the board (Q-249)
            let g = match side {
                tr_model::Side::Bottom => BOTTOM_BODY,
                tr_model::Side::Top => TOP_BODY,
            };
            let start = s.tris.len();
            s.push_mesh(m, &pl.transform(spec.thickness), g);
            s.solids.push(SceneSolid {
                part: Some(pl.refdes.clone()),
                start,
                end: s.tris.len(),
            });
            s.bodies += 1;
            s.bottom_bodies += usize::from(g == BOTTOM_BODY);
        }
    }
    let drawn: std::collections::BTreeSet<&str> =
        s.solids.iter().filter_map(|b| b.part.as_deref()).collect();
    s.without = board
        .components()
        .iter()
        .map(|c| c.designator.clone())
        .filter(|d| !drawn.contains(d.as_str()))
        .collect();
    s.without
        .sort_by(|a, b| tr_out::assembly::natural_cmp(a, b));
    s.finish();
    s
}

/// Orthographic orbit camera. yaw = rotation about the board's Z axis, pitch = tilt (0 = looking straight down at
/// the top side, π = from below); `scale` = pixels per mm.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub target: [f32; 3],
    pub scale: f32,
}

impl Camera {
    /// Top view of the whole scene in `rect` (RefEDA's 0 key).
    pub fn fit(scene: &Scene3d, rect: egui::Rect) -> Camera {
        let c = [
            (scene.min[0] + scene.max[0]) / 2.0,
            (scene.min[1] + scene.max[1]) / 2.0,
            (scene.min[2] + scene.max[2]) / 2.0,
        ];
        let w = (scene.max[0] - scene.min[0]).max(1.0);
        let h = (scene.max[1] - scene.min[1]).max(1.0);
        let scale = (rect.width() / w).min(rect.height() / h) * 0.9;
        Camera {
            yaw: 0.0,
            pitch: 0.0,
            target: c,
            scale: scale.max(1e-3),
        }
    }

    /// World point → view space (x right, y up, z towards the viewer), relative to the target.
    pub fn view(&self, p: [f32; 3]) -> [f32; 3] {
        let (x, y, z) = (
            p[0] - self.target[0],
            p[1] - self.target[1],
            p[2] - self.target[2],
        );
        let (sy, cy) = self.yaw.sin_cos();
        let (x1, y1) = (cy * x + sy * y, -sy * x + cy * y);
        let (sp, cp) = self.pitch.sin_cos();
        // tilt about the view X axis: pitch > 0 shows the board's "front" (−Y) edge
        let (y2, z2) = (cp * y1 + sp * z, -sp * y1 + cp * z);
        [x1, y2, z2]
    }

    /// World point → screen position in `rect` + depth (larger = nearer).
    pub fn project(&self, p: [f32; 3], rect: egui::Rect) -> (egui::Pos2, f32) {
        let v = self.view(p);
        let c = rect.center();
        (
            egui::pos2(c.x + v[0] * self.scale, c.y - v[1] * self.scale),
            v[2],
        )
    }

    /// Orbit by a mouse drag (pixels): the surface under the cursor follows the drag (QUEUE Q-057). Dragging up
    /// tilts the board's front (−Y) edge towards the viewer, dragging down its back edge; a horizontal drag turns the
    /// board about its Z axis so that the side facing the viewer moves with the pointer – the front edge when the
    /// view shows it (pitch ≥ 0, also from below), the back edge otherwise.
    pub fn orbit(&mut self, d: egui::Vec2) {
        // the pitch itself, not its sine: the sine of π rounded to f32 is negative
        let turn = if self.pitch >= 0.0 { -1.0 } else { 1.0 };
        self.yaw += turn * d.x * 0.01;
        self.pitch = (self.pitch - d.y * 0.01).clamp(-std::f32::consts::PI, std::f32::consts::PI);
    }

    /// Orientation for the accessible label of the 3D view: `yaw <+d>° pitch <+d>°` (whole degrees).
    pub fn orientation_label(&self) -> String {
        format!(
            "yaw {:+.0}° pitch {:+.0}°",
            self.yaw.to_degrees(),
            self.pitch.to_degrees()
        )
    }

    /// Pan by a mouse drag (pixels): the target moves against the drag in the view plane.
    pub fn pan(&mut self, d: egui::Vec2) {
        let (dx, dy) = (-d.x / self.scale, d.y / self.scale);
        // inverse of view(): view x / y axes in world coordinates
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let ax = [cy, sy, 0.0];
        let ay = [-sy * cp, cy * cp, sp];
        for k in 0..3 {
            self.target[k] += ax[k] * dx + ay[k] * dy;
        }
    }

    /// Zoom by a factor about the screen centre.
    pub fn zoom(&mut self, f: f32) {
        self.scale = (self.scale * f).clamp(1e-3, 1e5);
    }
}

/// Paint the scene: per-vertex shading (view-space light from the upper left, two-sided; flat for triangles
/// without vertex normals), back-to-front order. Returns the number of triangles drawn.
pub fn paint(painter: &egui::Painter, scene: &Scene3d, cam: &Camera, rect: egui::Rect) -> usize {
    let order = draw_order(scene, cam, rect);
    let drawn = order.len();
    for chunk in order.chunks(20_000) {
        let mut mesh = egui::Mesh::default();
        for (_, _, pts, col) in chunk {
            let base = mesh.vertices.len() as u32;
            for (p, c) in pts.iter().zip(col) {
                mesh.colored_vertex(*p, *c);
            }
            mesh.add_triangle(base, base + 1, base + 2);
        }
        painter.add(egui::Shape::mesh(mesh));
    }
    drawn
}

/// One painter-path triangle: group rank, depth key, screen points, vertex colours.
type Drawn = (u8, f32, [egui::Pos2; 3], [egui::Color32; 3]);

/// The triangles [`paint`] draws, back to front. A scene of several placed boards ([`Scene3d::parts`]) is drawn
/// board by board, the board whose centre is farther from the viewer first, each in the order of a single board
/// about its own top-side direction (boards that run through each other are not sorted triangle by triangle –
/// the GPU path with its depth buffer is exact). What can be seen through comes after everything else, the part
/// that reaches nearest to the viewer last: a part around another one is drawn over it.
fn draw_order(scene: &Scene3d, cam: &Camera, rect: egui::Rect) -> Vec<Drawn> {
    let mut order: Vec<Drawn> = Vec::with_capacity(scene.tris.len());
    if scene.parts.is_empty() {
        part_order(&scene.tris, [0.0, 0.0, 1.0], cam, rect, &mut order);
        return order;
    }
    let mut parts: Vec<(f32, &Part)> = scene
        .parts
        .iter()
        .map(|p| {
            let end = p.end.min(scene.tris.len());
            let corners = scene.tris[p.start.min(end)..end].iter().flat_map(|t| t.p);
            let depth = if p.alpha < 1.0 {
                corners
                    .map(|p| cam.view(p)[2])
                    .fold(f32::NEG_INFINITY, f32::max)
            } else {
                cam.view(p.center)[2]
            };
            (depth, p)
        })
        .collect();
    let clear = |p: &Part| p.alpha < 1.0;
    parts.sort_by(|a, b| clear(a.1).cmp(&clear(b.1)).then(a.0.total_cmp(&b.0)));
    for (_, p) in parts {
        let end = p.end.min(scene.tris.len());
        let tris = &scene.tris[p.start.min(end)..end];
        let from = order.len();
        part_order(tris, p.normal, cam, rect, &mut order);
        if clear(p) {
            for c in order[from..].iter_mut().flat_map(|d| &mut d.3) {
                *c = c.gamma_multiply(p.alpha);
            }
        }
    }
    order
}

/// Appends the triangles of one board (`normal` = the direction out of its top side), back to front.
fn part_order(
    tris: &[Tri],
    normal: [f32; 3],
    cam: &Camera,
    rect: egui::Rect,
    order: &mut Vec<Drawn>,
) {
    let from = order.len();
    let (sy, cy) = cam.yaw.sin_cos();
    let (sp, cp) = cam.pitch.sin_cos();
    let tg = cam.target;
    let rot = |p: [f32; 3]| {
        let (x, y, z) = (p[0], p[1], p[2]);
        let (x1, y1) = (cy * x + sy * y, -sy * x + cy * y);
        [x1, cp * y1 + sp * z, -sp * y1 + cp * z]
    };
    // painter's order by groups (no depth buffer): the far side's bodies and art, the board solid (back faces
    // culled), the near side's art, the near side's bodies; depth-sorted inside a group. The top side faces the
    // viewer when the board normal has a positive view-space z (= cos pitch for a board lying in the XY plane).
    let nz = rot(normal)[2];
    let top_near = nz >= 0.0;
    let (near_art, near_body, far_art, far_body) = if top_near {
        (TOP_ART, TOP_BODY, BOTTOM_ART, BOTTOM_BODY)
    } else {
        (BOTTOM_ART, BOTTOM_BODY, TOP_ART, TOP_BODY)
    };
    let rank = |g: u8| -> u8 {
        if g == far_body {
            0
        } else if g == far_art {
            1
        } else if g == near_art {
            3
        } else if g == near_body {
            4
        } else {
            2
        }
    };
    let clip = rect.expand(rect.width().max(rect.height()));
    // a triangle smaller than this on screen (px²) is not drawn: invisible, and on big boards with detailed models
    // most of the triangles (sorting them was most of the frame)
    let min_area = 0.1;
    let view = |p: [f32; 3]| rot([p[0] - tg[0], p[1] - tg[1], p[2] - tg[2]]);
    let along = |p: [f32; 3]| normal[0] * p[0] + normal[1] * p[1] + normal[2] * p[2];
    let s2 = cam.scale * cam.scale;
    for t in tris {
        let v = t.p.map(view);
        let e1 = [v[1][0] - v[0][0], v[1][1] - v[0][1], v[1][2] - v[0][2]];
        let e2 = [v[2][0] - v[0][0], v[2][1] - v[0][1], v[2][2] - v[0][2]];
        let n = [
            e1[1] * e2[2] - e1[2] * e2[1],
            e1[2] * e2[0] - e1[0] * e2[2],
            e1[0] * e2[1] - e1[1] * e2[0],
        ];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len < 1e-12 {
            continue;
        }
        if t.group == BOARD && n[2] <= 0.0 {
            continue; // back face of the closed board solid
        }
        // screen area = |n.z| / 2 · scale²
        if n[2].abs() * 0.5 * s2 < min_area && t.group != BOARD {
            continue;
        }
        let ks = match t.vertex_normals() {
            Some(vn) => vn.map(|v| shade(rot(v))),
            None => [shade(n.map(|c| c / len)); 3],
        };
        let col = ks.map(|k| {
            let srgb = |c: f32| ((c * k).clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8;
            egui::Color32::from_rgb(srgb(t.color[0]), srgb(t.color[1]), srgb(t.color[2]))
        });
        let c = rect.center();
        let pts =
            [0, 1, 2].map(|i| egui::pos2(c.x + v[i][0] * cam.scale, c.y - v[i][1] * cam.scale));
        if pts.iter().all(|p| !clip.contains(*p)) {
            continue;
        }
        // art: height along the board normal as seen from the viewer's side (negative from below) – the sheets
        // are flat and stacked, so this is their true occlusion order from either side
        let depth = if t.group == TOP_ART || t.group == BOTTOM_ART {
            nz * (along(t.p[0]) + along(t.p[1]) + along(t.p[2])) / 3.0
        } else {
            (v[0][2] + v[1][2] + v[2][2]) / 3.0
        };
        order.push((rank(t.group), depth, pts, col));
    }
    order[from..].sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
}

/// Per board document: on/off, the camera and the scene (built on a worker thread).
#[derive(Default)]
pub struct View3d {
    pub on: bool,
    pub camera: Option<Camera>,
    /// A preset view chosen in a menu, shown as soon as the scene is there.
    pub preset: Option<crate::view3d_presets::Preset>,
    pub scene: Option<std::sync::Arc<Scene3d>>,
    /// Model revision the scene was built from.
    pub rev: Option<u64>,
    /// Designators of the parts the current variant does not fit: their bodies are not shown (Q-494).
    pub left_out: std::sync::Arc<std::collections::BTreeSet<String>>,
    /// [`View3d::left_out`] of the scene that is there or being built.
    built_without: std::sync::Arc<std::collections::BTreeSet<String>>,
    pending: Option<(u64, std::sync::mpsc::Receiver<Scene3d>)>,
}

impl View3d {
    /// Start (or keep) building the scene for revision `rev`; collect a finished build.
    /// `kicad` gives the models a KiCad board file names; it is asked only when a build starts.
    pub fn update(
        &mut self,
        board: &tr_model::Board,
        path: Option<PathBuf>,
        kicad: impl FnOnce() -> Option<KicadModels>,
        rev: u64,
    ) {
        if let Some((r, rx)) = &self.pending {
            match rx.try_recv() {
                Ok(s) => {
                    self.rev = Some(*r);
                    self.scene = Some(std::sync::Arc::new(s));
                    self.pending = None;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => self.pending = None,
            }
        }
        let same = self.built_without == self.left_out;
        if (self.rev == Some(rev) && same) || self.pending.is_some() {
            return;
        }
        self.built_without = self.left_out.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        // one copy per model revision (the build runs on a snapshot – ARCHITECTURE §2 threads)
        let (b, kicad, left_out) = (board.clone(), kicad(), self.left_out.clone());
        std::thread::spawn(move || {
            let models = BoardModels::of(&b, path.as_deref(), kicad.as_ref()).without(&left_out);
            let _ = tx.send(build_scene_of(&models));
        });
        self.pending = Some((rev, rx));
    }

    /// What the current variant leaves out of the view (Q-494).
    fn left_out_text(&self) -> Option<String> {
        match self.left_out.len() {
            0 => None,
            1 => Some("1 part of the variant not fitted".into()),
            n => Some(format!("{n} parts of the variant not fitted")),
        }
    }

    /// `label` with [`View3d::left_out_text`].
    pub fn with_variant(&self, label: String) -> String {
        match self.left_out_text() {
            Some(t) => format!("{label} · {t}"),
            None => label,
        }
    }

    /// Say in the corner of the view that parts are left out.
    pub fn paint_left_out(&self, p: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
        if let Some(t) = self.left_out_text() {
            let at = rect.left_top() + egui::vec2(8.0, 8.0);
            let font = egui::FontId::proportional(12.0);
            p.text(at, egui::Align2::LEFT_TOP, t, font, color);
        }
    }

    /// A build is running.
    pub fn building(&self) -> bool {
        self.pending.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect() -> egui::Rect {
        egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(200.0, 100.0))
    }

    /// QUEUE Q-249: a body on the bottom side was in the top bodies' draw group, so the painter path drew it over the
    /// board seen from the top. Two boxes of different heights at the same place, one on each side: the painter draws
    /// the far one before the board and the near one after it, from either side and tilted.
    /// The colours of a STEP model are the author's screen colours: 0.5 there is 0.214 in linear light.
    #[test]
    fn step_colours_become_linear() {
        let mut m = tr_3d::mesh::Mesh {
            colors: vec![[0.0, 0.5, 1.0], [0.04, 2.0, -1.0]],
            ..Default::default()
        };
        linear_colours(&mut m);
        let want = [[0.0, 0.21404, 1.0], [0.0031, 1.0, 0.0]];
        for (got, want) in m.colors.iter().flatten().zip(want.iter().flatten()) {
            let want: f32 = *want;
            assert!((got - want).abs() < 1e-4, "{got} {want}");
        }
    }

    #[test]
    fn bodies_are_painted_on_their_own_side_of_the_board() {
        use tr_model::units::{mm, Point};
        let square = |x0: f64, y0: f64, x1: f64, y1: f64| {
            tr_model::Contour::from_points([
                Point::mm(x0, y0),
                Point::mm(x1, y0),
                Point::mm(x1, y1),
                Point::mm(x0, y1),
            ])
        };
        let mut b = tr_model::BoardBuilder::new(2, mm(1.6));
        b.outline(square(0.0, 0.0, 40.0, 20.0));
        for (side, layer, h) in [
            (tr_model::Side::Top, tr_model::Layer::Mechanical(13), 2.0),
            (tr_model::Side::Bottom, tr_model::Layer::Mechanical(14), 5.0),
        ] {
            let outline = square(10.0, 5.0, 20.0, 15.0);
            let at = outline.vertices[0].p;
            let model = tr_model::BodyModel::Extruded;
            let id = b.add_body(None, layer, side, model, at, [0.0; 3], 0);
            let body = b.body_mut(id).unwrap();
            (body.outline, body.standoff, body.overall) = (outline, 0, mm(h));
        }
        let s = build_scene(&b.build(), None);
        assert_eq!((s.bodies, s.bottom_bodies), (2, 1));
        let z = |g: u8| -> (f32, f32) {
            let zs = s.tris.iter().filter(|t| t.group == g).flat_map(|t| t.p);
            zs.fold((f32::MAX, f32::MIN), |(lo, hi), p| {
                (lo.min(p[2]), hi.max(p[2]))
            })
        };
        let th = z(BOARD).1;
        assert!(z(TOP_BODY).0 >= th - 1e-3 && (z(TOP_BODY).1 - th - 2.0).abs() < 1e-3);
        assert!(z(BOTTOM_BODY).1 <= 1e-3 && (z(BOTTOM_BODY).0 + 5.0).abs() < 1e-3);
        // rank 0 is drawn first, the board has rank 2, rank 4 is drawn last
        let mut cam = Camera::fit(&s, rect());
        for (pitch, near) in [
            (0.0, TOP_BODY),
            (1.0, TOP_BODY),
            (std::f32::consts::PI, BOTTOM_BODY),
            (std::f32::consts::PI - 1.0, BOTTOM_BODY),
        ] {
            cam.pitch = pitch;
            let one = |g: u8| {
                let mut only = s.clone();
                only.tris.retain(|t| t.group == g || t.group == BOARD);
                let o = draw_order(&only, &cam, rect());
                let board = o.iter().position(|d| d.0 == 2).unwrap();
                let body = o.iter().position(|d| d.0 != 2).unwrap();
                (board < body, o.iter().filter(|d| d.0 != 2).count() > 0)
            };
            assert_eq!(one(TOP_BODY), (near == TOP_BODY, true), "pitch {pitch}");
            assert_eq!(
                one(BOTTOM_BODY),
                (near == BOTTOM_BODY, true),
                "pitch {pitch}"
            );
        }
    }

    /// Side wall of a 12-segment cylinder (radius 1, height 2) with outward surface normals per vertex.
    fn cylinder_wall() -> tr_3d::mesh::Mesh {
        let mut m = tr_3d::mesh::Mesh::default();
        let seg = 12;
        for i in 0..=seg {
            let a = i as f32 / seg as f32 * std::f32::consts::TAU;
            let (sa, ca) = a.sin_cos();
            for z in [0.0, 2.0] {
                m.positions.push([ca, sa, z]);
                m.normals.push([ca, sa, 0.0]);
                m.colors.push([0.5, 0.5, 0.5]);
            }
        }
        for i in 0..seg as u32 {
            let (a0, a1, b0, b1) = (2 * i, 2 * i + 1, 2 * i + 2, 2 * i + 3);
            m.indices.extend_from_slice(&[a0, b0, b1, a0, b1, a1]);
        }
        m
    }

    /// QUEUE Q-215 ph5 (c): a scene of several placed boards is painted board by board, the farther board first,
    /// each board about its own top-side direction.
    #[test]
    fn the_far_board_is_painted_first_and_a_turned_board_shows_its_near_side_last() {
        use tr_model::assembly::{Axis, Transform};
        let mut s = Scene3d::default();
        s.tris.push(Tri {
            p: [[0.0, 0.0, 2.0], [40.0, 0.0, 2.0], [40.0, 20.0, 2.0]],
            color: [0.1, 0.9, 0.1],
            group: TOP_ART,
            n: FLAT,
        });
        s.tris.push(Tri {
            p: [[0.0, 0.0, -1.0], [40.0, 20.0, -1.0], [40.0, 0.0, -1.0]],
            color: [0.5, 0.5, 0.5],
            group: BOTTOM_BODY,
            n: FLAT,
        });
        s.finish();
        // the second board 20 mm up, bottom side up
        let up = Transform {
            origin: [0, 0, 20 * tr_model::units::UNITS_PER_MM],
            ..Transform::IDENTITY
        }
        .quarter_turned(Axis::X, 2);
        let scene = crate::assembly_3d::place(&[(Transform::IDENTITY, &s), (up, &s)]);
        let green = |d: &Drawn| d.3[0].g() > d.3[0].r();
        let order = |cam: &Camera| -> Vec<bool> {
            draw_order(&scene, cam, rect()).iter().map(green).collect()
        };
        // from the top: the lower board first – its bottom body, then its top art; then the upper board, which
        // lies bottom up: its top art (now the far side), then its body (now the near side)
        let top = Camera::fit(&scene, rect());
        assert_eq!(order(&top), [false, true, true, false]);
        // from below the upper board is the farther one; each board's order is the other way round
        let mut below = top;
        below.pitch = std::f32::consts::PI;
        assert_eq!(order(&below), [false, true, true, false]);
        let first: Vec<f32> = draw_order(&scene, &below, rect())
            .iter()
            .map(|d| d.2[0].y)
            .collect();
        let _ = first;
        // one board at its own place draws as the same board without parts
        let one = crate::assembly_3d::place(&[(Transform::IDENTITY, &s)]);
        for cam in [top, below] {
            let a: Vec<_> = draw_order(&one, &cam, rect())
                .iter()
                .map(|d| (d.0, d.1, d.3))
                .collect();
            let b: Vec<_> = draw_order(&s, &cam, rect())
                .iter()
                .map(|d| (d.0, d.1, d.3))
                .collect();
            assert_eq!(a, b);
        }
    }

    #[test]
    fn a_part_around_another_one_is_drawn_after_it() {
        // both can be seen through; the middle of the inner one is nearer to the viewer than that of the outer one
        let tri = |z: f32, x: f32| Tri {
            p: [[0.0, 0.0, z], [10.0, 0.0, z], [0.0, 10.0, z]],
            color: [x, 0.0, 0.0],
            group: TOP_ART,
            n: FLAT,
        };
        for swap in [false, true] {
            let mut parts = vec![vec![tri(0.0, 1.0), tri(3.0, 1.0)], vec![tri(2.5, 0.2)]];
            if swap {
                parts.reverse();
            }
            let mut s = Scene3d::default();
            for tris in &parts {
                let start = s.tris.len();
                s.tris.extend(tris);
                s.parts.push(Part {
                    start,
                    end: s.tris.len(),
                    normal: [0.0, 0.0, 1.0],
                    center: [5.0, 5.0, if tris.len() == 2 { 1.5 } else { 2.5 }],
                    alpha: 0.5,
                });
            }
            s.finish();
            let o = draw_order(&s, &Camera::fit(&s, rect()), rect());
            let red: Vec<u8> = o.iter().map(|d| d.3[0].r()).collect();
            assert!(red[0] < red[1] && red[1] == red[2], "{red:?}");
        }
    }

    #[test]
    fn a_curved_surface_is_shaded_by_its_vertex_normals_and_a_flat_one_stays_flat() {
        let id = tr_3d::geom::Transform::IDENTITY;
        let mut s = Scene3d::default();
        s.push_mesh(&cylinder_wall(), &id, TOP_BODY);
        assert_eq!(s.tris.len(), 24);
        // every wall triangle carries vertex normals; triangles of neighbouring segments agree on the shared
        // vertex's normal (no stripes: the shade is continuous across the edge)
        assert!(s.tris.iter().all(|t| t.n != FLAT));
        let key = |p: [f32; 3]| p.map(|c| (c * 1000.0).round() as i32);
        let mut at: std::collections::HashMap<[i32; 3], [i8; 3]> = Default::default();
        for t in &s.tris {
            for k in 0..3 {
                let prev = at.insert(key(t.p[k]), t.n[k]);
                assert!(prev.is_none_or(|n| n == t.n[k]), "{:?}", t.p[k]);
            }
        }
        // the vertex normals point along the radius (horizontal), not along the facet
        let vn = s.tris[0].vertex_normals().unwrap();
        for (p, n) in s.tris[0].p.iter().zip(vn) {
            let r = (p[0] * p[0] + p[1] * p[1]).sqrt();
            assert!(
                (n[0] - p[0] / r).abs() < 0.02
                    && (n[1] - p[1] / r).abs() < 0.02
                    && n[2].abs() < 0.02
            );
        }
        // per-vertex shade differs inside one facet (interpolated), the facet's own shade would be one value
        let k = vn.map(shade);
        assert!(
            (k[0] - k[1]).abs() > 1e-3 || (k[1] - k[2]).abs() > 1e-3,
            "{k:?}"
        );
        // a flat quad whose vertex normals equal its face normal stays flat
        let mut q = tr_3d::mesh::Mesh {
            positions: vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
            ],
            normals: vec![[0.0, 0.0, 1.0]; 4],
            colors: vec![],
            indices: vec![0, 1, 2, 0, 2, 3],
        };
        let mut f = Scene3d::default();
        f.push_mesh(&q, &id, TOP_ART);
        assert!(f.tris.iter().all(|t| t.n == FLAT));
        // reversed normals (inward, sign ignored: two-sided) are used; a normal 90° off the facet, a zero and a
        // NaN normal fall back to the face normal; a mesh without normals is flat
        q.normals = vec![
            [0.0, 0.3, -1.0],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [f32::NAN, 0.0, 1.0],
        ];
        let mut g = Scene3d::default();
        g.push_mesh(&q, &id, TOP_ART);
        let up = [0i8, 0, 127];
        assert_ne!(g.tris[0].n[0], up);
        assert_eq!(g.tris[0].n[0][2], -122);
        assert_eq!(g.tris[0].n[1], up);
        assert_eq!(g.tris[0].n[2], up);
        assert_eq!(g.tris[1].n[2], up);
        q.normals.clear();
        let mut h = Scene3d::default();
        h.push_mesh(&q, &id, TOP_ART);
        assert!(h.tris.iter().all(|t| t.n == FLAT));
    }

    #[test]
    fn placed_vertex_normals_turn_with_the_body() {
        // a body turned 90° about Z: the wall normal at angle 0 (+X) must point along +Y in the world
        let t = tr_3d::geom::Transform {
            r: [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            t: tr_3d::geom::v3(5.0, 0.0, 0.0),
        };
        let mut s = Scene3d::default();
        s.push_mesh(&cylinder_wall(), &t, TOP_BODY);
        let vn = s.tris[0].vertex_normals().unwrap();
        assert!(
            (vn[0][1] - 1.0).abs() < 0.02 && vn[0][0].abs() < 0.02,
            "{vn:?}"
        );
    }

    #[test]
    fn top_view_maps_world_x_right_and_y_up() {
        let cam = Camera {
            yaw: 0.0,
            pitch: 0.0,
            target: [0.0; 3],
            scale: 2.0,
        };
        let (p, d) = cam.project([10.0, 5.0, 1.0], rect());
        assert_eq!(p, egui::pos2(120.0, 40.0));
        assert_eq!(d, 1.0);
        // from below (pitch π) the top side faces away: depth flips
        let below = Camera {
            pitch: std::f32::consts::PI,
            ..cam
        };
        assert!(below.project([0.0, 0.0, 1.0], rect()).1 < 0.0);
    }

    /// Screen position of a world point after an orbit drag `d` from the camera `cam`.
    fn after_orbit(cam: Camera, p: [f32; 3], d: egui::Vec2) -> (egui::Pos2, egui::Pos2) {
        let (a, _) = cam.project(p, rect());
        let mut c = cam;
        c.orbit(d);
        (a, c.project(p, rect()).0)
    }

    #[test]
    fn orbit_moves_the_surface_under_the_cursor_with_the_drag() {
        let cam = |pitch: f32| Camera {
            yaw: 0.0,
            pitch,
            target: [0.0; 3],
            scale: 2.0,
        };
        // top view: the top surface (z > 0) at the centre follows a vertical drag, the front edge (bottom of the
        // screen) a horizontal one
        let (a, b) = after_orbit(cam(0.0), [0.0, 0.0, 1.0], egui::vec2(0.0, 30.0));
        assert!(b.y > a.y + 0.1, "down: {a:?} → {b:?}");
        let (a, b) = after_orbit(cam(0.0), [0.0, 0.0, 1.0], egui::vec2(0.0, -30.0));
        assert!(b.y < a.y - 0.1, "up: {a:?} → {b:?}");
        let (a, b) = after_orbit(cam(0.0), [0.0, -20.0, 1.0], egui::vec2(30.0, 0.0));
        assert!(b.x > a.x + 0.1, "right: {a:?} → {b:?}");
        // the nearest point of the board in tilted views (front edge from above / below, back edge in the
        // other half) moves with the pointer on both axes
        for (pitch, near) in [
            (0.6, [0.0, -20.0, 1.0]),
            (2.5, [0.0, -20.0, -1.0]),
            (-0.6, [0.0, 20.0, 1.0]),
            (-2.5, [0.0, 20.0, -1.0]),
        ] {
            let c = cam(pitch);
            assert!(
                c.view(near)[2] > 0.0,
                "{pitch}: test point faces the viewer"
            );
            let (a, b) = after_orbit(c, near, egui::vec2(25.0, 0.0));
            assert!(b.x > a.x + 0.1, "{pitch} right: {a:?} → {b:?}");
            let (a, b) = after_orbit(c, near, egui::vec2(-25.0, 0.0));
            assert!(b.x < a.x - 0.1, "{pitch} left: {a:?} → {b:?}");
            let (a, b) = after_orbit(c, near, egui::vec2(0.0, 25.0));
            assert!(b.y > a.y + 0.1, "{pitch} down: {a:?} → {b:?}");
            let (a, b) = after_orbit(c, near, egui::vec2(0.0, -25.0));
            assert!(b.y < a.y - 0.1, "{pitch} up: {a:?} → {b:?}");
        }
        // dragging up from the top view shows the front edge upright (world +Z points up on the screen)
        let mut c = cam(0.0);
        c.orbit(egui::vec2(0.0, -50.0));
        assert!(c.pitch > 0.0 && c.view([0.0, 0.0, 1.0])[1] > 0.0, "{c:?}");
        assert_eq!(c.orientation_label(), "yaw +0° pitch +29°");
    }

    #[test]
    fn pan_moves_the_target_against_the_drag() {
        let mut cam = Camera {
            yaw: 0.0,
            pitch: 0.0,
            target: [0.0; 3],
            scale: 2.0,
        };
        cam.pan(egui::vec2(20.0, 0.0));
        assert!((cam.target[0] + 10.0).abs() < 1e-5, "{:?}", cam.target);
        // the point under the cursor stays under the cursor
        let (p, _) = cam.project([0.0, 0.0, 0.0], rect());
        assert!((p.x - 120.0).abs() < 1e-3);
    }

    #[test]
    fn the_sample_board_has_a_solid_and_copper() {
        let dir = std::env::temp_dir().join(format!("tr-ui-view3d-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        let pcb = dir.join("Demo.PcbDoc");
        let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&pcb).unwrap();
        let s = build_scene(&b, Some(&pcb));
        // the board solid alone is more than a box (12 triangles); copper / silk art on top
        assert!(s.tris.len() > 12, "{}", s.tris.len());
        assert_eq!(s.bodies, 0, "the sample has no 3D bodies");
        let bb = b.bbox();
        let w = (tr_model::units::to_mm(bb.max.x - bb.min.x)) as f32;
        assert!(
            (s.max[0] - s.min[0] - w).abs() < 0.5,
            "{:?} {:?} vs {w}",
            s.min,
            s.max
        );
        assert!(
            s.min[2] < 0.01 && s.max[2] > 1.0,
            "thickness {:?} {:?}",
            s.min,
            s.max
        );
        let cam = Camera::fit(&s, rect());
        let ctx = egui::Context::default();
        let mut drawn = 0;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            drawn = paint(ui.painter(), &s, &cam, rect());
        });
        out.textures_delta.clear();
        assert!(drawn > 12);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// QUEUE Q-226 (owner report 18d): the copper of both outer sides lies under a solder-mask sheet – dark green on
    /// bare laminate, lighter over copper – and only the mask openings show copper in the finish colour.
    #[test]
    fn the_sample_board_copper_is_under_solder_mask() {
        let dir = std::env::temp_dir().join(format!("tr-ui-view3d-mask-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        let pcb = dir.join("Demo.PcbDoc");
        let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&pcb).unwrap();
        let s = build_scene(&b, Some(&pcb));
        let _ = std::fs::remove_dir_all(&dir);
        let count = |g: u8, c: [f32; 3]| {
            s.tris
                .iter()
                .filter(|t| t.group == g && t.color == c)
                .count()
        };
        let (bare, over) = (tr_3d::mask::MASK_BARE, tr_3d::mask::MASK_OVER);
        for g in [TOP_ART, BOTTOM_ART] {
            assert!(count(g, bare) > 0, "group {g}: no mask on bare laminate");
        }
        assert!(count(TOP_ART, over) > 0, "no mask over the top copper");
        assert_eq!(
            count(TOP_ART, bare)
                + count(TOP_ART, over)
                + count(BOTTOM_ART, bare)
                + count(BOTTOM_ART, over),
            s.mask
        );
        // exposed copper only in the finish colour, and much less of it than mask (the openings)
        let cu = count(TOP_ART, tr_3d::layers::COPPER_EXPOSED);
        assert!(
            cu > 0 && cu < s.mask,
            "{cu} exposed copper vs {} mask",
            s.mask
        );
        // the top mask sheet covers the top copper: its upper face is above every copper face
        let top_z = |c: [f32; 3]| {
            s.tris
                .iter()
                .filter(|t| t.group == TOP_ART && t.color == c)
                .flat_map(|t| t.p.iter().map(|p| p[2]))
                .fold(f32::MIN, f32::max)
        };
        assert!(top_z(over) > top_z(tr_3d::layers::COPPER_EXPOSED));
    }

    /// The painter path draws stacked art sheets by height, not by triangle centre: a large low mask triangle whose
    /// centre is nearer to a tilted viewer still goes before the small copper triangle above it.
    #[test]
    fn art_sheets_are_painted_by_height_above_the_board() {
        let tri = |p: [[f32; 3]; 3], color: [f32; 3], group: u8| Tri {
            p,
            color,
            group,
            n: FLAT,
        };
        let low = [0.1, 0.4, 0.1];
        let high = [0.8, 0.6, 0.2];
        let mut s = Scene3d::default();
        // top side: low sheet (z 1.62) reaching far towards the viewer (−y), small high one (z 1.635) at y = 5
        s.tris.push(tri(
            [[-50.0, -60.0, 1.62], [50.0, -60.0, 1.62], [0.0, 6.0, 1.62]],
            low,
            TOP_ART,
        ));
        s.tris.push(tri(
            [[-1.0, 5.0, 1.635], [1.0, 5.0, 1.635], [0.0, 6.0, 1.635]],
            high,
            TOP_ART,
        ));
        // bottom side: seen from below the lower sheet (z −0.035) is the nearer one
        s.tris.push(tri(
            [
                [-50.0, -60.0, -0.02],
                [50.0, -60.0, -0.02],
                [0.0, 6.0, -0.02],
            ],
            low,
            BOTTOM_ART,
        ));
        s.tris.push(tri(
            [[-1.0, 5.0, -0.035], [1.0, 5.0, -0.035], [0.0, 6.0, -0.035]],
            high,
            BOTTOM_ART,
        ));
        s.finish();
        let r = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 400.0));
        let first = |pitch: f32, g: u8| {
            let cam = Camera {
                yaw: 0.0,
                pitch,
                target: [0.0, 0.0, 0.8],
                scale: 3.0,
            };
            let o = draw_order(&s, &cam, r);
            // the art group of the side facing the viewer has rank 3; which of its two triangles comes first
            let near: Vec<_> = o.iter().filter(|d| d.0 == 3).collect();
            assert_eq!(near.len(), 2, "pitch {pitch} group {g}");
            near[0].3[0].r() < near[1].3[0].r()
        };
        // tilted 60° from the top: the low (green, small red) triangle is drawn first
        assert!(
            first(1.05, TOP_ART),
            "top side: low sheet must be drawn first"
        );
        // from below (pitch past 90°): the bottom side's higher sheet (z −0.02, green) is the farther one
        assert!(first(std::f32::consts::PI - 1.05, BOTTOM_ART));
    }
}
