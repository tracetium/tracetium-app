//! Edit › Select and Edit › Deselect on a board (QUEUE Q-373, Q-385).
//!
//! * Select › All on Layer, Free Objects, All Locked and Off Grid Pads replace the selection with what they find. They
//!   take what a click could take: visible layers and object kinds, the Selection Filter, a masked filter result.
//! * Select › Toggle Selection waits: every click adds the object or takes it out, a frame adds; Esc or a right-click
//!   ends it.
//! * Deselect › All on Layer, Free Objects, Inside Area and Outside Area take objects out of the selection, whatever
//!   the Selection Filter says; also in the right-click menu.
//!
//! None of them changes the board, so none is an undo step. A waiting area or toggle ends with Esc, a right-click, a
//! tool, or another document in front.
//!
//! UNVERIFIED, our choices (not measured in the reference tool): an object is on the layer its record names, so a
//! through-hole pad and a via are on Multi-Layer only and a component is on the outer copper layer of its side;
//! polygon pours and dimensions count; hidden layers are left out; Off Grid Pads includes the pads of components and
//! asks the snap grid that applies at the pad; the menu says "Deselect".
use crate::{grids, project, AreaMode, PickCmd, TracetiumApp};
use tr_model::{Board, Layer, ObjKind, ObjectId, PadStack, Point, Rect, Side};
use tr_render::{board_pick, viewcfg};

/// A pad this close to a grid point is on it: twice the resolution of a board file (1e-4 mil).
const ON_GRID: tr_model::Coord = 2 * 254;

/// What a command looks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    OnLayer(Layer),
    /// Not part of a component, and no component.
    Free,
    Locked,
    OffGridPads,
}

impl What {
    fn name(self) -> &'static str {
        match self {
            What::OnLayer(_) => "All on Layer",
            What::Free => "Free Objects",
            What::Locked => "All Locked",
            What::OffGridPads => "Off Grid Pads",
        }
    }
}

/// An entry of the Deselect menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deselect {
    Objects(What),
    Area(AreaMode),
}

/// Selected objects and the indices of selected dimensions.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picked {
    pub ids: Vec<ObjectId>,
    pub dims: Vec<usize>,
}

/// What the parts of a primitive's record say that the commands ask for.
struct Prim {
    layer: Layer,
    in_component: bool,
    locked: bool,
}

fn prim(board: &Board, id: ObjectId) -> Option<Prim> {
    macro_rules! of {
        ($x:expr) => {
            $x.map(|x| Prim {
                layer: x.layer,
                in_component: x.component.is_some(),
                locked: x.flags.locked,
            })
        };
    }
    match board.kind_of(id)? {
        ObjKind::Track => of!(board.track(tr_model::TrackId(id.0))),
        ObjKind::Arc => of!(board.arc(tr_model::ArcId(id.0))),
        ObjKind::Fill => of!(board.fill(tr_model::FillId(id.0))),
        ObjKind::Text => of!(board.texts().get(tr_model::TextId(id.0))),
        ObjKind::Region => of!(board.regions().get(tr_model::RegionId(id.0))),
        ObjKind::Via => board.via(tr_model::ViaId(id.0)).map(|v| Prim {
            layer: Layer::MultiLayer,
            in_component: v.component.is_some(),
            locked: v.flags.locked,
        }),
        ObjKind::Pad => board.pad(tr_model::PadId(id.0)).map(|p| Prim {
            layer: pad_layer(p),
            in_component: p.component.is_some(),
            locked: p.flags.locked,
        }),
        ObjKind::Polygon => board.polygon(tr_model::PolygonId(id.0)).map(|p| Prim {
            layer: p.layer,
            in_component: false,
            locked: p.flags.locked,
        }),
        ObjKind::Component => board.component(tr_model::ComponentId(id.0)).map(|c| Prim {
            layer: match c.side {
                Side::Top => Layer::Copper(0),
                Side::Bottom => Layer::Copper(board.copper_count().saturating_sub(1)),
            },
            in_component: true,
            locked: c.locked,
        }),
        _ => None,
    }
}

fn pad_layer(pad: &tr_model::Pad) -> Layer {
    match &pad.stack {
        PadStack::Smd { layer, .. } => *layer,
        PadStack::Through { .. } => Layer::MultiLayer,
    }
}

fn off_grid(grids: &[tr_model::grid::BoardGrid], at: Point) -> bool {
    let on = tr_model::grid::snap_point(grids, at, false);
    (on.x - at.x).abs() > ON_GRID || (on.y - at.y).abs() > ON_GRID
}

