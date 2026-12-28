//! The 3D view of a multi-board assembly tab (QUEUE Q-215 phase 5 step c, spec §7f.5): every board entry whose
//! board document is read is drawn where its placement (Properties › Placement) puts it.
//!
//! * The scene of ONE board is the scene of the board's own 3D view ([`crate::view3d::build_scene`]). It is built
//!   on a worker thread, once per board document and reading (Reload Boards reads again); the board file is only
//!   read. Two entries of the same board document share it.
//! * The scene of the assembly is those triangles with each entry's transform applied (`p = rotation · p_board +
//!   origin`, the normals turned with it). A placement edit places the kept triangles again – nothing is meshed.
//! * A board that is not read is drawn as nothing and named in a line under the view (`MB3: board not read`),
//!   never as an invented shape.
//! * Camera and mouse map are those of the board's 3D view: Shift+right-drag or middle-drag orbits, right-drag
//!   pans, the wheel zooms, 0 = top view. The first view looks at the boards from the front at an angle, so boards
//!   placed above each other are all in sight; until the user turns, moves or zooms it, it keeps every board in
//!   sight (a board added or moved is not out of the picture). **Fit** keeps the direction and shows everything.
//! * A click on a board selects its row (the tab's one selection); the selected board gets an outline box. A
//!   double-click or right-click › Placement… brings its Properties › Placement to the front; hovering names it.
//! * An empty view carries the button that fills it (`+ Add Board Project…`, `Reload Boards`).
//! * Boards and parts that run into each other are red and named in a line under the view ([`assembly_collide`]).
//! * A mechanical part (a STEP file, [`crate::assembly_parts`]) is placed, picked, checked and moved as a board is; it
//!   has a colour and an opacity of its own.
//! * Cables of harnesses run between their connectors around everything else ([`crate::assembly_cables`]); a click on
//!   one selects its harness. The points a cable goes through are set here too ([`crate::assembly_route`]).
//! * AccessKit: one node `Assembly 3D view` whose value is `2 boards, bounds X a..b Y c..d Z e..f mm · yaw … pitch …`
//!   (millimetres of the assembly) for screen readers, the ui-script and the app tests.
//!
//! Licence: MIT OR Apache-2.0.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;

use tr_model::assembly::{Transform, ROTATION_ONE};
use tr_model::assembly_part::OPAQUE;
use tr_model::our_id::{IdKind, OurId};

use crate::assembly_cables::{Cables, Tube};
use crate::assembly_collide::{self, BoardSolids, Checker, Collision, Setup, Thing};
use crate::assembly_doc::{AssemblyDoc, DocReply, MenuCmd};
use crate::assembly_part_connectors::{self, Spot};
use crate::assembly_route::{self, Grip};
use crate::board_models::{missing_details, missing_text, step_scene, BoardModels};
use crate::view3d::{self, Camera, Part, Scene3d, Tri, FLAT};

/// The accessible name of the view (its value text holds the board count and the bounds).
pub const VIEW_LABEL: &str = "Assembly 3D view";

/// Colour of what runs into something else (linear RGB).
pub const COLLIDES: [f32; 3] = [0.75, 0.02, 0.02];

/// Direction of the first view: turned 30° about Z, tilted 55° from the top view towards the front edge.
pub const FIRST_YAW: f32 = -std::f32::consts::FRAC_PI_6;
pub const FIRST_PITCH: f32 = 55.0 * std::f32::consts::PI / 180.0;

/// The scene of one board document or STEP file, as read at one reading of the boards.
#[derive(Default)]
struct BoardScene {
    /// The reading ([`AssemblyDoc::reloads`]) `scene` was built for.
    reading: Option<u64>,
    /// The scene, or why the board file could not be read by the worker.
    scene: Option<Result<Shapes, String>>,
    /// Goes up with every finished build (tells the placed scene that its triangles are old).
    serial: u64,
    pending: Option<(u64, Receiver<Result<Shapes, String>>)>,
}

/// The triangles of one board document to draw, and its solids to look for collisions.
#[derive(Clone)]
struct Shapes {
    scene: Arc<Scene3d>,
    solids: Arc<BoardSolids>,
}

impl BoardScene {
    /// Collects a finished build and starts one when the scene is not of `reading`.
    fn update(
        &mut self,
        reading: u64,
        build: impl FnOnce() -> Result<Scene3d, String> + Send + 'static,
    ) {
        if let Some((r, rx)) = &self.pending {
            match rx.try_recv() {
                Ok(s) => {
                    self.reading = Some(*r);
                    self.scene = Some(s);
                    self.serial += 1;
                    self.pending = None;
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.pending = None,
            }
        }
        if self.reading == Some(reading) || self.pending.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(build().map(|s| Shapes {
                solids: Arc::new(BoardSolids::of(&s)),
                scene: Arc::new(s),
            }));
        });
        self.pending = Some((reading, rx));
    }
}

/// Reads the board document `board` of the board project `project_file` (only reads) and builds its 3D scene.
pub fn board_scene(project_file: &Path, board: &str) -> Result<Scene3d, String> {
    let models = BoardModels::read(project_file, board)?;
    Ok(view3d::build_scene_of(&models))
}

/// A drawn board of the assembly: its entry, its placement and the bounds of its own scene (board coordinates, mm).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoardBox {
    pub id: OurId,
    pub transform: Transform,
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl BoardBox {
    /// The eight corners of the box in the assembly, mm.
    pub fn corners(&self) -> [[f32; 3]; 8] {
        let mut out = [[0f32; 3]; 8];
        for (i, c) in out.iter_mut().enumerate() {
            let p = [0, 1, 2].map(|k| {
                if i >> k & 1 == 0 {
                    self.min[k]
                } else {
                    self.max[k]
                }
            });
            *c = placed_point(&self.transform, p);
        }
        out
    }
}

/// The rotation of `t` as plain numbers.
fn rotation(t: &Transform) -> [[f64; 3]; 3] {
    t.rotation
        .map(|row| row.map(|v| v as f64 / ROTATION_ONE as f64))
}

/// Where the point `p` of a board (mm) is in the assembly.
fn placed_point(t: &Transform, p: [f32; 3]) -> [f32; 3] {
    t.apply_mm(p.map(f64::from)).map(|v| v as f32)
}

/// The direction `d` of a board, in the assembly.
fn placed_direction(r: &[[f64; 3]; 3], d: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|i| (0..3).map(|k| r[i][k] * d[k] as f64).sum::<f64>() as f32)
}

/// The scene of the assembly: the triangles of every board scene at its placement, one [`Part`] per board in the
/// order given. Nothing is meshed here.
pub fn place(boards: &[(Transform, &Scene3d)]) -> Scene3d {
    let mut out = Scene3d::default();
    out.tris
        .reserve(boards.iter().map(|(_, s)| s.tris.len()).sum());
    for (t, s) in boards {
        let r = rotation(t);
        let start = out.tris.len();
        out.tris.extend(s.tris.iter().map(|tri| Tri {
            p: tri.p.map(|p| placed_point(t, p)),
            color: tri.color,
            group: tri.group,
            n: if tri.n == FLAT {
                FLAT
            } else {
                tri.n.map(|n| {
                    let v = placed_direction(&r, n.map(f32::from));
                    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
                    v.map(|c| (c / l * 127.0).round().clamp(-127.0, 127.0) as i8)
                })
            },
        }));
        out.bodies += s.bodies;
        out.bottom_bodies += s.bottom_bodies;
        out.models_ok += s.models_ok;
        out.models_failed += s.models_failed;
        out.mask += s.mask;
        let mid = [0, 1, 2].map(|k| (s.min[k] + s.max[k]) / 2.0);
        out.parts.push(Part {
            start,
            end: out.tris.len(),
            normal: placed_direction(&r, [0.0, 0.0, 1.0]),
            center: placed_point(t, mid),
            alpha: 1.0,
        });
    }
    out.finish();
    out
}

