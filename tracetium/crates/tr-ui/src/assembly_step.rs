//! Export of a whole multi-board assembly as one STEP file (Assembly › Export STEP, the tab's button, File › Export ›
//! Assembly STEP).
//!
//! * A mechanical CAD opens the file as an assembly: one sub-assembly per board entry, named by its designator
//!   (`MB1`), and in it the board solid and every component by its own designator. Everything is where the 3D view
//!   ([`crate::assembly_3d`]) shows it: the same board frame, the same placement.
//! * The boards are read from the disk (as the 3D view reads them) and written on a worker thread; the tab shows the
//!   progress and a Cancel button. The finished file replaces an older one only when it is complete.
//! * What is not in the file is named: a board or a mechanical part that cannot be read, the parts without a 3D model, the
//!   holes and cut-outs the board solid could not take, the cables.
//!
//! Licence: MIT OR Apache-2.0.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use tr_3d::assembly::SystemInstance;
use tr_3d::from_model::{
    export_system_step, ModelExportOptions, SystemBoardModel, SystemPartModel,
};
use tr_3d::geom::{v3, Transform};
use tr_3d::p21::StepFile;
use tr_model::assembly::{Assembly, ROTATION_ONE};
use tr_model::our_id::OurId;
use tr_model::units::to_mm;

use crate::assembly_cmds::AsmCmd;
use crate::assembly_doc::{board_file, board_rows, stored_path};
use crate::assembly_harness::harness_rows;
use crate::assembly_job::{Done, ExportJob, CANCELLED};
use crate::assembly_parts::part_rows;
use crate::board_models::{without_text, BoardModels};
use crate::toast::{Toast, ToastAction, ToastKind};

/// The name `file` has until it is complete; another one for every export, as two may write the same file.
pub(crate) fn unfinished(file: &Path) -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    file.with_extension(format!("step.{}.{n}.tmp", std::process::id()))
}

/// A board entry to export.
#[derive(Debug, Clone)]
struct Entry {
    designator: String,
    project_file: PathBuf,
    board: String,
    transform: Transform,
}

/// A mechanical part to export.
#[derive(Debug, Clone)]
struct PartEntry {
    designator: String,
    /// As the assembly names it.
    file: String,
    path: PathBuf,
    colour: Option<[u8; 3]>,
    transform: Transform,
}

/// Everything the worker needs; made from the open document, so the export is the assembly as it is on the screen.
#[derive(Debug, Clone)]
struct Plan {
    assembly: String,
    file: PathBuf,
    entries: Vec<Entry>,
    parts: Vec<PartEntry>,
    /// Cables of the assembly; they are not in the file.
    cables: Vec<String>,
    /// Boards that were not read when the export started, and why.
    not_read: Vec<(String, String)>,
}

/// The result of an export.
#[derive(Debug, Clone, Default)]
pub struct StepDone {
    /// The written file (`None` = nothing was written).
    pub file: Option<PathBuf>,
    /// Lines for the Messages panel, the result first.
    pub messages: Vec<String>,
    /// Boards that are not in the file.
    pub boards_left_out: usize,
    /// Parts without a 3D model, over all board entries.
    pub parts_without_model: usize,
    /// Mechanical parts that are not in the file.
    pub parts_left_out: usize,
    /// What else the writer left out or changed (holes, cut-outs, damaged models), over all board entries.
    pub warnings: usize,
    pub cancelled: bool,
}

/// The placement of a board entry as the 3D export has it: `rotation · p + origin`, millimetres.
fn placement(t: &tr_model::assembly::Transform) -> Transform {
    let o = t.origin.map(to_mm);
    Transform {
        r: t.rotation
            .map(|row| row.map(|v| v as f64 / ROTATION_ONE as f64)),
        t: v3(o[0], o[1], o[2]),
    }
}

/// Where the STEP file of the assembly file `doc` goes.
pub(crate) fn out_file(doc: &Path) -> PathBuf {
    let stem = doc.file_stem().unwrap_or_default().to_string_lossy();
    doc.parent()
        .unwrap_or(Path::new(""))
        .join(format!("Project Outputs for {stem}"))
        .join("STEP")
        .join(format!("{stem}.step"))
}

