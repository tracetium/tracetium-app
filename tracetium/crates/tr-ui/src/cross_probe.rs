//! Tools › Cross Probe (QUEUE Q-233): a click on a part, pin, net or pad of a sheet or of the board shows its
//! counterpart in the other editor – selected, zoomed onto and the rest dimmed.
//!
//! A plain click stays: the keyboard, the active tab and the tool remain in the document that was clicked, so one
//! object after another can be probed with both documents side by side. When the counterpart's document is open in
//! another part of the window (or in another window) its tab comes to the front there; behind the clicked document
//! nothing is covered and the line says how to go there. Ctrl + click goes to the counterpart and ends the tool; so
//! does Cross Probe of the right-click menu. Nothing here edits a document.
use crate::{windows::WinRef, Action, Tab, Tool, TracetiumApp};
use std::collections::{HashMap, HashSet};
use tr_conn::cross::{CrossMap, SheetObject};
use tr_model::sch::{DocKind, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, mm, Coord, Point, Rect};
use tr_model::{Board, Layer, NetId, ObjKind, ObjectId, PadId};
use tr_render::viewcfg::ObjClass;

pub const NAME: &str = "Cross Probe";

/// What the status bar says while the tool waits for a click.
pub const HINT: &str =
    "Cross Probe · click a part, pin, net or pad · Ctrl+click goes there · Esc finish";

/// The object a probe starts from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picked {
    Sheet(SchId),
    Board(ObjectId),
}

/// The counterpart of an object: what it is called and what stands for it on the other side.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    /// `Part R1`, `Pin R1-2`, `Net VCC`.
    what: String,
    /// More of the same kind that are not shown (the other channels of a repeated sheet).
    more: Option<String>,
    shown: Shown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Shown {
    Board(Vec<ObjectId>),
    Sheets(Vec<SheetObject>),
}

/// The object of a sheet a probe click means: a pin before the wire on its end and before its part, else what a
/// plain click takes – a part's own text stands for the part.
pub(crate) fn pick_sheet(
    sheet: &Sheet,
    p: Point,
    tol: Coord,
    allow: &dyn Fn(&SchObject) -> bool,
) -> Option<SchId> {
    let near = |pin: &SchObject| {
        pin.checked_pin_end().is_some()
            && tr_render::pick::own_box(pin).inflate(tol).contains(p)
            && pin
                .owner
                .and_then(|o| sheet.get(o))
                .is_some_and(|part| !part.deleted && allow(part))
    };
    sheet
        .of_kind(SchKind::Pin)
        .filter(|pin| sheet.child_visible(pin) && near(pin))
        .min_by_key(|pin| {
            let b = tr_render::pick::own_box(pin);
            let out = |v: Coord, lo: Coord, hi: Coord| (lo - v).max(v - hi).max(0);
            out(p.x, b.min.x, b.max.x) + out(p.y, b.min.y, b.max.y)
        })
        .map(|pin| pin.id)
        .or_else(|| {
            let id = tr_render::pick::pick_where(sheet, p, tol, allow)?;
            let o = sheet.get(id)?;
            Some(match o.kind {
                SchKind::Designator | SchKind::Parameter => tr_render::pick::top_level(sheet, o),
                _ => id,
            })
        })
}

/// The object of a board a probe click means: the pad under the pointer, else what a plain click takes – between the
/// pads of a small part that is the part –, else a pad beside the pointer, else the polygon pour the pointer is in.
pub(crate) fn pick_board(
    b: &Board,
    p: Point,
    tol: Coord,
    visible: &dyn Fn(Layer) -> bool,
    allow: &dyn Fn(ObjectId) -> bool,
) -> Option<ObjectId> {
    let pad = |tol: Coord| {
        let on = |pad: &tr_model::Pad| match &pad.stack {
            tr_model::PadStack::Smd { layer, .. } => visible(*layer),
            tr_model::PadStack::Through { .. } => {
                (0..b.copper_count()).any(|i| visible(Layer::Copper(i)))
            }
        };
        b.pads()
            .iter()
            .filter(|_| tr_render::viewcfg::shown(ObjClass::Pads))
            .filter(|x| x.bbox().inflate(tol).contains(p) && on(x))
            .filter(|x| allow(x.component.map_or(x.id.into(), Into::into)))
            .min_by_key(|x| {
                let (dx, dy) = (x.position.x - p.x, x.position.y - p.y);
                i128::from(dx).pow(2) + i128::from(dy).pow(2)
            })
            .map(|x| ObjectId::from(x.id))
    };
    if let Some(id) = pad(0) {
        return Some(id);
    }
    // a string has no counterpart: what it lies on is meant
    let not_text = |id: ObjectId| b.kind_of(id) != Some(ObjKind::Text) && allow(id);
    tr_render::board_pick::pick_board_where(b, p, tol, visible, &not_text)
        .or_else(|| tr_render::board_pick::pick_board_where(b, p, tol, visible, allow))
        .or_else(|| pad(tol))
        .or_else(|| {
            tr_render::board_pick::polygon_at(b, p, visible)
                .map(ObjectId::from)
                .filter(|id| allow(*id))
        })
}

