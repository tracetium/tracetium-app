//! View › Set Net Colors (QUEUE Q-483): a colour and a click on an object of a net colours the net on every sheet of
//! the project and on its board; F5 shows and hides the colours.
//!
//! The colours live in the open project and go with it: nothing is written into a document or the project file, and
//! nothing here edits a document. The command and its messages say so, because the reference tool keeps its colours.
//!
//! A colour belongs to the object that was clicked: when an edit gives that object's net another name, the colour
//! goes along. Separate nets of one name (a local net label on several sheets) are coloured one by one on the sheets; a
//! board knows a net by its name, so there the name has the colour given last. Objects are named by the compiled sheets
//! ([`crate::project::OpenProject::compiled_design`]), which are asked only when a sheet or a colour has changed, and
//! not during a drag.
use crate::project::OpenProject;
use crate::{Action, Tool, TracetiumApp};
use egui::Color32;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use tr_model::sch::{DocKind, SchId, SchKind, Sheet};
use tr_model::NetId;
use tr_render::net_colours::{BoardColours, SheetColours};

pub const NAME: &str = "Set Net Colors";
const CLEAR: &str = "Clear Net Color";
/// How long a colour lasts; every place that offers or reports one says it.
const LASTS: &str = "until the project is closed, not saved in a file";
const HIDDEN: &str = "Net colors hidden (F5 shows them)";
const NONE_SET: &str = "No net has a color yet: use View › Set Net Colors on a schematic";
const NO_SHEET: &str = "Open a schematic of the project first";

/// The colours of the menu (our own values).
pub const PRESETS: [(&str, Color32); 7] = [
    ("Blue", Color32::from_rgb(0, 0, 255)),
    ("Light Green", Color32::from_rgb(0, 220, 0)),
    ("Light Blue", Color32::from_rgb(0, 170, 255)),
    ("Red", Color32::from_rgb(255, 0, 0)),
    ("Fuchsia", Color32::from_rgb(255, 0, 255)),
    ("Yellow", Color32::from_rgb(255, 220, 0)),
    ("Dark Green", Color32::from_rgb(0, 128, 0)),
];

/// One click of the command. Later ones win over earlier ones.
#[derive(Debug, Clone)]
struct Entry {
    doc: String,
    object: SchId,
    /// The nets of the object – several for a bus and on a sheet that is placed more than once. Kept as they were
    /// last when the object is gone.
    nets: Vec<String>,
    /// `None`: Clear Net Color.
    colour: Option<Color32>,
}

/// The sheets of the project as they are now: what a look-up in the compiled sheets was made from.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Sheets {
    /// [`OpenProject::loads`].
    loads: u64,
    /// The loaded schematic documents with their edit revisions.
    revisions: Vec<(String, u64)>,
}

impl Sheets {
    pub(crate) fn has(&self, doc: &str) -> bool {
        self.revisions.iter().any(|(d, _)| d == doc)
    }
}

/// The copper of the coloured nets on one board and what it was made from.
#[derive(Debug)]
struct OnBoard {
    colours: u64,
    revision: u64,
    loads: u64,
    nets: BTreeMap<NetId, Color32>,
    copper: Rc<BoardColours>,
}

/// The net colours of an open project.
#[derive(Debug)]
pub struct NetColours {
    entries: Vec<Entry>,
    /// Counts the changes of `entries`.
    changes: u64,
    /// F5.
    pub shown: bool,
    /// The colour of Set Net Colors › Custom.
    custom: Color32,
    /// `changes` and the sheets the coloured objects were made from.
    made: Option<(u64, Sheets)>,
    /// Net name → colour, and the count of its changes.
    nets: BTreeMap<String, Color32>,
    /// The coloured nets as numbers of the compiled sheets ([`tr_conn::cross::SheetLink::net_ids`]): separate nets of
    /// one name have colours of their own. The board knows names only.
    by_id: HashMap<usize, Color32>,
    nets_changes: u64,
    sheets: HashMap<String, Rc<SheetColours>>,
    boards: HashMap<String, OnBoard>,
}

impl Default for NetColours {
    fn default() -> Self {
        NetColours {
            entries: Vec::new(),
            changes: 0,
            shown: true,
            custom: Color32::from_rgb(255, 128, 0),
            made: None,
            nets: BTreeMap::new(),
            by_id: HashMap::new(),
            nets_changes: 0,
            sheets: HashMap::new(),
            boards: HashMap::new(),
        }
    }
}

