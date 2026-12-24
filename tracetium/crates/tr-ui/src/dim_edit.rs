//! QUEUE Q-113 (Q-076 / Q-024 leftovers, P-pcb-0415 / P-pcb-0418): editing a board's LINEAR dimension on the canvas
//! and the two commands around associative dimensions.
//!
//! - Handles of the one selected linear dimension (reference documentation: "Linear A/B text position + extension
//!   length, C/D start/end reference"): A on the dimension line – dragging it moves the line with its centred text
//!   (the extension lines grow / shrink); C / D on the two reference points – dragging one moves that end; dropped on a
//!   pad centre / track end / track it ATTACHES there (the dimension becomes associative: it follows that object),
//!   dropped on free space it is DETACHED (a free point). One undo step "Edit Dimension"; Esc / right-click puts it
//!   back. The other reference keeps its state.
//! - Delete of a pad / track an associative dimension references asks first ("Deleting a referenced object prompts
//!   whether to delete the dimension; if kept it becomes non-referenced"): Yes = the dimensions go too, No = they stay
//!   with those references detached, Cancel = nothing – Yes / No are ONE undo step with the delete.
//! - Tools › Convert › Explode Dimension to Free Primitives: the selected dimensions (or the one clicked next) become
//!   free tracks + a free string on the dimension's layer (ONE undo step; "regroup only via Undo"). The string keeps the
//!   dimension's font (stroke or TrueType – Q-131; the writer stores both).

use tr_io_refeda::pcbdoc::{self as pd, DimAttach, LinearHandles};
use tr_model::units::{Coord, Point};

/// Which handle of a linear dimension.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handle {
    /// A: the dimension line (with its text).
    Line,
    /// C / D: reference 0 / 1.
    Ref(usize),
    /// B (Q-131): the value text alone – dropped, the dimension's Text Position becomes Manual.
    Text,
}

/// A handle of a linear dimension being dragged.
#[derive(Debug, Clone, PartialEq)]
pub struct DimDrag {
    pub index: usize,
    pub handle: Handle,
    pub h0: LinearHandles,
    /// Where the handle stands now (snapped; on an object point when a reference is over one).
    pub live: Point,
    /// What the dragged reference would attach to at `live`.
    pub attach: Option<DimAttach>,
}

/// The handle of `h` under the world point `p` (within `tol`): the nearest of the reference points, the text middle
/// (Q-131) and the line point.
pub fn grab(h: &LinearHandles, p: Point, tol: Coord) -> Option<Handle> {
    let d = |a: Point| ((a.x - p.x) as f64).hypot((a.y - p.y) as f64);
    let tol = tol as f64;
    [
        Some((Handle::Ref(0), h.refs[0])),
        Some((Handle::Ref(1), h.refs[1])),
        h.text.map(|t| (Handle::Text, t)),
        Some((Handle::Line, h.line)),
    ]
    .into_iter()
    .flatten()
    .filter(|(_, q)| d(*q) <= tol)
    .min_by(|a, b| d(a.1).total_cmp(&d(b.1)))
    .map(|(k, _)| k)
}

