//! The harness library document (Q-216 ph2, spec docs/features Q-216 §5.1–§5.3): one `.TrHlib` file of OUR format
//! opened as a document tab "<name>.TrHlib" with four tables – Families, Housings, Contacts, Board MPNs.
//!
//! Editing works on the keyboard: a click on a cell (or Enter on the selected row) opens its editor; Enter commits,
//! Esc cancels (the old value stays), Tab / Shift+Tab commit and move to the next / previous column of the row.
//! "Add <row>" appends a row and opens its first cell – that row and the cells typed into it until Enter / Esc are
//! ONE undo step, so Undo removes the whole new row. Every other commit is one undo step of its own; a paste of N
//! tab-separated lines is one transaction. A value the file could not hold (a structural error of the format, e.g.
//! a keying variant the family does not have) is refused in the cell with the reason; a row with a required value
//! still missing is allowed (work in progress) and shown red with the missing values in its Status column.
//!
//! Saving writes only that file (canonical text of `tr_model::harness_lib_file`). Nothing here touches a project.

use std::path::{Path, PathBuf};

use tr_model::harness_lib::{
    normalize_mpn, BoardMpn, Contact, Family, Gender, HarnessLibrary, Housing, Plating, Role,
    MAX_ROWS,
};
use tr_model::our_id::{IdSource, OsIds, OurId};
use tr_model::units::{Coord, UNITS_PER_MM};

/// The four tables of the document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Table {
    Families,
    Housings,
    Contacts,
    BoardMpns,
}

impl Table {
    pub const ALL: [Table; 4] = [
        Table::Families,
        Table::Housings,
        Table::Contacts,
        Table::BoardMpns,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Table::Families => "Families",
            Table::Housings => "Housings",
            Table::Contacts => "Contacts",
            Table::BoardMpns => "Board MPNs",
        }
    }

    /// One row of the table in a sentence ("Add Family", "Delete housing …").
    pub fn row_word(self) -> &'static str {
        match self {
            Table::Families => "Family",
            Table::Housings => "Housing",
            Table::Contacts => "Contact",
            Table::BoardMpns => "Board MPN",
        }
    }

    /// The editable columns, in screen order (the Status column follows them).
    pub fn cols(self) -> &'static [Col] {
        use Col::*;
        match self {
            Table::Families => &[Name, Maker, Pitch, Rows, Keying, Source, Note],
            Table::Housings => &[
                Mpn, Maker, Family, Role, Positions, Rows, Keying, Contacts, Mates, Source,
            ],
            Table::Contacts => &[
                Mpn, Maker, Families, Gender, Wire, Insulation, Plating, Rating, Source,
            ],
            Table::BoardMpns => &[Mpn, Maker, Family, Role, Positions, Rows, Keying, Source],
        }
    }
}

/// A column of one of the tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Col {
    Name,
    Maker,
    Pitch,
    Rows,
    Keying,
    Source,
    Note,
    Mpn,
    Family,
    Role,
    Positions,
    Contacts,
    Mates,
    Families,
    Gender,
    Wire,
    Insulation,
    Plating,
    Rating,
}

impl Col {
    pub fn title(self) -> &'static str {
        match self {
            Col::Name => "Name",
            Col::Maker => "Maker",
            Col::Pitch => "Pitch",
            Col::Rows => "Rows",
            Col::Keying => "Keying",
            Col::Source => "Source",
            Col::Note => "Note",
            Col::Mpn => "MPN",
            Col::Family => "Family",
            Col::Role => "Role",
            Col::Positions => "Positions",
            Col::Contacts => "Contacts",
            Col::Mates => "Mates",
            Col::Families => "Families",
            Col::Gender => "Gender",
            Col::Wire => "Wire",
            Col::Insulation => "Insulation",
            Col::Plating => "Plating",
            Col::Rating => "Rating",
        }
    }

    /// What the cell takes (hover text of the column header and of the editor).
    pub fn hint(self, table: Table) -> &'static str {
        match (self, table) {
            (Col::Pitch, _) => "length with unit, e.g. 2.54mm or 100mil (a bare number is mm)",
            (Col::Rows, _) => "1 to 4",
            (Col::Keying, Table::Families) => "keying variant names, separated by commas; empty = no keying",
            (Col::Keying, _) => "one keying variant of the family; empty = none",
            (Col::Source, _) => "datasheet title + revision, URL or \"measured\" – required",
            (Col::Family, _) => "name of a family of this library",
            (Col::Role, _) => "plug, receptacle, header or b2b",
            (Col::Positions, _) => "number of positions (divisible by the rows)",
            (Col::Contacts, _) => "MPNs of the crimp contacts this housing takes, separated by commas",
            (Col::Mates, _) => "MPNs of the parts it mates with (board connectors or housings), separated by commas",
            (Col::Families, _) => "names of the families the contact fits, separated by commas",
            (Col::Gender, _) => "pin or socket",
            (Col::Wire, _) => "wire cross-section range in mm², e.g. 0.2-0.5",
            (Col::Insulation, _) => "insulation diameter range with unit, e.g. 1.0-1.6mm (a bare number is mm)",
            (Col::Plating, _) => "Sn, Au, Ag or other",
            (Col::Rating, _) => "current per contact, e.g. 3A or 3000mA (a bare number is mA)",
            _ => "text",
        }
    }
}

/// The cell being edited.
#[derive(Debug, Clone, PartialEq)]
pub struct CellEdit {
    pub table: Table,
    pub row: OurId,
    pub col: Col,
    /// What is typed so far.
    pub text: String,
    /// Why the last commit was refused.
    pub error: Option<String>,
    /// The editor takes the keyboard in the next frame.
    focus: bool,
    /// The editor had the keyboard in an earlier frame (losing it commits).
    had_focus: bool,
}

/// File › New › Harness Library… and the "New family…" dialog of a Family cell share nothing; each is its own state.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NewFamilyDialog {
    /// The row whose Family cell opened it (gets the new family).
    pub target: Option<(Table, OurId)>,
    pub name: String,
    pub maker: String,
    pub pitch: String,
    pub rows: String,
    pub keying: String,
    pub source: String,
    pub error: Option<String>,
}

/// One open harness library.
pub struct HarnessDoc {
    pub path: PathBuf,
    pub lib: HarnessLibrary,
    /// The table shown.
    pub table: Table,
    /// Selected row (Delete asks to remove it; Enter edits its first cell).
    pub selected: Option<(Table, OurId)>,
    pub edit: Option<CellEdit>,
    /// "Delete <row>?" asked once.
    pub delete_ask: Option<(Table, OurId)>,
    pub new_family: Option<NewFamilyDialog>,
    /// Undo steps: (what, library before, revision before).
    undo: Vec<(String, HarnessLibrary, u64)>,
    redo: Vec<(String, HarnessLibrary, u64)>,
    /// The row added last whose cells still join its undo step (until Enter / Esc / another row).
    session: Option<OurId>,
    rev: u64,
    next_rev: u64,
    saved_rev: u64,
    ids: Box<dyn IdSource + Send>,
}

