//! QUEUE Q-343: File › Recent Documents – what is recorded when a document opens, the File menu rows of the recent
//! projects and documents, and opening a recent document (with its own project when another one is open). A module
//! of its own for the G23 size ceiling of lib.rs.
use crate::project::OpenProject;
use crate::recent::{self, DocEntry};
use crate::TracetiumApp;
use std::path::{Path, PathBuf};
use tr_model::sch::DocKind;

impl TracetiumApp {
    /// Q-343: called at the end of `open_document` – records the opened document file (a library component /
    /// footprint key as its library file) when it loaded: sheets and boards when their editor loaded, libraries when
    /// the library reads (the read is cached, `document()` reuses it), other documents when the file exists. A
    /// document that failed to load is not recorded.
    pub(crate) fn record_recent_document(&mut self, doc: &str, loaded_editor: bool) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let lib = recent::library_of(doc);
        let kind = p.kind(doc);
        let ok = if lib != doc || matches!(kind, DocKind::Schematic | DocKind::Pcb) {
            loaded_editor
        } else if kind == DocKind::Library {
            if doc.to_ascii_lowercase().ends_with(".pcblib") {
                p.load_fplib(doc).is_ok()
            } else {
                p.load_lib(doc).is_ok()
            }
        } else {
            p.resolve(doc).is_file()
        };
        if !ok {
            return;
        }
        let (path, file) = (p.resolve(lib), p.file.clone());
        self.record_recent_path(&path, Some(&file));
    }

    /// Q-343: puts a document file (opened with `project`, `None` = alone) in front of File › Recent Documents and
    /// stores the list (a save error is one Messages line).
    pub(crate) fn record_recent_path(&mut self, doc: &Path, project: Option<&Path>) {
        if recent::push_doc(&mut self.recent_docs, doc, project) {
            if let Err(e) = recent::save_docs(self.config_dir.as_deref(), &self.recent_docs) {
                self.messages.push(e);
            }
        }
    }

    /// File › Recent Projects (moved here from lib.rs, unchanged) and Q-343 File › Recent Documents: the full path
    /// per row, newest first, hover = the project it opens with, `(none)` when the list is empty.
    pub(crate) fn recent_menus(&mut self, ui: &mut egui::Ui) {
        let mut recent_pick: Option<PathBuf> = None;
        ui.menu_button("Recent Projects", |ui| {
            if self.recent.is_empty() {
                ui.add_enabled(false, egui::Button::new("(none)"));
            }
            for p in &self.recent {
                if recent::menu_row(ui, p) {
                    recent_pick = Some(p.clone());
                    ui.close();
                }
            }
        });
        if let Some(p) = recent_pick {
            self.open_recent(&p);
        }
        let mut doc_pick: Option<DocEntry> = None;
        ui.menu_button("Recent Documents", |ui| {
            if self.recent_docs.is_empty() {
                ui.add_enabled(false, egui::Button::new("(none)"));
            }
            for e in &self.recent_docs {
                let b = ui.button(e.doc.display().to_string());
                if b.on_hover_text(recent::doc_hover(e)).clicked() {
                    doc_pick = Some(e.clone());
                    ui.close();
                }
            }
        });
        if let Some(e) = doc_pick {
            self.open_recent_document(&e);
        }
        // Q-343 step 2: always enabled – the window has an empty state of its own
        if ui
            .button("All Recent Documents and Projects…")
            .on_hover_text("Every recent document and project with its type, folder and date – open or remove entries")
            .clicked()
        {
            self.recent_all = Some(AllRecent::default());
            ui.close();
        }
    }

    /// Q-392: Up / Down move the selection of the All Recent window, Enter opens the selected row, Delete removes it
    /// from its list. Called at the start of the frame, before the canvas and the main window's shortcuts read the
    /// keys (the window itself is drawn after the dock), so the keys are taken here and the sheet or board behind does
    /// not act on them too. Keys with modifiers and keys for a focused text field stay where they are.
    pub(crate) fn all_recent_keys(&mut self, ui: &egui::Ui) {
        let n = self.recent_docs.len() + self.recent.len();
        let Some(w) = self.recent_all.as_mut() else {
            return;
        };
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        let m = egui::Modifiers::NONE;
        let [up, down, enter, delete] = ui.ctx().input_mut(|i| {
            [
                egui::Key::ArrowUp,
                egui::Key::ArrowDown,
                egui::Key::Enter,
                egui::Key::Delete,
            ]
            .map(|k| i.consume_key(m, k))
        });
        if n == 0 {
            return;
        }
        if down {
            w.selected = Some(w.selected.map_or(0, |s| (s + 1).min(n - 1)));
            w.scroll = true;
        }
        if up {
            w.selected = Some(w.selected.map_or(n - 1, |s| s.saturating_sub(1)));
            w.scroll = true;
        }
        if enter {
            w.key_act = Some(RowAction::Open);
        } else if delete {
            w.key_act = Some(RowAction::Remove);
        }
    }

    /// Q-343 step 2: the All Recent Documents and Projects window – one table, documents first then projects (each
    /// newest first) with Name, Type, Location and Modified; a row is selected by a click; Open (or a double-click)
    /// opens it like the File menu rows and closes the window, Remove from List removes it from the stored list at
    /// once; right-click on a row: Open / Remove from List / Copy Path. Empty lists show what to do instead.
    pub(crate) fn all_recent_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.recent_all.take() else {
            return;
        };
        let rows = self.all_recent_rows();
        if w.selected.is_some_and(|i| i >= rows.len()) {
            w.selected = rows.len().checked_sub(1);
        }
        let mut open = true;
        // Q-392: Enter / Delete taken by all_recent_keys act on the selected row
        let mut act: Option<(RowAction, usize)> = w.key_act.take().zip(w.selected);
        let scroll = std::mem::take(&mut w.scroll);
        let mut close = false;
        let mut browse = false;
        let weak = ui.visuals().weak_text_color();
        let dlg = crate::dialog_window(ui.ctx(), "All Recent Documents and Projects")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(760.0)
            .default_pos(egui::pos2(220.0, 140.0))
            .show(ui.ctx(), |ui| {
                if rows.is_empty() {
                    ui.label("No recent documents or projects yet.");
                    ui.label("Documents and projects you open are listed here.");
                    if ui.button("Open Project…").clicked() {
                        browse = true;
                    }
                } else {
                    egui::ScrollArea::vertical()
                        .max_height(360.0)
                        .show(ui, |ui| {
                            egui::Grid::new("tr_all_recent")
                                .num_columns(4)
                                .striped(true)
                                .spacing([16.0, 4.0])
                                .show(ui, |ui| {
                                    for h in ["Name", "Type", "Location", "Modified"] {
                                        ui.strong(h);
                                    }
                                    ui.end_row();
                                    for (i, r) in rows.iter().enumerate() {
                                        let sel = w.selected == Some(i);
                                        let name = file_name(&r.path);
                                        let resp = ui
                                            .selectable_label(sel, &name)
                                            .on_hover_text(r.path.display().to_string());
                                        let label = format!("Recent entry {name}");
                                        resp.widget_info(|| {
                                            egui::WidgetInfo::selected(
                                                egui::WidgetType::SelectableLabel,
                                                true,
                                                sel,
                                                &label,
                                            )
                                        });
                                        if sel && scroll {
                                            resp.scroll_to_me(None);
                                        }
                                        if resp.clicked() {
                                            w.selected = Some(i);
                                        }
                                        if resp.double_clicked() {
                                            act = Some((RowAction::Open, i));
                                        }
                                        resp.context_menu(|ui| {
                                            if ui.button("Open").clicked() {
                                                act = Some((RowAction::Open, i));
                                                ui.close();
                                            }
                                            if ui.button("Remove from List").clicked() {
                                                act = Some((RowAction::Remove, i));
                                                ui.close();
                                            }
                                            if ui.button("Copy Path").clicked() {
                                                ui.ctx().copy_text(r.path.display().to_string());
                                                ui.close();
                                            }
                                        });
                                        ui.label(recent::kind_label(&r.path));
                                        ui.label(
                                            r.path
                                                .parent()
                                                .map(|d| d.display().to_string())
                                                .unwrap_or_default(),
                                        );
                                        match recent::modified_label(&r.path) {
                                            Some(m) => ui.label(m),
                                            None => ui
                                                .colored_label(weak, "missing")
                                                .on_hover_text("The file was moved or deleted"),
                                        };
                                        ui.end_row();
                                    }
                                });
                        });
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let why = "Select a row first";
                    let b = ui.add_enabled(w.selected.is_some(), egui::Button::new("Open"));
                    if b.on_disabled_hover_text(why).clicked() {
                        act = w.selected.map(|i| (RowAction::Open, i));
                    }
                    let b =
                        ui.add_enabled(w.selected.is_some(), egui::Button::new("Remove from List"));
                    if b.on_disabled_hover_text(why).clicked() {
                        act = w.selected.map(|i| (RowAction::Remove, i));
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if browse {
            self.browse_open();
            return;
        }
        match act.and_then(|(a, i)| rows.get(i).map(|r| (a, i, r))) {
            Some((RowAction::Open, _, r)) => {
                match &r.doc {
                    Some(e) => self.open_recent_document(e),
                    None => self.open_recent(&r.path),
                }
                return;
            }
            Some((RowAction::Remove, i, r)) => {
                self.remove_recent(r);
                w.selected = (rows.len() > 1).then(|| i.min(rows.len() - 2));
            }
            None => {}
        }
        if open && !close {
            self.recent_all = Some(w);
        }
    }

    /// Q-343 step 2: the rows of the All Recent window – documents first, then projects, each newest first.
    fn all_recent_rows(&self) -> Vec<RecentRow> {
        let docs = self.recent_docs.iter().map(|e| RecentRow {
            path: e.doc.clone(),
            doc: Some(e.clone()),
        });
        let projects = self.recent.iter().map(|p| RecentRow {
            path: p.clone(),
            doc: None,
        });
        docs.chain(projects).collect()
    }

    /// Q-343 step 2: removes one entry from its list and stores the list at once (a save error is one Messages line).
    fn remove_recent(&mut self, r: &RecentRow) {
        let dir = self.config_dir.clone();
        let res = if r.doc.is_some() {
            self.recent_docs.retain(|e| e.doc != r.path);
            recent::save_docs(dir.as_deref(), &self.recent_docs)
        } else {
            self.recent.retain(|p| p != &r.path);
            recent::save(dir.as_deref(), &self.recent)
        };
        if let Err(e) = res {
            self.messages.push(e);
        }
    }

    /// Q-343: File › Recent Documents › <entry>. A document of the open project opens as its tab; one of another
    /// project opens that project first (with the save question of a project switch, Q-014) and then the document
    /// ([`Self::finish_recent_pending`]); a document without a project opens alone (`open_input`). A vanished file
    /// gets one Messages line and the entry stays.
    pub fn open_recent_document(&mut self, e: &DocEntry) {
        if !e.doc.exists() {
            self.messages.push(recent::doc_not_found(&e.doc));
            return;
        }
        if let Some(p) = &self.project {
            if let Some(d) = listed_doc(p, &e.doc) {
                self.open_document(&d);
                return;
            }
            if e.project.as_deref() == Some(recent::canonical(&p.file).as_path()) {
                let m = recent::doc_not_listed(&e.doc, &p.file);
                self.messages.push(m);
                return;
            }
        }
        match e.project.as_ref().filter(|p| p.exists()) {
            Some(prj) => {
                self.recent_pending = Some(e.clone());
                self.open_recent(prj);
            }
            None => self.open_recent(&e.doc),
        }
    }

    /// Q-343: whether no recent document waits for its project to open (tests).
    pub fn recent_pending_is_empty(&self) -> bool {
        self.recent_pending.is_none()
    }

    /// Q-343 (FINDINGS Q-343-p2-1): once per frame, after the deferred draft commands. The recent document waits
    /// while the project switch it started is still deferred (a Properties value being committed first) or asked
    /// about (the save question); then it opens when its project is the open one, and is dropped when the switch
    /// was cancelled or failed – it never opens later by surprise.
    pub(crate) fn finish_recent_pending(&mut self) {
        if self.recent_pending.is_none() || self.draft_cmd.is_some() || self.close_prompt.is_some()
        {
            return;
        }
        let Some(e) = self.recent_pending.take() else {
            return;
        };
        let Some(p) = &self.project else {
            return;
        };
        if e.project.as_deref() != Some(recent::canonical(&p.file).as_path()) {
            return;
        }
        match listed_doc(p, &e.doc) {
            Some(d) => self.open_document(&d),
            None => {
                let m = recent::doc_not_listed(&e.doc, &p.file);
                self.messages.push(m);
            }
        }
    }
}

/// The document of the project whose file is `file` (canonical paths compared, so a document two folders below the
/// project file is found too).
fn listed_doc(p: &OpenProject, file: &Path) -> Option<String> {
    p.project
        .documents
        .iter()
        .map(|d| d.path.clone())
        .find(|d| recent::canonical(&p.resolve(d)) == file)
}

/// Q-343 step 2: state of the All Recent Documents and Projects window.
#[derive(Debug, Default)]
pub struct AllRecent {
    /// The selected row (documents first, then projects).
    selected: Option<usize>,
    /// Q-392: Enter / Delete pressed this frame (taken before the canvas), done by the window.
    key_act: Option<RowAction>,
    /// Q-392: the selection moved by a key – scroll it into view.
    scroll: bool,
}

/// One row of the All Recent window: a document entry (`doc`) or a project / assembly (`doc` = None).
struct RecentRow {
    path: PathBuf,
    doc: Option<DocEntry>,
}

#[derive(Clone, Copy, Debug)]
enum RowAction {
    Open,
    Remove,
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}
