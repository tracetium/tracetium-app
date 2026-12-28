//! Properties › Parameters of a schematic component (owner click-test #4 item 2, QUEUE Q-340): one row per
//! parameter with Visible / Lock / Name / Value, the row's … menu (Lock, Show Parameter Name, Remove), × and Add.
//! Each change = one undo step. Moved out of lib.rs (code_guidelines G22). The Value ⏷ lists the values the same
//! parameter has on parts of the same library reference in every schematic of the open project (A2).

use crate::{
    inspector_section, place, prop_value, sheet_text, text_reason, SchKindAlias, TextLimits,
};

/// The row menu (… button and right-click on the name) of parameter `c`: Lock / Unlock, Show Parameter Name,
/// Remove (a locked row too, Q-355).
fn row_menu(ui: &mut egui::Ui, c: &tr_model::sch::SchObject, act: &mut Option<RowAct>) {
    let lock = if c.lock_closed() { "Unlock" } else { "Lock" };
    if ui.button(lock).clicked() {
        *act = Some(RowAct::Lock(c.id, !c.lock_closed()));
        ui.close();
    }
    let mut shown = c.param_name_shown;
    if ui
        .checkbox(&mut shown, "Show Parameter Name")
        .on_hover_text("Draw the parameter as <Name>: <Value> on the sheet")
        .changed()
    {
        *act = Some(RowAct::ShowName(c.id, shown));
        ui.close();
    }
    if ui.button("Remove").clicked() {
        *act = Some(RowAct::Remove(c.id));
        ui.close();
    }
}

/// The Value ⏷ of the Parameters grid (Q-340 A2). Opening it sets `req`; on the next frame the App calls
/// [`fill_choices`] before it borrows the sheet editor (loading the project's schematics needs the whole project).
#[derive(Default)]
pub struct ParamChoices {
    /// (document, parameter) whose ⏷ was opened and whose values are not collected yet
    req: Option<(String, tr_model::sch::SchId)>,
    /// (document, parameter, values) – deduplicated, sorted, the parameter's own value included
    list: Option<(String, tr_model::sch::SchId, Vec<String>)>,
}

/// Collect the values for an open ⏷ request: the parameter of the same name (case-insensitive) on every live part
/// whose library reference equals its owner's, in every schematic document of the project (loaded on demand) and
/// in `doc` itself (a free document = the current sheet only). Empty values are left out.
pub(crate) fn fill_choices(p: &mut crate::project::OpenProject, ch: &mut ParamChoices) {
    use tr_model::sch::{DocKind, SchKind};
    let Some((doc, pid)) = ch.req.take() else {
        return;
    };
    let key = p.sheets.get(&doc).and_then(|e| {
        let sh = &e.as_ref().ok()?.sheet;
        let prm = sh.get(pid)?;
        let owner = sh.get(prm.owner?)?;
        Some((owner.name.clone(), prm.name.clone()))
    });
    let Some((lib_ref, name)) = key else {
        return;
    };
    let mut docs: Vec<String> = p
        .project
        .documents
        .iter()
        .filter(|d| d.kind == DocKind::Schematic)
        .map(|d| d.path.clone())
        .collect();
    if !docs.contains(&doc) {
        docs.push(doc.clone());
    }
    let mut vals = Vec::new();
    for d in &docs {
        let _ = p.load(d);
        let Some(Ok(e)) = p.sheets.get(d) else {
            continue;
        };
        let sh = &e.sheet;
        for part in sh
            .of_kind(SchKind::Component)
            .filter(|c| !c.deleted && c.name.eq_ignore_ascii_case(&lib_ref))
        {
            vals.extend(
                sh.children(part.id)
                    .filter(|c| {
                        !c.deleted
                            && c.kind == SchKind::Parameter
                            && c.name.eq_ignore_ascii_case(&name)
                            && !c.text.is_empty()
                    })
                    .map(|c| c.text.clone()),
            );
        }
    }
    vals.sort();
    vals.dedup();
    ch.list = Some((doc, pid, vals));
}

/// The Value ⏷ of one row: opening it asks for the values (filled next frame); picking one sets `act`.
fn value_menu(
    ui: &mut egui::Ui,
    doc: &str,
    ch: &mut ParamChoices,
    c: &tr_model::sch::SchObject,
    act: &mut Option<RowAct>,
) {
    // ⏷ / … / × : glyphs the UI fonts have (▾ ⋯ ✕ drew as empty boxes, Q-340 step 2 screenshot); the buttons are
    // named after the row for screen readers and ui-scripts
    let r = ui.menu_button("⏷", |ui| match &ch.list {
        Some((d, id, vals)) if d == doc && *id == c.id => {
            if vals.is_empty() {
                ui.label("No values on parts of this library reference yet");
            }
            for v in vals {
                if ui.selectable_label(*v == c.text, v.as_str()).clicked() {
                    *act = Some(RowAct::Value(c.id, v.clone()));
                    ui.close();
                }
            }
        }
        _ => {
            ui.label("Collecting values…");
        }
    });
    let n = format!("Values {}", c.name);
    r.response
        .widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &n));
    if r.response.clicked() {
        ch.req = Some((doc.to_string(), c.id));
        ui.ctx().request_repaint();
    }
    r.response.on_hover_text(
        "Values this parameter has on parts with the same library reference in the project's schematics",
    );
}

