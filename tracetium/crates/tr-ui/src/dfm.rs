//! Tools › DFM Check… (QUEUE Q-118): the board against what a PCB maker's process can build – offline, nothing is
//! uploaded. The window chooses a maker profile (bundled, or a JSON file of the user's `dfm-profiles` folder) and
//! shows its limits; Run starts tr-check's manufacturability check on a worker thread with a snapshot of the board
//! (the status bar shows the step, Esc or Cancel drops the run). The finished result is kept per board
//! ([`LastDfm`]): Messages rows that jump to the place, markers on the board and the toast – until the next run or
//! Tools › Reset DFM Markers. Session state: nothing is written into the board or the project. No check runs by
//! itself (D-049).
//!
//! Q-151: the window can check the FABRICATION FILES of a folder instead (Gerber, drill and job files as File ›
//! Fabrication Outputs writes them – what the maker receives): tr-check reads them back into a board on the worker
//! and runs the same check; the markers land on the open board (files that count from its origin are
//! moved back by the point their headers name), a jump goes to the place only
//! (the objects of the files are not the board's). A report file (`Project Outputs for <project>/DFM Check -
//! <board>.html`) is written after a run when the window's Report file option is on.

use crate::drc_dialog::Wake;
use crate::{dialog_window, esc_closes, output_origin, tab_name, TracetiumApp};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use tr_check::dfm::{CheckState, DfmCheck, DfmResult, Profile};
use tr_check::Severity;
use tr_model::{Layer, Point};

/// Shown under every profile (N-068): what the bundled profiles cover and what to do for a board beyond them.
pub const SPECIAL_BOARD_NOTE: &str = "Profiles hold each maker's standard process. For a special board (finer lines, \
thicker copper, other finish) check the maker's capability page and copy the profile into the user profile folder.";

/// Folder of the user's profile files inside the per-user config folder.
pub const PROFILE_DIR: &str = "dfm-profiles";
/// File of the per-user config folder that keeps the last chosen profile.
pub const PREFS_FILE: &str = "dfm.json";

/// The last finished manufacturability check of a board (session state – not saved with the board).
#[derive(Debug, Clone)]
pub struct LastDfm {
    pub result: DfmResult,
    pub profile: Profile,
    pub ms: f64,
    /// `Some` = the fabrication files of a folder were checked (Q-151), not the board.
    pub files: Option<FabSource>,
    /// The report file written after the run.
    pub report: Option<std::path::PathBuf>,
}

/// The fabrication files a check read (Q-151).
#[derive(Debug, Clone, PartialEq)]
pub struct FabSource {
    pub folder: String,
    /// What each file of the folder was read as.
    pub files: Vec<tr_check::fab::FabFileUse>,
    /// Q-357: the files are open in this fabrication tab (its key): the markers and jumps are there.
    pub view: Option<String>,
}

/// What the worker sends back: the result and, for a file check, the board read from the files and what was read.
type Done = Result<(DfmResult, Option<(Arc<tr_model::Board>, FabSource)>), String>;

/// State of the open DFM Check window.
#[derive(Debug, Clone)]
pub struct DfmDialog {
    pub doc: String,
    pub profiles: Vec<Profile>,
    /// User profile files that could not be used: `<path>: <reason>`.
    pub problems: Vec<String>,
    /// Index into [`DfmDialog::profiles`].
    pub chosen: usize,
    /// Q-151: check the fabrication files of [`DfmDialog::folder`] instead of the board.
    pub files: bool,
    pub folder: String,
    /// Write the report file after the run.
    pub report: bool,
    /// Q-357: the files of this fabrication tab (its key) are checked, no board.
    pub view: Option<String>,
}

/// What a run checks.
enum Source {
    Board(Arc<tr_model::Board>),
    /// Files of a folder, for the open board.
    Folder(Arc<tr_model::Board>, String),
    /// The files of an open fabrication tab: key and folder.
    View(Arc<tr_check::fab_view_data::FabSet>, String, String),
}

/// A running check.
pub struct DfmRun {
    pub doc: String,
    rx: mpsc::Receiver<Done>,
    pub(crate) cancel: Arc<AtomicBool>,
    progress: Arc<Mutex<(usize, usize, String)>>,
    started: std::time::Instant,
    profile: Profile,
    /// The checked snapshot (texts of the result refer to it); `None` = files are checked.
    board: Option<Arc<tr_model::Board>>,
    /// The fabrication tab whose files are checked (its key).
    view: Option<String>,
    /// Set when the board was read again while the check ran.
    pub(crate) moved: Vec<Arc<crate::new_ids::NewIds>>,
}

impl DfmRun {
    /// `(step, steps, what)` of the step that runs now.
    pub fn progress(&self) -> (usize, usize, String) {
        self.progress.lock().map(|p| p.clone()).unwrap_or_default()
    }
}

