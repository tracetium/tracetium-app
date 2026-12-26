//! Mechanical parts of a multi-board assembly in its tab: a chassis, a bracket, a battery – STEP files that belong to
//! no board. The files are only read.
//!
//! * Assembly › Add Mechanical Part… puts files in, each as a part named after its file. The first one starts at the
//!   origin of the assembly, the next ones where the selected part is, so files drawn around one origin fit together.
//!   The window stays open for the next one; one file may be used more than once.
//! * A selected part is placed as a board is, in Properties ([`crate::assembly_props`]); its name, file, colour and
//!   opacity are there too. Every change is one undo step.
//! * The 3D view draws and picks parts and looks for collisions with them ([`crate::assembly_3d`]); cables go around
//!   them. A part whose file is not there keeps its entry and is named under the view.

use crate::assembly_doc::{clean_path, relative_path, AssemblyDoc, DocReply, MenuCmd};
use crate::assembly_props::field;
use egui::{Align, Button, TextEdit, Ui, WidgetInfo, WidgetType};
use std::collections::BTreeSet;
use std::path::Path;
use tr_model::assembly::{Assembly, Transform};
use tr_model::assembly_part::{colour_of_text, colour_text, PartUse, OPAQUE};
use tr_model::our_id::{IdKind, OurId};

/// The endings of a STEP file.
pub const EXTENSIONS: [&str; 2] = ["step", "stp"];
/// The title of the window and of its system dialog.
pub const NAME: &str = "Add Mechanical Part";
/// The file kinds the system dialog offers (description, extensions).
pub const FILTERS: [(&str, &[&str]); 2] = [
    ("STEP files (*.step;*.stp)", &EXTENSIONS),
    ("All files (*.*)", &["*"]),
];
/// The Colour field of a part that looks as its file says.
const OWN_COLOUR: &str = "as in the file";

/// Assembly › Add Mechanical Part…: a path field and the STEP files below the folder of the assembly.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AddDialog {
    pub path: String,
    /// The files found, relative to the assembly.
    pub found: Vec<String>,
    /// What the last Add did, or why it did nothing.
    pub said: Option<Result<String, String>>,
}

/// What the tab knows about its mechanical parts beside the assembly itself.
#[derive(Debug, Default)]
pub struct State {
    /// The Add Mechanical Part window.
    pub(crate) add: Option<AddDialog>,
    /// The parts whose file was not there at the last look.
    missing: BTreeSet<OurId>,
    refused: Option<Refused>,
    /// The next click in the 3D view is the place of a connector ([`crate::assembly_part_connectors`]).
    pub(crate) pick: Option<crate::assembly_part_connectors::Pick>,
    /// Why the last change of a connector was not taken, and the text that stays in its field.
    pub(crate) connector_refused: Option<crate::assembly_part_connectors::Refused>,
}

/// A field of a part in Properties.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Name,
    File,
    Colour,
    Opacity,
}

impl Field {
    pub const ALL: [Field; 4] = [Field::Name, Field::File, Field::Colour, Field::Opacity];

    pub fn label(self) -> &'static str {
        match self {
            Field::Name => "Name",
            Field::File => "File",
            Field::Colour => "Colour",
            Field::Opacity => "Opacity",
        }
    }

    fn hint(self) -> &'static str {
        match self {
            Field::Name => "What the part is called in this assembly",
            Field::File => "The STEP file, seen from the folder of the assembly",
            Field::Colour => {
                "One colour for the whole part, e.g. #c04020; empty = the colours in the file"
            }
            Field::Opacity => "100% = nothing shows through; lower it to see what is inside",
        }
    }

    fn text(self, p: &PartUse) -> String {
        match self {
            Field::Name => p.designator.clone(),
            Field::File => p.file.clone(),
            Field::Colour => p.colour.map_or(OWN_COLOUR.to_string(), colour_text),
            Field::Opacity => format!("{}%", p.opacity),
        }
    }
}

/// A typed text that was not taken; it stays in its field until the assembly changes or another row is selected.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Refused {
    part: OurId,
    field: Field,
    text: String,
    why: String,
    revision: u64,
}

