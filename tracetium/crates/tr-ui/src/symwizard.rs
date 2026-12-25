//! Tools › Symbol Wizard… (Q-509): a symbol of a schematic library from a table of its pins – pasted from a spreadsheet
//! or read from a CSV file – with a live preview, the order and pitch of the pins and several parts. Finish writes the
//! part into the library at once and selects it, like the footprint wizard; there is no undo step.
//!
//! The text is the only state of the table: a change in a cell of the list writes the text again.
//!
//! Our own choices, UNVERIFIED against the reference tool: the size of the body and the side of a pin without one.
use crate::project::{plain_text, OpenProject};
use std::path::Path;
use table::{Column, Pin, Reading, Row, Table, TYPES};
use tr_io_refeda::schlib::LibEdit;

pub mod build;
pub mod table;

/// The largest CSV file read, bytes.
const MAX_CSV: u64 = 4 << 20;
const ROW_HEIGHT: f32 = 20.0;
const EXAMPLE: &str =
    "Number\tName\tType\tSide\tGroup\tPart\n1\tVDD\tPower\n2\t~{RESET}\tInput\n3\tPA0\tI/O\tRight";

/// The open window.
#[derive(Debug, Clone, Default)]
pub struct SymWizard {
    /// The schematic library the part goes into.
    pub doc: String,
    pub name: String,
    pub prefix: String,
    pub description: String,
    /// The pin table as text.
    pub text: String,
    pub csv: String,
    pub reading: Reading,
    pub look: build::Look,
    /// The part the preview shows, from 1.
    shown: usize,
    /// The type the button gives to every row without a known one.
    fill: usize,
    /// Why the last Load CSV or Finish did nothing.
    error: Option<String>,
    /// What the text, the options and the prefix give, made again when one of them changes.
    made: Option<Made>,
}

/// What the wizard makes of its input.
#[derive(Debug, Clone)]
struct Made {
    of: (String, String, Reading, build::Look),
    table: Table,
    pins: Vec<Result<Pin, String>>,
    /// The records of the part and its number of parts, or the first reason against it.
    part: Result<(Vec<LibEdit>, usize), String>,
}

/// What the window asks for this frame.
#[derive(Debug, PartialEq, Eq)]
enum Answer {
    Keep,
    Cancel,
    Finish,
}

fn plural(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

impl SymWizard {
    pub fn new(doc: &str) -> SymWizard {
        SymWizard {
            doc: doc.to_string(),
            prefix: "U".into(),
            shown: 1,
            fill: 4,
            ..Default::default()
        }
    }

    /// Something was typed since the window opened.
    pub fn typed(&self) -> bool {
        !(self.text.trim().is_empty()
            && self.name.trim().is_empty()
            && self.description.trim().is_empty())
    }

    fn prefix(&self) -> Result<&str, String> {
        let p = self.prefix.trim().trim_end_matches('?');
        if (1..=8).contains(&p.len()) && p.chars().all(|c| c.is_ascii_alphabetic()) {
            Ok(p)
        } else {
            Err(format!("Designator {p:?}: 1 to 8 letters"))
        }
    }

    fn make(&self) -> Made {
        let table = Table::parse(&self.text);
        let pins = table::pins(&table.rows, self.reading);
        let bad = pins.iter().filter(|p| p.is_err()).count();
        let rows = table.rows.iter().zip(&pins);
        let first = rows
            .filter_map(|(r, p)| Some(format!("line {}: {}", r.line, p.as_ref().err()?)))
            .next()
            .unwrap_or_default();
        let part = if let Some(e) = table.errors.first() {
            Err(format!("Pin table, {e}"))
        } else if bad > 0 {
            Err(format!("{} cannot be used, {first}", plural(bad, "row")))
        } else {
            let good: Vec<Pin> = pins.iter().flatten().cloned().collect();
            let parts = good.iter().map(|p| p.part).max().unwrap_or(0);
            self.prefix()
                .and_then(|p| build::objects(&good, p, self.look))
                .map(|o| (o, parts))
        };
        Made {
            of: self.input(),
            table,
            pins,
            part,
        }
    }

    fn input(&self) -> (String, String, Reading, build::Look) {
        (
            self.text.clone(),
            self.prefix.clone(),
            self.reading,
            self.look,
        )
    }

    fn made(&mut self) -> Made {
        let fresh = self.made.take().filter(|m| {
            m.of.0 == self.text
                && m.of.1 == self.prefix
                && (m.of.2, m.of.3) == (self.reading, self.look)
        });
        fresh.unwrap_or_else(|| self.make())
    }

    /// Load CSV: the file's text becomes the table.
    pub fn load_csv(&mut self) {
        let typed = self.csv.trim().trim_matches('"').trim();
        match read_csv(Path::new(typed)) {
            Ok(t) => {
                self.text = t;
                self.error = None;
            }
            Err(e) => self.error = Some(format!("{typed}: {e}")),
        }
    }

    /// The part written into the library, or why not.
    fn finish(&mut self, p: &mut OpenProject) -> Result<String, String> {
        let made = self.made();
        let part = made.part.clone();
        self.made = Some(made);
        let (objects, parts) = part?;
        p.add_wizard_symbol(
            &self.doc,
            self.name.trim(),
            self.description.trim(),
            &objects,
        )?;
        let pins = objects
            .iter()
            .filter(|o| o.props.get("RECORD") == Some("2"))
            .count();
        Ok(format!(
            "Added {} to {} (saved) – {}, {}",
            self.name.trim(),
            p.resolve(&self.doc).display(),
            plural(pins, "pin"),
            plural(parts, "part")
        ))
    }
}

/// The text of a CSV file.
fn read_csv(path: &Path) -> Result<String, String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_CSV + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_CSV {
        return Err("larger than 4 MB, not a pin table".into());
    }
    String::from_utf8(bytes)
        .map_err(|_| "not UTF-8 text, save it as CSV UTF-8 or paste the cells".into())
}

