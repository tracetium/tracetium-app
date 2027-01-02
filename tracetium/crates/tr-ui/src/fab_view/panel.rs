//! The left side of a fabrication tab: the layer list and, under it, what is known about the clicked object and the
//! chosen file (function, notes, aperture or tool table).

use super::{functions, kind_name, Ready, Reply};
use crate::measure::one;
use egui::{Button, RichText, Sense};
use tr_check::fab_view_data::{ApertureForm, FabContent, FabFunction, FunctionSource};

/// What a click in the list asks for.
enum Do {
    Shown(usize, bool),
    Solo(usize),
    /// `None` = back to what the files say.
    Function(usize, Option<FabFunction>),
    /// Every layer on, or all off.
    All(bool),
}

pub(super) fn show(
    ui: &mut egui::Ui,
    key: &str,
    r: &mut Ready,
    problems: &[String],
    out: &mut Vec<Reply>,
) {
    egui::Panel::left(egui::Id::new(("fab_layers", key)))
        .resizable(true)
        .default_size(340.0)
        .size_range(180.0..=600.0)
        .show(ui, |ui| {
            egui::Panel::bottom(egui::Id::new(("fab_details", key)))
                .resizable(true)
                .default_size(ui.available_height() * 0.45)
                .show(ui, |ui| {
                    egui::ScrollArea::both()
                        .id_salt("fab_details_scroll")
                        .auto_shrink(false)
                        .show(ui, |ui| details(ui, r, out));
                });
            let mut todo = None;
            ui.horizontal(|ui| {
                ui.strong("Layers");
                if ui
                    .button("All On")
                    .on_hover_text("Show every file that has a picture")
                    .clicked()
                {
                    todo = Some(Do::All(true));
                }
                if ui
                    .button("All Off")
                    .on_hover_text("Hide every layer")
                    .clicked()
                {
                    todo = Some(Do::All(false));
                }
                if ui
                    .button("Read Again")
                    .on_hover_text(
                        "Read the files from the disk once more: when they were written anew. Chosen functions, \
measurements and DFM marks go.",
                    )
                    .clicked()
                {
                    out.push(Reply::Reload);
                }
            });
            ui.horizontal(|ui| {
                ui.label("Opacity");
                let mut percent = (r.opacity * 100.0).round() as i32;
                let s = ui
                    .add(egui::Slider::new(&mut percent, 10..=100).suffix(" %"))
                    .on_hover_text("How much a layer covers the layers under it");
                if s.changed() {
                    r.opacity = percent as f32 / 100.0;
                }
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("fab_list_scroll")
                .auto_shrink(false)
                .show(ui, |ui| {
                    for i in r.order.clone() {
                        if let Some(d) = row(ui, r, i) {
                            todo = Some(d);
                        }
                    }
                    if !problems.is_empty() {
                        ui.separator();
                        for p in problems {
                            ui.colored_label(crate::theme::palette(ui.ctx()).wrn, p);
                        }
                    }
                });
            match todo {
                Some(Do::Shown(i, on)) => r.layers[i].shown = on,
                Some(Do::Solo(i)) => {
                    r.solo(i);
                    r.current = Some(i);
                }
                Some(Do::Function(i, f)) => out.push(Reply::Function(i, f)),
                Some(Do::All(on)) => {
                    for (i, l) in r.layers.iter_mut().enumerate() {
                        l.shown = on && super::drawable(&r.set, i);
                    }
                }
                None => {}
            }
        });
}

/// One file of the list: eye, colour, name and what it is.
fn row(ui: &mut egui::Ui, r: &mut Ready, i: usize) -> Option<Do> {
    let mut todo = None;
    let drawn = r.drawable(i);
    let name = r.set.files[i].name.clone();
    let what = layer_text(r, i);
    let unused = r.set.files[i].unused_reason();
    ui.horizontal(|ui| {
        let mut shown = r.layers[i].shown;
        let eye = ui.add_enabled(drawn, egui::Checkbox::without_text(&mut shown));
        let label = format!("Show {name}");
        eye.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Checkbox, drawn, shown, &label)
        });
        if eye.clicked() {
            todo = Some(Do::Shown(i, shown));
        }
        eye.on_hover_text("Show or hide this layer")
            .on_disabled_hover_text(format!("Nothing to draw – {what}"));
        if drawn {
            let mut c = r.layers[i].colour;
            let b = ui
                .color_edit_button_srgba(&mut c)
                .on_hover_text("Colour of this layer in the picture");
            if b.changed() {
                r.layers[i].colour = c;
                r.layers[i].own_colour = true;
            }
        } else {
            // the names stay in one column
            ui.add_space(ui.spacing().interact_size.x + ui.spacing().item_spacing.x);
        }
        let mut text = RichText::new(&name);
        if unused.is_some() || !drawn {
            text = text.weak();
        } else if !r.set.files[i].notes.is_empty() {
            // the hover text and the details say what was noted
            text = text.color(crate::theme::palette(ui.ctx()).wrn);
        }
        // the function at the right edge, the name in what is left
        let wide = ui.available_width() * 0.45;
        let height = ui.spacing().interact_size.y;
        let size = egui::vec2(ui.available_width() - wide, height);
        let l = ui.add_sized(
            size,
            Button::selectable(r.current == Some(i), (text, egui::Atom::grow()))
                .truncate()
                .sense(Sense::click()),
        );
        ui.add(egui::Label::new(RichText::new(&what).weak().small()).truncate());
        if l.double_clicked() {
            todo = Some(Do::Solo(i));
        } else if l.clicked() {
            r.current = Some(i);
        }
        l.context_menu(|ui| {
            r.current = Some(i);
            if let Some(d) = row_menu(ui, r, i, drawn) {
                todo = Some(d);
                ui.close();
            }
        });
        let mut hover = format!("{name}\n{what}");
        for n in &r.set.files[i].notes {
            hover.push_str("\n• ");
            hover.push_str(n);
        }
        if drawn && unused.is_some() {
            hover.push_str("\nThe DFM check does not use this file");
        }
        if drawn {
            hover.push_str("\nDouble-click: show only this layer");
        }
        l.on_hover_text(hover);
    });
    todo
}