impl std::fmt::Debug for HarnessDoc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HarnessDoc")
            .field("path", &self.path)
            .field("table", &self.table)
            .field("rev", &self.rev)
            .finish()
    }
}

/// Lower-case path key of the file extension check.
pub fn is_harness_path(p: &str) -> bool {
    let ext = tr_model::harness_lib_file::EXTENSION.to_ascii_lowercase();
    Path::new(p.trim())
        .extension()
        .is_some_and(|e| e.to_string_lossy().to_ascii_lowercase() == ext)
}

fn split_list(s: &str) -> Vec<String> {
    s.split([',', ';'])
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .collect()
}

fn fmt_num(v: f64) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" {
        "0".into()
    } else {
        s.to_string()
    }
}

fn fmt_len(c: Coord) -> String {
    format!("{}mm", fmt_num(c as f64 / UNITS_PER_MM as f64))
}

fn parse_len(s: &str) -> Result<Coord, String> {
    match crate::parse_length(s, UNITS_PER_MM) {
        Some(v) if v >= 0 => Ok(v),
        Some(_) => Err("a length is never negative".into()),
        None => Err(format!(
            "\"{}\" is not a length (e.g. 2.54mm, 100mil)",
            s.trim()
        )),
    }
}

fn parse_count(s: &str, what: &str) -> Result<u32, String> {
    let t = s.trim();
    if t.is_empty() {
        return Ok(0);
    }
    t.parse::<u32>()
        .map_err(|_| format!("{what}: \"{t}\" is not a whole number"))
}

/// "a-b" (or a single value = both ends) – the two ends parsed by `one`.
fn parse_range<T: Copy + PartialOrd>(
    s: &str,
    one: impl Fn(&str) -> Result<T, String>,
) -> Result<(T, T), String> {
    let t = s.trim();
    // a minus sign only as separator: the values are never negative
    let (a, b) = match t.split_once(['-', '–', '…']) {
        Some((a, b)) => (a.trim_end_matches('.'), b.trim_start_matches('.')),
        None => (t, t),
    };
    let (a, b) = (one(a)?, one(b)?);
    if a > b {
        return Err("the first value of the range is above the second".into());
    }
    Ok((a, b))
}

pub(crate) fn parse_area_um2(s: &str) -> Result<u64, String> {
    let t = s.trim().replace(',', ".").to_ascii_lowercase();
    let t = t
        .strip_suffix("mm²")
        .or_else(|| t.strip_suffix("mm2"))
        .unwrap_or(&t)
        .trim()
        .to_string();
    let v: f64 = t
        .parse()
        .ok()
        .filter(|v: &f64| v.is_finite() && *v >= 0.0)
        .ok_or_else(|| format!("\"{}\" is not a cross-section in mm²", s.trim()))?;
    Ok((v * 1_000_000.0).round() as u64)
}

fn fmt_area(um2: u64) -> String {
    fmt_num(um2 as f64 / 1_000_000.0)
}

fn parse_ma(s: &str) -> Result<u32, String> {
    let t = s.trim().replace(',', ".").to_ascii_lowercase();
    if t.is_empty() {
        return Ok(0);
    }
    let (num, k) = if let Some(n) = t.strip_suffix("ma") {
        (n.trim().to_string(), 1.0)
    } else if let Some(n) = t.strip_suffix('a') {
        (n.trim().to_string(), 1000.0)
    } else {
        (t.clone(), 1.0)
    };
    let v: f64 = num
        .parse()
        .ok()
        .filter(|v: &f64| v.is_finite() && *v >= 0.0)
        .ok_or_else(|| format!("\"{}\" is not a current (e.g. 3A, 3000mA)", s.trim()))?;
    let ma = (v * k).round();
    if ma > u32::MAX as f64 {
        return Err("the current is too large".into());
    }
    Ok(ma as u32)
}

fn word<T: Copy>(
    s: &str,
    all: &[T],
    name: fn(T) -> &'static str,
    what: &str,
) -> Result<Option<T>, String> {
    let t = s.trim();
    if t.is_empty() {
        return Ok(None);
    }
    all.iter()
        .copied()
        .find(|v| name(*v).eq_ignore_ascii_case(t))
        .map(Some)
        .ok_or_else(|| {
            let words: Vec<&str> = all.iter().map(|v| name(*v)).collect();
            format!("{what}: \"{t}\" is not one of {}", words.join(", "))
        })
}

fn family_by_name(lib: &HarnessLibrary, name: &str) -> Result<Option<OurId>, String> {
    let t = name.trim();
    if t.is_empty() {
        return Ok(None);
    }
    lib.families
        .iter()
        .find(|f| f.name.trim().eq_ignore_ascii_case(t))
        .map(|f| Some(f.id))
        .ok_or_else(|| format!("no family \"{t}\" in this library (\"New family…\" adds one)"))
}

fn family_name(lib: &HarnessLibrary, id: Option<OurId>) -> String {
    id.and_then(|i| lib.family(i))
        .map(|f| f.name.clone())
        .unwrap_or_default()
}

/// Text of a cell.
pub fn cell_text(lib: &HarnessLibrary, table: Table, row: OurId, col: Col) -> String {
    let fam = |id: Option<OurId>| family_name(lib, id);
    match table {
        Table::Families => {
            let Some(f) = lib.families.iter().find(|f| f.id == row) else {
                return String::new();
            };
            match col {
                Col::Name => f.name.clone(),
                Col::Maker => f.maker.clone(),
                Col::Pitch if f.pitch == 0 => String::new(),
                Col::Pitch => fmt_len(f.pitch),
                Col::Rows => f.rows.to_string(),
                Col::Keying => f.keying.join(", "),
                Col::Source => f.source.clone(),
                Col::Note => f.note.clone(),
                _ => String::new(),
            }
        }
        Table::Housings => {
            let Some(h) = lib.housings.iter().find(|h| h.id == row) else {
                return String::new();
            };
            match col {
                Col::Mpn => h.mpn.clone(),
                Col::Maker => h.maker.clone(),
                Col::Family => fam(h.family),
                Col::Role => h.role.map(|r| r.as_str().to_string()).unwrap_or_default(),
                Col::Positions if h.positions == 0 => String::new(),
                Col::Positions => h.positions.to_string(),
                Col::Rows => h.rows.to_string(),
                Col::Keying => h.keying.clone(),
                Col::Contacts => h
                    .contacts
                    .iter()
                    .filter_map(|c| lib.contacts.iter().find(|x| x.id == *c))
                    .map(|c| c.mpn.clone())
                    .collect::<Vec<_>>()
                    .join(", "),
                Col::Mates => h.mates.join(", "),
                Col::Source => h.source.clone(),
                _ => String::new(),
            }
        }
        Table::Contacts => {
            let Some(c) = lib.contacts.iter().find(|c| c.id == row) else {
                return String::new();
            };
            match col {
                Col::Mpn => c.mpn.clone(),
                Col::Maker => c.maker.clone(),
                Col::Families => c
                    .families
                    .iter()
                    .map(|f| fam(Some(*f)))
                    .collect::<Vec<_>>()
                    .join(", "),
                Col::Gender => c.gender.map(|g| g.as_str().to_string()).unwrap_or_default(),
                Col::Wire if c.wire_max == 0 => String::new(),
                Col::Wire => {
                    let awg = |a: u64| tr_model::harness_lib::nearest_awg(a);
                    let mut s = format!("{}-{} mm²", fmt_area(c.wire_min), fmt_area(c.wire_max));
                    if let (Some(a), Some(b)) = (awg(c.wire_min), awg(c.wire_max)) {
                        s.push_str(&format!(" (AWG {a}-{b})"));
                    }
                    s
                }
                Col::Insulation if c.insulation_max == 0 => String::new(),
                Col::Insulation => {
                    format!(
                        "{}-{}",
                        fmt_len(c.insulation_min),
                        fmt_len(c.insulation_max)
                    )
                }
                Col::Plating => c
                    .plating
                    .map(|p| p.as_str().to_string())
                    .unwrap_or_default(),
                Col::Rating if c.rating_ma == 0 => String::new(),
                Col::Rating => format!("{}mA", c.rating_ma),
                Col::Source => c.source.clone(),
                _ => String::new(),
            }
        }
        Table::BoardMpns => {
            let Some(b) = lib.board_mpns.iter().find(|b| b.id == row) else {
                return String::new();
            };
            match col {
                Col::Mpn => b.mpn.clone(),
                Col::Maker => b.maker.clone(),
                Col::Family => fam(b.family),
                Col::Role => b.role.map(|r| r.as_str().to_string()).unwrap_or_default(),
                Col::Positions if b.positions == 0 => String::new(),
                Col::Positions => b.positions.to_string(),
                Col::Rows => b.rows.to_string(),
                Col::Keying => b.keying.clone(),
                Col::Source => b.source.clone(),
                _ => String::new(),
            }
        }
    }
}

