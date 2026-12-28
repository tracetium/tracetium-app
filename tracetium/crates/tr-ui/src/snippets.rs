//! Snippets: pieces of a schematic sheet or a board kept as files in a folder and inserted again anywhere. Edit › Snippet
//! › Save Selection as Snippet… writes the selection as an ordinary sheet or board file ([`file`]), the Snippets panel
//! shows the folder with pictures, folders and a search ([`panel`]), and Insert puts a file on the clipboard and starts
//! the paste of the sheet or board: new unique ids, designators by the paste rules (a sheet: Reset Designators on Paste),
//! nets of a board by name, one undo step.
//!
//! OUR choices (UNVERIFIED against the reference tool): an inserted snippet replaces the content of the clipboard, so
//! Ctrl+V places it once more; one click places one copy; the snippets folder is one folder with subfolders.
pub mod file;
pub mod library;
mod panel;
mod save;

pub use panel::PANEL_HINT;
pub use save::SaveWindow;

use crate::newproject::FolderBrowse;
use crate::project::{footprint_key, lib_component_key, OpenProject};
use crate::{toast, Tab, TracetiumApp};
use file::{Kind, Snippet};
use library::{Found, Listing, Reader, Shown, Stamp};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Menu items and the title of the save window.
pub const SAVE_LABEL: &str = "Save Selection as Snippet…";
pub const INSERT_LABEL: &str = "Insert Snippet…";
/// Title of the question before a file goes to the recycle bin, and its button.
pub const DELETE_TITLE: &str = "Delete Snippet";
pub const DELETE_BUTTON: &str = "Move to Recycle Bin";

/// What was read of a file, or why it cannot be read.
type Read = Result<Arc<Shown>, String>;

/// Moves a file to the recycle bin of the system: a function of the host, as [`crate::FolderOpener`].
pub type Recycler = fn(&Path) -> Result<(), String>;

/// A command of the panel, the menus and the windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cmd {
    /// Open the window that saves the selection of the document in front.
    Save,
    /// Show the panel.
    Show,
    Insert(PathBuf),
    /// Open the file as a document.
    Open(PathBuf),
    OpenFolder(PathBuf),
    /// Ask, then move the file to the recycle bin.
    Delete(PathBuf),
    /// Read the folder again.
    Refresh,
    ChooseFolder,
}

/// The snippets folder, what the panel knows about it and the open windows.
#[derive(Default)]
pub struct Snippets {
    /// The snippets folder; `None` = none chosen and no Documents folder.
    pub folder: Option<PathBuf>,
    /// Set by the host; `None` = Delete is greyed.
    pub recycler: Option<Recycler>,
    pub search: String,
    pub selected: Option<PathBuf>,
    pub save: Option<SaveWindow>,
    /// The file the open Delete Snippet question is about.
    pub delete: Option<PathBuf>,
    browse: Option<FolderBrowse>,
    /// The folder `listing` was asked for; `None` = ask again.
    asked: Option<PathBuf>,
    listing: Option<Listing>,
    shown: HashMap<PathBuf, (Stamp, Option<Read>)>,
    reader: Option<Reader>,
}

impl Snippets {
    /// The folder last chosen, else the default one.
    pub(crate) fn load(&mut self, config: Option<&Path>) {
        self.folder = config
            .and_then(library::load_folder)
            .or_else(library::default_folder);
    }

    /// What is in the folder, once it has been read.
    pub fn listing(&self) -> Option<&Listing> {
        self.listing.as_ref()
    }

    /// What was read of a file: `None` = not yet.
    pub fn shown(&self, path: &Path) -> Option<&Result<Arc<Shown>, String>> {
        self.shown.get(path)?.1.as_ref()
    }

    /// Read the folder again at the next frame of the panel.
    fn refresh(&mut self) {
        self.asked = None;
    }

    fn reader(&mut self, ctx: &egui::Context) -> Option<&Reader> {
        if self.reader.is_none() {
            self.reader = Reader::start(ctx).ok();
        }
        self.reader.as_ref()
    }

