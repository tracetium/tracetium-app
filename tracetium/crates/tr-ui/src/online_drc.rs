//! Online design rule check in the application (Q-041 phase 7, spec §4.3).
//!
//! Off unless the user ticks Tools › PCB Preferences › Online DRC (kept across restarts with the placement
//! defaults; D-049: with the switch off nothing here runs). While it is on, every loaded board has an
//! [`tr_check::OnlineState`]: at the start of a frame a board whose model changed since the state last saw it (a
//! committed edit – a drag does not touch the model until the drop – undo, redo) is brought up to date from the
//! editor's change journal, or rebuilt when there is none. Only the rule types ticked in the Online column of the
//! Design Rule Checker are looked at. The current violations are listed at the end of Messages as
//! `[Online DRC] …` rows (double-click jumps like a batch row) and drawn as markers on the board; both follow
//! every edit, so a violation that is fixed leaves the list by itself.
//!
//! The update runs on the UI thread (budget: 16 ms for one moved object). Three updates in a row above 50 ms
//! make the status bar offer "Online DRC is slow – switch off". The whole-board work – the first check of a
//! board and every rebuild – runs on a worker thread for boards with [`WORKER_OBJECTS`] copper objects or more
//! (Q-074): the editor stays responsive, the old list stays shown until the new one is ready (the status bar says
//! "Online DRC: checking…"), and edits made meanwhile are taken from the journal when the result arrives.

use crate::messages::{Message, Target};
use tr_check::{OnlineState, Violation};

/// Prefix of the online rows in Messages.
pub const TAG: &str = "[Online DRC] ";
/// How many violations of one board are listed and marked (the count is never limited).
pub const LISTED: usize = 500;
/// An update above this (ms) counts as slow; [`SLOW_RUNS`] in a row bring the offer to switch off.
pub const SLOW_MS: f64 = 50.0;
pub const SLOW_RUNS: u8 = 3;

/// Copper objects from which the whole-board online work runs on a worker thread.
pub const WORKER_OBJECTS: usize = 3000;

/// A first check or rebuild running on a worker thread (session state).
pub struct OnlineJob {
    /// `BoardEditor::revision` of the snapshot the worker checks.
    pub revision: u64,
    /// Why the board is checked as a whole (`None` = the first check).
    pub why: Option<&'static str>,
    rx: std::sync::mpsc::Receiver<OnlineState>,
}

impl OnlineJob {
    fn start(
        board: &tr_model::Board,
        revision: u64,
        types: std::collections::BTreeSet<tr_model::RuleType>,
        why: Option<&'static str>,
    ) -> OnlineJob {
        let (tx, rx) = std::sync::mpsc::channel();
        let b = board.clone();
        std::thread::Builder::new()
            .name("online-drc".into())
            .spawn(move || {
                let s = match why {
                    Some(w) => OnlineState::rebuilt(&b, &types, w),
                    None => OnlineState::new(&b, &types),
                };
                let _ = tx.send(s);
            })
            .expect("online DRC worker thread");
        OnlineJob { revision, why, rx }
    }
}

/// Copper objects of a board (what decides between the UI thread and a worker).
pub fn copper_objects(b: &tr_model::Board) -> usize {
    b.tracks().len()
        + b.arcs().len()
        + b.pads().len()
        + b.vias().len()
        + b.fills().len()
        + b.regions().len()
        + b.polygons().len()
}

/// The online check of one loaded board (session state).
pub struct OnlineBoard {
    pub state: OnlineState,
    /// `BoardEditor::revision` the state is current for.
    pub revision: u64,
    /// The listed violations (at most [`LISTED`]), in batch order – Messages rows and markers.
    pub listed: Vec<Violation>,
    /// Violations left out because their pour has Ignore On-Line DRC Violations.
    pub ignored: usize,
    /// Updates in a row that took longer than [`SLOW_MS`] (rebuilds are not counted).
    pub slow: u8,
    /// Wall time of the last update or rebuild in ms.
    pub last_ms: f64,
    /// The last change of the model was taken by a rebuild (reason), not by an update.
    pub last_rebuild: Option<&'static str>,
}

impl OnlineBoard {
    /// The number of online violations that count (those of pours with Ignore On-Line DRC Violations left out).
    pub fn count(&self) -> usize {
        self.state.len() - self.ignored
    }

    /// The rows of Messages: the listed violations, what is not checked, and "listed … of …".
    fn row_count(&self) -> usize {
        self.listed.len()
            + self.state.left_out().len()
            + usize::from(self.count() > self.listed.len())
    }

    fn refresh(&mut self, board: &tr_model::Board) {
        // Q-043 spec §4.1: a pour with "Ignore On-Line DRC Violations" is not reported by the online check
        let all = self.state.violations();
        let total = all.len();
        let mut v: Vec<Violation> = all
            .into_iter()
            .filter(|x| {
                !x.objects.iter().any(|o| {
                    board.kind_of(*o) == Some(tr_model::ObjKind::Polygon)
                        && board
                            .polygon(tr_model::PolygonId(o.0))
                            .is_some_and(|p| p.ignore_violations)
                })
            })
            .collect();
        self.ignored = total - v.len();
        v.truncate(LISTED);
        self.listed = v;
        self.last_ms = self.state.last_micros() / 1000.0;
        self.last_rebuild = self.state.last_rebuild();
    }
}