/// The text the editor of a cell starts with (the stored value in the form it is typed in).
pub fn edit_text(lib: &HarnessLibrary, table: Table, row: OurId, col: Col) -> String {
    if table == Table::Contacts {
        if let Some(c) = lib.contacts.iter().find(|c| c.id == row) {
            match col {
                Col::Wire if c.wire_max == 0 => return String::new(),
                Col::Wire => return format!("{}-{}", fmt_area(c.wire_min), fmt_area(c.wire_max)),
                Col::Rating if c.rating_ma == 0 => return String::new(),
                _ => {}
            }
        }
    }
    cell_text(lib, table, row, col)
}

fn parse_rows(s: &str) -> Result<u32, String> {
    let t = s.trim();
    if t.is_empty() {
        return Ok(1);
    }
    match t.parse::<u32>() {
        Ok(r) if (1..=MAX_ROWS).contains(&r) => Ok(r),
        _ => Err(format!(
            "Rows: \"{t}\" is not a number from 1 to {MAX_ROWS}"
        )),
    }
}

/// Sets a cell from typed text. `Err` = the text is not a value of the column, or the library would break a
/// structural rule of the format (the library is then unchanged).
pub fn set_cell(
    lib: &mut HarnessLibrary,
    table: Table,
    row: OurId,
    col: Col,
    text: &str,
) -> Result<(), String> {
    let mut next = lib.clone();
    set_cell_raw(&mut next, table, row, col, text)?;
    next.validate().map_err(|e| e.message)?;
    *lib = next;
    Ok(())
}

fn set_cell_raw(
    lib: &mut HarnessLibrary,
    table: Table,
    row: OurId,
    col: Col,
    text: &str,
) -> Result<(), String> {
    let t = text.trim().to_string();
    let missing = || "the row is gone".to_string();
    match table {
        Table::Families => {
            let f = lib
                .families
                .iter_mut()
                .find(|f| f.id == row)
                .ok_or_else(missing)?;
            match col {
                Col::Name => f.name = t,
                Col::Maker => f.maker = t,
                Col::Pitch if t.is_empty() => f.pitch = 0,
                Col::Pitch => f.pitch = parse_len(&t)?,
                Col::Rows => f.rows = parse_rows(&t)?,
                Col::Keying => f.keying = split_list(&t),
                Col::Source => f.source = t,
                Col::Note => f.note = t,
                _ => {}
            }
        }
        Table::Housings => {
            let fam = family_by_name(lib, &t);
            let contacts: Result<Vec<OurId>, String> = split_list(&t)
                .iter()
                .map(|m| {
                    let n = normalize_mpn(m);
                    let hits: Vec<OurId> = lib
                        .contacts
                        .iter()
                        .filter(|c| normalize_mpn(&c.mpn) == n)
                        .map(|c| c.id)
                        .collect();
                    match hits.as_slice() {
                        [one] => Ok(*one),
                        [] => Err(format!("no contact \"{m}\" in this library")),
                        _ => Err(format!("several contacts \"{m}\" (different makers)")),
                    }
                })
                .collect();
            let h = lib
                .housings
                .iter_mut()
                .find(|h| h.id == row)
                .ok_or_else(missing)?;
            match col {
                Col::Mpn => h.mpn = t,
                Col::Maker => h.maker = t,
                Col::Family => h.family = fam?,
                Col::Role => h.role = word(&t, &Role::ALL, Role::as_str, "Role")?,
                Col::Positions => h.positions = parse_count(&t, "Positions")?,
                Col::Rows => h.rows = parse_rows(&t)?,
                Col::Keying => h.keying = t,
                Col::Contacts => {
                    let mut v = contacts?;
                    v.sort();
                    v.dedup();
                    h.contacts = v;
                }
                Col::Mates => h.mates = split_list(&t),
                Col::Source => h.source = t,
                _ => {}
            }
        }
        Table::Contacts => {
            let fams: Result<Vec<OurId>, String> = split_list(&t)
                .iter()
                .map(|n| family_by_name(lib, n).map(|f| f.expect("non-empty name")))
                .collect();
            let c = lib
                .contacts
                .iter_mut()
                .find(|c| c.id == row)
                .ok_or_else(missing)?;
            match col {
                Col::Mpn => c.mpn = t,
                Col::Maker => c.maker = t,
                Col::Families => {
                    let mut v = fams?;
                    v.sort();
                    v.dedup();
                    c.families = v;
                }
                Col::Gender => c.gender = word(&t, &Gender::ALL, Gender::as_str, "Gender")?,
                Col::Wire if t.is_empty() => (c.wire_min, c.wire_max) = (0, 0),
                Col::Wire => (c.wire_min, c.wire_max) = parse_range(&t, parse_area_um2)?,
                Col::Insulation if t.is_empty() => (c.insulation_min, c.insulation_max) = (0, 0),
                Col::Insulation => {
                    (c.insulation_min, c.insulation_max) = parse_range(&t, parse_len)?
                }
                Col::Plating => c.plating = word(&t, &Plating::ALL, Plating::as_str, "Plating")?,
                Col::Rating => c.rating_ma = parse_ma(&t)?,
                Col::Source => c.source = t,
                _ => {}
            }
        }
        Table::BoardMpns => {
            let fam = family_by_name(lib, &t);
            let b = lib
                .board_mpns
                .iter_mut()
                .find(|b| b.id == row)
                .ok_or_else(missing)?;
            match col {
                Col::Mpn => b.mpn = t,
                Col::Maker => b.maker = t,
                Col::Family => b.family = fam?,
                Col::Role => b.role = word(&t, &Role::ALL, Role::as_str, "Role")?,
                Col::Positions => b.positions = parse_count(&t, "Positions")?,
                Col::Rows => b.rows = parse_rows(&t)?,
                Col::Keying => b.keying = t,
                Col::Source => b.source = t,
                _ => {}
            }
        }
    }
    Ok(())
}

