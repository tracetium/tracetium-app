//! Read-only project, board, assembly, and external 3D model loader.
//!
//! Supports:
//! - RefEDA `.PrjPcb` projects and standalone `.PcbDoc` boards (including embedded
//!   STEP models via `tr_io_refeda::pcbdoc::read_embedded_model_raw` +
//!   `tr_3d::from_model::embedded_step`, extruded 3D bodies via
//!   `tr_3d::from_model::extruded_body_model`, and project `.PcbLib` footprint
//!   3D models when a board component references a footprint in a project or
//!   sibling `.PcbLib`).
//! - KiCad `.kicad_pro` projects and standalone `.kicad_pcb` boards, including
//!   footprint `(model "<path>" (offset (xyz ...)) (scale (xyz ...)) (rotate (xyz ...)))`
//!   extraction via `tr_io_kicad::sexpr::Doc` and path variable expansion via
//!   `tr_io_kicad::libtable::expand` (`${KIPRJMOD}` and environment variables).
//! - Multi-board assemblies combining multiple single-board projects/boards with
//!   distinct 4×4 rigid transforms, from a `.TrMbd` file or put together by the caller.

use crate::kicad_models::{self, FootprintModel, KicadFolders, Unusable};
use crate::snapshot::{
    sha256_hex, step_file_bbox_mm, transform_from_3d, HarnessSegment3d, McadBoardEntry,
    McadBoardSpec, McadModelKind, McadModelRef, McadPlacedPart, McadSide, McadSnapshot,
    McadWarning, McadWarningKind, Transform4x4, DEFAULT_PLACEHOLDER_BBOX_MM, IDENTITY_4X4,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use tr_3d::from_model::{
    board_spec, body_transform, embedded_step, extruded_body_model, extruded_key,
    ModelExportOptions,
};
use tr_3d::geom::{v3, Transform};
use tr_3d::p21::{parse as parse_step, StepFile};
use tr_model::sch::DocKind;
use tr_model::units::to_mm;
use tr_model::{BodyModel, Component, Side};

/// Recorded stat `(mtime_ns, len)` and SHA-256 of a watched file at the exact time its
/// bytes were read for parsing (`tracetium#18-r1-2`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileState {
    pub(crate) stat: Option<(u128, u64)>,
    pub(crate) sha256: Option<String>,
}

pub(crate) type LoadedProjectWithStates = (
    McadSnapshot,
    BTreeMap<PathBuf, FileState>,
    BTreeMap<String, StepFile>,
);

/// The STEP models of a snapshot by `model_id`. The boards of an assembly may use one name for different models: a
/// part body is named after its designator, an embedded model after the GUID its library gave it.
#[derive(Default)]
struct ModelStore {
    files: BTreeMap<String, StepFile>,
    sha256: BTreeMap<String, String>,
}

impl ModelStore {
    /// Keeps the model `id` with the content `sha` and returns the id it has here: another content under a known id
    /// gets an id of its own.
    fn keep(&mut self, id: &str, sha: &str, step: impl FnOnce() -> StepFile) -> String {
        let id = match self.sha256.get(id) {
            Some(known) if known != sha => format!("{id}~{}", &sha[..16.min(sha.len())]),
            _ => id.to_string(),
        };
        if !self.sha256.contains_key(&id) {
            self.sha256.insert(id.clone(), sha.to_string());
            self.files.insert(id.clone(), step());
        }
        id
    }
}

/// An embedded model of the board that is read.
struct EmbeddedModel {
    model_id: String,
    source_path: String,
    sha256: String,
    bbox_mm: [f64; 6],
}

/// Errors returned while reading a project or board into an [`McadSnapshot`].
#[derive(Debug)]
pub enum McadError {
    Io {
        path: PathBuf,
        message: String,
    },
    Format {
        path: PathBuf,
        message: String,
    },
    UnsupportedProject(PathBuf),
    /// Outside the files [`ProjectSource::reading_only`] lets the source read. Never skipped as unreadable.
    NotAllowed(PathBuf),
}

impl std::fmt::Display for McadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            McadError::Io { path, message } => {
                write!(f, "{}: I/O error: {message}", path.display())
            }
            McadError::Format { path, message } => {
                write!(f, "{}: format error: {message}", path.display())
            }
            McadError::UnsupportedProject(p) => {
                write!(f, "{}: unsupported project or board extension", p.display())
            }
            McadError::NotAllowed(p) => write!(f, "{}: {NOT_ALLOWED}", p.display()),
        }
    }
}

impl std::error::Error for McadError {}

const NOT_ALLOWED: &str = "outside the folders that may be read, not opened";

/// Says for a path whether it may be read.
type ReadGate = std::sync::Arc<dyn Fn(&Path) -> bool + Send + Sync>;

/// Supported project / board source kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectKind {
    RefEdaProject,
    RefEdaBoard,
    KiCadProject,
    KiCadBoard,
    MultiBoardAssembly,
}

/// One board occurrence in a multi-board assembly source.
#[derive(Clone, Debug)]
pub struct AssemblyBoardInput {
    /// Stable board occurrence identifier (e.g. `brd_...` or `MB1`).
    pub board_id: String,
    /// Path to a single-board `.PrjPcb`, `.PcbDoc`, `.kicad_pro`, or `.kicad_pcb`.
    pub project_or_board_path: PathBuf,
    /// Rigid 4×4 board-to-assembly transform in millimetres.
    pub transform_4x4: Transform4x4,
}

///Read-only source descriptor for a single-board project/board or multi-board assembly.
pub struct ProjectSource {
    name: String,
    kind: ProjectKind,
    root_path: Option<PathBuf>,
    assembly_boards: Vec<AssemblyBoardInput>,
    harness_3d: Vec<HarnessSegment3d>,
    env_overrides: BTreeMap<String, String>,
    skip_unreadable: bool,
    /// Files outside are not opened; `None` = every file may be read.
    read_gate: Option<ReadGate>,
    /// Optional hook invoked right after `load_with_states` finishes parsing (`tracetium#18-r1-2` test hook).
    post_parse_hook: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
}

impl Clone for ProjectSource {
    fn clone(&self) -> Self {
        ProjectSource {
            name: self.name.clone(),
            kind: self.kind,
            root_path: self.root_path.clone(),
            assembly_boards: self.assembly_boards.clone(),
            harness_3d: self.harness_3d.clone(),
            env_overrides: self.env_overrides.clone(),
            skip_unreadable: self.skip_unreadable,
            read_gate: self.read_gate.clone(),
            post_parse_hook: self.post_parse_hook.clone(),
        }
    }
}

impl std::fmt::Debug for ProjectSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectSource")
            .field("name", &self.name)
            .field("kind", &self.kind)
            .field("root_path", &self.root_path)
            .field("assembly_boards", &self.assembly_boards)
            .field("harness_3d", &self.harness_3d)
            .field("env_overrides", &self.env_overrides)
            .field("skip_unreadable", &self.skip_unreadable)
            .field("has_read_gate", &self.read_gate.is_some())
            .field("has_post_parse_hook", &self.post_parse_hook.is_some())
            .finish()
    }
}

/// Result of [`ProjectSource::load_with_models`]: snapshot, watched file paths, and parsed STEP models.
pub type LoadedProject = (McadSnapshot, Vec<PathBuf>, BTreeMap<String, StepFile>);

