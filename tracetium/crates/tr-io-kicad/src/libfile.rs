//! A footprint library file read on its own (`.kicad_mod`, no board around it) → the model of that one footprint
//! plus the list of everything the model does not hold of it – the source of an import into a footprint library of
//! another format (R14 §8.3).
//!
//! No second parser: the file's `footprint` list goes through [`pcb_lib::board_list`] into a small board of the
//! file's own format version (a header with the standard layer table, nothing else) and the board reader reads it,
//! so a footprint imported alone is the footprint a board would show.

use crate::pcb_lib;
use crate::pcb_read::{read_pcb_bytes, MIN_PCB_VERSION};
use crate::sexpr::Doc;
use tr_model::{Board, ComponentId};

/// The newest footprint format version read: the version of the newest file the tests hold. A file of a later
/// version is refused – its new lists could change what the known ones mean.
pub const NEWEST_FP_VERSION: u32 = 20_260_206;

/// Largest footprint file read (bytes); the largest shipped library footprints are a few hundred kilobytes.
pub const MAX_FP_FILE_BYTES: u64 = 16 * 1024 * 1024;

/// Why a footprint file cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FootprintFileError {
    /// The file could not be read from the disk.
    Io(String),
    /// The file is larger than [`MAX_FP_FILE_BYTES`].
    TooLarge(u64),
    /// The text is no S-expression.
    Parse(String),
    /// The root list is not `footprint` (its name, empty when there is none).
    NotFootprint(String),
    /// Written in a format version newer than [`NEWEST_FP_VERSION`].
    TooNew(u32),
    /// The footprint list is there but cannot be read (the sentence why).
    Unreadable(String),
}

impl std::fmt::Display for FootprintFileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FootprintFileError::Io(e) => write!(f, "the footprint file cannot be read ({e})"),
            FootprintFileError::TooLarge(n) => write!(
                f,
                "the footprint file is {n} bytes long – more than the {MAX_FP_FILE_BYTES} bytes a footprint file is read up to"
            ),
            FootprintFileError::Parse(e) => write!(f, "the footprint file does not parse ({e})"),
            FootprintFileError::NotFootprint(r) if r.is_empty() => {
                write!(f, "the file is not a footprint (it is empty)")
            }
            FootprintFileError::NotFootprint(r) => {
                write!(f, "the file is not a footprint (it starts with \"{r}\")")
            }
            FootprintFileError::TooNew(v) => write!(
                f,
                "the footprint file has format version {v}, newer than the newest this version reads ({NEWEST_FP_VERSION}) – save it in an older format version or use a newer Tracetium"
            ),
            FootprintFileError::Unreadable(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for FootprintFileError {}

/// One footprint read from its library file.
#[derive(Debug)]
pub struct LibFootprint {
    /// The footprint's name as the file gives it.
    pub name: String,
    /// `(version N)` of the file (0 when the file names none).
    pub version: u32,
    /// `(descr …)`, empty when there is none.
    pub description: String,
    /// A board holding only this footprint: at the origin, top side, not turned, Y up (model frame).
    pub board: Board,
    /// The footprint in [`LibFootprint::board`].
    pub component: ComponentId,
    /// Everything of the file the model does not hold or holds simplified, one sentence each – never dropped
    /// silently.
    pub warnings: Vec<String>,
}

/// The layer table of the board a lone footprint is read in: every layer a footprint file names in the shipped
/// libraries (front and back copper, the technical layers, the user layers). The reader finds layers by name.
const LAYERS: &str = r#"  (layers
    (0 "F.Cu" signal)
    (31 "B.Cu" signal)
    (32 "B.Adhes" user "B.Adhesive")
    (33 "F.Adhes" user "F.Adhesive")
    (34 "B.Paste" user)
    (35 "F.Paste" user)
    (36 "B.SilkS" user "B.Silkscreen")
    (37 "F.SilkS" user "F.Silkscreen")
    (38 "B.Mask" user)
    (39 "F.Mask" user)
    (40 "Dwgs.User" user "User.Drawings")
    (41 "Cmts.User" user "User.Comments")
    (42 "Eco1.User" user "User.Eco1")
    (43 "Eco2.User" user "User.Eco2")
    (44 "Edge.Cuts" user)
    (45 "Margin" user)
    (46 "B.CrtYd" user "B.Courtyard")
    (47 "F.CrtYd" user "F.Courtyard")
    (48 "B.Fab" user)
    (49 "F.Fab" user)
    (50 "User.1" user)
    (51 "User.2" user)
    (52 "User.3" user)
    (53 "User.4" user)
    (54 "User.5" user)
    (55 "User.6" user)
    (56 "User.7" user)
    (57 "User.8" user)
    (58 "User.9" user)
  )
