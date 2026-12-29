//! The live link to a running SolidCraft. Boards are placed in the design that is open there as components linked to
//! their files in the Tracetium project ([`crate::solidcraft`] reads them inside SolidCraft); after a save SolidCraft
//! is told to read them again. What is drawn in the design stays.
//!
//! SolidCraft listens on this computer only and only when its user has switched it on (Preferences › Assistant ›
//! Agents through MCP). Each request is one line of JSON, each answer too; the first one carries the token of the
//! running program, which it keeps in a file only its user can read.
//!
//! The other way nothing is written: a board that was moved in the design ([`Row::at`]) or cut there
//! ([`Row::outline`]) is only told, the user takes it over in the application or not.
//!
//! The design itself says what is linked to what, so nothing is stored here: a component belongs to a board of an
//! assembly when it is linked to the board's file and has the designator of the board as its name.

use crate::snapshot::{Transform4x4, IDENTITY_4X4};
use crate::solidcraft_outline as outline;
pub use crate::solidcraft_outline::same as same_outline;
use crate::source::{listed_file, matrix};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};
use tr_model::assembly::{check_origin, Transform, ROTATION_ONE};
use tr_model::our_id::OurId;
use tr_model::shape::Contour;

/// The id of our plugin in SolidCraft (`plugin.json` of `tr-solidcraft-plugin`).
pub const PLUGIN: &str = "tracetium";

/// The longest a command may take: a large board is read in some ten seconds.
const COMMAND_TIME: Duration = Duration::from_secs(300);
/// A command that failed is tried again after this.
const RETRY: Duration = Duration::from_secs(10);
/// How long the first answer may take: another program may listen on the port of a SolidCraft that was killed.
const FIRST_ANSWER: Duration = Duration::from_secs(5);
/// Another design came to the front while something was to be done in the one before.
const OTHER_DESIGN: &str = "another design came to the front in SolidCraft";
/// The design is looked at again after this even when nothing says that it changed.
const LOOK_AGAIN: Duration = Duration::from_secs(5);
/// SolidCraft reads linked files of a design it opened from a file only below the folder of that design.
const NOT_ALLOWED: &str =
    "SolidCraft reads linked files only from the folder of the design and below: save the design \
     in a folder that holds all the board projects";
/// Longest answer that is read.
const MAX_ANSWER: u64 = 256 << 20;

// ---------------------------------------------------------------------------
// The connection

/// Why there is no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkError {
    /// No SolidCraft that lets programs connect.
    NotRunning,
    /// The connection broke.
    Lost(String),
    /// SolidCraft said no.
    Refused(String),
}

impl std::fmt::Display for LinkError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LinkError::NotRunning => {
                f.write_str("SolidCraft is not running or does not let programs connect")
            }
            LinkError::Lost(why) => write!(f, "the connection to SolidCraft was lost: {why}"),
            LinkError::Refused(why) => f.write_str(why),
        }
    }
}

/// An open connection.
pub struct Channel {
    stream: BufReader<TcpStream>,
    token: String,
    next: u64,
}

impl Channel {
    /// Connects to the SolidCraft that was started last.
    pub fn open() -> Result<Channel, LinkError> {
        let dir = control_dir().ok_or(LinkError::NotRunning)?;
        Channel::open_in(&dir)
    }

    /// [`Channel::open`] with the folder where SolidCraft keeps the ports and tokens of its running windows.
    pub fn open_in(dir: &Path) -> Result<Channel, LinkError> {
        let mut last = LinkError::NotRunning;
        for (port, token) in windows(dir) {
            let at = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
            let Ok(stream) = TcpStream::connect_timeout(&at, Duration::from_secs(2)) else {
                continue;
            };
            let _ = stream.set_read_timeout(Some(FIRST_ANSWER));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
            let mut channel = Channel {
                stream: BufReader::new(stream),
                token,
                next: 0,
            };
            // the token file may be left over from a program that was killed
            match channel.request("document.revision", json!({})) {
                Ok(_) => {
                    let stream = channel.stream.get_ref();
                    let _ = stream.set_read_timeout(Some(COMMAND_TIME));
                    return Ok(channel);
                }
                Err(e) => last = e,
            }
        }
        Err(match last {
            LinkError::Refused(why) => LinkError::Refused(why),
            _ => LinkError::NotRunning,
        })
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, LinkError> {
        self.next += 1;
        let id = self.next;
        let mut line =
            json!({"id": id, "method": method, "params": params, "token": self.token}).to_string();
        line.push('\n');
        let lost = |e: std::io::Error| LinkError::Lost(e.to_string());
        self.stream
            .get_mut()
            .write_all(line.as_bytes())
            .map_err(lost)?;
        loop {
            let mut answer = Vec::new();
            let mut limited = std::io::Read::take(&mut self.stream, MAX_ANSWER);
            limited.read_until(b'\n', &mut answer).map_err(lost)?;
            if answer.last() != Some(&b'\n') {
                return Err(LinkError::Lost("it closed the connection".into()));
            }
            let mut answer: Value =
                serde_json::from_slice(&answer).map_err(|e| LinkError::Lost(e.to_string()))?;
            if answer["id"].as_u64() != Some(id) {
                continue;
            }
            if answer["ok"].as_bool() == Some(true) {
                return Ok(answer["result"].take());
            }
            let why = answer["error"].as_str().unwrap_or("no reason given");
            return Err(LinkError::Refused(why.to_string()));
        }
    }

    /// Runs a command in the design in front.
    pub fn run(&mut self, command: &str, params: Value) -> Result<Value, LinkError> {
        self.request(
            "engine.execute",
            json!({"command": command, "params": params}),
        )
    }
}

/// The folder where SolidCraft keeps the ports and tokens of its running windows.
fn control_dir() -> Option<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if let Some(dir) = var("SOLIDCRAFT_CONTROL_DIR") {
        return Some(dir);
    }
    if cfg!(windows) {
        return Some(var("LOCALAPPDATA")?.join("SolidCraft").join("control"));
    }
    let home = var("HOME")?;
    Some(if cfg!(target_os = "macos") {
        home.join("Library/Application Support/SolidCraft/control")
    } else {
        var("XDG_DATA_HOME")
            .unwrap_or_else(|| home.join(".local/share"))
            .join("solidcraft/control")
    })
}

