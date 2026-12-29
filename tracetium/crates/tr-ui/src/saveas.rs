//! File › Save As… / Save Copy As… (QUEUE Q-013, P-env-0175).
//!
//! * Save As writes the document to a new file; the new copy replaces the source in the project (the source file stays
//!   on disk) and the open document continues as the copy. The project file's `DocumentPath` is changed at once:
//!   relative inside the project folder tree, absolute elsewhere. A never-saved document (Add New) is added to the
//!   project file under the chosen name – its first File › Save asks for the name through this window.
//! * Save Copy As writes a copy of the current content; the project and the open document stay unchanged.
//!
//! An existing file is never overwritten (the window says so and Save stays disabled); the extension must match the
//! document kind (.SchDoc / .PcbDoc; a sheet or board of a KiCad project: .kicad_sch / .kicad_pcb – Save Copy As only,
//! see `kicad.rs`).
use crate::project::OpenProject;
use std::path::{Component, Path, PathBuf};

/// Which of the two commands the window runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveMode {
    SaveAs,
    Copy,
}

impl SaveMode {
    /// Window title (= the menu entry without the ellipsis).
    pub fn title(self) -> &'static str {
        match self {
            SaveMode::SaveAs => "Save As",
            SaveMode::Copy => "Save Copy As",
        }
    }
}

/// State of the open Save As / Save Copy As window.
#[derive(Debug, Clone)]
pub struct SaveAsWindow {
    pub doc: String,
    pub mode: SaveMode,
    pub path: String,
    pub error: Option<String>,
    /// Browse… without a system save dialog (QUEUE Q-031): the app's own Choose Folder window; the file name stays.
    pub browse: Option<crate::newproject::FolderBrowse>,
}

/// The document's file extension required for a Save As target (None = the command is not offered for it).
pub fn doc_extension(doc: &str) -> Option<&'static str> {
    let l = doc.to_ascii_lowercase();
    if crate::project::lib_component_key(doc).is_some()
        || crate::project::footprint_key(doc).is_some()
    {
        None
    } else if l.ends_with(".schdoc") {
        Some("SchDoc")
    } else if l.ends_with(".pcbdoc") {
        Some("PcbDoc")
    } else if l.ends_with(".kicad_sch") {
        // a KiCad document keeps its format (Q-094): a copy of a sheet is a sheet file again
        Some("kicad_sch")
    } else if l.ends_with(".kicad_pcb") {
        Some("kicad_pcb")
    } else {
        None
    }
}

/// The extension of a library document file (`SchLib` / `PcbLib`), None for every other document.
fn library_extension(doc: &str) -> Option<&'static str> {
    let l = doc.to_ascii_lowercase();
    if l.ends_with(".schlib") {
        Some("SchLib")
    } else if l.ends_with(".pcblib") {
        Some("PcbLib")
    } else {
        None
    }
}

/// [`doc_extension`] in project `p`: a never-saved library (Add New, Q-354 D1 d) gets its name through Save As too; a
/// saved library keeps the refusal.
pub fn save_as_extension(p: &OpenProject, doc: &str) -> Option<&'static str> {
    doc_extension(doc).or_else(|| library_extension(doc).filter(|_| p.is_new(doc)))
}

/// A path without the Windows verbatim prefix that `canonicalize` adds (`\\?\C:\x` → `C:\x`, `\\?\UNC\s\x` →
/// `\\s\x`): the project file and the window show the path a user types (CI desktop run 43576976250).
pub fn plain_path(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(r) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{r}"))
    } else if let Some(r) = s.strip_prefix(r"\\?\") {
        PathBuf::from(r)
    } else {
        p
    }
}

/// Project path of a file: relative (with `\`) when it lies in the project folder or below, else the absolute path.
pub fn project_doc_path(dir: &Path, file: &Path) -> String {
    let abs = |p: &Path| {
        let p = std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
        // the folder exists (the file may not yet): canonical folder + file name
        match (p.parent(), p.file_name()) {
            (Some(d), Some(n)) => std::fs::canonicalize(d)
                .map(|d| plain_path(d).join(n))
                .unwrap_or(p.clone()),
            _ => p,
        }
    };
    let d = std::fs::canonicalize(dir)
        .map(plain_path)
        .unwrap_or_else(|_| dir.to_path_buf());
    let f = abs(file);
    match f.strip_prefix(&d) {
        Ok(rel) if rel.components().all(|c| matches!(c, Component::Normal(_))) => rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join("\\"),
        _ => f.to_string_lossy().to_string(),
    }
}

impl SaveAsWindow {
    /// The window for `doc`, the path field filled with the document's file (a never-saved one: the project folder +
    /// its default name).
    pub fn new(p: &OpenProject, doc: &str, mode: SaveMode) -> SaveAsWindow {
        SaveAsWindow {
            doc: doc.to_string(),
            mode,
            // absolute: a project opened by a relative path would otherwise show a path the field resolves again
            path: std::path::absolute(p.resolve(doc))
                .unwrap_or_else(|_| p.resolve(doc))
                .to_string_lossy()
                .to_string(),
            error: None,
            browse: None,
        }
    }

