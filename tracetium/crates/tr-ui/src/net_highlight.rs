//! Net highlight on the sheets (QUEUE Q-386): Alt + click on a wire, bus, net label, port, power port or pin shows its
//! net on every sheet of the project at full strength and dims the rest. Alt + click or click on free paper, and
//! Shift+C, end it. Edit › Highlight Net and the right-click menu do the same. Edit › Select › Connection selects the
//! net's objects on the sheet that was clicked.
//!
//! What is kept is the object that was clicked, not its net: net names change with every edit. After an edit the
//! highlight shows the net the object has now; it ends when the object is gone or has no net any more. An object of a
//! sheet that is placed more than once has one net per placement – when those differ there is no one net to show, and
//! the command says so. Separate nets of one name (a local net label on several sheets) stay separate: only the
//! clicked one is shown, and the message says that there are others. UNVERIFIED against the reference tool: the look, and what happens on a repeated sheet.
use crate::project::OpenProject;
use crate::toast::{Toast, ToastKind};
use crate::{Action, Tool, TracetiumApp};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tr_model::sch::{DocKind, SchId, SchKind, SchObject, Sheet};
use tr_model::units::Point;

/// What a click on an object of a net does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetClick {
    Highlight,
    Select,
}

impl NetClick {
    pub const fn name(self) -> &'static str {
        match self {
            NetClick::Highlight => "Highlight Net",
            NetClick::Select => "Select Connection",
        }
    }
}

const MENU: &str = "Highlight Net  Alt+Click";
const MENU_CLEAR: &str = "Clear Net Highlight  Shift+C";
const NO_SHEET: &str = "Open a schematic of the project first";
const NONE_ON: &str = "No net is highlighted";
const NO_OBJECT: &str = "click a wire, a bus, a net label, a port or a pin";

/// The highlighted net and where it is.
#[derive(Debug, Clone)]
struct Shown {
    /// The object that was clicked and its sheet.
    seed: (String, SchId),
    nets: Vec<String>,
    /// Another net of the project has one of these names.
    namesake: bool,
    objects: HashMap<String, HashSet<SchId>>,
}

/// The net highlight of an open project (session state).
#[derive(Debug, Default)]
pub struct NetHighlight {
    shown: Option<Shown>,
    /// The sheets `shown` was looked up in.
    made: Option<crate::net_colours::Sheets>,
    /// Per sheet: the highlighted objects alone, and the edit revision they were taken from.
    pictures: HashMap<String, (u64, Arc<Sheet>)>,
}

impl NetHighlight {
    /// Names of the highlighted nets – several for a bus, none while nothing is highlighted.
    pub fn nets(&self) -> &[String] {
        self.shown.as_ref().map_or(&[], |s| &s.nets)
    }

    /// The highlighted objects of the sheet `doc`.
    pub fn objects(&self, doc: &str) -> Vec<SchId> {
        let on = self.shown.as_ref().and_then(|s| s.objects.get(doc));
        let mut v: Vec<SchId> = on.into_iter().flatten().copied().collect();
        v.sort_by_key(|id| id.0);
        v
    }

    pub fn clear(&mut self) -> bool {
        self.pictures.clear();
        self.shown.take().is_some()
    }

    /// What is drawn over the dimmed sheet `doc`; `None`: the sheet is not dimmed.
    pub(crate) fn picture(&mut self, doc: &str, ed: &tr_edit::SheetEditor) -> Option<Arc<Sheet>> {
        let shown = self.shown.as_ref()?;
        let known = self.made.as_ref().is_some_and(|m| m.has(doc));
        let empty = HashSet::new();
        let ids = shown
            .objects
            .get(doc)
            .filter(|_| known)
            .or(known.then_some(&empty))?;
        let kept = self
            .pictures
            .get(doc)
            .filter(|(r, _)| *r == ed.revision && !ed.dragging());
        if let Some((_, sheet)) = kept {
            return Some(sheet.clone());
        }
        let keep = |id: SchId| ids.contains(&id);
        let sheet = Arc::new(crate::find_similar::only(&ed.sheet, keep));
        if !ed.dragging() {
            let kept = (ed.revision, sheet.clone());
            self.pictures.insert(doc.to_string(), kept);
        }
        Some(sheet)
    }
}