/// What a file is, as a layer of the picture: "not used" is a word of the manufacturability check.
fn layer_text(r: &Ready, i: usize) -> String {
    match r.set.files[i].function {
        FabFunction::Paste(tr_model::Side::Top) => "paste top".into(),
        FabFunction::Paste(tr_model::Side::Bottom) => "paste bottom".into(),
        FabFunction::Other => "not a layer of the board".into(),
        _ if r.drawable(i) => r.set.what(i).trim_start_matches("not used: ").to_string(),
        _ => r.set.what(i),
    }
}

fn row_menu(ui: &mut egui::Ui, r: &Ready, i: usize, drawn: bool) -> Option<Do> {
    let mut todo = None;
    let nothing = "This file has no picture";
    let shown = r.layers[i].shown;
    let mut item = |ui: &mut egui::Ui, text: &str, d: Do| {
        if ui
            .add_enabled(drawn, Button::new(text))
            .on_disabled_hover_text(nothing)
            .clicked()
        {
            todo = Some(d);
        }
    };
    item(
        ui,
        if shown { "Hide Layer" } else { "Show Layer" },
        Do::Shown(i, !shown),
    );
    item(ui, "Show Only This Layer", Do::Solo(i));
    if ui.button("Show All Layers").clicked() {
        todo = Some(Do::All(true));
    }
    ui.separator();
    ui.add_enabled_ui(drawn, |ui| {
        ui.menu_button("Function", |ui| {
            if let Some(f) = function_items(ui, r, i) {
                todo = Some(Do::Function(i, Some(f)));
            }
        });
    });
    let manual = r.set.files[i].source == FunctionSource::Manual;
    if ui
        .add_enabled(manual, Button::new("Reset Function"))
        .on_disabled_hover_text("The function was not changed")
        .clicked()
    {
        todo = Some(Do::Function(i, None));
    }
    todo
}