/// `1 error` / `3 errors`.
fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

/// The Messages lines of a finished check: the summary line, what was and was not checked, the board's
/// parameters, the notes, then one row per finding with its place.
pub fn dfm_messages(
    doc: &str,
    board: &tr_model::Board,
    last: &LastDfm,
) -> Vec<crate::messages::Message> {
    use crate::messages::{Message, Target};
    let mm = tr_model::units::to_mm;
    let res = &last.result;
    let files = last.files.as_ref();
    let mut msgs = vec![Message::plain(format!(
        "DFM Check {doc}: {}, {} – {}{} ({:.0} ms)",
        plural(res.errors(), "error"),
        plural(res.warnings(), "warning"),
        last.profile.title(),
        files
            .map(|f| format!(" – fabrication files in {}", f.folder))
            .unwrap_or_default(),
        last.ms
    ))];
    if let Some(r) = &last.report {
        msgs.push(Message::plain(format!("[Info] report: {}", r.display())));
    }
    if let Some(f) = files {
        let used: Vec<String> = f
            .files
            .iter()
            .filter(|u| !u.what.starts_with("not used"))
            .map(|u| format!("{} = {}", u.name, u.what))
            .collect();
        msgs.push(Message::plain(format!(
            "[Info] files read: {}",
            used.join(", ")
        )));
        let unused: Vec<String> = f
            .files
            .iter()
            .filter(|u| u.what.starts_with("not used"))
            .map(|u| format!("{} ({})", u.name, u.what.trim_start_matches("not used: ")))
            .collect();
        if !unused.is_empty() {
            msgs.push(Message::plain(format!(
                "[Info] files not used: {}",
                unused.join(", ")
            )));
        }
    }
    let checked: Vec<String> = res
        .summary
        .iter()
        .filter(|s| s.state == CheckState::Checked)
        .map(|s| format!("{} {}", s.check.name(), s.errors + s.warnings))
        .collect();
    msgs.push(Message::plain(format!(
        "[Info] checked: {}",
        checked.join(", ")
    )));
    let skipped = res.checked_names(CheckState::NoLimit);
    if !skipped.is_empty() {
        msgs.push(Message::plain(format!(
            "[Info] not checked – no limit in the profile: {}",
            skipped.join(", ")
        )));
    }
    let not_in = res.checked_names(CheckState::NotInFiles);
    if !not_in.is_empty() {
        msgs.push(Message::plain(format!(
            "[Info] not checked – fabrication files do not carry it: {}",
            not_in.join(", ")
        )));
    }
    let p = tr_out::fab_package::board_parameters(
        board,
        &tr_out::assembly::Variant {
            not_fitted: Default::default(),
        },
    );
    let len = |v: Option<tr_model::Coord>| match v {
        Some(v) => format!("{:.3} mm", mm(v)),
        None => "–".into(),
    };
    msgs.push(Message::plain(format!(
        "[Info] board: {} copper layer(s), {}, {} thick, smallest track {}, smallest hole {}, smallest annular ring {}",
        p.copper_layers,
        match p.size {
            Some((w, h)) => format!("{:.2} × {:.2} mm", mm(w), mm(h)),
            None => "no outline".into(),
        },
        len(p.thickness),
        len(p.min_track_width),
        len(p.min_hole),
        len(p.min_annular_ring)
    )));
    if let Some(t) = tr_check::dfm_report::balance_text(&res.copper) {
        msgs.push(Message::plain(format!("[Info] {t}")));
    }
    msgs.extend(
        res.notes
            .iter()
            .map(|n| Message::plain(format!("[Warning] {n}"))),
    );
    for f in &res.findings {
        let v = &f.violation;
        let tag = match v.severity {
            Severity::Error => "Error",
            Severity::Warning => "Warning",
        };
        msgs.push(Message::at(
            format!(
                "[{tag}] {} at ({:.3}, {:.3}) mm",
                v.message,
                mm(v.at.x - board.origin().x),
                mm(v.at.y - board.origin().y)
            ),
            match files.and_then(|f| f.view.clone()) {
                Some(key) => Target::Fabrication {
                    key,
                    at: v.at,
                    bbox: v.bbox,
                },
                None => Target::Board {
                    doc: doc.to_string(),
                    at: v.at,
                    bbox: v.bbox,
                    layer: v.layer,
                    // the objects of files read back are not the board's: a jump goes to the place only
                    objects: if files.is_some() {
                        Vec::new()
                    } else {
                        v.objects.clone()
                    },
                },
            },
        ));
    }
    msgs
}

impl TracetiumApp {
    /// The profiles a check can run with: the bundled ones and the JSON files of `<config folder>/dfm-profiles`
    /// (second value: the files that could not be used, `<path>: <reason>`).
    pub fn dfm_profiles(&self) -> (Vec<Profile>, Vec<String>) {
        let dir = self.config_dir.as_ref().map(|d| d.join(PROFILE_DIR));
        tr_check::dfm::load_profiles(dir.as_deref())
    }

