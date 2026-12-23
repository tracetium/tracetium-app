//! Tools › Equalize Net Lengths… and Tools › Automatic Length Tuning… (Q-051 spec §6): several nets get meanders at
//! once until their routed length is inside a window – the nets of every Matched Lengths rule (Equalize), or the
//! nets of the selection with a target from the rules, from the longest selected net or typed in (Automatic). One
//! undo step; every net that stays outside is named in Messages with the missing amount; a report page is written to
//! the project's output folder. The engine is tr-route `autotune` (one-shot `tune_chain` per track chain, nothing is
//! pushed); the pattern is the one of Interactive Length Tuning (its placement defaults).
//!
//! Neither command invents a target: a board without readable length rules says so.

use super::matched::matched_groups;
use super::tune::{target_from_rules, TuneKind, TunePrefs};
use crate::project::LoadedBoard;
use tr_route::autotune::{NetState, TuneJob};

/// Where Automatic Length Tuning takes the window of the selected nets from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AutoTarget {
    /// Length and Matched Lengths rules of each net.
    FromRules,
    /// The longest of the selected nets, minus the tolerance.
    #[default]
    Longest,
    /// A typed length, plus / minus the tolerance.
    Manual,
}

impl AutoTarget {
    pub const ALL: [AutoTarget; 3] = [
        AutoTarget::FromRules,
        AutoTarget::Longest,
        AutoTarget::Manual,
    ];
    pub fn label(self) -> &'static str {
        match self {
            AutoTarget::FromRules => "From Rules",
            AutoTarget::Longest => "Longest selected net",
            AutoTarget::Manual => "Manual length",
        }
    }
}

/// Kept with the placement defaults (`placement.json`).
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AutoTunePrefs {
    pub target: AutoTarget,
    /// Tolerance of the Longest / Manual targets.
    pub tolerance: tr_model::Coord,
    /// The Manual length; `None` = not typed yet.
    pub manual: Option<tr_model::Coord>,
    /// Members of differential pairs are tuned like single nets (off: they are skipped – tuning one member alone
    /// breaks the coupling).
    pub pair_members: bool,
}

impl Default for AutoTunePrefs {
    fn default() -> Self {
        AutoTunePrefs {
            target: AutoTarget::default(),
            tolerance: tr_model::units::mm(0.5),
            manual: None,
            pair_members: false,
        }
    }
}

/// One net in the window's table.
#[derive(Clone, Debug, PartialEq)]
pub struct AutoRow {
    pub net: tr_model::NetId,
    pub name: String,
    /// The Matched Lengths rule the net is listed under (Equalize); empty for the selection.
    pub group: String,
    /// Routed length now.
    pub length: f64,
    /// The window it shall be in; `None` = no target for this net (the note says why).
    pub window: Option<(f64, f64)>,
    /// Why the net is not tuned (no rule, pair member, rules contradict).
    pub note: Option<String>,
    /// After a run: the length then and how the net ended.
    pub result: Option<(f64, NetState)>,
}

/// Which command the window belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoMode {
    Equalize,
    Selected,
}

impl AutoMode {
    pub fn command(self) -> &'static str {
        match self {
            AutoMode::Equalize => "Equalize Net Lengths",
            AutoMode::Selected => "Automatic Length Tuning",
        }
    }
}

/// State of the window.
pub struct AutoTuneWindow {
    pub doc: String,
    pub mode: AutoMode,
    /// The nets of the selection the command was started on (Selected mode).
    pub nets: Vec<tr_model::NetId>,
    pub rev: u64,
    pub rows: Vec<AutoRow>,
    /// The last run's summary line.
    pub summary: Option<String>,
}

fn mm3(v: f64) -> String {
    format!("{:.3} mm", tr_model::units::to_mm(v.round() as i64))
}