/// Port and token of every window, the one started last first. The end points of the chat inside SolidCraft are kept
/// in the same folder and are not for other programs; the `.pid` file tells them apart.
fn windows(dir: &Path) -> Vec<(u16, String)> {
    let mut found: Vec<(SystemTime, u16, String)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|f| {
            let path = f.path();
            let port = path
                .file_name()?
                .to_str()?
                .strip_suffix(".token")?
                .parse()
                .ok()?;
            let pid = std::fs::read_to_string(path.with_extension("pid")).ok()?;
            if pid.split_whitespace().last() != Some("control") {
                return None;
            }
            let token = std::fs::read_to_string(&path).ok()?.trim().to_string();
            Some((f.metadata().ok()?.modified().ok()?, port, token))
        })
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found
        .into_iter()
        .map(|(_, port, token)| (port, token))
        .collect()
}

// ---------------------------------------------------------------------------
// What a document has in it

/// A board or a mechanical part of a document.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// Stays when the designator changes; `None`: a board opened alone.
    pub id: Option<OurId>,
    /// The designator in the assembly, or the name of the board file.
    pub name: String,
    pub file: PathBuf,
    pub place: Transform4x4,
    /// A STEP file of the assembly; `false`: a board.
    pub part: bool,
}

/// The boards and parts of a document, and the lines about what is left out.
pub type Contents = (Vec<Item>, Vec<String>);

/// The boards and parts of a saved document (`.PcbDoc`, `.TrMbd`), and one line for each that the link does not take.
pub fn items_of(doc: &Path) -> Result<Contents, String> {
    let ends = |p: &Path, e: &str| p.extension().is_some_and(|x| x.eq_ignore_ascii_case(e));
    let mut left_out = Vec::new();
    let mut items = Vec::new();
    let mut take = |item: Item| {
        if item.part || ends(&item.file, "pcbdoc") {
            items.push(item);
        } else {
            left_out.push(format!(
                "{}: a .kicad_pcb board is not placed in SolidCraft yet",
                item.name
            ));
        }
    };
    if !ends(doc, "trmbd") {
        let stem = doc.file_stem().unwrap_or_default();
        take(Item {
            id: None,
            name: stem.to_string_lossy().into_owned(),
            file: doc.to_path_buf(),
            place: IDENTITY_4X4,
            part: false,
        });
        return Ok((items, left_out));
    }
    let bytes = std::fs::read(doc).map_err(|e| e.to_string())?;
    let asm = tr_model::assembly::Assembly::from_bytes(&bytes).map_err(|e| e.to_string())?;
    let dir = doc.parent().unwrap_or(Path::new(""));
    let below = |p: &str| p.split('/').fold(dir.to_path_buf(), |p, s| p.join(s));
    for b in asm.boards() {
        let project = below(&b.project);
        take(Item {
            id: Some(b.id()),
            name: b.designator.clone(),
            file: listed_file(project.parent().unwrap_or(Path::new("")), &b.board),
            place: matrix(&b.transform),
            part: false,
        });
    }
    for p in asm.parts() {
        take(Item {
            id: Some(p.id()),
            name: p.designator.clone(),
            file: below(&p.file),
            place: matrix(&p.transform),
            part: true,
        });
    }
    // the file has them in the order of their random IDs
    items.sort_by(|a, b| {
        (a.part.cmp(&b.part)).then_with(|| tr_model::assembly::pin_order(&a.name, &b.name))
    });
    if asm.harnesses().next().is_some() {
        left_out.push("The cables are not placed in SolidCraft yet".to_string());
    }
    Ok((items, left_out))
}

// ---------------------------------------------------------------------------
// The design in SolidCraft

/// A component of the design that is linked to a file.
#[derive(Debug, Clone, PartialEq)]
struct Linked {
    id: u64,
    name: String,
    file: PathBuf,
    /// The file is not the one the design has read last.
    changed: bool,
    /// Why SolidCraft does not get to the file.
    closed: Option<String>,
    /// Read by our plugin. A STEP file SolidCraft reads itself, though only when its window comes to the front.
    ours: bool,
    /// The placement, when there is exactly one, in the design itself.
    at: Option<(u64, Transform4x4)>,
    /// The body of the board itself, for a board.
    board: Option<String>,
}

fn linked(links: &Value, components: &Value) -> Vec<Linked> {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let mut places: BTreeMap<u64, Vec<Value>> = BTreeMap::new();
    let mut boards: BTreeMap<u64, String> = BTreeMap::new();
    for c in list(&components["components"]) {
        if let Some(id) = c["id"].as_u64() {
            places.insert(id, list(&c["occurrences"]));
            // our plugin names it so; SolidCraft numbers the names of a design with several boards
            let bodies = list(&c["bodies"]);
            let board = bodies.iter().filter_map(Value::as_str);
            let mut board = board.filter(|b| *b == "PCB" || b.starts_with("PCB ("));
            boards.extend(board.next().map(|b| (id, b.to_string())));
        }
    }
    let one = |l: &Value| -> Option<Linked> {
        let id = l["component"].as_u64()?;
        let at = match places.get(&id).map(Vec::as_slice) {
            Some([o]) if o["parent"].as_u64() == Some(0) => {
                Some((o["id"].as_u64()?, by_rows(&o["transform"])?))
            }
            _ => None,
        };
        Some(Linked {
            id,
            name: l["name"].as_str().unwrap_or_default().to_string(),
            file: same_file(Path::new(l["file"].as_str()?)),
            changed: l["changed"].as_bool() == Some(true),
            closed: match l["state"].as_str() {
                None => None,
                Some("not_allowed") => Some(NOT_ALLOWED.to_string()),
                Some(state) => Some(l["reason"].as_str().unwrap_or(state).to_string()),
            },
            ours: l["importer"]["plugin"].as_str() == Some(PLUGIN),
            at,
            board: boards.get(&id).cloned(),
        })
    };
    list(&links["links"]).iter().filter_map(one).collect()
}