/// Where the net of `object` is. `Err`: the end of the sentence that says why there is none.
fn find(design: &tr_conn::Netlist, doc: &str, object: SchId) -> Result<Shown, String> {
    let own = |l: &&tr_conn::cross::SheetLink| l.object == object && l.doc == doc;
    let mut placed = design.links.iter().filter(own);
    let (nets, ids) = placed
        .next()
        .map_or_else(Default::default, |l| (l.nets.clone(), l.net_ids.clone()));
    let mut others: Vec<&str> = placed
        .filter(|l| l.net_ids != ids)
        .flat_map(|l| l.nets.iter().map(String::as_str))
        .collect();
    if !others.is_empty() {
        others.extend(nets.iter().map(String::as_str));
        others.sort_by(|a, b| tr_conn::natural(a, b));
        others.dedup();
        return Err(format!(
            "this sheet is placed more than once and the object has a different net in each place ({}) – click the \
             net on the sheet above",
            some_of(&others)
        ));
    }
    if nets.is_empty() {
        return Err("this object has no net".into());
    }
    let wanted: HashSet<usize> = ids.into_iter().collect();
    let mut namesake = false;
    let mut objects: HashMap<String, HashSet<SchId>> = HashMap::new();
    for l in &design.links {
        // a bus belongs to the net when it carries it
        if l.net_ids.iter().any(|n| wanted.contains(n)) {
            let on = objects.entry(l.doc.clone()).or_default();
            on.insert(l.object);
        }
        let mut each = l.nets.iter().zip(&l.net_ids);
        namesake |= each.any(|(name, id)| !wanted.contains(id) && nets.contains(name));
    }
    Ok(Shown {
        seed: (doc.to_string(), object),
        nets,
        namesake,
        objects,
    })
}

/// At most eight names of a list.
fn some_of<T: AsRef<str>>(names: &[T]) -> String {
    let shown: Vec<&str> = names.iter().take(8).map(AsRef::as_ref).collect();
    match names.len().saturating_sub(8) {
        0 => shown.join(", "),
        more => format!("{} and {more} more", shown.join(", ")),
    }
}

fn title(nets: &[String]) -> String {
    let s = if nets.len() == 1 { "" } else { "s" };
    format!("Net{s} {}", some_of(nets))
}

impl OpenProject {
    /// Follow the edits of the sheets. `Some`: the highlight ended, and why.
    fn net_highlight_refresh(&mut self) -> Option<String> {
        self.net_highlight.shown.as_ref()?;
        let now = self.sheets_now()?;
        if self.net_highlight.made.as_ref() == Some(&now) {
            return None;
        }
        let (doc, object) = self.net_highlight.shown.as_ref()?.seed.clone();
        let there = matches!(self.sheets.get(&doc), Some(Ok(ed))
            if ed.sheet.get(object).is_some_and(|o| !o.deleted));
        let found = if there {
            let design = self.compiled_design();
            design.and_then(|(_, design)| find(design, &doc, object))
        } else {
            Err("the object it started from is gone".into())
        };
        // (compiling can load a sheet)
        self.net_highlight.made = self.sheets_now();
        self.net_highlight.pictures.clear();
        match found {
            Ok(shown) => {
                self.net_highlight.shown = Some(shown);
                None
            }
            Err(why) => {
                self.net_highlight.clear();
                Some(why)
            }
        }
    }
}

/// The status bar text of the tool.
pub(crate) fn hint(what: NetClick) -> String {
    match what {
        NetClick::Highlight => {
            "Highlight Net · click a wire, label, port or pin · Esc cancel".into()
        }
        NetClick::Select => {
            "Select Connection · click a wire, label or port · Shift+click adds · Esc finish".into()
        }
    }
}

/// One frame of the canvas of the sheet `doc`: the clicks of the running command `tool`, Alt + click without a tool
/// (`idle`). Returns true when the command ends.
pub(crate) fn frame(
    ui: &egui::Ui,
    resp: &egui::Response,
    (doc, sheet): (&str, &Sheet),
    view: &tr_render::View,
    tool: Option<NetClick>,
    actions: &mut Vec<Action>,
    allow: &dyn Fn(&SchObject) -> bool,
) -> bool {
    let mods = ui.input(|i| i.modifiers);
    let what = tool.or((mods.alt && !mods.ctrl && !mods.command).then_some(NetClick::Highlight));
    let (Some(what), Some(pos)) = (what, resp.interact_pointer_pos().filter(|_| resp.clicked()))
    else {
        return tool.is_some() && ends(ui, resp);
    };
    let tol = tr_render::pick::tolerance(view);
    let id = crate::net_colours::pick(sheet, view.to_world(pos), tol, allow);
    actions.push(match (id, tool) {
        (None, None) => Action::NetHighlightClear,
        _ => Action::NetClick(doc.to_string(), id, what, mods.shift),
    });
    // Highlight Net takes one click, so that the next click on free paper ends the highlight
    tool == Some(NetClick::Highlight) && id.is_some() || tool.is_some() && ends(ui, resp)
}

