//! Tools › Update From Libraries… (QUEUE Q-492): the parts of the schematic sheets against their library components.
//!
//! Opening the window changes nothing: it lists per part what differs – graphics, pins, description, parameters,
//! footprint – and the user ticks what to take. Update gives every changed sheet ONE undo step and reads the parts
//! again, so what is left in the list is what was not ticked. The comparison and the change are
//! [`tr_edit::libupdate`].
//!
//! Where the library comes from: a part that names its library (`SourceLibraryName`) is compared only with the library
//! file of that name; one that names none with the first library that has its component. Searched are the project's
//! schematic and integrated libraries, then those in the project folder, then a file given in the window. A library or
//! a component that is not found is said, and the part is left alone.
//!
//! Not ticked beforehand (own choice, UNVERIFIED against RefEDA): a text of the sheet that would be replaced – a value
//! is often typed on the sheet on purpose – and pins that would come off their wire or land on another one.

use crate::project::OpenProject;
use crate::{tab_name, TracetiumApp};
use egui::{Sense, WidgetInfo, WidgetType};
use std::collections::BTreeMap;
use std::path::PathBuf;
use tr_edit::libupdate::{self, Difference, What};
use tr_io_refeda::schlib::LibComponent;
use tr_model::sch::{SchId, SchKind, Sheet};

/// Title of the window and undo label.
pub const LABEL: &str = "Update From Libraries";
const NO_SHEET: &str = "Open a project with a schematic sheet first.";
const KICAD: &str = "Not possible in a KiCad project yet.";

/// A part that differs from its library component.
#[derive(Debug, Clone)]
pub struct Row {
    pub doc: String,
    pub part: SchId,
    /// The designator as drawn (`U1A`).
    pub designator: String,
    pub lib_ref: String,
    /// File name of the library.
    pub library: String,
    pub differences: Vec<Difference>,
    /// The library component: file and index.
    source: (PathBuf, usize),
}

/// The open window.
#[derive(Debug, Clone, Default)]
pub struct LibUpdate {
    /// The sheet in front when the window opened.
    front: Option<String>,
    pub all_sheets: bool,
    /// A library file besides the project's.
    extra: String,
    /// The libraries read so far.
    libs: BTreeMap<PathBuf, Result<Vec<LibComponent>, String>>,
    /// The compared sheets with their revision; None = compare again.
    read: Option<Vec<(String, Option<u64>)>>,
    pub rows: Vec<Row>,
    /// Parts that could not be compared: designator, sheet and why.
    pub skipped: Vec<String>,
    /// Parts without a difference.
    pub same: usize,
    /// Ticks the user changed.
    ticks: BTreeMap<(String, SchId, What), bool>,
    info: String,
}

