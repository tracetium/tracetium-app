//! Tools › Up/Down Hierarchy and Ctrl + double-click on a sheet (QUEUE Q-481): from a sheet symbol to its child sheet,
//! from a sheet entry to the port of that name on the child sheet, and from a port back to the sheet entry above.
//!
//! As measured in the reference tool (Q-481): the tool stays on until Esc or a right-click, so a click on each level
//! walks through several of them; the target comes to the middle, everything else is dimmed and nothing is selected; a
//! sheet opened by the body of its symbol is shown whole; the case of a name and the I/O type do not matter; without a
//! partner the sheet stays and the clicked object is shown. Our own choices: Messages says what is missing (the
//! reference tool says nothing), and the list of the sheets above goes there at once. Nothing here edits a document.
use crate::{toast, Action, Tab, Tool, TracetiumApp};
use tr_model::sch::{SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Coord, Point, Rect};

pub const NAME: &str = "Up/Down Hierarchy";

/// What the status bar says while the tool waits for a click.
pub const HINT: &str =
    "Up/Down Hierarchy · click a sheet symbol or a sheet entry to go down, a port to go up · Esc finish";

/// Title of the list of the sheets above.
const CHOOSE: &str = "Go up to";

/// The list of the sheets above a port, for a sheet that several sheet symbols use.
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    /// The sheet of the port.
    pub doc: String,
    /// Screen position of the click (where the list opens).
    pub at: egui::Pos2,
    rows: Vec<Above>,
}

/// A sheet symbol that uses a sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Above {
    doc: String,
    /// The sheet entries with the name of the port.
    entries: Vec<SchId>,
    /// `Top.SchDoc – Amplifier`.
    text: String,
}

/// The text of the first child of `kind` of a sheet symbol.
fn text_of(sheet: &Sheet, symbol: SchId, kind: SchKind) -> &str {
    let mut texts = sheet.children(symbol).filter(|o| o.kind == kind);
    texts.next().map_or("", |o| o.text.trim())
}

/// The file the sheet symbol `symbol` names.
pub fn child_file(sheet: &Sheet, symbol: SchId) -> &str {
    text_of(sheet, symbol, SchKind::SheetFileName)
}

/// The name of a sheet entry or a port; the port that an entry `Repeat(NAME)` repeats.
fn net_name(o: &SchObject) -> &str {
    tr_conn::repeated_entry(&o.name).unwrap_or(&o.name)
}

/// Do a port and a sheet entry of these names belong together? Case does not matter.
fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// The sheet entry, port or sheet symbol at `p`, an entry before its symbol.
pub fn pick(sheet: &Sheet, p: Point, tol: Coord) -> Option<SchId> {
    let leads = |o: &SchObject| {
        matches!(
            o.kind,
            SchKind::SheetSymbol | SchKind::SheetEntry | SchKind::Port
        )
    };
    tr_render::pick::pick_where(sheet, p, tol, &leads)
}

/// Why the tool cannot be used on `sheet` (`None`: it can).
fn refusal(sheet: Option<&Sheet>) -> Option<&'static str> {
    let Some(sheet) = sheet else {
        return Some("Open a schematic sheet of the project first");
    };
    let mut leads = sheet
        .of_kind(SchKind::SheetSymbol)
        .chain(sheet.of_kind(SchKind::Port));
    leads
        .next()
        .is_none()
        .then_some("This sheet has no sheet symbol to go down and no port to go up")
}

/// The entry of a sheet's right-click menu for one selected sheet symbol, sheet entry or port.
pub(crate) fn menu_entry(
    ui: &mut egui::Ui,
    doc: &str,
    sheet: &Sheet,
    selected: &[SchId],
) -> Option<Action> {
    let [id] = selected else {
        return None;
    };
    let label = match sheet.get(*id)?.kind {
        SchKind::SheetSymbol => "Go to Child Sheet",
        SchKind::SheetEntry => "Go to Port on Child Sheet",
        SchKind::Port => "Go to Sheet Entry on Parent Sheet",
        _ => return None,
    };
    let button = ui.button(label);
    let at = button.rect.left_top();
    if !button
        .on_hover_text("Same as Ctrl + double-click")
        .clicked()
    {
        return None;
    }
    ui.close();
    Some(Action::Hierarchy(doc.to_string(), *id, at))
}