/// The mechanical part named after a STEP file.
fn name_of(file: &Path) -> String {
    file.file_stem()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// The mechanical parts of `asm` in the order of the table: by name.
pub(crate) fn part_rows(asm: &Assembly) -> impl Iterator<Item = &PartUse> {
    let mut v: Vec<&PartUse> = asm.parts().collect();
    v.sort_by(|a, b| {
        tr_out::assembly::natural_cmp(&a.designator, &b.designator).then(a.id().cmp(&b.id()))
    });
    v.into_iter()
}

impl AssemblyDoc {
    /// Selects the board entry or mechanical part `id`, the only selected row of the tab.
    pub fn select_part(&mut self, id: OurId) {
        self.select_board(id);
    }

    /// The selected mechanical part.
    pub fn selected_part(&self) -> Option<OurId> {
        self.selected.filter(|id| id.kind() == IdKind::PartUse)
    }

    /// The selected board entry.
    pub fn selected_board(&self) -> Option<OurId> {
        self.selected.filter(|id| id.kind() == IdKind::Board)
    }

    /// The mechanical parts in the order of the table: by name.
    pub fn part_rows(&self) -> Vec<OurId> {
        part_rows(self.assembly()).map(PartUse::id).collect()
    }

    /// Looks whether the files of the parts are there.
    pub(crate) fn look_for_parts(&mut self) {
        self.parts.missing = self
            .assembly()
            .parts()
            .filter(|p| !self.project_path(&p.file).is_file())
            .map(PartUse::id)
            .collect();
    }

    pub fn part_missing(&self, id: OurId) -> bool {
        self.parts.missing.contains(&id)
    }

    /// Opens the Add Mechanical Part window.
    pub fn open_add_part(&mut self) {
        self.parts.add = Some(AddDialog {
            found: crate::assembly_harness::files_below(&self.dir(), &EXTENSIONS),
            ..AddDialog::default()
        });
    }

    /// The path of the STEP file `file` (absolute, or relative to the assembly) as the assembly stores it.
    fn stored_part_file(&self, file: &Path) -> Result<String, String> {
        let path = clean_path(&self.dir().join(file));
        let is_step = path
            .extension()
            .is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)));
        if !is_step {
            return Err("A mechanical part is a STEP file (.step, .stp)".to_string());
        }
        if !path.is_file() {
            return Err(format!("The file {} is not there", file.display()));
        }
        relative_path(&self.dir(), &path).ok_or_else(|| {
            "The file is on another drive – the assembly stores the way to it from its own folder"
                .to_string()
        })
    }

    /// Adds the STEP file `file` as a mechanical part, placed as the selected part is: files drawn around one origin
    /// fit together at once. Without one it is at the origin of the assembly.
    pub fn add_part_file(&mut self, file: &Path) -> Result<OurId, String> {
        let stored = self.stored_part_file(file)?;
        let beside = self.selected_part().and_then(|id| self.assembly().part(id));
        let at = beside.map_or(Transform::IDENTITY, |p| p.transform);
        let id = self
            .ed
            .add_part(&name_of(Path::new(&stored)), &stored, at)
            .map_err(|e| format!("Not added: {}", e.message))?;
        self.refresh(false);
        self.select_part(id);
        Ok(id)
    }

    /// Takes the selected mechanical part out of the assembly; its file stays.
    pub fn remove_selected_part(&mut self) -> Result<(), String> {
        let id = self
            .selected_part()
            .ok_or("Select a mechanical part first")?;
        self.ed
            .remove_part(id)
            .map_err(|e| format!("Remove Part refused: {}", e.message))?;
        self.selected = None;
        self.refresh(false);
        Ok(())
    }

    /// The text typed into `field` of part `id`: one undo step, or the reason it is not taken.
    pub fn set_part_text(&mut self, id: OurId, field: Field, text: &str) -> Result<(), String> {
        let done = self.take_part_text(id, field, text.trim());
        self.parts.refused = done.as_ref().err().map(|why| Refused {
            part: id,
            field,
            text: text.to_string(),
            why: why.clone(),
            revision: self.ed.revision(),
        });
        done
    }

    fn take_part_text(&mut self, id: OurId, field: Field, text: &str) -> Result<(), String> {
        let done = match field {
            Field::Name => {
                let name = text.to_string();
                self.ed
                    .edit_part(id, "Rename Part", |p| p.designator = name)
            }
            Field::File => {
                let file = self.stored_part_file(Path::new(text))?;
                self.ed.edit_part(id, "Change File of", |p| p.file = file)
            }
            Field::Colour => {
                let colour = match text {
                    "" | OWN_COLOUR => None,
                    t => Some(colour_of_text(t).ok_or("Type a colour as #rrggbb, e.g. #c04020")?),
                };
                return self.set_part_colour(id, colour);
            }
            Field::Opacity => {
                let number = text.trim_end_matches('%').trim().parse::<u8>().ok();
                let opacity = number
                    .filter(|v| (1..=OPAQUE).contains(v))
                    .ok_or("Type a number from 1 to 100")?;
                self.ed
                    .edit_part(id, "Set Opacity of", |p| p.opacity = opacity)
            }
        };
        done.map_err(|e| e.message)?;
        if field == Field::File {
            self.refresh(false);
        }
        Ok(())
    }

    /// One colour for the whole part `id`, or the colours in its file.
    pub fn set_part_colour(&mut self, id: OurId, colour: Option<[u8; 3]>) -> Result<(), String> {
        self.ed
            .edit_part(id, "Set Colour of", |p| p.colour = colour)
            .map_err(|e| e.message)
    }

    fn part_refusal(&self, id: OurId) -> Option<&Refused> {
        let r = self.parts.refused.as_ref();
        r.filter(|r| r.part == id && r.revision == self.ed.revision())
    }
}

