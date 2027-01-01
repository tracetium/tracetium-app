//! Fabrication files as a set of layers – what a viewer of the files shows and what [`crate::fab`] builds its board
//! from. [`read_fab_set`] reads every file once and says what it is; the function of a file can be changed by hand
//! ([`FabSet::set_function`]) and the board built again ([`crate::fab::build_fab_board`]).
//!
//! What a file is comes from, in this order: its own `%TF.FileFunction`, the entry of the Gerber job file, its name
//! (the classic extensions, then the names our writer gives), or the user.
//!
//! Queries: the objects under a point ([`FabSet::query_at`]), the objects of a net, the gap between two objects, the
//! nearest centre, and the aperture and tool tables. All of it is pure data, safe to run on a worker thread.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::OnceLock;

use crate::fab::{obj_polys, pad_shape, polys_to_shapes, shapes_to_model, stroke};
use tr_geom::boolean;
use tr_geom::dist::{core_closest_points, core_distance, core_of, Core};
use tr_geom::shape::{Corner, Poly, Shape as Geo, DEFAULT_CHORD_TOL};
use tr_io_gerber::{
    read_excellon, read_gerber, Aperture, DrillFile, DrillHit, DrillTool, GObj, GShape, Image,
    Template,
};
use tr_model::{units, Contour, Coord, PadShape, PadShapeKind, Point, Rect, Shape, Side};

/// Chord tolerance the apertures of a file are read with (1 µm).
const TOL: Coord = units::UNITS_PER_UM;

/// Objects reaching farther than this from the origin (1 m) are not read: the area engine ends a little beyond it.
const REACH: Coord = 1_000 * units::UNITS_PER_MM;

/// Most copper layers the geometry of a board knows (one bit each). A higher number marks a damaged file.
pub(crate) const MAX_COPPER: u8 = 64;

/// Why a layer of negative polarity is not used.
pub(crate) const NEGATIVE: &str = "negative layer";

/// What a file of a fabrication set is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FabFunction {
    /// Copper layer, 0-based from the top.
    Copper(u8),
    /// The bottom copper layer, whatever the layer count is (classic extension `.gbl`).
    CopperBottom,
    /// Copper whose file function names no layer number.
    CopperUnnumbered,
    Mask(Side),
    Paste(Side),
    Silk(Side),
    Profile,
    /// A drill file; `span` = first and last copper layer, 1-based, when the file states it.
    Drill {
        plated: bool,
        span: Option<(u8, u8)>,
    },
    /// Drill or rout data in Gerber format.
    GerberDrill,
    DrillMap,
    Component,
    /// A known function the check has no use for.
    Other,
    /// Nothing says what the file is.
    Unknown,
}

impl FabFunction {
    /// From the fields of `.FileFunction` joined by `,`.
    fn from_attribute(f: &str) -> FabFunction {
        let p: Vec<&str> = f.split(',').collect();
        let side = if p.get(1) == Some(&"Bot") {
            Side::Bottom
        } else {
            Side::Top
        };
        match p[0] {
            "Copper" => p
                .get(1)
                .and_then(|l| l.strip_prefix('L'))
                .and_then(copper_number)
                .unwrap_or(FabFunction::CopperUnnumbered),
            "Soldermask" => FabFunction::Mask(side),
            "Legend" => FabFunction::Silk(side),
            "Paste" => FabFunction::Paste(side),
            "Profile" => FabFunction::Profile,
            "Plated" | "NonPlated" => FabFunction::GerberDrill,
            "Drillmap" => FabFunction::DrillMap,
            "Component" => FabFunction::Component,
            _ => FabFunction::Other,
        }
    }

    /// From the file name: a classic extension, else the names our own writer gives its `.gbr` files.
    fn from_name(name: &str) -> Option<FabFunction> {
        let path = Path::new(name);
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        let by_extension = match ext.as_str() {
            "gtl" => FabFunction::Copper(0),
            "gbl" => FabFunction::CopperBottom,
            "gts" => FabFunction::Mask(Side::Top),
            "gbs" => FabFunction::Mask(Side::Bottom),
            "gto" => FabFunction::Silk(Side::Top),
            "gbo" => FabFunction::Silk(Side::Bottom),
            "gtp" => FabFunction::Paste(Side::Top),
            "gbp" => FabFunction::Paste(Side::Bottom),
            "gko" | "gm1" => FabFunction::Profile,
            // drill drawing and drill guide of all layers
            "gd1" => FabFunction::Other,
            "gg1" => FabFunction::DrillMap,
            // inner signal layer n = copper index n
            e => match e.strip_prefix('g').and_then(|n| n.parse::<u8>().ok()) {
                Some(n) if n < MAX_COPPER => FabFunction::Copper(n),
                Some(_) => return None,
                None if e == "gbr" => return Self::from_stem(path),
                None => return None,
            },
        };
        Some(by_extension)
    }

    fn from_stem(path: &Path) -> Option<FabFunction> {
        let stem = path.file_stem()?.to_str()?.to_ascii_lowercase();
        if let Some(n) = stem.strip_prefix("copper_l") {
            return copper_number(n);
        }
        Some(match stem.as_str() {
            "mask_top" => FabFunction::Mask(Side::Top),
            "mask_bot" => FabFunction::Mask(Side::Bottom),
            "paste_top" => FabFunction::Paste(Side::Top),
            "paste_bot" => FabFunction::Paste(Side::Bottom),
            "silk_top" => FabFunction::Silk(Side::Top),
            "silk_bot" => FabFunction::Silk(Side::Bottom),
            "profile" => FabFunction::Profile,
            "drillguide" => FabFunction::DrillMap,
            "component_top" | "component_bot" => FabFunction::Component,
            s if s.starts_with("drill_") => FabFunction::GerberDrill,
            s if s == "drillmap" || s.starts_with("mech_") => FabFunction::Other,
            _ => return None,
        })
    }

