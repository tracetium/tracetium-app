//! The Parameter Manager's window: filter, column form, the table, OK / Apply / Cancel. Only the cells in view are
//! laid out, so a project with thousands of parts scrolls like a small one; the heads and the designators stay in
//! view.

use super::{Ask, ColumnForm, ParamManager, SortBy};
use crate::theme::Palette;
use egui::{pos2, vec2, Rect, Sense, Ui, WidgetInfo, WidgetType};

/// Start width of a parameter's column.
pub(super) const PARAM_WIDTH: f32 = 120.0;
/// Start widths of Designator, Library Reference and Sheet.
pub(super) const HEAD_WIDTHS: [f32; 3] = [100.0, 140.0, 140.0];
const MIN_WIDTH: f32 = 40.0;
/// Width of the button that opens a column's menu.
const MENU_WIDTH: f32 = 22.0;

/// A column of the table with its place (points from the left edge of the table).
struct Shown {
    by: SortBy,
    title: String,
    x: f32,
    width: f32,
}

/// What a click in the table asks for; done after the table is drawn.
enum Act {
    Sort(SortBy),
    Rename(usize),
    Remove(usize, bool),
    Edit(usize, usize),
    /// Leave the open cell for the one this many (rows, columns) further.
    Move(i32, i32),
    Commit,
    Revert(usize, usize),
}

/// The text of a cell in one line.
fn one_line(t: &str) -> String {
    t.replace(['\r', '\n'], " ")
}

/// Text in a rectangle, cut at its edge.
fn text_in(ui: &Ui, clip: Rect, r: Rect, text: &str, color: egui::Color32, strike: bool) {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let p = ui
        .painter()
        .with_clip_rect(clip.intersect(r.shrink2(vec2(3.0, 0.0))));
    let at = pos2(r.left() + 4.0, r.center().y);
    let drawn = p.text(at, egui::Align2::LEFT_CENTER, text, font, color);
    if strike {
        p.hline(drawn.x_range(), r.center().y, egui::Stroke::new(1.0, color));
    }
}

