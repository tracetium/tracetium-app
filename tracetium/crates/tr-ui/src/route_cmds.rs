//! The Route menu (QUEUE Q-507): Interactive Routing, Un-Route and Fanout.
//!
//! Un-Route removes tracks, arcs and vias with a net as ONE undo step: all of them, those of the selected nets, of the
//! selected connections or of the selected components ([`tr_fanout::unroute`] says which). Locked objects stay and are
//! named in Messages. Pours, fills, regions and copper without a net are never removed; the pours are not poured again.
//!
//! UNVERIFIED: the commands of the reference tool ask for a click where these take the selection, and what it does with
//! copper without a net was not measured.

pub mod fanout;

use crate::messages::{Message, Target};
use crate::project::{footprint_key, LoadedBoard};
use crate::{Tool, TracetiumApp};
use std::collections::BTreeSet;
use tr_fanout::unroute::{find, routing, Found, Scope};
use tr_model::units::Rect;
use tr_model::{Board, ComponentId, NetId, ObjKind, ObjectId, PadId};

const NO_BOARD: &str = "Open a board first.";
const NO_ROUTING: &str = "A footprint has no routing.";

/// Route › Un-Route › …
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnRoute {
    All,
    Net,
    Connection,
    Component,
}

impl UnRoute {
    /// The commands in the order of the menu.
    pub const ALL: [UnRoute; 4] = [
        UnRoute::All,
        UnRoute::Net,
        UnRoute::Connection,
        UnRoute::Component,
    ];
    /// The menu item.
    pub fn label(self) -> &'static str {
        match self {
            UnRoute::All => "All",
            UnRoute::Net => "Net",
            UnRoute::Connection => "Connection",
            UnRoute::Component => "Component",
        }
    }
    /// Name of the undo step and head of the Messages lines.
    pub fn name(self) -> &'static str {
        match self {
            UnRoute::All => "Un-Route All",
            UnRoute::Net => "Un-Route Net",
            UnRoute::Connection => "Un-Route Connection",
            UnRoute::Component => "Un-Route Component",
        }
    }
    fn hint(self) -> &'static str {
        match self {
            UnRoute::All => {
                "Remove every track, arc and via with a net. Locked ones, pours, fills and regions stay."
            }
            UnRoute::Net => "Remove all tracks, arcs and vias of the nets of the selected objects.",
            UnRoute::Connection => {
                "Remove the selected tracks, arcs and vias with everything up to the next pads or branches."
            }
            UnRoute::Component => {
                "Remove the connections that start at the pads of the selected components, each up to the next pad or branch."
            }
        }
    }
}

/// What an entry of the right-click menu of a board asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    UnRoute(UnRoute),
    Fanout,
}

/// The entries of this menu in the right-click menu of the board `doc` with the selection `sel`: the commands `cmds`
/// under their full names and, with `fan`, Fanout…. They are the commands of the Route menu and refuse for the same
/// reasons; an entry that cannot work is disabled and says why.
pub(crate) fn context_entries(
    ui: &mut egui::Ui,
    doc: &str,
    b: &Board,
    sel: &[ObjectId],
    cmds: &[UnRoute],
    fan: bool,
) -> Option<Pick> {
    let footprint = footprint_key(doc).map(|_| NO_ROUTING);
    let mut out = None;
    let mut entry = |ui: &mut egui::Ui, text: &str, hint: &str, no: Option<&str>, pick: Pick| {
        let item = ui.add_enabled(no.is_none(), egui::Button::new(text));
        let item = item.on_hover_text(hint);
        if item
            .on_disabled_hover_text(no.unwrap_or_default())
            .clicked()
        {
            out = Some(pick);
            ui.close();
        }
    };
    for cmd in cmds {
        let no = footprint.or(scope(b, sel, *cmd).err());
        entry(ui, cmd.name(), cmd.hint(), no, Pick::UnRoute(*cmd));
    }
    if fan {
        let no = footprint.or(fanout::refused(b, sel));
        entry(ui, fanout::ITEM, fanout::HINT, no, Pick::Fanout);
    }
    out
}

/// The components among `sel`, also those a selected pad belongs to.
fn components(b: &Board, sel: &[ObjectId]) -> BTreeSet<ComponentId> {
    let of = |id: &ObjectId| match b.kind_of(*id)? {
        ObjKind::Component => Some(ComponentId(id.0)),
        ObjKind::Pad => b.pad(PadId(id.0))?.component,
        _ => None,
    };
    sel.iter().filter_map(of).collect()
}

/// What `cmd` works on with the selection `sel`, or why it cannot.
pub fn scope(b: &Board, sel: &[ObjectId], cmd: UnRoute) -> Result<Scope, &'static str> {
    match cmd {
        UnRoute::All => Ok(Scope::All),
        UnRoute::Net => {
            let of = |id: &ObjectId| match b.kind_of(*id)? {
                ObjKind::Pad => b.pad(PadId(id.0))?.net,
                _ => routing(b, *id).map(|r| r.0),
            };
            let nets: BTreeSet<NetId> = sel.iter().filter_map(of).collect();
            if nets.is_empty() {
                return Err("Select a track, arc, via or pad of the net first.");
            }
            Ok(Scope::Nets(nets))
        }
        UnRoute::Connection => {
            let seeds: Vec<ObjectId> = sel
                .iter()
                .copied()
                .filter(|id| routing(b, *id).is_some())
                .collect();
            if seeds.is_empty() {
                return Err("Select a track, arc or via of the connection first.");
            }
            Ok(Scope::Connections(seeds))
        }
        UnRoute::Component => {
            let c = components(b, sel);
            if c.is_empty() {
                return Err("Select a component first.");
            }
            Ok(Scope::Components(c))
        }
    }
}

