//! A paste from another sheet with its fonts: objects name a font by its row in the table of their own sheet, so a copy
//! that goes to another sheet needs the rows of that sheet's table.
use crate::SheetEditor;
use std::sync::Arc;
use tr_model::sch::{is_font_key, SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::Point;

/// The font table of the sheet a paste goes to, with the fonts the paste adds.
pub(crate) struct Target {
    sheet: Option<SchObject>,
    known: Vec<SchFont>,
}

impl Target {
    /// Only a sheet with a font table of its own takes fonts: a `.kicad_sch` keeps the numbers.
    pub(crate) fn of(sheet: &Sheet) -> Target {
        let own = sheet.objects.first();
        let own = own.filter(|o| {
            o.kind == SchKind::Sheet && o.props.get_i64("FontIdCount").is_some_and(|n| n > 0)
        });
        Target {
            sheet: own.cloned(),
            known: sheet.fonts.clone(),
        }
    }

    /// Give `o` the rows of this table for its font numbers; a number without a font stays.
    pub(crate) fn take(&mut self, o: &mut SchObject) {
        let (Some(fonts), Some(sheet)) = (o.fonts.take(), &mut self.sheet) else {
            return;
        };
        let mut changed = false;
        for (_, v) in o.props.0.iter_mut().filter(|(k, _)| is_font_key(k)) {
            let old = v
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1));
            let Some((old, font)) = old.and_then(|i| Some((i, fonts.get(i)?))) else {
                continue;
            };
            if self.known.get(old) == Some(font) {
                continue;
            }
            let row = self.known.iter().position(|f| f == font);
            let row = row.unwrap_or_else(|| {
                font.append_to(&mut sheet.props);
                self.known.push(font.clone());
                self.known.len() - 1
            });
            *v = (row + 1).to_string();
            changed = true;
        }
        if changed {
            if let Some(n) = o.props.get("FontID").and_then(|v| v.trim().parse().ok()) {
                o.font_id = n;
            }
            o.touch();
        }
    }

    /// The sheet record with the added fonts; `None` when there are none.
    pub(crate) fn grown(self, sheet: &Sheet) -> Option<SchObject> {
        let mut after = self.sheet?;
        (self.known.len() > sheet.fonts.len()).then(|| {
            after.touch();
            after
        })
    }
}

impl SheetEditor {
    /// [`SheetEditor::paste`] of objects whose font numbers are rows of the table `fonts`: an equal font of this sheet
    /// is used, a missing one is added to its table, all in the ONE step of the paste. With an empty table the objects
    /// keep the table they carry ([`SchObject::fonts`]).
    pub fn paste_with_fonts(
        &mut self,
        clip: &[SchObject],
        fonts: &[SchFont],
        offset: Point,
        label: &str,
    ) -> Vec<SchId> {
        if fonts.is_empty() {
            return self.paste(clip, offset, label);
        }
        let fonts = Arc::new(fonts.to_vec());
        let mut clip = clip.to_vec();
        for o in &mut clip {
            o.fonts = Some(fonts.clone());
        }
        self.paste(&clip, offset, label)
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
