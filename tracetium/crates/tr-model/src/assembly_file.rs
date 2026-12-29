//! Text form of the assembly document ([`crate::assembly`]): reader and writer of the `.TrMbd` file.
//!
//! The file is a JSON object written in ONE canonical way, so the same document always gives the same bytes and a
//! change shows as a small text difference: UTF-8, LF, 2 spaces of indent, a final newline, keys in the fixed order
//! of this module, lists of objects sorted by ID, pin lists and pin maps in [`crate::assembly::pin_order`], lengths as integers in
//! the internal unit (10 pm), rotations as integers ×1e9. No floating point number is ever written or accepted.
//!
//! The reader is strict and never panics: the text is parsed by [`crate::our_json`] (bounded by its limits) and
//! checked into a candidate document first; any problem is an [`AssemblyError`] naming the line and – for
//! everything except text that is not JSON or is over a limit – the field, and nothing is returned. It accepts
//! the lists and the keys of an object in any order, CR LF line ends and a leading byte order mark (as the other
//! formats on `our_json` do). It rejects unknown and repeated keys, numbers with a fraction or exponent, IDs of
//! the wrong form or kind, repeated IDs, references to objects that are not in the file, a newer format version,
//! and input over the [`Limits`].
//!
//! Five keys are optional, so a file written before they existed keeps its bytes:
//! * `harness_libraries`: a list of relative paths in the user's order (not sorted – the order is
//!   the lookup order). It is written only when the list is not empty; absent and `[]` read as the same empty list.
//! * `boards[].block`: `[x, y]`, where the user put the board's block in the block view. It
//!   is written (last in the board entry) only for a block the user placed; absent = not placed. `null` is not
//!   accepted in its place.
//! * `harnesses`: the harness entries ([`crate::assembly_harness`]), after the connections; written only when not empty.
//! * `parts`: the mechanical parts ([`crate::assembly_part`]), the last list; written only when not empty.
//! * `parts[].connectors`: the places cables end at a part ([`crate::assembly_part_connector`]), in the user's order,
//!   the last key of the part; written only when not empty.

use std::collections::BTreeSet;

use crate::assembly::{
    harness_library_list, Assembly, AssemblyError, BoardEntry, Connection, ConnectionKind,
    ConnectorRef, ErrorKind, Fault, SideUp, Transform,
};
use crate::assembly_harness::{duplicate_designator, HarnessUse};
use crate::assembly_part::{self, colour_of_text, colour_text, PartUse, OPAQUE};
use crate::assembly_part_connector::PartConnector;
use crate::our_id::{self, IdKind, OurId};
use crate::our_json::{self, quoted, JsonErrorKind, Node, Val};

/// Bounds of what the reader accepts (by default 16 MiB, 1 000 000 entries of one list, nesting 8), checked
/// before memory is spent on the input.
pub use crate::our_json::Limits;

/// Value of the `format` key.
pub const FORMAT: &str = "tracetium-assembly";
/// The format version this program writes, and the newest it reads.
pub const VERSION: i64 = 1;
/// File name extension (without the dot).
pub const EXTENSION: &str = "TrMbd";

impl Assembly {
    /// The canonical text of the document. `Err` when the document breaks an invariant ([`Assembly::validate`]).
    pub fn to_text(&self) -> Result<String, AssemblyError> {
        self.validate()?;
        Ok(write(self))
    }

    /// Reads a document from its text with the default [`Limits`].
    pub fn from_text(text: &str) -> Result<Assembly, AssemblyError> {
        Assembly::from_text_with(text, Limits::default())
    }

    /// Reads a document from the bytes of a file (must be UTF-8).
    pub fn from_bytes(bytes: &[u8]) -> Result<Assembly, AssemblyError> {
        let limits = Limits::default();
        if bytes.len() > limits.max_bytes {
            return Err(too_many_bytes(bytes.len(), limits));
        }
        let text = std::str::from_utf8(bytes).map_err(|e| {
            let line = 1 + bytes[..e.valid_up_to()]
                .iter()
                .filter(|b| **b == b'\n')
                .count();
            error(
                ErrorKind::Syntax,
                "",
                line as u32,
                "the file is not UTF-8 text",
            )
        })?;
        Assembly::from_text_with(text, limits)
    }

