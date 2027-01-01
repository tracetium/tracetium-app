//! A NEW symbol for a sheet: Place › Part on a KiCad sheet.
//!
//! A symbol that is new on a sheet – not a copy of one the sheet already holds – is written from the file's own
//! material (R-kicad §6.3): the library symbol the sheet embeds in `lib_symbols`, or one taken from a symbol library
//! file (`.kicad_sym`) and embedded first. [`placed`] gives the sheet file's text with one more symbol on it –
//! unturned, unit 1, lettered `<prefix>?` –, [`template`] that text read by the sheet reader. The window puts
//! the template's objects on the cursor ([`Template::clip`]) and the writer copies the very same list when it
//! saves ([`crate::sch_write::patch_with`]), so what is drawn is what is written.
//!
//! The list is built as the file's own symbols are: which flag lists it carries and in which order is read from
//! the symbols of the sheet (from the format version on a sheet without symbols), the fields are the library
//! symbol's own `(property …)` lists moved onto the sheet, the placement paths are those of a symbol of the same
//! file, or come from the design ([`Placing`]) for the first symbol of a sheet.

use crate::num::{coord_to_mm, mm_to_coord};
use crate::sch_read::{read_sch_bytes, Link, SheetFile};
use crate::sch_write::{
    new_uuid, place_after, set_instance_list, DECIMALS, INSTANCES_IN_SYMBOL, NEW_DIALECT,
};
use crate::sexpr::{quote, Doc, Kind, Node, Text};
use tr_model::sch::{SchId, SchKind, SchObject};

/// Oldest symbol library format a symbol is taken from (6.0). Older files spell symbol names with the library in
/// front; a sheet that embeds such a list is not loaded by the other program (measured with release 7.0.11).
pub const MIN_LIBRARY_VERSION: u32 = 20_211_014;

/// Where a new symbol is put by [`placed`], in file millimetres (on the 1.27 mm grid; the window moves it).
const SPOT: (&str, &str) = ("127", "101.6");

/// A symbol library file.
#[derive(Debug, Clone)]
pub struct Library {
    /// The library's nickname in the library table: the part of a symbol's `lib_id` in front of the colon.
    pub nick: String,
    pub doc: Doc,
    pub version: u32,
}

/// One symbol a part can be placed from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The full `lib_id` (`nick:Name`).
    pub lib_id: String,
    /// The name without the library.
    pub name: String,
    pub description: String,
    pub power: bool,
}

/// What a first symbol of a sheet needs from the design, and the libraries new symbols may come from.
#[derive(Debug, Clone, Copy, Default)]
pub struct Placing<'a> {
    /// The project's name (the project file's stem): `(instances (project "<name>" …))`.
    pub project: &'a str,
    /// One stored sheet path per placement of this sheet file: `/<root sheet uuid><chain of sheet symbol uuids>`.
    pub paths: &'a [String],
    pub libraries: &'a [Library],
}

/// [`placed`] read by the sheet reader.
#[derive(Debug)]
pub struct Template {
    pub lib_id: String,
    /// The sheet with the new symbol on it.
    pub file: SheetFile,
    /// The new symbol's list in `file`.
    pub root: u32,
    /// The new symbol's object in `file.sheet` (a component, or a power port for a power symbol).
    pub object: usize,
    /// The library symbol that was embedded for it (`None`: the sheet held it already).
    pub lib_symbol: Option<Node>,
}

impl Template {
    /// The new symbol as clipboard objects: the symbol first, then its fields, pins and graphics, owners as
    /// positions in the list (the form `SheetEditor::paste` takes).
    pub fn clip(&self) -> Vec<SchObject> {
        let top = self.file.sheet.objects[self.object].id;
        let mut out = Vec::new();
        for (k, o) in self.file.sheet.objects.iter().enumerate() {
            let mine = match self.file.links.get(k) {
                Some(Link::Root(r)) => *r == self.root,
                Some(Link::Inner { root, .. }) | Some(Link::Derived { root }) => *root == self.root,
                _ => false,
            };
            if !mine || o.deleted {
                continue;
            }
            let mut c = o.clone();
            c.owner = match o.owner {
                Some(w) if w == top => Some(SchId(0)),
                _ => None,
            };
            if o.id == top {
                out.insert(0, c);
            } else {
                out.push(c);
            }
        }
        out
    }
}

