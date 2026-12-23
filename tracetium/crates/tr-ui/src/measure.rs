//! QUEUE Q-145 (parity P-pcb-0435): Reports › Measure Distance (Ctrl+M) on a board – click the start point, click the
//! end point (both snapped like every board pick); the result window shows the direct distance and its X / Y legs in
//! mm AND mil (Copy puts its text on the clipboard), the Messages panel gets the same line, and the measurement stays
//! drawn on the board – the direct line yellow, the X / Y legs light blue, labelled in the board units (Q toggles
//! them) – until Shift+C clears the overlays. The tool repeats until Esc / right-click.
//!
//! Overlays are transient (never saved) and kept per board document in egui memory.
use tr_model::units::{to_mil, to_mm};
use tr_model::{Coord, Point};

/// Overlay colours: the direct line (yellow) and the X / Y legs (light blue), as the reference documents them.
pub const DIRECT: egui::Color32 = egui::Color32::from_rgb(255, 230, 0);
pub const LEGS: egui::Color32 = egui::Color32::from_rgb(120, 190, 255);

/// One finished measurement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Measure {
    pub a: Point,
    pub b: Point,
}

impl Measure {
    pub fn dx(&self) -> Coord {
        (self.b.x - self.a.x).abs()
    }
    pub fn dy(&self) -> Coord {
        (self.b.y - self.a.y).abs()
    }
    /// Direct distance in board units (rounded to the nearest unit).
    pub fn direct(&self) -> Coord {
        (self.dx() as f64).hypot(self.dy() as f64).round() as Coord
    }
    /// The three result lines, each value in mm and in mil: `Distance = 12.7mm (500mil)`, `X Distance = …`,
    /// `Y Distance = …`.
    pub fn lines(&self) -> [String; 3] {
        [
            format!("Distance = {}", both(self.direct())),
            format!("X Distance = {}", both(self.dx())),
            format!("Y Distance = {}", both(self.dy())),
        ]
    }
    /// The Messages line of the measurement.
    pub fn message(&self) -> String {
        format!(
            "Measure Distance: {} – X {}, Y {}",
            both(self.direct()),
            both(self.dx()),
            both(self.dy())
        )
    }
}

/// `12.7mm (500mil)`.
pub fn both(v: Coord) -> String {
    format!("{}mm ({}mil)", trim(to_mm(v), 4), trim(to_mil(v), 3))
}

/// A length in one unit for the overlay labels: `12.7mm` / `500mil`.
pub fn one(v: Coord, mil: bool) -> String {
    if mil {
        format!("{}mil", trim(to_mil(v), 3))
    } else {
        format!("{}mm", trim(to_mm(v), 4))
    }
}

fn trim(v: f64, dec: usize) -> String {
    let s = format!("{v:.dec$}");
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    };
    if s == "-0" {
        "0".into()
    } else {
        s
    }
}

fn overlay_id(doc: &str) -> egui::Id {
    egui::Id::new(("bmeasures", doc))
}

/// The measurements drawn on board `doc`.
pub fn overlays(ctx: &egui::Context, doc: &str) -> Vec<Measure> {
    ctx.memory(|m| m.data.get_temp::<Vec<Measure>>(overlay_id(doc)))
        .unwrap_or_default()
}

/// Add a finished measurement to the overlays of `doc` and show it in the result window.
pub fn add(ctx: &egui::Context, doc: &str, m: Measure) {
    add_overlay(ctx, doc, m);
    ctx.memory_mut(|mm| mm.data.insert_temp(egui::Id::new("measure_result"), m));
}

/// Add a finished measurement to the overlays of `doc` (drawn on the board until Shift+C) without opening the
/// result window.
pub fn add_overlay(ctx: &egui::Context, doc: &str, m: Measure) {
    let mut v = overlays(ctx, doc);
    v.push(m);
    ctx.memory_mut(|mm| mm.data.insert_temp(overlay_id(doc), v));
}

impl crate::TracetiumApp {
    /// Reports › Measure Distance from `a` to `b` on board `doc` without the two clicks: the measurement is logged
    /// in Messages like the tool's own and drawn on the board as an overlay (no result window). Returns the
    /// measurement and whether it could be drawn – false while the window has not shown a frame yet.
    pub fn measure_between(&mut self, doc: &str, a: Point, b: Point) -> (Measure, bool) {
        let m = Measure { a, b };
        let drawn = match &self.egui_ctx {
            Some(ctx) => {
                add_overlay(ctx, doc, m);
                ctx.request_repaint();
                true
            }
            None => false,
        };
        self.messages.push(m.message());
        (m, drawn)
    }

    /// The measurement overlays drawn on board `doc`.
    pub fn measure_overlays(&self, doc: &str) -> Vec<Measure> {
        self.egui_ctx
            .as_ref()
            .map(|ctx| overlays(ctx, doc))
            .unwrap_or_default()
    }

