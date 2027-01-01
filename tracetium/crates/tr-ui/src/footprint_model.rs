//! PCB Library › 3D Model…: the STEP model of a library footprint. The window reads a STEP file (or shows the model the
//! footprint has), draws it over the pads from above and from the front, and writes it into the library at once, as
//! Add and Delete of the same panel do.
//!
//! OUR choices, not compared with the reference tool: one model per footprint – an attached one takes the place of
//! every 3D body the footprint had –, turns about X, then Y, then Z, and the limits below.
use std::path::Path;
use std::sync::{mpsc, Arc};

use tr_3d::geom::{v3, Transform};
use tr_3d::mesh::Mesh;
use tr_io_refeda::pcblib::{footprint_model_raw, LibFootprint};
pub use tr_io_refeda::pcblib_model::ModelPlace;
use tr_io_refeda::pcblib_model::{write_footprint_model, StepModel, MAX_REACH_MM, MAX_STEP_BYTES};
use tr_model::units::{mm, to_mm, Coord, UNITS_PER_MM};
use tr_model::BodyModel;

use crate::project::OpenProject;
use crate::TracetiumApp;

/// Title of the window and of the system dialog.
pub const NAME: &str = "3D Model of a Footprint";
/// Label of the button in the PCB Library panel.
pub const BUTTON: &str = "3D Model…";
/// The file kinds the system dialog offers (description, extensions).
pub const FILTERS: [(&str, &[&str]); 2] = [
    ("STEP models (*.step;*.stp)", &["step", "stp"]),
    ("All files (*.*)", &["*"]),
];
/// Longest time for the mesh of the model.
const MESH_TIME: std::time::Duration = std::time::Duration::from_secs(10);
/// Farthest place of the model from the origin of the footprint, per axis.
const FAR_MM: f64 = 500.0;
/// Narrowest outline written for a model that is flat seen from above.
const THIN: Coord = UNITS_PER_MM / 100;
/// A model with more triangles is drawn as its box.
const MAX_TRIANGLES: usize = 60_000;
/// Height of each of the two drawings.
const DRAWING: f32 = 190.0;

/// A STEP model read and meshed.
pub struct Model {
    step: Vec<u8>,
    file_name: String,
    mesh: Mesh,
}

impl Model {
    /// Reads `path`; the error is a line for the user.
    pub fn open(path: &Path) -> Result<Model, String> {
        use std::io::Read;
        let at = |e: String| format!("{}: {e}", path.display());
        let file = std::fs::File::open(path)
            .map_err(|e| crate::open_input::readable_io_error(&e, path))?;
        let mut step = Vec::new();
        file.take(MAX_STEP_BYTES as u64 + 1)
            .read_to_end(&mut step)
            .map_err(|e| at(e.to_string()))?;
        if step.len() > MAX_STEP_BYTES {
            let mb = MAX_STEP_BYTES / (1024 * 1024);
            return Err(at(format!("larger than {mb} MB")));
        }
        let name = path.file_name().unwrap_or(path.as_os_str());
        Model::of(step, name.to_string_lossy().into_owned()).map_err(at)
    }

    fn of(step: Vec<u8>, file_name: String) -> Result<Model, String> {
        let text = tr_3d::from_model::embedded_step(&step).map_err(|e| e.to_string())?;
        let opts = tr_3d::mesh::MeshOptions {
            deadline: Some(MESH_TIME),
            ..Default::default()
        };
        let (mut mesh, _) =
            tr_3d::mesh::tessellate(&text, &opts).map_err(|e| format!("not a STEP model: {e}"))?;
        mesh.drop_non_finite();
        if mesh.triangles() == 0 {
            return Err("the STEP file holds no solid that can be drawn".into());
        }
        if mesh.colors.len() != mesh.positions.len() {
            mesh.paint([0.7, 0.7, 0.73]);
        }
        Ok(Model {
            step,
            file_name,
            mesh,
        })
    }

