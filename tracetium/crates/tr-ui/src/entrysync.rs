//! Design › Synchronize Sheet Entries and Ports (QUEUE Q-399): the sheet entries of a sheet symbol against the ports
//! of the child sheet it names. A pair is matched when name, I/O type and harness type are the same (the documented
//! rule of the reference tool; it is also how the nets of the two sheets are joined, by name). What has no partner
//! can be added on the other side, deleted, or take over the values of an object of the other side.
//!
//! Our own choices: new entries and ports are put on free places at once instead of floating on the pointer; an
//! output goes to the right edge of the symbol, everything else to the left one; a symbol without a free place
//! grows downwards. `Repeat(NAME)` entries count as `NAME`. A KiCad sheet matches by name alone, because the shape
//! of an existing label or pin is not saved there yet.
//!
//! Every action is ONE undo step in the one sheet it changes; nothing is saved by itself.

mod place;
#[cfg(test)]
mod tests;
mod window;
pub(crate) use window::symbol_menu_item;

use std::collections::BTreeSet;
use tr_model::sch::{SchId, SchKind, SchObject, Sheet};

/// What a sheet entry and a port must share to belong together.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Key {
    /// The net name; the inner name of a `Repeat(NAME)` entry.
    pub name: String,
    /// 0 unspecified, 1 output, 2 input, 3 bidirectional, 4 tri-state (KiCad only).
    pub io_type: u8,
    /// Empty for an ordinary port.
    pub harness: String,
}

/// Names of [`Key::io_type`].
pub const IO_TYPES: [&str; 5] = [
    "Unspecified",
    "Output",
    "Input",
    "Bidirectional",
    "Tri-state",
];

impl Key {
    fn of(o: &SchObject) -> Key {
        let io_type = match o.props.get("KiCadShape") {
            Some("output") => 1,
            Some("input") => 2,
            Some("bidirectional") => 3,
            Some("tri_state") => 4,
            Some(_) => 0,
            None => o.props.get_i64("IOType").unwrap_or(0).clamp(0, 3) as u8,
        };
        Key {
            name: repeated_name(&o.name).unwrap_or(&o.name).to_string(),
            io_type,
            harness: o.props.get("HarnessType").unwrap_or_default().to_string(),
        }
    }

    /// The I/O type in words.
    pub fn io_name(&self) -> &'static str {
        IO_TYPES[(self.io_type as usize).min(IO_TYPES.len() - 1)]
    }

    fn matches(&self, other: &Key, kicad: bool) -> bool {
        self.name == other.name && (kicad || self == other)
    }
}

/// `NAME` of a sheet entry `Repeat(NAME)` (one net per channel of a repeated sheet symbol).
fn repeated_name(name: &str) -> Option<&str> {
    let head = name.get(..7)?;
    let inner = name[7..].strip_suffix(')')?.trim();
    (head.eq_ignore_ascii_case("repeat(") && !inner.is_empty()).then_some(inner)
}

/// One line of a list: the objects with the same key (a sheet may hold the same port twice).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub key: Key,
    pub ids: Vec<SchId>,
    /// What an object of the same name on the other side has differently.
    pub note: Option<String>,
}

/// The two sides of one sheet symbol.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Comparison {
    pub entries: Vec<Row>,
    pub ports: Vec<Row>,
    /// (sheet entry, port).
    pub links: Vec<(Row, Row)>,
}

fn rows<'a>(objects: impl Iterator<Item = &'a SchObject>, kicad: bool) -> Vec<Row> {
    let mut out: Vec<Row> = Vec::new();
    for o in objects {
        let key = Key::of(o);
        match out.iter_mut().find(|r| r.key.matches(&key, kicad)) {
            Some(r) => r.ids.push(o.id),
            None => out.push(Row {
                key,
                ids: vec![o.id],
                note: None,
            }),
        }
    }
    out.sort_by(|a, b| a.key.cmp(&b.key));
    out
}

fn difference(own: &Key, other: &[Row], side: &str) -> Option<String> {
    let o = &other.iter().find(|r| r.key.name == own.name)?.key;
    Some(if o.harness != own.harness {
        let harness = if o.harness.is_empty() {
            "no harness type".to_string()
        } else {
            format!("harness type {}", o.harness)
        };
        format!("the {side} of this name has {harness}")
    } else {
        format!("the {side} of this name is {}", o.io_name())
    })
}

