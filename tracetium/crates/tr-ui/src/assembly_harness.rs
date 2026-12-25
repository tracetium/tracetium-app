//! The harnesses of a multi-board assembly in its tab: the harness files (`.TrHar`) the entries refer to, as read
//! last, the commands that add, plug and remove them, and their tables.
//!
//! * The files are read with the boards – when the tab opens and by Reload Boards. An existing file is never written
//!   from here.
//! * Assembly › Connect with Harness makes a new file `Harnesses/W1.TrHar` beside the assembly for two connectors –
//!   the two selected ones, or those of the selected direct connection, which the harness then takes the place of
//!   (its pin map becomes the wires). One undo step; undo leaves the file on the disk.
//! * Assembly › Add Harness File… takes a file that exists; its connectors are plugged in one by one in the table.

use crate::assembly_doc::{clean_path, relative_path, AssemblyDoc, DocReply};
use egui::{Align, Button, TextEdit, Ui, WidgetInfo, WidgetType};
use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use tr_model::assembly::{pin_order, ConnectionKind};
use tr_model::assembly_check::Harnesses;
use tr_model::assembly_view::harness_in;
use tr_model::harness::{End, Harness, Wire};
use tr_model::harness_file::EXTENSION;
use tr_model::our_id::{OsIds, OurId};
use tr_model::units::to_mm;

/// The folder beside the assembly file that new harness files go to.
pub const FOLDER: &str = "Harnesses";
/// How deep and how many files Add Harness File looks at below the folder of the assembly.
const SEARCH_DEPTH: usize = 4;
const SEARCH_FILES: usize = 20_000;

/// The selected harness entry of a tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selected {
    pub harness: OurId,
    /// The wire a check finding points at.
    pub wire: Option<OurId>,
    /// The designator as typed, and why it was refused.
    name: String,
    refused: Option<String>,
}

/// Assembly › Add Harness File…: a path field and the harness files below the folder of the assembly.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AddDialog {
    /// The path as typed or picked.
    pub path: String,
    /// The files found, relative to the assembly.
    pub found: Vec<String>,
    /// Why the file was refused.
    pub error: Option<String>,
}

/// The harness document `file`, or the reason it cannot be read in a sentence (without the path of the folder).
pub fn read_harness(file: &Path) -> Result<Harness, String> {
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if !file.is_file() {
        return Err(format!("the harness file {name} is not there"));
    }
    let bytes = std::fs::read(file).map_err(|e| crate::open_input::readable_io_error(&e, file))?;
    Harness::from_bytes(&bytes).map_err(|e| format!("{name}: {e}"))
}

impl AssemblyDoc {
    /// The harness files as read last, by entry.
    pub fn harnesses_read(&self) -> &Harnesses {
        &self.harness_read
    }

    /// The cables between the boards that are read.
    pub fn cable_runs(&self) -> Vec<tr_model::assembly_tubes::Run> {
        tr_model::assembly_tubes::runs(self.assembly(), &self.read, &self.harness_read)
    }

    /// The harness of entry `id` as read last.
    pub fn harness_read(&self, id: OurId) -> Result<&Harness, String> {
        match self.harness_read.get(&id) {
            Some(Ok(h)) => Ok(h),
            Some(Err(e)) => Err(e.clone()),
            None => Err("harness not read".to_string()),
        }
    }

    /// Reads the harness files again – all with `reread`, else only those not read yet. True: a reading is not the
    /// one it was.
    pub(crate) fn refresh_harnesses(&mut self, reread: bool) -> bool {
        let mut fresh: BTreeMap<String, Result<Harness, String>> = BTreeMap::new();
        let mut now = Harnesses::new();
        for h in self.ed.assembly().harnesses() {
            let read = match self.harness_read.get(&h.id()) {
                Some(Ok(before)) if !reread => Ok(before.clone()),
                _ => fresh
                    .entry(h.file.clone())
                    .or_insert_with(|| read_harness(&self.project_path(&h.file)))
                    .clone(),
            };
            now.insert(h.id(), read);
        }
        let changed = now != self.harness_read;
        self.harness_read = now;
        self.harness_selection_after_edit();
        changed
    }

    /// Harness entries in designator order.
    pub fn harness_rows(&self) -> Vec<OurId> {
        let mut v: Vec<_> = self.assembly().harnesses().collect();
        v.sort_by(|a, b| pin_order(&a.designator, &b.designator));
        v.into_iter().map(|h| h.id()).collect()
    }

