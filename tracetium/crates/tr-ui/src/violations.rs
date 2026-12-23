//! Violation markers on the board (Q-041 phase 5, spec §4.2): every listed violation of the board's last design
//! rule check is drawn at its marker point – a ring with a cross in the error colour, the same size at every zoom –
//! until the next run replaces the result or Tools › Reset Error Markers forgets it. Markers are session state.
//! The violations of the online check (phase 7, `online_drc.rs`) are marked the same way while it is on; a place
//! both lists name gets one marker. A Component Clearance violation of a rule with "Show actual violation distances"
//! also gets its distance line: from the closest point of one body to the other's, with the distance (Q-107).

use crate::drc_dialog::LastDrc;
use tr_model::{Layer, Point};

/// Marker points of a result: one per listed violation whose layer is shown (a violation without a layer – a net
/// in pieces, a hole size – is always shown). Nothing when the run had Create Violations off.
pub fn marker_points(last: &LastDrc, visible: &dyn Fn(Layer) -> bool) -> Vec<Point> {
    if !last.markers {
        return Vec::new();
    }
    points_of(&last.result.violations, visible)
}

fn points_of(list: &[tr_check::Violation], visible: &dyn Fn(Layer) -> bool) -> Vec<Point> {
    list.iter()
        .filter(|v| v.layer.is_none_or(visible))
        .map(|v| v.at)
        .collect()
}

/// Marker points of the last batch result and the online list together, each place once.
pub fn all_marker_points(
    last: Option<&LastDrc>,
    online: Option<&[tr_check::Violation]>,
    visible: &dyn Fn(Layer) -> bool,
) -> Vec<Point> {
    let mut pts = last.map(|l| marker_points(l, visible)).unwrap_or_default();
    let mut seen: std::collections::HashSet<Point> = pts.iter().copied().collect();
    for at in points_of(online.unwrap_or(&[]), visible) {
        if seen.insert(at) {
            pts.push(at);
        }
    }
    pts
}

/// How close (screen pixels) the pointer must be to a marker for its hover text.
pub const HOVER_PX: f32 = 8.0;

/// Hover text of the markers under the pointer (Q-074): for every violation of the last batch result (when it
/// drew markers) and of the online list whose marker is within [`HOVER_PX`] of `pointer`, a heading
/// `Violation · <type> (rule <name>)` and its message. At most five violations, then `… and n more`.
pub fn hover_lines(
    last: Option<&LastDrc>,
    online: Option<&[tr_check::Violation]>,
    visible: &dyn Fn(Layer) -> bool,
    view: &tr_render::View,
    pointer: egui::Pos2,
) -> Vec<String> {
    let batch = last
        .filter(|l| l.markers)
        .map(|l| l.result.violations.as_slice())
        .unwrap_or(&[]);
    let mut seen = std::collections::HashSet::new();
    let near: Vec<&tr_check::Violation> = batch
        .iter()
        .chain(online.unwrap_or(&[]).iter())
        .filter(|v| v.layer.is_none_or(visible))
        .filter(|v| view.to_screen(v.at).distance(pointer) <= HOVER_PX)
        .filter(|v| seen.insert((v.at, v.message.clone())))
        .collect();
    let mut out = Vec::new();
    for v in near.iter().take(5) {
        let rule = if v.rule_name.is_empty() {
            String::new()
        } else {
            format!(" (rule {})", v.rule_name)
        };
        out.push(format!("Violation · {}{rule}", v.type_name()));
        out.push(v.message.clone());
    }
    if near.len() > 5 {
        out.push(format!("… and {} more", near.len() - 5));
    }
    out
}

/// Distance lines of a result and of the online list (Component Clearance with "Show actual violation distances"
/// on – QUEUE Q-107): the closest points of the two objects and the measured distance; each line once.
pub fn distance_lines(
    last: Option<&LastDrc>,
    online: Option<&[tr_check::Violation]>,
    visible: &dyn Fn(Layer) -> bool,
) -> Vec<(Point, Point, tr_model::Coord)> {
    let batch = last
        .filter(|l| l.markers)
        .map(|l| l.result.violations.as_slice())
        .unwrap_or(&[]);
    let mut out: Vec<(Point, Point, tr_model::Coord)> = Vec::new();
    for v in batch.iter().chain(online.unwrap_or(&[]).iter()) {
        if !v.layer.is_none_or(visible) {
            continue;
        }
        if let Some((a, b)) = v.line {
            let d = v.actual.unwrap_or(0);
            if !out.iter().any(|x| (x.0, x.1) == (a, b)) {
                out.push((a, b, d));
            }
        }
    }
    out
}