    /// Reads a document from its text with the given limits.
    pub fn from_text_with(text: &str, limits: Limits) -> Result<Assembly, AssemblyError> {
        read(text, limits)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// writer

fn write(asm: &Assembly) -> String {
    let mut out = String::new();
    out.push_str("{\n");
    out.push_str(&format!("  \"format\": {},\n", quoted(FORMAT)));
    out.push_str(&format!("  \"version\": {VERSION},\n"));
    out.push_str(&format!("  \"id\": \"{}\",\n", asm.id()));
    out.push_str(&format!("  \"name\": {},\n", quoted(&asm.name)));
    let libs = asm.harness_libraries();
    if !libs.is_empty() {
        let items: Vec<String> = libs.iter().map(|p| quoted(p)).collect();
        out.push_str(&format!(
            "  \"harness_libraries\": [{}],\n",
            items.join(", ")
        ));
    }

    list(&mut out, "boards", asm.boards(), true, |out, b| {
        out.push_str(&format!("      \"id\": \"{}\",\n", b.id()));
        out.push_str(&format!(
            "      \"designator\": {},\n",
            quoted(&b.designator)
        ));
        out.push_str(&format!("      \"project\": {},\n", quoted(&b.project)));
        out.push_str(&format!("      \"board\": {},\n", quoted(&b.board)));
        write_transform(out, &b.transform);
        let comma = if b.block.is_some() { "," } else { "" };
        out.push_str(&format!(
            "      \"side_up\": \"{}\"{comma}\n",
            b.side_up.as_str()
        ));
        if let Some([x, y]) = b.block {
            out.push_str(&format!("      \"block\": [{x}, {y}]\n"));
        }
    });

    list(&mut out, "connectors", asm.connectors(), true, |out, c| {
        out.push_str(&format!("      \"id\": \"{}\",\n", c.id()));
        out.push_str(&format!("      \"board\": \"{}\",\n", c.board()));
        out.push_str(&format!(
            "      \"designator\": {},\n",
            quoted(&c.designator)
        ));
        let key = c.source_key.as_deref().map_or("null".to_string(), quoted);
        out.push_str(&format!("      \"source_key\": {key},\n"));
        let pins: Vec<String> = c.pins().iter().map(|p| quoted(p)).collect();
        out.push_str(&format!("      \"pins\": [{}]\n", pins.join(", ")));
    });

    let harnesses = asm.harnesses().next().is_some();
    let parts = asm.parts().next().is_some();
    list(
        &mut out,
        "connections",
        asm.connections(),
        harnesses || parts,
        |out, c| {
            out.push_str(&format!("      \"id\": \"{}\",\n", c.id()));
            out.push_str(&format!("      \"kind\": \"{}\",\n", c.kind().as_str()));
            out.push_str(&format!("      \"a\": \"{}\",\n", c.a()));
            let b = c.b().map_or("null".to_string(), |b| format!("\"{b}\""));
            out.push_str(&format!("      \"b\": {b},\n"));
            if c.pin_map().is_empty() {
                out.push_str("      \"pin_map\": []\n");
            } else {
                out.push_str("      \"pin_map\": [\n");
                let last = c.pin_map().len() - 1;
                for (i, (pa, pb)) in c.pin_map().iter().enumerate() {
                    let comma = if i < last { "," } else { "" };
                    out.push_str(&format!(
                        "        [{}, {}]{comma}\n",
                        quoted(pa),
                        quoted(pb)
                    ));
                }
                out.push_str("      ]\n");
            }
        },
    );
    if harnesses {
        list(&mut out, "harnesses", asm.harnesses(), parts, write_harness);
    }
    if parts {
        list(&mut out, "parts", asm.parts(), false, |out, p| {
            out.push_str(&format!("      \"id\": \"{}\",\n", p.id()));
            out.push_str(&format!(
                "      \"designator\": {},\n",
                quoted(&p.designator)
            ));
            out.push_str(&format!("      \"file\": {},\n", quoted(&p.file)));
            write_transform(out, &p.transform);
            let colour = p
                .colour
                .map_or("null".to_string(), |c| quoted(&colour_text(c)));
            out.push_str(&format!("      \"colour\": {colour},\n"));
            out.push_str(&format!("      \"opacity\": {}", p.opacity));
            if !p.connectors.is_empty() {
                out.push_str(",\n");
                let list: Vec<String> = p.connectors.iter().map(part_connector).collect();
                out.push_str(&rows("connectors", &list, "      "));
            }
            out.push('\n');
        });
    }

    out.push_str("}\n");
    out
}

fn write_transform(out: &mut String, t: &Transform) {
    out.push_str("      \"transform\": {\n");
    out.push_str(&format!("        \"origin\": {},\n", int_row(&t.origin)));
    out.push_str("        \"rotation\": [\n");
    for (i, row) in t.rotation.iter().enumerate() {
        let comma = if i < 2 { "," } else { "" };
        out.push_str(&format!("          {}{comma}\n", int_row(row)));
    }
    out.push_str("        ]\n");
    out.push_str("      },\n");
}

fn part_connector(c: &PartConnector) -> String {
    let pins: Vec<String> = c.pins().iter().map(|p| quoted(p)).collect();
    let mut lines = vec![
        format!("\"id\": \"{}\"", c.id()),
        format!("\"designator\": {}", quoted(&c.designator)),
        format!("\"pins\": [{}]", pins.join(", ")),
        format!("\"at\": {}", int_row(&c.at)),
        format!("\"out\": {}", int_row(&c.out())),
    ];
    let place = |pin: &String| {
        let at = c.pin_place(pin)?;
        Some(format!("            [{}, {}]", quoted(pin), int_row(&at)))
    };
    let places: Vec<String> = c.pins().iter().filter_map(place).collect();
    if !places.is_empty() {
        lines.push(format!(
            "\"places\": [\n{}\n          ]",
            places.join(",\n")
        ));
    }
    format!(
        "        {{\n          {}\n        }}",
        lines.join(",\n          ")
    )
}

fn write_harness(out: &mut String, h: &HarnessUse) {
    out.push_str(&format!("      \"id\": \"{}\",\n", h.id()));
    out.push_str(&format!(
        "      \"designator\": {},\n",
        quoted(&h.designator)
    ));
    out.push_str(&format!("      \"file\": {},\n", quoted(&h.file)));
    let ends: Vec<String> = h
        .ends()
        .iter()
        .map(|(end, connector)| format!("        [\"{end}\", \"{connector}\"]"))
        .collect();
    out.push_str(&rows("ends", &ends, "      "));
    out.push_str(",\n");
    let routes: Vec<String> = h
        .routes()
        .iter()
        .map(|((a, b), via)| {
            let points: Vec<String> = via
                .iter()
                .map(|p| format!("            {}", int_row(p)))
                .collect();
            format!(
                "        {{\n          \"between\": [\"{a}\", \"{b}\"],\n{}\n        }}",
                rows("via", &points, "          ")
            )
        })
        .collect();
    out.push_str(&rows("routes", &routes, "      "));
    out.push('\n');
}

/// `"key": [` with one ready row per entry, `]`; `[]` when empty. No line end after it.
fn rows(key: &str, entries: &[String], indent: &str) -> String {
    if entries.is_empty() {
        return format!("{indent}\"{key}\": []");
    }
    format!("{indent}\"{key}\": [\n{}\n{indent}]", entries.join(",\n"))
}

/// One top-level list of objects: `"key": [ { … }, { … } ]`, one object per entry, `[]` when empty.
fn list<'a, T: 'a>(
    out: &mut String,
    key: &str,
    entries: impl Iterator<Item = &'a T>,
    comma_after: bool,
    mut body: impl FnMut(&mut String, &T),
) {
    let end = if comma_after { ",\n" } else { "\n" };
    let mut entries = entries.peekable();
    if entries.peek().is_none() {
        out.push_str(&format!("  \"{key}\": []{end}"));
        return;
    }
    out.push_str(&format!("  \"{key}\": [\n"));
    while let Some(entry) = entries.next() {
        out.push_str("    {\n");
        body(out, entry);
        out.push_str(if entries.peek().is_some() {
            "    },\n"
        } else {
            "    }\n"
        });
    }
    out.push_str(&format!("  ]{end}"));
}

fn int_row(row: &[i64; 3]) -> String {
    format!("[{}, {}, {}]", row[0], row[1], row[2])
}

// ---------------------------------------------------------------------------------------------------------------
// reader: text → tree of values with line numbers ([`our_json`]) → checked document

fn error(kind: ErrorKind, field: &str, line: u32, message: impl Into<String>) -> AssemblyError {
    AssemblyError {
        kind,
        field: field.to_string(),
        line: Some(line),
        message: message.into(),
    }
}

fn too_many_bytes(len: usize, limits: Limits) -> AssemblyError {
    AssemblyError {
        kind: ErrorKind::TooLarge,
        field: String::new(),
        line: None,
        message: format!(
            "the file has {len} bytes, more than the {} accepted",
            limits.max_bytes
        ),
    }
}

/// `boards` + `[2]` → `boards[2]`; `boards[2]` + `id` → `boards[2].id`.
fn join(path: &str, part: &str) -> String {
    if part.is_empty() {
        path.to_string()
    } else if path.is_empty() || part.starts_with('[') {
        format!("{path}{part}")
    } else {
        format!("{path}.{part}")
    }
}

/// The tree of the text. A problem of the JSON layer has a line and no field.
fn parse(text: &str, limits: Limits) -> Result<Node, AssemblyError> {
    if text.len() > limits.max_bytes {
        return Err(too_many_bytes(text.len(), limits));
    }
    our_json::parse(text, limits).map_err(|e| {
        let kind = match e.kind {
            JsonErrorKind::Syntax => ErrorKind::Syntax,
            JsonErrorKind::TooLarge => ErrorKind::TooLarge,
        };
        error(kind, "", e.line, e.message)
    })
}

/// The keys of one object of the file.
struct Fields<'a> {
    path: String,
    line: u32,
    items: &'a [(String, Node)],
}

impl<'a> Fields<'a> {
    /// `node` must be an object with no key outside `known`.
    fn of(node: &'a Node, path: &str, known: &[&str]) -> Result<Fields<'a>, AssemblyError> {
        let Val::Obj(items) = &node.val else {
            return Err(wrong_type(node, path, "an object"));
        };
        // The first unknown or repeated key ends the loop, so it looks at no more than `known.len() + 1` keys.
        for (i, (key, value)) in items.iter().enumerate() {
            if !known.contains(&key.as_str()) {
                return Err(error(
                    ErrorKind::UnknownField,
                    &join(path, key),
                    value.line,
                    "the format has no such key",
                ));
            }
            if items[..i].iter().any(|(earlier, _)| earlier == key) {
                return Err(error(
                    ErrorKind::DuplicateField,
                    &join(path, key),
                    value.line,
                    "the key is written twice",
                ));
            }
        }
        Ok(Fields {
            path: path.to_string(),
            line: node.line,
            items,
        })
    }

    fn path_of(&self, key: &str) -> String {
        join(&self.path, key)
    }

    fn get(&self, key: &str) -> Result<&'a Node, AssemblyError> {
        self.items
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, node)| node)
            .ok_or_else(|| {
                error(
                    ErrorKind::Missing,
                    &self.path_of(key),
                    self.line,
                    "the key is missing",
                )
            })
    }

    fn text(&self, key: &str) -> Result<&'a str, AssemblyError> {
        text_of(self.get(key)?, &self.path_of(key))
    }

    fn list(&self, key: &str) -> Result<&'a [Node], AssemblyError> {
        list_of(self.get(key)?, &self.path_of(key))
    }

    fn id(&self, key: &str, kind: IdKind) -> Result<OurId, AssemblyError> {
        id_of(self.get(key)?, &self.path_of(key), kind)
    }

    /// The error of a fault found in this object: at the line of the faulty key when the object has it.
    fn place(&self, fault: Fault) -> AssemblyError {
        let key = fault.field.split('.').next().unwrap_or("");
        let line = self
            .items
            .iter()
            .find(|(k, _)| k == key)
            .map_or(self.line, |(_, node)| node.line);
        error(
            fault.kind,
            &join(&self.path, fault.field),
            line,
            fault.message,
        )
    }
}

