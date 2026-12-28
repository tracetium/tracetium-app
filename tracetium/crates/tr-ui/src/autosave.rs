//! Auto save and recovery (QUEUE Q-072, M1 step 16).
//!
//! * Every [`AutoSave::interval_minutes`] (2 by default; Tools › Preferences… › Auto Save, off there too) the modified
//!   schematic and board documents of the open project are written as copies into the folder [`FOLDER`] beside the
//!   project file – never over the user's files. The copies are written on a worker thread by the same writers as
//!   File › Save (template = the document's file on disk), each through a temporary file and a rename; the folder's
//!   `recovery.json` lists them.
//! * A document saved or closed by the user, the project closed or the program ended normally drops its copies. A
//!   copy left behind therefore means the program ended without that (crash, kill, power loss).
//! * When a project with copies is opened, the Recover Documents window offers them: Restore puts each copy in place
//!   of its document (the file it replaces is kept as `<name>.before-restore` in the recovery folder) and reloads it,
//!   Discard deletes the copies, Later keeps them for the next opening.
//!
//! Never-saved documents (Add New, no file yet) and library documents are not auto-saved. Multi-board assemblies have
//! copies of their own ([`crate::assembly_recovery`]) and share the Recover Documents window.
//!
//! A sheet or board of a KiCad project (Q-094) is copied as the text File › Save would write (the file's own text
//! with the edits patched in, made on the UI thread – the worker only writes it); Restore puts that text in place
//! after reading it back as a file of its kind, and waits while the other program holds the document.

use crate::TracetiumApp;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Recovery folder name (beside the project file).
pub const FOLDER: &str = ".tracetium-recovery";
/// List of the copies in the recovery folder.
pub const MANIFEST: &str = "recovery.json";
/// Preferences file in the per-user config folder.
pub const PREFS_FILE: &str = "preferences.json";

/// One auto-saved copy.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    /// Project document key (as in the project file).
    pub doc: String,
    /// File name of the copy inside the recovery folder.
    pub file: String,
    /// When it was written (seconds since 1970, UTC).
    pub saved_unix: u64,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Manifest {
    #[serde(default)]
    pub version: u32,
    /// Project file name the copies belong to.
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub entries: Vec<Entry>,
}

/// System preferences kept in [`PREFS_FILE`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub autosave: bool,
    pub autosave_minutes: f64,
    /// Harness libraries in use (`.TrHlib` paths, QUEUE Q-216 ph3), in the order the user gave: the first one wins
    /// when two hold the same MPN.
    pub harness_libraries: Vec<String>,
    /// Component parameters searched for a board connector's MPN, in this order (Q-216 spec §5.4).
    pub connector_mpn_params: Vec<String>,
    /// Schematic › General › Alpha Numeric Suffix (QUEUE Q-032): how a multi-part component's designator shows its
    /// part on the sheet – `U1A`, `U1.1` or `U1:1`. Stored here only, never in a SchDoc (as measured in RefEDA).
    pub part_suffix: tr_model::sch::PartSuffixStyle,
    /// Edit › Reset Designators on Paste (QUEUE Q-341): pasted schematic parts get `<prefix>?`. Default off: a pasted
    /// copy keeps its designator as before (the installed check kicad_paste relies on it, plan gate A0).
    pub reset_designators_on_paste: bool,
    /// Tools › Cross Select Mode (QUEUE Q-233, [`crate::cross_select`]).
    pub cross_select: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            autosave: true,
            autosave_minutes: 2.0,
            harness_libraries: Vec::new(),
            connector_mpn_params: tr_model::harness_lookup::DEFAULT_MPN_PARAMS
                .iter()
                .map(|s| s.to_string())
                .collect(),
            part_suffix: Default::default(),
            reset_designators_on_paste: false,
            cross_select: false,
        }
    }
}