    /// Why the check does not use a file of this function; `None` = it does.
    fn unused(self) -> Option<&'static str> {
        Some(match self {
            FabFunction::CopperUnnumbered => "copper without a layer number",
            FabFunction::Paste(_) => "paste",
            FabFunction::GerberDrill => "drill or route in Gerber format",
            FabFunction::DrillMap => "drill map",
            FabFunction::Component => "component layer",
            FabFunction::Other => "not a layer the check uses",
            FabFunction::Unknown => "no file function and an unknown extension",
            _ => return None,
        })
    }

    /// Place in the stack seen from the top: legend, paste and mask above the copper, the outline and the drills
    /// below everything.
    fn stack_rank(self, copper: u8) -> (u8, u8) {
        let of_side = |s: Side, top: u8| (if s == Side::Top { top } else { 6 - top }, 0);
        match self {
            FabFunction::Silk(s) => of_side(s, 0),
            FabFunction::Paste(s) => of_side(s, 1),
            FabFunction::Mask(s) => of_side(s, 2),
            FabFunction::Copper(i) => (3, i),
            FabFunction::CopperBottom => (3, copper.saturating_sub(1)),
            FabFunction::Profile => (7, 0),
            FabFunction::Drill { span, .. } => (8, span.map_or(0, |s| s.0)),
            FabFunction::GerberDrill => (9, 0),
            FabFunction::DrillMap => (10, 0),
            FabFunction::Component => (11, 0),
            FabFunction::Other | FabFunction::CopperUnnumbered => (12, 0),
            FabFunction::Unknown => (13, 0),
        }
    }
}

/// Copper layer of a 1-based layer number; `None` = no layer a board can have.
fn copper_number(n: &str) -> Option<FabFunction> {
    let n = n.parse::<u8>().ok()?.checked_sub(1)?;
    (n < MAX_COPPER).then_some(FabFunction::Copper(n))
}

fn span_fits((a, b): (u8, u8)) -> bool {
    a.max(b) <= MAX_COPPER
}

/// Where the function of a file comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FunctionSource {
    /// `TF.FileFunction` of the file itself.
    Attribute,
    /// The entry of the Gerber job file.
    JobFile,
    /// A comment in the header of a drill file (`;TYPE=NON_PLATED`).
    Header,
    /// The file name.
    Name,
    /// Chosen by the user ([`FabSet::set_function`]).
    Manual,
}

/// What was read from a file.
#[derive(Debug, Clone)]
pub enum FabContent {
    Gerber(Image),
    Drill(DrillFile),
    Job,
    /// Not a fabrication file, with the reason.
    NotRead(&'static str),
}

/// One file of a set.
#[derive(Debug, Clone)]
pub struct FabFile {
    pub name: String,
    pub content: FabContent,
    /// What the file is taken for, and why. Change it with [`FabSet::set_function`].
    pub function: FabFunction,
    pub source: FunctionSource,
    /// What the file itself, the job file or the name says.
    identified: (FabFunction, FunctionSource),
    /// Constructs not read, unknown attributes, assumed units: one line per kind.
    pub notes: Vec<String>,
    /// [`FabSet::snap_centre`]'s points by x, made at the first question: it is asked in every frame of a measurement.
    centres: OnceLock<Vec<(Point, usize)>>,
}

impl FabFile {
    /// The layer picture of a Gerber file.
    pub fn image(&self) -> Option<&Image> {
        match &self.content {
            FabContent::Gerber(i) => Some(i),
            _ => None,
        }
    }

    pub fn drill(&self) -> Option<&DrillFile> {
        match &self.content {
            FabContent::Drill(d) => Some(d),
            _ => None,
        }
    }

    /// Why the check does not use the file; `None` = it does (a job file counts as used).
    pub fn unused_reason(&self) -> Option<&'static str> {
        match &self.content {
            FabContent::Job | FabContent::Drill(_) => None,
            FabContent::NotRead(why) => Some(why),
            // a solder mask file shows the openings: X2 calls that polarity Negative (the normal case)
            FabContent::Gerber(i) => self.function.unused().or_else(|| {
                (i.negative && !matches!(self.function, FabFunction::Mask(_))).then_some(NEGATIVE)
            }),
        }
    }
}

/// The files of a fabrication set, in the order given.
#[derive(Debug, Clone, Default)]
pub struct FabSet {
    pub files: Vec<FabFile>,
    /// Board thickness of the Gerber job file.
    pub thickness: Option<Coord>,
    /// Copper layer count of the Gerber job file.
    pub job_layers: Option<u8>,
}

/// A row of the aperture table of a Gerber file.
#[derive(Debug, Clone, PartialEq)]
pub struct ApertureRow {
    /// D-code.
    pub code: u32,
    pub form: ApertureForm,
    /// `.AperFunction`.
    pub function: Option<String>,
    /// Objects drawn or flashed with it.
    pub uses: usize,
}

/// Shape and size of an aperture.
#[derive(Debug, Clone, PartialEq)]
pub struct ApertureForm {
    /// "circle", "rectangle", "obround", "rounded rectangle", "polygon", "macro <name>".
    pub shape: String,
    /// Width and height before the rotation (circle: diameter twice).
    pub size: (Coord, Coord),
    /// Degrees counter-clockwise.
    pub rotation: f64,
    /// Diameter of the hole in the aperture, 0 = none.
    pub hole: Coord,
}

/// A row of the tool table of a drill file.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolRow {
    pub tool: u32,
    /// `None` = the file does not state it.
    pub diameter: Option<Coord>,
    pub function: Option<String>,
    pub holes: usize,
    pub slots: usize,
}

/// One object of a set: index of its file, and of the object in the file's `objects` / `hits`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FabObject {
    pub file: usize,
    pub index: usize,
}

/// What kind of object a hit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FabKind {
    Hole,
    Slot,
    Flash,
    Track,
    Arc,
    Region,
}

/// An object under a point.
#[derive(Debug, Clone, PartialEq)]
pub struct FabHit {
    pub object: FabObject,
    pub kind: FabKind,
    /// D-code of the aperture, or the tool number of a hole.
    pub code: Option<u32>,
    /// Shape and size of the aperture; `None` for regions and holes.
    pub form: Option<ApertureForm>,
    /// Diameter of a hole; `None` for other objects and for a tool without a diameter.
    pub diameter: Option<Coord>,
    /// Centre of a flash, a hole or an arc, middle of a line or slot, else the middle of the bounding box.
    pub at: Point,
    /// `.N`: `None` = no attribute, `Some("")` = explicitly no net.
    pub net: Option<String>,
    /// `.P`: designator and pin.
    pub pin: Option<(String, String)>,
    /// `.C`, else the designator of `.P`.
    pub component: Option<String>,
    /// `.AperFunction`.
    pub function: Option<String>,
}

