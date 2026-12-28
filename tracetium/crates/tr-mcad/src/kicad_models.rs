//! The 3D models of a KiCad board: which file every footprint names, where that file is on this computer and how
//! the model stands on the board.
//!
//! A `.kicad_pcb` holds no 3D data, only `(model "<path>" (offset …) (scale …) (rotate …))` per footprint. The path
//! mostly starts with a variable (`${KICAD8_3DMODEL_DIR}`) that KiCad fills in itself, so it is looked up in the
//! environment, then in KiCad's own settings, then in the folder a KiCad installation keeps its models in.
//!
//! The placement was measured with `kicad-cli pcb export step` (tests/kicad_placement.rs).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use tr_io_kicad::pcb_read::{BoardFile, Link};
use tr_io_kicad::sexpr::Node;
use tr_model::units::mm;
use tr_model::{
    Board, BoardBuilder, BodyModel, Component, ComponentBody, ComponentId, Contour, Layer, Point,
    Side,
};

/// Farthest model offset taken from a file (mm): beyond it the value is damage, not a placement.
const MAX_OFFSET_MM: f64 = 5_000.0;

/// One `(model …)` list of a footprint, as written.
#[derive(Clone, Debug, PartialEq)]
pub struct FootprintModel {
    /// The path with its variables not replaced.
    pub path: String,
    pub offset_mm: [f64; 3],
    pub scale: [f64; 3],
    pub rotate_deg: [f64; 3],
}

impl FootprintModel {
    /// Reads a `(model …)` list; `None` for a hidden model or one without a path.
    fn read(node: &Node, src: &str) -> Option<FootprintModel> {
        let hidden = node.has_flag(src, "hide")
            || node
                .child(src, "hide")
                .is_some_and(|h| h.arg(src, 0).as_deref() != Some("no"));
        if hidden {
            return None;
        }
        let path = node.arg(src, 0)?.into_owned();
        Some(FootprintModel {
            path,
            // `at` is the older spelling of the offset, in inches
            offset_mm: xyz(node, src, "offset")
                .or_else(|| Some(xyz(node, src, "at")?.map(|v| v * 25.4)))
                .unwrap_or([0.0; 3]),
            scale: xyz(node, src, "scale").unwrap_or([1.0; 3]),
            rotate_deg: xyz(node, src, "rotate").unwrap_or([0.0; 3]),
        })
    }

    /// Is the model used in its own size?
    pub fn unit_scale(&self) -> bool {
        self.scale.iter().all(|s| (s - 1.0).abs() <= 1e-6)
    }

    /// Are the numbers of the list usable for a placement?
    fn placeable(&self) -> bool {
        self.offset_mm
            .iter()
            .all(|v| v.is_finite() && v.abs() <= MAX_OFFSET_MM)
            && self.rotate_deg.iter().all(|v| v.is_finite())
            && self
                .scale
                .iter()
                .all(|v| v.is_finite() && *v > 0.0 && *v <= 1e6)
    }

    /// The 3D body this model is on `comp`, at the component's present place; `None` when its numbers are damaged.
    /// KiCad stands a model `T(offset) · Rz(−z) · Ry(−y) · Rx(−x)` in the frame of the footprint.
    pub fn body(&self, comp: &Component, model_id: String) -> Option<ComponentBody> {
        if !self.placeable() {
            return None;
        }
        let [ox, oy, oz] = self.offset_mm.map(mm);
        let [rx, ry, rz] = self.rotate_deg;
        // a bottom part is Rz(θ) · Rx(180°) = Rx(180°) · Rz(−θ); the body's own frame starts with that Rx(180°)
        let (offset, turn, layer) = match comp.side {
            Side::Top => (Point::new(ox, oy), comp.rotation, Layer::Mechanical(13)),
            Side::Bottom => (Point::new(ox, -oy), -comp.rotation, Layer::Mechanical(14)),
        };
        let at = offset.rotated(Point::ORIGIN, comp.rotation);
        Some(ComponentBody {
            id: tr_model::BodyId(0),
            component: Some(comp.id),
            layer,
            side: comp.side,
            model: BodyModel::Step { model_id },
            position: Point::new(comp.position.x + at.x, comp.position.y + at.y),
            rotation: [-rx, -ry, turn - rz],
            dz: oz,
            outline: Contour::default(),
            standoff: 0,
            overall: 0,
        })
    }
}