/// Release band of a symbol library's format version (6 … 10).
fn library_band(version: u32) -> u32 {
    match version {
        v if v < 20_220_914 => 6,
        v if v < 20_231_120 => 7,
        v if v < 20_241_209 => 8,
        v if v < 20_251_024 => 9,
        _ => 10,
    }
}

/// Release band of a sheet's format version.
fn sheet_band(version: u32) -> u32 {
    match version {
        v if v < INSTANCES_IN_SYMBOL => 6,
        v if v < NEW_DIALECT => 7,
        v if v < 20_250_114 => 8,
        v if v < 20_260_101 => 9,
        _ => 10,
    }
}

fn own(n: &Node, src: &str) -> Node {
    let mut c = n.clone();
    c.detach(src);
    c
}

fn text_of(n: &Node) -> String {
    let mut s = String::new();
    n.write_into("", &mut s);
    s
}

/// Every piece of whitespace of a detached node through `f`.
fn each_lead(n: &mut Node, f: &dyn Fn(&str) -> String) {
    n.lead = Text::own(f(n.lead.get("")));
    if let Kind::List { items, close_lead } = &mut n.kind {
        *close_lead = Text::own(f(close_lead.get("")));
        for c in items {
            each_lead(c, f);
        }
    }
}

/// One indent step deeper: `unit` behind every line break.
fn deepen(n: &mut Node, unit: &str) {
    each_lead(n, &|s| s.replace('\n', &format!("\n{unit}")));
}

/// One indent step out: a tab or two spaces less behind every line break.
fn shallower(n: &mut Node) {
    each_lead(n, &|s| {
        let mut out = String::with_capacity(s.len());
        let mut rest = s;
        while let Some(i) = rest.find('\n') {
            out.push_str(&rest[..=i]);
            rest = &rest[i + 1..];
            rest = rest
                .strip_prefix('\t')
                .or_else(|| rest.strip_prefix("  "))
                .unwrap_or(rest);
        }
        out.push_str(rest);
        out
    });
}

fn strip_cr(n: &mut Node) {
    each_lead(n, &|s| s.replace('\r', ""));
}

fn is_power(n: &Node, src: &str) -> bool {
    n.child(src, "power").is_some()
}

fn property<'a>(n: &'a Node, src: &'a str, name: &str) -> Option<std::borrow::Cow<'a, str>> {
    n.children(src, "property")
        .find(|p| p.arg(src, 0).as_deref() == Some(name))
        .and_then(|p| p.arg(src, 1))
}

fn description(n: &Node, src: &str) -> String {
    property(n, src, "Description")
        .filter(|d| !d.is_empty())
        .or_else(|| property(n, src, "ki_description"))
        .map(|d| d.into_owned())
        .unwrap_or_default()
}

impl Library {
    /// Read a `.kicad_sym` file. `nick` = its nickname in the library table.
    pub fn read(nick: &str, bytes: Vec<u8>) -> Result<Library, String> {
        let doc = Doc::parse_bytes(bytes).map_err(|e| e.to_string())?;
        let src = doc.src();
        let Some(root) = doc.root().filter(|r| r.is(src, "kicad_symbol_lib")) else {
            return Err("not a symbol library file (no kicad_symbol_lib list)".into());
        };
        crate::range::check(root, src).map_err(|e| format!("the file is damaged ({e})"))?;
        let version = root
            .prop(src, "version")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        Ok(Library {
            nick: nick.to_string(),
            doc,
            version,
        })
    }