/// What a click at `pos` (screen) on the sheet leads to.
pub(crate) fn action_at(
    sheet: &Sheet,
    view: &tr_render::View,
    doc: &str,
    pos: egui::Pos2,
) -> Option<Action> {
    let id = pick(sheet, view.to_world(pos), tr_render::pick::tolerance(view))?;
    Some(Action::Hierarchy(doc.to_string(), id, pos))
}

/// One frame of the tool over a sheet. Returns true when it ends (Esc, right-click); an open list is closed first.
pub(crate) fn tool_frame(
    ui: &egui::Ui,
    resp: &egui::Response,
    sheet: &Sheet,
    view: &tr_render::View,
    doc: &str,
    choosing: bool,
    actions: &mut Vec<Action>,
) -> bool {
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    }
    if choosing {
        return false;
    }
    if resp.clicked() {
        let pos = resp.interact_pointer_pos();
        actions.extend(pos.and_then(|pos| action_at(sheet, view, doc, pos)));
    }
    resp.secondary_clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape))
}

/// The list of the sheets above over the sheet `doc` it belongs to. Esc or a click beside it closes it.
pub(crate) fn choice_ui(
    ui: &egui::Ui,
    resp: &egui::Response,
    doc: &str,
    choice: &mut Option<Choice>,
    actions: &mut Vec<Action>,
) {
    let Some(c) = choice.as_ref().filter(|c| c.doc == doc) else {
        return;
    };
    let mut chosen = None;
    egui::Area::new(egui::Id::new(("sheet_hierarchy", doc)))
        .order(egui::Order::Foreground)
        .fixed_pos(c.at + egui::vec2(8.0, 8.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.strong(CHOOSE);
                ui.separator();
                let list = egui::ScrollArea::vertical().max_height(400.0);
                list.show(ui, |ui| {
                    for (row, above) in c.rows.iter().enumerate() {
                        if ui.button(above.text.as_str()).clicked() {
                            chosen = Some(row);
                        }
                    }
                });
            });
        });
    if let Some(row) = chosen {
        actions.push(Action::HierarchyUp(row));
    } else if resp.clicked()
        || resp.secondary_clicked()
        || ui.input(|i| i.key_pressed(egui::Key::Escape))
    {
        *choice = None;
    }
}

fn file_name(doc: &str) -> &str {
    doc.rsplit(['\\', '/']).next().unwrap_or(doc)
}

impl TracetiumApp {
    fn active_sheet_of_project(&self) -> Option<&Sheet> {
        let doc = self.active_doc.as_ref()?;
        let p = self.project.as_ref()?;
        if !self.schematic_docs().contains(doc) {
            return None;
        }
        Some(&p.sheets.get(doc)?.as_ref().ok()?.sheet)
    }