/// A length in mm with at most three decimals, without trailing zeros (`20`, `1.635`, `-0.035`).
fn mm(v: f32) -> String {
    let s = format!("{v:.3}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" || s.is_empty() {
        "0".to_string()
    } else {
        s.to_string()
    }
}

/// The bounds of a scene as the view's value text has them: `X a..b Y c..d Z e..f mm`.
pub fn bounds_text(scene: &Scene3d) -> String {
    let axis = |k: usize| format!("{}..{}", mm(scene.min[k]), mm(scene.max[k]));
    format!("X {} Y {} Z {} mm", axis(0), axis(1), axis(2))
}

/// The camera looking along `yaw` / `pitch` with the whole scene in `rect`.
pub fn fit_oriented(scene: &Scene3d, rect: egui::Rect, yaw: f32, pitch: f32) -> Camera {
    let mut cam = Camera {
        yaw,
        pitch,
        target: [0, 1, 2].map(|k| (scene.min[k] + scene.max[k]) / 2.0),
        scale: 1.0,
    };
    let (mut w, mut h) = (0f32, 0f32);
    for i in 0..8 {
        let p = [0, 1, 2].map(|k| {
            if i >> k & 1 == 0 {
                scene.min[k]
            } else {
                scene.max[k]
            }
        });
        let v = cam.view(p);
        w = w.max(v[0].abs() * 2.0);
        h = h.max(v[1].abs() * 2.0);
    }
    cam.scale = ((rect.width() / w.max(1.0)).min(rect.height() / h.max(1.0)) * 0.9).max(1e-3);
    cam
}

/// The board under the screen point `pos`: the one whose box the line of sight leaves nearest to the viewer.
/// `slack` (mm) widens the boxes, so a board seen on its edge can still be hit.
pub fn pick(
    boxes: &[BoardBox],
    cam: &Camera,
    rect: egui::Rect,
    pos: egui::Pos2,
    slack: f32,
) -> Option<OurId> {
    pick_box(boxes, cam, rect, pos, slack).map(|(_, id)| id)
}

/// [`pick`] with how near to the viewer the place is.
fn pick_box(
    boxes: &[BoardBox],
    cam: &Camera,
    rect: egui::Rect,
    pos: egui::Pos2,
    slack: f32,
) -> Option<(f64, OurId)> {
    let (sy, cy) = (cam.yaw.sin_cos().0 as f64, cam.yaw.sin_cos().1 as f64);
    let (sp, cp) = (cam.pitch.sin_cos().0 as f64, cam.pitch.sin_cos().1 as f64);
    // the view's axes in the assembly (the inverse of Camera::view): right, up, towards the viewer
    let right = [cy, sy, 0.0];
    let up = [-cp * sy, cp * cy, sp];
    let near = [sp * sy, -sp * cy, cp];
    let c = rect.center();
    let (vx, vy) = (
        ((pos.x - c.x) / cam.scale) as f64,
        (-(pos.y - c.y) / cam.scale) as f64,
    );
    let from = [0, 1, 2].map(|k| cam.target[k] as f64 + right[k] * vx + up[k] * vy);
    let mut best: Option<(f64, OurId)> = None;
    for b in boxes {
        let r = rotation(&b.transform);
        let o = b
            .transform
            .origin
            .map(|v| v as f64 / tr_model::units::UNITS_PER_MM as f64);
        // into the board's own coordinates: the transpose of the rotation
        let local = |w: [f64; 3]| [0, 1, 2].map(|k| (0..3).map(|i| r[i][k] * w[i]).sum::<f64>());
        let p = local([0, 1, 2].map(|k| from[k] - o[k]));
        let d = local(near);
        let (mut t0, mut t1) = (f64::NEG_INFINITY, f64::INFINITY);
        let mut hit = true;
        for k in 0..3 {
            let (lo, hi) = ((b.min[k] - slack) as f64, (b.max[k] + slack) as f64);
            if d[k].abs() < 1e-9 {
                hit &= p[k] >= lo && p[k] <= hi;
            } else {
                let (a, z) = ((lo - p[k]) / d[k], (hi - p[k]) / d[k]);
                t0 = t0.max(a.min(z));
                t1 = t1.min(a.max(z));
            }
        }
        if hit && t0 <= t1 && best.is_none_or(|(t, _)| t1 > t) {
            best = Some((t1, b.id));
        }
    }
    best
}

/// The surface of `tris` under `pos`: how near to the viewer it is, the triangle, and where in it (a share of each
/// corner); `None` beside them.
fn surface_at<'a>(
    tris: &'a [Tri],
    cam: &Camera,
    rect: egui::Rect,
    pos: egui::Pos2,
) -> Option<(f64, &'a Tri, [f64; 3])> {
    let near = |t: &'a Tri| {
        let [(a, za), (b, zb), (c, zc)] = t.p.map(|p| cam.project(p, rect));
        let cross = |u: egui::Vec2, v: egui::Vec2| f64::from(u.x * v.y - u.y * v.x);
        let area = cross(b - a, c - a);
        let [u, v, w] = [
            cross(b - pos, c - pos),
            cross(c - pos, a - pos),
            cross(a - pos, b - pos),
        ]
        .map(|x| x / area);
        (area != 0.0 && u >= 0.0 && v >= 0.0 && w >= 0.0).then(|| {
            let z = u * f64::from(za) + v * f64::from(zb) + w * f64::from(zc);
            (z, t, [u, v, w])
        })
    };
    let hits = tris.iter().filter_map(near);
    hits.max_by(|a, b| a.0.total_cmp(&b.0))
}

/// The cable hit at depth `near` (of its middle line) unless the board or part hit at depth `front` is nearer to
/// the viewer than the cable's surface.
fn in_front(cable: Option<(f32, &Tube)>, front: Option<f64>) -> Option<&Tube> {
    let (near, tube) = cable?;
    let surface = f64::from(near) + tube.radius;
    front.is_none_or(|d| d <= surface).then_some(tube)
}

/// Whether the line about collisions is shown under the view: something can collide (two boards or parts, a cable
/// that runs into something), or the search for the ways of the cables failed, also with one board.
fn collision_line_shown(drawn: bool, solids: usize, cable_hits: bool, cables_failed: bool) -> bool {
    drawn && (solids > 1 || cable_hits || cables_failed)
}

/// What a drawn thing of the scene is: entry, placement, build serial, colour and opacity.
type Stamp = (OurId, Transform, u64, Option<[u8; 3]>, u8);

/// The placed scene and what it was made of.
struct Placed {
    /// Every drawn board and mechanical part, in drawing order.
    key: Vec<Stamp>,
    scene: Arc<Scene3d>,
    boxes: Vec<BoardBox>,
}

impl Placed {
    /// The board or mechanical part under `pos`. A board is taken by its box, so a thin one is easy to hit; a part
    /// by its surface, because a chassis has the boards in its box.
    fn pick(&self, cam: &Camera, rect: egui::Rect, pos: egui::Pos2) -> Option<OurId> {
        let is_part = |b: &&BoardBox| b.id.kind() == IdKind::PartUse;
        let boards: Vec<BoardBox> = self.boxes.iter().filter(|b| !is_part(b)).copied().collect();
        let board = pick_box(&boards, cam, rect, pos, 3.0 / cam.scale);
        let parts = self.boxes.iter().filter(is_part).filter_map(|b| {
            pick_box(&[*b], cam, rect, pos, 0.0)?;
            Some((surface_at(self.tris(b.id)?, cam, rect, pos)?.0, b.id))
        });
        let hit = parts.chain(board).max_by(|a, b| a.0.total_cmp(&b.0));
        hit.map(|(_, id)| id)
    }