/// Smallest / largest interval the preference accepts (minutes).
pub const MIN_MINUTES: f64 = 0.05;
pub const MAX_MINUTES: f64 = 120.0;

impl Prefs {
    /// Read the file; defaults when it is missing or broken; an out-of-range interval becomes 2 minutes.
    pub fn load(dir: Option<&Path>) -> Prefs {
        let mut p: Prefs = dir
            .and_then(|d| std::fs::read_to_string(d.join(PREFS_FILE)).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        if !(MIN_MINUTES..=MAX_MINUTES).contains(&p.autosave_minutes) {
            p.autosave_minutes = 2.0;
        }
        p
    }
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        let t = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("Preferences not saved ({}): {e}", dir.display()))?;
        std::fs::write(dir.join(PREFS_FILE), t).map_err(|e| {
            format!(
                "Preferences not saved ({}): {e}",
                dir.join(PREFS_FILE).display()
            )
        })
    }
}

/// What a worker thread writes: one document copy.
enum Item {
    Board(Box<tr_model::Board>),
    Sheet(tr_model::sch::Sheet),
    /// A document of a text format (a sheet or board of a KiCad project): the text File › Save would write.
    Text(String),
}

struct Job {
    doc: String,
    source: PathBuf,
    target: PathBuf,
    item: Item,
}

/// Result of one copy: (doc, file name, error).
type Done = (String, String, Option<String>);

/// Auto-save state of the app.
#[derive(Default)]
pub struct AutoSave {
    pub prefs: Prefs,
    /// Prefs as last written (the file is rewritten when they change).
    stored: Option<Prefs>,
    /// Time (egui input time, s) of the last round.
    last: Option<f64>,
    /// A round running on the worker thread.
    rx: Option<std::sync::mpsc::Receiver<Vec<Done>>>,
    /// Folder + entries of the open project's copies.
    pub manifest: Manifest,
    pub dir: Option<PathBuf>,
    /// Copies of an earlier session not answered yet in the Recover window (Later): kept in the manifest.
    pub kept: Vec<Entry>,
    /// Not stored: no rounds in this process (installed-app scripts that do not test auto save).
    pub suspended: bool,
    /// Documents whose copy could not be made in the last round, with the reason (an edit the KiCad writer cannot
    /// express yet): the Messages line is written once per reason, not once per round.
    refused: BTreeMap<String, String>,
    /// The copies of the open multi-board assemblies (no board project has to be open).
    pub assemblies: crate::assembly_recovery::State,
}

/// State of the Recover Documents window.
#[derive(Debug, Clone)]
pub struct RecoverDialog {
    pub dir: PathBuf,
    pub entries: Vec<Entry>,
}

/// File name of the copy of `doc` (sub-folders flattened).
pub fn copy_name(doc: &str) -> String {
    doc.replace(['/', '\\'], "__")
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The recovery folder of a project file.
pub fn folder_of(project_file: &Path) -> PathBuf {
    project_file
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default()
        .join(FOLDER)
}

/// Read the manifest of a recovery folder (entries whose copy file is missing are dropped).
pub fn read_manifest(dir: &Path) -> Manifest {
    let mut m: Manifest = std::fs::read_to_string(dir.join(MANIFEST))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    m.entries.retain(|e| dir.join(&e.file).is_file());
    m
}

fn write_manifest(dir: &Path, m: &Manifest) -> Result<(), String> {
    if m.entries.is_empty() {
        let _ = std::fs::remove_file(dir.join(MANIFEST));
        // the folder goes when nothing else is in it
        let _ = std::fs::remove_dir(dir);
        return Ok(());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let t = serde_json::to_string_pretty(m).map_err(|e| e.to_string())?;
    let tmp = dir.join(format!("{MANIFEST}.tmp"));
    std::fs::write(&tmp, t).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, dir.join(MANIFEST)).map_err(|e| format!("{}: {e}", dir.display()))
}

fn run_job(j: Job) -> Done {
    let name = j
        .target
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let res = (|| -> Result<(), String> {
        // (the template of the two binary writers is the document's file; a text copy needs none)
        let template =
            || std::fs::read(&j.source).map_err(|e| format!("{}: {e}", j.source.display()));
        if let Some(d) = j.target.parent() {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
        }
        let tmp = j.target.with_extension("autosave.tmp");
        match &j.item {
            // Q-121: hatched / outline-only pours as the file keeps them (tracks of the pour)
            Item::Board(b) => tr_io_refeda::pcbwrite::write_pcbdoc(
                crate::polyops::file_form(b)?.as_ref().unwrap_or(b),
                &template()?,
                &tmp,
            )
            .map(|_| ())
            .map_err(|e| e.to_string()),
            Item::Sheet(s) => tr_io_refeda::schdoc::write_schdoc(s, Some(&template()?), &tmp)
                .map_err(|e| e.to_string()),
            Item::Text(t) => std::fs::write(&tmp, t).map_err(|e| format!("{}: {e}", tmp.display())),
        }
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })?;
        std::fs::rename(&tmp, &j.target).map_err(|e| format!("{}: {e}", j.target.display()))
    })();
    (j.doc, name, res.err())
}