    /// Selects harness entry `id` (its connectors and wires are shown).
    pub fn select_harness(&mut self, id: OurId) {
        self.clear_selection();
        self.sel_harness = self.assembly().harness(id).map(|h| Selected {
            harness: id,
            wire: None,
            name: h.designator.clone(),
            refused: None,
        });
    }

    /// Selects harness entry `id` with `wire` marked in its table.
    pub(crate) fn select_wire(&mut self, id: OurId, wire: OurId) {
        self.select_harness(id);
        if let Some(sel) = &mut self.sel_harness {
            sel.wire = Some(wire);
        }
    }

    /// The selection follows an undo, a redo or a removal: a harness that is gone is not selected.
    fn harness_selection_after_edit(&mut self) {
        if let Some(sel) = &mut self.sel_harness {
            match self.ed.assembly().harness(sel.harness) {
                Some(h) => sel.name.clone_from(&h.designator),
                None => self.sel_harness = None,
            }
        }
    }

    /// What Connect with Harness would join: two connectors, the pin pairs, and the direct connection it replaces.
    fn harness_pair(&self) -> Result<Joined, String> {
        let asm = self.assembly();
        let direct = self
            .sel_connection
            .and_then(|id| asm.connection(id))
            .filter(|n| n.kind() == ConnectionKind::Direct);
        let (a, b, instead) = match direct.and_then(|n| Some((n.a(), n.b()?, n.id()))) {
            Some((a, b, id)) => (a, b, Some(id)),
            None => match self.sel_connectors.as_slice() {
                [a, b] => (*a, *b, None),
                _ => return Err(crate::assembly_cmds::AsmCmd::ConnectHarness.needs().into()),
            },
        };
        for end in [a, b] {
            if let Some(h) = harness_in(asm, end) {
                let end = self.ed.end_name(end);
                return Err(format!("{} is already plugged into {end}", h.designator));
            }
            let taken = asm.connections().find(|n| {
                let ends = [Some(n.a()), n.b()];
                Some(n.id()) != instead
                    && n.kind() == ConnectionKind::Direct
                    && ends.contains(&Some(end))
            });
            if let Some(n) = taken {
                return Err(format!(
                    "{} has a direct connection, {} – select that connection and use Connect with Harness on it",
                    self.ed.end_name(end),
                    self.ed.connection_name(n)
                ));
            }
        }
        let pins = |id| asm.connector(id).map(|c| c.pins().to_vec());
        let (pins_a, pins_b) = (pins(a).unwrap_or_default(), pins(b).unwrap_or_default());
        let map = match instead.and_then(|id| asm.connection(id)) {
            Some(n) => n.pin_map().to_vec(),
            None => pins_a
                .iter()
                .filter(|p| pins_b.contains(p))
                .map(|p| (p.clone(), p.clone()))
                .collect(),
        };
        Ok(Joined {
            ends: [a, b],
            pins: [pins_a, pins_b],
            map,
            instead,
        })
    }

    /// What the Remove Board prompt says about the harnesses plugged into `board`; empty without one.
    pub(crate) fn unplugged_question(&self, board: OurId) -> String {
        let asm = self.assembly();
        let there = |c: &OurId| asm.connector(*c).is_some_and(|c| c.board() == board);
        let names: Vec<&str> = asm
            .harnesses()
            .filter(|h| h.ends().values().any(there))
            .map(|h| h.designator.as_str())
            .collect();
        match names.as_slice() {
            [] => String::new(),
            [one] => format!(" Harness {one} is unplugged from it and stays."),
            all => format!(
                " The harnesses {} are unplugged from it and stay.",
                all.join(", ")
            ),
        }
    }

    /// Assembly › Connect with Harness is possible, or why not.
    pub fn can_connect_harness(&self) -> Result<(), String> {
        self.harness_pair().map(|_| ())
    }

