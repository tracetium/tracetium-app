//! Tools › Cross Select Mode (QUEUE Q-233): what is selected on a sheet is selected on the board too, and back. No
//! view moves, nothing is dimmed, no document is edited and the keyboard stays.
//!
//! There are many ways to select (click, window, Ctrl + A, Find Similar, a palette row), so none of them is asked: at
//! the end of a frame the selections are compared with the ones carried over last. The side that differs is carried
//! over, and what was written counts as seen, so it never comes back as a change of the other side.
//!
//! Parts stand for components, pins for pads, and everything on a net for the copper of the net; the areas of a net
//! only when it has nothing else. Of several boards the one used last takes part; changing to another one carries
//! nothing until something is selected. The order of the selection stays. The selections of all sheets count together; the
//! ones the board has given end when the user selects something on a sheet. A document that is not open gets the selection when
//! it is opened. (All sheets of the project are read for the first selection: their connections need them.)
use crate::cross_probe::{copper_of, net_of};
use crate::project::OpenProject;
use crate::TracetiumApp;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use tr_conn::cross::{CrossMap, SheetObject};
use tr_model::sch::{SchId, SchKind};
use tr_model::{Board, ComponentId, NetId, ObjKind, ObjectId, PadId};

pub const NAME: &str = "Cross Select Mode";

/// The selections as they were carried over last.
#[derive(Debug, Clone, Default)]
pub(crate) struct Seen {
    sheets: HashMap<String, Vec<SchId>>,
    /// The board that takes part, and its selection.
    board: Option<String>,
    objects: Vec<ObjectId>,
    /// The sheets have their selection from the board, not from the user.
    from_board: bool,
}

impl Seen {
    fn of(p: &OpenProject, board: Option<String>) -> Seen {
        let objects = board.as_ref().and_then(|b| p.board_selection.get(b));
        Seen {
            sheets: (p.selection.iter())
                .filter(|(_, ids)| !ids.is_empty())
                .map(|(d, ids)| (d.clone(), ids.clone()))
                .collect(),
            objects: objects.cloned().unwrap_or_default(),
            board,
            from_board: false,
        }
    }

    fn sheets_differ(&self, p: &OpenProject) -> bool {
        let mut now = p.selection.iter().filter(|(_, ids)| !ids.is_empty());
        now.clone().count() != self.sheets.len()
            || now.any(|(d, ids)| self.sheets.get(d) != Some(ids))
    }

    fn board_differs(&self, p: &OpenProject) -> bool {
        let now = self.board.as_ref().and_then(|b| p.board_selection.get(b));
        now.map(Vec::as_slice).unwrap_or_default() != self.objects
    }
}

/// `list` without repeats, in its order.
fn once<T: Copy + Eq + Hash>(list: impl IntoIterator<Item = T>) -> Vec<T> {
    let mut seen = HashSet::new();
    list.into_iter().filter(|x| seen.insert(*x)).collect()
}

/// Add a line to Messages unless it is there.
pub(crate) fn say_once(messages: &mut Vec<String>, line: String) {
    if !messages.contains(&line) {
        messages.push(line);
    }
}

/// What stands on the board for the selected objects of sheets. `is_pin`: a pin without a pad on the board stands for
/// nothing, not for the net it is on.
fn on_board<'a>(
    m: &CrossMap,
    b: &Board,
    selected: impl Iterator<Item = (&'a str, SchId)>,
    is_pin: impl Fn(&str, SchId) -> bool,
) -> Vec<ObjectId> {
    enum Part {
        Objects(Vec<ObjectId>),
        Net(NetId),
    }
    let mut parts = Vec::new();
    let mut nets = HashSet::new();
    for (doc, id) in selected {
        let mut own: Vec<ObjectId> = (m.components_of_part(doc, id).iter())
            .map(|c| (*c).into())
            .collect();
        own.extend(m.pads_of_pin(doc, id).iter().map(|p| ObjectId::from(*p)));
        if !own.is_empty() {
            parts.push(Part::Objects(own));
        } else if !is_pin(doc, id) {
            let named = m.nets_of_object(doc, id).iter();
            let new = named.filter_map(|n| m.board_net(n).filter(|n| nets.insert(*n)));
            parts.extend(new.map(Part::Net));
        }
    }
    let mut copper = copper_of(b, &nets);
    once(parts.into_iter().flat_map(|p| match p {
        Part::Objects(ids) => ids,
        Part::Net(n) => copper.remove(&n).unwrap_or_default(),
    }))
}