impl ProjectSource {
    /// Open a single-board project (`.PrjPcb`, `.kicad_pro`), a board (`.PcbDoc`, `.kicad_pcb`) or a multi-board
    /// assembly (`.TrMbd`).
    pub fn open(path: impl AsRef<Path>) -> Result<Self, McadError> {
        let path = path.as_ref().to_path_buf();
        let kind =
            classify_path(&path).ok_or_else(|| McadError::UnsupportedProject(path.clone()))?;
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "PROJECT".to_string());
        Ok(ProjectSource {
            name,
            kind,
            root_path: Some(path),
            assembly_boards: Vec::new(),
            harness_3d: Vec::new(),
            env_overrides: BTreeMap::new(),
            skip_unreadable: false,
            read_gate: None,
            post_parse_hook: None,
        })
    }

    /// Construct a multi-board assembly source combining multiple existing single-board projects
    /// or boards with distinct 3D transforms.
    pub fn multi_board(
        name: impl Into<String>,
        boards: Vec<AssemblyBoardInput>,
        harness_3d: Vec<HarnessSegment3d>,
    ) -> Result<Self, McadError> {
        for b in &boards {
            if !is_board_source(&b.project_or_board_path) {
                return Err(McadError::UnsupportedProject(
                    b.project_or_board_path.clone(),
                ));
            }
        }
        Ok(ProjectSource {
            name: name.into(),
            kind: ProjectKind::MultiBoardAssembly,
            root_path: None,
            assembly_boards: boards,
            harness_3d,
            env_overrides: BTreeMap::new(),
            skip_unreadable: false,
            read_gate: None,
            post_parse_hook: None,
        })
    }

    /// Provide deterministic environment variable overrides for KiCad 3D model path expansion
    /// (in addition to `${KIPRJMOD}` and `std::env::var`).
    pub fn with_env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env_overrides.insert(key.into(), value.into());
        self
    }

    /// A board that cannot be read is left out with a warning when the assembly or the project has others; without
    /// this it fails the whole load, which a watcher wants while a file is half written.
    pub fn skipping_unreadable_boards(mut self) -> Self {
        self.skip_unreadable = true;
        self
    }

    /// Reads only the files `may_read` accepts. Another project or board file fails the load with
    /// [`McadError::NotAllowed`] before it is opened; a library or a 3D model is left out with a warning.
    pub fn reading_only(
        mut self,
        may_read: impl Fn(&Path) -> bool + Send + Sync + 'static,
    ) -> Self {
        self.read_gate = Some(std::sync::Arc::new(may_read));
        self
    }

    fn may_read(&self, path: &Path) -> bool {
        self.read_gate.as_ref().is_none_or(|gate| gate(path))
    }

    fn check_may_read(&self, path: &Path) -> Result<(), McadError> {
        if self.may_read(path) {
            Ok(())
        } else {
            Err(McadError::NotAllowed(path.to_path_buf()))
        }
    }

    /// Attach or update 3D harness segments on this source.
    pub fn with_harness_3d(mut self, harness_3d: Vec<HarnessSegment3d>) -> Self {
        self.harness_3d = harness_3d;
        self
    }

    /// Register a callback invoked at the end of [`Self::load_with_models`] before the watcher
    /// verifies whether any watched file changed on disk during the parse (`tracetium#18-r1-2`).
    pub fn with_post_parse_hook(mut self, hook: impl Fn() + Send + Sync + 'static) -> Self {
        self.post_parse_hook = Some(std::sync::Arc::new(hook));
        self
    }

    pub fn kind(&self) -> ProjectKind {
        self.kind
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Read the current state on disk into an [`McadSnapshot`], the list of all watched
    /// files (project files, board files, `.PcbLib` libraries, and resolved external 3D models),
    /// and a cache of parsed [`StepFile`]s for on-demand STEP export.
    pub fn load_with_models(&self) -> Result<LoadedProject, McadError> {
        let (snapshot, file_states, models) = self.load_with_states()?;
        let watched_list = file_states.into_keys().collect();
        Ok((snapshot, watched_list, models))
    }

    /// Read the current state on disk together with the exact [`FileState`] (stat + SHA-256)
    /// of the bytes that were parsed (`tracetium#18-r1-2`).
    pub(crate) fn load_with_states(&self) -> Result<LoadedProjectWithStates, McadError> {
        let mut watched: BTreeMap<PathBuf, FileState> = BTreeMap::new();
        let mut store = ModelStore::default();
        let mut board_entries = Vec::new();
        let mut snapshot_warnings = Vec::new();

        match self.kind {
            ProjectKind::MultiBoardAssembly => {
                // the file is read on every load: a board moved or added there is a change like any other
                let from_file = match &self.root_path {
                    Some(path) => {
                        self.check_may_read(path)?;
                        assembly_file_boards(path, &mut watched)?
                    }
                    None => Vec::new(),
                };
                for input in self.assembly_boards.iter().chain(&from_file) {
                    let read = self.load_one_target(
                        &input.project_or_board_path,
                        Some(&input.board_id),
                        input.transform_4x4,
                        &mut watched,
                        &mut store,
                    );
                    let (entries, target_warnings) = match read {
                        Err(e) if self.may_skip(&e) => {
                            let path = &input.project_or_board_path;
                            snapshot_warnings.push(board_left_out(&input.board_id, path, &e));
                            continue;
                        }
                        read => read?,
                    };
                    board_entries.extend(entries);
                    for w in target_warnings {
                        if !snapshot_warnings.contains(&w) {
                            snapshot_warnings.push(w);
                        }
                    }
                }
            }
            _ => {
                let root = self
                    .root_path
                    .as_ref()
                    .expect("single-board source has root_path");
                let (entries, mut target_warnings) =
                    self.load_one_target(root, None, IDENTITY_4X4, &mut watched, &mut store)?;
                board_entries.extend(entries);
                snapshot_warnings.append(&mut target_warnings);
            }
        }

        let content_sha256 = compute_combined_sha256(&watched, &board_entries, &self.harness_3d);

        if let Some(ref hook) = self.post_parse_hook {
            hook();
        }

        let snapshot = McadSnapshot {
            name: self.name.clone(),
            content_sha256,
            boards: board_entries,
            harness_3d: self.harness_3d.clone(),
            warnings: snapshot_warnings,
        };
        Ok((snapshot, watched, store.files))
    }

    /// Read the current state on disk into an [`McadSnapshot`].
    pub fn load_snapshot(&self) -> Result<McadSnapshot, McadError> {
        self.load_with_models().map(|(s, _, _)| s)
    }

    /// Is a board that fails with `e` left out?
    fn may_skip(&self, e: &McadError) -> bool {
        self.skip_unreadable && !matches!(e, McadError::NotAllowed(_))
    }

    fn load_one_target(
        &self,
        path: &Path,
        board_id_override: Option<&str>,
        transform_4x4: Transform4x4,
        watched: &mut BTreeMap<PathBuf, FileState>,
        models: &mut ModelStore,
    ) -> Result<(Vec<McadBoardEntry>, Vec<McadWarning>), McadError> {
        let kind =
            classify_path(path).ok_or_else(|| McadError::UnsupportedProject(path.to_path_buf()))?;
        self.check_may_read(path)?;
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();

        match kind {
            ProjectKind::RefEdaProject => {
                // Record the exact bytes of `.PrjPcb` before parsing (`tracetium#18-r1-2`).
                let _prj_bytes = read_watched_bytes(path, watched)?;
                let prj =
                    tr_io_refeda::project::read_prjpcb(path).map_err(|e| McadError::Format {
                        path: path.to_path_buf(),
                        message: e.to_string(),
                    })?;
                let mut pcblibs: Vec<PcbLibCandidate> = Vec::new();
                let mut pcbdocs = Vec::new();
                for doc in &prj.documents {
                    let rel = doc.path.replace('\\', "/");
                    let full = listed_file(&dir, &doc.path);
                    match doc.kind {
                        DocKind::Pcb => pcbdocs.push((rel, full)),
                        DocKind::Library
                            if doc.path.to_ascii_lowercase().ends_with(".pcblib")
                                && !pcblibs.iter().any(|c| same_pcblib_path(&c.path, &full)) =>
                        {
                            pcblibs.push(PcbLibCandidate {
                                path: full,
                                project_listed: true,
                            });
                        }
                        _ => {}
                    }
                }
                for (_, pcb_path) in &pcbdocs {
                    self.check_may_read(pcb_path)?;
                }
                discover_sibling_pcblibs(&dir, &mut pcblibs);
                let mut libs = load_pcblib_footprints(&pcblibs, &|p| self.may_read(p), watched)?;
                let mut out = Vec::new();
                let mut failed = None;
                let multi_in_prj = pcbdocs.len() > 1;
                for (idx, (rel, pcb_path)) in pcbdocs.into_iter().enumerate() {
                    let board_id = match board_id_override {
                        Some(id) if !multi_in_prj => id.to_string(),
                        Some(id) => format!("{id}_{}", idx + 1),
                        None => Path::new(&rel)
                            .file_stem()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_else(|| format!("board_{}", idx + 1)),
                    };
                    let board = load_refeda_board(
                        &board_id,
                        &pcb_path,
                        &libs,
                        transform_4x4,
                        watched,
                        models,
                    );
                    match board {
                        Ok(board) => out.push(board),
                        Err(e) if self.may_skip(&e) => {
                            libs.warnings.push(board_left_out(&board_id, &pcb_path, &e));
                            failed = Some(e);
                        }
                        Err(e) => return Err(e),
                    }
                }
                match failed {
                    // no board is left to show
                    Some(e) if out.is_empty() => Err(e),
                    _ => Ok((out, libs.warnings)),
                }
            }
            ProjectKind::RefEdaBoard => {
                let mut pcblibs = Vec::new();
                discover_sibling_pcblibs(&dir, &mut pcblibs);
                let libs = load_pcblib_footprints(&pcblibs, &|p| self.may_read(p), watched)?;
                let board_id = board_id_override
                    .map(str::to_string)
                    .or_else(|| path.file_stem().map(|s| s.to_string_lossy().into_owned()))
                    .unwrap_or_else(|| "BOARD".to_string());
                Ok((
                    vec![load_refeda_board(
                        &board_id,
                        path,
                        &libs,
                        transform_4x4,
                        watched,
                        models,
                    )?],
                    libs.warnings,
                ))
            }
            ProjectKind::KiCadProject => {
                let bytes = read_watched_bytes(path, watched)?;
                let _: serde_json::Value =
                    serde_json::from_slice(&bytes).map_err(|e| McadError::Format {
                        path: path.to_path_buf(),
                        message: format!("invalid .kicad_pro JSON: {e}"),
                    })?;
                let stem = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let pcb_path = dir.join(format!("{stem}.kicad_pcb"));
                let board_id = board_id_override
                    .map(str::to_string)
                    .unwrap_or_else(|| stem.clone());
                Ok((
                    vec![self.load_kicad_board(
                        &board_id,
                        &pcb_path,
                        &dir,
                        transform_4x4,
                        watched,
                        models,
                    )?],
                    Vec::new(),
                ))
            }
            ProjectKind::KiCadBoard => {
                let board_id = board_id_override
                    .map(str::to_string)
                    .or_else(|| path.file_stem().map(|s| s.to_string_lossy().into_owned()))
                    .unwrap_or_else(|| "BOARD".to_string());
                Ok((
                    vec![self.load_kicad_board(
                        &board_id,
                        path,
                        &dir,
                        transform_4x4,
                        watched,
                        models,
                    )?],
                    Vec::new(),
                ))
            }
            // the boards of an assembly are board documents (`is_board_source`)
            ProjectKind::MultiBoardAssembly => {
                Err(McadError::UnsupportedProject(path.to_path_buf()))
            }
        }
    }

    fn load_kicad_board(
        &self,
        board_id: &str,
        pcb_path: &Path,
        project_dir: &Path,
        transform_4x4: Transform4x4,
        watched: &mut BTreeMap<PathBuf, FileState>,
        models: &mut ModelStore,
    ) -> Result<McadBoardEntry, McadError> {
        self.check_may_read(pcb_path)?;
        let bytes = read_watched_bytes(pcb_path, watched)?;
        let source_sha256 = watched
            .get(pcb_path)
            .and_then(|s| s.sha256.clone())
            .unwrap_or_else(|| sha256_hex(&bytes));
        let name = pcb_path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| board_id.to_string());
        let bf =
            tr_io_kicad::pcb_read::read_pcb_bytes(&name, bytes).map_err(|e| McadError::Format {
                path: pcb_path.to_path_buf(),
                message: e.to_string(),
            })?;

        let opts = ModelExportOptions::default();
        let (spec, geom_warnings) = board_spec(&bf.board, &opts);
        let mcad_spec = McadBoardSpec::from_board_spec(&spec);
        let mut warnings: Vec<McadWarning> = geom_warnings
            .into_iter()
            .map(|m| McadWarning {
                kind: McadWarningKind::BoardGeometry,
                board_id: Some(board_id.to_string()),
                designator: None,
                path: Some(pcb_path.to_string_lossy().replace('\\', "/")),
                message: m,
            })
            .collect();

        // Extract footprint `(model ...)` lists from the lossless S-expression tree.
        let fp_models = kicad_models::footprint_models(&bf);
        let folders = KicadFolders::of_this_computer();

        let mut parts = Vec::new();
        for comp in bf.board.components().iter() {
            let mut of_part = Vec::new();
            for km in fp_models.get(&comp.id).into_iter().flatten() {
                let (model_ref, mut model_warnings) = self.resolve_kicad_model(
                    board_id,
                    comp,
                    km,
                    spec.thickness,
                    (project_dir, &folders),
                    watched,
                    models,
                );
                warnings.append(&mut model_warnings);
                of_part.push(model_ref);
            }

            parts.push(McadPlacedPart {
                designator: comp.designator.clone(),
                footprint: comp.footprint.clone(),
                side: McadSide::from(comp.side),
                position_mm: [to_mm(comp.position.x), to_mm(comp.position.y)],
                rotation_deg: comp.rotation,
                height_mm: to_mm(comp.height),
                models: of_part,
            });
        }
        parts.sort_by(|a, b| a.designator.cmp(&b.designator));

        Ok(McadBoardEntry {
            board_id: board_id.to_string(),
            source_path: pcb_path.to_string_lossy().replace('\\', "/"),
            source_sha256,
            transform_4x4,
            board_spec: mcad_spec,
            parts,
            warnings,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_kicad_model(
        &self,
        board_id: &str,
        comp: &Component,
        km: &FootprintModel,
        board_thickness_mm: f64,
        (project_dir, folders): (&Path, &KicadFolders),
        watched: &mut BTreeMap<PathBuf, FileState>,
        models: &mut ModelStore,
    ) -> (McadModelRef, Vec<McadWarning>) {
        let mut warnings = Vec::new();
        if !km.unit_scale() {
            // `tracetium#18-r1-4`: rigid 4×4 STEP assembly transforms do not support non-unit scale;
            // emit an explicit warning instead of dropping `(scale ...)` silently.
            warnings.push(McadWarning {
                kind: McadWarningKind::Unsupported3dModelScale,
                board_id: Some(board_id.to_string()),
                designator: Some(comp.designator.clone()),
                path: Some(km.path.clone()),
                message: format!(
                    "{}: unsupported non-unit 3D model scale ({:.4}, {:.4}, {:.4}) on {} (shown in its own size)",
                    comp.designator, km.scale[0], km.scale[1], km.scale[2], km.path
                ),
            });
        }
        let transform_4x4 = match km.body(comp, String::new()) {
            Some(body) => transform_from_3d(&body_transform(&body, board_thickness_mm)),
            None => {
                // damaged numbers: the placeholder stands on the footprint
                let z = match comp.side {
                    Side::Top => board_thickness_mm,
                    Side::Bottom => 0.0,
                };
                warnings.push(McadWarning {
                    kind: McadWarningKind::Missing3dModel,
                    board_id: Some(board_id.to_string()),
                    designator: Some(comp.designator.clone()),
                    path: Some(km.path.clone()),
                    message: format!("{}: {}", comp.designator, Unusable::BadNumbers),
                });
                transform_from_3d(&Transform::translation(v3(
                    to_mm(comp.position.x),
                    to_mm(comp.position.y),
                    z,
                )))
            }
        };
        let env_fn = |var: &str| -> Option<String> {
            self.env_overrides
                .get(var)
                .cloned()
                .or_else(|| std::env::var(var).ok())
        };
        let mut places = kicad_models::candidates(&km.path, project_dir, folders, &env_fn);
        let mut not_allowed = false;
        if let Ok(v) = &mut places {
            let all = v.len();
            v.retain(|p| self.may_read(p));
            not_allowed = v.len() < all;
        }
        // Every place the model may come from is watched, also while nothing is there: a file created later
        // refreshes the snapshot.
        for p in places.iter().flatten() {
            let _ = read_optional_watched_bytes(p, watched);
        }
        let resolved_path: Option<PathBuf> = places
            .ok()
            .and_then(|v| v.iter().find(|p| p.is_file()).or_else(|| v.last()).cloned());

        if let Some(ref full_path) = resolved_path {
            let raw_bytes_opt = read_optional_watched_bytes(full_path, watched);
            let lower = full_path.to_string_lossy().to_ascii_lowercase();
            let is_step_ext = lower.ends_with(".step") || lower.ends_with(".stp");
            if !is_step_ext && raw_bytes_opt.is_some() {
                let label = format!("unsupported: 3d-model {}", km.path);
                let sha = sha256_hex(label.as_bytes());
                warnings.push(McadWarning {
                    kind: McadWarningKind::Unsupported3dModelFormat,
                    board_id: Some(board_id.to_string()),
                    designator: Some(comp.designator.clone()),
                    path: Some(km.path.clone()),
                    message: format!(
                        "{}: {} (only STEP .step/.stp B-rep models are imported)",
                        comp.designator, label
                    ),
                });
                return (
                    McadModelRef {
                        model_id: format!("placeholder:{}", sha),
                        source_path: km.path.clone(),
                        sha256: sha,
                        transform_4x4,
                        bbox_mm: DEFAULT_PLACEHOLDER_BBOX_MM,
                        kind: McadModelKind::Placeholder { label },
                    },
                    warnings,
                );
            }
            if let Some(raw_bytes) = raw_bytes_opt {
                if let Ok(step_text) = embedded_step(&raw_bytes) {
                    if let Ok(step) = parse_step(&step_text) {
                        if !step.entities.is_empty() {
                            let sha = sha256_hex(step_text.as_bytes());
                            let bbox_mm =
                                step_file_bbox_mm(&step).unwrap_or(DEFAULT_PLACEHOLDER_BBOX_MM);
                            let model_id = format!("step:{}", &sha[..16]);
                            let model_id = models.keep(&model_id, &sha, || step);
                            return (
                                McadModelRef {
                                    model_id,
                                    source_path: full_path.to_string_lossy().replace('\\', "/"),
                                    sha256: sha,
                                    transform_4x4,
                                    bbox_mm,
                                    kind: McadModelKind::ExternalStep,
                                },
                                warnings,
                            );
                        }
                    }
                }
            }
        }

        // Unresolved variable, missing file, or invalid STEP -> visible placeholder + warning.
        let label = format!("unsupported: 3d-model {}", km.path);
        let sha = sha256_hex(label.as_bytes());
        warnings.push(McadWarning {
            kind: McadWarningKind::Missing3dModel,
            board_id: Some(board_id.to_string()),
            designator: Some(comp.designator.clone()),
            path: Some(km.path.clone()),
            message: format!(
                "{}: {label} ({})",
                comp.designator,
                if not_allowed {
                    NOT_ALLOWED
                } else {
                    "missing or unresolved 3D model"
                }
            ),
        });
        (
            McadModelRef {
                model_id: format!("placeholder:{}", &sha[..16]),
                source_path: km.path.clone(),
                sha256: sha,
                transform_4x4,
                bbox_mm: DEFAULT_PLACEHOLDER_BBOX_MM,
                kind: McadModelKind::Placeholder { label },
            },
            warnings,
        )
    }
}

fn classify_path(path: &Path) -> Option<ProjectKind> {
    let lower = path.file_name()?.to_string_lossy().to_ascii_lowercase();
    if lower.ends_with(".prjpcb") {
        Some(ProjectKind::RefEdaProject)
    } else if lower.ends_with(".pcbdoc") {
        Some(ProjectKind::RefEdaBoard)
    } else if lower.ends_with(".kicad_pro") {
        Some(ProjectKind::KiCadProject)
    } else if lower.ends_with(".kicad_pcb") {
        Some(ProjectKind::KiCadBoard)
    } else if lower.ends_with(".trmbd") {
        Some(ProjectKind::MultiBoardAssembly)
    } else {
        None
    }
}

/// Can `path` stand for the boards of an assembly? An assembly inside an assembly cannot.
fn is_board_source(path: &Path) -> bool {
    !matches!(
        classify_path(path),
        None | Some(ProjectKind::MultiBoardAssembly)
    )
}

/// The file of the document `doc` as a project in `dir` lists it: below or beside it, or with its full path.
pub(crate) fn listed_file(dir: &Path, doc: &str) -> PathBuf {
    if Path::new(doc).is_absolute() {
        return PathBuf::from(doc);
    }
    doc.split(['/', '\\'])
        .fold(dir.to_path_buf(), |p, s| p.join(s))
}

/// The warning about the board `path` that is not in the snapshot.
fn board_left_out(board_id: &str, path: &Path, e: &McadError) -> McadWarning {
    McadWarning {
        kind: McadWarningKind::UnreadableBoard,
        board_id: Some(board_id.to_string()),
        designator: None,
        path: Some(path.to_string_lossy().replace('\\', "/")),
        message: format!("board left out: {e}"),
    }
}

/// The boards of the assembly file `path` with their placement. One that is no board document fails when it is loaded.
fn assembly_file_boards(
    path: &Path,
    watched: &mut BTreeMap<PathBuf, FileState>,
) -> Result<Vec<AssemblyBoardInput>, McadError> {
    let bytes = read_watched_bytes(path, watched)?;
    let asm = tr_model::assembly::Assembly::from_bytes(&bytes).map_err(|e| McadError::Format {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;
    let dir = path.parent().unwrap_or(Path::new(""));
    // the file has them in the order of their random IDs
    let mut boards: Vec<_> = asm.boards().collect();
    boards.sort_by(|a, b| tr_model::assembly::pin_order(&a.designator, &b.designator));
    Ok(boards
        .into_iter()
        .map(|b| {
            // the board lies beside or below its project file; both paths are stored with `/`
            let project = b
                .project
                .split('/')
                .fold(dir.to_path_buf(), |p, s| p.join(s));
            let folder = project.parent().unwrap_or(Path::new(""));
            let file = listed_file(folder, &b.board);
            let m = matrix(&b.transform);
            AssemblyBoardInput {
                board_id: b.designator.clone(),
                project_or_board_path: file,
                transform_4x4: m,
            }
        })
        .collect())
}

/// The placement of a board or a part in its assembly as a matrix.
pub(crate) fn matrix(t: &tr_model::assembly::Transform) -> Transform4x4 {
    let row = |i: usize| {
        let r = t.rotation[i].map(|v| v as f64 / tr_model::assembly::ROTATION_ONE as f64);
        [r[0], r[1], r[2], to_mm(t.origin[i])]
    };
    [row(0), row(1), row(2), IDENTITY_4X4[3]]
}

fn same_pcblib_path(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        a.to_string_lossy()
            .replace('\\', "/")
            .eq_ignore_ascii_case(&b.to_string_lossy().replace('\\', "/"))
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

fn discover_sibling_pcblibs(dir: &Path, pcblibs: &mut Vec<PcbLibCandidate>) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        let mut names: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name().is_some_and(|n| {
                    n.to_string_lossy()
                        .to_ascii_lowercase()
                        .ends_with(".pcblib")
                })
            })
            .collect();
        names.sort();
        for p in names {
            if !pcblibs.iter().any(|c| same_pcblib_path(&c.path, &p)) {
                pcblibs.push(PcbLibCandidate {
                    path: p,
                    project_listed: false,
                });
            }
        }
    }
}

fn load_refeda_board(
    board_id: &str,
    pcb_path: &Path,
    libs: &LoadedPcbLibs,
    transform_4x4: Transform4x4,
    watched: &mut BTreeMap<PathBuf, FileState>,
    models: &mut ModelStore,
) -> Result<McadBoardEntry, McadError> {
    let bytes = read_watched_bytes(pcb_path, watched)?;
    let source_sha256 = watched
        .get(pcb_path)
        .and_then(|s| s.sha256.clone())
        .unwrap_or_else(|| sha256_hex(&bytes));
    let name = pcb_path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| board_id.to_string());
    // Parse directly from the in-memory `bytes` whose SHA-256 was just recorded (`tracetium#18-r1-2`).
    let (board, _) =
        tr_io_refeda::pcbdoc::read_pcbdoc_bytes(&name, &bytes).map_err(|e| McadError::Format {
            path: pcb_path.to_path_buf(),
            message: e.to_string(),
        })?;

    let opts = ModelExportOptions::default();
    let (spec, geom_warnings) = board_spec(&board, &opts);
    let mcad_spec = McadBoardSpec::from_board_spec(&spec);
    let mut warnings: Vec<McadWarning> = geom_warnings
        .into_iter()
        .map(|m| McadWarning {
            kind: McadWarningKind::BoardGeometry,
            board_id: Some(board_id.to_string()),
            designator: None,
            path: Some(pcb_path.to_string_lossy().replace('\\', "/")),
            message: m,
        })
        .collect();

    // Load embedded STEP models from the board itself using `pcb_path` (verified by `verify_file_states`).
    let mut board_embedded: BTreeMap<String, EmbeddedModel> = BTreeMap::new();
    for em in board.embedded_models() {
        if let Some(stream_ix) = em.stream {
            if let Ok(raw) = tr_io_refeda::pcbdoc::read_embedded_model_raw(pcb_path, stream_ix) {
                if let Ok(step_text) = embedded_step(&raw) {
                    if let Ok(step) = parse_step(&step_text) {
                        if !step.entities.is_empty() {
                            let sha = sha256_hex(step_text.as_bytes());
                            let bbox =
                                step_file_bbox_mm(&step).unwrap_or(DEFAULT_PLACEHOLDER_BBOX_MM);
                            let src_name = if em.name.is_empty() {
                                format!(
                                    "{}#Models/{stream_ix}",
                                    pcb_path.to_string_lossy().replace('\\', "/")
                                )
                            } else {
                                format!(
                                    "{}#{}",
                                    pcb_path.to_string_lossy().replace('\\', "/"),
                                    em.name
                                )
                            };
                            let model_id = models.keep(&em.id, &sha, || step);
                            let model = EmbeddedModel {
                                model_id,
                                source_path: src_name,
                                sha256: sha,
                                bbox_mm: bbox,
                            };
                            board_embedded.insert(em.id.clone(), model);
                        }
                    }
                }
            }
        }
    }

    let mut parts_by_id: BTreeMap<tr_model::ComponentId, McadPlacedPart> = BTreeMap::new();
    for comp in board.components().iter() {
        parts_by_id.insert(
            comp.id,
            McadPlacedPart {
                designator: comp.designator.clone(),
                footprint: comp.footprint.clone(),
                side: McadSide::from(comp.side),
                position_mm: [to_mm(comp.position.x), to_mm(comp.position.y)],
                rotation_deg: comp.rotation,
                height_mm: to_mm(comp.height),
                models: Vec::new(),
            },
        );
    }

    for body in board.bodies().iter() {
        let des = body
            .component
            .and_then(|cid| board.component(cid))
            .map(|c| c.designator.clone())
            .unwrap_or_else(|| format!("BODY{}", body.id.0));
        let model_ref = resolve_refeda_body(
            board_id,
            &des,
            body,
            spec.thickness,
            &board_embedded,
            models,
            &mut warnings,
        );
        if let Some(cid) = body.component {
            if let Some(part) = parts_by_id.get_mut(&cid) {
                part.models.push(model_ref);
            }
        }
    }

    // If a placed component has no board-level 3D bodies, resolve from matching `.PcbLib` footprint.
    for comp in board.components().iter() {
        let Some(part) = parts_by_id.get_mut(&comp.id) else {
            continue;
        };
        if !part.models.is_empty() {
            continue;
        }
        if let Some(lib_fp) = libs.footprints.get(&comp.footprint) {
            let comp_tf = component_board_transform(comp);
            for body in lib_fp.fp.board.bodies().iter() {
                if lib_fp.fp.unplaceable.contains(&body.id) {
                    continue;
                }
                let mut placed_body = body.clone();
                placed_body.side = comp.side;
                let local_tf = body_transform(&placed_body, spec.thickness);
                let full_tf =
                    Transform::translation(v3(to_mm(comp.position.x), to_mm(comp.position.y), 0.0))
                        .then_after(&comp_tf)
                        .then_after(&local_tf);

                match &body.model {
                    BodyModel::Step { model_id } => {
                        if let Some((src_name, sha, bbox)) = lib_fp.embedded.get(model_id) {
                            let id = match lib_fp.steps.get(model_id) {
                                Some(st) => models.keep(model_id, sha, || st.clone()),
                                None => model_id.clone(),
                            };
                            part.models.push(McadModelRef {
                                model_id: id,
                                source_path: src_name.clone(),
                                sha256: sha.clone(),
                                transform_4x4: transform_from_3d(&full_tf),
                                bbox_mm: *bbox,
                                kind: McadModelKind::EmbeddedStep,
                            });
                        } else {
                            let label = format!("unsupported: 3d-model {model_id}");
                            let sha = sha256_hex(label.as_bytes());
                            warnings.push(McadWarning {
                                kind: McadWarningKind::Missing3dModel,
                                board_id: Some(board_id.to_string()),
                                designator: Some(comp.designator.clone()),
                                path: Some(model_id.clone()),
                                message: format!(
                                    "{}: {label} (missing embedded STEP stream)",
                                    comp.designator
                                ),
                            });
                            part.models.push(McadModelRef {
                                model_id: format!("placeholder:{}", &sha[..16]),
                                source_path: model_id.clone(),
                                sha256: sha,
                                transform_4x4: transform_from_3d(&full_tf),
                                bbox_mm: DEFAULT_PLACEHOLDER_BBOX_MM,
                                kind: McadModelKind::Placeholder { label },
                            });
                        }
                    }
                    BodyModel::Extruded => {
                        if comp.side == Side::Bottom {
                            // `tracetium#18-r2-2`: mirror the 2D outline in footprint X (`x -> -x`)
                            // before generating the extruded STEP solid so `transform_4x4` stays a
                            // proper rigid transform (`det == +1`, `T(pos) · Rz(comp.rotation - 180°)`).
                            placed_body.outline = placed_body.outline.mirrored_x(0);
                        }
                        if let Some(step) = extruded_body_model(&placed_body, spec.thickness) {
                            let step_text = step.to_step();
                            let sha = sha256_hex(step_text.as_bytes());
                            let bbox =
                                step_file_bbox_mm(&step).unwrap_or(DEFAULT_PLACEHOLDER_BBOX_MM);
                            let key = format!(
                                "{}-{}-{}",
                                comp.designator,
                                comp.footprint,
                                extruded_key(body)
                            );
                            // `tracetium#18-r1-3`, `tracetium#18-r2-2`: library extruded bodies are in
                            // footprint-local XY coordinates (at the origin) and already at board-side Z
                            // (`thickness + lo..hi` for Top, `-hi..-lo` for Bottom). Because the bottom-side
                            // outline is mirrored in X before extrusion, `library_extruded_body_transform`
                            // is a proper rigid rotation + translation (`det == +1`).
                            let extr_tf = library_extruded_body_transform(comp);
                            let key = models.keep(&key, &sha, || step);
                            part.models.push(McadModelRef {
                                model_id: key,
                                source_path: format!("{}#{}", lib_fp.lib_path, comp.footprint),
                                sha256: sha,
                                transform_4x4: transform_from_3d(&extr_tf),
                                bbox_mm: bbox,
                                kind: McadModelKind::ExtrudedBody,
                            });
                        }
                    }
                }
            }
        } else if let Some(failed_match) =
            match_failed_pcblib(comp, &libs.failed, libs.project_listed_count)
        {
            // `tracetium#18-r2-3`, `tracetium#18-r3-1`, `tracetium#18-r4-1`: emit a visible
            // placeholder and per-part warning only when the part names a failed
            // library or a project-listed `.PcbLib` failed. Opening a bare `.PcbDoc`
            // (`ProjectKind::RefEdaBoard`, `project_listed_count == 0`) yields only sibling
            // libraries and therefore emits the snapshot-level library warning without
            // attributing unresolved parts to an unrelated sibling unless explicitly named.
            let (label, source_path, warn_path, warn_msg) = match failed_match {
                FailedLibMatch::Named(failed_lib) => {
                    let label = format!(
                        "unsupported: 3d-model {}#{}",
                        failed_lib.lib_name, comp.footprint
                    );
                    let src = format!("{}#{}", failed_lib.lib_path, comp.footprint);
                    let msg = format!(
                        "{}: {label} (library {} is missing or unparseable)",
                        comp.designator, failed_lib.lib_path
                    );
                    (label, src.clone(), Some(src), msg)
                }
                FailedLibMatch::Unavailable => {
                    let label = format!(
                        "unsupported: 3d-model {} (library unavailable)",
                        comp.footprint
                    );
                    let msg = format!(
                        "{}: {label} (project .PcbLib library is missing or unparseable)",
                        comp.designator
                    );
                    (label, comp.footprint.clone(), None, msg)
                }
            };
            let sha = sha256_hex(label.as_bytes());
            let comp_tf =
                Transform::translation(v3(to_mm(comp.position.x), to_mm(comp.position.y), 0.0))
                    .then_after(&component_board_transform(comp));
            warnings.push(McadWarning {
                kind: McadWarningKind::Missing3dModel,
                board_id: Some(board_id.to_string()),
                designator: Some(comp.designator.clone()),
                path: warn_path,
                message: warn_msg,
            });
            part.models.push(McadModelRef {
                model_id: format!("placeholder:{}", &sha[..16]),
                source_path,
                sha256: sha,
                transform_4x4: transform_from_3d(&comp_tf),
                bbox_mm: DEFAULT_PLACEHOLDER_BBOX_MM,
                kind: McadModelKind::Placeholder { label },
            });
        }
    }

    let mut parts: Vec<McadPlacedPart> = parts_by_id.into_values().collect();
    parts.sort_by(|a, b| a.designator.cmp(&b.designator));

    Ok(McadBoardEntry {
        board_id: board_id.to_string(),
        source_path: pcb_path.to_string_lossy().replace('\\', "/"),
        source_sha256,
        transform_4x4,
        board_spec: mcad_spec,
        parts,
        warnings,
    })
}