/// Compare the entries of `symbol` on `parent` with the ports of `child`. Pairs whose name is in `broken` are kept
/// apart (Break Link); `kicad` = names alone decide.
pub fn compare(
    parent: &Sheet,
    symbol: SchId,
    child: &Sheet,
    broken: &BTreeSet<String>,
    kicad: bool,
) -> Comparison {
    let mut entries = rows(
        parent
            .children(symbol)
            .filter(|o| o.kind == SchKind::SheetEntry),
        kicad,
    );
    let mut ports = rows(child.of_kind(SchKind::Port), kicad);
    let mut links = Vec::new();
    entries.retain(|e| {
        let partner = ports
            .iter()
            .position(|p| e.key.matches(&p.key, kicad) && !broken.contains(&e.key.name));
        if let Some(k) = partner {
            links.push((e.clone(), ports.remove(k)));
        }
        partner.is_none()
    });
    // a second type of a linked name has its partner's difference named too
    let linked =
        |side: fn(&(Row, Row)) -> &Row| links.iter().map(side).cloned().collect::<Vec<_>>();
    let all_ports = [ports.clone(), linked(|l| &l.1)].concat();
    let all_entries = [entries.clone(), linked(|l| &l.0)].concat();
    for r in entries.iter_mut() {
        r.note = difference(&r.key, &all_ports, "port").filter(|_| !broken.contains(&r.key.name));
    }
    for r in ports.iter_mut() {
        r.note = difference(&r.key, &all_entries, "sheet entry")
            .filter(|_| !broken.contains(&r.key.name));
    }
    Comparison {
        entries,
        ports,
        links,
    }
}

/// One sheet symbol of the project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolSync {
    /// The sheet the symbol is on.
    pub doc: String,
    pub symbol: SchId,
    /// The symbol's designator.
    pub name: String,
    /// The child document, or why there is nothing to compare with.
    pub child: Result<String, String>,
    pub found: Comparison,
}

impl SymbolSync {
    /// Every sheet entry has its port and the other way round.
    pub fn synchronized(&self) -> bool {
        self.child.is_ok() && self.found.entries.is_empty() && self.found.ports.is_empty()
    }
}

/// A child sheet can have several sheet symbols: an unmatched port that has its entry on another one says so, because
/// deleting the port takes the partner of that entry away.
fn name_other_users(symbols: &mut [SymbolSync], kicad: bool) {
    let linked: Vec<(String, String, Key)> = symbols
        .iter()
        .filter_map(|s| Some((s, s.child.as_ref().ok()?)))
        .flat_map(|(s, child)| {
            let port = |l: &(Row, Row)| (child.clone(), s.name.clone(), l.1.key.clone());
            s.found.links.iter().map(port)
        })
        .collect();
    for s in symbols {
        let Ok(child) = &s.child else { continue };
        for r in &mut s.found.ports {
            let user = linked
                .iter()
                .find(|(c, _, k)| c == child && k.matches(&r.key, kicad));
            if let Some((_, name, _)) = user {
                let more = format!("sheet symbol {name} has a sheet entry for this port");
                r.note = Some(match r.note.take() {
                    Some(n) => format!("{n}; {more}"),
                    None => more,
                });
            }
        }
    }
}

/// A button of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    AddPorts,
    DeleteEntries,
    AddEntries,
    DeletePorts,
    /// The port takes name and types of the sheet entry.
    NameUsingEntry,
    /// The sheet entry takes name and types of the port.
    NameUsingPort,
}

impl Command {
    /// The undo label.
    pub fn label(self) -> &'static str {
        match self {
            Command::AddPorts => "Add Ports",
            Command::DeleteEntries => "Delete Sheet Entries",
            Command::AddEntries => "Add Sheet Entries",
            Command::DeletePorts => "Delete Ports",
            Command::NameUsingEntry => "Name Using Sheet Entry",
            Command::NameUsingPort => "Name Using Port",
        }
    }
}

/// `o` with the name and types of `key`.
fn renamed(o: &SchObject, key: &Key, kicad: bool) -> SchObject {
    let mut n = o.clone();
    let name = match repeated_name(&o.name) {
        Some(_) if o.kind == SchKind::SheetEntry => format!("Repeat({})", key.name),
        _ => key.name.clone(),
    };
    if n.text == n.name {
        n.text = name.clone();
    }
    n.name = name.clone();
    if kicad {
        return n;
    }
    n.props.set("Name", name);
    match key.io_type {
        0 => n.props.remove("IOType"),
        t => n.props.set("IOType", t.min(3).to_string()),
    }
    if key.harness.is_empty() {
        n.props.remove("HarnessType");
    } else {
        n.props.set("HarnessType", key.harness.clone());
    }
    n
}

