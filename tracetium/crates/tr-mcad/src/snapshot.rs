//! Bounded, serialisable MCAD assembly snapshot and on-demand STEP export.
//!
//! Placed parts carry only a lightweight [`McadModelRef`] (`model_id`,
//! `source_path`, `sha256`, `transform_4x4`, `bbox_mm`) and never inline 3D
//! solids or triangle meshes. Missing or unresolved
//! external 3D models emit a visible placeholder box (`unsupported: 3d-model
//! <path>`) and an [`McadWarning`] (never silent).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use tr_3d::assembly::BoardSpec;
use tr_3d::brep::{Profile, Seg};
use tr_3d::geom::{v3, Transform};
use tr_3d::p21::StepFile;

/// Row-major 4×4 rigid transform matrix in millimetres (`[r00, r01, r02, tx;
/// r10, r11, r12, ty; r20, r21, r22, tz; 0, 0, 0, 1]`).
pub type Transform4x4 = [[f64; 4]; 4];

/// Identity 4×4 rigid transform matrix.
pub const IDENTITY_4X4: Transform4x4 = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// Default local bounding box `[min_x, min_y, min_z, max_x, max_y, max_z]` (mm)
/// of a visible placeholder box when a referenced 3D model is missing.
pub const DEFAULT_PLACEHOLDER_BBOX_MM: [f64; 6] = [-0.5, -0.5, 0.0, 0.5, 0.5, 1.0];

/// Convert a [`tr_3d::geom::Transform`] to a row-major 4×4 matrix in mm.
pub fn transform_from_3d(t: &Transform) -> Transform4x4 {
    let clean = |v: f64| if v == 0.0 { 0.0 } else { v };
    [
        [
            clean(t.r[0][0]),
            clean(t.r[0][1]),
            clean(t.r[0][2]),
            clean(t.t.x),
        ],
        [
            clean(t.r[1][0]),
            clean(t.r[1][1]),
            clean(t.r[1][2]),
            clean(t.t.y),
        ],
        [
            clean(t.r[2][0]),
            clean(t.r[2][1]),
            clean(t.r[2][2]),
            clean(t.t.z),
        ],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// Convert a row-major 4×4 matrix in mm back to a [`tr_3d::geom::Transform`].
pub fn transform_to_3d(m: &Transform4x4) -> Transform {
    Transform {
        r: [
            [m[0][0], m[0][1], m[0][2]],
            [m[1][0], m[1][1], m[1][2]],
            [m[2][0], m[2][1], m[2][2]],
        ],
        t: v3(m[0][3], m[1][3], m[2][3]),
    }
}

/// Lowercase hex SHA-256 digest of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    let d = h.finalize();
    let mut s = String::with_capacity(64);
    for b in d {
        use std::fmt::Write as _;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

/// Assembly-level MCAD snapshot of a single-board project or multi-board assembly.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct McadSnapshot {
    /// Assembly / project display name.
    pub name: String,
    /// Combined SHA-256 fingerprint over all watched project, board, and 3D model files.
    pub content_sha256: String,
    /// Boards in deterministic order (1 identity entry for a single board; N entries
    /// with distinct `transform_4x4` for a multi-board assembly).
    pub boards: Vec<McadBoardEntry>,
    /// 3D harness bundle/wire segments connecting boards in assembly coordinates (mm).
    pub harness_3d: Vec<HarnessSegment3d>,
    /// Assembly- and project-level warnings (e.g. missing/unparseable `.PcbLib` libraries,
    /// watcher retry exhaustion).
    pub warnings: Vec<McadWarning>,
}

/// One board occurrence in an [`McadSnapshot`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct McadBoardEntry {
    /// Stable board identifier (`brd_...` or single-board designator/stem).
    pub board_id: String,
    /// Path to the board file (`.PcbDoc` or `.kicad_pcb`).
    pub source_path: String,
    /// SHA-256 digest of the board file bytes on disk.
    pub source_sha256: String,
    /// Board-to-assembly rigid 4×4 transform in mm (`IDENTITY_4X4` for a single board).
    pub transform_4x4: Transform4x4,
    /// Extruded board substrate geometry (outline, cutouts, holes, slots, thickness_mm).
    pub board_spec: McadBoardSpec,
    /// Placed components and 3D bodies on the board.
    pub parts: Vec<McadPlacedPart>,
    /// Diagnostics emitted while building this board's snapshot (missing 3D models, overlapping drills, etc.).
    pub warnings: Vec<McadWarning>,
}

/// Serialisable board substrate specification in millimetres (mirrors [`tr_3d::assembly::BoardSpec`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct McadBoardSpec {
    pub name: String,
    pub outline: McadProfile,
    pub cutouts: Vec<McadCutout>,
    pub holes: Vec<McadHole>,
    pub slots: Vec<McadSlot>,
    pub thickness_mm: f64,
    /// Axis-aligned bounding box `[min_x, min_y, min_z, max_x, max_y, max_z]` in board frame (mm).
    pub bbox_mm: [f64; 6],
}