    /// How near to the viewer the drawn surface in front is under `pos` (the depth of [`Camera::project`]), to
    /// compare with a cable there. Boards count by their surface too: the box of a board reaches up to its tallest
    /// component everywhere.
    fn front_depth(&self, cam: &Camera, rect: egui::Rect, pos: egui::Pos2) -> Option<f64> {
        let under = |b: &&BoardBox| pick_box(&[**b], cam, rect, pos, 0.0).is_some();
        let hit = self.boxes.iter().filter(under);
        hit.filter_map(|b| Some(surface_at(self.tris(b.id)?, cam, rect, pos)?.0))
            .max_by(f64::total_cmp)
    }

    fn tris(&self, id: OurId) -> Option<&[Tri]> {
        let i = self.key.iter().position(|k| k.0 == id)?;
        let of = self.scene.parts.get(i)?;
        self.scene.tris.get(of.start..of.end)
    }

    /// The place on the surface of `id` under `pos`, also behind something else, and the way out of the surface.
    fn spot(&self, id: OurId, cam: &Camera, rect: egui::Rect, pos: egui::Pos2) -> Option<Spot> {
        let (_, tri, share) = surface_at(self.tris(id)?, cam, rect, pos)?;
        let [a, b, c] = tri.p.map(|p| p.map(f64::from));
        let at = [0, 1, 2].map(|k| a[k] * share[0] + b[k] * share[1] + c[k] * share[2]);
        let (u, v) = (
            [0, 1, 2].map(|k| b[k] - a[k]),
            [0, 1, 2].map(|k| c[k] - a[k]),
        );
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let len = n.iter().map(|x| x * x).sum::<f64>().sqrt();
        // towards the viewer: the sides of a surface in a file are not to be relied on
        let tip = [0, 1, 2].map(|k| (at[k] + n[k] / len) as f32);
        let back = cam.project(tip, rect).1 < cam.project(at.map(|x| x as f32), rect).1;
        let sign = if back { -1.0 } else { 1.0 };
        (len > 0.0).then(|| Spot {
            at,
            out: n.map(|x| x / len * sign),
        })
    }
}

/// What the 3D view of one assembly tab remembers between frames.
#[derive(Default)]
pub struct Assembly3d {
    /// `None` = not drawn yet.
    pub camera: Option<Camera>,
    /// The user turned, moved or zoomed the view: the camera is kept. Until then every frame keeps all boards
    /// in sight.
    pub touched: bool,
    /// The view the tab showed last besides the tables was this one (Show: Both then shows it, not the block view).
    pub last: bool,
    scenes: BTreeMap<(PathBuf, String), BoardScene>,
    /// The mechanical parts by their STEP file.
    files: BTreeMap<PathBuf, BoardScene>,
    placed: Option<Placed>,
    /// What the untouched camera was fitted to: number of the placed scene, size of the view.
    fitted: Option<(u64, [i32; 2])>,
    /// Counts the placed scenes.
    placings: u64,
    /// The boards as they are placed now, for the collisions.
    solids: Vec<assembly_collide::Placed>,
    collisions: Checker,
    cables: Cables,
    /// The point of a cable that is being dragged.
    grip: Option<Grip>,
    /// The cable the right-click menu is about, the place on it and its point there.
    menu_at: Option<(Tube, [f64; 3], Option<Grip>)>,
    /// The collision that was clicked last.
    shown: Option<Collision>,
    /// Parts without a 3D model, with their board.
    unchecked: Vec<String>,
    value: String,
    notes: Vec<(String, String)>,
    /// How many of them are boards or parts that are not read.
    unread: usize,
    /// [`AssemblyDoc::reloads`] when the boards were taken last.
    reading: u64,
    /// The STEP files of the mechanical parts when they were taken last.
    part_files: Vec<(OurId, PathBuf)>,
    /// How many boards are drawn.
    boards: usize,
}

/// The STEP file of every mechanical part of `doc`.
fn part_files(doc: &AssemblyDoc) -> Vec<(OurId, PathBuf)> {
    let parts = doc.assembly().parts();
    parts.map(|p| (p.id(), doc.project_path(&p.file))).collect()
}

impl Assembly3d {
    /// The scene drawn last (`None` before the first frame of the view).
    pub fn scene(&self) -> Option<Arc<Scene3d>> {
        self.placed.as_ref().map(|p| p.scene.clone())
    }

    /// The board or mechanical part drawn under `pos`.
    fn under(&self, cam: &Camera, rect: egui::Rect, pos: egui::Pos2) -> Option<OurId> {
        self.placed.as_ref()?.pick(cam, rect, pos)
    }

    /// The cable under `pos`, unless a board or part is drawn in front of it there.
    fn cable_at(&self, cam: &Camera, rect: egui::Rect, pos: egui::Pos2) -> Option<&Tube> {
        let cable = self.cables.pick_near(cam, rect, pos)?;
        let placed = self.placed.as_ref();
        let front = placed.and_then(|p| p.front_depth(cam, rect, pos));
        in_front(Some(cable), front)
    }

    /// The boards and mechanical parts drawn last, in drawing order.
    pub fn boxes(&self) -> &[BoardBox] {
        self.placed.as_ref().map_or(&[], |p| &p.boxes)
    }

    /// The value text of the view's AccessKit node as drawn last.
    pub fn value(&self) -> &str {
        &self.value
    }

    /// The lines under the view as drawn last: what is not shown and why (`MB3: board not read`, reason).
    pub fn notes(&self) -> &[(String, String)] {
        &self.notes
    }

    /// A build of a board scene is running.
    pub fn building(&self) -> bool {
        self.scenes
            .values()
            .chain(self.files.values())
            .any(|s| s.pending.is_some())
    }

    /// The collisions found last, those of cables behind the others, and whether they are of the boards as they are
    /// placed now.
    pub fn collisions(&self) -> (Vec<&Collision>, bool) {
        let now = !self.collisions.running() && !self.cables.running();
        (self.all_collisions().collect(), now)
    }

    fn all_collisions(&self) -> impl Iterator<Item = &Collision> {
        self.collisions.found().iter().chain(self.cables.found())
    }

    /// Whether the STEP file `file` of a mechanical part could be read, and why not; `None`: not read yet.
    pub(crate) fn part_read(&self, file: &std::path::Path) -> Option<Result<(), &str>> {
        let read = self.files.get(file)?.scene.as_ref()?;
        Some(read.as_ref().map(|_| ()).map_err(String::as_str))
    }

    /// The cables as they are drawn now; empty while their ways are looked for.
    pub fn tubes(&self) -> &[Tube] {
        self.cables.tubes()
    }

    /// How long every wire is on its way, mm ([`Cables::wire_ways`]); nothing while the cables are not laid for the
    /// assembly as it is now, as before the 3D view was shown.
    pub fn wire_ways(&self, doc: &AssemblyDoc) -> Option<BTreeMap<(OurId, OurId), Option<f64>>> {
        if self.reading != doc.reloads() || self.building() || self.part_files != part_files(doc) {
            return None;
        }
        self.cables
            .wire_ways(doc.assembly(), doc.cable_runs(), self.unread)
    }

    pub(crate) fn setup(&self, asm: &tr_model::assembly::Assembly) -> Setup {
        Setup::new(asm, self.solids.clone())
    }

    /// Reads the boards of `doc` that are not read yet although the view is not shown: a placement typed in the
    /// Properties panel stops in front of a collision too. `true` while there is something to wait for.
    pub fn keep_ready(doc: &mut AssemblyDoc) -> bool {
        let mut state = std::mem::take(&mut doc.view3d);
        state.update(doc);
        let busy = state.building() || state.collisions.running() || state.cables.running();
        doc.view3d = state;
        busy
    }