fn plural(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

fn is_library(p: &std::path::Path) -> bool {
    let is = |e: &std::ffi::OsStr| {
        ["schlib", "intlib"]
            .iter()
            .any(|x| e.eq_ignore_ascii_case(x))
    };
    p.extension().is_some_and(is)
}

fn file_name(p: &std::path::Path) -> String {
    let n = p.file_name().unwrap_or(p.as_os_str());
    n.to_string_lossy().into_owned()
}

/// What a difference is called in the list.
fn title(w: &What) -> &str {
    match w {
        What::Graphics => "Graphics",
        What::Pins => "Pins",
        What::Description => "Description",
        What::Parameter(n) => n,
        What::Footprint => "Footprint",
    }
}

/// Ticked as long as the user did not say otherwise.
fn proposed(d: &Difference) -> bool {
    d.blocked.is_none() && !d.replaces_text && d.contacts.is_empty()
}

impl LibUpdate {
    /// The library files to look in, in their order.
    fn files(&self, p: &OpenProject) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = p
            .project
            .documents
            .iter()
            .map(|d| p.resolve(&d.path))
            .filter(|f| is_library(f))
            .collect();
        let mut beside: Vec<PathBuf> = std::fs::read_dir(&p.dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|f| is_library(f))
            .collect();
        beside.sort();
        v.extend(beside);
        let extra = self.extra.trim().trim_matches('"');
        if !extra.is_empty() {
            v.push(PathBuf::from(extra));
        }
        let mut seen = std::collections::BTreeSet::new();
        v.retain(|f| seen.insert(f.clone()));
        v
    }

    /// The library component of a part, or why there is none.
    fn find(
        &mut self,
        p: &OpenProject,
        files: &[PathBuf],
        name: &str,
        source: &str,
    ) -> Result<(PathBuf, usize), String> {
        if name.trim().is_empty() {
            return Err("the part names no library component".into());
        }
        // the library may be written with its folder; `*` = none named
        let source = tab_name(source.trim());
        let named = !matches!(source, "" | "*");
        let right =
            |f: &&PathBuf| !named || file_name(f.as_path()).to_lowercase() == source.to_lowercase();
        let mut trouble = None;
        let mut looked = false;
        for f in files.iter().filter(right) {
            looked = true;
            let lib = self
                .libs
                .entry(f.clone())
                .or_insert_with(|| p.reader_notes.components(f));
            match lib {
                Ok(l) => {
                    if let Some(i) = l.iter().position(|c| c.name.eq_ignore_ascii_case(name)) {
                        return Ok((f.clone(), i));
                    }
                }
                Err(e) => trouble = Some(format!("{}: {e}", file_name(f))),
            }
        }
        Err(match (trouble, named, looked) {
            (Some(e), ..) => e,
            (None, true, false) => format!("library {source} not found"),
            (None, true, true) => format!("no component {name} in {source}"),
            (None, false, _) => format!("no component {name} in the libraries"),
        })
    }

    /// Compare again when a sheet was edited, the scope changed or a library was given.
    fn refresh(&mut self, p: &mut OpenProject) {
        let mut docs: Vec<String> = Vec::new();
        for d in &p.project.documents {
            let sheet = d.kind == tr_model::sch::DocKind::Schematic;
            let wanted = self.all_sheets || self.front.as_ref().is_none_or(|f| *f == d.path);
            if sheet && wanted && !docs.contains(&d.path) {
                docs.push(d.path.clone());
            }
        }
        let mut errors = Vec::new();
        let mut now = Vec::new();
        for d in docs {
            if let Err(e) = p.load(&d) {
                errors.push(e);
            }
            let revision = p.editor(&d).map(|e| e.revision);
            now.push((d, revision));
        }
        if self.read.as_ref() == Some(&now) {
            return;
        }
        let files = self.files(p);
        self.skipped = errors;
        self.rows.clear();
        self.same = 0;
        for (doc, _) in &now {
            if let Some(Ok(ed)) = p.sheets.get(doc) {
                self.compare_sheet(p, doc, &ed.sheet, &files);
            }
        }
        let natural = |a: &str, b: &str| tr_conn::natural(&a.to_lowercase(), &b.to_lowercase());
        self.rows
            .sort_by(|a, b| natural(&a.designator, &b.designator));
        let rows: Vec<(&str, SchId)> = self.rows.iter().map(|r| (r.doc.as_str(), r.part)).collect();
        self.ticks
            .retain(|(doc, part, _), _| rows.contains(&(doc.as_str(), *part)));
        self.read = Some(now);
    }

    fn compare_sheet(&mut self, p: &OpenProject, doc: &str, sheet: &Sheet, files: &[PathBuf]) {
        for c in sheet.of_kind(SchKind::Component) {
            let designator = sheet
                .children(c.id)
                .find(|o| o.kind == SchKind::Designator)
                .map(|o| sheet.designator_shown(o).into_owned())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| "(no designator)".into());
            let source = c.props.get("SourceLibraryName").unwrap_or("");
            let found = self.find(p, files, &c.name, source).and_then(|at| {
                let lib = &self
                    .component(&at)
                    .ok_or("the library was not read")?
                    .objects;
                Ok((libupdate::compare(sheet, c.id, lib)?, at))
            });
            match found {
                Ok((d, _)) if d.is_empty() => self.same += 1,
                Ok((differences, source)) => self.rows.push(Row {
                    doc: doc.to_string(),
                    part: c.id,
                    designator,
                    lib_ref: c.name.clone(),
                    library: file_name(&source.0),
                    differences,
                    source,
                }),
                Err(e) => self
                    .skipped
                    .push(format!("{designator} ({}): {e}", tab_name(doc))),
            }
        }
    }

    fn component(&self, at: &(PathBuf, usize)) -> Option<&LibComponent> {
        self.libs.get(&at.0)?.as_ref().ok()?.get(at.1)
    }

    /// Is the difference `k` of row `i` ticked?
    pub fn ticked(&self, i: usize, k: usize) -> bool {
        let r = &self.rows[i];
        let d = &r.differences[k];
        let own = self.ticks.get(&(r.doc.clone(), r.part, d.what.clone()));
        d.blocked.is_none() && own.copied().unwrap_or_else(|| proposed(d))
    }

    pub fn tick(&mut self, i: usize, k: usize, on: bool) {
        let r = &self.rows[i];
        let what = r.differences[k].what.clone();
        self.ticks.insert((r.doc.clone(), r.part, what), on);
    }

    fn tick_all(&mut self, on: bool) {
        for i in 0..self.rows.len() {
            for k in 0..self.rows[i].differences.len() {
                self.tick(i, k, on);
            }
        }
    }

    /// Ticked and listed differences.
    pub fn counts(&self) -> (usize, usize) {
        let all = |i: usize| (0..self.rows[i].differences.len()).map(move |k| (i, k));
        let all: Vec<(usize, usize)> = (0..self.rows.len()).flat_map(all).collect();
        let on = all.iter().filter(|(i, k)| self.ticked(*i, *k)).count();
        (on, all.len())
    }

    /// Take the ticked differences: `(differences, parts, changed sheets)`.
    fn apply(&mut self, p: &mut OpenProject) -> (usize, usize, Vec<String>) {
        self.refresh(p);
        let (mut n, mut parts, mut sheets) = (0, 0, Vec::new());
        for (doc, _) in self.read.clone().unwrap_or_default() {
            let mut picked = Vec::new();
            for (i, r) in self.rows.iter().enumerate().filter(|(_, r)| r.doc == doc) {
                let what: Vec<What> = (0..r.differences.len())
                    .filter(|k| self.ticked(i, *k))
                    .map(|k| r.differences[k].what.clone())
                    .collect();
                if let (false, Some(c)) = (what.is_empty(), self.component(&r.source)) {
                    n += what.len();
                    picked.push((r.part, c.objects.as_slice(), what));
                }
            }
            let Some(ed) = p.editor(&doc).filter(|_| !picked.is_empty()) else {
                continue;
            };
            parts += picked.len();
            let mut change = libupdate::take(&ed.sheet, &picked);
            for o in &mut change.added {
                if !change.moved.contains(&o.id) {
                    tr_io_refeda::schdoc::fresh_unique_ids(std::slice::from_mut(o));
                }
            }
            ed.change_and_add(change.changed, change.added, LABEL);
            sheets.push(doc);
        }
        // what was left out stays left out
        self.ticks.retain(|_, on| !*on);
        self.refresh(p);
        (n, parts, sheets)
    }
}

