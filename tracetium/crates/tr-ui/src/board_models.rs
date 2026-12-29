//! The 3D models of a board, from wherever its file keeps them: streams inside a `.PcbDoc`, the library records of a
//! part that is placed and not saved yet, and the STEP files a `.kicad_pcb` names. The 3D view, the assembly view and
//! the STEP export take them from here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use tr_3d::mesh::Mesh;
use tr_3d::p21::StepFile;
use tr_mcad::kicad_models::{self, FootprintModel, KicadFolders};
use tr_model::{Board, BodyModel, ComponentBody, ComponentId, FootprintRecords};
use tr_out::assembly::natural_cmp;

/// Most meshed model files kept in memory; past it the store starts again.
const MAX_KEPT_MESHES: usize = 1000;

/// Longest time for the mesh of one model, as before for the models inside a board file.
const MESH_TIME: std::time::Duration = std::time::Duration::from_secs(10);

/// Where the STEP data of one model is.
#[derive(Clone, Debug)]
enum Source {
    /// Stream of a `.PcbDoc`.
    Stream(PathBuf, u32),
    /// Library records kept with a part that is not saved yet.
    Records(Arc<FootprintRecords>, String),
    File(kicad_models::ModelFile),
}

impl Source {
    /// The text of the STEP file, or why it cannot be read.
    fn text(&self) -> Result<String, String> {
        let raw = match self {
            Source::Stream(path, stream) => {
                tr_io_refeda::pcbdoc::read_embedded_model_raw(path, *stream)
                    .map_err(|e| format!("{}: {e}", path.display()))?
            }
            Source::Records(rec, id) => tr_io_refeda::pcblib::footprint_model_raw(rec, id)
                .ok_or_else(|| "not in the library records of the part".to_string())?,
            Source::File(f) => {
                std::fs::read(&f.path).map_err(|e| format!("{}: {e}", f.path.display()))?
            }
        };
        tr_3d::from_model::embedded_step(&raw).map_err(|e| match self {
            Source::File(f) => format!("{}: not a STEP file", f.path.display()),
            _ => e.to_string(),
        })
    }

    fn mesh(&self) -> Result<Mesh, String> {
        let opts = tr_3d::mesh::MeshOptions {
            deadline: Some(MESH_TIME),
            ..Default::default()
        };
        let (mut mesh, _) =
            tr_3d::mesh::tessellate(&self.text()?, &opts).map_err(|e| match self {
                Source::File(f) => format!("{}: {e}", f.path.display()),
                _ => e.to_string(),
            })?;
        crate::view3d::linear_colours(&mut mesh);
        if mesh.colors.len() != mesh.positions.len() {
            mesh.paint([0.45, 0.45, 0.48]);
        }
        Ok(mesh)
    }
}

/// The component models a KiCad board file names, taken when the board is shown or exported.
pub struct KicadModels {
    models: BTreeMap<ComponentId, Vec<FootprintModel>>,
    project_dir: PathBuf,
}

impl KicadModels {
    /// The models of `file`, which belongs to the project in `project_dir`.
    pub fn of(file: &tr_io_kicad::pcb_read::BoardFile, project_dir: &Path) -> KicadModels {
        KicadModels {
            models: kicad_models::footprint_models(file),
            project_dir: std::path::absolute(project_dir)
                .unwrap_or_else(|_| project_dir.to_path_buf()),
        }
    }
}

/// Models that are not there or cannot be read, for one reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing {
    pub designators: Vec<String>,
    pub why: String,
    /// The board file only names the model; its file belongs on this computer.
    pub own_file: bool,
    /// No file is at the place the board file names (the others are there and cannot be used).
    pub not_found: bool,
}