/// SolidCraft lists a matrix by columns and leaves the identity out.
fn by_rows(m: &Value) -> Option<Transform4x4> {
    if m.is_null() {
        return Some(IDENTITY_4X4);
    }
    let mut out = IDENTITY_4X4;
    for (r, row) in out.iter_mut().enumerate() {
        for (c, v) in row.iter_mut().enumerate() {
            *v = m.get(c)?.get(r)?.as_f64()?;
        }
    }
    Some(out)
}

/// The first three rows, as the commands take them.
fn rows(m: &Transform4x4) -> Vec<f64> {
    m[..3].iter().flatten().copied().collect()
}

/// The placement as an assembly stores it; `None` when it cannot.
fn stored(m: &Transform4x4) -> Option<Transform> {
    let origin = [0, 1, 2].map(|i| (m[i][3] * tr_model::units::UNITS_PER_MM as f64).round() as i64);
    let turn = |i: usize| [0, 1, 2].map(|k| (m[i][k] * ROTATION_ONE as f64).round() as i64);
    let t = Transform {
        origin,
        rotation: [turn(0), turn(1), turn(2)],
    };
    (check_origin(origin).is_ok() && t.check().is_ok()).then_some(t)
}

/// Whether two placements are the same to a tenth of a micrometre and a ten-thousandth of a degree.
fn same_place(a: &Transform4x4, b: &Transform4x4) -> bool {
    (0..3).all(|r| (0..4).all(|c| (a[r][c] - b[r][c]).abs() < if c == 3 { 1e-4 } else { 2e-6 }))
}

/// One spelling of a path, for comparing.
fn same_file(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

type Stamp = Option<(SystemTime, u64)>;

fn stamp(p: &Path) -> Stamp {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}

// ---------------------------------------------------------------------------
// The link

/// Our plugin in SolidCraft.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Plugin {
    #[default]
    Unknown,
    Missing,
    /// Another version than the one that comes with this Tracetium.
    Other(String),
    /// Switched off in SolidCraft.
    Off,
    Ready,
}

/// How a board or a part of a document is in the design.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    NotThere,
    /// As in the last saved document.
    Same,
    /// The design has it in another place.
    Elsewhere,
    /// The file changed and SolidCraft has not read it yet; the reason when it could not.
    Older(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The board or part in the assembly; `None`: a board opened alone.
    pub id: Option<OurId>,
    pub name: String,
    pub file: PathBuf,
    pub place: Place,
    /// Where the design has it, when that is elsewhere ([`Place::Elsewhere`]) and the assembly could have it there too.
    pub at: Option<Transform>,
    /// The placement in the saved assembly.
    pub saved: Transform,
    /// What became of the board in the design when it was cut there.
    pub outline: Option<Outline>,
}

/// The outline of a board that is not that of its file any more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outline {
    /// In the coordinates of the board, or why it cannot be taken over.
    pub new: Result<Contour, String>,
    /// The design has more holes in the board than the file; they are not taken over.
    pub holes: bool,
    /// The outline in the saved file.
    pub saved: Contour,
}

/// The outline of a board file.
#[derive(Debug, Clone)]
struct BoardFile {
    outline: Contour,
    thickness: f64,
    holes: usize,
}

/// What is known after a [`LiveLink::look`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    pub connected: bool,
    /// SolidCraft is there and does not answer as it should.
    pub trouble: Option<String>,
    pub plugin: Plugin,
    /// The name of the design in front.
    pub design: String,
    /// The file of that design, once it is saved.
    pub design_file: Option<PathBuf>,
    /// Each document, or why it cannot be read.
    pub docs: BTreeMap<PathBuf, Result<DocStatus, String>>,
}

/// A document next to the design.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocStatus {
    pub rows: Vec<Row>,
    /// What the link does not take, a line each.
    pub left_out: Vec<String>,
}

/// What [`LiveLink::place`] does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Do {
    /// Place what the design does not have.
    Add,
    /// Put what the design has where the document has it.
    Move,
}

/// The items of a document as they were last handed to a design.
type Baseline = HashMap<Option<OurId>, (String, Transform4x4)>;

/// The connection and what it remembers while the program runs.
#[derive(Default)]
pub struct LiveLink {
    channel: Option<Channel>,
    /// [`control_dir`] when not given.
    dir: Option<PathBuf>,
    /// The version of the plugin that comes with this program; empty: it comes without.
    version: String,
    plugin: Plugin,
    looked: Option<Instant>,
    /// The state of the design that `links` shows.
    seen: Value,
    design: String,
    design_file: Option<PathBuf>,
    links: Vec<Linked>,
    /// Files with the state two looks ago and one look ago.
    stamps: BTreeMap<PathBuf, (Stamp, bool)>,
    items: BTreeMap<PathBuf, (Stamp, Result<Contents, String>)>,
    /// (design, document) → what the design got from it.
    given: BTreeMap<(String, PathBuf), Baseline>,
    /// Component → when to try again, and why it failed.
    failed: BTreeMap<(String, u64), (Instant, String)>,
    /// (design, document, item) → when to place or move it again, and why SolidCraft refused.
    refused: BTreeMap<(String, PathBuf, String), (Instant, String)>,
    /// (design, document, item) that was moved on both sides; it is left to the user.
    both: BTreeSet<(String, PathBuf, String)>,
    /// (design, component) of an item that was taken out of its document; another one may have its designator now.
    left: BTreeSet<(String, u64)>,
    /// Board files as they were read last.
    boards: BTreeMap<PathBuf, (Stamp, Option<BoardFile>)>,
    /// The state of the design and the files `outlines` was made from.
    outlines_of: (Value, Vec<Stamp>),
    /// Component → its outline, where that is another one than in the file.
    outlines: BTreeMap<u64, Outline>,
}