    fn symbols(&self) -> impl Iterator<Item = &Node> {
        let src = self.doc.src();
        self.doc
            .root()
            .into_iter()
            .flat_map(move |r| r.children(src, "symbol"))
    }

    fn find(&self, name: &str) -> Option<&Node> {
        let src = self.doc.src();
        self.symbols()
            .find(|s| s.arg(src, 0).as_deref() == Some(name))
    }

    /// The symbols of the library, in file order.
    pub fn entries(&self) -> Vec<Entry> {
        let src = self.doc.src();
        self.symbols()
            .filter_map(|s| {
                let name = s.arg(src, 0)?.into_owned();
                let parent = s.prop(src, "extends").and_then(|p| self.find(&p));
                let mut d = description(s, src);
                if d.is_empty() {
                    d = parent.map(|p| description(p, src)).unwrap_or_default();
                }
                Some(Entry {
                    lib_id: format!("{}:{name}", self.nick),
                    power: is_power(s, src) || parent.is_some_and(|p| is_power(p, src)),
                    name,
                    description: d,
                })
            })
            .collect()
    }

    /// The symbol `name` as its own list, a derived symbol (`extends`) written out whole: the parent's drawing,
    /// pins and flags under the child's name, the child's fields and every field of the parent the child does
    /// not carry. (Measured with the rule check of release 10.0.6, "symbol doesn't match copy in library": the
    /// parent's fields are needed, also the `ki_…` ones.)
    fn flat(&self, name: &str, depth: usize) -> Result<Node, String> {
        let src = self.doc.src();
        let Some(node) = self.find(name) else {
            return Err(format!("library {} holds no symbol \"{name}\"", self.nick));
        };
        let Some(parent) = node.prop(src, "extends") else {
            return Ok(own(node, src));
        };
        if depth >= 8 {
            return Err(format!(
                "symbol \"{name}\" of library {} is derived more than 8 levels deep",
                self.nick
            ));
        }
        let parent = parent.into_owned();
        let mut out = self.flat(&parent, depth + 1)?;
        out.set_arg(0, name);
        let items = out.items_mut().ok_or("the parent symbol is not a list")?;
        for c in items.iter_mut() {
            if !c.is("", "symbol") {
                continue;
            }
            let unit_name = c.arg("", 0).map(|v| v.into_owned()).unwrap_or_default();
            if let Some(rest) = unit_name.strip_prefix(parent.as_str()) {
                c.set_arg(0, &format!("{name}{rest}"));
            }
        }
        for p in node.children(src, "property") {
            let field = own(p, src);
            let key = p.arg(src, 0).map(|v| v.into_owned());
            let same = items
                .iter()
                .position(|c| c.is("", "property") && c.arg("", 0).map(|v| v.into_owned()) == key);
            match same {
                Some(k) => items[k] = field,
                None => {
                    let at = items
                        .iter()
                        .rposition(|c| c.is("", "property"))
                        .map_or(items.len().min(2), |k| k + 1);
                    items.insert(at, field);
                }
            }
        }
        Ok(out)
    }