impl NetColours {
    /// Net name → colour, shown or not.
    pub fn nets(&self) -> &BTreeMap<String, Color32> {
        &self.nets
    }

    /// The coloured objects of the sheet `doc`; `None`: nothing to colour.
    pub fn sheet(&self, doc: &str) -> Option<Rc<SheetColours>> {
        self.sheets.get(doc).filter(|_| self.shown).cloned()
    }

    /// The copper of the coloured nets on the board `doc`; `None`: nothing to colour.
    pub fn board(
        &mut self,
        doc: &str,
        ed: &tr_edit::BoardEditor,
        loads: u64,
    ) -> Option<Rc<BoardColours>> {
        if !self.shown || self.nets.is_empty() {
            return None;
        }
        let kept = self.boards.get(doc).filter(|k| {
            (k.colours, k.revision, k.loads) == (self.nets_changes, ed.revision, loads)
        });
        if let Some(k) = kept {
            return Some(k.copper.clone());
        }
        let board = &ed.board;
        let mut nets = BTreeMap::new();
        let mut of_colour: BTreeMap<[u8; 4], BTreeSet<NetId>> = BTreeMap::new();
        for n in board.nets().iter() {
            if let Some(c) = self.nets.get(&n.name) {
                nets.insert(n.id, *c);
                of_colour.entry(c.to_array()).or_default().insert(n.id);
            }
        }
        let scene = |([r, g, b, _], ids): ([u8; 4], BTreeSet<NetId>)| {
            let copper = tr_render::board::build_net_scene(board, &ids);
            (Color32::from_rgb(r, g, b), copper)
        };
        let copper: Rc<BoardColours> = Rc::new(of_colour.into_iter().map(scene).collect());
        let made = OnBoard {
            colours: self.nets_changes,
            revision: ed.revision,
            loads,
            nets,
            copper: copper.clone(),
        };
        self.boards.insert(doc.to_string(), made);
        Some(copper)
    }

    /// The coloured nets of the board `doc` as [`Self::board`] found them last.
    pub fn of_board(&self, doc: &str) -> BTreeMap<NetId, Color32> {
        let on = self.shown && !self.nets.is_empty();
        let kept = self.boards.get(doc).filter(|_| on);
        kept.map(|k| k.nets.clone()).unwrap_or_default()
    }

    /// Put the clicks together and find the objects of the coloured nets.
    fn apply(&mut self, design: &tr_conn::Netlist) {
        let mut at: HashMap<(&str, SchId), Vec<usize>> = HashMap::new();
        let mut name_of: HashMap<usize, &String> = HashMap::new();
        let mut ids_of: HashMap<&String, BTreeSet<usize>> = HashMap::new();
        // the nets of the objects that had each colour so far
        let mut had: HashSet<(usize, Color32)> = HashSet::new();
        for l in &design.links {
            let ids = at.entry((&l.doc, l.object)).or_default();
            ids.extend(&l.net_ids);
            for (name, id) in l.nets.iter().zip(&l.net_ids) {
                name_of.insert(*id, name);
                ids_of.entry(name).or_default().insert(*id);
            }
            let before = self.sheets.get(&l.doc).and_then(|s| s.get(&l.object));
            if let (Some(c), false) = (before, l.bus) {
                had.extend(l.net_ids.iter().map(|id| (*id, *c)));
            }
        }
        let mut nets: BTreeMap<String, Color32> = BTreeMap::new();
        let mut by_id: HashMap<usize, Color32> = HashMap::new();
        for e in &mut self.entries {
            let now = at.get(&(e.doc.as_str(), e.object));
            let mut ids: Vec<usize> = now.cloned().unwrap_or_default();
            if ids.is_empty() {
                // the object is gone: its net is the one of that name whose other objects had the colour so far.
                // The name alone does not tell: the one net left with it can be a separate net of that name
                for same in e.nets.iter().filter_map(|n| ids_of.get(n)) {
                    let colour = e.colour;
                    let like = |id: &&usize| match colour {
                        Some(c) => had.contains(&(**id, c)),
                        None => !had.iter().any(|(h, _)| h == *id),
                    };
                    ids.extend(same.iter().filter(like));
                }
                if ids.is_empty() {
                    // nothing of its net is left: the click says nothing about the nets there are now
                    continue;
                }
            } else {
                e.nets = ids.iter().map(|id| name_of[id].clone()).collect();
            }
            for id in ids {
                match e.colour {
                    Some(c) => by_id.insert(id, c),
                    None => by_id.remove(&id),
                };
            }
            for n in &e.nets {
                // a net of the same name can still have its colour
                let left = ids_of.get(n).into_iter().flatten();
                match e
                    .colour
                    .or(left.filter_map(|id| by_id.get(id)).next().copied())
                {
                    Some(c) => nets.insert(n.clone(), c),
                    None => nets.remove(n),
                };
            }
        }
        self.by_id = by_id;
        if self.nets != nets {
            self.nets = nets;
            self.nets_changes += 1;
        }
        let mut sheets: HashMap<String, SheetColours> = HashMap::new();
        if !self.by_id.is_empty() {
            let bus: HashSet<(&str, SchId)> = (design.links.iter())
                .filter(|l| l.bus)
                .map(|l| (l.doc.as_str(), l.object))
                .collect();
            for ((doc, id), ids) in at {
                let mut colours = ids.iter().map(|n| self.by_id.get(n).copied());
                // a bus takes a colour only when all its nets have it; a wire of a sheet that is placed more than
                // once takes that of its first coloured net
                let c = if bus.contains(&(doc, id)) {
                    let first = colours.next().flatten();
                    first.filter(|f| colours.all(|c| c == Some(*f)))
                } else {
                    colours.flatten().next()
                };
                if let Some(c) = c {
                    sheets.entry(doc.to_string()).or_default().insert(id, c);
                }
            }
        }
        self.sheets = sheets.into_iter().map(|(d, m)| (d, Rc::new(m))).collect();
    }
}