/// What the window's buttons ask for.
#[derive(Default)]
struct Ask {
    update: bool,
    close: bool,
    show: Option<usize>,
}

/// One line of the list.
enum Line {
    Part(usize),
    Difference(usize, usize),
    Contact(usize, usize, usize),
}

impl LibUpdate {
    fn window_ui(&mut self, ui: &mut egui::Ui, ask: &mut Ask) {
        ui.horizontal_wrapped(|ui| {
            if let Some(f) = self.front.clone() {
                let was = self.all_sheets;
                ui.radio_value(&mut self.all_sheets, false, tab_name(&f));
                ui.radio_value(&mut self.all_sheets, true, "All sheets");
                if was != self.all_sheets {
                    self.info.clear();
                }
                ui.separator();
            }
            let label = ui.label("Look also in").id;
            let field = egui::TextEdit::singleline(&mut self.extra)
                .hint_text("path of a .SchLib or .IntLib file")
                .desired_width(220.0);
            let entered = ui.add(field).labelled_by(label).lost_focus()
                && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let read = ui
                .button("Read Again")
                .on_hover_text("Read the library files again and compare with them.");
            if read.clicked() || entered {
                self.libs.clear();
                self.read = None;
                self.info.clear();
            }
        });
        ui.separator();
        self.skipped_ui(ui);
        let (on, all) = self.counts();
        if all == 0 {
            ui.label(match (self.same, self.skipped.len()) {
                (0, 0) => "There are no parts on the sheet.".to_string(),
                (0, _) => "No part could be compared.".to_string(),
                (n, _) => format!("No differences: {} compared.", plural(n, "part")),
            });
        } else {
            ui.weak(
                "Not ticked beforehand: texts of the sheet that would be replaced, and pins that would come off or \
                 land on a connection.",
            );
            let height = ui.available_height() - 2.0 * ui.spacing().interact_size.y - 12.0;
            self.list_ui(ui, height.max(120.0), ask);
        }
        ui.separator();
        ui.horizontal(|ui| {
            let update = ui
                .add_enabled(on > 0, egui::Button::new("Update"))
                .on_hover_text(
                    "Takes the ticked differences. Designator, place, turn and unique ID of the parts stay. Each \
                     sheet gets one Undo step.",
                )
                .on_disabled_hover_text("Nothing is ticked.");
            ask.update = update.clicked();
            ask.close = ui.button("Close").clicked();
            if all > 0 {
                ui.separator();
                if ui.button("Tick All").clicked() {
                    self.tick_all(true);
                }
                if ui.button("Untick All").clicked() {
                    self.tick_all(false);
                }
                ui.label(format!("{on} of {all} ticked"));
            }
        });
        if !self.info.is_empty() {
            ui.label(&self.info);
        }
    }