    /// Collects finished builds, starts missing ones and places the scenes of the boards that are read.
    fn update(&mut self, doc: &AssemblyDoc) {
        let reading = doc.reloads();
        self.reading = reading;
        self.part_files = part_files(doc);
        let mut used = BTreeSet::new();
        let mut parts: Vec<(Stamp, Arc<Scene3d>)> = Vec::new();
        self.solids.clear();
        self.unchecked.clear();
        self.notes.clear();
        self.unread = 0;
        for id in doc.rows() {
            let Some(b) = doc.assembly().board(id) else {
                continue;
            };
            if let Err(why) = doc.board_read(id) {
                self.unread += 1;
                self.notes
                    .push((format!("{}: board not read", b.designator), why));
                continue;
            }
            let key = (doc.project_path(&b.project), b.board.clone());
            let e = self.scenes.entry(key.clone()).or_default();
            let (file, board) = key.clone();
            e.update(reading, move || board_scene(&file, &board));
            match &e.scene {
                Some(Ok(Shapes { scene: s, solids })) => {
                    self.solids.push(assembly_collide::Placed {
                        id,
                        transform: b.transform,
                        solids: solids.clone(),
                    });
                    self.unchecked
                        .extend(s.without.iter().map(|d| format!("{} {d}", b.designator)));
                    if let Some(text) = missing_text(&s.missing) {
                        let text = format!("{}: {text}", b.designator);
                        self.notes.push((text, missing_details(&s.missing)));
                    }
                    let stamp = (id, b.transform, e.serial, None, OPAQUE);
                    parts.push((stamp, s.clone()));
                }
                Some(Err(why)) => {
                    self.unread += 1;
                    self.notes
                        .push((format!("{}: board not read", b.designator), why.clone()));
                }
                None => {}
            }
            used.insert(key);
        }
        self.scenes.retain(|k, _| used.contains(k));
        self.boards = parts.len();
        let mut used = BTreeSet::new();
        for p in doc.assembly().parts() {
            let file = doc.project_path(&p.file);
            let e = self.files.entry(file.clone()).or_default();
            let path = file.clone();
            e.update(reading, move || step_scene(&path));
            match &e.scene {
                Some(Ok(Shapes { scene: s, solids })) => {
                    self.solids.push(assembly_collide::Placed {
                        id: p.id(),
                        transform: p.transform,
                        solids: solids.clone(),
                    });
                    let stamp = (p.id(), p.transform, e.serial, p.colour, p.opacity);
                    parts.push((stamp, s.clone()));
                }
                Some(Err(why)) => {
                    self.unread += 1;
                    self.notes
                        .push((format!("{}: part not read", p.designator), why.clone()));
                }
                None => {}
            }
            used.insert(file);
        }
        self.files.retain(|k, _| used.contains(k));
        let key: Vec<Stamp> = parts.iter().map(|p| p.0).collect();
        let building = self.building();
        let red = !building && {
            let setup = self.setup(doc.assembly());
            self.collisions.update(&setup)
        };
        let laid = !building && {
            let runs = doc.cable_runs();
            self.cables.update(doc.assembly(), runs, &self.solids)
        };
        if self.cables.failed() {
            self.notes.push((
                "The search for the ways of the cables failed".into(),
                "No cable is drawn. They are laid again after the next change of the assembly."
                    .into(),
            ));
        }
        for t in self.cables.tubes().iter().filter(|t| !t.free) {
            self.notes.push(if !t.via.is_empty() {
                (
                    format!("{}: no free way through its points", t.name),
                    "A point of its route is inside something, or there is no room between two of them.".into(),
                )
            } else {
                (
                    format!("{}: no free way for the cable", t.name),
                    "Boards, parts or other cables leave no room for it. It is drawn straight on.".into(),
                )
            });
        }
        let same = self.placed.as_ref().is_some_and(|p| p.key == key);
        if same && !red && !laid {
            return;
        }
        let placed: Vec<(Transform, &Scene3d)> =
            parts.iter().map(|(k, s)| (k.1, s.as_ref())).collect();
        let mut scene = place(&placed);
        for (of, (k, _)) in scene.parts.iter_mut().zip(&parts) {
            of.alpha = f32::from(k.4) / f32::from(OPAQUE);
            if let Some(c) = k.3 {
                let c = c.map(|v| view3d::linear(f32::from(v) / 255.0));
                for t in &mut scene.tris[of.start..of.end] {
                    t.color = c;
                }
            }
        }
        for c in self.all_collisions() {
            for thing in [&c.a, &c.b] {
                let Thing::Board(board, part) = thing else {
                    continue;
                };
                let Some(i) = parts.iter().position(|p| p.0 .0 == *board) else {
                    continue;
                };
                let start = scene.parts[i].start;
                for s in parts[i].1.solids.iter().filter(|s| s.part == *part) {
                    for t in &mut scene.tris[start + s.start..start + s.end] {
                        t.color = COLLIDES;
                    }
                }
            }
        }
        self.cables.draw(&mut scene);
        if !same {
            self.placings += 1;
        }
        self.placed = Some(Placed {
            key,
            scene: Arc::new(scene),
            boxes: parts
                .iter()
                .filter(|(_, s)| !s.tris.is_empty())
                .map(|(k, s)| BoardBox {
                    id: k.0,
                    transform: k.1,
                    min: s.min,
                    max: s.max,
                })
                .collect(),
        });
    }

    /// The value text: how many boards are drawn, the bounds, what is missing, the direction of the view.
    fn value_text(&self, scene: &Scene3d, cam: Option<&Camera>) -> String {
        let n = self.boards;
        let mut v = format!("{n} board{}", if n == 1 { "" } else { "s" });
        if !scene.tris.is_empty() {
            v.push_str(&format!(", bounds {}", bounds_text(scene)));
        }
        let parts = self.placed.as_ref().map_or(0, |p| p.key.len());
        let parts = parts.saturating_sub(self.boards);
        if parts > 0 {
            let s = if parts == 1 { "" } else { "s" };
            v.push_str(&format!(", {parts} mechanical part{s}"));
        }
        let cables = self.cables.tubes().len();
        if cables > 0 {
            v.push_str(&format!(
                ", {cables} cable{}",
                if cables == 1 { "" } else { "s" }
            ));
        }
        if self.unread > 0 {
            v.push_str(&format!(", {} not read", self.unread));
        }
        if self.building() {
            v.push_str(", building");
        } else if self.cables.running() {
            v.push_str(", laying cables");
        }
        if let Some(c) = cam {
            v.push_str(&format!(" · {}", c.orientation_label()));
        }
        v
    }