/// The net of a board object that carries one.
pub(crate) fn net_of(b: &Board, id: ObjectId) -> Option<NetId> {
    use tr_model::{ArcId, FillId, PolygonId, RegionId, TrackId, ViaId};
    match b.kind_of(id)? {
        ObjKind::Pad => b.pad(PadId(id.0))?.net,
        ObjKind::Track => b.track(TrackId(id.0))?.net,
        ObjKind::Arc => b.arc(ArcId(id.0))?.net,
        ObjKind::Via => b.via(ViaId(id.0))?.net,
        ObjKind::Fill => b.fills().get(FillId(id.0))?.net,
        ObjKind::Region => b.regions().get(RegionId(id.0))?.net,
        ObjKind::Polygon => b.polygon(PolygonId(id.0))?.net,
        _ => None,
    }
}

/// The copper of nets a probe or Cross Select Mode selects: pads, tracks, arcs and vias – not what a pour is made of.
/// The areas (polygons, fills, regions) of a net stand for it only when it has nothing else. One pass over the board
/// for any number of nets; a net without copper is not in the map.
pub(crate) fn copper_of(b: &Board, nets: &HashSet<NetId>) -> HashMap<NetId, Vec<ObjectId>> {
    fn sort(
        nets: &HashSet<NetId>,
        out: &mut HashMap<NetId, Vec<ObjectId>>,
        objects: impl Iterator<Item = (Option<NetId>, ObjectId)>,
    ) {
        for (net, id) in objects {
            if let Some(n) = net.filter(|n| nets.contains(n)) {
                out.entry(n).or_default().push(id);
            }
        }
    }
    let mut out = HashMap::new();
    let tracks = (b.tracks().iter()).filter(|x| x.pour.is_none() && !x.flags.polygon_fill);
    let arcs = b.arcs().iter().filter(|x| !x.flags.polygon_fill);
    sort(
        nets,
        &mut out,
        b.pads().iter().map(|x| (x.net, x.id.into())),
    );
    sort(nets, &mut out, tracks.map(|x| (x.net, x.id.into())));
    sort(nets, &mut out, arcs.map(|x| (x.net, x.id.into())));
    sort(
        nets,
        &mut out,
        b.vias().iter().map(|x| (x.net, x.id.into())),
    );
    let rest: HashSet<NetId> = (nets.iter().copied())
        .filter(|n| !out.contains_key(n))
        .collect();
    if !rest.is_empty() {
        let fills = b.fills().iter().filter(|x| !x.flags.polygon_fill);
        let regions = b.regions().iter().filter(|x| !x.flags.polygon_fill);
        let polygons = b.polygons().iter().map(|x| (x.net, x.id.into()));
        sort(&rest, &mut out, polygons);
        sort(&rest, &mut out, fills.map(|x| (x.net, x.id.into())));
        sort(&rest, &mut out, regions.map(|x| (x.net, x.id.into())));
    }
    out
}

fn text_of(sheet: &Sheet, part: SchId) -> String {
    sheet
        .children(part)
        .find(|o| o.kind == SchKind::Designator)
        .map(|o| o.text.clone())
        .unwrap_or_default()
}

fn part_name(b: &Board, c: tr_model::ComponentId) -> String {
    b.component(c)
        .map(|c| c.designator.clone())
        .unwrap_or_default()
}