/// The name of a new part is the name of a storage of the compound file: at most 31 characters. `|` separates the
/// fields of a record.
fn name_ok(name: &str) -> Result<(), String> {
    if name.is_empty() || name.len() > 31 || name.contains(['/', '\\', ':', '!', '|']) {
        return Err(format!(
            "Name {name:?}: 1 to 31 characters without / \\ : ! |"
        ));
    }
    Ok(())
}

impl OpenProject {
    /// Symbol Wizard › Finish: the new part `name` (its records, component first) written into the library `doc`.
    fn add_wizard_symbol(
        &mut self,
        doc: &str,
        name: &str,
        description: &str,
        objects: &[LibEdit],
    ) -> Result<(), String> {
        use crate::project::SymbolError::{Failed, Invalid, OutsideProject};
        let text = |e| match e {
            Invalid(t) | OutsideProject(t) | Failed(t) => t,
        };
        name_ok(name)?;
        plain_text("Name", name).map_err(text)?;
        plain_text("Description", description).map_err(text)?;
        if self
            .load_lib(doc)
            .as_ref()
            .map_err(Clone::clone)?
            .iter()
            .any(|c| c.name.eq_ignore_ascii_case(name))
        {
            return Err(format!("{doc} already has a part {name}"));
        }
        let path = self.resolve(doc);
        self.write_lib_part(Some(doc.to_string()), &path, name, description, objects)
            .map(|_| ())
            .map_err(text)
    }
}