/// Those of `ids` that `what` names.
fn matching(board: &Board, ids: Vec<ObjectId>, what: What) -> Vec<ObjectId> {
    let grids = board.grids_or_default();
    ids.into_iter()
        .filter(|id| match what {
            What::OffGridPads => board
                .pad(tr_model::PadId(id.0))
                .is_some_and(|p| off_grid(&grids, p.position)),
            _ => prim(board, *id).is_some_and(|p| match what {
                What::OnLayer(l) => p.layer == l,
                What::Free => !p.in_component,
                _ => p.locked,
            }),
        })
        .collect()
}

/// Does `what` name dimension `k`? A dimension is a free object of its layer; its lock is not read from the file.
fn takes_dimension(board: &Board, k: usize, what: What) -> bool {
    match what {
        What::OnLayer(l) => board.dimensions().get(k).is_some_and(|d| d.layer == l),
        What::Free => true,
        What::Locked | What::OffGridPads => false,
    }
}

/// Everything `what` names on the layers `visible` shows, before the Selection Filter.
pub fn find(board: &Board, what: What, visible: &dyn Fn(Layer) -> bool) -> Picked {
    let through = (0..board.copper_count()).any(|k| visible(Layer::Copper(k)));
    let shown = |l: Layer| visible(l) || (l == Layer::MultiLayer && through);
    let style = viewcfg::current();
    let ids: Vec<ObjectId> = if what == What::OffGridPads {
        let on = style.shown(viewcfg::ObjClass::Pads);
        (board.pads().iter().filter(|_| on))
            .map(|p| p.id.into())
            .collect()
    } else {
        let k = 1 << 50;
        let all = Rect::new(Point::new(-k, -k), Point::new(k, k));
        let mut v = board_pick::in_area(board, all, true, &shown);
        if style.shown(viewcfg::ObjClass::Polygons) {
            v.extend(board.polygons().iter().map(|p| ObjectId::from(p.id)));
        }
        v
    };
    let mut ids = matching(board, ids, what);
    // a component is drawn on many layers: hiding the copper of its side does not hide it
    ids.retain(|id| {
        board.kind_of(*id) == Some(ObjKind::Component)
            || prim(board, *id).is_some_and(|p| shown(p.layer))
    });
    let dims = (0..board.dimensions().len())
        .filter(|k| shown(board.dimensions()[*k].layer))
        .filter(|k| style.shown(viewcfg::ObjClass::Dimensions) && takes_dimension(board, *k, what))
        .collect();
    Picked { ids, dims }
}

fn box_of(board: &Board, id: ObjectId) -> Rect {
    match board.polygon(tr_model::PolygonId(id.0)) {
        Some(p) => p.outline.bbox(),
        None => board_pick::object_box(board, id),
    }
}

fn holds(area: &Rect, r: &Rect) -> bool {
    !r.is_empty() && area.contains(r.min) && area.contains(r.max)
}

/// Deselect › Inside Area / Outside Area: takes out of the selection what lies fully inside the frame, or what does
/// not. Nothing with a Select mode.
pub(crate) fn deselect_area(
    board: &Board,
    mode: Option<AreaMode>,
    area: Rect,
    sel: &mut Picked,
    guides: &mut Vec<usize>,
) {
    let inside = match mode {
        Some(AreaMode::DeselectInside) => true,
        Some(AreaMode::DeselectOutside) => false,
        _ => return,
    };
    sel.ids
        .retain(|id| holds(&area, &box_of(board, *id)) != inside);
    let dims = board.dimensions();
    sel.dims
        .retain(|k| holds(&area, &board_pick::dimension_box(&dims[*k])) != inside);
    let held = grids::guides_in_area(board.guides(), area, false);
    guides.retain(|k| held.contains(k) != inside);
}

/// Does Toggle Selection wait for clicks?
pub(crate) fn toggling(cmd: Option<PickCmd>) -> bool {
    cmd == Some(PickCmd::ToggleSelection)
}

/// The status bar while an area or Toggle Selection waits.
pub(crate) fn status(area: Option<AreaMode>, cmd: Option<PickCmd>) -> Option<String> {
    let ends = "Esc / right-click ends";
    if toggling(cmd) {
        return Some(format!(
            "Toggle Selection · click an object to add it or take it out, a frame adds · {ends}"
        ));
    }
    area.map(|m| format!("{} · drag the rectangle · {ends}", m.name()))
}

impl AreaMode {
    pub(crate) fn name(self) -> &'static str {
        match self {
            AreaMode::Inside => "Select Inside Area",
            AreaMode::Outside => "Select Outside Area",
            AreaMode::Touching => "Select Touching Rectangle",
            AreaMode::DeselectInside => "Deselect Inside Area",
            AreaMode::DeselectOutside => "Deselect Outside Area",
        }
    }
}