    fn skipped_ui(&self, ui: &mut egui::Ui) {
        if self.skipped.is_empty() {
            return;
        }
        let head = format!("{} not compared", plural(self.skipped.len(), "part"));
        let color = ui.visuals().warn_fg_color;
        egui::CollapsingHeader::new(egui::RichText::new(head).color(color))
            .id_salt("lib_update_skipped")
            .default_open(true)
            .show(ui, |ui| {
                let row = ui.text_style_height(&egui::TextStyle::Body);
                egui::ScrollArea::vertical()
                    .id_salt("lib_update_skipped_list")
                    .max_height(4.5 * (row + ui.spacing().item_spacing.y))
                    .auto_shrink([false, true])
                    .show_rows(ui, row, self.skipped.len(), |ui, range| {
                        for t in &self.skipped[range] {
                            ui.add(egui::Label::new(t).truncate()).on_hover_text(t);
                        }
                    });
            });
    }

    fn list_ui(&mut self, ui: &mut egui::Ui, height: f32, ask: &mut Ask) {
        let mut lines = Vec::new();
        for (i, r) in self.rows.iter().enumerate() {
            lines.push(Line::Part(i));
            for (k, d) in r.differences.iter().enumerate() {
                lines.push(Line::Difference(i, k));
                lines.extend((0..d.contacts.len()).map(|c| Line::Contact(i, k, c)));
            }
        }
        let row = ui.spacing().interact_size.y;
        egui::ScrollArea::vertical()
            .id_salt("lib_update_list")
            .max_height(height)
            .auto_shrink([false, false])
            .show_rows(ui, row, lines.len(), |ui, range| {
                for l in &lines[range] {
                    ui.horizontal(|ui| {
                        ui.set_min_height(row);
                        match *l {
                            Line::Part(i) => self.part_ui(ui, i, ask),
                            Line::Difference(i, k) => self.difference_ui(ui, i, k),
                            Line::Contact(i, k, c) => {
                                ui.add_space(48.0);
                                let t = &self.rows[i].differences[k].contacts[c];
                                ui.colored_label(ui.visuals().warn_fg_color, format!("⚠ {t}"));
                            }
                        }
                    });
                }
            });
    }

