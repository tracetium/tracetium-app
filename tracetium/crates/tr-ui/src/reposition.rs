//! Tools › Component Placement › Reposition Selected Components (Q-482): the selected components of a board come to the
//! cursor one after another, in the order they were selected; a click puts one down and brings the next one.
//!
//! The whole command is ONE undo step: the first component put down makes the step, the following ones join it. The
//! step is complete after every click, so nothing is left to finish when another tool, tab or window takes over.
//!
//! Measured on the reference tool: the cursor holds the reference point; Esc and a right-click both end the command and
//! keep what was put down; Space turns the component on the cursor by 90 degrees, L brings it to the other side,
//! mirrored about the vertical line through the cursor; locked components are asked about before the first one.
//!
//! OUR choices, not measured: Esc at that question ends the command; Shift+Space turns clockwise; a component is always
//! taken up unturned; on a polar grid it faces the grid's origin, as after a drag. The reference tool asks about locked
//! components only while its preference to protect them is on; here is no such preference, and a lock always counts.
//! Routed tracks do not follow.

use crate::project::LoadedBoard;
use tr_model::grid::{polar_rotation_at, snap_point_guided};
use tr_model::units::{norm_deg, Coord, Point};
use tr_model::{Board, Component, ComponentId, ObjKind, ObjectId};
use tr_render::View;

/// The command's name: menu item, tool, undo step and the head of its Messages lines.
pub const NAME: &str = "Reposition Selected Components";

/// Hover text of the command in the menus.
pub const HINT: &str = "The selected components come to the cursor one after another, in the order they were selected. Click or Enter puts one down, Space turns it, L brings it to the other side, Esc or a right-click ends. One undo step. Routed tracks do not follow.";

/// Range in which a snap guide catches the reference point, in screen points (as for the other tools).
const GUIDE_RANGE: f64 = 8.0;

/// The command while it runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    /// The board it works on; on any other one the command does nothing.
    doc: String,
    /// The components with their designators, in the order they come.
    queue: Vec<(ComponentId, String)>,
    /// The one on the cursor.
    at: usize,
    /// It goes to the other side, before it is turned.
    flipped: bool,
    /// Its quarter turns counter-clockwise.
    turns: u8,
    /// Where its reference point would go (`None`: the pointer is not over the board).
    to: Option<Point>,
    placed: usize,
    /// Components that were gone or locked by the time their turn came.
    skipped: usize,
    /// Selected components that were locked at the start and may be moved.
    locked: Vec<ComponentId>,
    /// The question about them is open.
    asking: bool,
    /// The editor's (edit count, undo depth) right after our undo step: while both are the same, the last step is ours.
    step: Option<(u64, usize)>,
}

/// The components among `ids` with their designators, in their order.
fn chosen(board: &Board, ids: &[ObjectId]) -> Vec<(ComponentId, String)> {
    let mut out: Vec<(ComponentId, String)> = Vec::new();
    let comps = ids
        .iter()
        .filter(|i| board.kind_of(**i) == Some(ObjKind::Component))
        .filter_map(|i| board.component(ComponentId(i.0)));
    for c in comps {
        if !out.iter().any(|(id, _)| *id == c.id) {
            out.push((c.id, c.designator.clone()));
        }
    }
    out
}

/// Why the command cannot run on this selection (`None` = it can).
pub fn refused(board: &Board, ids: &[ObjectId]) -> Option<String> {
    let none = chosen(board, ids).is_empty();
    none.then(|| "select the components to reposition first".into())
}

/// Takes up the first component of the board `doc`, or says why the command cannot run on this selection.
pub fn start(doc: &str, board: &Board, ids: &[ObjectId]) -> Result<Session, String> {
    if let Some(why) = refused(board, ids) {
        return Err(why);
    }
    let queue = chosen(board, ids);
    let is_locked = |id: &ComponentId| board.component(*id).is_some_and(|c| c.locked);
    let locked: Vec<ComponentId> = queue.iter().map(|q| q.0).filter(is_locked).collect();
    Ok(Session {
        doc: doc.to_string(),
        queue,
        at: 0,
        flipped: false,
        turns: 0,
        to: None,
        placed: 0,
        skipped: 0,
        asking: !locked.is_empty(),
        locked,
        step: None,
    })
}