/// Row IDs of a table in list order.
pub fn row_ids(lib: &HarnessLibrary, table: Table) -> Vec<OurId> {
    match table {
        Table::Families => lib.families.iter().map(|r| r.id).collect(),
        Table::Housings => lib.housings.iter().map(|r| r.id).collect(),
        Table::Contacts => lib.contacts.iter().map(|r| r.id).collect(),
        Table::BoardMpns => lib.board_mpns.iter().map(|r| r.id).collect(),
    }
}

/// A short name of a row for questions ("SYN-1234", or "row 3" when it has no name / MPN yet).
fn row_name(lib: &HarnessLibrary, table: Table, row: OurId) -> String {
    let col = if table == Table::Families {
        Col::Name
    } else {
        Col::Mpn
    };
    let n = cell_text(lib, table, row, col);
    if n.is_empty() {
        let i = row_ids(lib, table)
            .iter()
            .position(|r| *r == row)
            .unwrap_or(0);
        format!("row {}", i + 1)
    } else {
        n
    }
}

/// Removes a row and every reference to it (a family from housings / board MPNs / contacts, a contact from housings).
fn remove_row(lib: &mut HarnessLibrary, table: Table, row: OurId) {
    match table {
        Table::Families => {
            lib.families.retain(|f| f.id != row);
            for h in &mut lib.housings {
                if h.family == Some(row) {
                    h.family = None;
                    h.keying.clear();
                }
            }
            for b in &mut lib.board_mpns {
                if b.family == Some(row) {
                    b.family = None;
                    b.keying.clear();
                }
            }
            for c in &mut lib.contacts {
                c.families.retain(|f| *f != row);
            }
        }
        Table::Housings => lib.housings.retain(|h| h.id != row),
        Table::Contacts => {
            lib.contacts.retain(|c| c.id != row);
            for h in &mut lib.housings {
                h.contacts.retain(|c| *c != row);
            }
        }
        Table::BoardMpns => lib.board_mpns.retain(|b| b.id != row),
    }
}

impl HarnessDoc {
    /// A document over `lib` read from / to be written to `path` (unmodified).
    pub fn new(path: PathBuf, lib: HarnessLibrary) -> HarnessDoc {
        HarnessDoc::with_ids(path, lib, Box::new(OsIds))
    }

    /// Same with another ID source (tests: reproducible IDs).
    pub fn with_ids(
        path: PathBuf,
        lib: HarnessLibrary,
        ids: Box<dyn IdSource + Send>,
    ) -> HarnessDoc {
        HarnessDoc {
            path,
            lib,
            table: Table::Families,
            selected: None,
            edit: None,
            delete_ask: None,
            new_family: None,
            undo: Vec::new(),
            redo: Vec::new(),
            session: None,
            rev: 0,
            next_rev: 1,
            saved_rev: 0,
            ids,
        }
    }

    /// Reads the file.
    pub fn open(path: &Path) -> Result<HarnessDoc, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let lib =
            HarnessLibrary::from_bytes(&bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(HarnessDoc::new(path.to_path_buf(), lib))
    }