    /// Assembly › Connect with Harness (module text): writes the new file, adds the entry with both ends plugged in
    /// and selects it. The line for Messages.
    pub fn connect_with_harness(&mut self) -> Result<String, String> {
        let joined = self.harness_pair()?;
        let name = self.assembly().next_harness_designator();
        fn texts(v: &[String]) -> Vec<&str> {
            v.iter().map(String::as_str).collect()
        }
        let map: Vec<(&str, &str)> = joined
            .map
            .iter()
            .map(|(a, b)| (a.as_str(), b.as_str()))
            .collect();
        let mut harness = Harness::between(
            &name,
            &mut OsIds,
            [&texts(&joined.pins[0]), &texts(&joined.pins[1])],
            &map,
        );
        // a wire is named after the net it takes from the first board, else from the second
        for wire in &mut harness.wires {
            let nets = [(&wire.from, joined.ends[0]), (&wire.to, joined.ends[1])];
            wire.signal = nets
                .into_iter()
                .filter_map(|(end, c)| Some(self.net_at(c, &end.pin()?.pin)))
                .find(|net| !net.is_empty())
                .unwrap_or_default();
        }
        let ends: Vec<(OurId, OurId)> = harness
            .connectors
            .iter()
            .map(|c| c.id)
            .zip(joined.ends)
            .collect();
        let wires = harness.wires.len();
        let file = self.write_new_harness(&name, &harness)?;
        let id = self
            .ed
            .harness_instead(&file, &ends, joined.instead)
            .map_err(|e| format!("Connect with Harness refused: {e}"))?;
        self.refresh(false);
        self.select_harness(id);
        let [a, b] = joined.ends.map(|c| self.ed.end_name(c));
        let none = if wires == 0 {
            " The connectors have no pin number in common, so it has no wires yet."
        } else {
            ""
        };
        Ok(format!(
            "Harness {name} connects {a} and {b} with {wires} wires, file {file}.{none}"
        ))
    }

    /// Writes `harness` to a file that does not exist yet and returns its path relative to the assembly.
    fn write_new_harness(&self, name: &str, harness: &Harness) -> Result<String, String> {
        let text = harness
            .to_text()
            .map_err(|e| format!("The harness cannot be written: {e}"))?;
        let dir = self.dir().join(FOLDER);
        let failed = |e: &std::io::Error, p: &Path| crate::open_input::readable_io_error(e, p);
        std::fs::create_dir_all(&dir).map_err(|e| failed(&e, &dir))?;
        for n in 1.. {
            let file = match n {
                1 => format!("{name}.{EXTENSION}"),
                n => format!("{name}-{n}.{EXTENSION}"),
            };
            let path = dir.join(&file);
            // never over a file that is there, also when it appears in this moment
            match std::fs::File::create_new(&path) {
                Ok(mut f) => {
                    f.write_all(text.as_bytes())
                        .map_err(|e| failed(&e, &path))?;
                    return Ok(format!("{FOLDER}/{file}"));
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(failed(&e, &path)),
            }
        }
        unreachable!("the numbers do not end")
    }

    /// The net of `pin` of connector reference `connector` on its board as read last (empty: none, or not read).
    fn net_at(&self, connector: OurId, pin: &str) -> String {
        let net = || {
            let c = self.assembly().connector(connector)?;
            let read = self.board_read(c.board()).ok()?;
            Some(read.nets(&c.designator, pin).join(", "))
        };
        net().unwrap_or_default()
    }

    /// The board net a wire end reaches (empty: the end is free or not plugged in, or the pin has no net).
    fn net_of_end(&self, harness: OurId, end: &End) -> String {
        let at = || {
            let end = end.pin()?;
            let into = self
                .assembly()
                .harness(harness)?
                .ends()
                .get(&end.connector)?;
            Some(self.net_at(*into, &end.pin))
        };
        at().unwrap_or_default()
    }

    /// Assembly › Remove Harness: the selected entry goes, its file stays.
    pub fn remove_selected_harness(&mut self) -> Result<(), String> {
        let sel = self.sel_harness.as_ref();
        let id = sel.ok_or_else(|| "Select a harness first".to_string())?;
        self.ed
            .remove_harness(id.harness)
            .map_err(|e| format!("Remove Harness refused: {e}"))?;
        self.refresh(false);
        Ok(())
    }

    /// Opens the Add Harness File window.
    pub(crate) fn open_add_harness(&mut self) {
        self.add_harness = Some(AddDialog {
            path: String::new(),
            found: harness_files(&self.dir()),
            error: None,
        });
    }

    /// Adds the harness file `file` (absolute, or relative to the assembly) as a new entry with no end plugged in.
    pub fn add_harness_file(&mut self, file: &Path) -> Result<OurId, String> {
        let path = clean_path(&self.dir().join(file));
        let is_harness = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION));
        if !is_harness {
            return Err(format!("A harness file ends with .{EXTENSION}"));
        }
        read_harness(&path)?;
        let stored = relative_path(&self.dir(), &path).ok_or_else(|| {
            "The harness file is on another drive – the assembly stores the way to it from its own folder".to_string()
        })?;
        let id = self
            .ed
            .add_harness(&stored, &[])
            .map_err(|e| format!("Add Harness File refused: {e}"))?;
        self.refresh(false);
        self.select_harness(id);
        Ok(id)
    }

    /// `P1 → MB1:J1, P2 not plugged in` of an entry; empty when its file is not read.
    pub fn harness_ends_text(&self, id: OurId) -> String {
        let (Some(entry), Ok(harness)) = (self.assembly().harness(id), self.harness_read(id))
        else {
            return String::new();
        };
        let mut ends: Vec<_> = harness.connectors.iter().collect();
        ends.sort_by(|a, b| pin_order(&a.designator, &b.designator));
        let ends = ends.into_iter().map(|c| match entry.ends().get(&c.id) {
            Some(into) => format!("{} → {}", c.designator, self.ed.end_name(*into)),
            None => format!("{} not plugged in", c.designator),
        });
        ends.collect::<Vec<_>>().join(", ")
    }
}