/// The gap between two objects.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gap {
    /// 0 = they touch or overlap.
    pub distance: Coord,
    /// The ends of the shortest line between their edges; `None` when they touch.
    pub ends: Option<(Point, Point)>,
}

/// The files of `dir` (not recursive), sorted by name, for [`read_fab_set`].
pub fn load_fab_dir(dir: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    let rd = std::fs::read_dir(dir)
        .map_err(|e| format!("cannot read the folder {}: {e}", dir.display()))?;
    let mut files = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if !p.is_file() {
            continue;
        }
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        let bytes = std::fs::read(&p).map_err(|e| format!("cannot read {}: {e}", p.display()))?;
        files.push((name, bytes));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

/// What the Gerber job files of a set say.
#[derive(Default)]
struct JobInfo {
    /// lower-case file name → `FileFunction`, polarity is Negative
    files: HashMap<String, (String, bool)>,
}

/// Read fabrication files (name, bytes). Never fails: a file that is not one is listed with the reason.
pub fn read_fab_set(files: &[(String, Vec<u8>)]) -> FabSet {
    let mut set = FabSet::default();
    let mut jobs = JobInfo::default();
    let is_job = |name: &str| name.to_ascii_lowercase().ends_with(".gbrjob");
    let mut job_files: HashMap<usize, FabFile> = HashMap::new();
    for (k, (name, bytes)) in files.iter().enumerate() {
        if is_job(name) {
            job_files.insert(k, read_job(name, bytes, &mut set, &mut jobs));
        }
    }
    set.files = files
        .iter()
        .enumerate()
        .map(|(k, (name, bytes))| {
            job_files
                .remove(&k)
                .unwrap_or_else(|| read_file(name, bytes, &jobs))
        })
        .collect();
    set
}

fn fab_file(
    name: &str,
    content: FabContent,
    identified: (FabFunction, FunctionSource),
    notes: Vec<String>,
) -> FabFile {
    FabFile {
        name: name.to_string(),
        content,
        function: identified.0,
        source: identified.1,
        identified,
        notes,
        centres: OnceLock::new(),
    }
}

fn read_job(name: &str, bytes: &[u8], set: &mut FabSet, jobs: &mut JobInfo) -> FabFile {
    let nothing = (FabFunction::Unknown, FunctionSource::Name);
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        let content = FabContent::NotRead("unreadable job file");
        return fab_file(name, content, nothing, Vec::new());
    };
    let mut notes = Vec::new();
    let general = &v["GeneralSpecs"];
    if let Some(t) = general["BoardThickness"].as_f64() {
        if t > 0.0 && t <= units::to_mm(REACH) {
            set.thickness = Some(units::mm(t));
        } else {
            notes.push(format!("board thickness {t} mm is not usable"));
        }
    }
    if let Some(n) = general["LayerNumber"].as_u64() {
        match u8::try_from(n) {
            Ok(n) if n <= MAX_COPPER => set.job_layers = Some(n),
            _ => notes.push(format!("layer number {n} is not usable")),
        }
    }
    for f in v["FilesAttributes"].as_array().into_iter().flatten() {
        if let (Some(path), Some(function)) = (f["Path"].as_str(), f["FileFunction"].as_str()) {
            let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
            let negative = f["FilePolarity"].as_str() == Some("Negative");
            jobs.files.insert(
                file.to_lowercase(),
                (tr_io_gerber::unescape(function), negative),
            );
        }
    }
    fab_file(name, FabContent::Job, nothing, notes)
}

fn starts_like_gerber(bytes: &[u8]) -> bool {
    let start = String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]);
    ["%FS", "%MO", "G04", "%TF"]
        .iter()
        .any(|k| start.contains(k))
}

/// Does `head`, the first 4 KB of a file, start like a Gerber or drill file? A drill file without its header is only
/// known by its whole text, so `false` is no proof.
pub fn starts_like_fabrication(head: &[u8]) -> bool {
    tr_io_gerber::looks_like_excellon(head) || starts_like_gerber(head)
}

fn read_file(name: &str, bytes: &[u8], jobs: &JobInfo) -> FabFile {
    let nothing = (FabFunction::Unknown, FunctionSource::Name);
    let job = jobs.files.get(&name.to_lowercase());
    if tr_io_gerber::looks_like_excellon(bytes) {
        let mut d = read_excellon(bytes);
        let mut source = FunctionSource::Attribute;
        if d.file_function.is_none() {
            if let Some((function, _)) = job {
                d.file_function = Some(function.clone());
                source = FunctionSource::JobFile;
            }
        }
        let header = d.header_plated;
        let plated = d.plated().or_else(|| {
            source = FunctionSource::Header;
            header
        });
        let plated = plated.unwrap_or_else(|| {
            source = FunctionSource::Name;
            !name.to_ascii_lowercase().contains("npth")
        });
        let mut notes = d.notes.lines();
        let mut span = d.span();
        if let Some((a, b)) = span.filter(|s| !span_fits(*s)) {
            notes.push(format!(
                "drill span L{a}–L{b} is not usable: read as through all layers"
            ));
            span = None;
        }
        drop_far_hits(&mut d, &mut notes);
        let function = FabFunction::Drill { plated, span };
        return fab_file(name, FabContent::Drill(d), (function, source), notes);
    }
    if !starts_like_gerber(bytes) {
        let content = FabContent::NotRead("not a Gerber or drill file");
        return fab_file(name, content, nothing, Vec::new());
    }
    let mut img = read_gerber(bytes, TOL);
    let identified = if let Some(f) = &img.file_function {
        (FabFunction::from_attribute(f), FunctionSource::Attribute)
    } else if let Some((function, negative)) = job {
        img.negative |= *negative;
        let f = FabFunction::from_attribute(function);
        (f, FunctionSource::JobFile)
    } else {
        FabFunction::from_name(name).map_or(nothing, |f| (f, FunctionSource::Name))
    };
    let mut notes = img.notes.lines();
    drop_far_objects(&mut img, &mut notes);
    fab_file(name, FabContent::Gerber(img), identified, notes)
}