impl TracetiumApp {
    /// Use the stored system preferences (auto save) – the binary calls this through `with_user_config`.
    pub(crate) fn load_prefs(&mut self) {
        self.autosave.prefs = Prefs::load(self.config_dir.as_deref());
        tr_model::sch::set_part_suffix_style(self.autosave.prefs.part_suffix);
        self.autosave.stored = Some(self.autosave.prefs.clone());
    }

    /// Called when a project was opened: its copies left by an earlier session are offered.
    pub(crate) fn autosave_project_opened(&mut self) {
        let Some(p) = self.project.as_ref() else {
            return;
        };
        let dir = folder_of(&p.file);
        // Q-132: recovery copies kept under the previous product name are taken over once
        crate::migrate::recovery_once(&dir);
        let m = read_manifest(&dir);
        let entries: Vec<Entry> = m
            .entries
            .iter()
            .filter(|e| p.project.documents.iter().any(|d| d.path == e.doc))
            .cloned()
            .collect();
        self.autosave.dir = Some(dir.clone());
        self.autosave.manifest = Manifest {
            version: 1,
            project: p
                .file
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default(),
            entries: Vec::new(),
        };
        self.autosave.last = None;
        self.autosave.kept = m.entries.clone();
        self.recover = (!entries.is_empty()).then_some(RecoverDialog { dir, entries });
    }

    /// The manifest to write: this session's copies + the unanswered copies of an earlier session (a document copied
    /// again in this session replaces its old copy).
    fn manifest_all(&self) -> Manifest {
        let mut m = self.autosave.manifest.clone();
        for k in &self.autosave.kept {
            if !m.entries.iter().any(|e| e.doc == k.doc || e.file == k.file) {
                m.entries.push(k.clone());
            }
        }
        m
    }

    /// Drop this session's copies of the open project (normal end, project closed); unanswered copies of an earlier
    /// session stay for the next opening.
    pub(crate) fn autosave_clear(&mut self) {
        if let Some(dir) = self.autosave.dir.clone() {
            for e in &self.autosave.manifest.entries {
                if !self.autosave.kept.iter().any(|k| k.file == e.file) {
                    let _ = std::fs::remove_file(dir.join(&e.file));
                }
            }
            self.autosave.manifest.entries.clear();
            let _ = write_manifest(&dir, &self.manifest_all());
        }
    }

