//! Negated net names on a net label (QUEUE Q-338): in `R\S\T\` every backslash negates the character before it. The
//! label shows the name without the backslashes and a bar over the negated characters; the stored text is not touched.
//!
//! Measured in the reference tool (vector output, Times New Roman 8–28, Arial 10 / 20, Times New Roman 20 bold; ±3 mil):
//! - the bar is a 9.1 mil stroke at every font size, in the colour of the text;
//! - its centre lies one font ascent above the baseline (65.0 / 80.1 / 110.7 / 161.3 / 222.9 mil for Times New Roman
//!   8 / 10 / 14 / 20 / 28);
//! - it runs from the origin of the first negated character to the advance of the last one, without an overhang, and
//!   turns with the text, always on the text's top side;
//! - a leading backslash (nothing before it to negate) is not drawn and gives no bar.
//!
//! Not measured: a text of backslashes only (kept as stored, so the label stays visible) and several backslashes in a
//! row (they negate the same character once).

use egui::{Shape, Stroke};
use tr_model::sch::{SchObject, Sheet};
use tr_model::units::{mil, Coord, Point, Rect};

/// Stroke width of the negation bar in sheet mil, the same for every font size.
pub const BAR_PEN_MIL: f64 = 9.1;

/// What a net label shows for its stored text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetLabelText {
    /// The name without its negation marks.
    pub text: String,
    /// Runs of negated characters: `start..end` in characters of [`Self::text`], in order, never touching.
    pub negated: Vec<std::ops::Range<usize>>,
}

impl NetLabelText {
    /// Splits a stored net name into the drawn characters and the negated runs (`~1` = line break).
    pub fn of(stored: &str) -> NetLabelText {
        let mut text = String::with_capacity(stored.len());
        let mut negated: Vec<std::ops::Range<usize>> = Vec::new();
        let mut n = 0;
        let mut last = None;
        for c in stored.replace("~1", "\n").chars() {
            if c != '\\' {
                text.push(c);
                last = Some(c);
                n += 1;
            } else if last.is_some_and(|l| l != '\n') {
                match negated.last_mut() {
                    Some(r) if r.end == n => {} // the character is negated already
                    Some(r) if r.end + 1 == n => r.end = n,
                    _ => negated.push(n - 1..n),
                }
            }
        }
        if text.is_empty() {
            return NetLabelText {
                text: stored.to_string(),
                negated: Vec::new(),
            };
        }
        NetLabelText { text, negated }
    }
}

/// Ascent of the label's font in sheet mil = height of the bar's centre above the baseline.
fn ascent_mil(sheet: &Sheet, font_id: u16) -> Option<f64> {
    let (name, bold, size) = font(sheet, font_id);
    let m = crate::sheet_fonts::face(name, bold).metrics()?;
    Some(m.ascender_em() * crate::textlayout::em_mil(size))
}

/// Family, bold and size of a sheet font (the painter's fallback for a font the table lacks).
fn font(sheet: &Sheet, font_id: u16) -> (&str, bool, f64) {
    sheet
        .font(font_id)
        .map(|f| (f.name.as_str(), f.bold, f.size as f64))
        .unwrap_or(("Times New Roman", false, 10.0))
}

/// The bars over the drawn label `shape` (the text shape of `shown.text`), one line per negated run and row. They take
/// their ends from the laid-out glyphs, so they fit the text at every zoom and rotation.
pub fn bars(
    sheet: &Sheet,
    font_id: u16,
    shown: &NetLabelText,
    shape: &Shape,
    view: &crate::View,
    col: egui::Color32,
) -> Vec<Shape> {
    let Shape::Text(t) = shape else {
        return Vec::new();
    };
    if shown.negated.is_empty() {
        return Vec::new();
    }
    let Some(ascent) = ascent_mil(sheet, font_id) else {
        return Vec::new();
    };
    let up = view.len(mil(ascent));
    let stroke = Stroke::new(view.len(mil(BAR_PEN_MIL)).max(1.0), col);
    let (sn, cs) = t.angle.sin_cos();
    let at = |x: f32, y: f32| t.pos + egui::vec2(x * cs - y * sn, x * sn + y * cs);
    let mut out = Vec::new();
    let mut first = 0; // index of the row's first character in the text
    for row in &t.galley.rows {
        let glyphs = &row.row.glyphs;
        for r in &shown.negated {
            let from = r.start.saturating_sub(first);
            let to = r.end.saturating_sub(first).min(glyphs.len());
            let run = glyphs.get(from..to).unwrap_or_default();
            let (Some(a), Some(b)) = (run.first(), run.last()) else {
                continue;
            };
            let y = row.pos.y + a.pos.y - up;
            let (x0, x1) = (row.pos.x + a.pos.x, row.pos.x + b.max_x());
            out.push(Shape::line_segment([at(x0, y), at(x1, y)], stroke));
        }
        first += glyphs.len() + usize::from(row.ends_with_newline);
    }
    out
}

/// What the label occupies for hit tests and the selection frame: the box of the shown text and its bars.
pub fn extent(sheet: &Sheet, o: &SchObject) -> Rect {
    let shown = NetLabelText::of(&o.text);
    let (at, turn) = (o.location, o.orientation);
    let rows = shown.text.replace('\n', "~1");
    let mut r = crate::pick::text_box(sheet, at, &rows, o.font_id, turn, 0);
    if shown.negated.is_empty() {
        return r;
    }
    let (name, bold, size) = font(sheet, o.font_id);
    let Some(m) = crate::sheet_fonts::face(name, bold).metrics() else {
        return r;
    };
    let em = crate::textlayout::em_mil(size);
    let rows: Vec<&str> = shown.text.split('\n').collect();
    let mut first = 0;
    for (k, row) in rows.iter().enumerate() {
        let chars: Vec<char> = row.chars().collect();
        let x_at = |n: usize| chars[..n].iter().map(|c| m.advance_em(*c)).sum::<f64>() * em;
        // the last row stands on the anchor's text box, the others one line height higher each
        let above = (rows.len() - 1 - k) as f64;
        let y = (m.ascender_em() + m.descender_em()) * em * (above + 1.0) + BAR_PEN_MIL / 2.0;
        for n in &shown.negated {
            let from = n.start.saturating_sub(first);
            let to = n.end.saturating_sub(first).min(chars.len());
            if from < to {
                r.include(at + turned(mil(x_at(from)), mil(y), turn));
                r.include(at + turned(mil(x_at(to)), mil(y), turn));
            }
        }
        first += chars.len() + 1;
    }
    r
}

/// `(x, y)` turned by `orient` × 90° counter-clockwise.
fn turned(x: Coord, y: Coord, orient: u8) -> Point {
    match orient & 3 {
        0 => Point::new(x, y),
        1 => Point::new(-y, x),
        2 => Point::new(-x, -y),
        _ => Point::new(y, -x),
    }
}