fn component_board_transform(comp: &Component) -> Transform {
    let rot = match comp.side {
        Side::Top => comp.rotation,
        Side::Bottom => (comp.rotation + 180.0).rem_euclid(360.0),
    };
    Transform::rot_z(rot)
}

/// Footprint-local XY → board rigid transform (`det == +1`) for a library-fallback extruded 3D body
/// (`tracetium#18-r1-3`, `tracetium#18-r2-2`).
///
/// `extruded_body_model(&placed_body, thickness)` already extrudes in board Z (`thickness + lo..hi`
/// on `Side::Top`, `-hi..-lo` on `Side::Bottom`), and for `Side::Bottom` the caller mirrors
/// `placed_body.outline` in X (`mirrored_x(0)`) before extrusion so the solid has proper outward
/// normals and `transform_4x4` is a rigid rotation + translation (`T(comp.x, comp.y, 0) · Rz(θ)`
/// on Top and `T(comp.x, comp.y, 0) · Rz(comp.rotation - 180°)` on Bottom).
fn library_extruded_body_transform(comp: &Component) -> Transform {
    let t = Transform::translation(v3(to_mm(comp.position.x), to_mm(comp.position.y), 0.0));
    match comp.side {
        Side::Top => t.then_after(&Transform::rot_z(comp.rotation)),
        Side::Bottom => {
            let theta = (comp.rotation - 180.0).rem_euclid(360.0);
            t.then_after(&Transform::rot_z(theta))
        }
    }
}