    /// Once per frame: collect a finished round, drop copies of documents no longer modified, start a new round
    /// when the interval passed.
    pub(crate) fn autosave_tick(&mut self, ctx: &egui::Context) {
        // preferences changed in the window → file
        if self.autosave.stored.as_ref() != Some(&self.autosave.prefs) {
            if let Some(d) = self.config_dir.clone() {
                if let Err(e) = self.autosave.prefs.save(&d) {
                    self.messages.push(e);
                }
            }
            self.autosave.stored = Some(self.autosave.prefs.clone());
        }
        self.assembly_autosave_tick(ctx);
        let Some(dir) = self.autosave.dir.clone() else {
            return;
        };
        if let Some(rx) = &self.autosave.rx {
            match rx.try_recv() {
                Ok(done) => {
                    self.autosave.rx = None;
                    let t = now_unix();
                    let mut ok = Vec::new();
                    for (doc, file, err) in done {
                        match err {
                            None => {
                                self.autosave.manifest.entries.retain(|e| e.doc != doc);
                                self.autosave
                                    .kept
                                    .retain(|e| e.doc != doc && e.file != file);
                                self.autosave.manifest.entries.push(Entry {
                                    doc: doc.clone(),
                                    file,
                                    saved_unix: t,
                                });
                                ok.push(doc);
                            }
                            Some(e) => self
                                .messages
                                .push(format!("Auto save of {doc} failed: {e}")),
                        }
                    }
                    if let Err(e) = write_manifest(&dir, &self.manifest_all()) {
                        self.messages.push(format!("Auto save: {e}"));
                    } else if !ok.is_empty() {
                        self.messages.push(format!(
                            "Auto-saved {} document{} ({}) to {}",
                            ok.len(),
                            if ok.len() == 1 { "" } else { "s" },
                            ok.join(", "),
                            dir.display()
                        ));
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
                Err(_) => self.autosave.rx = None,
            }
        }
        // saved / closed documents: their copies go
        if self.autosave.rx.is_none() {
            let stale: Vec<Entry> = self
                .autosave
                .manifest
                .entries
                .iter()
                .filter(|e| self.project.as_ref().is_none_or(|p| !p.is_dirty(&e.doc)))
                .cloned()
                .collect();
            if !stale.is_empty() {
                for e in &stale {
                    let _ = std::fs::remove_file(dir.join(&e.file));
                }
                self.autosave
                    .manifest
                    .entries
                    .retain(|e| !stale.iter().any(|s| s.file == e.file));
                let _ = write_manifest(&dir, &self.manifest_all());
            }
        }
        if !self.autosave.prefs.autosave || self.autosave.suspended || self.autosave.rx.is_some() {
            return;
        }
        let now = ctx.input(|i| i.time);
        let last = *self.autosave.last.get_or_insert(now);
        if now - last < self.autosave.prefs.autosave_minutes * 60.0 {
            // wake up in time for the next round even when nothing else repaints
            let left = self.autosave.prefs.autosave_minutes * 60.0 - (now - last);
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left.max(0.05)));
            return;
        }
        self.autosave.last = Some(now);
        let Some(p) = self.project.as_ref() else {
            return;
        };
        let mut jobs = Vec::new();
        let mut refused = BTreeMap::new();
        let mut lines = Vec::new();
        for doc in self.dirty_documents() {
            if p.new_docs.contains_key(&doc) || doc.contains('|') {
                continue;
            }
            let source = p.resolve(&doc);
            let item = if p.is_kicad() && crate::kicad::is_kicad_document(&doc) {
                // a sheet or board of a KiCad project (Q-094): the copy is the text File › Save would write
                match p.kicad_text(&doc) {
                    Ok((text, _)) => Item::Text(text),
                    Err(e) => {
                        if self.autosave.refused.get(&doc) != Some(&e) {
                            lines.push(format!("Auto save of {doc} failed: {e}"));
                        }
                        refused.insert(doc, e);
                        continue;
                    }
                }
            } else if p.kicad_refusal(Some(&doc)).is_some() {
                continue;
            } else if let Some(Ok(lb)) = p.boards.get(&doc) {
                Item::Board(Box::new(lb.ed.board.clone()))
            } else if let Some(Ok(ed)) = p.sheets.get(&doc) {
                Item::Sheet(ed.sheet.clone())
            } else {
                continue;
            };
            jobs.push(Job {
                target: dir.join(copy_name(&doc)),
                doc,
                source,
                item,
            });
        }
        self.autosave.refused = refused;
        self.messages.extend(lines);
        if jobs.is_empty() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx2 = ctx.clone();
        std::thread::spawn(move || {
            let done: Vec<Done> = jobs.into_iter().map(run_job).collect();
            let _ = tx.send(done);
            ctx2.request_repaint();
        });
        self.autosave.rx = Some(rx);
    }