impl ParamManager {
    pub(super) fn window_ui(&mut self, ui: &mut Ui, ask: &mut Ask) {
        let pal = crate::theme::palette(ui.ctx());
        if (self.editing.is_some() || egui::Popup::is_any_open(ui.ctx()))
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.leave_inner(ui.ctx()); // a native window sees the key here first
        }
        let view = self.view();
        ui.horizontal(|ui| {
            let label = ui.label("Filter");
            let r = ui
                .add(
                    egui::TextEdit::singleline(&mut self.filter)
                        .id(egui::Id::new("param_manager_filter"))
                        .desired_width(180.0),
                )
                .labelled_by(label.id)
                .on_hover_text("Shows the parts with this text in any column.");
            if r.changed() {
                self.commit();
                self.view = None;
            }
            let add = ui
                .add_enabled(
                    !self.rows.is_empty() && !self.kicad,
                    egui::Button::new("Add Column…"),
                )
                .on_hover_text("A new parameter for the parts of the project.")
                .on_disabled_hover_text(if self.kicad {
                    super::KICAD_FIELDS
                } else {
                    "The project has no parts yet."
                });
            if add.clicked() {
                self.commit();
                self.form = Some(ColumnForm {
                    rename: None,
                    name: String::new(),
                    value: String::new(),
                    start: true,
                });
            }
            ui.label(if view.len() == self.rows.len() {
                super::plural(view.len(), "part")
            } else {
                format!(
                    "{} of {}",
                    view.len(),
                    super::plural(self.rows.len(), "part")
                )
            });
        });
        self.form_ui(ui, &pal);
        for e in &self.errors {
            ui.colored_label(pal.err, format!("Not read: {e}"));
        }
        let foot = 2.0 * (ui.spacing().interact_size.y + ui.spacing().item_spacing.y) + 8.0;
        let height = (ui.available_height() - foot).max(120.0);
        if self.rows.is_empty() {
            ui.label("The schematic sheets of this project have no parts yet.");
            if ui
                .button("Open the First Sheet")
                .on_hover_text("Place › Part… puts a part on it.")
                .clicked()
            {
                ask.open_sheet = true;
            }
        } else {
            ui.allocate_ui(vec2(ui.available_width(), height), |ui| {
                self.table_ui(ui, &view, &pal, ask);
            });
        }
        ui.separator();
        self.foot_ui(ui, ask);
    }

    /// The result line and the buttons, or the question before waiting changes are dropped.
    fn foot_ui(&mut self, ui: &mut Ui, ask: &mut Ask) {
        if self.ask_discard {
            ui.label(format!("{}. Discard?", self.waiting_text()));
            ui.horizontal(|ui| {
                if ui.button("Discard Changes").clicked() {
                    ask.close = true;
                }
                if ui.button("Keep Editing").clicked() {
                    self.ask_discard = false;
                }
            });
            return;
        }
        ui.label(self.waiting_text());
        let form = self.form.is_some();
        let finish = "Finish or cancel the column name above first.";
        ui.horizontal(|ui| {
            let typed = self
                .editing
                .as_ref()
                .is_some_and(|e| self.cell(e.row, e.col).text.unwrap_or_default() != e.text);
            let some = self.pending() || typed;
            if ui
                .add_enabled(!form, egui::Button::new("OK"))
                .on_hover_text(
                    "Write the changes into the sheets (one undo step per sheet) and close.",
                )
                .on_disabled_hover_text(finish)
                .clicked()
            {
                ask.close = self.commit_to_close();
                ask.apply = ask.close && self.pending();
            }
            if ui
                .add_enabled(some && !form, egui::Button::new("Apply"))
                .on_hover_text("Write the changes into the sheets, one undo step per sheet.")
                .on_disabled_hover_text(if form { finish } else { "Nothing was changed." })
                .clicked()
            {
                ask.apply = true;
            }
            if ui
                .button("Cancel")
                .on_hover_text("Close; changes that were not applied are dropped.")
                .clicked()
            {
                ask.close = true;
            }
        });
    }

    /// Add Column… / Rename Column…: name (and value), with the reason a name cannot be taken.
    fn form_ui(&mut self, ui: &mut Ui, pal: &Palette) {
        let Some(mut f) = self.form.take() else {
            return;
        };
        let (mut done, mut cancel) = (false, false);
        let ok = self
            .column_name(f.rename, &f.name)
            .and_then(|n| self.storable(&n, &f.value));
        ui.horizontal(|ui| {
            let title = match f.rename {
                Some(c) => format!("New name of {}", self.columns[c].name),
                None => "Parameter name".to_string(),
            };
            let label = ui.label(title);
            let mut enter = false;
            let mut field = |ui: &mut Ui, text: &mut String, id: &str| {
                let r = ui.add(
                    egui::TextEdit::singleline(text)
                        .id(egui::Id::new(id))
                        .desired_width(140.0),
                );
                enter |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                r
            };
            let r = field(ui, &mut f.name, "param_manager_name").labelled_by(label.id);
            if std::mem::take(&mut f.start) {
                r.request_focus();
                select_all(ui, r.id, &f.name);
            }
            if f.rename.is_none() {
                let label = ui.label("Value for every part");
                field(ui, &mut f.value, "param_manager_value")
                    .labelled_by(label.id)
                    .on_hover_text("Leave it empty to fill in only the parts you choose.");
            }
            let name = if f.rename.is_some() { "Rename" } else { "Add" };
            let b = ui.add_enabled(ok.is_ok(), egui::Button::new(name));
            done = b.clicked() || (enter && ok.is_ok());
            cancel = ui.button("Cancel Column").clicked();
        });
        if let (Err(why), false) = (&ok, f.name.is_empty()) {
            ui.colored_label(pal.err, why.as_str());
        }
        if cancel {
            return;
        }
        if !done {
            self.form = Some(f);
            return;
        }
        match f.rename {
            Some(c) => {
                if let Err(e) = self.rename_column(c, &f.name) {
                    self.info = e;
                }
            }
            None => match self.add_column(&f.name, &f.value) {
                Ok(c) => {
                    self.filter.clear();
                    self.view = None;
                    let first = self.view().first().copied();
                    if let (Some(row), true) = (first, f.value.is_empty()) {
                        self.edit(row, c);
                    }
                }
                Err(e) => self.info = e,
            },
        }
    }

    /// The columns of the table from left to right.
    fn shown(&self) -> Vec<Shown> {
        let mut v = Vec::new();
        let mut x = 0.0;
        let heads = [
            (SortBy::Designator, "Designator"),
            (SortBy::LibRef, "Library Reference"),
            (SortBy::Sheet, "Sheet"),
        ];
        let heads = heads
            .into_iter()
            .zip(self.head_widths)
            .map(|((by, t), w)| (by, t.to_string(), w));
        let params = self
            .columns()
            .into_iter()
            .map(|(i, c)| (SortBy::Param(i), self.title(i), c.width));
        for (by, title, width) in heads.chain(params) {
            v.push(Shown {
                by,
                title,
                x,
                width,
            });
            x += width;
        }
        v
    }

    fn table_ui(&mut self, ui: &mut Ui, view: &[usize], pal: &Palette, ask: &mut Ask) {
        let row_h = ui.text_style_height(&egui::TextStyle::Body) + 8.0;
        let head_h = row_h + 4.0;
        let cols = self.shown();
        let width = cols.last().map_or(0.0, |c| c.x + c.width);
        let pinned = cols[0].width;
        let mut act: Option<Act> = None;
        if self.editing.is_some() {
            act = move_key(ui);
        }
        egui::ScrollArea::both()
            .id_salt("param_manager_table")
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, port| {
                ui.set_width(width);
                ui.set_height(head_h + row_h * view.len() as f32);
                let origin = ui.max_rect().min;
                let seen = Rect::from_min_size(origin + port.min.to_vec2(), port.size())
                    .intersect(ui.clip_rect());
                let body = Rect::from_min_max(pos2(seen.left(), seen.top() + head_h), seen.max);
                let cells = Rect::from_min_max(pos2(seen.left() + pinned, body.top()), body.max);
                let in_view = |c: &Shown| {
                    let x = origin.x + c.x;
                    x < seen.right() && x + c.width > seen.left() + pinned
                };
                let first = (port.min.y / row_h).floor().max(0.0) as usize;
                let last = ((port.max.y - head_h) / row_h).ceil().max(0.0) as usize + 1;
                self.scroll_to_open_cell(ui, view, &cols, origin, (row_h, head_h));
                for (at, &row) in view.iter().enumerate().take(last).skip(first) {
                    let y = origin.y + head_h + row_h * at as f32;
                    let line = Rect::from_min_size(pos2(seen.left(), y), vec2(seen.width(), row_h));
                    if at % 2 == 1 {
                        let p = ui.painter().with_clip_rect(body);
                        p.rect_filled(line, 0.0, ui.visuals().faint_bg_color);
                    }
                    for c in cols.iter().skip(1).filter(|c| in_view(c)) {
                        let x = origin.x + c.x;
                        let r = Rect::from_min_size(pos2(x, y), vec2(c.width, row_h));
                        self.cell_ui(ui, (cells, r), (row, c.by), pal, &mut act, ask);
                    }
                    let r = Rect::from_min_size(line.min, vec2(pinned, row_h));
                    self.cell_ui(ui, (body, r), (row, cols[0].by), pal, &mut act, ask);
                }
                let line = egui::Stroke::new(1.0, pal.ln2);
                ui.painter().vline(cells.left(), seen.y_range(), line);
                let heads = Rect::from_min_max(seen.min, pos2(seen.right(), body.top()));
                ui.painter().rect_filled(heads, 0.0, pal.bg2);
                let free = Rect::from_min_max(pos2(cells.left(), heads.top()), heads.max);
                for c in cols.iter().skip(1).filter(|c| in_view(c)) {
                    let r = Rect::from_min_size(
                        pos2(origin.x + c.x, heads.top()),
                        vec2(c.width, head_h),
                    );
                    self.head_ui(ui, (free, r), c, pal, &mut act);
                }
                let r = Rect::from_min_size(heads.min, vec2(pinned, head_h));
                self.head_ui(ui, (heads, r), &cols[0], pal, &mut act);
                ui.painter().hline(seen.x_range(), body.top(), line);
            });
        if let Some(a) = act {
            self.act(a, view, &cols);
        }
    }

    /// Bring the cell that was just opened for typing into view, clear of the heads and the designators.
    fn scroll_to_open_cell(
        &self,
        ui: &Ui,
        view: &[usize],
        cols: &[Shown],
        origin: egui::Pos2,
        (row_h, head_h): (f32, f32),
    ) {
        let Some(e) = self.editing.as_ref().filter(|e| e.start) else {
            return;
        };
        let at = view.iter().position(|r| *r == e.row);
        let col = cols.iter().find(|c| c.by == SortBy::Param(e.col));
        if let (Some(at), Some(c)) = (at, col) {
            let min = pos2(c.x - cols[0].width, row_h * at as f32);
            let max = pos2(c.x + c.width, head_h + row_h * (at + 1) as f32);
            let r = Rect::from_min_max(origin + min.to_vec2(), origin + max.to_vec2());
            ui.scroll_to_rect(r, None);
        }
    }

    /// One cell: `r` drawn inside `clip`.
    fn cell_ui(
        &mut self,
        ui: &mut Ui,
        (clip, r): (Rect, Rect),
        (row, by): (usize, SortBy),
        pal: &Palette,
        act: &mut Option<Act>,
        ask: &mut Ask,
    ) {
        let hit = r.intersect(clip);
        if !hit.is_positive() {
            return;
        }
        let des = self.rows[row].designator.clone();
        let col = match by {
            SortBy::Param(c) => c,
            _ => {
                let text = match by {
                    SortBy::Designator => des,
                    SortBy::LibRef => self.rows[row].lib_ref.clone(),
                    _ => crate::tab_name(self.row_doc(row)).to_string(),
                };
                text_in(ui, clip, r, &text, pal.tx, false);
                let resp =
                    ui.interact(hit, ui.id().with(("cell", row, by_key(by))), Sense::click());
                resp.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &text));
                if resp.double_clicked() {
                    ask.show = Some(row);
                }
                resp.context_menu(|ui| show_item(ui, row, ask));
                if by == SortBy::Sheet {
                    resp.on_hover_text(format!(
                        "{}\nA sheet placed several times has one set of parameters for all its channels.",
                        self.row_doc(row)
                    ));
                } else {
                    resp.on_hover_text(format!(
                        "{text} – double-click shows the part on its sheet"
                    ));
                }
                return;
            }
        };
        if self
            .editing
            .as_ref()
            .is_some_and(|e| (e.row, e.col) == (row, col))
        {
            self.field_ui(ui, clip, r, act);
            return;
        }
        let name = self.title(col);
        let removed = self.columns[col].removed;
        let c = self.cell(row, col);
        let shown = one_line(c.text.unwrap_or_default());
        let color = match (c.changed, c.read_only.is_some()) {
            (true, _) => pal.ac,
            (_, true) => pal.tx3,
            _ => pal.tx,
        };
        text_in(ui, clip, r, &shown, color, removed);
        let resp = ui.interact(hit, ui.id().with(("param", row, col)), Sense::click());
        if resp.hovered() && c.read_only.is_none() {
            let p = ui.painter().with_clip_rect(clip);
            let edge = egui::Stroke::new(1.0, pal.ln2);
            p.rect_stroke(r.shrink(1.0), 2.0, edge, egui::StrokeKind::Inside);
        }
        let value = if c.text.is_some() { &shown } else { "(none)" };
        resp.widget_info(|| {
            let label = format!("{des} {name}: {value}");
            WidgetInfo::labeled(WidgetType::Button, c.read_only.is_none(), label)
        });
        if resp.clicked() {
            *act = Some(if c.read_only.is_none() {
                Act::Edit(row, col)
            } else {
                Act::Commit
            });
        }
        let changed = c.changed;
        resp.context_menu(|ui| {
            let b = ui
                .add_enabled(changed, egui::Button::new("Revert Change"))
                .on_disabled_hover_text("The cell shows what the sheet has.");
            if b.clicked() {
                *act = Some(Act::Revert(row, col));
                ui.close();
            }
            show_item(ui, row, ask);
        });
        let mut hint = match (c.read_only, c.text) {
            (Some(why), _) => why.to_string(),
            (None, Some(_)) => shown.clone(),
            (None, None) if self.columns[col].footprint => {
                format!("{des} has no footprint – a name typed here gives it one")
            }
            (None, None) => format!("{des} has no parameter {name} – a value typed here adds it"),
        };
        if c.count > 1 {
            hint += &format!(
                "\n{des} has {} parameters {name}; this is the first",
                c.count
            );
        }
        if !hint.is_empty() {
            resp.on_hover_text(hint);
        }
    }

    /// The text field of the open cell.
    fn field_ui(&mut self, ui: &mut Ui, clip: Rect, r: Rect, act: &mut Option<Act>) {
        let Some(e) = self.editing.as_mut() else {
            return;
        };
        let id = egui::Id::new(("param_manager_cell", e.row, e.col));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink(1.0)));
        child.set_clip_rect(clip.intersect(ui.clip_rect()));
        let field = egui::TextEdit::singleline(&mut e.text)
            .id(id)
            .lock_focus(true)
            .margin(egui::Margin::symmetric(3, 1))
            .desired_width(r.width() - 8.0)
            .show(&mut child)
            .response
            .response;
        if std::mem::take(&mut e.start) {
            field.request_focus();
            select_all(ui, id, &e.text);
        } else if field.lost_focus() && act.is_none() {
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            *act = Some(if enter { Act::Move(1, 0) } else { Act::Commit });
        }
    }

    /// One column head: click = sort, its menu, its right edge = width.
    fn head_ui(
        &mut self,
        ui: &mut Ui,
        (clip, r): (Rect, Rect),
        c: &Shown,
        pal: &Palette,
        act: &mut Option<Act>,
    ) {
        let hit = r.intersect(clip);
        if !hit.is_positive() {
            return;
        }
        let param = match c.by {
            SortBy::Param(i) if !self.columns[i].fixed() => Some(i),
            _ => None,
        };
        let id = ui.id().with(("head", by_key(c.by)));
        let removed = param.is_some_and(|i| self.columns[i].removed);
        let renamed = param.is_some_and(|i| self.columns[i].renamed());
        let mark = match self.sort {
            (by, desc) if by == c.by => ["  ⏶", "  ⏷"][usize::from(desc)],
            _ => "",
        };
        let color = match (removed, renamed) {
            (true, _) => pal.tx3,
            (_, true) => pal.ac,
            _ => pal.tx,
        };
        let room = if param.is_some() { MENU_WIDTH } else { 0.0 };
        let title = Rect::from_min_max(r.min, pos2(r.right() - room, r.bottom()));
        text_in(
            ui,
            clip,
            title,
            &format!("{}{mark}", c.title),
            color,
            removed,
        );
        let resp = ui.interact(hit, id, Sense::click());
        resp.widget_info(|| {
            WidgetInfo::labeled(WidgetType::Button, true, format!("Column {}", c.title))
        });
        if resp.clicked() {
            *act = Some(Act::Sort(c.by));
        }
        if let Some(i) = param {
            let menu = (i, removed, !self.kicad);
            resp.context_menu(|ui| column_menu(ui, menu, act));
            let at = Rect::from_min_max(pos2(r.right() - MENU_WIDTH - 3.0, r.top() + 2.0), r.max);
            if clip.contains_rect(at.shrink(3.0)) {
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at));
                let b = child
                    .menu_button("…", |ui| column_menu(ui, menu, act))
                    .response;
                b.widget_info(|| {
                    let label = format!("Column menu {}", c.title);
                    WidgetInfo::labeled(WidgetType::Button, true, label)
                });
                b.on_hover_text("Rename or remove this column");
            }
        }
        let was = param
            .filter(|_| renamed)
            .and_then(|i| self.columns[i].in_sheets.clone());
        resp.on_hover_text(match was {
            Some(n) => format!("{} – {n} on the sheets until OK or Apply", c.title),
            None => format!("{} – click to sort", c.title),
        });
        // the grip of the right edge
        let edge = Rect::from_min_max(
            pos2(r.right() - 3.0, r.top()),
            pos2(r.right() + 3.0, r.bottom()),
        );
        let edge = edge.intersect(clip);
        if edge.is_positive() {
            ui.painter()
                .vline(r.right(), r.y_range(), egui::Stroke::new(1.0, pal.ln2));
            let grip = ui
                .interact(edge, id.with("grip"), Sense::drag())
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            let w = (c.width + grip.drag_delta().x).max(MIN_WIDTH);
            match c.by {
                SortBy::Designator => self.head_widths[0] = w,
                SortBy::LibRef => self.head_widths[1] = w,
                SortBy::Sheet => self.head_widths[2] = w,
                SortBy::Param(i) => self.columns[i].width = w,
            }
        }
    }

    fn act(&mut self, a: Act, view: &[usize], cols: &[Shown]) {
        match a {
            Act::Sort(by) => {
                self.commit();
                self.sort = (by, self.sort == (by, false));
                self.view = None;
            }
            Act::Rename(i) => {
                self.commit();
                self.form = Some(ColumnForm {
                    rename: Some(i),
                    name: self.columns[i].name.clone(),
                    value: String::new(),
                    start: true,
                });
            }
            Act::Remove(i, remove) => {
                self.commit();
                self.form = None;
                self.remove_column(i, remove);
            }
            Act::Edit(row, col) => self.edit(row, col),
            Act::Commit => self.commit(),
            Act::Revert(row, col) => {
                self.commit();
                let r = &self.rows[row];
                self.values.remove(&(r.doc, r.part, col));
            }
            Act::Move(down, right) => {
                let Some((row, col)) = self.editing.as_ref().map(|e| (e.row, e.col)) else {
                    return;
                };
                self.commit();
                let step = |len: usize, at: Option<usize>, by: i32| {
                    let k = at?.checked_add_signed(isize::try_from(by).ok()?)?;
                    (k < len).then_some(k)
                };
                let params: Vec<usize> = cols
                    .iter()
                    .filter_map(|c| match c.by {
                        SortBy::Param(i) => Some(i),
                        _ => None,
                    })
                    .collect();
                // the next cell in this direction that can be edited
                let mut at = view.iter().position(|r| *r == row);
                let mut to = params.iter().position(|c| *c == col);
                loop {
                    at = step(view.len(), at, down);
                    to = step(params.len(), to, right);
                    let (Some(a), Some(t)) = (at, to) else {
                        return;
                    };
                    if self.cell(view[a], params[t]).read_only.is_none() {
                        self.edit(view[a], params[t]);
                        return;
                    }
                }
            }
        }
    }
}

