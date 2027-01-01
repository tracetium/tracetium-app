//! Projects › Add New to Project / Add Existing to Project (QUEUE Q-012, P-env-0007, P-schematic-0280, P-pcb-0033).
//!
//! * Add New: a blank schematic sheet (`Sheet<n>.SchDoc`) or board (`PCB<n>.PcbDoc`) joins the project in memory only –
//!   modified, not on disk, shown as "(not saved)" in the Projects panel. Its first save writes the file next to the
//!   project file (never over an existing file) and adds a `[DocumentN]` section to the project file. Don't Save in the
//!   close question drops it from the project again.
//! * Add New › Schematic Library / PCB Library (Q-354 D1, PrjPcb projects only): a library holding one bare component
//!   (`Component_1` / `PCBComponent_1`, the reference notes' defaults) is kept as bytes. Until its first save the tab is
//!   a notice with a Save button – nothing on it reads or writes a library file; the first save asks for the name
//!   (Save As) and writes exactly those bytes (never over an existing file).
//! * Add Existing: a document file is added to the project file at once, with its path relative to the project folder
//!   (`..\` outside it, absolute only on another drive). A document already in the project is refused.
use crate::project::{LoadedBoard, OpenProject};
use std::path::{Component, Path, PathBuf};
use tr_model::sch::{DocKind, ProjectDoc};

/// Kinds of document Add New to Project can create.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewDocKind {
    Schematic,
    Pcb,
    /// Q-354 D1: a schematic library (`Schlib<n>.SchLib`) holding [`NEW_SCHLIB_COMPONENT`].
    SchLib,
    /// Q-354 D1: a PCB library (`PcbLib<n>.PcbLib`) holding [`NEW_PCBLIB_FOOTPRINT`].
    PcbLib,
}

/// The component a new schematic library holds (reference notes: a new library opens with `Component_1`).
pub const NEW_SCHLIB_COMPONENT: &str = "Component_1";
/// The footprint a new PCB library holds (reference notes: a new PCB library opens with `PCBComponent_1`).
pub const NEW_PCBLIB_FOOTPRINT: &str = "PCBComponent_1";

impl NewDocKind {
    /// Every kind, in menu order (Q-354 step 4: the libraries join the three Add New menus through this list).
    pub const ALL: [NewDocKind; 4] = [
        NewDocKind::Schematic,
        NewDocKind::Pcb,
        NewDocKind::SchLib,
        NewDocKind::PcbLib,
    ];
    /// Menu label (RefEDA: Add New to Project › Schematic / PCB / Schematic Library / PCB Library).
    pub fn label(self) -> &'static str {
        match self {
            NewDocKind::Schematic => "Schematic",
            NewDocKind::Pcb => "PCB",
            NewDocKind::SchLib => "Schematic Library",
            NewDocKind::PcbLib => "PCB Library",
        }
    }
    fn prefix(self) -> &'static str {
        match self {
            NewDocKind::Schematic => "Sheet",
            NewDocKind::Pcb => "PCB",
            NewDocKind::SchLib => "Schlib",
            NewDocKind::PcbLib => "PcbLib",
        }
    }
    fn extension(self) -> &'static str {
        match self {
            NewDocKind::Schematic => "SchDoc",
            NewDocKind::Pcb => "PcbDoc",
            NewDocKind::SchLib => "SchLib",
            NewDocKind::PcbLib => "PcbLib",
        }
    }
    fn doc_kind(self) -> DocKind {
        match self {
            NewDocKind::Schematic => DocKind::Schematic,
            NewDocKind::Pcb => DocKind::Pcb,
            NewDocKind::SchLib | NewDocKind::PcbLib => DocKind::Library,
        }
    }
}

/// Text shown after a never-saved document in the Projects panel.
pub const NOT_SAVED: &str = "(not saved)";

