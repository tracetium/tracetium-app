//! Update STEP on Save (QUEUE Q-237): the STEP file of a board or of a multi-board assembly follows its document. A
//! mechanical CAD that keeps a link to the file (SolidCraft: Insert › Update Links) then only has to read it again.
//!
//! The files on disk decide, not the command that wrote them: a board of an assembly that is saved in its own project,
//! or in another program, counts as well. Watched are the documents that are open and chosen; the choice is kept in
//! `step_live.txt` of the config folder, the design files know nothing about it.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use crate::assembly_doc::board_file;
use crate::assembly_job::CANCELLED;
use crate::assembly_step::{count, unfinished, StepDone};
use crate::board_models::BoardModels;
use crate::toast::{Toast, ToastKind};
use crate::{recent, OutputKind, TracetiumApp};

const FILE: &str = "step_live.txt";
pub const LABEL: &str = "Update STEP on Save";
pub const HINT: &str =
    "Write the STEP file again whenever this board or assembly, or a board in it, is saved. A mechanical CAD that is \
     linked to the file gets the change with its own update command (SolidCraft: Insert › Update Links). A changed \
     3D model of a part counts from the next save on.";

/// How often the files are looked at. A change is taken when two looks in a row see the same: nobody is writing.
const LOOK: Duration = Duration::from_millis(500);

/// A file that is not there for this many looks is taken as gone: a program may replace a file by deleting it first.
const GONE: u32 = 10;

/// After a failed export it is tried again, each time after twice as long: a CAD may be reading the file.
const RETRY: Duration = Duration::from_secs(2);
const RETRIES: u32 = 5;

/// When a file was written, and its length; `None`: not there.
type Stamp = Option<(SystemTime, u64)>;