    /// The symbol `name` as a list for the `lib_symbols` of `sheet`: named `nick:Name` (the unit lists keep their
    /// names), one indent step deeper, the sheet's line ends. `Err` = the sentence why it cannot be embedded.
    pub fn embedded(&self, name: &str, sheet: &SheetFile) -> Result<Node, String> {
        if self.version < MIN_LIBRARY_VERSION {
            return Err(format!(
                "library {} is in a format older than 6.0 (version {}) – open and save it once in the symbol editor of a newer release",
                self.nick, self.version
            ));
        }
        if library_band(self.version) > sheet_band(sheet.version) {
            return Err(format!(
                "library {} (format {}) is newer than this schematic (format {})",
                self.nick, self.version, sheet.version
            ));
        }
        let mut node = self.flat(name, 0)?;
        node.set_arg(0, &format!("{}:{name}", self.nick));
        let items = node.items_mut().ok_or("the symbol is not a list")?;
        // 6.0 numbers its fields: `(property "Reference" "R" (id 0) …)` – gone since 7.0
        if sheet.version >= INSTANCES_IN_SYMBOL {
            for p in items.iter_mut().filter(|c| c.is("", "property")) {
                if let Some(list) = p.items_mut() {
                    list.retain(|c| !c.is("", "id"));
                }
            }
        }
        // A second body style is announced behind the name in the newest sheet format (seen in sheets of format
        // 20260101 and newer; measured: without it release 10.0.6 reports "symbol doesn't match copy in library").
        let has_second = items.iter().any(|c| {
            c.is("", "symbol")
                && c.arg("", 0).is_some_and(|n| {
                    n.rsplit('_')
                        .next()
                        .and_then(|s| s.parse::<u32>().ok())
                        .is_some_and(|s| s >= 2)
                })
        });
        let names_styles = sheet.version >= 20_260_101 || sheet_uses(sheet, "body_style");
        if has_second && names_styles && !items.iter().any(|c| c.is("", "body_styles")) {
            let d = Doc::parse("(body_styles demorgan)".to_string()).map_err(|e| e.to_string())?;
            let mut n = own(&d.nodes[0], d.src());
            // on a line of its own where the file writes one list per line
            let lead = items
                .iter()
                .skip(2)
                .find(|c| c.is_list())
                .map(|c| c.lead.get("").to_string())
                .filter(|_| sheet.version >= NEW_DIALECT)
                .unwrap_or_else(|| " ".to_string());
            n.lead = Text::own(lead);
            items.insert(2.min(items.len()), n);
        }
        strip_cr(&mut node);
        deepen(
            &mut node,
            if sheet.version >= NEW_DIALECT {
                "\t"
            } else {
                "  "
            },
        );
        let le = sheet.doc.line_end();
        if le != "\n" {
            each_lead(&mut node, &|s| s.replace('\n', le));
        }
        Ok(node)
    }
}

/// The symbols a sheet embeds (`lib_symbols`), in file order.
pub fn sheet_entries(file: &SheetFile) -> Vec<Entry> {
    let src = file.doc.src();
    let Some(lib) = file.doc.root().and_then(|r| r.child(src, "lib_symbols")) else {
        return Vec::new();
    };
    lib.children(src, "symbol")
        .filter_map(|s| {
            let lib_id = s.arg(src, 0)?.into_owned();
            let name = lib_id
                .split_once(':')
                .map_or(lib_id.as_str(), |(_, n)| n)
                .to_string();
            Some(Entry {
                name,
                description: description(s, src),
                power: is_power(s, src),
                lib_id,
            })
        })
        .collect()
}

/// Does a placed symbol of the sheet carry a list named `head`?
fn sheet_uses(file: &SheetFile, head: &str) -> bool {
    let src = file.doc.src();
    file.doc.root().is_some_and(|r| {
        r.children(src, "symbol")
            .any(|s| s.child(src, head).is_some())
    })
}

fn has_symbols(file: &SheetFile) -> bool {
    let src = file.doc.src();
    file.doc
        .root()
        .is_some_and(|r| r.children(src, "symbol").next().is_some())
}

/// The `(instances …)` list of a symbol of the file to copy the placement paths from: a symbol that is no power
/// symbol first.
fn donor_instances(file: &SheetFile) -> Option<Node> {
    let src = file.doc.src();
    let root = file.doc.root()?;
    let mut best: Option<&Node> = None;
    for s in root.children(src, "symbol") {
        let Some(inst) = s.child(src, "instances") else {
            continue;
        };
        if !inst
            .children(src, "project")
            .any(|p| p.children(src, "path").next().is_some())
        {
            continue;
        }
        let power = property(s, src, "Reference").is_some_and(|r| r.starts_with('#'));
        if !power {
            return Some(own(inst, src));
        }
        best.get_or_insert(inst);
    }
    best.map(|n| own(n, src))
}