fn wrong_type(node: &Node, path: &str, wanted: &str) -> AssemblyError {
    error(
        ErrorKind::Type,
        path,
        node.line,
        format!("must be {wanted}, found {}", node.val.what()),
    )
}

fn text_of<'a>(node: &'a Node, path: &str) -> Result<&'a str, AssemblyError> {
    match &node.val {
        Val::Str(text) => Ok(text),
        _ => Err(wrong_type(node, path, "a text")),
    }
}

fn list_of<'a>(node: &'a Node, path: &str) -> Result<&'a [Node], AssemblyError> {
    match &node.val {
        Val::Arr(items) => Ok(items),
        _ => Err(wrong_type(node, path, "a list")),
    }
}

fn int_of(node: &Node, path: &str) -> Result<i64, AssemblyError> {
    match &node.val {
        Val::Int(v) => Ok(*v),
        _ => Err(wrong_type(node, path, "an integer")),
    }
}

fn id_of(node: &Node, path: &str, kind: IdKind) -> Result<OurId, AssemblyError> {
    let text = text_of(node, path)?;
    our_id::parse_kind(text, kind)
        .map_err(|why| error(ErrorKind::Id, path, node.line, format!("'{text}' {why}")))
}

/// A list of exactly three integers.
fn int3(node: &Node, path: &str) -> Result<[i64; 3], AssemblyError> {
    let items = list_of(node, path)?;
    if items.len() != 3 {
        return Err(error(
            ErrorKind::Value,
            path,
            node.line,
            format!("must have 3 entries, found {}", items.len()),
        ));
    }
    let mut out = [0i64; 3];
    for (i, item) in items.iter().enumerate() {
        out[i] = int_of(item, &join(path, &format!("[{i}]")))?;
    }
    Ok(out)
}