/// "2 tracks, 1 arc and 3 vias".
fn count(b: &Board, ids: &[ObjectId]) -> String {
    let n = |k: ObjKind| ids.iter().filter(|id| b.kind_of(**id) == Some(k)).count();
    let mut parts: Vec<String> = [
        (n(ObjKind::Track), "track"),
        (n(ObjKind::Arc), "arc"),
        (n(ObjKind::Via), "via"),
    ]
    .into_iter()
    .filter(|(n, _)| *n > 0)
    .map(|(n, what)| format!("{n} {what}{}", if n == 1 { "" } else { "s" }))
    .collect();
    match parts.pop() {
        None => "nothing".into(),
        Some(last) if parts.is_empty() => last,
        Some(last) => format!("{} and {last}", parts.join(", ")),
    }
}

/// A Messages row that shows and selects `ids` on the board `doc`.
pub(crate) fn row(doc: &str, b: &Board, text: String, ids: &[ObjectId]) -> Message {
    let mut bbox = Rect::EMPTY;
    for id in ids {
        bbox = bbox.union(tr_render::board_pick::object_box(b, *id));
    }
    Message {
        text,
        target: (!bbox.is_empty()).then(|| Target::Board {
            doc: doc.to_string(),
            at: bbox.center(),
            bbox,
            layer: None,
            objects: ids.to_vec(),
        }),
    }
}

impl TracetiumApp {
    /// The board in front, or why the commands of this menu do not work here.
    pub(crate) fn route_front(&self) -> Result<(String, &LoadedBoard), &'static str> {
        let doc = self.active_doc.as_ref().ok_or(NO_BOARD)?;
        let p = self.project.as_ref().ok_or(NO_BOARD)?;
        let Some(Ok(lb)) = p.boards.get(doc) else {
            return Err(NO_BOARD);
        };
        if footprint_key(doc).is_some() {
            return Err(NO_ROUTING);
        }
        Ok((doc.clone(), lb))
    }

    pub(crate) fn route_selection(&self, doc: &str) -> &[ObjectId] {
        self.project
            .as_ref()
            .and_then(|p| p.board_selection.get(doc))
            .map_or(&[], Vec::as_slice)
    }

    fn unroute_scope(&self, cmd: UnRoute) -> Result<(String, Scope), &'static str> {
        let (doc, lb) = self.route_front()?;
        let s = scope(lb.board(), self.route_selection(&doc), cmd)?;
        Ok((doc, s))
    }

    /// The Route menu.
    pub(crate) fn route_menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Route", |ui| {
            let front = self.route_front().err();
            if ui
                .add_enabled(
                    front.is_none(),
                    egui::Button::new("Interactive Routing  Ctrl+W"),
                )
                .on_disabled_hover_text(front.unwrap_or_default())
                .clicked()
            {
                self.tool = Some(Tool::BoardRoute);
                ui.close();
            }
            ui.separator();
            ui.menu_button("Un-Route", |ui| {
                for cmd in UnRoute::ALL {
                    let refused = self.unroute_scope(cmd).err();
                    if ui
                        .add_enabled(refused.is_none(), egui::Button::new(cmd.label()))
                        .on_hover_text(cmd.hint())
                        .on_disabled_hover_text(refused.unwrap_or_default())
                        .clicked()
                    {
                        self.unroute(cmd);
                        ui.close();
                    }
                }
            });
            let refused = self.fanout_refused();
            if ui
                .add_enabled(refused.is_none(), egui::Button::new(fanout::ITEM))
                .on_hover_text(fanout::HINT)
                .on_disabled_hover_text(refused.unwrap_or_default())
                .clicked()
            {
                self.open_fanout();
                ui.close();
            }
        });
    }

    /// An entry of the right-click menu of the board in front.
    pub(crate) fn route_pick(&mut self, pick: Pick) {
        match pick {
            Pick::UnRoute(cmd) => self.unroute(cmd),
            Pick::Fanout => self.open_fanout(),
        }
    }

    /// Route › Un-Route on the board in front, as one undo step.
    pub fn unroute(&mut self, cmd: UnRoute) {
        let name = cmd.name();
        let (doc, scope) = match self.unroute_scope(cmd) {
            Ok(x) => x,
            Err(why) => return self.messages.push(format!("{name}: {why}")),
        };
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let Some(ed) = p.board_editor(&doc).filter(|ed| !ed.dragging()) else {
            return;
        };
        let Found { remove, locked } = find(&ed.board, &scope);
        let mut text = if remove.is_empty() {
            format!("{name}: no routing to remove")
        } else {
            format!("{name}: {} removed", count(&ed.board, &remove))
        };
        if !locked.is_empty() {
            text += &format!("; {} locked, not removed", count(&ed.board, &locked));
        }
        if !remove.is_empty() {
            ed.edit_with(name, |b| {
                for id in &remove {
                    b.remove(*id);
                }
            });
        }
        let message = row(&doc, &ed.board, text, &locked);
        if let Some(s) = p.board_selection.get_mut(&doc) {
            s.retain(|id| remove.binary_search(id).is_err());
        }
        self.push_message_at(message);
    }
}