"#;

/// Lists of a footprint that say nothing the model draws: names, ids, search words, the file's own header.
const META: [&str; 19] = [
    "version",
    "generator",
    "generator_version",
    "layer",
    "descr",
    "tags",
    "property",
    "path",
    "attr",
    "at",
    "uuid",
    "tstamp",
    "tedit",
    "locked",
    "placed",
    "embedded_fonts",
    "sheetname",
    "sheetfile",
    "units",
];

/// Lists of a footprint the board reader turns into model objects.
const DRAWN: [&str; 8] = [
    "pad",
    "fp_line",
    "fp_arc",
    "fp_circle",
    "fp_rect",
    "fp_poly",
    "fp_curve",
    "fp_text",
];

/// Footprint-wide settings that the other format applies to every pad; the model reads them per pad only.
const FOOTPRINT_WIDE: [&str; 9] = [
    "solder_mask_margin",
    "solder_paste_margin",
    "solder_paste_ratio",
    "solder_paste_margin_ratio",
    "clearance",
    "zone_connect",
    "thermal_width",
    "thermal_gap",
    "thermal_bridge_width",
];

/// Lists of a pad the board reader reads (shape, place, hole, layers, net, the per-pad margins and the custom pad's
/// anchor) or that say nothing the model draws (ids). Every other list of a pad – a setting the model has no place
/// for, KiCad 9.0+ `padstack` with its own inner / back shapes, a list of a later format – is a warning.
const PAD_READ: [&str; 15] = [
    "at",
    "size",
    "drill",
    "layers",
    "net",
    "roundrect_rratio",
    "chamfer_ratio",
    "chamfer",
    "options",
    "solder_mask_margin",
    "solder_paste_margin",
    "clearance",
    "uuid",
    "tstamp",
    "locked",
];

/// Pad lists whose value `no` is what the model holds anyway (every copper layer of a through pad kept); any other
/// value is a warning.
const PAD_DEFAULT_NO: [&str; 2] = ["remove_unused_layers", "keep_end_layers"];

/// Pads named in one pad warning before the rest is only counted.
const PADS_NAMED: usize = 8;

/// The pad lists of `pad` the reader does not read, each with the pad's number appended to `lost`.
fn unread_pad_lists(pad: &crate::sexpr::Node, src: &str, lost: &mut Vec<(String, Vec<String>)>) {
    let number = pad.arg(src, 0).unwrap_or_default().into_owned();
    for p in pad.items().iter().skip(1).filter(|p| p.is_list()) {
        let Some(k) = p.head(src) else { continue };
        if PAD_READ.contains(&k)
            || (PAD_DEFAULT_NO.contains(&k) && p.arg(src, 0).as_deref() == Some("no"))
        {
            continue;
        }
        match lost.iter_mut().find(|(w, _)| w == k) {
            Some((_, pads)) => pads.push(number.clone()),
            None => lost.push((k.to_string(), vec![number.clone()])),
        }
    }
}

/// `pad setting K not imported (pad "1")`, `(pads "1", "2")`, past [`PADS_NAMED`] pads `(pads "1", … "8" and N
/// more)`.
fn pad_warning(key: &str, pads: &[String]) -> String {
    let named: Vec<String> = pads
        .iter()
        .take(PADS_NAMED)
        .map(|p| format!("\"{p}\""))
        .collect();
    let which = match pads.len() {
        1 => format!("pad {}", named[0]),
        n if n <= PADS_NAMED => format!("pads {}", named.join(", ")),
        n => format!("pads {} and {} more", named.join(", "), n - PADS_NAMED),
    };
    format!("pad setting {key} not imported ({which})")
}

