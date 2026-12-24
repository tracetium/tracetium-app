//! Heads-up display of the routing sessions (Q-042 spec §2): what the running command is doing, as a small panel at
//! the cursor's lower right (Shift+H shows / hides it) and as the same text in the status bar. Only what the
//! session knows is shown – nothing is made up for a value the engine does not report yet.

use super::{DragPrefs, DragState, PairState, RouteSession, TuneState};

fn mm(c: tr_model::Coord) -> String {
    format!("{:.3} mm", tr_model::units::to_mm(c))
}

/// Lines of Place › Interactive Routing: net and layer, mode / corners / width, length.
pub fn route_lines(rs: &RouteSession, board: &tr_model::Board, active_layer: u8) -> Vec<String> {
    let Some((_, layer, net)) = rs.start else {
        let set = rs.settings(board, None, active_layer);
        return vec![
            "Interactive Routing – click where the route starts (a pad snaps to its centre)"
                .to_string(),
            format!(
                "{} · corners {} · {}",
                rs.mode.label(),
                rs.corner.label(),
                board
                    .stackup()
                    .layer_name(tr_model::Layer::Copper(active_layer))
            ),
            format!(
                "Width {} ({}, 3) · via {} / {} ({}, 4)",
                mm(set.width),
                rs.width_pick_now().label(),
                mm(set.via_diameter),
                mm(set.via_hole),
                rs.via_pick_now().label()
            ),
        ];
    };
    let set = rs.settings(board, net, layer);
    let head = rs.head_length();
    let mut lines = vec![
        format!(
            "Routing {} on {}",
            board.net_name(net).unwrap_or("No Net"),
            board.stackup().layer_name(tr_model::Layer::Copper(layer))
        ),
        format!(
            "{} · corners {} · width {} ({}, 3) · via {} / {} ({}, 4)",
            rs.mode.label(),
            rs.corner.label(),
            mm(set.width),
            rs.width_pick_now().label(),
            mm(set.via_diameter),
            mm(set.via_hole),
            rs.via_pick_now().label()
        ),
        format!(
            "Length {} (placed {} + head {})",
            mm(rs.routed + head),
            mm(rs.routed),
            mm(head)
        ),
    ];
    if !rs.reached && rs.mode == super::RouteUiMode::StopAtFirst && rs.stopped {
        lines.push(STOPPED.to_string());
    } else if !rs.preview.is_empty() && !rs.reached && rs.follow.is_none() {
        lines.push("The head cannot reach the cursor here".to_string());
    }
    if let Some(b) = rs
        .blocked_by
        .as_ref()
        .filter(|_| !rs.reached && rs.follow.is_none())
    {
        lines.push(b.clone());
    }
    if rs.locked_at.is_some() {
        lines.push(LOCKED.to_string());
    }
    match &rs.follow {
        Some(super::FollowState::Armed) => lines.push(FOLLOW_PICK.to_string()),
        Some(super::FollowState::On { blocked, .. }) => {
            lines.push(FOLLOW_ON.to_string());
            if *blocked {
                lines.push("Follow stops at another object".to_string());
            }
        }
        None => {}
    }
    if rs.lookahead {
        lines.push(LOOK_AHEAD.to_string());
    }
    if let Some(n) = rs.note {
        lines.push(n.to_string());
    }
    lines
}

/// Heads-up line when locked copper stopped a push (the lock mark on the board shows where).
pub const LOCKED: &str =
    "Locked copper is in the way (lock mark) – it is not pushed; unlock it in Properties";

/// Heads-up line of Stop At First Obstacle while the head is cut short (Q-051 spec §2).
pub const STOPPED: &str = "Stopped at the first obstacle (Shift+R: next conflict mode)";

/// Heads-up lines of follow mode (Q-051 spec §4).
pub const FOLLOW_PICK: &str = "Follow (Shift+F): click the object the route shall run along";
pub const FOLLOW_ON: &str =
    "Following a contour – a click places it · Backspace leaves follow mode";

/// Heads-up line while look-ahead mode is on.
pub const LOOK_AHEAD: &str = "Look-ahead on (1): the hollow piece is not placed by a click";

