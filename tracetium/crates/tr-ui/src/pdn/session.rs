//! `Run Analysis` in the application (docs/pdn-ui.md, section 3.5): the worker thread and its progress, the result of
//! each board and whether it still fits the board, the rows in Messages and the report file.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};

use tr_pdn::{PinRef, Point};
use tr_pdn_report::{LimitBases, LimitBasis, ReportInfo};
use tr_pdn_tree::settings::{Detail, Limit, LimitEstimate, PowerNetwork};
use tr_render::power_map::PowerScene;

use super::change::Change;
use super::map::Drawn;
use super::run::{self, Analysis, Inputs, RunError, Stage, WayOut, UNITS_PER_M};
use super::setup::Basis;
use super::tables::{self, Place};
use super::view::{Step, View};
use crate::messages::{Message, Target};
use crate::toast::{Toast, ToastKind};
use crate::{tab_name, Tab, TracetiumApp};

/// Start of the summary line in Messages; the panel reads the source of its rows from it.
const HEAD: &str = "Power Analysis ";

/// A calculation under way.
pub struct Running {
    pub board: String,
    rx: mpsc::Receiver<Option<Result<Analysis, RunError>>>,
    cancel: Arc<AtomicBool>,
    stage: Arc<Mutex<Stage>>,
}

impl Running {
    pub fn stage(&self) -> Stage {
        self.stage.lock().map_or(Stage::Copper, |s| *s)
    }
}

/// The state of the board and its setup a result was last compared with.
struct Seen {
    revision: u64,
    doc: Option<PowerNetwork>,
    basis: Arc<Basis>,
}

/// The finished result of a board.
pub struct Done {
    pub analysis: Arc<Analysis>,
    /// The board or an input is not what was calculated.
    pub outdated: bool,
    seen: Option<Seen>,
    /// The map as it was painted last.
    pub(super) drawn: Option<Drawn>,
}

impl Done {
    /// The map as it was painted last.
    pub fn scene(&self) -> Option<Arc<PowerScene>> {
        self.drawn.as_ref()?.scene.as_ref().ok().cloned()
    }
}

/// What the runs of one board have left.
#[derive(Default)]
pub struct Outcome {
    pub done: Option<Done>,
    /// Why the last run gave no result; the result before it stays.
    pub error: Option<RunError>,
}

/// The runs of the open project.
#[derive(Default)]
pub struct Runs {
    pub running: Option<Running>,
    pub(super) by_board: BTreeMap<String, Outcome>,
}

impl Runs {
    pub fn outcome(&self, board: &str) -> Option<&Outcome> {
        self.by_board.get(board)
    }

    pub fn done(&self, board: &str) -> Option<&Done> {
        self.outcome(board)?.done.as_ref()
    }

    /// Keeps why a run of the board gave no result; the result before it stays.
    pub fn set_error(&mut self, board: &str, e: RunError) {
        self.by_board.entry(board.to_string()).or_default().error = Some(e);
    }

    /// The stage of the run of this board.
    pub fn stage(&self, board: &str) -> Option<Stage> {
        let run = self.running.as_ref().filter(|r| r.board == board)?;
        Some(run.stage())
    }

    /// Stops the run under way; its result is never shown. The worker ends at its next step, nothing waits for it.
    fn stop(&mut self) -> Option<String> {
        let run = self.running.take()?;
        run.cancel.store(true, Ordering::Relaxed);
        Some(run.board)
    }
}

impl Drop for Runs {
    fn drop(&mut self) {
        self.stop();
    }
}