/// What stands on the sheets for the selected objects of the board.
fn on_sheets(m: &CrossMap, b: &Board, selected: &[ObjectId]) -> HashMap<String, Vec<SchId>> {
    let mut nets = HashSet::new();
    let mut found: Vec<&SheetObject> = Vec::new();
    for id in selected {
        let owner = |p: PadId| b.pad(p).and_then(|p| p.component);
        found.extend(match b.kind_of(*id) {
            Some(ObjKind::Component) => m.parts_of_component(ComponentId(id.0)),
            Some(ObjKind::Pad) if owner(PadId(id.0)).is_some() => m.pins_of_pad(PadId(id.0)),
            _ => match net_of(b, *id).filter(|n| nets.insert(*n)) {
                Some(n) => m.objects_of_net(b.net_name(Some(n)).unwrap_or_default()),
                None => &[],
            },
        });
    }
    let mut out: HashMap<String, Vec<SchId>> = HashMap::new();
    for (doc, id) in once(found) {
        out.entry(doc.clone()).or_default().push(*id);
    }
    out
}

impl TracetiumApp {
    /// The entry of the Tools menu.
    pub(crate) fn cross_select_menu(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(&mut self.autosave.prefs.cross_select, NAME)
            .on_hover_text(
                "Parts, pins and nets selected on a schematic are selected on the board too, and the other way round. The views stay where they are.",
            );
    }

    /// The selections as they are now count as carried over: another command has set them.
    pub(crate) fn cross_select_accept(&mut self) {
        let board = self.cross_select_board();
        if let Some(p) = self.project.as_mut() {
            if p.cross_seen.is_some() {
                p.cross_seen = Some(Seen::of(p, board));
            }
        }
    }

    /// The board that takes part: as for Cross Probe, but only one that is open.
    fn cross_select_board(&self) -> Option<String> {
        let open = self.open_document_tabs();
        self.cross_board().filter(|b| open.contains(b))
    }

    /// End of a frame: carry a changed selection over to the other side.
    pub(crate) fn cross_select_sync(&mut self, ctx: &egui::Context) {
        if !self.autosave.prefs.cross_select {
            if let Some(p) = self.project.as_mut() {
                p.cross_seen = None;
            }
            return;
        }
        let board = self.cross_select_board();
        let docs = self.schematic_docs();
        let sheet_open = (self.open_document_tabs().iter()).any(|d| docs.contains(d));
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let Some(seen) = p.cross_seen.as_mut() else {
            p.cross_seen = Some(Seen::of(p, board));
            return;
        };
        if seen.board != board {
            // the selection another board had before is not a new one
            let now = board.as_ref().and_then(|b| p.board_selection.get(b));
            seen.objects = now.cloned().unwrap_or_default();
            seen.board = board.clone();
        }
        let seen = seen.clone();
        let (sheets, objects) = (seen.sheets_differ(p), seen.board_differs(p));
        let Some(board) = board.filter(|_| sheets || objects) else {
            return;
        };
        let to_sheets = objects && (!sheets || self.active_doc.as_ref() == Some(&board));
        if to_sheets && !sheet_open {
            return;
        }
        if !to_sheets && seen.from_board {
            p.selection
                .retain(|d, ids| seen.sheets.get(d).is_none_or(|before| before != ids));
        }
        if let Err(why) = self.cross_carry(&docs, &board, to_sheets) {
            say_once(&mut self.messages, format!("{NAME}: {why}"));
        }
        self.cross_select_accept();
        if let Some(seen) = self.project.as_mut().and_then(|p| p.cross_seen.as_mut()) {
            seen.from_board = to_sheets;
        }
        ctx.request_repaint();
    }

    /// Replace the selection of the sheets by that of the board, or the other way round.
    fn cross_carry(&mut self, docs: &[String], board: &str, to_sheets: bool) -> Result<(), String> {
        let p = self.project.as_mut().ok_or("no project is open")?;
        let any = |ids: Option<&Vec<SchId>>| ids.is_some_and(|ids| !ids.is_empty());
        let empty = if to_sheets {
            (p.board_selection.get(board)).is_none_or(Vec::is_empty)
        } else {
            !docs.iter().any(|d| any(p.selection.get(d)))
        };
        // nothing selected needs no mapping
        let map = if empty {
            Default::default()
        } else {
            p.cross_map(board)?
        };
        for w in map.warnings() {
            say_once(&mut self.messages, format!("{NAME}: {w}"));
        }
        let Some(Ok(lb)) = p.boards.get(board) else {
            return Err(format!("{board} is not loaded"));
        };
        if to_sheets {
            let ids = p.board_selection.get(board);
            let ids = ids.map(Vec::as_slice).unwrap_or_default();
            let mut found = on_sheets(&map, lb.board(), ids);
            for d in docs {
                let ids = found.remove(d).unwrap_or_default();
                p.selection.insert(d.clone(), ids);
            }
        } else {
            let selected = docs.iter().flat_map(|d| {
                let ids = p.selection.get(d).into_iter().flatten();
                ids.map(move |id| (d.as_str(), *id))
            });
            let is_pin = |d: &str, id: SchId| match p.sheets.get(d) {
                Some(Ok(ed)) => ed.sheet.get(id).is_some_and(|o| o.kind == SchKind::Pin),
                _ => false,
            };
            let ids = on_board(&map, lb.board(), selected, is_pin);
            p.board_selection.insert(board.to_string(), ids);
            p.board_dim_selection.remove(board);
        }
        Ok(())
    }
}