/// Lines of Place › Interactive Differential Pair Routing: pair and layer, width / gap, state of the preview.
pub fn pair_lines(ps: &PairState, board: &tr_model::Board) -> Vec<String> {
    let Some((_, _, layer, id)) = ps.start else {
        return vec![
            "Interactive Differential Pair Routing – click a pad of a differential pair net"
                .to_string(),
        ];
    };
    let Some(dp) = board.diff_pairs().get(id) else {
        return vec!["Interactive Differential Pair Routing".to_string()];
    };
    let style = ps.prefs.style(board, dp, layer);
    let mut lines = vec![
        format!(
            "Routing pair {} on {}",
            dp.name,
            board.stackup().layer_name(tr_model::Layer::Copper(layer))
        ),
        format!(
            "Width {} · gap {} ({}, Shift+B)",
            mm(style.width),
            mm(style.gap),
            match ps.prefs.pick {
                Some(p) => p.label(),
                None if ps.prefs.width.is_some() || ps.prefs.gap.is_some() => "User",
                None => "Preferred",
            }
        ),
    ];
    // corner style: the radius belongs to the arcs; the start piece is named only when Space turned it
    let mut corners = if ps.arcs {
        format!("Corners 45° with arcs · radius {}", mm(ps.radius))
    } else {
        "Corners 45°".to_string()
    };
    if ps.arcs && !ps.preview.is_empty() {
        corners.push_str(&format!(" · {} arc(s) here", ps.arc_corners));
    }
    if ps.diagonal_first {
        corners.push_str(" · diagonal piece first");
    }
    lines.push(corners);
    if let Some((p, n)) = ps.lengths.filter(|_| !ps.preview.is_empty()) {
        lines.push(format!(
            "Length P {} · N {} · skew {}",
            mm(p.round() as tr_model::Coord),
            mm(n.round() as tr_model::Coord),
            mm((p - n).abs().round() as tr_model::Coord)
        ));
    }
    if !ps.preview.is_empty() {
        lines.push(
            if ps.clean {
                "The pair is clean here"
            } else {
                "The pair is not clean here (clearance / member gap)"
            }
            .to_string(),
        );
    }
    if ps.lookahead {
        lines.push(LOOK_AHEAD.to_string());
    }
    // Q-102: follow mode of the pair
    match &ps.follow {
        Some(super::PairFollow::Armed) => {
            lines.push("Follow (Shift+F): click the object the pair shall run along".to_string())
        }
        Some(super::PairFollow::On { .. }) => lines.push(FOLLOW_ON.to_string()),
        None => {}
    }
    if let Some(n) = ps.note {
        lines.push(n.to_string());
    }
    lines
}

/// Lines of the tuning commands: the command, the pattern, length now / with the pattern / target / tolerance (and
/// the rules' window), the members of a pair, the gauge (Shift+G) and the session's status line.
pub fn tune_lines(ts: &TuneState, prefs: &super::TunePrefs) -> Vec<String> {
    let mut lines = vec![ts.kind.name().to_string()];
    let f = |v: f64| mm(v.round() as tr_model::Coord);
    if let Some(ms) = ts.settings.filter(|_| ts.start.is_some()) {
        lines.push(format!(
            "{} · max amplitude {} · space {} · {} {} %",
            prefs.pattern.label(),
            mm(ms.max_amplitude),
            mm(ms.spacing),
            if ms.arcs { "arcs" } else { "miter" },
            prefs.miter_pct
        ));
    }
    if let Some(n) = ts.numbers.as_ref().filter(|_| ts.start.is_some()) {
        if ts.kind == super::TuneKind::Skew {
            lines.push(format!(
                "Shorter member {} → {} · other member {} · tolerance ± {}",
                f(n.now),
                f(n.tuned),
                f(n.target),
                f(n.tolerance)
            ));
        } else {
            lines.push(format!(
                "Length {} → {} · target {} · tolerance ± {}",
                f(n.now),
                f(n.tuned),
                f(n.target),
                f(n.tolerance)
            ));
        }
        if n.vias > 0.5 {
            lines.push(format!(
                "Signal length includes {} of vias (stack-up between the layers they connect)",
                f(n.vias)
            ));
        }
        if let Some((lo, hi)) = n.window {
            lines.push(if hi.is_finite() {
                format!(
                    "Rules allow {} … {} – {}",
                    f(lo),
                    f(hi),
                    if n.tuned < lo - n.tolerance {
                        "short"
                    } else if n.tuned > hi + n.tolerance {
                        "long"
                    } else {
                        "inside"
                    }
                )
            } else {
                format!("Rules ask for at least {}", f(lo))
            });
        }
        if let Some((p, q)) = n.members {
            lines.push(format!(
                "Members P {} · N {} · skew {}",
                f(p),
                f(q),
                f((p - q).abs())
            ));
        }
        if prefs.gauge {
            lines.push(gauge(n));
        }
    } else if ts.start.is_some() && ts.kind != super::TuneKind::Skew {
        lines.push(format!(
            "Target {} ({})",
            match prefs.target {
                super::TargetMode::Manual => format!("{:.3} mm", ts.target_mm),
                _ => "see below".to_string(),
            },
            prefs.target.label()
        ));
    }
    // with the numbers above, only the result part of the status line (after "…): ")
    let shown = ts.numbers.is_some() && ts.start.is_some();
    lines.push(match ts.status.rsplit_once("): ") {
        Some((_, result)) if shown => {
            let mut r = result.to_string();
            if let Some(first) = r.get(..1) {
                r = first.to_uppercase() + &r[1..];
            }
            r
        }
        _ => ts.status.clone(),
    });
    lines
}