/// The id of a field in Properties: global, so a line that appears above it does not take the keyboard away.
fn field_id(doc: &AssemblyDoc, part: OurId, f: Field) -> egui::Id {
    egui::Id::new((
        "assembly_part_field",
        &doc.path,
        part.to_string(),
        f.label(),
    ))
}

/// The part of the Properties panel that only a mechanical part has.
pub(crate) fn section(ui: &mut Ui, doc: &mut AssemblyDoc, id: OurId) {
    let Some(part) = doc.assembly().part(id).cloned() else {
        return;
    };
    let refused = doc.part_refusal(id).cloned();
    let width = (ui.available_width() - 110.0).clamp(100.0, 260.0);
    let mut typed = None;
    let mut colour = None;
    egui::Grid::new("assembly_part_look")
        .num_columns(2)
        .show(ui, |ui| {
            for f in Field::ALL {
                let bad = refused.as_ref().filter(|r| r.field == f);
                ui.label(f.label()).on_hover_text(f.hint());
                ui.horizontal(|ui| {
                    let value = bad.map_or_else(|| f.text(&part), |r| r.text.clone());
                    let fid = field_id(doc, id, f);
                    let wide = if f == Field::Colour {
                        width - 32.0
                    } else {
                        width
                    };
                    let name = format!("Part {}", f.label().to_lowercase());
                    if let Some(t) = field(ui, fid, wide, &value, &name, bad.is_some()) {
                        typed = Some((f, t));
                    }
                    if f == Field::Colour {
                        colour = picker(ui, fid.with("picker"), part.colour);
                    }
                });
                ui.end_row();
                if let Some(r) = bad {
                    ui.label("");
                    ui.colored_label(ui.visuals().error_fg_color, &r.why);
                    ui.end_row();
                }
            }
        });
    if doc.part_missing(id) {
        ui.colored_label(ui.visuals().warn_fg_color, "The file is not there");
    }
    // a refusal stays in the field with its reason under it
    if let Some((f, t)) = typed {
        let _ = doc.set_part_text(id, f, &t);
    } else if let Some(c) = colour {
        let _ = doc.set_part_colour(id, Some(c));
    }
}