fn function_items(ui: &mut egui::Ui, r: &Ready, i: usize) -> Option<FabFunction> {
    let f = &r.set.files[i];
    let span = match f.function {
        FabFunction::Drill { span, .. } => span,
        _ => None,
    };
    let mut chosen = None;
    egui::ScrollArea::vertical()
        .max_height(360.0)
        .show(ui, |ui| {
            for (text, func) in functions(f.drill().is_some(), span, r.set.copper_count()) {
                if ui.selectable_label(f.function == func, text).clicked() {
                    chosen = Some(func);
                }
            }
        });
    chosen
}

/// `circle 0.3mm` / `rectangle 1.2mm × 0.6mm, 45°, hole 0.2mm`.
fn form_text(f: &ApertureForm, mil: bool) -> String {
    let mut s = if f.shape == "circle" {
        format!("circle {}", one(f.size.0, mil))
    } else {
        format!(
            "{} {} × {}",
            f.shape,
            one(f.size.0, mil),
            one(f.size.1, mil)
        )
    };
    if f.rotation != 0.0 {
        s.push_str(&format!(", {}°", (f.rotation * 1000.0).round() / 1000.0));
    }
    if f.hole > 0 {
        s.push_str(&format!(", hole {}", one(f.hole, mil)));
    }
    s
}

/// The rows of the clicked object: what and its value.
pub(super) fn object_rows(r: &Ready, mil: bool) -> Vec<(&'static str, String)> {
    let Some(p) = &r.picked else {
        return Vec::new();
    };
    let h = p.hit();
    let mut v = vec![
        ("Object", kind_name(h.kind).to_string()),
        ("File", r.set.files[h.object.file].name.clone()),
        ("Layer", layer_text(r, h.object.file)),
    ];
    if let Some(c) = h.code {
        let hole = h.form.is_none();
        v.push(if hole {
            ("Tool", format!("T{c}"))
        } else {
            ("Aperture", format!("D{c}"))
        });
    }
    if let Some(f) = &h.form {
        v.push(("Shape", form_text(f, mil)));
    }
    if matches!(
        h.kind,
        tr_check::fab_view_data::FabKind::Hole | tr_check::fab_view_data::FabKind::Slot
    ) {
        v.push((
            "Diameter",
            match h.diameter {
                Some(d) => one(d, mil),
                None => "not stated in the file".into(),
            },
        ));
    }
    v.push((
        "Net",
        match h.net.as_deref() {
            Some("") => "no net".into(),
            Some(n) => n.to_string(),
            None => "not stated in the file".into(),
        },
    ));
    if let Some(c) = &h.component {
        v.push(("Component", c.clone()));
    }
    if let Some((d, n)) = &h.pin {
        v.push(("Pin", format!("{d}-{n}")));
    }
    if let Some(f) = &h.function {
        v.push(("Function", f.clone()));
    }
    v.push((
        "Position",
        format!("X {}, Y {}", one(h.at.x, mil), one(h.at.y, mil)),
    ));
    v
}

fn details(ui: &mut egui::Ui, r: &mut Ready, out: &mut Vec<Reply>) {
    let mil = crate::board_units_mil(ui.ctx());
    if r.picked.is_some() {
        let rows = object_rows(r, mil);
        ui.horizontal(|ui| {
            ui.strong("Clicked object");
            if ui
                .button("Copy")
                .on_hover_text("Copy these lines as text")
                .clicked()
            {
                let t: Vec<String> = rows.iter().map(|(a, b)| format!("{a}: {b}")).collect();
                ui.ctx().copy_text(t.join("\n"));
                out.push(Reply::Message("Fabrication object copied as text".into()));
            }
            let n = r.picked.as_ref().map_or(0, |p| p.hits.len());
            let w = r.picked.as_ref().map_or(0, |p| p.which + 1);
            if ui
                .add_enabled(n > 1, Button::new(format!("Next ({w} of {n})")))
                .on_hover_text("The next object under the same place (or click there again)")
                .on_disabled_hover_text("There is no other object at this place")
                .clicked()
            {
                r.pick_next(ui.ctx());
            }
        });
        egui::Grid::new("fab_object")
            .num_columns(2)
            .striped(true)
            .show(ui, |ui| {
                for (a, b) in &rows {
                    ui.weak(*a);
                    ui.add(egui::Label::new(b).extend());
                    ui.end_row();
                }
            });
        if let Some(p) = &r.picked {
            if p.lit.is_none() {
                ui.weak(format!(
                    "Highlighting {} objects of the net…",
                    p.lit_objects
                ));
            } else if p.lit_objects > 1 {
                ui.weak(format!("Highlighted: {} objects of the net", p.lit_objects));
            }
        }
        ui.separator();
    } else {
        ui.weak("Click an object in the picture to see its net, pin and aperture.");
        ui.separator();
    }
    let Some(i) = r.current else {
        ui.weak("Choose a file in the list to see its details.");
        return;
    };
    file_details(ui, r, i, mil, out);
}