fn xyz(node: &Node, src: &str, name: &str) -> Option<[f64; 3]> {
    let c = node.child(src, name)?;
    let v = c.child(src, "xyz").unwrap_or(c);
    let n = |i| v.arg(src, i).and_then(|t| tr_io_kicad::num::decimal(&t));
    Some([n(0)?, n(1)?, n(2)?])
}

/// The models of every footprint of `file`, by component. A component made after the file was read has none.
pub fn footprint_models(file: &BoardFile) -> BTreeMap<ComponentId, Vec<FootprintModel>> {
    let src = file.doc.src();
    let mut out = BTreeMap::new();
    let Some(root) = file.doc.root() else {
        return out;
    };
    for (id, link) in &file.links {
        let Link::Root(i) = link else { continue };
        let Some(fp) = root.items().get(*i as usize) else {
            continue;
        };
        if !fp.is(src, "footprint") {
            continue;
        }
        let models: Vec<_> = fp
            .children(src, "model")
            .filter_map(|m| FootprintModel::read(m, src))
            .collect();
        out.insert(ComponentId(id.0), models);
    }
    out
}

/// Why a model file cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unusable {
    /// These variables have no value on this computer.
    Unset(Vec<String>),
    /// No file at this place.
    Missing(PathBuf),
    /// The file is there but it is no STEP file, and no STEP file of the same name lies beside it.
    NotStep(PathBuf),
    /// The model is stored inside the board file.
    InBoardFile,
    /// The offset, rotation or scale of the model is damaged.
    BadNumbers,
}

impl std::fmt::Display for Unusable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unusable::Unset(names) => {
                let names: Vec<String> = names.iter().map(|n| format!("${{{n}}}")).collect();
                write!(
                    f,
                    "the folder {} is not known on this computer",
                    names.join(", ")
                )
            }
            Unusable::Missing(p) => write!(f, "not found: {}", p.display()),
            Unusable::NotStep(p) => write!(
                f,
                "not a STEP file, and no STEP file of the same name beside it: {}",
                p.display()
            ),
            Unusable::InBoardFile => write!(
                f,
                "the model is stored inside the board file, that is not read yet"
            ),
            Unusable::BadNumbers => {
                write!(f, "the offset, rotation or scale of the model is damaged")
            }
        }
    }
}

/// What a KiCad installation of this computer says about its folders.
#[derive(Clone, Debug, Default)]
pub struct KicadFolders {
    /// Path variables set in KiCad (Preferences › Configure Paths), of the newest version that sets each.
    pub vars: BTreeMap<String, String>,
    /// The folder with the 3D models of the newest installation.
    pub models: Option<PathBuf>,
}