    /// Take what the reading thread found and ask for what is missing.
    fn poll(&mut self, ctx: &egui::Context) {
        for f in self
            .reader
            .iter()
            .flat_map(Reader::found)
            .collect::<Vec<_>>()
        {
            match f {
                // the answer about a folder that was left in the meantime
                Found::List(root, _) if self.asked.as_ref() != Some(&root) => {}
                Found::List(_, l) => {
                    let known: BTreeSet<&PathBuf> = l.entries.iter().map(|e| &e.path).collect();
                    self.shown.retain(|p, _| known.contains(p));
                    if self.selected.as_ref().is_some_and(|s| !known.contains(s)) {
                        self.selected = None;
                    }
                    self.listing = Some(l);
                }
                Found::Show(path, stamp, r) => {
                    if let Some(s) = self.shown.get_mut(&path).filter(|s| s.0 == stamp) {
                        s.1 = Some(r);
                    }
                }
            }
        }
        let Some(root) = self.folder.clone() else {
            return;
        };
        if self.asked.as_ref() != Some(&root) {
            if let Some(r) = self.reader(ctx) {
                r.list(&root);
                self.asked = Some(root);
            }
        }
    }

    /// Ask for the picture of a file that is about to be drawn, once for each state of the file.
    fn want(&mut self, ctx: &egui::Context, e: &library::Entry) {
        if self.shown.get(&e.path).is_some_and(|s| s.0 == e.stamp) {
            return;
        }
        if let Some(r) = self.reader(ctx) {
            r.show(e);
            self.shown.insert(e.path.clone(), (e.stamp, None));
        }
    }
}

const NO_DOCUMENT: &str = "Open a schematic sheet or a board first.";
const NOTHING_SELECTED: &str = "Select objects on the sheet or board first.";

/// Why a document of this kind has no snippets.
fn kind_refusal(kicad: bool, doc: &str) -> Option<&'static str> {
    if kicad {
        return Some("Not available for .kicad_sch and .kicad_pcb documents yet.");
    }
    let library = lib_component_key(doc).is_some() || footprint_key(doc).is_some();
    library.then_some(NO_DOCUMENT)
}

/// Why nothing of `doc` can be saved or inserted, whatever is selected.
fn document_refusal(p: Option<&OpenProject>, doc: Option<&str>) -> Option<&'static str> {
    let (Some(p), Some(d)) = (p, doc) else {
        return Some(NO_DOCUMENT);
    };
    let open = matches!(p.sheets.get(d), Some(Ok(_))) || matches!(p.boards.get(d), Some(Ok(_)));
    kind_refusal(p.is_kicad(), d).or((!open).then_some(NO_DOCUMENT))
}

/// Why the selection of `doc` cannot be saved.
pub(crate) fn save_refusal(p: Option<&OpenProject>, doc: Option<&str>) -> Option<&'static str> {
    if let Some(why) = document_refusal(p, doc) {
        return Some(why);
    }
    (selected(p?, doc?) == 0).then_some(NOTHING_SELECTED)
}

/// [`save_refusal`] for the right-click menu of a sheet or board with `n` selected objects.
pub(crate) fn selection_refusal(kicad: bool, doc: &str, n: usize) -> Option<&'static str> {
    kind_refusal(kicad, doc).or((n == 0).then_some(NOTHING_SELECTED))
}

/// Number of selected objects of `doc` a snippet can be made of.
fn selected(p: &OpenProject, doc: &str) -> usize {
    match (p.sheets.get(doc), p.boards.get(doc)) {
        (Some(Ok(ed)), _) => p
            .selection
            .get(doc)
            .map_or(0, |s| crate::top_level(&ed.sheet, s).len()),
        (_, Some(Ok(_))) => {
            p.board_selection.get(doc).map_or(0, Vec::len) + p.dim_selection(doc).len()
        }
        _ => 0,
    }
}

/// Why a snippet of `kind` cannot be inserted into `doc`.
fn insert_refusal(p: Option<&OpenProject>, doc: Option<&str>, kind: Kind) -> Option<&'static str> {
    if let Some(why) = document_refusal(p, doc) {
        return Some(why);
    }
    let sheet = p?.sheets.contains_key(doc?);
    match (kind, sheet) {
        (Kind::Sheet, false) => Some("This snippet goes onto a schematic sheet: open one first."),
        (Kind::Board, true) => Some("This snippet goes onto a board: open one first."),
        _ => None,
    }
}

/// Why a snippet file cannot be opened as a document.
fn open_refusal(p: Option<&OpenProject>) -> Option<&'static str> {
    match p {
        None => Some("Open a project first: documents are shown in its window."),
        Some(p) if p.is_kicad() => Some("Close the project with .kicad_pcb documents first."),
        Some(_) => None,
    }
}