fn read(text: &str, limits: Limits) -> Result<Assembly, AssemblyError> {
    let root = parse(text, limits)?;
    let top = Fields::of(
        &root,
        "",
        &[
            "format",
            "version",
            "id",
            "name",
            "harness_libraries",
            "boards",
            "connectors",
            "connections",
            "harnesses",
            "parts",
        ],
    )?;

    let format = top.get("format")?;
    if text_of(format, "format")? != FORMAT {
        return Err(error(
            ErrorKind::Value,
            "format",
            format.line,
            format!("must be \"{FORMAT}\" – this is not an assembly file"),
        ));
    }
    let version_node = top.get("version")?;
    let version = int_of(version_node, "version")?;
    if version < 1 {
        return Err(error(
            ErrorKind::Version,
            "version",
            version_node.line,
            "must be 1 or more",
        ));
    }
    if version > VERSION {
        return Err(error(
            ErrorKind::Version,
            "version",
            version_node.line,
            format!("format version {version} is newer than this program reads ({VERSION})"),
        ));
    }
    let mut asm = Assembly::with_id(top.id("id", IdKind::Assembly)?, top.text("name")?)
        .map_err(|fault| top.place(fault))?;
    if let Some((_, node)) = top.items.iter().find(|(k, _)| k == "harness_libraries") {
        let path = top.path_of("harness_libraries");
        let mut paths = Vec::new();
        for (i, item) in list_of(node, &path)?.iter().enumerate() {
            paths.push(text_of(item, &join(&path, &format!("[{i}]")))?);
        }
        asm.put_harness_libraries(harness_library_list(&paths).map_err(|fault| top.place(fault))?);
    }

    let mut designators = BTreeSet::new();
    for (i, node) in top.list("boards")?.iter().enumerate() {
        let f = Fields::of(
            node,
            &format!("boards[{i}]"),
            &[
                "id",
                "designator",
                "project",
                "board",
                "transform",
                "side_up",
                "block",
            ],
        )?;
        let transform = read_transform(&f)?;
        let side_node = f.get("side_up")?;
        let side_up = SideUp::from_text(f.text("side_up")?).ok_or_else(|| {
            error(
                ErrorKind::Value,
                &f.path_of("side_up"),
                side_node.line,
                "must be \"top\" or \"bottom\"",
            )
        })?;
        let block = match f.items.iter().find(|(k, _)| k == "block") {
            None => None,
            Some((_, node)) => {
                let path = f.path_of("block");
                let items = list_of(node, &path)?;
                if items.len() != 2 {
                    return Err(error(
                        ErrorKind::Value,
                        &path,
                        node.line,
                        format!("must be [x, y], found {} entries", items.len()),
                    ));
                }
                Some([
                    int_of(&items[0], &join(&path, "[0]"))?,
                    int_of(&items[1], &join(&path, "[1]"))?,
                ])
            }
        };
        let designator = f.text("designator")?;
        let entry = BoardEntry::build(
            f.id("id", IdKind::Board)?,
            designator,
            f.text("project")?,
            f.text("board")?,
            transform,
            side_up,
            block,
        );
        asm.insert_board_unique(entry)
            .map_err(|fault| f.place(fault))?;
        if !designators.insert(designator) {
            return Err(error(
                ErrorKind::Value,
                &f.path_of("designator"),
                f.get("designator")?.line,
                format!("board designator '{designator}' is used twice"),
            ));
        }
    }

    for (i, node) in top.list("connectors")?.iter().enumerate() {
        let f = Fields::of(
            node,
            &format!("connectors[{i}]"),
            &["id", "board", "designator", "source_key", "pins"],
        )?;
        let key_node = f.get("source_key")?;
        let source_key = match &key_node.val {
            Val::Null => None,
            _ => Some(text_of(key_node, &f.path_of("source_key"))?),
        };
        let pins_path = f.path_of("pins");
        let mut pins = Vec::new();
        for (p, pin) in f.list("pins")?.iter().enumerate() {
            pins.push(text_of(pin, &join(&pins_path, &format!("[{p}]")))?);
        }
        let entry = ConnectorRef::build(
            f.id("id", IdKind::Connector)?,
            f.id("board", IdKind::Board)?,
            f.text("designator")?,
            source_key,
            &pins,
        )
        .map_err(|fault| f.place(fault))?;
        asm.insert_connector(entry)
            .map_err(|fault| f.place(fault))?;
    }

    for (i, node) in top.list("connections")?.iter().enumerate() {
        let f = Fields::of(
            node,
            &format!("connections[{i}]"),
            &["id", "kind", "a", "b", "pin_map"],
        )?;
        let kind_node = f.get("kind")?;
        let kind = ConnectionKind::from_text(f.text("kind")?).ok_or_else(|| {
            error(
                ErrorKind::Value,
                &f.path_of("kind"),
                kind_node.line,
                "must be \"direct\" or \"harness\"",
            )
        })?;
        let b = match &f.get("b")?.val {
            Val::Null => None,
            _ => Some(f.id("b", IdKind::Connector)?),
        };
        let map_path = f.path_of("pin_map");
        let mut pairs = Vec::new();
        for (p, pair) in f.list("pin_map")?.iter().enumerate() {
            let pair_path = join(&map_path, &format!("[{p}]"));
            let ends = list_of(pair, &pair_path)?;
            if ends.len() != 2 {
                return Err(error(
                    ErrorKind::Value,
                    &pair_path,
                    pair.line,
                    format!(
                        "must be a pair [pin of a, pin of b], found {} entries",
                        ends.len()
                    ),
                ));
            }
            pairs.push((
                text_of(&ends[0], &join(&pair_path, "[0]"))?,
                text_of(&ends[1], &join(&pair_path, "[1]"))?,
            ));
        }
        let entry = Connection::build(
            f.id("id", IdKind::Connection)?,
            kind,
            f.id("a", IdKind::Connector)?,
            b,
            &pairs,
        )
        .map_err(|fault| f.place(fault))?;
        asm.insert_connection(entry)
            .map_err(|fault| f.place(fault))?;
    }

    // before the harnesses: cables end at parts
    if top.items.iter().any(|(k, _)| k == "parts") {
        let mut names = BTreeSet::new();
        for (i, node) in top.list("parts")?.iter().enumerate() {
            read_part(&mut asm, node, &format!("parts[{i}]"), &mut names)?;
        }
    }
    if top.items.iter().any(|(k, _)| k == "harnesses") {
        let mut names = BTreeSet::new();
        for (i, node) in top.list("harnesses")?.iter().enumerate() {
            read_harness(&mut asm, node, &format!("harnesses[{i}]"), &mut names)?;
        }
    }
    Ok(asm)
}

