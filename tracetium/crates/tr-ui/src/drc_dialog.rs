//! Design Rule Checker (Q-041 phase 5, spec §4.2): Tools › Design Rule Check… opens the window (Report Options and
//! Rules To Check), Run starts the batch check of tr-check on a worker thread with a snapshot of the board – the
//! status bar shows the step, Esc or Cancel drops the run – and the finished result is kept per board
//! ([`LastDrc`]): Messages rows, violation markers on the board (`violations.rs`), the toast and, when Create
//! Report File is on, the report page in `Project Outputs for <project>/`.
//!
//! The options are the board's own (`Board::drc_options`, the record of the board file): changing them is an edit of
//! the board – one undo step, the document becomes modified and File › Save writes them. An option or a rule type
//! this version does not act on is shown as such (never pretend); one the file cannot hold is disabled with the
//! reason.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use tr_check::{BatchOptions, BatchResult};
use tr_model::{DrcFlag, DrcList, DrcOptions, RuleType, RuleUse, RULE_TYPES};

/// The last finished design rule check of a board (session state – not saved with the board).
#[derive(Debug, Clone)]
pub struct LastDrc {
    pub result: BatchResult,
    /// What the run looked at.
    pub options: BatchOptions,
    pub ms: f64,
    /// Create Violations was on: the listed violations are drawn as markers and listed in Messages.
    pub markers: bool,
    /// The report file this run wrote.
    pub report: Option<PathBuf>,
}

/// Pages of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    ReportOptions,
    RulesToCheck,
}

/// Sort column of the Rules To Check grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortCol {
    /// Catalogue order (as opened).
    Catalogue,
    Rule,
    Category,
    Online,
    Batch,
}

/// State of the open Design Rule Checker window: a working copy of the board's options – nothing reaches the board
/// before Run or OK.
#[derive(Debug, Clone)]
pub struct DrcDialog {
    pub doc: String,
    pub page: Page,
    pub options: DrcOptions,
    /// Rule types with at least one enabled rule on the board ("Used On").
    pub used: BTreeSet<RuleType>,
    pub sort: SortCol,
    pub descending: bool,
    /// Working copy of [`crate::TracetiumApp::drc_necks`].
    pub necks: bool,
}

/// A running batch check.
pub struct DrcRun {
    pub doc: String,
    rx: mpsc::Receiver<BatchResult>,
    pub(crate) cancel: Arc<AtomicBool>,
    progress: Arc<Mutex<(usize, usize, String)>>,
    started: std::time::Instant,
    options: BatchOptions,
    /// The checked snapshot (texts of the result refer to it).
    board: Arc<tr_model::Board>,
    markers: bool,
    report: bool,
    /// Set when the board was read again while the check ran.
    pub(crate) moved: Vec<Arc<crate::new_ids::NewIds>>,
}

impl DrcRun {
    /// `(step, steps, what)` of the step that runs now.
    pub fn progress(&self) -> (usize, usize, String) {
        self.progress.lock().map(|p| p.clone()).unwrap_or_default()
    }
}

/// Whether this version acts on a report option (the others are kept in the file only).
pub fn flag_acts(f: DrcFlag) -> bool {
    matches!(
        f,
        DrcFlag::CreateReportFile
            | DrcFlag::CreateViolations
            | DrcFlag::ReportStarvedThermals
            | DrcFlag::ReportDrilledSmtPads
            | DrcFlag::ReportZeroHoleMultilayerPads
            | DrcFlag::ReportBrokenPlanes
            | DrcFlag::ReportDeadCopper
    )
}

/// The row text of a type this version has no check for (its rules are kept and saved).
pub const NOT_CHECKED_NOTE: &str = "not checked in this version";

/// Whether the tick of `ty` in `list` can be changed in this version, else the reason shown in the row.
pub fn tick_state(options: &DrcOptions, list: DrcList, ty: &RuleType) -> Result<(), &'static str> {
    let Some(info) = ty.info() else {
        return Err("unknown rule kind");
    };
    match info.usage {
        RuleUse::Config => return Err("configuration rule – nothing to check"),
        RuleUse::NotYet => return Err(NOT_CHECKED_NOTE),
        RuleUse::Checked => {}
    }
    if !options.in_file() {
        return Err("cannot be stored in this file");
    }
    if list == DrcList::Online && !tr_check::online_types().any(|t| t == *ty) {
        return Err("batch check only");
    }
    Ok(())
}

