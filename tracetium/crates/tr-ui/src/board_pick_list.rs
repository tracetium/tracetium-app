//! The pick list of a plain click on a board (QUEUE Q-397): several objects under the click open the overlap chooser of
//! Q-097 ([`pick_choice_ui`](crate::pick_choice_ui)) instead of taking the topmost one; the chosen row is the clicked
//! object. One object is picked as before. Tools › PCB Preferences › Pick List For Overlapping Objects switches it off.
use crate::{board_obj_label, grids, PickChoice};
use tr_model::{Board, Coord, ObjKind, ObjectId, Point};
use tr_render::board_pick;

/// What a click may take: the visible layers and the Selection Filter with the result filter on top of it.
pub(crate) struct Pickable<'a> {
    pub visible: &'a dyn Fn(tr_model::Layer) -> bool,
    pub allow: &'a dyn Fn(ObjectId) -> bool,
    /// Selection Filter › Other (dimensions and guides).
    pub others: bool,
}

/// Where a click landed.
pub(crate) struct Click<'a> {
    pub doc: &'a str,
    pub at: egui::Pos2,
    pub world: Point,
    pub tol: Coord,
    /// Pixels per unit of the view (snap guides are hit in pixels).
    pub scale: f64,
    /// Shift / Ctrl + click: the chosen object is added to the selection or taken out of it.
    pub toggle: bool,
    pub double: bool,
    /// The selection before the click.
    pub selected: &'a [ObjectId],
}

/// Everything a plain click at `c` could mean, the object it takes first: what lies under the pointer, and only where
/// nothing does what is within the pick tolerance (zoomed out, a neighbour is close without overlapping). The area of a
/// pour or a free 3D body counts only where nothing else is under the pointer, as for a click without the list. They
/// cover most of a board and lie in each other, so the first click takes the smallest one; a click on that selected
/// area offers all of them.
fn candidates(board: &Board, c: &Click<'_>, what: &Pickable<'_>) -> Vec<ObjectId> {
    let at = |tol| board_pick::pick_all_board_where(board, c.world, tol, what.visible, what.allow);
    let hits = match at(0) {
        mut under if !under.is_empty() => {
            // the outline of a free 3D body is a thin line: near it the body is meant too (Q-473)
            for id in board_pick::body_edges_at(board, c.world, c.tol, what.visible) {
                if (what.allow)(id) && !under.contains(&id) {
                    under.push(id);
                }
            }
            under
        }
        _ => at(c.tol),
    };
    let dimension =
        || what.others && board_pick::dimension_at(board, c.world, c.tol, what.visible).is_some();
    if !hits.is_empty() || dimension() {
        return hits;
    }
    // a linear snap guide is taken before a pour's area (Q-110)
    if what.others && grids::guide_at(board.guides(), c.world, c.scale, true).is_some() {
        return hits;
    }
    let areas: Vec<ObjectId> = board_pick::areas_at(board, c.world, what.visible)
        .into_iter()
        .filter(|id| (what.allow)(*id))
        .collect();
    match c.selected {
        [one] if areas.contains(one) => areas,
        _ => Vec::new(),
    }
}

/// Row texts: kind, designator / name / text or net, layer; the net of a pad and of a pour too. Rows that read the same
/// (two tracks of one net on one layer) are numbered.
fn rows(board: &Board, ids: &[ObjectId]) -> Vec<(u64, String)> {
    let text = |id: ObjectId| {
        let net = match board.kind_of(id) {
            Some(ObjKind::Pad) => board.pad(tr_model::PadId(id.0)).and_then(|p| p.net),
            Some(ObjKind::Polygon) => board.polygon(tr_model::PolygonId(id.0)).and_then(|p| p.net),
            _ => None,
        };
        let label = board_obj_label(board, id);
        match board.net_name(net) {
            Some(n) => format!("{label} · {n}"),
            None => label,
        }
    };
    let texts: Vec<String> = ids.iter().map(|id| text(*id)).collect();
    let same = |t: &String, upto: usize| texts[..upto].iter().filter(|x| *x == t).count();
    ids.iter()
        .zip(&texts)
        .enumerate()
        .map(|(k, (id, t))| match same(t, texts.len()) {
            1 => (id.0, t.clone()),
            _ => (id.0, format!("{t} #{}", same(t, k) + 1)),
        })
        .collect()
}