impl LiveLink {
    /// `version`: that of the plugin package that comes with this program.
    pub fn new(version: &str) -> LiveLink {
        LiveLink {
            version: version.to_string(),
            ..Default::default()
        }
    }

    /// Looks for running windows in `dir`, for a test.
    pub fn in_dir(mut self, dir: &Path) -> LiveLink {
        self.dir = Some(dir.to_path_buf());
        self
    }

    fn run(&mut self, command: &str, params: Value) -> Result<Value, LinkError> {
        let r = self
            .channel
            .as_mut()
            .ok_or(LinkError::NotRunning)?
            .run(command, params);
        if matches!(r, Err(LinkError::Lost(_))) {
            self.channel = None;
        }
        r
    }

    fn connect(&mut self) -> Result<(), LinkError> {
        if self.channel.is_some() {
            return Ok(());
        }
        (self.plugin, self.looked, self.seen) = (Plugin::Unknown, None, Value::Null);
        self.channel = Some(match &self.dir {
            Some(dir) => Channel::open_in(dir)?,
            None => Channel::open()?,
        });
        Ok(())
    }

    fn document(&self) -> String {
        self.seen["document_id"]
            .as_str()
            .unwrap_or_default()
            .to_string()
    }

    /// Whether `file` is as it was at the last look: nobody is writing it.
    fn settled(&mut self, file: &Path) -> bool {
        let now = stamp(file);
        let known = self
            .stamps
            .entry(file.to_path_buf())
            .or_insert((None, false));
        *known = (now, known.0 == now);
        known.1 && now.is_some()
    }

    /// The items of `doc` as saved. While the file is written they stay as they were.
    fn items(&mut self, doc: &Path) -> Result<Contents, String> {
        let now = stamp(doc);
        let settled = self.settled(doc);
        let known = self.items.get(doc);
        if known.is_none_or(|k| settled && k.0 != now) {
            self.items.insert(doc.to_path_buf(), (now, items_of(doc)));
        }
        self.items[doc].1.clone()
    }

    /// Whether `design` is still in front. The commands go to the design in front, whichever it is.
    fn in_front(&mut self, design: &str) -> Result<bool, LinkError> {
        let now = self.run("document.revision", json!({}))?;
        Ok(now["document_id"].as_str().unwrap_or_default() == design)
    }

    /// Reads which components are linked. Asks only when something may have changed.
    fn look_at_design(&mut self, force: bool) -> Result<(), LinkError> {
        let now = self.run("document.revision", json!({}))?;
        let old = self.looked.is_none_or(|t| t.elapsed() > LOOK_AGAIN);
        if !force && !old && now == self.seen {
            return Ok(());
        }
        if now["document_id"] != self.seen["document_id"] || old {
            let list = self.run("document.list", json!({}))?;
            let documents = list["documents"].as_array();
            let front = documents
                .into_iter()
                .flatten()
                .find(|d| d["active"] == true);
            let text = |k: &str| front.and_then(|d| d[k].as_str());
            self.design_file = text("path").map(PathBuf::from);
            // the name of a saved design is not always that of its file, which is what the user sees
            let file = self.design_file.as_deref().and_then(Path::file_stem);
            let file = file.map(|n| n.to_string_lossy().into_owned());
            self.design = file
                .or(text("name").map(str::to_string))
                .unwrap_or("Untitled".into());
        }
        let links = self.run("component.links", json!({}))?;
        let components = self.run("component.list", json!({"compact": true, "bodies": true}))?;
        self.links = linked(&links, &components);
        self.sort_left();
        self.seen = now;
        // read again by hand, or deleted: the reason is out of date
        let design = self.document();
        let links = &self.links;
        self.failed
            .retain(|(d, id), _| *d != design || links.iter().any(|l| l.id == *id && l.changed));
        self.looked = Some(Instant::now());
        Ok(())
    }

    fn look_at_plugin(&mut self) -> Result<(), LinkError> {
        if self.plugin == Plugin::Ready && self.looked.is_some_and(|t| t.elapsed() < LOOK_AGAIN) {
            return Ok(());
        }
        let list = self.run("plugin.list", json!({}))?;
        let ours = list["plugins"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|p| p["manifest"]["id"].as_str() == Some(PLUGIN));
        self.plugin = match ours {
            None => Plugin::Missing,
            Some(p) => match p["manifest"]["version"].as_str().unwrap_or_default() {
                v if !self.version.is_empty() && v != self.version => Plugin::Other(v.to_string()),
                _ if p["disabled"].as_bool() == Some(true) => Plugin::Off,
                _ => Plugin::Ready,
            },
        };
        Ok(())
    }

    /// The component of `item`: linked to its file and named after it. A board opened alone has no designator, there
    /// the file is enough.
    fn component(&self, item: &Item, alone: bool) -> Option<&Linked> {
        let file = same_file(&item.file);
        let of_file = || self.links.iter().filter(|l| l.file == file);
        of_file()
            .find(|l| l.name == item.name)
            .or_else(|| of_file().next().filter(|_| alone))
    }

    /// The first component with a name is taken for the item: those of items that are gone come last.
    fn sort_left(&mut self) {
        let design = self.document();
        let left = &self.left;
        self.links
            .sort_by_key(|l| left.contains(&(design.clone(), l.id)));
    }

    /// The component of a file with exactly this name.
    fn named(&self, name: &str, file: &Path) -> Option<&Linked> {
        let file = same_file(file);
        let is = |l: &&Linked| l.name == name && l.file == file;
        self.links.iter().find(is)
    }