impl KicadFolders {
    /// Looks at the places KiCad uses on this system. Only reads.
    pub fn of_this_computer() -> KicadFolders {
        let env = |n: &str| std::env::var_os(n).map(PathBuf::from);
        let mut settings: Vec<PathBuf> = Vec::new();
        let mut installs: Vec<PathBuf> = Vec::new();
        if cfg!(windows) {
            settings.extend(env("APPDATA").map(|p| p.join("kicad")));
            let roots = [
                env("ProgramFiles"),
                env("LOCALAPPDATA").map(|p| p.join("Programs")),
            ];
            for root in roots.into_iter().flatten() {
                let versions = by_version(&root.join("KiCad"));
                installs.extend(versions.iter().map(|v| v.join("share/kicad/3dmodels")));
            }
        } else if cfg!(target_os = "macos") {
            settings.extend(env("HOME").map(|p| p.join("Library/Preferences/kicad")));
            installs.push("/Applications/KiCad/KiCad.app/Contents/SharedSupport/3dmodels".into());
        } else {
            settings.extend(
                env("XDG_CONFIG_HOME")
                    .or_else(|| env("HOME").map(|p| p.join(".config")))
                    .map(|p| p.join("kicad")),
            );
            installs.push("/usr/share/kicad/3dmodels".into());
            installs.push("/usr/local/share/kicad/3dmodels".into());
        }
        let mut out = KicadFolders::default();
        for dir in settings.iter().flat_map(|s| by_version(s)) {
            for (k, v) in configured_paths(&dir.join("kicad_common.json")) {
                out.vars.entry(k).or_insert(v);
            }
        }
        out.models = installs.into_iter().find(|p| p.is_dir());
        out
    }

    /// The folders of this computer a board may take its models from: those set in KiCad or in the environment, and the
    /// models of the installation.
    pub fn model_folders(&self, env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
        let named = (6..=30).map(|v| format!("KICAD{v}_3DMODEL_DIR"));
        let named = named.chain(["KISYS3DMOD".to_string()]);
        let mut v: Vec<PathBuf> = named.filter_map(|n| env(&n)).map(PathBuf::from).collect();
        v.extend(self.vars.values().map(PathBuf::from));
        v.extend(self.models.clone());
        v.retain(|p| p.is_absolute());
        v
    }

    /// The value of the path variable `name`: the environment first, as in KiCad.
    fn value(&self, name: &str, env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
        let known = |n: &str| env(n).or_else(|| self.vars.get(n).cloned());
        if let Some(v) = known(name) {
            return Some(v);
        }
        if !is_model_folder(name) {
            return None;
        }
        // a board names the variable of the version it was drawn in; the models of any other version do as well
        (6..=30)
            .rev()
            .find_map(|v| known(&format!("KICAD{v}_3DMODEL_DIR")))
            .or_else(|| known("KISYS3DMOD"))
            .or_else(|| Some(self.models.as_ref()?.to_string_lossy().into_owned()))
    }
}

/// Is `name` KiCad's variable for the folder of its 3D models, of any version?
fn is_model_folder(name: &str) -> bool {
    name == "KISYS3DMOD"
        || name
            .strip_prefix("KICAD")
            .and_then(|r| r.strip_suffix("_3DMODEL_DIR"))
            .is_some_and(|v| v.chars().all(|c| c.is_ascii_digit()))
}

/// The folders `<dir>/<version>`, the newest version first.
fn by_version(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<(Vec<u32>, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let parts: Option<Vec<u32>> = name.split('.').map(|p| p.parse().ok()).collect();
            Some((parts?, e.path()))
        })
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v.into_iter().map(|(_, p)| p).collect()
}