/// The project name the file stores with one of the sheet paths `paths` (a project file may have been renamed
/// since: the name written with the design's own paths is kept).
fn stored_project(file: &SheetFile, paths: &[String]) -> Option<String> {
    let src = file.doc.src();
    let root = file.doc.root()?;
    for s in root.children(src, "symbol") {
        let Some(inst) = s.child(src, "instances") else {
            continue;
        };
        for project in inst.children(src, "project") {
            if project.children(src, "path").any(|p| {
                p.arg(src, 0)
                    .is_some_and(|v| paths.iter().any(|x| x == v.as_ref()))
            }) {
                return project.arg(src, 0).map(|v| v.into_owned());
            }
        }
    }
    None
}

/// The text of the new `(symbol …)` list, line ends `\n`.
fn instance_text(
    file: &SheetFile,
    lib_id: &str,
    sym: &Node,
    src: &str,
    info: &Placing,
) -> Result<String, String> {
    let new = file.version >= NEW_DIALECT;
    let any = has_symbols(file);
    let band = sheet_band(file.version);
    let uses = |head: &str, from_band: u32| {
        if any {
            sheet_uses(file, head)
        } else {
            band >= from_band
        }
    };
    let word = |head: &str, default: &str| {
        sym.prop(src, head)
            .map(|v| v.into_owned())
            .filter(|v| v == "yes" || v == "no")
            .unwrap_or_else(|| default.to_string())
    };
    let prefix = property(sym, src, "Reference")
        .map(|r| r.into_owned())
        .unwrap_or_default();
    if prefix.is_empty() {
        return Err(format!(
            "library symbol \"{lib_id}\" has no Reference field"
        ));
    }
    let reference = format!("{prefix}?");
    // the flag lists in the order the releases write them
    let mut flags: Vec<String> = vec!["(unit 1)".into()];
    if uses("body_style", 10) {
        flags.push("(body_style 1)".into());
    }
    if uses("exclude_from_sim", 8) {
        flags.push(format!(
            "(exclude_from_sim {})",
            word("exclude_from_sim", "no")
        ));
    }
    flags.push(format!("(in_bom {})", word("in_bom", "yes")));
    flags.push(format!("(on_board {})", word("on_board", "yes")));
    if uses("in_pos_files", 10) {
        flags.push(format!("(in_pos_files {})", word("in_pos_files", "yes")));
    }
    if uses("dnp", 7) {
        flags.push("(dnp no)".into());
    }
    let uuid = |u: String| if new { format!("\"{u}\"") } else { u };
    let (x, y) = SPOT;
    let (sx, sy) = (
        mm_to_coord(x).ok_or("internal: spot")?,
        mm_to_coord(y).ok_or("internal: spot")?,
    );
    let mut t = String::new();
    if new {
        t.push_str(&format!(
            "\n\t(symbol\n\t\t(lib_id {})\n\t\t(at {x} {y} 0)",
            quote(lib_id)
        ));
        for f in &flags {
            t.push_str("\n\t\t");
            t.push_str(f);
        }
        t.push_str(&format!("\n\t\t(uuid {})", uuid(new_uuid())));
    } else {
        t.push_str(&format!(
            "\n  (symbol (lib_id {}) (at {x} {y} 0) {}\n    {}\n    (uuid {})",
            quote(lib_id),
            flags[0],
            flags[1..].join(" "),
            uuid(new_uuid())
        ));
    }
    // fields: the library symbol's own lists, one step out, on the sheet (x + x, y − y)
    for p in sym.children(src, "property") {
        let name = p.arg(src, 0).unwrap_or_default().into_owned();
        if name.starts_with("ki_") {
            continue;
        }
        let mut f = own(p, src);
        strip_cr(&mut f);
        shallower(&mut f);
        if let Some(list) = f.items_mut() {
            list.retain(|c| !c.is("", "id"));
        }
        if name == "Reference" {
            f.set_arg(1, &reference);
        }
        if let Some(at) = f.child_mut("", "at") {
            let px = at.arg("", 0).and_then(|v| mm_to_coord(&v)).unwrap_or(0);
            let py = at.arg("", 1).and_then(|v| mm_to_coord(&v)).unwrap_or(0);
            at.set_arg(0, &coord_to_mm(sx + px, DECIMALS));
            at.set_arg(1, &coord_to_mm(sy - py, DECIMALS));
        }
        t.push_str(&text_of(&f));
    }
    // one pin list per pin number, over all units and body styles
    let mut numbers: Vec<String> = Vec::new();
    for unit in sym.children(src, "symbol") {
        for pin in unit.children(src, "pin") {
            if let Some(n) = pin.prop(src, "number") {
                if !numbers.iter().any(|x| x.as_str() == n.as_ref()) {
                    numbers.push(n.into_owned());
                }
            }
        }
    }
    for n in &numbers {
        if new {
            t.push_str(&format!(
                "\n\t\t(pin {}\n\t\t\t(uuid {})\n\t\t)",
                quote(n),
                uuid(new_uuid())
            ));
        } else {
            t.push_str(&format!(
                "\n    (pin {} (uuid {}))",
                quote(n),
                uuid(new_uuid())
            ));
        }
    }
    // placement paths: the design's own (the sheet may also hold paths of other projects that share the file –
    // a new symbol belongs to this one); for a sheet that opened without its project, those a symbol of the
    // file stores
    if !info.paths.is_empty() {
        let stored = stored_project(file, info.paths);
        let project = stored.as_deref().unwrap_or(info.project);
        if new {
            t.push_str(&format!(
                "\n\t\t(instances\n\t\t\t(project {}",
                quote(project)
            ));
            for p in info.paths {
                t.push_str(&format!(
                    "\n\t\t\t\t(path {}\n\t\t\t\t\t(reference {})\n\t\t\t\t\t(unit 1)\n\t\t\t\t)",
                    quote(p),
                    quote(&reference)
                ));
            }
            t.push_str("\n\t\t\t)\n\t\t)");
        } else {
            t.push_str(&format!(
                "\n    (instances\n      (project {}",
                quote(project)
            ));
            for p in info.paths {
                t.push_str(&format!(
                    "\n        (path {}\n          (reference {}) (unit 1)\n        )",
                    quote(p),
                    quote(&reference)
                ));
            }
            t.push_str("\n      )\n    )");
        }
    } else if let Some(mut inst) = donor_instances(file) {
        strip_cr(&mut inst);
        set_instance_list(&mut inst, "", Some(&reference), Some(1));
        t.push_str(&text_of(&inst));
    } else {
        return Err(
            "this sheet holds no symbol yet and was opened without its project – the first symbol of a sheet needs the project's sheet paths; open the project file"
                .into(),
        );
    }
    t.push_str(if new { "\n\t)" } else { "\n  )" });
    Ok(t)
}

