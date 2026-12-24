//! Schematic clipboard (QUEUE Q-341, parity P-schematic-0215): Cut / Copy / Paste with an optional reference point
//! (Edit › Copy With Reference waits for a click on the sheet; Paste puts that point on the cursor) and the
//! preference Reset Designators on Paste (pasted parts get `<prefix>?` inside the same undo step as the paste).

use tr_model::sch::{SchFont, SchId, SchKind, SchObject, Sheet};
use tr_model::units::Point;

/// The schematic clipboard: copied objects (owners clipboard-relative, as [`tr_edit::SheetEditor::copy`] gives
/// them), the reference point picked by Copy With Reference and the Reset Designators on Paste preference of this
/// frame (mirrored from the system preferences).
#[derive(Debug, Clone, Default)]
pub struct SchClip {
    /// Copied objects; top-level objects have no owner.
    pub objs: Vec<SchObject>,
    /// Paste handle picked by Copy With Reference; `None` = the first top-level object's location.
    pub anchor: Option<Point>,
    /// The font table the font numbers of `objs` belong to; empty = that of the sheet they are pasted into.
    pub fonts: Vec<SchFont>,
    /// Pasted components get `<prefix>?` designators.
    pub reset_designators: bool,
}

impl SchClip {
    /// Nothing on the clipboard.
    pub fn is_empty(&self) -> bool {
        self.objs.is_empty()
    }
    /// Replace the clipboard content (and its reference point).
    pub fn set(&mut self, objs: Vec<SchObject>, anchor: Option<Point>) {
        self.objs = objs;
        self.anchor = anchor;
        self.fonts.clear();
    }
}

/// A Cut / Copy With Reference waiting for its reference click on the sheet `doc` (egui temp id `sref_pick`).
#[derive(Debug, Clone, Copy)]
pub struct SheetRefPick {
    /// Cut (copy, then delete) instead of Copy.
    pub cut: bool,
}

fn pick_id(doc: &str) -> egui::Id {
    egui::Id::new(("sref_pick", doc))
}

fn swallow_id(doc: &str) -> egui::Id {
    egui::Id::new(("sref_swallow", doc))
}

/// Start Copy With Reference on the sheet `doc`; returns the Messages line that tells what to do next.
pub fn start_ref_pick(ctx: &egui::Context, doc: &str, cut: bool) -> String {
    ctx.memory_mut(|m| m.data.insert_temp(pick_id(doc), SheetRefPick { cut }));
    format!(
        "{} With Reference: click the reference point – Esc cancels",
        if cut { "Cut" } else { "Copy" }
    )
}

/// A Copy With Reference waits for its click on the sheet `doc`.
pub fn ref_pending(ctx: &egui::Context, doc: &str) -> bool {
    ctx.memory(|m| m.data.get_temp::<SheetRefPick>(pick_id(doc)).is_some())
}

/// The press that picked a reference point is not a selection click or a drag start: true from that press until
/// its release (the release frame included).
pub fn swallow(ui: &egui::Ui, doc: &str) -> bool {
    if ui.memory(|m| m.data.get_temp::<bool>(swallow_id(doc)).is_none()) {
        return false;
    }
    if ui.input(|i| i.pointer.any_released() || !i.pointer.any_down()) {
        ui.memory_mut(|m| m.data.remove::<bool>(swallow_id(doc)));
    }
    true
}

/// Copy (and for `cut` delete, one undo step "Cut") the top-level objects `top` with the paste handle `anchor`.
pub fn copy_cut(
    ed: &mut tr_edit::SheetEditor,
    top: &[SchId],
    sel: &mut Vec<SchId>,
    cut: bool,
    anchor: Option<Point>,
    clip: &mut SchClip,
) {
    clip.set(ed.copy(top), anchor);
    if cut {
        ed.delete(top, "Cut");
        sel.clear();
    }
}

