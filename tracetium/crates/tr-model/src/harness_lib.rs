//! The **harness library** – our own small format for connector knowledge (Q-216, R9 phase 1): connector families,
//! cable-side mating parts (housings) with their explicit mates, crimp contacts, and the table "board connector
//! MPN → family" that gives a connector read from an original board its family without writing anything next to
//! the original (board connectors stay in their original libraries and are only read).
//!
//! This module is the model and its invariants; the text form (`.TrHlib`) is [`crate::harness_lib_file`], the
//! public format note is `docs/formats/harness-library.md`.
//!
//! Two kinds of problems are told apart:
//! * **structural** problems make a library unusable and are an `Err` of [`HarnessLibrary::validate`] (and of the
//!   reader): an ID of the wrong kind, a repeated ID, a reference to an object that is not in the library, a range
//!   whose minimum is above its maximum, positions not divisible by rows, a keying variant the family does not
//!   have, two rows of one table with the same maker and MPN, …;
//! * **incomplete** rows are work in progress – a required value is still empty (no MPN, no source, no family, …).
//!   They are stored and written back unchanged; [`HarnessLibrary::incomplete`] lists them with the reason, and the
//!   lookups skip them.
//!
//! Units: lengths (pitch, insulation diameter) in the engine unit (1 = 10 pm), wire cross-sections in µm²
//! (0.5 mm² = 500 000), currents in mA – integers only. AWG is never stored; [`awg_area_mm2`] shows it next to mm².

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::our_id::{self, IdKind, IdSource, OurId};

/// Most rows of a connector family / part.
pub const MAX_ROWS: u32 = 4;

/// How a connector part mates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Role {
    Plug,
    Receptacle,
    Header,
    /// Board-to-board.
    B2b,
}

impl Role {
    pub const ALL: [Role; 4] = [Role::Plug, Role::Receptacle, Role::Header, Role::B2b];

    /// The word written in the file.
    pub const fn as_str(self) -> &'static str {
        match self {
            Role::Plug => "plug",
            Role::Receptacle => "receptacle",
            Role::Header => "header",
            Role::B2b => "b2b",
        }
    }

    pub fn from_word(word: &str) -> Option<Role> {
        Role::ALL.into_iter().find(|r| r.as_str() == word)
    }
}

/// Gender of a crimp contact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Gender {
    Pin,
    Socket,
}

impl Gender {
    pub const ALL: [Gender; 2] = [Gender::Pin, Gender::Socket];

    pub const fn as_str(self) -> &'static str {
        match self {
            Gender::Pin => "pin",
            Gender::Socket => "socket",
        }
    }

    pub fn from_word(word: &str) -> Option<Gender> {
        Gender::ALL.into_iter().find(|g| g.as_str() == word)
    }
}

/// Contact plating.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Plating {
    Sn,
    Au,
    Ag,
    Other,
}

impl Plating {
    pub const ALL: [Plating; 4] = [Plating::Sn, Plating::Au, Plating::Ag, Plating::Other];

    pub const fn as_str(self) -> &'static str {
        match self {
            Plating::Sn => "Sn",
            Plating::Au => "Au",
            Plating::Ag => "Ag",
            Plating::Other => "other",
        }
    }

    pub fn from_word(word: &str) -> Option<Plating> {
        Plating::ALL.into_iter().find(|p| p.as_str() == word)
    }
}

/// A connector family (one level: family + keying variants).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Family {
    pub id: OurId,
    /// Unique inside the library when not empty.
    pub name: String,
    pub maker: String,
    /// Contact pitch in the engine unit.
    pub pitch: i64,
    /// 1..=[`MAX_ROWS`].
    pub rows: u32,
    /// Names of the keying variants; empty = no keying.
    pub keying: Vec<String>,
    /// Where the values come from (datasheet title + revision, URL, "measured"); empty = incomplete row.
    pub source: String,
    pub note: String,
}

/// A cable-side mating part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Housing {
    pub id: OurId,
    pub mpn: String,
    pub maker: String,
    pub family: Option<OurId>,
    pub role: Option<Role>,
    pub positions: u32,
    pub rows: u32,
    /// One of the family's keying variants, or empty.
    pub keying: String,
    /// Crimp contacts allowed in this housing (sorted by ID).
    pub contacts: Vec<OurId>,
    /// MPNs this part mates with (board connectors, or another housing for cable-to-cable), as entered.
    pub mates: Vec<String>,
    pub source: String,
}

