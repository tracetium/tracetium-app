//! `Run Analysis` in the application (docs/pdn-ui.md, section 3.5): the worker thread and its progress, the result of
//! each board and whether it still fits the board, the rows in Messages and the report file.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use tr_model::our_id::OurId;
use tr_pdn::{PinRef, Point};
use tr_pdn_report::{LimitBases, LimitBasis, ReportInfo};
use tr_pdn_tree::settings::{Detail, Limit, LimitEstimate, PowerNetwork};
use tr_render::power_map::PowerScene;

use super::change::Change;
use super::map::Drawn;
use super::results::NO_RESULT;
use super::run::{self, Analysis, Inputs, RunError, Stage, WayOut, UNITS_PER_M};
use super::setup::Basis;
use super::tables::{self, Place};
use super::view::{Step, View};
use crate::messages::{Message, Target};
use crate::toast::{Toast, ToastKind};
use crate::{tab_name, Tab, TracetiumApp};

/// Start of the summary line in Messages; the panel reads the source of its rows from it.
const HEAD: &str = "Power Analysis ";
/// Most calculations given up but still at work. The solver cannot be stopped half-way: one that never ends would keep
/// a processor core and its copy of the board for each new try.
const MOST_LEFT: usize = 3;

/// What a worker gives back.
pub(super) enum Output {
    Drop(Box<Analysis>),
    Impedance(Box<super::impedance::Answer>),
    Proposal(Box<super::proposal::Proposal>),
}

type Answer = Option<Result<Output, RunError>>;