/// Right-click commands of a tick column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bulk {
    UsedOn,
    AllOn,
    AllOff,
}

impl DrcDialog {
    /// Apply a column command to every row whose tick can be changed.
    pub fn bulk(&mut self, list: DrcList, cmd: Bulk) {
        for info in RULE_TYPES {
            if tick_state(&self.options, list, &info.ty).is_err() {
                continue;
            }
            let on = match cmd {
                Bulk::AllOn => true,
                Bulk::AllOff => false,
                Bulk::UsedOn => self.used.contains(&info.ty),
            };
            self.options.set_ticked(list, &info.ty, on);
        }
    }

    /// Catalogue rows in the grid's order.
    pub fn rows(&self) -> Vec<&'static tr_model::RuleTypeInfo> {
        let mut rows: Vec<&'static tr_model::RuleTypeInfo> = RULE_TYPES.iter().collect();
        let tick = |list, i: &tr_model::RuleTypeInfo| {
            // ticked first when ascending
            match self.options.ticked(list, &i.ty) {
                Some(true) => 0u8,
                Some(false) => 1,
                None => 2,
            }
        };
        match self.sort {
            SortCol::Catalogue => {}
            SortCol::Rule => rows.sort_by_key(|i| i.name),
            SortCol::Category => rows.sort_by_key(|i| (i.category, i.name)),
            SortCol::Online => rows.sort_by_key(|i| (tick(DrcList::Online, i), i.name)),
            SortCol::Batch => rows.sort_by_key(|i| (tick(DrcList::Batch, i), i.name)),
        }
        if self.descending {
            rows.reverse();
        }
        rows
    }

    fn sort_by(&mut self, col: SortCol) {
        if self.sort == col {
            self.descending = !self.descending;
        } else {
            self.sort = col;
            self.descending = false;
        }
    }
}