/// The move of the component on the cursor.
struct Target {
    id: ComponentId,
    to: Point,
    delta: Point,
    /// Mirrored about the vertical line through `to`, onto the other side.
    flipped: bool,
    /// Then the turn about `to` in degrees counter-clockwise.
    turn: f64,
    /// The rotation it ends with, where a polar grid gave it.
    rotation: Option<f64>,
}

impl Session {
    /// The component on the cursor. One that is gone or was locked meanwhile is passed over.
    fn current(&mut self, board: &Board) -> Option<ComponentId> {
        while let Some((id, _)) = self.queue.get(self.at) {
            let free = |c: &Component| !c.locked || self.locked.contains(id);
            if board.component(*id).is_some_and(free) {
                return Some(*id);
            }
            self.skipped += 1;
            self.next();
        }
        None
    }

    fn next(&mut self) {
        self.at += 1;
        (self.flipped, self.turns) = (false, 0);
    }

    fn target(&self, board: &Board) -> Option<Target> {
        if self.asking {
            return None;
        }
        let (id, _) = self.queue.get(self.at)?;
        let to = self.to?;
        let c = board.component(*id)?;
        let own = f64::from(self.turns) * 90.0;
        // the rotation it has before its turn
        let base = if self.flipped {
            norm_deg(180.0 - c.rotation)
        } else {
            c.rotation
        };
        let facing = polar_rotation_at(&board.grids_or_default(), to);
        let rotation = facing.map(|a| norm_deg((a * 1000.0).round() / 1000.0 + own));
        Some(Target {
            id: *id,
            to,
            delta: to - c.position,
            flipped: self.flipped,
            turn: rotation.map_or(own, |a| norm_deg(a - base)),
            rotation,
        })
    }

    /// Puts the component on the cursor down at `to` and takes up the next one. `file_grid`: turned coordinates go
    /// onto the resolution of a PcbDoc.
    pub fn place(&mut self, lb: &mut LoadedBoard, to: Point, file_grid: bool) {
        self.to = Some(to);
        if self.current(lb.board()).is_none() {
            return;
        }
        let Some(t) = self.target(lb.board()) else {
            return;
        };
        self.placed += 1;
        self.next();
        if t.delta == Point::ORIGIN && t.turn == 0.0 && !t.flipped {
            return;
        }
        let before = crate::assoc_before(lb.board());
        let edit = |b: &mut tr_model::BoardBuilder| {
            b.translate(t.id, t.delta);
            if t.flipped {
                b.flip_component(t.id, t.to.x);
            }
            if t.turn != 0.0 {
                b.rotate_component(t.id, t.to, t.turn);
            }
            if let (Some(a), Some(c)) = (t.rotation, b.component_mut(t.id)) {
                c.rotation = a;
            }
            if t.rotation.is_some() && file_grid {
                tr_io_refeda::pcbwrite::snap_component_to_file_grid(b, t.id);
            }
        };
        let now = (lb.ed.edit_count(), lb.ed.undo_depth());
        if self.step == Some(now) {
            lb.ed.amend_last(edit);
        } else {
            lb.ed.edit_with(NAME, edit);
        }
        let depth = lb.ed.undo_depth();
        self.step = Some((lb.ed.edit_count(), depth));
        crate::follow_associative_dims(&mut lb.ed, before.as_ref(), depth - 1);
    }

    /// Turns the component on the cursor by 90°.
    pub fn turn(&mut self, clockwise: bool) {
        self.turns = (self.turns + if clockwise { 3 } else { 1 }) % 4;
    }

    /// Brings the component on the cursor to the other side as it lies there: a turn it has shows mirrored.
    pub fn flip(&mut self) {
        self.flipped = !self.flipped;
        self.turns = (4 - self.turns) % 4;
    }