impl SymWizard {
    fn ui(&mut self, ui: &mut egui::Ui) -> Answer {
        let mut answer = Answer::Keep;
        ui.horizontal(|ui| {
            for (label, text, hint, width) in [
                ("Name:", &mut self.name, "new part", 170.0),
                ("Designator:", &mut self.prefix, "U", 50.0),
                ("Description:", &mut self.description, "", 260.0),
            ] {
                let l = ui.label(label);
                ui.add(
                    egui::TextEdit::singleline(text)
                        .hint_text(hint)
                        .desired_width(width),
                )
                .labelled_by(l.id);
            }
        });
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(420.0);
                self.input_ui(ui);
            });
            ui.add_space(8.0);
            ui.vertical(|ui| {
                let made = self.made();
                self.preview_ui(ui, &made);
                self.made = Some(made);
            });
        });
        ui.separator();
        let made = self.made();
        self.rows_ui(ui, &made);
        let err = crate::theme::palette(ui.ctx()).err;
        for n in &made.table.notes {
            ui.label(n);
        }
        // an empty table is not an error yet
        let empty = self.text.trim().is_empty();
        if let Some(why) = made.part.as_ref().err().filter(|_| !empty) {
            ui.colored_label(err, why);
        }
        if let Some(e) = &self.error {
            ui.colored_label(err, e);
        }
        ui.horizontal(|ui| {
            let why = if empty {
                Some("The table has no pin".to_string())
            } else if made.part.is_err() {
                Some("The table has a problem".to_string())
            } else if self.name.trim().is_empty() {
                Some("The part has no name".to_string())
            } else {
                name_ok(self.name.trim()).err()
            };
            let finish = ui
                .add_enabled(why.is_none(), egui::Button::new("Finish"))
                .on_hover_text("Write the part into the library file. There is no undo step.")
                .on_disabled_hover_text(why.as_deref().unwrap_or_default());
            if finish.clicked() {
                answer = Answer::Finish;
            }
            if ui.button("Cancel").clicked() {
                answer = Answer::Cancel;
            }
            if let Some(why) = why.filter(|_| empty || made.part.is_ok()) {
                ui.weak(why);
            }
        });
        // a cell changed this frame has changed the text: `made` finds that out itself
        self.made = Some(made);
        answer
    }

    fn input_ui(&mut self, ui: &mut egui::Ui) {
        let label = ui.label("Pin table, paste it from a spreadsheet:");
        egui::ScrollArea::vertical()
            .id_salt("symwizard_text")
            .max_height(120.0)
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut self.text)
                        .hint_text(EXAMPLE)
                        .desired_rows(7)
                        .desired_width(f32::INFINITY),
                )
                .labelled_by(label.id)
                .on_hover_text(
                    "Columns without a header row: Number, Name, Type, Side, Group, Part. The last three can be empty.",
                );
            });
        ui.horizontal(|ui| {
            let l = ui.label("CSV file:");
            ui.add(
                egui::TextEdit::singleline(&mut self.csv)
                    .hint_text("path of a .csv file")
                    .desired_width(240.0),
            )
            .labelled_by(l.id);
            let on = !self.csv.trim().is_empty();
            if ui
                .add_enabled(on, egui::Button::new("Load CSV"))
                .on_hover_text("The file replaces the table above")
                .on_disabled_hover_text("Type the path of a file first")
                .clicked()
            {
                self.load_csv();
            }
        });
        ui.horizontal(|ui| {
            ui.label("Order:");
            egui::ComboBox::from_id_salt("symwizard_order")
                .selected_text(self.look.order.label())
                .show_ui(ui, |ui| {
                    for o in build::Order::ALL {
                        ui.selectable_value(&mut self.look.order, o, o.label());
                    }
                });
            ui.label("Pitch:");
            egui::ComboBox::from_id_salt("symwizard_pitch")
                .selected_text(format!("{} mil", self.look.pitch))
                .show_ui(ui, |ui| {
                    for p in build::PITCHES {
                        ui.selectable_value(&mut self.look.pitch, p, format!("{p} mil"));
                    }
                });
        });
        ui.checkbox(&mut self.look.group_gap, "Space between groups");
        ui.checkbox(&mut self.reading.part_per_group, "One part per group")
            .on_hover_text("Used when the table has no Part column filled in");
        ui.checkbox(
            &mut self.reading.bar_marks,
            "/CS, ~CS, !CS and CS# are negated",
        )
        .on_hover_text("The name gets a bar instead of the mark. ~{CS} always has one.");
    }

    fn preview_ui(&mut self, ui: &mut egui::Ui, made: &Made) {
        let (objects, parts) = match &made.part {
            Ok((o, n)) => (o.as_slice(), *n),
            Err(_) => (&[][..], 1),
        };
        self.shown = self.shown.clamp(1, parts);
        let name = |k: usize| format!("Part {}", tr_model::sch::part_suffix(k as i32));
        ui.horizontal(|ui| {
            let pins = made.pins.len();
            ui.strong(format!(
                "{}, {}",
                plural(pins, "pin"),
                plural(parts, "part")
            ));
            if parts > 1 {
                egui::ComboBox::from_id_salt("symwizard_part")
                    .selected_text(name(self.shown))
                    .show_ui(ui, |ui| {
                        for k in 1..=parts {
                            ui.selectable_value(&mut self.shown, k, name(k));
                        }
                    });
            }
        });
        let (resp, painter) = ui.allocate_painter(egui::vec2(420.0, 250.0), egui::Sense::hover());
        // the paper of a new sheet, on which the part will stand
        let paper = tr_render::sheet::color(16_317_695);
        painter.rect_filled(resp.rect, 0.0, paper);
        if objects.is_empty() {
            return;
        }
        let sheet = build::sheet(objects, self.shown);
        let boxes = sheet.objects.iter().skip(1).filter(|o| {
            // the parts that are not shown have boxes too
            o.owner_part <= 0 || o.owner_part == self.shown as i32
        });
        let all = boxes
            .map(|o| tr_render::pick::object_box(&sheet, o.id))
            .filter(|r| !r.is_empty())
            .reduce(|a, b| a.union(b));
        let mut view = tr_render::View::new(resp.rect);
        if let Some(b) = all {
            view.fit(b, 0.1);
        }
        tr_render::paint_sheet(&painter.with_clip_rect(resp.rect), &view, &sheet);
    }

    /// The rows as read, with the problem of each; a changed cell writes the text again.
    fn rows_ui(&mut self, ui: &mut egui::Ui, made: &Made) {
        let unknown: Vec<usize> = (0..made.table.rows.len())
            .filter(|i| table::type_code(made.table.rows[*i].get(Column::Type)).is_none())
            .collect();
        let mut changed: Option<Vec<Row>> = None;
        let whole = !made.table.incomplete;
        if !whole {
            ui.label("Correct the text of the table first. The list does not have all of its rows, so it cannot be changed.");
        }
        if !unknown.is_empty() {
            ui.horizontal(|ui| {
                if !whole {
                    ui.disable();
                }
                ui.label(format!(
                    "{} without a known type:",
                    plural(unknown.len(), "row")
                ));
                egui::ComboBox::from_id_salt("symwizard_fill")
                    .selected_text(TYPES[self.fill].0)
                    .show_ui(ui, |ui| {
                        for (i, (t, _)) in TYPES.iter().enumerate() {
                            ui.selectable_value(&mut self.fill, i, *t);
                        }
                    });
                if ui.button("Set Type").clicked() {
                    let mut rows = made.table.rows.clone();
                    for i in &unknown {
                        rows[*i].cells[Column::Type as usize] = TYPES[self.fill].0.into();
                    }
                    changed = Some(rows);
                }
            });
        }
        let widths = [70.0, 150.0, 120.0, 80.0, 110.0, 50.0];
        ui.horizontal(|ui| {
            cell(ui, 40.0, |ui| ui.strong("Line"));
            for (c, w) in Column::ALL.iter().zip(widths) {
                cell(ui, w, |ui| ui.strong(c.label()));
            }
            ui.strong("Problem");
        });
        let err = crate::theme::palette(ui.ctx()).err;
        egui::ScrollArea::vertical()
            .id_salt("symwizard_rows")
            .auto_shrink([false, true])
            .max_height(150.0)
            .show_rows(ui, ROW_HEIGHT, made.table.rows.len(), |ui, range| {
                for i in range {
                    let row = &made.table.rows[i];
                    ui.push_id(i, |ui| {
                        ui.horizontal(|ui| {
                            ui.set_height(ROW_HEIGHT);
                            if !whole {
                                ui.disable();
                            }
                            cell(ui, 40.0, |ui| ui.weak(row.line.to_string()));
                            for (c, w) in Column::ALL.iter().zip(widths) {
                                if let Some(new) = cell(ui, w, |ui| cell_ui(ui, row, *c, w)) {
                                    let mut rows = made.table.rows.clone();
                                    rows[i].cells[*c as usize] = new;
                                    changed = Some(rows);
                                }
                            }
                            if let Some(Err(why)) = made.pins.get(i) {
                                ui.colored_label(err, why);
                            }
                        });
                    });
                }
            });
        if let Some(rows) = changed.filter(|_| whole) {
            let t = Table {
                rows,
                ..Default::default()
            };
            self.text = t.to_text();
        }
    }
}