/// Sheet-canvas part of a waiting Copy With Reference: a press on the sheet copies the selection with the snapped
/// point `at` as the paste handle; Esc / right-click cancels; a paste while waiting first copies with the default
/// handle (so Ctrl+C, Ctrl+V never pastes stale data). Returns Messages lines and whether the menu asked for a paste.
pub fn ref_pick_canvas(
    ui: &egui::Ui,
    resp: &egui::Response,
    doc: &str,
    ed: &mut tr_edit::SheetEditor,
    sel: &mut Vec<SchId>,
    clip: &mut SchClip,
    at: Option<Point>,
) -> (Vec<String>, bool) {
    let req_id = egui::Id::new(("spaste_req", doc));
    let paste_req = ui.memory_mut(|m| m.data.remove_temp::<bool>(req_id).unwrap_or(false));
    let Some(pk) = ui.memory(|m| m.data.get_temp::<SheetRefPick>(pick_id(doc))) else {
        return (Vec::new(), paste_req);
    };
    let what = if pk.cut { "Cut" } else { "Copy" };
    if resp.hovered() {
        // the waiting pick shows on the sheet itself, not only in Messages
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    }
    let (esc, press, paste_key) = ui.input(|i| {
        (
            i.key_pressed(egui::Key::Escape)
                || i.pointer.button_pressed(egui::PointerButton::Secondary),
            i.pointer.button_pressed(egui::PointerButton::Primary),
            i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))),
        )
    });
    let top = crate::top_level(&ed.sheet, sel);
    let mut msgs = Vec::new();
    if esc {
        msgs.push(format!("{what} With Reference cancelled – nothing copied"));
    } else if let (true, true, Some(p)) = (press, resp.hovered(), at) {
        ui.memory_mut(|m| m.data.insert_temp(swallow_id(doc), true));
        if top.is_empty() {
            msgs.push(format!(
                "{what} With Reference: nothing selected – nothing copied"
            ));
        } else {
            copy_cut(ed, &top, sel, pk.cut, Some(p), clip);
            msgs.push(format!(
                "{what}: reference point ({:.0}, {:.0}) mil – Ctrl+V pastes with this point on the cursor",
                p.x as f64 / tr_model::units::mil(1.0) as f64,
                p.y as f64 / tr_model::units::mil(1.0) as f64
            ));
        }
    } else if (paste_key && resp.hovered()) || paste_req {
        if !top.is_empty() {
            copy_cut(ed, &top, sel, pk.cut, None, clip);
        }
    } else {
        return (msgs, false);
    }
    ui.memory_mut(|m| m.data.remove::<SheetRefPick>(pick_id(doc)));
    (msgs, paste_req)
}

/// Paste the clipboard as ONE undo step: fresh unique ids, designators reset when the preference is on (inside the
/// same step), clipboard handle (reference point or first object) on the pointer. Returns the new top-level ids and
/// a Messages line when designators were reset.
pub fn paste(
    ed: &mut tr_edit::SheetEditor,
    clip: &SchClip,
    raw: Option<Point>,
    snapped: Option<Point>,
) -> (Vec<SchId>, Option<String>) {
    let mut objs = clip.objs.clone();
    tr_io_refeda::schdoc::fresh_unique_ids(&mut objs);
    let n = if clip.reset_designators {
        reset_designators(&mut objs)
    } else {
        0
    };
    let offset = sch_paste_offset_at(&ed.sheet, &objs, clip.anchor, raw, snapped);
    let ids = ed.paste_with_fonts(&objs, &clip.fonts, offset, "Paste");
    let msg = (n > 0).then(|| {
        format!("Paste: {n} designator(s) reset to <prefix>? – Tools › Annotation numbers them")
    });
    (ids, msg)
}

/// Said when [`floating_paste`] starts.
pub(crate) const FLOATING_HINT: &str =
    "Paste: click to place, Space / X / Y turn or mirror it, Esc or right-click cancels";

/// The clipboard hung on the cursor of the sheet `doc`, when that was asked for (egui temp id `sstamp_paste`): the
/// placing click makes the same step "Paste" as [`paste`], once.
pub(crate) fn floating_paste(
    ui: &egui::Ui,
    doc: &str,
    ed: &tr_edit::SheetEditor,
    clip: &SchClip,
) -> Option<crate::SheetStamp> {
    let id = egui::Id::new(("sstamp_paste", doc));
    if !ui.memory_mut(|m| m.data.remove_temp::<bool>(id).unwrap_or(false)) {
        return None;
    }
    let mut objs = clip.objs.clone();
    if clip.reset_designators {
        reset_designators(&mut objs);
    }
    let first = objs.iter().find(|o| o.owner.is_none())?;
    Some(crate::SheetStamp {
        // a wire has its place in its points
        anchor: clip
            .anchor
            .unwrap_or_else(|| first.points.first().copied().unwrap_or(first.location)),
        clip: std::sync::Arc::new(objs),
        fonts: std::sync::Arc::new(clip.fonts.clone()),
        label: "Paste",
        depth0: ed.undo_depth(),
        off: None,
    })
}