fn stamp(p: &Path) -> Stamp {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// The state of one chosen document.
#[derive(Default)]
struct Watch {
    seen: Vec<Stamp>,
    /// Looks in a row that saw `seen`.
    looks: u32,
    /// What the STEP file was written from, or was tried to.
    written: Option<Vec<Stamp>>,
    failed: u32,
    retry: Option<Instant>,
}

impl Watch {
    /// Whether the STEP file has to be written now that its sources are `now`; the document itself comes first.
    fn due(&mut self, now: Vec<Stamp>, step: Stamp) -> bool {
        if self.seen == now {
            self.looks = self.looks.saturating_add(1);
        } else {
            (self.seen, self.looks) = (now, 1);
        }
        let away = self.seen.iter().any(Option::is_none);
        if self.looks < if away { GONE } else { 2 } || self.seen.first().is_none_or(Option::is_none)
        {
            return false;
        }
        let changed = match &self.written {
            Some(w) => *w != self.seen,
            // the first look: changes made while the document was closed
            None => step.is_none_or(|(at, _)| self.seen.iter().flatten().any(|(t, _)| *t > at)),
        };
        self.written = Some(self.seen.clone());
        if changed {
            self.failed = 0;
        }
        let again = self.retry.is_some_and(|t| t <= Instant::now());
        if changed || again {
            self.retry = None;
        }
        changed || again
    }

    /// The export went wrong: whether to say so (once for all tries).
    fn failed(&mut self) -> bool {
        self.failed += 1;
        if self.failed <= RETRIES {
            self.retry = Some(Instant::now() + RETRY * 2u32.pow(self.failed - 1));
        }
        self.failed == 1
    }
}

/// A running export of a single board. Dropped, it stops.
struct BoardJob {
    rx: Receiver<StepDone>,
    cancel: Arc<AtomicBool>,
}

impl Drop for BoardJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// The documents whose STEP file follows them.
#[derive(Default)]
pub struct StepLive {
    chosen: BTreeSet<PathBuf>,
    watched: HashMap<PathBuf, Watch>,
    next: Option<Instant>,
    /// Running exports of single boards.
    boards: HashMap<PathBuf, BoardJob>,
    /// The lines of the last export of a document, also of one started by a command.
    said: HashMap<PathBuf, BTreeSet<String>>,
}

impl StepLive {
    pub fn load(dir: Option<&Path>) -> StepLive {
        let text = dir.and_then(|d| std::fs::read_to_string(d.join(FILE)).ok());
        let lines = text.iter().flat_map(|t| t.lines());
        StepLive {
            chosen: lines.filter(|l| !l.is_empty()).map(PathBuf::from).collect(),
            ..Default::default()
        }
    }

    pub fn on(&self, doc: &Path) -> bool {
        !self.chosen.is_empty() && self.chosen.contains(&recent::canonical(doc))
    }

    fn set(&mut self, doc: &Path, on: bool, dir: Option<&Path>) -> Result<(), String> {
        let doc = recent::canonical(doc);
        self.watched.remove(&doc);
        if on {
            self.chosen.insert(doc);
        } else {
            self.chosen.remove(&doc);
            if let Some(job) = self.boards.get(&doc) {
                job.cancel.store(true, Ordering::Relaxed);
            }
        }
        let lines = self.chosen.iter().map(|p| p.to_string_lossy().to_string());
        recent::write_lines(dir, FILE, lines, LABEL)
    }

    /// The lines an export of `doc` says that the one before it did not.
    pub(crate) fn new_notes(&mut self, doc: &Path, lines: &[String]) -> Vec<String> {
        let now = lines.iter().cloned().collect();
        let old = self.said.insert(recent::canonical(doc), now);
        let new = |l: &&String| old.as_ref().is_none_or(|o| !o.contains(*l));
        lines.iter().filter(new).cloned().collect()
    }

    /// Whether the STEP file `step` of the chosen document `doc` has to be written from `sources`.
    fn due(&mut self, doc: &Path, sources: &[PathBuf], step: &Path) -> bool {
        let now = sources.iter().map(|p| stamp(p)).collect();
        let watch = self.watched.entry(recent::canonical(doc)).or_default();
        watch.due(now, stamp(step))
    }
}

impl TracetiumApp {
    /// Switches Update STEP on Save for the document file `doc`. Switched on, the file is written at once when it is
    /// not there or older than the document. Switched off, a running update stops and the file stays as it is.
    pub fn set_step_live(&mut self, doc: &Path, on: bool) {
        if !on {
            let doc = recent::canonical(doc);
            for d in self.assembly_docs.values() {
                let job = d.export_job.as_ref().filter(|j| j.live());
                if let Some(job) = job.filter(|_| recent::canonical(&d.path) == doc) {
                    job.cancel();
                }
            }
        }
        if let Err(e) = self.step_live.set(doc, on, self.config_dir.as_deref()) {
            self.messages.push(e);
        }
    }

    /// The check item of File › Export: for the assembly in front, else the board of the project.
    pub(crate) fn step_live_item(&mut self, ui: &mut egui::Ui) {
        let assembly = self
            .focused_assembly()
            .and_then(|k| self.assembly_docs.get(&k))
            .map(|d| d.path.clone());
        let board = || Some(self.project.as_ref()?.resolve(self.active_board.as_ref()?));
        let doc = assembly.or_else(board);
        let mut on = doc.as_deref().is_some_and(|d| self.step_live.on(d));
        let item = ui
            .add_enabled(doc.is_some(), egui::Checkbox::new(&mut on, LABEL))
            .on_hover_text(HINT)
            .on_disabled_hover_text("Open a board or a multi-board assembly first");
        if let Some(d) = doc.filter(|_| item.changed()) {
            self.set_step_live(&d, on);
            ui.close();
        }
    }

    /// Writes the STEP files whose documents were saved (every frame; the files are looked at twice a second).
    /// Unsaved changes of an assembly wait for its next save.
    pub(crate) fn step_live_poll(&mut self, ctx: &egui::Context) {
        for d in self.assembly_docs.values_mut() {
            d.step_live = self.step_live.on(&d.path);
        }
        self.board_steps_done();
        if self.step_live.chosen.is_empty() {
            return;
        }
        ctx.request_repaint_after(LOOK);
        let now = Instant::now();
        if self.step_live.next.is_some_and(|t| now < t) {
            return;
        }
        self.step_live.next = Some(now + LOOK);

        let mut due = Vec::new();
        for (key, d) in &self.assembly_docs {
            if d.is_dirty() || d.export_job.is_some() || !self.step_live.on(&d.path) {
                continue;
            }
            let mut sources = vec![d.path.clone()];
            for b in d.assembly().boards() {
                let project = d.project_path(&b.project);
                sources.push(board_file(&project, &b.board));
                sources.push(project);
            }
            let step = crate::assembly_step::out_file(&d.path);
            if self.step_live.due(&d.path, &sources, &step) {
                due.push(key.clone());
            }
        }
        for key in due {
            self.assembly_update_step(&key);
        }

        // the boards of the open project, as they are on the disk: the window may show an older state
        let Some(p) = &self.project else { return };
        for doc in p.boards.keys() {
            let path = p.resolve(doc);
            let key = recent::canonical(&path);
            if self.step_live.boards.contains_key(&key) || !self.step_live.on(&path) {
                continue;
            }
            let project = p.file.file_stem().unwrap_or_default().to_string_lossy();
            let step = p
                .dir
                .join(format!("Project Outputs for {project}"))
                .join(OutputKind::Step.folder())
                .join(path.with_extension("step").file_name().unwrap_or_default());
            let sources = std::slice::from_ref(&path);
            if self.step_live.due(&path, sources, &step) {
                let (tx, rx) = std::sync::mpsc::channel();
                let (project, doc) = (p.file.clone(), doc.clone());
                let cancel = Arc::new(AtomicBool::new(false));
                let job = BoardJob {
                    rx,
                    cancel: cancel.clone(),
                };
                std::thread::spawn(move || {
                    let _ = tx.send(write_board(&project, &doc, &step, &cancel));
                });
                self.step_live.boards.insert(key, job);
            }
        }
    }

    /// Takes the results of finished exports of single boards.
    fn board_steps_done(&mut self) {
        let mut done = Vec::new();
        self.step_live.boards.retain(|doc, job| {
            let r = match job.rx.try_recv() {
                Ok(r) => r,
                Err(TryRecvError::Empty) => return true,
                Err(TryRecvError::Disconnected) => StepDone {
                    messages: vec![format!(
                        "[Error] STEP export of {} stopped unexpectedly, no file written",
                        doc.display()
                    )],
                    ..Default::default()
                },
            };
            done.push((doc.clone(), r));
            false
        });
        for (doc, r) in done {
            self.live_step_done(&doc, "Board", r);
        }
    }

    /// The result of an export nobody asked for: Messages gets the result line, the errors and what is new.
    pub(crate) fn live_step_done(&mut self, doc: &Path, what: &str, mut r: StepDone) {
        if r.cancelled {
            self.messages.extend(r.messages);
            return;
        }
        let watch = self.step_live.watched.get_mut(&recent::canonical(doc));
        if r.file.is_none() {
            if watch.is_none_or(Watch::failed) {
                self.messages.extend(r.messages);
                let text = format!("{what} STEP not updated");
                let show = crate::toast::ToastAction::ShowMessages;
                self.toast = Some(Toast::new(text, ToastKind::Error).with_action("Show", show));
            }
            return;
        }
        if let Some(w) = watch {
            w.failed = 0;
        }
        let notes = r.messages.split_off(1.min(r.messages.len()));
        let new = self.step_live.new_notes(doc, &notes);
        let mut text = format!("{what} STEP updated");
        let mut kind = ToastKind::Ok;
        let left_out = [
            (r.boards_left_out, "board"),
            (r.parts_left_out, "mechanical part"),
        ];
        for (n, what) in left_out.into_iter().filter(|(n, _)| *n > 0) {
            text += &format!(" · {} left out", count(n, what));
            kind = ToastKind::Warning;
        }
        let warnings = new.iter().filter(|n| !n.starts_with("[Info]")).count();
        if kind == ToastKind::Ok && warnings > 0 {
            text += &format!(" · {} in Messages", count(warnings, "new warning"));
            kind = ToastKind::Warning;
        }
        self.toast = Some(Toast::new(text, kind));
        self.messages.extend(r.messages);
        let error = |n: &String| n.starts_with("[Error]");
        self.messages
            .extend(notes.into_iter().filter(|n| error(n) || new.contains(n)));
    }
}

/// Writes the STEP file `step` of the board document `doc` of the project `project_file` as it is on the disk. Blocks;
/// runs on a thread of its own. An older file stays as it was when this goes wrong or `cancel` is set.
fn write_board(project_file: &Path, doc: &str, step: &Path, cancel: &AtomicBool) -> StepDone {
    let t0 = Instant::now();
    let stem = step.file_stem().unwrap_or_default().to_string_lossy();
    let tmp = unfinished(step);
    let go_on = || match cancel.load(Ordering::Relaxed) {
        true => Err(CANCELLED.to_string()),
        false => Ok(()),
    };
    let written = (|| {
        let models = BoardModels::read(project_file, doc)?;
        go_on()?;
        let (text, notes) = models.export(&stem)?;
        go_on()?;
        let dir = step.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
        go_on()?;
        std::fs::rename(&tmp, step).map_err(|e| format!("{}: {e}", step.display()))?;
        Ok::<_, String>(notes)
    })();
    match written {
        Ok(mut notes) => {
            let ms = t0.elapsed().as_millis();
            let line = format!("STEP export of {stem} → {} ({ms} ms)", step.display());
            notes.insert(0, line);
            StepDone {
                file: Some(step.to_path_buf()),
                messages: notes,
                ..Default::default()
            }
        }
        Err(why) => {
            let _ = std::fs::remove_file(&tmp);
            if go_on().is_err() {
                return StepDone {
                    messages: vec![format!("STEP export of {stem}: {CANCELLED}")],
                    cancelled: true,
                    ..Default::default()
                };
            }
            StepDone {
                messages: vec![format!(
                    "[Error] STEP export of {stem}: {why}, no file written"
                )],
                ..Default::default()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: u64) -> Stamp {
        Some((SystemTime::UNIX_EPOCH + Duration::from_secs(s), 1))
    }

    #[test]
    fn a_change_is_taken_once_and_when_it_is_settled() {
        let mut w = Watch::default();
        // the STEP file is newer than the board: nothing to do
        assert!(!w.due(vec![at(5)], at(9)));
        assert!(!w.due(vec![at(5)], at(9)));
        assert!(!w.due(vec![at(20)], at(9)));
        assert!(w.due(vec![at(20)], at(9)));
        assert!(!w.due(vec![at(20)], at(9)));
        // an older version put back is a change too
        assert!(!w.due(vec![at(4)], at(21)));
        assert!(w.due(vec![at(4)], at(21)));
        // away for a moment
        for _ in 0..GONE - 1 {
            assert!(!w.due(vec![at(4), None], at(21)));
        }
        assert!(!w.due(vec![at(4)], at(21)));
        assert!(!w.due(vec![at(4)], at(21)));
        // gone: that is written once too, but not when it is the document itself
        for look in 1..3 * GONE {
            assert_eq!(w.due(vec![at(4), None], at(21)), look == GONE);
        }
        for _ in 0..3 * GONE {
            assert!(!w.due(vec![None, at(4)], at(21)));
        }
    }

    #[test]
    fn a_failed_export_is_tried_again_and_said_once() {
        let mut w = Watch::default();
        assert!(!w.due(vec![at(5)], None));
        assert!(w.due(vec![at(5)], None));
        for n in 0..=RETRIES {
            assert_eq!(w.failed(), n == 0);
            assert!(!w.due(vec![at(5)], None), "not at once");
            // as if the time had passed
            w.retry = w.retry.map(|_| Instant::now());
            assert_eq!(w.due(vec![at(5)], None), n < RETRIES);
        }
        assert!(!w.due(vec![at(6)], None));
        assert!(w.due(vec![at(6)], None));
        assert!(w.failed(), "a new change is a new failure");
    }

    #[test]
    fn what_changed_while_the_document_was_closed_is_written() {
        for step in [at(9), None] {
            let mut w = Watch::default();
            assert!(!w.due(vec![at(5), at(12)], step));
            assert!(w.due(vec![at(5), at(12)], step));
            assert!(!w.due(vec![at(5), at(12)], step));
        }
    }

    /// The sample project in a new folder, and the STEP file of its board.
    fn sample(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("tr-step-live-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        let step = dir.join("STEP").join("Demo.step");
        (dir, prj, step)
    }

    #[test]
    fn exports_of_one_file_at_a_time_do_not_meet() {
        let (dir, prj, step) = sample("same");
        assert_ne!(unfinished(&step), unfinished(&step));
        let write = || write_board(&prj, "Demo.PcbDoc", &step, &AtomicBool::new(false));
        std::thread::scope(|s| {
            let jobs: Vec<_> = (0..8).map(|_| s.spawn(write)).collect();
            for job in jobs {
                let r = job.join().unwrap();
                assert!(r.file.is_some(), "{:?}", r.messages);
            }
        });
        let left = std::fs::read_dir(step.parent().unwrap()).unwrap().count();
        assert_eq!(left, 1, "only the finished file");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn switched_off_a_running_update_leaves_the_file() {
        let (dir, _, step) = sample("off");
        let doc = dir.join("Demo.PcbDoc");
        let mut s = StepLive::default();
        s.set(&doc, true, Some(&dir)).unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let (_tx, rx) = std::sync::mpsc::channel();
        let job = BoardJob {
            rx,
            cancel: cancel.clone(),
        };
        s.boards.insert(recent::canonical(&doc), job);
        s.set(&doc, false, Some(&dir)).unwrap();
        assert!(cancel.load(Ordering::Relaxed));

        std::fs::create_dir_all(step.parent().unwrap()).unwrap();
        std::fs::write(&step, "old").unwrap();
        let r = write_board(&dir.join("Demo.PrjPcb"), "Demo.PcbDoc", &step, &cancel);
        assert!(r.cancelled && r.file.is_none(), "{:?}", r.messages);
        assert_eq!(std::fs::read_to_string(&step).unwrap(), "old");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A board outside the project folder is listed with its full path.
    #[test]
    fn a_board_listed_with_its_full_path_is_found() {
        let (dir, _, step) = sample("full");
        let away = dir.join("away");
        std::fs::create_dir_all(&away).unwrap();
        let board = away.join("B.PcbDoc");
        std::fs::rename(dir.join("Demo.PcbDoc"), &board).unwrap();
        let doc = board.to_string_lossy().into_owned();
        let r = write_board(
            &dir.join("Demo.PrjPcb"),
            &doc,
            &step,
            &AtomicBool::new(false),
        );
        assert_eq!(r.file.as_deref(), Some(&*step), "{:?}", r.messages);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_choice_is_kept() {
        let dir = std::env::temp_dir().join(format!("tr-step-live-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let doc = dir.join("a.TrMbd");
        std::fs::write(&doc, "x").unwrap();
        let mut s = StepLive::load(Some(&dir));
        assert!(!s.on(&doc));
        s.set(&doc, true, Some(&dir)).unwrap();
        assert!(StepLive::load(Some(&dir)).on(&doc));
        s.set(&doc, false, Some(&dir)).unwrap();
        assert!(!StepLive::load(Some(&dir)).on(&doc));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