    /// The STEP model `fp` has, with its place. `Ok(None)`: it has none.
    fn held(fp: &LibFootprint) -> Result<Option<(Model, ModelPlace)>, String> {
        let Some((body, id)) = fp.board.bodies().iter().find_map(|b| match &b.model {
            BodyModel::Step { model_id } => Some((b, model_id)),
            _ => None,
        }) else {
            return Ok(None);
        };
        let raw = footprint_model_raw(&fp.placed("").records, id)
            .ok_or("the library does not hold the model of this footprint")?;
        let step = tr_3d::from_model::embedded_step(&raw).map_err(|e| e.to_string())?;
        let name = fp
            .board
            .embedded_models()
            .iter()
            .find(|m| m.id == *id)
            .map(|m| m.name.clone())
            .unwrap_or_default();
        let place = ModelPlace {
            offset: [body.position.x, body.position.y, body.dz],
            rotation: body.rotation,
        };
        Ok(Some((Model::of(step.into_bytes(), name)?, place)))
    }

    /// Lowest and highest corner of the model at `place`, in mm.
    pub fn bounds(&self, place: &ModelPlace) -> ([f32; 3], [f32; 3]) {
        let t = transform(place);
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        for p in &self.mesh.positions {
            let q = moved(&t, *p);
            for k in 0..3 {
                lo[k] = lo[k].min(q[k]);
                hi[k] = hi[k].max(q[k]);
            }
        }
        (lo, hi)
    }

    /// `4.30 × 2.80 × 1.90 mm`, as the model stands at `place`.
    pub fn size_text(&self, place: &ModelPlace) -> String {
        let (lo, hi) = self.bounds(place);
        let [x, y, z] = [0, 1, 2].map(|k| hi[k] - lo[k]);
        format!("{x:.2} × {y:.2} × {z:.2} mm")
    }
}

fn transform(place: &ModelPlace) -> Transform {
    let [x, y, z] = place.offset.map(to_mm);
    Transform::translation(v3(x, y, z))
        .then_after(&Transform::rot_z(place.rotation[2]))
        .then_after(&Transform::rot_y(place.rotation[1]))
        .then_after(&Transform::rot_x(place.rotation[0]))
}

fn moved(t: &Transform, p: [f32; 3]) -> [f32; 3] {
    let q = t.apply(v3(p[0] as f64, p[1] as f64, p[2] as f64)).arr();
    q.map(|v| v as f32)
}

/// Why a place is not taken (`None`: it is).
fn bad_place(place: &ModelPlace) -> Option<String> {
    if place.offset.iter().any(|v| to_mm(*v).abs() > FAR_MM) {
        return Some(format!(
            "The model stands at most {FAR_MM} mm from the origin"
        ));
    }
    let turned = |r: &f64| r.is_finite() && r.abs() <= 360.0;
    (!place.rotation.iter().all(turned)).then(|| "A turn is at most 360°".into())
}

fn bodies_text(n: usize) -> String {
    match n {
        1 => "1 3D body".into(),
        n => format!("{n} 3D bodies"),
    }
}

