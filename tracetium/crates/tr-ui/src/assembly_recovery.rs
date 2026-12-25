//! Auto save and recovery of multi-board assemblies (QUEUE Q-262), beside [`crate::autosave`], which does the same
//! for the documents of a board project.
//!
//! * At the interval of Tools › Preferences… › Auto Save every modified open assembly is written as a copy
//!   `<folder of the assembly>/.tracetium-recovery/<name>.TrMbd` (temporary file, then rename) – never over the
//!   user's file, and only when it changed since the copy before. No board project has to be open.
//! * The copy goes when the assembly is saved, is back at its saved state, is closed, or the program ends normally. A
//!   copy left behind therefore means that the program ended without that. No list file is kept: the copy names its
//!   assembly by its own name and folder, so a board project in the same folder and its `recovery.json` stay apart.
//! * Opening an assembly that has a copy offers it in the Recover Documents window. Restore keeps the replaced file as
//!   `<name>.TrMbd.before-restore` in the recovery folder, puts the copy in place and reads the tab again; Discard
//!   deletes the copy; Later keeps it for the next opening. A kept copy (also one that cannot be read) is never
//!   written over: before this session's first copy it is renamed to `<name>.TrMbd.kept` (then `.kept-2`, …) and
//!   Messages say so. A copy that says the same as the file is deleted without a
//!   question; one that cannot be read is kept and named in Messages.

use crate::assembly_doc::AssemblyDoc;
use crate::TracetiumApp;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tr_model::assembly::Assembly;

/// The copy of an assembly found when it was opened, waiting for the answer in Recover Documents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    /// The key of the open assembly (its absolute path).
    pub key: String,
    pub copy: PathBuf,
    /// When the copy was written (seconds since 1970, UTC).
    pub saved_unix: u64,
}

impl Offer {
    /// The file name of the assembly as the window lists it.
    pub fn name(&self) -> String {
        name_of(Path::new(&self.key))
    }
}

/// Auto-save state of the open assemblies.
#[derive(Debug, Default)]
pub struct State {
    /// Revision of each assembly its copy of this session holds.
    copies: BTreeMap<String, u64>,
    /// Assemblies whose copy could not be written, with the reason (one Messages line per reason, not per round).
    refused: BTreeMap<String, String>,
    /// Time (egui input time, s) of the last round.
    last: Option<f64>,
    /// Copies of an earlier session that wait for an answer.
    pub offers: Vec<Offer>,
}

fn name_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// Where the copy of the assembly file `path` goes.
pub fn copy_path(path: &Path) -> PathBuf {
    crate::autosave::folder_of(path).join(name_of(path))
}

/// Writes `text` to `target` through a temporary file beside it.
fn write_through(target: &Path, text: &[u8]) -> Result<(), String> {
    let mut tmp = target.as_os_str().to_os_string();
    tmp.push(".autosave.tmp");
    let tmp = PathBuf::from(tmp);
    if let Some(d) = target.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    std::fs::write(&tmp, text)
        .and_then(|()| std::fs::rename(&tmp, target))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("{}: {e}", target.display())
        })
}

/// Moves a copy that this session did not write out of the way, to the first free `<copy>.kept`, `.kept-2`, ….
/// Returns the new name.
fn keep_aside(copy: &Path) -> Result<PathBuf, String> {
    let mut n = 1u32;
    let kept = loop {
        let mut name = copy.as_os_str().to_os_string();
        name.push(".kept");
        if n > 1 {
            name.push(format!("-{n}"));
        }
        let name = PathBuf::from(name);
        if std::fs::symlink_metadata(&name).is_err() {
            break name;
        }
        n += 1;
    };
    std::fs::rename(copy, &kept).map_err(|e| format!("{}: {e}", copy.display()))?;
    Ok(kept)
}

/// Deletes the copy of the assembly file `path`, and the recovery folder when nothing else is in it.
fn remove_copy(path: &Path) {
    let _ = std::fs::remove_file(copy_path(path));
    let _ = std::fs::remove_dir(crate::autosave::folder_of(path));
}

/// Puts `copy` in place of the assembly file `path`; the replaced file is kept. Returns where.
fn restore(path: &Path, copy: &Path) -> Result<PathBuf, String> {
    let bytes = std::fs::read(copy).map_err(|e| format!("{}: {e}", copy.display()))?;
    Assembly::from_bytes(&bytes).map_err(|e| format!("{}: {e}", copy.display()))?;
    let mut backup = copy.as_os_str().to_os_string();
    backup.push(".before-restore");
    let backup = PathBuf::from(backup);
    std::fs::copy(path, &backup).map_err(|e| format!("{}: {e}", backup.display()))?;
    // a link to the assembly stays a link, as File › Save leaves it
    let file = std::fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
    write_through(&file, &bytes)?;
    let _ = std::fs::remove_file(copy);
    Ok(backup)
}