/// The parts of [`placed`]: the document with the new symbol, the new list's root index, the embedded library
/// symbol (when one was added).
fn build(
    file: &SheetFile,
    lib_id: &str,
    info: &Placing,
) -> Result<(Doc, u32, Option<Node>), String> {
    if file.version < INSTANCES_IN_SYMBOL {
        return Err(
            "this file keeps references in a table of the root sheet (6.0 format) – a new symbol is not saved yet"
                .into(),
        );
    }
    let src = file.doc.src();
    let le = file.doc.line_end();
    let Some(root) = file.doc.root() else {
        return Err("the file has no root list".into());
    };
    let Some(lib) = root.child(src, "lib_symbols") else {
        return Err("the sheet file has no lib_symbols list".into());
    };
    let held = lib
        .children(src, "symbol")
        .find(|s| s.arg(src, 0).as_deref() == Some(lib_id));
    let (text, embedded) = match held {
        Some(sym) => (instance_text(file, lib_id, sym, src, info)?, None),
        None => {
            if lib_id.is_empty() {
                return Err("the new symbol names no library symbol".into());
            }
            let Some((nick, name)) = lib_id.split_once(':') else {
                return Err(format!("this sheet holds no symbol \"{lib_id}\""));
            };
            let Some(library) = info.libraries.iter().find(|l| l.nick == nick) else {
                return Err(format!(
                    "symbol library \"{nick}\" is not loaded (symbol \"{lib_id}\")"
                ));
            };
            let node = library.embedded(name, file)?;
            (instance_text(file, lib_id, &node, "", info)?, Some(node))
        }
    };
    let text = text.replace('\r', "").replace('\n', le);
    let parsed = Doc::parse(text).map_err(|e| format!("internal: the new symbol's text – {e}"))?;
    let Some(node) = parsed.nodes.first().map(|n| own(n, parsed.src())) else {
        return Err("internal: the new symbol's text is empty".into());
    };
    let mut doc = file.doc.clone();
    let Some(items) = doc.root_mut().and_then(|r| r.items_mut()) else {
        return Err("the file's root is not a list".into());
    };
    if let Some(e) = &embedded {
        let Some(lib) = items.iter_mut().find(|c| c.is(src, "lib_symbols")) else {
            return Err("the sheet file has no lib_symbols list".into());
        };
        embed(lib, src, e.clone(), le, file.version);
    }
    let Some(after) = place_after(items, src, "symbol") else {
        return Err("the file has no place for a new symbol".into());
    };
    let at = (after as usize + 1).min(items.len());
    items.insert(at, node);
    Ok((doc, at as u32, embedded))
}