impl TracetiumApp {
    /// Starts the analysis of a board on a worker thread, with the board and the setup as they are now. A run under
    /// way is dropped. `Err`: what is missing.
    pub fn run_power_analysis(&mut self, board: &str) -> Result<(), String> {
        let basis = self.power_basis(board)?;
        let doc = match self.power_setup(board)?.cloned() {
            Some(d) => d,
            None => self.blank_power_setup(board),
        };
        let view = View::new(board, doc, basis);
        if !view.blockers.is_empty() {
            let all: Vec<&str> = view.blockers.iter().map(|b| b.text.as_str()).collect();
            return Err(all.join("\n"));
        }
        let p = self.project.as_mut().ok_or("Open a project first")?;
        let lb = p.load_board(board).as_ref().map_err(|e| e.clone())?;
        self.pdn.runs.stop();
        let inputs = match Inputs::new(&view.doc, &view.basis.netlist, lb.board()) {
            Ok(i) => i,
            Err(e) => {
                self.power_failed(board, e);
                return Ok(());
            }
        };
        let snapshot = Arc::new(lb.board().clone());
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stage = Arc::new(Mutex::new(Stage::Copper));
        let ctx = self.egui_ctx.clone();
        let (c, s) = (cancel.clone(), stage.clone());
        std::thread::Builder::new()
            .name("power-analysis".into())
            .spawn(move || {
                let repaint = || {
                    if let Some(ctx) = &ctx {
                        ctx.request_repaint();
                    }
                };
                let tell = |now: Stage| {
                    if let Ok(mut s) = s.lock() {
                        *s = now;
                    }
                    repaint();
                };
                // the receiver is gone after a cancel
                let _ = tx.send(run::analyse(snapshot, inputs, &c, &tell));
                repaint();
            })
            .map_err(|e| format!("the calculation could not be started ({e})"))?;
        let outcome = self.pdn.runs.by_board.entry(board.to_string());
        outcome.or_default().error = None;
        self.pdn.runs.running = Some(Running {
            board: board.to_string(),
            rx,
            cancel,
            stage,
        });
        Ok(())
    }

    /// Drops the run under way (Esc, `Cancel`). The result before it stays.
    pub fn cancel_power_analysis(&mut self) -> bool {
        let Some(board) = self.pdn.runs.stop() else {
            return false;
        };
        let text = format!("{HEAD}{}: cancelled", tab_name(&board));
        self.messages.push(text);
        true
    }