    /// Shift+C on board `doc`: every measurement overlay goes; returns how many there were.
    pub fn measure_clear(&mut self, doc: &str) -> usize {
        let n = match &self.egui_ctx {
            Some(ctx) => {
                let n = clear(ctx, doc);
                ctx.request_repaint();
                n
            }
            None => 0,
        };
        if n > 0 {
            self.messages.push(format!(
                "Measure Distance: {n} measurement overlay(s) cleared"
            ));
        }
        n
    }
}

/// Shift+C: remove every measurement overlay of `doc`; returns how many there were.
pub fn clear(ctx: &egui::Context, doc: &str) -> usize {
    let n = overlays(ctx, doc).len();
    if n > 0 {
        ctx.memory_mut(|m| m.data.remove::<Vec<Measure>>(overlay_id(doc)));
    }
    n
}

/// Draw one measurement: the X leg from the start horizontally, the Y leg up / down to the end (light blue, only when
/// not zero), the direct line (yellow) with its length at the middle, the legs' lengths beside them.
pub fn draw(p: &egui::Painter, to_screen: &dyn Fn(Point) -> egui::Pos2, m: Measure, mil: bool) {
    let a = to_screen(m.a);
    let b = to_screen(m.b);
    let corner = to_screen(Point::new(m.b.x, m.a.y));
    let font = egui::FontId::monospace(12.0);
    if m.dx() != 0 && m.dy() != 0 {
        p.line_segment([a, corner], egui::Stroke::new(1.0, LEGS));
        p.line_segment([corner, b], egui::Stroke::new(1.0, LEGS));
        p.text(
            egui::pos2((a.x + corner.x) / 2.0, corner.y + 3.0),
            egui::Align2::CENTER_TOP,
            one(m.dx(), mil),
            font.clone(),
            LEGS,
        );
        p.text(
            egui::pos2(corner.x + 4.0, (corner.y + b.y) / 2.0),
            egui::Align2::LEFT_CENTER,
            one(m.dy(), mil),
            font.clone(),
            LEGS,
        );
    }
    p.line_segment([a, b], egui::Stroke::new(1.5, DIRECT));
    for q in [a, b] {
        p.circle_stroke(q, 3.0, egui::Stroke::new(1.0, DIRECT));
    }
    p.text(
        egui::pos2((a.x + b.x) / 2.0, (a.y + b.y) / 2.0 - 4.0),
        egui::Align2::CENTER_BOTTOM,
        one(m.direct(), mil),
        font,
        DIRECT,
    );
}

/// The Measure Distance result window (the last measurement): three lines in mm and mil, Copy (also Ctrl+C while the
/// window is in front) puts them on the clipboard, OK / × / Esc closes it. Returns a Messages line when copied.
pub fn result_window(ui: &mut egui::Ui) -> Option<String> {
    let id = egui::Id::new("measure_result");
    let m = ui.memory(|mm| mm.data.get_temp::<Measure>(id))?;
    let lines = m.lines();
    let text = lines.join("\n");
    let mut open = true;
    let mut close = false;
    let mut copy = false;
    let dlg = crate::dialog_window(ui.ctx(), "Measure Distance")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .show(ui.ctx(), |ui| {
            for l in &lines {
                ui.label(l);
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui
                    .button("Copy Results")
                    .on_hover_text("the three lines to the clipboard (Ctrl+C)")
                    .clicked()
                {
                    copy = true;
                }
                if ui.button("OK").clicked() {
                    close = true;
                }
            });
            if ui.input(|i| {
                i.events.iter().any(|e| matches!(e, egui::Event::Copy))
                    || ((i.modifiers.ctrl || i.modifiers.command) && i.key_pressed(egui::Key::C))
            }) && ui.rect_contains_pointer(ui.min_rect().expand(16.0))
            {
                copy = true;
            }
            if !ui.ctx().egui_wants_keyboard_input()
                && ui.input(|i| i.key_pressed(egui::Key::Enter))
            {
                close = true;
            }
        });
    crate::esc_closes(ui.ctx(), &dlg, &mut open);
    if !open || close {
        ui.memory_mut(|mm| mm.data.remove::<Measure>(id));
    }
    if copy {
        ui.ctx().copy_text(text);
        return Some(format!("Measure Distance: copied – {}", lines[0]));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::units::mm;

    #[test]
    fn lines_in_both_units() {
        let m = Measure {
            a: Point::new(0, 0),
            b: Point::new(mm(3.0), mm(4.0)),
        };
        assert_eq!(m.direct(), mm(5.0));
        let l = m.lines();
        assert_eq!(l[0], "Distance = 5mm (196.85mil)");
        assert_eq!(l[1], "X Distance = 3mm (118.11mil)");
        assert_eq!(l[2], "Y Distance = 4mm (157.48mil)");
        let back = Measure { a: m.b, b: m.a };
        assert_eq!(back.lines(), l, "direction does not matter");
        assert_eq!(one(mm(12.7), true), "500mil");
    }
}