/// A board with all its 3D bodies and where their models are.
pub struct BoardModels {
    /// For showing and exporting only: a KiCad board has bodies here that its file and the editor do not have.
    pub board: Board,
    sources: BTreeMap<String, Source>,
    pub missing: Vec<Missing>,
    /// The parts taken out by [`BoardModels::without`]: no message says that they have no model.
    left_out: BTreeSet<String>,
    /// How many bodies went with them.
    pub bodies_left_out: usize,
}

impl BoardModels {
    /// The models of `board`; `path` is its `.PcbDoc`, `kicad` what a `.kicad_pcb` names.
    pub fn of(board: &Board, path: Option<&Path>, kicad: Option<&KicadModels>) -> BoardModels {
        let mut sources = BTreeMap::new();
        if let Some(k) = kicad {
            let env = |n: &str| std::env::var(n).ok();
            let folders = KicadFolders::of_this_computer();
            let b =
                kicad_models::board_with_models(board, &k.models, &k.project_dir, &folders, &env);
            sources.extend(b.files.into_iter().map(|(id, f)| (id, Source::File(f))));
            let mut why: BTreeMap<String, (Vec<String>, bool)> = BTreeMap::new();
            for m in b.missing {
                let not_found = matches!(m.why, kicad_models::Unusable::Missing(_));
                let (v, _) = why
                    .entry(format!("{} – {}", m.path, m.why))
                    .or_insert_with(|| (Vec::new(), not_found));
                if !v.contains(&m.designator) {
                    v.push(m.designator);
                }
            }
            let missing = why
                .into_iter()
                .map(|(why, (designators, not_found))| Missing {
                    designators,
                    why,
                    own_file: true,
                    not_found,
                })
                .collect();
            return BoardModels {
                board: b.board,
                sources,
                missing,
                left_out: BTreeSet::new(),
                bodies_left_out: 0,
            };
        }
        if let Some(path) = path {
            for m in board.embedded_models() {
                if let Some(stream) = m.stream {
                    sources.insert(m.id.clone(), Source::Stream(path.to_path_buf(), stream));
                }
            }
        }
        // a part placed from a library and not saved yet: the board file has no stream of its model – the library
        // records kept with the component hold it (QUEUE Q-096 phase 5)
        for body in board.bodies().iter() {
            let BodyModel::Step { model_id } = &body.model else {
                continue;
            };
            if let Some(rec) = body.component.and_then(|c| board.footprint_records(c)) {
                sources
                    .entry(model_id.clone())
                    .or_insert_with(|| Source::Records(rec.clone(), model_id.clone()));
            }
        }
        BoardModels {
            board: board.clone(),
            sources,
            missing: Vec::new(),
            left_out: BTreeSet::new(),
            bodies_left_out: 0,
        }
    }

    /// The same without the parts `left_out` (designators) that a variant does not fit – Q-494.
    pub fn without(mut self, left_out: &BTreeSet<String>) -> BoardModels {
        if let Some(b) = crate::variants::board_without_bodies(&self.board, left_out) {
            let ids = |b: &Board| -> BTreeSet<String> {
                let all = b.bodies().iter();
                all.filter_map(|b| step_model(b).map(String::from))
                    .collect()
            };
            let (before, now) = (ids(&self.board), ids(&b));
            self.sources
                .retain(|id, _| now.contains(id) || !before.contains(id));
            self.bodies_left_out = self.board.bodies().len() - b.bodies().len();
            self.board = b;
        }
        self.left_out = left_out.clone();
        self
    }

    /// Reads the board document `board` of the project `project_file` from the disk.
    pub fn read(project_file: &Path, board: &str) -> Result<BoardModels, String> {
        let path = crate::assembly_doc::board_file(project_file, board);
        if crate::kicad::is_kicad_file(project_file) {
            let f = crate::kicad::read_board(&path, board)?;
            let dir = project_file.parent().unwrap_or(Path::new(""));
            let models = KicadModels::of(&f, dir);
            Ok(BoardModels::of(&f.board, None, Some(&models)))
        } else {
            let (b, _) = tr_io_refeda::pcbdoc::read_pcbdoc(&path)
                .map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(BoardModels::of(&b, Some(&path), None))
        }
    }