impl OpenProject {
    /// The state of the sheets, `None` while one is being dragged.
    pub(crate) fn sheets_now(&self) -> Option<Sheets> {
        let mut revisions = Vec::new();
        for d in &self.project.documents {
            if d.kind != DocKind::Schematic {
                continue;
            }
            if let Some(Ok(ed)) = self.sheets.get(&d.path) {
                if ed.dragging() {
                    return None;
                }
                revisions.push((d.path.clone(), ed.revision));
            }
        }
        Some(Sheets {
            loads: self.loads,
            revisions,
        })
    }

    /// Bring the coloured objects up to date with the sheets. Ok(true): something was looked up again.
    fn net_colours_refresh(&mut self) -> Result<bool, String> {
        if self.net_colours.entries.is_empty() && self.net_colours.made.is_none() {
            return Ok(false);
        }
        let Some(sheets) = self.sheets_now() else {
            return Ok(false);
        };
        let now = (self.net_colours.changes, sheets);
        if self.net_colours.made.as_ref() == Some(&now) {
            return Ok(false);
        }
        self.net_colours.made = Some(now);
        let mut colours = std::mem::take(&mut self.net_colours);
        let done = if colours.entries.is_empty() {
            colours.apply(&tr_conn::Netlist::default());
            Ok(true)
        } else {
            self.compiled_design().map(|(_, design)| {
                colours.apply(design);
                true
            })
        };
        self.net_colours = colours;
        done
    }
}

/// The status bar text of the tool.
pub(crate) fn hint(colour: Option<Color32>) -> String {
    match colour {
        Some(_) => format!("{NAME} · click a wire, label, port or pin · Esc finish · {LASTS}"),
        None => format!("{CLEAR} · click a wire, label, port or pin of the net · Esc finish"),
    }
}

/// The object with a net under a click: a pin before the wire on its end.
pub(crate) fn pick(
    sheet: &Sheet,
    p: tr_model::units::Point,
    tol: tr_model::units::Coord,
    allow: &dyn Fn(&tr_model::sch::SchObject) -> bool,
) -> Option<SchId> {
    let hit = crate::cross_probe::pick_sheet(sheet, p, tol, allow);
    let is_pin = |id: &SchId| sheet.get(*id).is_some_and(|o| o.kind == SchKind::Pin);
    hit.filter(is_pin).or_else(|| {
        tr_render::pick::pick_where(sheet, p, tol, &|o| {
            allow(o)
                && (tr_render::net_colours::takes_colour(o.kind) || o.kind == SchKind::PowerPort)
        })
    })
}