/// A crimp contact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contact {
    pub id: OurId,
    pub mpn: String,
    pub maker: String,
    /// Families the contact fits (sorted by ID).
    pub families: Vec<OurId>,
    pub gender: Option<Gender>,
    /// Wire cross-section range in µm².
    pub wire_min: u64,
    pub wire_max: u64,
    /// Insulation diameter range in the engine unit.
    pub insulation_min: i64,
    pub insulation_max: i64,
    pub plating: Option<Plating>,
    /// Current per contact in mA.
    pub rating_ma: u32,
    pub source: String,
}

/// A row of the table "board connector MPN → family".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardMpn {
    pub id: OurId,
    pub mpn: String,
    /// Empty = any maker.
    pub maker: String,
    pub family: Option<OurId>,
    pub role: Option<Role>,
    pub positions: u32,
    pub rows: u32,
    pub keying: String,
    pub source: String,
}

/// A harness library document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessLibrary {
    pub id: OurId,
    pub name: String,
    pub families: Vec<Family>,
    pub housings: Vec<Housing>,
    pub contacts: Vec<Contact>,
    pub board_mpns: Vec<BoardMpn>,
}

/// A structural problem of a library, or a problem of its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HlibError {
    /// JSON path of the value, e.g. `housings[3].family` (index in the order of the file / of the list);
    /// empty for a problem of the text as a whole.
    pub path: String,
    /// Line in the text, when the problem comes from a text.
    pub line: Option<u32>,
    pub message: String,
}

impl fmt::Display for HlibError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.path.is_empty(), self.line) {
            (false, Some(line)) => write!(f, "{} (line {line}): {}", self.path, self.message),
            (false, None) => write!(f, "{}: {}", self.path, self.message),
            (true, Some(line)) => write!(f, "line {line}: {}", self.message),
            (true, None) => write!(f, "{}", self.message),
        }
    }
}

impl std::error::Error for HlibError {}

pub(crate) fn fail(path: impl Into<String>, message: impl Into<String>) -> HlibError {
    HlibError {
        path: path.into(),
        line: None,
        message: message.into(),
    }
}

/// A row with a required value still missing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incomplete {
    /// Path of the row, e.g. `housings[2]` (index in the current order of the list).
    pub path: String,
    pub id: OurId,
    /// The missing values, e.g. `["source", "family"]`.
    pub missing: Vec<&'static str>,
}