    /// The file name part of the path field (the document's own name when the field has none).
    pub fn file_name(&self) -> String {
        crate::open_input::clean_input(&self.path)
            .and_then(|t| {
                Path::new(&t)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
            })
            .unwrap_or_else(|| {
                self.doc
                    .rsplit(['\\', '/'])
                    .next()
                    .unwrap_or(&self.doc)
                    .to_string()
            })
    }

    /// Browse… › Choose Folder › Select Folder: the chosen folder + the file name of the field.
    pub fn set_folder(&mut self, dir: &Path) {
        self.path = dir.join(self.file_name()).to_string_lossy().to_string();
        self.error = None;
    }

    /// Browse… › the system save dialog chose `file`: the path field takes it, with the document's extension added
    /// when the dialog returned a name without it.
    pub fn set_picked(&mut self, file: &Path) {
        // the window opens for a library only while it is new (save_as_extension)
        let ext = doc_extension(&self.doc).or_else(|| library_extension(&self.doc));
        let has = |e: &str| {
            file.extension()
                .is_some_and(|x| x.to_string_lossy().eq_ignore_ascii_case(e))
        };
        let f = match ext {
            Some(e) if !has(e) => {
                let mut name = file.as_os_str().to_os_string();
                name.push(format!(".{e}"));
                PathBuf::from(name)
            }
            _ => file.to_path_buf(),
        };
        self.path = f.to_string_lossy().to_string();
        self.error = None;
    }

    /// The target file (relative input = inside the project folder).
    pub fn target(&self, p: &OpenProject) -> Option<PathBuf> {
        let t = crate::open_input::clean_input(&self.path)?;
        let t = PathBuf::from(t);
        let t = if t.is_absolute() { t } else { p.dir.join(t) };
        Some(std::path::absolute(&t).unwrap_or(t))
    }

    /// Why Save is not possible right now (shown in the window), None = ready.
    pub fn problem(&self, p: &OpenProject) -> Option<String> {
        problem(p, &self.doc, self.target(p).as_deref())
    }
}

fn problem(p: &OpenProject, doc: &str, target: Option<&Path>) -> Option<String> {
    let Some(ext) = save_as_extension(p, doc) else {
        return Some(format!("{doc} cannot be saved under another name"));
    };
    let Some(t) = target else {
        return Some("Type the new file's path".to_string());
    };
    let ok_ext = t
        .extension()
        .is_some_and(|e| e.to_string_lossy().eq_ignore_ascii_case(ext));
    if !ok_ext {
        return Some(format!("The file name must end in .{ext}"));
    }
    if t.file_stem()
        .is_none_or(|s| s.to_string_lossy().trim().is_empty())
    {
        return Some("Type a file name".to_string());
    }
    if t.exists() {
        return Some(format!(
            "{} already exists – an existing file is never overwritten",
            t.display()
        ));
    }
    if !t.parent().is_some_and(Path::is_dir) {
        return Some(format!(
            "The folder {} does not exist",
            t.parent()
                .map(|d| d.display().to_string())
                .unwrap_or_default()
        ));
    }
    None
}