    /// The stored choices of the window (`dfm.json` of the config folder): profile id, files folder, report.
    fn dfm_prefs(&self) -> serde_json::Value {
        self.config_dir
            .as_ref()
            .and_then(|d| std::fs::read_to_string(d.join(PREFS_FILE)).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_else(|| serde_json::json!({}))
    }

    /// The id of the profile the window opens with: the last one chosen in this session, else the one stored in
    /// the config folder, else none (the window takes the first profile for the board's layer count).
    fn dfm_last_profile(&self) -> Option<String> {
        if let Some(id) = &self.dfm_profile {
            return Some(id.clone());
        }
        self.dfm_prefs()
            .get("profile")?
            .as_str()
            .map(str::to_string)
    }

    /// Keep `id` (and the files folder / report choice of the window) for the next window: session, and the config
    /// folder when there is one.
    fn dfm_remember(&mut self, id: &str) {
        self.dfm_profile = Some(id.to_string());
        if let Some(dir) = &self.config_dir {
            let mut v = serde_json::json!({ "profile": id });
            if let Some(f) = &self.dfm_files_folder {
                v["folder"] = serde_json::json!(f);
            }
            if let Some(r) = self.dfm_report {
                v["report"] = serde_json::json!(r);
            }
            let _ = std::fs::create_dir_all(dir)
                .and_then(|_| std::fs::write(dir.join(PREFS_FILE), v.to_string()));
        }
    }

    /// Where File › Fabrication Outputs › Gerber Files + NC Drill writes the board's files
    /// (`<project folder>/Project Outputs for <project>/Gerber`).
    pub fn dfm_default_folder(&self) -> Option<String> {
        let p = self.project.as_ref()?;
        let prj = p.file.file_stem()?.to_string_lossy().to_string();
        Some(
            p.dir
                .join(format!("Project Outputs for {prj}"))
                .join("Gerber")
                .display()
                .to_string(),
        )
    }

    /// Tools › DFM Check…: open the window for board `doc`.
    pub fn open_dfm_dialog(&mut self, doc: &str) {
        let (profiles, problems) = self.dfm_profiles();
        let layers = self.project.as_mut().and_then(|p| {
            p.load_board(doc)
                .as_ref()
                .ok()
                .map(|lb| lb.board().copper_count())
        });
        let last = self.dfm_last_profile();
        let chosen = last
            .and_then(|id| profiles.iter().position(|p| p.id == id))
            .or_else(|| {
                layers.and_then(|n| profiles.iter().position(|p| p.copper_layers.contains(&n)))
            })
            .unwrap_or(0);
        let prefs = self.dfm_prefs();
        let folder = self
            .dfm_files_folder
            .clone()
            .or_else(|| {
                prefs
                    .get("folder")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
            })
            .or_else(|| self.dfm_default_folder())
            .unwrap_or_default();
        let report = self
            .dfm_report
            .or_else(|| prefs.get("report").and_then(|v| v.as_bool()))
            .unwrap_or(false);
        self.dfm_dialog = Some(DfmDialog {
            doc: doc.to_string(),
            profiles,
            problems,
            chosen,
            files: false,
            folder,
            report,
            view: None,
        });
    }

    /// DFM Check… of an open fabrication tab (Q-357): the same window for its files.
    pub(crate) fn open_dfm_dialog_for_files(&mut self, key: &str) {
        let Some(r) = self.fab.views.get(key).and_then(|d| d.ready()) else {
            return;
        };
        let layers = r.set.copper_count();
        let (profiles, problems) = self.dfm_profiles();
        let last = self.dfm_last_profile();
        let chosen = last
            .and_then(|id| profiles.iter().position(|p| p.id == id))
            .or_else(|| {
                profiles
                    .iter()
                    .position(|p| p.copper_layers.contains(&layers))
            })
            .unwrap_or(0);
        self.dfm_dialog = Some(DfmDialog {
            doc: crate::fab_view::title(key),
            profiles,
            problems,
            chosen,
            files: true,
            folder: String::new(),
            report: false,
            view: Some(key.to_string()),
        });
    }

    /// Check the files of the fabrication tab `key`, as it shows them (chosen functions included), against the
    /// profile `profile_id`.
    pub fn dfm_start_view(&mut self, key: &str, profile_id: &str) -> Result<(), String> {
        let d = self.fab.views.get(key).ok_or("The tab is closed.")?;
        let r = d.ready().ok_or("DFM Check: the files are not read yet")?;
        let folder = d.folder.display().to_string();
        let source = Source::View(r.set.clone(), key.to_string(), folder);
        self.dfm_start_source(&crate::fab_view::title(key), profile_id, source)
    }

    /// Start the check of board `doc` against the profile `profile_id` on a worker thread with a snapshot of the
    /// board (the model is not touched; edits made while it runs are not in the result). A run that is still going
    /// is dropped first. The error is one sentence: the board does not load, or no usable profile has that id.
    pub fn dfm_start(&mut self, doc: &str, profile_id: &str) -> Result<(), String> {
        self.dfm_start_with(doc, profile_id, None)
    }

    /// Q-151: start the check of the fabrication files in `folder` (Gerber, drill, job file) against the profile
    /// `profile_id`; the result belongs to board `doc` (its markers are drawn there). The files are read on the
    /// worker; a folder without copper files ends the run with an error in Messages.
    pub fn dfm_start_files(
        &mut self,
        doc: &str,
        folder: &str,
        profile_id: &str,
    ) -> Result<(), String> {
        if folder.trim().is_empty() {
            return Err("DFM Check: no folder of fabrication files is given".into());
        }
        self.dfm_files_folder = Some(folder.to_string());
        self.dfm_start_with(doc, profile_id, Some(folder))
    }

    fn dfm_start_with(
        &mut self,
        doc: &str,
        profile_id: &str,
        folder: Option<&str>,
    ) -> Result<(), String> {
        self.follow_moved_ids();
        let p = self.project.as_mut().ok_or("No project is open.")?;
        let lb = p.load_board(doc).as_ref().map_err(|e| e.clone())?;
        let board = Arc::new(lb.board().clone());
        let source = match folder {
            Some(f) => Source::Folder(board, f.to_string()),
            None => Source::Board(board),
        };
        self.dfm_start_source(doc, profile_id, source)
    }

    fn dfm_start_source(
        &mut self,
        doc: &str,
        profile_id: &str,
        source: Source,
    ) -> Result<(), String> {
        self.dfm_cancel();
        let (profiles, problems) = self.dfm_profiles();
        let Some(profile) = profiles.into_iter().find(|p| p.id == profile_id) else {
            let broken = problems
                .iter()
                .find(|l| l.contains(&format!("{profile_id}.json")));
            return Err(match broken {
                Some(l) => format!("DFM Check: the profile file cannot be used – {l}"),
                None => format!("DFM Check: there is no profile \"{profile_id}\""),
            });
        };
        let (board, view_key) = match &source {
            Source::Board(b) => (Some(b.clone()), None),
            Source::Folder(..) => (None, None),
            Source::View(_, key, _) => (None, Some(key.clone())),
        };
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new((0, 9, "Starting".to_string())));
        let (pf, c, pr) = (profile.clone(), cancel.clone(), progress.clone());
        let wake = Wake::new(self.egui_ctx.clone(), &cancel);
        std::thread::Builder::new()
            .name("dfm-check".into())
            .spawn(move || {
                let mut prog = |p: tr_check::batch::Progress| {
                    if let Ok(mut g) = pr.lock() {
                        *g = (p.step, p.steps, p.what.to_string());
                    }
                    wake.wake();
                };
                let reading = || {
                    if let Ok(mut g) = pr.lock() {
                        *g = (1, 9, "Reading the fabrication files".to_string());
                    }
                };
                let (fab, folder, view) = match source {
                    Source::Board(b) => {
                        let _ = tx.send(Ok((tr_check::dfm::run(&b, &pf, &c, &mut prog), None)));
                        wake.wake();
                        return;
                    }
                    Source::Folder(b, f) => {
                        reading();
                        // the open board's thickness when no job file states one
                        let thick = b.stackup().board_thickness().max(tr_model::units::mm(0.1));
                        let fab = tr_check::fab::read_fab_dir(std::path::Path::new(&f), thick);
                        (fab, f, None)
                    }
                    Source::View(set, key, f) => {
                        reading();
                        let thick = tr_model::units::mm(1.6);
                        (tr_check::fab::build_fab_board(&set, thick), f, Some(key))
                    }
                };
                let done: Done = fab.map(|fab| {
                    let mut res = tr_check::fab::run_fab(&fab, &pf, &c, &mut prog);
                    let mut read = tr_model::BoardBuilder::from_board(fab.board);
                    // the viewer draws the files where they lie; the open board needs the origin they count from
                    if view.is_none() {
                        let dir = std::path::Path::new(&folder);
                        let origin = output_origin::of_folder(dir).unwrap_or_else(|why| {
                            res.notes.push(format!(
                                "{why}: the markers may lie beside their places on the board"
                            ));
                            Point::ORIGIN
                        });
                        output_origin::onto_board(&mut res, origin);
                        // the places are told from the origin the files count from
                        read.origin(origin);
                    }
                    let src = FabSource {
                        folder,
                        files: fab.files,
                        view,
                    };
                    (res, Some((Arc::new(read.build()), src)))
                });
                let _ = tx.send(done);
                wake.wake();
            })
            .map_err(|e| format!("DFM Check {doc}: the check could not be started ({e})"))?;
        self.dfm_remember(profile_id);
        self.dfm_run = Some(DfmRun {
            doc: doc.to_string(),
            rx,
            cancel,
            progress,
            started: std::time::Instant::now(),
            profile,
            board,
            moved: Vec::new(),
            view: view_key,
        });
        Ok(())
    }