/// The form an MPN is compared in: trimmed, lower case, all white space removed. MPNs are stored as entered.
pub fn normalize_mpn(mpn: &str) -> String {
    mpn.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Maker names compare trimmed and case-insensitive.
fn normalize_maker(maker: &str) -> String {
    maker.trim().to_lowercase()
}

impl Family {
    /// A new family with a freshly minted ID and rows = 1, everything else empty.
    pub fn new(ids: &mut dyn IdSource) -> Family {
        Family {
            id: our_id::mint(IdKind::Family, ids),
            name: String::new(),
            maker: String::new(),
            pitch: 0,
            rows: 1,
            keying: Vec::new(),
            source: String::new(),
            note: String::new(),
        }
    }
}

impl Housing {
    pub fn new(ids: &mut dyn IdSource) -> Housing {
        Housing {
            id: our_id::mint(IdKind::Housing, ids),
            mpn: String::new(),
            maker: String::new(),
            family: None,
            role: None,
            positions: 0,
            rows: 1,
            keying: String::new(),
            contacts: Vec::new(),
            mates: Vec::new(),
            source: String::new(),
        }
    }
}

impl Contact {
    pub fn new(ids: &mut dyn IdSource) -> Contact {
        Contact {
            id: our_id::mint(IdKind::Contact, ids),
            mpn: String::new(),
            maker: String::new(),
            families: Vec::new(),
            gender: None,
            wire_min: 0,
            wire_max: 0,
            insulation_min: 0,
            insulation_max: 0,
            plating: None,
            rating_ma: 0,
            source: String::new(),
        }
    }
}

impl BoardMpn {
    pub fn new(ids: &mut dyn IdSource) -> BoardMpn {
        BoardMpn {
            id: our_id::mint(IdKind::BoardMpn, ids),
            mpn: String::new(),
            maker: String::new(),
            family: None,
            role: None,
            positions: 0,
            rows: 1,
            keying: String::new(),
            source: String::new(),
        }
    }
}

impl HarnessLibrary {
    /// An empty library with a freshly minted ID.
    pub fn new(name: &str, ids: &mut dyn IdSource) -> HarnessLibrary {
        HarnessLibrary {
            id: our_id::mint(IdKind::HarnessLibrary, ids),
            name: name.to_string(),
            families: Vec::new(),
            housings: Vec::new(),
            contacts: Vec::new(),
            board_mpns: Vec::new(),
        }
    }

    /// Puts every list (and every list of references) in ID order – the order of the file.
    pub fn normalize(&mut self) {
        self.families.sort_by_key(|f| f.id);
        self.housings.sort_by_key(|h| h.id);
        self.contacts.sort_by_key(|c| c.id);
        self.board_mpns.sort_by_key(|b| b.id);
        for h in &mut self.housings {
            h.contacts.sort();
        }
        for c in &mut self.contacts {
            c.families.sort();
        }
    }

    pub fn family(&self, id: OurId) -> Option<&Family> {
        self.families.iter().find(|f| f.id == id)
    }

    /// Checks every structural invariant (module docs). The first problem found is returned; its path indexes the
    /// lists in their current order.
    pub fn validate(&self) -> Result<(), HlibError> {
        check_kind("id", self.id, IdKind::HarnessLibrary)?;
        let mut ids: BTreeMap<OurId, String> = BTreeMap::new();
        ids.insert(self.id, "id".to_string());
        let mut seen = |id: OurId, kind: IdKind, path: String| -> Result<(), HlibError> {
            check_kind(&format!("{path}.id"), id, kind)?;
            if let Some(first) = ids.get(&id) {
                return Err(fail(
                    format!("{path}.id"),
                    format!("the ID {id} is already used by {first}"),
                ));
            }
            ids.insert(id, path);
            Ok(())
        };
        for (i, f) in self.families.iter().enumerate() {
            seen(f.id, IdKind::Family, format!("families[{i}]"))?;
        }
        for (i, h) in self.housings.iter().enumerate() {
            seen(h.id, IdKind::Housing, format!("housings[{i}]"))?;
        }
        for (i, c) in self.contacts.iter().enumerate() {
            seen(c.id, IdKind::Contact, format!("contacts[{i}]"))?;
        }
        for (i, b) in self.board_mpns.iter().enumerate() {
            seen(b.id, IdKind::BoardMpn, format!("board_mpns[{i}]"))?;
        }

        let families: BTreeMap<OurId, &Family> = self.families.iter().map(|f| (f.id, f)).collect();
        let contacts: BTreeSet<OurId> = self.contacts.iter().map(|c| c.id).collect();

        let mut names: BTreeMap<String, usize> = BTreeMap::new();
        for (i, f) in self.families.iter().enumerate() {
            let path = format!("families[{i}]");
            if f.pitch < 0 {
                return Err(fail(format!("{path}.pitch"), "the pitch is negative"));
            }
            check_rows(&path, f.rows)?;
            let mut variants = BTreeSet::new();
            for (k, v) in f.keying.iter().enumerate() {
                if v.trim().is_empty() {
                    return Err(fail(
                        format!("{path}.keying[{k}]"),
                        "a keying variant has no name",
                    ));
                }
                if !variants.insert(v.as_str()) {
                    return Err(fail(
                        format!("{path}.keying[{k}]"),
                        format!("the keying variant \"{v}\" is listed twice"),
                    ));
                }
            }
            let name = f.name.trim().to_lowercase();
            if !name.is_empty() {
                if let Some(first) = names.insert(name, i) {
                    return Err(fail(
                        format!("{path}.name"),
                        format!(
                            "the family name \"{}\" is already used by families[{first}]",
                            f.name
                        ),
                    ));
                }
            }
        }

        let mut keys = MpnKeys::default();
        for (i, h) in self.housings.iter().enumerate() {
            let path = format!("housings[{i}]");
            check_part(&path, h.family, h.positions, h.rows, &h.keying, &families)?;
            let mut listed = BTreeSet::new();
            for (k, c) in h.contacts.iter().enumerate() {
                let cpath = format!("{path}.contacts[{k}]");
                check_kind(&cpath, *c, IdKind::Contact)?;
                if !contacts.contains(c) {
                    return Err(fail(
                        cpath,
                        format!("the contact {c} is not in the library"),
                    ));
                }
                if !listed.insert(*c) {
                    return Err(fail(cpath, format!("the contact {c} is listed twice")));
                }
            }
            keys.check(&path, "housing", &h.maker, &h.mpn)?;
        }

        let mut keys = MpnKeys::default();
        for (i, c) in self.contacts.iter().enumerate() {
            let path = format!("contacts[{i}]");
            let mut listed = BTreeSet::new();
            for (k, f) in c.families.iter().enumerate() {
                let fpath = format!("{path}.families[{k}]");
                check_kind(&fpath, *f, IdKind::Family)?;
                if !families.contains_key(f) {
                    return Err(fail(fpath, format!("the family {f} is not in the library")));
                }
                if !listed.insert(*f) {
                    return Err(fail(fpath, format!("the family {f} is listed twice")));
                }
            }
            if c.wire_min > c.wire_max {
                return Err(fail(
                    format!("{path}.wire_min"),
                    format!(
                        "wire_min {} µm² is above wire_max {} µm²",
                        c.wire_min, c.wire_max
                    ),
                ));
            }
            if c.insulation_min < 0 {
                return Err(fail(
                    format!("{path}.insulation_min"),
                    "the insulation diameter is negative",
                ));
            }
            if c.insulation_min > c.insulation_max {
                return Err(fail(
                    format!("{path}.insulation_min"),
                    format!(
                        "insulation_min {} is above insulation_max {}",
                        c.insulation_min, c.insulation_max
                    ),
                ));
            }
            keys.check(&path, "contact", &c.maker, &c.mpn)?;
        }

        let mut keys = MpnKeys::default();
        for (i, b) in self.board_mpns.iter().enumerate() {
            let path = format!("board_mpns[{i}]");
            check_part(&path, b.family, b.positions, b.rows, &b.keying, &families)?;
            keys.check(&path, "board connector", &b.maker, &b.mpn)?;
        }
        Ok(())
    }

    /// Rows with a required value still missing, in list order (families, housings, contacts, board MPNs).
    pub fn incomplete(&self) -> Vec<Incomplete> {
        let mut out = Vec::new();
        let mut push = |path: String, id: OurId, missing: Vec<&'static str>| {
            if !missing.is_empty() {
                out.push(Incomplete { path, id, missing });
            }
        };
        for (i, f) in self.families.iter().enumerate() {
            let mut m = Vec::new();
            if f.name.trim().is_empty() {
                m.push("name");
            }
            if f.pitch == 0 {
                m.push("pitch");
            }
            if f.source.trim().is_empty() {
                m.push("source");
            }
            push(format!("families[{i}]"), f.id, m);
        }
        for (i, h) in self.housings.iter().enumerate() {
            let mut m = Vec::new();
            if h.mpn.trim().is_empty() {
                m.push("mpn");
            }
            if h.family.is_none() {
                m.push("family");
            }
            if h.role.is_none() {
                m.push("role");
            }
            if h.positions == 0 {
                m.push("positions");
            }
            if h.source.trim().is_empty() {
                m.push("source");
            }
            push(format!("housings[{i}]"), h.id, m);
        }
        for (i, c) in self.contacts.iter().enumerate() {
            let mut m = Vec::new();
            if c.mpn.trim().is_empty() {
                m.push("mpn");
            }
            if c.families.is_empty() {
                m.push("families");
            }
            if c.gender.is_none() {
                m.push("gender");
            }
            if c.wire_max == 0 {
                m.push("wire_max");
            }
            if c.insulation_max == 0 {
                m.push("insulation_max");
            }
            if c.plating.is_none() {
                m.push("plating");
            }
            if c.source.trim().is_empty() {
                m.push("source");
            }
            push(format!("contacts[{i}]"), c.id, m);
        }
        for (i, b) in self.board_mpns.iter().enumerate() {
            let mut m = Vec::new();
            if b.mpn.trim().is_empty() {
                m.push("mpn");
            }
            if b.family.is_none() {
                m.push("family");
            }
            if b.role.is_none() {
                m.push("role");
            }
            if b.positions == 0 {
                m.push("positions");
            }
            if b.source.trim().is_empty() {
                m.push("source");
            }
            push(format!("board_mpns[{i}]"), b.id, m);
        }
        out
    }
}

