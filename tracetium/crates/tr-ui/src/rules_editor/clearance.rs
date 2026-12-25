//! The clearance form of the rules editor: Minimum Clearance and the values per pair of object kinds (Clearance) or per
//! object kind and board edge (Board Outline Clearance).

use super::*;

/// A cell of the shown matrix: row and column.
type Cell = (usize, usize);

/// The matrix of a clearance rule type.
struct Matrix {
    rows: &'static [&'static str],
    row_names: &'static [&'static str],
    columns: &'static [&'static str],
    column_names: &'static [&'static str],
    /// Rows and columns are the same kinds: only the half up to the diagonal is there.
    half: bool,
}

impl Matrix {
    fn of(ty: &RuleType) -> Matrix {
        let (kinds, names) = (&rf::CLEARANCE_KINDS[..], &rf::CLEARANCE_KIND_NAMES[..]);
        if *ty == RuleType::Clearance {
            return Matrix {
                rows: kinds,
                row_names: names,
                columns: kinds,
                column_names: names,
                half: true,
            };
        }
        // every kind but the hole
        let n = kinds.len() - 1;
        Matrix {
            rows: &kinds[..n],
            row_names: &names[..n],
            columns: &rf::EDGE_KINDS,
            column_names: &rf::EDGE_KIND_NAMES,
            half: false,
        }
    }

    fn cells(&self) -> impl Iterator<Item = Cell> + '_ {
        let row = |r| (0..self.width(r)).map(move |c| (r, c));
        (0..self.rows.len()).flat_map(row)
    }

    /// The number of cells in a row.
    fn width(&self, row: usize) -> usize {
        if self.half {
            row + 1
        } else {
            self.columns.len()
        }
    }

    /// The two kinds of a cell in the order of the file.
    fn pair(&self, (row, col): Cell) -> (&'static str, &'static str) {
        if self.half {
            (self.columns[col], self.rows[row])
        } else {
            (self.rows[row], self.columns[col])
        }
    }

    /// The value of every pair when they are all the same, also of pairs only the file knows.
    fn single(&self, raw: &[(String, String)]) -> Option<Coord> {
        let stored = rf::clearance_cells(raw);
        let shown = self.cells().map(|c| {
            let (a, b) = self.pair(c);
            rf::clearance_cell(raw, a, b)
        });
        let mut all = shown.chain(stored.iter().map(|c| c.2));
        let first = all.next()?;
        all.all(|v| v == first).then_some(first)
    }
}

impl RulesEditor {
    /// Minimum Clearance of the clearance form (Clearance, Board Outline Clearance): every pair takes the value, also
    /// the pairs with a value of their own and those that are 0 (measured in RefEDA for both rule types).
    pub fn commit_clearance(&mut self, key: u32, gap: Coord) -> bool {
        self.edit(key, |raw| {
            let cleared = rf::clear_clearance_cells(raw);
            rf::set_clearance_generic(raw, gap) || cleared
        })
    }

    /// Give the `cells` of the matrix the value `gap`. All of them at once are the minimum clearance (measured).
    fn commit_cells(&mut self, key: u32, m: &Matrix, cells: &BTreeSet<Cell>, gap: Coord) {
        if m.cells().all(|c| cells.contains(&c)) {
            self.commit_clearance(key, gap);
            return;
        }
        self.edit(key, |raw| {
            let mut changed = false;
            for c in m.cells().filter(|c| cells.contains(c)) {
                let (a, b) = m.pair(c);
                changed |= rf::set_clearance_cell(raw, a, b, gap);
            }
            changed
        });
    }

    pub(super) fn clearance_ui(&mut self, ui: &mut egui::Ui, key: u32) {
        let Some(r) = self.rule(key) else {
            return;
        };
        let (ty, raw) = (r.ty.clone(), r.raw.clone());
        let edges = ty != RuleType::Clearance;
        let matrix = Matrix::of(&ty);
        let generic = rf::clearance_generic(&raw);
        let stored = rf::clearance_cells(&raw);
        let mil = self.mil;
        egui::Grid::new(("rule_clear", key))
            .num_columns(2)
            .show(ui, |ui| {
                if let Some(ns) = get(&raw, "NETSCOPE").filter(|_| !edges) {
                    ui.label("Applies to");
                    let list: Vec<String> = NET_SCOPES.iter().map(|s| s.to_string()).collect();
                    if let Some(v) = pick(ui, ("rule_netscope", key), "Net scope", ns, &list) {
                        self.set_param(key, "NETSCOPE", &v);
                    }
                    ui.end_row();
                }
                ui.label("Minimum Clearance");
                // no single value while pairs differ: "N/A", and a value typed over it is every pair's
                let one = matrix.single(&raw);
                let field = "Minimum Clearance";
                if let Some(v) = length_or_na_field(ui, ("rule_gap", key), field, one, mil) {
                    self.commit_clearance(key, v);
                }
                if one.is_none() {
                    ui.weak(match edges {
                        true => "A value typed here is set for every object kind and edge.",
                        false => "A value typed here is set for every pair of object kinds.",
                    });
                }
                ui.end_row();
            });
        if get(&raw, "OBJECTCLEARANCES").is_none() {
            return;
        }
        if edges {
            ui.weak("0 = objects of this kind are not checked against this edge.");
        } else {
            self.advanced_ui(ui, stored.len());
            if !self.advanced {
                for (a, b, g) in &stored {
                    ui.weak(format!("{a} – {b}: {}", fmt_len(*g, mil)));
                }
                return;
            }
        }
        self.matrix_ui(ui, key, &matrix, &raw, generic);
        self.cell_value_ui(ui, key, &matrix);
        ui.weak("Bold = the pair has its own value in the file.");
        if self.reveal_matrix {
            // Advanced was just chosen: bring the matrix and its value field into view
            ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
            self.reveal_matrix = false;
        }
    }