    /// The meshes of the models by `model_id`, and the models that could not be read or meshed.
    pub fn meshes(&self) -> (BTreeMap<String, Arc<Mesh>>, Vec<Missing>) {
        let work = Mutex::new(self.sources.iter());
        let done = Mutex::new((BTreeMap::new(), BTreeMap::new()));
        let next = || work.lock().unwrap_or_else(|e| e.into_inner()).next();
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
        std::thread::scope(|s| {
            for _ in 0..threads.min(self.sources.len()) {
                s.spawn(|| {
                    while let Some((id, source)) = next() {
                        let mesh = match source {
                            Source::File(f) => file_mesh(f),
                            _ => source.mesh().map(Arc::new),
                        };
                        let mut done = done.lock().unwrap_or_else(|e| e.into_inner());
                        match mesh {
                            Ok(m) => {
                                done.0.insert(id.clone(), m);
                            }
                            Err(why) => {
                                done.1.insert(id, (why, matches!(source, Source::File(_))));
                            }
                        }
                    }
                });
            }
        });
        let (meshes, failed) = done.into_inner().unwrap_or_else(|e| e.into_inner());
        let failed = failed
            .into_iter()
            .map(|(id, (why, own_file))| Missing {
                designators: self.parts_with(id).into_iter().map(String::from).collect(),
                why: format!("cannot be read – {why}"),
                own_file,
                not_found: false,
            })
            .collect();
        (meshes, failed)
    }

    /// The models as STEP files by `model_id`, for the export, and one line for each that cannot be used as it is.
    pub fn step_files(&self) -> (BTreeMap<String, StepFile>, Vec<String>) {
        let mut files = BTreeMap::new();
        let mut notes = Vec::new();
        // a model that no body uses is not in the export and nothing is said about it
        let used: BTreeSet<&str> = self.board.bodies().iter().filter_map(step_model).collect();
        for id in used {
            let Some(source) = self.sources.get(id) else {
                let name = self.board.embedded_model(id).map_or("", |m| &m.name);
                notes.push(format!(
                    "3D model of {} has no data in the board file: {}",
                    self.owners(id),
                    if name.is_empty() { id } else { name }
                ));
                continue;
            };
            let parsed = source
                .text()
                .and_then(|t| tr_3d::p21::parse(&t).map_err(|e| e.to_string()));
            match parsed {
                Ok(f) => {
                    files.insert(id.to_string(), f);
                    if matches!(source, Source::File(f) if f.scale != [1.0; 3]) {
                        let of = self.owners(id);
                        notes.push(format!(
                            "3D model of {of} is scaled on the board, exported in its own size"
                        ));
                    }
                }
                Err(why) => {
                    let of = self.owners(id);
                    notes.push(format!("3D model of {of} could not be read: {why}"));
                }
            }
        }
        (files, notes)
    }

    /// The board `stem` as the text of a STEP file, and the warnings about what is not in it.
    pub fn export(&self, stem: &str) -> Result<(String, Vec<String>), String> {
        let (step_files, mut said) = self.step_files();
        let (text, rep) = tr_3d::from_model::export_board_step_bodies(
            &self.board,
            &step_files,
            &tr_3d::from_model::ModelExportOptions::default(),
            &format!("{stem}.step"),
            "2026-01-01T00:00:00",
        )
        .map_err(|e| format!("{e:?}"))?;
        // holes left out, damaged models; a model that is not there is named below
        let mut writer: Vec<String> = rep.warnings;
        writer.retain(|w| !w.ends_with("' not provided"));
        let more = writer.len().saturating_sub(20);
        writer.truncate(20);
        said.extend(writer);
        if more > 0 {
            said.push(format!("{more} more about the board and its models"));
        }
        said.extend(self.missing.iter().map(|m| {
            let of = m.designators.join(", ");
            let what = if m.not_found {
                "not found"
            } else {
                "cannot be used"
            };
            format!("3D model of {of} {what}: {}", m.why)
        }));
        said.extend(without_text(&self.parts_without(&step_files)));
        let line = |t: String| format!("[Warning] {stem}: {t}");
        Ok((text, said.into_iter().map(line).collect()))
    }