    /// Drop the running check (Esc / Cancel in the status bar): its result is never shown. The worker stops at its
    /// next step; nothing waits for it.
    pub fn dfm_cancel(&mut self) -> bool {
        match self.dfm_run.take() {
            Some(run) => {
                run.cancel.store(true, Ordering::Relaxed);
                self.messages = vec![format!(
                    "DFM Check {}: cancelled – no result (the previous result, if any, is unchanged)",
                    run.doc
                )];
                true
            }
            None => false,
        }
    }

    /// The files of the fabrication tab `key` are read again: a check of the former ones ends without a result.
    pub(crate) fn dfm_cancel_files(&mut self, key: &str) {
        let of_key = |r: &DfmRun| r.view.as_deref() == Some(key);
        if self.dfm_run.as_ref().is_some_and(of_key) {
            self.dfm_cancel();
        }
    }

    /// Start of a frame: take the finished result of the worker, or cancel the run on Esc (an Esc that belongs to
    /// a dialog in front was already taken).
    pub(crate) fn dfm_poll(&mut self, ctx: &egui::Context) {
        if self.dfm_run.is_none() {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.dfm_cancel();
            return;
        }
        self.dfm_take(false);
        if self.dfm_run.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }

    /// Take the result of the running check if it is done, without waiting (the MCP pump, Q-151).
    pub fn dfm_poll_now(&mut self) {
        self.dfm_take(false);
    }

