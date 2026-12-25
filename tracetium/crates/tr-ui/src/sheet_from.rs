//! Design › Create Sheet Symbol From Sheet and Create Sheet From Sheet Symbol (QUEUE Q-382).
//!
//! The two commands share one rule: a port and a sheet entry belong together by name and I/O type ([`Key`], as in
//! Synchronize Sheet Entries and Ports). Ports and entries of signal harnesses are left out and counted.
//!
//! Our own choices, UNVERIFIED against the reference tool: outputs go to the right edge of the symbol and everything
//! else to the left one, in the order of the ports on the sheet from top to bottom; the first port of a name decides
//! the I/O type; the designator is `U_<sheet>` with a number when the sheet has it already; the symbol hangs by its
//! upper left corner on the pointer and is placed once; the ports of a new sheet stand 200 mil apart at its lower
//! left, entries of the left edge first, then those of the right one.
//!
//! A sheet entry has no position of its own, only an edge and a distance from the top. So the objects of a symbol
//! are made at the place where it lands and are never moved there.

#[cfg(test)]
mod tests;
mod window;
pub use window::SheetChoice;
pub(crate) use window::{symbol_menu_item, symbol_of};

use crate::adddoc::NewDocKind;
use crate::entrysync::Key;
use tr_io_refeda::schdoc::new;
use tr_model::sch::{SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Coord, Point, UNITS_PER_MIL};

/// Title and undo label of the first command.
pub const SYMBOL_FROM_SHEET: &str = "Create Sheet Symbol From Sheet";
/// Title and undo label of the second command.
pub const SHEET_FROM_SYMBOL: &str = "Create Sheet From Sheet Symbol";
/// Why neither command is offered on a KiCad sheet.
pub const NOT_IN_KICAD: &str =
    "Not for a KiCad sheet yet: draw the sheet symbol, or add its child sheet, in KiCad";

/// Grid of the entries on an edge.
const STEP: Coord = 100 * UNITS_PER_MIL;
/// Distance of the ports of a new sheet from each other and from the sheet edge.
const PORT_STEP: Coord = 200 * UNITS_PER_MIL;
const MARGIN: Coord = 500 * UNITS_PER_MIL;

/// The connections of a sheet or of a sheet symbol, each name once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Connections {
    pub keys: Vec<Key>,
    /// Ports or entries of signal harnesses that were left out.
    pub harness: usize,
    /// Names that occur with different I/O types; the first one counts.
    pub mixed: Vec<String>,
}

impl Connections {
    fn of<'a>(objects: impl Iterator<Item = &'a SchObject>) -> Connections {
        let mut out = Connections::default();
        for o in objects {
            let key = Key::of(o);
            if !key.harness.is_empty() {
                out.harness += 1;
                continue;
            }
            match out.keys.iter().find(|k| k.name == key.name) {
                None => out.keys.push(key),
                Some(k) if k.io_type != key.io_type && !out.mixed.contains(&key.name) => {
                    out.mixed.push(key.name);
                }
                Some(_) => {}
            }
        }
        out
    }

    /// The ports of `sheet` from top to bottom, those of one height from left to right.
    pub fn of_sheet(sheet: &Sheet) -> Connections {
        let mut ports: Vec<&SchObject> = sheet.of_kind(SchKind::Port).collect();
        ports.sort_by_key(|o| (std::cmp::Reverse(o.location.y), o.location.x));
        Connections::of(ports.into_iter())
    }

    /// The entries of `symbol`: its left edge from top to bottom, then the right, the upper and the lower one.
    pub fn of_symbol(sheet: &Sheet, symbol: SchId) -> Connections {
        let mut entries: Vec<&SchObject> = sheet
            .children(symbol)
            .filter(|o| o.kind == SchKind::SheetEntry && !o.deleted)
            .collect();
        entries.sort_by_key(|o| (o.style, o.radius));
        Connections::of(entries.into_iter())
    }

    /// What was left out or chosen, as the end of a sentence in Messages.
    fn note(&self, what: &str) -> String {
        let mut t = String::new();
        if self.harness > 0 {
            t.push_str(&format!("; left out {}: {}", what, self.harness));
        }
        if !self.mixed.is_empty() {
            t.push_str(&format!(
                "; I/O type of the first one taken for {}",
                self.mixed.join(", ")
            ));
        }
        t
    }
}

/// `1 port`, `2 ports`.
fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The sheet symbol on the pointer, ready to be placed on `parent`.
#[derive(Debug, Clone, PartialEq)]
pub struct SymbolTemplate {
    /// Document the symbol is for.
    pub parent: String,
    designator: String,
    file: String,
    found: Connections,
    size: Point,
}