pub(crate) fn check_kind(path: &str, id: OurId, kind: IdKind) -> Result<(), HlibError> {
    if id.kind() != kind {
        return Err(fail(
            path,
            our_id::IdError::WrongKind {
                expected: kind,
                found: id.kind(),
            }
            .to_string(),
        ));
    }
    Ok(())
}

fn check_rows(path: &str, rows: u32) -> Result<(), HlibError> {
    if !(1..=MAX_ROWS).contains(&rows) {
        return Err(fail(
            format!("{path}.rows"),
            format!("rows must be 1 to {MAX_ROWS}, not {rows}"),
        ));
    }
    Ok(())
}

/// Family reference, rows, positions and keying of a housing or a board-MPN row.
fn check_part(
    path: &str,
    family: Option<OurId>,
    positions: u32,
    rows: u32,
    keying: &str,
    families: &BTreeMap<OurId, &Family>,
) -> Result<(), HlibError> {
    check_rows(path, rows)?;
    if !positions.is_multiple_of(rows) {
        return Err(fail(
            format!("{path}.positions"),
            format!("{positions} positions cannot be split into {rows} equal rows"),
        ));
    }
    let Some(fid) = family else {
        return Ok(());
    };
    check_kind(&format!("{path}.family"), fid, IdKind::Family)?;
    let Some(fam) = families.get(&fid) else {
        return Err(fail(
            format!("{path}.family"),
            format!("the family {fid} is not in the library"),
        ));
    };
    if !keying.is_empty() && !fam.keying.iter().any(|k| k == keying) {
        return Err(fail(
            format!("{path}.keying"),
            format!(
                "the keying \"{keying}\" is not a variant of the family \"{}\"",
                fam.name
            ),
        ));
    }
    Ok(())
}

