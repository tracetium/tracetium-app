//! Tools › Annotation › Number Schematic Sheets (QUEUE Q-073, P-schematic-0022 / 0159 … 0162): the Sheet Numbering
//! For Project window – one row per schematic document of the project with its `SheetNumber`, `DocumentNumber` and
//! `SheetTotal` parameters (the sheet's own parameters, as the corpus stores them). The two number columns are edited
//! in place; Auto Sheet Number / Auto Document Number number the sheets through the sheet-symbol hierarchy depth first
//! or breadth first; Update Sheet Count writes the number of schematic sheets into every SheetTotal. The project option
//! Automatic Sheet Numbering (`AutoSheetNumbering` of the PrjPcb `[Design]` section) numbers the sheets in project
//! order instead (then the two buttons are off). OK writes the changed values: ONE undo step per sheet ("Number
//! Schematic Sheets"); nothing is saved by itself.
//!
//! UNVERIFIED (no oracle lane): the order of the children of a sheet (here: the sheet symbols in file order), and what
//! RefEDA's automatic numbering writes beyond SheetNumber / SheetTotal in project order.

use std::collections::{BTreeSet, HashMap};

/// Hierarchy walk of Auto Sheet Number / Auto Document Number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumScheme {
    DepthFirst,
    BreadthFirst,
}

impl NumScheme {
    pub const ALL: [NumScheme; 2] = [NumScheme::DepthFirst, NumScheme::BreadthFirst];
    pub fn name(self) -> &'static str {
        match self {
            NumScheme::DepthFirst => "Sheets Hierarchical Structure - Depth First",
            NumScheme::BreadthFirst => "Sheets Hierarchical Structure - Breadth First",
        }
    }
}

/// The documents in hierarchy order: from every top sheet (project order) its children in the order of their sheet
/// symbols – depth first or breadth first; documents the walk does not reach follow in project order.
pub fn hierarchy_order(
    docs: &[String],
    top: &[String],
    children: &HashMap<String, Vec<String>>,
    scheme: NumScheme,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    match scheme {
        NumScheme::DepthFirst => {
            fn walk(
                d: &str,
                children: &HashMap<String, Vec<String>>,
                seen: &mut BTreeSet<String>,
                out: &mut Vec<String>,
            ) {
                if !seen.insert(d.to_string()) {
                    return;
                }
                out.push(d.to_string());
                for c in children.get(d).into_iter().flatten() {
                    walk(c, children, seen, out);
                }
            }
            for t in top {
                walk(t, children, &mut seen, &mut out);
            }
        }
        NumScheme::BreadthFirst => {
            let mut queue: std::collections::VecDeque<String> = top.iter().cloned().collect();
            while let Some(d) = queue.pop_front() {
                if !seen.insert(d.clone()) {
                    continue;
                }
                out.push(d.clone());
                queue.extend(children.get(&d).into_iter().flatten().cloned());
            }
        }
    }
    for d in docs {
        if !seen.contains(d) {
            seen.insert(d.clone());
            out.push(d.clone());
        }
    }
    out
}

/// One row of the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetNumRow {
    pub doc: String,
    pub sheet_number: String,
    pub document_number: String,
    pub sheet_total: String,
    /// The values as they are in the sheet: (SheetNumber, DocumentNumber, SheetTotal).
    pub original: (String, String, String),
}

impl SheetNumRow {
    pub fn changed(&self) -> bool {
        (&self.sheet_number, &self.document_number, &self.sheet_total)
            != (&self.original.0, &self.original.1, &self.original.2)
    }
}

/// State of the open Sheet Numbering For Project window.
#[derive(Debug, Clone)]
pub struct SheetNumDialog {
    /// Project order.
    pub rows: Vec<SheetNumRow>,
    pub top: Vec<String>,
    pub children: HashMap<String, Vec<String>>,
    /// Automatic Sheet Numbering (project option) and its value in the project file.
    pub auto: bool,
    pub auto_original: bool,
}

