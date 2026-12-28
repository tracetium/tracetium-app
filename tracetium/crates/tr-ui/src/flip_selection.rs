//! Edit › Move › Flip Selection on a board: the selected objects go to the other side of the board, mirrored about the
//! middle of everything selected. The middle, the question about locked objects and what counts were measured in the
//! reference tool.

use crate::flip::drawn_box;
use crate::project::{footprint_key, LoadedBoard};
use crate::{pour_edit, TracetiumApp};
use tr_model::units::file_len;
use tr_model::{
    Board, ComponentId, ComponentParts, Coord, Layer, ObjKind, ObjectId, Pad, PadStack, PolygonId,
};

/// The name of the command and of its undo step.
pub const NAME: &str = "Flip Selection";
const HINT: &str =
    "Move the selected objects to the other side of the board, mirrored about their middle";
const NO_BOARD: &str = "Open a board document first.";
const NOTHING: &str = "Select the objects first.";

/// What a flip did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flipped {
    pub count: usize,
    /// Selected objects of kinds that are not flipped.
    pub left: usize,
}

impl Flipped {
    fn text(&self) -> String {
        let objects = |n: usize| match n {
            1 => "1 object".to_string(),
            n => format!("{n} objects"),
        };
        let mut text = format!("{NAME}: {} flipped", objects(self.count));
        if self.left > 0 {
            text += &format!("; {} cannot be flipped and stayed", objects(self.left));
        }
        text
    }
}

/// The objects of `ids` that are flipped: components, free primitives and polygon pours.
pub fn flippable(board: &Board, ids: &[ObjectId]) -> Vec<ObjectId> {
    let free = |id: &ObjectId| {
        let i = id.0;
        match board.kind_of(*id) {
            Some(ObjKind::Component | ObjKind::Polygon) => true,
            // lands of their own on some layers: the PcbDoc writer cannot turn that list round
            Some(ObjKind::Pad) => {
                let p = board.pad(tr_model::PadId(i));
                p.is_some_and(|p| p.component.is_none() && !lands_by_layer(p))
            }
            Some(ObjKind::Region) => {
                let r = board.region(tr_model::RegionId(i));
                r.is_some_and(|r| r.component.is_none() && r.pad.is_none())
            }
            _ => !primitives(board, *id).is_empty(),
        }
    };
    let mut out: Vec<ObjectId> = ids.iter().copied().filter(free).collect();
    out.sort_unstable();
    out.dedup();
    out
}

fn lands_by_layer(p: &Pad) -> bool {
    matches!(&p.stack, PadStack::Through { per_layer, .. } if !per_layer.is_empty())
}

/// The free primitive `id` as a list of one, everything a component owns as the whole list; else nothing.
fn primitives(b: &Board, id: ObjectId) -> ComponentParts {
    let mut out = ComponentParts::default();
    let i = id.0;
    macro_rules! free {
        ($list:ident, $object:expr) => {
            out.$list
                .extend($object.filter(|x| x.component.is_none()).cloned())
        };
    }
    match b.kind_of(id) {
        Some(ObjKind::Component) => out = b.component_parts(ComponentId(i)),
        Some(ObjKind::Pad) => free!(pads, b.pad(tr_model::PadId(i))),
        Some(ObjKind::Via) => free!(vias, b.via(tr_model::ViaId(i))),
        Some(ObjKind::Track) => free!(tracks, b.track(tr_model::TrackId(i))),
        Some(ObjKind::Arc) => free!(arcs, b.arcs().get(tr_model::ArcId(i))),
        Some(ObjKind::Fill) => free!(fills, b.fills().get(tr_model::FillId(i))),
        Some(ObjKind::Region) => free!(regions, b.region(tr_model::RegionId(i))),
        Some(ObjKind::Text) => free!(texts, b.texts().get(tr_model::TextId(i))),
        _ => {}
    }
    out
}

/// The vertical line through the middle of the real edges of the objects, in the directions of the board. Unlike a
/// layer change in Properties, a shown designator or comment counts. The line lies so that points on the grid of the
/// file stay on it.
pub fn selection_axis(board: &Board, ids: &[ObjectId]) -> Option<Coord> {
    let mut r = tr_model::Rect::EMPTY;
    for id in ids {
        r = r.union(match board.polygon(PolygonId(id.0)) {
            Some(p) => p.outline.bbox(),
            None => drawn_box(board, &primitives(board, *id)),
        });
    }
    if r.is_empty() {
        // parts with nothing in them
        let at = |id: &ObjectId| Some(board.component(ComponentId(id.0))?.position);
        ids.iter().filter_map(at).for_each(|p| r.include(p));
    }
    (!r.is_empty()).then(|| file_len(r.min.x + r.max.x) / 2)
}