impl McadBoardSpec {
    /// Build a serialisable [`McadBoardSpec`] from a [`tr_3d::assembly::BoardSpec`].
    pub fn from_board_spec(spec: &BoardSpec) -> Self {
        let outline = McadProfile::from_profile(&spec.outline);
        let cutouts = spec
            .cutouts
            .iter()
            .map(|c| McadCutout {
                profile: McadProfile::from_profile(c),
            })
            .collect();
        let holes = spec
            .holes
            .iter()
            .map(|&(x, y, d)| McadHole {
                x_mm: x,
                y_mm: y,
                diameter_mm: d,
            })
            .collect();
        let slots = spec
            .slots
            .iter()
            .map(|&(x1, y1, x2, y2, w)| McadSlot {
                x1_mm: x1,
                y1_mm: y1,
                x2_mm: x2,
                y2_mm: y2,
                width_mm: w,
            })
            .collect();
        let bbox_mm = profile_bbox_mm(&spec.outline, spec.thickness);
        McadBoardSpec {
            name: spec.name.clone(),
            outline,
            cutouts,
            holes,
            slots,
            thickness_mm: spec.thickness,
            bbox_mm,
        }
    }

    /// Reconstruct a [`tr_3d::assembly::BoardSpec`] for STEP B-rep export.
    pub fn to_board_spec(&self) -> BoardSpec {
        BoardSpec {
            name: self.name.clone(),
            outline: self.outline.to_profile(),
            cutouts: self
                .cutouts
                .iter()
                .map(|c| c.profile.to_profile())
                .collect(),
            holes: self
                .holes
                .iter()
                .map(|h| (h.x_mm, h.y_mm, h.diameter_mm))
                .collect(),
            slots: self
                .slots
                .iter()
                .map(|s| (s.x1_mm, s.y1_mm, s.x2_mm, s.y2_mm, s.width_mm))
                .collect(),
            thickness: self.thickness_mm,
            color: Some([0.05, 0.35, 0.10]),
        }
    }
}

fn profile_bbox_mm(profile: &Profile, thickness_mm: f64) -> [f64; 6] {
    if profile.is_empty() {
        return [0.0, 0.0, 0.0, 0.0, 0.0, thickness_mm.max(0.0)];
    }
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for seg in profile {
        match *seg {
            Seg::Line { start } => {
                min_x = min_x.min(start[0]);
                min_y = min_y.min(start[1]);
                max_x = max_x.max(start[0]);
                max_y = max_y.max(start[1]);
            }
            Seg::Arc { start, center, .. } => {
                let r = ((start[0] - center[0]).powi(2) + (start[1] - center[1]).powi(2)).sqrt();
                min_x = min_x.min(center[0] - r);
                min_y = min_y.min(center[1] - r);
                max_x = max_x.max(center[0] + r);
                max_y = max_y.max(center[1] + r);
            }
        }
    }
    [min_x, min_y, 0.0, max_x, max_y, thickness_mm.max(0.0)]
}

/// Closed 2D contour profile in millimetres.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct McadProfile {
    pub segments: Vec<McadProfileSeg>,
}

impl McadProfile {
    pub fn from_profile(p: &Profile) -> Self {
        McadProfile {
            segments: p
                .iter()
                .map(|s| match *s {
                    Seg::Line { start } => McadProfileSeg::Line { start_mm: start },
                    Seg::Arc { start, center, ccw } => McadProfileSeg::Arc {
                        start_mm: start,
                        center_mm: center,
                        ccw,
                    },
                })
                .collect(),
        }
    }

    pub fn to_profile(&self) -> Profile {
        self.segments
            .iter()
            .map(|s| match *s {
                McadProfileSeg::Line { start_mm } => Seg::Line { start: start_mm },
                McadProfileSeg::Arc {
                    start_mm,
                    center_mm,
                    ccw,
                } => Seg::Arc {
                    start: start_mm,
                    center: center_mm,
                    ccw,
                },
            })
            .collect()
    }
}

/// Segment of an [`McadProfile`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McadProfileSeg {
    Line {
        start_mm: [f64; 2],
    },
    Arc {
        start_mm: [f64; 2],
        center_mm: [f64; 2],
        ccw: bool,
    },
}

