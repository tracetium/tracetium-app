//! File › Open Fabrication Files… (QUEUE Q-357): the Gerber, drill and job files of a folder as a read-only document –
//! what the PCB maker receives. The files are read and turned into triangles on a worker thread; the tab shows the
//! layer list, the picture, the object under a click, measurements, the aperture and tool tables and what the reader
//! could not use. Nothing is written and nothing is kept: the tab is gone when it is closed.
//!
//! [`panel`] draws the layer list and the details, [`canvas`] the picture; the DFM check of the open files is in
//! [`crate::dfm`].

mod canvas;
pub use canvas::zoom_key;
mod panel;

use crate::{dfm::LastDfm, dialog_window, open_input, Tab, TracetiumApp};
use egui::Color32;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use tr_check::fab_view_data::{
    read_fab_set, starts_like_fabrication, FabContent, FabFunction, FabHit, FabKind, FabObject,
    FabSet,
};
use tr_model::{units, Coord, Layer, Point, Rect, Side};
use tr_out::gerber_names::{misleading_parts, unknown_inner_extensions, GerberNames};
use tr_render::area_mesh::{AreaMesh, SideView};

/// Chord tolerance of the drawn shapes (2 µm).
const DRAW_TOL: Coord = 2 * units::UNITS_PER_UM;

/// A larger file is no fabrication file: it is listed, not read.
const MAX_FILE: u64 = 512 * 1024 * 1024;

/// The files of a set together: what comes after is listed, not read.
const MAX_SET: u64 = 2048 * 1024 * 1024;

/// A file up to this size is read whatever it is called; a larger one only when its name or its start is that of a
/// fabrication file (the folder can be one of downloads).
const MAX_STRANGER: u64 = 4 * 1024 * 1024;

/// Extensions of fabrication files (lower case); `g1` … `g63` are inner layers.
const EXTENSIONS: [&str; 17] = [
    "gbr", "gbrjob", "ger", "gtl", "gbl", "gts", "gbs", "gto", "gbo", "gtp", "gbp", "gko", "gm1",
    "gd1", "gg1", "drl", "xln",
];

/// One layer of the document: the picture of a file.
pub struct LayerView {
    pub mesh: Arc<AreaMesh>,
    /// Holes whose size the file does not state: drawn as marks.
    pub unknown: Vec<Point>,
    /// The eye of the layer list.
    pub shown: bool,
    pub colour: Color32,
    /// The colour was chosen by the user: a new function keeps it.
    own_colour: bool,
    cache: Option<(SideView, Color32, Arc<egui::Mesh>)>,
}

/// What a click measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeasureKind {
    /// Between two points; a centre or a track end near the click is taken.
    Points,
    /// The gap between the edges of two objects.
    Edges,
}

/// The first click of a running measurement.
#[derive(Debug, Clone)]
enum First {
    Point(Point),
    Object(Box<FabHit>),
}

/// The object chosen on the picture.
pub struct Picked {
    /// Everything under the click, the chosen one is `hits[which]`.
    pub hits: Vec<FabHit>,
    pub which: usize,
    at: Point,
    /// The objects of its net (or the object alone) as one area; `None` while the worker makes it.
    pub lit: Option<Arc<AreaMesh>>,
    /// Number of objects lit.
    pub lit_objects: usize,
    rx: Option<mpsc::Receiver<AreaMesh>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Picked {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Picked {
    pub fn hit(&self) -> &FabHit {
        &self.hits[self.which]
    }
}

/// The files as the tab shows them.
pub struct Ready {
    pub set: Arc<FabSet>,
    /// One entry per file of the set.
    pub layers: Vec<LayerView>,
    /// Files in the order of the list.
    pub order: Vec<usize>,
    /// The row chosen in the list: its details are shown and its layer is drawn above the others.
    pub current: Option<usize>,
    /// 0..=1, of every layer.
    pub opacity: f32,
    pub grid: bool,
    pub flip: bool,
    view: Option<tr_render::View>,
    pub picked: Option<Picked>,
    pub measuring: Option<MeasureKind>,
    first: Option<First>,
    /// Finished measurements, drawn until they are cleared.
    pub measures: Vec<crate::measure::Measure>,
    /// The result line of the last measurement.
    pub result: Option<String>,
    goto: String,
    goto_bad: bool,
    /// Where Go To went: a cross.
    mark: Option<Point>,
    /// The last DFM check of the files.
    pub dfm: Option<LastDfm>,
}

/// What the worker says while it reads.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Progress {
    pub done: usize,
    pub of: usize,
    pub what: String,
}

type Loaded = Result<(Box<Ready>, Vec<String>), String>;

/// A running read; dropping it stops the worker at its next file.
pub struct Load {
    rx: mpsc::Receiver<Loaded>,
    stop: Arc<AtomicBool>,
    progress: Arc<Mutex<Progress>>,
}

impl Drop for Load {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub enum State {
    Loading(Load),
    Failed(String),
    Ready(Box<Ready>),
}

/// An open set of fabrication files.
pub struct FabView {
    /// Folder of the files.
    pub folder: PathBuf,
    /// `None` = every file of the folder.
    files: Option<Vec<PathBuf>>,
    pub state: State,
    /// Files that could not be read at all.
    pub problems: Vec<String>,
    /// How the picture was looked at before the files were read again.
    keep: Option<Look>,
}

/// What stays when the files are read again.
#[derive(Debug, Clone, Copy)]
struct Look {
    view: Option<tr_render::View>,
    flip: bool,
    opacity: f32,
    grid: bool,
}

/// What the tab asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Message(String),
    Dfm,
    Close,
    Reload,
}

/// The Open Fabrication Files window.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OpenDialog {
    pub path: String,
    pub error: Option<String>,
    /// Why Browse… is off (`None` = it opens the system dialog).
    pub browse_off: Option<String>,
}