impl TracetiumApp {
    /// Called when the assembly `key` was read from its file: a copy left by an earlier session is offered.
    pub(crate) fn assembly_copy_offer(&mut self, key: &str) {
        let path = Path::new(key);
        let copy = copy_path(path);
        self.autosave.assemblies.offers.retain(|o| o.key != key);
        if self.autosave.assemblies.copies.remove(key).is_some() {
            // closed and opened again in this session: the copy was answered by closing
            remove_copy(path);
            return;
        }
        if !copy.is_file() {
            return;
        }
        let read = std::fs::read(&copy)
            .map_err(|e| e.to_string())
            .and_then(|b| Assembly::from_bytes(&b).map_err(|e| e.to_string()));
        match read {
            Err(e) => self.messages.push(format!(
                "[Warning] The auto-saved copy {} cannot be read and is not offered: {e}",
                copy.display()
            )),
            Ok(asm)
                if self
                    .assembly_docs
                    .get(key)
                    .is_some_and(|d| *d.assembly() == asm) =>
            {
                remove_copy(path)
            }
            Ok(_) => {
                let saved_unix = std::fs::metadata(&copy)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs());
                self.autosave.assemblies.offers.push(Offer {
                    key: key.to_string(),
                    copy,
                    saved_unix,
                });
            }
        }
    }

    /// Drops the copies this session wrote (the program ends normally). Unanswered copies of an earlier session stay.
    pub(crate) fn assembly_copies_clear(&mut self) {
        for key in std::mem::take(&mut self.autosave.assemblies.copies).keys() {
            remove_copy(Path::new(key));
        }
    }

    /// Once per frame: drops the copies of assemblies that are saved or closed and starts a new round when the
    /// interval passed.
    pub(crate) fn assembly_autosave_tick(&mut self, ctx: &egui::Context) {
        let docs = &self.assembly_docs;
        let state = &mut self.autosave.assemblies;
        let dirty = |k: &str| docs.get(k).is_some_and(AssemblyDoc::is_dirty);
        state.copies.retain(|k, _| {
            let keep = dirty(k);
            if !keep {
                remove_copy(Path::new(k));
            }
            keep
        });
        state.refused.retain(|k, _| dirty(k));
        // the copy of a closed assembly waits for the next opening
        state.offers.retain(|o| docs.contains_key(&o.key));
        if !self.autosave.prefs.autosave || self.autosave.suspended || docs.is_empty() {
            state.last = None;
            return;
        }
        let now = ctx.input(|i| i.time);
        let last = *state.last.get_or_insert(now);
        let left = self.autosave.prefs.autosave_minutes * 60.0 - (now - last);
        if left > 0.0 {
            // wake up in time for the next round even when nothing else repaints
            if docs.values().any(AssemblyDoc::is_dirty) {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(left.max(0.05)));
            }
            return;
        }
        state.last = Some(now);
        let mut written = Vec::new();
        for (key, doc) in docs.iter().filter(|(_, d)| d.is_dirty()) {
            let revision = doc.ed.revision();
            // a copy waiting for its answer is not written over
            if state.copies.get(key) == Some(&revision)
                || state.offers.iter().any(|o| o.key == *key)
            {
                continue;
            }
            let copy = copy_path(&doc.path);
            // a copy of an earlier session that the user kept, or that could not be read
            let kept = if !state.copies.contains_key(key) && copy.exists() {
                keep_aside(&copy).map(Some)
            } else {
                Ok(None)
            };
            if let Ok(Some(kept)) = &kept {
                self.messages.push(format!(
                    "The earlier auto-saved copy of {} is kept as {}",
                    doc.file_name(),
                    kept.display()
                ));
            }
            let text = doc.assembly().to_text().map_err(|e| e.to_string());
            let done = kept
                .and(text)
                .and_then(|t| write_through(&copy, t.as_bytes()));
            match done {
                Ok(()) => {
                    state.refused.remove(key);
                    state.copies.insert(key.clone(), revision);
                    written.push(doc.file_name());
                }
                Err(e) => {
                    if state.refused.get(key) != Some(&e) {
                        self.messages
                            .push(format!("Auto save of {} failed: {e}", doc.file_name()));
                    }
                    state.refused.insert(key.clone(), e);
                }
            }
        }
        if !written.is_empty() {
            self.messages.push(format!(
                "Auto-saved {} ({})",
                if written.len() == 1 {
                    "1 assembly".to_string()
                } else {
                    format!("{} assemblies", written.len())
                },
                written.join(", ")
            ));
        }
    }

    /// Restore / Discard of the assemblies listed in the Recover Documents window.
    pub(crate) fn assembly_recover_apply(&mut self, put_back: bool) {
        for o in std::mem::take(&mut self.autosave.assemblies.offers) {
            let (name, path) = (o.name(), PathBuf::from(&o.key));
            if !put_back {
                remove_copy(&path);
                self.messages
                    .push(format!("Discarded the auto-saved copy of {name}"));
                continue;
            }
            if self.assembly_docs.get(&o.key).is_some_and(|d| d.is_dirty()) {
                self.messages.push(format!(
                    "Not restored – {name} was changed since it was opened. Save it or undo the changes, close it and open it again; the auto-saved copy is kept"
                ));
                continue;
            }
            let done = restore(&path, &o.copy)
                .and_then(|backup| AssemblyDoc::open(&path).map(|d| (backup, d)));
            self.messages.push(match done {
                Ok((backup, doc)) => {
                    self.assembly_docs.insert(o.key, doc);
                    format!(
                        "Restored {name} from the auto-saved copy (the file it replaced is kept as {})",
                        backup.display()
                    )
                }
                Err(e) => format!("Not restored – {name}: {e}"),
            });
        }
    }
}