impl DimDrag {
    pub fn new(index: usize, handle: Handle, h0: LinearHandles) -> DimDrag {
        let live = match handle {
            Handle::Line => h0.line,
            Handle::Ref(k) => h0.refs[k],
            Handle::Text => h0.text.unwrap_or(h0.line),
        };
        DimDrag {
            index,
            handle,
            h0,
            live,
            attach: None,
        }
    }
    /// Follow the pointer at `snapped` (the grid point under it) and `raw`: a reference handle over a pad / track
    /// (within `tol` of `raw`) stands on that object's point.
    pub fn follow(&mut self, board: &tr_model::Board, raw: Point, snapped: Point, tol: Coord) {
        match self.handle {
            Handle::Line | Handle::Text => {
                self.live = snapped;
                self.attach = None;
            }
            Handle::Ref(_) => match pd::dim_attach_at(board, raw, tol) {
                Some((a, q)) => {
                    self.live = q;
                    self.attach = Some(a);
                }
                None => {
                    self.live = snapped;
                    self.attach = None;
                }
            },
        }
    }
    /// Was anything changed by the drag?
    pub fn moved(&self) -> bool {
        match self.handle {
            Handle::Line => self.live != self.h0.line,
            Handle::Text => Some(self.live) != self.h0.text,
            Handle::Ref(k) => {
                self.live != self.h0.refs[k] || self.attach.is_some() != self.h0.attached[k]
            }
        }
    }
    /// The dimension as the drop makes it: (dimension, record, associative) – `None` when the drop gives no length.
    /// The reference not dragged keeps its point and its attachment (found again from the record's state).
    pub fn result(&self, board: &tr_model::Board) -> Option<pd::ReshapedDimension> {
        let mut refs = self.h0.refs;
        let mut line = self.h0.line;
        // keep = the record's attachment of that reference (re-found at its point)
        let keep = |k: usize| {
            if self.h0.attached[k] {
                pd::dim_attach_at(board, self.h0.refs[k], 25_400).map(|(a, _)| a)
            } else {
                None
            }
        };
        let mut attach = [keep(0), keep(1)];
        let mut angle = None;
        match self.handle {
            Handle::Text => return pd::move_linear_dimension_text(board, self.index, self.live),
            Handle::Line => line = self.live,
            Handle::Ref(k) => {
                refs[k] = self.live;
                attach[k] = self.attach;
                // Q-131: a free dimension (no reference attached, also not where it is dropped) turns with the
                // dragged reference; otherwise the line stays where it was (its offset from the references' middle
                // may change) and the direction is kept
                if attach.iter().all(Option::is_none) {
                    if let Some((a, l)) = pd::turned_free_linear(&self.h0, k, self.live) {
                        angle = Some(a);
                        line = l;
                    }
                }
            }
        }
        pd::reshape_linear_dimension_at(board, self.index, refs, line, attach, angle)
    }
    /// QUEUE Q-131: the direction the drop gives the dimension (`Some` = a free dimension turned by its handle).
    pub fn turn(&self) -> Option<f64> {
        match self.handle {
            Handle::Ref(k) if self.attach.is_none() && !self.h0.attached[1 - k] => {
                pd::turned_free_linear(&self.h0, k, self.live)
                    .map(|(a, _)| a)
                    .filter(|a| {
                        (a - self.h0.angle)
                            .rem_euclid(360.0)
                            .min((self.h0.angle - a).rem_euclid(360.0))
                            > 1e-3
                    })
            }
            _ => None,
        }
    }
    /// The Messages line of the drop.
    pub fn message(&self, board: &tr_model::Board) -> String {
        if let Some(a) = self.turn() {
            if let Handle::Ref(k) = self.handle {
                return format!(
                    "Edit Dimension: reference {} moved, the free dimension turned to {}°",
                    k + 1,
                    tr_model::grid::trim_num(a)
                );
            }
        }
        match (self.handle, self.attach) {
            (Handle::Line, _) => "Edit Dimension: line moved".into(),
            (Handle::Text, _) => "Edit Dimension: text moved (Text Position Manual)".into(),
            (Handle::Ref(k), Some(DimAttach::Pad { index })) => format!(
                "Edit Dimension: reference {} attached to pad {}",
                k + 1,
                board
                    .pads()
                    .as_slice()
                    .get(index)
                    .map(|p| p.name.clone())
                    .unwrap_or_default()
            ),
            (Handle::Ref(k), Some(DimAttach::Track { .. })) => {
                format!("Edit Dimension: reference {} attached to a track", k + 1)
            }
            (Handle::Ref(k), None) => {
                format!("Edit Dimension: reference {} detached (free point)", k + 1)
            }
        }
    }
}