/// Every top-level component's own designator text becomes `<prefix>?` (`R12` → `R?`, multi-part `U1` → `U?`: the
/// part letter comes from the component, not the text; no prefix → `U?`). Returns how many changed.
pub fn reset_designators(objs: &mut [SchObject]) -> usize {
    let comps: Vec<u32> = objs
        .iter()
        .enumerate()
        .filter(|(_, o)| o.kind == SchKind::Component && o.owner.is_none())
        .map(|(k, _)| k as u32)
        .collect();
    let mut n = 0;
    for o in objs.iter_mut() {
        let own = o.owner.is_some_and(|w| comps.contains(&w.0));
        if o.kind != SchKind::Designator || !own {
            continue;
        }
        let t = format!("{}?", tr_edit::annotate::prefix(&o.text));
        if o.text != t {
            o.text = t.clone();
            o.props.set("Text", t);
            o.touch();
            n += 1;
        }
    }
    n
}

/// Offset of a schematic paste: the paste handle (the clip's first top-level object) goes to `snapped` (the pointer on
/// the snap grid); with the electrical grid on, a hot spot of the clip within range of a hot spot of the sheet at the
/// unsnapped pointer `raw` lands on it instead (QUEUE Q-033, as a part being placed – Q-016). No pointer: 1000 mil
/// right / up of the copy.
pub fn sch_paste_offset(
    sheet: &Sheet,
    clip: &[SchObject],
    raw: Option<Point>,
    snapped: Option<Point>,
) -> Point {
    sch_paste_offset_at(sheet, clip, None, raw, snapped)
}

/// [`sch_paste_offset`] with an explicit paste handle `anchor` (Copy With Reference, Q-341); hot spots are taken
/// relative to it.
pub fn sch_paste_offset_at(
    sheet: &Sheet,
    clip: &[SchObject],
    anchor: Option<Point>,
    raw: Option<Point>,
    snapped: Option<Point>,
) -> Point {
    let first = clip.iter().find(|o| o.owner.is_none()).map(|o| o.location);
    let Some(a) = first.map(|f| anchor.unwrap_or(f)) else {
        return Point::mil(1000.0, -1000.0);
    };
    let (on, range) = tr_io_refeda::schdoc::hotspot_grid(sheet);
    if let (true, Some(r)) = (on, raw) {
        let moving: Vec<Point> = tr_edit::clip_hotspots(clip)
            .into_iter()
            .map(|p| p - a)
            .collect();
        let spots = tr_edit::electrical_hotspots(sheet);
        if let Some((c, _)) = tr_edit::hotspot_snap(&spots, r, &moving, range) {
            return c - a;
        }
    }
    match snapped {
        Some(c) => c - a,
        None => Point::mil(1000.0, -1000.0),
    }
}