impl OpenProject {
    /// Writes `model` into the footprint `name` of the library `doc` (`None`: takes the 3D bodies of the footprint
    /// away). Saved at once, no undo step. `Ok` = the line for Messages.
    pub fn set_footprint_model(
        &mut self,
        doc: &str,
        name: &str,
        model: Option<(&Model, ModelPlace)>,
    ) -> Result<String, String> {
        if !doc.to_ascii_lowercase().ends_with(".pcblib") {
            return Err(format!("{doc} is not a footprint library (.PcbLib)"));
        }
        if self.is_dirty(doc) {
            return Err(format!("{doc} is not saved yet – save it first"));
        }
        let key = format!("{doc}|{name}");
        if self.is_dirty(&key) {
            return Err(format!(
                "{name} is modified in the window – save or close it first"
            ));
        }
        let (had, height) = match self.load_fplib(doc) {
            Ok(l) => l
                .iter()
                .find(|f| f.name == name)
                .map(|f| (f.board.bodies().len(), f.height))
                .ok_or_else(|| format!("{doc} has no footprint {name}"))?,
            Err(e) => return Err(e.clone()),
        };
        let path = self.resolve(doc);
        let step = match &model {
            Some((m, place)) => {
                if let Some(why) = bad_place(place) {
                    return Err(why);
                }
                let (lo, hi) = m.bounds(place);
                // before the conversion: a damaged file may hold any number
                let near = |v: &f32| v.is_finite() && v.abs() <= MAX_REACH_MM as f32;
                if !lo.iter().chain(&hi).all(near) {
                    return Err(format!(
                        "Not changed – {}: the model reaches more than {MAX_REACH_MM} mm from the origin of the \
                         footprint, the file may be damaged",
                        m.file_name
                    ));
                }
                let side = |k: usize| {
                    let (a, b) = (mm(lo[k] as f64), mm(hi[k] as f64));
                    (a, b.max(a + THIN))
                };
                let ((x0, x1), (y0, y1)) = (side(0), side(1));
                Some(StepModel {
                    step: &m.step,
                    file_name: &m.file_name,
                    place: *place,
                    outline: (x0, y0, x1, y1),
                    height: mm(hi[2] as f64).max(0),
                })
            }
            None if had == 0 => return Err(format!("{name} has no 3D model")),
            None => None,
        };
        write_footprint_model(&path, name, step.as_ref())
            .map_err(|e| format!("Not changed – {}: {e}", path.display()))?;
        self.fplibs.remove(doc);
        self.boards.remove(&key);
        let now = self.load_fplib(doc).as_ref().ok();
        let now = now.and_then(|l| l.iter().find(|f| f.name == name));
        let taller = match now {
            Some(f) if f.height != height => {
                format!(", height of the footprint {:.3} mm", to_mm(f.height))
            }
            _ => String::new(),
        };
        // the model may be larger than what the preview was fitted to
        self.views.remove(&format!("{doc}#{name}"));
        Ok(match model {
            Some((m, place)) => format!(
                "{name} in {}: 3D model {} ({}) attached{}{taller} (saved)",
                path.display(),
                m.file_name,
                m.size_text(&place),
                match had {
                    0 => String::new(),
                    n => format!(", {} replaced", bodies_text(n)),
                }
            ),
            None => format!(
                "{name} in {}: {} removed (saved)",
                path.display(),
                bodies_text(had)
            ),
        })
    }
}

type Reading = mpsc::Receiver<Result<Model, String>>;

/// The open window.
pub struct FootprintModelWindow {
    /// The library it was opened for.
    pub doc: String,
    /// The name of the footprint in `doc`.
    pub footprint: String,
    /// The path field.
    path: String,
    error: Option<String>,
    model: Option<Arc<Model>>,
    /// The model is the one the footprint has.
    held: bool,
    reading: Option<Reading>,
    /// 3D bodies of the footprint before.
    bodies: usize,
    /// The pads seen from above, in mm.
    pads: Vec<(egui::Rect, bool)>,
    /// The text fields: X, Y, Z, then the turns about X, Y and Z.
    texts: [String; 6],
    /// The drawings for a place and a size of the window.
    drawn: Option<(ModelPlace, egui::Rect, Vec<egui::Shape>)>,
}

impl FootprintModelWindow {
    fn new(doc: &str, fp: &LibFootprint) -> FootprintModelWindow {
        let mut w = FootprintModelWindow {
            doc: doc.to_string(),
            footprint: fp.name.clone(),
            path: String::new(),
            error: None,
            model: None,
            held: false,
            reading: None,
            bodies: fp.board.bodies().len(),
            pads: fp
                .board
                .pads()
                .iter()
                .map(|p| {
                    let b = p.bbox();
                    let at = |x: Coord, y: Coord| egui::pos2(to_mm(x) as f32, to_mm(y) as f32);
                    let rect = egui::Rect::from_min_max(at(b.min.x, b.min.y), at(b.max.x, b.max.y));
                    (rect, p.name == "1")
                })
                .collect(),
            texts: ["0mm", "0mm", "0mm", "0", "0", "0"].map(String::from),
            drawn: None,
        };
        match Model::held(fp) {
            Ok(Some((m, place))) => {
                let [x, y, z] = place.offset.map(|v| format!("{}mm", round(to_mm(v))));
                let [rx, ry, rz] = place.rotation.map(|v| round(v).to_string());
                w.texts = [x, y, z, rx, ry, rz];
                w.model = Some(Arc::new(m));
                w.held = true;
            }
            Ok(None) => {}
            Err(e) => w.error = Some(format!("The model of the footprint: {e}")),
        }
        w
    }