/// `add` in a cell `width` wide.
fn cell<R>(ui: &mut egui::Ui, width: f32, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let size = egui::vec2(width, ROW_HEIGHT);
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    ui.allocate_ui_with_layout(size, layout, |ui| {
        ui.set_min_width(width);
        add(ui)
    })
    .inner
}

/// One cell of the list: a choice for the type and the side, else a text. The new text when it changed.
fn cell_ui(ui: &mut egui::Ui, row: &Row, c: Column, width: f32) -> Option<String> {
    let mut text = row.get(c).to_string();
    let choices: &[&str] = match c {
        Column::Type => &TYPES.map(|t| t.0),
        Column::Side => &["", "Left", "Right", "Top", "Bottom"],
        _ => {
            let edit = egui::TextEdit::singleline(&mut text).desired_width(width - 8.0);
            return ui.add(edit).changed().then_some(text);
        }
    };
    // a word of the table in the wizard's own words
    let known = match c {
        Column::Type => table::type_code(&text)
            .and_then(|v| TYPES.iter().find(|t| t.1 == v))
            .map(|t| t.0),
        _ => table::side_of(&text).map(|s| choices[s as usize + 1]),
    };
    let shown = known.unwrap_or(&text).to_string();
    let mut new = None;
    egui::ComboBox::from_id_salt(c.label())
        .width(width - 8.0)
        .truncate()
        .selected_text(if shown.is_empty() && c == Column::Side {
            "By type"
        } else {
            &shown
        })
        .show_ui(ui, |ui| {
            for t in choices {
                let label = if t.is_empty() { "By type" } else { t };
                if ui.selectable_label(shown == *t, label).clicked() {
                    new = Some(t.to_string());
                }
            }
        });
    new
}