    /// Simple or Advanced, and how many pairs have a value of their own.
    fn advanced_ui(&mut self, ui: &mut egui::Ui, stored: usize) {
        ui.horizontal(|ui| {
            if ui.selectable_label(!self.advanced, "Simple").clicked() {
                self.advanced = false;
            }
            if ui.selectable_label(self.advanced, "Advanced").clicked() {
                self.advanced = true;
                self.reveal_matrix = true;
            }
            ui.weak(match stored {
                0 => "every pair of object kinds uses the minimum clearance".to_string(),
                n => format!("{n} object pairs differ from the minimum clearance"),
            });
        });
    }

    fn matrix_ui(
        &mut self,
        ui: &mut egui::Ui,
        key: u32,
        m: &Matrix,
        raw: &[(String, String)],
        generic: Coord,
    ) {
        let mut click: Option<Cell> = None;
        // the row or column clicked, `true` = a column
        let mut header: Option<(usize, bool)> = None;
        let mods = ui.input(|i| i.modifiers);
        let title = |ui: &mut egui::Ui, word: &str, name: &str| {
            let r = ui.add(egui::Button::new(name).frame(false));
            labeled(&r, egui::WidgetType::Button, &format!("{word} {name}"));
            r.on_hover_text(match (m.half, word) {
                (true, _) => "Click: every pair with this object kind",
                (_, "Row") => "Click: this object kind against every edge",
                _ => "Click: every object kind against this edge",
            })
            .clicked()
        };
        egui::Grid::new(("rule_matrix", key))
            .num_columns(m.columns.len() + 1)
            .striped(true)
            .show(ui, |ui| {
                ui.label("");
                for (c, name) in m.column_names.iter().enumerate() {
                    if title(ui, "Column", name) {
                        header = Some((c, true));
                    }
                }
                ui.end_row();
                for (row, name) in m.row_names.iter().enumerate() {
                    if title(ui, "Row", name) {
                        header = Some((row, false));
                    }
                    for col in 0..m.width(row) {
                        let (a, b) = m.pair((row, col));
                        let v = rf::clearance_cell(raw, a, b);
                        let mut t = egui::RichText::new(
                            fmt_len(v, self.mil).replace(" mm", "").replace(" mil", ""),
                        );
                        if v != generic {
                            t = t.strong();
                        }
                        let sel = self.cells.contains(&(row, col));
                        let r = ui.selectable_label(sel, t);
                        let l = format!("Cell {name} {}", m.column_names[col]);
                        let kind = egui::WidgetType::SelectableLabel;
                        r.widget_info(|| egui::WidgetInfo::selected(kind, true, sel, &l));
                        if r.clicked() {
                            click = Some((row, col));
                        }
                    }
                    ui.end_row();
                }
            });
        if let Some((k, column)) = header {
            let on = |(r, c): &Cell| match (m.half, column) {
                (true, _) => *r == k || *c == k,
                (false, true) => *c == k,
                (false, false) => *r == k,
            };
            if !mods.command {
                self.cells.clear();
            }
            self.cells.extend(m.cells().filter(on));
            self.cell_anchor = None;
        }
        if let Some(cell) = click {
            self.click_cell(m, cell, mods);
        }
        // Ctrl+A: every cell (while no text field has the keyboard)
        if !ui.ctx().egui_wants_keyboard_input()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::A))
        {
            self.cells = m.cells().collect();
        }
    }

    /// A click selects one cell, with Ctrl it adds or takes one, with Shift it selects the block from the last one.
    fn click_cell(&mut self, m: &Matrix, (row, col): Cell, mods: egui::Modifiers) {
        if let (true, Some((ar, ac))) = (mods.shift, self.cell_anchor) {
            let (rows, cols) = (ar.min(row)..=ar.max(row), ac.min(col)..=ac.max(col));
            let block = |(r, c): &Cell| rows.contains(r) && cols.contains(c);
            self.cells = m.cells().filter(block).collect();
            return;
        }
        if !mods.command {
            self.cells = BTreeSet::from([(row, col)]);
        } else if !self.cells.remove(&(row, col)) {
            self.cells.insert((row, col));
        }
        self.cell_anchor = Some((row, col));
    }

    /// The value for the selected cells.
    fn cell_value_ui(&mut self, ui: &mut egui::Ui, key: u32, m: &Matrix) {
        ui.horizontal(|ui| {
            let count = self.cells.len();
            ui.label(format!("Clearance for the {count} selected cells"));
            let unit = if self.mil {
                tr_model::units::UNITS_PER_MIL
            } else {
                tr_model::units::UNITS_PER_MM
            };
            let r = ui.add_enabled(
                count > 0,
                egui::TextEdit::singleline(&mut self.cell_text)
                    .id(egui::Id::new("rules_editor_cells"))
                    .desired_width(90.0),
            );
            let label = "Clearance for the selected cells";
            labeled(&r, egui::WidgetType::TextEdit, label);
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let value = rule_length(&self.cell_text, unit);
            let set = ui
                .add_enabled(count > 0 && value.is_some(), egui::Button::new("Set"))
                .on_hover_text(
                    "Enter in the field does the same; a value equal to the minimum clearance removes the pair's own \
                     value",
                )
                .clicked();
            if let Some(v) = value.filter(|_| (enter || set) && count > 0) {
                let cells = self.cells.clone();
                self.commit_cells(key, m, &cells, v);
                self.cell_text.clear();
            }
        });
    }
}