    /// Wait for the running check and show its result (scripts, tools and tests; the UI polls instead). False = no
    /// run.
    pub fn dfm_wait(&mut self) -> bool {
        let had = self.dfm_run.is_some();
        self.dfm_take(true);
        had
    }

    fn dfm_take(&mut self, block: bool) {
        self.follow_moved_ids();
        let Some(run) = self.dfm_run.as_ref() else {
            return;
        };
        let got = if block {
            run.rx.recv().map_err(|_| mpsc::TryRecvError::Disconnected)
        } else {
            run.rx.try_recv()
        };
        match got {
            Ok(Ok((res, fab))) => {
                let run = self.dfm_run.take().expect("run");
                if res.cancelled {
                    return;
                }
                let ms = run.started.elapsed().as_secs_f64() * 1000.0;
                match (fab, &run.board) {
                    (Some((board, src)), _) => {
                        self.dfm_finish_with(&run.doc, &board, run.profile, res, ms, Some(src))
                    }
                    (None, Some(board)) => {
                        self.dfm_finish(&run.doc, board, run.profile, res, ms);
                        self.finished_follows(crate::new_ids::Finished::Dfm, &run.doc, &run.moved);
                    }
                    (None, None) => {}
                }
            }
            Ok(Err(e)) => {
                let run = self.dfm_run.take().expect("run");
                self.messages = vec![format!("[Error] DFM Check {}: {e}", run.doc)];
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                let run = self.dfm_run.take().expect("run");
                self.messages = vec![format!(
                    "[Error] DFM Check {}: the check stopped without a result",
                    run.doc
                )];
            }
        }
    }

    /// Show a finished result of board `doc` (`board` = what was checked): keep it for the markers, fill Messages,
    /// raise the toast. A re-run replaces the previous result.
    pub(crate) fn dfm_finish(
        &mut self,
        doc: &str,
        board: &tr_model::Board,
        profile: Profile,
        res: DfmResult,
        ms: f64,
    ) {
        self.dfm_finish_with(doc, board, profile, res, ms, None)
    }

    pub(crate) fn dfm_finish_with(
        &mut self,
        doc: &str,
        board: &tr_model::Board,
        profile: Profile,
        res: DfmResult,
        ms: f64,
        files: Option<FabSource>,
    ) {
        let mut last = LastDfm {
            result: res,
            profile,
            ms,
            files,
            report: None,
        };
        let mut report_error = None;
        let view = last.files.as_ref().and_then(|f| f.view.clone());
        if self.dfm_report == Some(true) && view.is_none() {
            match self.write_dfm_report(doc, board, &last) {
                Ok(p) => last.report = Some(p),
                Err(e) => report_error = Some(e),
            }
        }
        let msgs = dfm_messages(doc, board, &last);
        let (errors, warnings) = (last.result.errors(), last.result.warnings());
        if let Some(key) = view {
            match self.fab.views.get_mut(&key).and_then(|d| d.ready_mut()) {
                Some(r) => r.dfm = Some(last),
                // the tab was closed while the check ran: nobody asks for its result any more
                None => return,
            }
        } else if let Some(p) = self.project.as_mut() {
            p.dfm.insert(doc.to_string(), last);
        }
        let mut msgs = msgs;
        if let Some(e) = report_error {
            msgs.insert(
                1,
                crate::messages::Message::plain(format!("[Error] DFM report not written: {e}")),
            );
        }
        self.set_messages(msgs);
        self.toast = Some(crate::toast::check_finished("DFM", errors, warnings));
    }

