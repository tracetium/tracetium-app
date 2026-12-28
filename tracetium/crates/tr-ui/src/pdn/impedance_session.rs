//! The impedance in the application: the run on the worker thread and the answers of the rails.

use std::sync::Arc;

use tr_model::our_id::OurId;

use super::impedance::{self, si, Answer};
use super::impedance_view::{rail, ImpedanceView};
use super::run::RunError;
use super::session::Output;
use super::view::{Step, View};
use crate::{tab_name, TracetiumApp};

/// What the runs of one rail have left.
#[derive(Default)]
pub struct Outcome {
    pub answer: Option<Arc<Answer>>,
    /// Why the last run gave no answer; the one before it stays.
    pub error: Option<RunError>,
}

/// What an [`ImpedanceView`] was made from.
pub struct Key {
    view: Arc<View>,
    supply: OurId,
    revision: u64,
    answer: Option<Arc<Answer>>,
}

impl Key {
    fn same(&self, other: &Key) -> bool {
        let answer = match (&self.answer, &other.answer) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        answer
            && Arc::ptr_eq(&self.view, &other.view)
            && (self.supply, self.revision) == (other.supply, other.revision)
    }
}

/// A finished run in one line for Messages.
fn told(rail: &str, a: &Answer) -> String {
    match &a.swept {
        Some(s) => {
            let worst = s.sweep.worst();
            format!(
                "Impedance of {rail}, seen from {}: highest {} at {}",
                s.seen_from,
                si(worst.z.norm(), "Ohm"),
                si(worst.f_hz, "Hz")
            )
        }
        None => format!("Impedance of {rail}: the board is read, values are missing"),
    }
}

impl TracetiumApp {
    /// Start of a frame: what the Impedance part of the panel shows.
    pub(super) fn impedance_frame(&mut self) {
        let shown = match (&self.pdn.shown, self.pdn.panel.step) {
            (Ok(v), Step::Impedance) => Some(v.clone()),
            _ => None,
        };
        let view = shown.and_then(|v| self.impedance_view(&v, self.pdn.panel.rail));
        self.pdn.impedance = view;
    }

    fn impedance_view(
        &mut self,
        v: &Arc<View>,
        wanted: Option<OurId>,
    ) -> Option<(Key, Arc<ImpedanceView>)> {
        let supply = rail(&v.doc, wanted)?;
        let p = self.project.as_ref()?;
        let lb = p.boards.get(&v.board)?.as_ref().ok()?;
        // half a move is no state of the board
        if lb.ed.dragging() {
            return self.pdn.impedance.take();
        }
        let outcome = self.pdn.runs.impedance.get(&(v.board.clone(), supply));
        let key = Key {
            view: v.clone(),
            supply,
            revision: lb.ed.revision,
            answer: outcome.and_then(|o| o.answer.clone()),
        };
        if let Some(known) = self.pdn.impedance.take() {
            if known.0.same(&key) {
                return Some(known);
            }
        }
        let view = ImpedanceView::new(v, supply, lb.board(), key.answer.clone());
        Some((key, Arc::new(view)))
    }

    /// Reads the planes and capacitors of a rail from its board, unless that is done, and calculates its impedance on
    /// the worker thread. `Err`: what is missing.
    pub fn run_impedance(&mut self, board: &str, supply: OurId) -> Result<(), String> {
        let basis = self.power_basis(board)?;
        let doc = match self.power_setup(board)?.cloned() {
            Some(d) => d,
            None => self.blank_power_setup(board),
        };
        if rail(&doc, Some(supply)) != Some(supply) {
            return Err("The rail is no ticked supply net".into());
        }
        let v = View::new(board, doc, basis);
        let at = (board.to_string(), supply);
        let known = self.pdn.runs.impedance.get(&at);
        let answer = known.and_then(|o| o.answer.clone());
        let p = self.project.as_mut().ok_or("Open a project first")?;
        let lb = p.load_board(board).as_ref().map_err(|e| e.clone())?;
        let shown = ImpedanceView::new(&v, supply, lb.board(), answer.clone());
        if !shown.blockers.is_empty() {
            return Err(shown.blockers.join("\n"));
        }
        let what = impedance::prepare(&v.doc, &shown.input, &v.basis.netlist, lb.board())
            .map_err(|e| e.join("\n"))?;
        let read = answer.filter(|_| shown.read_fits).map(|a| a.read.clone());
        let snapshot = match &read {
            Some(r) => r.board.clone(),
            None => Arc::new(lb.board().clone()),
        };
        self.start_job(board, Some(supply), move |cancel, tell| {
            let answer = impedance::calculate(snapshot, what, read, cancel, tell)?;
            Some(answer.map(|a| Output::Impedance(Box::new(a))))
        })
    }

    pub(super) fn impedance_finished(&mut self, board: &str, supply: OurId, a: Answer) {
        let line = told(&self.rail_name(board, supply), &a);
        self.messages.push(line);
        let outcome = self.pdn.runs.impedance.entry((board.to_string(), supply));
        *outcome.or_default() = Outcome {
            answer: Some(Arc::new(a)),
            error: None,
        };
    }

    pub(super) fn impedance_failed(&mut self, board: &str, supply: OurId, e: RunError) {
        let text = format!(
            "[Error] Impedance of {}: {}",
            self.rail_name(board, supply),
            e.text
        );
        self.messages.push(text);
        let outcome = self.pdn.runs.impedance.entry((board.to_string(), supply));
        outcome.or_default().error = Some(e);
    }

    /// `P3V3 of Main.PcbDoc`.
    fn rail_name(&self, board: &str, supply: OurId) -> String {
        let setup = self.pdn.setups.get(board);
        let net = setup.and_then(|s| s.net.net(supply)).map(|n| &n.net);
        format!("{} of {}", net.map_or("?", |n| n), tab_name(board))
    }

    /// `Calculate Impedance`; what keeps it from starting goes to Messages.
    pub(super) fn start_impedance_run(&mut self, board: &str, supply: OurId) {
        if let Err(e) = self.run_impedance(board, supply) {
            let lines = e.lines().map(|l| format!("[Error] Impedance: {l}"));
            self.messages.extend(lines);
        }
    }
}
