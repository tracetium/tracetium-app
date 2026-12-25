//! Q-236 (D-129): the canvas strip of the editor beta notice ([`EDITOR_BETA_WARNING`]). Kept clear of the floating
//! tool bar and recorded as a canvas overlay ([`crate::overlay`]) so tests catch any overlap.
use crate::{activebar, overlay, theme, OpenProject, EDITOR_BETA_WARNING};

/// Shorter texts of the canvas beta notice, longest first, for a canvas too narrow for [`EDITOR_BETA_WARNING`] beside
/// the tool bar (the full text stays in Messages and on the notice's `Dismiss` hover).
pub const EDITOR_BETA_SHORT: [&str; 3] = [
    "Beta editor – back up your design files first",
    "Beta – back up your files",
    "Beta",
];

const PAD: egui::Vec2 = egui::vec2(8.0, 4.0);
const BTN: egui::Vec2 = egui::vec2(58.0, 20.0);
const GAP: f32 = 8.0;
/// Width of the strip without its text: padding on both sides and between the text and the button.
const CHROME: f32 = BTN.x + 3.0 * PAD.x;

/// Where the parts of the notice go on a canvas.
struct Place {
    strip: egui::Rect,
    button: egui::Rect,
    /// `None`: no room beside the button, which stands alone (its hover and Messages have the text).
    text: Option<(egui::Pos2, std::sync::Arc<egui::Galley>)>,
}

/// The strip never runs under the floating tool bar `bar` and stays in the bar's band (scripted and test clicks keep
/// out of that band, so the `Dismiss` button never takes a canvas click): left of the bar it shows the full text on
/// one or two lines, else the first of [`EDITOR_BETA_SHORT`] that fits on one line. Only when not even the shortest
/// fits there (a narrow canvas) does it go below the bar, the text wrapped beside the button. A strip of up to
/// [`CHROME`] (82 pt) – or one whose text would be cut within a word or be taller than the canvas – is the button
/// alone.
fn place(
    painter: &egui::Painter,
    rect: egui::Rect,
    bar: egui::Rect,
    color: egui::Color32,
) -> Place {
    let font = egui::FontId::proportional(11.5);
    let layout = |t: &str, wrap: f32| painter.layout(t.to_string(), font.clone(), color, wrap);
    let width_of = |t: &str| layout(t, f32::INFINITY).size().x;
    let left = rect.left() + GAP;
    let top = egui::pos2(left, rect.top() + 6.0);
    // room left of the bar for the text
    let beside = bar.left() - GAP - left - CHROME;
    let full = width_of(EDITOR_BETA_WARNING);
    let (min, galley) = if full <= beside || beside >= full * 0.5 + 24.0 {
        // the full text on one line, or on two (the 24 pt cover word breaks); both fit the bar's band
        (top, Some(layout(EDITOR_BETA_WARNING, beside)))
    } else if let Some(t) = EDITOR_BETA_SHORT.iter().find(|t| width_of(t) <= beside) {
        (top, Some(layout(t, beside)))
    } else {
        let min = egui::pos2(left, bar.bottom() + GAP);
        let room = rect.width() - 2.0 * GAP - CHROME;
        let longest = EDITOR_BETA_WARNING
            .split_whitespace()
            .map(width_of)
            .fold(0.0, f32::max);
        let wrapped = (room >= longest).then(|| layout(EDITOR_BETA_WARNING, room));
        let fits = |g: &std::sync::Arc<egui::Galley>| {
            min.y + g.size().y + 2.0 * PAD.y + GAP <= rect.bottom()
        };
        (min, wrapped.filter(fits))
    };
    let text = galley.as_ref().map_or(egui::Vec2::ZERO, |g| g.size());
    let chrome = if galley.is_some() {
        CHROME
    } else {
        BTN.x + 2.0 * PAD.x
    };
    let size = egui::vec2(text.x + chrome, text.y.max(BTN.y) + 2.0 * PAD.y);
    let strip = egui::Rect::from_min_size(min, size);
    let middle = strip.center().y;
    Place {
        strip,
        button: egui::Rect::from_min_size(
            egui::pos2(strip.right() - PAD.x - BTN.x, middle - BTN.y * 0.5),
            BTN,
        ),
        text: galley.map(|g| (egui::pos2(strip.left() + PAD.x, middle - text.y * 0.5), g)),
    }
}