/// Everything the app keeps for fabrication tabs (session state).
#[derive(Default)]
pub struct FabState {
    /// Open sets by the key of their [`Tab::FabView`].
    pub views: std::collections::BTreeMap<String, FabView>,
    /// The folder opened last.
    pub folder: Option<PathBuf>,
    /// File › Open Fabrication Files… shown.
    pub open: Option<OpenDialog>,
    /// File › Fabrication Outputs › Gerber X2 Attributes is off: plain Gerber files are written.
    pub gerber_plain: bool,
    /// File › Fabrication Outputs › Usual Gerber Extensions is on: `<board>.GTL` instead of `copper_l1.gbr`.
    pub gerber_extensions: bool,
    /// Esc of this frame belongs to no menu, popup or text field (known before they are drawn).
    esc_free: bool,
    /// A text field had the keyboard at the end of the last frame (egui takes it away at the next Esc).
    typing: bool,
}

/// Title of the tab of `key` (its folder, or `<folder> (<n> files)`).
pub fn title(key: &str) -> String {
    let name = key.trim_end_matches(['/', '\\']);
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    format!("Fabrication – {name}")
}

/// Is `path` a fabrication file by its extension, or a `.txt` that starts like a drill file?
pub fn is_fabrication_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let ext = ext.to_ascii_lowercase();
    if EXTENSIONS.contains(&ext.as_str()) {
        return true;
    }
    if let Some(n) = ext.strip_prefix("gm").and_then(|n| n.parse::<u16>().ok()) {
        return (1..=1024).contains(&n); // a mechanical layer
    }
    if let Some(n) = ext.strip_prefix('g').and_then(|n| n.parse::<u8>().ok()) {
        return (1..64).contains(&n);
    }
    ext == "txt"
        && head(path).is_some_and(|h| {
            String::from_utf8_lossy(&h)
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty() && !l.starts_with(';'))
                .is_some_and(|l| l.starts_with("M48"))
        })
}

/// Is `path` a folder with fabrication files and no project of ours?
pub fn is_fabrication_folder(path: &Path) -> bool {
    path.is_dir()
        && open_input::resolve(&path.to_string_lossy()).is_err()
        && std::fs::read_dir(path)
            .is_ok_and(|d| d.flatten().any(|e| is_fabrication_file(&e.path())))
}

fn head(path: &Path) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut v = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(4096)
        .read_to_end(&mut v)
        .ok()?;
    Some(v)
}

/// Why the file `p` of `size` bytes is not read when `before` bytes of the set are; `None` = it is.
fn too_large(p: &Path, size: u64, before: u64, head: &[u8]) -> Option<&'static str> {
    if size > MAX_FILE {
        Some("larger than 512 MB, not read")
    } else if size > MAX_STRANGER && !is_fabrication_file(p) && !starts_like_fabrication(head) {
        Some("a large file that does not start like a Gerber or drill file, not read")
    } else if before.saturating_add(size) > MAX_SET {
        Some("not read, the files before it already fill 2 GB")
    } else {
        None
    }
}

/// The bytes of the files to read, by name; a file that is no text or too large comes without its bytes. The second
/// value names the files that could not be read.
fn read_files(paths: &[PathBuf], stop: &AtomicBool) -> (Vec<(String, Vec<u8>)>, Vec<String>) {
    let (mut files, mut problems) = (Vec::new(), Vec::new());
    let mut total = 0u64;
    for p in paths {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        let start = head(p).unwrap_or_default();
        let bytes = if start.contains(&0) {
            Vec::new()
        } else if let Some(why) = too_large(p, size, total, &start) {
            problems.push(format!("{name}: {why}"));
            Vec::new()
        } else {
            std::fs::read(p).unwrap_or_else(|e| {
                problems.push(open_input::readable_io_error(&e, p));
                Vec::new()
            })
        };
        total = total.saturating_add(bytes.len() as u64);
        files.push((name, bytes));
    }
    (files, problems)
}

fn files_in(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let rd = std::fs::read_dir(folder).map_err(|e| open_input::readable_io_error(&e, folder))?;
    let mut v: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    v.sort();
    Ok(v)
}

/// The board layer whose colour a file of this function gets.
fn layer_of(f: FabFunction, copper: u8) -> Option<Layer> {
    Some(match f {
        FabFunction::Copper(i) => Layer::Copper(i),
        FabFunction::CopperBottom => Layer::Copper(copper.saturating_sub(1)),
        FabFunction::Mask(s) => Layer::SolderMask(s),
        FabFunction::Paste(s) => Layer::Paste(s),
        FabFunction::Silk(s) => Layer::Overlay(s),
        FabFunction::Drill { plated: true, .. } => Layer::MultiLayer,
        FabFunction::Drill { plated: false, .. } => Layer::KeepOut,
        FabFunction::GerberDrill | FabFunction::DrillMap => Layer::DrillDrawing,
        _ => return None,
    })
}

fn default_colour(f: FabFunction, copper: u8) -> Color32 {
    use tr_render::palette::{PCB_MECH, PCB_OUTLINE};
    match layer_of(f, copper) {
        Some(l) => tr_render::board::layer_color(l, copper.max(1)),
        None if f == FabFunction::Profile => PCB_OUTLINE,
        None => PCB_MECH,
    }
}

impl Ready {
    /// Read a set into what the tab draws; `say` is told what is being made.
    fn new(set: FabSet, stop: &AtomicBool, say: &dyn Fn(usize, usize, &str)) -> Option<Ready> {
        let mut layers = Vec::with_capacity(set.files.len());
        let copper = set.copper_count();
        for (i, f) in set.files.iter().enumerate() {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            say(i + 1, set.files.len(), &f.name);
            // openings of the mask hide the copper they belong to: off at first, like on a board
            let shown = f.unused_reason().is_none()
                && !matches!(f.function, FabFunction::Mask(_))
                && !matches!(f.content, FabContent::Job);
            layers.push(LayerView {
                mesh: Arc::new(AreaMesh::new(&set.picture(i, DRAW_TOL))),
                unknown: set.holes_of_unknown_size(i),
                shown,
                colour: default_colour(f.function, copper),
                own_colour: false,
                cache: None,
            });
        }
        let order = set.stack_order();
        let current = order.first().copied().filter(|i| drawable(&set, *i));
        Some(Ready {
            set: Arc::new(set),
            layers,
            order,
            current,
            opacity: 0.8,
            grid: true,
            flip: false,
            view: None,
            picked: None,
            measuring: None,
            first: None,
            measures: Vec::new(),
            result: None,
            goto: String::new(),
            goto_bad: false,
            mark: None,
            dfm: None,
        })
    }