    /// One look at everything: connects, has SolidCraft read again what was saved, moves what was moved in `docs` (the
    /// open boards and assemblies), and places what was added to an assembly that is already in the design. Call it
    /// about once a second. The lines are for the user: what was done and what went wrong. Without `update` it only
    /// looks.
    pub fn look(&mut self, docs: &[PathBuf], update: bool) -> (Status, Vec<String>) {
        let mut said = Vec::new();
        let r = self.look_now(docs, update, &mut said);
        let mut status = Status {
            connected: self.channel.is_some(),
            plugin: self.plugin.clone(),
            design: self.design.clone(),
            design_file: self.design_file.clone(),
            ..Default::default()
        };
        if let Err(LinkError::Refused(why) | LinkError::Lost(why)) = r {
            status.trouble = Some(why);
        }
        if !status.connected {
            (status.plugin, self.links) = (Plugin::Unknown, Vec::new());
            self.outlines.clear();
        }
        for doc in docs {
            let items = match self.items.get(doc) {
                Some((_, items)) => items.clone(),
                None => self.items(doc),
            };
            let alone = is_board(doc);
            let state = items.map(|(items, left_out)| {
                let row = |i: &Item| {
                    let place = self.place_of(i, alone);
                    let there = self.component(i, alone);
                    let at = there.and_then(|l| l.at.as_ref());
                    Row {
                        id: i.id,
                        name: i.name.clone(),
                        file: i.file.clone(),
                        at: at
                            .filter(|_| place == Place::Elsewhere)
                            .and_then(|(_, m)| stored(m)),
                        saved: stored(&i.place).unwrap_or_default(),
                        outline: there.and_then(|l| self.outlines.get(&l.id)).cloned(),
                        place,
                    }
                };
                let rows = items.iter().map(row).collect();
                DocStatus { rows, left_out }
            });
            status.docs.insert(doc.clone(), state);
        }
        (status, said)
    }

    fn place_of(&self, item: &Item, alone: bool) -> Place {
        let Some(l) = self.component(item, alone) else {
            return Place::NotThere;
        };
        if let Some(why) = &l.closed {
            return Place::Older(why.clone());
        }
        if let Some((_, why)) = self.failed.get(&(self.document(), l.id)) {
            return Place::Older(why.clone());
        }
        match &l.at {
            _ if l.changed => Place::Older(String::new()),
            Some((_, at)) if !alone && !same_place(at, &item.place) => Place::Elsewhere,
            _ => Place::Same,
        }
    }

    fn look_now(
        &mut self,
        docs: &[PathBuf],
        update: bool,
        said: &mut Vec<String>,
    ) -> Result<(), LinkError> {
        self.connect()?;
        self.look_at_plugin()?;
        // a saved file does not change the design, so its links are asked for again
        let files: BTreeSet<PathBuf> = self.links.iter().map(|l| l.file.clone()).collect();
        let mut force = false;
        let mut busy = BTreeSet::new();
        for f in files {
            let before = self.stamps.get(&f).map(|s| s.0);
            if !self.settled(&f) {
                busy.insert(f.clone());
            }
            force |= before.is_some_and(|b| b != stamp(&f));
        }
        self.look_at_design(force || !busy.is_empty())?;
        if !update {
            for doc in docs {
                // switched on later, the changes made until then are for the user to decide
                self.given.remove(&(self.document(), doc.clone()));
                let _ = self.items(doc);
            }
        } else {
            self.read_again(&busy, docs, said)?;
            for doc in docs {
                self.follow(doc, said)?;
            }
        }
        self.look_at_outlines(docs, &busy)
    }

    /// Reads the boards that were cut in the design. Asks only when the design or a file changed.
    fn look_at_outlines(
        &mut self,
        docs: &[PathBuf],
        busy: &BTreeSet<PathBuf>,
    ) -> Result<(), LinkError> {
        let files: BTreeSet<PathBuf> = docs
            .iter()
            .filter_map(|d| self.items.get(d)?.1.as_ref().ok())
            .flat_map(|(items, _)| items)
            .filter(|i| !i.part)
            .map(|i| same_file(&i.file))
            .collect();
        let of = (self.seen.clone(), files.iter().map(|f| stamp(f)).collect());
        if of == self.outlines_of {
            return Ok(());
        }
        let design = self.document();
        if !self.in_front(&design)? {
            return Ok(());
        }
        let mut found = BTreeMap::new();
        let mut whole = true;
        for l in self.links.clone() {
            let (Some(body), Some((_, at))) = (&l.board, &l.at) else {
                continue;
            };
            if !l.ours || !files.contains(&l.file) || l.closed.is_some() {
                continue;
            }
            if l.changed || busy.contains(&l.file) {
                // the design has an older board than the file: nothing to compare yet
                whole = false;
                continue;
            }
            match self.outline_of(body, at, &l.file) {
                Ok(o) => found.extend(o.map(|o| (l.id, o))),
                Err(LinkError::Refused(_)) => {} // e.g. the body was deleted there
                Err(e) => return Err(e),
            }
        }
        self.outlines = found;
        if whole {
            self.outlines_of = of;
        }
        Ok(())
    }

    /// The outline of the board body `body` when it was cut in the design and is another one than in `file`.
    fn outline_of(
        &mut self,
        body: &str,
        at: &Transform4x4,
        file: &Path,
    ) -> Result<Option<Outline>, LinkError> {
        // the link itself is the first feature of the body
        let made = self.run("model.body_features", json!({"body": body}))?;
        let features = made["bodies"][0]["features"].as_array().map_or(0, Vec::len);
        if features < 2 {
            return Ok(None);
        }
        let now = stamp(file);
        if self.boards.get(file).is_none_or(|(of, _)| *of != now) {
            let read = board_file(file);
            self.boards.insert(file.to_path_buf(), (now, read));
        }
        let Some(old) = self.boards[file].1.clone() else {
            return Ok(None);
        };
        let edges = self.run("model.edges", json!({"body": body}))?;
        Ok(match outline::read(&edges, at, old.thickness) {
            Err(why) => Some(Outline {
                new: Err(why),
                holes: false,
                saved: old.outline,
            }),
            Ok(new) => {
                let holes = new.holes > old.holes;
                let same = outline::same(&new.outline, &old.outline);
                (holes || !same).then(|| Outline {
                    new: match same {
                        true => Err("holes and cutouts made there are not taken over yet".into()),
                        false => Ok(outline::like(&new.outline, &old.outline)),
                    },
                    holes,
                    saved: old.outline.clone(),
                })
            }
        })
    }