    /// Creates `<folder>/<name>.TrHlib` (an empty library) on disk and returns its document. Refuses an existing file.
    pub fn create(folder: &Path, name: &str) -> Result<HarnessDoc, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Type a name for the library.".into());
        }
        if name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
            return Err("The name may not contain / \\ : * ? \" < > |".into());
        }
        if !folder.is_dir() {
            return Err(format!("The folder {} does not exist.", folder.display()));
        }
        let ext = tr_model::harness_lib_file::EXTENSION;
        let base = name
            .strip_suffix(&format!(".{ext}"))
            .unwrap_or(name)
            .to_string();
        let path = folder.join(format!("{base}.{ext}"));
        if path.exists() {
            return Err(format!(
                "{} already exists – open it with File › Open Harness Library….",
                path.display()
            ));
        }
        let lib = HarnessLibrary::new(&base, &mut OsIds);
        let mut doc = HarnessDoc::new(path, lib);
        doc.save()?;
        Ok(doc)
    }

    pub fn is_dirty(&self) -> bool {
        self.rev != self.saved_rev
    }

    /// Text of the Undo / Redo step (Edit menu captions, tests).
    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|(l, _, _)| l.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|(l, _, _)| l.as_str())
    }

    /// Writes the file (canonical text). The cell being edited is committed first; a refused cell stops the save.
    pub fn save(&mut self) -> Result<(), String> {
        if self.edit.is_some() {
            self.commit_edit(None)?;
        }
        let text = self
            .lib
            .to_text()
            .map_err(|e| format!("{} not saved: {e}", self.path.display()))?;
        std::fs::write(&self.path, text).map_err(|e| format!("{}: {e}", self.path.display()))?;
        self.saved_rev = self.rev;
        Ok(())
    }

    fn checkpoint(&mut self, what: String) {
        self.undo.push((what, self.lib.clone(), self.rev));
        self.redo.clear();
        self.rev = self.next_rev;
        self.next_rev += 1;
    }

    pub fn undo(&mut self) {
        self.end_session();
        self.edit = None;
        if let Some((what, lib, rev)) = self.undo.pop() {
            let now = std::mem::replace(&mut self.lib, lib);
            self.redo.push((what, now, self.rev));
            self.rev = rev;
        }
    }

    pub fn redo(&mut self) {
        self.end_session();
        self.edit = None;
        if let Some((what, lib, rev)) = self.redo.pop() {
            let now = std::mem::replace(&mut self.lib, lib);
            self.undo.push((what, now, self.rev));
            self.rev = rev;
        }
    }

    fn end_session(&mut self) {
        self.session = None;
    }

    /// Appends an empty row to `table` (one undo step "Add <row>") and opens the editor of its first cell.
    pub fn add_row(&mut self, table: Table) -> OurId {
        let _ = self.commit_edit(None);
        self.end_session();
        self.checkpoint(format!("Add {}", table.row_word()));
        let id = match table {
            Table::Families => {
                let r = Family::new(self.ids.as_mut());
                let id = r.id;
                self.lib.families.push(r);
                id
            }
            Table::Housings => {
                let r = Housing::new(self.ids.as_mut());
                let id = r.id;
                self.lib.housings.push(r);
                id
            }
            Table::Contacts => {
                let r = Contact::new(self.ids.as_mut());
                let id = r.id;
                self.lib.contacts.push(r);
                id
            }
            Table::BoardMpns => {
                let r = BoardMpn::new(self.ids.as_mut());
                let id = r.id;
                self.lib.board_mpns.push(r);
                id
            }
        };
        self.table = table;
        self.selected = Some((table, id));
        self.session = Some(id);
        self.begin_edit(table, id, table.cols()[0]);
        id
    }

    /// Opens the editor of a cell (an open editor is committed first).
    pub fn begin_edit(&mut self, table: Table, row: OurId, col: Col) {
        if let Some(e) = &self.edit {
            if (e.table, e.row, e.col) == (table, row, col) {
                return;
            }
        }
        if self.edit.is_some() && self.commit_edit(None).is_err() {
            return; // the refused cell keeps the editor
        }
        if self.session.is_some_and(|s| s != row) {
            self.end_session();
        }
        self.selected = Some((table, row));
        self.edit = Some(CellEdit {
            table,
            row,
            col,
            text: edit_text(&self.lib, table, row, col),
            error: None,
            focus: true,
            had_focus: false,
        });
    }

    /// Commits the cell being edited. `step` = Some(+1 / -1): then the editor moves to the next / previous column of
    /// the row (past the last column it closes). A refused value keeps the editor with the reason.
    pub fn commit_edit(&mut self, step: Option<i32>) -> Result<(), String> {
        let Some(e) = self.edit.clone() else {
            return Ok(());
        };
        let before = edit_text(&self.lib, e.table, e.row, e.col);
        if e.text.trim() != before.trim() {
            let mut next = self.lib.clone();
            if let Err(why) = set_cell(&mut next, e.table, e.row, e.col, &e.text) {
                if let Some(ed) = self.edit.as_mut() {
                    ed.error = Some(why.clone());
                    ed.focus = true;
                }
                return Err(why);
            }
            if self.session == Some(e.row) {
                // a cell of the row added last: joins its "Add" step
                self.lib = next;
                self.rev = self.next_rev;
                self.next_rev += 1;
                self.redo.clear();
            } else {
                self.checkpoint(format!("Change {}", e.col.title()));
                self.lib = next;
            }
        }
        self.edit = None;
        if let Some(d) = step {
            let cols = e.table.cols();
            let i = cols.iter().position(|c| *c == e.col).unwrap_or(0) as i32 + d;
            if i >= 0 && (i as usize) < cols.len() {
                self.begin_edit(e.table, e.row, cols[i as usize]);
            } else {
                self.end_session();
            }
        } else {
            self.end_session();
        }
        Ok(())
    }

    /// Esc in a cell: the typed text is dropped, the old value stays.
    pub fn cancel_edit(&mut self) {
        self.edit = None;
        self.end_session();
    }

    /// Removes a row (one undo step).
    pub fn delete_row(&mut self, table: Table, row: OurId) {
        self.edit = None;
        self.end_session();
        self.checkpoint(format!("Delete {}", table.row_word()));
        remove_row(&mut self.lib, table, row);
        if self.selected == Some((table, row)) {
            self.selected = None;
        }
    }

    /// Paste of tab-separated lines into `table`: one new row per line, the fields in column order; ONE undo step.
    /// Every line is checked first – a refused field refuses the whole paste (nothing changes).
    pub fn paste_rows(&mut self, table: Table, text: &str) -> Result<usize, String> {
        let lines: Vec<&str> = text
            .lines()
            .map(|l| l.trim_end_matches('\r'))
            .filter(|l| !l.trim().is_empty())
            .collect();
        if lines.is_empty() {
            return Ok(0);
        }
        let mut lib = self.lib.clone();
        let mut ids = Vec::new();
        for (n, line) in lines.iter().enumerate() {
            let id = match table {
                Table::Families => {
                    let r = Family::new(self.ids.as_mut());
                    let id = r.id;
                    lib.families.push(r);
                    id
                }
                Table::Housings => {
                    let r = Housing::new(self.ids.as_mut());
                    let id = r.id;
                    lib.housings.push(r);
                    id
                }
                Table::Contacts => {
                    let r = Contact::new(self.ids.as_mut());
                    let id = r.id;
                    lib.contacts.push(r);
                    id
                }
                Table::BoardMpns => {
                    let r = BoardMpn::new(self.ids.as_mut());
                    let id = r.id;
                    lib.board_mpns.push(r);
                    id
                }
            };
            for (col, field) in table.cols().iter().zip(line.split('\t')) {
                set_cell(&mut lib, table, id, *col, field)
                    .map_err(|e| format!("pasted line {}, {}: {e}", n + 1, col.title()))?;
            }
            ids.push(id);
        }
        self.edit = None;
        self.end_session();
        self.checkpoint(format!("Paste {} rows", ids.len()));
        self.lib = lib;
        Ok(ids.len())
    }

    /// The "New family…" dialog's Create: adds the family (one undo step) and puts it into the target row's Family
    /// cell.
    pub fn create_family(&mut self) -> Result<OurId, String> {
        let Some(d) = self.new_family.clone() else {
            return Err("no dialog".into());
        };
        let mut lib = self.lib.clone();
        let f = Family::new(self.ids.as_mut());
        let id = f.id;
        lib.families.push(f);
        for (col, v) in [
            (Col::Name, &d.name),
            (Col::Maker, &d.maker),
            (Col::Pitch, &d.pitch),
            (Col::Rows, &d.rows),
            (Col::Keying, &d.keying),
            (Col::Source, &d.source),
        ] {
            set_cell(&mut lib, Table::Families, id, col, v)
                .map_err(|e| format!("{}: {e}", col.title()))?;
        }
        if d.name.trim().is_empty() {
            return Err("Name: a new family needs a name.".into());
        }
        if let Some((t, row)) = d.target {
            set_cell(&mut lib, t, row, Col::Family, &d.name)?;
        }
        self.edit = None;
        self.end_session();
        self.checkpoint("Add Family".into());
        self.lib = lib;
        self.new_family = None;
        Ok(id)
    }

    /// Missing values of a row ("source, pitch"), empty when complete.
    pub fn missing(&self, row: OurId) -> String {
        self.lib
            .incomplete()
            .into_iter()
            .find(|i| i.id == row)
            .map(|i| i.missing.join(", "))
            .unwrap_or_default()
    }
}

/// What a frame of the document asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocReply {
    /// A message for the Messages panel.
    Message(String),
}