const NO_BOARD: &str = "Open a board document – the command works on a board.";
const NO_LAYER: &str = "Choose a layer tab below the board first.";
const IN_3D: &str = "Switch the board to 2D (key 2) – the command takes clicks on the 2D board.";
const NONE_SELECTED: &str = "Nothing is selected on the board.";

fn entry(ui: &mut egui::Ui, text: &str, tip: &str, why: Option<&str>) -> bool {
    let hit = ui
        .add_enabled(why.is_none(), egui::Button::new(text))
        .on_hover_text(tip)
        .on_disabled_hover_text(why.unwrap_or_default())
        .clicked();
    if hit {
        ui.close();
    }
    hit
}

/// The entries of Deselect, for Edit and for the right-click menu. `why`: the reason all of them are off, `flat`: the
/// reason those that need the 2D board are off.
fn deselect_entries(
    ui: &mut egui::Ui,
    layer: Option<Layer>,
    why: Option<&str>,
    flat: Option<&str>,
) -> Option<Deselect> {
    let mut out = None;
    let no_layer = layer.is_none().then_some(NO_LAYER);
    let tip = "Take the objects on the current layer out of the selection.";
    if entry(ui, "All on Layer", tip, why.or(no_layer)) {
        out = layer.map(|l| Deselect::Objects(What::OnLayer(l)));
    }
    let tip = "Take everything that is no component out of the selection.";
    if entry(ui, "Free Objects", tip, why) {
        out = Some(Deselect::Objects(What::Free));
    }
    for (text, mode, tip) in [
        (
            "Inside Area",
            AreaMode::DeselectInside,
            "Drag a rectangle: what lies fully inside it leaves the selection.",
        ),
        (
            "Outside Area",
            AreaMode::DeselectOutside,
            "Drag a rectangle: only what lies fully inside it stays selected.",
        ),
    ] {
        if entry(ui, text, tip, why.or(flat)) {
            out = Some(Deselect::Area(mode));
        }
    }
    out
}

/// Right-click › Deselect on the 2D board.
pub(crate) fn context_menu(ui: &mut egui::Ui, layer: Option<Layer>) -> Option<Deselect> {
    ui.menu_button("Deselect", |ui| deselect_entries(ui, layer, None, None))
        .inner
        .flatten()
}