fn lines_id(doc: &str) -> egui::Id {
    egui::Id::new(("drc_distance_lines", doc))
}

/// Number of distance lines the last frame drew on board `doc` (inside the view), for tests and ui-scripts.
pub fn painted_lines(ctx: &egui::Context, doc: &str) -> usize {
    ctx.data(|d| d.get_temp::<usize>(lines_id(doc)))
        .unwrap_or(0)
}

fn count_id(doc: &str) -> egui::Id {
    egui::Id::new(("drc_marker_count", doc))
}

/// Number of markers the last frame drew on board `doc` (inside the view), for tests and ui-scripts.
pub fn painted(ctx: &egui::Context, doc: &str) -> usize {
    ctx.data(|d| d.get_temp::<usize>(count_id(doc)))
        .unwrap_or(0)
}

/// Draw the markers of board `doc` over its canvas (after the board and its selection).
pub fn paint(
    ui: &egui::Ui,
    painter: &egui::Painter,
    view: &tr_render::View,
    doc: &str,
    last: Option<&LastDrc>,
    online: Option<&[tr_check::Violation]>,
    visible: &dyn Fn(Layer) -> bool,
) {
    let mut n = 0usize;
    if last.is_some() || online.is_some() {
        let mut pal = crate::theme::palette(ui.ctx());
        // Q-146: View Configuration › System Colours › DRC Error Markers
        pal.err = tr_render::viewcfg::system_or(tr_render::viewcfg::SysColor::Violations, pal.err);
        let ring = egui::Stroke::new(1.5, pal.err);
        let halo = egui::Stroke::new(3.5, egui::Color32::from_black_alpha(150));
        let screen = view.screen.expand(8.0);
        for at in all_marker_points(last, online, visible) {
            let c = view.to_screen(at);
            if !screen.contains(c) {
                continue;
            }
            n += 1;
            let d = 3.2;
            for s in [halo, ring] {
                painter.circle_stroke(c, 6.0, s);
                painter.line_segment([c + egui::vec2(-d, -d), c + egui::vec2(d, d)], s);
                painter.line_segment([c + egui::vec2(-d, d), c + egui::vec2(d, -d)], s);
            }
        }
    }
    let mut lines = 0usize;
    if last.is_some() || online.is_some() {
        let mut pal = crate::theme::palette(ui.ctx());
        // Q-146: View Configuration › System Colours › DRC Error Markers
        pal.err = tr_render::viewcfg::system_or(tr_render::viewcfg::SysColor::Violations, pal.err);
        let screen = view.screen.expand(8.0);
        for (a, b, d) in distance_lines(last, online, visible) {
            let (pa, pb) = (view.to_screen(a), view.to_screen(b));
            if !screen.contains(pa) && !screen.contains(pb) {
                continue;
            }
            lines += 1;
            painter.line_segment(
                [pa, pb],
                egui::Stroke::new(3.0, egui::Color32::from_black_alpha(150)),
            );
            painter.line_segment([pa, pb], egui::Stroke::new(1.2, pal.err));
            for e in [pa, pb] {
                painter.circle_filled(e, 2.5, pal.err);
            }
            let m = pa + (pb - pa) * 0.5 + egui::vec2(0.0, -10.0);
            painter.text(
                m,
                egui::Align2::CENTER_BOTTOM,
                format!("{:.3} mm", tr_model::units::to_mm(d)),
                egui::FontId::proportional(11.0),
                pal.err,
            );
        }
    }
    ui.ctx().data_mut(|d| {
        d.insert_temp(count_id(doc), n);
        d.insert_temp(lines_id(doc), lines);
    });
}