/// Draw the handles of the selected linear dimension: squares on the references (filled = attached), a circle on
/// the line point; while one is dragged the dimension as the drop would make it (thin lines) and the attach target.
pub fn paint(
    painter: &egui::Painter,
    view: &tr_render::View,
    board: &tr_model::Board,
    h: &LinearHandles,
    drag: Option<&DimDrag>,
) {
    let white = egui::Color32::WHITE;
    let dark = egui::Color32::from_rgb(40, 40, 40);
    let live_d = drag.and_then(|d| d.result(board));
    if let Some((d, _, _)) = &live_d {
        let c = egui::Color32::from_rgb(90, 220, 110);
        for l in &d.lines {
            painter.line_segment([view.to_screen(l.start), view.to_screen(l.end)], (1.0, c));
        }
    }
    let (refs, line, attached) = match drag {
        Some(dr) => {
            let mut refs = h.refs;
            let mut line = h.line;
            let mut att = h.attached;
            match dr.handle {
                Handle::Line => line = dr.live,
                Handle::Text => {}
                Handle::Ref(k) => {
                    refs[k] = dr.live;
                    att[k] = dr.attach.is_some();
                }
            }
            (refs, line, att)
        }
        None => (h.refs, h.line, h.attached),
    };
    for (k, p) in refs.iter().enumerate() {
        let r = egui::Rect::from_center_size(view.to_screen(*p), egui::vec2(9.0, 9.0));
        painter.rect_filled(r, 0.0, if attached[k] { white } else { dark });
        painter.rect_stroke(
            r,
            0.0,
            egui::Stroke::new(1.0, white),
            egui::StrokeKind::Middle,
        );
    }
    let c = view.to_screen(line);
    painter.circle_filled(c, 4.5, white);
    painter.circle_stroke(c, 4.5, egui::Stroke::new(1.0, dark));
    // Q-131: the text-only handle – a diamond in the text's middle (where it is being dragged to)
    let tp = match drag {
        Some(dr) if dr.handle == Handle::Text => Some(dr.live),
        _ => h.text,
    };
    if let Some(t) = tp {
        let c = view.to_screen(t);
        let pts = vec![
            c + egui::vec2(0.0, -5.5),
            c + egui::vec2(5.5, 0.0),
            c + egui::vec2(0.0, 5.5),
            c + egui::vec2(-5.5, 0.0),
        ];
        painter.add(egui::Shape::convex_polygon(
            pts,
            white,
            egui::Stroke::new(1.0, dark),
        ));
    }
}

/// Explode the dimensions `dims` (indices) into free primitives: every dimension line a track (an arc an arc) of its width on the
/// dimension's layer, the value text a free string (the dimension's font, its height / line width / rotation / place); the
/// dimensions are removed. Returns the number of tracks and strings made.
pub fn explode(b: &mut tr_model::BoardBuilder, dims: &[usize]) -> (usize, usize) {
    let mut ks: Vec<usize> = dims.to_vec();
    ks.sort_unstable();
    ks.dedup();
    let (mut nt, mut ns) = (0, 0);
    // on the file resolution (1e-4 mil) so the writer stores the primitives exactly
    let q = |v: Coord| crate::route::file_len(v);
    let qp = |p: Point| Point::new(q(p.x), q(p.y));
    for k in ks.into_iter().rev() {
        let Some(d) = b.board().dimensions().get(k).cloned() else {
            continue;
        };
        for l in &d.lines {
            let (a, e) = (qp(l.start), qp(l.end));
            if a != e {
                b.add_track(d.layer, a, e, q(l.width).max(1), None);
                nt += 1;
            }
        }
        for a in &d.arcs {
            let end = a.start_angle + a.sweep;
            let (r, w) = (q(a.radius).max(1), q(a.width).max(1));
            b.add_arc(d.layer, qp(a.center), r, a.start_angle, end, w, None);
            nt += 1;
        }
        for t in d.texts() {
            let id = b.add_text(d.layer, qp(t.position), q(t.height), &t.text);
            if let Some(x) = b.text_mut(id) {
                x.stroke_width = q(t.stroke_width);
                x.rotation = t.rotation;
                // Q-131: the dimension's own font (stroke, or TrueType with its name / bold / italic)
                x.font = t.font.clone();
            }
            ns += 1;
        }
        b.remove_dimension(k);
    }
    (nt, ns)
}

/// Explode `dims` of board `doc` as ONE undo step "Explode Dimension"; the Messages line.
pub fn explode_now(
    p: &mut crate::project::OpenProject,
    doc: &str,
    dims: &[usize],
) -> Option<String> {
    let ed = p.board_editor(doc)?;
    let (nt, ns) = ed.edit_with("Explode Dimension", |b| explode(b, dims));
    Some(format!(
        "Explode Dimension: {} dimension(s) → {nt} track(s), {ns} string(s)",
        dims.len()
    ))
}

/// The pending "Delete referenced objects" question (Q-113).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeleteAsk {
    pub doc: String,
    pub objects: Vec<tr_model::ObjectId>,
    /// Dimensions selected for deleting anyway.
    pub dims: Vec<usize>,
    /// Associative dimensions (not selected) with the references the delete would orphan.
    pub referencing: Vec<(usize, Vec<usize>)>,
    /// Q-131: Cut (Edit › Cut / Ctrl+X) – the objects and free dimensions go to the board clipboard first.
    pub cut: bool,
}