    /// Why Tools › Up/Down Hierarchy cannot start (`None`: it can).
    pub fn hierarchy_refusal(&self) -> Option<&'static str> {
        refusal(self.active_sheet_of_project())
    }

    /// The entry of the Tools menu.
    pub(crate) fn hierarchy_menu(&mut self, ui: &mut egui::Ui) {
        let why = self.hierarchy_refusal();
        let hit = ui
            .add_enabled(why.is_none(), egui::Button::new(NAME))
            .on_hover_text(
                "Click a sheet symbol to open its sheet, a sheet entry to go to its port, a port to go back up. Ctrl + double-click does the same without the tool.",
            )
            .on_disabled_hover_text(why.unwrap_or_default())
            .clicked();
        if hit {
            self.pick_cmd = None;
            self.hierarchy_choice = None;
            self.tool = Some(Tool::Hierarchy);
            ui.close();
        }
    }

    /// Go where the sheet symbol, sheet entry or port `id` of `doc` leads. `at`: where the list opens when a port has
    /// several sheets above it. False when there is nothing to go to; Messages says why.
    pub fn hierarchy_go(&mut self, doc: &str, id: SchId, at: egui::Pos2) -> bool {
        self.hierarchy_choice = None;
        let gone = self.hierarchy_from(doc, id, at);
        if let Err(why) = &gone {
            self.hierarchy_show(doc.to_string(), &[id]);
            self.hierarchy_said(why);
        }
        gone.is_ok()
    }

    /// The row `row` of the list was clicked.
    pub(crate) fn hierarchy_up(&mut self, row: usize) {
        let Some(mut c) = self.hierarchy_choice.take() else {
            return;
        };
        if row < c.rows.len() {
            let above = c.rows.swap_remove(row);
            self.hierarchy_show(above.doc, &above.entries);
        }
    }

    /// The list goes with the tab of its sheet, so that it is not there when the sheet is opened again.
    pub(crate) fn hierarchy_tidy(&mut self) {
        let dock = &self.dock;
        self.hierarchy_choice
            .take_if(|c| dock.find_tab(&Tab::Document(c.doc.clone())).is_none());
    }

    fn hierarchy_said(&mut self, why: &str) {
        let line = format!("{NAME}: {why}");
        self.toast = Some(toast::Toast::new(line.clone(), toast::ToastKind::Warning));
        self.messages.push(line);
    }

    fn hierarchy_from(&mut self, doc: &str, id: SchId, at: egui::Pos2) -> Result<(), String> {
        let p = self.project.as_mut().ok_or("no project is open")?;
        let sheet = p.load(doc)?;
        let o = sheet.get(id).ok_or("the object is gone")?;
        let name = net_name(o).to_string();
        let symbol = match o.kind {
            SchKind::SheetSymbol => Some(id),
            SchKind::SheetEntry => o.owner,
            _ => None,
        };
        let entry = o.kind == SchKind::SheetEntry;
        match symbol {
            Some(symbol) => {
                let file = child_file(sheet, symbol).to_string();
                self.hierarchy_down(doc, &file, entry.then_some(name.as_str()))
            }
            None if o.kind == SchKind::Port => self.hierarchy_above(doc, name, at),
            None => Err("click a sheet symbol, a sheet entry or a port".into()),
        }
    }

    /// Open the child sheet `file`; `port`: and go to the ports of this name on it.
    fn hierarchy_down(&mut self, doc: &str, file: &str, port: Option<&str>) -> Result<(), String> {
        if file.is_empty() {
            return Err("the sheet symbol names no file".into());
        }
        let p = self.project.as_mut().ok_or("no project is open")?;
        let child = p
            .find_by_file_name(file)
            .ok_or_else(|| format!("sheet {file} is not part of the project"))?;
        if child == doc {
            return Err("the sheet symbol names its own sheet".into());
        }
        let sheet = p.load(&child)?;
        let ports: Vec<SchId> = sheet
            .of_kind(SchKind::Port)
            .filter(|o| port.is_some_and(|n| same_name(&o.name, n)))
            .map(|o| o.id)
            .collect();
        if let Some(n) = port.filter(|_| ports.is_empty()) {
            return Err(format!("{} has no port {n}", file_name(&child)));
        }
        self.hierarchy_show(child, &ports);
        Ok(())
    }

    /// The sheet symbols of the project that use the sheet `doc`, in project order.
    fn hierarchy_symbols(&mut self, doc: &str, port: &str) -> Vec<Above> {
        let docs = self.schematic_docs();
        let Some(p) = self.project.as_mut() else {
            return Vec::new();
        };
        let mut out: Vec<Above> = Vec::new();
        for d in docs.into_iter().filter(|d| d != doc) {
            // a sheet that cannot be read is no parent; opening the project said so
            let Ok(sheet) = p.load(&d) else { continue };
            let mut above = Vec::new();
            for symbol in sheet.of_kind(SchKind::SheetSymbol) {
                let entries = sheet
                    .children(symbol.id)
                    .filter(|o| o.kind == SchKind::SheetEntry && same_name(net_name(o), port));
                let name = text_of(sheet, symbol.id, SchKind::SheetName);
                let row = Above {
                    doc: d.clone(),
                    entries: entries.map(|o| o.id).collect(),
                    text: format!("{} – {name}", file_name(&d)),
                };
                above.push((child_file(sheet, symbol.id).to_string(), row));
            }
            let used = |file: &str| p.find_by_file_name(file).as_deref() == Some(doc);
            out.extend(above.into_iter().filter(|(f, _)| used(f)).map(|(_, a)| a));
        }
        // symbols of one name on one sheet are numbered
        let names: Vec<String> = out.iter().map(|a| a.text.clone()).collect();
        for (i, a) in out.iter_mut().enumerate() {
            let before = names[..i].iter().filter(|n| **n == a.text).count();
            if names.iter().filter(|n| **n == a.text).count() > 1 {
                a.text = format!("{} ({})", a.text, before + 1);
            }
        }
        out
    }

    fn hierarchy_above(&mut self, doc: &str, port: String, at: egui::Pos2) -> Result<(), String> {
        let mut rows = self.hierarchy_symbols(doc, &port);
        let file = file_name(doc);
        if rows.is_empty() {
            return Err(format!(
                "no sheet symbol of the project uses {file}, there is no sheet above it"
            ));
        }
        // only a symbol that has the entry is an answer
        rows.retain(|r| !r.entries.is_empty());
        if rows.len() > 1 {
            let doc = doc.to_string();
            self.hierarchy_choice = Some(Choice { doc, at, rows });
            return Ok(());
        }
        let above = rows
            .pop()
            .ok_or_else(|| format!("no sheet symbol of {file} has a sheet entry {port}"))?;
        self.hierarchy_show(above.doc, &above.entries);
        Ok(())
    }

    /// Open `doc` with nothing selected: `ids` in the middle of the view and the rest dimmed, the whole sheet when
    /// there are none.
    fn hierarchy_show(&mut self, doc: String, ids: &[SchId]) {
        self.open_document(&doc);
        let mut bbox = Rect::EMPTY;
        let mut page = Rect::EMPTY;
        if let Some(p) = self.project.as_mut() {
            if let Some(Ok(ed)) = p.sheets.get(&doc) {
                for id in ids {
                    let o = ed.sheet.get(*id);
                    let drawn = o.and_then(|o| tr_render::pick::extent_box(&ed.sheet, o));
                    let whole = || tr_render::pick::object_box(&ed.sheet, *id);
                    bbox = bbox.union(drawn.unwrap_or_else(whole));
                }
                page = Rect::new(Point::ORIGIN, Point::new(ed.sheet.width, ed.sheet.height));
            }
            p.selection.remove(&doc);
        }
        if let Some(ctx) = &self.egui_ctx {
            let focus = if bbox.is_empty() {
                ctx.data_mut(|d| d.insert_temp(egui::Id::new(("fit_request", doc.as_str())), true));
                None
            } else {
                let z = crate::cross_probe::zoom_on(bbox, page, mil(200.0));
                let to = [z.min.x, z.min.y, z.max.x, z.max.y];
                let id = egui::Id::new(("zoom_request", doc.as_str()));
                ctx.data_mut(|d| d.insert_temp(id, to));
                Some(crate::messages::Focus {
                    doc: doc.clone(),
                    bbox,
                    at: bbox.center(),
                    line: usize::MAX,
                })
            };
            crate::messages::set_focus(ctx, focus);
        }
        self.active_doc = Some(doc);
    }
}