    /// Has SolidCraft read the changed files again.
    fn read_again(
        &mut self,
        busy: &BTreeSet<PathBuf>,
        docs: &[PathBuf],
        said: &mut Vec<String>,
    ) -> Result<(), LinkError> {
        let design = self.document();
        let now = Instant::now();
        let failed = &self.failed;
        let wait = |id: u64| {
            failed
                .get(&(design.clone(), id))
                .is_some_and(|(t, _)| *t > now)
        };
        let parts: BTreeSet<PathBuf> = docs
            .iter()
            .filter_map(|d| self.items.get(d)?.1.as_ref().ok())
            .flat_map(|(items, _)| items)
            .map(|i| same_file(&i.file))
            .collect();
        let due: Vec<Linked> = self
            .links
            .iter()
            .filter(|l| {
                l.changed
                    && (l.ours || parts.contains(&l.file))
                    && !busy.contains(&l.file)
                    && !wait(l.id)
            })
            .cloned()
            .collect();
        if due.is_empty() || self.plugin == Plugin::Missing || self.plugin == Plugin::Off {
            return Ok(());
        }
        if !self.in_front(&design)? {
            return Ok(());
        }
        let ids: Vec<u64> = due.iter().map(|l| l.id).collect();
        let r = match self.run("component.update_links", json!({"components": ids})) {
            Err(LinkError::Refused(why)) => {
                // e.g. something is being drawn: it is tried again until it goes
                self.not_read(&design, &due, |_| Some(why.clone()), said);
                return Ok(());
            }
            r => r?,
        };
        let list = |k: &str| r[k].as_array().cloned().unwrap_or_default();
        let why = |l: &Linked| {
            let failed = list("failed");
            let f = failed
                .iter()
                .find(|f| f["component"].as_u64() == Some(l.id))?;
            Some(f["error"].as_str().unwrap_or("no reason given").to_string())
        };
        let done: Vec<&str> = due
            .iter()
            .filter(|l| why(l).is_none())
            .map(|l| l.name.as_str())
            .collect();
        if !done.is_empty() {
            said.push(format!(
                "SolidCraft: {} read again in {}",
                done.join(", "),
                self.design
            ));
        }
        for w in list("warnings").iter().filter_map(Value::as_str) {
            // the summary of the plugin
            if !w.starts_with("Tracetium: Board ") {
                said.push(format!("[Warning] SolidCraft: {w}"));
            }
        }
        self.not_read(&design, &due, why, said);
        self.look_at_design(true)
    }

    fn not_read(
        &mut self,
        design: &str,
        due: &[Linked],
        why: impl Fn(&Linked) -> Option<String>,
        said: &mut Vec<String>,
    ) {
        for l in due {
            let key = (design.to_string(), l.id);
            let Some(why) = why(l) else {
                self.failed.remove(&key);
                continue;
            };
            let known = self
                .failed
                .insert(key, (Instant::now() + RETRY, why.clone()));
            if known.is_none_or(|(_, w)| w != why) {
                said.push(format!(
                    "[Warning] SolidCraft: {} was not read again: {why}",
                    l.name
                ));
            }
        }
    }

    /// Brings the changes of the saved document `doc` into the design, when the design has something of it.
    fn follow(&mut self, doc: &Path, said: &mut Vec<String>) -> Result<(), LinkError> {
        let Ok((items, _)) = self.items(doc) else {
            return Ok(());
        };
        let key = (self.document(), doc.to_path_buf());
        let given = self.given.get(&key);
        let there = |i: &Item| {
            let old = given.and_then(|g| g.get(&i.id));
            self.component(i, false).is_some()
                || old.is_some_and(|(name, _)| self.named(name, &i.file).is_some())
        };
        if is_board(doc) || !items.iter().any(there) {
            return Ok(());
        }
        // the first look at this design: it may differ on purpose, the user decides
        let Some(mut given) = self.given.remove(&key) else {
            let now = items.iter().map(given_of).collect();
            self.given.insert(key, now);
            return Ok(());
        };
        let r = self.bring(doc, &items, &mut given, said);
        self.given.insert(key, given);
        r
    }