/// The colour button. A colour is returned once the mouse button is up: dragging in it is one undo step.
fn picker(ui: &mut Ui, id: egui::Id, now: Option<[u8; 3]>) -> Option<[u8; 3]> {
    let held = ui.data(|d| d.get_temp::<[u8; 3]>(id));
    let [r, g, b] = held.or(now).unwrap_or([200; 3]);
    let mut c = egui::Color32::from_rgb(r, g, b);
    let changed =
        egui::color_picker::color_edit_button_srgba(ui, &mut c, egui::color_picker::Alpha::Opaque)
            .on_hover_text("Choose one colour for the whole part")
            .changed();
    let picked = if changed {
        Some([c.r(), c.g(), c.b()])
    } else {
        held
    };
    if ui.input(|i| i.pointer.any_down()) {
        if let Some(c) = picked {
            ui.data_mut(|d| d.insert_temp(id, c));
        }
        return None;
    }
    ui.data_mut(|d| d.remove::<[u8; 3]>(id));
    picked
}

/// Before a save: the texts typed into the fields of the selected part and not entered yet are taken.
pub(crate) fn take_typed(ctx: &egui::Context, doc: &mut AssemblyDoc) -> Result<(), String> {
    let Some(id) = doc.selected_part() else {
        return Ok(());
    };
    for f in Field::ALL {
        let fid = field_id(doc, id, f);
        let typed = ctx.data_mut(|d| d.remove_temp::<String>(fid));
        let shown = doc.assembly().part(id).map(|p| f.text(p));
        if let Some(t) = typed.filter(|t| Some(t) != shown.as_ref()) {
            doc.set_part_text(id, f, &t)?;
        }
    }
    crate::assembly_part_connectors::take_typed(ctx, doc, id)
}

/// The Mechanical Parts table.
pub(crate) fn table(ui: &mut Ui, doc: &mut AssemblyDoc) -> Vec<DocReply> {
    let rows = doc.part_rows();
    let mut out = Vec::new();
    ui.add_space(10.0);
    ui.strong(format!("Mechanical Parts ({})", rows.len()));
    if rows.is_empty() {
        ui.label("No mechanical parts yet – a chassis, a bracket or a battery as a STEP file.");
        let add = crate::assembly_cmds::AsmCmd::AddPart;
        if ui
            .button(format!("+ {}", add.label()))
            .on_hover_text(add.hover())
            .clicked()
        {
            doc.open_add_part();
        }
        return out;
    }
    let mut select = None;
    let mut remove = false;
    egui::Grid::new("assembly_parts")
        .striped(true)
        .num_columns(5)
        .show(ui, |ui| {
            for h in ["Part", "File", "Colour", "Opacity", "Status"] {
                ui.strong(h);
            }
            ui.end_row();
            for id in &rows {
                let Some(p) = doc.assembly().part(*id) else {
                    continue;
                };
                let sel = doc.selected == Some(*id);
                let r = ui.selectable_label(sel, &p.designator);
                let name = format!("Part {}", p.designator);
                r.widget_info(|| {
                    WidgetInfo::selected(WidgetType::SelectableLabel, true, sel, &name)
                });
                if sel && doc.reveal {
                    r.scroll_to_me(Some(Align::Center));
                }
                if r.clicked() || r.secondary_clicked() {
                    select = Some(*id);
                }
                if r.double_clicked() {
                    out.push(DocReply::Menu(MenuCmd::Placement));
                }
                r.context_menu(|ui| {
                    if ui
                        .button("Placement…")
                        .on_hover_text("Position, rotation, colour and opacity, in Properties")
                        .clicked()
                    {
                        out.push(DocReply::Menu(MenuCmd::Placement));
                        ui.close();
                    }
                    let c = crate::assembly_cmds::AsmCmd::RemovePart;
                    if ui.button(c.menu_text()).on_hover_text(c.hover()).clicked() {
                        remove = true;
                        ui.close();
                    }
                });
                ui.label(&p.file);
                ui.label(Field::Colour.text(p));
                ui.label(Field::Opacity.text(p));
                if doc.part_missing(*id) {
                    ui.colored_label(ui.visuals().error_fg_color, "file missing");
                } else {
                    match doc.view3d.part_read(&doc.project_path(&p.file)) {
                        Some(Err(why)) => {
                            ui.colored_label(ui.visuals().error_fg_color, "not read")
                                .on_hover_text(why);
                        }
                        Some(Ok(())) => {
                            ui.label("ok");
                        }
                        None => {
                            ui.label("file found")
                                .on_hover_text("The 3D view reads it when it is shown");
                        }
                    }
                }
                ui.end_row();
            }
        });
    if let Some(id) = select {
        doc.select_part(id);
    }
    if remove {
        out.extend(doc.remove_selected_part().err().map(DocReply::Message));
    }
    out
}

