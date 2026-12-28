//! PcbDoc writer: a new size, stroke width or font of a text that is in the file already, and of a copy of one.
//! A child module of `pcbwrite` (G23 split).
//!
//! Fields of the geometry block of a `Texts6` record: height at 21, stroke width at
//! 36, font from 43 on as [`crate::pcbdoc::text_style`] reads it. Only the fields that differ are written.
//!
//! The place stays: a string grows from its position (left bottom). A record with 1 in byte 240 is placed by the
//! alignment point at 244 / 248 instead (measured in the reference tool 26.10.1), and where that point lies depends on
//! the size of the string as that tool draws it, which we do not know. Such a record is written aligned left bottom.

use super::{err, get_i32, set_i32, text_place, to_refeda, Rec, Structure};
use crate::pcbdoc::{text_style, SourceMap};
use tr_model::{Board, BoardBuilder, Coord, Font, Text, TextRole};

const HEIGHT: usize = 21;
const STROKE_WIDTH: usize = 36;
/// 1 = TrueType, 0 = stroke; then bold, italic and the name.
const FONT: usize = 43;
const NAME: std::ops::Range<usize> = 46..110;
/// UTF-16 units of a font name; the last unit of the field is its NUL.
const NAME_UNITS: usize = 31;
const ALIGNED: usize = 240;
const ALIGNMENT: usize = 132;
const LEFT_BOTTOM: u8 = 3;

/// How the letters of a text look.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Style {
    height: Coord,
    stroke_width: Coord,
    font: Font,
}

impl Style {
    fn of(t: &Text) -> Style {
        Style {
            height: t.height,
            stroke_width: t.stroke_width,
            font: t.font.clone(),
        }
    }

    pub(super) fn put_on(&self, t: &mut Text) {
        (t.height, t.stroke_width, t.font) = (self.height, self.stroke_width, self.font.clone());
    }
}

/// `t` is the designator or comment string of a component, not a text of its footprint.
fn is_own(t: &Text) -> bool {
    t.component.is_some() && t.role != TextRole::Free
}

/// The style of own string `t` of an added copy; the copied record gets it from [`style_copied`].
pub(super) fn own_style(t: &Text) -> Option<Style> {
    is_own(t).then(|| Style::of(t))
}

/// Patches the new style of the designators and comments, and a new font of the free strings (their height and stroke
/// width are planned with their other fields).
pub(super) fn plan_text_styles(
    orig: &Board,
    e: &Board,
    expect: &mut BoardBuilder,
    map: &SourceMap,
    st: &mut Structure,
) {
    for x in e.texts().iter() {
        let Some(o) = orig.texts().get(x.id) else {
            continue;
        };
        let changed = if is_own(x) {
            Style::of(o) != Style::of(x)
        } else {
            x.component.is_none() && o.font != x.font
        };
        if !changed {
            continue;
        }
        let Some(&rec) = map.recs.get(&tr_model::ObjectId::from(x.id).0) else {
            continue;
        };
        debug_assert_eq!(rec.0, Rec::Texts);
        let style = Style::of(x);
        if let Some(t) = expect.text_mut(x.id) {
            style.put_on(t);
        }
        st.props.entry(rec).or_default().style = Some(style);
    }
}

/// The record `r` of the copied text `id` gets the style the text has, when that is a component's own string.
pub(super) fn style_copied(r: &mut [u8], e: &Board, id: tr_model::TextId) -> crate::Result<()> {
    match e.texts().get(id).and_then(own_style) {
        Some(style) => restyle(r, &style),
        None => Ok(()),
    }
}

/// Text record `r` gets the fields of `style` it does not have yet.
pub(super) fn restyle(r: &mut [u8], style: &Style) -> crate::Result<()> {
    let g = text_place::geometry(r)?;
    let mut changed = false;
    for (at, v) in [
        (HEIGHT, to_refeda(style.height)),
        (STROKE_WIDTH, to_refeda(style.stroke_width)),
    ] {
        if get_i32(g, at)? != v {
            set_i32(g, at, v)?;
            changed = true;
        }
    }
    if text_style(g).0 != style.font {
        set_font(g, &style.font)?;
        changed = true;
    }
    if changed && g.get(ALIGNED).is_some_and(|a| *a != 0) {
        g[ALIGNED] = 0;
        g[ALIGNMENT] = LEFT_BOTTOM;
        text_place::stands_at_position(g);
    }
    Ok(())
}

fn set_font(g: &mut [u8], font: &Font) -> crate::Result<()> {
    let field = g
        .get_mut(FONT..NAME.end)
        .ok_or_else(|| err("text record too short for a font"))?;
    match font {
        // (the name stays: RefEDA keeps one in the record of a stroke text too)
        Font::Stroke => field[0] = 0,
        Font::TrueType { name, bold, italic } => {
            let units: Vec<u16> = name.encode_utf16().collect();
            if units.is_empty() || units.len() > NAME_UNITS || units.contains(&0) {
                return Err(err(format!(
                    "the font name {name:?} cannot be stored: 1 to {NAME_UNITS} characters"
                )));
            }
            field[..3].copy_from_slice(&[1, u8::from(*bold), u8::from(*italic)]);
            let name = &mut field[NAME.start - FONT..];
            name.fill(0);
            for (to, u) in name.as_chunks_mut::<2>().0.iter_mut().zip(units) {
                *to = u.to_le_bytes();
            }
        }
        Font::Barcode { .. } => return Err(err("a text cannot be made a barcode yet")),
    }
    Ok(())
}