fn unknown_text(o: &DrcOptions) -> Option<String> {
    let list = |l| {
        o.unknown(l)
            .iter()
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let (b, on) = (list(DrcList::Batch), list(DrcList::Online));
    if b.is_empty() && on.is_empty() {
        return None;
    }
    let part = |name: &str, s: &str| {
        if s.is_empty() {
            String::new()
        } else {
            format!(" {name}: {s}.")
        }
    };
    Some(format!(
        "The file also ticks rule kinds this version cannot name – they are kept as they are.{}{}",
        part("Batch", &b),
        part("Online", &on)
    ))
}

/// What the user chose in the window this frame.
enum Choice {
    None,
    Run,
    Ok,
    Cancel,
}

/// Asks for a frame from the worker thread of a check, to show its progress or its result – only while the run is
/// wanted: a cancelled worker goes on to its next step, and what it reports there is shown nowhere.
pub(crate) struct Wake {
    ctx: Option<egui::Context>,
    cancel: Arc<AtomicBool>,
}

impl Wake {
    pub(crate) fn new(ctx: Option<egui::Context>, cancel: &Arc<AtomicBool>) -> Self {
        Wake {
            ctx,
            cancel: cancel.clone(),
        }
    }

    pub(crate) fn wake(&self) {
        if self.cancel.load(Ordering::Relaxed) {
            return;
        }
        if let Some(ctx) = &self.ctx {
            ctx.request_repaint();
        }
    }
}

impl crate::TracetiumApp {
    /// Store new Design Rule Checker options on board `doc` as ONE undo step ("Design Rule Checker Options").
    /// Returns false (and changes nothing) when the board is not loaded, the options are the ones it already has, or
    /// the board file has no options record to keep them in (they could not be saved – never pretend).
    pub fn set_drc_options(&mut self, doc: &str, options: DrcOptions) -> bool {
        let Some(p) = self.project.as_mut() else {
            return false;
        };
        let Some(Ok(lb)) = p.boards.get_mut(doc) else {
            return false;
        };
        if !lb.board().drc_options().in_file() || lb.board().drc_options() == &options {
            return false;
        }
        lb.ed.edit_with("Design Rule Checker Options", |b| {
            b.set_drc_options(options);
        });
        true
    }

    /// Tools › Design Rule Check… (T, D): open the Design Rule Checker window for board `doc`.
    pub fn open_drc_dialog(&mut self, doc: &str) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let lb = match p.load_board(doc) {
            Ok(lb) => lb,
            Err(e) => {
                self.messages = vec![format!("[Error] {e}")];
                return;
            }
        };
        let b = lb.board();
        let used = b
            .rules()
            .iter()
            .filter(|r| r.enabled && !r.is_derived())
            .map(|r| r.rule_type())
            .collect();
        self.drc_dialog = Some(DrcDialog {
            doc: doc.to_string(),
            page: Page::RulesToCheck,
            options: b.drc_options().clone(),
            used,
            sort: SortCol::Catalogue,
            descending: false,
            necks: self.drc_necks,
        });
    }

    /// The Design Rule Checker window.
    pub(crate) fn drc_dialog_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.drc_dialog.take() else {
            return;
        };
        let loaded = self
            .project
            .as_ref()
            .is_some_and(|p| matches!(p.boards.get(&w.doc), Some(Ok(_))));
        if !loaded {
            return;
        }
        let mut open = true;
        let mut choice = Choice::None;
        let in_file = w.options.in_file();
        let dlg = crate::dialog_window(
            ui.ctx(),
            format!("Design Rule Checker – {}", crate::tab_name(&w.doc)),
        )
        .open(&mut open)
        .collapsible(false)
        .default_width(640.0)
        .default_height(520.0)
        .default_pos(egui::pos2(220.0, 110.0))
        .show(ui.ctx(), |ui| {
            ui.horizontal(|ui| {
                for (p, name) in [
                    (Page::ReportOptions, "Report Options"),
                    (Page::RulesToCheck, "Rules To Check"),
                ] {
                    if ui.selectable_label(w.page == p, name).clicked() {
                        w.page = p;
                    }
                }
            });
            ui.separator();
            if !in_file {
                ui.colored_label(
                    ui.visuals().warn_fg_color,
                    "This board file has no Design Rule Checker options record: the options cannot be stored in it. \
                     The check runs every rule type this version checks and lists up to 500 violations.",
                );
            }
            match w.page {
                Page::ReportOptions => report_options_page(ui, &mut w),
                Page::RulesToCheck => rules_page(ui, &mut w),
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui
                    .button("Run Design Rule Check")
                    .on_hover_text(
                        "Keep the options on the board and check it now, on a copy, in the background (Enter). \
                         Esc cancels a running check.",
                    )
                    .clicked()
                {
                    choice = Choice::Run;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button("Cancel")
                        .on_hover_text("Close the window; the options stay as they were (Esc)")
                        .clicked()
                    {
                        choice = Choice::Cancel;
                    }
                    if ui
                        .button("OK")
                        .on_hover_text("Keep the options on the board (one undo step) without running the check")
                        .clicked()
                    {
                        choice = Choice::Ok;
                    }
                });
            });
            // Enter = the default button (UX baseline)
            if !ui.ctx().egui_wants_keyboard_input()
                && ui.input(|i| i.key_pressed(egui::Key::Enter))
            {
                choice = Choice::Run;
            }
        });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if !open {
            choice = Choice::Cancel;
        }
        match choice {
            Choice::None => self.drc_dialog = Some(w),
            Choice::Cancel => {}
            Choice::Ok | Choice::Run => {
                self.drc_necks = w.necks;
                self.set_drc_options(&w.doc, w.options.clone());
                if matches!(choice, Choice::Run) {
                    self.drc_start(&w.doc);
                }
            }
        }
    }

    /// The batch options a run of board `b` uses now: the board's own Batch list and listing limit, plus this
    /// session's polygon-neck option.
    fn drc_batch_options(&self, b: &tr_model::Board) -> BatchOptions {
        BatchOptions {
            polygon_necks: self.drc_necks,
            ..BatchOptions::for_board(b)
        }
    }

    /// Start the batch check of board `doc` on a worker thread with a snapshot of the board (the model is not
    /// touched; edits made while it runs are not in the result). A run that is still going is dropped first.
    /// Returns false when the board does not load.
    pub fn drc_start(&mut self, doc: &str) -> bool {
        self.follow_moved_ids();
        self.drc_cancel();
        let Some(p) = self.project.as_mut() else {
            return false;
        };
        let lb = match p.load_board(doc) {
            Ok(lb) => lb,
            Err(e) => {
                self.messages = vec![format!("[Error] {e}")];
                return false;
            }
        };
        let board = Arc::new(lb.board().clone());
        let options = self.drc_batch_options(&board);
        let o = board.drc_options();
        let (markers, report) = (
            o.flag(DrcFlag::CreateViolations),
            // a board without the record has nowhere to switch the file off: no file is written for it
            o.in_file() && o.flag(DrcFlag::CreateReportFile),
        );
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(Mutex::new((0, 5, "Starting".to_string())));
        let (b, opts, c, pr) = (
            board.clone(),
            options.clone(),
            cancel.clone(),
            progress.clone(),
        );
        let wake = Wake::new(self.egui_ctx.clone(), &cancel);
        let spawned = std::thread::Builder::new()
            .name("design-rule-check".into())
            .spawn(move || {
                let res = tr_check::run_batch(&b, &opts, &c, &mut |p| {
                    if let Ok(mut g) = pr.lock() {
                        *g = (p.step, p.steps, p.what.to_string());
                    }
                    wake.wake();
                });
                let _ = tx.send(res);
                wake.wake();
            });
        if let Err(e) = spawned {
            self.messages = vec![format!(
                "[Error] Design Rule Check {doc}: the check could not be started ({e})"
            )];
            return false;
        }
        self.drc_run = Some(DrcRun {
            doc: doc.to_string(),
            rx,
            cancel,
            progress,
            started: std::time::Instant::now(),
            options,
            board,
            markers,
            report,
            moved: Vec::new(),
        });
        true
    }

    /// Drop the running check (Esc / Cancel in the status bar): its result is never shown. The worker stops at its
    /// next step; nothing waits for it.
    pub fn drc_cancel(&mut self) -> bool {
        match self.drc_run.take() {
            Some(run) => {
                run.cancel.store(true, Ordering::Relaxed);
                self.messages = vec![format!(
                    "Design Rule Check {}: cancelled – no result (the previous result, if any, is unchanged)",
                    run.doc
                )];
                true
            }
            None => false,
        }
    }

    /// Start of a frame: take the finished result of the worker, or cancel the run on Esc (an Esc that belongs to
    /// a dialog in front was already taken).
    pub(crate) fn drc_poll(&mut self, ctx: &egui::Context) {
        if self.drc_run.is_none() {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.drc_cancel();
            return;
        }
        self.drc_take(false);
        if self.drc_run.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }

    /// Wait for the running check and show its result (scripts and tests; the UI polls instead). False = no run.
    pub fn drc_wait(&mut self) -> bool {
        let had = self.drc_run.is_some();
        self.drc_take(true);
        had
    }

    fn drc_take(&mut self, block: bool) {
        self.follow_moved_ids();
        let Some(run) = self.drc_run.as_ref() else {
            return;
        };
        let got = if block {
            run.rx.recv().map_err(|_| mpsc::TryRecvError::Disconnected)
        } else {
            run.rx.try_recv()
        };
        match got {
            Ok(res) => {
                let run = self.drc_run.take().expect("run");
                let ms = run.started.elapsed().as_secs_f64() * 1000.0;
                if res.cancelled {
                    return;
                }
                self.drc_finish(
                    &run.doc,
                    &run.board,
                    run.options,
                    res,
                    ms,
                    run.markers,
                    run.report,
                );
                self.finished_follows(crate::new_ids::Finished::Drc, &run.doc, &run.moved);
            }
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => {
                let run = self.drc_run.take().expect("run");
                self.messages = vec![format!(
                    "[Error] Design Rule Check {}: the check stopped without a result",
                    run.doc
                )];
            }
        }
    }

    /// Show a finished batch result of board `doc` (`board` = what was checked): keep it for the markers, fill
    /// Messages, write the report when asked, raise the toast. A re-run replaces the previous result (KB-0087).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn drc_finish(
        &mut self,
        doc: &str,
        board: &tr_model::Board,
        options: BatchOptions,
        res: BatchResult,
        ms: f64,
        markers: bool,
        report: bool,
    ) {
        let mut msgs = crate::drc_messages_at(doc, board, &res, ms);
        if !markers {
            // Create Violations is off: counted, not listed and not drawn
            let listed = res.violations.len();
            msgs.truncate(msgs.len() - listed);
            if listed > 0 {
                msgs.push(crate::messages::Message::plain(
                    "[Info] Create Violations is off: the violations are counted, not listed and not marked"
                        .to_string(),
                ));
            }
        }
        let mut written = None;
        if report {
            match self.write_drc_report(doc, board, &options, &res, ms) {
                Ok(path) => {
                    msgs.push(crate::messages::Message::plain(format!(
                        "[Info] Report: {}",
                        path.display()
                    )));
                    written = Some(path);
                }
                Err(e) => msgs.push(crate::messages::Message::plain(format!(
                    "[Error] Report not written: {e}"
                ))),
            }
        }
        let (total, warnings) = (res.total, res.warnings.len());
        if let Some(p) = self.project.as_mut() {
            p.drc.insert(
                doc.to_string(),
                LastDrc {
                    result: res,
                    options,
                    ms,
                    markers,
                    report: written,
                },
            );
        }
        self.set_messages(msgs);
        self.toast = Some(crate::toast::check_finished("DRC", total, warnings));
    }

    /// `<project folder>/Project Outputs for <project>/Design Rule Check - <board>.html`.
    fn write_drc_report(
        &self,
        doc: &str,
        board: &tr_model::Board,
        options: &BatchOptions,
        res: &BatchResult,
        ms: f64,
    ) -> Result<PathBuf, String> {
        let p = self.project.as_ref().ok_or("no project is open")?;
        let prj_name = p
            .file
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let dir = p.dir.join(format!("Project Outputs for {prj_name}"));
        let path = dir.join(tr_check::report::file_name(doc));
        let date = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
        let page = tr_check::report::html(
            board,
            &tr_check::report::ReportInfo {
                board: crate::tab_name(doc),
                project: &prj_name,
                date: &date,
                elapsed_ms: Some(ms),
            },
            options,
            res,
        );
        std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(&path, page))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    }

    /// Tools › Reset Error Markers: forget the last check result of board `doc` – its markers disappear and its
    /// rows leave Messages. Returns whether there was a result.
    pub fn reset_error_markers(&mut self, doc: &str) -> bool {
        let had = self
            .project
            .as_mut()
            .is_some_and(|p| p.drc.remove(doc).is_some());
        let head = format!("Design Rule Check {doc}:");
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

    /// The board whose check result fills Messages now ("Run again" belongs to it).
    pub fn drc_messages_doc(&self) -> Option<String> {
        drc_doc_of(self.project.as_ref()?, &self.messages)
    }

    /// Status-bar part of a running check: step text and Cancel.
    pub(crate) fn drc_status(&mut self, ui: &mut egui::Ui) {
        let Some(run) = self.drc_run.as_ref() else {
            return;
        };
        let (step, steps, what) = run.progress();
        ui.separator();
        ui.add(egui::Spinner::new().size(12.0));
        ui.label(format!(
            "Design Rule Check {}: step {step} of {steps} – {what} (Esc cancels)",
            crate::tab_name(&run.doc)
        ));
        if ui.small_button("Cancel check").clicked() {
            self.drc_cancel();
        }
    }
}