fn far_note(n: usize, notes: &mut Vec<String>) {
    if n > 0 {
        notes.push(format!(
            "{n} object(s) farther than 1 m from the origin (not read)"
        ));
    }
}

/// Does everything within `half` of the box `r` lie within [`REACH`]?
fn within_reach(r: Rect, half: Coord) -> bool {
    let r = r.inflate(half);
    [r.min.x, r.min.y, r.max.x, r.max.y]
        .iter()
        .all(|v| v.abs() <= REACH)
}

fn drop_far_hits(d: &mut DrillFile, notes: &mut Vec<String>) {
    let before = d.hits.len();
    let tools = &d.tools;
    d.hits.retain(|h| {
        let half = tool_diameter(tools, h).unwrap_or(0) / 2;
        within_reach(hit_box(h), half)
    });
    far_note(before - d.hits.len(), notes);
}

fn drop_far_objects(img: &mut Image, notes: &mut Vec<String>) {
    let extents = aperture_extents(img);
    let before = img.objects.len();
    img.objects
        .retain(|o| object_box(o, &extents).is_some_and(|r| within_reach(r, 0)));
    far_note(before - img.objects.len(), notes);
}

fn hit_box(h: &DrillHit) -> Rect {
    match h {
        DrillHit::Drill { at, .. } => Rect::new(*at, *at),
        DrillHit::Slot { a, b, .. } => Rect::new(*a, *b),
    }
}

fn tool_diameter(tools: &BTreeMap<u32, DrillTool>, h: &DrillHit) -> Option<Coord> {
    tools.get(&h.tool())?.diameter
}

/// Farthest point of every aperture from its flash point along an axis (dark and clear parts).
fn aperture_extents(img: &Image) -> HashMap<u32, Coord> {
    img.apertures
        .iter()
        .map(|(code, ap)| {
            let e = ap
                .polygons(TOL as f64)
                .iter()
                .flat_map(|p| &p.1)
                .fold(0.0f64, |m, p| m.max(p.0.abs()).max(p.1.abs()));
            (*code, e.ceil() as Coord)
        })
        .collect()
}

fn aperture_of(o: &GObj) -> Option<u32> {
    match o.shape {
        GShape::Flash { ap, .. } | GShape::Line { ap, .. } | GShape::Arc { ap, .. } => Some(ap),
        GShape::Region(_) => None,
    }
}

/// A box around an object; `None` when its aperture is not in the table.
fn object_box(o: &GObj, extents: &HashMap<u32, Coord>) -> Option<Rect> {
    let half = match aperture_of(o) {
        Some(ap) => *extents.get(&ap)?,
        None => 0,
    };
    let r = match &o.shape {
        GShape::Flash { at, .. } => Rect::new(*at, *at),
        GShape::Line { a, b, .. } => Rect::new(*a, *b),
        GShape::Arc {
            start,
            end,
            center,
            ccw,
            ..
        } => {
            let mut r = Rect::new(*start, *end);
            for p in tr_model::shape::arc_points(*center, *start, *end, *ccw, TOL) {
                r.include(p);
            }
            r.inflate(TOL)
        }
        GShape::Region(c) => c.bbox().inflate(TOL),
    };
    Some(r.inflate(half))
}

/// Shape and size of an aperture.
pub fn aperture_form(ap: &Aperture) -> ApertureForm {
    let form = |shape: &str, w: Coord, h: Coord, rotation: f64, hole: Coord| ApertureForm {
        shape: shape.to_string(),
        size: (w, h),
        rotation,
        hole,
    };
    match &ap.template {
        Template::Circle { d, hole } => form("circle", *d, *d, 0.0, *hole),
        Template::Rect { w, h, hole } => form("rectangle", *w, *h, 0.0, *hole),
        Template::Obround { w, h, hole } => form("obround", *w, *h, 0.0, *hole),
        Template::Polygon {
            d, rotation, hole, ..
        } => form("polygon", *d, *d, *rotation, *hole),
        Template::Macro { name, .. } => match pad_shape(ap) {
            (
                PadShape::Simple {
                    kind,
                    size_x,
                    size_y,
                    ..
                },
                rotation,
            ) if size_x > 0 && size_y > 0 => {
                let shape = match kind {
                    PadShapeKind::RoundedRect { .. } => "rounded rectangle",
                    PadShapeKind::Round => "obround",
                    _ => "rectangle",
                };
                form(shape, size_x, size_y, rotation, 0)
            }
            _ => {
                let (x, y) = ap.half_extent();
                form(&format!("macro {name}"), 2 * x, 2 * y, 0.0, 0)
            }
        },
    }
}

/// The exact outline of an object, without what later clear objects cut away. Several shapes for an aperture of
/// several parts.
fn object_shapes(img: &Image, o: &GObj) -> Vec<Geo> {
    let ap = match aperture_of(o) {
        Some(code) => match img.apertures.get(&code) {
            Some(ap) => Some(ap),
            None => return Vec::new(),
        },
        None => None,
    };
    let polygons = |v: Vec<Shape>| v.iter().map(polygon).collect();
    match (&o.shape, ap) {
        (GShape::Region(c), _) => vec![polygon(&Shape::new(c.clone()))],
        (GShape::Flash { at, .. }, Some(ap)) => {
            let rect = |w: Coord, h: Coord, corner| Geo::Rect {
                c: *at,
                hx: w / 2,
                hy: h / 2,
                rot_deg: 0.0,
                corner,
            };
            match ap.template {
                Template::Circle { d, hole: 0 } => vec![Geo::Circle { c: *at, r: d / 2 }],
                Template::Rect { w, h, hole: 0 } => vec![rect(w, h, Corner::Sharp)],
                Template::Obround { w, h, hole: 0 } => {
                    vec![rect(w, h, Corner::Round(w.min(h) / 2))]
                }
                _ => polygons(polys_to_shapes(&ap.polygons(DEFAULT_CHORD_TOL as f64), *at)),
            }
        }
        (GShape::Line { a, b, .. }, Some(ap)) => match ap.circle_d() {
            Some(d) => vec![Geo::Capsule {
                a: *a,
                b: *b,
                hw: d / 2,
            }],
            None => polygons(shapes_to_model(&stroke(ap, &[*a, *b], DEFAULT_CHORD_TOL))),
        },
        (
            GShape::Arc {
                start,
                end,
                center,
                ccw,
                ..
            },
            Some(ap),
        ) => match ap.circle_d() {
            Some(d) => vec![Geo::Arc {
                c: *center,
                radius: (*start - *center).len().round() as Coord,
                start_deg: ((start.y - center.y) as f64)
                    .atan2((start.x - center.x) as f64)
                    .to_degrees(),
                sweep_deg: tr_model::shape::arc_sweep(*center, *start, *end, *ccw).to_degrees(),
                hw: d / 2,
            }],
            None => polygons(shapes_to_model(&obj_polys(img, o, DEFAULT_CHORD_TOL))),
        },
        (_, None) => Vec::new(),
    }
}

