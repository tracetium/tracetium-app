//! Text form of the harness library ([`crate::harness_lib`]): reader and writer of the `.TrHlib` file.
//!
//! The file is a JSON object written in ONE canonical way, so the same library always gives the same bytes: UTF-8,
//! LF, 2 spaces of indent, a final newline, keys in the fixed order of this module, every list of objects and every
//! list of references sorted by ID, integers only (no floating point number is written or accepted).
//!
//! The reader is strict and never panics: the text is parsed by [`crate::our_json`] (bounded by its limits), read
//! into a candidate library and checked by [`HarnessLibrary::validate`]; any problem is an [`HlibError`] naming
//! the JSON path (e.g. `housings[3].family`, index in file order) and the line, and nothing is returned. The
//! reader accepts lists and keys in any order and CR LF line ends; it rejects unknown, repeated and missing keys,
//! numbers with a fraction or exponent, negative or too large numbers, IDs of the wrong form or kind, a different
//! `format` and a `version` other than 1. Incomplete rows (a required value still empty) are read and written back
//! unchanged.

use crate::harness_lib::{
    BoardMpn, Contact, Family, Gender, HarnessLibrary, HlibError, Housing, Plating, Role,
};
use crate::our_id::{self, IdKind, OurId};
use crate::our_json::{self, quoted, Node, Val};

pub use crate::our_json::Limits;

/// Value of the `format` key.
pub const FORMAT: &str = "tracetium-harness-library";
/// The format version this program writes, and the newest it reads.
pub const VERSION: i64 = 1;
/// File name extension (without the dot).
pub const EXTENSION: &str = "TrHlib";

impl HarnessLibrary {
    /// The canonical text. `Err` when the library breaks a structural invariant.
    pub fn to_text(&self) -> Result<String, HlibError> {
        self.validate()?;
        let mut lib = self.clone();
        lib.normalize();
        Ok(write(&lib))
    }

    /// Reads a library from its text with the default [`Limits`]. The lists come back in ID order.
    pub fn from_text(text: &str) -> Result<HarnessLibrary, HlibError> {
        HarnessLibrary::from_text_with(text, Limits::default())
    }

    /// Reads a library from the bytes of a file (must be UTF-8).
    pub fn from_bytes(bytes: &[u8]) -> Result<HarnessLibrary, HlibError> {
        HarnessLibrary::from_text(utf8(bytes)?)
    }