/// Milled board cutout loop in millimetres.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct McadCutout {
    pub profile: McadProfile,
}

/// Round drilled through-hole in millimetres.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct McadHole {
    pub x_mm: f64,
    pub y_mm: f64,
    pub diameter_mm: f64,
}

/// Oblong (routed) through-slot in millimetres.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct McadSlot {
    pub x1_mm: f64,
    pub y1_mm: f64,
    pub x2_mm: f64,
    pub y2_mm: f64,
    pub width_mm: f64,
}

/// Board side of a placed part.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McadSide {
    Top,
    Bottom,
}

impl From<tr_model::Side> for McadSide {
    fn from(s: tr_model::Side) -> Self {
        match s {
            tr_model::Side::Top => McadSide::Top,
            tr_model::Side::Bottom => McadSide::Bottom,
        }
    }
}

/// One placed component on a board, carrying its 2D placement and lightweight 3D [`McadModelRef`]s.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct McadPlacedPart {
    pub designator: String,
    pub footprint: String,
    pub side: McadSide,
    pub position_mm: [f64; 2],
    pub rotation_deg: f64,
    pub height_mm: f64,
    /// Lightweight 3D model references (never inlines 3D solids or triangle meshes).
    pub models: Vec<McadModelRef>,
}

/// Provenance and resolution state of a 3D model reference.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum McadModelKind {
    /// Embedded STEP model inside a RefEDA `.PcbDoc` / `.PcbLib`.
    EmbeddedStep,
    /// Extruded 2D body outline between `standoff` and `overall` height.
    ExtrudedBody,
    /// External 3D model file on disk (e.g. KiCad `.step` / `.stp`).
    ExternalStep,
    /// Visible placeholder box for an unsupported, missing, or unresolved 3D model.
    Placeholder {
        /// Exact visible placeholder label (`unsupported: 3d-model <path>`).
        label: String,
    },
}

/// Lightweight 3D model reference on a placed component.
///
/// Carries only metadata (`model_id`, `source_path`, `sha256`, `transform_4x4`,
/// `bbox_mm`, `kind`) and never inlines STEP text, B-rep entities, or meshes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct McadModelRef {
    /// Stable model identifier (embedded GUID, content SHA-256, `extruded-body-<id>`, or `placeholder:...`).
    pub model_id: String,
    /// Relative or resolved source path / stream identifier of the 3D model.
    pub source_path: String,
    /// SHA-256 digest of the model geometry (or of the placeholder descriptor when missing).
    pub sha256: String,
    /// Model-to-board rigid 4×4 transform in millimetres (board bottom face at z = 0, top face at z = `thickness_mm`).
    pub transform_4x4: Transform4x4,
    /// Axis-aligned bounding box `[min_x, min_y, min_z, max_x, max_y, max_z]` in the model's local frame (mm).
    pub bbox_mm: [f64; 6],
    /// Model kind (embedded STEP, extruded body, external STEP, or visible placeholder).
    pub kind: McadModelKind,
}

/// 3D harness segment (bundle or individual wire centerline + outer diameter in assembly mm).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HarnessSegment3d {
    pub segment_id: String,
    pub from_connector: Option<String>,
    pub to_connector: Option<String>,
    pub diameter_mm: f64,
    pub centerline_mm: Vec<[f64; 3]>,
}

/// Structured warning category emitted during snapshot construction or file watching.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McadWarningKind {
    /// Referenced external or embedded 3D model is missing or unreadable (placeholder emitted).
    Missing3dModel,
    /// 3D model format is not STEP B-rep (e.g. `.wrl` VRML mesh; placeholder emitted).
    Unsupported3dModelFormat,
    /// Non-unit 3D model scale is not applied to rigid B-rep transforms.
    Unsupported3dModelScale,
    /// Extruded body has no valid outline or non-positive height.
    InvalidExtrudedBody,
    /// Drill/cutout geometry note from `tr_3d::from_model::board_spec`.
    BoardGeometry,
    /// A board of an assembly that cannot be read is not in the snapshot.
    UnreadableBoard,
    /// Watcher exhausted all 5 × 50 ms partial-write retries; last good snapshot kept.
    ParseRetryExhausted,
}

/// One diagnostic warning attached to a board or snapshot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct McadWarning {
    pub kind: McadWarningKind,
    pub board_id: Option<String>,
    pub designator: Option<String>,
    pub path: Option<String>,
    pub message: String,
}