/// The path variables of one KiCad settings file; none when there is no such file or it holds none.
fn configured_paths(file: &Path) -> Vec<(String, String)> {
    let Some(json) = std::fs::read(file)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
    else {
        return Vec::new();
    };
    json["environment"]["vars"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
        .filter(|(_, v)| !v.is_empty())
        .collect()
}

/// Every place the model `path` of a board in `project_dir` may be read from, the best first: beside a model for the
/// screen only (`.wrl`) KiCad's libraries keep the same part as a STEP file.
pub fn candidates(
    path: &str,
    project_dir: &Path,
    folders: &KicadFolders,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Vec<PathBuf>, Unusable> {
    if path.starts_with("kicad-embed:") {
        return Err(Unusable::InBoardFile);
    }
    let value = |name: &str| folders.value(name, env);
    let p = tr_io_kicad::libtable::expand(path, project_dir, &value).map_err(Unusable::Unset)?;
    let p = if cfg!(windows) {
        PathBuf::from(p.replace('/', "\\"))
    } else {
        // a board drawn on Windows can hold its separators
        PathBuf::from(p.replace('\\', "/"))
    };
    let mut places = vec![project_dir.join(&p)]; // an absolute path stays as it is
    if p.is_relative() {
        // old boards name a model by its place in KiCad's own model folder
        places.extend(value("KISYS3DMOD").map(|dir| Path::new(&dir).join(&p)));
    }
    if is_step(&p) {
        return Ok(places);
    }
    let mut v: Vec<PathBuf> = Vec::new();
    for p in &places {
        v.extend(["step", "stp", "STEP", "STP"].map(|e| p.with_extension(e)));
    }
    v.extend(places);
    Ok(v)
}

fn is_step(p: &Path) -> bool {
    p.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("step") || e.eq_ignore_ascii_case("stp"))
}

/// The STEP file for the model `path` of a board in `project_dir`.
pub fn find(
    path: &str,
    project_dir: &Path,
    folders: &KicadFolders,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<PathBuf, Unusable> {
    let all = candidates(path, project_dir, folders, env)?;
    match all.iter().find(|p| p.is_file()) {
        Some(p) if is_step(p) => Ok(p.clone()),
        Some(p) => Err(Unusable::NotStep(p.clone())),
        None => Err(Unusable::Missing(
            all.into_iter().next_back().unwrap_or_default(),
        )),
    }
}

/// A model file of a board and the size it is used in.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelFile {
    pub path: PathBuf,
    /// Factors along the model's own axes, `[1, 1, 1]` for almost every part.
    pub scale: [f64; 3],
}

/// A model that is not shown: whose it is, what the board file names, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingModel {
    pub designator: String,
    pub path: String,
    pub why: Unusable,
}

/// A board together with the 3D bodies its component models make.
pub struct BoardWithModels {
    /// The board with one STEP body per model. For showing and exporting only: the bodies are not in the board
    /// file, so this board must never reach the editor or the writer.
    pub board: Board,
    /// The model files by the `model_id` of those bodies.
    pub files: BTreeMap<String, ModelFile>,
    pub missing: Vec<MissingModel>,
}

/// `board` with a 3D body for every model in `models`; `project_dir` is the folder `${KIPRJMOD}` stands for.
/// Components are taken where they are in `board` now, not where they are in the file.
pub fn board_with_models(
    board: &Board,
    models: &BTreeMap<ComponentId, Vec<FootprintModel>>,
    project_dir: &Path,
    folders: &KicadFolders,
    env: &dyn Fn(&str) -> Option<String>,
) -> BoardWithModels {
    let mut found: BTreeMap<&str, Result<PathBuf, Unusable>> = BTreeMap::new();
    let mut files = BTreeMap::new();
    let mut missing = Vec::new();
    let mut b = BoardBuilder::from_board(board.clone());
    for comp in board.components().iter() {
        for m in models.get(&comp.id).into_iter().flatten() {
            let file = found
                .entry(m.path.as_str())
                .or_insert_with(|| find(&m.path, project_dir, folders, env))
                .clone();
            let placed = file.and_then(|path| {
                let mut id = format!("kicad:{}", path.display());
                if !m.unit_scale() {
                    id.push_str(&format!(" × {:?}", m.scale));
                }
                let body = m.body(comp, id.clone()).ok_or(Unusable::BadNumbers)?;
                let scale = if m.unit_scale() { [1.0; 3] } else { m.scale };
                files.entry(id).or_insert(ModelFile { path, scale });
                Ok(body)
            });
            match placed {
                Ok(x) => {
                    b.add_body(
                        x.component,
                        x.layer,
                        x.side,
                        x.model,
                        x.position,
                        x.rotation,
                        x.dz,
                    );
                }
                Err(why) => missing.push(MissingModel {
                    designator: comp.designator.clone(),
                    path: m.path.clone(),
                    why,
                }),
            }
        }
    }
    BoardWithModels {
        board: b.build(),
        files,
        missing,
    }
}
