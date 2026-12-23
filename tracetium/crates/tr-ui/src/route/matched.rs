//! Tools › Matched Lengths… (Q-042 spec §6): the matched-length groups of the board – one block per Matched Lengths
//! rule with its tolerance, the nets it governs with their routed length, the longest net marked, how far each net is
//! from the window the rules allow, and a status (short / pass / long). A double-click on a net (or its Tune button)
//! zooms onto the net and starts Interactive Length Tuning with the target From Rules.
//!
//! The window never invents a target: a board whose length rules the model cannot read says so.

use super::tune::{target_from_rules, TargetMode};

/// How a net stands against the window its rules allow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchState {
    /// Shorter than the window: tuning can add the missing length.
    Short,
    /// Inside the window.
    Pass,
    /// Longer than the window (a Length rule's maximum): tuning cannot help, the net must be re-routed.
    Long,
    /// The rules of this net leave no window (minimum above maximum).
    Contradiction,
}

impl MatchState {
    pub fn label(self) -> &'static str {
        match self {
            MatchState::Short => "short",
            MatchState::Pass => "pass",
            MatchState::Long => "long",
            MatchState::Contradiction => "rules contradict",
        }
    }
}

/// One net of a group.
#[derive(Clone, Debug, PartialEq)]
pub struct MatchedRow {
    pub net: tr_model::NetId,
    pub name: String,
    /// Routed length (tracks + arcs by their centre line), board units.
    pub length: f64,
    /// The longest net of the group (the others are matched to it).
    pub longest: bool,
    /// The window the rules allow for this net (Matched Lengths and, when the net has one, its Length rule).
    pub window: Option<(f64, f64)>,
    /// Distance to the window: negative = missing length, positive = too long, 0 = inside.
    pub delta: f64,
    pub state: MatchState,
}

/// The nets of one Matched Lengths rule.
#[derive(Clone, Debug, PartialEq)]
pub struct MatchedGroupRows {
    pub rule: String,
    pub tolerance: tr_model::Coord,
    /// Length of the longest net.
    pub longest: f64,
    pub rows: Vec<MatchedRow>,
}

/// The matched-length groups of `board`, in the order their first net appears; nets by name inside a group.
pub fn matched_groups(board: &tr_model::Board) -> Vec<MatchedGroupRows> {
    let mut seen: std::collections::BTreeSet<tr_model::NetId> = Default::default();
    let mut out = Vec::new();
    for net in board.nets().iter() {
        if seen.contains(&net.id) {
            continue;
        }
        let Some(g) = tr_route::model::matched_group(board, net.id) else {
            continue;
        };
        seen.extend(g.nets.iter().copied());
        let lengths: Vec<(tr_model::NetId, f64)> = g
            .nets
            .iter()
            .map(|n| (*n, tr_route::model::signal_length(board, *n)))
            .collect();
        let longest = lengths.iter().map(|x| x.1).fold(0.0f64, f64::max);
        // the first net with the longest length carries the mark
        let longest_net = lengths.iter().find(|x| x.1 == longest).map(|x| x.0);
        let mut rows: Vec<MatchedRow> = lengths
            .iter()
            .map(|&(n, length)| {
                let (window, delta, state) = match target_from_rules(board, &[n]) {
                    Ok(r) => {
                        // 1 nm of slack: lengths are sums of rounded segments
                        let slack = 100.0;
                        let (delta, state) = if length < r.lo - slack {
                            (length - r.lo, MatchState::Short)
                        } else if length > r.hi + slack {
                            (length - r.hi, MatchState::Long)
                        } else {
                            (0.0, MatchState::Pass)
                        };
                        (Some((r.lo, r.hi)), delta, state)
                    }
                    Err(_) => (None, 0.0, MatchState::Contradiction),
                };
                MatchedRow {
                    net: n,
                    name: board.net_name(Some(n)).unwrap_or("No Net").to_string(),
                    length,
                    longest: Some(n) == longest_net,
                    window,
                    delta,
                    state,
                }
            })
            .collect();
        rows.sort_by(|a, b| a.name.cmp(&b.name));
        out.push(MatchedGroupRows {
            rule: g.rule,
            tolerance: g.tolerance,
            longest,
            rows,
        });
    }
    out
}

/// State of the Matched Lengths window: the board it shows and the groups as of the board revision it last read.
pub struct MatchedWindow {
    pub doc: String,
    pub rev: u64,
    pub groups: Vec<MatchedGroupRows>,
}

fn mm3(v: f64) -> String {
    format!("{:.3} mm", tr_model::units::to_mm(v.round() as i64))
}