    /// Wait for a running round (tests).
    pub fn autosave_wait(&mut self, ctx: &egui::Context) {
        while self.autosave.rx.is_some() {
            std::thread::sleep(std::time::Duration::from_millis(10));
            self.autosave_tick(ctx);
        }
    }

    /// Restore / Discard of the Recover Documents window.
    pub(crate) fn recover_apply(&mut self, restore: bool) {
        let Some(r) = self.recover.take() else {
            return;
        };
        let mut lines = Vec::new();
        // copies of KiCad documents that could not be put in place: kept in the list for the next opening
        let mut failed: Vec<String> = Vec::new();
        for e in &r.entries {
            let copy = r.dir.join(&e.file);
            if restore {
                let Some(p) = self.project.as_mut() else {
                    return;
                };
                let orig = p.resolve(&e.doc);
                let backup = r.dir.join(format!("{}.before-restore", e.file));
                if p.is_kicad() && crate::kicad::is_kicad_document(&e.doc) {
                    match p.kicad_restore(&e.doc, &copy, &backup) {
                        Ok(()) => {
                            let _ = std::fs::remove_file(&copy);
                            lines.push(format!(
                                "Restored {} from the auto-saved copy (the file it replaced is kept as {})",
                                e.doc,
                                backup.display()
                            ));
                        }
                        Err(x) => {
                            // the copy stays for the next opening
                            failed.push(e.file.clone());
                            lines.push(format!("Not restored – {}: {x}", e.doc));
                        }
                    }
                    continue;
                }
                if let Some(refused) = p.kicad_refusal(Some(&e.doc)) {
                    lines.push(refused);
                    continue;
                }
                let res = (|| -> Result<(), String> {
                    if orig.is_file() {
                        std::fs::copy(&orig, &backup)
                            .map_err(|x| format!("{}: {x}", backup.display()))?;
                    }
                    std::fs::copy(&copy, &orig).map_err(|x| format!("{}: {x}", orig.display()))?;
                    Ok(())
                })();
                match res {
                    Ok(()) => {
                        // reloaded from the restored file on the next access
                        p.sheets.remove(&e.doc);
                        p.boards.remove(&e.doc);
                        let _ = std::fs::remove_file(&copy);
                        lines.push(format!(
                            "Restored {} from the auto-saved copy (the file it replaced is kept as {})",
                            e.doc,
                            backup.display()
                        ));
                    }
                    Err(x) => lines.push(format!("Not restored – {}: {x}", e.doc)),
                }
            } else {
                let _ = std::fs::remove_file(&copy);
                lines.push(format!("Discarded the auto-saved copy of {}", e.doc));
            }
        }
        self.autosave
            .kept
            .retain(|x| failed.contains(&x.file) || !r.entries.iter().any(|e| e.file == x.file));
        let _ = write_manifest(&r.dir, &self.manifest_all());
        self.messages.extend(lines);
    }