    /// `given`: what the design has got so far. An item SolidCraft refuses stays as it was there and is tried again
    /// later; the others do not wait for it.
    fn bring(
        &mut self,
        doc: &Path,
        items: &[Item],
        given: &mut Baseline,
        said: &mut Vec<String>,
    ) -> Result<(), LinkError> {
        let design = self.document();
        // the design was handed these; an item is found again by its ID when its designator changed
        let before = given.clone();
        let theirs = Handed {
            links: self.links.clone(),
            given: &before,
            items,
        };
        let mut changed = false;
        for i in items {
            let mine = before.get(&i.id);
            let (known, old) = match mine.and_then(|(name, _)| theirs.get(name, i)) {
                Some(l) => (Some(l.clone()), (l.name != i.name).then(|| l.clone())),
                None => {
                    let l = theirs.get(&i.name, i).filter(|l| !theirs.taken(l, i));
                    (l.cloned(), None)
                }
            };
            let was = match (mine, &known) {
                (None, Some(l)) => theirs.gone(&l.name),
                _ => mine.map(|(_, m)| m),
            };
            let moved = was.is_some_and(|was| !same_place(was, &i.place));
            let wanted = match (was, &known) {
                (Some(_), Some(_)) => old.is_some() || moved,
                (None, None) => true,
                _ => false,
            };
            let key = (design.clone(), doc.to_path_buf(), i.name.clone());
            if !wanted {
                self.refused.remove(&key);
                self.both.remove(&key);
                given.extend([given_of(i)]);
                continue;
            }
            let refused = self.refused.get(&key);
            if refused.is_some_and(|(t, _)| *t > Instant::now()) {
                continue;
            }
            let elsewhere = |m: &Transform4x4| {
                let at = known.as_ref().and_then(|l| l.at.as_ref());
                at.is_some_and(|(_, at)| !same_place(at, m))
            };
            let left = moved && was.is_some_and(elsewhere) && elsewhere(&i.place);
            if !left {
                self.both.remove(&key);
            } else if self.both.insert(key.clone()) {
                said.push(format!(
                    "[Warning] SolidCraft: {} was moved here and in {} and stays there; choose its place in Live Link \
                     to SolidCraft",
                    i.name, self.design
                ));
            }
            if left && old.is_none() {
                continue;
            }
            if !self.in_front(&design)? {
                // the rest is brought when this design is in front again
                return Ok(());
            }
            let mut r = Ok(false);
            if let Some(l) = &old {
                r = self.rename(l, i, said).map(|()| true);
                if r.is_ok() {
                    // the place it has until it is moved
                    let place = was.copied().unwrap_or(i.place);
                    given.insert(i.id, (i.name.clone(), place));
                    changed = true;
                }
            }
            if r.is_ok() {
                r = match &known {
                    Some(l) if moved && !left => self.put(l, i, said),
                    Some(_) => r,
                    None => self.insert(i, said).map(|()| true),
                };
            }
            match r {
                Ok(did) => {
                    changed |= did;
                    self.refused.remove(&key);
                    if !left {
                        given.extend([given_of(i)]);
                    }
                }
                Err(LinkError::Refused(why)) => {
                    let again = Instant::now() + RETRY;
                    let refused = self.refused.insert(key, (again, why.clone()));
                    if refused.is_none_or(|(_, w)| w != why) {
                        let not = match &known {
                            Some(l) if l.name != i.name => "renamed or moved",
                            Some(_) => "moved",
                            None => "placed",
                        };
                        let why = match why.contains("is grounded") {
                            true => "it is grounded there, as the first part of a design is; unground it first",
                            false => &why,
                        };
                        said.push(format!(
                            "[Warning] SolidCraft: {} was not {not} in {}: {why}",
                            i.name, self.design
                        ));
                    }
                }
                Err(e) => return Err(e),
            }
        }
        let mut gone: Vec<String> = Vec::new();
        for (id, (name, _)) in &before {
            let there = items.iter().any(|i| i.id == *id);
            if there
                || items
                    .iter()
                    .any(|i| i.name == *name && !before.contains_key(&i.id))
            {
                // a new item with the designator has got the component
                continue;
            }
            if !items.iter().any(|i| i.name == *name) {
                gone.push(name.clone());
            }
            // renamed ones have their new designator in the list by now
            let of_name = theirs.links.iter().filter(|l| l.name == *name);
            let of_name = of_name.filter(|l| !items.iter().any(|i| theirs.owns(i, l)));
            self.left.extend(of_name.map(|l| (design.clone(), l.id)));
        }
        self.sort_left();
        given.retain(|id, _| items.iter().any(|i| i.id == *id));
        for i in items {
            if let Some(id) = self.component(i, false).map(|l| l.id) {
                self.left.remove(&(design.clone(), id));
            }
        }
        self.sort_left();
        gone.sort();
        for name in gone {
            if self.links.iter().any(|l| l.name == name) {
                said.push(format!(
                    "[Info] SolidCraft: {name} is no longer in the assembly; it stays in {} until you delete it there",
                    self.design
                ));
            }
        }
        self.refused.retain(|(d, file, name), _| {
            *d != design || file != doc || items.iter().any(|i| i.name == *name)
        });
        if changed {
            self.look_at_design(true)?;
        }
        Ok(())
    }

    fn rename(&mut self, l: &Linked, i: &Item, said: &mut Vec<String>) -> Result<(), LinkError> {
        let to = json!({"component": l.id, "name": i.name});
        self.run("component.rename", to)?;
        for known in self.links.iter_mut().filter(|k| k.id == l.id) {
            known.name.clone_from(&i.name);
        }
        said.push(format!(
            "SolidCraft: {} is named {} now in {}",
            l.name, i.name, self.design
        ));
        Ok(())
    }

    /// Moves the component to where the assembly has the item. `false`: it is there.
    fn put(&mut self, l: &Linked, i: &Item, said: &mut Vec<String>) -> Result<bool, LinkError> {
        let Some((occurrence, at)) = &l.at else {
            said.push(format!(
                "[Warning] SolidCraft: {} is placed more than once or inside another component, not moved",
                i.name
            ));
            return Ok(false);
        };
        if same_place(at, &i.place) {
            return Ok(false);
        }
        let to = json!({"occurrence": occurrence, "to_matrix": rows(&i.place), "tolerance": 1e-6});
        let r = self.run("occurrence.move", to)?;
        let there = by_rows(&r["transform"]).is_none_or(|t| same_place(&t, &i.place));
        said.push(if there {
            format!("SolidCraft: {} moved in {}", i.name, self.design)
        } else {
            format!(
                "[Warning] SolidCraft: {} is held by its joints and did not move",
                i.name
            )
        });
        Ok(true)
    }

    fn insert(&mut self, i: &Item, said: &mut Vec<String>) -> Result<(), LinkError> {
        let file = std::path::absolute(&i.file).unwrap_or_else(|_| i.file.clone());
        let mut to = json!({
            "path": file.to_string_lossy(), "name": i.name, "matrix": rows(&i.place), "tolerance": 1e-6, "parent": 0
        });
        let command = if i.part {
            "file.insert_step"
        } else {
            to["format"] = json!("tracetium.board");
            "component.insert_design"
        };
        self.run(command, to)?;
        said.push(format!("SolidCraft: {} placed in {}", i.name, self.design));
        Ok(())
    }