/// One frame of the tool over the sheet `doc`. Returns true when the tool ends (Esc, right-click).
pub(crate) fn tool_frame(
    ui: &egui::Ui,
    resp: &egui::Response,
    (doc, sheet): (&str, &Sheet),
    view: &tr_render::View,
    colour: Option<Color32>,
    actions: &mut Vec<Action>,
    allow: &dyn Fn(&tr_model::sch::SchObject) -> bool,
) -> bool {
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    }
    if let Some(pos) = resp.interact_pointer_pos().filter(|_| resp.clicked()) {
        let tol = tr_render::pick::tolerance(view);
        let id = pick(sheet, view.to_world(pos), tol, allow);
        actions.push(Action::NetColour(doc.to_string(), id, colour));
    }
    resp.secondary_clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape))
}

fn swatch(c: Color32) -> egui::WidgetText {
    egui::RichText::new("■").color(c).into()
}

impl TracetiumApp {
    fn net_colours_said(&mut self, line: String, kind: crate::toast::ToastKind) {
        self.toast = Some(crate::toast::Toast::new(line.clone(), kind));
        self.messages.push(line);
        if let Some(ctx) = &self.egui_ctx {
            ctx.request_repaint();
        }
    }

    /// Set Net Colors on the object `at` of the sheet `doc`; `colour` `None` takes the colour away. Returns false
    /// when there is no net – the message says why and nothing changes.
    pub fn set_net_colour(
        &mut self,
        doc: &str,
        at: Option<SchId>,
        colour: Option<Color32>,
    ) -> bool {
        use crate::toast::ToastKind::{Ok as Done, Warning};
        let name = if colour.is_some() { NAME } else { CLEAR };
        if let Some(p) = self.project.as_mut() {
            // (what is coloured now; an error comes back from the look-up below)
            let _ = p.net_colours_refresh();
        }
        let mut coloured = false;
        let nets = match (at, self.project.as_mut()) {
            (Some(id), Some(p)) => {
                let by_id = p.net_colours.by_id.clone();
                p.compiled_design().map(|(_, design)| {
                    let own = |l: &&tr_conn::cross::SheetLink| l.object == id && l.doc == doc;
                    let mut v: Vec<String> = Vec::new();
                    for l in design.links.iter().filter(own) {
                        coloured |= l.net_ids.iter().any(|n| by_id.contains_key(n));
                        v.extend(l.nets.iter().cloned());
                    }
                    v.sort_by(|a, b| tr_conn::natural(a, b));
                    v.dedup();
                    v
                })
            }
            _ => Err("click a wire, a bus, a net label, a port or a pin".into()),
        };
        let nets = match nets {
            Ok(n) if n.is_empty() => Err("this object has no net".to_string()),
            n => n,
        };
        let (nets, p, object) = match (nets, self.project.as_mut(), at) {
            (Ok(nets), Some(p), Some(object)) => (nets, p, object),
            (nets, _, _) => {
                let why = nets.err().unwrap_or_default();
                self.net_colours_said(format!("{name}: {why}"), Warning);
                return false;
            }
        };
        let s = if nets.len() == 1 { "" } else { "s" };
        let title = format!("Net{s} {}", nets.join(", "));
        let state = &mut p.net_colours;
        if colour.is_none() && !coloured {
            self.net_colours_said(format!("{name}: {title} has no color"), Done);
            return true;
        }
        state
            .entries
            .retain(|e| (e.doc.as_str(), e.object) != (doc, object));
        state.entries.push(Entry {
            doc: doc.to_string(),
            object,
            nets,
            colour,
        });
        state.changes += 1;
        let hidden = !std::mem::replace(&mut state.shown, true);
        if let Err(why) = p.net_colours_refresh() {
            self.net_colours_said(format!("{name}: {why}"), Warning);
            return false;
        }
        let mut line = match colour {
            Some(_) => format!("{name}: {title} colored {LASTS}"),
            None => format!("{name}: {title} has no color any more"),
        };
        if hidden {
            line.push_str(" · net colors shown again");
        }
        self.net_colours_said(line, Done);
        true
    }

