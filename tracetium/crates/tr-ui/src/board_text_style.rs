//! Properties rows for how the letters of board texts look: Text Height, Stroke Width and Font. The same rows serve one
//! free string, several, and the designator and comment strings of components.
use super::*;
use tr_model::{Coord, Font, Text, TextId};

/// Font names go into 32 UTF-16 units of the record, the last one is NUL.
const FONT_NAME_MAX: usize = 31;
/// The font a stroke text gets when it becomes TrueType.
const NEW_FONT: &str = "Arial";
const VIEW_NOTE: &str =
    "The 2D view draws every text in its own font. The fabrication outputs use this one.";

/// The value all `texts` share.
fn common<T: PartialEq>(texts: &[&Text], of: impl Fn(&Text) -> T) -> Option<T> {
    let first = of(texts.first()?);
    texts.iter().all(|t| of(t) == first).then_some(first)
}

/// One undo step `label` that changes every text of `texts`.
fn edit(label: &str, texts: &[&Text], f: impl Fn(&mut Text) + 'static) -> BoardPropChange {
    let ids: Vec<TextId> = texts.iter().map(|t| t.id).collect();
    BoardPropChange::edit(label, move |b| {
        for id in &ids {
            if let Some(t) = b.text_mut(*id) {
                f(t);
            }
        }
    })
}

/// A font name the record can hold, else why not.
fn font_name(typed: &str) -> Result<String, String> {
    let name = text_reason(typed.trim(), TextLimits::NOT_EMPTY)?;
    let n = name.encode_utf16().count();
    if n > FONT_NAME_MAX {
        return Err(format!("{n} characters – at most {FONT_NAME_MAX}"));
    }
    if name.contains('\0') {
        return Err("a font name has no NUL character".into());
    }
    Ok(name)
}

/// The rows of `texts` in a two-column grid. `font_saved`: the file of the board can store another font.
pub(crate) fn rows(
    ui: &mut egui::Ui,
    salt: u64,
    texts: &[&Text],
    font_saved: bool,
    change: &mut Option<BoardPropChange>,
) {
    let height = common(texts, |t| t.height);
    if let Some(v) = length_row(ui, ("bptxt_h", salt), "Text Height", height) {
        *change = Some(edit("Change String Height", texts, move |t| t.height = v));
    }
    let true_type = common(texts, |t| matches!(t.font, Font::TrueType { .. }));
    if true_type != Some(true) {
        let width = common(texts, |t| t.stroke_width);
        if let Some(v) = length_row(ui, ("bptxt_w", salt), "Stroke Width", width) {
            *change = Some(edit("Change String Stroke Width", texts, move |t| {
                t.stroke_width = v
            }));
        }
    }
    if font_saved && !texts.iter().any(|t| matches!(t.font, Font::Barcode { .. })) {
        font_rows(ui, salt, texts, true_type, change);
    }
}

fn length_row(
    ui: &mut egui::Ui,
    salt: (&str, u64),
    label: &str,
    cur: Option<Coord>,
) -> Option<Coord> {
    ui.label(label);
    let shown = cur.map_or("*".to_string(), board_props::length_text);
    let typed = prop_value(ui, salt, &shown, label, |t| {
        propfield::unless_star(t, |t| {
            propfield::board_length_reason(t).and_then(propfield::above_zero)
        })
    });
    ui.end_row();
    typed.flatten().filter(|v| Some(*v) != cur)
}

fn font_rows(
    ui: &mut egui::Ui,
    salt: u64,
    texts: &[&Text],
    true_type: Option<bool>,
    change: &mut Option<BoardPropChange>,
) {
    const FONT: &str = "Change String Font";
    ui.label("Font").on_hover_text(VIEW_NOTE);
    let kind = |on: bool| if on { "TrueType" } else { "Stroke" };
    egui::ComboBox::from_id_salt(("bptxt_font", salt))
        .selected_text(true_type.map_or("*", kind))
        .show_ui(ui, |ui| {
            for on in [true, false] {
                let picked = ui.selectable_label(true_type == Some(on), kind(on));
                if !picked.clicked() || true_type == Some(on) {
                    continue;
                }
                *change = Some(edit(FONT, texts, move |t| match (&t.font, on) {
                    (Font::TrueType { .. }, true) => {}
                    (_, true) => {
                        t.font = Font::TrueType {
                            name: NEW_FONT.into(),
                            bold: false,
                            italic: false,
                        }
                    }
                    (_, false) => t.font = Font::Stroke,
                }));
            }
        });
    ui.end_row();
    if true_type != Some(true) {
        return;
    }
    let part = |t: &Text| match &t.font {
        Font::TrueType { name, bold, italic } => (name.clone(), *bold, *italic),
        _ => Default::default(),
    };
    ui.label("Font Name");
    let cur = common(texts, |t| part(t).0);
    let shown = cur.clone().unwrap_or_else(|| "*".into());
    let typed = prop_value(ui, ("bptxt_name", salt), &shown, "Font Name", |t| {
        if cur.is_none() {
            propfield::unless_star(t, font_name)
        } else {
            font_name(t).map(Some)
        }
    });
    if let Some(new) = typed.flatten().filter(|v| Some(v) != cur.as_ref()) {
        *change = Some(edit(FONT, texts, move |t| {
            if let Font::TrueType { name, .. } = &mut t.font {
                name.clone_from(&new);
            }
        }));
    }
    ui.end_row();
    for (label, is_bold) in [("Bold", true), ("Italic", false)] {
        ui.label("");
        let of = |t: &Text| if is_bold { part(t).1 } else { part(t).2 };
        let cur = common(texts, of);
        let mut on = cur.unwrap_or(false);
        let check = egui::Checkbox::new(&mut on, label).indeterminate(cur.is_none());
        if ui.add(check).changed() {
            *change = Some(edit(FONT, texts, move |t| {
                if let Font::TrueType { bold, italic, .. } = &mut t.font {
                    *(if is_bold { bold } else { italic }) = on;
                }
            }));
        }
        ui.end_row();
    }
}