fn polygon(s: &Shape) -> Geo {
    let ring = |c: &Contour| c.flatten(DEFAULT_CHORD_TOL);
    Geo::Polygon(Poly {
        outer: ring(&s.outer),
        holes: s.holes.iter().map(ring).collect(),
    })
}

fn hit_shape(h: &DrillHit, diameter: Coord) -> Geo {
    let r = diameter / 2;
    match h {
        DrillHit::Drill { at, .. } => Geo::Circle { c: *at, r },
        DrillHit::Slot { a, b, .. } => Geo::Capsule {
            a: *a,
            b: *b,
            hw: r,
        },
    }
}

/// The area of a hole or slot; `None` = its tool has no diameter.
fn hit_area(d: &DrillFile, h: &DrillHit, tol: Coord) -> Option<Shape> {
    let r = tool_diameter(&d.tools, h)? as f64 / 2.0;
    let (a, b) = match h {
        DrillHit::Drill { at, .. } => (*at, *at),
        DrillHit::Slot { a, b, .. } => (*a, *b),
    };
    // steps of a half circle that keep the chord within `tol`
    let step = (1.0 - (tol as f64 / r).min(0.3)).acos() * 2.0;
    let n = ((std::f64::consts::PI / step).ceil() as usize).clamp(4, 64);
    let along = ((b.y - a.y) as f64).atan2((b.x - a.x) as f64);
    let half = |c: Point, from: f64| {
        (0..=n).map(move |k| {
            let t = from + std::f64::consts::PI * k as f64 / n as f64;
            Point::new(
                c.x + (r * t.cos()).round() as Coord,
                c.y + (r * t.sin()).round() as Coord,
            )
        })
    };
    let quarter = std::f64::consts::FRAC_PI_2;
    let mut ring: Vec<Point> = half(b, along - quarter)
        .chain(half(a, along + quarter))
        .collect();
    ring.dedup();
    if ring.len() > 1 && ring.first() == ring.last() {
        ring.pop();
    }
    Some(Shape::new(Contour::from_points(ring)))
}

/// What `cuts` leave of an object, only inside `window` when there is one. Pieces thinner than the chord tolerance are
/// no copper: they come from the same curve drawn in two ways.
fn rest_of<'a>(
    img: &Image,
    o: &GObj,
    cuts: impl Iterator<Item = &'a GObj>,
    window: Option<tr_geom::shape::BBox>,
) -> Vec<Geo> {
    let mut whole = obj_polys(img, o, DEFAULT_CHORD_TOL);
    if let Some(bb) = window {
        whole = whole
            .iter()
            .filter_map(|s| boolean::clip_shape_to_box(s, &bb))
            .collect();
    }
    let cuts: Vec<boolean::Shapes> = cuts.map(|c| obj_polys(img, c, DEFAULT_CHORD_TOL)).collect();
    let mut rest = boolean::difference(&whole, &boolean::union_all(cuts.iter()));
    rest.retain(|s| {
        let length: f64 = s
            .iter()
            .flat_map(|r| r.iter().zip(r.iter().cycle().skip(1)))
            .map(|(a, b)| (boolean::pt(*a) - boolean::pt(*b)).len())
            .sum();
        2.0 * boolean::area(&vec![s.clone()]) > DEFAULT_CHORD_TOL as f64 * length
    });
    shapes_to_model(&rest).iter().map(polygon).collect()
}

fn cores(shapes: &[Geo]) -> Vec<Core> {
    shapes
        .iter()
        .filter(|s| !matches!(s, Geo::Polygon(p) if p.outer.is_empty()))
        .map(|s| core_of(s, DEFAULT_CHORD_TOL))
        .collect()
}

/// Distance of `p` from the nearest of `shapes` (0 = on or in it).
fn distance_to(shapes: &[Geo], p: Point) -> f64 {
    let point = core_of(&Geo::Circle { c: p, r: 0 }, DEFAULT_CHORD_TOL);
    cores(shapes)
        .iter()
        .map(|c| core_distance(c, &point))
        .fold(f64::INFINITY, f64::min)
}

fn middle(a: Point, b: Point) -> Point {
    Point::new((a.x + b.x) / 2, (a.y + b.y) / 2)
}

impl FabSet {
    /// Copper layers of the board: the highest copper layer among the files used, the job file or a drill span.
    /// A bottom layer lies below every copper layer known by its file name: `.GTL`, `.G1`, `.G2`, `.GBL` without a
    /// job file are 4 layers. A layer number stated by an attribute, the job file or the user is the count as it is.
    pub fn copper_count(&self) -> u8 {
        let mut n = self.job_layers.unwrap_or(0);
        let mut bottom = false;
        for f in self.files.iter().filter(|f| f.unused_reason().is_none()) {
            n = n.max(match f.function {
                FabFunction::Copper(i) => i.saturating_add(1),
                FabFunction::CopperBottom => {
                    bottom = true;
                    2
                }
                FabFunction::Drill { span, .. } => span.map_or(0, |(a, b)| a.max(b)),
                _ => 0,
            });
        }
        if bottom {
            let above = self
                .files
                .iter()
                .filter(|f| f.unused_reason().is_none() && f.source == FunctionSource::Name)
                .filter_map(|f| match f.function {
                    FabFunction::Copper(i) => Some(i.saturating_add(2)),
                    _ => None,
                })
                .max()
                .unwrap_or(0);
            n = n.max(above);
        }
        n
    }