    /// What the model `id` belongs to, for a message: `U1, U2`, or `the board itself` for a body of no part.
    fn owners(&self, id: &str) -> String {
        let mut v = self.parts_with(id);
        let part = |b: &ComponentBody| b.component.and_then(|c| self.board.component(c));
        let of_board = |b: &ComponentBody| part(b).is_none() && step_model(b) == Some(id);
        if self.board.bodies().iter().any(of_board) {
            v.push("the board itself");
        }
        v.join(", ")
    }

    /// The parts that use the model `id`.
    fn parts_with(&self, id: &str) -> Vec<&str> {
        self.board
            .bodies()
            .iter()
            .filter(|b| step_model(b) == Some(id))
            .filter_map(|b| Some(self.board.component(b.component?)?.designator.as_str()))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    /// The designators of the parts an export with the models `files` shows nothing for, in natural order.
    pub fn parts_without(&self, files: &BTreeMap<String, StepFile>) -> Vec<String> {
        let shown: BTreeSet<ComponentId> = self
            .board
            .bodies()
            .iter()
            .filter(|b| match &b.model {
                BodyModel::Step { model_id } => files.contains_key(model_id),
                BodyModel::Extruded => true,
            })
            .filter_map(|b| b.component)
            .collect();
        let mut v: Vec<String> = self
            .board
            .components()
            .iter()
            .filter(|c| !shown.contains(&c.id) && !self.left_out.contains(&c.designator))
            .map(|c| c.designator.clone())
            .collect();
        v.sort_by(|a, b| natural_cmp(a, b));
        v
    }
}

/// The `model_id` of a body that has a STEP model.
fn step_model(body: &ComponentBody) -> Option<&str> {
    match &body.model {
        BodyModel::Step { model_id } => Some(model_id),
        BodyModel::Extruded => None,
    }
}

/// `3D models not shown for 5 parts: C1, C2, R1 and 2 more`; `None` when none is missing.
pub fn missing_text(missing: &[Missing]) -> Option<String> {
    let parts: BTreeSet<&str> = missing
        .iter()
        .flat_map(|m| m.designators.iter().map(String::as_str))
        .collect();
    let n = parts.len();
    if missing.is_empty() {
        return None;
    }
    if n == 0 {
        // bodies that belong to the board and to no part
        return Some("3D models of the board not shown".into());
    }
    let mut shown: Vec<&str> = parts.into_iter().collect();
    shown.sort_by(|a, b| natural_cmp(a, b));
    shown.truncate(6);
    let more = match n - shown.len() {
        0 => String::new(),
        k => format!(" and {k} more"),
    };
    let s = if n == 1 { "" } else { "s" };
    Some(format!(
        "3D models not shown for {n} part{s}: {}{more}",
        shown.join(", ")
    ))
}

/// What is missing and what helps, for the hover text of [`missing_text`].
pub fn missing_details(missing: &[Missing]) -> String {
    let mut t: Vec<String> = missing
        .iter()
        .take(15)
        .map(|m| format!("{}: {}", m.designators.join(", "), m.why))
        .collect();
    if missing.len() > t.len() {
        t.push(format!("… and {} more models", missing.len() - t.len()));
    }
    if missing.iter().any(|m| m.own_file) {
        t.push(
            "The board file only names its models. Install the 3D model libraries of the program it was drawn in, or put \
         the files where the lines above say."
                .into(),
        );
    }
    t.join("\n")
}

/// The line above the 3D view of a board that names models which are not on this computer. `true`: the user wants
/// them looked for again.
pub fn missing_line(ui: &mut egui::Ui, missing: &[Missing]) -> bool {
    let Some(text) = missing_text(missing) else {
        return false;
    };
    let again = ui
        .horizontal(|ui| {
            ui.colored_label(ui.visuals().warn_fg_color, text)
                .on_hover_text(missing_details(missing));
            ui.small_button("Look Again")
                .on_hover_text("Look for the model files again and draw the board anew")
                .clicked()
        })
        .inner;
    if again {
        kept_meshes().retain(|_, m| m.is_ok());
    }
    again
}

/// `no 3D model for 3 parts: C1, C2, U5`; `None` when every part has one.
pub fn without_text(designators: &[String]) -> Option<String> {
    let n = designators.len();
    (n > 0).then(|| {
        format!(
            "no 3D model for {n} part{}: {}",
            if n == 1 { "" } else { "s" },
            designators.join(", ")
        )
    })
}

/// A file in the state it was meshed: path, size, time of the last change.
type FileKey = (PathBuf, u64, Option<SystemTime>);

type Kept = BTreeMap<FileKey, Result<Arc<Mesh>, String>>;

/// The meshes of model files. Kept for the whole session: a board names the same few files again and again, and the
/// scene is built anew after every edit. A file that failed is tried again with Look Again.
fn kept_meshes() -> std::sync::MutexGuard<'static, Kept> {
    static KEPT: Mutex<Kept> = Mutex::new(BTreeMap::new());
    KEPT.lock().unwrap_or_else(|e| e.into_inner())
}