    /// The Recover Documents window.
    pub(crate) fn recover_window(&mut self, ui: &mut egui::Ui) {
        let assemblies = self.autosave.assemblies.offers.clone();
        if self.recover.is_none() && assemblies.is_empty() {
            return;
        }
        // name and time of every copy: the project's documents, then the assemblies
        let mut rows: Vec<(String, u64)> = Vec::new();
        let mut folders: Vec<PathBuf> = Vec::new();
        if let Some(r) = &self.recover {
            rows.extend(r.entries.iter().map(|e| (e.doc.clone(), e.saved_unix)));
            folders.push(r.dir.clone());
        }
        for o in &assemblies {
            rows.push((o.name(), o.saved_unix));
            folders.extend(o.copy.parent().map(Path::to_path_buf));
        }
        folders.sort();
        folders.dedup();
        let mut open = true;
        let mut act = None;
        let mut later = false;
        let now = now_unix();
        let resp = crate::prompt_window(ui.ctx(), "Recover Documents")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos(egui::pos2(320.0, 180.0))
            .show(ui.ctx(), |ui| {
                ui.label("Auto-saved copies of documents that were not saved when Tracetium last ended:");
                egui::Grid::new("recover_list").num_columns(2).show(ui, |ui| {
                    for (name, saved_unix) in &rows {
                        ui.label(name);
                        let mins = now.saturating_sub(*saved_unix) / 60;
                        ui.label(if mins == 0 {
                            "auto-saved less than a minute ago".to_string()
                        } else {
                            format!("auto-saved {mins} min ago")
                        });
                        ui.end_row();
                    }
                });
                for dir in &folders {
                    ui.label(format!("Folder: {}", dir.display()));
                }
                ui.horizontal(|ui| {
                    if ui
                        .button("Restore")
                        .on_hover_text("Put the copies in place of the documents (Enter); the replaced files are kept in the folder")
                        .clicked()
                    {
                        act = Some(true);
                    }
                    if ui
                        .button("Discard")
                        .on_hover_text("Delete the copies")
                        .clicked()
                    {
                        act = Some(false);
                    }
                    if ui
                        .button("Later")
                        .on_hover_text("Keep the copies for the next opening (Esc)")
                        .clicked()
                    {
                        later = true;
                    }
                });
                if !ui.ctx().egui_wants_keyboard_input()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    act = Some(true);
                }
            });
        crate::esc_closes(ui.ctx(), &resp, &mut open);
        if !open || later {
            self.recover = None;
            self.autosave.assemblies.offers.clear();
        }
        if let Some(restore) = act {
            self.recover_apply(restore);
            self.assembly_recover_apply(restore);
        }
    }

    /// Tools › Preferences… window (System › Auto Save).
    pub(crate) fn prefs_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.prefs_edit.take() else {
            return;
        };
        let mut open = true;
        let mut ok = false;
        let mut cancel = false;
        let resp = crate::dialog_window(ui.ctx(), "Preferences")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos(egui::pos2(340.0, 180.0))
            .show(ui.ctx(), |ui| {
                crate::inspector_section(ui, "SYSTEM · AUTO SAVE");
                ui.checkbox(&mut w.prefs.autosave, "Auto save modified documents")
                    .on_hover_text("Copies of the modified documents go to the folder .tracetium-recovery beside the project – your files are never overwritten");
                ui.horizontal(|ui| {
                    ui.label("Every");
                    let r = ui.add_enabled(
                        w.prefs.autosave,
                        egui::TextEdit::singleline(&mut w.minutes)
                            .id(egui::Id::new("prefs_autosave_minutes"))
                            .desired_width(60.0),
                    );
                    labeled_field(&r, "Auto save minutes field");
                    ui.label("minutes");
                });
                schematic_prefs_ui(ui, &mut w);
                harness_prefs_ui(ui, &mut w);
                if let Some(e) = &w.error {
                    ui.colored_label(crate::theme::palette(ui.ctx()).err, e);
                }
                ui.horizontal(|ui| {
                    if ui.button("OK").on_hover_text("Apply (Enter)").clicked() {
                        ok = true;
                    }
                    if ui.button("Cancel").on_hover_text("Close without a change (Esc)").clicked() {
                        cancel = true;
                    }
                });
                if !ui.ctx().egui_wants_keyboard_input()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    ok = true;
                }
            });
        crate::esc_closes(ui.ctx(), &resp, &mut open);
        if !open || cancel {
            return;
        }
        if ok {
            w.prefs.connector_mpn_params = parse_param_list(&w.mpn_params);
            match w.minutes.trim().replace(',', ".").parse::<f64>() {
                Ok(m) if (MIN_MINUTES..=MAX_MINUTES).contains(&m) => {
                    w.prefs.autosave_minutes = m;
                    if self.autosave.prefs.autosave_minutes != m {
                        self.autosave.last = None; // the new interval counts from now
                    }
                    // what a menu switched while the window was open stays
                    let now = &self.autosave.prefs;
                    w.prefs.cross_select = now.cross_select;
                    w.prefs.reset_designators_on_paste = now.reset_designators_on_paste;
                    self.autosave.prefs = w.prefs;
                    tr_model::sch::set_part_suffix_style(self.autosave.prefs.part_suffix);
                    ui.ctx().request_repaint();
                }
                _ => {
                    w.error = Some(format!(
                        "Enter minutes between {MIN_MINUTES} and {MAX_MINUTES}"
                    ));
                    self.prefs_edit = Some(w);
                }
            }
            return;
        }
        self.prefs_edit = Some(w);
    }

    /// Open Tools › Preferences….
    pub fn open_prefs(&mut self) {
        let prefs = self.autosave.prefs.clone();
        self.prefs_edit = Some(PrefsEdit {
            minutes: format!("{}", prefs.autosave_minutes),
            mpn_params: prefs.connector_mpn_params.join(", "),
            prefs,
            harness_path: String::new(),
            error: None,
        });
    }
}