fn file_details(ui: &mut egui::Ui, r: &mut Ready, i: usize, mil: bool, out: &mut Vec<Reply>) {
    let f = &r.set.files[i];
    ui.strong(&f.name);
    let mut set = None;
    if r.drawable(i) {
        ui.horizontal(|ui| {
            ui.label("Function");
            egui::ComboBox::from_id_salt("fab_function")
                .selected_text(layer_text(r, i))
                .width(180.0)
                .show_ui(ui, |ui| {
                    if let Some(f) = function_items(ui, r, i) {
                        set = Some(Some(f));
                        ui.close();
                    }
                })
                .response
                .on_hover_text("What this file is on the board. A change is for this tab only, no file is written.");
            if f.source == FunctionSource::Manual && ui.button("Reset").clicked() {
                set = Some(None);
            }
        });
    } else {
        ui.label(r.set.what(i));
    }
    let from = match f.source {
        FunctionSource::Attribute => "Function stated by an attribute in the file",
        FunctionSource::JobFile => "Function stated by the job file",
        FunctionSource::Header => "Function stated by the header of the file",
        FunctionSource::Name => "Function guessed from the file name",
        FunctionSource::Manual => "Function chosen by you",
    };
    if r.drawable(i) && f.function != FabFunction::Unknown {
        ui.weak(from);
    }
    if matches!(f.content, FabContent::Job) {
        if let Some(t) = r.set.thickness {
            ui.label(format!("Board thickness {}", one(t, mil)));
        }
        if let Some(n) = r.set.job_layers {
            ui.label(format!("{n} copper layers"));
        }
    }
    for n in &f.notes {
        ui.colored_label(crate::theme::palette(ui.ctx()).wrn, format!("• {n}"));
    }
    tables(ui, r, i, mil);
    if let Some(f) = set {
        out.push(Reply::Function(i, f));
    }
}

fn tables(ui: &mut egui::Ui, r: &Ready, i: usize, mil: bool) {
    let apertures = r.set.aperture_table(i);
    if !apertures.is_empty() {
        ui.add_space(4.0);
        ui.strong(format!("Apertures ({})", apertures.len()));
        egui::Grid::new("fab_apertures")
            .num_columns(4)
            .striped(true)
            .show(ui, |ui| {
                for h in ["Code", "Shape", "Used", "Function"] {
                    ui.weak(h);
                }
                ui.end_row();
                for a in &apertures {
                    ui.label(format!("D{}", a.code));
                    ui.add(egui::Label::new(form_text(&a.form, mil)).extend());
                    ui.label(a.uses.to_string());
                    ui.add(egui::Label::new(a.function.as_deref().unwrap_or("–")).extend());
                    ui.end_row();
                }
            });
    }
    let tools = r.set.drill_table(i);
    if !tools.is_empty() {
        ui.add_space(4.0);
        ui.strong(format!("Drill tools ({})", tools.len()));
        egui::Grid::new("fab_tools")
            .num_columns(5)
            .striped(true)
            .show(ui, |ui| {
                for h in ["Tool", "Diameter", "Holes", "Slots", "Function"] {
                    ui.weak(h);
                }
                ui.end_row();
                for t in &tools {
                    ui.label(format!("T{}", t.tool));
                    ui.label(t.diameter.map_or("not stated".into(), |d| one(d, mil)));
                    ui.label(t.holes.to_string());
                    ui.label(t.slots.to_string());
                    ui.add(egui::Label::new(t.function.as_deref().unwrap_or("–")).extend());
                    ui.end_row();
                }
            });
    }
}
