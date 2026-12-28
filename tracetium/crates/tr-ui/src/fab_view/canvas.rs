//! The picture of a fabrication tab and its tool row: pan and zoom like every board view, the layers from the far
//! side to the near one, the lit net, measurements and DFM markers.

use super::{First, MeasureKind, Ready, Reply};
use crate::measure::{self, one, Measure};
use crate::{board_units_mil, dfm, set_board_units_mil, zoom};
use egui::{Key, Sense, Stroke};
use std::sync::Arc;
use tr_check::fab_view_data::FabFunction;
use tr_model::{units, Coord, Point, Rect};
use tr_render::area_mesh::SideView;
use tr_render::palette::{ACCENT, PCB_BG, PCB_OUTLINE, SCH_FRAME, SCH_GRID};

/// How far a click may miss an object (screen points).
const REACH_PX: f32 = 5.0;

/// The document name of the zoom commands of a tab.
pub fn zoom_key(key: &str) -> String {
    format!("fabrication:{key}")
}

/// Is the layer inside the stack (seen through the board), not an outline or a drill file on top of everything?
fn in_stack(f: FabFunction) -> bool {
    matches!(
        f,
        FabFunction::Copper(_)
            | FabFunction::CopperBottom
            | FabFunction::CopperUnnumbered
            | FabFunction::Mask(_)
            | FabFunction::Paste(_)
            | FabFunction::Silk(_)
    )
}

/// The shown layers in the order they are painted; the last one is on top.
pub(super) fn paint_order(r: &Ready) -> Vec<usize> {
    let of = |stack: bool| {
        r.order
            .iter()
            .copied()
            .filter(move |i| r.layers[*i].shown && in_stack(r.set.files[*i].function) == stack)
    };
    // the list runs from the top of the board down
    let mut v: Vec<usize> = of(true).collect();
    if !r.flip {
        v.reverse();
    }
    v.extend(of(false));
    if let Some(c) = r.current.filter(|c| r.layers[*c].shown) {
        v.retain(|i| *i != c);
        v.push(c);
    }
    v
}

pub(super) fn show(ui: &mut egui::Ui, key: &str, r: &mut Ready, keys: bool, out: &mut Vec<Reply>) {
    let zkey = zoom_key(key);
    ui.horizontal_wrapped(|ui| tools(ui, &zkey, r, out));
    let mut status_line = String::new();
    let bar = egui::Panel::bottom(egui::Id::new(("fab_status", key))).resizable(false);
    let status_id = egui::Id::new(("fab_status_text", key));
    bar.show(ui, |ui| {
        let t: String = ui
            .memory(|m| m.data.get_temp(status_id))
            .unwrap_or_default();
        ui.add(egui::Label::new(egui::RichText::new(&t).monospace()).truncate())
            .on_hover_text("Q switches between mm and mil");
        let line = r.result.clone().unwrap_or_else(|| hint(r).to_string());
        ui.add(egui::Label::new(&line).truncate())
            .on_hover_text(&line);
    });

    let size = ui.available_size().max(egui::Vec2::splat(40.0));
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Other, true, "Fabrication canvas")
    });
    let extent = r.extent();
    let flip = r.flip;
    let mut view = r.view.unwrap_or_else(|| {
        let mut v = tr_render::View::new(rect);
        let side = SideView { view: v, flip };
        v.fit(side.mirror_rect(extent), 0.03);
        v
    });
    view.screen = rect;
    let mirrored = |b: Rect| SideView { view, flip }.mirror_rect(b);
    let fit = mirrored(extent);
    let selected = r
        .picked
        .as_ref()
        .and_then(|p| p.lit.as_ref())
        .map(|l| mirrored(l.bbox()));
    crate::navigate(ui, &resp, &mut view, fit, &zkey, &|| fit, &|| selected);
    r.view = Some(view);
    let side = SideView { view, flip };
    let picking = zoom::waiting(ui.ctx(), &zkey).is_some();
    let mil = board_units_mil(ui.ctx());
    let pointer = resp.hover_pos();
    let cursor = pointer.map(|p| side.to_board(p));
    let reach = (REACH_PX as f64 / view.scale).min(units::mm(100.0) as f64) as Coord;

    if !picking {
        pointer_input(ui, &resp, r, &side, reach, keys, out);
    }

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, PCB_BG);
    let step = grid_step(view.scale, mil);
    if r.grid {
        grid(&painter, &side, step);
    }
    layers(&painter, r, &side);
    overlays(ui, &painter, r, &side, cursor, reach, mil);

    // DFM markers of the last check of these files
    dfm::paint(
        ui,
        &painter,
        rect,
        &|p| side.to_screen(p),
        &zkey,
        r.dfm.as_ref(),
        &|_| true,
    );
    if let Some(p) = pointer.filter(|_| !resp.dragged()) {
        let lines = dfm::hover_lines(r.dfm.as_ref(), &|_| true, &|p| side.to_screen(p), p);
        if !lines.is_empty() {
            resp.clone().on_hover_text_at_pointer(lines.join("\n"));
        }
    }
    if let Some(c) = cursor {
        status_line = format!("X {}  Y {}   ", one(c.x, mil), one(c.y, mil));
    }
    status_line.push_str(&format!("{:.0} %", zoom::percent(view.scale)));
    if r.grid {
        status_line.push_str(&format!("   grid {}", one(step, mil)));
    }
    if flip {
        status_line.push_str("   seen from the bottom");
    }
    let changed = ui.memory_mut(|m| {
        let t = m.data.get_temp_mut_or_default::<String>(status_id);
        let c = *t != status_line;
        *t = status_line;
        c
    });
    if changed {
        ui.ctx().request_repaint();
    }
}