/// The board document whose check result these Messages lines are (line 1 is the check's summary line and the
/// result is still kept).
pub fn drc_doc_of(p: &crate::project::OpenProject, lines: &[String]) -> Option<String> {
    let first = lines.first()?;
    p.drc
        .keys()
        .find(|d| first.starts_with(&format!("Design Rule Check {d}:")))
        .cloned()
}

/// Height of a page's scroll area: what the window leaves above its button row (the window is resizable), within
/// sane bounds while the window has no size yet.
fn page_height(ui: &egui::Ui) -> f32 {
    let h = ui.available_height() - 64.0;
    if h.is_finite() {
        h.clamp(200.0, 900.0)
    } else {
        320.0
    }
}

fn report_options_page(ui: &mut egui::Ui, w: &mut DrcDialog) {
    let in_file = w.options.in_file();
    egui::ScrollArea::vertical()
        .id_salt("drc_report_options")
        .max_height(page_height(ui))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for f in DrcFlag::ALL {
                let mut on = w.options.flag(f);
                ui.horizontal(|ui| {
                    let r = ui.add_enabled(in_file, egui::Checkbox::new(&mut on, f.label()));
                    if r.changed() {
                        w.options.set_flag(f, on);
                    }
                    if f == DrcFlag::CreateReportFile {
                        ui.weak("– Project Outputs for <project> / Design Rule Check - <board>.html");
                    } else if f == DrcFlag::ReportStarvedThermals {
                        let percent = w.options.starved_percent();
                        r.on_hover_text(format!(
                            "Lists every thermal relief that keeps less than {percent} % of its spokes (or none). \
                             The spokes are counted on a fresh pour of every polygon, made on a copy – the board \
                             and its stored copper are not changed. Costs one full pour per run."
                        ));
                        ui.weak(format!(
                            "– less than {percent} % of the spokes, counted on a fresh pour (a copy; the board is not changed)"
                        ));
                    } else if f == DrcFlag::ReportDrilledSmtPads {
                        ui.weak("– every surface-mount pad that has a hole");
                    } else if f == DrcFlag::ReportZeroHoleMultilayerPads {
                        ui.weak("– every multilayer (through) pad without a hole");
                    } else if f == DrcFlag::ReportBrokenPlanes {
                        r.on_hover_text(
                            "Lists every piece of a plane net's copper on a plane layer that is cut off from the \
                             largest piece of that net and still holds a pad or via. Needs Un-Routed Net ticked \
                             for Batch.",
                        );
                        ui.weak("– plane pieces with connections cut off from the rest (needs Un-Routed Net)");
                    } else if f == DrcFlag::ReportDeadCopper {
                        let a = w.options.dead_copper_min_area();
                        let mil = tr_model::units::mil(1.0) as f64;
                        r.on_hover_text(
                            "Lists pour and plane islands that touch no other copper of their net, from the \
                             area on, and every free copper object without a net (pads, texts and component \
                             copper excepted). Needs Un-Routed Net ticked for Batch.",
                        );
                        ui.weak(format!(
                            "{:.0} sq mil ({}) – islands touching no other copper, and copper without a net (needs Un-Routed Net)",
                            a / (mil * mil),
                            tr_check::copper::area_text(a)
                        ));
                    } else if !flag_acts(f) {
                        ui.weak("– kept in the file; not evaluated in this version");
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.label("Stop when");
                let mut n = w.options.stop_after();
                let r = ui.add_enabled(
                    in_file,
                    egui::DragValue::new(&mut n).speed(10.0).range(1..=100_000),
                );
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::DragValue, in_file, "Stop when violations found")
                });
                if r.changed() {
                    w.options.set_stop_after(n);
                }
                ui.label("violations found");
                ui.weak("– limits the list only; every violation is counted");
            });
            ui.separator();
            ui.label("Tracetium options (not stored in the board file)");
            ui.checkbox(
                &mut w.necks,
                "Polygon necks – pour copper thinner than the polygon's minimum width",
            )
            .on_hover_text(
                "Looks at the stored fill of every polygon pour. Slow on large boards (1–3 s measured on boards with \
                 20 000 objects); off by default.",
            );
        });
}