    /// Does file `i` have a picture (a Gerber or drill file)?
    pub fn drawable(&self, i: usize) -> bool {
        drawable(&self.set, i)
    }

    /// Box around everything the shown layers draw, all layers when none is shown.
    pub fn extent(&self) -> Rect {
        let of = |all: bool| {
            let mut r = Rect::EMPTY;
            for l in self.layers.iter().filter(|l| all || l.shown) {
                r = r.union(l.mesh.bbox());
                l.unknown.iter().for_each(|p| r.include(*p));
            }
            r
        };
        let r = of(false);
        let r = if r.is_empty() { of(true) } else { r };
        if r.is_empty() {
            Rect::new(Point::mm(0.0, 0.0), Point::mm(100.0, 80.0))
        } else {
            r.inflate(units::mm(0.5))
        }
    }

    /// Take file `i` for `function` (`None` = for what the file, the job file or its name says).
    pub fn set_function(&mut self, i: usize, function: Option<FabFunction>) {
        // the marks belong to the layers as they were
        self.dfm = None;
        let set = Arc::make_mut(&mut self.set);
        match function {
            Some(f) => {
                set.set_function(i, f);
            }
            None => set.reset_function(i),
        }
        self.order = self.set.stack_order();
        let copper = self.set.copper_count();
        for (l, f) in self.layers.iter_mut().zip(&self.set.files) {
            if !l.own_colour {
                l.colour = default_colour(f.function, copper);
            }
        }
    }

    /// Show only layer `i`; when it already is the only one, show every used layer again.
    pub fn solo(&mut self, i: usize) {
        let alone = self
            .layers
            .iter()
            .enumerate()
            .all(|(k, l)| l.shown == (k == i));
        for (k, l) in self.layers.iter_mut().enumerate() {
            l.shown = if alone {
                self.set.files[k].unused_reason().is_none() && drawable(&self.set, k)
            } else {
                k == i
            };
        }
    }