/// QUEUE Q-131: the associative dimensions (not among `dims`) that reference an object of `objects` that can be deleted
/// – the delete question is asked when this is not empty (Delete key, Edit › Delete, Edit › Cut, Ctrl+X).
pub fn referencing_unselected(
    ed: &tr_edit::BoardEditor,
    objects: &[tr_model::ObjectId],
    dims: &[usize],
) -> Vec<(usize, Vec<usize>)> {
    if objects.is_empty() {
        return Vec::new();
    }
    pd::dims_referencing(&ed.board, &ed.deletable(objects))
        .into_iter()
        .filter(|(k, _)| !dims.contains(k))
        .collect()
}

/// What the answer does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteAnswer {
    /// Delete the referencing dimensions too.
    Yes,
    /// Keep them, their references detached.
    No,
    Cancel,
}

impl crate::TracetiumApp {
    /// Carry out an answer of the delete question (Yes / No = ONE undo step "Delete"); returns the Messages line.
    pub fn answer_dim_delete(&mut self, ask: &DeleteAsk, answer: DeleteAnswer) -> Option<String> {
        if answer == DeleteAnswer::Cancel {
            return None;
        }
        let p = self.project.as_mut()?;
        let ed = p.board_editor(&ask.doc)?;
        // Q-131: Cut copies the objects and the free selected dimensions before they go (as the plain Cut does)
        let mut objects = ask.objects.clone();
        if ask.cut {
            let copy_dims: Vec<usize> = ask
                .dims
                .iter()
                .copied()
                .filter(|&k| {
                    !ed.board.dimension_is_associative(k)
                        && (ed.board.dimension_record(k).is_some()
                            || ed.board.dimension_file_record(k).is_some())
                })
                .collect();
            let (clip, _) = ed.copy_with_dimensions(&ask.objects, &copy_dims);
            self.board_clipboard = clip;
            objects = ed.cuttable(&ask.objects);
        }
        let label = if ask.cut { "Cut" } else { "Delete" };
        let mut dims = ask.dims.clone();
        if answer == DeleteAnswer::Yes {
            dims.extend(ask.referencing.iter().map(|(k, _)| *k));
        }
        dims.sort_unstable();
        dims.dedup();
        // the editor detaches the dimensions that stay; a radius or a diameter shows nothing without its arc
        let unmeasured = |(k, refs): &&(usize, Vec<usize>)| {
            !dims.contains(k) && pd::detach_dimension_refs(&ed.board, *k, refs).is_none()
        };
        let mut lost = Vec::new();
        if answer == DeleteAnswer::No {
            lost.extend(ask.referencing.iter().filter(unmeasured).map(|(k, _)| *k));
        }
        dims.extend(&lost);
        dims.sort_unstable();
        let lost = lost.len();
        let n = ed.delete_with_dimensions(&objects, &dims, label);
        ed.take_lost_references();
        let nd = ask.referencing.len();
        Some(match answer {
            DeleteAnswer::Yes => {
                format!("{label}: {n} object(s), with {nd} dimension(s) that referenced them")
            }
            _ if lost > 0 => format!(
                "{label}: {} object(s), with {lost} dimension(s) that measured an arc and cannot stay without it; {} kept with their references detached",
                n.saturating_sub(lost),
                nd - lost
            ),
            _ => format!(
                "{label}: {n} object(s); {nd} dimension(s) kept with their references detached"
            ),
        })
    }