impl SymbolTemplate {
    /// The symbol for the sheet `child` (`file` = its file name) on the sheet `on` of the document `parent`.
    pub fn new(parent: &str, on: &Sheet, file: &str, child: &Sheet) -> SymbolTemplate {
        let found = Connections::of_sheet(child);
        let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
        let first = format!("U_{stem}");
        let used = |name: &str| {
            on.of_kind(SchKind::SheetName)
                .any(|o| o.text.eq_ignore_ascii_case(name))
        };
        let mut designator = first.clone();
        let mut n = 2;
        while used(&designator) {
            designator = format!("{first}_{n}");
            n += 1;
        }
        let side = |right: bool| found.keys.iter().filter(move |k| (k.io_type == 1) == right);
        let longest = |right: bool| {
            let letters = side(right).map(|k| k.name.chars().count().min(256));
            letters.max().unwrap_or(0) as Coord
        };
        let rows = side(false).count().max(side(true).count()) as Coord;
        let width = (longest(false) + longest(true)) * mil(70.0) + mil(400.0);
        let width = (width + STEP - 1).div_euclid(STEP) * STEP;
        SymbolTemplate {
            parent: parent.to_string(),
            designator,
            file: file.to_string(),
            size: Point::new(width.max(10 * STEP), ((rows + 1) * STEP).max(4 * STEP)),
            found,
        }
    }

    /// The symbol with its texts and entries, upper left corner at `at`; owners are indices into the list.
    pub fn objects(&self, at: Point) -> Vec<SchObject> {
        let mut out = new::sheet_symbol(at, self.size.x, self.size.y, &self.designator, &self.file);
        let mut rows = [0, 0];
        for k in &self.found.keys {
            let side = usize::from(k.io_type == 1);
            rows[side] += 1;
            let distance = rows[side] * STEP;
            out.push(new::sheet_entry(
                SchId(0),
                side as i32,
                distance,
                &k.name,
                k.io_type,
            ));
        }
        out
    }

    /// The click: ONE undo step on the sheet of `doc`. Returns the line for Messages.
    pub fn place(
        &self,
        doc: &str,
        ed: &mut tr_edit::SheetEditor,
        at: Point,
    ) -> Result<String, String> {
        if doc != self.parent {
            return Err(format!(
                "{SYMBOL_FROM_SHEET}: the sheet symbol was made for {} – nothing was placed",
                crate::tab_name(&self.parent)
            ));
        }
        ed.paste(&self.objects(at), Point::ORIGIN, SYMBOL_FROM_SHEET);
        Ok(format!(
            "{SYMBOL_FROM_SHEET}: {} for {} placed with {}{}",
            self.designator,
            self.file,
            count(self.found.keys.len(), "sheet entry", "sheet entries"),
            self.found.note("harness ports")
        ))
    }
}

/// Ports for `keys` at the lower left of an empty sheet, first one on top; a full column goes on to the right.
fn ports_at_lower_left(sheet: &Sheet, keys: &[Key]) -> Result<Vec<SchObject>, String> {
    let rows = ((sheet.height - 2 * MARGIN) / PORT_STEP + 1).max(1) as usize;
    let mut x = MARGIN;
    let mut out = Vec::new();
    for column in keys.chunks(rows) {
        let letters = column.iter().map(|k| k.name.chars().count().min(256)).max();
        let width = letters.unwrap_or(0) as Coord * mil(70.0) + mil(400.0);
        if x + width > sheet.width - MARGIN {
            return Err(format!("a new sheet has no room for {} ports", keys.len()));
        }
        let top = MARGIN + (column.len() as Coord - 1) * PORT_STEP;
        for (n, k) in column.iter().enumerate() {
            let at = Point::new(x, top - n as Coord * PORT_STEP);
            out.push(new::port_typed(at, &k.name, k.io_type, None));
        }
        x += (width + STEP - 1).div_euclid(STEP) * STEP;
    }
    Ok(out)
}

/// The file name a sheet symbol gives for its new child sheet, or why no file can have it.
fn new_file_name(text: &str) -> Result<String, String> {
    let name = crate::tab_name(text.trim()).trim();
    if name.is_empty() {
        return Err("the sheet symbol names no file: type its File Name first".into());
    }
    let Some((stem, _)) = name
        .rsplit_once('.')
        .filter(|(_, e)| e.eq_ignore_ascii_case("SchDoc"))
    else {
        return Err(format!(
            "{name} is not the name of one schematic sheet (….SchDoc): correct the File Name first"
        ));
    };
    let bad = name
        .chars()
        .find(|c| c.is_control() || "/?%*:|\"<>;".contains(*c));
    if let Some(c) = bad {
        return Err(format!("the file name {name} cannot contain {c}"));
    }
    if stem.trim().is_empty() || stem.starts_with('.') || stem.ends_with([' ', '.']) {
        return Err(format!("{name} is not a usable file name"));
    }
    Ok(name.to_string())
}

impl crate::TracetiumApp {
    /// Why the two commands are not offered now (`None` = they are).
    pub fn sheet_from_refusal(&self) -> Option<String> {
        let doc = self
            .active_doc
            .as_ref()
            .filter(|d| self.schematic_docs().contains(d));
        match doc {
            None => Some("Open a schematic sheet of the project first".into()),
            Some(d) if crate::kicad::kicad_ext(d).is_some() => Some(NOT_IN_KICAD.into()),
            Some(_) => None,
        }
    }

