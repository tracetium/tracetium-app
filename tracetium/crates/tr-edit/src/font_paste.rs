//! A paste from another sheet with its fonts: objects name a font by its row in the table of their own sheet, so a copy
//! that goes to another sheet needs the rows of that sheet's table.
use crate::SheetEditor;
use std::collections::BTreeMap;
use tr_model::sch::{SchFont, SchId, SchKind, SchObject};
use tr_model::units::Point;

/// Is `key` a record key that holds a font number (`FontID`, `TextFontID`, `Name_CustomFontID` …)?
fn is_font_key(key: &str) -> bool {
    let k = key.as_bytes();
    k.len() >= 6 && k[k.len() - 6..].eq_ignore_ascii_case(b"FontID")
}

/// The font numbers `objs` use, each once.
fn used(objs: &[SchObject]) -> Vec<u16> {
    let mut v: Vec<u16> = objs
        .iter()
        .flat_map(|o| {
            o.props
                .0
                .iter()
                .filter(|(k, _)| is_font_key(k))
                .filter_map(|(_, v)| v.trim().parse().ok())
        })
        .collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// Give `o` the font numbers of `rows` (old → new); a number without a row stays.
fn renumber(o: &mut SchObject, rows: &BTreeMap<u16, u16>) {
    let mut changed = false;
    for (k, v) in &mut o.props.0 {
        let new = is_font_key(k)
            .then(|| v.trim().parse().ok())
            .flatten()
            .and_then(|old: u16| rows.get(&old).filter(|n| **n != old));
        if let Some(n) = new {
            *v = n.to_string();
            changed = true;
        }
    }
    if changed {
        if let Some(n) = o.props.get("FontID").and_then(|v| v.trim().parse().ok()) {
            o.font_id = n;
        }
        o.touch();
    }
}

impl SheetEditor {
    /// [`SheetEditor::paste`] of objects whose font numbers are rows of the table `fonts`: an equal font of this sheet
    /// is used, a missing one is added to its table, all in the ONE step of the paste. With an empty table the numbers
    /// stay as they are.
    pub fn paste_with_fonts(
        &mut self,
        clip: &[SchObject],
        fonts: &[SchFont],
        offset: Point,
        label: &str,
    ) -> Vec<SchId> {
        let mut rows = BTreeMap::new();
        let mut table = None;
        if let Some(sheet) = self
            .sheet
            .objects
            .first()
            .filter(|o| o.kind == SchKind::Sheet)
        {
            let mut after = sheet.clone();
            let mut known = self.sheet.fonts.clone();
            for old in used(clip) {
                let Some(font) = usize::from(old).checked_sub(1).and_then(|i| fonts.get(i)) else {
                    continue;
                };
                let row = known.iter().position(|f| f == font).unwrap_or_else(|| {
                    font.append_to(&mut after.props);
                    known.push(font.clone());
                    known.len() - 1
                });
                rows.insert(old, (row + 1) as u16);
            }
            if known.len() > self.sheet.fonts.len() {
                after.touch();
                table = Some((sheet.clone(), after));
            }
        }
        let mut clip = clip.to_vec();
        for o in &mut clip {
            renumber(o, &rows);
        }
        if let Some((_, after)) = &table {
            self.apply(0, Some(after.clone()));
        }
        let depth = self.undo.len();
        let tops = self.paste(&clip, offset, label);
        if let (Some((before, after)), true) = (table, self.undo.len() > depth) {
            if let Some(t) = self.undo.last_mut() {
                t.changes.insert(0, (0, Some(before), Some(after)));
            }
        }
        tops
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::sch::Props;

    fn font(name: &str) -> SchFont {
        SchFont {
            name: name.into(),
            size: 10,
            bold: false,
            italic: false,
            underline: false,
            rotation: 0,
        }
    }

    fn editor(fonts: &[&str]) -> SheetEditor {
        let bytes = tr_io_refeda::blank::blank_schdoc_bytes().unwrap();
        let mut s = tr_io_refeda::schdoc::read_schdoc_bytes("a.SchDoc", &bytes).unwrap();
        for f in fonts {
            font(f).append_to(&mut s.objects[0].props);
        }
        s.fonts = SchFont::table_from(&s.objects[0].props);
        SheetEditor::new(s)
    }

    fn label(font: u16) -> SchObject {
        let mut p = Props::default();
        p.set("RECORD", "4");
        p.set("Text", "x");
        p.set("FontID", font.to_string());
        p.set("Name_CustomFontID", font.to_string());
        tr_io_refeda::schdoc::object_from_props(0, p)
    }

    #[test]
    fn fonts_are_found_or_added_in_the_step_of_the_paste() {
        // the target has Times New Roman, B; the copy comes from a sheet with A, B
        let mut ed = editor(&["B"]);
        let from = [font("A"), font("B")];
        let clip = [label(1), label(2)];
        ed.paste_with_fonts(&clip, &from, Point::ORIGIN, "Paste");
        let name = |ed: &SheetEditor, k: usize| {
            let o = &ed.sheet.objects[k];
            assert_eq!(
                o.props.get("Name_CustomFontID"),
                Some(o.font_id.to_string().as_str())
            );
            ed.sheet.fonts[usize::from(o.font_id) - 1].name.clone()
        };
        assert_eq!((name(&ed, 1), name(&ed, 2)), ("A".into(), "B".into()));
        assert_eq!(ed.sheet.fonts.len(), 3);
        // a second paste adds nothing
        ed.paste_with_fonts(&clip, &from, Point::ORIGIN, "Paste");
        assert_eq!(ed.sheet.fonts.len(), 3);
        assert_eq!(ed.undo_depth(), 2);
        ed.undo();
        ed.undo();
        assert_eq!((ed.sheet.fonts.len(), ed.sheet.objects.len()), (2, 1));
        ed.redo();
        assert_eq!(name(&ed, 1), "A");
    }

    #[test]
    fn a_number_without_a_font_stays() {
        let mut ed = editor(&[]);
        ed.paste_with_fonts(&[label(0), label(9)], &[font("A")], Point::ORIGIN, "Paste");
        assert_eq!(ed.sheet.objects[2].props.get("FontID"), Some("9"));
        assert_eq!(ed.sheet.fonts.len(), 1);
    }
}