/// The export of `asm`, the assembly of the file `path`; `not_read` says why a board is known to be unreadable.
fn plan(path: &Path, asm: &Assembly, not_read: impl Fn(OurId) -> Option<String>) -> Plan {
    let dir = path.parent().unwrap_or(Path::new(""));
    let mut p = Plan {
        assembly: asm.name.clone(),
        file: out_file(path),
        entries: vec![],
        parts: part_rows(asm)
            .map(|p| PartEntry {
                designator: p.designator.clone(),
                file: p.file.clone(),
                path: stored_path(dir, &p.file),
                colour: p.colour,
                transform: placement(&p.transform),
            })
            .collect(),
        cables: harness_rows(asm).map(|h| h.designator.clone()).collect(),
        not_read: vec![],
    };
    for b in board_rows(asm).into_iter().filter_map(|id| asm.board(id)) {
        match not_read(b.id()) {
            None => p.entries.push(Entry {
                designator: b.designator.clone(),
                project_file: stored_path(dir, &b.project),
                board: b.board.clone(),
                transform: placement(&b.transform),
            }),
            Some(why) => p.not_read.push((b.designator.clone(), why)),
        }
    }
    p
}

/// A sink that fails once the export is cancelled.
struct Stoppable<W> {
    out: W,
    cancel: Arc<AtomicBool>,
}

impl<W: Write> Write for Stoppable<W> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(std::io::Error::other(CANCELLED));
        }
        self.out.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush()
    }
}

/// The product name of a board: its file name without the extension.
fn board_name(board: &str) -> String {
    let file = board.rsplit(['\\', '/']).next().unwrap_or(board);
    file.rsplit_once('.')
        .map_or(file, |(stem, _)| stem)
        .to_string()
}