/// Q-236 (D-129): non-modal dismissible yellow beta notice strip painted over the schematic / PCB canvas `rect`
/// ([`place`]). Consumes zero layout height above `allocate_painter` (so `rect` and `fit` never shift on show or
/// `Dismiss`), and only the `Dismiss` button is interactive (`egui::Area` at `Order::Middle` over its box) so clicks
/// and drags under the notice text still reach the canvas (S3-2). `board`: a board or footprint editor.
pub(crate) fn paint(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    rect: egui::Rect,
    doc: &str,
    board: bool,
    p: &mut OpenProject,
) {
    if !p.editor_beta_warned || p.editor_beta_banner_dismissed {
        return;
    }
    let pal = theme::palette(ui.ctx());
    let bar = activebar::bar_rect(activebar::kind_of(doc, board), rect);
    let Place {
        strip,
        button,
        text,
    } = place(painter, rect, bar, pal.wrn);
    painter.rect_filled(strip, 4.0, pal.bg2);
    painter.rect_stroke(
        strip,
        4.0,
        egui::Stroke::new(1.0, pal.wrn),
        egui::StrokeKind::Middle,
    );
    let mut content = button;
    if let Some((at, galley)) = text {
        content = content.union(egui::Rect::from_min_size(at, galley.size()));
        painter.galley(at, galley, pal.wrn);
    }
    overlay::record(
        ui.ctx(),
        overlay::Overlay {
            name: "beta notice",
            doc: doc.to_string(),
            canvas: rect,
            rect: strip,
            content,
        },
    );
    let id = egui::Id::new(("editor_beta_dismiss", doc));
    ui.ctx().data_mut(|d| d.insert_temp(notice_key(id), true));
    let dismissed = egui::Area::new(id)
        .order(egui::Order::Middle)
        .fixed_pos(button.min)
        .show(ui.ctx(), |ui| {
            ui.set_max_size(BTN);
            ui.add_sized(BTN, egui::Button::new("Dismiss").small())
                .on_hover_text(EDITOR_BETA_WARNING)
                .clicked()
        })
        .inner;
    if dismissed {
        p.editor_beta_banner_dismissed = true;
    }
}

fn notice_key(id: egui::Id) -> egui::Id {
    id.with("notice")
}

/// The layer is the button of this notice, not a dialog (see `esc_closes`).
pub(crate) fn is_notice(ctx: &egui::Context, layer: egui::LayerId) -> bool {
    ctx.data(|d| d.get_temp::<bool>(notice_key(layer.id)))
        .is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `check` in a pass with the fonts of the application loaded.
    fn with_fonts(check: impl Fn(&mut egui::Ui)) {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        // the fonts set above are there from the first pass on
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| check(ui));
        // nothing is drawn: the font texture is not needed
        out.textures_delta.clear();
    }

    /// Every canvas width from the button alone to a wide screen: the strip stays on the canvas and clear of the bar,
    /// the text stays inside the strip, beside the button and unbroken within its words.
    #[test]
    fn the_notice_fits_every_canvas_width() {
        with_fonts(|ui| {
            let painter = ui.painter().clone();
            let (mut alone, mut wrapped) = (0, 0);
            for w in (90..2600).step_by(5) {
                let rect =
                    egui::Rect::from_min_size(egui::pos2(40.0, 30.0), egui::vec2(w as f32, 700.0));
                let bar = activebar::bar_rect(activebar::BarKind::Board, rect);
                let at = place(&painter, rect, bar, egui::Color32::YELLOW);
                assert!(rect.contains_rect(at.strip), "{w}: {:?}", at.strip);
                assert!(!at.strip.intersects(bar), "{w}: {:?} {bar:?}", at.strip);
                assert!(at.strip.contains_rect(at.button), "{w}");
                let Some((pos, galley)) = at.text else {
                    alone += 1;
                    continue;
                };
                let text = egui::Rect::from_min_size(pos, galley.size());
                assert!(at.strip.contains_rect(text), "{w}: {text:?}");
                assert!(text.right() < at.button.left(), "{w}: {text:?}");
                wrapped += usize::from(galley.rows.len() > 2);
                for row in &galley.rows[..galley.rows.len() - 1] {
                    assert!(row.text().ends_with(' '), "{w}: {:?}", row.text());
                }
            }
            assert!(alone > 0 && wrapped > 0, "{alone} {wrapped}");
        });
    }

    #[test]
    fn up_to_82_points_only_the_button_is_left() {
        with_fonts(|ui| {
            for (strip, height) in [(74.0, 700.0), (82.0, 700.0), (300.0, 120.0)] {
                let size = egui::vec2(strip + 2.0 * GAP, height);
                let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
                let bar = activebar::bar_rect(activebar::BarKind::Sheet, rect);
                let at = place(ui.painter(), rect, bar, egui::Color32::YELLOW);
                assert!(at.text.is_none(), "{strip} × {height}");
                assert!(rect.contains_rect(at.strip), "{strip} × {height}");
            }
        });
    }
}