    fn frame(&mut self, ui: &mut egui::Ui, doc: &mut AssemblyDoc, out: &mut Vec<DocReply>) {
        self.update(doc);
        let scene = self.scene().unwrap_or_default();
        let boxes = self.boxes().to_vec();
        let drawn = !scene.tris.is_empty();
        let (mut fit, mut top) = (false, false);
        ui.horizontal(|ui| {
            fit = ui
                .add_enabled(drawn, egui::Button::new("Fit"))
                .on_hover_text("Show everything, looking the same way")
                .on_disabled_hover_text("No board is drawn")
                .clicked();
            top = ui
                .add_enabled(drawn, egui::Button::new("Top View"))
                .on_hover_text("Look straight down at the assembly (0)")
                .on_disabled_hover_text("No board is drawn")
                .clicked();
            let part = doc.connector_pick().and_then(|p| doc.assembly().part(p.part));
            if let Some(p) = part {
                let ask = format!("Click the place on {} where the cable goes · Escape stops", p.designator);
                ui.colored_label(ui.visuals().warn_fg_color, ask);
            } else {
                ui.weak("Shift+right-drag or middle-drag turns · right-drag moves · wheel zooms · click selects");
            }
        });
        let notes = self.notes.clone();
        let mut size = ui.available_size();
        let checked = collision_line_shown(
            drawn,
            self.solids.len(),
            !self.cables.found().is_empty(),
            self.cables.failed(),
        );
        for _ in 0..usize::from(!notes.is_empty()) + usize::from(checked) {
            size.y = (size.y - ui.text_style_height(&egui::TextStyle::Body) - 8.0).max(40.0);
        }
        let (resp, painter) = ui.allocate_painter(size, egui::Sense::click_and_drag());
        let rect = resp.rect;
        painter.rect_filled(rect, 0.0, tr_render::palette::VIEW3D_BG);
        if self.building() || self.collisions.running() || self.cables.running() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
        if !drawn {
            // an empty view carries the button that fills it (desktop-ux-review D2)
            let (text, button) = if self.building() {
                ("Building the 3D view…", None)
            } else if doc.assembly().boards().next().is_none()
                && doc.assembly().parts().next().is_none()
            {
                (
                    "No boards yet",
                    Some((
                        "+ Add Board Project…",
                        "Reference a board of a board project; it is drawn here",
                        MenuCmd::AddBoard,
                    )),
                )
            } else {
                (
                    "No board is read – the Status column of the Boards table says why",
                    Some((
                        "Reload Boards",
                        "Read every board project and board document again",
                        MenuCmd::ReloadBoards,
                    )),
                )
            };
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                text,
                egui::FontId::proportional(14.0),
                ui.visuals().weak_text_color(),
            );
            if let Some((label, hint, cmd)) = button {
                let at = egui::Rect::from_center_size(
                    rect.center() + egui::vec2(0.0, 30.0),
                    egui::vec2(190.0, 26.0),
                );
                if ui
                    .put(at, egui::Button::new(label))
                    .on_hover_text(hint)
                    .clicked()
                {
                    out.push(DocReply::Menu(cmd));
                }
            }
            self.camera = None;
            self.fitted = None;
        } else {
            self.draw(ui, doc, &resp, &painter, &scene, &boxes, (fit, top), out);
        }
        self.value = self.value_text(&scene, self.camera.as_ref());
        let value = self.value.clone();
        resp.widget_info(|| {
            let mut info = egui::WidgetInfo::labeled(egui::WidgetType::Other, true, VIEW_LABEL);
            info.current_text_value = Some(value.clone());
            info
        });
        if checked {
            let clicked = assembly_collide::line(
                ui,
                doc.assembly(),
                &self.collisions,
                &self.cables,
                &self.unchecked,
            );
            if let Some(c) = clicked {
                self.show_collision(&c, rect);
                match (&c.a, &c.b) {
                    (Thing::Cable(id, _), _) => doc.select_harness(id.harness),
                    (_, Thing::Board(id, _)) if doc.selected != Some(*id) => doc.select_board(*id),
                    _ => {}
                }
                self.shown = Some(c);
                ui.ctx().request_repaint();
            }
        }
        if !notes.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for (text, why) in &notes {
                    ui.colored_label(ui.visuals().warn_fg_color, text)
                        .on_hover_text(why);
                }
                if ui
                    .small_button("Reload Boards")
                    .on_hover_text("Read every board project and board document again")
                    .clicked()
                {
                    out.push(DocReply::Menu(MenuCmd::ReloadBoards));
                }
            });
        }
    }

    /// The place of the collision in the middle, near enough to see it, looked at from the same side.
    fn show_collision(&mut self, c: &Collision, rect: egui::Rect) {
        if let Some(cam) = &mut self.camera {
            cam.target = c.at;
            cam.scale = cam.scale.max(rect.width().min(rect.height()) / 60.0);
            self.touched = true;
        }
    }

    /// Camera, pointer, picture, the outline of the selected board, the right-click menu.
    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        ui: &mut egui::Ui,
        doc: &mut AssemblyDoc,
        resp: &egui::Response,
        painter: &egui::Painter,
        scene: &Arc<Scene3d>,
        boxes: &[BoardBox],
        (fit, top): (bool, bool),
        out: &mut Vec<DocReply>,
    ) {
        let rect = resp.rect;
        let stamp = (
            self.placings,
            [rect.width().round() as i32, rect.height().round() as i32],
        );
        if self.camera.is_none() || (!self.touched && self.fitted != Some(stamp)) {
            self.camera = Some(fit_oriented(scene, rect, FIRST_YAW, FIRST_PITCH));
            self.fitted = Some(stamp);
        }
        let mut cam = self.camera.unwrap_or_else(|| Camera::fit(scene, rect));
        let (shift, zero, scroll) = ui.input(|i| {
            (
                i.modifiers.shift,
                !i.modifiers.any() && i.key_pressed(egui::Key::Num0),
                i.smooth_scroll_delta.y,
            )
        });
        let chosen = doc.sel_harness.as_ref().map(|s| s.harness);
        let origin = ui.input(|i| i.pointer.press_origin());
        if resp.drag_started_by(egui::PointerButton::Primary) {
            self.grip = origin
                .and_then(|p| assembly_route::grip_at(self.cables.tubes(), chosen, &cam, rect, p));
        }
        if let Some(g) = &mut self.grip {
            // from where the button went down: the first points of the way start the drag
            if let (Some(from), Some(to)) = (origin, resp.interact_pointer_pos()) {
                let d = assembly_route::screen_move(&cam, to - from);
                g.at = [0, 1, 2].map(|k| g.from[k] + d[k]);
            }
        }
        let mut route = Ok(());
        if resp.drag_stopped() {
            if let Some(g) = self.grip.take() {
                route = doc.move_route_point(g.run, g.point, g.at);
            }
        }
        let mut menu_fit = false;
        let mut menu_top = false;
        // the right-click menu is about the board under the pointer: it is selected first
        if resp.secondary_clicked() {
            let at = resp.interact_pointer_pos();
            self.menu_at = at.and_then(|p| {
                let tube = self.cable_at(&cam, rect, p)?.clone();
                let place = assembly_route::under(&tube, &cam, rect, p);
                let of = Some(tube.id.harness);
                let point = assembly_route::grip_at(self.cables.tubes(), of, &cam, rect, p);
                Some((tube, place, point))
            });
            if let Some((tube, ..)) = &self.menu_at {
                doc.select_harness(tube.id.harness);
            } else if let Some(id) = at.and_then(|p| self.under(&cam, rect, p)) {
                if doc.selected != Some(id) {
                    doc.select_board(id);
                }
            }
        }
        let selected = doc.selected;
        let menu_at = self.menu_at.clone();
        resp.context_menu(|ui| {
            if let Some((tube, place, point)) = &menu_at {
                if ui
                    .button("Add Route Point")
                    .on_hover_text("The cable goes through this place; drag it where you want it")
                    .clicked()
                {
                    route = doc.add_route_point(tube, *place);
                    ui.close();
                }
                let there = egui::Button::new("Remove Route Point");
                let r = ui
                    .add_enabled(point.is_some(), there)
                    .on_disabled_hover_text("Right-click a point of the cable");
                if let (true, Some(g)) = (r.clicked(), point) {
                    route = doc.remove_route_point(g.run, g.point);
                    ui.close();
                }
                ui.separator();
            }
            if ui
                .add_enabled(selected.is_some(), egui::Button::new("Placement…"))
                .on_hover_text(
                    "Position and rotation of the selected board or part, in the Properties panel",
                )
                .on_disabled_hover_text("Right-click a board or a part")
                .clicked()
            {
                out.push(DocReply::Menu(MenuCmd::Placement));
                ui.close();
            }
            let put = crate::assembly_cmds::AsmCmd::PutOnConnected;
            if ui
                .add_enabled(put.enabled(doc), egui::Button::new(put.label()))
                .on_hover_text(put.hover())
                .on_disabled_hover_text(put.needs())
                .clicked()
            {
                out.push(DocReply::Menu(MenuCmd::PutOn));
                ui.close();
            }
            if ui
                .button("Add Board Project…")
                .on_hover_text("Reference a board of a board project; it is drawn here")
                .clicked()
            {
                out.push(DocReply::Menu(MenuCmd::AddBoard));
                ui.close();
            }
            let add = crate::assembly_cmds::AsmCmd::AddPart;
            if ui.button(add.label()).on_hover_text(add.hover()).clicked() {
                doc.open_add_part();
                ui.close();
            }
            if ui
                .button("Reload Boards")
                .on_hover_text("Read every board project and board document again")
                .clicked()
            {
                out.push(DocReply::Menu(MenuCmd::ReloadBoards));
                ui.close();
            }
            ui.separator();
            if ui.button("Fit").clicked() {
                menu_fit = true;
                ui.close();
            }
            if ui.button("Top View").clicked() {
                menu_top = true;
                ui.close();
            }
        });
        if top || menu_top || (resp.hovered() && zero) {
            cam = Camera::fit(scene, rect);
            self.touched = true;
        } else if fit || menu_fit {
            cam = fit_oriented(scene, rect, cam.yaw, cam.pitch);
            self.touched = true;
        }
        if resp.dragged_by(egui::PointerButton::Middle)
            || (shift && resp.dragged_by(egui::PointerButton::Secondary))
        {
            cam.orbit(resp.drag_delta());
            self.touched = true;
        } else if resp.dragged_by(egui::PointerButton::Secondary) {
            cam.pan(resp.drag_delta());
            self.touched = true;
        }
        if resp.hovered() && scroll != 0.0 {
            cam.zoom((scroll * 0.002).exp());
            self.touched = true;
        }
        self.camera = Some(cam);
        let picking = doc.connector_pick();
        if picking.is_some() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            doc.stop_connector_pick();
        }
        if let (true, Some(pick)) = (resp.clicked(), picking) {
            let at = resp.interact_pointer_pos();
            let placed = self.placed.as_ref();
            let spot = at.and_then(|p| placed?.spot(pick.part, &cam, rect, p));
            route = doc.connector_picked(spot);
        } else if resp.clicked() {
            let at = resp.interact_pointer_pos();
            let cable = at.and_then(|p| self.cable_at(&cam, rect, p));
            match at.and_then(|p| self.under(&cam, rect, p)) {
                _ if cable.is_some() => {
                    if let Some(t) = cable {
                        doc.select_harness(t.id.harness);
                    }
                }
                Some(id) => {
                    if doc.selected != Some(id) {
                        doc.select_board(id);
                    }
                }
                None => doc.clear_selection(),
            }
        }
        // a double-click on a cable puts a point there
        let twice = resp
            .double_clicked()
            .then(|| resp.interact_pointer_pos())
            .flatten();
        if let Some(p) = twice {
            let hit = self.cable_at(&cam, rect, p).cloned();
            let on_point = assembly_route::grip_at(self.cables.tubes(), chosen, &cam, rect, p);
            if let (Some(t), None) = (hit, on_point) {
                route = doc.add_route_point(&t, assembly_route::under(&t, &cam, rect, p));
            }
        }
        if let Err(why) = route {
            out.push(DocReply::Message(why));
        }
        // a double-click on a board is its Placement (Properties to the front), as the block's menu entry
        if resp.double_clicked() && picking.is_none() && doc.selected.is_some() {
            out.push(DocReply::Menu(MenuCmd::Placement));
        }
        // the cable or board under the pointer says which one it is
        let over = resp
            .hover_pos()
            .filter(|_| !resp.dragged() && !resp.context_menu_opened());
        if let Some(t) = over.and_then(|p| self.cable_at(&cam, rect, p)) {
            let long: f64 = t
                .points
                .windows(2)
                .map(|w| {
                    (0..3)
                        .map(|k| (w[1][k] - w[0][k]).powi(2))
                        .sum::<f64>()
                        .sqrt()
                })
                .sum();
            resp.clone().on_hover_text_at_pointer(format!(
                "Cable {} – {:.0} mm from connector to connector, {:.1} mm thick. Click selects it",
                t.name,
                long,
                2.0 * t.radius
            ));
        } else if let Some(name) = over
            .and_then(|p| self.under(&cam, rect, p))
            .and_then(|id| Some(doc.assembly().placed(id)?.0.to_string()))
        {
            resp.clone().on_hover_text_at_pointer(format!(
                "{name} – click selects it, double-click or right-click › Placement… places it"
            ));
        }
        // GPU path (depth buffer) when the app runs on wgpu, the painter path otherwise – as the board's 3D view
        let (shown, how, adapter) = match crate::gpu3d::renderer() {
            Some(g) => {
                let mut g = g.lock().unwrap_or_else(|e| e.into_inner());
                let tex = g.frame(
                    &format!("assembly-3d:{}", doc.path.display()),
                    scene,
                    &cam,
                    rect,
                    ui.ctx().pixels_per_point(),
                    tr_render::palette::VIEW3D_BG,
                );
                painter.image(
                    tex,
                    rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
                (scene.tris.len(), "GPU", format!(" {}", g.adapter()))
            }
            None => (
                view3d::paint(&painter.with_clip_rect(rect), scene, &cam, rect),
                "CPU",
                String::new(),
            ),
        };
        // the selected board: the edges of its box
        if let Some(b) = boxes.iter().find(|b| Some(b.id) == doc.selected) {
            let c = b.corners().map(|p| cam.project(p, rect).0);
            let stroke = egui::Stroke::new(1.5, tr_render::palette::ACCENT);
            let lines = painter.with_clip_rect(rect);
            for i in 0..8usize {
                for k in 0..3 {
                    if i >> k & 1 == 0 {
                        lines.line_segment([c[i], c[i | 1 << k]], stroke);
                    }
                }
            }
        }
        assembly_part_connectors::draw(&painter.with_clip_rect(rect), doc, &cam, rect);
        // the selected harness: its middle line
        let chosen = doc.sel_harness.as_ref().map(|s| s.harness);
        for t in self
            .cables
            .tubes()
            .iter()
            .filter(|t| Some(t.id.harness) == chosen)
        {
            let line = t
                .points
                .iter()
                .map(|p| cam.project(p.map(|v| v as f32), rect).0);
            painter.with_clip_rect(rect).add(egui::Shape::line(
                line.collect(),
                egui::Stroke::new(2.0, tr_render::palette::ACCENT),
            ));
        }
        assembly_route::draw(
            &painter.with_clip_rect(rect),
            self.cables.tubes(),
            chosen,
            self.grip,
            &cam,
            rect,
        );
        // the place may be inside a part: a ring says where, the one that was clicked is thicker
        for c in self.all_collisions() {
            let at = cam.project(c.at, rect).0;
            let wide = if self.shown.as_ref() == Some(c) {
                3.0
            } else {
                1.5
            };
            let red = egui::Stroke::new(wide, ui.visuals().error_fg_color);
            painter.with_clip_rect(rect).circle_stroke(at, 9.0, red);
        }
        let font = egui::FontId::monospace(11.0);
        let weak = ui.visuals().weak_text_color();
        let room = rect.width() - 16.0;
        let line = status_line(
            how,
            &adapter,
            shown,
            &bounds_text(scene),
            &cam.orientation_label(),
            |t| {
                painter
                    .layout_no_wrap(t.to_string(), font.clone(), weak)
                    .size()
                    .x
                    <= room
            },
        );
        painter.with_clip_rect(rect).text(
            rect.left_bottom() + egui::vec2(8.0, -8.0),
            egui::Align2::LEFT_BOTTOM,
            line,
            font,
            weak,
        );
    }
}

