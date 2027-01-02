//! Properties of a placed part, the rows that need more than a field: the annotation locks of the designator and of
//! the sub-part, and the choice of the part a multi-part symbol shows. A module of its own (G22).
use crate::propfield::{self, prop_value};
use crate::{place, TextLimits};
use std::collections::BTreeSet;
use tr_edit::annotate::PartLock;
use tr_model::sch::{SchKind, SchObject};

/// The Part list shows every part up to this number. A file that claims more (its count is not trusted, G11) lists
/// only the parts it has drawn objects for.
const LISTED_PARTS: i32 = 1000;

/// One line of the Part list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PartChoice {
    part: i32,
    /// The symbol would show something: the part, or all parts together, own a pin or a graphic in the display mode
    /// of the symbol.
    drawn: bool,
}

/// The parts component `c` with the child objects `kids` can show, `n` = the number of parts its record gives.
fn part_choices<'a>(
    kids: impl Iterator<Item = &'a SchObject>,
    c: &SchObject,
    n: i32,
) -> Vec<PartChoice> {
    let owned: BTreeSet<i32> = kids
        .filter(|o| o.owner_display_mode == c.display_mode && is_symbol_body(o.kind))
        .map(|o| o.owner_part)
        .collect();
    // an owner part of 0 or less belongs to every part
    let common = owned.first().is_some_and(|p| *p <= 0);
    let rest = owned.iter().copied().filter(|p| *p > LISTED_PARTS);
    (1..=n.min(LISTED_PARTS))
        .chain(rest.filter(|p| *p <= n))
        .map(|part| PartChoice {
            part,
            drawn: common || owned.contains(&part),
        })
        .collect()
}

/// Pins and graphics: what makes a part visible, unlike its texts and its models, which every part has.
fn is_symbol_body(k: SchKind) -> bool {
    use SchKind::*;
    matches!(
        k,
        Pin | Label
            | Bezier
            | Polyline
            | Polygon
            | Ellipse
            | Piechart
            | RoundRect
            | EllipticalArc
            | Arc
            | Line
            | Rectangle
            | TextFrame
            | Image
    )
}

/// The Part list: `Part AA` (`Part 27` with a numeric suffix style), then `of Parts 60` (measured, Q-305). `None` when
/// component `c` has one part; else the picked part, the current one when nothing was picked. `kids` = its objects.
/// `PartCount` is stored as parts + 1.
pub(crate) fn part_combo<'a>(
    ui: &mut egui::Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    c: &SchObject,
    kids: impl Iterator<Item = &'a SchObject>,
) -> Option<i32> {
    if c.part_count <= 2 {
        return None;
    }
    let (n, cur) = (c.part_count - 1, c.current_part.max(1));
    let text = |k| {
        let style = tr_model::sch::part_suffix_style();
        format!("Part {}", tr_model::sch::part_name_in(k, style))
    };
    let mut pick = cur;
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt(id)
            .width(64.0)
            .selected_text(text(cur))
            .show_ui(ui, |ui| {
                for k in part_choices(kids, c, n) {
                    ui.add_enabled_ui(k.drawn, |ui| {
                        ui.selectable_value(&mut pick, k.part, text(k.part))
                            .on_disabled_hover_text(
                            "This part has no pins or graphics in the display mode of the symbol",
                        );
                    });
                }
            })
            .response
            .on_disabled_hover_text("Locked – unlock to change the part");
        ui.label(format!("of Parts {n}"));
    });
    Some(pick)
}

/// The row Part of a component with more than one part: its lock and the list with the part the symbol shows (Q-015;
/// one undo step). A locked part cannot be picked until it is unlocked (measured: its list opens only then).
pub(crate) fn part_row(ui: &mut egui::Ui, ed: &mut tr_edit::SheetEditor, c: &SchObject) {
    if c.part_count <= 2 {
        return;
    }
    ui.horizontal(|ui| {
        ui.label("Part");
        lock_box(ui, ed, c, PartLock::Part);
    });
    let open = !PartLock::Part.is_on(c);
    let pick = ui
        .add_enabled_ui(open, |ui| {
            part_combo(ui, ("ppart", c.id.0), c, ed.sheet.children(c.id))
        })
        .inner;
    if let Some(pick) = pick.filter(|p| *p != c.current_part.max(1)) {
        ed.modify(c.id, "Change Part", |x| x.current_part = pick);
    }
    ui.end_row();
}