    /// The answer to the question about the locked components: they come along, or they stay out.
    pub fn answer(&mut self, move_locked: bool) {
        self.asking = false;
        if !move_locked {
            let locked = std::mem::take(&mut self.locked);
            self.queue.retain(|(id, _)| !locked.contains(id));
        }
    }

    /// The Messages line at the end.
    pub fn text(&self) -> String {
        let mut s = format!("{NAME}: {} put down", self.placed);
        if self.skipped > 0 {
            s += &format!(", {} skipped", self.skipped);
        }
        match self.queue.len().saturating_sub(self.at) {
            0 => s,
            n => format!("{s}, ended before the other {n}"),
        }
    }

    /// The status bar: which component is on the cursor and the keys.
    pub fn status(&self) -> String {
        if self.asking {
            return "Reposition: some of the components are locked – answer the question".into();
        }
        let name = self.queue.get(self.at).map_or("", |q| q.1.as_str());
        format!(
            "Reposition {name} ({} of {}) · click / Enter puts it down · Space / Shift+Space turn · L other side · Esc / right-click ends",
            self.at + 1,
            self.queue.len()
        )
    }
}

/// What happened over the board in this frame.
pub(crate) struct Input<'a> {
    /// The board under the pointer.
    pub doc: &'a str,
    /// The pointer on the board, not snapped.
    pub pointer: Option<Point>,
    /// Click or Enter.
    pub put: bool,
    /// Right-click.
    pub end: bool,
    /// The board comes from a PcbDoc.
    pub file_grid: bool,
}