/// State of the open window.
#[derive(Debug, Clone, Default)]
pub struct EntrySync {
    /// The chosen sheet symbol.
    pub current: Option<(String, SchId)>,
    /// List only the sheet symbols with something unmatched.
    pub only_unmatched: bool,
    pub entries: BTreeSet<Key>,
    pub ports: BTreeSet<Key>,
    /// Links chosen for Break Link, by the entry's name.
    pub links: BTreeSet<String>,
    /// Names whose pair was taken apart in this window.
    pub broken: BTreeSet<String>,
    /// What the last button did.
    pub done: Option<Result<String, String>>,
    symbols: Vec<SymbolSync>,
    /// What `symbols` was made from.
    stamp: Vec<(String, u64)>,
}

impl EntrySync {
    fn choose(&mut self, at: (String, SchId)) {
        if self.current.as_ref() != Some(&at) {
            self.current = Some(at);
            self.entries.clear();
            self.ports.clear();
            self.links.clear();
            self.broken.clear();
            self.done = None;
            self.stamp.clear();
        }
    }
}

impl crate::TracetiumApp {
    /// Design › Synchronize Sheet Entries and Ports…; `at` = the sheet symbol the user pointed at (None: the first
    /// one that is not synchronized).
    pub fn open_entry_sync(&mut self, at: Option<(String, SchId)>) {
        let mut w = EntrySync::default();
        if let Some(at) = at {
            w.choose(at);
        }
        self.entry_sync_refresh(&mut w);
        if w.current.is_none() {
            let first = w.symbols.iter().find(|s| !s.synchronized());
            if let Some(s) = first.or(w.symbols.first()) {
                w.current = Some((s.doc.clone(), s.symbol));
            }
        }
        self.entry_sync = Some(w);
    }

    /// The sheet symbols of the project with their comparison, in project order. Names in `broken` are kept apart
    /// for the symbol `current`.
    pub fn entry_sync_symbols(
        &mut self,
        current: Option<&(String, SchId)>,
        broken: &BTreeSet<String>,
    ) -> Vec<SymbolSync> {
        let docs = self.schematic_docs();
        let Some(p) = self.project.as_mut() else {
            return Vec::new();
        };
        let kicad = p.is_kicad();
        for d in &docs {
            let _ = p.load(d); // a sheet that cannot be read is named where a symbol points at it
        }
        let none = BTreeSet::new();
        let mut out = Vec::new();
        for d in &docs {
            let Some(Ok(parent)) = p.sheets.get(d).map(|r| r.as_ref()) else {
                continue;
            };
            let parent = &parent.sheet;
            for sym in parent.of_kind(SchKind::SheetSymbol) {
                let text = |k: SchKind| {
                    let mut kids = parent.children(sym.id);
                    kids.find(|o| o.kind == k)
                        .map(|o| o.text.clone())
                        .unwrap_or_default()
                };
                let file = text(SchKind::SheetFileName);
                let child = match p.find_by_file_name(&file) {
                    _ if file.trim().is_empty() => Err("The sheet symbol names no file".into()),
                    None => Err(format!("{file} is not part of the project")),
                    Some(c) if c == *d => Err("The sheet symbol names its own sheet".into()),
                    Some(c) => Ok(c),
                };
                let broken = match current {
                    Some((doc, id)) if doc == d && *id == sym.id => broken,
                    _ => &none,
                };
                let sheet = child.and_then(|c| match p.sheets.get(&c).map(|r| r.as_ref()) {
                    Some(Ok(ed)) => Ok((c, &ed.sheet)),
                    _ => Err(format!("{c} cannot be read")),
                });
                let (child, found) = match sheet {
                    Ok((c, sheet)) => (Ok(c), compare(parent, sym.id, sheet, broken, kicad)),
                    Err(why) => (Err(why), Comparison::default()),
                };
                out.push(SymbolSync {
                    doc: d.clone(),
                    symbol: sym.id,
                    name: text(SchKind::SheetName),
                    child,
                    found,
                });
            }
        }
        name_other_users(&mut out, kicad);
        out
    }

    /// Compare again when a sheet changed since the last time (an edit, an undo, another project).
    fn entry_sync_refresh(&mut self, w: &mut EntrySync) {
        let docs = self.schematic_docs();
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let mut stamp = vec![(p.file.display().to_string(), 0)];
        for d in docs {
            let _ = p.load(&d);
            let revision = p.editor(&d).map_or(u64::MAX, |e| e.revision);
            stamp.push((d, revision));
        }
        if stamp == w.stamp {
            return;
        }
        w.symbols = self.entry_sync_symbols(w.current.as_ref(), &w.broken);
        w.stamp = stamp;
        // what is gone from the lists is not selected any more
        let now = w.current.as_ref().and_then(|(d, id)| {
            let mut all = w.symbols.iter();
            all.find(|s| s.doc == *d && s.symbol == *id)
        });
        let found = now.map(|s| s.found.clone()).unwrap_or_default();
        w.entries
            .retain(|k| found.entries.iter().any(|r| r.key == *k));
        w.ports.retain(|k| found.ports.iter().any(|r| r.key == *k));
        w.links
            .retain(|k| found.links.iter().any(|l| l.0.key.name == *k));
        if now.is_none() {
            w.current = None;
        }
    }