fn resolve_refeda_body(
    board_id: &str,
    designator: &str,
    body: &tr_model::ComponentBody,
    board_thickness_mm: f64,
    board_embedded: &BTreeMap<String, EmbeddedModel>,
    models: &mut ModelStore,
    warnings: &mut Vec<McadWarning>,
) -> McadModelRef {
    match &body.model {
        BodyModel::Step { model_id } => {
            let tf = transform_from_3d(&body_transform(body, board_thickness_mm));
            if let Some(m) = board_embedded.get(model_id) {
                McadModelRef {
                    model_id: m.model_id.clone(),
                    source_path: m.source_path.clone(),
                    sha256: m.sha256.clone(),
                    transform_4x4: tf,
                    bbox_mm: m.bbox_mm,
                    kind: McadModelKind::EmbeddedStep,
                }
            } else {
                let label = format!("unsupported: 3d-model {model_id}");
                let sha = sha256_hex(label.as_bytes());
                warnings.push(McadWarning {
                    kind: McadWarningKind::Missing3dModel,
                    board_id: Some(board_id.to_string()),
                    designator: Some(designator.to_string()),
                    path: Some(model_id.clone()),
                    message: format!("{designator}: {label} (missing embedded STEP model)"),
                });
                McadModelRef {
                    model_id: format!("placeholder:{}", &sha[..16]),
                    source_path: model_id.clone(),
                    sha256: sha,
                    transform_4x4: tf,
                    bbox_mm: DEFAULT_PLACEHOLDER_BBOX_MM,
                    kind: McadModelKind::Placeholder { label },
                }
            }
        }
        BodyModel::Extruded => match extruded_body_model(body, board_thickness_mm) {
            Some(step) => {
                let key = extruded_key(body);
                let step_text = step.to_step();
                let sha = sha256_hex(step_text.as_bytes());
                let bbox = step_file_bbox_mm(&step).unwrap_or(DEFAULT_PLACEHOLDER_BBOX_MM);
                let key = models.keep(&key, &sha, || step);
                McadModelRef {
                    model_id: key.clone(),
                    source_path: key,
                    sha256: sha,
                    transform_4x4: IDENTITY_4X4,
                    bbox_mm: bbox,
                    kind: McadModelKind::ExtrudedBody,
                }
            }
            None => {
                let key = extruded_key(body);
                let label = format!("unsupported: 3d-model {key}");
                let sha = sha256_hex(label.as_bytes());
                warnings.push(McadWarning {
                    kind: McadWarningKind::InvalidExtrudedBody,
                    board_id: Some(board_id.to_string()),
                    designator: Some(designator.to_string()),
                    path: Some(key.clone()),
                    message: format!(
                        "{designator}: extruded body without outline or positive height"
                    ),
                });
                McadModelRef {
                    model_id: format!("placeholder:{}", &sha[..16]),
                    source_path: key,
                    sha256: sha,
                    transform_4x4: IDENTITY_4X4,
                    bbox_mm: DEFAULT_PLACEHOLDER_BBOX_MM,
                    kind: McadModelKind::Placeholder { label },
                }
            }
        },
    }
}