fn ends(ui: &egui::Ui, resp: &egui::Response) -> bool {
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    }
    resp.secondary_clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape))
}

/// Draw the highlight over the `sheet` that was just painted: a veil of the paper's colour and the strength `mask`, then
/// the net alone, `only`. A dark veil on light paper would hide a dark wire instead of showing it.
pub(crate) fn paint(
    painter: &egui::Painter,
    view: &tr_render::View,
    (sheet, only): (&Sheet, &Sheet),
    mask: f32,
) {
    let veil = tr_render::sheet::paper_colour(sheet).gamma_multiply(mask.clamp(0.0, 1.0) * 0.9);
    painter.rect_filled(view.screen, 0.0, veil);
    painter.extend(tr_render::sheet::object_shapes(painter, view, only).0);
}

/// The entries of the right-click menu of the sheet `doc` for the net under the pointer.
pub(crate) fn context_menu(
    ui: &mut egui::Ui,
    (doc, sheet): (&str, &Sheet),
    view: &tr_render::View,
    on: bool,
    actions: &mut Vec<Action>,
) {
    let at = ui.memory(|m| m.data.get_temp::<[i64; 2]>(egui::Id::new(("ctx_at", doc))));
    let tol = tr_render::pick::tolerance(view);
    let one =
        at.and_then(|[x, y]| crate::net_colours::pick(sheet, Point::new(x, y), tol, &|_| true));
    for (label, what) in [
        (MENU, NetClick::Highlight),
        ("Select Connection", NetClick::Select),
    ] {
        let b = ui.add_enabled(one.is_some(), egui::Button::new(label));
        let b = b.on_disabled_hover_text("Right-click a wire, a net label, a port or a pin");
        if b.clicked() {
            actions.push(Action::NetClick(doc.to_string(), one, what, false));
            ui.close();
        }
    }
    if on && ui.button(MENU_CLEAR).clicked() {
        actions.push(Action::NetHighlightClear);
        ui.close();
    }
}

impl TracetiumApp {
    fn net_click_said(&mut self, line: String, kind: ToastKind) {
        self.toast = Some(Toast::new(line.clone(), kind));
        self.messages.push(line);
        if let Some(ctx) = &self.egui_ctx {
            ctx.request_repaint();
        }
    }

    /// Highlight or select the net of the object `at` of the sheet `doc`; `add`: keep what is selected. Returns false
    /// when there is no such net – then nothing changes and the message says why.
    pub fn net_click(&mut self, doc: &str, at: Option<SchId>, what: NetClick, add: bool) -> bool {
        let found = match (at, self.project.as_mut()) {
            (Some(id), Some(p)) => p
                .compiled_design()
                .and_then(|(_, design)| find(design, doc, id)),
            _ => Err(NO_OBJECT.to_string()),
        };
        let shown = match found {
            Ok(shown) => shown,
            Err(why) => {
                self.net_click_said(format!("{}: {why}", what.name()), ToastKind::Warning);
                return false;
            }
        };
        let net = title(&shown.nets);
        let on = shown.objects.values().filter(|o| !o.is_empty()).count();
        let sheets = if on == 1 { "sheet" } else { "sheets" };
        let own = match shown.namesake {
            true => " · another net has the same name and is not part of it",
            false => "",
        };
        let line = match what {
            NetClick::Highlight => {
                format!("{net} highlighted on {on} {sheets}{own} · Shift+C ends")
            }
            NetClick::Select => {
                let n = self.select_net_objects(doc, &shown, add);
                let s = if n == 1 { "" } else { "s" };
                let more = match on {
                    1 => String::new(),
                    _ => format!(" · the net is on {on} sheets"),
                };
                format!("{net}: {n} object{s} selected on this sheet{more}{own}")
            }
        };
        if let Some(p) = self
            .project
            .as_mut()
            .filter(|_| what == NetClick::Highlight)
        {
            p.net_highlight.clear();
            p.net_highlight.shown = Some(shown);
            p.net_highlight.made = p.sheets_now();
        }
        self.net_click_said(format!("{}: {line}", what.name()), ToastKind::Ok);
        true
    }