    /// First and last copper layer (0-based) of a drill span on `n` layers; a file that states none goes through.
    pub(crate) fn drill_layers(span: Option<(u8, u8)>, n: u8) -> (u8, u8) {
        let last = n.saturating_sub(1);
        let index = |l: u8| l.saturating_sub(1).min(last);
        match span {
            Some((a, b)) => (index(a.min(b)), index(a.max(b))),
            None => (0, last),
        }
    }

    /// What file `i` is, in words: "copper L1", "drill plated L1–L4", "Gerber job", "not used: paste" …
    pub fn what(&self, i: usize) -> String {
        let Some(f) = self.files.get(i) else {
            return String::new();
        };
        if let Some(why) = f.unused_reason() {
            return format!("not used: {why}");
        }
        if matches!(f.content, FabContent::Job) {
            return "Gerber job".into();
        }
        let side = |s: Side| if s == Side::Top { "top" } else { "bottom" };
        let n = self.copper_count();
        match f.function {
            FabFunction::Copper(i) => format!("copper L{}", u16::from(i) + 1),
            FabFunction::CopperBottom => format!("copper L{n}"),
            FabFunction::Mask(s) => format!("solder mask {}", side(s)),
            FabFunction::Silk(s) => format!("legend {}", side(s)),
            FabFunction::Profile => "board outline".into(),
            FabFunction::Drill { plated, span } => {
                let (a, b) = Self::drill_layers(span, n);
                let kind = if plated { "plated" } else { "non-plated" };
                format!("drill {kind} L{}–L{}", u16::from(a) + 1, u16::from(b) + 1)
            }
            // the functions `unused_reason` names
            _ => String::new(),
        }
    }

    /// Take file `i` for `function`. `false` = not possible: a drill file stays a drill file, a layer file cannot
    /// become one, and a board has at most 64 copper layers.
    pub fn set_function(&mut self, i: usize, function: FabFunction) -> bool {
        let Some(f) = self.files.get_mut(i) else {
            return false;
        };
        let fits = match (&f.content, function) {
            (FabContent::Gerber(_), FabFunction::Copper(i)) => i < MAX_COPPER,
            (FabContent::Gerber(_), f) => !matches!(f, FabFunction::Drill { .. }),
            (FabContent::Drill(_), FabFunction::Drill { span, .. }) => span.is_none_or(span_fits),
            (FabContent::Drill(_), _) => false,
            (FabContent::Job | FabContent::NotRead(_), _) => false,
        };
        if fits {
            (f.function, f.source) = (function, FunctionSource::Manual);
        }
        fits
    }

    /// Take file `i` for what the file, the job file or its name says again.
    pub fn reset_function(&mut self, i: usize) {
        if let Some(f) = self.files.get_mut(i) {
            (f.function, f.source) = f.identified;
        }
    }

    /// Indices of the files in the order of a layer list: the stack from the top, then outline, drills and the rest.
    pub fn stack_order(&self) -> Vec<usize> {
        let n = self.copper_count();
        let mut v: Vec<usize> = (0..self.files.len()).collect();
        v.sort_by_key(|&i| {
            let f = &self.files[i];
            let layer = matches!(f.content, FabContent::Gerber(_) | FabContent::Drill(_));
            (!layer, f.function.stack_rank(n))
        });
        v
    }

    /// The aperture table of file `i`, by D-code.
    pub fn aperture_table(&self, i: usize) -> Vec<ApertureRow> {
        let Some(img) = self.files.get(i).and_then(FabFile::image) else {
            return Vec::new();
        };
        let mut uses: HashMap<u32, usize> = HashMap::new();
        for ap in img.objects.iter().filter_map(aperture_of) {
            *uses.entry(ap).or_default() += 1;
        }
        img.apertures
            .iter()
            .map(|(code, ap)| ApertureRow {
                code: *code,
                form: aperture_form(ap),
                function: ap.function.clone(),
                uses: uses.get(code).copied().unwrap_or(0),
            })
            .collect()
    }

    /// The tool table of file `i`, by tool number.
    pub fn drill_table(&self, i: usize) -> Vec<ToolRow> {
        let Some(d) = self.files.get(i).and_then(FabFile::drill) else {
            return Vec::new();
        };
        let mut rows: BTreeMap<u32, ToolRow> = d
            .tools
            .iter()
            .map(|(tool, t)| {
                let row = ToolRow {
                    tool: *tool,
                    diameter: t.diameter,
                    function: t.function.clone(),
                    holes: 0,
                    slots: 0,
                };
                (*tool, row)
            })
            .collect();
        for h in &d.hits {
            if let Some(row) = rows.get_mut(&h.tool()) {
                match h {
                    DrillHit::Drill { .. } => row.holes += 1,
                    DrillHit::Slot { .. } => row.slots += 1,
                }
            }
        }
        rows.into_values().collect()
    }

