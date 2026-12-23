//! In-place editor of a free board string (F2, UX baseline gap 8c slice 4) and, QUEUE Q-328, the note next to the
//! string when the typed text cannot be stored (empty, a special string starting with ".", more than 255
//! characters): the old text stays, the note says why and Messages gets one line naming field, object and document.

use crate::propfield;

/// State of the in-place editor of a free board string.
#[derive(Debug, Clone)]
pub(crate) struct BoardInPlace {
    pub id: u64,
    pub buf: String,
    pub orig: String,
    pub focused: bool,
}

/// Draws the one-line editor of `st` at the string `t` (the text highlighted on the first frame); true when the
/// editor lost the keyboard after that first frame (clicking away accepts).
pub(crate) fn editor(
    ui: &mut egui::Ui,
    view: &tr_render::View,
    rect: egui::Rect,
    doc: &str,
    t: &tr_model::Text,
    st: &mut BoardInPlace,
) -> bool {
    let px = view.len(t.height).clamp(10.0, 40.0);
    let a = view.to_screen(t.position);
    let box_ = egui::Rect::from_min_size(
        a - egui::vec2(0.0, px * 1.4),
        egui::vec2(
            (st.orig.chars().count() as f32 * px * 0.7).max(160.0),
            px * 1.6,
        ),
    )
    .intersect(rect.shrink(2.0));
    let te_id = egui::Id::new(("board_inplace_te", doc));
    let te = ui.put(
        box_,
        egui::TextEdit::singleline(&mut st.buf)
            .id(te_id)
            .font(egui::FontId::proportional(px))
            .desired_width(box_.width()),
    );
    if st.focused {
        return te.lost_focus();
    }
    te.request_focus();
    if let Some(mut ts) = egui::text_edit::TextEditState::load(ui.ctx(), te_id) {
        ts.cursor.set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(st.buf.chars().count()),
        )));
        ts.store(ui.ctx(), te_id);
    }
    st.focused = true;
    false
}

fn note_key(key: egui::Id) -> egui::Id {
    key.with("refused")
}

/// The editor of `st` (memory `key`) closed with the text `v`: the text to store when `accept`ed, changed and
/// storable; a text the String record cannot hold returns None, keeps the old one and leaves the note + Messages line.
pub(crate) fn accepted(
    ctx: &egui::Context,
    doc: &str,
    key: egui::Id,
    st: &BoardInPlace,
    v: String,
    accept: bool,
) -> Option<String> {
    ctx.data_mut(|d| d.remove::<(u64, String)>(note_key(key)));
    if !accept || v == st.orig {
        return None;
    }
    match propfield::text_reason(&v, propfield::TextLimits::BOARD_STRING) {
        Ok(v) => Some(v),
        Err(why) => {
            let note =
                propfield::refuse_on_canvas(ctx, doc, ("Text", "String"), &v, &st.orig, &why);
            ctx.data_mut(|d| d.insert_temp(note_key(key), (st.id, note)));
            None
        }
    }
}

/// Paints the note of a refused text below the string at `at(id)` (None = the string is gone or no longer the one
/// selected object: the note is dropped); hidden while an editor is open.
pub(crate) fn note(
    ui: &mut egui::Ui,
    painter: &egui::Painter,
    rect: egui::Rect,
    key: egui::Id,
    at: impl FnOnce(u64) -> Option<egui::Pos2>,
) {
    let Some((id, note)) = ui.data(|d| d.get_temp::<(u64, String)>(note_key(key))) else {
        return;
    };
    if ui.data(|d| d.get_temp::<BoardInPlace>(key)).is_some() {
        return;
    }
    let Some(a) = at(id) else {
        ui.data_mut(|d| d.remove::<(u64, String)>(note_key(key)));
        return;
    };
    let col = ui.visuals().error_fg_color;
    let font = egui::FontId::proportional(13.0);
    let galley = painter.layout(note.clone(), font, col, (rect.width() * 0.6).max(200.0));
    let r = egui::Rect::from_min_size(a, galley.size() + egui::vec2(8.0, 4.0))
        .intersect(rect.shrink(2.0));
    painter.rect_filled(r, 2.0, ui.visuals().extreme_bg_color);
    painter.rect_stroke(
        r,
        2.0,
        egui::Stroke::new(1.0, col),
        egui::StrokeKind::Inside,
    );
    ui.put(
        r.shrink2(egui::vec2(4.0, 2.0)),
        egui::Label::new(egui::RichText::new(note).color(col).size(13.0)).wrap(),
    );
}