impl OpenProject {
    /// The template bytes a copy of `doc` starts from: the blank bytes of a never-saved document, else its file.
    fn template_bytes(&self, doc: &str) -> Result<Vec<u8>, String> {
        if let Some(b) = self.new_docs.get(doc) {
            return Ok(b.clone());
        }
        let path = self.resolve(doc);
        std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Save Copy As: the current content of `doc` into a new file; the project and the open document are unchanged.
    pub fn save_copy_as(&mut self, doc: &str, target: &Path) -> Result<String, String> {
        if self.is_kicad() && crate::kicad::is_kicad_document(doc) {
            if let Some(e) = problem(self, doc, Some(target)) {
                return Err(e);
            }
            return self.save_kicad_copy(doc, target);
        }
        if let Some(e) = self.kicad_refusal(Some(doc)) {
            return Err(e);
        }
        if let Some(e) = problem(self, doc, Some(target)) {
            return Err(e);
        }
        let template = self.template_bytes(doc)?;
        let mut notes = String::new();
        let written = if self.is_new(doc) && library_extension(doc).is_some() {
            // a never-saved library is exactly its bytes (D1 d)
            create_new(target, &template)?;
            Ok(())
        } else if self.boards.contains_key(doc) {
            let Some(Ok(lb)) = self.boards.get(doc) else {
                return Err(format!("{doc} is not open as a board"));
            };
            // the file form first: a refused board leaves no file at the destination
            let form =
                crate::polyops::file_form(&lb.ed.board).map_err(|e| format!("Not saved – {e}"))?;
            create_new(target, &template)?;
            tr_io_refeda::pcbwrite::write_pcbdoc(
                form.as_ref().unwrap_or(&lb.ed.board),
                &template,
                target,
            )
            .map(|st| notes = st.notes_text())
            .map_err(|e| e.to_string())
        } else {
            let Some(Ok(ed)) = self.sheets.get(doc) else {
                return Err(format!("{doc} is not open as a schematic"));
            };
            create_new(target, &template)?;
            tr_io_refeda::schdoc::write_schdoc(&ed.sheet, Some(&template), target)
                .map_err(|e| e.to_string())
        };
        if let Err(e) = written {
            let _ = std::fs::remove_file(target);
            return Err(format!("Not saved – {}: {e}", target.display()));
        }
        Ok(format!(
            "Saved a copy of {doc} as {} (the project still uses {doc}){notes}",
            target.display()
        ))
    }

    /// Save As: `doc` is written to `target` and continues as that file; the project file's entry follows (added for a
    /// never-saved document). Returns (the document's new project path, message).
    pub fn save_as(&mut self, doc: &str, target: &Path) -> Result<(String, String), String> {
        if let Some(e) = self.kicad_save_as_refusal(doc) {
            return Err(e);
        }
        if let Some(e) = self.kicad_refusal(Some(doc)) {
            return Err(e);
        }
        if let Some(e) = problem(self, doc, Some(target)) {
            return Err(e);
        }
        let key = project_doc_path(&self.dir, target);
        if key != doc
            && self
                .project
                .documents
                .iter()
                .any(|d| d.path.eq_ignore_ascii_case(&key))
        {
            return Err(format!("{key} is already in the project"));
        }
        let was_new = self.new_docs.contains_key(doc);
        let template = self.template_bytes(doc)?;
        // the document continues under its new name as a not-yet-written copy; the first-save path writes it
        self.rekey(doc, &key);
        self.new_docs.remove(&key);
        self.new_docs.insert(key.clone(), template.clone());
        let replace = if was_new { None } else { Some(doc) };
        match self.save_new_replacing(&key, replace) {
            Ok(m) => {
                if let Some(Ok(lb)) = self.boards.get_mut(&key) {
                    lb.stats.repaired_by_save = false;
                }
                Ok((key, m))
            }
            Err(e) => {
                // back to the state before: same name, same "never saved" flag
                self.new_docs.remove(&key);
                self.rekey(&key, doc);
                if was_new {
                    self.new_docs.insert(doc.to_string(), template);
                }
                Err(e)
            }
        }
    }

    /// Move every per-document state from `old` to `new` (Save As).
    pub fn rekey(&mut self, old: &str, new: &str) {
        if old == new {
            return;
        }
        fn mv<V>(m: &mut std::collections::HashMap<String, V>, old: &str, new: &str) {
            if let Some(v) = m.remove(old) {
                m.insert(new.to_string(), v);
            }
        }
        mv(&mut self.sheets, old, new);
        mv(&mut self.selection, old, new);
        mv(&mut self.boards, old, new);
        mv(&mut self.views, old, new);
        mv(&mut self.layers, old, new);
        mv(&mut self.board_selection, old, new);
        mv(&mut self.board_dim_selection, old, new);
        mv(&mut self.view3d, old, new);
        mv(&mut self.new_docs, old, new);
        mv(&mut self.libs, old, new);
        mv(&mut self.fplibs, old, new);
        mv(&mut self.lib_pick, old, new);
        mv(&mut self.lib_filter, old, new);
        mv(&mut self.lib_delete_pending, old, new);
        // the model carries the file name too (title block `=DocumentName`, MCP get_board, ODB++ job name, Q-362)
        // project keys use `\` inside the project and may be absolute paths outside it – on every OS
        let file = new.rsplit(['\\', '/']).next().unwrap_or(new).to_string();
        if let Some(Ok(ed)) = self.sheets.get_mut(new) {
            ed.set_file_name(&file);
        }
        if let Some(Ok(lb)) = self.boards.get_mut(new) {
            lb.ed.set_name(&file);
        }
        for d in self.project.documents.iter_mut().filter(|d| d.path == old) {
            d.path = new.to_string();
            d.kind = tr_io_refeda::project::kind_of(new);
        }
    }
}

pub(crate) fn create_new(target: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(target)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => format!(
                "Not saved – {} already exists (an existing file is never overwritten)",
                target.display()
            ),
            _ => format!("Not saved – {}: {e}", target.display()),
        })?;
    f.write_all(bytes)
        .map_err(|e| format!("Not saved – {}: {e}", target.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_paths_relative_inside_absolute_outside() {
        let base = std::env::temp_dir().join(format!("tr_saveas_paths_{}", std::process::id()));
        let prj = base.join("prj");
        std::fs::create_dir_all(prj.join("Sub")).unwrap();
        std::fs::create_dir_all(base.join("other")).unwrap();
        assert_eq!(project_doc_path(&prj, &prj.join("A.SchDoc")), "A.SchDoc");
        assert_eq!(
            project_doc_path(&prj, &prj.join("Sub").join("B.SchDoc")),
            "Sub\\B.SchDoc"
        );
        let out = project_doc_path(&prj, &base.join("other").join("C.SchDoc"));
        assert!(Path::new(&out).is_absolute(), "{out}");
        assert!(out.ends_with("C.SchDoc"));
        let _ = std::fs::remove_dir_all(&base);
    }
}