    /// Set Net Colors › Clear All Net Colors.
    pub fn clear_net_colours(&mut self) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        // (a net can be gone from the sheets, and several can have one name)
        let count = p.net_colours.nets.len().max(p.net_colours.by_id.len());
        p.net_colours.entries.clear();
        p.net_colours.changes += 1;
        let line = match p.net_colours_refresh() {
            Ok(_) if count == 1 => "Clear All Net Colors: 1 net has its usual color again".into(),
            Ok(_) => format!("Clear All Net Colors: {count} nets have their usual color again"),
            Err(why) => format!("Clear All Net Colors: {why}"),
        };
        self.net_colours_said(line, crate::toast::ToastKind::Ok);
    }

    /// F5: show or hide the net colours on the sheets and the board.
    pub fn toggle_net_colours(&mut self) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let state = &mut p.net_colours;
        let line = if state.nets.is_empty() {
            NONE_SET.to_string()
        } else {
            state.shown = !state.shown;
            match state.shown {
                true => format!("Net colors shown, {LASTS}"),
                false => HIDDEN.to_string(),
            }
        };
        self.net_colours_said(line, crate::toast::ToastKind::Ok);
    }

    /// F5 with a sheet or a board of the project in front.
    pub(crate) fn net_colours_key(&mut self, ctx: &egui::Context) {
        let front = self.project.as_ref().is_some_and(|p| {
            let own = |k| matches!(k, DocKind::Schematic | DocKind::Pcb);
            let mut docs = p.project.documents.iter().filter(|d| own(d.kind));
            docs.any(|d| Some(&d.path) == self.active_doc.as_ref())
        });
        if front && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::F5)) {
            self.last_shortcut = Some("F5".into());
            self.toggle_net_colours();
        }
    }

    /// End of a frame: the coloured objects follow the edits of the sheets.
    pub(crate) fn net_colours_sync(&mut self, ctx: &egui::Context) {
        match self.project.as_mut().map(|p| p.net_colours_refresh()) {
            Some(Ok(true)) => ctx.request_repaint(),
            Some(Err(why)) => self.messages.push(format!("{NAME}: {why}")),
            _ => {}
        }
    }

    /// View › Set Net Colors.
    pub(crate) fn net_colours_menu(&mut self, ui: &mut egui::Ui) {
        let sheet = self
            .active_doc
            .as_ref()
            .is_some_and(|d| self.schematic_docs().contains(d));
        let mut start: Option<Option<Color32>> = None;
        let (mut clear, mut toggle) = (false, false);
        let open = self.project.is_some();
        ui.menu_button(NAME, |ui| {
            let Some(state) = self.project.as_mut().map(|p| &mut p.net_colours) else {
                ui.weak(NO_SHEET);
                return;
            };
            ui.weak(format!("Click a net in this color; it lasts\n{LASTS}"));
            ui.add_enabled_ui(sheet, |ui| {
                for (name, c) in PRESETS {
                    let b = egui::Button::new((swatch(c), name));
                    if ui.add(b).on_disabled_hover_text(NO_SHEET).clicked() {
                        start = Some(Some(c));
                    }
                }
                ui.menu_button((swatch(state.custom), "Custom"), |ui| {
                    let alpha = egui::color_picker::Alpha::Opaque;
                    egui::color_picker::color_picker_color32(ui, &mut state.custom, alpha);
                    if ui.button("Use This Color").clicked() {
                        start = Some(Some(state.custom));
                    }
                });
                ui.separator();
                let any = !state.nets.is_empty();
                let b = ui.add_enabled(any, egui::Button::new(CLEAR));
                if b.on_hover_text("Then click the net").clicked() {
                    start = Some(None);
                }
            });
            let any = !state.nets.is_empty();
            let b = ui.add_enabled(any, egui::Button::new("Clear All Net Colors"));
            clear = b.on_disabled_hover_text(NONE_SET).clicked();
            if any {
                let mut names: Vec<&str> = state.nets.keys().map(String::as_str).collect();
                names.sort_by(|a, b| tr_conn::natural(a, b));
                let more = names.len().saturating_sub(8);
                names.truncate(8);
                let more = if more > 0 {
                    format!(" and {more} more")
                } else {
                    String::new()
                };
                ui.weak(format!("Colored now: {}{more}", names.join(", ")));
            }
        });
        let mut shown = (self.project.as_ref()).is_none_or(|p| p.net_colours.shown);
        toggle |= ui
            .add_enabled(open, egui::Checkbox::new(&mut shown, "Show Net Colors  F5"))
            .on_hover_text("On the sheets and on the board")
            .clicked();
        if let Some(c) = start {
            self.pick_cmd = None;
            self.tool = Some(Tool::NetColour(c));
        }
        if clear {
            self.clear_net_colours();
        }
        if toggle {
            self.toggle_net_colours();
        }
        if start.is_some() || clear || toggle {
            ui.close();
        }
    }
}