struct LoadedLibFootprint {
    lib_path: String,
    fp: tr_io_refeda::pcblib::LibFootprint,
    embedded: BTreeMap<String, (String, String, [f64; 6])>,
    steps: BTreeMap<String, StepFile>,
}

#[derive(Clone, Debug)]
struct PcbLibCandidate {
    path: PathBuf,
    project_listed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FailedPcbLib {
    lib_path: String,
    lib_name: String,
    project_listed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum FailedLibMatch<'a> {
    Named(&'a FailedPcbLib),
    Unavailable,
}

struct LoadedPcbLibs {
    footprints: BTreeMap<String, LoadedLibFootprint>,
    failed: Vec<FailedPcbLib>,
    project_listed_count: usize,
    warnings: Vec<McadWarning>,
}

fn match_failed_pcblib<'a>(
    comp: &Component,
    failed_libs: &'a [FailedPcbLib],
    project_listed_count: usize,
) -> Option<FailedLibMatch<'a>> {
    let explicit_lib = if !comp.library.is_empty() {
        Some(comp.library.as_str())
    } else {
        comp.source
            .as_ref()
            .map(|s| s.footprint_library.as_str())
            .filter(|s| !s.is_empty())
    };
    match_failed_pcblib_inputs(
        &comp.footprint,
        comp.kind.in_bom(),
        explicit_lib,
        failed_libs,
        project_listed_count,
    )
}