/// Draws the document. `keys` = this document has the keyboard (its tab is the focused one).
pub fn ui(ui: &mut egui::Ui, doc: &mut HarnessDoc, keys: bool) -> Vec<DocReply> {
    let mut out = Vec::new();
    ui.horizontal(|ui| {
        ui.strong(doc.lib.name.clone());
        ui.label(format!("– harness library · {}", doc.path.display()));
    });
    ui.horizontal(|ui| {
        for t in Table::ALL {
            let n = row_ids(&doc.lib, t).len();
            if ui
                .selectable_label(doc.table == t, format!("{} ({n})", t.title()))
                .on_hover_text(format!("Show the {} table", t.title()))
                .clicked()
                && doc.table != t
            {
                let _ = doc.commit_edit(None);
                doc.table = t;
            }
        }
    });
    let table = doc.table;
    ui.horizontal(|ui| {
        if ui
            .button(format!("Add {}", table.row_word()))
            .on_hover_text("A new row; type its cells, Tab moves to the next one, Enter ends")
            .clicked()
        {
            doc.add_row(table);
        }
        let sel = doc.selected.filter(|(t, _)| *t == table);
        if ui
            .add_enabled(
                sel.is_some(),
                egui::Button::new(format!("Delete {}", table.row_word())),
            )
            .on_disabled_hover_text("Select a row first (click its number)")
            .clicked()
        {
            doc.delete_ask = sel;
        }
    });
    ui.separator();

    // keys of the document (the editor's keys come first: Enter / Esc / Tab belong to it)
    if keys {
        if doc.edit.is_some() {
            let (enter, esc, tab, back) = ui.input_mut(|i| {
                use egui::{Key, Modifiers as M};
                (
                    i.consume_key(M::NONE, Key::Enter),
                    i.consume_key(M::NONE, Key::Escape),
                    i.consume_key(M::NONE, Key::Tab),
                    i.consume_key(M::SHIFT, Key::Tab),
                )
            });
            if esc {
                doc.cancel_edit();
            } else if enter {
                let _ = doc.commit_edit(None);
            } else if tab || back {
                let _ = doc.commit_edit(Some(if back { -1 } else { 1 }));
            }
        } else if doc.delete_ask.is_none() && doc.new_family.is_none() {
            let (del, enter, paste) = ui.input_mut(|i| {
                use egui::{Key, Modifiers as M};
                let paste = i.events.iter().find_map(|e| match e {
                    egui::Event::Paste(t) => Some(t.clone()),
                    _ => None,
                });
                (
                    i.consume_key(M::NONE, Key::Delete),
                    i.consume_key(M::NONE, Key::Enter),
                    paste,
                )
            });
            let sel = doc.selected.filter(|(t, _)| *t == table);
            if del && sel.is_some() {
                doc.delete_ask = sel;
            }
            if let (true, Some((t, r))) = (enter, sel) {
                doc.begin_edit(t, r, t.cols()[0]);
            }
            if let Some(p) = paste.filter(|p| p.contains('\t') || p.contains('\n')) {
                match doc.paste_rows(table, &p) {
                    Ok(n) => out.push(DocReply::Message(format!(
                        "{}: pasted {n} {} rows",
                        doc.path.display(),
                        table.row_word().to_lowercase()
                    ))),
                    Err(e) => out.push(DocReply::Message(format!("{}: {e}", doc.path.display()))),
                }
            }
        }
    }

    let cols = table.cols();
    let rows = row_ids(&doc.lib, table);
    let incomplete: std::collections::BTreeMap<OurId, String> = doc
        .lib
        .incomplete()
        .into_iter()
        .map(|i| (i.id, i.missing.join(", ")))
        .collect();
    let mut click: Option<(OurId, Col)> = None;
    let mut select: Option<OurId> = None;
    let mut new_family_for: Option<OurId> = None;
    let mut pick_family: Option<(OurId, String)> = None;
    let err_col = ui.visuals().error_fg_color;
    egui::ScrollArea::both()
        .id_salt(("hlib_table", table.title()))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Grid::new(("hlib_grid", table.title()))
                .striped(true)
                .min_col_width(24.0)
                .show(ui, |ui| {
                    ui.strong("#");
                    for c in cols {
                        ui.strong(c.title()).on_hover_text(c.hint(table));
                    }
                    ui.strong("Status");
                    ui.end_row();
                    for (i, row) in rows.iter().enumerate() {
                        let sel = doc.selected == Some((table, *row));
                        let r = ui
                            .selectable_label(sel, format!("{}", i + 1))
                            .on_hover_text("Select the row (Delete removes it, Enter edits it)");
                        let rname = format!("{} row {}", table.row_word(), i + 1);
                        r.widget_info(|| {
                            egui::WidgetInfo::selected(
                                egui::WidgetType::SelectableLabel,
                                true,
                                sel,
                                &rname,
                            )
                        });
                        if r.clicked() {
                            select = Some(*row);
                        }
                        for c in cols {
                            let editing = doc
                                .edit
                                .as_ref()
                                .is_some_and(|e| e.table == table && e.row == *row && e.col == *c);
                            if editing {
                                let e = doc.edit.as_mut().expect("editing");
                                ui.vertical(|ui| {
                                    let id = ui.make_persistent_id(("hlib_cell", *row, *c));
                                    let mut out = egui::TextEdit::singleline(&mut e.text)
                                        .id(id)
                                        .lock_focus(true)
                                        .desired_width(140.0)
                                        .hint_text(c.hint(table))
                                        .show(ui);
                                    let resp = out.response.clone();
                                    if e.focus {
                                        // the whole value is selected: typing replaces it (as in a spreadsheet),
                                        // the arrow keys keep it
                                        resp.request_focus();
                                        let n = e.text.chars().count();
                                        out.state.cursor.set_char_range(Some(
                                            egui::text::CCursorRange::two(
                                                egui::text::CCursor::new(0),
                                                egui::text::CCursor::new(n),
                                            ),
                                        ));
                                        out.state.store(ui.ctx(), id);
                                        e.focus = false;
                                    }
                                    if resp.has_focus() {
                                        e.had_focus = true;
                                    }
                                    if let Some(why) = &e.error {
                                        ui.colored_label(err_col, why);
                                    }
                                    if *c == Col::Family {
                                        // the droplist of the library's families + New family…
                                        let typed = e.text.trim().to_lowercase();
                                        for f in &doc.lib.families {
                                            if f.name.is_empty()
                                                || (!typed.is_empty()
                                                    && !f.name.to_lowercase().contains(&typed))
                                            {
                                                continue;
                                            }
                                            if ui.small_button(&f.name).clicked() {
                                                pick_family = Some((*row, f.name.clone()));
                                            }
                                        }
                                        if ui.small_button("New family…").clicked() {
                                            new_family_for = Some(*row);
                                        }
                                    }
                                    // the pointer elsewhere took the keyboard: the typed value is taken (as on Enter)
                                    if resp.lost_focus() && e.had_focus && !keys {
                                        click = Some((*row, *c));
                                    }
                                });
                            } else {
                                let text = cell_text(&doc.lib, table, *row, *c);
                                let shown = if text.is_empty() {
                                    "·".to_string()
                                } else {
                                    text.clone()
                                };
                                let r = ui
                                    .add(egui::Button::new(shown).frame(false))
                                    .on_hover_text(format!("{} – {}", c.title(), c.hint(table)));
                                let cname = format!("{} {}", rname, c.title());
                                let label = if text.is_empty() { cname } else { text };
                                r.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::WidgetType::Button,
                                        true,
                                        &label,
                                    )
                                });
                                if r.clicked() {
                                    click = Some((*row, *c));
                                }
                            }
                        }
                        match incomplete.get(row) {
                            Some(m) => {
                                ui.colored_label(err_col, format!("missing: {m}"));
                            }
                            None => {
                                ui.label("complete");
                            }
                        }
                        ui.end_row();
                    }
                });
            if rows.is_empty() {
                ui.label(format!(
                    "No {} yet – \"Add {}\" adds one.",
                    table.title().to_lowercase(),
                    table.row_word()
                ));
            }
        });
    if let Some(r) = select {
        let _ = doc.commit_edit(None);
        doc.selected = Some((table, r));
    }
    if let Some((r, name)) = pick_family {
        if let Some(e) = doc.edit.as_mut().filter(|e| e.row == r) {
            e.text = name;
        }
        let _ = doc.commit_edit(None);
    }
    if let Some(r) = new_family_for {
        let typed = doc
            .edit
            .as_ref()
            .map(|e| e.text.trim().to_string())
            .unwrap_or_default();
        doc.cancel_edit();
        doc.new_family = Some(NewFamilyDialog {
            target: Some((table, r)),
            name: typed,
            rows: "1".into(),
            ..Default::default()
        });
    }
    if let Some((r, c)) = click {
        let same = doc
            .edit
            .as_ref()
            .is_some_and(|e| e.table == table && e.row == r && e.col == c);
        if same {
            let _ = doc.commit_edit(None); // focus lost to the pointer
        } else {
            doc.begin_edit(table, r, c);
        }
    }
    dialogs(ui.ctx(), doc);
    out
}