/// Put a library symbol's list last into the sheet's `(lib_symbols …)` list.
pub(crate) fn embed(lib: &mut Node, src: &str, symbol: Node, le: &str, version: u32) {
    if let Kind::List { items, close_lead } = &mut lib.kind {
        items.push(symbol);
        // an empty list written on one line: its closing parenthesis gets a line of its own
        if !close_lead.get(src).contains('\n') {
            let unit = if version >= NEW_DIALECT { "\t" } else { "  " };
            *close_lead = Text::own(format!("{le}{unit}"));
        }
    }
}

/// The sheet file's text with one more symbol `lib_id` on it: unturned, unit 1, at a fixed spot, its reference the
/// library prefix + `?`. The library symbol is embedded first when the sheet does not hold it (`nick:Name` from
/// the library `nick` of `info`). `Err` = the sentence why not.
pub fn placed(file: &SheetFile, lib_id: &str, info: &Placing) -> Result<String, String> {
    build(file, lib_id, info).map(|(doc, _, _)| doc.write())
}

/// [`placed`] read again: the objects the window puts on the cursor and the list the writer copies.
pub fn template(file: &SheetFile, lib_id: &str, info: &Placing) -> Result<Template, String> {
    let (doc, root, lib_symbol) = build(file, lib_id, info)?;
    let read = read_sch_bytes("new symbol", doc.write().into_bytes())
        .map_err(|e| format!("the sheet with the new symbol does not read – {e}"))?;
    let object = (0..read.sheet.objects.len())
        .find(|k| {
            read.links.get(*k) == Some(&Link::Root(root))
                && matches!(
                    read.sheet.objects[*k].kind,
                    SchKind::Component | SchKind::PowerPort
                )
        })
        .ok_or_else(|| format!("the new symbol \"{lib_id}\" was not read back"))?;
    Ok(Template {
        lib_id: lib_id.to_string(),
        file: read,
        root,
        object,
        lib_symbol,
    })
}