/// Working copy of the Preferences window.
#[derive(Debug, Clone)]
pub struct PrefsEdit {
    pub prefs: Prefs,
    pub minutes: String,
    /// The path typed in Harness Libraries before Add Library.
    pub harness_path: String,
    /// The MPN parameter names as typed (comma separated).
    pub mpn_params: String,
    pub error: Option<String>,
}

/// Parameter names typed comma separated: trimmed, empty ones and repeats (case-insensitive) dropped.
pub fn parse_param_list(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        if !out.iter().any(|o| o.eq_ignore_ascii_case(p)) {
            out.push(p.to_string());
        }
    }
    out
}

/// Preferences › Schematic › General (QUEUE Q-032): Alpha Numeric Suffix with the three measured options; the
/// hover of each option shows how part 2 of `U1` is drawn.
fn schematic_prefs_ui(ui: &mut egui::Ui, w: &mut PrefsEdit) {
    use tr_model::sch::{part_suffix_in, PartSuffixStyle};
    crate::inspector_section(ui, "SCHEMATIC · GENERAL");
    ui.horizontal(|ui| {
        ui.label("Alpha Numeric Suffix");
        egui::ComboBox::from_id_salt("prefs_part_suffix")
            .selected_text(w.prefs.part_suffix.label())
            .width(240.0)
            .show_ui(ui, |ui| {
                for s in PartSuffixStyle::ALL {
                    ui.selectable_value(&mut w.prefs.part_suffix, s, s.label())
                        .on_hover_text(format!(
                            "Parts of U1 are shown as U1{}, U1{}, …",
                            part_suffix_in(1, s),
                            part_suffix_in(2, s)
                        ));
                }
            })
            .response
            .on_hover_text(format!(
                "How the designator of a multi-part component shows its part on the sheet (now U1{}). The design files keep U1 and the part number – this is your setting, not the document's",
                part_suffix_in(1, w.prefs.part_suffix)
            ));
    });
}

fn labeled_field(r: &egui::Response, label: &'static str) {
    r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::TextEdit, true, label));
}