    /// Put the symbol for the sheet `child` on the pointer; the next click on the sheet `parent` places it.
    pub fn start_symbol_from_sheet(&mut self, parent: &str, child: &str) -> Result<(), String> {
        if let Some(why) = self.symbol_from_sheet_refusal(parent, child) {
            return Err(why);
        }
        let p = self.project.as_mut().ok_or("No project is open")?;
        p.load(parent)?;
        p.load(child)?;
        let (Some(Ok(on)), Some(Ok(from))) = (p.sheets.get(parent), p.sheets.get(child)) else {
            return Err(format!("{child} cannot be read"));
        };
        let t = SymbolTemplate::new(parent, &on.sheet, crate::tab_name(child), &from.sheet);
        if self.active_doc.as_deref() != Some(parent) {
            self.open_document(parent);
        }
        self.tool = Some(crate::Tool::SymbolFromSheet(Box::new(t)));
        Ok(())
    }

    /// Why no symbol for the sheet `child` can stand on the sheet `parent` (`None` = it can).
    pub fn symbol_from_sheet_refusal(&mut self, parent: &str, child: &str) -> Option<String> {
        let p = self.project.as_mut()?;
        if crate::kicad::kicad_ext(parent).is_some() {
            return Some(NOT_IN_KICAD.into());
        }
        if parent == child {
            return Some("The sheet the symbol goes to".into());
        }
        if let Err(e) = p.load(child) {
            return Some(e);
        }
        let name = crate::tab_name(child);
        if p.find_by_file_name(name).as_deref() != Some(child) {
            return Some(format!(
                "Another document of the project is called {name} too"
            ));
        }
        let (_, children) = p.hierarchy();
        let mut open = vec![child.to_string()];
        let mut seen = std::collections::BTreeSet::new();
        while let Some(d) = open.pop() {
            if d == parent {
                return Some(format!(
                    "{} is inside this sheet: the sheets would contain each other",
                    crate::tab_name(parent)
                ));
            }
            if seen.insert(d.clone()) {
                open.extend(children.get(&d).into_iter().flatten().cloned());
            }
        }
        None
    }

    /// Create Sheet From Sheet Symbol: a new sheet that is not saved yet, with a port for every entry of the symbol
    /// `symbol` of `doc`. An existing file or document is never replaced. Returns the project path of the new sheet.
    pub fn create_sheet_from_symbol(&mut self, doc: &str, symbol: SchId) -> Result<String, String> {
        if crate::kicad::kicad_ext(doc).is_some() {
            return Err(NOT_IN_KICAD.into());
        }
        let p = self.project.as_mut().ok_or("no project is open")?;
        let parent = p.load(doc)?;
        parent
            .get(symbol)
            .filter(|o| o.kind == SchKind::SheetSymbol && !o.deleted)
            .ok_or("the object is not a sheet symbol")?;
        let text = parent
            .children(symbol)
            .find(|o| o.kind == SchKind::SheetFileName)
            .map(|o| o.text.clone())
            .unwrap_or_default();
        let found = Connections::of_symbol(parent, symbol);
        let name = new_file_name(&text)?;
        if let Some(d) = p.find_by_file_name(&name) {
            return Err(format!(
                "{d} is in the project already: Design › Synchronize Sheet Entries and Ports adds the missing ports"
            ));
        }
        for path in [p.resolve(text.trim()), p.resolve(&name)] {
            if path.symlink_metadata().is_ok() {
                return Err(format!(
                    "the file {} exists already and is not replaced: Project › Add Existing to Project takes it in",
                    path.display()
                ));
            }
        }
        p.add_new_named(NewDocKind::Schematic, name.clone())?;
        let ports = p
            .load(&name)
            .and_then(|s| ports_at_lower_left(s, &found.keys));
        let ports = match ports {
            Ok(ports) => ports,
            Err(e) => {
                p.discard_new(&name);
                return Err(e);
            }
        };
        if let Some(ed) = p.editor(&name) {
            ed.change_and_add(Vec::new(), ports, SHEET_FROM_SYMBOL);
        }
        self.open_document(&name);
        self.messages.push(format!(
            "{SHEET_FROM_SYMBOL}: {name} created with {}{} – not saved yet (File › Save writes it)",
            count(found.keys.len(), "port", "ports"),
            found.note("harness entries")
        ));
        Ok(name)
    }

    /// [`Self::create_sheet_from_symbol`] of a menu item or a click: a refusal goes to Messages.
    pub(crate) fn sheet_from_symbol_command(&mut self, doc: &str, symbol: SchId) {
        if let Err(why) = self.create_sheet_from_symbol(doc, symbol) {
            self.messages
                .push(format!("{SHEET_FROM_SYMBOL}: nothing created – {why}"));
        }
    }
}