/// Draws the Add Mechanical Part window of the tab.
pub(crate) fn add_dialog(ctx: &egui::Context, doc: &mut AssemblyDoc) -> Vec<DocReply> {
    let mut out = Vec::new();
    let Some(mut d) = doc.parts.add.take() else {
        return out;
    };
    let (mut open, mut add, mut close) = (true, false, false);
    let dlg = crate::dialog_window(ctx, NAME)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            ui.label("STEP file (.step, .stp):");
            ui.horizontal(|ui| {
                let r = ui.add(
                    TextEdit::singleline(&mut d.path)
                        .desired_width(420.0)
                        .hint_text("path of the STEP file"),
                );
                r.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, "STEP file path"));
                add |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui
                    .button("Browse…")
                    .on_hover_text("Pick the file in the file dialog of the system")
                    .clicked()
                {
                    out.push(DocReply::Menu(MenuCmd::BrowsePart));
                }
            });
            ui.add_space(4.0);
            if d.found.is_empty() {
                ui.weak("There is no STEP file in the folder of the assembly.");
            } else {
                ui.label("In the folder of the assembly (a click adds it):");
            }
            egui::ScrollArea::vertical()
                .max_height(240.0)
                .show(ui, |ui| {
                    for file in &d.found {
                        if ui.selectable_label(false, file).clicked() {
                            d.path.clone_from(file);
                            add = true;
                        }
                    }
                });
            match &d.said {
                Some(Ok(t)) => ui.label(t),
                Some(Err(e)) => ui.colored_label(ui.visuals().error_fg_color, e),
                None if doc.selected_part().is_some() => {
                    ui.weak("The new part is placed as the selected part is.")
                }
                None => ui.weak("The new part is placed at the origin; move it in Properties."),
            };
            ui.horizontal(|ui| {
                add |= ui
                    .add_enabled(!d.path.trim().is_empty(), Button::new("Add Part"))
                    .on_disabled_hover_text("Type a path or click a file")
                    .clicked();
                close = ui.button("Close").clicked();
            });
        });
    crate::esc_closes(ctx, &dlg, &mut open);
    if add && open {
        let file = crate::open_input::clean_input(&d.path).unwrap_or_default();
        d.take(doc, Path::new(&file));
    }
    if open && !close {
        doc.parts.add = Some(d);
    }
    out
}

impl AddDialog {
    /// Adds `file` and says what came of it.
    fn take(&mut self, doc: &mut AssemblyDoc, file: &Path) {
        self.said = Some(doc.add_part_file(file).map(|id| {
            self.path.clear();
            let name = doc.assembly().placed(id).map_or("", |p| p.0);
            format!("Added {name}")
        }));
    }
}

impl crate::TracetiumApp {
    /// Add Mechanical Part › Browse…: the system dialog; a chosen file is added like a typed one.
    pub(crate) fn assembly_browse_part(&mut self, key: &str) {
        let picker = self.part_picker;
        let Some(doc) = self.assembly_docs.get_mut(key) else {
            return;
        };
        let Some(mut d) = doc.parts.add.take() else {
            return;
        };
        let picked = match picker {
            Some(pick) => pick(Some(&doc.dir())),
            None => Err("none on this system".to_string()),
        };
        match picked {
            Ok(Some(file)) => d.take(doc, &file),
            Ok(None) => {}
            Err(why) => {
                d.said = Some(Err(format!(
                    "The system file dialog is not available ({why}) – type the path or click a file."
                )));
            }
        }
        doc.parts.add = Some(d);
    }
}