    /// Messages: the dimensions that an edit without the delete question (Update PCB, an MCP tool)
    /// left without an object they measured.
    pub(crate) fn lost_reference_messages(&mut self) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        for (doc, board) in &mut p.boards {
            let Ok(board) = board else { continue };
            let n = board.ed.take_lost_references();
            if n > 0 {
                self.messages.push(format!(
                    "{doc}: {n} dimension(s) measured an object that is gone – they keep their last points, no longer attached to it"
                ));
            }
        }
    }

    /// Tools › Convert › Explode Dimension to Free Primitives: the selected dimensions of board `doc` now, else the
    /// pick tool (each click on a dimension explodes it).
    pub fn explode_dimensions_cmd(&mut self, doc: &str) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let n = match p.boards.get(doc) {
            Some(Ok(lb)) => lb.board().dimensions().len(),
            _ => return,
        };
        let dims = crate::project::dims_valid(&p.board_dim_selection, doc, n);
        if dims.is_empty() {
            self.tool = Some(crate::Tool::ExplodeDimension);
            self.messages
                .push("Explode Dimension: click the dimension to explode (Esc ends)".into());
            return;
        }
        if let Some(m) = explode_now(p, doc, &dims) {
            p.board_dim_selection.remove(doc);
            self.messages.push(m);
        }
    }

    /// The delete question window (Q-113).
    pub(crate) fn dim_delete_window(&mut self, ui: &mut egui::Ui) {
        let Some(ask) = self.dim_delete_ask.clone() else {
            return;
        };
        let mut answer = None;
        let mut open = true;
        let resp = crate::prompt_window(ui.ctx(), "Delete Referenced Objects")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos(egui::pos2(360.0, 220.0))
            .show(ui.ctx(), |ui| {
                ui.label(format!(
                    "{} dimension(s) reference the object(s) being deleted. Delete the dimension(s) too?",
                    ask.referencing.len()
                ));
                ui.weak("No keeps them as free (non-referenced) dimensions; a radius or diameter goes with its arc.");
                ui.horizontal(|ui| {
                    if ui.button("Yes").clicked() {
                        answer = Some(DeleteAnswer::Yes);
                    }
                    if ui.button("No").clicked() {
                        answer = Some(DeleteAnswer::No);
                    }
                    if ui.button("Cancel").clicked() {
                        answer = Some(DeleteAnswer::Cancel);
                    }
                });
            });
        crate::esc_closes(ui.ctx(), &resp, &mut open);
        if !open {
            answer = Some(DeleteAnswer::Cancel);
        }
        if let Some(a) = answer {
            self.dim_delete_ask = None;
            if let Some(m) = self.answer_dim_delete(&ask, a) {
                if let Some(p) = self.project.as_mut() {
                    p.board_selection.remove(&ask.doc);
                    p.board_dim_selection.remove(&ask.doc);
                }
                self.messages.push(m);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_exploded_arc_and_every_text_become_free_primitives() {
        let layer = tr_model::Layer::Mechanical(13);
        let text = |words: &str| tr_model::DimText {
            text: words.into(),
            position: Point::mil(10.0, 20.0),
            height: tr_model::mil(60.0),
            stroke_width: tr_model::mil(6.0),
            rotation: 0.0,
            font: tr_model::Font::Stroke,
        };
        let mut b = tr_model::BoardBuilder::new(2, 0);
        b.push_dimension(tr_model::Dimension {
            measured_arc: None,
            layer,
            kind: 2,
            lines: Vec::new(),
            arcs: vec![tr_model::DimArc {
                center: Point::mil(100.0, 200.0),
                radius: tr_model::mil(300.0),
                start_angle: 30.0,
                sweep: 45.0,
                width: tr_model::mil(8.0),
            }],
            text: Some(text("45")),
            more_texts: vec![text("90")],
        });
        assert_eq!(explode(&mut b, &[0]), (1, 2));
        let board = b.build();
        assert!(board.dimensions().is_empty());
        let arc = board.arcs().iter().next().unwrap();
        assert_eq!((arc.start_angle, arc.end_angle), (30.0, 75.0));
        assert_eq!(arc.center, Point::mil(100.0, 200.0));
        let words: Vec<_> = board.texts().iter().map(|t| t.text.clone()).collect();
        assert_eq!(words, ["45", "90"]);
    }

    #[test]
    fn handles_are_grabbed_nearest_first() {
        let h = LinearHandles {
            refs: [Point::new(0, 0), Point::new(1000, 0)],
            line: Point::new(500, 300),
            angle: 0.0,
            attached: [false, true],
            text: Some(Point::new(500, 420)),
        };
        assert_eq!(grab(&h, Point::new(10, 5), 50), Some(Handle::Ref(0)));
        assert_eq!(grab(&h, Point::new(990, 0), 50), Some(Handle::Ref(1)));
        assert_eq!(grab(&h, Point::new(520, 290), 50), Some(Handle::Line));
        // Q-131: the text middle is a handle of its own
        assert_eq!(grab(&h, Point::new(505, 410), 50), Some(Handle::Text));
        assert_eq!(grab(&h, Point::new(250, 150), 50), None);
    }
}