/// (maker, MPN) pairs of one table.
#[derive(Default)]
struct MpnKeys {
    seen: BTreeMap<(String, String), String>,
}

impl MpnKeys {
    fn check(&mut self, path: &str, what: &str, maker: &str, mpn: &str) -> Result<(), HlibError> {
        let norm = normalize_mpn(mpn);
        if norm.is_empty() {
            return Ok(());
        }
        let key = (normalize_maker(maker), norm);
        if let Some(first) = self.seen.get(&key) {
            return Err(fail(
                format!("{path}.mpn"),
                format!("the {what} \"{mpn}\" of this maker is already in {first}"),
            ));
        }
        self.seen.insert(key, path.to_string());
        Ok(())
    }
}

/// Diameter in mm of an AWG gauge by the definition of the gauge: d = 0.127 mm · 92^((36 − n)/39).
/// Gauges 0, 00, 000, 0000 are n = 0, −1, −2, −3.
pub fn awg_diameter_mm(gauge: i32) -> f64 {
    0.127 * 92f64.powf(f64::from(36 - gauge) / 39.0)
}

/// Cross-section in mm² of an AWG gauge (round wire of [`awg_diameter_mm`]). For display only – never stored.
pub fn awg_area_mm2(gauge: i32) -> f64 {
    let d = awg_diameter_mm(gauge);
    std::f64::consts::PI / 4.0 * d * d
}

/// The AWG gauge (0000 = −3 … 40) whose cross-section is closest (by ratio) to `area_um2`; `None` for 0.
pub fn nearest_awg(area_um2: u64) -> Option<i32> {
    if area_um2 == 0 {
        return None;
    }
    let mm2 = area_um2 as f64 / 1e6;
    (-3..=40).min_by(|a, b| {
        let da = (awg_area_mm2(*a) / mm2).ln().abs();
        let db = (awg_area_mm2(*b) / mm2).ln().abs();
        da.total_cmp(&db)
    })
}