/// The nets of the board objects in `selection` (tracks, arcs, vias, pads; a component gives the nets of its
/// pads), each once, by name.
pub fn selected_nets(
    board: &tr_model::Board,
    selection: &[tr_model::ObjectId],
) -> Vec<tr_model::NetId> {
    let mut nets: std::collections::BTreeSet<tr_model::NetId> = Default::default();
    for o in selection {
        if let Some(t) = board.track(tr_model::TrackId(o.0)) {
            nets.extend(t.net);
        } else if let Some(a) = board.arc(tr_model::ArcId(o.0)) {
            nets.extend(a.net);
        } else if let Some(v) = board.via(tr_model::ViaId(o.0)) {
            nets.extend(v.net);
        } else if let Some(p) = board.pad(tr_model::PadId(o.0)) {
            nets.extend(p.net);
        } else if board.component(tr_model::ComponentId(o.0)).is_some() {
            let c = tr_model::ComponentId(o.0);
            for p in board.pads().iter().filter(|p| p.component == Some(c)) {
                nets.extend(p.net);
            }
        }
    }
    let mut v: Vec<tr_model::NetId> = nets.into_iter().collect();
    v.sort_by(|a, b| board.net_name(Some(*a)).cmp(&board.net_name(Some(*b))));
    v
}

/// The table before a run: every net with its routed length and the window it shall reach.
pub fn plan(
    board: &tr_model::Board,
    mode: AutoMode,
    nets: &[tr_model::NetId],
    prefs: &AutoTunePrefs,
) -> Vec<AutoRow> {
    let pair_note = |n: tr_model::NetId| {
        (!prefs.pair_members && board.diff_pair_of(n).is_some()).then(|| {
            "member of a differential pair – tune the pair with Interactive Differential Pair Length Tuning"
                .to_string()
        })
    };
    let row = |n: tr_model::NetId,
               group: &str,
               window: Option<(f64, f64)>,
               note: Option<String>| AutoRow {
        net: n,
        name: board.net_name(Some(n)).unwrap_or("No Net").to_string(),
        group: group.to_string(),
        length: tr_route::model::signal_length(board, n),
        window: if note.is_some() { None } else { window },
        note,
        result: None,
    };
    match mode {
        AutoMode::Equalize => matched_groups(board)
            .iter()
            .flat_map(|g| {
                g.rows
                    .iter()
                    .map(|r| {
                        let note = pair_note(r.net).or_else(|| {
                            r.window
                                .is_none()
                                .then(|| "the rules of this net contradict each other".into())
                        });
                        row(r.net, &g.rule, r.window, note)
                    })
                    .collect::<Vec<_>>()
            })
            .collect(),
        AutoMode::Selected => {
            let lengths: Vec<f64> = nets
                .iter()
                .map(|n| tr_route::model::signal_length(board, *n))
                .collect();
            let longest = lengths.iter().copied().fold(0.0f64, f64::max);
            let tol = prefs.tolerance.max(0) as f64;
            nets.iter()
                .map(|&n| {
                    let (window, note) = match prefs.target {
                        AutoTarget::FromRules => match target_from_rules(board, &[n]) {
                            Ok(r) => (Some((r.lo, r.hi)), None),
                            Err(e) => (None, Some(e)),
                        },
                        AutoTarget::Longest => (Some(((longest - tol).max(0.0), longest)), None),
                        AutoTarget::Manual => match prefs.manual {
                            Some(m) if m > 0 => {
                                (Some(((m as f64 - tol).max(0.0), m as f64 + tol)), None)
                            }
                            _ => (None, Some("type the length first".to_string())),
                        },
                    };
                    row(n, "", window, pair_note(n).or(note))
                })
                .collect()
        }
    }
}

/// What a run did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AutoReport {
    pub summary: String,
    /// One line per net that is still outside its window (or could not be tuned).
    pub notes: Vec<String>,
    /// Nets that got a pattern (0 = no undo step was made).
    pub tuned: usize,
}