/// What a new harness joins.
struct Joined {
    ends: [OurId; 2],
    pins: [Vec<String>; 2],
    map: Vec<(String, String)>,
    instead: Option<OurId>,
}

/// The harness files below `dir`, relative to it, sorted.
fn harness_files(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut folders: Vec<(PathBuf, usize)> = vec![(dir.to_path_buf(), 0)];
    let mut looked = 0;
    while let Some((folder, depth)) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            looked += 1;
            if looked > SEARCH_FILES {
                break;
            }
            let path = entry.path();
            let hidden = entry.file_name().to_string_lossy().starts_with('.');
            // a link is not followed, it may lead back up
            match entry.file_type() {
                Ok(t) if t.is_dir() && !hidden && depth < SEARCH_DEPTH => {
                    folders.push((path, depth + 1));
                }
                Ok(t)
                    if t.is_file()
                        && path
                            .extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION)) =>
                {
                    found.extend(relative_path(dir, &path));
                }
                _ => {}
            }
        }
    }
    found.sort();
    found
}

/// The buttons of the empty Harnesses table: a new harness for what is selected, or a file that is there.
fn empty_buttons(ui: &mut Ui, doc: &mut AssemblyDoc) -> Vec<DocReply> {
    use crate::assembly_cmds::AsmCmd;
    let button = |ui: &mut Ui, cmd: AsmCmd, text: &str| {
        ui.add_enabled(cmd.enabled(doc), Button::new(text))
            .on_hover_text(cmd.hover())
            .on_disabled_hover_text(cmd.needs())
            .clicked()
    };
    let (mut connect, mut add) = (false, false);
    ui.horizontal_wrapped(|ui| {
        connect = button(ui, AsmCmd::ConnectHarness, "Connect Selected with Harness");
        add = button(ui, AsmCmd::AddHarness, "+ Add Harness File…");
    });
    if add {
        doc.open_add_harness();
    }
    if !connect {
        return Vec::new();
    }
    let line = doc.connect_with_harness().unwrap_or_else(|e| e);
    vec![DocReply::Message(line)]
}

/// The Harnesses table and, under it, the selected harness.
pub(crate) fn tables(ui: &mut Ui, doc: &mut AssemblyDoc) -> Vec<DocReply> {
    let rows = doc.harness_rows();
    ui.add_space(10.0);
    ui.strong(format!("Harnesses ({})", rows.len()));
    if rows.is_empty() {
        ui.label(
            "No harnesses yet – select two connectors (Ctrl+click adds the second) or a connection, then Assembly › \
             Connect with Harness.",
        );
        return empty_buttons(ui, doc);
    }
    let mut select = None;
    egui::Grid::new("assembly_harnesses")
        .striped(true)
        .num_columns(4)
        .show(ui, |ui| {
            for h in ["Harness", "File", "Wires", "Plugged into"] {
                ui.strong(h);
            }
            ui.end_row();
            for id in &rows {
                let Some(entry) = doc.assembly().harness(*id) else {
                    continue;
                };
                let sel = doc.sel_harness.as_ref().is_some_and(|s| s.harness == *id);
                let r = ui.selectable_label(sel, &entry.designator);
                let name = format!("Harness {}", entry.designator);
                r.widget_info(|| {
                    WidgetInfo::selected(WidgetType::SelectableLabel, true, sel, &name)
                });
                if sel && doc.reveal {
                    r.scroll_to_me(Some(Align::Center));
                }
                if r.clicked() {
                    select = Some(*id);
                }
                ui.label(&entry.file);
                match doc.harness_read(*id) {
                    Ok(h) => {
                        ui.label(h.wires.len().to_string());
                        ui.label(doc.harness_ends_text(*id));
                    }
                    Err(why) => {
                        ui.label("–");
                        ui.colored_label(ui.visuals().error_fg_color, why);
                    }
                }
                ui.end_row();
            }
        });
    if let Some(id) = select {
        doc.select_harness(id);
    }
    detail(ui, doc)
}