    /// The report page of a finished check: `<project folder>/Project Outputs for <project>/DFM Check -
    /// <board>.html`.
    fn write_dfm_report(
        &self,
        doc: &str,
        board: &tr_model::Board,
        last: &LastDfm,
    ) -> Result<std::path::PathBuf, String> {
        let p = self.project.as_ref().ok_or("no project is open")?;
        let prj = p
            .file
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let dir = p.dir.join(format!("Project Outputs for {prj}"));
        let path = dir.join(tr_check::dfm_report::file_name(doc));
        let date = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
        let page = tr_check::dfm_report::html(
            board,
            &tr_check::dfm_report::DfmReportInfo {
                board: tab_name(doc),
                project: &prj,
                date: &date,
                elapsed_ms: Some(last.ms),
                files: last.files.as_ref().map(|f| f.folder.as_str()),
            },
            &last.profile,
            &last.result,
        );
        std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(&path, page))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    }

    /// Tools › Reset DFM Markers: forget the last DFM result of board `doc` – its markers disappear and its rows
    /// leave Messages. Returns whether there was a result.
    pub fn reset_dfm_markers(&mut self, doc: &str) -> bool {
        let had = self
            .project
            .as_mut()
            .is_some_and(|p| p.dfm.remove(doc).is_some());
        let head = format!("DFM Check {doc}:");
        if self.messages.first().is_some_and(|m| m.starts_with(&head)) {
            self.set_messages(Vec::new());
        }
        if let Some(ctx) = &self.egui_ctx {
            if crate::messages::focus(ctx).is_some_and(|f| f.doc == doc) {
                crate::messages::set_focus(ctx, None);
            }
        }
        had
    }

    /// Status-bar part of a running check: step text and Cancel.
    pub(crate) fn dfm_status(&mut self, ui: &mut egui::Ui) {
        let Some(run) = self.dfm_run.as_ref() else {
            return;
        };
        let (step, steps, what) = run.progress();
        ui.separator();
        ui.add(egui::Spinner::new().size(12.0));
        ui.label(format!(
            "DFM Check {}: step {step} of {steps} – {what} (Esc cancels)",
            tab_name(&run.doc)
        ));
        if ui.small_button("Cancel DFM check").clicked() {
            self.dfm_cancel();
        }
    }

    /// The DFM Check window.
    pub(crate) fn dfm_window(&mut self, ui: &mut egui::Ui) {
        let Some(w) = self.dfm_dialog.as_ref() else {
            return;
        };
        let doc = w.doc.clone();
        let view = w.view.clone();
        let profiles = w.profiles.clone();
        let problems = w.problems.clone();
        let mut chosen = w.chosen.min(profiles.len().saturating_sub(1));
        let (mut files, mut folder_text, mut report) = (w.files, w.folder.clone(), w.report);
        let folder = self
            .config_dir
            .as_ref()
            .map(|d| d.join(PROFILE_DIR).display().to_string());
        let (mut open, mut run, mut close) = (true, false, false);
        let dlg = dialog_window(ui.ctx(), format!("DFM Check – {}", tab_name(&doc)))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(520.0)
            .show(ui.ctx(), |ui| {
                match &view {
                    Some(_) => ui.label(format!("Files: {doc}")),
                    None => ui.label(format!("Board: {}", tab_name(&doc))),
                };
                ui.label(
                    "Checks the board against what a PCB maker's process can build. Offline: nothing is uploaded.",
                );
                ui.separator();
                if view.is_none() {
                    what_to_check(ui, &mut files, &mut folder_text, &mut report);
                    ui.separator();
                }
                let Some(cur) = profiles.get(chosen).cloned() else {
                    ui.colored_label(
                        crate::theme::palette(ui.ctx()).err,
                        "No maker profile is available.",
                    );
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                    return;
                };
                let title = |p: &Profile| {
                    if p.user {
                        format!("{} (user)", p.title())
                    } else {
                        p.title()
                    }
                };
                ui.horizontal(|ui| {
                    ui.label("Profile");
                    egui::ComboBox::from_id_salt("dfm_profile")
                        .selected_text(title(&cur))
                        .width(300.0)
                        .show_ui(ui, |ui| {
                            for (i, p) in profiles.iter().enumerate() {
                                ui.selectable_value(&mut chosen, i, title(p));
                            }
                        })
                        .response
                        .on_hover_text(
                            "The maker process whose limits the board is checked against. The values are in the profile file; the maker's capability page is linked below.",
                        );
                });
                let layers: Vec<String> = cur.copper_layers.iter().map(|n| n.to_string()).collect();
                ui.label(format!(
                    "For {}-layer boards · {}",
                    layers.join(" / "),
                    cur.trust_text()
                ));
                if cur.unverified() {
                    ui.colored_label(
                        crate::theme::palette(ui.ctx()).wrn,
                        "Not verified: compare the limits below with the maker's capability page before you order.",
                    );
                }
                if let Some(url) = &cur.capability_page {
                    // Q-160: where to compare the values; opens the browser only when the user clicks it
                    ui.hyperlink_to(format!("Capability page of {}: {url}", cur.name), url)
                        .on_hover_text("Opens the maker's page in your web browser");
                }
                if !cur.note.is_empty() {
                    ui.label(egui::RichText::new(&cur.note).weak().small());
                }
                // N-068: the bundled profiles are the makers' standard (base price) processes only
                ui.label(SPECIAL_BOARD_NOTE);
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(330.0)
                    .show(ui, |ui| {
                        egui::Grid::new("dfm_limits")
                            .num_columns(3)
                            .striped(true)
                            .show(ui, |ui| {
                                ui.strong("Check");
                                ui.strong("Minimum");
                                ui.strong("Recommended");
                                ui.end_row();
                                for c in DfmCheck::ALL {
                                    let hover = format!("{}: {}", c.name(), c.what());
                                    ui.label(c.name()).on_hover_text(&hover);
                                    match cur.limits.texts(c) {
                                        Some((min, rec, unverified)) => {
                                            let min = if unverified {
                                                format!("{min} (not verified)")
                                            } else {
                                                min
                                            };
                                            ui.label(min).on_hover_text(&hover);
                                            ui.label(if rec.is_empty() { "–".into() } else { rec })
                                                .on_hover_text(&hover);
                                        }
                                        None => {
                                            ui.label("not checked").on_hover_text(
                                                "The profile has no limit for this check – it is not run",
                                            );
                                            ui.label("–");
                                        }
                                    }
                                    ui.end_row();
                                }
                            });
                    });
                for l in &problems {
                    ui.colored_label(
                        crate::theme::palette(ui.ctx()).err,
                        format!("Profile file not used – {l}"),
                    );
                }
                if let Some(f) = &folder {
                    ui.label(
                        egui::RichText::new(format!("Your own profiles: JSON files in {f}"))
                            .weak()
                            .small(),
                    );
                }
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .button("Run DFM Check")
                        .on_hover_text(
                            "Check the board against the profile; the findings are listed in Messages and marked on the board (Enter)",
                        )
                        .clicked()
                    {
                        run = true;
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
            });
        // Enter = the default button while this window is the one in front and no field is edited
        let front = dlg.as_ref().is_some_and(|r| {
            ui.ctx()
                .memory(|m| m.areas().top_layer_id(egui::Order::Middle))
                == Some(r.response.layer_id)
        });
        if front
            && !profiles.is_empty()
            && !ui.ctx().egui_wants_keyboard_input()
            && ui.input(|i| i.key_pressed(egui::Key::Enter))
        {
            run = true;
        }
        esc_closes(ui.ctx(), &dlg, &mut open);
        if let Some(w) = self.dfm_dialog.as_mut() {
            w.chosen = chosen;
            w.files = files;
            w.folder = folder_text.clone();
            w.report = report;
        }
        if run {
            if let Some(p) = profiles.get(chosen) {
                self.dfm_dialog = None;
                if view.is_none() {
                    self.dfm_report = Some(report);
                }
                let id = p.id.clone();
                let started = if let Some(key) = &view {
                    self.dfm_start_view(key, &id)
                } else if files {
                    self.dfm_start_files(&doc, folder_text.trim(), &id)
                } else {
                    self.dfm_start(&doc, &id)
                };
                if let Err(e) = started {
                    self.messages = vec![format!("[Error] {e}")];
                }
            }
        } else if !open || close {
            self.dfm_dialog = None;
        }
    }
}