/// The counterpart of a sheet object on the board. `Err` = the end of the sentence that says why there is none.
fn from_sheet(
    m: &CrossMap,
    doc: &str,
    sheet: &Sheet,
    b: &Board,
    board: &str,
    id: SchId,
) -> Result<Found, String> {
    let o = sheet.get(id).ok_or("the object is gone")?;
    let missing = |what: &str| format!("{what} has no counterpart on {board}");
    // a part of a sheet that is placed more than once is several components: the first one is shown
    let first = |mut v: Vec<tr_model::ComponentId>| {
        v.sort_by(|x, y| tr_conn::natural(&part_name(b, *x), &part_name(b, *y)));
        v.dedup();
        let more = (v.len() > 1).then(|| {
            let names: Vec<String> = v[1..].iter().map(|c| part_name(b, *c)).collect();
            names.join(", ")
        });
        v.first().map(|c| (*c, more))
    };
    match o.kind {
        SchKind::Component => {
            let what = format!("Part {}", text_of(sheet, id));
            let (c, more) = first(m.components_of_part(doc, id).to_vec()).ok_or(missing(&what))?;
            Ok(Found {
                what,
                more,
                shown: Shown::Board(vec![c.into()]),
            })
        }
        SchKind::Pin => {
            let part = o.owner.map(|p| text_of(sheet, p)).unwrap_or_default();
            let what = format!("Pin {part}-{}", o.text);
            let pads = m.pads_of_pin(doc, id);
            let owner = |p: &PadId| b.pad(*p).and_then(|x| x.component);
            let (c, more) = first(pads.iter().filter_map(owner).collect()).ok_or(missing(&what))?;
            let ids = pads.iter().filter(|p| owner(p) == Some(c));
            Ok(Found {
                what,
                more,
                shown: Shown::Board(ids.map(|p| (*p).into()).collect()),
            })
        }
        SchKind::Wire
        | SchKind::Junction
        | SchKind::NetLabel
        | SchKind::Port
        | SchKind::PowerPort
        | SchKind::Bus
        | SchKind::BusEntry => {
            let mut nets = m.nets_of_object(doc, id).to_vec();
            nets.sort_by(|x, y| tr_conn::natural(x, y));
            if nets.is_empty() {
                return Err("this object has no net".into());
            }
            let title = |n: &[String]| {
                let s = if n.len() == 1 { "" } else { "s" };
                format!("Net{s} {}", n.join(", "))
            };
            let mut copper = copper_of(b, &nets.iter().filter_map(|n| m.board_net(n)).collect());
            let on_board = |n: &String| Some((n.clone(), copper.remove(&m.board_net(n)?)?));
            let mut hits: Vec<(String, Vec<ObjectId>)> = nets.iter().filter_map(on_board).collect();
            if hits.is_empty() {
                return Err(missing(&title(&nets)));
            }
            // a bus stands for all its nets, a wire of a sheet that is placed more than once for the first one
            let more = if matches!(o.kind, SchKind::Bus | SchKind::BusEntry) || hits.len() == 1 {
                None
            } else {
                let rest = hits.split_off(1);
                let names: Vec<String> = rest.into_iter().map(|h| h.0).collect();
                Some(names.join(", "))
            };
            let names: Vec<String> = hits.iter().map(|h| h.0.clone()).collect();
            Ok(Found {
                what: title(&names),
                more,
                shown: Shown::Board(hits.into_iter().flat_map(|h| h.1).collect()),
            })
        }
        _ => Err("click a part, a pin, a wire or a net label".into()),
    }
}

/// The counterpart of a board object on the sheets.
fn from_board(m: &CrossMap, b: &Board, id: ObjectId) -> Result<Found, String> {
    let found = |what: String, objects: &[SheetObject]| {
        if objects.is_empty() {
            return Err(format!("{what} has no counterpart on the schematic"));
        }
        Ok(Found {
            what,
            more: None,
            shown: Shown::Sheets(objects.to_vec()),
        })
    };
    match b.kind_of(id) {
        Some(ObjKind::Component) => {
            let c = tr_model::ComponentId(id.0);
            found(format!("Part {}", part_name(b, c)), m.parts_of_component(c))
        }
        Some(ObjKind::Pad) if b.pad(PadId(id.0)).is_some_and(|p| p.component.is_some()) => {
            let p = b.pad(PadId(id.0)).ok_or("the object is gone")?;
            let part = p.component.map(|c| part_name(b, c)).unwrap_or_default();
            found(format!("Pad {part}-{}", p.name), m.pins_of_pad(p.id))
        }
        Some(
            ObjKind::Pad
            | ObjKind::Track
            | ObjKind::Arc
            | ObjKind::Via
            | ObjKind::Fill
            | ObjKind::Region
            | ObjKind::Polygon,
        ) => {
            let net = b.net_name(net_of(b, id)).ok_or("this object has no net")?;
            found(format!("Net {net}"), m.objects_of_net(net))
        }
        _ => Err("click a part, a pad or the copper of a net".into()),
    }
}