fn toggle_id(doc: &str) -> egui::Id {
    egui::Id::new(("pick_list_toggle", doc))
}

/// A plain click on the board. `true` = the list took it: it opened, or it was open and the click beside it only closed
/// it. `false` = the click goes on as without the list. The second click of a double-click never opens the list.
pub(crate) fn click(
    ctx: &egui::Context,
    board: &Board,
    choice: &mut Option<PickChoice>,
    c: &Click<'_>,
    what: &Pickable<'_>,
) -> bool {
    if choice.take().is_some() {
        return !c.double;
    }
    // a snap guide is taken before the objects under it (Q-110)
    let on_guide =
        || what.others && grids::guide_at(board.guides(), c.world, c.scale, false).is_some();
    if c.double || on_guide() {
        return false;
    }
    let ids = candidates(board, c, what);
    if ids.len() < 2 {
        return false;
    }
    ctx.data_mut(|d| d.insert_temp(toggle_id(c.doc), c.toggle));
    *choice = Some(PickChoice {
        doc: c.doc.to_string(),
        at: c.at,
        items: rows(board, &ids),
    });
    true
}

/// Closes an open list without a choice, before it is drawn: Esc (taken here, the selection stays), a right-click, a
/// drag or zoom of the board, a press on another part of the window, another tool, or an object of the list that is
/// gone (undo).
pub(crate) fn dismiss(
    ui: &egui::Ui,
    resp: &egui::Response,
    board: &Board,
    busy: bool,
    choice: &mut Option<PickChoice>,
) {
    let Some(pc) = choice.as_ref() else { return };
    let list = egui::LayerId::new(egui::Order::Foreground, crate::pick_choice_id(&pc.doc));
    let pressed = ui.input(|i| {
        (i.pointer.any_pressed())
            .then(|| i.pointer.interact_pos())
            .flatten()
    });
    let elsewhere = pressed
        .is_some_and(|at| !resp.contains_pointer() && ui.ctx().layer_id_at(at) != Some(list));
    let zoomed = resp.contains_pointer() && ui.input(|i| i.smooth_scroll_delta != egui::Vec2::ZERO);
    let gone = |(id, _): &(u64, String)| board.kind_of(ObjectId(*id)).is_none();
    let esc = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if esc
        || busy
        || elsewhere
        || zoomed
        || resp.drag_started()
        || resp.secondary_clicked()
        || pc.items.iter().any(gone)
    {
        *choice = None;
    }
}

/// The chosen row is the clicked object: it becomes the selection, or with Shift / Ctrl held at the click it joins or
/// leaves it.
pub(crate) fn chosen(
    ctx: &egui::Context,
    doc: &str,
    id: ObjectId,
    sel: &mut Vec<ObjectId>,
    dims: &mut std::collections::HashMap<String, (usize, Vec<usize>)>,
) {
    if ctx.data(|d| d.get_temp(toggle_id(doc))).unwrap_or(false) {
        match sel.iter().position(|x| *x == id) {
            Some(k) => drop(sel.remove(k)),
            None => sel.push(id),
        }
    } else {
        *sel = vec![id];
        dims.remove(doc);
        grids::set_guide_selection(ctx, doc, Vec::new());
    }
}

/// The object of the row under the pointer is framed on the board like a selected one.
pub(crate) fn paint_hovered(
    painter: &egui::Painter,
    view: &tr_render::View,
    board: &Board,
    doc: &str,
    choice: &Option<PickChoice>,
) {
    if !choice.as_ref().is_some_and(|c| c.doc == doc) {
        return;
    }
    if let Some(id) = crate::pick_choice_hovered(painter.ctx(), doc) {
        board_pick::paint_board_selection(painter, view, board, &[ObjectId(id)], Point::ORIGIN);
    }
}