/// The part of the window that chooses between the board and the files of a folder, and the report option.
fn what_to_check(ui: &mut egui::Ui, files: &mut bool, folder_text: &mut String, report: &mut bool) {
    // Q-151: what is checked – the design, or the files the maker receives
    ui.horizontal(|ui| {
        ui.label("Check");
        ui.radio_value(files, false, "The board design")
            .on_hover_text("The board as it is open now");
        ui.radio_value(files, true, "Fabrication files in a folder")
            .on_hover_text(
                "Gerber, drill and Gerber job files (as File › Fabrication Outputs › Gerber Files + NC Drill writes them) are read back and checked – what the maker receives",
            );
    });
    if *files {
        ui.horizontal(|ui| {
            ui.label("Folder");
            ui.add(
                egui::TextEdit::singleline(folder_text)
                    .desired_width(380.0)
                    .hint_text("folder with the Gerber and drill files"),
            )
            .on_hover_text("The folder whose Gerber (.gbr / .gtl …), drill (.drl) and job (.gbrjob) files are checked");
        });
        let exists = std::path::Path::new(folder_text.trim()).is_dir();
        if !exists {
            ui.colored_label(
                crate::theme::palette(ui.ctx()).err,
                "The folder does not exist – write the files first (File › Fabrication Outputs › Gerber Files + NC Drill) or type another folder.",
            );
        } else {
            ui.label(
                egui::RichText::new(
                    "The findings are marked on this board (same coordinates). A finding's jump goes to its place; the files' objects are not the board's.",
                )
                .weak()
                .small(),
            );
        }
    }
    ui.checkbox(report, "Report file")
        .on_hover_text("After the run, write the result as an HTML page: Project Outputs for <project> / DFM Check - <board>.html");
}