fn read_harness(
    asm: &mut Assembly,
    node: &Node,
    path: &str,
    names: &mut BTreeSet<String>,
) -> Result<(), AssemblyError> {
    let f = Fields::of(node, path, &["id", "designator", "file", "ends", "routes"])?;
    let mut entry = HarnessUse::with_id(
        f.id("id", IdKind::HarnessUse)?,
        f.text("designator")?,
        f.text("file")?,
    );
    let twice = |path: &str, node: &Node, what: &str| {
        error(
            ErrorKind::Value,
            path,
            node.line,
            format!("{what} is listed twice"),
        )
    };
    let ends_path = f.path_of("ends");
    for (i, item) in f.list("ends")?.iter().enumerate() {
        let path = join(&ends_path, &format!("[{i}]"));
        let [end, connector] = pair_of(item, &path, "[harness connector, connector reference]")?;
        let end = id_of(end, &join(&path, "[0]"), IdKind::HarnessConnector)?;
        let into = join(&path, "[1]");
        let kind = match text_of(connector, &into)?.split_once('_') {
            Some((prefix, _)) if prefix == IdKind::PartConnector.prefix() => IdKind::PartConnector,
            _ => IdKind::Connector,
        };
        let connector = id_of(connector, &into, kind)?;
        if entry.plug(end, Some(connector)).is_some() {
            return Err(twice(&path, item, "a harness connector"));
        }
    }
    let routes_path = f.path_of("routes");
    for (i, item) in f.list("routes")?.iter().enumerate() {
        let path = join(&routes_path, &format!("[{i}]"));
        let r = Fields::of(item, &path, &["between", "via"])?;
        let between = r.path_of("between");
        let [a, b] = pair_of(r.get("between")?, &between, "two harness connectors")?;
        let a = id_of(a, &join(&between, "[0]"), IdKind::HarnessConnector)?;
        let b = id_of(b, &join(&between, "[1]"), IdKind::HarnessConnector)?;
        if entry.route(a, b).is_some() {
            return Err(twice(&path, item, "a route"));
        }
        let via_path = r.path_of("via");
        let via = r
            .list("via")?
            .iter()
            .enumerate()
            .map(|(k, p)| int3(p, &join(&via_path, &format!("[{k}]"))))
            .collect::<Result<Vec<_>, _>>()?;
        entry.set_route(a, b, Some(via));
    }
    if !names.insert(entry.designator.clone()) {
        return Err(f.place(duplicate_designator(&entry.designator)));
    }
    asm.insert_harness_unique(entry)
        .map_err(|fault| f.place(fault))
}

