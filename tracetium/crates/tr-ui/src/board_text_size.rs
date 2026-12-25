//! The size of a board string in an installed outline font, for its automatic place ([`tr_model::auto_text`], Q-137).
use tr_model::units::{Point, Rect, UNITS_PER_NM};
use tr_model::{Font, Text};
use tr_out::geom::Pt;
use tr_out::ttfont::{find_face, text_contours, TextFace};

/// Outline of the letters of `t` from its position, not mirrored and not turned: the ink the outputs draw, which starts
/// at the position. `None` when it would not be the size the reference tool has: the face is not installed in this
/// style or lacks a character, several lines, or a space at an end (it counts there, the ink ends before it).
pub(crate) fn letters(t: &Text) -> Option<Rect> {
    let Font::TrueType { name, bold, italic } = &t.font else {
        return None;
    };
    if t.text.trim() != t.text || t.text.contains(char::is_control) {
        return None;
    }
    let (data, index) = find_face(name, *bold, *italic)?;
    let face = TextFace::parse(&data, index)?;
    let style = (face.tt().is_bold(), face.tt().is_italic());
    let known = |c| face.tt().glyph_index(c).is_some();
    if style != (*bold, *italic) || !t.text.chars().all(known) {
        return None;
    }
    let height = t.height / UNITS_PER_NM;
    let ink = text_contours(&face, &t.text, Pt::new(0, 0), height, 0.0, false);
    let mut r = Rect::EMPTY;
    for p in ink.iter().flatten() {
        r.include(Point::new(p.x * UNITS_PER_NM, p.y * UNITS_PER_NM));
    }
    (!r.is_empty()).then_some(r)
}