/// What a probe zooms to: the counterpart fills a third of the view; one that is larger than half of the document
/// (the copper of a net, mostly) is shown whole.
pub(crate) fn zoom_on(b: Rect, document: Rect, min_side: Coord) -> Rect {
    let large = !document.is_empty()
        && (b.width() > document.width() / 2 || b.height() > document.height() / 2);
    if large {
        b.inflate((b.width().max(b.height()) / 20).max(min_side))
    } else {
        crate::messages::jump_rect(b, b.center(), Rect::EMPTY, min_side).1
    }
}

fn file_name(doc: &str) -> &str {
    doc.rsplit(['\\', '/']).next().unwrap_or(doc)
}

fn status_id() -> egui::Id {
    egui::Id::new("cross_probe_status")
}

/// The status bar text of the running tool: the hint, after a click what the click found.
pub(crate) fn status(ctx: &egui::Context, tool: Option<&Tool>) -> Option<String> {
    matches!(tool, Some(Tool::CrossProbe))
        .then(|| ctx.data(|d| d.get_temp::<String>(status_id())))
        .flatten()
}

const NO_DOCUMENT: &str = "Open a schematic or a board of the project first";

/// Why nothing of `doc` can be probed (`None`: it can): the project needs both kinds of documents, `doc` being one.
pub(crate) fn refusal(project: &tr_model::sch::Project, doc: Option<&str>) -> Option<&'static str> {
    let has = |k: DocKind| project.documents.iter().any(|d| d.kind == k);
    let own = project
        .documents
        .iter()
        .find(|d| Some(d.path.as_str()) == doc)
        .is_some_and(|d| matches!(d.kind, DocKind::Schematic | DocKind::Pcb));
    if !own {
        Some(NO_DOCUMENT)
    } else if !has(DocKind::Schematic) {
        Some("The project has no schematic document")
    } else if !has(DocKind::Pcb) {
        Some("The project has no PCB document")
    } else {
        None
    }
}

/// The entry of a canvas' right-click menu for the one selected object: true when it was clicked.
pub(crate) fn menu_entry(ui: &mut egui::Ui, refused: Option<&str>, selected: usize) -> bool {
    let why = refused.or((selected != 1).then_some("Select one object"));
    let hit = ui
        .add_enabled(why.is_none(), egui::Button::new(NAME))
        .on_hover_text("Go to the counterpart of this object on the board or on the schematic")
        .on_disabled_hover_text(why.unwrap_or_default())
        .clicked();
    if hit {
        ui.close();
    }
    hit
}

/// One frame of the tool over a canvas: `pick` is asked for the object when the canvas is clicked. Returns true when
/// the tool ends (Esc, right-click).
pub(crate) fn tool_frame(
    ui: &egui::Ui,
    resp: &egui::Response,
    doc: &str,
    actions: &mut Vec<Action>,
    pick: impl FnOnce(egui::Pos2) -> Option<Picked>,
) -> bool {
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    }
    if resp.clicked() {
        if let Some(from) = resp.interact_pointer_pos().and_then(pick) {
            let m = ui.input(|i| i.modifiers);
            let jump = m.ctrl || m.command;
            actions.push(Action::CrossProbe(doc.to_string(), from, jump));
        }
    }
    resp.secondary_clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape))
}

impl TracetiumApp {
    /// The PCB document a sheet probes into: the board in use last, else the first open one, else the project's
    /// first.
    pub(crate) fn cross_board(&self) -> Option<String> {
        let docs = self.pcb_docs();
        let open = self.open_document_tabs();
        self.active_board
            .clone()
            .filter(|b| docs.contains(b))
            .or_else(|| docs.iter().find(|d| open.contains(d)).cloned())
            .or_else(|| docs.first().cloned())
    }