/// The document's own dialogs: Delete <row>? and New family….
fn dialogs(ctx: &egui::Context, doc: &mut HarnessDoc) {
    if let Some((t, r)) = doc.delete_ask {
        let name = row_name(&doc.lib, t, r);
        let mut open = true;
        let mut yes = false;
        let mut no = false;
        let dlg = crate::prompt_window(ctx, format!("Delete {}", t.row_word()))
            .id(egui::Id::new(("hlib_delete", doc.path.clone())))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(format!("Delete {} {name}?", t.row_word().to_lowercase()));
                if t == Table::Families {
                    ui.label("Rows that use the family lose it (and its keying).");
                }
                ui.horizontal(|ui| {
                    yes = ui.button("Delete").clicked();
                    no = ui.button("Cancel").clicked();
                });
            });
        crate::esc_closes(ctx, &dlg, &mut open);
        if yes {
            doc.delete_row(t, r);
            doc.delete_ask = None;
        } else if no || !open {
            doc.delete_ask = None;
        }
    }
    if doc.new_family.is_some() {
        let mut open = true;
        let mut create = false;
        let mut cancel = false;
        let dlg = crate::dialog_window(ctx, "New Family")
            .id(egui::Id::new(("hlib_new_family", doc.path.clone())))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                let d = doc.new_family.as_mut().expect("dialog");
                egui::Grid::new("hlib_new_family_grid").show(ui, |ui| {
                    for (label, v, hint) in [
                        ("Name", &mut d.name, "e.g. SYN-2.54 crimp"),
                        ("Maker", &mut d.maker, ""),
                        ("Pitch", &mut d.pitch, Col::Pitch.hint(Table::Families)),
                        ("Rows", &mut d.rows, "1 to 4"),
                        ("Keying", &mut d.keying, Col::Keying.hint(Table::Families)),
                        ("Source", &mut d.source, Col::Source.hint(Table::Families)),
                    ] {
                        ui.label(label);
                        let r = ui.add(
                            egui::TextEdit::singleline(v)
                                .desired_width(260.0)
                                .hint_text(hint),
                        );
                        let n = format!("New Family {label} field");
                        r.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, &n)
                        });
                        ui.end_row();
                    }
                });
                if let Some(e) = &d.error {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                ui.horizontal(|ui| {
                    create = ui.button("Create").clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        crate::esc_closes(ctx, &dlg, &mut open);
        if create {
            if let Err(e) = doc.create_family() {
                if let Some(d) = doc.new_family.as_mut() {
                    d.error = Some(e);
                }
            }
        } else if cancel || !open {
            doc.new_family = None;
        }
    }
}

/// File › New › Harness Library… (name + folder) and File › Open Harness Library… (path).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FileDialog {
    /// true = New (name + folder), false = Open (path).
    pub new: bool,
    pub name: String,
    pub folder: String,
    pub path: String,
    pub error: Option<String>,
}

/// What the file dialog's button asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileChoice {
    Create { folder: PathBuf, name: String },
    Open(PathBuf),
}