/// The selected harness: its designator, where each of its connectors is plugged in, and its wires.
pub(crate) fn detail(ui: &mut Ui, doc: &mut AssemblyDoc) -> Vec<DocReply> {
    let Some(mut sel) = doc.sel_harness.clone() else {
        return Vec::new();
    };
    let id = sel.harness;
    let Some(entry) = doc.assembly().harness(id).cloned() else {
        return Vec::new();
    };
    ui.add_space(10.0);
    let mut renamed = false;
    ui.horizontal(|ui| {
        ui.strong(format!("Harness {}", entry.designator));
        ui.label("Designator:");
        let r = ui.add(TextEdit::singleline(&mut sel.name).desired_width(80.0));
        r.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, "Harness designator"));
        renamed = r.lost_focus() && sel.name.trim() != entry.designator;
    });
    if renamed {
        sel.name = sel.name.trim().to_string();
        let done = doc.ed.rename_harness(id, &sel.name);
        sel.refused = done.err().map(|e| e.message);
    }
    if let Some(why) = &sel.refused {
        ui.colored_label(ui.visuals().error_fg_color, why);
    }
    let marked = sel.wire;
    doc.sel_harness = Some(sel);
    let harness = match doc.harness_read(id) {
        Ok(h) => h.clone(),
        Err(why) => {
            ui.colored_label(ui.visuals().error_fg_color, why);
            return Vec::new();
        }
    };
    let plug = ends_table(ui, doc, &entry, &harness);
    wires_table(ui, doc, id, &harness, marked);
    let Some((end, into)) = plug else {
        return Vec::new();
    };
    let done = doc.ed.plug_harness(id, end, into);
    doc.refresh(false);
    done.err()
        .map(|e| DocReply::Message(format!("Harness {}: {e}", entry.designator)))
        .into_iter()
        .collect()
}

/// One row for each connector of the harness with a list of the connectors it can be plugged into. Returns the
/// choice: the connector of the harness and the new place.
fn ends_table(
    ui: &mut Ui,
    doc: &AssemblyDoc,
    entry: &tr_model::assembly_harness::HarnessUse,
    harness: &Harness,
) -> Option<(OurId, Option<OurId>)> {
    let mut connectors: Vec<_> = harness.connectors.iter().collect();
    connectors.sort_by(|a, b| pin_order(&a.designator, &b.designator));
    let mut chosen = None;
    egui::Grid::new("assembly_harness_ends")
        .striped(true)
        .num_columns(4)
        .show(ui, |ui| {
            for h in ["Connector", "Pins", "Part", "Plugged into"] {
                ui.strong(h);
            }
            ui.end_row();
            for c in connectors {
                ui.label(&c.designator);
                ui.label(c.pins.len().to_string());
                ui.label(&c.mpn);
                let now = entry.ends().get(&c.id).copied();
                let shown = now.map_or("–".to_string(), |x| doc.ed.end_name(x));
                let combo = egui::ComboBox::from_id_salt(("assembly_harness_end", c.id))
                    .selected_text(&shown)
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(now.is_none(), "–").clicked() {
                            chosen = Some((c.id, None));
                        }
                        for to in doc.connector_rows() {
                            // a connector of a board takes one end of a harness
                            let free = entry.ends().values().all(|x| *x != to) || now == Some(to);
                            let row = Button::selectable(now == Some(to), doc.ed.end_name(to));
                            let r = ui.add_enabled(free, row).on_disabled_hover_text(
                                "Another connector of this harness is plugged in there",
                            );
                            if r.clicked() {
                                chosen = Some((c.id, Some(to)));
                            }
                        }
                    });
                let name = format!("{} is plugged into", c.designator);
                combo.response.widget_info(|| {
                    let mut info = WidgetInfo::labeled(WidgetType::ComboBox, true, &name);
                    info.current_text_value = Some(shown.clone());
                    info
                });
                ui.end_row();
            }
        });
    chosen
}