/// Clipboard items of the sheet Edit menu (Q-341): Cut, Copy, Copy With Reference, Paste and the Reset Designators
/// on Paste preference. Disabled items say why on hover.
pub fn edit_menu(ui: &mut egui::Ui, app: &mut crate::TracetiumApp) {
    let doc = app.active_sheet.clone();
    let top = match (doc.as_deref(), app.project.as_mut()) {
        (Some(d), Some(p)) => {
            let sel = p.selection.get(d).cloned().unwrap_or_default();
            p.editor(d)
                .map(|ed| crate::top_level(&ed.sheet, &sel))
                .unwrap_or_default()
        }
        _ => Vec::new(),
    };
    let why = "Select objects on the sheet first";
    let mut act: Option<(bool, bool)> = None; // (cut, with reference)
    for (label, cut, refp) in [
        ("Cut  Ctrl+X", true, false),
        ("Copy  Ctrl+C", false, false),
        ("Copy With Reference", false, true),
    ] {
        let mut b = ui.add_enabled(!top.is_empty(), egui::Button::new(label));
        if refp {
            b = b
                .on_hover_text("Copy, then click the point that sits on the cursor when you paste");
        }
        if b.on_disabled_hover_text(why).clicked() {
            act = Some((cut, refp));
            ui.close();
        }
    }
    let pending = doc.as_deref().is_some_and(|d| ref_pending(ui.ctx(), d));
    let paste = ui.add_enabled(
        !app.clipboard.is_empty() || pending,
        egui::Button::new("Paste  Ctrl+V"),
    );
    if paste
        .on_disabled_hover_text("The clipboard is empty – copy something first")
        .clicked()
    {
        if let Some(d) = doc.as_deref() {
            ui.memory_mut(|m| m.data.insert_temp(egui::Id::new(("spaste_req", d)), true));
        }
        ui.close();
    }
    let hover = "Pasted parts get R?, U? … – Tools › Annotation numbers them; turn off to keep the numbers when \
                 moving parts by Cut / Paste";
    ui.checkbox(
        &mut app.autosave.prefs.reset_designators_on_paste,
        "Reset Designators on Paste",
    )
    .on_hover_text(hover);
    let (Some((cut, refp)), Some(d)) = (act, doc) else {
        return;
    };
    if refp {
        let m = start_ref_pick(ui.ctx(), &d, cut);
        app.messages.push(m);
        return;
    }
    if let Some(p) = app.project.as_mut() {
        let mut sel = p.selection.get(&d).cloned().unwrap_or_default();
        if let Some(ed) = p.editor(&d) {
            copy_cut(ed, &top, &mut sel, cut, None, &mut app.clipboard);
        }
        p.selection.insert(d, sel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::sch::SchObject;

    fn part(id: u32, at: Point, des: &str) -> [SchObject; 2] {
        let mut c = SchObject::new(SchId(id), SchKind::Component);
        c.location = at;
        let mut d = SchObject::new(SchId(id + 1), SchKind::Designator);
        d.owner = Some(SchId(id));
        d.text = des.into();
        d.raw = Some(vec![1]);
        [c, d]
    }

    #[test]
    fn reset_designators_single_multi_part_and_no_prefix() {
        let mut objs: Vec<SchObject> = Vec::new();
        objs.extend(part(0, Point::mil(0.0, 0.0), "R12"));
        let [mut u, ud] = part(2, Point::mil(100.0, 0.0), "U1");
        u.current_part = 2;
        u.part_count = 3;
        objs.extend([u, ud]);
        objs.extend(part(4, Point::mil(200.0, 0.0), "7"));
        objs.extend(part(6, Point::mil(300.0, 0.0), "C?"));
        assert_eq!(reset_designators(&mut objs), 3, "C? is already unannotated");
        let texts: Vec<&str> = objs
            .iter()
            .filter(|o| o.kind == SchKind::Designator)
            .map(|o| o.text.as_str())
            .collect();
        assert_eq!(texts, ["R?", "U?", "U?", "C?"]);
        assert_eq!(objs[1].props.get("Text"), Some("R?"));
        assert!(
            objs[1].raw.is_none(),
            "an edited designator is written again"
        );
        assert_eq!(
            objs[2].current_part, 2,
            "the part letter stays on the component"
        );
    }

    #[test]
    fn reset_skips_a_designator_without_its_component() {
        let mut d = SchObject::new(SchId(0), SchKind::Designator);
        d.text = "R1".into();
        let mut objs = vec![d];
        assert_eq!(reset_designators(&mut objs), 0);
        assert_eq!(objs[0].text, "R1");
    }

    #[test]
    fn paste_offset_with_and_without_anchor() {
        let sheet = Sheet {
            file_name: "A.SchDoc".into(),
            width: tr_model::units::mil(11000.0),
            height: tr_model::units::mil(8500.0),
            fonts: Vec::new(),
            snap_grid: tr_model::units::mil(10.0),
            visible_grid: tr_model::units::mil(10.0),
            area_color: 0,
            border: false,
            objects: vec![SchObject::new(SchId(0), SchKind::Sheet)],
            header: Default::default(),
            raw_header: None,
            additional: Vec::new(),
        };
        let objs: Vec<SchObject> = part(0, Point::mil(1000.0, 1000.0), "R1").into();
        let q = Point::mil(3000.0, 2000.0);
        assert_eq!(
            sch_paste_offset(&sheet, &objs, Some(q), Some(q)),
            q - Point::mil(1000.0, 1000.0)
        );
        let p = Point::mil(1100.0, 1000.0);
        assert_eq!(
            sch_paste_offset_at(&sheet, &objs, Some(p), Some(q), Some(q)),
            q - p,
            "the reference point goes to the pointer"
        );
        assert_eq!(
            sch_paste_offset_at(&sheet, &objs, Some(p), None, None),
            Point::mil(1000.0, -1000.0)
        );
        assert_eq!(
            sch_paste_offset_at(&sheet, &[], Some(p), Some(q), Some(q)),
            Point::mil(1000.0, -1000.0),
            "empty clip: no handle"
        );
    }
}