/// Q-323 (ux review ph5-d #4): the status line under the 3D view – the longest of these that `fits`: everything;
/// without the graphics adapter's name; without the triangle count too; bounds and view only. Before, the line
/// was cut at the right edge of a 1280 px window and the view's orientation was lost.
pub fn status_line(
    how: &str,
    adapter: &str,
    triangles: usize,
    bounds: &str,
    view: &str,
    fits: impl Fn(&str) -> bool,
) -> String {
    let all = [
        format!("3D {how}{adapter} · {triangles} triangles drawn · {bounds} · {view}"),
        format!("3D {how} · {triangles} triangles drawn · {bounds} · {view}"),
        format!("3D {how} · {bounds} · {view}"),
        format!("{bounds} · {view}"),
    ];
    let last = all[3].clone();
    all.into_iter().find(|t| fits(t)).unwrap_or(last)
}

/// Draws the 3D view of the assembly `doc` into the rest of `ui`.
pub fn show(ui: &mut egui::Ui, doc: &mut AssemblyDoc) -> Vec<DocReply> {
    let mut out = Vec::new();
    let mut state = std::mem::take(&mut doc.view3d);
    state.frame(ui, doc, &mut out);
    doc.view3d = state;
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::assembly::Axis;

    const MM: i64 = tr_model::units::UNITS_PER_MM;

    /// Q-323 (ux review ph5-d #4): the status line drops the adapter name first, then the triangle count, then the
    /// renderer – bounds and view orientation stay.
    #[test]
    fn the_status_line_drops_the_adapter_first_and_keeps_bounds_and_view() {
        let line = |room: usize| {
            status_line(
                "GPU",
                " Intel(R) UHD Graphics 630 (Dx12)",
                6572,
                "X 100..180 Y -80..80 Z -0.035..20.035 mm",
                "yaw -30° pitch +55°",
                |t| t.chars().count() <= room,
            )
        };
        let full = concat!(
            "3D GPU Intel(R) UHD Graphics 630 (Dx12) · 6572 triangles drawn · ",
            "X 100..180 Y -80..80 Z -0.035..20.035 mm · yaw -30° pitch +55°"
        );
        assert_eq!(line(500), full);
        assert_eq!(
            line(110),
            "3D GPU · 6572 triangles drawn · X 100..180 Y -80..80 Z -0.035..20.035 mm · yaw -30° pitch +55°"
        );
        assert_eq!(
            line(80),
            "3D GPU · X 100..180 Y -80..80 Z -0.035..20.035 mm · yaw -30° pitch +55°"
        );
        assert_eq!(
            line(10),
            "X 100..180 Y -80..80 Z -0.035..20.035 mm · yaw -30° pitch +55°"
        );
    }

    /// A "board" 40 × 20 × 2 mm: one flat triangle on its top side and one smooth one on its bottom side.
    fn slab() -> Scene3d {
        let mut s = Scene3d::default();
        s.tris.push(Tri {
            p: [[0.0, 0.0, 2.0], [40.0, 0.0, 2.0], [40.0, 20.0, 2.0]],
            color: [0.1, 0.5, 0.1],
            group: view3d::TOP_ART,
            n: FLAT,
        });
        s.tris.push(Tri {
            p: [[0.0, 0.0, 0.0], [40.0, 20.0, 0.0], [40.0, 0.0, 0.0]],
            color: [0.5, 0.5, 0.5],
            group: view3d::BOTTOM_BODY,
            n: [[0, 0, -127], [0, 90, -90], [90, 0, -90]],
        });
        s.finish();
        s
    }

    fn rect() -> egui::Rect {
        egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 300.0))
    }

    #[test]
    fn placing_moves_and_turns_the_triangles_and_keeps_their_number() {
        let s = slab();
        // MB2 of the spec's sample: 20 mm up, half a turn about X
        let up = Transform {
            origin: [0, 0, 20 * MM],
            ..Transform::IDENTITY
        }
        .quarter_turned(Axis::X, 2);
        let a = place(&[(Transform::IDENTITY, &s), (up, &s)]);
        assert_eq!(a.tris.len(), 4);
        assert_eq!(a.parts.len(), 2);
        assert_eq!((a.parts[0].start, a.parts[0].end), (0, 2));
        assert_eq!((a.parts[1].start, a.parts[1].end), (2, 4));
        // the first board is where its own scene has it
        assert_eq!(a.tris[0].p, s.tris[0].p);
        assert_eq!(a.tris[1].n, s.tris[1].n);
        assert_eq!(a.parts[0].normal, [0.0, 0.0, 1.0]);
        // half a turn about X through the board's origin: (x, y, z) → (x, −y, −z), then 20 mm up
        assert_eq!(
            a.tris[2].p,
            [[0.0, 0.0, 18.0], [40.0, 0.0, 18.0], [40.0, -20.0, 18.0]]
        );
        assert_eq!(a.tris[2].n, FLAT);
        assert_eq!(a.tris[3].n, [[0, 0, 127], [0, -90, 90], [90, 0, 90]]);
        assert_eq!(a.parts[1].normal, [0.0, 0.0, -1.0]);
        assert_eq!(a.parts[1].center, [20.0, -10.0, 19.0]);
        assert_eq!((a.min, a.max), ([0.0, -20.0, 0.0], [40.0, 20.0, 20.0]));
        assert_eq!(bounds_text(&a), "X 0..40 Y -20..20 Z 0..20 mm");
        assert_eq!(a.smooth, 2);
    }

    #[test]
    fn four_quarter_turns_put_every_triangle_back() {
        let s = slab();
        let mut t = Transform {
            origin: [3 * MM, -7 * MM, 11 * MM],
            ..Transform::IDENTITY
        };
        let start = place(&[(t, &s)]);
        for axis in Axis::ALL {
            for _ in 0..4 {
                t = t.quarter_turned(axis, 1);
            }
            let again = place(&[(t, &s)]);
            for (a, b) in start.tris.iter().zip(&again.tris) {
                assert_eq!((a.p, a.n), (b.p, b.n));
            }
        }
    }

    #[test]
    fn lengths_are_written_without_trailing_zeros() {
        assert_eq!(mm(20.0), "20");
        assert_eq!(mm(1.635), "1.635");
        assert_eq!(mm(-0.0351), "-0.035");
        assert_eq!(mm(-0.0001), "0");
        assert_eq!(mm(100.5), "100.5");
    }

    #[test]
    fn a_click_takes_the_board_nearest_to_the_viewer() {
        let s = slab();
        let mut ids = tr_model::our_id::SeededIds::new(7);
        let mut id = || tr_model::our_id::mint(tr_model::our_id::IdKind::Board, &mut ids);
        let (lo, hi) = (id(), id());
        let above = Transform {
            origin: [10 * MM, 0, 20 * MM],
            ..Transform::IDENTITY
        };
        let boxes = [
            BoardBox {
                id: lo,
                transform: Transform::IDENTITY,
                min: s.min,
                max: s.max,
            },
            BoardBox {
                id: hi,
                transform: above,
                min: s.min,
                max: s.max,
            },
        ];
        let scene = place(&[(Transform::IDENTITY, &s), (above, &s)]);
        let r = rect();
        // from the top: where both are, the upper one; left of it the lower one; outside nothing
        let cam = Camera::fit(&scene, r);
        let at = |p: [f32; 3]| cam.project(p, r).0;
        assert_eq!(pick(&boxes, &cam, r, at([30.0, 10.0, 0.0]), 0.0), Some(hi));
        assert_eq!(pick(&boxes, &cam, r, at([5.0, 10.0, 0.0]), 0.0), Some(lo));
        assert_eq!(pick(&boxes, &cam, r, at([45.0, 10.0, 0.0]), 0.0), Some(hi));
        assert_eq!(pick(&boxes, &cam, r, at([-5.0, 10.0, 0.0]), 0.0), None);
        // from below the lower board is the nearer one
        let mut below = cam;
        below.pitch = std::f32::consts::PI;
        let at = |p: [f32; 3]| below.project(p, r).0;
        assert_eq!(
            pick(&boxes, &below, r, at([30.0, 10.0, 0.0]), 0.0),
            Some(lo)
        );
        // turned view: a point of the upper board's top side is that board
        let turned = fit_oriented(&scene, r, FIRST_YAW, FIRST_PITCH);
        let at = |p: [f32; 3]| turned.project(p, r).0;
        assert_eq!(
            pick(&boxes, &turned, r, at([48.0, 18.0, 22.0]), 0.0),
            Some(hi)
        );
    }

    /// A cable along Y at `x`, level at `z`.
    fn level_cable(x: f64, z: f64) -> Tube {
        let mut ids = tr_model::our_id::SeededIds::new(9);
        let mut id = |k| tr_model::our_id::mint(k, &mut ids);
        Tube {
            id: tr_model::assembly_tubes::RunId {
                harness: id(IdKind::HarnessUse),
                connectors: [id(IdKind::HarnessConnector), id(IdKind::HarnessConnector)],
            },
            name: "W1".into(),
            ends: [id(IdKind::Connector), id(IdKind::Connector)],
            points: vec![[x, -30.0, z], [x, 50.0, z]],
            radius: 1.0,
            via: Vec::new(),
            free: true,
        }
    }

    /// The top and bottom of a box from `min` to `max`, two triangles each.
    fn lids(min: [f32; 3], max: [f32; 3]) -> Vec<Tri> {
        let face = |z: f32| {
            let [a, b] = [[min[0], min[1], z], [max[0], min[1], z]];
            let [c, d] = [[max[0], max[1], z], [min[0], max[1], z]];
            [[a, b, c], [a, c, d]].map(|p| Tri {
                p,
                color: [0.5; 3],
                group: view3d::BOARD,
                n: FLAT,
            })
        };
        [face(min[2]), face(max[2])].concat()
    }

    /// Drawn boards that lie where their scenes have them.
    fn drawn(boards: &[(OurId, Vec<Tri>)]) -> Placed {
        let scenes = boards.iter().map(|(id, tris)| {
            let mut s = Scene3d {
                tris: tris.clone(),
                ..Scene3d::default()
            };
            s.finish();
            (*id, s)
        });
        let scenes: Vec<(OurId, Scene3d)> = scenes.collect();
        let at = Transform::IDENTITY;
        let parts: Vec<(Transform, &Scene3d)> = scenes.iter().map(|(_, s)| (at, s)).collect();
        Placed {
            key: scenes.iter().map(|(i, _)| (*i, at, 1, None, 255)).collect(),
            scene: Arc::new(place(&parts)),
            boxes: scenes
                .iter()
                .map(|(id, s)| BoardBox {
                    id: *id,
                    transform: at,
                    min: s.min,
                    max: s.max,
                })
                .collect(),
        }
    }

    /// Whether a click from above at `at` takes `cable`, with `placed` drawn.
    fn takes(placed: &Placed, cable: &Tube, at: [f32; 2]) -> bool {
        let r = rect();
        let cam = Camera::fit(&placed.scene, r);
        let z = cable.points[0][2] as f32;
        let (pos, depth) = cam.project([at[0], at[1], z], r);
        in_front(Some((depth, cable)), placed.front_depth(&cam, r, pos)).is_some()
    }

    /// Q-530 (7): a click on a board selects the board, not a cable hidden behind it; a cable in front is taken.
    #[test]
    fn a_cable_behind_a_board_is_not_picked_through_it() {
        let mut ids = tr_model::our_id::SeededIds::new(3);
        let board = tr_model::our_id::mint(IdKind::Board, &mut ids);
        let placed = drawn(&[(board, lids([0.0; 3], [40.0, 20.0, 2.0]))]);
        let r = rect();
        let cam = Camera::fit(&placed.scene, r);
        let on_board = cam.project([20.0, 10.0, 0.0], r).0;
        assert_eq!(placed.pick(&cam, r, on_board), Some(board));
        assert!(!takes(&placed, &level_cable(20.0, -5.0), [20.0, 10.0]));
        assert!(takes(&placed, &level_cable(20.0, 5.0), [20.0, 10.0]));
        // lying on the board, the cable is in front of it
        assert!(takes(&placed, &level_cable(20.0, 3.0), [20.0, 10.0]));
        // beside the board nothing hides it
        assert!(takes(&placed, &level_cable(20.0, -5.0), [20.0, 30.0]));
        assert_eq!(in_front(None, Some(0.0)), None);
    }

    /// Q-530 (7): the tallest component of a board hides a cable only where it is, not over the whole board.
    #[test]
    fn a_cable_lower_than_the_tallest_component_is_picked_beside_it() {
        let mut ids = tr_model::our_id::SeededIds::new(3);
        let mut board = || tr_model::our_id::mint(IdKind::Board, &mut ids);
        let (tall, low) = (board(), board());
        let mut tris = lids([0.0; 3], [40.0, 20.0, 2.0]);
        tris.extend(lids([30.0, 5.0, 2.0], [38.0, 15.0, 15.0]));
        let one = drawn(&[(tall, tris)]);
        // beside the component
        assert!(takes(&one, &level_cable(20.0, 5.0), [20.0, 10.0]));
        assert!(!takes(&one, &level_cable(20.0, -5.0), [20.0, 10.0]));
        // under its top and over it
        assert!(!takes(&one, &level_cable(34.0, 5.0), [34.0, 10.0]));
        assert!(takes(&one, &level_cable(34.0, 17.0), [34.0, 10.0]));
        // along the same cable, before and behind the component
        assert!(takes(&one, &level_cable(34.0, 5.0), [34.0, 2.0]));
        assert!(takes(&one, &level_cable(34.0, 5.0), [34.0, 18.0]));

        // the box of the first board is nearer beside its edge, but the other board is what hides the cable there
        let mut open = lids([0.0; 3], [10.0, 20.0, 2.0]);
        open.extend(lids([30.0, 5.0, 2.0], [38.0, 15.0, 15.0]));
        let two = drawn(&[
            (tall, open),
            (low, lids([15.0, 0.0, 6.0], [25.0, 20.0, 8.0])),
        ]);
        assert!(!takes(&two, &level_cable(20.0, 4.0), [20.0, 10.0]));
        assert!(takes(&two, &level_cable(20.0, 10.0), [20.0, 10.0]));
        // through an opening of the board the cable behind it is seen
        assert!(takes(&two, &level_cable(12.0, -5.0), [12.0, 10.0]));
    }

    /// Q-530 (8): with one board the line under the view says that the search of the cable ways failed.
    #[test]
    fn a_failed_cable_search_is_told_with_one_board() {
        assert!(collision_line_shown(true, 1, false, true));
        assert!(collision_line_shown(true, 0, false, true));
        assert!(!collision_line_shown(true, 1, false, false));
        assert!(collision_line_shown(true, 2, false, false));
        assert!(collision_line_shown(true, 1, true, false));
        assert!(!collision_line_shown(false, 2, true, true));
    }

    #[test]
    fn the_fitted_view_holds_every_corner_of_the_scene() {
        let s = slab();
        let up = Transform {
            origin: [0, 0, 60 * MM],
            ..Transform::IDENTITY
        };
        let scene = place(&[(Transform::IDENTITY, &s), (up, &s)]);
        let r = rect();
        for (yaw, pitch) in [
            (FIRST_YAW, FIRST_PITCH),
            (0.0, 0.0),
            (1.2, -2.0),
            (3.0, 1.57),
        ] {
            let cam = fit_oriented(&scene, r, yaw, pitch);
            for t in &scene.tris {
                for p in t.p {
                    assert!(r.contains(cam.project(p, r).0), "{yaw} {pitch} {p:?}");
                }
            }
        }
    }
}