    /// The place in the text fields, or what is wrong with it.
    fn place(&self) -> Result<ModelPlace, String> {
        let mut place = ModelPlace::default();
        for k in 0..3 {
            place.offset[k] = crate::parse_length(&self.texts[k], UNITS_PER_MM)
                .ok_or("Type a length, for example 0.5mm or 20mil")?;
            let turn = self.texts[k + 3].trim().trim_end_matches('°');
            place.rotation[k] = turn
                .replace(',', ".")
                .parse()
                .map_err(|_| "Type a turn in degrees, for example 90")?;
        }
        match bad_place(&place) {
            Some(why) => Err(why),
            None => Ok(place),
        }
    }

    fn read(&mut self) {
        let path = std::path::PathBuf::from(self.path.trim().trim_matches('"'));
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(Model::open(&path));
        });
        self.reading = Some(rx);
        self.error = None;
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.reading else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(m)) => {
                self.model = Some(Arc::new(m));
                self.held = false;
                self.drawn = None;
            }
            Ok(Err(e)) => self.error = Some(e),
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.error = Some("The file could not be read".into());
            }
        }
        self.reading = None;
    }

    fn fields_ui(&mut self, ui: &mut egui::Ui) {
        egui::Grid::new("footprint_model_place")
            .num_columns(6)
            .show(ui, |ui| {
                for (row, name) in ["Offset", "Turn"].into_iter().enumerate() {
                    for (k, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
                        let label = ui.label(format!("{name} {axis}"));
                        let text = &mut self.texts[row * 3 + k];
                        ui.add(egui::TextEdit::singleline(text).desired_width(75.0))
                            .labelled_by(label.id);
                    }
                    ui.end_row();
                }
            });
    }

    fn drawings_ui(&mut self, ui: &mut egui::Ui, place: &ModelPlace) {
        let Some(model) = self.model.clone() else {
            return;
        };
        let size = egui::vec2(ui.available_width(), DRAWING);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let fresh = self
            .drawn
            .as_ref()
            .is_some_and(|(p, r, _)| p == place && *r == rect);
        if !fresh {
            let shapes = drawings(&model, place, &self.pads, rect);
            self.drawn = Some((*place, rect, shapes));
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, tr_render::palette::VIEW3D_BG);
        if let Some((_, _, shapes)) = &self.drawn {
            painter.extend(shapes.iter().cloned());
        }
        let half = rect.width() / 2.0;
        let colour = tr_render::palette::PCB_TOP_OVERLAY;
        for (k, name) in ["From above", "From the front"].into_iter().enumerate() {
            let at = rect.min + egui::vec2(half * k as f32 + 6.0, 4.0);
            let font = egui::TextStyle::Small.resolve(ui.style());
            painter.text(at, egui::Align2::LEFT_TOP, name, font, colour);
        }
    }
}

fn round(v: f64) -> f64 {
    (v * 1e4).round() / 1e4
}

