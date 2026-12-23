//! Properties › Document Options of a schematic sheet, shown while nothing is selected: General (QUEUE Q-016) and Page
//! Options (Q-347, Q-306). Every change is stored in the sheet record at once, as one undo step.
use crate::propfield::{self, prop_value};
use crate::{fmt_num, inspector_section};
use tr_io_refeda::sheetpage::{self, BlockStyle, CustomPage, SheetPage};
use tr_model::sch::{SchId, SchKind, SchObject, STANDARD_SHEET_ZONES};
use tr_model::units::{to_mil, Coord, UNITS_PER_MIL};

/// The sheet record is the first object of a sheet.
const SHEET: SchId = SchId(0);

/// Document Options of the sheet in tab `doc`; nothing for a document without a sheet record.
pub fn document_options_ui(ui: &mut egui::Ui, doc: &str, ed: &mut tr_edit::SheetEditor) {
    if ed.sheet.objects.first().map(|o| o.kind) != Some(SchKind::Sheet) {
        return;
    }
    general(ui, ed);
    if crate::project::lib_component_key(doc).is_some() {
        return; // a library symbol has no page
    }
    inspector_section(ui, "DOCUMENT OPTIONS · PAGE OPTIONS");
    match sheetpage::sheet_page(&ed.sheet) {
        Some(now) => page_options(ui, ed, &now),
        None => {
            ui.label(format!(
                "{} × {}",
                mil_text(ed.sheet.width),
                mil_text(ed.sheet.height)
            ));
            ui.label("The page of a .kicad_sch sheet cannot be changed here.");
        }
    }
}

fn mil_text(c: Coord) -> String {
    format!("{}mil", fmt_num(to_mil(c)))
}

/// Properties › Document Options › General of a schematic sheet (nothing selected; QUEUE Q-016, P-schematic-0036):
/// Snap Grid, Snap to Electrical Object Hotspots and its Snap Distance (the electrical grid range). Every field is
/// stored in the sheet record and applies at once as one undo step; lengths accept units ("50mil", "1.27mm").
fn general(ui: &mut egui::Ui, ed: &mut tr_edit::SheetEditor) {
    inspector_section(ui, "DOCUMENT OPTIONS · GENERAL");
    let fmt_mil = |c: i64| format!("{}mil", fmt_num(tr_model::units::to_mil(c)));
    let snap = if ed.sheet.snap_grid > 0 {
        ed.sheet.snap_grid
    } else {
        tr_model::units::mil(100.0)
    };
    let (on, range) = tr_io_refeda::schdoc::hotspot_grid(&ed.sheet);
    let sheet_id = tr_model::sch::SchId(0);
    egui::Grid::new("sch_doc_options")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Snap Grid");
            let len = |t: &str| {
                propfield::length_reason(t, tr_model::units::UNITS_PER_MIL).and_then(propfield::above_zero)
            };
            if let Some(v) = prop_value(ui, "doc_snap_grid", &fmt_mil(snap), "Snap Grid", len) {
                ed.modify(sheet_id, "Change Snap Grid", |o| {
                    tr_io_refeda::schdoc::set_snap_grid(o, v)
                });
                tr_io_refeda::schdoc::refresh_grids(&mut ed.sheet);
            }
            ui.end_row();
            let mut want = on;
            ui.label("Electrical Grid");
            if ui
                .checkbox(&mut want, "Snap to Electrical Object Hotspots")
                .on_hover_text("Electrical grid: objects being placed snap onto connection points in range (Shift+E)")
                .changed()
            {
                ed.modify(sheet_id, "Toggle Electrical Grid", |o| {
                    tr_io_refeda::schdoc::set_hotspot_grid(o, want, range)
                });
            }
            ui.end_row();
            ui.label("Snap Distance");
            let shown = if range > 0 {
                range
            } else {
                tr_io_refeda::schdoc::DEFAULT_HOTSPOT_GRID
            };
            let shown = fmt_mil(shown);
            if let Some(v) = prop_value(ui, "doc_hotspot_grid", &shown, "Snap Distance", len) {
                ed.modify(sheet_id, "Change Snap Distance", |o| {
                    tr_io_refeda::schdoc::set_hotspot_grid(o, on, v)
                });
            }
            ui.end_row();
        });
}

/// A drop-down list; the picked index when it differs from `now`.
fn pick(ui: &mut egui::Ui, salt: &str, items: &[&str], now: usize) -> Option<usize> {
    let mut picked = None;
    egui::ComboBox::from_id_salt(salt)
        .selected_text(items[now])
        .show_ui(ui, |ui| {
            for (i, name) in items.iter().enumerate() {
                if ui.selectable_label(i == now, *name).clicked() {
                    picked = Some(i).filter(|i| *i != now);
                    ui.close();
                }
            }
        });
    if picked.is_some() {
        // the list gives the keyboard back: Ctrl+Z right after it belongs to the sheet
        ui.memory_mut(|m| {
            if let Some(f) = m.focused() {
                m.surrender_focus(f);
            }
        });
    }
    picked
}