    /// Choose hit `which` of `hits` and light its net on a worker thread.
    fn pick(&mut self, hits: Vec<FabHit>, which: usize, at: Point, ctx: &egui::Context) {
        let Some(hit) = hits.get(which) else {
            self.picked = None;
            return;
        };
        let mut lit: Vec<FabObject> = match hit.net.as_deref() {
            Some(net) => self.set.net_objects(net),
            None => Vec::new(),
        };
        if lit.is_empty() {
            lit.push(hit.object);
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let lit_objects = lit.len();
        let work = {
            let (set, stop, ctx) = (self.set.clone(), stop.clone(), ctx.clone());
            move || {
                let halt = || stop.load(Ordering::Relaxed);
                let areas = set.object_areas(&lit, DRAW_TOL, &halt);
                let _ = tx.send(AreaMesh::new(&areas));
                ctx.request_repaint();
            }
        };
        let started = std::thread::Builder::new()
            .name("fab-net".into())
            .spawn(work)
            .is_ok();
        self.picked = Some(Picked {
            hits,
            which,
            at,
            lit: None,
            lit_objects,
            rx: started.then_some(rx),
            stop,
        });
    }

    fn poll(&mut self) {
        if let Some(p) = self.picked.as_mut() {
            let got = p.rx.as_ref().map(|rx| rx.try_recv());
            match got {
                Some(Ok(m)) => (p.lit, p.rx) = (Some(Arc::new(m)), None),
                Some(Err(mpsc::TryRecvError::Disconnected)) => p.rx = None,
                _ => {}
            }
        }
    }

    /// The next object under the same click.
    pub fn pick_next(&mut self, ctx: &egui::Context) {
        if let Some(p) = self.picked.take() {
            let n = (p.which + 1) % p.hits.len();
            self.pick(p.hits.clone(), n, p.at, ctx);
        }
    }

    /// Start or stop measuring.
    pub fn measure(&mut self, kind: Option<MeasureKind>) {
        self.measuring = kind;
        self.first = None;
        if kind.is_some() {
            self.picked = None;
        }
    }

    /// A click of a running measurement at `p`; `reach` = how far a click may miss. Returns the Messages line of a
    /// finished one.
    fn measure_click(&mut self, kind: MeasureKind, p: Point, reach: Coord) -> Option<String> {
        let shown = |i: usize| self.layers[i].shown;
        match kind {
            MeasureKind::Points => {
                let p = self.set.snap_centre(p, reach, &shown).unwrap_or(p);
                match self.first.take() {
                    Some(First::Point(a)) => {
                        let m = crate::measure::Measure { a, b: p };
                        self.measures.push(m);
                        self.result = Some(m.message());
                    }
                    _ => {
                        self.first = Some(First::Point(p));
                        return None;
                    }
                }
            }
            MeasureKind::Edges => {
                let hits = self.set.query_at(p, reach, &shown);
                let prefer = match &self.first {
                    Some(First::Object(h)) => Some(h.object.file),
                    _ => self.current,
                };
                let same = hits.iter().position(|h| Some(h.object.file) == prefer);
                let Some(hit) = hits.get(same.unwrap_or(0)).cloned() else {
                    self.result =
                        Some("Measure Clearance: no object of a shown layer there".into());
                    return None;
                };
                let Some(First::Object(a)) = self.first.take() else {
                    self.first = Some(First::Object(Box::new(hit)));
                    return None;
                };
                let of = |h: &FabHit| {
                    format!(
                        "{} of {}",
                        kind_name(h.kind),
                        self.set.files[h.object.file].name
                    )
                };
                let names = format!("{} – {}", of(&a), of(&hit));
                let gap = self.set.edge_clearance(a.object, hit.object);
                self.result = Some(match gap {
                    Some(g) => {
                        if let Some((a, b)) = g.ends {
                            self.measures.push(crate::measure::Measure { a, b });
                        }
                        let touch = if g.distance == 0 { ", they touch" } else { "" };
                        format!(
                            "Measure Clearance: {}{touch} ({names})",
                            crate::measure::both(g.distance)
                        )
                    }
                    None => {
                        let hole = |h: &FabHit| matches!(h.kind, FabKind::Hole | FabKind::Slot);
                        let unknown = [&*a, &hit]
                            .iter()
                            .any(|h| hole(h) && h.diameter.is_none_or(|d| d <= 0));
                        let why = if unknown {
                            "the file does not say the diameter of the hole"
                        } else {
                            "nothing is drawn there"
                        };
                        format!("Measure Clearance: {why} ({names})")
                    }
                });
            }
        }
        self.result.clone()
    }

    /// Centre the view at the typed `x, y` in the shown units.
    fn go_to(&mut self, mil: bool) {
        let unit = if mil {
            units::UNITS_PER_INCH as f64 / 1000.0
        } else {
            units::UNITS_PER_MM as f64
        };
        match parse_xy(&self.goto, unit) {
            Some(p) => {
                self.goto_bad = false;
                self.show_at(p, None);
                self.mark = Some(p);
            }
            None => self.goto_bad = true,
        }
    }

    /// Centre the view at `p`; `around` = what it should show.
    fn show_at(&mut self, p: Point, around: Option<Rect>) {
        let flip = self.flip;
        if let Some(v) = self.view.as_mut() {
            let side = SideView { view: *v, flip };
            if let Some(r) = around.filter(|r| !r.is_empty()) {
                v.fit(side.mirror_rect(r.inflate(units::mm(1.0))), 0.25);
            }
            let c = side.mirror(p);
            v.center = (c.x as f64, c.y as f64);
        }
    }

    /// See the board from the other side; the place in the middle stays.
    pub fn turn(&mut self) {
        self.flip = !self.flip;
        if let Some(v) = self.view.as_mut() {
            v.center.0 = -v.center.0;
        }
    }

    /// The view, for tests and scripts.
    pub fn side(&self) -> Option<SideView> {
        Some(SideView {
            view: self.view?,
            flip: self.flip,
        })
    }
}

fn drawable(set: &FabSet, i: usize) -> bool {
    matches!(
        set.files.get(i).map(|f| &f.content),
        Some(FabContent::Gerber(_) | FabContent::Drill(_))
    )
}

/// `12.5, -3` / `12.5 -3` / `12,5; -3` with `unit` board units per 1.
fn parse_xy(s: &str, unit: f64) -> Option<Point> {
    let s = s.trim();
    let parts: Vec<&str> = if s.contains(';') {
        s.split(';').collect()
    } else if s.contains(',') && !s.contains(' ') || s.contains(", ") {
        s.split(',').collect()
    } else {
        s.split_whitespace().collect()
    };
    let [x, y] = parts.as_slice() else {
        return None;
    };
    let value = |t: &str| -> Option<Coord> {
        let v = t.trim().replace(',', ".").parse::<f64>().ok()? * unit;
        // as far as the reader takes objects
        (v.abs() <= units::mm(10_000.0) as f64).then(|| v.round() as Coord)
    };
    Some(Point::new(value(x)?, value(y)?))
}

/// What an object is called.
pub fn kind_name(k: FabKind) -> &'static str {
    match k {
        FabKind::Hole => "Hole",
        FabKind::Slot => "Slot",
        FabKind::Flash => "Flash",
        FabKind::Track => "Track",
        FabKind::Arc => "Arc",
        FabKind::Region => "Region",
    }
}

/// The functions a user can give a Gerber file (`drill` = a drill file) of a board with `copper` layers.
fn functions(drill: bool, span: Option<(u8, u8)>, copper: u8) -> Vec<(String, FabFunction)> {
    if drill {
        return [("Drill plated", true), ("Drill non-plated", false)]
            .map(|(t, plated)| (t.to_string(), FabFunction::Drill { plated, span }))
            .to_vec();
    }
    let mut v: Vec<(String, FabFunction)> = (0..copper.saturating_add(1).clamp(2, 64))
        .map(|i| (format!("Copper L{}", i + 1), FabFunction::Copper(i)))
        .collect();
    for (side, name) in [(Side::Top, "top"), (Side::Bottom, "bottom")] {
        v.push((format!("Solder mask {name}"), FabFunction::Mask(side)));
        v.push((format!("Legend {name}"), FabFunction::Silk(side)));
        v.push((format!("Paste {name}"), FabFunction::Paste(side)));
    }
    v.push(("Board outline".into(), FabFunction::Profile));
    v.push(("Not a layer of the board".into(), FabFunction::Other));
    v
}