impl SheetNumDialog {
    fn docs(&self) -> Vec<String> {
        self.rows.iter().map(|r| r.doc.clone()).collect()
    }
    /// Auto Sheet Number: SheetNumber 1, 2, … in hierarchy order.
    pub fn auto_sheet_number(&mut self, scheme: NumScheme) {
        let order = hierarchy_order(&self.docs(), &self.top, &self.children, scheme);
        for r in self.rows.iter_mut() {
            if let Some(k) = order.iter().position(|d| *d == r.doc) {
                r.sheet_number = (k + 1).to_string();
            }
        }
    }
    /// Auto Document Number: DocumentNumber 1, 2, … in hierarchy order.
    pub fn auto_document_number(&mut self, scheme: NumScheme) {
        let order = hierarchy_order(&self.docs(), &self.top, &self.children, scheme);
        for r in self.rows.iter_mut() {
            if let Some(k) = order.iter().position(|d| *d == r.doc) {
                r.document_number = (k + 1).to_string();
            }
        }
    }
    /// Update Sheet Count: every SheetTotal = the number of schematic sheets of the project.
    pub fn update_sheet_count(&mut self) {
        let n = self.rows.len().to_string();
        for r in self.rows.iter_mut() {
            r.sheet_total = n.clone();
        }
    }
    /// Automatic Sheet Numbering: SheetNumber in project order and SheetTotal (what OK writes while it is on).
    pub fn apply_automatic(&mut self) {
        let n = self.rows.len().to_string();
        for (k, r) in self.rows.iter_mut().enumerate() {
            r.sheet_number = (k + 1).to_string();
            r.sheet_total = n.clone();
        }
    }
    /// Rows whose values differ from the sheets.
    pub fn pending(&self) -> usize {
        self.rows.iter().filter(|r| r.changed()).count()
    }
}

impl crate::TracetiumApp {
    /// Tools › Annotation › Number Schematic Sheets….
    pub fn open_sheet_numbering(&mut self) {
        let docs = self.schematic_docs();
        if docs.is_empty() {
            return;
        }
        let auto = self
            .annotate_project_text()
            .map(|t| {
                tr_io_refeda::project::section_keys(&t, "Design")
                    .iter()
                    .any(|(k, v)| k.eq_ignore_ascii_case("AutoSheetNumbering") && v.trim() == "1")
            })
            .unwrap_or(false);
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let (top, children) = p.hierarchy();
        let mut rows = Vec::new();
        for d in &docs {
            let get = |sheet: &tr_model::sch::Sheet, n: &str| {
                tr_io_refeda::schdoc::sheet_parameter(sheet, n)
                    .map(|(_, v)| v)
                    .unwrap_or_default()
            };
            let (a, b, c) = match p.load(d) {
                Ok(sh) => (
                    get(sh, "SheetNumber"),
                    get(sh, "DocumentNumber"),
                    get(sh, "SheetTotal"),
                ),
                Err(_) => Default::default(),
            };
            rows.push(SheetNumRow {
                doc: d.clone(),
                sheet_number: a.clone(),
                document_number: b.clone(),
                sheet_total: c.clone(),
                original: (a, b, c),
            });
        }
        self.sheet_numbering = Some(SheetNumDialog {
            rows,
            top,
            children,
            auto,
            auto_original: auto,
        });
    }

    /// `w` over the sheets as they are now: what the user changed in the window stays, everything else is read again. An
    /// undo or Don't Save behind the open window must not come back with OK (Q-460).
    pub(crate) fn sheet_numbering_reread(&mut self, w: SheetNumDialog) -> SheetNumDialog {
        self.sheet_numbering = None;
        self.open_sheet_numbering();
        let Some(mut now) = self.sheet_numbering.take() else {
            return w;
        };
        if w.auto != w.auto_original {
            now.auto = w.auto;
        }
        for r in now.rows.iter_mut() {
            let Some(was) = w.rows.iter().find(|x| x.doc == r.doc) else {
                continue;
            };
            for (cell, typed, original) in [
                (&mut r.sheet_number, &was.sheet_number, &was.original.0),
                (
                    &mut r.document_number,
                    &was.document_number,
                    &was.original.1,
                ),
                (&mut r.sheet_total, &was.sheet_total, &was.original.2),
            ] {
                if typed != original {
                    cell.clone_from(typed);
                }
            }
        }
        now
    }