    /// Start of a frame: takes the result of the worker, stops it on Esc, and compares the results with their boards.
    pub(crate) fn power_poll(&mut self, ctx: &egui::Context) {
        if self.pdn.runs.running.is_some() {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                self.cancel_power_analysis();
            } else {
                self.power_take(false);
            }
        }
        if self.pdn.runs.running.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
        let boards = self.pdn.runs.by_board.iter();
        let done: Vec<String> = boards
            .filter(|(_, o)| o.done.is_some())
            .map(|(b, _)| b.clone())
            .collect();
        for b in done {
            self.compare_power_result(&b);
        }
    }

    /// Waits for the run under way and shows its result (scripts, tools and tests; the window polls instead). False:
    /// there was none.
    pub fn wait_power_analysis(&mut self) -> bool {
        let had = self.pdn.runs.running.is_some();
        self.power_take(true);
        had
    }

    fn power_take(&mut self, block: bool) {
        let Some(run) = self.pdn.runs.running.as_ref() else {
            return;
        };
        let got = match block {
            true => run.rx.recv().map_err(|_| mpsc::TryRecvError::Disconnected),
            false => run.rx.try_recv(),
        };
        if matches!(got, Err(mpsc::TryRecvError::Empty)) {
            return;
        }
        let board = run.board.clone();
        self.pdn.runs.running = None;
        match got {
            Ok(Some(Ok(a))) => self.power_finished(&board, a),
            Ok(Some(Err(e))) => self.power_failed(&board, e),
            Ok(None) => {} // cancelled
            Err(_) => {
                let text = "The calculation stopped without a result".to_string();
                self.power_failed(&board, RunError { text, way: None });
            }
        }
    }

    fn power_failed(&mut self, board: &str, e: RunError) {
        let name = tab_name(board);
        self.set_messages(vec![
            Message::plain(format!("{HEAD}{name}: no result")),
            Message::plain(format!("[Error] {}", e.text)),
        ]);
        let text = "Power analysis failed";
        self.toast = Some(
            Toast::new(text, ToastKind::Error)
                .with_action("Show", crate::toast::ToastAction::ShowMessages),
        );
        self.pdn.runs.set_error(board, e);
    }

    fn power_finished(&mut self, board: &str, a: Analysis) {
        self.set_messages(messages(board, &a));
        // a verdict against a limit nobody confirmed is a warning, not an error
        let guessed = |v: &&tr_pdn::Violation| tables::told(&a, v).estimate;
        let warnings = a.result.violations.iter().filter(guessed).count();
        let errors = a.result.violations.len() - warnings;
        self.toast = Some(
            match a
                .inputs
                .limits()
                .entries()
                .iter()
                .all(|l| l.1 == Limit::Off)
            {
                true => Toast::new(
                    "Power analysis finished · no limits set",
                    ToastKind::Warning,
                ),
                false => crate::toast::check_finished("Power analysis", errors, warnings),
            },
        );
        let outcome = self.pdn.runs.by_board.entry(board.to_string());
        *outcome.or_default() = Outcome {
            done: Some(Done {
                analysis: Arc::new(a),
                outdated: false,
                seen: None,
                drawn: None,
            }),
            error: None,
        };
        if self.power_board().as_deref() == Some(board) {
            self.pdn.panel.step = Step::Results;
        }
    }

    /// Marks the result `Outdated` while the board or the setup is not the one it was calculated from.
    fn compare_power_result(&mut self, board: &str) {
        let boards = self.project.as_ref().map(|p| &p.boards);
        let Some(Ok(lb)) = boards.and_then(|b| b.get(board)) else {
            return;
        };
        // half a move is no state of the board
        if lb.ed.dragging() {
            return;
        }
        let revision = lb.ed.revision;
        let Ok(basis) = self.power_basis(board) else {
            return;
        };
        let doc = self.power_setup(board).ok().flatten().cloned();
        let boards = self.project.as_ref().map(|p| &p.boards);
        let (Some(Ok(lb)), Some(done)) = (
            boards.and_then(|b| b.get(board)),
            (self.pdn.runs.by_board.get_mut(board)).and_then(|o| o.done.as_mut()),
        ) else {
            return;
        };
        let same = done.seen.as_ref().is_some_and(|s| {
            s.revision == revision && s.doc == doc && Arc::ptr_eq(&s.basis, &basis)
        });
        if same {
            return;
        }
        let now = doc
            .as_ref()
            .and_then(|d| Inputs::new(d, &basis.netlist, lb.board()).ok());
        done.outdated =
            now.as_ref() != Some(&done.analysis.inputs) || *lb.board() != *done.analysis.board;
        done.seen = Some(Seen {
            revision,
            doc,
            basis,
        });
    }

    /// Tools › Clear Power Map: forgets the result of a board with its map and its rows in Messages. The setup stays.
    pub fn clear_power_result(&mut self, board: &str) -> bool {
        let Some(outcome) = self.pdn.runs.by_board.remove(board) else {
            return false;
        };
        let head = format!("{HEAD}{}:", tab_name(board));
        if self.messages.first().is_some_and(|m| m.starts_with(&head)) {
            self.set_messages(Vec::new());
        }
        if self.pdn.panel.step == Step::Results {
            self.pdn.panel.step = Step::Limits;
        }
        outcome.done.is_some()
    }

    /// Shows a place of a result on the board; the panel keeps the keys.
    pub(super) fn show_power_place(&mut self, board: &str, place: Place) {
        self.show_target(target(board, place));
        self.activate_tab(&Tab::PowerAnalysis);
    }

    /// The way out of an error.
    pub(super) fn power_way_out(&mut self, board: &str, way: WayOut) {
        match way {
            WayOut::ShowGap(pins) => self.show_power_gap(board, &pins),
            WayOut::Coarse => {
                self.change_power_setup(board, Change::Detail(Detail::Coarse));
                self.start_power_run(board);
            }
        }
    }

    /// `Run Analysis`; what keeps it from starting goes to Messages.
    pub(super) fn start_power_run(&mut self, board: &str) {
        if let Err(e) = self.run_power_analysis(board) {
            let lines = e.lines().map(|l| format!("[Error] Power Analysis: {l}"));
            self.messages.extend(lines);
        }
    }

    fn show_power_gap(&mut self, board: &str, pins: &[PinRef]) {
        let boards = self.project.as_ref().map(|p| &p.boards);
        let Some(Ok(lb)) = boards.and_then(|b| b.get(board)) else {
            return;
        };
        let pads: Vec<_> = pins
            .iter()
            .flat_map(|p| {
                super::panel::pads(lb.board(), &p.component, std::slice::from_ref(&p.pin))
            })
            .collect();
        let Some(place) = tables::object_place(lb.board(), pads.clone()) else {
            self.messages
                .push("The board has no longer the pins of this error".into());
            return;
        };
        self.show_power_place(board, place);
        // a jump selects the components of the pads; here it is about the pads
        if let Some(p) = self.project.as_mut() {
            p.board_selection.insert(board.to_string(), pads);
        }
    }

    /// `Write Report…`: the page `Power Analysis - <board>.html` in the output folder of the project.
    pub fn write_power_report(&mut self, board: &str) -> Result<PathBuf, String> {
        let p = self.project.as_ref().ok_or("Open a project first")?;
        let done = self.pdn.runs.done(board).ok_or("Run the analysis first")?;
        let a = &done.analysis;
        let stem = p.file.file_stem().map(|s| s.to_string_lossy().to_string());
        let project = stem.unwrap_or_default();
        let limits = a.inputs.limits().entries();
        let origin = a.board.origin();
        let info = ReportInfo {
            board: tab_name(board).to_string(),
            project: project.clone(),
            date: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
            version: format!("Tracetium {} ({})", crate::VERSION, crate::COMMIT),
            detail: format!("{:?}", a.inputs.detail),
            outdated: done.outdated,
            origin: Point::new(origin.x as f64 / UNITS_PER_M, origin.y as f64 / UNITS_PER_M),
            net_names: BTreeMap::new(),
            layer_names: a.layers.clone(),
            limits: LimitBases {
                drop: basis(limits[0]),
                current_density: basis(limits[1]),
                barrel_current: basis(limits[2]),
            },
            temperature_assumed: a.inputs.temperature_assumed(),
        };
        let page = tr_pdn_report::html(&a.problem, &a.result, &info);
        let dir = p.dir.join(format!("Project Outputs for {project}"));
        let path = dir.join(tr_pdn_report::file_name(board));
        std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(&path, page))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    }

    pub(super) fn power_report_command(&mut self, board: &str) {
        match self.write_power_report(board) {
            Ok(path) => {
                self.messages
                    .push(format!("Power Analysis: report {}", path.display()));
                self.toast = Some(crate::toast::files_written("Power report", &[path]));
            }
            Err(e) => self
                .messages
                .push(format!("[Error] Power Analysis: report not written: {e}")),
        }
    }

    /// Status bar: the progress of a run, and the values of the map under the pointer.
    pub(crate) fn power_status(&mut self, ui: &mut egui::Ui) {
        if let Some(text) = super::map::published(ui.ctx()) {
            ui.separator();
            ui.label(text);
        }
        let Some(run) = self.pdn.runs.running.as_ref() else {
            return;
        };
        ui.separator();
        ui.add(egui::Spinner::new().size(12.0));
        ui.label(format!(
            "{HEAD}{}: {} (Esc cancels)",
            tab_name(&run.board),
            run.stage().name()
        ));
        if ui.small_button("Cancel Power Analysis").clicked() {
            self.cancel_power_analysis();
        }
    }
}