    /// The objects within `reach` of `p` on the files `shown` accepts: file by file in [`FabSet::stack_order`],
    /// within a file holes and flashes before tracks before regions, the last drawn first. What a later clear object
    /// cut away is not there, neither at `p` nor within `reach`. A hole of unknown diameter is found at its centre.
    pub fn query_at(&self, p: Point, reach: Coord, shown: &dyn Fn(usize) -> bool) -> Vec<FabHit> {
        // files are read up to `REACH` from the origin
        let reach = reach.clamp(0, 2 * REACH);
        let mut out = Vec::new();
        for file in self.stack_order().into_iter().filter(|i| shown(*i)) {
            let mut found: Vec<FabHit> = Vec::new();
            match &self.files[file].content {
                FabContent::Gerber(img) => {
                    let extents = aperture_extents(img);
                    // one micrometre more than the reach: the edge of the window is not an edge of copper
                    let r = Point::new(reach + TOL, reach + TOL);
                    let window = Rect::new(p - r, p + r).into();
                    // the clear objects drawn later that touch the reach
                    let mut cuts: Vec<&GObj> = Vec::new();
                    for (index, o) in img.objects.iter().enumerate().rev() {
                        let near =
                            object_box(o, &extents).is_some_and(|b| b.inflate(reach).contains(p));
                        if !near {
                            continue;
                        }
                        let d = distance_to(&object_shapes(img, o), p);
                        if d > reach as f64 {
                            continue;
                        }
                        if !o.dark {
                            if reach == 0 {
                                break;
                            }
                            cuts.push(o);
                            continue;
                        }
                        let left = || {
                            let rest = rest_of(img, o, cuts.iter().copied(), Some(window));
                            distance_to(&rest, p) <= reach as f64
                        };
                        if cuts.is_empty() || left() {
                            found.push(gerber_hit(img, o, FabObject { file, index }, &extents));
                        }
                    }
                }
                FabContent::Drill(d) => {
                    for (index, h) in d.hits.iter().enumerate().rev() {
                        let shape = hit_shape(h, tool_diameter(&d.tools, h).unwrap_or(0));
                        if distance_to(&[shape], p) <= reach as f64 {
                            found.push(drill_hit(d, h, FabObject { file, index }));
                        }
                    }
                }
                FabContent::Job | FabContent::NotRead(_) => {}
            }
            // stable: the last drawn stays first within a kind
            found.sort_by_key(|h| h.kind);
            out.extend(found);
        }
        out
    }

    /// Every dark object that carries the net `net` (`.N`). Empty for files without net attributes and for the
    /// empty name.
    pub fn net_objects(&self, net: &str) -> Vec<FabObject> {
        let mut out = Vec::new();
        if net.is_empty() {
            return out;
        }
        for (file, f) in self.files.iter().enumerate() {
            for (index, o) in f.image().iter().flat_map(|i| i.objects.iter().enumerate()) {
                if o.dark && o.net.as_deref() == Some(net) {
                    out.push(FabObject { file, index });
                }
            }
        }
        out
    }

