//! The menu items of the two commands and the window that asks for the sheet.

use super::{count, Connections, NOT_IN_KICAD, SHEET_FROM_SYMBOL, SYMBOL_FROM_SHEET};
use tr_model::sch::{SchId, SchKind, Sheet};

/// One sheet of the project in the window.
#[derive(Debug, Clone, PartialEq)]
struct Row {
    doc: String,
    /// What a symbol of the sheet would hold, or why there can be none.
    state: Result<String, String>,
}

/// State of the open window: which sheet of the project gets a symbol.
#[derive(Debug, Clone, PartialEq)]
pub struct SheetChoice {
    /// The sheet the symbol goes to.
    pub parent: String,
    rows: Vec<Row>,
    chosen: Option<usize>,
}

/// The sheet symbol among the one selected object and its owner.
pub(crate) fn symbol_of(sheet: &Sheet, selected: &[SchId]) -> Option<SchId> {
    let [id] = selected else {
        return None;
    };
    let o = sheet.get(*id)?;
    let owner = o.owner.and_then(|w| sheet.get(w));
    [Some(o), owner]
        .into_iter()
        .flatten()
        .find(|o| o.kind == SchKind::SheetSymbol)
        .map(|o| o.id)
}

/// The right-click item of a sheet symbol (or of one of its entries or texts).
pub(crate) fn symbol_menu_item(
    ui: &mut egui::Ui,
    doc: &str,
    sheet: &Sheet,
    selected: &[SchId],
) -> Option<crate::Action> {
    let symbol = symbol_of(sheet, selected)?;
    let on = crate::kicad::kicad_ext(doc).is_none();
    let clicked = ui
        .add_enabled(on, egui::Button::new(SHEET_FROM_SYMBOL))
        .on_hover_text("Adds a new sheet with a port for every entry of this sheet symbol")
        .on_disabled_hover_text(NOT_IN_KICAD)
        .clicked();
    if !clicked {
        return None;
    }
    ui.close();
    Some(crate::Action::SheetFromSymbol(doc.to_string(), symbol))
}

impl crate::TracetiumApp {
    /// The two items of the Design menu.
    pub(crate) fn sheet_from_menu_items(&mut self, ui: &mut egui::Ui) {
        let why = self.sheet_from_refusal();
        let mut item = |label: String, hover: &str| {
            ui.add_enabled(why.is_none(), egui::Button::new(label))
                .on_hover_text(hover)
                .on_disabled_hover_text(why.as_deref().unwrap_or_default())
                .clicked()
        };
        let symbol = item(
            format!("{SYMBOL_FROM_SHEET}…"),
            "Places a sheet symbol for another sheet of the project, with an entry for every port of that sheet",
        );
        let sheet = item(
            SHEET_FROM_SYMBOL.to_string(),
            "Adds a new sheet with a port for every entry of the selected sheet symbol, or of the one you click next",
        );
        if symbol {
            self.open_symbol_from_sheet();
        }
        if sheet {
            self.start_sheet_from_symbol();
        }
        if symbol || sheet {
            ui.close();
        }
    }

    /// Create Sheet From Sheet Symbol of the Design menu: the selected symbol, else the next clicked one.
    pub fn start_sheet_from_symbol(&mut self) {
        if let Some(why) = self.sheet_from_refusal() {
            self.messages.push(format!("{SHEET_FROM_SYMBOL}: {why}"));
            return;
        }
        let picked = self.active_doc.clone().and_then(|d| {
            let p = self.project.as_ref()?;
            let ed = p.sheets.get(&d)?.as_ref().ok()?;
            let symbol = symbol_of(&ed.sheet, p.selection.get(&d)?)?;
            Some((d, symbol))
        });
        match picked {
            Some((d, symbol)) => self.sheet_from_symbol_command(&d, symbol),
            None => {
                self.start_pick(crate::PickCmd::SheetFromSymbol);
            }
        }
    }