/// The pads and the model from above (left half of `rect`) and from the front, with the board surface (right half).
fn drawings(
    model: &Model,
    place: &ModelPlace,
    pads: &[(egui::Rect, bool)],
    rect: egui::Rect,
) -> Vec<egui::Shape> {
    let (lo, hi) = model.bounds(place);
    let half = egui::vec2(rect.width() / 2.0, rect.height());
    let mut world = egui::Rect::from_min_max(egui::pos2(lo[0], lo[1]), egui::pos2(hi[0], hi[1]));
    for (p, _) in pads {
        world = world.union(*p);
    }
    let tall = hi[2].max(0.0) - lo[2].min(0.0);
    let room = egui::vec2(world.width(), world.height().max(tall)).max(egui::Vec2::splat(0.1));
    let scale = ((half.x - 24.0) / room.x).min((half.y - 40.0) / room.y);
    let above = rect.min + half * egui::vec2(0.5, 0.5);
    let mid = world.center();
    let top = |x: f32, y: f32| above + egui::vec2((x - mid.x) * scale, (mid.y - y) * scale);
    let level = (hi[2].max(0.0) + lo[2].min(0.0)) / 2.0;
    let front =
        |x: f32, z: f32| above + egui::vec2(half.x + (x - mid.x) * scale, (level - z) * scale);
    let mut out = Vec::new();
    for (p, first) in pads {
        let r = egui::Rect::from_two_pos(top(p.min.x, p.min.y), top(p.max.x, p.max.y));
        let copper = tr_render::palette::PCB_TOP;
        out.push(egui::Shape::rect_filled(r, 0.0, copper));
        if *first {
            let ring = egui::Stroke::new(1.5, tr_render::palette::PCB_TOP_OVERLAY);
            let r = r.expand(1.5);
            out.push(egui::Shape::rect_stroke(
                r,
                0.0,
                ring,
                egui::StrokeKind::Outside,
            ));
        }
    }
    let t = transform(place);
    let points: Vec<[f32; 3]> = model.mesh.positions.iter().map(|p| moved(&t, *p)).collect();
    // (axis towards the viewer with its sign, the place on the screen)
    out.push(faces(model, &points, |p| p[2], &|p| top(p[0], p[1])));
    out.push(faces(model, &points, |p| -p[1], &|p| front(p[0], p[2])));
    let left = front(world.min.x, 0.0);
    let right = front(world.max.x, 0.0);
    let line = egui::Stroke::new(1.0, tr_render::palette::PCB_TOP_OVERLAY);
    let over = egui::vec2(8.0, 0.0);
    out.push(egui::Shape::line_segment([left - over, right + over], line));
    out
}

/// The faces of the model towards the viewer, the farthest first.
fn faces(
    model: &Model,
    points: &[[f32; 3]],
    near: impl Fn([f32; 3]) -> f32,
    at: &dyn Fn([f32; 3]) -> egui::Pos2,
) -> egui::Shape {
    let mut mesh = egui::Mesh::default();
    if model.mesh.triangles() > MAX_TRIANGLES {
        let mut r = egui::Rect::NOTHING;
        for p in points {
            r.extend_with(at(*p));
        }
        mesh.add_colored_rect(r, tr_render::palette::SCH_PIN);
        return egui::Shape::mesh(mesh);
    }
    let mut order: Vec<(f32, [usize; 3], f32)> = Vec::new();
    for t in model.mesh.indices.chunks_exact(3) {
        let i = [t[0], t[1], t[2]].map(|k| k as usize);
        let [a, b, c] = i.map(|k| points[k]);
        let (u, v) = (
            [0, 1, 2].map(|k| b[k] - a[k]),
            [0, 1, 2].map(|k| c[k] - a[k]),
        );
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len <= 0.0 {
            continue;
        }
        let light = (near(n) / len).abs();
        order.push(((near(a) + near(b) + near(c)) / 3.0, i, 0.45 + 0.55 * light));
    }
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, i, light) in order {
        let base = mesh.vertices.len() as u32;
        for k in i {
            let c = model.mesh.colors[k].map(|v| (v * light * 255.0).round() as u8);
            mesh.colored_vertex(at(points[k]), egui::Color32::from_rgb(c[0], c[1], c[2]));
        }
        mesh.add_triangle(base, base + 1, base + 2);
    }
    egui::Shape::mesh(mesh)
}