/// The wires in the order of the wire list, with the nets their ends reach.
fn wires_table(
    ui: &mut Ui,
    doc: &AssemblyDoc,
    id: OurId,
    harness: &Harness,
    marked: Option<OurId>,
) {
    ui.add_space(6.0);
    if harness.wires.is_empty() {
        ui.label("The harness has no wires.");
        return;
    }
    let end = |e: &End| match e {
        End::Pin(_) => harness.end_text(e).unwrap_or_default(),
        End::Free(part) if part.mpn.is_empty() => "free end".to_string(),
        End::Free(part) => format!("free end, {}", part.mpn),
    };
    let row = |w: &Wire| {
        let length = harness.wire_length(w).map(|l| number(to_mm(l)));
        [
            doc.net_of_end(id, &w.from),
            end(&w.to),
            doc.net_of_end(id, &w.to),
            w.signal.clone(),
            w.colour.clone(),
            if w.area > 0 {
                number(w.area as f64 / 1e6)
            } else {
                String::new()
            },
            length.unwrap_or_default(),
        ]
    };
    egui::Grid::new("assembly_harness_wires")
        .striped(true)
        .num_columns(8)
        .show(ui, |ui| {
            for h in [
                "From",
                "Net",
                "To",
                "Net",
                "Signal",
                "Colour",
                "mm²",
                "Length mm",
            ] {
                ui.strong(h);
            }
            ui.end_row();
            for w in harness.wires_in_order() {
                let r = ui.selectable_label(marked == Some(w.id), end(&w.from));
                if marked == Some(w.id) && doc.reveal {
                    r.scroll_to_me(Some(Align::Center));
                }
                for text in row(w) {
                    ui.label(text);
                }
                ui.end_row();
            }
        });
}

/// A number with at most three decimals, without trailing zeros.
fn number(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Draws the Add Harness File window of the tab.
pub(crate) fn add_dialog(ctx: &egui::Context, doc: &mut AssemblyDoc) -> Vec<DocReply> {
    let Some(mut d) = doc.add_harness.take() else {
        return Vec::new();
    };
    let (mut open, mut add, mut cancel) = (true, false, false);
    let dlg = crate::dialog_window(ctx, "Add Harness File")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.label(format!("Harness file (.{EXTENSION}):"));
            let r = ui.add(
                TextEdit::singleline(&mut d.path)
                    .desired_width(420.0)
                    .hint_text("path of the harness file"),
            );
            r.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, "Harness file path"));
            add |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.add_space(4.0);
            if d.found.is_empty() {
                ui.weak("There is no harness file in the folder of the assembly.");
            } else {
                ui.label("In the folder of the assembly (a click adds it):");
            }
            egui::ScrollArea::vertical()
                .max_height(200.0)
                .show(ui, |ui| {
                    for file in &d.found {
                        if ui.selectable_label(false, file).clicked() {
                            d.path.clone_from(file);
                            add = true;
                        }
                    }
                });
            if let Some(e) = &d.error {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
            ui.horizontal(|ui| {
                add |= ui
                    .add_enabled(!d.path.trim().is_empty(), Button::new("Add Harness"))
                    .on_disabled_hover_text("Type a path or click a file")
                    .clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
    crate::esc_closes(ctx, &dlg, &mut open);
    if add && open {
        let file = crate::open_input::clean_input(&d.path).unwrap_or_default();
        match doc.add_harness_file(Path::new(&file)) {
            Ok(_) => return Vec::new(),
            Err(e) => d.error = Some(e),
        }
    }
    if open && !cancel {
        doc.add_harness = Some(d);
    }
    Vec::new()
}

impl crate::TracetiumApp {
    /// Runs Connect with Harness or Remove Harness on the assembly `key`; the outcome goes to Messages.
    pub(crate) fn assembly_harness_command(&mut self, key: &str, remove: bool) {
        let Some(doc) = self.assembly_docs.get_mut(key) else {
            return;
        };
        doc.cancel_rename();
        let line = if remove {
            doc.remove_selected_harness().err()
        } else {
            Some(doc.connect_with_harness().unwrap_or_else(|e| e))
        };
        self.messages.extend(line);
    }
}