/// The `transform` of an entry.
fn read_transform(f: &Fields) -> Result<Transform, AssemblyError> {
    let t = Fields::of(
        f.get("transform")?,
        &f.path_of("transform"),
        &["origin", "rotation"],
    )?;
    let rows_path = t.path_of("rotation");
    let rows_node = t.get("rotation")?;
    let rows = list_of(rows_node, &rows_path)?;
    if rows.len() != 3 {
        return Err(error(
            ErrorKind::Value,
            &rows_path,
            rows_node.line,
            format!("must have 3 rows, found {}", rows.len()),
        ));
    }
    let mut rotation = [[0i64; 3]; 3];
    for (r, row) in rows.iter().enumerate() {
        rotation[r] = int3(row, &join(&rows_path, &format!("[{r}]")))?;
    }
    Ok(Transform {
        origin: int3(t.get("origin")?, &t.path_of("origin"))?,
        rotation,
    })
}

fn read_part(
    asm: &mut Assembly,
    node: &Node,
    path: &str,
    names: &mut BTreeSet<String>,
) -> Result<(), AssemblyError> {
    let f = Fields::of(
        node,
        path,
        &[
            "id",
            "designator",
            "file",
            "transform",
            "colour",
            "opacity",
            "connectors",
        ],
    )?;
    let mut entry = PartUse::with_id(
        f.id("id", IdKind::PartUse)?,
        f.text("designator")?,
        f.text("file")?,
    );
    entry.transform = read_transform(&f)?;
    let colour = f.get("colour")?;
    if !matches!(colour.val, Val::Null) {
        let text = text_of(colour, &f.path_of("colour"))?;
        entry.colour = Some(colour_of_text(text).ok_or_else(|| {
            error(
                ErrorKind::Value,
                &f.path_of("colour"),
                colour.line,
                "must be \"#rrggbb\" or null",
            )
        })?);
    }
    let opacity = f.get("opacity")?;
    let number = int_of(opacity, &f.path_of("opacity"))?;
    entry.opacity = u8::try_from(number).map_err(|_| {
        error(
            ErrorKind::Value,
            &f.path_of("opacity"),
            opacity.line,
            format!("must be 1 to {OPAQUE}"),
        )
    })?;
    if f.items.iter().any(|(k, _)| k == "connectors") {
        let list_path = f.path_of("connectors");
        for (i, item) in f.list("connectors")?.iter().enumerate() {
            let c = Fields::of(
                item,
                &join(&list_path, &format!("[{i}]")),
                &["id", "designator", "pins", "at", "out", "places"],
            )?;
            let mut made = PartConnector::with_id(
                c.id("id", IdKind::PartConnector)?,
                c.text("designator")?,
                int3(c.get("at")?, &c.path_of("at"))?,
            );
            made.set_out(int3(c.get("out")?, &c.path_of("out"))?);
            let pins_path = c.path_of("pins");
            let mut pins = Vec::new();
            for (k, pin) in c.list("pins")?.iter().enumerate() {
                pins.push(text_of(pin, &join(&pins_path, &format!("[{k}]")))?.to_string());
            }
            made.set_pins(pins);
            if c.items.iter().any(|(k, _)| k == "places") {
                let list_path = c.path_of("places");
                for (k, row) in c.list("places")?.iter().enumerate() {
                    let path = join(&list_path, &format!("[{k}]"));
                    let [pin, at] = pair_of(row, &path, "[pin, [x, y, z]]")?;
                    let pin = text_of(pin, &path)?;
                    let wrong = |why: String| error(ErrorKind::Value, &path, row.line, why);
                    if made.pin_place(pin).is_some() {
                        return Err(wrong(format!("pin {pin} has two places")));
                    }
                    if !made.set_pin_place(pin, Some(int3(at, &path)?)) {
                        return Err(wrong(format!("the connector has no pin {pin}")));
                    }
                }
            }
            entry.connectors.push(made);
        }
    }
    if !names.insert(entry.designator.clone()) {
        return Err(f.place(assembly_part::duplicate_designator(&entry.designator)));
    }
    asm.insert_part_unique(entry)
        .map_err(|fault| f.place(fault))
}

/// The two entries of a list that must have two.
fn pair_of<'a>(node: &'a Node, path: &str, wanted: &str) -> Result<[&'a Node; 2], AssemblyError> {
    match list_of(node, path)? {
        [a, b] => Ok([a, b]),
        other => Err(error(
            ErrorKind::Value,
            path,
            node.line,
            format!("must be {wanted}, found {} entries", other.len()),
        )),
    }
}