fn hint(r: &Ready) -> &'static str {
    match (r.measuring, r.first.is_some()) {
        (Some(MeasureKind::Points), false) => "Measure Distance: click the first point",
        (Some(MeasureKind::Points), true) => "Measure Distance: click the second point",
        (Some(MeasureKind::Edges), false) => "Measure Clearance: click the first object",
        (Some(MeasureKind::Edges), true) => "Measure Clearance: click the second object",
        _ => {
            "Click an object for its net and aperture; right-drag moves the view, Ctrl+wheel zooms"
        }
    }
}

fn tools(ui: &mut egui::Ui, zkey: &str, r: &mut Ready, out: &mut Vec<Reply>) {
    if ui
        .button("Fit")
        .on_hover_text("Show every shown layer (Ctrl+PgDn with the pointer over the picture)")
        .clicked()
    {
        zoom::request(ui.ctx(), zkey, zoom::ZoomCmd::FitAll);
    }
    if ui
        .selectable_label(r.flip, "Flip Board")
        .on_hover_text("See the board from the bottom side")
        .clicked()
    {
        r.turn();
    }
    ui.separator();
    for (kind, text, tip) in [
        (
            MeasureKind::Points,
            "Measure Distance",
            "Distance between two points; centres and track ends near the click are taken (Ctrl+M)",
        ),
        (
            MeasureKind::Edges,
            "Measure Clearance",
            "Shortest gap between the edges of two objects",
        ),
    ] {
        let on = r.measuring == Some(kind);
        if ui.selectable_label(on, text).on_hover_text(tip).clicked() {
            r.measure((!on).then_some(kind));
            r.result = None;
        }
    }
    if ui
        .add_enabled(
            !r.measures.is_empty(),
            egui::Button::new("Clear Measurements"),
        )
        .on_hover_text("Remove the drawn measurements (Shift+C)")
        .on_disabled_hover_text("Nothing was measured yet")
        .clicked()
    {
        r.measures.clear();
        r.result = None;
    }
    ui.separator();
    ui.checkbox(&mut r.grid, "Grid")
        .on_hover_text("Lines under the picture; the status line says their distance");
    let mil = board_units_mil(ui.ctx());
    if ui
        .button(if mil { "mil" } else { "mm" })
        .on_hover_text("Units of every shown size (Q)")
        .clicked()
    {
        set_board_units_mil(ui.ctx(), !mil);
    }
    let field = ui
        .add(
            egui::TextEdit::singleline(&mut r.goto)
                .desired_width(90.0)
                .hint_text("X, Y")
                .text_color_opt(r.goto_bad.then(|| crate::theme::palette(ui.ctx()).err)),
        )
        .on_hover_text("A place of the board in the shown units, for example 12.5, 30");
    let entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let go = ui
        .add_enabled(!r.goto.trim().is_empty(), egui::Button::new("Go To"))
        .on_hover_text("Show this place in the middle of the view")
        .on_disabled_hover_text("Type X, Y first")
        .clicked();
    if go || (entered && !r.goto.trim().is_empty()) {
        r.go_to(mil);
    }
    ui.separator();
    if ui
        .button("Check These Files…")
        .on_hover_text("DFM check: these files against what a PCB maker's process can build")
        .clicked()
    {
        out.push(Reply::Dfm);
    }
    if r.dfm.is_some()
        && ui
            .button("Clear DFM Marks")
            .on_hover_text("Remove the marks of the last DFM check")
            .clicked()
    {
        r.dfm = None;
    }
}