/// Tooltip of the Lock box. A SchDoc stores the lock (Q-355); a KiCad sheet has no key for it, so there it lasts
/// for the session only. A file can make the name or the value alone read-only: the box is open then, as in the
/// reference tool, and locking and unlocking frees it.
fn lock_hint(c: &tr_model::sch::SchObject, kicad: bool) -> &'static str {
    use tr_model::sch::HalfLock;
    // the name of a Comment is never edited, so its open lock is a plain one
    let half = c.half_lock.filter(|_| !c.is_comment());
    match (c.lock_closed(), half, kicad) {
        (true, _, false) => "Locked: name and value are read-only – click to unlock",
        (false, Some(HalfLock::Name), _) => {
            "The name is read-only – lock and unlock the parameter to rename it"
        }
        (false, Some(HalfLock::Value), _) => {
            "The value is read-only – lock and unlock the parameter to edit it"
        }
        (false, None, false) => "Lock the name and value of this parameter",
        (true, _, true) => {
            "Locked: name and value are read-only – click to unlock (not saved in a KiCad sheet)"
        }
        (false, None, true) => {
            "Lock the name and value of this parameter (not saved in a KiCad sheet)"
        }
    }
}

/// Tooltip of a read-only name or value.
pub(crate) fn read_only_hint(c: &tr_model::sch::SchObject) -> &'static str {
    if c.lock_closed() {
        "Locked – unlock to edit"
    } else {
        "Read-only – lock and unlock the parameter to edit"
    }
}

/// The Lock box of a parameter outside the grid (its Comment, a selected parameter text): every lock a file can
/// carry has a place to unlock it (Q-355). One undo step.
pub(crate) fn lock_box(
    ui: &mut egui::Ui,
    ed: &mut tr_edit::SheetEditor,
    c: &tr_model::sch::SchObject,
) {
    let kicad = crate::kicad::is_kicad_document(&ed.sheet.file_name);
    let mut locked = c.lock_closed();
    let r = ui.checkbox(&mut locked, "🔒");
    let n = format!("Lock {}", c.name);
    r.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, locked, &n));
    if r.on_hover_text(lock_hint(c, kicad)).changed() {
        place::set_parameter_locked(ed, c.id, locked);
    }
}

/// The text `shown` in place of the value field of the locked parameter `c`.
pub(crate) fn read_only_value(ui: &mut egui::Ui, shown: &str, c: &tr_model::sch::SchObject) {
    ui.add_enabled(false, egui::Label::new(shown))
        .on_disabled_hover_text(read_only_hint(c));
}

/// The value of parameter `c`: a field, or a read-only text while its value is locked.
fn value_cell(ui: &mut egui::Ui, ed: &mut tr_edit::SheetEditor, c: &tr_model::sch::SchObject) {
    if c.value_locked() {
        read_only_value(ui, &c.text, c);
    } else if let Some(t) = sheet_text(ui, ("ptxt", c.id.0), &c.text, &c.name) {
        place::change_parameter(ed, c.id, Some(&t), None);
    }
}

/// Properties › Comment of a part (the grid below leaves it out): value and Visible; its Lock box stands beside the
/// label, where the default panel width does not cut it off.
pub(crate) fn comment_cell(
    ui: &mut egui::Ui,
    ed: &mut tr_edit::SheetEditor,
    c: &tr_model::sch::SchObject,
) {
    ui.horizontal(|ui| {
        value_cell(ui, ed, c);
        let mut vis = !c.hidden;
        if ui.checkbox(&mut vis, "Visible").changed() {
            place::change_parameter(ed, c.id, None, Some(vis));
        }
    });
}

/// Properties of a selected parameter text (of a part, a directive or the sheet itself): Lock, name, value.
pub(crate) fn parameter_properties(
    ui: &mut egui::Ui,
    ed: &mut tr_edit::SheetEditor,
    c: &tr_model::sch::SchObject,
) {
    ui.horizontal(|ui| {
        lock_box(ui, ed, c);
        ui.label(c.name.as_str());
        value_cell(ui, ed, c);
    });
}

enum RowAct {
    Value(tr_model::sch::SchId, String),
    Lock(tr_model::sch::SchId, bool),
    ShowName(tr_model::sch::SchId, bool),
    Remove(tr_model::sch::SchId),
}