/// One undo step on the sheet record: its label and the change.
type Edit<'a> = dyn FnMut(&str, &dyn Fn(&mut SchObject)) + 'a;

fn page_options(ui: &mut egui::Ui, ed: &mut tr_edit::SheetEditor, now: &SheetPage) {
    let mut edit = |label: &str, f: &dyn Fn(&mut SchObject)| ed.modify(SHEET, label, f);
    egui::Grid::new("sch_page_options")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Sheet Size");
            let mut names = vec!["Custom"];
            names.extend(STANDARD_SHEET_ZONES.iter().map(|z| z.0));
            let shown = now.style.map_or(0, |i| i + 1);
            if let Some(i) = pick(ui, "doc_sheet_size", &names, shown) {
                edit("Change Sheet Size", &|o| {
                    if let Some(style) = i.checked_sub(1) {
                        sheetpage::set_standard_size(o, style);
                    } else {
                        // starts as the sheet is now, so nothing moves until a value is typed
                        let _ = sheetpage::set_custom_size(o, now.page);
                    }
                });
            }
            ui.end_row();
            if now.style.is_none() {
                custom_fields(ui, now.page, &mut edit);
            } else {
                let p = now.page;
                ui.label("Width × Height");
                ui.label(format!("{} × {}", mil_text(p.width), mil_text(p.height)));
                ui.end_row();
                ui.label("Zones");
                ui.label(format!(
                    "{} × {}, margin {}",
                    p.x_zones,
                    p.y_zones,
                    mil_text(p.margin)
                ));
                ui.end_row();
            }
            ui.label("Border");
            let mut on = now.border;
            if ui.checkbox(&mut on, "Sheet Border").changed() {
                edit("Toggle Sheet Border", &|o| sheetpage::set_border(o, on));
            }
            ui.end_row();
            ui.label("");
            let mut on = now.zones;
            let zones = egui::Checkbox::new(&mut on, "Reference Zones");
            if ui
                .add_enabled(now.border, zones)
                .on_disabled_hover_text("Reference zones are part of the sheet border")
                .changed()
            {
                edit("Toggle Reference Zones", &|o| sheetpage::set_zones(o, on));
            }
            ui.end_row();
            ui.label("Title Block");
            let mut on = now.title_block;
            if ui.checkbox(&mut on, "Show Title Block").changed() {
                edit("Toggle Title Block", &|o| sheetpage::set_title_block(o, on));
            }
            ui.end_row();
            ui.label("");
            let styles = [BlockStyle::Standard, BlockStyle::Ansi];
            let shown = usize::from(now.block_style == BlockStyle::Ansi);
            if let Some(i) = pick(ui, "doc_block_style", &["Standard", "ANSI"], shown) {
                edit("Change Title Block Style", &|o| {
                    sheetpage::set_block_style(o, styles[i])
                });
            }
            ui.end_row();
            if let Some(t) = &now.template {
                ui.label("Template");
                ui.add(egui::Label::new(t).truncate()).on_hover_text(t);
                ui.end_row();
            }
        });
}

/// The fields of a custom page. A value the page cannot have is refused, with the reason under the field.
fn custom_fields(ui: &mut egui::Ui, page: CustomPage, edit: &mut Edit<'_>) {
    type Set<T> = fn(&mut CustomPage, T);
    let mut apply = |p: CustomPage| {
        edit("Change Sheet Size", &|o| {
            let _ = sheetpage::set_custom_size(o, p); // checked by the field
        })
    };
    let lengths: [(&str, Coord, Set<Coord>); 3] = [
        ("Width", page.width, |p, v| p.width = v),
        ("Height", page.height, |p, v| p.height = v),
        ("Margin", page.margin, |p, v| p.margin = v),
    ];
    for (name, value, set) in lengths {
        ui.label(name);
        let parse = |t: &str| {
            let mut p = page;
            set(&mut p, propfield::length_reason(t, UNITS_PER_MIL)?);
            p.checked()
        };
        if let Some(p) = prop_value(ui, ("doc_page", name), &mil_text(value), name, parse) {
            apply(p);
        }
        ui.end_row();
    }
    let zones: [(&str, u32, u32, Set<u32>); 2] = [
        ("X Zones", page.x_zones, sheetpage::MAX_ZONES.0, |p, v| {
            p.x_zones = v
        }),
        ("Y Zones", page.y_zones, sheetpage::MAX_ZONES.1, |p, v| {
            p.y_zones = v
        }),
    ];
    for (name, value, max, set) in zones {
        ui.label(name);
        let parse = |t: &str| {
            let mut p = page;
            set(&mut p, propfield::count_reason(t, "", max)?);
            p.checked()
        };
        if let Some(p) = prop_value(ui, ("doc_page", name), &value.to_string(), name, parse) {
            apply(p);
        }
        ui.end_row();
    }
}