fn match_failed_pcblib_inputs<'a>(
    footprint: &str,
    in_bom: bool,
    explicit_lib: Option<&str>,
    failed_libs: &'a [FailedPcbLib],
    project_listed_count: usize,
) -> Option<FailedLibMatch<'a>> {
    if footprint.is_empty() || !in_bom || failed_libs.is_empty() {
        return None;
    }
    if let Some(lib) = explicit_lib.filter(|s| !s.is_empty()) {
        let norm = lib.replace('\\', "/").to_ascii_lowercase();
        let suffix = format!("/{norm}");
        if let Some(found) = failed_libs.iter().find(|f| {
            let f_name = f.lib_name.to_ascii_lowercase();
            let f_path = f.lib_path.to_ascii_lowercase();
            f_name == norm || f_path == norm || f_path.ends_with(&suffix)
        }) {
            return Some(FailedLibMatch::Named(found));
        }
        let explicit_file = norm.rsplit('/').next().unwrap_or(norm.as_str());
        if !explicit_file.is_empty() {
            if let Some(found) = failed_libs
                .iter()
                .find(|f| f.lib_name.to_ascii_lowercase() == explicit_file)
            {
                return Some(FailedLibMatch::Named(found));
            }
        }
        return None;
    }

    let mut failed_project = failed_libs.iter().filter(|f| f.project_listed);
    let first = failed_project.next()?;
    let second = failed_project.next();
    if project_listed_count == 1 && second.is_none() {
        Some(FailedLibMatch::Named(first))
    } else {
        Some(FailedLibMatch::Unavailable)
    }
}