/// Properties of several selected objects `objs` with parts among them: the Footprint of the parts ("*" while it
/// differs, empty while none has one). A name
/// typed here goes to all of them as one undo step. The footprint of a `.kicad_sch` part is one of its fields, not a
/// model, and is edited in Tools › Parameter Manager.
pub(crate) fn many_parts(ui: &mut egui::Ui, ed: &mut tr_edit::SheetEditor, objs: &[SchObject]) {
    let parts: Vec<_> = objs
        .iter()
        .filter(|o| o.kind == SchKind::Component)
        .collect();
    let Some(first) = parts.first() else {
        return;
    };
    let ids: Vec<_> = parts.iter().map(|o| o.id).collect();
    let salt = (first.id.0, ids.len());
    egui::Grid::new(("sch_parts", salt))
        .num_columns(2)
        .show(ui, |ui| {
            if parts.len() == objs.len() {
                ui.label("Footprint");
            } else {
                let s = if parts.len() == 1 { "" } else { "s" };
                ui.label(format!("Footprint of {} part{s}", parts.len()));
            }
            if crate::kicad::is_kicad_document(&ed.sheet.file_name) {
                ui.label("–").on_hover_text(
                    "A field of each part here – Tools › Parameter Manager… lists it for all parts",
                );
                ui.end_row();
                return;
            }
            let has = |id| place::current_footprint(&ed.sheet, id).map_or(String::new(), |f| f.1);
            let name = has(ids[0]);
            let same = ids[1..].iter().all(|id| has(*id) == name);
            let shown = if same { name.as_str() } else { "*" };
            let typed = prop_value(ui, ("pfoots", salt), shown, "Footprint", |t| {
                propfield::text_of_many(t.trim(), true, TextLimits::NAME)
            });
            if let Some(Some(t)) = typed {
                place::set_footprints(ed, &ids, &t);
            }
            ui.end_row();
        });
}

/// The text of a locked field, read-only.
pub(crate) fn locked_text(ui: &mut egui::Ui, text: &str) {
    ui.add_enabled(false, egui::Label::new(text))
        .on_disabled_hover_text("Locked – unlock to edit the value");
}

/// The Lock box of the designator or of the sub-part of `c` (Q-349), one undo step. The lock is the one of the
/// Annotate window; it also makes the designator read-only and closes the Part list (both measured).
pub(crate) fn lock_box(
    ui: &mut egui::Ui,
    ed: &mut tr_edit::SheetEditor,
    c: &SchObject,
    lock: PartLock,
) {
    let was = lock.is_on(c);
    let mut on = was;
    let r = ui.checkbox(&mut on, "🔒");
    let (name, hint) = match lock {
        PartLock::Designator => (
            "Lock Designator",
            "Keep this designator: read-only here and on the sheet, and not changed by Annotate or from the board",
        ),
        PartLock::Part => (
            "Lock Part",
            "Keep this part: it cannot be picked here and Annotate does not change it",
        ),
    };
    r.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, name));
    let r = if crate::kicad::is_kicad_document(&ed.sheet.file_name) {
        r.on_hover_text(format!("{hint} (not saved in a KiCad sheet)"))
    } else {
        r.on_hover_text(hint)
    };
    if r.changed() {
        tr_edit::annotate::set_part_lock(ed, &[c.id], lock, on);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::sch::{SchId, Sheet};

    /// A component (id 0) with `objs` = (kind, owner part, display mode).
    fn sheet(objs: &[(SchKind, i32, i32)]) -> Sheet {
        let bytes = tr_io_refeda::blank::blank_schdoc_bytes().unwrap();
        let mut s = tr_io_refeda::schdoc::read_schdoc_bytes("t.SchDoc", &bytes).unwrap();
        s.objects = vec![SchObject::new(SchId(0), SchKind::Component)];
        for (i, (kind, part, mode)) in objs.iter().enumerate() {
            let mut o = SchObject::new(SchId(i as u32 + 1), *kind);
            o.owner = Some(SchId(0));
            o.owner_part = *part;
            o.owner_display_mode = *mode;
            s.objects.push(o);
        }
        s
    }

    fn drawn(s: &Sheet, n: i32) -> Vec<i32> {
        part_choices(s.children(SchId(0)), &s.objects[0], n)
            .iter()
            .filter(|c| c.drawn)
            .map(|c| c.part)
            .collect()
    }

    #[test]
    fn a_part_without_pins_and_graphics_in_the_display_mode_is_not_offered() {
        use SchKind::*;
        let mut s = sheet(&[
            (Pin, 1, 0),
            (Rectangle, 2, 1),
            (Line, 4, 0),
            (Designator, -1, 0),
            (Parameter, 3, 0),
            (Implementation, -1, 0),
        ]);
        assert_eq!(
            part_choices(s.children(SchId(0)), &s.objects[0], 4).len(),
            4,
            "all listed"
        );
        assert_eq!(drawn(&s, 4), [1, 4]);
        s.objects[0].display_mode = 1;
        assert_eq!(drawn(&s, 4), [2]);
        s.objects[2].deleted = true;
        assert!(drawn(&s, 4).is_empty());
    }

    #[test]
    fn a_graphic_common_to_all_parts_makes_every_part_available() {
        let s = sheet(&[(SchKind::Rectangle, 0, 0), (SchKind::Pin, 2, 0)]);
        assert_eq!(drawn(&s, 3), [1, 2, 3]);
        let s = sheet(&[(SchKind::Rectangle, -1, 0)]);
        assert_eq!(drawn(&s, 3), [1, 2, 3]);
    }

    #[test]
    fn a_damaged_part_count_does_not_make_an_endless_list() {
        let s = sheet(&[
            (SchKind::Pin, 1, 0),
            (SchKind::Pin, 5000, 0),
            (SchKind::Pin, i32::MIN, 1),
        ]);
        let all = part_choices(s.children(SchId(0)), &s.objects[0], i32::MAX - 1);
        assert_eq!(all.len(), LISTED_PARTS as usize + 1);
        assert_eq!(drawn(&s, i32::MAX - 1), [1, 5000]);
        assert_eq!(drawn(&s, 4999), [1], "a part past the count is not one");
    }
}
