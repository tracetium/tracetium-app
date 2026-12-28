//! The window of [`super`]: buttons for the variants, the table, the selected cell, OK / Apply / Cancel.

use super::{list, Fit, Form, VariantsWindow, ALTERNATE, COMMENT, LEFT_OUT, TITLE};
use crate::theme::Palette;
use egui::{vec2, Button, Label, RichText, TextEdit, Ui};

const PART_WIDTH: f32 = 90.0;
const COMMENT_WIDTH: f32 = 150.0;
const VARIANT_WIDTH: f32 = 140.0;
/// Height of the panel under the table.
const DETAIL_HEIGHT: f32 = 170.0;

/// What a click in the table asks for.
enum Act {
    Select(String, usize),
    Fit(String, usize, bool),
    Head(usize),
    Copy(usize),
    Rename(usize),
    Remove(usize),
}

/// What the buttons ask for.
#[derive(Default)]
struct Ask {
    apply: bool,
    close: bool,
    undo: bool,
    reload: bool,
}

impl VariantsWindow {
    fn window_ui(&mut self, ui: &mut Ui, undo: Option<bool>, ask: &mut Ask) {
        let pal = crate::theme::palette(ui.ctx());
        self.variant_buttons(ui);
        self.form_ui(ui, &pal);
        ui.horizontal(|ui| {
            let l = ui.label("Filter");
            ui.add(
                TextEdit::singleline(&mut self.filter)
                    .id(egui::Id::new("variants_filter"))
                    .desired_width(180.0),
            )
            .labelled_by(l.id)
            .on_hover_text("Shows the parts with this text in the designator or the comment.");
            ui.checkbox(&mut self.only_differences, "Only differences")
                .on_hover_text(
                "Shows the parts that at least one variant does not fit as the schematic has them.",
            );
        });
        for e in &self.errors {
            ui.colored_label(pal.err, format!("Not read: {e}"));
        }
        let gone = list(&self.missing());
        if !gone.is_empty() {
            let mut remove = false;
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    pal.wrn,
                    format!("Not in the schematic, but named by a variant: {gone}"),
                );
                remove = ui
                    .button("Remove From Variants")
                    .on_hover_text("Takes the rows of these parts out of every variant.")
                    .clicked();
            });
            if remove && self.commit() {
                self.forget_missing();
            }
        }
        if self.stale {
            ui.horizontal(|ui| {
                ui.colored_label(
                    pal.wrn,
                    "The project file was changed by something else. These changes cannot be applied to it.",
                );
                ask.reload |= ui.button("Drop Them and Read Again").clicked();
            });
        }
        let foot = 3.0 * (ui.spacing().interact_size.y + ui.spacing().item_spacing.y) + 12.0;
        let height = (ui.available_height() - foot - DETAIL_HEIGHT).max(120.0);
        ui.allocate_ui(vec2(ui.available_width(), height), |ui| {
            ui.set_min_height(height);
            self.table_ui(ui, &pal);
        });
        ui.separator();
        ui.allocate_ui(vec2(ui.available_width(), DETAIL_HEIGHT), |ui| {
            ui.set_min_height(DETAIL_HEIGHT);
            self.detail_ui(ui);
        });
        ui.separator();
        self.foot_ui(ui, &pal, undo, ask);
    }

    /// Add, Copy, Rename, Remove. The last three work on the variant of the selected cell or column head.
    fn variant_buttons(&mut self, ui: &mut Ui) {
        let v = self.current_variant();
        let name = |v: usize| self.variants[v].name.clone();
        let mut form = None;
        let mut remove = None;
        ui.horizontal(|ui| {
            if ui
                .button("Add Variant…")
                .on_hover_text("A new variant that fits every part.")
                .clicked()
            {
                form = Some((Form::Add, String::new()));
            }
            let mut on = |label: &str, hint: &str| {
                ui.add_enabled(v.is_some(), Button::new(label))
                    .on_hover_text(hint)
                    .on_disabled_hover_text("Click the head of the variant's column first.")
                    .clicked()
            };
            if on(
                "Copy Variant…",
                "A new variant with the same parts and values.",
            ) {
                form = v.map(|v| (Form::Copy(v), format!("{} copy", name(v))));
            }
            if on("Rename Variant…", "Give the variant another name.") {
                form = v.map(|v| (Form::Rename(v), name(v)));
            }
            if on("Remove Variant", "Takes the variant out of the project.") {
                remove = v;
            }
            if let Some(v) = v {
                ui.weak(format!("Variant: {}", name(v)));
            }
        });
        self.start(form, remove);
    }

    /// Open the name form or remove a variant – after the value being typed was taken over.
    fn start(&mut self, form: Option<(Form, String)>, remove: Option<usize>) {
        if (form.is_some() || remove.is_some()) && !self.commit() {
            return;
        }
        if let Some((f, text)) = form {
            self.problem = None;
            self.form = Some((f, text, true));
        }
        if let Some(v) = remove {
            self.form = None;
            self.remove(v);
        }
    }

    fn form_ui(&mut self, ui: &mut Ui, pal: &Palette) {
        let Some((form, mut name, mut start)) = self.form.take() else {
            return;
        };
        let index = match form {
            Form::Rename(v) => Some(v),
            _ => None,
        };
        let bad = tr_io_refeda::project_variants::check_name(&self.text, index, &name).err();
        let (mut done, mut cancel) = (false, false);
        ui.horizontal(|ui| {
            let l = ui.label("Name of the variant");
            let r = ui
                .add(
                    TextEdit::singleline(&mut name)
                        .id(egui::Id::new("variants_name"))
                        .desired_width(220.0),
                )
                .labelled_by(l.id);
            if std::mem::take(&mut start) {
                r.request_focus();
            }
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let what = match form {
                Form::Add => "Add",
                Form::Copy(_) => "Copy",
                Form::Rename(_) => "Rename",
            };
            let b = ui.add_enabled(bad.is_none(), Button::new(what));
            done = bad.is_none() && (b.clicked() || enter);
            cancel = ui.button("Cancel Name").clicked();
            if let Some(e) = bad.as_ref().filter(|_| !name.trim().is_empty()) {
                ui.colored_label(pal.err, e);
            }
        });
        if done {
            match form {
                Form::Add => self.add(&name),
                Form::Copy(v) => self.copy(v, &name),
                Form::Rename(v) => self.rename(v, &name),
            };
        } else if !cancel {
            self.form = Some((form, name, start));
        }
    }

    /// The table. Only the rows in view are laid out.
    fn table_ui(&mut self, ui: &mut Ui, pal: &Palette) {
        if self.variants.is_empty() {
            ui.label("The project has no variants yet: every output fits every part.");
        }
        if self.parts.is_empty() {
            ui.label("The schematic has no parts with a designator yet.");
        }
        let rows = self.shown();
        let h = ui.spacing().interact_size.y;
        let mut pick: Option<Act> = None;
        egui::ScrollArea::horizontal()
            .id_salt("variants_columns")
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let head = |ui: &mut Ui, w: f32, t: &str| {
                        let l = Label::new(RichText::new(t).strong()).truncate();
                        ui.allocate_ui_with_layout(
                            vec2(w, h),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_min_width(w);
                                ui.add(l);
                            },
                        );
                    };
                    head(ui, PART_WIDTH, "Designator");
                    head(ui, COMMENT_WIDTH, "Comment");
                    for v in 0..self.variants.len() {
                        self.head_ui(ui, v, h, &mut pick);
                    }
                });
                egui::ScrollArea::vertical()
                    .id_salt("variants_rows")
                    .auto_shrink([false, false])
                    .show_rows(ui, h, rows.len(), |ui, range| {
                        for &i in &rows[range] {
                            self.row_ui(ui, i, h, pal, &mut pick);
                        }
                    });
            });
        match pick {
            // a click elsewhere leaves the name form open for the variant it was opened for
            Some(Act::Select(des, v)) => {
                self.select(&des, v);
            }
            Some(Act::Fit(des, v, on)) => {
                if self.select(&des, v) {
                    self.set_fitted(v, &des, on);
                }
            }
            Some(Act::Head(v)) => {
                self.choose_variant(v);
            }
            Some(Act::Copy(v)) => {
                let name = format!("{} copy", self.variants[v].name);
                self.start(Some((Form::Copy(v), name)), None);
            }
            Some(Act::Rename(v)) => {
                let name = self.variants[v].name.clone();
                self.start(Some((Form::Rename(v), name)), None);
            }
            Some(Act::Remove(v)) => self.start(None, Some(v)),
            None => {}
        }
    }

    /// The head of a variant column: a click makes it the variant of Copy / Rename / Remove; right-click offers them.
    fn head_ui(&self, ui: &mut Ui, v: usize, h: f32, pick: &mut Option<Act>) {
        let name = &self.variants[v].name;
        let on = self.column == Some(v);
        let b = Button::selectable(on, RichText::new(name).strong()).truncate();
        let r = ui.add_sized([VARIANT_WIDTH, h], b);
        r.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::Button,
                true,
                on,
                format!("Variant {name}"),
            )
        });
        let r = r.on_hover_text(format!(
            "Variant {name}\nClick: Copy, Rename and Remove work on it. Right-click: its commands."
        ));
        if r.clicked() {
            *pick = Some(Act::Head(v));
        }
        r.context_menu(|ui| variant_menu(ui, v, pick));
    }

    fn row_ui(&self, ui: &mut Ui, i: usize, h: f32, pal: &Palette, pick: &mut Option<Act>) {
        let p = &self.parts[i];
        ui.horizontal(|ui| {
            let cell = |ui: &mut Ui, w: f32, t: RichText| {
                ui.allocate_ui_with_layout(
                    vec2(w, h),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_width(w);
                        ui.add(Label::new(t).truncate());
                    },
                );
            };
            let plain = RichText::new(&p.designator);
            cell(
                ui,
                PART_WIDTH,
                if p.missing {
                    plain.color(pal.wrn)
                } else {
                    plain
                },
            );
            match p.missing {
                true => cell(
                    ui,
                    COMMENT_WIDTH,
                    RichText::new("not in the schematic").color(pal.wrn),
                ),
                false => cell(ui, COMMENT_WIDTH, RichText::new(&p.comment)),
            }
            for v in 0..self.variants.len() {
                let text = self.cell(v, &p.designator);
                let on = self
                    .selected
                    .as_ref()
                    .is_some_and(|(d, s)| *d == p.designator && *s == v);
                let rich = match self.fit(v, &p.designator) {
                    Fit::Fitted if self.values(v, &p.designator).is_none() => {
                        RichText::new(&text).weak()
                    }
                    Fit::NotFitted => RichText::new(&text).color(pal.err),
                    _ => RichText::new(&text),
                };
                let r = ui.add_sized(
                    [VARIANT_WIDTH, h],
                    Button::selectable(on, rich).truncate().right_text(""),
                );
                let label = format!("{} in {}: {text}", p.designator, self.variants[v].name);
                r.widget_info(|| {
                    egui::WidgetInfo::selected(egui::WidgetType::Button, true, on, &label)
                });
                let r = r.on_hover_text(format!(
                    "{label}\nDouble-click: fit the part or leave it out."
                ));
                let fit = self.fit(v, &p.designator);
                if r.double_clicked() && !p.missing && !matches!(fit, Fit::Alternate(_)) {
                    *pick = Some(Act::Fit(p.designator.clone(), v, fit == Fit::NotFitted));
                } else if r.clicked() {
                    *pick = Some(Act::Select(p.designator.clone(), v));
                }
                r.context_menu(|ui| {
                    let why = match fit {
                        Fit::Alternate(_) => Some(ALTERNATE),
                        _ if p.missing => Some("The part is not in the schematic any more."),
                        _ => None,
                    };
                    let des = &p.designator;
                    for (label, on) in [("Fitted", true), ("Not Fitted", false)] {
                        let now = (fit == Fit::NotFitted) != on;
                        let b = ui
                            .add_enabled(why.is_none() && !now, Button::new(label))
                            .on_disabled_hover_text(why.unwrap_or("It is so already."));
                        if b.clicked() {
                            *pick = Some(Act::Fit(des.clone(), v, on));
                            ui.close();
                        }
                    }
                    ui.separator();
                    variant_menu(ui, v, pick);
                });
            }
        });
    }

    /// The selected cell: fitted or not, and the parameter values.
    fn detail_ui(&mut self, ui: &mut Ui) {
        let Some((des, v)) = self.selected.clone() else {
            ui.weak(
                "Click a cell to fit a part, leave it out or change its values in that variant.",
            );
            return;
        };
        let Some(part) = self.parts.iter().find(|p| p.designator == des).cloned() else {
            return;
        };
        let fit = self.fit(v, &des);
        let alternate = matches!(fit, Fit::Alternate(_));
        let fixed = alternate || part.missing;
        ui.horizontal(|ui| {
            ui.strong(format!("{des} in {}", self.variants[v].name));
            let out = fit == Fit::NotFitted;
            let why = if alternate {
                ALTERNATE
            } else {
                "The part is not in the schematic any more."
            };
            let on = ui
                .add_enabled(!fixed, egui::RadioButton::new(fit == Fit::Fitted, "Fitted"))
                .on_disabled_hover_text(why);
            let off = ui
                .add_enabled(!fixed, egui::RadioButton::new(out, "Not Fitted"))
                .on_disabled_hover_text(why);
            if ((on.clicked() && out) || (off.clicked() && !out)) && self.commit() {
                self.set_fitted(v, &des, out);
            }
            if fixed {
                ui.weak(why);
            } else if out && self.values(v, &des).is_some() {
                ui.weak(LEFT_OUT);
            }
        });
        let mut names: Vec<String> = vec![COMMENT.into()];
        names.extend(part.params.iter().map(|(n, _)| n.clone()));
        for n in self.values(v, &des).into_iter().flat_map(|m| m.keys()) {
            if !names.iter().any(|x| x == n) {
                names.push(n.clone());
            }
        }
        egui::ScrollArea::vertical()
            .id_salt("variants_values")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Grid::new("variants_values_grid")
                    .num_columns(4)
                    .show(ui, |ui| {
                        ui.weak("Parameter");
                        ui.weak("In the schematic");
                        ui.weak("In this variant");
                        ui.end_row();
                        for n in &names {
                            self.value_row(ui, v, &des, n, fixed || fit == Fit::NotFitted);
                            ui.end_row();
                        }
                    });
            });
    }

    fn value_row(&mut self, ui: &mut Ui, v: usize, des: &str, name: &str, fixed: bool) {
        let l = ui.label(name);
        let schematic = self.schematic_value(des, name).map(str::to_string);
        match &schematic {
            Some(t) => ui.add(Label::new(t).truncate()),
            None => ui
                .weak("–")
                .on_hover_text("The part does not have this parameter in the schematic."),
        };
        let own = self.values(v, des).and_then(|m| m.get(name)).cloned();
        let mut text = match &self.typing {
            Some((n, t)) if n == name => t.clone(),
            _ => own.clone().or(schematic).unwrap_or_default(),
        };
        let r = ui
            .add_enabled(
                !fixed,
                TextEdit::singleline(&mut text)
                    .id(egui::Id::new(("variants_value", des, v, name)))
                    .desired_width(260.0),
            )
            .labelled_by(l.id);
        if r.changed() {
            self.typing = Some((name.to_string(), text));
        }
        if r.lost_focus() && self.typing.as_ref().is_some_and(|(n, _)| n == name) {
            self.commit();
        }
        if own.is_some() && !fixed {
            let b = ui
                .button("Use the Schematic's")
                .on_hover_text("Takes the variant's own value away.");
            if b.clicked() {
                self.typing = None;
                self.give_value(v, des, name, None);
            }
        }
    }

    fn foot_ui(&mut self, ui: &mut Ui, pal: &Palette, undo: Option<bool>, ask: &mut Ask) {
        if self.ask_discard {
            ui.label("The changes of the variants are not applied. Discard them?");
            ui.horizontal(|ui| {
                ask.close = ui.button("Discard Changes").clicked();
                if ui.button("Keep Editing").clicked() {
                    self.ask_discard = false;
                }
            });
            return;
        }
        let some = self.pending() || self.typing.is_some();
        match &self.problem {
            Some(e) => ui.colored_label(pal.err, format!("Not done: {e}")),
            None if some => ui.label("Waiting for OK or Apply."),
            None => ui.label(&self.info),
        };
        ui.horizontal(|ui| {
            let ok = ui
                .button("OK")
                .on_hover_text("Write the variants into the project file and close.");
            if ok.clicked() {
                ask.apply = true;
                ask.close = true;
            }
            let apply = ui
                .add_enabled(some, Button::new("Apply"))
                .on_hover_text("Write the variants into the project file.")
                .on_disabled_hover_text("Nothing was changed.");
            ask.apply |= apply.clicked();
            let label = match undo {
                Some(true) => "Redo Last Apply",
                _ => "Undo Last Apply",
            };
            let why = if some {
                "Apply or cancel the waiting changes first."
            } else {
                "Nothing was applied yet."
            };
            ask.undo = ui
                .add_enabled(undo.is_some() && !some, Button::new(label))
                .on_hover_text("Puts the project file back as it was.")
                .on_disabled_hover_text(why)
                .clicked();
            if ui
                .button("Cancel")
                .on_hover_text("Close; changes that were not applied are dropped.")
                .clicked()
            {
                ask.close = true;
            }
        });
    }
}