/// Run the tuner over the rows that have a window; fills `rows[..].result` and returns the report. One undo step
/// named after the command.
pub fn run(
    mode: AutoMode,
    lb: &mut LoadedBoard,
    rows: &mut [AutoRow],
    pattern: &TunePrefs,
) -> AutoReport {
    let name = mode.command();
    let board = lb.board();
    let world = tr_route::model::import(board);
    let jobs: Vec<TuneJob> = rows
        .iter()
        .filter_map(|r| {
            let (min, max) = r.window?;
            Some(TuneJob {
                net: tr_route::item::net_of(Some(r.net)),
                length: r.length,
                min,
                max,
            })
        })
        .collect();
    let mut rep = AutoReport::default();
    if jobs.is_empty() {
        rep.summary = format!("{name}: no net with a length target");
        return rep;
    }
    let result = {
        let rules = tr_route::model::BoardRules::with_overrides(board, &world);
        let settings = |net: tr_route::item::NetId, width: tr_model::Coord| {
            let n = tr_route::item::model_net(net);
            let gap = board.clearance_for(
                &tr_model::ObjDesc::new(tr_model::ObjKind::Track, n),
                &tr_model::ObjDesc::new(tr_model::ObjKind::Track, None),
                tr_model::Layer::Copper(0),
            );
            pattern.settings(
                tr_route::tune::MeanderSettings::for_track(width, gap),
                TuneKind::Net,
            )
        };
        tr_route::autotune::auto_tune(&world, &rules, &jobs, &settings)
    };
    let mut edit = tr_route::model::to_model_edit(&result.tx, &world, 0);
    super::snap_route_edit(&mut edit);
    let blocked = edit
        .removed
        .iter()
        .any(|id| lb.ed.deletable(&[*id]).is_empty());
    if blocked {
        rep.summary = format!(
            "{name}: a track of the nets cannot be replaced by the board editor (part of a component / pour) – nothing changed"
        );
        return rep;
    }
    let (mut inside, mut short, mut long, mut none) = (0, 0, 0, 0);
    for t in &result.nets {
        let Some(r) = rows
            .iter_mut()
            .find(|r| tr_route::item::net_of(Some(r.net)) == t.net)
        else {
            continue;
        };
        r.result = Some((t.after, t.state));
        let (lo, hi) = r.window.unwrap_or((0.0, f64::INFINITY));
        let window = if hi.is_finite() {
            format!("{} … {}", mm3(lo), mm3(hi))
        } else {
            format!("at least {}", mm3(lo))
        };
        if t.patterns > 0 {
            rep.tuned += 1;
        }
        match t.state {
            NetState::Inside => inside += 1,
            NetState::Short(m) => {
                short += 1;
                rep.notes.push(format!(
                    "[Warning] {name}: {} is {} short of {window} – no room for more pattern",
                    r.name,
                    mm3(m)
                ));
            }
            NetState::Long(x) => {
                long += 1;
                rep.notes.push(format!(
                    "[Warning] {name}: {} is {} longer than {window} – tuning only adds length",
                    r.name,
                    mm3(x)
                ));
            }
            NetState::NoTrack => {
                none += 1;
                rep.notes.push(format!(
                    "[Warning] {name}: {} has no free track a pattern could go on",
                    r.name
                ));
            }
        }
    }
    for r in rows.iter().filter(|r| r.note.is_some()) {
        rep.notes.push(format!(
            "[Info] {name}: {} skipped – {}",
            r.name,
            r.note.as_deref().unwrap_or_default()
        ));
    }
    let skipped = rows.iter().filter(|r| r.note.is_some()).count();
    rep.summary = format!(
        "{name}: {} net(s) got a pattern; {inside} inside the window, {short} short, {long} long{}{}",
        rep.tuned,
        if none > 0 {
            format!(", {none} without a free track")
        } else {
            String::new()
        },
        if skipped > 0 {
            format!(", {skipped} skipped")
        } else {
            String::new()
        }
    );
    if rep.tuned > 0 && !(edit.added.is_empty() && edit.removed.is_empty()) {
        lb.ed.edit_with(name, |b| {
            tr_route::model::apply(&edit, b);
        });
    }
    rep
}