/// Tab / Shift+Tab / Up / Down in the open cell.
fn move_key(ui: &Ui) -> Option<Act> {
    use egui::{Key, Modifiers};
    let keys = [
        (Modifiers::SHIFT, Key::Tab, (0, -1)),
        (Modifiers::NONE, Key::Tab, (0, 1)),
        (Modifiers::NONE, Key::ArrowDown, (1, 0)),
        (Modifiers::NONE, Key::ArrowUp, (-1, 0)),
    ];
    keys.into_iter()
        .find(|(m, k, _)| ui.input_mut(|i| i.consume_key(*m, *k)))
        .map(|(_, _, (down, right))| Act::Move(down, right))
}

/// Tells the columns apart in widget ids.
fn by_key(by: SortBy) -> usize {
    match by {
        SortBy::Designator => 0,
        SortBy::LibRef => 1,
        SortBy::Sheet => 2,
        SortBy::Param(i) => 3 + i,
    }
}

fn show_item(ui: &mut Ui, row: usize, ask: &mut Ask) {
    if ui.button("Show on Sheet").clicked() {
        ask.show = Some(row);
        ui.close();
    }
}

/// Select the whole text of a field, so that typing replaces it.
fn select_all(ui: &Ui, id: egui::Id, text: &str) {
    let mut state = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
    let all = egui::text::CCursorRange::two(
        egui::text::CCursor::new(0),
        egui::text::CCursor::new(text.chars().count()),
    );
    state.cursor.set_char_range(Some(all));
    state.store(ui.ctx(), id);
}

/// The menu of a parameter's column; `edit` = the sheets can save another name or the removal.
fn column_menu(ui: &mut Ui, (col, removed, edit): (usize, bool, bool), act: &mut Option<Act>) {
    let b = ui
        .add_enabled(edit && !removed, egui::Button::new("Rename Column…"))
        .on_hover_text(
            "Renames the parameter on every part of the project, also on parts the filter hides.",
        )
        .on_disabled_hover_text(if edit {
            "The column is being removed."
        } else {
            super::KICAD_FIELDS
        });
    if b.clicked() {
        *act = Some(Act::Rename(col));
        ui.close();
    }
    let (name, what) = if removed {
        ("Restore Column", "Keeps the parameter.")
    } else {
        (
            "Remove Column",
            "Removes the parameter from every part of the project, also from parts the filter hides.",
        )
    };
    let b = ui
        .add_enabled(edit, egui::Button::new(name))
        .on_hover_text(what)
        .on_disabled_hover_text(super::KICAD_FIELDS);
    if b.clicked() {
        *act = Some(Act::Remove(col, !removed));
        ui.close();
    }
}