/// The length gauge as one line of text: where the tuned length stands between the length before tuning and the
/// target (or inside the rules' window), and how much is missing or over.
pub fn gauge(n: &super::TuneNumbers) -> String {
    const CELLS: usize = 20;
    let (lo, hi) = match n.window {
        Some((lo, hi)) if hi.is_finite() && hi > lo => (lo.min(n.now), hi),
        _ => (n.now.min(n.target), n.now.max(n.target)),
    };
    // past the end when the pattern is not clipped to the target: the bar is full, the number goes on
    let frac = if hi > lo {
        ((n.tuned - lo) / (hi - lo)).max(0.0)
    } else {
        1.0
    };
    let filled = (frac.min(1.0) * CELLS as f64).round() as usize;
    let (least, most) = n.window.unwrap_or((n.target, n.target));
    let rest = if n.tuned < least - n.tolerance {
        format!("{} missing", mm((least - n.tuned).round() as i64))
    } else if n.tuned > most + n.tolerance {
        format!("{} over", mm((n.tuned - most).round() as i64))
    } else {
        "on target".to_string()
    };
    format!(
        "Gauge [{}{}] {:.0} % · {rest}",
        "=".repeat(filled),
        "-".repeat(CELLS - filled),
        frac * 100.0
    )
}

/// Lines of a drag of routed copper: what is dragged and where, the conflict mode, how far the router could follow
/// the cursor and what stopped it.
pub fn drag_lines(ds: &DragState, board: &tr_model::Board, prefs: &DragPrefs) -> Vec<String> {
    let mut lines = vec![
        format!(
            "Dragging {} of {} on {}",
            ds.what(),
            board.net_name(ds.net).unwrap_or("No Net"),
            board
                .stackup()
                .layer_name(tr_model::Layer::Copper(ds.layer))
        ),
        format!(
            "{} · Hugging {} (Shift+Space) · arcs {}",
            prefs.mode.label(),
            prefs.hugging.label(),
            if prefs.reround_arcs {
                "kept"
            } else {
                "left straight"
            }
        ),
    ];
    if matches!(
        ds.target,
        tr_route::drag::DragTarget::Corner { .. } | tr_route::drag::DragTarget::PairCorner { .. }
    ) {
        lines.push(format!(
            "Vertex action {} (Space) – {}",
            prefs.vertex.label(),
            prefs.vertex.what()
        ));
        if prefs.vertex == super::VertexAction::Smooth && ds.arcs > 0 {
            lines.push(format!("Smooth: {} arc(s) at the corners", ds.arcs));
        }
    }
    if prefs.hugging != super::HuggingStyle::Deg45 && ds.arcs > 0 {
        lines.push(format!(
            "Hugging {}: {} arc(s) at the corners",
            prefs.hugging.label(),
            ds.arcs
        ));
    }
    if ds.collisions > 0 {
        lines.push(format!(
            "Violates clearance to {} object(s) – not placed on release",
            ds.collisions
        ));
    } else if ds.applied < 0.999 {
        lines.push(format!(
            "Follows the cursor {:.0} % of the way",
            ds.applied * 100.0
        ));
    }
    if let Some(b) = &ds.blocked {
        lines.push(b.clone());
    }
    if ds.unreplaceable > 0 {
        lines.push(format!(
            "Would move {} object(s) the board editor cannot replace (component / pour) – not placed on release",
            ds.unreplaceable
        ));
    }
    lines
}

const LINES: &str = "tr_route_hud_lines";

/// Remember this frame's lines for the status bar (drawn before the canvas in the next frame).
pub fn publish(ctx: &egui::Context, lines: &[String]) {
    let stamp = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(LINES), (stamp, lines.join(" · "))));
}

/// The text a session published in the previous (or this) frame; `None` when no routing command runs.
pub fn published(ctx: &egui::Context) -> Option<String> {
    let now = ctx.cumulative_frame_nr();
    ctx.data(|d| d.get_temp::<(u64, String)>(egui::Id::new(LINES)))
        .filter(|(stamp, _)| now.saturating_sub(*stamp) <= 1)
        .map(|(_, t)| t)
}

/// The panel at the cursor's lower right (not interactive: clicks go to the board).
pub fn show(ctx: &egui::Context, cursor: egui::Pos2, lines: &[String]) {
    if lines.is_empty() {
        return;
    }
    egui::Area::new(egui::Id::new("tr_route_hud"))
        .order(egui::Order::Tooltip)
        .fixed_pos(cursor + egui::vec2(18.0, 18.0))
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                // one line per fact: near the window's edge the panel moves, the lines do not wrap
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                for (k, l) in lines.iter().enumerate() {
                    let t = egui::RichText::new(l).small();
                    ui.label(if k == 0 { t.strong() } else { t });
                }
            });
        });
}