    /// Run `command` for the sheet symbol `s` on the rows `entries` / `ports` (the keys of its unmatched lists).
    /// `Ok` = what was done; the sentence of an `Err` says why nothing was changed.
    pub fn entry_sync_run(
        &mut self,
        s: &SymbolSync,
        command: Command,
        entries: &BTreeSet<Key>,
        ports: &BTreeSet<Key>,
    ) -> Result<String, String> {
        let child = s.child.clone()?;
        let p = self.project.as_mut().ok_or("No project is open")?;
        let kicad = p.is_kicad();
        let pick = |rows: &[Row], keys: &BTreeSet<Key>| -> (Vec<Key>, Vec<SchId>) {
            let on = rows.iter().filter(|r| keys.contains(&r.key));
            let (k, i): (Vec<_>, Vec<_>) = on.map(|r| (r.key.clone(), r.ids.clone())).unzip();
            (k, i.concat())
        };
        let (entry_keys, entry_ids) = pick(&s.found.entries, entries);
        let (port_keys, port_ids) = pick(&s.found.ports, ports);
        let on_parent = matches!(
            command,
            Command::DeleteEntries | Command::AddEntries | Command::NameUsingPort
        );
        let doc = if on_parent { &s.doc } else { &child };
        let ed = p.editor(doc).ok_or(format!("{doc} cannot be read"))?;
        let label = command.label();
        let tab = crate::tab_name(doc).to_string();
        let count = |n: usize, what: &str| {
            let (one, many) = match what {
                "port" => ("port", "ports"),
                _ => ("sheet entry", "sheet entries"),
            };
            format!("{n} {}", if n == 1 { one } else { many })
        };
        // only a pair taken apart by Break Link gets here: a second object of that name helps nobody
        let twice = |new: &[Key], rows: &[Row]| match new
            .iter()
            .find(|k| rows.iter().any(|r| r.key.matches(k, kicad)))
        {
            Some(k) => Err(format!(
                "{} exists on both sheets already: tick both and link them",
                k.name
            )),
            None => Ok(()),
        };
        let rename = |ed: &mut tr_edit::SheetEditor, ids: &[SchId], key: &Key| {
            let old = ids.iter().filter_map(|id| ed.sheet.get(*id));
            let new: Vec<_> = old.map(|o| renamed(o, key, kicad)).collect();
            ed.change_and_add(new, Vec::new(), label);
        };
        match command {
            Command::DeleteEntries | Command::DeletePorts => {
                let (ids, what) = if on_parent {
                    (entry_ids, "sheet entry")
                } else {
                    (port_ids, "port")
                };
                if ids.is_empty() {
                    return Err(format!("Select a {what} first"));
                }
                ed.delete(&ids, label);
                Ok(format!("{} deleted from {tab}", count(ids.len(), what)))
            }
            Command::NameUsingEntry | Command::NameUsingPort => {
                let ([entry], [port]) = (entry_keys.as_slice(), port_keys.as_slice()) else {
                    return Err("Select one sheet entry and one port".into());
                };
                if on_parent {
                    rename(ed, &entry_ids, port);
                    Ok(format!("The sheet entry in {tab} is now {}", port.name))
                } else {
                    rename(ed, &port_ids, entry);
                    Ok(format!("The port in {tab} is now {}", entry.name))
                }
            }
            Command::AddEntries => {
                if port_keys.is_empty() {
                    return Err("Select a port first".into());
                }
                twice(&port_keys, &s.found.entries)?;
                let made = place::entries(&ed.sheet, s.symbol, &port_keys, kicad)?;
                let (grown, covers) = (!made.changed.is_empty(), made.covers);
                ed.change_and_add(made.changed, made.added, label);
                let n = count(port_keys.len(), "sheet entry");
                let more = match (grown, covers) {
                    (true, true) => {
                        ", the sheet symbol was made taller for them and lies over objects below it now"
                    }
                    (true, false) => ", the sheet symbol was made taller for them",
                    _ => "",
                };
                Ok(format!("{n} added to {tab}{more}"))
            }
            Command::AddPorts => {
                if entry_keys.is_empty() {
                    return Err("Select a sheet entry first".into());
                }
                twice(&entry_keys, &s.found.ports)?;
                let added = place::ports(&ed.sheet, &entry_keys, kicad)?;
                ed.change_and_add(Vec::new(), added, label);
                Ok(format!(
                    "{} added to {tab}",
                    count(entry_keys.len(), "port")
                ))
            }
        }
    }
}