fn load_pcblib_footprints(
    pcblibs: &[PcbLibCandidate],
    may_read: &dyn Fn(&Path) -> bool,
    watched: &mut BTreeMap<PathBuf, FileState>,
) -> Result<LoadedPcbLibs, McadError> {
    let mut map: BTreeMap<String, LoadedLibFootprint> = BTreeMap::new();
    let mut failed_libs = Vec::new();
    let mut warnings = Vec::new();
    let project_listed_count = pcblibs.iter().filter(|c| c.project_listed).count();
    for candidate in pcblibs {
        let path = &candidate.path;
        let project_listed = candidate.project_listed;
        // `tracetium#18-r2-1`, `tracetium#18-r2-3`, `tracetium#18-r3-1`: every project-listed or
        // sibling `.PcbLib` is always registered in `watched` before reading. Missing or
        // unparseable `.PcbLib` files emit an `McadWarning` naming the library and record it in
        // `failed_libs` (so parts that would have resolved a body from it receive a visible
        // placeholder) without blocking the project or board from loading; only a transient write
        // in progress (bytes changing across a retry or between stat and read) propagates `Err`
        // into the watcher retry loop.
        let lib_path = path.to_string_lossy().replace('\\', "/");
        let lib_name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| lib_path.clone());
        if !may_read(path) {
            warnings.push(McadWarning {
                kind: McadWarningKind::Missing3dModel,
                board_id: None,
                designator: None,
                path: Some(lib_path.clone()),
                message: format!(".PcbLib library {lib_path}: {NOT_ALLOWED}"),
            });
            failed_libs.push(FailedPcbLib {
                lib_path,
                lib_name,
                project_listed,
            });
            continue;
        }
        watched.entry(path.clone()).or_insert(FileState {
            stat: None,
            sha256: None,
        });

        match std::fs::metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                watched.insert(
                    path.clone(),
                    FileState {
                        stat: None,
                        sha256: None,
                    },
                );
                warnings.push(McadWarning {
                    kind: McadWarningKind::Missing3dModel,
                    board_id: None,
                    designator: None,
                    path: Some(lib_path.clone()),
                    message: format!("missing .PcbLib library: {lib_path}"),
                });
                failed_libs.push(FailedPcbLib {
                    lib_path,
                    lib_name,
                    project_listed,
                });
                continue;
            }
            Ok(meta) if !meta.is_file() => {
                watched.insert(
                    path.clone(),
                    FileState {
                        stat: None,
                        sha256: None,
                    },
                );
                warnings.push(McadWarning {
                    kind: McadWarningKind::Missing3dModel,
                    board_id: None,
                    designator: None,
                    path: Some(lib_path.clone()),
                    message: format!("unreadable .PcbLib library (not a regular file): {lib_path}"),
                });
                failed_libs.push(FailedPcbLib {
                    lib_path,
                    lib_name,
                    project_listed,
                });
                continue;
            }
            _ => {}
        }

        let mut parsed_fps = None;
        let mut prev_sha: Option<String> = None;
        for attempt in 0..2 {
            if attempt > 0 {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let stat_before = file_stat(path);
            let read_res = std::fs::read(path);
            let stat_after = file_stat(path);

            if let (Ok(st_b), Ok(st_a)) = (&stat_before, &stat_after) {
                if st_b != st_a {
                    if attempt == 0 {
                        continue;
                    }
                    return Err(McadError::Format {
                        path: path.clone(),
                        message: "concurrent write to .PcbLib during read".to_string(),
                    });
                }
            }

            match read_res {
                Ok(bytes) => {
                    let sha = sha256_hex(&bytes);
                    watched.insert(
                        path.clone(),
                        FileState {
                            stat: stat_after.ok().flatten(),
                            sha256: Some(sha.clone()),
                        },
                    );
                    match tr_io_refeda::pcblib::read_pcblib_bytes(&bytes) {
                        Ok(fps) => {
                            parsed_fps = Some(fps);
                            break;
                        }
                        Err(parse_err) => {
                            if attempt == 0 {
                                prev_sha = Some(sha);
                                continue;
                            }
                            if prev_sha.as_deref() != Some(sha.as_str()) {
                                // Bytes changed during the retry window: active partial write in progress.
                                return Err(McadError::Format {
                                    path: path.clone(),
                                    message: parse_err.to_string(),
                                });
                            }
                            warnings.push(McadWarning {
                                kind: McadWarningKind::Unsupported3dModelFormat,
                                board_id: None,
                                designator: None,
                                path: Some(lib_path.clone()),
                                message: format!(
                                    "unparseable .PcbLib library {lib_path}: {parse_err}"
                                ),
                            });
                            failed_libs.push(FailedPcbLib {
                                lib_path: lib_path.clone(),
                                lib_name: lib_name.clone(),
                                project_listed,
                            });
                        }
                    }
                }
                Err(io_err) => {
                    if attempt == 0 {
                        continue;
                    }
                    // Route transient Windows sharing / lock violations (`32` / `33`) through the watcher retry loop.
                    if matches!(io_err.raw_os_error(), Some(32 | 33)) {
                        return Err(McadError::Io {
                            path: path.clone(),
                            message: io_err.to_string(),
                        });
                    }
                    watched.insert(
                        path.clone(),
                        FileState {
                            stat: None,
                            sha256: None,
                        },
                    );
                    warnings.push(McadWarning {
                        kind: McadWarningKind::Missing3dModel,
                        board_id: None,
                        designator: None,
                        path: Some(lib_path.clone()),
                        message: format!("unreadable .PcbLib library {lib_path}: {io_err}"),
                    });
                    failed_libs.push(FailedPcbLib {
                        lib_path: lib_path.clone(),
                        lib_name: lib_name.clone(),
                        project_listed,
                    });
                }
            }
        }

        let Some(fps) = parsed_fps else {
            continue;
        };
        for fp in fps {
            if map
                .get(&fp.name)
                .is_some_and(|existing| !existing.fp.board.bodies().is_empty())
            {
                continue;
            }
            let placed = fp.placed(&lib_path);
            let mut embedded = BTreeMap::new();
            let mut steps = BTreeMap::new();
            for em in fp.board.embedded_models() {
                if let Some(raw) =
                    tr_io_refeda::pcblib::footprint_model_raw(&placed.records, &em.id)
                {
                    if let Ok(step_text) = embedded_step(&raw) {
                        if let Ok(step) = parse_step(&step_text) {
                            if !step.entities.is_empty() {
                                let sha = sha256_hex(step_text.as_bytes());
                                let bbox =
                                    step_file_bbox_mm(&step).unwrap_or(DEFAULT_PLACEHOLDER_BBOX_MM);
                                let src = if em.name.is_empty() {
                                    format!("{lib_path}#{}", fp.name)
                                } else {
                                    format!("{lib_path}#{}", em.name)
                                };
                                embedded.insert(em.id.clone(), (src, sha, bbox));
                                steps.insert(em.id.clone(), step);
                            }
                        }
                    }
                }
            }
            map.insert(
                fp.name.clone(),
                LoadedLibFootprint {
                    lib_path: lib_path.clone(),
                    fp,
                    embedded,
                    steps,
                },
            );
        }
    }
    Ok(LoadedPcbLibs {
        footprints: map,
        failed: failed_libs,
        project_listed_count,
        warnings,
    })
}