    /// OK of the window: the changed values go into the sheets (one undo step per sheet), the project option into the
    /// project file. Returns the number of sheets changed.
    pub fn sheet_numbering_apply(&mut self, mut w: SheetNumDialog) -> usize {
        w = self.sheet_numbering_reread(w);
        if w.auto {
            w.apply_automatic();
        }
        let mut changed = Vec::new();
        if let Some(p) = self.project.as_mut() {
            for r in w.rows.iter().filter(|r| r.changed()) {
                let Some(ed) = p.editor(&r.doc) else {
                    continue;
                };
                let mut edit = Vec::new();
                let mut add = Vec::new();
                for (name, v) in [
                    ("SheetNumber", &r.sheet_number),
                    ("DocumentNumber", &r.document_number),
                    ("SheetTotal", &r.sheet_total),
                ] {
                    match tr_io_refeda::schdoc::sheet_parameter(&ed.sheet, name) {
                        Some((id, old)) if old != *v => {
                            if let Some(o) = ed.sheet.get(id) {
                                let mut n = o.clone();
                                n.text = v.clone();
                                n.props.set("Text", v.clone());
                                edit.push(n);
                            }
                        }
                        Some(_) => {}
                        None if !v.is_empty() => {
                            add.push(tr_io_refeda::schdoc::new::sheet_parameter(name, v));
                        }
                        None => {}
                    }
                }
                if !edit.is_empty() || !add.is_empty() {
                    ed.change_and_add(edit, add, "Number Schematic Sheets");
                    changed.push(crate::tab_name(&r.doc).to_string());
                }
            }
        }
        if w.auto != w.auto_original {
            if let Some(f) = self.project.as_ref().map(|p| p.file.clone()) {
                if self.annotate_project_text().is_some() {
                    let v = if w.auto { "1" } else { "0" }.to_string();
                    if let Err(e) = tr_io_refeda::project::rewrite_project_file(&f, |t| {
                        Ok(tr_io_refeda::project::edit_section(
                            t,
                            "Design",
                            &|_| false,
                            &[("AutoSheetNumbering".to_string(), v)],
                        ))
                    }) {
                        self.messages.push(format!(
                            "[Warning] Number Schematic Sheets: the project option was not stored – {e}"
                        ));
                    }
                }
            }
        }
        self.messages.push(if changed.is_empty() {
            "Number Schematic Sheets: nothing to change".to_string()
        } else {
            format!(
                "Number Schematic Sheets: {} sheets changed ({})",
                changed.len(),
                changed.join(", ")
            )
        });
        changed.len()
    }