fn rules_page(ui: &mut egui::Ui, w: &mut DrcDialog) {
    ui.weak(
        "Online = checked after every board edit while Tools › PCB Preferences › Online DRC is on (off by \
         default); Batch = checked by Run Design Rule Check. Right-click a column title: Used On / All On / All Off.",
    );
    let mut sort = None;
    let mut bulk = None;
    let rows = w.rows();
    let arrow = |w: &DrcDialog, c: SortCol| {
        if w.sort == c {
            if w.descending {
                " ⏷"
            } else {
                " ⏶"
            }
        } else {
            ""
        }
    };
    egui::ScrollArea::both()
        .id_salt("drc_rules_to_check")
        .max_height(page_height(ui))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Grid::new("drc_rules_grid")
                .striped(true)
                .num_columns(5)
                .show(ui, |ui| {
                    for (c, name) in [
                        (SortCol::Rule, "Rule"),
                        (SortCol::Category, "Category"),
                        (SortCol::Online, "Online"),
                        (SortCol::Batch, "Batch"),
                    ] {
                        let r = ui
                            .add(egui::Button::new(format!("{name}{}", arrow(w, c))).frame(false))
                            .on_hover_text("Click: sort by this column");
                        if r.clicked() {
                            sort = Some(c);
                        }
                        let list = match c {
                            SortCol::Online => Some(DrcList::Online),
                            SortCol::Batch => Some(DrcList::Batch),
                            _ => None,
                        };
                        if let Some(list) = list {
                            r.context_menu(|ui| {
                                for (cmd, label) in [
                                    (Bulk::UsedOn, "Used On"),
                                    (Bulk::AllOn, "All On"),
                                    (Bulk::AllOff, "All Off"),
                                ] {
                                    if ui.button(format!("{name} – {label}")).clicked() {
                                        bulk = Some((list, cmd));
                                        ui.close();
                                    }
                                }
                            });
                        }
                    }
                    ui.label("");
                    ui.end_row();
                    for info in rows {
                        ui.label(info.name);
                        ui.label(info.category.name());
                        let mut note = "";
                        for (list, col) in [(DrcList::Online, "Online"), (DrcList::Batch, "Batch")]
                        {
                            let state = tick_state(&w.options, list, &info.ty);
                            let stored = w.options.ticked(list, &info.ty);
                            let mut on = stored == Some(true);
                            let r = ui
                                .add_enabled(state.is_ok(), egui::Checkbox::without_text(&mut on));
                            let label = format!("{col} {}", info.name);
                            let enabled = state.is_ok();
                            r.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::WidgetType::Checkbox,
                                    enabled,
                                    on,
                                    &label,
                                )
                            });
                            if r.changed() {
                                w.options.set_ticked(list, &info.ty, on);
                            }
                            if let Err(why) = state {
                                // the Batch reason wins (Online may only say "batch check only")
                                if note.is_empty() || list == DrcList::Batch {
                                    note = why;
                                }
                                r.on_disabled_hover_text(why);
                            }
                        }
                        if w.used.contains(&info.ty) && note == NOT_CHECKED_NOTE {
                            ui.colored_label(
                                ui.visuals().warn_fg_color,
                                "has rules on this board – not checked in this version",
                            );
                        } else {
                            ui.weak(note);
                        }
                        ui.end_row();
                    }
                });
        });
    if let Some(t) = unknown_text(&w.options) {
        ui.weak(t);
    }
    if let Some(c) = sort {
        w.sort_by(c);
    }
    if let Some((list, cmd)) = bulk {
        w.bulk(list, cmd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dialog(batch: &str, online: &str) -> DrcDialog {
        let kv = |k: &str, v: &str| (k.to_string(), v.to_string());
        DrcDialog {
            doc: "B.PcbDoc".into(),
            page: Page::RulesToCheck,
            options: DrcOptions::from_record(vec![
                kv("RECORD", "DesignRuleCheckerOptions"),
                kv("RULESETTOCHECK", batch),
                kv("ONLINERULESETTOCHECK", online),
            ]),
            used: [
                RuleType::Clearance,
                RuleType::Width,
                RuleType::ComponentClearance,
            ]
            .into_iter()
            .collect(),
            sort: SortCol::Catalogue,
            descending: false,
            necks: false,
        }
    }

    #[test]
    fn tick_states_never_pretend() {
        let d = dialog("0,16,64", "0");
        let o = &d.options;
        assert_eq!(tick_state(o, DrcList::Batch, &RuleType::Clearance), Ok(()));
        assert_eq!(tick_state(o, DrcList::Online, &RuleType::Clearance), Ok(()));
        assert_eq!(
            tick_state(o, DrcList::Batch, &RuleType::UnRoutedNet),
            Ok(())
        );
        assert_eq!(
            tick_state(o, DrcList::Online, &RuleType::UnRoutedNet),
            Err("batch check only")
        );
        assert_eq!(
            tick_state(o, DrcList::Batch, &RuleType::Creepage),
            Err(NOT_CHECKED_NOTE)
        );
        assert_eq!(
            tick_state(o, DrcList::Batch, &RuleType::PolygonConnect),
            Err("configuration rule – nothing to check")
        );
        // every type without a check says exactly that, whether its rules can be stored or not
        for info in RULE_TYPES.iter().filter(|i| i.usage == RuleUse::NotYet) {
            for list in [DrcList::Batch, DrcList::Online] {
                assert_eq!(
                    tick_state(o, list, &info.ty),
                    Err(NOT_CHECKED_NOTE),
                    "{:?}",
                    info.ty
                );
            }
        }
        assert_eq!(
            tick_state(&DrcOptions::default(), DrcList::Batch, &RuleType::Clearance),
            Err("cannot be stored in this file")
        );
        assert!(flag_acts(DrcFlag::CreateReportFile) && flag_acts(DrcFlag::CreateViolations));
        assert!(flag_acts(DrcFlag::ReportDeadCopper) && flag_acts(DrcFlag::ReportBrokenPlanes));
        assert!(!flag_acts(DrcFlag::VerifyShortingCopper));
    }

    #[test]
    fn column_commands_touch_only_rows_that_can_change() {
        let mut d = dialog("0,16,64,65", "0,16");
        d.bulk(DrcList::Batch, Bulk::AllOff);
        // 65 (Creepage Distance: no check) and 64 (no name) stay; every checked type is off
        assert_eq!(d.options.ordinals(DrcList::Batch), [64, 65]);
        d.bulk(DrcList::Batch, Bulk::UsedOn);
        // the board's rules: Clearance, Width and Component Clearance (24, checked since Q-052)
        assert_eq!(d.options.ordinals(DrcList::Batch), [0, 2, 24, 64, 65]);
        d.bulk(DrcList::Batch, Bulk::AllOn);
        let on = d.options.types(DrcList::Batch);
        for t in tr_check::checked_types() {
            assert!(on.contains(&t), "{t:?}");
        }
        // Online: Un-Routed Net is batch only – its stored tick is not touched by a column command
        d.bulk(DrcList::Online, Bulk::AllOff);
        assert_eq!(d.options.ordinals(DrcList::Online), [16]);
        d.bulk(DrcList::Online, Bulk::AllOn);
        assert!(d.options.ordinals(DrcList::Online).contains(&16));
        // every type the online check has, and the kept tick of Un-Routed Net
        assert_eq!(
            d.options.types(DrcList::Online).len(),
            tr_check::online_types().count() + 1
        );
    }

    #[test]
    fn rows_sort_by_the_clicked_column() {
        let mut d = dialog("0,2", "2");
        assert_eq!(d.rows().len(), RULE_TYPES.len());
        assert_eq!(d.rows()[0].ty, RULE_TYPES[0].ty);
        d.sort_by(SortCol::Rule);
        let names: Vec<&str> = d.rows().iter().map(|i| i.name).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);
        d.sort_by(SortCol::Rule);
        assert!(d.descending);
        assert_eq!(d.rows()[0].name, *sorted.last().unwrap());
        d.sort_by(SortCol::Batch);
        assert!(!d.descending);
        let r = d.rows();
        assert_eq!((r[0].name, r[1].name), ("Clearance", "Width"));
        d.sort_by(SortCol::Online);
        assert_eq!(d.rows()[0].name, "Width");
        assert_eq!(
            unknown_text(&dialog("0,64,67", "0").options).unwrap(),
            "The file also ticks rule kinds this version cannot name – they are kept as they are. Batch: 64, 67."
        );
        assert_eq!(unknown_text(&dialog("0", "0").options), None);
    }

    /// A worker that notices the cancel late asks for no more frames: they cost work for nothing, and on a loaded
    /// machine they kept the window from coming to rest after Esc.
    #[test]
    fn a_cancelled_check_asks_for_no_more_frames() {
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let ctx = egui::Context::default();
        let n = asked.clone();
        ctx.set_request_repaint_callback(move |_| {
            n.fetch_add(1, Ordering::Relaxed);
        });
        let cancel = Arc::new(AtomicBool::new(false));
        let wake = Wake::new(Some(ctx), &cancel);
        wake.wake();
        let shown = asked.load(Ordering::Relaxed);
        assert_eq!(shown, 1, "progress of a running check is shown");
        cancel.store(true, Ordering::Relaxed);
        wake.wake();
        assert_eq!(asked.load(Ordering::Relaxed), shown);
    }
}