fn basis((about, limit): (LimitEstimate, Limit)) -> LimitBasis {
    if !limit.is_estimate() {
        return LimitBasis::Confirmed;
    }
    // the reason belongs to today's number; an older setup may hold another one
    let reason = match limit.value() == Some(about.value) {
        true => about.reason.to_string(),
        false => String::new(),
    };
    LimitBasis::Estimate { reason }
}

fn target(board: &str, p: Place) -> Target {
    Target::Board {
        doc: board.to_string(),
        at: p.at,
        bbox: p.bbox,
        layer: p.layer,
        objects: p.objects,
    }
}

/// The rows in Messages: the summary, then each broken limit with its place.
fn messages(board: &str, a: &Analysis) -> Vec<Message> {
    let count = |n: usize, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
    let mut out = vec![Message::plain(format!(
        "{HEAD}{}: {}, {} over a limit, {}",
        tab_name(board),
        count(a.result.rails.len(), "rail"),
        count(a.result.violations.len(), "place"),
        count(
            a.tables.get(tables::Kind::Assumptions).rows.len(),
            "assumption"
        ),
    ))];
    out.push(Message::plain(format!("[Info] {}", super::panel::DC_ONLY)));
    for v in &a.result.violations {
        let t = tables::told(a, v);
        let tag = if t.estimate { "Warning" } else { "Error" };
        let place = tables::violation_place(a, v);
        let text = format!(
            "[{tag}] {}: {} {} is over {}, {} at {}",
            v.at.net.0,
            t.what,
            t.value,
            t.limit,
            a.layer(v.at.layer),
            run::place_text(&a.board, run::model_point(v.at.at)),
        );
        out.push(Message::at(text, target(board, place)));
    }
    out
}