impl FabView {
    /// Start reading `files` (`None` = every file of `folder`) on a worker thread.
    fn open(
        folder: &Path,
        files: Option<Vec<PathBuf>>,
        ctx: Option<egui::Context>,
    ) -> Result<FabView, String> {
        let paths = match &files {
            Some(f) => f.clone(),
            None => files_in(folder)?,
        };
        if paths.is_empty() {
            return Err(format!("No files in {}", folder.display()));
        }
        let (tx, rx) = mpsc::channel::<Loaded>();
        let stop = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new(Progress::default()));
        let (halt, prog) = (stop.clone(), progress.clone());
        let where_ = folder.display().to_string();
        std::thread::Builder::new()
            .name("fab-view".into())
            .spawn(move || {
                let repaint = || {
                    if let Some(c) = &ctx {
                        c.request_repaint();
                    }
                };
                let say = |done: usize, of: usize, what: &str| {
                    if let Ok(mut p) = prog.lock() {
                        *p = Progress {
                            done,
                            of,
                            what: what.to_string(),
                        };
                    }
                    repaint();
                };
                say(0, paths.len(), "reading");
                let (bytes, problems) = read_files(&paths, &halt);
                let set = read_fab_set(&bytes);
                drop(bytes);
                let any = (0..set.files.len()).any(|i| drawable(&set, i));
                let done = if any {
                    let Some(r) = Ready::new(set, &halt, &say) else {
                        return;
                    };
                    Ok((Box::new(r), problems))
                } else {
                    Err(format!("No Gerber or drill file in {where_}"))
                };
                let _ = tx.send(done);
                repaint();
            })
            .map_err(|e| format!("The files could not be read ({e})"))?;
        Ok(FabView {
            folder: folder.to_path_buf(),
            files,
            state: State::Loading(Load { rx, stop, progress }),
            problems: Vec::new(),
            keep: None,
        })
    }

    pub fn ready(&self) -> Option<&Ready> {
        match &self.state {
            State::Ready(r) => Some(r),
            _ => None,
        }
    }

    pub fn ready_mut(&mut self) -> Option<&mut Ready> {
        match &mut self.state {
            State::Ready(r) => Some(r),
            _ => None,
        }
    }

    /// Take what the workers have finished; `wait` = for the reading to end (tests, scripts).
    pub fn poll(&mut self, wait: bool) {
        if let State::Loading(l) = &self.state {
            let got = if wait {
                l.rx.recv().map_err(|_| mpsc::TryRecvError::Disconnected)
            } else {
                l.rx.try_recv()
            };
            match got {
                Ok(Ok((mut r, problems))) => {
                    self.problems = problems;
                    if let Some(k) = self.keep.take() {
                        (r.view, r.flip) = (k.view, k.flip);
                        (r.opacity, r.grid) = (k.opacity, k.grid);
                    }
                    self.state = State::Ready(r);
                }
                Ok(Err(e)) => self.state = State::Failed(e),
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.state =
                        State::Failed("The reading of the files stopped without a result".into())
                }
            }
        }
        if let State::Ready(r) = &mut self.state {
            r.poll();
        }
    }
}

/// Draw the tab `key`. `keys` = it has the keyboard.
pub(crate) fn ui(ui: &mut egui::Ui, key: &str, fab: &mut FabState, keys: bool) -> Vec<Reply> {
    let mut out = Vec::new();
    let Some(d) = fab.views.get_mut(key) else {
        return out;
    };
    let free = keys && fab.esc_free && crate::zoom::waiting(ui.ctx(), &zoom_key(key)).is_none();
    d.poll(false);
    let problems = d.problems.clone();
    match &mut d.state {
        State::Loading(l) => {
            let p = l.progress.lock().map(|p| p.clone()).unwrap_or_default();
            ui.vertical_centered(|ui| {
                ui.add_space(40.0);
                ui.spinner();
                ui.label(if p.done == 0 {
                    "Reading the fabrication files…".to_string()
                } else {
                    format!("Preparing file {} of {}: {}", p.done, p.of, p.what)
                });
                if ui.button("Cancel").clicked() {
                    out.push(Reply::Close);
                }
            });
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        State::Failed(e) => {
            ui.vertical_centered(|ui| {
                ui.add_space(40.0);
                ui.colored_label(crate::theme::palette(ui.ctx()).err, e.as_str());
                if ui
                    .button("Read Again")
                    .on_hover_text("Read the files from the disk once more")
                    .clicked()
                {
                    out.push(Reply::Reload);
                }
            });
        }
        State::Ready(r) => {
            panel::show(ui, key, r, &problems, &mut out);
            canvas::show(ui, key, r, keys, &mut out);
        }
    }
    // Esc: what is running first, then the selection, then the tab
    if free && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        match d.ready_mut() {
            Some(r) if r.first.is_some() => r.first = None,
            Some(r) if r.measuring.is_some() => r.measure(None),
            Some(r) if r.picked.is_some() => r.picked = None,
            _ => out.push(Reply::Close),
        }
    }
    fab.typing = ui.ctx().egui_wants_keyboard_input();
    out
}

/// The entry of the File menu and the button of the Start page; true when clicked.
pub(crate) fn open_button(ui: &mut egui::Ui, text: &str) -> bool {
    ui.button(text)
        .on_hover_text(
            "Look at Gerber, drill and job files of a folder – what the PCB maker receives",
        )
        .clicked()
}

/// File › Fabrication Outputs: how the Gerber files are written – X2 attributes and file names.
pub(crate) fn gerber_items(ui: &mut egui::Ui, fab: &mut FabState) {
    let mut x2 = !fab.gerber_plain;
    ui.checkbox(&mut x2, "Gerber X2 Attributes").on_hover_text(
        "On: the Gerber files name the layer, nets, pins and components. Off: plain Gerber for readers that stop at \
attributes. Order PCB… and output job files always write them.",
    );
    fab.gerber_plain = !x2;
    ui.checkbox(&mut fab.gerber_extensions, "Usual Gerber Extensions (.GTL, .GBL, …)")
        .on_hover_text(
            "On: the files are called <board>.GTL, .GBL, .G1, .GTS … for readers that tell the layers by the file name. \
Off: copper_l1.gbr, mask_top.gbr … Order PCB… and output job files keep their names.",
        );
}

/// File names of the Gerber output of board document `doc`.
pub(crate) fn gerber_names(doc: &str) -> GerberNames {
    let base = Path::new(doc).file_stem().unwrap_or_default();
    GerberNames::with_extensions(&base.to_string_lossy())
}