/// Marker points of a result whose layer is shown (a finding without a layer – a hole – is always shown), with
/// the severity.
pub fn marker_points(last: &LastDfm, visible: &dyn Fn(Layer) -> bool) -> Vec<(Point, Severity)> {
    let mut seen = std::collections::HashSet::new();
    last.result
        .findings
        .iter()
        .map(|f| &f.violation)
        .filter(|v| v.layer.is_none_or(visible))
        // errors come first in the list: a place with both keeps the error
        .filter(|v| seen.insert(v.at))
        .map(|v| (v.at, v.severity))
        .collect()
}

fn count_id(doc: &str) -> egui::Id {
    egui::Id::new(("dfm_marker_count", doc))
}

/// Number of (error, warning) markers the last frame drew on board `doc` (inside the view), for tests and
/// ui-scripts.
pub fn painted(ctx: &egui::Context, doc: &str) -> (usize, usize) {
    ctx.data(|d| d.get_temp::<(usize, usize)>(count_id(doc)))
        .unwrap_or((0, 0))
}

/// Draw the DFM markers of board `doc` over its canvas: a diamond with a dot, the same size at every zoom – the
/// error colour for an error, the warning colour for a warning (the design rule check's markers are rings with a
/// cross).
pub fn paint(
    ui: &egui::Ui,
    painter: &egui::Painter,
    screen: egui::Rect,
    to_screen: &dyn Fn(Point) -> egui::Pos2,
    doc: &str,
    last: Option<&LastDfm>,
    visible: &dyn Fn(Layer) -> bool,
) {
    let (mut e, mut w) = (0usize, 0usize);
    if let Some(last) = last {
        let pal = crate::theme::palette(ui.ctx());
        let screen = screen.expand(8.0);
        for (at, sev) in marker_points(last, visible) {
            let c = to_screen(at);
            if !screen.contains(c) {
                continue;
            }
            let colour = match sev {
                Severity::Error => {
                    e += 1;
                    pal.err
                }
                Severity::Warning => {
                    w += 1;
                    pal.wrn
                }
            };
            let r = 7.0;
            let pts = vec![
                c + egui::vec2(0.0, -r),
                c + egui::vec2(r, 0.0),
                c + egui::vec2(0.0, r),
                c + egui::vec2(-r, 0.0),
            ];
            painter.add(egui::Shape::closed_line(
                pts.clone(),
                egui::Stroke::new(3.5, egui::Color32::from_black_alpha(150)),
            ));
            painter.add(egui::Shape::closed_line(
                pts,
                egui::Stroke::new(1.5, colour),
            ));
            painter.circle_filled(c, 1.8, colour);
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(count_id(doc), (e, w)));
}

/// Hover text of the DFM markers within [`crate::violations::HOVER_PX`] of `pointer`: a heading
/// `DFM · <check> (<profile>)` and the message, at most five findings, then `… and n more`.
pub fn hover_lines(
    last: Option<&LastDfm>,
    visible: &dyn Fn(Layer) -> bool,
    to_screen: &dyn Fn(Point) -> egui::Pos2,
    pointer: egui::Pos2,
) -> Vec<String> {
    let Some(last) = last else {
        return Vec::new();
    };
    let near: Vec<_> = last
        .result
        .findings
        .iter()
        .filter(|f| f.violation.layer.is_none_or(visible))
        .filter(|f| to_screen(f.violation.at).distance(pointer) <= crate::violations::HOVER_PX)
        .collect();
    let mut out = Vec::new();
    for f in near.iter().take(5) {
        out.push(format!(
            "DFM · {} ({})",
            f.check.name(),
            last.profile.title()
        ));
        out.push(f.violation.message.clone());
    }
    if near.len() > 5 {
        out.push(format!("… and {} more", near.len() - 5));
    }
    out
}