/// `file` relative to `dir` with `\` separators (RefEDA project paths), `..\` for files outside the folder; the absolute
/// path when the two share no root (another drive).
pub fn relative_doc_path(dir: &Path, file: &Path) -> String {
    let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let d = canon(dir);
    let f = canon(file);
    let dc: Vec<Component> = d.components().collect();
    let fc: Vec<Component> = f.components().collect();
    let common = dc.iter().zip(&fc).take_while(|(a, b)| a == b).count();
    // different roots (another drive / share): no relative path exists
    let rooted = |c: &Component| matches!(c, Component::Prefix(_) | Component::RootDir);
    let shared_root = dc.iter().take(common).filter(|c| rooted(c)).count();
    let roots = dc.iter().filter(|c| rooted(c)).count();
    if common == 0 || shared_root < roots {
        return f.to_string_lossy().to_string();
    }
    let mut parts: Vec<String> = Vec::new();
    for _ in common..dc.len() {
        parts.push("..".to_string());
    }
    for c in &fc[common..] {
        parts.push(c.as_os_str().to_string_lossy().to_string());
    }
    parts.join("\\")
}

impl OpenProject {
    /// A document added by Add New that was never saved.
    pub fn is_new(&self, doc: &str) -> bool {
        self.new_docs.contains_key(doc)
    }

    /// The first free name `<prefix><n>.<ext>` (n = 1, 2, …): not in the project and no such file in the project folder.
    pub fn next_new_name(&self, kind: NewDocKind) -> String {
        let taken = |name: &str| {
            self.project.documents.iter().any(|d| {
                d.path
                    .rsplit(['\\', '/'])
                    .next()
                    .unwrap_or(&d.path)
                    .eq_ignore_ascii_case(name)
            }) || self.dir.join(name).exists()
        };
        (1..)
            .map(|n| format!("{}{n}.{}", kind.prefix(), kind.extension()))
            .find(|n| !taken(n))
            .expect("a free name")
    }

    /// Why Add New of `kind` is not possible in this project (the hover text of the disabled menu entry), None =
    /// allowed (Q-354 D0; menus, scripts and MCP get the same sentence).
    pub fn add_new_refusal(&self, kind: NewDocKind) -> Option<String> {
        if !self.is_kicad() {
            return None;
        }
        self.kicad_add_new_refusal(kind)
    }

    /// Add New to Project: a blank document in memory (modified, not on disk); returns its project path.
    pub fn add_new(&mut self, kind: NewDocKind) -> Result<String, String> {
        if let Some(e) = self.add_new_refusal(kind) {
            return Err(e);
        }
        if self.is_kicad() {
            // a child sheet (Q-354 D2) or the project's board (D3); libraries do not pass the gate
            return match kind {
                NewDocKind::Schematic => self.add_new_kicad_sheet(),
                _ => self.add_new_kicad_board(),
            };
        }
        self.add_new_named(kind, self.next_new_name(kind))
    }

    /// The blank document of [`Self::add_new`] under a name the caller found free (not for a KiCad project).
    pub(crate) fn add_new_named(
        &mut self,
        kind: NewDocKind,
        name: String,
    ) -> Result<String, String> {
        let bytes = match kind {
            NewDocKind::Schematic => tr_io_refeda::blank::blank_schdoc_bytes().map_err(Into::into),
            NewDocKind::Pcb => tr_io_refeda::blank::blank_pcbdoc_bytes().map_err(Into::into),
            NewDocKind::SchLib => tr_io_refeda::schlib::new_schlib_bytes(NEW_SCHLIB_COMPONENT),
            NewDocKind::PcbLib => tr_io_refeda::pcblib::new_pcblib_bytes(NEW_PCBLIB_FOOTPRINT),
        }
        .map_err(|e| format!("New {}: {e}", kind.label()))?;
        match kind {
            // a new library is only its bytes until the first save (D1 b): no editor state exists for it
            NewDocKind::SchLib | NewDocKind::PcbLib => {}
            NewDocKind::Schematic => {
                let sheet = tr_io_refeda::schdoc::read_schdoc_bytes(&name, &bytes)
                    .map_err(|e| format!("New schematic: {e}"))?;
                self.sheets
                    .insert(name.clone(), Ok(tr_edit::SheetEditor::new(sheet)));
            }
            NewDocKind::Pcb => {
                let (board, stats) = tr_io_refeda::pcbdoc::read_pcbdoc_bytes(&name, &bytes)
                    .map_err(|e| format!("New PCB: {e}"))?;
                let scene = tr_render::board::build_scene(&board);
                self.boards.insert(
                    name.clone(),
                    Ok(LoadedBoard {
                        ed: tr_edit::BoardEditor::new(board),
                        scene,
                        scene_rev: 0,
                        modified_pours: Default::default(),
                        cutout_watch: Default::default(),
                        ghost: Vec::new(),
                        ghost_meshes: Vec::new(),
                        cursor_info: Default::default(),
                        route_sizes: Default::default(),
                        stats,
                    }),
                );
            }
        }
        self.loads += 1;
        self.project.documents.push(ProjectDoc {
            path: name.clone(),
            kind: kind.doc_kind(),
        });
        self.new_docs.insert(name.clone(), bytes);
        Ok(name)
    }