impl TracetiumApp {
    /// PCB Library › 3D Model…: opens the window for a footprint of the library `doc`.
    pub(crate) fn open_footprint_model(&mut self, doc: &str, footprint: &str) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let found = match p.load_fplib(doc) {
            Ok(l) => l.iter().find(|f| f.name == footprint),
            Err(_) => None,
        };
        self.footprint_model = found.map(|f| FootprintModelWindow::new(doc, f));
    }

    /// The window of PCB Library › 3D Model….
    pub(crate) fn footprint_model_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.footprint_model.take() else {
            return;
        };
        w.poll(ui.ctx());
        let (mut open, mut read, mut browse) = (true, false, false);
        let (mut attach, mut remove, mut cancel) = (false, false, false);
        let place = w.place();
        let off = self.step_picker_unavailable.clone();
        let can_browse = self.step_picker.is_some() && off.is_none();
        let dlg = crate::dialog_window(ui.ctx(), format!("3D Model of {}", w.footprint))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(520.0)
            .default_pos(egui::pos2(300.0, 110.0))
            .show(ui.ctx(), |ui| {
                ui.horizontal(|ui| {
                    ui.label("STEP file:");
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut w.path)
                            .desired_width(300.0)
                            .hint_text("path of a .step or .stp file"),
                    );
                    read |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let ready = !w.path.trim().is_empty() && w.reading.is_none();
                    read |= ui
                        .add_enabled(ready, egui::Button::new("Open"))
                        .on_disabled_hover_text("Type a path first")
                        .clicked();
                    let why = match &off {
                        Some(why) => format!("Browse… is off: {why}"),
                        None => "No system file dialog here – type the path".into(),
                    };
                    browse = ui
                        .add_enabled(can_browse, egui::Button::new("Browse…"))
                        .on_disabled_hover_text(why)
                        .clicked();
                });
                if let Some(e) = &w.error {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                match (&w.reading, &w.model) {
                    (Some(_), _) => {
                        ui.label("Reading the model…");
                    }
                    (None, Some(m)) => {
                        let size = m.size_text(place.as_ref().unwrap_or(&ModelPlace::default()));
                        let what = if w.held { "Has now" } else { "New model" };
                        ui.label(format!("{what}: {} · {size}", m.file_name));
                    }
                    (None, None) => {
                        ui.label(match w.bodies {
                            0 => "The footprint has no 3D model yet.".to_string(),
                            n => format!("The footprint has {} and no STEP model.", bodies_text(n)),
                        });
                    }
                }
                ui.add_space(4.0);
                w.fields_ui(ui);
                ui.weak(
                    "Turned about X, Y and Z in this order (degrees), then moved. Z 0 is the top of the board.",
                );
                match &place {
                    Ok(place) => w.drawings_ui(ui, place),
                    Err(e) => {
                        ui.colored_label(ui.visuals().error_fg_color, e);
                    }
                }
                ui.add_space(4.0);
                let why = if w.reading.is_some() {
                    Some("The model is being read")
                } else if w.model.is_none() {
                    Some("Open a STEP file first")
                } else {
                    place.is_err().then_some("Correct the place first")
                };
                ui.horizontal(|ui| {
                    let hint = match (w.bodies, w.held) {
                        (0, _) => "Writes the model into the library at once".to_string(),
                        (_, true) => "Writes the new place into the library at once".into(),
                        (n, _) => format!(
                            "Writes the model into the library at once; it replaces {}",
                            bodies_text(n)
                        ),
                    };
                    attach = ui
                        .add_enabled(why.is_none(), egui::Button::new("Save to Library"))
                        .on_hover_text(hint)
                        .on_disabled_hover_text(why.unwrap_or_default())
                        .clicked();
                    remove = ui
                        .add_enabled(w.bodies > 0, egui::Button::new("Remove 3D Model"))
                        .on_hover_text("Takes the 3D bodies of the footprint out of the library")
                        .on_disabled_hover_text("The footprint has no 3D model")
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if !open || cancel {
            return;
        }
        if browse {
            let start = self
                .project
                .as_ref()
                .and_then(|p| p.file.parent().map(Path::to_path_buf));
            match self.step_picker.map(|pick| pick(start.as_deref())) {
                Some(Ok(Some(p))) => {
                    w.path = p.to_string_lossy().into_owned();
                    read = true;
                }
                Some(Err(why)) => self.step_picker_unavailable = Some(why),
                Some(Ok(None)) | None => {}
            }
        }
        if read && w.reading.is_none() && !w.path.trim().is_empty() {
            w.read();
        }
        let model = match (attach, remove, &place, &w.model) {
            (true, _, Ok(place), Some(m)) => Some(Some((m.as_ref(), *place))),
            (_, true, ..) => Some(None),
            _ => None,
        };
        if let (Some(model), Some(p)) = (model, self.project.as_mut()) {
            match p.set_footprint_model(&w.doc, &w.footprint, model) {
                Ok(m) => {
                    self.messages.push(m);
                    return;
                }
                Err(e) => w.error = Some(e),
            }
        }
        self.footprint_model = Some(w);
    }
}