/// Parameters table of a schematic component: visible / lock / name / value per parameter (except Comment, shown
/// above), the row menu …, remove (×) and Add. A locked name or value is shown read-only (Q-340).
/// `choices` = (document, ⏷ state) for parts (A2); None for owners without a library reference (directives).
pub(crate) fn component_parameters(
    ui: &mut egui::Ui,
    ed: &mut tr_edit::SheetEditor,
    o: &tr_model::sch::SchObject,
    mut choices: Option<(&str, &mut ParamChoices)>,
) {
    ui.separator();
    ui.strong("Parameters");
    let params: Vec<tr_model::sch::SchObject> = ed
        .sheet
        .children(o.id)
        .filter(|c| {
            !c.deleted
                && c.kind == SchKindAlias::Parameter
                && !c.name.eq_ignore_ascii_case("Comment")
        })
        .cloned()
        .collect();
    // brand slice 4 (BRAND.md §6): Inspector section caption with the count
    inspector_section(ui, &format!("PARAMETERS ({})", params.len()));
    let mut act = None;
    let kicad = crate::kicad::is_kicad_document(&ed.sheet.file_name);
    egui::Grid::new(("sch_params", o.id.0))
        .num_columns(7)
        .min_col_width(0.0)
        .spacing([4.0, 4.0])
        .striped(true)
        .show(ui, |ui| {
            // the row fits the default Properties width (~230 px): …, ⏷ and × stay on screen (Q-340 ux review)
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.spacing_mut().text_edit_width = 56.0;
            ui.label("👁").on_hover_text("Visible on the sheet");
            ui.label("🔒")
                .on_hover_text("Lock – name and value read-only");
            ui.label("Name");
            ui.label("Value");
            ui.label("");
            ui.label("");
            ui.label("");
            ui.end_row();
            for c in &params {
                let mut vis = !c.hidden;
                // right-click anywhere on the row's boxes / read-only cells opens the row menu (G27 D5)
                let r = ui
                    .checkbox(&mut vis, "")
                    .on_hover_text("Visible on the sheet – right-click: row menu");
                // the box has no text of its own: name it for screen readers and ui-scripts (Q-340 step 2)
                let n = format!("Visible {}", c.name);
                r.widget_info(|| {
                    egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, vis, &n)
                });
                r.context_menu(|ui| row_menu(ui, c, &mut act));
                if r.changed() {
                    place::change_parameter(ed, c.id, None, Some(vis));
                }
                let mut locked = c.lock_closed();
                let r = ui.checkbox(&mut locked, "");
                let n = format!("Lock {}", c.name);
                r.widget_info(|| {
                    egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, locked, &n)
                });
                r.context_menu(|ui| row_menu(ui, c, &mut act));
                if r.on_hover_text(lock_hint(c, kicad)).changed() {
                    act = Some(RowAct::Lock(c.id, locked));
                }
                if c.name_locked() {
                    ui.add_enabled(false, egui::Label::new(c.name.as_str()))
                        .on_disabled_hover_text(read_only_hint(c))
                        .context_menu(|ui| row_menu(ui, c, &mut act));
                } else if let Some(n) =
                    prop_value(ui, ("ppn", c.id.0), &c.name, "Parameter Name", |t| {
                        text_reason(t.trim(), TextLimits::NOT_EMPTY.on_sheet())
                    })
                {
                    place::rename_parameter(ed, c.id, n.trim());
                }
                if c.value_locked() {
                    ui.add_enabled(false, egui::Label::new(c.text.as_str()))
                        .on_disabled_hover_text(read_only_hint(c))
                        .context_menu(|ui| row_menu(ui, c, &mut act));
                } else if let Some(v) = sheet_text(ui, ("ppv", c.id.0), &c.text, &c.name) {
                    place::change_parameter(ed, c.id, Some(&v), None);
                }
                // own column: a `horizontal` cell would take the whole width and make the grid grow every frame
                match choices.as_mut() {
                    Some((doc, ch)) if !c.value_locked() => value_menu(ui, doc, ch, c, &mut act),
                    _ => {
                        ui.label("");
                    }
                }
                let r = ui.menu_button("…", |ui| row_menu(ui, c, &mut act)).response;
                let n = format!("Row menu {}", c.name);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &n));
                r.on_hover_text("Lock, Show Parameter Name, Remove");
                let r = ui.small_button("×");
                let n = format!("Remove {}", c.name);
                r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &n));
                if r.on_hover_text("Remove parameter").clicked() {
                    act = Some(RowAct::Remove(c.id));
                }
                ui.end_row();
            }
        });
    match act {
        Some(RowAct::Value(id, v)) => {
            place::change_parameter(ed, id, Some(&v), None);
        }
        Some(RowAct::Lock(id, l)) => {
            place::set_parameter_locked(ed, id, l);
        }
        Some(RowAct::ShowName(id, v)) => {
            place::set_parameter_show_name(ed, id, v);
        }
        Some(RowAct::Remove(id)) => {
            place::remove_parameter(ed, id);
        }
        None => {}
    }
    if ui.button("Add").clicked() {
        let name = place::free_parameter_name(&ed.sheet, o.id);
        place::add_parameter(ed, o.id, &name, "", false);
    }
}