    /// First save of a document from Add New: the blank file is created (never over an existing file), the document
    /// is saved into it by the normal saver, then the project file gets its `[DocumentN]` section.
    pub fn save_new(&mut self, doc: &str) -> Result<String, String> {
        self.save_new_replacing(doc, None)
    }

    /// [`Self::save_new`]; with `replace` the project file's entry of that document is renamed to `doc` instead of a
    /// new entry being added (Save As, QUEUE Q-013).
    pub fn save_new_replacing(
        &mut self,
        doc: &str,
        replace: Option<&str>,
    ) -> Result<String, String> {
        if let Some(e) = self.kicad_refusal(Some(doc)) {
            return Err(e);
        }
        let Some(bytes) = self.new_docs.get(doc).cloned() else {
            return Err(format!("{doc} is not a new document"));
        };
        let path = self.resolve(doc);
        create_new_file(&path, &bytes)?;
        self.new_docs.remove(doc);
        // a new library cannot be edited before its first save (D1 c): the created file IS the document
        let library = tr_io_refeda::project::kind_of(doc) == DocKind::Library;
        let saved = if library {
            self.libs.remove(doc);
            self.fplibs.remove(doc);
            Ok(format!("Saved {}", path.display()))
        } else {
            self.save(doc)
        };
        let msg = match saved {
            Ok(m) => m,
            Err(e) => {
                // back to "never saved": the blank file this save created goes again
                let _ = std::fs::remove_file(&path);
                self.new_docs.insert(doc.to_string(), bytes);
                return Err(e);
            }
        };
        match replace {
            None => {
                tr_io_refeda::project::add_document_file(&self.file, doc)
                    .map_err(|e| format!("{msg}; the project file was not updated – {e}"))?;
                Ok(format!("{msg}; added to {}", self.file.display()))
            }
            Some(old) => {
                tr_io_refeda::project::replace_document_file(&self.file, old, doc)
                    .map_err(|e| format!("{msg}; the project file was not updated – {e}"))?;
                Ok(format!(
                    "{msg}; {} now uses it instead of {old}",
                    self.file.display()
                ))
            }
        }
    }

    /// Don't Save for a never-saved document: it leaves the project (nothing was written).
    pub fn discard_new(&mut self, doc: &str) -> bool {
        if self.new_docs.remove(doc).is_none() {
            return false;
        }
        if self.is_kicad() {
            self.discard_new_kicad_sheet(doc);
        }
        self.project.documents.retain(|d| d.path != doc);
        self.sheets.remove(doc);
        self.boards.remove(doc);
        self.views.remove(doc);
        self.selection.remove(doc);
        self.board_selection.remove(doc);
        self.layers.remove(doc);
        self.libs.remove(doc);
        self.fplibs.remove(doc);
        self.lib_pick.remove(doc);
        self.lib_filter.remove(doc);
        self.lib_delete_pending.remove(doc);
        if let Some(k) = self.kicad.as_mut() {
            k.boards.remove(doc);
            k.lock_seen.remove(doc);
        }
        true
    }