impl crate::TracetiumApp {
    /// Tools › Matched Lengths…: open the window for board `doc`.
    pub fn open_matched_lengths(&mut self, doc: &str) {
        let Some(lb) = self
            .project
            .as_ref()
            .and_then(|p| p.boards.get(doc))
            .and_then(|b| b.as_ref().ok())
        else {
            return;
        };
        self.matched = Some(MatchedWindow {
            doc: doc.to_string(),
            rev: lb.ed.revision,
            groups: matched_groups(lb.board()),
        });
    }

    /// Start Interactive Length Tuning on net `name` of board `doc` with the target From Rules: the board comes to
    /// the front, the view zooms onto the net; the user clicks the track where the pattern goes. (The tool drops
    /// the selection `select_net` makes – only its zoom is used.)
    pub fn tune_matched_net(&mut self, doc: &str, name: &str) {
        let _ = self.select_net(doc, name);
        self.board_defaults.tune.target = TargetMode::FromRules;
        self.tune = None;
        self.placement_paused = false;
        self.tool = Some(crate::Tool::BoardTune);
        self.messages.push(format!(
            "Interactive Length Tuning: target From Rules – click a track of {name} where the pattern goes"
        ));
    }

    /// The Matched Lengths window (not modal: the board stays usable behind it).
    pub(crate) fn matched_lengths_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.matched.take() else {
            return;
        };
        // the groups follow the board: read again after any edit, undo or redo
        let now = self
            .project
            .as_ref()
            .and_then(|p| p.boards.get(&w.doc))
            .and_then(|b| b.as_ref().ok())
            .map(|lb| (lb.ed.revision, lb));
        let Some((rev, lb)) = now else {
            return;
        };
        if rev != w.rev {
            w.groups = matched_groups(lb.board());
            w.rev = rev;
        }
        let mut open = true;
        let mut tune: Option<String> = None;
        let dlg = crate::dialog_window(
            ui.ctx(),
            format!("Matched Lengths – {}", crate::tab_name(&w.doc)),
        )
        .open(&mut open)
        .collapsible(false)
        .default_width(560.0)
        .default_pos(egui::pos2(240.0, 120.0))
        .show(ui.ctx(), |ui| {
            if w.groups.is_empty() {
                ui.label("This board has no readable length rules: no enabled Matched Lengths rule applies to a net.");
                ui.weak("Design › Rules… › High Speed › Matched Lengths adds one.");
                return;
            }
            let amber = ui.visuals().warn_fg_color;
            let red = ui.visuals().error_fg_color;
            egui::ScrollArea::vertical()
                .max_height(420.0)
                .show(ui, |ui| {
                    for (gi, g) in w.groups.iter().enumerate() {
                        ui.strong(format!(
                            "{} · tolerance {} · longest {}",
                            g.rule,
                            mm3(g.tolerance as f64),
                            mm3(g.longest)
                        ));
                        egui::Grid::new(("matched_group", gi))
                            .num_columns(5)
                            .striped(true)
                            .show(ui, |ui| {
                                for head in ["Net", "Signal Length", "Allowed", "Delta", "Status", ""] {
                                    ui.weak(head);
                                }
                                ui.end_row();
                                for r in &g.rows {
                                    let name = if r.longest {
                                        format!("{} (longest)", r.name)
                                    } else {
                                        r.name.clone()
                                    };
                                    if ui
                                        .selectable_label(false, name)
                                        .on_hover_text("Double-click: show the net and tune its length")
                                        .double_clicked()
                                    {
                                        tune = Some(r.name.clone());
                                    }
                                    ui.label(mm3(r.length));
                                    ui.label(match r.window {
                                        Some((lo, hi)) if hi.is_finite() => {
                                            format!("{} … {}", mm3(lo), mm3(hi))
                                        }
                                        Some((lo, _)) => format!("at least {}", mm3(lo)),
                                        None => "–".to_string(),
                                    });
                                    ui.label(if r.delta == 0.0 {
                                        "0".to_string()
                                    } else {
                                        format!(
                                            "{}{}",
                                            if r.delta > 0.0 { "+" } else { "−" },
                                            mm3(r.delta.abs())
                                        )
                                    });
                                    match r.state {
                                        MatchState::Short => {
                                            ui.colored_label(amber, r.state.label());
                                        }
                                        MatchState::Pass => {
                                            ui.label(r.state.label());
                                        }
                                        MatchState::Long | MatchState::Contradiction => {
                                            ui.colored_label(red, r.state.label());
                                        }
                                    }
                                    if ui.small_button(format!("Tune {}", r.name)).clicked() {
                                        tune = Some(r.name.clone());
                                    }
                                    ui.end_row();
                                }
                            });
                        ui.add_space(6.0);
                    }
                });
            ui.weak("Signal length = tracks + arcs of the net + its vias between the outermost layers they connect (stack-up); the unrouted part is not counted.");
        });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        let doc = w.doc.clone();
        if open {
            self.matched = Some(w);
        }
        if let Some(name) = tune {
            self.tune_matched_net(&doc, &name);
        }
    }
}