/// The Messages rows of one board's online list.
fn rows(doc: &str, board: &tr_model::Board, ob: &OnlineBoard) -> Vec<Message> {
    let mm = tr_model::units::to_mm;
    let mut out: Vec<Message> = ob
        .listed
        .iter()
        .map(|v| {
            let tag = v.type_name();
            let text = v
                .message
                .strip_prefix(tag)
                .and_then(|t| t.strip_prefix(": "))
                .unwrap_or(&v.message);
            Message::at(
                format!(
                    "{TAG}[{tag}] {text} at ({:.3}, {:.3}) mm",
                    mm(v.at.x - board.origin().x),
                    mm(v.at.y - board.origin().y)
                ),
                Target::Board {
                    doc: doc.to_string(),
                    at: v.at,
                    bbox: v.bbox,
                    layer: v.layer,
                    objects: v.objects.clone(),
                },
            )
        })
        .collect();
    out.extend(
        ob.state
            .left_out()
            .iter()
            .map(|said| Message::plain(format!("{TAG}{}: {said}", crate::tab_name(doc)))),
    );
    if ob.count() > ob.listed.len() {
        out.push(Message::plain(format!(
            "{TAG}{}: listed {} of {} violations",
            crate::tab_name(doc),
            ob.listed.len(),
            ob.count()
        )));
    }
    out
}

impl crate::TracetiumApp {
    /// Tools › PCB Preferences › Online DRC.
    pub fn online_drc(&self) -> bool {
        self.board_defaults.online_drc
    }

    /// Switch the online check on or off (the menu tick, the "slow" offer, scripts). Off forgets every online
    /// list at the next frame; on checks every loaded board at the next frame.
    pub fn set_online_drc(&mut self, on: bool) {
        self.board_defaults.online_drc = on;
    }

    /// The online check of board `doc` (None: switched off, or the board is not loaded).
    pub fn online_board(&self, doc: &str) -> Option<&OnlineBoard> {
        self.project.as_ref()?.online.get(doc)
    }

    /// Start of a frame: bring the online lists in line with the boards (see the module text). Cheap when nothing
    /// changed: one revision compare per loaded board.
    pub fn online_poll(&mut self) {
        let on = self.online_drc();
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let mut changed = false;
        if !on {
            if !p.online.is_empty() {
                p.online.clear();
                changed = true;
            }
            p.online_jobs.clear();
        } else {
            let before = p.online.len();
            p.online
                .retain(|doc, _| matches!(p.boards.get(doc), Some(Ok(_))));
            p.online_jobs
                .retain(|doc, _| matches!(p.boards.get(doc), Some(Ok(_))));
            changed |= p.online.len() != before;
            // results of the workers: the new state replaces the old one (edits made meanwhile follow below)
            let done: Vec<(String, OnlineState, u64)> = p
                .online_jobs
                .iter()
                .filter_map(|(doc, j)| j.rx.try_recv().ok().map(|s| (doc.clone(), s, j.revision)))
                .collect();
            for (doc, state, rev) in done {
                p.online_jobs.remove(&doc);
                let Some(Ok(lb)) = p.boards.get(&doc) else {
                    continue;
                };
                let mut ob = OnlineBoard {
                    state,
                    revision: rev,
                    listed: Vec::new(),
                    ignored: 0,
                    slow: p.online.get(&doc).map_or(0, |o| o.slow),
                    last_ms: 0.0,
                    last_rebuild: None,
                };
                ob.refresh(&lb.ed.board);
                p.online.insert(doc, ob);
                changed = true;
            }
            let worker_min = p.online_worker_min;
            for (doc, lb) in p.boards.iter() {
                let Ok(lb) = lb else {
                    continue;
                };
                if p.online_jobs.contains_key(doc) {
                    // the worker has it; a result older than the board is brought up to date when it arrives
                    if let Some(ctx) = &self.egui_ctx {
                        ctx.request_repaint_after(std::time::Duration::from_millis(30));
                    }
                    continue;
                }
                let (board, rev) = (&lb.ed.board, lb.ed.revision);
                let big = copper_objects(board) >= worker_min;
                match p.online.get_mut(doc) {
                    Some(ob) if ob.revision == rev => {}
                    Some(ob) => {
                        let types = tr_check::online_types_of(board);
                        let journal = lb.ed.changes_since(ob.revision);
                        if big {
                            if let Some(why) =
                                ob.state.rebuild_needed(board, journal.as_deref(), &types)
                            {
                                p.online_jobs.insert(
                                    doc.clone(),
                                    OnlineJob::start(board, rev, types, Some(why)),
                                );
                                p.online_jobs_started += 1;
                                if let Some(ctx) = &self.egui_ctx {
                                    ctx.request_repaint_after(std::time::Duration::from_millis(30));
                                }
                                continue;
                            }
                        }
                        let d = ob.state.update(board, journal.as_deref(), &types);
                        ob.revision = rev;
                        ob.refresh(board);
                        ob.slow = match (d.rebuilt, ob.last_ms > SLOW_MS) {
                            (true, _) => ob.slow,
                            (false, true) => ob.slow.saturating_add(1),
                            (false, false) => 0,
                        };
                        changed |= !d.is_empty();
                    }
                    None if big => {
                        let types = tr_check::online_types_of(board);
                        p.online_jobs
                            .insert(doc.clone(), OnlineJob::start(board, rev, types, None));
                        p.online_jobs_started += 1;
                        if let Some(ctx) = &self.egui_ctx {
                            ctx.request_repaint_after(std::time::Duration::from_millis(30));
                        }
                    }
                    None => {
                        let types = tr_check::online_types_of(board);
                        let mut ob = OnlineBoard {
                            state: OnlineState::new(board, &types),
                            revision: rev,
                            listed: Vec::new(),
                            ignored: 0,
                            slow: 0,
                            last_ms: 0.0,
                            last_rebuild: None,
                        };
                        ob.refresh(board);
                        p.online.insert(doc.clone(), ob);
                        changed = true;
                    }
                }
            }
        }
        // Messages: the online rows are the tail of the list; any other command may have rewritten the lines
        let have = self.messages.iter().filter(|m| m.starts_with(TAG)).count();
        let want: usize = p.online.values().map(OnlineBoard::row_count).sum();
        if changed || have != want {
            self.online_rows_sync();
        }
    }