/// Flips the objects as one undo step; pours are poured again on their new layer when `auto_repour` is on.
pub(crate) fn flip(lb: &mut LoadedBoard, auto_repour: bool, ids: &[ObjectId]) -> Option<Flipped> {
    let objects = flippable(lb.board(), ids);
    let axis = selection_axis(lb.board(), &objects)?;
    let board = lb.board();
    let pour = |id: &ObjectId| board.polygon(PolygonId(id.0)).map(|p| p.id);
    let pours: Vec<PolygonId> = objects.iter().filter_map(pour).collect();
    let last = board.copper_count().saturating_sub(1);
    let change = |b: &mut tr_model::BoardBuilder| {
        for id in &objects {
            b.flip_object(*id, axis);
        }
        for id in &pours {
            let Some(p) = b.polygon_mut(*id) else {
                continue;
            };
            p.outline = p.outline.mirrored_x(axis);
            if let Layer::Copper(i) = p.layer {
                p.layer = Layer::Copper(last.saturating_sub(i));
            }
            p.fill = None;
        }
    };
    let count = objects.len();
    let depth = lb.ed.undo_depth();
    let assoc = crate::assoc_before(lb.board());
    if pours.is_empty() {
        lb.ed.edit_with(NAME, change);
    } else {
        pour_edit::apply(lb, auto_repour, NAME, &pours, change);
    }
    crate::follow_associative_dims(&mut lb.ed, assoc.as_ref(), depth);
    Some(Flipped {
        count,
        left: ids.len().saturating_sub(count),
    })
}

impl TracetiumApp {
    /// The board in front and its selection, or why there is nothing to flip.
    fn flip_front(&self) -> Result<(String, Vec<ObjectId>), &'static str> {
        let doc = self.active_doc.as_ref().ok_or(NO_BOARD)?;
        let p = self.project.as_ref().ok_or(NO_BOARD)?;
        let Some(Ok(lb)) = p.boards.get(doc) else {
            return Err(NO_BOARD);
        };
        if footprint_key(doc).is_some() {
            return Err("A footprint has one side: it is flipped with its component on the board.");
        }
        let sel = p.board_selection.get(doc).cloned().unwrap_or_default();
        match flippable(lb.board(), &sel).is_empty() {
            true => Err(NOTHING),
            false => Ok((doc.clone(), sel)),
        }
    }

    /// The menu entry: Edit › Move and the right-click menu of a board. Returns whether it was clicked.
    pub(crate) fn flip_selection_item(ui: &mut egui::Ui, refused: Option<&str>) -> bool {
        let r = ui
            .add_enabled(refused.is_none(), egui::Button::new(NAME))
            .on_hover_text(HINT)
            .on_disabled_hover_text(refused.unwrap_or_default());
        if r.clicked() {
            ui.close();
        }
        r.clicked()
    }

    pub(crate) fn flip_selection_menu(&mut self, ui: &mut egui::Ui) {
        if Self::flip_selection_item(ui, self.flip_front().err()) {
            self.flip_selection();
        }
        ui.separator();
    }

    /// Flips the selection of the board in front; asks first when a locked object is in it.
    pub(crate) fn flip_selection(&mut self) {
        let (doc, sel) = match self.flip_front() {
            Ok(front) => front,
            Err(why) => return self.messages.push(format!("{NAME}: {why}")),
        };
        let editor = self.project.as_mut().and_then(|p| p.board_editor(&doc));
        let locked = editor.is_some_and(|ed| {
            let pour = |id: &ObjectId| ed.board.polygon(PolygonId(id.0));
            !ed.locked_objects(&sel).is_empty()
                || sel.iter().filter_map(pour).any(|p| p.flags.locked)
        });
        if locked {
            self.flip_ask = Some(doc);
        } else {
            self.flip_now(&doc, &sel);
        }
    }

    fn flip_now(&mut self, doc: &str, sel: &[ObjectId]) {
        let auto = !self.board_defaults.no_auto_repour;
        let Some(Some(Ok(lb))) = self.project.as_mut().map(|p| p.boards.get_mut(doc)) else {
            return;
        };
        if lb.ed.dragging() {
            return;
        }
        let done = flip(lb, auto, sel);
        self.messages.extend(done.map(|d| d.text()));
    }

    /// The question before locked objects are flipped. Yes flips everything and leaves the locks, No flips nothing.
    pub(crate) fn flip_ask_window(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = self.flip_ask.take() else {
            return;
        };
        let sel = match self.flip_front() {
            Ok((front, sel)) if front == doc => sel,
            _ => return, // another document came to the front, or nothing is selected any more
        };
        let (mut open, mut yes, mut no) = (true, false, false);
        let dlg = crate::prompt_window(ui.ctx(), NAME)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                ui.label("Selection includes locked items. Continue?");
                ui.horizontal(|ui| {
                    yes = ui
                        .button("Yes")
                        .on_hover_text("Flip everything, the locked items stay locked (Enter)")
                        .clicked();
                    no = ui.button("No").on_hover_text("Flip nothing").clicked();
                });
                yes |= ui.input(|i| i.key_pressed(egui::Key::Enter));
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if yes {
            self.flip_now(&doc, &sel);
        } else if open && !no {
            self.flip_ask = Some(doc);
        }
    }
}