    /// Reads a library from its text with the given limits.
    pub fn from_text_with(text: &str, limits: Limits) -> Result<HarnessLibrary, HlibError> {
        let root = our_json::parse(text, limits).map_err(|e| HlibError {
            path: String::new(),
            line: Some(e.line),
            message: e.message,
        })?;
        let mut lib = read_library(&root)?;
        lib.validate()?;
        lib.normalize();
        Ok(lib)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// shared with the harness document (`crate::harness_file`)

/// The bytes of a file as text.
pub(crate) fn utf8(bytes: &[u8]) -> Result<&str, HlibError> {
    std::str::from_utf8(bytes).map_err(|e| {
        let line = 1 + bytes[..e.valid_up_to()]
            .iter()
            .filter(|b| **b == b'\n')
            .count();
        HlibError {
            path: String::new(),
            line: Some(u32::try_from(line).unwrap_or(u32::MAX)),
            message: "the file is not UTF-8 text".to_string(),
        }
    })
}

/// `format` and `version` of the file, before its keys: another file and a newer one say so instead of failing on a
/// key this program does not know. `what` names the file kind: "a harness library".
pub(crate) fn check_header(
    root: &Node,
    format: &str,
    version: i64,
    what: &str,
) -> Result<(), HlibError> {
    let Val::Obj(entries) = &root.val else {
        return Ok(()); // the key reader names it
    };
    for (key, node) in entries {
        match (key.as_str(), &node.val) {
            ("format", Val::Str(f)) if f != format => {
                return Err(at(
                    "format",
                    node,
                    format!("\"{f}\" is not {what} (expected \"{format}\")"),
                ));
            }
            ("version", Val::Int(v)) if *v > version => {
                return Err(at(
                    "version",
                    node,
                    format!("version {v} is newer than this program reads ({version})"),
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------
// writer

/// A rendered JSON value of one key.
fn s(text: &str) -> String {
    quoted(text)
}

pub(crate) fn id(id: OurId) -> String {
    format!("\"{id}\"")
}

fn opt_id(v: Option<OurId>) -> String {
    v.map_or_else(|| "null".to_string(), id)
}

fn opt_word(v: Option<&'static str>) -> String {
    v.map_or_else(|| "null".to_string(), |w| format!("\"{w}\""))
}

pub(crate) fn texts(list: &[String]) -> String {
    let items: Vec<String> = list.iter().map(|t| quoted(t)).collect();
    format!("[{}]", items.join(", "))
}

fn ids(list: &[OurId]) -> String {
    let items: Vec<String> = list.iter().map(|i| id(*i)).collect();
    format!("[{}]", items.join(", "))
}

/// `"key": [ { … }, … ]` with each object's keys in the given order; `[]` when empty.
pub(crate) fn list(out: &mut String, key: &str, objects: &[Vec<(&str, String)>], last: bool) {
    let end = if last { "\n" } else { ",\n" };
    if objects.is_empty() {
        out.push_str(&format!("  \"{key}\": []{end}"));
        return;
    }
    out.push_str(&format!("  \"{key}\": [\n"));
    for (i, fields) in objects.iter().enumerate() {
        out.push_str("    {\n");
        for (k, (name, value)) in fields.iter().enumerate() {
            let comma = if k + 1 < fields.len() { "," } else { "" };
            out.push_str(&format!("      \"{name}\": {value}{comma}\n"));
        }
        out.push_str(if i + 1 < objects.len() {
            "    },\n"
        } else {
            "    }\n"
        });
    }
    out.push_str(&format!("  ]{end}"));
}

fn write(lib: &HarnessLibrary) -> String {
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str(&format!("  \"format\": {},\n", quoted(FORMAT)));
    out.push_str(&format!("  \"version\": {VERSION},\n"));
    out.push_str(&format!("  \"id\": {},\n", id(lib.id)));
    out.push_str(&format!("  \"name\": {},\n", quoted(&lib.name)));

    let families: Vec<Vec<(&str, String)>> = lib
        .families
        .iter()
        .map(|f| {
            vec![
                ("id", id(f.id)),
                ("name", s(&f.name)),
                ("maker", s(&f.maker)),
                ("pitch", f.pitch.to_string()),
                ("rows", f.rows.to_string()),
                ("keying", texts(&f.keying)),
                ("source", s(&f.source)),
                ("note", s(&f.note)),
            ]
        })
        .collect();
    list(&mut out, "families", &families, false);

    let housings: Vec<Vec<(&str, String)>> = lib
        .housings
        .iter()
        .map(|h| {
            vec![
                ("id", id(h.id)),
                ("mpn", s(&h.mpn)),
                ("maker", s(&h.maker)),
                ("family", opt_id(h.family)),
                ("role", opt_word(h.role.map(Role::as_str))),
                ("positions", h.positions.to_string()),
                ("rows", h.rows.to_string()),
                ("keying", s(&h.keying)),
                ("contacts", ids(&h.contacts)),
                ("mates", texts(&h.mates)),
                ("source", s(&h.source)),
            ]
        })
        .collect();
    list(&mut out, "housings", &housings, false);

    let contacts: Vec<Vec<(&str, String)>> = lib
        .contacts
        .iter()
        .map(|c| {
            vec![
                ("id", id(c.id)),
                ("mpn", s(&c.mpn)),
                ("maker", s(&c.maker)),
                ("families", ids(&c.families)),
                ("gender", opt_word(c.gender.map(Gender::as_str))),
                ("wire_min", c.wire_min.to_string()),
                ("wire_max", c.wire_max.to_string()),
                ("insulation_min", c.insulation_min.to_string()),
                ("insulation_max", c.insulation_max.to_string()),
                ("plating", opt_word(c.plating.map(Plating::as_str))),
                ("rating_ma", c.rating_ma.to_string()),
                ("source", s(&c.source)),
            ]
        })
        .collect();
    list(&mut out, "contacts", &contacts, false);

    let board_mpns: Vec<Vec<(&str, String)>> = lib
        .board_mpns
        .iter()
        .map(|b| {
            vec![
                ("id", id(b.id)),
                ("mpn", s(&b.mpn)),
                ("maker", s(&b.maker)),
                ("family", opt_id(b.family)),
                ("role", opt_word(b.role.map(Role::as_str))),
                ("positions", b.positions.to_string()),
                ("rows", b.rows.to_string()),
                ("keying", s(&b.keying)),
                ("source", s(&b.source)),
            ]
        })
        .collect();
    list(&mut out, "board_mpns", &board_mpns, true);

    out.push_str("}\n");
    out
}

// ---------------------------------------------------------------------------------------------------------------
// reader

pub(crate) fn at(path: &str, node: &Node, message: impl Into<String>) -> HlibError {
    HlibError {
        path: path.to_string(),
        line: Some(node.line),
        message: message.into(),
    }
}

/// The keys of one object: every key must be known, present once and used.
pub(crate) struct Fields<'a> {
    path: String,
    node: &'a Node,
    entries: &'a [(String, Node)],
}

impl<'a> Fields<'a> {
    pub(crate) fn new(path: &str, node: &'a Node, keys: &[&str]) -> Result<Fields<'a>, HlibError> {
        let Val::Obj(entries) = &node.val else {
            return Err(at(
                path,
                node,
                format!("an object is expected, not {}", node.val.what()),
            ));
        };
        for (i, (key, value)) in entries.iter().enumerate() {
            let kpath = join(path, key);
            if !keys.contains(&key.as_str()) {
                return Err(at(&kpath, value, format!("unknown key \"{key}\"")));
            }
            if entries[..i].iter().any(|(k, _)| k == key) {
                return Err(at(&kpath, value, format!("the key \"{key}\" is repeated")));
            }
        }
        for key in keys {
            if !entries.iter().any(|(k, _)| k == key) {
                return Err(at(path, node, format!("the key \"{key}\" is missing")));
            }
        }
        Ok(Fields {
            path: path.to_string(),
            node,
            entries,
        })
    }

    pub(crate) fn get(&self, key: &str) -> (String, &'a Node) {
        let node = self
            .entries
            .iter()
            .find(|(k, _)| k == key)
            .map_or(self.node, |(_, n)| n);
        (join(&self.path, key), node)
    }

    pub(crate) fn text(&self, key: &str) -> Result<String, HlibError> {
        let (path, node) = self.get(key);
        match &node.val {
            Val::Str(t) => Ok(t.clone()),
            other => Err(at(
                &path,
                node,
                format!("a text is expected, not {}", other.what()),
            )),
        }
    }

    pub(crate) fn int(&self, key: &str, min: i64, max: i64) -> Result<i64, HlibError> {
        let (path, node) = self.get(key);
        match &node.val {
            Val::Int(v) if (min..=max).contains(v) => Ok(*v),
            Val::Int(v) => Err(at(
                &path,
                node,
                format!("the number {v} is outside {min} to {max}"),
            )),
            other => Err(at(
                &path,
                node,
                format!("an integer is expected, not {}", other.what()),
            )),
        }
    }

    fn u32(&self, key: &str) -> Result<u32, HlibError> {
        Ok(self.int(key, 0, i64::from(u32::MAX))? as u32)
    }

    fn u64(&self, key: &str) -> Result<u64, HlibError> {
        Ok(self.int(key, 0, i64::MAX)? as u64)
    }

    pub(crate) fn id(&self, key: &str, kind: IdKind) -> Result<OurId, HlibError> {
        let (path, node) = self.get(key);
        read_id(&path, node, kind)
    }

    fn opt_id(&self, key: &str, kind: IdKind) -> Result<Option<OurId>, HlibError> {
        let (path, node) = self.get(key);
        match &node.val {
            Val::Null => Ok(None),
            _ => read_id(&path, node, kind).map(Some),
        }
    }

    fn opt_word<T>(
        &self,
        key: &str,
        words: &[&str],
        from: impl Fn(&str) -> Option<T>,
    ) -> Result<Option<T>, HlibError> {
        let (path, node) = self.get(key);
        match &node.val {
            Val::Null => Ok(None),
            Val::Str(w) => from(w).map(Some).ok_or_else(|| {
                at(
                    &path,
                    node,
                    format!("\"{w}\" is not one of {} or null", words.join(", ")),
                )
            }),
            other => Err(at(
                &path,
                node,
                format!("a text is expected, not {}", other.what()),
            )),
        }
    }

    pub(crate) fn items(&self, key: &str) -> Result<(String, &'a [Node]), HlibError> {
        let (path, node) = self.get(key);
        match &node.val {
            Val::Arr(items) => Ok((path, items)),
            other => Err(at(
                &path,
                node,
                format!("a list is expected, not {}", other.what()),
            )),
        }
    }

    pub(crate) fn texts(&self, key: &str) -> Result<Vec<String>, HlibError> {
        let (path, items) = self.items(key)?;
        items
            .iter()
            .enumerate()
            .map(|(i, n)| match &n.val {
                Val::Str(t) => Ok(t.clone()),
                other => Err(at(
                    &format!("{path}[{i}]"),
                    n,
                    format!("a text is expected, not {}", other.what()),
                )),
            })
            .collect()
    }

    fn ids(&self, key: &str, kind: IdKind) -> Result<Vec<OurId>, HlibError> {
        let (path, items) = self.items(key)?;
        items
            .iter()
            .enumerate()
            .map(|(i, n)| read_id(&format!("{path}[{i}]"), n, kind))
            .collect()
    }
}

fn join(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_string()
    } else {
        format!("{path}.{key}")
    }
}

pub(crate) fn read_id(path: &str, node: &Node, kind: IdKind) -> Result<OurId, HlibError> {
    let Val::Str(text) = &node.val else {
        return Err(at(
            path,
            node,
            format!("an ID text is expected, not {}", node.val.what()),
        ));
    };
    our_id::parse_kind(text, kind).map_err(|e| at(path, node, format!("\"{text}\" {e}")))
}

const LIB_KEYS: [&str; 8] = [
    "format",
    "version",
    "id",
    "name",
    "families",
    "housings",
    "contacts",
    "board_mpns",
];
const FAMILY_KEYS: [&str; 8] = [
    "id", "name", "maker", "pitch", "rows", "keying", "source", "note",
];
const HOUSING_KEYS: [&str; 11] = [
    "id",
    "mpn",
    "maker",
    "family",
    "role",
    "positions",
    "rows",
    "keying",
    "contacts",
    "mates",
    "source",
];
const CONTACT_KEYS: [&str; 12] = [
    "id",
    "mpn",
    "maker",
    "families",
    "gender",
    "wire_min",
    "wire_max",
    "insulation_min",
    "insulation_max",
    "plating",
    "rating_ma",
    "source",
];
const BOARD_MPN_KEYS: [&str; 9] = [
    "id",
    "mpn",
    "maker",
    "family",
    "role",
    "positions",
    "rows",
    "keying",
    "source",
];
const ROLE_WORDS: [&str; 4] = ["plug", "receptacle", "header", "b2b"];
const GENDER_WORDS: [&str; 2] = ["pin", "socket"];
const PLATING_WORDS: [&str; 4] = ["Sn", "Au", "Ag", "other"];

fn read_library(root: &Node) -> Result<HarnessLibrary, HlibError> {
    check_header(root, FORMAT, VERSION, "a harness library")?;
    let f = Fields::new("", root, &LIB_KEYS)?;
    let format = f.text("format")?;
    if format != FORMAT {
        let (path, node) = f.get("format");
        return Err(at(
            &path,
            node,
            format!("\"{format}\" is not a harness library (expected \"{FORMAT}\")"),
        ));
    }
    f.int("version", VERSION, VERSION)?;
    let id = f.id("id", IdKind::HarnessLibrary)?;
    let name = f.text("name")?;

    let (path, items) = f.items("families")?;
    let families = items
        .iter()
        .enumerate()
        .map(|(i, n)| read_family(&format!("{path}[{i}]"), n))
        .collect::<Result<Vec<_>, _>>()?;
    let (path, items) = f.items("housings")?;
    let housings = items
        .iter()
        .enumerate()
        .map(|(i, n)| read_housing(&format!("{path}[{i}]"), n))
        .collect::<Result<Vec<_>, _>>()?;
    let (path, items) = f.items("contacts")?;
    let contacts = items
        .iter()
        .enumerate()
        .map(|(i, n)| read_contact(&format!("{path}[{i}]"), n))
        .collect::<Result<Vec<_>, _>>()?;
    let (path, items) = f.items("board_mpns")?;
    let board_mpns = items
        .iter()
        .enumerate()
        .map(|(i, n)| read_board_mpn(&format!("{path}[{i}]"), n))
        .collect::<Result<Vec<_>, _>>()?;

    Ok(HarnessLibrary {
        id,
        name,
        families,
        housings,
        contacts,
        board_mpns,
    })
}

fn read_family(path: &str, node: &Node) -> Result<Family, HlibError> {
    let f = Fields::new(path, node, &FAMILY_KEYS)?;
    Ok(Family {
        id: f.id("id", IdKind::Family)?,
        name: f.text("name")?,
        maker: f.text("maker")?,
        pitch: f.int("pitch", 0, i64::MAX)?,
        rows: f.u32("rows")?,
        keying: f.texts("keying")?,
        source: f.text("source")?,
        note: f.text("note")?,
    })
}

fn read_housing(path: &str, node: &Node) -> Result<Housing, HlibError> {
    let f = Fields::new(path, node, &HOUSING_KEYS)?;
    Ok(Housing {
        id: f.id("id", IdKind::Housing)?,
        mpn: f.text("mpn")?,
        maker: f.text("maker")?,
        family: f.opt_id("family", IdKind::Family)?,
        role: f.opt_word("role", &ROLE_WORDS, Role::from_word)?,
        positions: f.u32("positions")?,
        rows: f.u32("rows")?,
        keying: f.text("keying")?,
        contacts: f.ids("contacts", IdKind::Contact)?,
        mates: f.texts("mates")?,
        source: f.text("source")?,
    })
}

fn read_contact(path: &str, node: &Node) -> Result<Contact, HlibError> {
    let f = Fields::new(path, node, &CONTACT_KEYS)?;
    Ok(Contact {
        id: f.id("id", IdKind::Contact)?,
        mpn: f.text("mpn")?,
        maker: f.text("maker")?,
        families: f.ids("families", IdKind::Family)?,
        gender: f.opt_word("gender", &GENDER_WORDS, Gender::from_word)?,
        wire_min: f.u64("wire_min")?,
        wire_max: f.u64("wire_max")?,
        insulation_min: f.int("insulation_min", 0, i64::MAX)?,
        insulation_max: f.int("insulation_max", 0, i64::MAX)?,
        plating: f.opt_word("plating", &PLATING_WORDS, Plating::from_word)?,
        rating_ma: f.u32("rating_ma")?,
        source: f.text("source")?,
    })
}

fn read_board_mpn(path: &str, node: &Node) -> Result<BoardMpn, HlibError> {
    let f = Fields::new(path, node, &BOARD_MPN_KEYS)?;
    Ok(BoardMpn {
        id: f.id("id", IdKind::BoardMpn)?,
        mpn: f.text("mpn")?,
        maker: f.text("maker")?,
        family: f.opt_id("family", IdKind::Family)?,
        role: f.opt_word("role", &ROLE_WORDS, Role::from_word)?,
        positions: f.u32("positions")?,
        rows: f.u32("rows")?,
        keying: f.text("keying")?,
        source: f.text("source")?,
    })
}