    /// Open the window of Create Sheet Symbol From Sheet for the sheet in front.
    pub fn open_symbol_from_sheet(&mut self) {
        if let Some(why) = self.sheet_from_refusal() {
            self.messages.push(format!("{SYMBOL_FROM_SHEET}: {why}"));
            return;
        }
        let Some(parent) = self.active_doc.clone() else {
            return;
        };
        let docs = self.schematic_docs();
        let mut rows = Vec::new();
        for doc in docs.into_iter().filter(|d| *d != parent) {
            let state = match self.symbol_from_sheet_refusal(&parent, &doc) {
                Some(why) => Err(why),
                None => {
                    let sheets = self.project.as_ref().map(|p| &p.sheets);
                    match sheets.and_then(|s| s.get(&doc)) {
                        Some(Ok(ed)) => {
                            let found = Connections::of_sheet(&ed.sheet);
                            let mut t = count(found.keys.len(), "port", "ports");
                            if found.harness > 0 {
                                t.push_str(&format!(
                                    ", {} left out",
                                    count(found.harness, "harness port", "harness ports")
                                ));
                            }
                            Ok(t)
                        }
                        _ => Err("The sheet cannot be read".into()),
                    }
                }
            };
            rows.push(Row { doc, state });
        }
        let chosen = rows.iter().position(|r| r.state.is_ok());
        self.tool = None;
        self.sheet_choice = Some(SheetChoice {
            parent,
            rows,
            chosen,
        });
    }

    /// The window, while it is open.
    pub(crate) fn sheet_choice_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.sheet_choice.take() else {
            return;
        };
        let mut open = true;
        let mut cancel = false;
        let mut ok = false;
        let dlg = crate::prompt_window(ui.ctx(), SYMBOL_FROM_SHEET)
            .open(&mut open)
            .collapsible(false)
            .default_width(420.0)
            .show(ui.ctx(), |ui| {
                if w.rows.is_empty() {
                    ui.label(
                        "The project has no other sheet: Project › Add New to Project adds one",
                    );
                } else {
                    ui.label(format!(
                        "The sheet symbol for this sheet goes to {}:",
                        crate::tab_name(&w.parent)
                    ));
                    egui::ScrollArea::vertical()
                        .max_height(320.0)
                        .show(ui, |ui| {
                            for (i, r) in w.rows.iter().enumerate() {
                                let why = r.state.as_ref().err().cloned().unwrap_or_default();
                                ui.horizontal(|ui| {
                                    let row = ui
                                        .add_enabled(
                                            r.state.is_ok(),
                                            egui::Button::selectable(
                                                w.chosen == Some(i),
                                                crate::tab_name(&r.doc),
                                            ),
                                        )
                                        .on_hover_text(&r.doc)
                                        .on_disabled_hover_text(why);
                                    ui.weak(match &r.state {
                                        Ok(t) => t,
                                        Err(_) => "not possible",
                                    });
                                    if row.clicked() {
                                        w.chosen = Some(i);
                                    }
                                    ok |= row.double_clicked();
                                });
                            }
                        });
                }
                ui.separator();
                ui.horizontal(|ui| {
                    let place = egui::Button::new("Place Symbol");
                    ok |= ui
                        .add_enabled(w.chosen.is_some(), place)
                        .on_hover_text("The next click on the sheet places it (Enter)")
                        .on_disabled_hover_text("Choose a sheet first")
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        ok |= w.chosen.is_some() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if cancel || !open {
            return;
        }
        let picked = w.chosen.and_then(|i| w.rows.get(i));
        if let (true, Some(row)) = (ok, picked) {
            if let Err(why) = self.start_symbol_from_sheet(&w.parent, &row.doc) {
                self.messages.push(format!("{SYMBOL_FROM_SHEET}: {why}"));
            }
            return;
        }
        self.sheet_choice = Some(w);
    }
}