/// Preferences › Harness Libraries (QUEUE Q-216 ph3): the ordered list of `.TrHlib` files in use (Up / Down /
/// Remove per row, a path field + Add Library) and the parameter names searched for a board connector's MPN.
fn harness_prefs_ui(ui: &mut egui::Ui, w: &mut PrefsEdit) {
    crate::inspector_section(ui, "HARNESS LIBRARIES");
    let libs = &mut w.prefs.harness_libraries;
    if libs.is_empty() {
        ui.weak("No harness library in use");
    }
    let mut act: Option<(usize, i8)> = None;
    let n = libs.len();
    for (i, path) in libs.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(format!("{}.", i + 1));
            ui.label(egui::RichText::new(path).monospace());
            if ui
                .add_enabled(i > 0, egui::Button::new("Move Up"))
                .on_hover_text("Earlier in the list – wins over the libraries below it")
                .clicked()
            {
                act = Some((i, -1));
            }
            if ui
                .add_enabled(i + 1 < n, egui::Button::new("Move Down"))
                .clicked()
            {
                act = Some((i, 1));
            }
            if ui
                .button("Remove")
                .on_hover_text("Stop using this library (the file stays)")
                .clicked()
            {
                act = Some((i, 0));
            }
        });
    }
    match act {
        Some((i, 0)) => {
            libs.remove(i);
        }
        Some((i, -1)) => libs.swap(i, i - 1),
        Some((i, _)) => libs.swap(i, i + 1),
        None => {}
    }
    let mut add = false;
    ui.horizontal(|ui| {
        let r = ui.add(
            egui::TextEdit::singleline(&mut w.harness_path)
                .id(egui::Id::new("prefs_harness_path"))
                .desired_width(320.0)
                .hint_text("path to a .TrHlib file"),
        );
        labeled_field(&r, "Harness library path field");
        add |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        add |= ui
            .button("Add Library")
            .on_hover_text("Use this harness library (added at the end of the list)")
            .clicked();
    });
    if add {
        let p = w.harness_path.trim().to_string();
        if p.is_empty() {
        } else if !p.to_lowercase().ends_with(".trhlib") {
            w.error = Some("A harness library is a .TrHlib file".to_string());
        } else if libs.iter().any(|x| x == &p) {
            w.error = Some(format!("{p} is already in the list"));
        } else {
            libs.push(p);
            w.harness_path.clear();
            w.error = None;
        }
    }
    ui.horizontal(|ui| {
        ui.label("Connector MPN parameters");
        let r = ui.add(
            egui::TextEdit::singleline(&mut w.mpn_params)
                .id(egui::Id::new("prefs_mpn_params"))
                .desired_width(260.0),
        )
        .on_hover_text("Component parameters that hold a board connector's MPN, searched in this order (comma separated)");
        labeled_field(&r, "Connector MPN parameters field");
    });
}

/// Recovery copies of a project folder by document (tests / tools).
pub fn copies(project_file: &Path) -> BTreeMap<String, PathBuf> {
    let dir = folder_of(project_file);
    read_manifest(&dir)
        .entries
        .into_iter()
        .map(|e| (e.doc, dir.join(e.file)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_prefs() {
        assert_eq!(copy_name("sub/A.SchDoc"), "sub__A.SchDoc");
        let d = std::env::temp_dir().join(format!("tr_prefs_{}", std::process::id()));
        assert_eq!(Prefs::load(Some(&d)), Prefs::default());
        let p = Prefs {
            autosave: false,
            autosave_minutes: 0.5,
            harness_libraries: vec!["/x/Syn.TrHlib".into()],
            reset_designators_on_paste: true,
            cross_select: true,
            ..Prefs::default()
        };
        p.save(&d).unwrap();
        assert_eq!(Prefs::load(Some(&d)), p);
        std::fs::write(
            d.join(PREFS_FILE),
            r#"{"autosave":true,"autosave_minutes":9999}"#,
        )
        .unwrap();
        assert_eq!(Prefs::load(Some(&d)).autosave_minutes, 2.0);
    }
}