    /// Why Cross Probe cannot start from the active document (`None`: it can).
    pub fn cross_probe_refusal(&self) -> Option<&'static str> {
        match &self.project {
            Some(p) => refusal(&p.project, self.active_doc.as_deref()),
            None => Some(NO_DOCUMENT),
        }
    }

    /// Tools › Cross Probe / T, C: the next clicks probe.
    pub fn start_cross_probe(&mut self) {
        match self.cross_probe_refusal() {
            Some(why) => self.messages.push(format!("{NAME}: {why}")),
            None => {
                if let Some(ctx) = &self.egui_ctx {
                    ctx.data_mut(|d| d.remove::<String>(status_id()));
                }
                // the 3D view takes no probe clicks
                if let (Some(p), Some(d)) = (self.project.as_mut(), &self.active_doc) {
                    if let Some(v) = p.view3d.get_mut(d) {
                        v.on = false;
                    }
                }
                self.pick_cmd = None;
                self.tool = Some(Tool::CrossProbe);
            }
        }
    }

    /// The entry of the Tools menu.
    pub(crate) fn cross_probe_menu(&mut self, ui: &mut egui::Ui) {
        let refusal = self.cross_probe_refusal();
        let button = egui::Button::new("Cross Probe  T, C");
        if ui
            .add_enabled(refusal.is_none(), button)
            .on_hover_text(
                "Click a part, a pin, a net or a pad: its counterpart on the board or on the schematic is selected and zoomed to. Ctrl+click also goes there.",
            )
            .on_disabled_hover_text(refusal.unwrap_or_default())
            .clicked()
        {
            self.start_cross_probe();
            ui.close();
        }
    }

    /// Show the counterpart of an object of `doc` in the other editor. `jump`: go there and end the tool; else the
    /// keyboard, the active tab and the tool stay where they are. Returns false when there is no counterpart – then
    /// no selection and no view changes, the line in the status bar and in Messages says why.
    pub fn cross_probe(&mut self, doc: &str, from: Picked, jump: bool) -> bool {
        match self.cross_find(doc, from) {
            Ok(found) => {
                let line = self.cross_show(doc, found, jump);
                self.cross_said(format!("{NAME}: {line}"));
                true
            }
            Err(why) => {
                let line = format!("{NAME}: {why}");
                self.toast = Some(crate::toast::Toast::new(
                    line.clone(),
                    crate::toast::ToastKind::Warning,
                ));
                self.cross_said(line);
                false
            }
        }
    }

    fn cross_said(&mut self, line: String) {
        if let Some(ctx) = &self.egui_ctx {
            ctx.data_mut(|d| d.insert_temp(status_id(), line.clone()));
            ctx.request_repaint();
        }
        self.messages.push(line);
    }

    /// The counterpart and – for a sheet – the board it is on.
    fn cross_find(&mut self, doc: &str, from: Picked) -> Result<(String, Found), String> {
        let board = match from {
            Picked::Board(_) => doc.to_string(),
            Picked::Sheet(_) => self
                .cross_board()
                .ok_or("the project has no PCB document")?,
        };
        let p = self.project.as_mut().ok_or("no project is open")?;
        if !p.project.documents.iter().any(|d| d.path == doc) {
            return Err(format!(
                "{} is not a document of the project",
                file_name(doc)
            ));
        }
        let map = p.cross_map(&board)?;
        // a damaged sheet: what is missing is said once, and an answer "no counterpart" names the reason
        for w in map.warnings() {
            crate::cross_select::say_once(&mut self.messages, format!("{NAME}: {w}"));
        }
        let doubt = |why: String| {
            if map.warnings().is_empty() {
                why
            } else {
                format!(
                    "{why} (a sheet is damaged and not everything on it connects, see Messages)"
                )
            }
        };
        let b = match p.boards.get(&board) {
            Some(Ok(lb)) => lb.board(),
            _ => return Err(format!("{board} is not loaded")),
        };
        let found = match from {
            Picked::Board(id) => from_board(&map, b, id).map_err(doubt)?,
            Picked::Sheet(id) => match p.sheets.get(doc) {
                Some(Ok(ed)) => {
                    from_sheet(&map, doc, &ed.sheet, b, file_name(&board), id).map_err(doubt)?
                }
                _ => return Err(format!("{doc} is not loaded")),
            },
        };
        Ok((board, found))
    }

    /// Select, zoom to and dim around what was found. Returns the sentence for the status bar.
    fn cross_show(&mut self, source: &str, (board, found): (String, Found), jump: bool) -> String {
        let docs = self.schematic_docs();
        let mut more_sheets = 0;
        let mut target = board;
        let mut bbox = Rect::EMPTY;
        let mut document = Rect::EMPTY;
        let mut min_side = mm(1.0);
        if let Some(p) = self.project.as_mut() {
            match found.shown {
                Shown::Board(ids) => {
                    if let Some(Ok(lb)) = p.boards.get(&target) {
                        for id in &ids {
                            bbox = bbox.union(tr_render::board_pick::object_box(lb.board(), *id));
                        }
                        document = lb.board().bbox();
                    }
                    p.board_selection.insert(target.clone(), ids);
                    p.board_dim_selection.remove(&target);
                    // shown in the 2D view, like a row of Messages
                    if let Some(v) = p.view3d.get_mut(&target) {
                        v.on = false;
                    }
                }
                Shown::Sheets(objects) => {
                    // the first sheet in project order is shown
                    let on = |d: &String| objects.iter().any(|(x, _)| x == d);
                    let mut sheets = docs.into_iter().filter(on);
                    target = sheets.next().unwrap_or_default();
                    more_sheets = sheets.count();
                    let ids: Vec<SchId> = objects
                        .into_iter()
                        .filter(|(d, _)| *d == target)
                        .map(|(_, id)| id)
                        .collect();
                    if let Some(Ok(ed)) = p.sheets.get(&target) {
                        for id in &ids {
                            bbox = bbox.union(tr_render::pick::object_box(&ed.sheet, *id));
                        }
                        let size = Point::new(ed.sheet.width, ed.sheet.height);
                        document = Rect::new(Point::ORIGIN, size);
                    }
                    min_side = mil(200.0);
                    p.selection.insert(target.clone(), ids);
                }
            }
        }
        if let (Some(ctx), false) = (&self.egui_ctx, bbox.is_empty()) {
            let z = zoom_on(bbox, document, min_side);
            ctx.data_mut(|d| {
                d.insert_temp(
                    egui::Id::new(("zoom_request", target.as_str())),
                    [z.min.x, z.min.y, z.max.x, z.max.y],
                )
            });
            crate::messages::set_focus(
                ctx,
                Some(crate::messages::Focus {
                    doc: target.clone(),
                    bbox,
                    at: bbox.center(),
                    line: usize::MAX,
                }),
            );
        }
        self.cross_select_accept();
        let mut line = format!("{} – shown in {}", found.what, file_name(&target));
        if let Some(more) = found.more {
            line.push_str(&format!(" (also {more})"));
        }
        if more_sheets > 0 {
            let s = if more_sheets == 1 { "" } else { "s" };
            line.push_str(&format!(" (+{more_sheets} more sheet{s})"));
        }
        if jump {
            self.tool = None;
            self.open_document(&target);
            self.active_doc = Some(target);
        } else if !self.reveal_beside(source, &target) {
            line.push_str(" (Ctrl+click to go there)");
        }
        line
    }

    /// Bring the tab of `target` to the front of its part of the window without taking the focus from `source`.
    /// False when it is not open, or open in the same place as `source` – which it would cover.
    fn reveal_beside(&mut self, source: &str, target: &str) -> bool {
        let tab = |d: &str| Tab::Document(d.to_string());
        let (source, target) = (tab(source), tab(target));
        let place = |app: &TracetiumApp, t: &Tab| {
            let w = app.windows.locate(&app.dock, t)?;
            let dock = match w {
                WinRef::Main => &app.dock,
                WinRef::Extra(id) => &app.windows.get(id)?.dock,
            };
            Some((w, dock.find_tab(t)?))
        };
        let Some((window, at)) = place(self, &target) else {
            return false;
        };
        if place(self, &source).is_some_and(|(w, s)| w == window && s.node_path() == at.node_path())
        {
            return false;
        }
        let dock = match window {
            WinRef::Main => Some(&mut self.dock),
            WinRef::Extra(id) => self.windows.get_mut(id).map(|w| &mut w.dock),
        };
        dock.is_some_and(|d| d.set_active_tab(at).is_ok())
    }
}