/// A calculation under way.
pub struct Running {
    pub board: String,
    /// The supply net whose impedance is calculated; `None`: the voltage drop of the board.
    pub rail: Option<OurId>,
    rx: mpsc::Receiver<Answer>,
    cancel: Arc<AtomicBool>,
    stage: Arc<Mutex<Stage>>,
    worker: JoinHandle<()>,
    /// The board had a tab when the run started: closing it ends the run.
    in_tab: bool,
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
    /// The impedance by board and supply net.
    pub impedance: BTreeMap<(String, OurId), super::impedance_session::Outcome>,
    /// Workers of runs that were given up, until they end.
    left: Vec<JoinHandle<()>>,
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
        self.left.push(run.worker);
        Some(run.board)
    }

    /// Drops everything of the project that closes; workers still at work stay counted.
    pub(super) fn clear(&mut self) {
        self.stop();
        self.by_board.clear();
        self.impedance.clear();
    }

    /// Calculations given up that are still at work.
    pub fn left(&mut self) -> usize {
        self.left.retain(|w| !w.is_finished());
        self.left.len()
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
        self.start_power_job(board, move |cancel, tell| {
            let done = run::analyse(snapshot, inputs, cancel, tell)?;
            Some(done.map(|a| Output::Drop(Box::new(a))))
        })
    }

    fn start_power_job(
        &mut self,
        board: &str,
        job: impl FnOnce(&AtomicBool, &dyn Fn(Stage)) -> Answer + Send + 'static,
    ) -> Result<(), String> {
        self.start_job(board, None, job)
    }

    /// Gives a calculation of a board to a worker thread in place of the one under way.
    pub(super) fn start_job(
        &mut self,
        board: &str,
        rail: Option<OurId>,
        job: impl FnOnce(&AtomicBool, &dyn Fn(Stage)) -> Answer + Send + 'static,
    ) -> Result<(), String> {
        self.pdn.runs.stop();
        if self.pdn.runs.left() >= MOST_LEFT {
            return Err(format!(
                "{MOST_LEFT} cancelled calculations are still at work; wait for them or start Tracetium again"
            ));
        }
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stage = Arc::new(Mutex::new(Stage::Copper));
        let ctx = self.egui_ctx.clone();
        let (c, s) = (cancel.clone(), stage.clone());
        let worker = std::thread::Builder::new()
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
                let _ = tx.send(job(&c, &tell));
                repaint();
            })
            .map_err(|e| format!("the calculation could not be started ({e})"))?;
        let runs = &mut self.pdn.runs;
        match rail {
            None => runs.by_board.entry(board.to_string()).or_default().error = None,
            Some(id) => {
                let outcome = runs.impedance.entry((board.to_string(), id));
                outcome.or_default().error = None;
            }
        }
        self.pdn.runs.running = Some(Running {
            board: board.to_string(),
            rail,
            rx,
            cancel,
            stage,
            worker,
            in_tab: self.open_document_tabs().iter().any(|d| d == board),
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
        let closed = self
            .pdn
            .runs
            .running
            .as_ref()
            .is_some_and(|r| r.in_tab && !self.open_document_tabs().contains(&r.board));
        if closed {
            self.cancel_power_analysis();
        }
        if self.pdn.runs.running.is_some() {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
                self.cancel_power_analysis();
            } else {
                self.power_take(None);
            }
        }
        if self.pdn.runs.running.is_some() {
            ctx.request_repaint_after(Duration::from_millis(50));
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
    /// it has not ended in this time and goes on.
    pub fn wait_power_analysis(&mut self, most: Duration) -> bool {
        self.power_take(Some(most));
        self.pdn.runs.running.is_none()
    }

    fn power_take(&mut self, wait: Option<Duration>) {
        let Some(run) = self.pdn.runs.running.as_ref() else {
            return;
        };
        let got = match wait {
            Some(most) => run.rx.recv_timeout(most).map_err(|e| match e {
                mpsc::RecvTimeoutError::Timeout => mpsc::TryRecvError::Empty,
                mpsc::RecvTimeoutError::Disconnected => mpsc::TryRecvError::Disconnected,
            }),
            None => run.rx.try_recv(),
        };
        if matches!(got, Err(mpsc::TryRecvError::Empty)) {
            return;
        }
        let (board, rail) = (run.board.clone(), run.rail);
        self.pdn.runs.running = None;
        let answer = match got {
            Ok(Some(a)) => a,
            Ok(None) => return, // cancelled
            Err(_) => Err(RunError {
                text: "The calculation stopped without a result".into(),
                way: None,
            }),
        };
        match (answer, rail) {
            (Ok(Output::Drop(a)), _) => self.power_finished(&board, *a),
            (Ok(Output::Impedance(a)), Some(id)) => self.impedance_finished(&board, id, *a),
            (Ok(Output::Proposal(p)), Some(id)) => self.proposal_finished(&board, id, *p),
            // these start with their rail only
            (Ok(Output::Impedance(_) | Output::Proposal(_)), None) => {}
            (Err(e), Some(id)) => self.impedance_failed(&board, id, e),
            (Err(e), None) => self.power_failed(&board, e),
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
        let done = self.pdn.runs.done(board).ok_or(NO_RESULT)?;
        let a = &done.analysis;
        let limits = a.inputs.limits().entries();
        let origin = a.board.origin();
        let info = ReportInfo {
            board: tab_name(board).to_string(),
            project: self.project_stem(),
            date: today(),
            version: version(),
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
        let (rails, old) = self.impedance_of_board(board);
        let rails: Vec<_> = rails.iter().filter_map(|r| r.for_report()).collect();
        // the rails were looked up, which can load the board; the result is still there
        let a = &self.pdn.runs.done(board).ok_or(NO_RESULT)?.analysis;
        let page = tr_pdn_report::html_with_impedance(&a.problem, &a.result, &info, &rails, &old);
        self.write_output(&tr_pdn_report::file_name(board), &page)
    }

    /// Writes a file to the output folder of the project.
    pub(super) fn write_output(&self, name: &str, text: &str) -> Result<PathBuf, String> {
        let p = self.project.as_ref().ok_or("Open a project first")?;
        let dir = p
            .dir
            .join(format!("Project Outputs for {}", self.project_stem()));
        let path = dir.join(name);
        std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(&path, text))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    }

    /// Name of the project file without its extension.
    pub(super) fn project_stem(&self) -> String {
        let file = self.project.as_ref().and_then(|p| p.file.file_stem());
        file.map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default()
    }

    pub(super) fn power_report_command(&mut self, board: &str) {
        let written = self.write_power_report(board);
        self.report_written(board, written);
    }

    /// Tells of a written page, and which rails are not in it.
    pub(super) fn report_written(&mut self, board: &str, written: Result<PathBuf, String>) {
        if written.is_ok() {
            for net in self.impedance_of_board(board).1 {
                self.messages.push(format!(
                    "Impedance of {net}: outdated and not in the report; calculate it again"
                ));
            }
        }
        match written {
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

/// Date and time as they stand on a page.
pub(super) fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M").to_string()
}

pub(super) fn version() -> String {
    format!("Tracetium {} ({})", crate::VERSION, crate::COMMIT)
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

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::Queryable;
    use egui_kittest::Harness;

    const DOC: &str = "Demo.PcbDoc";
    type H = Harness<'static, TracetiumApp>;

    fn start(tag: &str) -> H {
        let dir = std::env::temp_dir().join(format!("tr-ui-pdns-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let prj = tr_io_refeda::sample::write_sample_project(&dir).unwrap();
        let mut app = TracetiumApp::new();
        app.open_project(&prj).unwrap();
        app.open_document(DOC);
        let mut h = Harness::builder()
            .with_size(egui::vec2(1600.0, 900.0))
            .with_step_dt(0.005)
            .build_ui_state(|ui, app: &mut TracetiumApp| app.ui(ui), app);
        h.run_steps(4);
        h
    }

    /// A calculation that takes no notice of a cancel, like a solver that never ends, until the test lets it go.
    fn endless(h: &mut H, free: &Arc<AtomicBool>) -> Result<(), String> {
        let free = free.clone();
        let r = h.state_mut().start_power_job(DOC, move |_, tell| {
            tell(Stage::Solve);
            while !free.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(1));
            }
            None
        });
        h.run_steps(3);
        r
    }

    fn quick(h: &mut H) {
        let text = "the new run has answered".to_string();
        let answer = RunError { text, way: None };
        let app = h.state_mut();
        app.start_power_job(DOC, |_, _| Some(Err(answer))).unwrap();
        assert!(app.wait_power_analysis(Duration::from_secs(20)));
        let said = app.pdn.runs.outcome(DOC).unwrap().error.as_ref().unwrap();
        assert_eq!(said.text, "the new run has answered");
    }

    fn idle(h: &H) -> bool {
        h.state().pdn.runs.running.is_none()
    }

    #[test]
    fn a_calculation_that_never_ends_is_given_up_and_a_new_one_runs() {
        let mut h = start("cancel");
        let free = Arc::new(AtomicBool::new(false));
        endless(&mut h, &free).unwrap();
        assert!(!h.state_mut().wait_power_analysis(Duration::from_millis(20)));
        h.get_by_label("Cancel Power Analysis").click();
        h.run_steps(3);
        assert!(idle(&h));
        assert_eq!(h.state_mut().pdn.runs.left(), 1);
        quick(&mut h);

        endless(&mut h, &free).unwrap();
        h.key_press(egui::Key::Escape);
        h.run_steps(3);
        assert!(idle(&h));
        quick(&mut h);

        // a new run takes the place of one under way; the third one given up is the last
        endless(&mut h, &free).unwrap();
        let e = endless(&mut h, &free).unwrap_err();
        assert!(e.contains("still at work"), "{e}");
        assert!(idle(&h));

        free.store(true, Ordering::Relaxed);
        for _ in 0..2000 {
            if h.state_mut().pdn.runs.left() == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        quick(&mut h);
    }

    #[test]
    fn closing_the_board_or_the_project_gives_the_calculation_up() {
        let mut h = start("close");
        let free = Arc::new(AtomicBool::new(false));
        endless(&mut h, &free).unwrap();
        h.state_mut()
            .close_documents(vec![DOC.to_string()], crate::closecmd::CloseThen::Nothing);
        h.run_steps(4);
        assert!(!h.state().open_document_tabs().contains(&DOC.to_string()));
        assert!(idle(&h));
        h.state_mut().open_document(DOC);
        h.run_steps(3);
        quick(&mut h);

        endless(&mut h, &free).unwrap();
        h.state_mut().close_project_now();
        h.run_steps(3);
        assert!(idle(&h));
        assert_eq!(h.state_mut().pdn.runs.left(), 2, "still counted");
        free.store(true, Ordering::Relaxed);
    }
}