#[allow(clippy::too_many_arguments)]
fn pointer_input(
    ui: &mut egui::Ui,
    resp: &egui::Response,
    r: &mut Ready,
    side: &SideView,
    reach: Coord,
    keys: bool,
    out: &mut Vec<Reply>,
) {
    if keys && !ui.ctx().egui_wants_keyboard_input() {
        let (units, clear) = ui.input(|i| {
            (
                !i.modifiers.any() && i.key_pressed(Key::Q),
                i.modifiers.shift_only() && i.key_pressed(Key::C),
            )
        });
        if units {
            set_board_units_mil(ui.ctx(), !board_units_mil(ui.ctx()));
        }
        if clear {
            r.measures.clear();
            r.result = None;
        }
    }
    if resp.clicked() {
        if let Some(at) = resp.interact_pointer_pos() {
            let p = side.to_board(at);
            r.mark = None;
            match r.measuring {
                Some(kind) => {
                    if let Some(line) = r.measure_click(kind, p, reach) {
                        out.push(Reply::Message(line));
                    } else if r.first.is_some() {
                        r.result = None;
                    }
                }
                None => click(ui.ctx(), r, side, at, p, reach),
            }
        }
    }
    if r.measuring.is_some() {
        // like every tool: the right button ends it
        if resp.secondary_clicked() {
            r.measure(None);
        }
        return;
    }
    resp.context_menu(|ui| {
        let has = r.picked.is_some();
        let on = r.picked.as_ref().map(|p| p.hit().object.file);
        if ui
            .add_enabled(has, egui::Button::new("Show Only Its Layer"))
            .on_disabled_hover_text("Click an object first")
            .clicked()
        {
            if let Some(i) = on {
                r.solo(i);
                r.current = Some(i);
            }
            ui.close();
        }
        if ui
            .add_enabled(has, egui::Button::new("Clear Selection  Esc"))
            .on_disabled_hover_text("Nothing is selected")
            .clicked()
        {
            r.picked = None;
            ui.close();
        }
        ui.separator();
        if ui.button("Measure Distance  Ctrl+M").clicked() {
            r.measure(Some(MeasureKind::Points));
            ui.close();
        }
        if ui.button("Measure Clearance").clicked() {
            r.measure(Some(MeasureKind::Edges));
            ui.close();
        }
        ui.separator();
        if ui.button("Flip Board").clicked() {
            r.turn();
            ui.close();
        }
        if ui.button("Check These Files…").clicked() {
            out.push(Reply::Dfm);
            ui.close();
        }
    });
}

/// A click without a tool: the object on top; at the same place again the next one.
fn click(
    ctx: &egui::Context,
    r: &mut Ready,
    side: &SideView,
    at: egui::Pos2,
    p: Point,
    reach: Coord,
) {
    let again = r
        .picked
        .as_ref()
        .is_some_and(|k| side.to_screen(k.at).distance(at) < 3.0);
    if again {
        r.pick_next(ctx);
        return;
    }
    let order = paint_order(r);
    let mut hits = r.set.query_at(p, reach, &|i| r.layers[i].shown);
    hits.sort_by_key(|h| std::cmp::Reverse(order.iter().position(|i| *i == h.object.file)));
    r.pick(hits, 0, p, ctx);
}

fn layers(painter: &egui::Painter, r: &mut Ready, side: &SideView) {
    let lit = r.picked.as_ref().and_then(|p| p.lit.clone());
    // a lit net stands out: the rest steps back
    let opacity = r.opacity * if lit.is_some() { 0.35 } else { 1.0 };
    for i in paint_order(r) {
        let l = &mut r.layers[i];
        let colour = l.colour.gamma_multiply(opacity);
        let fresh = matches!(&l.cache, Some((s, c, _)) if s == side && *c == colour);
        if !fresh {
            l.cache = Some((*side, colour, Arc::new(l.mesh.on_screen(side, colour))));
        }
        if let Some((_, _, m)) = &l.cache {
            painter.add(egui::Shape::Mesh(m.clone()));
        }
        for h in &l.unknown {
            let c = side.to_screen(*h);
            if side.view.screen.expand(8.0).contains(c) {
                let s = Stroke::new(1.0, l.colour);
                painter.circle_stroke(c, 4.0, s);
                cross(painter, c, 6.0, s);
            }
        }
    }
    if let Some(m) = lit {
        painter.add(egui::Shape::mesh(m.on_screen(side, ACCENT)));
    }
}