/// The two items of Edit › Snippet and of the right-click menus.
pub(crate) fn menu_items(ui: &mut egui::Ui, save_refused: Option<&str>) -> Option<Cmd> {
    let save = ui
        .add_enabled(save_refused.is_none(), egui::Button::new(SAVE_LABEL))
        .on_hover_text("Keep the selected objects as a file to insert again in any project.")
        .on_disabled_hover_text(save_refused.unwrap_or_default());
    let show = ui
        .button(INSERT_LABEL)
        .on_hover_text("Show the Snippets panel and pick one.");
    let cmd = match (save.clicked(), show.clicked()) {
        (true, _) => Some(Cmd::Save),
        (_, true) => Some(Cmd::Show),
        _ => None,
    };
    if cmd.is_some() {
        ui.close();
    }
    cmd
}

impl TracetiumApp {
    /// Edit › Snippet ⏵.
    pub(crate) fn snippet_menu(&mut self, ui: &mut egui::Ui) {
        let refused = save_refusal(self.project.as_ref(), self.active_doc.as_deref());
        let cmd = ui
            .menu_button("Snippet", |ui| menu_items(ui, refused))
            .inner;
        if let Some(c) = cmd.flatten() {
            self.snippet_command(c);
        }
    }

    /// Run a command of the panel, the menus or the command palette.
    pub fn snippet_command(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Save => {
                let doc = self.active_doc.clone();
                match (save_refusal(self.project.as_ref(), doc.as_deref()), doc) {
                    (None, Some(doc)) => {
                        // the folders to choose from
                        self.snippets.refresh();
                        self.snippets.save = Some(SaveWindow::new(doc));
                    }
                    (why, _) => self.snippet_message("not saved", why.unwrap_or_default()),
                }
            }
            Cmd::Show => {
                self.snippets.refresh();
                self.show_panel(Tab::Snippets);
            }
            Cmd::Insert(path) => {
                if let Err(e) = self.insert_snippet(&path) {
                    self.snippet_message("not inserted", &format!("{}: {e}", shown_name(&path)));
                }
            }
            Cmd::Open(path) => match open_refusal(self.project.as_ref()) {
                Some(why) => self.snippet_message("not opened", why),
                None => self.open_document(&path.to_string_lossy()),
            },
            Cmd::OpenFolder(dir) => {
                let line = self.open_folder_message(&dir);
                self.messages.push(line);
            }
            Cmd::Delete(path) => self.snippets.delete = Some(path),
            Cmd::Refresh => self.snippets.refresh(),
            Cmd::ChooseFolder => self.choose_snippets_folder(),
        }
    }

    fn snippet_message(&mut self, what: &str, why: &str) {
        self.messages.push(format!("Snippet {what} – {why}"));
    }

    /// Put the snippet on the clipboard and let the document in front paste it at the cursor.
    fn insert_snippet(&mut self, path: &Path) -> Result<(), String> {
        let kind = Kind::of(path).ok_or("not a sheet or board file")?;
        let doc = self.active_doc.clone();
        if let Some(why) = insert_refusal(self.project.as_ref(), doc.as_deref(), kind) {
            return Err(why.into());
        }
        let (Some(doc), Some(p), Some(ctx)) = (doc, self.project.as_ref(), self.egui_ctx.clone())
        else {
            return Ok(());
        };
        let floating = ctx.memory(|m| {
            let sheet = egui::Id::new(("sstamp", doc.as_str()));
            let board = egui::Id::new(("bstamp", doc.as_str()));
            m.data.get_temp::<crate::SheetStamp>(sheet).is_some()
                || m.data.get_temp::<crate::BoardStamp>(board).is_some()
        });
        if floating {
            return Err("place the copy on the cursor first, or press Esc".into());
        }
        let notes = match file::read(path)? {
            Snippet::Sheet(sheet, images) => {
                // the images of the target are only of interest when the snippet has some
                let there: BTreeSet<String> = if images.is_empty() {
                    BTreeSet::new()
                } else {
                    p.embedded_images(&doc)
                        .into_iter()
                        .map(|i| i.file_name)
                        .collect()
                };
                let (objs, fonts, notes) = file::sheet_clip(*sheet, &images, &there)?;
                self.clipboard.set(objs, None);
                self.clipboard.fonts = fonts;
                let id = egui::Id::new(("sstamp_paste", doc.as_str()));
                ctx.memory_mut(|m| m.data.insert_temp(id, true));
                notes
            }
            Snippet::Board(board, bytes, read) => {
                let Some(Ok(target)) = p.boards.get(&doc) else {
                    return Ok(());
                };
                let (clip, notes) = file::board_clip(*board, &bytes, target.board().stackup())?;
                let notes = read.into_iter().chain(notes).collect::<Vec<_>>();
                self.board_clipboard = clip;
                self.guide_clipboard.clear();
                let id = egui::Id::new(("bpaste_req", doc.as_str()));
                ctx.memory_mut(|m| m.data.insert_temp(id, crate::BoardPasteReq::default()));
                notes
            }
        };
        // a waiting tool would keep the copy from the cursor
        self.tool = None;
        self.activate_tab(&Tab::Document(doc));
        for n in notes {
            self.snippet_message(&shown_name(path), &n);
        }
        ctx.request_repaint();
        Ok(())
    }

    /// The button of the panel: the folder dialog of the system, else the application's own window.
    fn choose_snippets_folder(&mut self) {
        // a folder that is not there yet: the nearest one above it that is
        let start = self
            .snippets
            .folder
            .as_deref()
            .and_then(|f| f.ancestors().find(|a| a.is_dir()))
            .map(Path::to_path_buf);
        let reason = match self.folder_picker {
            Some(pick) => match pick(start.as_deref()) {
                Ok(Some(dir)) => return self.set_snippets_folder(dir),
                Ok(None) => return,
                Err(why) => why,
            },
            None => "this build has none".into(),
        };
        let start = start.unwrap_or_default();
        self.snippets.browse = Some(FolderBrowse::new(&start, &reason));
    }

    /// Show the snippets of `dir` from now on.
    pub fn set_snippets_folder(&mut self, dir: PathBuf) {
        if let Some(Err(e)) = (self.config_dir.as_deref()).map(|c| library::save_folder(c, &dir)) {
            self.snippet_message("folder is not kept for the next start", &e);
        }
        let s = &mut self.snippets;
        s.folder = Some(dir);
        s.listing = None;
        s.selected = None;
        s.shown.clear();
        s.refresh();
    }

    /// Everything of the snippets that is not the panel: its windows and the answers of the reading thread.
    pub(crate) fn snippet_windows(&mut self, ui: &mut egui::Ui) {
        let panel = self.tab_window(&Tab::Snippets).is_some();
        if panel || self.snippets.save.is_some() {
            self.snippets.poll(ui.ctx());
        }
        self.save_snippet_window(ui);
        self.delete_snippet_window(ui);
        if let Some(b) = self.snippets.browse.as_mut() {
            if let Some(answer) = crate::choose_folder_window(ui.ctx(), "snippets_folder", b) {
                self.snippets.browse = None;
                if let Some(dir) = answer {
                    self.set_snippets_folder(dir);
                }
            }
        }
    }

    fn delete_snippet_window(&mut self, ui: &mut egui::Ui) {
        let Some(path) = self.snippets.delete.clone() else {
            return;
        };
        let opened = self
            .open_document_tabs()
            .iter()
            .any(|d| Path::new(d) == path);
        let refused = match self.snippets.recycler {
            None => Some("This window has no recycle bin."),
            Some(_) if opened => Some("Close its document tab first."),
            Some(_) => None,
        };
        let (mut open, mut delete, mut cancel) = (true, false, false);
        let dlg = crate::prompt_window(ui.ctx(), DELETE_TITLE)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                ui.label(format!("Move {} to the recycle bin?", shown_name(&path)));
                ui.weak(path.display().to_string());
                ui.horizontal(|ui| {
                    delete = ui
                        .add_enabled(refused.is_none(), egui::Button::new(DELETE_BUTTON))
                        .on_disabled_hover_text(refused.unwrap_or_default())
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                });
                if let Some(why) = refused {
                    ui.colored_label(ui.visuals().warn_fg_color, why);
                }
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if let (true, Some(recycle)) = (delete, self.snippets.recycler) {
            match recycle(&path) {
                Ok(()) => {
                    self.messages
                        .push(format!("Moved to the recycle bin: {}", path.display()));
                    self.toast = Some(toast::Toast::new(
                        format!("{} moved to the recycle bin", shown_name(&path)),
                        toast::ToastKind::Ok,
                    ));
                }
                Err(e) => self.snippet_message("not deleted", &format!("{}: {e}", path.display())),
            }
            self.snippets.refresh();
        }
        if delete || cancel || !open {
            self.snippets.delete = None;
        }
    }
}

/// The file name of a snippet in messages.
fn shown_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