    fn part_ui(&mut self, ui: &mut egui::Ui, i: usize, ask: &mut Ask) {
        let r = &self.rows[i];
        let free = |k: &usize| r.differences[*k].blocked.is_none();
        let free: Vec<usize> = (0..r.differences.len()).filter(free).collect();
        let on = free.iter().filter(|k| self.ticked(i, **k)).count();
        let mut all = on > 0 && on == free.len();
        let name = r.designator.clone();
        let text = format!("{} in {}", r.lib_ref, r.library);
        let sheet = tab_name(&r.doc).to_string();
        let mixed = on > 0 && !all;
        let b = ui.add_enabled(
            !free.is_empty(),
            egui::Checkbox::new(&mut all, egui::RichText::new(&name).strong()).indeterminate(mixed),
        );
        if b.changed() {
            for k in free {
                self.tick(i, k, all);
            }
        }
        ui.label(text);
        ui.weak(sheet);
        let show = ui.small_button("Show");
        show.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("Show {name}")));
        if show.on_hover_text("Show the part on its sheet.").clicked() {
            ask.show = Some(i);
        }
    }

    fn difference_ui(&mut self, ui: &mut egui::Ui, i: usize, k: usize) {
        let mut on = self.ticked(i, k);
        let r = &self.rows[i];
        let d = &r.differences[k];
        ui.add_space(24.0);
        let name = format!("{} {}: {}", r.designator, title(&d.what), d.text);
        let enabled = d.blocked.is_none();
        let b = ui.add_enabled(enabled, egui::Checkbox::new(&mut on, title(&d.what)));
        b.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, on, &name));
        let changed = b.changed();
        if let Some(why) = d.blocked {
            b.on_disabled_hover_text(why);
        }
        let more = d.details.join("; ");
        let text = match (d.blocked, more.is_empty()) {
            (Some(why), _) => format!("{} – {why}", d.text),
            (None, true) => d.text.clone(),
            (None, false) => format!("{} – {more}", d.text),
        };
        let label = egui::Label::new(text).truncate().sense(Sense::hover());
        let hover = match d.details.is_empty() {
            true => d.text.clone(),
            false => d.details.join("\n"),
        };
        ui.add(label).on_hover_text(hover);
        if changed {
            self.tick(i, k, on);
        }
    }
}

impl TracetiumApp {
    /// Why the command cannot be used now.
    fn update_from_libs_reason(&self) -> Option<&'static str> {
        if self.schematic_docs().is_empty() {
            return Some(NO_SHEET);
        }
        let kicad = self.project.as_ref().is_some_and(|p| p.is_kicad());
        kicad.then_some(KICAD)
    }

    /// The Tools menu item.
    pub(crate) fn update_from_libs_menu(&mut self, ui: &mut egui::Ui) {
        let why = self.update_from_libs_reason();
        let b = ui
            .add_enabled(why.is_none(), egui::Button::new("Update From Libraries…"))
            .on_hover_text("Compares the parts on the sheets with their libraries and lists the differences to take.")
            .on_disabled_hover_text(why.unwrap_or_default());
        if b.clicked() {
            self.open_update_from_libs();
            ui.close();
        }
    }

    /// Tools › Update From Libraries…: compare the sheet in front (without one every sheet) and show the list.
    pub fn open_update_from_libs(&mut self) {
        if let Some(why) = self.update_from_libs_reason() {
            self.messages.push(format!("{LABEL}: {why}"));
            return;
        }
        let docs = self.schematic_docs();
        let front = self.active_doc.clone().filter(|d| docs.contains(d));
        // the libraries are read anew each time the window opens
        self.lib_update = Some(LibUpdate {
            all_sheets: front.is_none(),
            front,
            ..Default::default()
        });
    }

    /// Update: take the ticked differences; the result goes to Messages.
    pub fn apply_update_from_libs(&mut self) {
        let (Some(w), Some(p)) = (self.lib_update.as_mut(), self.project.as_mut()) else {
            return;
        };
        let (n, parts, sheets) = w.apply(p);
        let line = if sheets.is_empty() {
            "nothing to update".to_string()
        } else {
            let names: Vec<&str> = sheets.iter().map(|d| tab_name(d)).collect();
            format!(
                "{} of {} taken from the libraries ({})",
                plural(n, "difference"),
                plural(parts, "part"),
                names.join(", ")
            )
        };
        w.info = format!("Updated: {line}");
        self.messages.push(format!("{LABEL}: {line}"));
    }

    /// The window.
    pub(crate) fn update_from_libs_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.lib_update.take() else {
            return;
        };
        if self.update_from_libs_reason().is_some() {
            return;
        }
        let Some(p) = self.project.as_mut() else {
            return;
        };
        w.refresh(p);
        let mut ask = Ask::default();
        let mut open = true;
        let dlg = crate::dialog_window(ui.ctx(), LABEL)
            .open(&mut open)
            .collapsible(false)
            .default_width(720.0)
            .default_height(460.0)
            .default_pos(egui::pos2(160.0, 110.0))
            .show(ui.ctx(), |ui| w.window_ui(ui, &mut ask));
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        let show = ask.show.map(|i| (w.rows[i].doc.clone(), w.rows[i].part));
        self.lib_update = Some(w);
        if ask.update {
            self.apply_update_from_libs();
        }
        if ask.close || !open {
            self.lib_update = None;
        }
        if let Some((doc, part)) = show {
            self.show_part(doc, part);
        }
    }
}