pub(crate) fn file_stat(path: &Path) -> Result<Option<(u128, u64)>, McadError> {
    match std::fs::metadata(path) {
        Ok(meta) => {
            if !meta.is_file() {
                return Ok(None);
            }
            let mtime_ns = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            Ok(Some((mtime_ns, meta.len())))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(McadError::Io {
            path: path.to_path_buf(),
            message: e.to_string(),
        }),
    }
}

pub(crate) fn file_sha256(path: &Path) -> Result<Option<String>, McadError> {
    match std::fs::metadata(path) {
        Ok(meta) if !meta.is_file() => return Ok(None),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        _ => {}
    }
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(sha256_hex(&bytes))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(McadError::Io {
            path: path.to_path_buf(),
            message: e.to_string(),
        }),
    }
}

/// Read `path` once and record its `(mtime_ns, len)` and `sha256` in `watched` from those
/// exact bytes (`tracetium#18-r1-2`, `tracetium#18-r2-1`). Always inserts an entry into
/// `watched` (with `sha256: None` on I/O failure) so the path remains in the watch set.
fn read_watched_bytes(
    path: &Path,
    watched: &mut BTreeMap<PathBuf, FileState>,
) -> Result<Vec<u8>, McadError> {
    watched.entry(path.to_path_buf()).or_insert(FileState {
        stat: None,
        sha256: None,
    });
    let stat = file_stat(path)?;
    let bytes = std::fs::read(path).map_err(|e| McadError::Io {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;
    let sha256 = Some(sha256_hex(&bytes));
    watched.insert(path.to_path_buf(), FileState { stat, sha256 });
    Ok(bytes)
}

/// Read an optional watched file (e.g. an external KiCad 3D model that may not exist on disk)
/// and record its [`FileState`] in `watched` (`tracetium#18-r1-2`).
fn read_optional_watched_bytes(
    path: &Path,
    watched: &mut BTreeMap<PathBuf, FileState>,
) -> Option<Vec<u8>> {
    let stat = file_stat(path).ok().flatten();
    match std::fs::read(path) {
        Ok(bytes) => {
            let sha256 = Some(sha256_hex(&bytes));
            watched.insert(path.to_path_buf(), FileState { stat, sha256 });
            Some(bytes)
        }
        Err(_) => {
            watched.insert(
                path.to_path_buf(),
                FileState {
                    stat: None,
                    sha256: None,
                },
            );
            None
        }
    }
}

/// Verify that every watched file on disk still has the exact content SHA-256 that was
/// recorded when its bytes were read for parsing (`tracetium#18-r1-2`).
pub(crate) fn verify_file_states(files: &BTreeMap<PathBuf, FileState>) -> bool {
    for (path, recorded) in files {
        let Ok(now_sha) = file_sha256(path) else {
            return false;
        };
        if now_sha != recorded.sha256 {
            return false;
        }
    }
    true
}

fn compute_combined_sha256(
    watched: &BTreeMap<PathBuf, FileState>,
    boards: &[McadBoardEntry],
    harness_3d: &[HarnessSegment3d],
) -> String {
    let mut h = Sha256::new();
    for (p, state) in watched {
        h.update(p.to_string_lossy().replace('\\', "/").as_bytes());
        h.update(b"\0");
        match &state.sha256 {
            Some(sha) => {
                h.update(sha.as_bytes());
            }
            None => {
                h.update(b"MISSING");
            }
        }
        h.update(b"\0");
    }
    for b in boards {
        h.update(b.board_id.as_bytes());
        for row in &b.transform_4x4 {
            for &v in row {
                let bits = if v == 0.0 { 0u64 } else { v.to_bits() };
                h.update(bits.to_le_bytes());
            }
        }
    }
    if !harness_3d.is_empty() {
        if let Ok(json) = serde_json::to_vec(harness_3d) {
            h.update(&json);
        }
    }
    let digest = h.finalize();
    let mut s = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed_lib(path: &str, name: &str, project_listed: bool) -> FailedPcbLib {
        FailedPcbLib {
            lib_path: path.to_string(),
            lib_name: name.to_string(),
            project_listed,
        }
    }

    #[test]
    fn explicit_library_matches_exact_name_and_path_separator_without_substring_collision() {
        let failed = vec![
            failed_lib("/proj/MyOld.PcbLib", "MyOld.PcbLib", false),
            failed_lib("/proj/libs/Old.PcbLib", "Old.PcbLib", false),
        ];

        assert_eq!(
            match_failed_pcblib_inputs("R0603", true, Some(r"libs\Old.PcbLib"), &failed, 0),
            Some(FailedLibMatch::Named(&failed[1]))
        );
        assert_eq!(
            match_failed_pcblib_inputs("R0603", true, Some("Old.PcbLib"), &failed, 0),
            Some(FailedLibMatch::Named(&failed[1]))
        );
    }

    #[test]
    fn explicit_absolute_library_path_matches_failed_library_by_file_name() {
        let failed = vec![
            failed_lib("/proj/MyFoo.PcbLib", "MyFoo.PcbLib", false),
            failed_lib("/proj/Foo.PcbLib", "Foo.PcbLib", false),
        ];

        assert_eq!(
            match_failed_pcblib_inputs("R0603", true, Some(r"C:\Old\Foo.PcbLib"), &failed, 0),
            Some(FailedLibMatch::Named(&failed[1]))
        );
    }

    #[test]
    fn explicit_non_matching_library_never_falls_back_to_other_failed_library() {
        let failed = vec![
            failed_lib("/proj/MyOld.PcbLib", "MyOld.PcbLib", true),
            failed_lib("/proj/Other.PcbLib", "Other.PcbLib", true),
        ];

        assert_eq!(
            match_failed_pcblib_inputs("R0603", true, Some("Old.PcbLib"), &failed, 2),
            None
        );
    }

    #[test]
    fn implicit_lookup_names_sole_failed_project_listed_library() {
        let failed = vec![
            failed_lib("/proj/Sibling.PcbLib", "Sibling.PcbLib", false),
            failed_lib("/proj/Sample.PcbLib", "Sample.PcbLib", true),
        ];

        assert_eq!(
            match_failed_pcblib_inputs("R0603", true, None, &failed, 1),
            Some(FailedLibMatch::Named(&failed[1]))
        );
    }

    #[test]
    fn implicit_lookup_returns_unavailable_when_multiple_project_libraries_exist() {
        let failed = vec![failed_lib("/proj/Sample.PcbLib", "Sample.PcbLib", true)];
        assert_eq!(
            match_failed_pcblib_inputs("R0603", true, None, &failed, 2),
            Some(FailedLibMatch::Unavailable)
        );

        let two_failed = vec![
            failed_lib("/proj/Sample.PcbLib", "Sample.PcbLib", true),
            failed_lib("/proj/Missing.PcbLib", "Missing.PcbLib", true),
        ];
        assert_eq!(
            match_failed_pcblib_inputs("R0603", true, None, &two_failed, 2),
            Some(FailedLibMatch::Unavailable)
        );
    }

    #[test]
    fn implicit_lookup_ignores_failed_sibling_libraries() {
        let failed = vec![failed_lib("/proj/Old.PcbLib", "Old.PcbLib", false)];
        assert_eq!(
            match_failed_pcblib_inputs("R0603", true, None, &failed, 1),
            None
        );
        assert_eq!(
            match_failed_pcblib_inputs("R0603", true, None, &failed, 0),
            None
        );
    }

    #[test]
    fn non_bom_or_empty_footprint_never_matches_failed_library() {
        let failed = vec![failed_lib("/proj/Sample.PcbLib", "Sample.PcbLib", true)];
        assert_eq!(match_failed_pcblib_inputs("", true, None, &failed, 1), None);
        assert_eq!(
            match_failed_pcblib_inputs("R0603", false, Some("Sample.PcbLib"), &failed, 1),
            None
        );
    }
}