impl TracetiumApp {
    /// The board in front with its current layer, or why there is none.
    fn select_board(&self) -> Result<(String, Option<Layer>), &'static str> {
        let doc = self.active_doc.as_ref().ok_or(NO_BOARD)?;
        let p = self.project.as_ref().ok_or(NO_BOARD)?;
        match p.boards.get(doc) {
            Some(Ok(_)) => Ok((doc.clone(), p.layers.get(doc).and_then(|l| l.current))),
            _ => Err(NO_BOARD),
        }
    }

    fn board_in_3d(&self, doc: &str) -> bool {
        (self.project.as_ref())
            .and_then(|p| p.view3d.get(doc))
            .is_some_and(|v| v.on)
    }

    /// Edit › Select: the entries of a board.
    pub(crate) fn board_select_menu(&mut self, ui: &mut egui::Ui) {
        let board = self.select_board();
        let why = board.as_ref().err().copied();
        let layer = board.as_ref().ok().and_then(|(_, l)| *l);
        let on = "On the visible layers: ";
        for (what, tip, off) in [
            (
                What::OnLayer(layer.unwrap_or(Layer::Copper(0))),
                "Select every object on the current layer.".to_string(),
                layer.is_none().then_some(NO_LAYER),
            ),
            (
                What::Free,
                format!("{on}every object that is not part of a component."),
                None,
            ),
            (What::Locked, format!("{on}every locked object."), None),
            (
                What::OffGridPads,
                format!("{on}every pad off the snap grid that applies at its place."),
                None,
            ),
        ] {
            if entry(ui, what.name(), &tip, why.or(off)) {
                self.board_select(ui.ctx(), what);
            }
        }
        let flat = (board.as_ref().ok())
            .filter(|(d, _)| self.board_in_3d(d))
            .map(|_| IN_3D);
        let tip = "Every click adds the object to the selection or takes it out. Esc ends.";
        if entry(ui, "Toggle Selection", tip, why.or(flat)) {
            self.start_toggle_selection();
        }
    }

    /// Edit › Deselect.
    pub(crate) fn deselect_menu(&mut self, ui: &mut egui::Ui) {
        let board = self.select_board();
        let (mut layer, mut flat) = (None, None);
        let why = match &board {
            Err(why) => Some(*why),
            Ok((doc, l)) => {
                layer = *l;
                flat = self.board_in_3d(doc).then_some(IN_3D);
                let sel = self.board_picked(doc);
                let none =
                    sel == Picked::default() && grids::guide_selection(ui.ctx(), doc).is_empty();
                none.then_some(NONE_SELECTED)
            }
        };
        let hit = ui
            .menu_button("Deselect", |ui| deselect_entries(ui, layer, why, flat))
            .inner
            .flatten();
        if let (Some(cmd), Ok((doc, _))) = (hit, board) {
            self.deselect(&doc, cmd);
        }
    }

    fn board_picked(&self, doc: &str) -> Picked {
        let Some(p) = self.project.as_ref() else {
            return Picked::default();
        };
        let n = match p.boards.get(doc) {
            Some(Ok(lb)) => lb.board().dimensions().len(),
            _ => 0,
        };
        Picked {
            ids: p.board_selection.get(doc).cloned().unwrap_or_default(),
            dims: project::dims_valid(&p.board_dim_selection, doc, n),
        }
    }

    /// Edit › Select › All on Layer / Free Objects / All Locked / Off Grid Pads on the board in front.
    pub fn board_select(&mut self, ctx: &egui::Context, what: What) {
        let Ok((doc, _)) = self.select_board() else {
            return;
        };
        let filter = self.sel_filter;
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let Some(Ok(lb)) = p.boards.get(&doc) else {
            return;
        };
        let board = lb.board();
        let layers = p.layers.get(&doc);
        let found = find(board, what, &|l| layers.is_none_or(|s| s.is_visible(l)));
        let all = found.ids.len() + found.dims.len();
        let ids = crate::board_allowed(board, found.ids, &filter, p.result_filter.get(&doc));
        let mut dims = found.dims;
        dims.retain(|_| filter.allows_dimensions());
        let n = ids.len() + dims.len();
        let mut said = format!("Select {}: {n} object(s) selected", what.name());
        if let What::OnLayer(l) = what {
            said.push_str(&format!(" on {}", board.stackup().layer_name(l)));
        }
        if all > n {
            said.push_str(&format!("; {} more kept out by the filter", all - n));
        }
        p.board_dim_selection
            .insert(doc.clone(), (board.dimensions().len(), dims));
        p.board_selection.insert(doc.clone(), ids);
        grids::set_guide_selection(ctx, &doc, Vec::new());
        self.messages.push(said);
    }

    /// A Deselect command on the board `doc`.
    pub fn deselect(&mut self, doc: &str, cmd: Deselect) {
        let what = match cmd {
            Deselect::Area(mode) => return self.start_area(mode),
            Deselect::Objects(what) => what,
        };
        let mut sel = self.board_picked(doc);
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let Some(Ok(lb)) = p.boards.get(doc) else {
            return;
        };
        let board = lb.board();
        let before = sel.ids.len() + sel.dims.len();
        let gone = matching(board, sel.ids.clone(), what);
        sel.ids.retain(|id| !gone.contains(id));
        sel.dims.retain(|k| !takes_dimension(board, *k, what));
        let left = sel.ids.len() + sel.dims.len();
        self.messages.push(format!(
            "Deselect {}: {} object(s) taken out, {left} stay selected",
            what.name(),
            before - left
        ));
        p.board_dim_selection
            .insert(doc.to_string(), (board.dimensions().len(), sel.dims));
        p.board_selection.insert(doc.to_string(), sel.ids);
    }

    /// The next left-drag on the document draws the area of `mode`.
    pub(crate) fn start_area(&mut self, mode: AreaMode) {
        self.tool = None;
        self.pick_cmd = None;
        self.pick_choice = None;
        self.area_mode = Some(mode);
        self.messages.push(format!(
            "{}: drag the rectangle on the document (Esc or right-click cancels)",
            mode.name()
        ));
    }

    /// Edit › Select › Toggle Selection.
    pub fn start_toggle_selection(&mut self) {
        self.tool = None;
        self.area_mode = None;
        self.pick_choice = None;
        self.pick_cmd = Some(PickCmd::ToggleSelection);
        self.messages.push(
            "Toggle Selection: click objects to add them or take them out (Esc or right-click ends)"
                .into(),
        );
    }

    /// Every frame: a waiting area or Toggle Selection ends with Esc (the toggle's is in the shortcuts, with every
    /// command that waits for a click), a tool, another waiting command, or another document in front.
    pub(crate) fn end_waiting_select(&mut self, ctx: &egui::Context) {
        let at = egui::Id::new("select_waits_on");
        let before = ctx.data_mut(|d| {
            let old = d.get_temp::<Option<String>>(at);
            d.insert_temp(at, self.active_doc.clone());
            old
        });
        let moved = before.is_some_and(|d| d != self.active_doc) || self.tool.is_some();
        if toggling(self.pick_cmd) && moved {
            self.pick_cmd = None;
            self.pick_choice = None;
        }
        let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if moved || self.pick_cmd.is_some() || esc {
            self.area_mode = None;
        }
    }
}