    /// The Sheet Numbering For Project window.
    pub(crate) fn sheet_numbering_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.sheet_numbering.take() else {
            return;
        };
        if self.project.is_none() {
            return;
        }
        let mut open = true;
        let mut ok = false;
        let mut cancel = false;
        // a cell had the keyboard when the frame began: its Enter ends the edit, it is not OK (Q-108)
        let typing = ui.ctx().egui_wants_keyboard_input();
        let dlg = crate::dialog_window(ui.ctx(), "Sheet Numbering For Project")
            .open(&mut open)
            .collapsible(false)
            .default_width(720.0)
            .default_pos(egui::pos2(160.0, 120.0))
            .show(ui.ctx(), |ui| {
                ui.checkbox(&mut w.auto, "Automatic Sheet Numbering (Project Option)")
                    .on_hover_text(
                        "On: OK numbers the sheets in project order and writes the sheet count (the Auto buttons are off)",
                    );
                egui::ScrollArea::vertical()
                    .id_salt("sheetnum_rows")
                    .max_height(360.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        egui::Grid::new("sheetnum_grid")
                            .striped(true)
                            .num_columns(4)
                            .show(ui, |ui| {
                                for h in ["Document Name", "SheetNumber", "DocumentNumber", "SheetTotal"] {
                                    ui.strong(h);
                                }
                                ui.end_row();
                                let auto = w.auto;
                                for (i, r) in w.rows.iter_mut().enumerate() {
                                    ui.label(crate::tab_name(&r.doc));
                                    let mark = |ui: &mut egui::Ui, resp: &egui::Response, on: bool| {
                                        if on {
                                            // modified cell: a small blue triangle in its top right corner
                                            let q = resp.rect.right_top();
                                            ui.painter().add(egui::Shape::convex_polygon(
                                                vec![q, q + egui::vec2(-7.0, 0.0), q + egui::vec2(0.0, 7.0)],
                                                crate::theme::palette(ui.ctx()).inf,
                                                egui::Stroke::NONE,
                                            ));
                                        }
                                    };
                                    let a = ui.add_enabled(
                                        !auto,
                                        egui::TextEdit::singleline(&mut r.sheet_number)
                                            .id(egui::Id::new(("sheetnum_num", i)))
                                            .desired_width(90.0),
                                    );
                                    mark(ui, &a, r.sheet_number != r.original.0);
                                    let b = ui.add(
                                        egui::TextEdit::singleline(&mut r.document_number)
                                            .id(egui::Id::new(("sheetnum_doc", i)))
                                            .desired_width(110.0),
                                    );
                                    mark(ui, &b, r.document_number != r.original.1);
                                    let c = ui.label(if r.sheet_total.is_empty() {
                                        "–".to_string()
                                    } else {
                                        r.sheet_total.clone()
                                    });
                                    mark(ui, &c, r.sheet_total != r.original.2);
                                    ui.end_row();
                                }
                            });
                    });
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(!w.auto, |ui| {
                        ui.menu_button("Auto Sheet Number", |ui| {
                            for s in NumScheme::ALL {
                                if ui.button(s.name()).clicked() {
                                    w.auto_sheet_number(s);
                                    ui.close();
                                }
                            }
                        });
                    });
                    ui.menu_button("Auto Document Number", |ui| {
                        for s in NumScheme::ALL {
                            if ui.button(s.name()).clicked() {
                                w.auto_document_number(s);
                                ui.close();
                            }
                        }
                    });
                    if ui
                        .add_enabled(!w.auto, egui::Button::new("Update Sheet Count"))
                        .on_hover_text("Every SheetTotal = the number of schematic sheets of the project")
                        .clicked()
                    {
                        w.update_sheet_count();
                    }
                });
                ui.label(format!("{} sheets will change", w.pending()));
                ui.horizontal(|ui| {
                    if ui.button("OK").clicked() {
                        ok = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
                // Enter = OK, the default button, unless a number cell is being edited (UX baseline, QUEUE Q-108)
                if !typing
                    && !ui.ctx().egui_wants_keyboard_input()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    ok = true;
                }
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if ok {
            self.sheet_numbering_apply(w);
        } else if open && !cancel {
            self.sheet_numbering = Some(w);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn depth_and_breadth_first() {
        // Top → A, B; A → A1; B → B1; Loose is in no hierarchy
        let docs = s(&["Loose", "B1", "A1", "B", "A", "Top"]);
        let mut ch = HashMap::new();
        ch.insert("Top".to_string(), s(&["A", "B"]));
        ch.insert("A".to_string(), s(&["A1"]));
        ch.insert("B".to_string(), s(&["B1"]));
        let top = s(&["Loose", "Top"]);
        assert_eq!(
            hierarchy_order(&docs, &top, &ch, NumScheme::DepthFirst),
            s(&["Loose", "Top", "A", "A1", "B", "B1"])
        );
        assert_eq!(
            hierarchy_order(&docs, &top, &ch, NumScheme::BreadthFirst),
            s(&["Loose", "Top", "A", "B", "A1", "B1"])
        );
        // a cycle / an unreachable document never loops and never gets lost
        ch.insert("B1".to_string(), s(&["Top"]));
        assert_eq!(
            hierarchy_order(&docs, &s(&["Top"]), &ch, NumScheme::DepthFirst),
            s(&["Top", "A", "A1", "B", "B1", "Loose"])
        );
    }

    #[test]
    fn auto_numbers_and_sheet_count() {
        let row = |d: &str| SheetNumRow {
            doc: d.into(),
            sheet_number: String::new(),
            document_number: "X".into(),
            sheet_total: String::new(),
            original: (String::new(), "X".into(), String::new()),
        };
        let mut ch = HashMap::new();
        ch.insert("Top".to_string(), s(&["A", "B"]));
        let mut w = SheetNumDialog {
            rows: vec![row("B"), row("Top"), row("A")],
            top: s(&["Top"]),
            children: ch,
            auto: false,
            auto_original: false,
        };
        assert_eq!(w.pending(), 0);
        w.auto_sheet_number(NumScheme::DepthFirst);
        let nums: Vec<&str> = w.rows.iter().map(|r| r.sheet_number.as_str()).collect();
        assert_eq!(nums, ["3", "1", "2"]);
        w.auto_document_number(NumScheme::BreadthFirst);
        let docs: Vec<&str> = w.rows.iter().map(|r| r.document_number.as_str()).collect();
        assert_eq!(docs, ["3", "1", "2"]);
        w.update_sheet_count();
        assert!(w.rows.iter().all(|r| r.sheet_total == "3"));
        assert_eq!(w.pending(), 3);
        w.apply_automatic();
        let nums: Vec<&str> = w.rows.iter().map(|r| r.sheet_number.as_str()).collect();
        assert_eq!(nums, ["1", "2", "3"], "project order");
    }
}