    /// What file `i` draws, as areas with holes: dark objects merged and clear objects cut in file order, or the
    /// holes and slots of a drill file whose diameter is known. `tol` = chord tolerance of the round shapes.
    pub fn picture(&self, i: usize, tol: Coord) -> Vec<Shape> {
        match self.files.get(i).map(|f| &f.content) {
            Some(FabContent::Gerber(img)) => crate::fab::image_shapes(img, tol),
            Some(FabContent::Drill(d)) => {
                d.hits.iter().filter_map(|h| hit_area(d, h, tol)).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Centres of the holes and slots of file `i` whose tool has no diameter: a viewer marks them, it cannot draw
    /// them in their size.
    pub fn holes_of_unknown_size(&self, i: usize) -> Vec<Point> {
        let Some(d) = self.files.get(i).and_then(FabFile::drill) else {
            return Vec::new();
        };
        d.hits
            .iter()
            .filter(|h| tool_diameter(&d.tools, h).is_none())
            .map(|h| match h {
                DrillHit::Drill { at, .. } => *at,
                DrillHit::Slot { a, b, .. } => middle(*a, *b),
            })
            .collect()
    }

    /// The areas of `objects` as their files leave them (what later clear objects cut away is not there), in no
    /// particular order. `stop` ends the work early.
    pub fn object_areas(
        &self,
        objects: &[FabObject],
        tol: Coord,
        stop: &dyn Fn() -> bool,
    ) -> Vec<Shape> {
        let mut by_file: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for o in objects {
            by_file.entry(o.file).or_default().push(o.index);
        }
        let mut out = Vec::new();
        for (file, indices) in by_file {
            match self.files.get(file).map(|f| &f.content) {
                Some(FabContent::Drill(d)) => out.extend(
                    indices
                        .iter()
                        .filter_map(|i| hit_area(d, d.hits.get(*i)?, tol)),
                ),
                Some(FabContent::Gerber(img)) => {
                    let extents = aperture_extents(img);
                    let clear: Vec<(usize, Rect)> = img
                        .objects
                        .iter()
                        .enumerate()
                        .filter(|(_, o)| !o.dark)
                        .filter_map(|(i, o)| Some((i, object_box(o, &extents)?)))
                        .collect();
                    for i in indices {
                        if stop() {
                            return out;
                        }
                        let Some(o) = img.objects.get(i).filter(|o| o.dark) else {
                            continue;
                        };
                        let Some(bb) = object_box(o, &extents) else {
                            continue;
                        };
                        let cuts: Vec<boolean::Shapes> = clear
                            .iter()
                            .filter(|(k, b)| *k > i && b.intersects(&bb))
                            .map(|(k, _)| obj_polys(img, &img.objects[*k], tol))
                            .collect();
                        let mut area = obj_polys(img, o, tol);
                        if !cuts.is_empty() {
                            area = boolean::difference(&area, &boolean::union_all(cuts.iter()));
                        }
                        out.extend(shapes_to_model(&area));
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// The outline of an object as the file leaves it: without what later clear objects cut away. Empty for one that
    /// is cut away completely, `None` for a clear object and for a hole whose diameter the file does not say.
    fn visible_shapes(&self, o: FabObject) -> Option<Vec<Geo>> {
        match &self.files.get(o.file)?.content {
            FabContent::Drill(d) => {
                let h = d.hits.get(o.index)?;
                let diameter = tool_diameter(&d.tools, h).filter(|d| *d > 0)?;
                Some(vec![hit_shape(h, diameter)])
            }
            FabContent::Gerber(img) => {
                let obj = img.objects.get(o.index).filter(|o| o.dark)?;
                let extents = aperture_extents(img);
                let bb = object_box(obj, &extents)?;
                let mut cuts = img.objects[o.index + 1..]
                    .iter()
                    .filter(|c| !c.dark)
                    .filter(|c| object_box(c, &extents).is_some_and(|b| b.intersects(&bb)))
                    .peekable();
                if cuts.peek().is_none() {
                    return Some(object_shapes(img, obj));
                }
                Some(rest_of(img, obj, cuts, None))
            }
            FabContent::Job | FabContent::NotRead(_) => None,
        }
    }

    /// The gap between the edges of two objects (of any files: the coordinates of a set are common). `None` for an
    /// object that draws nothing and for a hole of unknown diameter: where its edge is, no file says.
    pub fn edge_clearance(&self, a: FabObject, b: FabObject) -> Option<Gap> {
        let (ca, cb) = (
            cores(&self.visible_shapes(a)?),
            cores(&self.visible_shapes(b)?),
        );
        let mut best: Option<(f64, &Core, &Core)> = None;
        for x in &ca {
            for y in &cb {
                let d = core_distance(x, y);
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, x, y));
                }
            }
        }
        let (d, x, y) = best?;
        Some(Gap {
            distance: d.round() as Coord,
            ends: (d > 0.0).then(|| core_closest_points(x, y)),
        })
    }

    /// The centre nearest to `p` within `reach`: of a flash or a hole, an end of a track, an arc or a slot. Copper that
    /// a later clear object cut away has none: a flash when nothing of it is left, an end when it is not there.
    pub fn snap_centre(
        &self,
        p: Point,
        reach: Coord,
        shown: &dyn Fn(usize) -> bool,
    ) -> Option<Point> {
        let reach = reach.max(0);
        let mut near: Vec<(f64, Point, FabObject)> = Vec::new();
        for (file, f) in self.files.iter().enumerate().filter(|(i, _)| shown(*i)) {
            let all = f.centres.get_or_init(|| centres(&f.content));
            let from = all.partition_point(|c| c.0.x < p.x.saturating_sub(reach));
            for &(c, index) in &all[from..] {
                if c.x > p.x.saturating_add(reach) {
                    break;
                }
                let d = (c - p).len();
                if d <= reach as f64 {
                    near.push((d, c, FabObject { file, index }));
                }
            }
        }
        self.nearest_left(near, p, reach)
    }

    /// The nearest of `near` (distance from `p`, centre, its object) that no later clear object cut away.
    fn nearest_left(
        &self,
        mut near: Vec<(f64, Point, FabObject)>,
        p: Point,
        reach: Coord,
    ) -> Option<Point> {
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        // per file the clear objects around `p`, with their boxes
        let mut clear: HashMap<usize, Vec<(usize, Rect)>> = HashMap::new();
        near.into_iter()
            .find(|(_, c, o)| {
                let FabContent::Gerber(img) = &self.files[o.file].content else {
                    return true;
                };
                let clear = clear.entry(o.file).or_insert_with(|| {
                    let extents = aperture_extents(img);
                    let clear = img.objects.iter().enumerate().filter(|(_, o)| !o.dark);
                    clear
                        .filter_map(|(i, o)| Some((i, object_box(o, &extents)?)))
                        .filter(|(_, b)| b.inflate(reach).contains(p))
                        .collect()
                });
                let mut over = clear
                    .iter()
                    .filter(|(i, b)| *i > o.index && b.contains(*c))
                    .peekable();
                if over.peek().is_none() {
                    return true;
                }
                match img.objects[o.index].shape {
                    GShape::Flash { .. } => self.visible_shapes(*o).is_some_and(|s| !s.is_empty()),
                    _ => !over.any(|(i, _)| {
                        distance_to(&object_shapes(img, &img.objects[*i]), *c) <= 0.0
                    }),
                }
            })
            .map(|n| n.1)
    }
}

/// The points of a file a measurement snaps to, each with the index of its object, ascending in x.
fn centres(content: &FabContent) -> Vec<(Point, usize)> {
    let mut v = Vec::new();
    match content {
        FabContent::Gerber(img) => {
            for (i, o) in img.objects.iter().enumerate().filter(|(_, o)| o.dark) {
                match &o.shape {
                    GShape::Flash { at, .. } => v.push((*at, i)),
                    GShape::Line { a, b, .. } => v.extend([(*a, i), (*b, i)]),
                    GShape::Arc { start, end, .. } => v.extend([(*start, i), (*end, i)]),
                    GShape::Region(_) => {}
                }
            }
        }
        FabContent::Drill(d) => {
            for (i, h) in d.hits.iter().enumerate() {
                match h {
                    DrillHit::Drill { at, .. } => v.push((*at, i)),
                    DrillHit::Slot { a, b, .. } => {
                        v.extend([(*a, i), (*b, i), (middle(*a, *b), i)])
                    }
                }
            }
        }
        FabContent::Job | FabContent::NotRead(_) => {}
    }
    v.sort_unstable_by_key(|(c, i)| (c.x, c.y, *i));
    v
}

fn gerber_hit(img: &Image, o: &GObj, object: FabObject, extents: &HashMap<u32, Coord>) -> FabHit {
    let (kind, at) = match &o.shape {
        GShape::Flash { at, .. } => (FabKind::Flash, *at),
        GShape::Line { a, b, .. } => (FabKind::Track, middle(*a, *b)),
        GShape::Arc { center, .. } => (FabKind::Arc, *center),
        GShape::Region(_) => {
            let b = object_box(o, extents).unwrap_or(Rect::EMPTY);
            (FabKind::Region, middle(b.min, b.max))
        }
    };
    let code = aperture_of(o);
    FabHit {
        object,
        kind,
        code,
        form: code.and_then(|c| img.apertures.get(&c)).map(aperture_form),
        diameter: None,
        at,
        net: o.net.clone(),
        pin: o.pad.clone(),
        component: o
            .component
            .clone()
            .or_else(|| o.pad.as_ref().map(|p| p.0.clone()))
            .filter(|c| !c.is_empty()),
        function: o.function.clone(),
    }
}

fn drill_hit(d: &DrillFile, h: &DrillHit, object: FabObject) -> FabHit {
    let (kind, at) = match h {
        DrillHit::Drill { at, .. } => (FabKind::Hole, *at),
        DrillHit::Slot { a, b, .. } => (FabKind::Slot, middle(*a, *b)),
    };
    FabHit {
        object,
        kind,
        code: Some(h.tool()),
        form: None,
        diameter: tool_diameter(&d.tools, h),
        at,
        net: None,
        pin: None,
        component: None,
        function: d.tools.get(&h.tool()).and_then(|t| t.function.clone()),
    }
}