fn esc_html(t: &str) -> String {
    t.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The report page of a run.
pub fn report_html(mode: AutoMode, board: &str, rows: &[AutoRow], summary: &str) -> String {
    let mut s = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Length Tuning Report - {b}</title>\
         <style>body{{font-family:sans-serif}}table{{border-collapse:collapse}}td,th{{border:1px solid #999;padding:3px 8px;text-align:left}}\
         .short,.long{{color:#b00}}</style></head><body><h1>Length Tuning Report – {b}</h1><p>{c}</p><p>{sum}</p>\
         <table><tr><th>Rule</th><th>Net</th><th>Before</th><th>After</th><th>Window</th><th>State</th></tr>",
        b = esc_html(board),
        c = mode.command(),
        sum = esc_html(summary)
    );
    for r in rows {
        let window = match r.window {
            Some((lo, hi)) if hi.is_finite() => format!("{} … {}", mm3(lo), mm3(hi)),
            Some((lo, _)) => format!("at least {}", mm3(lo)),
            None => "–".into(),
        };
        let (after, state, class) = match (&r.result, &r.note) {
            (Some((a, st)), _) => {
                let (t, c) = match st {
                    NetState::Inside => ("inside".to_string(), ""),
                    NetState::Short(m) => (format!("short by {}", mm3(*m)), "short"),
                    NetState::Long(x) => (format!("long by {}", mm3(*x)), "long"),
                    NetState::NoTrack => ("no free track".to_string(), "short"),
                };
                (mm3(*a), t, c)
            }
            (None, Some(n)) => ("–".to_string(), format!("skipped: {n}"), ""),
            (None, None) => ("–".to_string(), "not run".to_string(), ""),
        };
        s.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td class=\"{}\">{}</td></tr>",
            esc_html(&r.group),
            esc_html(&r.name),
            mm3(r.length),
            after,
            window,
            class,
            esc_html(&state)
        ));
    }
    s.push_str("</table><p>Signal length = tracks + arcs of the net + its vias between the outermost layers they connect (stack-up); the unrouted part is not counted.</p></body></html>");
    s
}

impl crate::TracetiumApp {
    fn auto_rows(
        &self,
        doc: &str,
        mode: AutoMode,
        nets: &[tr_model::NetId],
    ) -> Option<(u64, Vec<AutoRow>)> {
        let lb = self
            .project
            .as_ref()
            .and_then(|p| p.boards.get(doc))
            .and_then(|b| b.as_ref().ok())?;
        Some((
            lb.ed.revision,
            plan(lb.board(), mode, nets, &self.board_defaults.autotune),
        ))
    }

    /// Tools › Equalize Net Lengths… on board `doc`.
    pub fn open_equalize_lengths(&mut self, doc: &str) {
        if let Some((rev, rows)) = self.auto_rows(doc, AutoMode::Equalize, &[]) {
            self.autotune = Some(AutoTuneWindow {
                doc: doc.to_string(),
                mode: AutoMode::Equalize,
                nets: Vec::new(),
                rev,
                rows,
                summary: None,
            });
        }
    }

    /// Tools › Automatic Length Tuning… (Ctrl+Alt+T) on board `doc`: the nets of the selection.
    pub fn open_auto_tune(&mut self, doc: &str) {
        let nets = self
            .project
            .as_ref()
            .and_then(|p| {
                let sel = p.board_selection.get(doc)?;
                let lb = p.boards.get(doc)?.as_ref().ok()?;
                Some(selected_nets(lb.board(), sel))
            })
            .unwrap_or_default();
        if let Some((rev, rows)) = self.auto_rows(doc, AutoMode::Selected, &nets) {
            self.autotune = Some(AutoTuneWindow {
                doc: doc.to_string(),
                mode: AutoMode::Selected,
                nets,
                rev,
                rows,
                summary: None,
            });
        }
    }

    /// The window's OK: tune, one undo step, Messages, the report page. Returns the report (also when nothing
    /// could be done).
    pub fn auto_tune_run(&mut self) -> Option<AutoReport> {
        let mut w = self.autotune.take()?;
        let pattern = self.board_defaults.tune.clone();
        let rep = {
            let p = self.project.as_mut()?;
            let Some(Ok(lb)) = p.boards.get_mut(&w.doc) else {
                return None;
            };
            let rep = run(w.mode, lb, &mut w.rows, &pattern);
            if rep.tuned > 0 {
                lb.refresh();
            }
            w.rev = lb.ed.revision;
            rep
        };
        for n in &rep.notes {
            self.messages.push(n.clone());
        }
        self.messages.push(rep.summary.clone());
        w.summary = Some(rep.summary.clone());
        // the report page, in the project's output folder
        if let Some(p) = self.project.as_ref() {
            let prj = p
                .file
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let stem = std::path::Path::new(crate::tab_name(&w.doc))
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let dir = p.dir.join(format!("Project Outputs for {prj}"));
            let path = dir.join(format!("Length Tuning Report - {stem}.html"));
            let html = report_html(w.mode, crate::tab_name(&w.doc), &w.rows, &rep.summary);
            match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, html)) {
                Ok(()) => self
                    .messages
                    .push(format!("Length Tuning Report → {}", path.display())),
                Err(e) => self
                    .messages
                    .push(format!("[Error] {}: {e}", path.display())),
            }
        }
        self.autotune = Some(w);
        Some(rep)
    }

    /// The Equalize Net Lengths / Automatic Length Tuning window (not modal).
    pub(crate) fn auto_tune_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.autotune.take() else {
            return;
        };
        // the table follows the board and the target settings until a run fills in its results
        let now = self.auto_rows(&w.doc, w.mode, &w.nets);
        let Some((rev, fresh)) = now else {
            return;
        };
        let ran = w.rows.iter().any(|r| r.result.is_some());
        if rev != w.rev {
            // another edit, undo or redo: the results of the last run are history
            w.rows = fresh;
            w.rev = rev;
            w.summary = None;
        } else if !ran {
            // (the target settings of this window may have changed)
            w.rows = fresh;
        }
        let mut open = true;
        let mut close = false;
        let mut go = false;
        let title = format!("{} – {}", w.mode.command(), crate::tab_name(&w.doc));
        let prefs = &mut self.board_defaults.autotune;
        let pattern = self.board_defaults.tune.clone();
        let dlg = crate::dialog_window(ui.ctx(), title)
            .open(&mut open)
            .collapsible(false)
            .default_width(620.0)
            .default_pos(egui::pos2(220.0, 110.0))
            .show(ui.ctx(), |ui| {
                if w.mode == AutoMode::Selected {
                    ui.horizontal(|ui| {
                        ui.label("Target");
                        for t in AutoTarget::ALL {
                            ui.radio_value(&mut prefs.target, t, t.label());
                        }
                    });
                    ui.horizontal(|ui| {
                        let mut tol = tr_model::units::to_mm(prefs.tolerance);
                        ui.label("Tolerance");
                        if ui
                            .add(
                                egui::DragValue::new(&mut tol)
                                    .range(0.0..=100.0)
                                    .speed(0.01)
                                    .fixed_decimals(3)
                                    .suffix(" mm"),
                            )
                            .changed()
                        {
                            prefs.tolerance = tr_model::units::mm(tol);
                        }
                        let mut len = prefs.manual.map(tr_model::units::to_mm).unwrap_or(0.0);
                        ui.label("Manual length");
                        if ui
                            .add_enabled(
                                prefs.target == AutoTarget::Manual,
                                egui::DragValue::new(&mut len)
                                    .range(0.0..=10000.0)
                                    .speed(0.1)
                                    .fixed_decimals(3)
                                    .suffix(" mm"),
                            )
                            .changed()
                        {
                            prefs.manual = (len > 0.0).then(|| tr_model::units::mm(len));
                        }
                    });
                }
                ui.checkbox(&mut prefs.pair_members, "Tune members of differential pairs as single nets")
                    .on_hover_text("Off: nets of a differential pair are skipped – a pattern on one member alone breaks the coupling. Use Interactive Differential Pair Length Tuning for pairs.");
                ui.weak(format!(
                    "Pattern: {}{} – the settings of Tools › Interactive Length Tuning (Tab while tuning).",
                    pattern.pattern.label(),
                    if pattern.arcs { ", arc corners" } else { "" }
                ));
                ui.separator();
                if w.rows.is_empty() {
                    ui.label(match w.mode {
                        AutoMode::Equalize => "This board has no readable length rules: no enabled Matched Lengths rule applies to a net.",
                        AutoMode::Selected => "Select tracks, pads or components of the nets to tune first.",
                    });
                    if w.mode == AutoMode::Equalize {
                        ui.weak("Tools › Automatic Length Tuning… matches the nets of a selection without a rule.");
                    }
                }
                let amber = ui.visuals().warn_fg_color;
                let red = ui.visuals().error_fg_color;
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    egui::Grid::new("autotune_rows")
                        .num_columns(6)
                        .striped(true)
                        .show(ui, |ui| {
                            if !w.rows.is_empty() {
                                for head in ["Rule", "Net", "Signal Length", "Window", "Missing", "After"] {
                                    ui.weak(head);
                                }
                                ui.end_row();
                            }
                            for r in &w.rows {
                                ui.label(&r.group);
                                ui.label(&r.name);
                                ui.label(mm3(r.length));
                                match (&r.window, &r.note) {
                                    (Some((lo, hi)), _) if hi.is_finite() => {
                                        ui.label(format!("{} … {}", mm3(*lo), mm3(*hi)));
                                    }
                                    (Some((lo, _)), _) => {
                                        ui.label(format!("at least {}", mm3(*lo)));
                                    }
                                    (None, Some(n)) => {
                                        ui.weak(format!("skipped – {n}"));
                                    }
                                    (None, None) => {
                                        ui.weak("–");
                                    }
                                }
                                match r.window {
                                    Some((lo, _)) if r.length < lo - 100.0 => {
                                        ui.colored_label(amber, mm3(lo - r.length));
                                    }
                                    Some((_, hi)) if r.length > hi + 100.0 => {
                                        ui.colored_label(red, format!("too long by {}", mm3(r.length - hi)));
                                    }
                                    Some(_) => {
                                        ui.label("0");
                                    }
                                    None => {
                                        ui.label("");
                                    }
                                }
                                match r.result {
                                    Some((a, NetState::Inside)) => {
                                        ui.label(format!("{} – inside", mm3(a)));
                                    }
                                    Some((a, NetState::Short(m))) => {
                                        ui.colored_label(red, format!("{} – short by {}", mm3(a), mm3(m)));
                                    }
                                    Some((a, NetState::Long(x))) => {
                                        ui.colored_label(red, format!("{} – long by {}", mm3(a), mm3(x)));
                                    }
                                    Some((_, NetState::NoTrack)) => {
                                        ui.colored_label(red, "no free track");
                                    }
                                    None => {
                                        ui.label("");
                                    }
                                }
                                ui.end_row();
                            }
                        });
                });
                if let Some(s) = &w.summary {
                    ui.separator();
                    ui.label(s);
                }
                ui.separator();
                ui.horizontal(|ui| {
                    let can = w.rows.iter().any(|r| r.window.is_some_and(|(lo, _)| r.length < lo - 100.0));
                    if ui
                        .add_enabled(can, egui::Button::new("Tune"))
                        .on_hover_text("Add patterns to every net that is shorter than its window – one undo step.")
                        .on_disabled_hover_text("No net is shorter than its window")
                        .clicked()
                    {
                        go = true;
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                });
                ui.weak("Signal length = tracks + arcs of the net + its vias between the outermost layers they connect (stack-up); the unrouted part is not counted.");
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if open && !close {
            self.autotune = Some(w);
        }
        if go {
            self.auto_tune_run();
        }
    }
}