    /// Select what `shown` has on the sheet `doc`, as far as the Selection Filter lets it. Pins stay with their part.
    fn select_net_objects(&mut self, doc: &str, shown: &Shown, add: bool) -> usize {
        let filter = self.sel_filter;
        let Some(p) = self.project.as_mut() else {
            return 0;
        };
        let (Some(Ok(ed)), Some(ids)) = (p.sheets.get(doc), shown.objects.get(doc)) else {
            return 0;
        };
        let masked = p.result_filter.get(doc);
        let free = |o: &&SchObject| {
            ids.contains(&o.id)
                && o.kind != SchKind::Pin
                && filter.allows_sheet(&ed.sheet, o)
                && masked.is_none_or(|r| r.allows_sheet(&ed.sheet, o))
        };
        let new: Vec<SchId> = ed.sheet.objects.iter().filter(free).map(|o| o.id).collect();
        let sel = p.selection.entry(doc.to_string()).or_default();
        if !add {
            sel.clear();
        }
        let count = new.len();
        sel.extend(new);
        let mut seen = HashSet::new();
        sel.retain(|id| seen.insert(*id));
        count
    }

    /// Shift+C, a click on free paper, Clear Net Highlight. Returns false when nothing was highlighted.
    pub fn clear_net_highlight(&mut self) -> bool {
        let on = (self.project.as_mut()).is_some_and(|p| p.net_highlight.clear());
        if let Some(ctx) = self.egui_ctx.as_ref().filter(|_| on) {
            ctx.request_repaint();
        }
        on
    }

    /// End of a frame: the highlight follows the edits of the sheets.
    pub(crate) fn net_highlight_sync(&mut self, ctx: &egui::Context) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let before = p.net_highlight.made.clone();
        if let Some(why) = p.net_highlight_refresh() {
            let line = format!("Net highlight ended: {why}");
            self.net_click_said(line, ToastKind::Warning);
        } else if p.net_highlight.made != before {
            ctx.request_repaint();
        }
    }

    fn sheet_in_front(&self) -> Option<String> {
        let front = self.active_doc.as_ref()?;
        let p = self.project.as_ref()?;
        let is = |d: &tr_model::sch::ProjectDoc| d.kind == DocKind::Schematic && d.path == *front;
        p.project.documents.iter().any(is).then(|| front.clone())
    }

    /// Edit › Highlight Net and Clear Net Highlight.
    pub(crate) fn net_highlight_menu(&mut self, ui: &mut egui::Ui) {
        self.net_click_entry(ui, MENU, NetClick::Highlight);
        let on = (self.project.as_ref()).is_some_and(|p| p.net_highlight.shown.is_some());
        let b = ui.add_enabled(on, egui::Button::new(MENU_CLEAR));
        if b.on_disabled_hover_text(NONE_ON).clicked() {
            self.clear_net_highlight();
            ui.close();
        }
    }

    /// Edit › Select › Connection.
    pub(crate) fn select_connection_menu(&mut self, ui: &mut egui::Ui) {
        self.net_click_entry(ui, "Connection", NetClick::Select);
    }

    fn net_click_entry(&mut self, ui: &mut egui::Ui, label: &str, what: NetClick) {
        let front = self.sheet_in_front();
        let b = ui.add_enabled(front.is_some(), egui::Button::new(label));
        let b = b.on_hover_text(match what {
            NetClick::Highlight => "Then click a wire, a net label, a port or a pin: its net stays bright on every sheet, the rest is dimmed",
            NetClick::Select => "Then click a wire, a net label or a port: everything of its net on this sheet is selected",
        });
        if b.on_disabled_hover_text(NO_SHEET).clicked() {
            self.pick_cmd = None;
            self.tool = Some(Tool::NetClick(what));
            ui.close();
        }
    }

    /// Status bar: the highlighted net while a sheet is in front.
    pub(crate) fn net_highlight_status(&mut self, ui: &mut egui::Ui) {
        if self.sheet_in_front().is_none() {
            return;
        }
        if let Some(s) = (self.project.as_ref()).and_then(|p| p.net_highlight.shown.as_ref()) {
            ui.separator();
            ui.label(format!("Highlight: {}", some_of(&s.nets)))
                .on_hover_text(
                    "Alt+click highlights another net; a click on free paper or Shift+C ends it",
                );
        }
    }
}