fn count(list: &mut Vec<(String, usize)>, what: String) {
    match list.iter_mut().find(|(k, _)| *k == what) {
        Some((_, n)) => *n += 1,
        None => list.push((what, 1)),
    }
}

fn times(what: &str, n: usize) -> String {
    if n == 1 {
        what.to_string()
    } else {
        format!("{what} ({n}×)")
    }
}

/// Read the text of a footprint library file.
pub fn read_footprint_text(text: &str) -> Result<LibFootprint, FootprintFileError> {
    let doc = Doc::parse(text.to_string()).map_err(|e| FootprintFileError::Parse(e.to_string()))?;
    let src = doc.src();
    let root = doc
        .root()
        .ok_or_else(|| FootprintFileError::NotFootprint(String::new()))?;
    let head = root.head(src).unwrap_or_default();
    if head != "footprint" && head != "module" {
        return Err(FootprintFileError::NotFootprint(head.to_string()));
    }
    let version = root
        .prop(src, "version")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);
    if version > NEWEST_FP_VERSION {
        return Err(FootprintFileError::TooNew(version));
    }
    crate::range::check(root, src).map_err(FootprintFileError::Unreadable)?;
    let name = root.arg(src, 0).unwrap_or_default().into_owned();
    let description = root
        .prop(src, "descr")
        .map(|d| d.into_owned())
        .unwrap_or_default();

    let mut lost: Vec<(String, usize)> = Vec::new();
    let mut pad_lost: Vec<(String, Vec<String>)> = Vec::new();
    for c in root.items().iter().skip(1).filter(|c| c.is_list()) {
        let Some(h) = c.head(src) else { continue };
        if META.contains(&h) || DRAWN.contains(&h) {
            if h == "pad" {
                unread_pad_lists(c, src, &mut pad_lost);
            }
            continue;
        }
        let what = if h == "model" {
            let file = c.arg(src, 0).unwrap_or_default();
            format!("3D model \"{file}\" not imported")
        } else if FOOTPRINT_WIDE.contains(&h) {
            format!("footprint-wide {h} not applied to the pads")
        } else {
            format!("{h} not imported")
        };
        count(&mut lost, what);
    }

    let stub_version = version.max(MIN_PCB_VERSION);
    let stub = format!(
        "(kicad_pcb (version {stub_version}) (generator \"tracetium\")\n  (general (thickness 1.6))\n{LAYERS})\n"
    );
    let stub = read_pcb_bytes("library", stub.into_bytes())
        .map_err(|e| FootprintFileError::Unreadable(e.to_string()))?;
    let node = pcb_lib::board_list(stub.version, "\n", text, "")
        .map_err(FootprintFileError::Unreadable)?;
    let one = pcb_lib::alone(&stub, vec![node]).map_err(FootprintFileError::Unreadable)?;
    let component = one
        .board
        .components()
        .iter()
        .next()
        .map(|c| c.id)
        .ok_or_else(|| FootprintFileError::Unreadable("the file holds no footprint".into()))?;

    let mut warnings: Vec<String> = lost.iter().map(|(w, n)| times(w, *n)).collect();
    warnings.extend(pad_lost.iter().map(|(k, pads)| pad_warning(k, pads)));
    warnings.extend(one.approximated.iter().map(|(w, n)| times(w, *n)));
    Ok(LibFootprint {
        name,
        version,
        description,
        board: one.board,
        component,
        warnings,
    })
}

/// Read a footprint library file from the disk (at most [`MAX_FP_FILE_BYTES`]).
pub fn read_footprint_file(path: &std::path::Path) -> Result<LibFootprint, FootprintFileError> {
    let len = std::fs::metadata(path)
        .map_err(|e| FootprintFileError::Io(e.to_string()))?
        .len();
    if len > MAX_FP_FILE_BYTES {
        return Err(FootprintFileError::TooLarge(len));
    }
    let bytes = std::fs::read(path).map_err(|e| FootprintFileError::Io(e.to_string()))?;
    let text = String::from_utf8(bytes)
        .map_err(|e| FootprintFileError::Parse(format!("not UTF-8 text: {e}")))?;
    read_footprint_text(&text)
}