fn cross(painter: &egui::Painter, c: egui::Pos2, r: f32, s: Stroke) {
    painter.line_segment([c - egui::vec2(r, 0.0), c + egui::vec2(r, 0.0)], s);
    painter.line_segment([c - egui::vec2(0.0, r), c + egui::vec2(0.0, r)], s);
}

fn overlays(
    ui: &egui::Ui,
    painter: &egui::Painter,
    r: &Ready,
    side: &SideView,
    cursor: Option<Point>,
    reach: Coord,
    mil: bool,
) {
    let to = |p: Point| side.to_screen(p);
    if let Some(p) = &r.picked {
        painter.circle_stroke(to(p.hit().at), 5.0, Stroke::new(1.5, PCB_OUTLINE));
    }
    if let Some(m) = r.mark {
        cross(painter, to(m), 14.0, Stroke::new(1.5, ACCENT));
    }
    for m in &r.measures {
        measure::draw(painter, &to, *m, mil);
    }
    let shown = |i: usize| r.layers[i].shown;
    match (r.measuring, &r.first, cursor) {
        (Some(MeasureKind::Points), first, Some(c)) => {
            let snapped = r.set.snap_centre(c, reach, &shown);
            if let Some(s) = snapped {
                painter.circle_stroke(to(s), 6.0, Stroke::new(1.5, ACCENT));
            }
            if let Some(First::Point(a)) = first {
                let m = Measure {
                    a: *a,
                    b: snapped.unwrap_or(c),
                };
                measure::draw(painter, &to, m, mil);
            }
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        (Some(MeasureKind::Edges), first, c) => {
            if let Some(First::Object(h)) = first {
                let s = Stroke::new(1.5, measure::DIRECT);
                painter.circle_stroke(to(h.at), 7.0, s);
            }
            if c.is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
        }
        _ => {}
    }
}

/// Distance of the grid lines: 1, 2 or 5 × 10ⁿ of the unit, at least 24 screen points.
pub(super) fn grid_step(scale: f64, mil: bool) -> Coord {
    let mut unit = if mil {
        units::mil(1.0) as f64
    } else {
        units::mm(0.01) as f64
    };
    loop {
        for k in [1.0, 2.0, 5.0] {
            if unit * k * scale >= 24.0 || unit > 1e13 {
                return (unit * k) as Coord;
            }
        }
        unit *= 10.0;
    }
}

fn grid(painter: &egui::Painter, side: &SideView, step: Coord) {
    let v = side.visible();
    let s = Stroke::new(1.0, SCH_GRID);
    let axis = Stroke::new(1.0, SCH_FRAME);
    let screen = side.view.screen;
    let lines = |a: Coord, b: Coord| {
        let first = a.div_euclid(step);
        // a window is a few thousand points wide and the lines are 24 apart
        (first..=b.div_euclid(step))
            .take(2000)
            .map(move |k| k * step)
    };
    for x in lines(v.min.x, v.max.x) {
        let sx = side.to_screen(Point::new(x, 0)).x;
        painter.vline(sx, screen.y_range(), if x == 0 { axis } else { s });
    }
    for y in lines(v.min.y, v.max.y) {
        let sy = side.to_screen(Point::new(0, y)).y;
        painter.hline(screen.x_range(), sy, if y == 0 { axis } else { s });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_lines_stay_apart_at_every_zoom() {
        for mil in [false, true] {
            for e in -13..-3 {
                let scale = 10f64.powi(e) * 3.0;
                let px = grid_step(scale, mil) as f64 * scale;
                assert!(px >= 24.0 || grid_step(scale, mil) > 1_000_000_000_000);
                if grid_step(scale, mil) > units::mm(0.1) {
                    assert!(px <= 240.0, "{px}");
                }
            }
        }
    }
}