    /// Rewrite the `[Online DRC]` rows of Messages from the current lists (every other line and its jump target
    /// stay as they are, in place).
    fn online_rows_sync(&mut self) {
        let mut msgs: Vec<Message> = self
            .messages
            .iter()
            .enumerate()
            .filter(|(_, m)| !m.starts_with(TAG))
            .map(|(i, m)| Message {
                text: m.clone(),
                target: self.message_target(i).cloned(),
            })
            .collect();
        if let Some(p) = self.project.as_ref() {
            let mut docs: Vec<&String> = p.online.keys().collect();
            docs.sort();
            for doc in docs {
                if let (Some(ob), Some(Ok(lb))) = (p.online.get(doc), p.boards.get(doc)) {
                    msgs.extend(rows(doc, &lb.ed.board, ob));
                }
            }
        }
        self.set_messages(msgs);
    }

    /// Status-bar part: the number of online violations of the active board and, after [`SLOW_RUNS`] slow updates
    /// in a row, the offer to switch the online check off.
    pub(crate) fn online_status(&mut self, ui: &mut egui::Ui) {
        if !self.online_drc() {
            return;
        }
        let Some(doc) = self.active_board.clone() else {
            return;
        };
        let job = self
            .project
            .as_ref()
            .and_then(|p| p.online_jobs.get(&doc))
            .map(|j| j.why);
        if let Some(why) = job {
            ui.separator();
            let what = match why {
                None => "the first check of the whole board".to_string(),
                Some(w) => format!("the whole board again ({w})"),
            };
            ui.add(egui::Spinner::new().size(10.0));
            ui.label("Online DRC: checking…").on_hover_text(format!(
                "Online design rule check of {} – {what} runs in the background; the board can be edited meanwhile.",
                crate::tab_name(&doc)
            ));
            return;
        }
        let Some(ob) = self.online_board(&doc) else {
            return;
        };
        let (n, slow, ms, rebuilt) = (ob.count(), ob.slow, ob.last_ms, ob.last_rebuild);
        ui.separator();
        let text = match n {
            0 => "Online DRC: no violations".to_string(),
            1 => "Online DRC: 1 violation".to_string(),
            n => format!("Online DRC: {n} violations"),
        };
        let hover = match rebuilt {
            Some(why) => format!(
                "Online design rule check of {} – the last change was checked on the whole board in {ms:.0} ms ({why}). The violations are the [Online DRC] rows of Messages.",
                crate::tab_name(&doc)
            ),
            None => format!(
                "Online design rule check of {} – last update {ms:.1} ms. The violations are the [Online DRC] rows of Messages.",
                crate::tab_name(&doc)
            ),
        };
        ui.label(text).on_hover_text(hover);
        if slow >= SLOW_RUNS
            && ui
                .small_button("Online DRC is slow – switch off")
                .on_hover_text(format!(
                    "The last {slow} edits each took more than {SLOW_MS:.0} ms to check ({ms:.0} ms the last one). Tools › PCB Preferences › Online DRC switches it on again; Tools › Design Rule Check… checks the whole board on demand."
                ))
                .clicked()
        {
            self.set_online_drc(false);
        }
    }
}