/// Reads the boards and writes the file. Blocks; runs on the worker.
fn run(plan: &Plan, cancel: &Arc<AtomicBool>, say: &dyn Fn(String)) -> StepDone {
    let t0 = std::time::Instant::now();
    let stopped = || cancel.load(Ordering::Relaxed);
    let end = |line: String, mut notes: Vec<String>, cancelled: bool| {
        notes.insert(0, line);
        StepDone {
            messages: notes,
            cancelled,
            ..Default::default()
        }
    };
    let cancelled = || {
        let line = format!("STEP export of {}: {CANCELLED}", plan.assembly);
        end(line, vec![], true)
    };
    let mut notes: Vec<String> = vec![];
    let mut left_out = 0usize;
    let mut leave_out = |notes: &mut Vec<String>, designator: &str, why: &str| {
        left_out += 1;
        notes.push(format!("[Error] {designator}: board left out – {why}"));
    };
    for (d, why) in &plan.not_read {
        leave_out(&mut notes, d, why);
    }
    // every board document once
    let mut index: BTreeMap<(PathBuf, String), Result<usize, String>> = BTreeMap::new();
    let mut boards: Vec<SystemBoardModel> = vec![];
    let mut parts: Vec<Parts> = vec![];
    let mut entries: Vec<(&Entry, usize)> = vec![];
    for e in &plan.entries {
        if stopped() {
            return cancelled();
        }
        let key = (e.project_file.clone(), e.board.clone());
        let at = index.entry(key).or_insert_with(|| {
            say(format!("reading {}", e.designator));
            let read = BoardModels::read(&e.project_file, &e.board)?;
            let (models, notes) = read.step_files();
            parts.push(Parts::of(&read, &models, notes));
            boards.push(SystemBoardModel {
                name: board_name(&e.board),
                board: read.board,
                models,
            });
            Ok(boards.len() - 1)
        });
        match at {
            Ok(i) => entries.push((e, *i)),
            Err(why) => leave_out(&mut notes, &e.designator, why),
        }
    }
    let nothing = |notes: Vec<String>, why: &str| {
        let line = format!("[Error] STEP export of {}: {why}", plan.assembly);
        end(line, notes, false)
    };
    if entries.is_empty() && !(plan.entries.is_empty() && plan.not_read.is_empty()) {
        return nothing(notes, "no board could be read, no file written");
    }
    // every STEP file once
    let mut files: BTreeMap<&Path, Result<Arc<StepFile>, String>> = BTreeMap::new();
    let mut parts_left_out = 0usize;
    let mut part_out = |notes: &mut Vec<String>, designator: &str, why: &str| {
        parts_left_out += 1;
        notes.push(format!(
            "[Error] {designator}: mechanical part left out – {why}"
        ));
    };
    let mut mechanical: Vec<&PartEntry> = vec![];
    let mut models: Vec<SystemPartModel> = vec![];
    for p in &plan.parts {
        if stopped() {
            return cancelled();
        }
        let read = files.entry(&p.path).or_insert_with(|| {
            say(format!("reading {}", p.designator));
            read_step(&p.path).map(Arc::new)
        });
        match read {
            Ok(model) => {
                mechanical.push(p);
                models.push(SystemPartModel {
                    name: p.designator.clone(),
                    file: p.file.clone(),
                    model: model.clone(),
                    colour: p.colour.map(|c| c.map(|v| f64::from(v) / 255.0)),
                    transform: p.transform,
                });
            }
            Err(why) => part_out(&mut notes, &p.designator, why),
        }
    }
    if entries.is_empty() && models.is_empty() {
        return nothing(notes, "nothing could be read, no file written");
    }
    if stopped() {
        return cancelled();
    }
    say("writing the file".into());
    let instances: Vec<SystemInstance> = entries
        .iter()
        .map(|(e, i)| SystemInstance {
            name: e.designator.clone(),
            board: *i,
            transform: e.transform,
        })
        .collect();
    // written beside the target and renamed: a cancelled or failed export leaves the older file as it was
    let tmp = unfinished(&plan.file);
    let written = (|| {
        let dir = plan.file.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let f = std::fs::File::create(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        let sink = Stoppable {
            out: f,
            cancel: cancel.clone(),
        };
        let (_, rep) = export_system_step(
            &plan.assembly,
            boards,
            &instances,
            models,
            &ModelExportOptions::default(),
            &plan
                .file
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default(),
            "2026-01-01T00:00:00",
            Some(Box::new(sink)),
        )
        .map_err(|e| e.to_string())?;
        if stopped() {
            return Err(CANCELLED.into());
        }
        std::fs::rename(&tmp, &plan.file).map_err(|e| format!("{}: {e}", plan.file.display()))?;
        Ok::<_, String>(rep)
    })();
    let rep = match written {
        Ok(r) => r,
        Err(why) => {
            let _ = std::fs::remove_file(&tmp);
            if stopped() {
                return cancelled();
            }
            return nothing(notes, &format!("{why}, no file written"));
        }
    };
    let (mut without, mut warnings) = (0usize, 0usize);
    for (e, i) in &entries {
        let d = &e.designator;
        match &rep.boards[*i] {
            Err(why) => leave_out(&mut notes, d, why),
            Ok(r) => {
                let (names, partly) = parts[*i].missing(&r.skipped);
                without += names.len();
                if let Some(t) = without_text(&names) {
                    notes.push(format!("[Warning] {d}: {t}"));
                }
                if !partly.is_empty() {
                    notes.push(format!(
                        "[Warning] {d}: a 3D model of {} is damaged and left out",
                        partly.join(", ")
                    ));
                }
                let said = writer_notes(&r.warnings);
                warnings += said.len();
                let more = said.len().saturating_sub(MAX_WRITER_LINES);
                let more = (more > 0).then(|| {
                    let s = if more == 1 { "" } else { "s" };
                    format!("{more} more warning{s} about the board and its models")
                });
                let said = said.into_iter().take(MAX_WRITER_LINES).map(String::from);
                for n in parts[*i].notes.iter().cloned().chain(said).chain(more) {
                    notes.push(format!("[Warning] {d}: {n}"));
                }
            }
        }
    }
    let mut placed = 0usize;
    for (p, done) in mechanical.iter().zip(&rep.parts) {
        match done {
            Err(why) => part_out(&mut notes, &p.designator, why),
            Ok(said) => {
                placed += 1;
                warnings += said.len();
                for n in said {
                    notes.push(format!("[Warning] {}: {n}", p.designator));
                }
            }
        }
    }
    if !plan.cables.is_empty() {
        notes.push(format!(
            "[Info] cables are not in the STEP file: {}",
            plan.cables.join(", ")
        ));
    }
    let mut what = count(rep.placed, "board");
    if placed > 0 {
        what.push_str(&format!(", {}", count(placed, "mechanical part")));
    }
    let line = format!(
        "STEP export of {}: {what} → {} ({} ms)",
        plan.assembly,
        plan.file.display(),
        t0.elapsed().as_millis()
    );
    notes.insert(0, line);
    StepDone {
        file: Some(plan.file.clone()),
        messages: notes,
        boards_left_out: left_out,
        parts_without_model: without,
        parts_left_out,
        warnings,
        cancelled: false,
    }
}

pub(crate) fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

fn read_step(path: &Path) -> Result<StepFile, String> {
    let raw = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    tr_3d::from_model::embedded_step(&raw)
        .map_err(|e| e.to_string())
        .and_then(|text| tr_3d::p21::parse(&text).map_err(|e| e.to_string()))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Most model files that are not on the computer, each named with its reason, per board.
const MAX_MISSING_LINES: usize = 5;

/// Most lines of the writer (holes left out, damaged models) per board entry; the rest is counted.
const MAX_WRITER_LINES: usize = 5;

/// The warnings of the writer that are not said otherwise: a model that was not given to it is already in
/// [`Parts::notes`], with the reason. The board comes first (holes, cut-outs, thickness), then the models.
fn writer_notes(warnings: &[String]) -> Vec<&str> {
    warnings
        .iter()
        .map(String::as_str)
        .filter(|w| !w.ends_with("' not provided"))
        .collect()
}

/// What a board has to say about its parts; the model data itself goes into the export.
struct Parts {
    /// Parts nothing is shown for: no 3D body, or its model is not there.
    without: Vec<String>,
    /// 3D bodies per designator.
    bodies: BTreeMap<String, usize>,
    notes: Vec<String>,
}

impl Parts {
    fn of(b: &BoardModels, files: &BTreeMap<String, StepFile>, mut notes: Vec<String>) -> Parts {
        let mut bodies: BTreeMap<String, usize> = BTreeMap::new();
        for c in b.board.bodies().iter().filter_map(|x| x.component) {
            if let Some(c) = b.board.component(c) {
                *bodies.entry(c.designator.clone()).or_default() += 1;
            }
        }
        for m in b.missing.iter().take(MAX_MISSING_LINES) {
            notes.push(format!("{}: {}", m.designators.join(", "), m.why));
        }
        let more = b.missing.len().saturating_sub(MAX_MISSING_LINES);
        if more > 0 {
            notes.push(format!("{more} more model files not found"));
        }
        Parts {
            without: b.parts_without(files),
            bodies,
            notes,
        }
    }

    /// (parts nothing is in the file for, parts with only some of their bodies), given the bodies the writer
    /// left out.
    fn missing(&self, skipped: &[String]) -> (Vec<String>, Vec<String>) {
        let mut without = self.without.clone();
        let mut partly = vec![];
        let mut left: BTreeMap<&String, usize> = BTreeMap::new();
        for d in skipped {
            *left.entry(d).or_default() += 1;
        }
        for (d, n) in left {
            if without.contains(d) {
                continue;
            }
            let all = self.bodies.get(d).is_none_or(|b| n >= *b);
            if all { &mut without } else { &mut partly }.push(d.clone());
        }
        without.sort_by(|a, b| tr_model::assembly::pin_order(a, b));
        (without, partly)
    }
}

impl crate::TracetiumApp {
    /// Assembly › Export STEP on the assembly `key`: starts the export on a worker thread; the tab shows it, its
    /// result comes to Messages and as a toast. False when it cannot start (not open, no board, already running).
    pub fn assembly_export_step(&mut self, key: &str) -> bool {
        let unsaved = self.unsaved_board_files();
        let Some(d) = self.assembly_docs.get_mut(key) else {
            return false;
        };
        if !AsmCmd::ExportStep.enabled(d) {
            return false;
        }
        let p = plan(&d.path, d.assembly(), |id| d.board_read(id).err());
        for e in &p.entries {
            if unsaved.contains(&board_file(&e.project_file, &e.board)) {
                self.messages.push(format!(
                    "[Info] {}: {} has unsaved changes – STEP gets the saved file, as the 3D view shows it",
                    e.designator, e.board
                ));
            }
        }
        d.export_job = Some(start(p, false));
        true
    }

    /// The STEP file of the assembly `key` again, after a save: from the files, which another program may have written.
    pub(crate) fn assembly_update_step(&mut self, key: &str) {
        let Some(d) = self.assembly_docs.get_mut(key) else {
            return;
        };
        let read = std::fs::read(&d.path)
            .map_err(|e| e.to_string())
            .and_then(|b| Assembly::from_bytes(&b).map_err(|e| e.to_string()));
        match read {
            Ok(asm) if asm.boards().next().is_none() && asm.parts().next().is_none() => {}
            Ok(asm) => {
                d.export_job = Some(start(plan(&d.path, &asm, |_| None), true));
            }
            Err(why) => {
                let path = d.path.clone();
                let line = format!("[Error] STEP export of {}: {why}", path.display());
                let failed = StepDone {
                    messages: vec![line],
                    ..Default::default()
                };
                self.live_step_done(&path, "Assembly", failed);
            }
        }
    }

    /// Board files of the open project with changes that are not saved.
    fn unsaved_board_files(&self) -> Vec<PathBuf> {
        let Some(p) = self.project.as_ref() else {
            return vec![];
        };
        p.boards
            .keys()
            .filter(|d| p.is_dirty(d))
            .map(|d| p.resolve(d))
            .collect()
    }
}

/// Runs the export on a worker thread; `live`: started by a save ([`crate::step_live`]).
fn start(p: Plan, live: bool) -> ExportJob {
    ExportJob::start("STEP", live, move |cancel, say| {
        let r = run(&p, cancel, say);
        Done {
            toast: toast(&r),
            messages: r.messages.clone(),
            step: Some(r),
        }
    })
}

/// The note at the bottom right: the file and what is missing in it.
fn toast(r: &StepDone) -> Toast {
    let Some(dir) = r.file.as_deref().and_then(Path::parent) else {
        let (text, kind) = if r.cancelled {
            ("Assembly STEP: cancelled", ToastKind::Ok)
        } else {
            ("Assembly STEP: nothing written", ToastKind::Error)
        };
        return Toast::new(text, kind).with_action("Show", ToastAction::ShowMessages);
    };
    let mut text = String::from("Assembly STEP written");
    if r.boards_left_out > 0 {
        text.push_str(&format!(
            " · {} left out",
            count(r.boards_left_out, "board")
        ));
    }
    if r.parts_left_out > 0 {
        text.push_str(&format!(
            " · {} left out",
            count(r.parts_left_out, "mechanical part")
        ));
    }
    if r.parts_without_model > 0 {
        text.push_str(&format!(
            " · {} without a 3D model (see Messages)",
            count(r.parts_without_model, "part")
        ));
    }
    if r.warnings > 0 {
        text.push_str(&format!(" · {} in Messages", count(r.warnings, "warning")));
    }
    let kind = if r.boards_left_out + r.parts_left_out > 0 {
        ToastKind::Warning
    } else {
        ToastKind::Ok
    };
    Toast::new(text, kind).with_action("Open folder", ToastAction::OpenFolder(dir.to_path_buf()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_without_a_model_only_when_all_its_bodies_are_left_out() {
        let p = Parts {
            without: vec!["C10".into()],
            bodies: [("U1".to_string(), 2), ("C2".to_string(), 1)].into(),
            notes: vec![],
        };
        let skipped = ["U1", "C2", "C10"].map(String::from);
        let (without, partly) = p.missing(&skipped);
        assert_eq!(without, ["C2", "C10"]);
        assert_eq!(partly, ["U1"]);
    }

    #[test]
    fn a_cancelled_export_writes_nothing_and_says_so() {
        let dir = std::env::temp_dir().join(format!("tr-asm-step-{}", std::process::id()));
        let plan = Plan {
            assembly: "Sys".into(),
            file: dir.join("STEP").join("Sys.step"),
            entries: vec![Entry {
                designator: "MB1".into(),
                project_file: dir.join("a.kicad_pro"),
                board: "a.kicad_pcb".into(),
                transform: Transform::IDENTITY,
            }],
            parts: vec![],
            cables: vec![],
            not_read: vec![],
        };
        let r = run(&plan, &Arc::new(AtomicBool::new(true)), &|_| {});
        assert!(r.cancelled && r.file.is_none() && !dir.exists());
        assert_eq!(
            r.messages,
            ["STEP export of Sys: cancelled, no file written"]
        );
        // a write after Cancel fails, so the running file is given up
        let mut sink = Stoppable {
            out: Vec::new(),
            cancel: Arc::new(AtomicBool::new(false)),
        };
        sink.write_all(b"a").unwrap();
        sink.cancel.store(true, Ordering::Relaxed);
        assert!(sink.write_all(b"b").is_err());
    }

    #[test]
    fn a_board_is_named_after_its_file() {
        assert_eq!(board_name("Boards\\Main.v2.PcbDoc"), "Main.v2");
        assert_eq!(board_name("a/b.kicad_pcb"), "b");
        assert_eq!(board_name("x"), "x");
    }
}