/// What the user should know about Gerber files with the usual extensions, for Messages: a board name or layers that a
/// reader takes for something else, files of the other naming that are still in `dir`, and files with these extensions
/// that this set does not write – the folder is shared by all boards of a project.
pub(crate) fn gerber_name_notes(
    board: &tr_model::Board,
    names: &GerberNames,
    dir: &Path,
) -> Vec<String> {
    let mut out = Vec::new();
    if let GerberNames::Extensions { base } = names {
        let parts = misleading_parts(base);
        if !parts.is_empty() {
            let parts: Vec<String> = parts.iter().map(|p| format!("\"{p}\"")).collect();
            out.push(format!(
                "[Warning] Gerber file names: the board name \"{base}\" contains {}. A CAM editor that tells layers by \
parts of the file name can take files for the wrong layer – check the layers there, or rename the board document",
                parts.join(", ")
            ));
        }
        let inner = unknown_inner_extensions(board.copper_count());
        if !inner.is_empty() {
            out.push(format!(
                "[Warning] Gerber file names: a CAM editor may not take {} for inner copper – set these layers there",
                inner.join(", ")
            ));
        }
    }
    let described = matches!(names, GerberNames::Layers);
    let mut there: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    there.sort_unstable();
    let first_of = |keep: &dyn Fn(&str) -> bool| {
        let mut found = there.iter().filter(|n| keep(n));
        found.next().map(|one| (one, 1 + found.count()))
    };
    let others = first_of(&|n| match described {
        true => is_layer_extension(n),
        false => tr_out::gerber_layers(board).iter().any(|(_, o)| o == n),
    });
    if let Some((one, count)) = others {
        out.push(format!(
            "[Warning] {}: {count} Gerber files with the other file names are still there ({one}, …). They are older – \
remove them before you send the folder",
            dir.display()
        ));
    }
    if !described {
        let own = tr_out::gerber_layers_named(board, names);
        let foreign = first_of(&|n| {
            is_layer_extension(n)
                && !own
                    .iter()
                    .any(|(_, o)| is_same_output_entry(dir, &there, n, o))
        });
        if let Some((one, count)) = foreign {
            out.push(format!(
                "[Warning] {}: {count} Gerber files of another board or of an older output are still there ({one}, …). \
A reader takes the whole folder for one board – remove them before you send the folder",
                dir.display()
            ));
        }
    }
    out
}

/// Does directory entry `existing` in `dir` refer to the same file that writing `expected` overwrites?
/// Exact spelling matches everywhere; a different spelling matches only when `expected` is not already a separate
/// entry in `there` and the filesystem resolves both paths to the same existing file.
fn is_same_output_entry(dir: &Path, there: &[String], existing: &str, expected: &str) -> bool {
    if existing == expected {
        return true;
    }
    if there.binary_search_by(|s| s.as_str().cmp(expected)).is_ok() {
        return false;
    }
    same_existing_file(&dir.join(existing), &dir.join(expected))
}