    /// Add Existing to Project: the file joins the project file at once (path relative to the project folder).
    pub fn add_existing(&mut self, file: &Path) -> Result<String, String> {
        if self.is_kicad() {
            return Err(
                "Adding documents to a KiCad project comes in a later build – the project file is unchanged"
                    .to_string(),
            );
        }
        if crate::kicad::is_kicad_file(file) {
            return Err(format!(
                "{} is a KiCad file – open it with File › Open Project… instead",
                file.display()
            ));
        }
        if !file.is_file() {
            return Err(format!("{} is not a file", file.display()));
        }
        let name = file
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if name.to_ascii_lowercase().ends_with(".prjpcb") {
            return Err(format!("{name} is a project, not a document"));
        }
        let canon = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let want = canon(file);
        if let Some(d) = self
            .project
            .documents
            .iter()
            .find(|d| canon(&self.resolve(&d.path)) == want)
        {
            return Err(format!("{} is already in the project", d.path));
        }
        let rel = relative_doc_path(&self.dir, file);
        tr_io_refeda::project::add_document_file(&self.file, &rel)?;
        self.loads += 1;
        self.project.documents.push(ProjectDoc {
            kind: tr_io_refeda::project::kind_of(&rel),
            path: rel.clone(),
        });
        Ok(rel)
    }
}

/// One menu entry per kind Add New can create (Q-354 D0, shared by File › New, Project › Add New to Project and the
/// project's right-click menu): a kind the project refuses is disabled with the reason as hover text (`None`: no
/// project is open). Returns the clicked kind.
pub fn add_new_items(ui: &mut egui::Ui, p: Option<&OpenProject>) -> Option<NewDocKind> {
    let mut picked = None;
    for k in NewDocKind::ALL {
        let why = match p {
            None => Some("Open or create a project first".to_string()),
            Some(p) => p.add_new_refusal(k),
        };
        let r = ui.add_enabled(why.is_none(), egui::Button::new(k.label()));
        let r = match why {
            Some(w) => r.on_disabled_hover_text(w),
            None => r,
        };
        if r.clicked() {
            picked = Some(k);
        }
    }
    picked
}

/// Write `bytes` into a file that must not exist yet (the first save of a document from Add New): an existing file
/// is never overwritten.
pub(crate) fn create_new_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => format!(
                "Not saved – {} already exists (an existing file is never overwritten)",
                path.display()
            ),
            _ => format!("Not saved – {}: {e}", path.display()),
        })?;
    f.write_all(bytes)
        .map_err(|e| format!("Not saved – {}: {e}", path.display()))
}

/// The tab of a never-saved library (Q-354 D1 c): what it holds and how to give it a file; true = Save was clicked.
pub fn new_library_tab(ui: &mut egui::Ui, doc: &str) -> bool {
    let file = doc.rsplit(['\\', '/']).next().unwrap_or(doc);
    let item = if file.to_ascii_lowercase().ends_with(".pcblib") {
        NEW_PCBLIB_FOOTPRINT
    } else {
        NEW_SCHLIB_COMPONENT
    };
    ui.add_space(8.0);
    ui.label(format!("{file} {NOT_SAVED} – it holds {item}."));
    ui.label("File › Save gives it a name; components are edited after that.");
    ui.add_space(4.0);
    ui.button("Save…")
        .on_hover_text("Choose the file name of the new library")
        .clicked()
}

/// State of the open Add Existing to Project window.
#[derive(Debug, Clone, Default)]
pub struct AddExisting {
    pub path: String,
    pub error: Option<String>,
}

/// Paths typed into the Add Existing window: quotes / blanks around them removed; relative = to the project folder.
pub fn existing_input(dir: &Path, text: &str) -> Option<PathBuf> {
    let t = crate::open_input::clean_input(text)?;
    let p = PathBuf::from(t);
    Some(if p.is_absolute() { p } else { dir.join(p) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_inside_and_outside_the_project_folder() {
        let base = std::env::temp_dir().join(format!("tr_reldoc_{}", std::process::id()));
        let prj = base.join("prj");
        let sub = prj.join("Sub");
        let other = base.join("other");
        for d in [&sub, &other] {
            std::fs::create_dir_all(d).unwrap();
        }
        for f in [
            sub.join("A.SchDoc"),
            other.join("B.SchDoc"),
            prj.join("C.PcbDoc"),
        ] {
            std::fs::write(f, b"x").unwrap();
        }
        assert_eq!(relative_doc_path(&prj, &prj.join("C.PcbDoc")), "C.PcbDoc");
        assert_eq!(
            relative_doc_path(&prj, &sub.join("A.SchDoc")),
            "Sub\\A.SchDoc"
        );
        assert_eq!(
            relative_doc_path(&prj, &other.join("B.SchDoc")),
            "..\\other\\B.SchDoc"
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