/// The scene of a STEP file that is a part of an assembly by itself. A file that failed before is tried again.
pub(crate) fn step_scene(file: &Path) -> Result<crate::view3d::Scene3d, String> {
    kept_meshes().retain(|k, m| k.0 != file || m.is_ok());
    let mesh = file_mesh(&kicad_models::ModelFile {
        path: file.to_path_buf(),
        scale: [1.0; 3],
    })?;
    if mesh.indices.is_empty() {
        return Err("the file has no shape in it".into());
    }
    Ok(crate::view3d::scene_of_mesh(&mesh))
}

/// The mesh of a model file in the size it has on the board.
fn file_mesh(f: &kicad_models::ModelFile) -> Result<Arc<Mesh>, String> {
    let meta = std::fs::metadata(&f.path).map_err(|e| format!("{}: {e}", f.path.display()))?;
    let key = (f.path.clone(), meta.len(), meta.modified().ok());
    let known = kept_meshes().get(&key).cloned();
    let mesh = known.unwrap_or_else(|| {
        let m = Source::File(f.clone()).mesh().map(Arc::new);
        let mut kept = kept_meshes();
        if kept.len() >= MAX_KEPT_MESHES {
            kept.clear();
        }
        kept.insert(key, m.clone());
        m
    })?;
    if f.scale == [1.0; 3] {
        return Ok(mesh);
    }
    let mut m = Mesh::clone(&mesh);
    for p in &mut m.positions {
        for (v, s) in p.iter_mut().zip(f.scale) {
            *v *= s as f32;
        }
    }
    for n in &mut m.normals {
        for (v, s) in n.iter_mut().zip(f.scale) {
            *v /= s as f32;
        }
    }
    Ok(Arc::new(m))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_missing_line_with_and_without_parts() {
        let missing = |designators: &[&str]| {
            missing_text(&[Missing {
                designators: designators.iter().map(|d| d.to_string()).collect(),
                why: "cannot be read".into(),
                own_file: false,
                not_found: false,
            }])
        };
        assert_eq!(missing_text(&[]), None);
        assert_eq!(
            missing(&["R10", "R2"]).as_deref(),
            Some("3D models not shown for 2 parts: R2, R10")
        );
        assert_eq!(
            missing(&[]).as_deref(),
            Some("3D models of the board not shown")
        );
    }
}