const NO_LIBRARY: &str = "Open a schematic library first";
const NOT_SAVED: &str = "Save the new library first";

impl crate::TracetiumApp {
    /// The library the wizard would write into: the open library or the one of the open component.
    fn symbol_wizard_library(&self) -> Result<String, &'static str> {
        let doc = self.active_doc.as_deref().ok_or(NO_LIBRARY)?;
        let lib = doc.split('|').next().unwrap_or(doc);
        if !lib.to_ascii_lowercase().ends_with(".schlib") {
            return Err(NO_LIBRARY);
        }
        match &self.project {
            Some(p) if p.is_new(lib) => Err(NOT_SAVED),
            Some(_) => Ok(lib.to_string()),
            None => Err(NO_LIBRARY),
        }
    }

    /// The Tools menu item.
    pub(crate) fn symbol_wizard_menu(&mut self, ui: &mut egui::Ui) {
        let lib = self.symbol_wizard_library();
        let b = ui
            .add_enabled(lib.is_ok(), egui::Button::new("Symbol Wizard…"))
            .on_hover_text("A new part of the library from a table of its pins")
            .on_disabled_hover_text(lib.as_ref().err().copied().unwrap_or_default());
        if b.clicked() {
            if let Ok(d) = lib {
                self.open_symbol_wizard(&d);
            }
            ui.close();
        }
    }

    /// Open the wizard for the library `doc`; one that is open for it already stays as it is.
    pub fn open_symbol_wizard(&mut self, doc: &str) {
        if self.symbol_wizard.as_ref().is_none_or(|w| w.doc != doc) {
            self.symbol_wizard = Some(SymWizard::new(doc));
        }
    }

    pub(crate) fn symbol_wizard_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.symbol_wizard.take() else {
            return;
        };
        let mut open = true;
        let mut answer = Answer::Keep;
        // Esc closes an open list before the window
        let list_open = egui::Popup::is_any_open(ui.ctx());
        let dlg = crate::dialog_window(ui.ctx(), format!("Symbol Wizard – {}", w.doc))
            .open(&mut open)
            .collapsible(false)
            .default_width(880.0)
            .show(ui.ctx(), |ui| answer = w.ui(ui));
        let mut esc = true;
        crate::esc_closes(ui.ctx(), &dlg, &mut esc);
        if !open || (!esc && !list_open) {
            answer = Answer::Cancel;
        }
        match (answer, self.project.as_mut()) {
            (Answer::Finish, Some(p)) => match w.finish(p) {
                Ok(m) => {
                    self.messages.push(m);
                    return;
                }
                Err(e) => w.error = Some(e),
            },
            (Answer::Cancel, _) | (_, None) => return,
            (Answer::Keep, _) => {}
        }
        self.symbol_wizard = Some(w);
    }
}