/// The question about the locked components; `false` = the command ends.
fn ask(ctx: &egui::Context, s: &mut Session) -> bool {
    let name = |id: &ComponentId| s.queue.iter().find(|q| q.0 == *id).map(|q| q.1.clone());
    let locked: Vec<String> = s.locked.iter().filter_map(name).collect();
    let mut open = true;
    let mut answer = None;
    let dlg = crate::prompt_window(ctx, NAME)
        .id(egui::Id::new("reposition_locked"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .show(ctx, |ui| {
            let names = crate::arrange::names(&locked);
            ui.label(format!(
                "Some of the selected components are locked: {names}"
            ));
            ui.label("Reposition them too? They stay locked.");
            ui.horizontal(|ui| {
                if ui.button("Yes").clicked() {
                    answer = Some(true);
                }
                if ui.button("No").on_hover_text("Only the others").clicked() {
                    answer = Some(false);
                }
            });
        });
    crate::esc_closes(ctx, &dlg, &mut open);
    if let Some(a) = answer {
        s.answer(a);
    }
    open
}

/// One frame of the tool. Gives the Messages line when the command is over.
pub(crate) fn frame(
    ui: &egui::Ui,
    s: &mut Session,
    lb: &mut LoadedBoard,
    view: &View,
    input: &Input<'_>,
) -> Option<String> {
    if s.doc != input.doc {
        return None;
    }
    if s.asking {
        let goes_on = ask(ui.ctx(), s) && (s.asking || !s.queue.is_empty());
        return (!goes_on).then(|| s.text());
    }
    let range = ((GUIDE_RANGE / view.scale) as Coord).max(1);
    let board = lb.board();
    s.to = input.pointer.map(|p| {
        let grids = board.grids_or_default();
        snap_point_guided(&grids, board.guides(), p, true, range)
    });
    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
    if s.current(board).is_none() || input.end || escape {
        return Some(s.text());
    }
    let key = |k, m| ui.input(|i| i.modifiers == m && i.key_pressed(k));
    let typing = ui.ctx().egui_wants_keyboard_input();
    if !typing && key(egui::Key::Space, egui::Modifiers::NONE) {
        s.turn(false);
    }
    if !typing && key(egui::Key::Space, egui::Modifiers::SHIFT) {
        s.turn(true);
    }
    if !typing && key(egui::Key::L, egui::Modifiers::NONE) {
        s.flip();
    }
    if let (Some(to), true) = (s.to, input.put) {
        s.place(lb, to, input.file_grid);
    }
    s.current(lb.board()).is_none().then(|| s.text())
}

/// Lets the connection lines follow the component on the cursor while `paint` draws them: the editor shows it as being
/// dragged, the board itself does not change. A turn shows in the lines only when the component is put down.
pub(crate) fn while_lifted(
    tool: Option<&crate::Tool>,
    doc: &str,
    lb: &mut crate::project::LoadedBoard,
    paint: impl FnOnce(&crate::project::LoadedBoard),
) {
    let target = match tool {
        Some(crate::Tool::BoardReposition(s)) if s.doc == doc && !lb.ed.dragging() => {
            s.target(&lb.ed.board)
        }
        _ => None,
    };
    let Some(t) = target else {
        return paint(lb);
    };
    lb.ed.drag_begin(&[t.id.into()], NAME);
    lb.ed.drag_to(t.delta);
    paint(lb);
    lb.ed.drag_cancel();
}

/// The component on the cursor: its box, turned as it will be put down, and its designator.
pub(crate) fn paint(painter: &egui::Painter, view: &View, doc: &str, board: &Board, s: &Session) {
    if s.doc != doc {
        return;
    }
    let Some(t) = s.target(board) else {
        return;
    };
    let r = tr_render::board_pick::component_box(board, t.id);
    let color = tr_render::board_pick::selection_color();
    let at = view.to_screen(t.to);
    let cross = 5.0;
    let line = egui::Stroke::new(1.5, color);
    painter.line_segment(
        [at - egui::vec2(cross, 0.0), at + egui::vec2(cross, 0.0)],
        line,
    );
    painter.line_segment(
        [at - egui::vec2(0.0, cross), at + egui::vec2(0.0, cross)],
        line,
    );
    let mut low = at.y;
    if !r.is_empty() {
        let corner = |x, y| {
            let p = Point::new(x, y) + t.delta;
            let p = if t.flipped { p.mirrored_x(t.to.x) } else { p };
            view.to_screen(p.rotated(t.to, t.turn))
        };
        let corners = vec![
            corner(r.min.x, r.min.y),
            corner(r.max.x, r.min.y),
            corner(r.max.x, r.max.y),
            corner(r.min.x, r.max.y),
        ];
        low = corners.iter().fold(low, |y, c| y.max(c.y));
        painter.add(egui::Shape::closed_line(corners, line));
    }
    let name = s.queue.get(s.at).map_or("", |q| q.1.as_str());
    let font = egui::FontId::proportional(13.0);
    // the tool's name stands above the pointer
    let below = egui::pos2(at.x, low + 4.0);
    painter.text(below, egui::Align2::CENTER_TOP, name, font, color);
}

impl crate::TracetiumApp {
    /// Another document in front ends the command: a click there must not move a component of that board.
    pub(crate) fn end_reposition_elsewhere(&mut self) {
        let said = match &self.tool {
            Some(crate::Tool::BoardReposition(s)) if self.active_doc.as_ref() != Some(&s.doc) => {
                format!("{} – another document is in front", s.text())
            }
            _ => return,
        };
        self.tool = None;
        self.messages.push(said);
    }

    /// Starts the command on the selection of the active board.
    pub(crate) fn reposition_selected(&mut self) {
        let started = self.active_board.as_deref().and_then(|doc| {
            let p = self.project.as_ref()?;
            let lb = p.boards.get(doc)?.as_ref().ok()?;
            let ids = p.board_selection.get(doc).map(Vec::as_slice);
            Some(start(doc, lb.board(), ids.unwrap_or_default()))
        });
        match started {
            Some(Ok(session)) => self.tool = Some(crate::Tool::BoardReposition(session)),
            Some(Err(why)) => self.messages.push(format!("{NAME}: {why}")),
            None => {}
        }
    }
}