#[cfg(unix)]
fn same_existing_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::symlink_metadata(a), std::fs::symlink_metadata(b)) {
        (Ok(ma), Ok(mb)) => ma.dev() == mb.dev() && ma.ino() == mb.ino(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn same_existing_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

/// Does the file name end like one of the usual layer extensions?
fn is_layer_extension(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    ext.is_some_and(|e| {
        e.starts_with('g')
            && !matches!(e.as_str(), "gbr" | "gbrjob" | "ger")
            && is_fabrication_file(Path::new(name))
    })
}

impl TracetiumApp {
    /// The path typed or given to Open: fabrication data opens as its own document (`None` = something else).
    pub(crate) fn open_fab_input(&mut self, input: &str) -> Option<Result<(), String>> {
        let p = open_input::clean_input(input).map(PathBuf::from)?;
        let r = self.open_if_fabrication(&[p])?;
        match &r {
            Ok(()) => {
                self.open_error = None;
                self.show_open = false;
            }
            Err(e) => self.open_error = Some(e.clone()),
        }
        Some(r)
    }

    /// The fabrication files whose tab is the active tab of the focused dock leaf (it gets the keys).
    pub fn focused_fab(&self) -> Option<String> {
        let p = self.dock.focused_leaf()?;
        let l = self.dock.leaf(p).ok()?;
        match l.tabs().get(l.active.0) {
            Some(Tab::FabView(k)) => Some(k.clone()),
            _ => None,
        }
    }

    /// The focused fabrication tab when its files are read (Tools › DFM Check… works on it).
    pub(crate) fn fab_ready(&self) -> Option<String> {
        self.focused_fab()
            .filter(|k| self.fab.views.get(k).is_some_and(|d| d.ready().is_some()))
    }

    /// Is an object chosen in the fabrication tab in front?
    pub(crate) fn fab_has_selection(&self) -> bool {
        self.fab_ready()
            .and_then(|k| self.fab.views.get(&k)?.ready()?.picked.as_ref())
            .is_some()
    }

    /// Open a folder of fabrication files, or one file of it, as a tab. The files of an open one are read again: they
    /// may have been written anew since.
    pub fn open_fabrication(&mut self, path: &Path) -> Result<String, String> {
        let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let folder = if abs.is_dir() {
            abs
        } else if abs.is_file() {
            abs.parent().map(Path::to_path_buf).unwrap_or(abs)
        } else {
            return Err(format!("Not found: {}", path.display()));
        };
        self.open_fab_files(folder, None)
    }

    /// Open several dropped files: those alone when they are of one folder, without the rest of it.
    pub fn open_fabrication_files(&mut self, paths: &[PathBuf]) -> Result<String, String> {
        match paths {
            [one] => self.open_fabrication(one),
            [first, ..] => {
                let folder = first.parent().map(Path::to_path_buf).unwrap_or_default();
                let mut files = paths.to_vec();
                files.sort();
                self.open_fab_files(folder, Some(files))
            }
            [] => Err("No files".into()),
        }
    }

    fn open_fab_files(
        &mut self,
        folder: PathBuf,
        files: Option<Vec<PathBuf>>,
    ) -> Result<String, String> {
        let mut key = folder.to_string_lossy().to_string();
        if let Some(f) = &files {
            key = format!("{key} ({} files)", f.len());
        }
        self.read_fab(&key, &folder, files)?;
        self.show_fab(&key);
        self.fab.folder = Some(folder);
        Ok(key)
    }

    /// Read the files of the tab `key` from the disk. What was found in its former files goes: a running DFM check and
    /// the places of its Messages rows. The same files keep the zoom and the side they were seen from.
    fn read_fab(
        &mut self,
        key: &str,
        folder: &Path,
        files: Option<Vec<PathBuf>>,
    ) -> Result<(), String> {
        let mut d = FabView::open(folder, files, self.egui_ctx.clone())?;
        if let Some(old) = self.fab.views.get(key).filter(|o| o.files == d.files) {
            d.keep = match &old.state {
                State::Ready(r) => Some(Look {
                    view: r.view,
                    flip: r.flip,
                    opacity: r.opacity,
                    grid: r.grid,
                }),
                _ => old.keep,
            };
        }
        if self.fab.views.insert(key.to_string(), d).is_some() {
            self.forget_fab_files(key);
        }
        Ok(())
    }

    /// The files of the tab `key` are gone: what was found in them is no result for files opened there later.
    fn forget_fab_files(&mut self, key: &str) {
        self.dfm_cancel_files(key);
        self.message_targets.forget_fabrication(key);
    }

    fn show_fab(&mut self, key: &str) {
        let tab = Tab::FabView(key.to_string());
        if !self.activate_tab(&tab) {
            self.push_to_document_area(tab);
        }
    }

    pub fn close_fab(&mut self, key: &str) {
        self.windows
            .take(&mut self.dock, &Tab::FabView(key.to_string()));
        self.fab.views.remove(key);
        self.forget_fab_files(key);
    }

    /// Wait for the reading of `key` (tests, scripts).
    pub fn fab_wait(&mut self, key: &str) -> bool {
        match self.fab.views.get_mut(key) {
            Some(d) => {
                d.poll(true);
                d.ready().is_some()
            }
            None => false,
        }
    }

    /// File › Open Fabrication Files…: the window with the folder field, filled with the last folder, else the
    /// folder this project's own Gerber files are written to.
    pub fn open_fab_dialog(&mut self) {
        let path = self
            .fab
            .folder
            .as_ref()
            .map(|p| p.display().to_string())
            .or_else(|| self.dfm_default_folder().filter(|f| Path::new(f).is_dir()))
            .unwrap_or_default();
        self.fab.open = Some(OpenDialog {
            path,
            error: None,
            browse_off: match (&self.folder_picker, &self.folder_picker_unavailable) {
                (None, _) => Some("No system folder dialog here – type or paste the path.".into()),
                (_, Some(why)) => Some(format!(
                    "The system folder dialog is not available ({why}) – type or paste the path."
                )),
                _ => None,
            },
        });
    }

    /// A dropped or typed path that is fabrication data: opens it. `None` = it is something else.
    pub(crate) fn open_if_fabrication(&mut self, paths: &[PathBuf]) -> Option<Result<(), String>> {
        if let [one] = paths {
            if is_fabrication_folder(one) {
                return Some(self.open_fabrication(one).map(|_| ()));
            }
        }
        let (fab, other): (Vec<PathBuf>, Vec<PathBuf>) = paths
            .iter()
            .cloned()
            .partition(|p| p.is_file() && is_fabrication_file(p));
        // a project among them is what the user opens
        if fab.is_empty() || other.iter().any(|p| open_input::resolve_path(p).is_ok()) {
            return None;
        }
        let r = self.open_fabrication_files(&fab).map(|_| ());
        if r.is_ok() && !other.is_empty() {
            let names: Vec<String> = other
                .iter()
                .filter_map(|p| Some(p.file_name()?.to_string_lossy().to_string()))
                .collect();
            self.messages.push(format!(
                "[Info] not opened with the fabrication files: {}",
                names.join(", ")
            ));
        }
        Some(r)
    }

    /// Start of a frame: the keys of the tab, and tabs of a stored layout that have no files any more.
    pub(crate) fn fab_keys(&mut self, ui: &mut egui::Ui) {
        let stale: Vec<Tab> = self
            .dock
            .iter_all_tabs()
            .filter_map(|(_, t)| match t {
                Tab::FabView(k) if !self.fab.views.contains_key(k) => Some(t.clone()),
                _ => None,
            })
            .collect();
        for t in stale {
            self.windows.take(&mut self.dock, &t);
        }
        self.fab.esc_free = !self.fab.typing && !egui::Popup::is_any_open(ui.ctx());
        let Some(k) = self.focused_fab() else {
            return;
        };
        if self.close_prompt.is_some() {
            return;
        }
        let (close, measure) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::CTRL, egui::Key::F4),
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::M),
            )
        });
        if close {
            self.close_fab(&k);
        } else if measure {
            if let Some(r) = self.fab.views.get_mut(&k).and_then(FabView::ready_mut) {
                let on = r.measuring == Some(MeasureKind::Points);
                r.measure((!on).then_some(MeasureKind::Points));
            }
        }
    }

    /// What a tab asked for.
    pub(crate) fn fab_reply(&mut self, key: &str, reply: Reply) {
        match reply {
            Reply::Message(m) => self.messages.push(m),
            Reply::Dfm => self.open_dfm_dialog_for_files(key),
            Reply::Close => self.close_fab(key),
            Reply::Reload => {
                let Some(d) = self.fab.views.get(key) else {
                    return;
                };
                let (folder, files) = (d.folder.clone(), d.files.clone());
                if let Err(e) = self.read_fab(key, &folder, files) {
                    self.messages.push(format!("[Error] {e}"));
                }
            }
        }
    }

    /// A Messages row of a DFM check of open files: its tab comes to the front and shows the place.
    pub(crate) fn fab_show_place(&mut self, key: &str, at: Point, bbox: Rect) -> bool {
        self.show_fab_if_open(key) && {
            let r = self.fab.views.get_mut(key).and_then(FabView::ready_mut);
            r.is_some_and(|r| {
                r.show_at(at, Some(bbox));
                r.mark = Some(at);
                true
            })
        }
    }

    fn show_fab_if_open(&mut self, key: &str) -> bool {
        let open = self.fab.views.contains_key(key);
        if open {
            self.show_fab(key);
        }
        open
    }

    /// The Open Fabrication Files window.
    pub(crate) fn fab_window(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.fab.open.take() else {
            return;
        };
        let (mut open, mut go, mut cancel, mut browse) = (true, false, false, false);
        let dlg = dialog_window(ctx, "Open Fabrication Files")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label("Folder with the Gerber, drill and job files, or one of the files:");
                ui.horizontal(|ui| {
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut d.path)
                            .desired_width(420.0)
                            .hint_text("path to the folder"),
                    );
                    go |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let b = ui.add_enabled(d.browse_off.is_none(), egui::Button::new("Browse…"));
                    let b = match &d.browse_off {
                        Some(why) => b.on_disabled_hover_text(why.as_str()),
                        None => b.on_hover_text("Choose the folder in the system dialog"),
                    };
                    browse = b.clicked();
                });
                if let Some(why) = &d.browse_off {
                    ui.weak(why.as_str());
                }
                if let Some(e) = &d.error {
                    ui.colored_label(crate::theme::palette(ui.ctx()).err, e);
                }
                ui.weak("The files are only read. Dropping them on the window opens them too.");
                ui.horizontal(|ui| {
                    go |= ui
                        .add_enabled(!d.path.trim().is_empty(), egui::Button::new("Open"))
                        .on_disabled_hover_text("Type the path of the folder or use Browse…")
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        crate::esc_closes(ctx, &dlg, &mut open);
        if !open || cancel {
            return;
        }
        if browse {
            let start = open_input::clean_input(&d.path)
                .map(PathBuf::from)
                .filter(|p| p.is_dir())
                .or_else(|| self.last_folder());
            match self.folder_picker.map(|pick| pick(start.as_deref())) {
                Some(Ok(Some(dir))) => {
                    d.path = dir.display().to_string();
                    go = true;
                }
                Some(Err(why)) => {
                    d.browse_off = Some(format!(
                        "The system folder dialog is not available ({why}) – type or paste the path."
                    ));
                    self.folder_picker_unavailable = Some(why);
                }
                _ => {}
            }
        }
        if go {
            let path = open_input::clean_input(&d.path).unwrap_or_default();
            match self.open_fabrication(Path::new(&path)) {
                Ok(_) => return,
                Err(e) => d.error = Some(e),
            }
        }
        self.fab.open = Some(d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_file_is_read_only_when_it_looks_like_fabrication_data() {
        let (note, gerber) = (Path::new("a.log"), Path::new("a.gtl"));
        let mb = 1024 * 1024;
        assert!(too_large(note, 3 * mb, 0, b"hello").is_none());
        assert!(too_large(note, 5 * mb, 0, b"hello").is_some());
        assert!(too_large(note, 5 * mb, 0, b"G04 top*\n%FSLAX46Y46*%").is_none());
        assert!(too_large(note, 5 * mb, 0, b"M48\nMETRIC").is_none());
        assert!(too_large(gerber, 5 * mb, 0, b"hello").is_none());
        assert!(too_large(gerber, 513 * mb, 0, b"%FSLAX46Y46*%").is_some());
        // the files of a set together
        assert!(too_large(gerber, 100 * mb, 1900 * mb, b"%FSLAX46Y46*%").is_none());
        assert!(too_large(gerber, 100 * mb, 2000 * mb, b"%FSLAX46Y46*%").is_some());
    }

    #[test]
    fn coordinates_to_go_to_are_read_with_every_usual_separator() {
        let mm = units::UNITS_PER_MM as f64;
        for s in ["12.5, -3", "12.5 -3", "12.5,-3", "12,5; -3", " 12.5 ;-3 "] {
            assert_eq!(parse_xy(s, mm), Some(Point::mm(12.5, -3.0)), "{s}");
        }
        for s in ["", "1", "1,2,3", "a, b", "1e99, 0", "nan 0"] {
            assert_eq!(parse_xy(s, mm), None, "{s}");
        }
    }

    #[test]
    fn fabrication_files_are_known_by_their_extension() {
        for yes in ["a.gbr", "A.GTL", "x.g2", "x.GM13", "job.gbrjob", "p.drl"] {
            assert!(is_fabrication_file(Path::new(yes)), "{yes}");
        }
        for no in [
            "a.PcbDoc",
            "a",
            "a.gz",
            "a.g0",
            "a.g64",
            "a.gm0",
            "missing.txt",
        ] {
            assert!(!is_fabrication_file(Path::new(no)), "{no}");
        }
    }

    #[test]
    fn the_tab_is_named_after_the_folder() {
        assert_eq!(title("/a/b/Gerber"), "Fabrication – Gerber");
        assert_eq!(title("C:\\b\\Out (3 files)"), "Fabrication – Out (3 files)");
    }

    /// A tab whose worker is still busy: the window goes on, Cancel closes the tab; a worker that stops is said.
    #[test]
    fn the_window_goes_on_while_the_files_are_read() {
        use egui_kittest::kittest::Queryable;
        let (tx, rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let progress = Progress {
            done: 2,
            of: 9,
            what: "a.gbr".into(),
        };
        let mut fab = FabState::default();
        fab.views.insert(
            "k".into(),
            FabView {
                folder: PathBuf::from("k"),
                files: None,
                state: State::Loading(Load {
                    rx,
                    stop: stop.clone(),
                    progress: Arc::new(Mutex::new(progress)),
                }),
                problems: Vec::new(),
                keep: None,
            },
        );
        let mut h = egui_kittest::Harness::new_ui_state(
            |ui, (fab, out): &mut (FabState, Vec<Reply>)| {
                out.extend(super::ui(ui, "k", fab, false))
            },
            (fab, Vec::new()),
        );
        h.run_steps(5);
        assert!(h.query_by_label("Preparing file 2 of 9: a.gbr").is_some());
        h.get_by_label("Cancel").click();
        h.run_steps(2);
        assert_eq!(h.state().1, [Reply::Close]);
        drop(tx);
        h.run_steps(2);
        assert!(h.query_by_label("Read Again").is_some());
        assert!(stop.load(Ordering::Relaxed), "the worker is told to stop");
    }
}
