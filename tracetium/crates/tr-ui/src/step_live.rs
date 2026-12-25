//! Update STEP on Save (QUEUE Q-237): the STEP file of a board or of a multi-board assembly follows its document. A
//! mechanical CAD that keeps a link to the file (SolidCraft: Insert › Update Links) then only has to read it again.
//!
//! The files on disk decide, not the command that wrote them: a board of an assembly that is saved in its own project,
//! or in another program, counts as well. Watched are the documents that are open and chosen; the choice is kept in
//! `step_live.txt` of the config folder, the design files know nothing about it.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::assembly_doc::board_file;
use crate::{recent, OutputKind, TracetiumApp};

const FILE: &str = "step_live.txt";
pub const LABEL: &str = "Update STEP on Save";
pub const HINT: &str =
    "Write the STEP file again whenever this board or assembly, or a board in it, is saved. A mechanical CAD that is \
     linked to the file gets the change with its own update command (SolidCraft: Insert › Update Links).";

/// How often the files are looked at. A change is taken when two looks in a row see the same: nobody is writing.
const LOOK: Duration = Duration::from_millis(500);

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
    /// What the STEP file was written from, or was tried to.
    written: Option<Vec<Stamp>>,
}

impl Watch {
    /// Whether the STEP file has to be written now that its sources are `now`.
    fn due(&mut self, now: Vec<Stamp>, step: Stamp) -> bool {
        let settled = self.seen == now;
        self.seen = now;
        if !settled || self.seen.iter().any(Option::is_none) {
            return false;
        }
        let due = match &self.written {
            Some(w) => *w != self.seen,
            // the first look: changes made while the document was closed
            None => step.is_none_or(|(at, _)| self.seen.iter().flatten().any(|(t, _)| *t > at)),
        };
        self.written = Some(self.seen.clone());
        due
    }
}

/// The documents whose STEP file follows them.
#[derive(Default)]
pub struct StepLive {
    chosen: BTreeSet<PathBuf>,
    watched: HashMap<PathBuf, Watch>,
    next: Option<Instant>,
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
        }
        let lines = self.chosen.iter().map(|p| p.to_string_lossy().to_string());
        recent::write_lines(dir, FILE, lines, LABEL)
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
    /// not there or older than the document.
    pub fn set_step_live(&mut self, doc: &Path, on: bool) {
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
            if d.is_dirty() || d.step_job.is_some() || !self.step_live.on(&d.path) {
                continue;
            }
            let mut sources = vec![d.path.clone()];
            for b in d.assembly().boards() {
                let project = d.project_path(&b.project);
                sources.push(board_file(&project, &b.board));
                sources.push(project);
            }
            let step = crate::assembly_step::out_file(d);
            if self.step_live.due(&d.path, &sources, &step) {
                due.push(key.clone());
            }
        }
        for key in due {
            self.assembly_update_step(&key);
        }

        let Some(p) = &self.project else { return };
        let mut due = Vec::new();
        for doc in p.boards.keys() {
            let path = p.resolve(doc);
            if p.is_dirty(doc) || !self.step_live.on(&path) {
                continue;
            }
            let project = p.file.file_stem().unwrap_or_default().to_string_lossy();
            let step = p
                .dir
                .join(format!("Project Outputs for {project}"))
                .join(OutputKind::Step.folder())
                .join(path.with_extension("step").file_name().unwrap_or_default());
            if self
                .step_live
                .due(&path, std::slice::from_ref(&path), &step)
            {
                due.push(doc.clone());
            }
        }
        for doc in due {
            self.board_update_step(&doc);
        }
    }

    /// The STEP file of a board again. Messages keeps what it holds and gets one line, and the errors.
    fn board_update_step(&mut self, doc: &str) {
        let before = std::mem::take(&mut self.messages);
        let files = self.generate_outputs(doc, OutputKind::Step);
        let said = std::mem::replace(&mut self.messages, before);
        let kept = said
            .into_iter()
            .enumerate()
            .filter(|(i, l)| *i == 0 || l.starts_with("[Error]"));
        self.messages.extend(kept.map(|(_, l)| l));
        self.toast = Some(crate::toast::files_written("STEP update", &files));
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
        assert!(!w.due(vec![None], at(21)));
        assert!(!w.due(vec![None], at(21)));
        assert!(!w.due(vec![at(4)], at(21)));
        assert!(!w.due(vec![at(4)], at(21)));
    }

    #[test]
    fn what_changed_while_the_document_was_closed_is_written() {
        for step in [at(9), None] {
            let mut w = Watch::default();
            assert!(!w.due(vec![at(5), at(12)], step));
            assert!(w.due(vec![at(5), at(12)], step));
            // it could not be written: not tried again and again
            assert!(!w.due(vec![at(5), at(12)], step));
        }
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