impl crate::TracetiumApp {
    /// The Project Variants window.
    pub(crate) fn variants_window_ui(&mut self, ui: &mut Ui) {
        self.refresh_left_out();
        let Some(mut w) = self.variants_window.take() else {
            return;
        };
        if self.schematic_docs().is_empty() {
            return;
        }
        let Some(p) = self.project.as_mut() else {
            return;
        };
        w.refresh(p);
        let inner = w.form.is_some();
        let undo = self.variants_undo.as_ref().map(|u| u.undone);
        let mut ask = Ask::default();
        let mut open = true;
        let dlg = crate::dialog_window(ui.ctx(), TITLE)
            .open(&mut open)
            .collapsible(false)
            .default_width(860.0)
            .default_height(560.0)
            .default_pos(egui::pos2(150.0, 90.0))
            .show(ui.ctx(), |ui| w.window_ui(ui, undo, &mut ask));
        let mut esc = true;
        crate::esc_closes(ui.ctx(), &dlg, &mut esc);
        if !esc && inner {
            w.form = None;
        } else if !open || !esc {
            if !w.commit() || w.pending() {
                w.ask_discard = true;
            } else {
                ask.close = true;
            }
        }
        if ask.reload {
            if let Err(e) = w.read() {
                w.problem = Some(e);
            }
        }
        self.variants_window = Some(w);
        let done = !ask.apply || self.apply_variants();
        if ask.undo {
            self.undo_variants();
        }
        if ask.close && done {
            self.variants_window = None;
        }
    }
}

/// Copy, Rename and Remove of variant `v` in a right-click menu.
fn variant_menu(ui: &mut Ui, v: usize, pick: &mut Option<Act>) {
    type Make = fn(usize) -> Act;
    let items: [(&str, Make); 3] = [
        ("Copy Variant…", Act::Copy),
        ("Rename Variant…", Act::Rename),
        ("Remove Variant", Act::Remove),
    ];
    for (label, act) in items {
        if ui.button(label).clicked() {
            *pick = Some(act(v));
            ui.close();
        }
    }
}