/// Compute the local axis-aligned bounding box `[min_x, min_y, min_z, max_x, max_y, max_z]` (mm)
/// of a parsed [`StepFile`] from its `CARTESIAN_POINT` coordinates (scaled by the file's length unit).
pub fn step_file_bbox_mm(step: &StepFile) -> Option<[f64; 6]> {
    let unit = tr_3d::assembly::length_unit_mm(step).unwrap_or(1.0);
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut any = false;
    for r in step.entities.values() {
        if let Some(p) = r.part("CARTESIAN_POINT") {
            if let Some(coords) = p.params.get(1).and_then(|l| l.as_list()) {
                if coords.len() >= 3 {
                    for k in 0..3 {
                        if let Some(v) = coords[k].as_f64() {
                            let mm = v * unit;
                            if mm.is_finite() {
                                lo[k] = lo[k].min(mm);
                                hi[k] = hi[k].max(mm);
                                any = true;
                            }
                        }
                    }
                }
            }
        }
    }
    any.then_some([lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]])
}

/// `<kind>_<id>.step` with the characters every file system takes; two ids that read the same get different names.
fn step_file_name(kind: &str, id: &str, taken: &mut BTreeSet<String>) -> String {
    let safe: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let mut name = format!("{kind}_{safe}.step");
    let mut n = 1;
    while !taken.insert(name.to_ascii_lowercase()) {
        n += 1;
        name = format!("{kind}_{safe}~{n}.step");
    }
    name
}

/// The STEP files of a snapshot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExportedModels {
    /// The written files by `board:<board_id>` and `<model_id>`.
    pub files: BTreeMap<String, PathBuf>,
    /// Where a STEP file has less than the snapshot: an opening the board solid cannot have, a board without a usable
    /// outline.
    pub warnings: Vec<McadWarning>,
}

/// Export per-board STEP assemblies (and individual part/placeholder STEP files) on demand
/// into `models_dir` using `tr_3d`.
pub fn export_models_dir(
    snapshot: &McadSnapshot,
    step_cache: &BTreeMap<String, StepFile>,
    models_dir: &Path,
) -> Result<ExportedModels, String> {
    std::fs::create_dir_all(models_dir).map_err(|e| format!("{}: {e}", models_dir.display()))?;
    let mut out = ExportedModels::default();
    let mut taken = BTreeSet::new();
    for (id, step) in step_cache {
        let file_name = step_file_name("model", id, &mut taken);
        let path = models_dir.join(&file_name);
        let text = step.to_step();
        std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
        out.files.insert(id.clone(), path);
    }
    for board in &snapshot.boards {
        let spec = board.board_spec.to_board_spec();
        let mut pls = Vec::new();
        let mut local_models = step_cache.clone();
        for part in &board.parts {
            for m in &part.models {
                if !local_models.contains_key(&m.model_id) {
                    let b = m.bbox_mm;
                    let dx = (b[3] - b[0]).max(0.1);
                    let dy = (b[4] - b[1]).max(0.1);
                    let dz = (b[5] - b[2]).max(0.1);
                    local_models.insert(m.model_id.clone(), tr_3d::synth::box_part(dx, dy, dz));
                }
                let t = transform_to_3d(&m.transform_4x4);
                let model_offset =
                    Transform::translation(v3(0.0, 0.0, -spec.thickness)).then_after(&t);
                pls.push(tr_3d::assembly::Placement {
                    refdes: part.designator.clone(),
                    model: m.model_id.clone(),
                    x: 0.0,
                    y: 0.0,
                    rotation_deg: 0.0,
                    side: tr_3d::assembly::Side::Top,
                    model_offset,
                });
            }
        }
        let file_name = step_file_name("board", &board.board_id, &mut taken);
        let path = models_dir.join(&file_name);
        let mut warn = |message: String| {
            out.warnings.push(McadWarning {
                kind: McadWarningKind::BoardGeometry,
                board_id: Some(board.board_id.clone()),
                designator: None,
                path: Some(file_name.clone()),
                message,
            })
        };
        let step_text = match tr_3d::assembly::export_assembly(
            &spec,
            &local_models,
            &pls,
            &file_name,
            "2026-01-01T00:00:00",
        ) {
            Ok((text, report)) => {
                report.warnings.into_iter().for_each(&mut warn);
                text
            }
            Err(e) => {
                warn(format!("no STEP file of the board: {e}"));
                continue;
            }
        };
        std::fs::write(&path, step_text).map_err(|e| format!("{}: {e}", path.display()))?;
        out.files.insert(format!("board:{}", board.board_id), path);
    }
    Ok(out)
}