/// Draws the New / Open dialog; `None` while nothing was chosen. `open` turns false on Cancel / × / Esc.
pub fn file_dialog(ctx: &egui::Context, d: &mut FileDialog, open: &mut bool) -> Option<FileChoice> {
    let mut go = false;
    let mut cancel = false;
    let title = if d.new {
        "New Harness Library"
    } else {
        "Open Harness Library"
    };
    let dlg = crate::dialog_window(ctx, title)
        .open(open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            let enter = |r: &egui::Response, ui: &egui::Ui| {
                r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
            };
            if d.new {
                egui::Grid::new("hlib_file_grid").show(ui, |ui| {
                    ui.label("Name");
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut d.name)
                            .desired_width(360.0)
                            .hint_text("library name (the file is <name>.TrHlib)"),
                    );
                    r.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::TextEdit,
                            true,
                            "Harness Library Name field",
                        )
                    });
                    go |= enter(&r, ui);
                    ui.end_row();
                    ui.label("Folder");
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut d.folder)
                            .desired_width(360.0)
                            .hint_text("folder the file is written to"),
                    );
                    r.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::WidgetType::TextEdit,
                            true,
                            "Harness Library Folder field",
                        )
                    });
                    go |= enter(&r, ui);
                    ui.end_row();
                });
            } else {
                ui.label("Harness library file (.TrHlib):");
                let r = ui.add(
                    egui::TextEdit::singleline(&mut d.path)
                        .desired_width(420.0)
                        .hint_text("path to the .TrHlib file"),
                );
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::TextEdit,
                        true,
                        "Harness Library Path field",
                    )
                });
                go |= enter(&r, ui);
            }
            if let Some(e) = &d.error {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            ui.horizontal(|ui| {
                go |= ui.button(if d.new { "Create" } else { "Open" }).clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
    crate::esc_closes(ctx, &dlg, open);
    if cancel {
        *open = false;
    }
    if !go || !*open {
        return None;
    }
    let clean = |s: &str| crate::open_input::clean_input(s).unwrap_or_else(|| s.trim().to_string());
    if d.new {
        Some(FileChoice::Create {
            folder: PathBuf::from(clean(&d.folder)),
            name: d.name.trim().to_string(),
        })
    } else {
        let p = clean(&d.path);
        if p.is_empty() {
            d.error = Some("Type the path of a .TrHlib file.".into());
            return None;
        }
        Some(FileChoice::Open(PathBuf::from(p)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::our_id::SeededIds;

    fn doc() -> HarnessDoc {
        let mut ids = SeededIds::new(7);
        let lib = HarnessLibrary::new("Syn", &mut ids);
        HarnessDoc::with_ids(PathBuf::from("Syn.TrHlib"), lib, Box::new(ids))
    }

    fn type_row(d: &mut HarnessDoc, table: Table, cells: &[&str]) -> OurId {
        let id = d.add_row(table);
        for (n, v) in cells.iter().enumerate() {
            d.edit.as_mut().unwrap().text = v.to_string();
            let last = n + 1 == cells.len();
            d.commit_edit(if last { None } else { Some(1) }).unwrap();
        }
        id
    }

    #[test]
    fn a_new_row_and_its_cells_are_one_undo_step() {
        let mut d = doc();
        type_row(
            &mut d,
            Table::Families,
            &["SYN-2.54 crimp", "Synthetic", "2.54mm", "1", "", "measured"],
        );
        assert_eq!(d.lib.families.len(), 1);
        assert_eq!(d.lib.families[0].pitch, 254_000_000);
        assert!(d.is_dirty());
        assert_eq!(d.undo_label(), Some("Add Family"));
        d.undo();
        assert!(d.lib.families.is_empty());
        assert!(!d.is_dirty());
        d.redo();
        assert_eq!(d.lib.families[0].name, "SYN-2.54 crimp");
        // a later edit of a cell is a step of its own
        d.begin_edit(Table::Families, d.lib.families[0].id, Col::Note);
        d.edit.as_mut().unwrap().text = "n".into();
        d.commit_edit(None).unwrap();
        assert_eq!(d.undo_label(), Some("Change Note"));
        d.undo();
        assert_eq!(d.lib.families[0].note, "");
        assert_eq!(d.lib.families[0].name, "SYN-2.54 crimp");
    }

    #[test]
    fn esc_keeps_the_old_value() {
        let mut d = doc();
        let f = type_row(&mut d, Table::Families, &["A"]);
        d.begin_edit(Table::Families, f, Col::Name);
        d.edit.as_mut().unwrap().text = "B".into();
        d.cancel_edit();
        assert_eq!(d.lib.families[0].name, "A");
    }

    #[test]
    fn a_value_the_format_cannot_hold_is_refused_in_the_cell() {
        let mut d = doc();
        type_row(
            &mut d,
            Table::Families,
            &["F", "", "2.54mm", "2", "A, B", "measured"],
        );
        let h = d.add_row(Table::Housings);
        for (col, v) in [(Col::Family, "f"), (Col::Positions, "4"), (Col::Rows, "2")] {
            d.begin_edit(Table::Housings, h, col);
            d.edit.as_mut().unwrap().text = v.into();
            d.commit_edit(None).unwrap();
        }
        assert_eq!(d.lib.housings[0].family, Some(d.lib.families[0].id));
        d.begin_edit(Table::Housings, h, Col::Keying);
        d.edit.as_mut().unwrap().text = "C".into();
        assert!(d.commit_edit(None).is_err());
        assert!(d.edit.as_ref().unwrap().error.is_some());
        assert_eq!(d.lib.housings[0].keying, "");
        d.edit.as_mut().unwrap().text = "B".into();
        d.commit_edit(None).unwrap();
        assert_eq!(d.lib.housings[0].keying, "B");
        // positions not divisible by the rows
        d.begin_edit(Table::Housings, h, Col::Positions);
        d.edit.as_mut().unwrap().text = "5".into();
        assert!(d.commit_edit(None).is_err());
        d.cancel_edit();
        // an unknown family
        d.begin_edit(Table::Housings, h, Col::Family);
        d.edit.as_mut().unwrap().text = "nope".into();
        assert!(d.commit_edit(None).unwrap_err().contains("no family"));
    }

    #[test]
    fn contact_ranges_and_units() {
        let mut d = doc();
        type_row(
            &mut d,
            Table::Families,
            &["F", "", "2.54mm", "1", "", "measured"],
        );
        let c = type_row(
            &mut d,
            Table::Contacts,
            &[
                "SYN-C1",
                "Synthetic",
                "F",
                "socket",
                "0.2-0.5",
                "1.0-1.6mm",
                "sn",
                "3A",
                "measured",
            ],
        );
        let k = &d.lib.contacts[0];
        assert_eq!((k.wire_min, k.wire_max), (200_000, 500_000));
        assert_eq!(
            (k.insulation_min, k.insulation_max),
            (100_000_000, 160_000_000)
        );
        assert_eq!(k.plating, Some(Plating::Sn));
        assert_eq!(k.rating_ma, 3000);
        assert_eq!(d.missing(c), "");
        assert!(cell_text(&d.lib, Table::Contacts, c, Col::Wire).starts_with("0.2-0.5 mm²"));
        d.begin_edit(Table::Contacts, c, Col::Wire);
        assert_eq!(d.edit.as_ref().unwrap().text, "0.2-0.5");
        d.edit.as_mut().unwrap().text = "0.5-0.2".into();
        assert!(d.commit_edit(None).is_err());
    }

    #[test]
    fn deleting_a_family_clears_its_references() {
        let mut d = doc();
        let f = type_row(
            &mut d,
            Table::Families,
            &["F", "", "2.54mm", "1", "K", "measured"],
        );
        type_row(
            &mut d,
            Table::Housings,
            &["SYN-H", "", "F", "plug", "2", "1", "K"],
        );
        d.delete_row(Table::Families, f);
        assert_eq!(d.lib.housings[0].family, None);
        assert_eq!(d.lib.housings[0].keying, "");
        assert!(d.lib.validate().is_ok());
        d.undo();
        assert_eq!(d.lib.housings[0].family, Some(f));
    }

    #[test]
    fn paste_is_one_transaction_and_all_or_nothing() {
        let mut d = doc();
        assert_eq!(
            d.paste_rows(
                Table::Families,
                "A\tm\t1mm\t1\t\tsrc\nB\tm\t2mm\t1\t\tsrc\n"
            )
            .unwrap(),
            2
        );
        assert_eq!(d.undo_label(), Some("Paste 2 rows"));
        assert!(d.paste_rows(Table::Families, "C\tm\tbad\n").is_err());
        assert_eq!(d.lib.families.len(), 2);
        d.undo();
        assert!(d.lib.families.is_empty());
    }

    #[test]
    fn create_save_reopen() {
        let dir = std::env::temp_dir().join(format!("tr_hlib_doc_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("Lib.TrHlib");
        let _ = std::fs::remove_file(&p);
        let mut d = HarnessDoc::create(&dir, "Lib").unwrap();
        assert!(HarnessDoc::create(&dir, "Lib").is_err());
        assert!(!d.is_dirty());
        type_row(
            &mut d,
            Table::Families,
            &["F", "", "2.54mm", "1", "", "measured"],
        );
        type_row(
            &mut d,
            Table::BoardMpns,
            &["SYN-B 1", "", "F", "header", "2", "1"],
        );
        // an editor still open is committed by Save
        d.begin_edit(Table::BoardMpns, d.lib.board_mpns[0].id, Col::Source);
        d.edit.as_mut().unwrap().text = "measured".into();
        d.save().unwrap();
        assert!(!d.is_dirty());
        let back = HarnessDoc::open(&p).unwrap();
        assert_eq!(back.lib.board_mpns[0].source, "measured");
        assert_eq!(back.lib.families[0].name, "F");
        assert!(is_harness_path(&p.to_string_lossy()));
        let _ = std::fs::remove_file(&p);
        let _ = std::fs::remove_dir(&dir);
    }
}