    /// Places or moves the boards and parts of the saved document `doc` in the design in front. `go_on` is told what
    /// comes next (its name, how many are done, how many there are) and stops the rest with `false`.
    pub fn place(
        &mut self,
        doc: &Path,
        what: Do,
        go_on: &mut dyn FnMut(&str, usize, usize) -> bool,
    ) -> Result<Vec<String>, String> {
        self.place_some(doc, what, None, go_on)
    }

    /// Puts one board or part back to where the saved document `doc` has it.
    pub fn put_back(&mut self, doc: &Path, name: &str) -> Result<Vec<String>, String> {
        self.place_some(doc, Do::Move, Some(name), &mut |_, _, _| true)
    }

    fn place_some(
        &mut self,
        doc: &Path,
        what: Do,
        only: Option<&str>,
        go_on: &mut dyn FnMut(&str, usize, usize) -> bool,
    ) -> Result<Vec<String>, String> {
        let text = |e: LinkError| e.to_string();
        self.connect().map_err(text)?;
        self.look_at_plugin().map_err(text)?;
        if what == Do::Add && !matches!(self.plugin, Plugin::Ready | Plugin::Other(_)) {
            return Err(
                "the Tracetium plugin is not installed in SolidCraft or is switched off there"
                    .into(),
            );
        }
        let (mut items, left_out) = items_of(doc)?;
        items.retain(|i| only.is_none_or(|n| n == i.name));
        self.look_at_design(true).map_err(text)?;
        let alone = is_board(doc);
        let design = self.document();
        let todo: Vec<(&Item, Option<Linked>)> = items
            .iter()
            .map(|i| (i, self.component(i, alone).cloned()))
            .filter(|(_, l)| l.is_some() == (what == Do::Move))
            .collect();
        let mut said = Vec::new();
        let mut stopped = false;
        for (n, (i, l)) in todo.iter().enumerate() {
            stopped = !go_on(&i.name, n, todo.len());
            if stopped {
                break;
            }
            if !self.in_front(&design).map_err(text)? {
                said.push(format!(
                    "[Error] SolidCraft: {OTHER_DESIGN} before it was the turn of {}: go back to {} and do it again for the rest",
                    i.name, self.design
                ));
                stopped = true;
                break;
            }
            let r = match l {
                Some(l) if !alone => self.put(l, i, &mut said).map(|_| ()),
                Some(_) => Ok(()),
                None => self.insert(i, &mut said),
            };
            match r {
                Err(LinkError::Refused(why)) => {
                    let not = if l.is_some() { "moved" } else { "placed" };
                    said.push(format!("[Error] SolidCraft: {} not {not}: {why}", i.name));
                }
                r => r.map_err(text)?,
            }
        }
        if what == Do::Add {
            said.extend(
                left_out
                    .iter()
                    .map(|l| format!("[Warning] SolidCraft: {l}")),
            );
        }
        self.look_at_design(true).map_err(text)?;
        if !stopped {
            let now = items.iter().map(given_of);
            let key = (design, doc.to_path_buf());
            if only.is_none() {
                self.given.insert(key, now.collect());
            } else if let Some(given) = self.given.get_mut(&key) {
                given.extend(now);
            }
        }
        Ok(said)
    }

    /// Installs the plugin package `zip`, over another version of it.
    pub fn install_plugin(&mut self, zip: &Path) -> Result<(), String> {
        let text = |e: LinkError| e.to_string();
        self.connect().map_err(text)?;
        let path = zip.to_string_lossy();
        self.run(
            "plugin.install",
            json!({"path": path, "replace": true, "approve": {}}),
        )
        .map_err(text)?;
        self.plugin = Plugin::Unknown;
        self.look_at_plugin().map_err(text)?;
        match &self.plugin {
            Plugin::Ready => Ok(()),
            Plugin::Off => {
                Err("the plugin is switched off in SolidCraft (Preferences › Plugins)".into())
            }
            _ => Err("SolidCraft did not take the plugin".into()),
        }
    }
}

/// The components of a design and what they were handed as, before anything is brought.
struct Handed<'a> {
    links: Vec<Linked>,
    given: &'a Baseline,
    items: &'a [Item],
}

impl Handed<'_> {
    /// The component `name` of the file of `item`.
    fn get(&self, name: &str, item: &Item) -> Option<&Linked> {
        let file = same_file(&item.file);
        let is = |l: &&Linked| l.name == name && l.file == file;
        self.links.iter().find(is)
    }

    /// Whether the component belongs to another item, which has got a new designator now.
    fn taken(&self, l: &Linked, item: &Item) -> bool {
        self.items
            .iter()
            .any(|i| i.id != item.id && self.owns(i, l))
    }

    /// Whether the item was handed to the design as this component.
    fn owns(&self, item: &Item, l: &Linked) -> bool {
        let given = self.given.get(&item.id);
        let own = given.and_then(|(name, _)| self.get(name, item));
        own.is_some_and(|own| own.id == l.id)
    }

    /// Where the item `name` was that is not in the document any more.
    fn gone(&self, name: &str) -> Option<&Transform4x4> {
        let there = |id: &Option<OurId>| self.items.iter().any(|i| i.id == *id);
        let mut gone = self.given.iter().filter(|(id, _)| !there(id));
        gone.find(|(_, (n, _))| n == name).map(|(_, (_, m))| m)
    }
}

/// What is compared of a board file; `None`: it cannot be read.
fn board_file(file: &Path) -> Option<BoardFile> {
    let name = file.file_name()?.to_string_lossy();
    let bytes = std::fs::read(file).ok()?;
    let (board, _) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes(&name, &bytes).ok()?;
    let (spec, _) = tr_3d::from_model::board_spec(&board, &Default::default());
    Some(BoardFile {
        outline: board.outline().clone(),
        thickness: spec.thickness,
        holes: spec.loops().len().saturating_sub(1),
    })
}

fn given_of(i: &Item) -> (Option<OurId>, (String, Transform4x4)) {
    (i.id, (i.name.clone(), i.place))
}

fn is_board(doc: &Path) -> bool {
    !doc.extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("trmbd"))
}
