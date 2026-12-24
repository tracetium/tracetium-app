//! Board snap grids (QUEUE Q-071, P-pcb-0034): the Grid Manager in Properties (board, nothing selected), the
//! Cartesian Grid Editor, the G menu over the board, the Snap Grid dialog (Ctrl+Shift+G) and the delete confirmation.
//! Every change of the grids is ONE undo step ("Set Snap Grid", "Add Grid", "Change Grid", "Delete Grid", "Grid
//! Priority") and is saved into the board record by the PcbDoc writer (`tr_io_refeda::pcbgrid`).
//! Snapping itself is `tr_model::grid` (the grid that applies at a point: lowest priority number among the enabled
//! grids whose area holds it, Comp / Non Comp per action; the Global Board Snap Grid elsewhere).
//!
//! QUEUE Q-075 (P-pcb-0324..0330): polar grids (Add Polar Grid, Polar Grid Editor), the "… in PCB View" buttons of
//! the editors (the editor steps aside, the clicks on the board give the value – [`GridPick`]), colours per level
//! (swatches, Reset to Default, Lighter / Darker; one swatch per grid in the Grid Manager), rotated and polar grids
//! drawn, View › Grids › Toggle Visible Grid Kind, and the snap guides: Guide Manager in Properties (add numerically,
//! Enabled, X / Y, delete with a confirmation, Place) and Place › Work Guides (one guide per click until Esc).

use crate::{dialog_window, esc_closes, parse_length, prompt_window, TracetiumApp};
use tr_model::grid::{
    format_length, trim_num, BoardGrid, GridDraw, GuideKind, PolarGrid, SnapGuide, GRID_COLOR,
    GRID_COLOR_LARGE, IMPERIAL_STEPS_MIL, METRIC_STEPS_MM,
};
use tr_model::units::{Coord, Point, UNITS_PER_MIL, UNITS_PER_MM};

/// Open Cartesian / Polar Grid Editor: a working copy of one grid (`index` None = a grid being added).
#[derive(Debug, Clone)]
pub struct GridEditor {
    pub doc: String,
    pub index: Option<usize>,
    pub grid: BoardGrid,
    /// The grid as the editor opened it (Q-460): OK changes only this one, also after an undo behind the window.
    pub base: BoardGrid,
    /// Step Y follows Step X.
    pub link: bool,
    pub error: Option<String>,
    /// A value being picked in the board view (the window is hidden meanwhile) and the points clicked so far.
    pub pick: Option<GridPick>,
    pub picked: Vec<Point>,
}

/// A "… in PCB View" button of the grid editors: what the clicks on the board set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridPick {
    /// Step X (both when linked) = distance between two points.
    StepX,
    /// Step Y = distance between two points.
    StepY,
    /// Step X (both when linked) = |ΔX| of two points.
    StepXFromDx,
    /// Step Y = |ΔY| of two points.
    StepYFromDy,
    /// Step X = |ΔX|, Step Y = |ΔY|.
    StepsFromDelta,
    /// Origin = the point.
    Origin,
    /// Width = |ΔX|.
    Width,
    /// Height = |ΔY|.
    Height,
    /// Width = |ΔX|, Height = |ΔY|.
    WidthHeight,
    /// Radial step of a polar grid = distance between two points.
    RadialStep,
}

impl GridPick {
    /// Points to click.
    pub fn points(self) -> usize {
        if self == GridPick::Origin {
            1
        } else {
            2
        }
    }
    /// The button text.
    pub fn label(self) -> &'static str {
        match self {
            GridPick::StepX => "Set Step X in PCB View",
            GridPick::StepY => "Set Step Y in PCB View",
            GridPick::StepXFromDx => "Set Step X from Delta X",
            GridPick::StepYFromDy => "Set Step Y from Delta Y",
            GridPick::StepsFromDelta => "Set Both Steps from Delta",
            GridPick::Origin => "Set Origin in PCB View",
            GridPick::Width => "Set Width in PCB View",
            GridPick::Height => "Set Height in PCB View",
            GridPick::WidthHeight => "Set Width and Height in PCB View",
            GridPick::RadialStep => "Set Radial Step in PCB View",
        }
    }
    /// The status bar text while `n` points are clicked.
    pub fn prompt(self, n: usize) -> String {
        let which = if self.points() == 1 {
            "the point".to_string()
        } else if n == 0 {
            "the first point".to_string()
        } else {
            "the second point".to_string()
        };
        format!("{} · click {which} · Esc back to the editor", self.label())
    }
}

/// Apply the clicked points of a pick to the grid; `Err` = the value would be zero.
pub fn apply_pick(
    g: &mut BoardGrid,
    link: bool,
    pick: GridPick,
    pts: &[Point],
) -> Result<(), String> {
    let a = pts.first().copied().unwrap_or(Point::ORIGIN);
    let b = pts.get(1).copied().unwrap_or(a);
    let (dx, dy) = ((b.x - a.x).abs(), (b.y - a.y).abs());
    let hyp = file_res((dx as f64).hypot(dy as f64).round() as Coord);
    let (dx, dy) = (file_res(dx), file_res(dy));
    let need = |v: Coord, what: &str| {
        if v > 0 {
            Ok(v)
        } else {
            Err(format!("{what}: the two points give 0 – nothing changed"))
        }
    };
    match pick {
        GridPick::Origin => g.origin = Point::new(file_res(a.x), file_res(a.y)),
        GridPick::StepX | GridPick::StepXFromDx => {
            let v = need(if pick == GridPick::StepX { hyp } else { dx }, "Step X")?;
            g.step_x = v;
            if link {
                g.step_y = v;
            }
        }
        GridPick::StepY => g.step_y = need(hyp, "Step Y")?,
        GridPick::StepYFromDy => g.step_y = need(dy, "Step Y")?,
        GridPick::StepsFromDelta => {
            let (x, y) = (need(dx, "Step X")?, need(dy, "Step Y")?);
            g.step_x = x;
            g.step_y = y;
        }
        GridPick::Width => g.extent_x = need(dx, "Width")?,
        GridPick::Height => g.extent_y = need(dy, "Height")?,
        GridPick::WidthHeight => {
            let (x, y) = (need(dx, "Width")?, need(dy, "Height")?);
            g.extent_x = x;
            g.extent_y = y;
        }
        GridPick::RadialStep => {
            let v = need(hyp, "Radial Step")?;
            if let Some(pg) = g.polar.as_mut() {
                pg.radial_step = v;
            }
        }
    }
    Ok(())
}

/// A colour of a grid / guide (TColor 0x00BBGGRR) ↔ egui.
pub fn color_of(c: i64) -> egui::Color32 {
    egui::Color32::from_rgb(
        (c & 0xff) as u8,
        ((c >> 8) & 0xff) as u8,
        ((c >> 16) & 0xff) as u8,
    )
}
pub fn color_code(c: egui::Color32) -> i64 {
    c.r() as i64 | (c.g() as i64) << 8 | (c.b() as i64) << 16
}
/// Lighter (`up`) / darker by a quarter of the way to white / black.
pub fn shade(c: i64, up: bool) -> i64 {
    let k = |v: u8| -> u8 {
        if up {
            v + (255 - v) / 4
        } else {
            v - v / 4
        }
    };
    let x = color_of(c);
    color_code(egui::Color32::from_rgb(k(x.r()), k(x.g()), k(x.b())))
}

/// Pending "delete guide" confirmation (Q-128: one or several guides, ascending indices).
#[derive(Debug, Clone)]
pub struct GuideDelete {
    pub doc: String,
    pub indices: Vec<usize>,
    /// The guides at `indices` when the question was asked (Q-460): only these are deleted.
    pub guides: Vec<SnapGuide>,
}

/// What the Guide Manager asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuideCmd {
    /// A new guide of this kind at the board origin (then edited numerically).
    Add(GuideKind),
    /// Place guides of this kind by clicking (Place › Work Guides).
    Place(GuideKind),
    /// Guide `i` edited (Enabled, X, Y, colour).
    Set(usize, SnapGuide),
    /// Ask to delete guide `i`.
    Delete(usize),
    /// Q-128: ask to delete these guides (the guides selected on the board).
    DeleteMany(Vec<usize>),
    /// Q-128: several guides edited at once in Properties › Snap Guide (ONE undo step "Change Guide").
    SetMany(Vec<(usize, SnapGuide)>),
}

/// Open Snap Grid dialog (Ctrl+Shift+G / G › Set Global Snap Grid…).
#[derive(Debug, Clone)]
pub struct SnapGridDialog {
    pub doc: String,
    pub text: String,
    pub error: Option<String>,
    /// `doc` is a schematic sheet (View › Grids › Set Snap Grid…, QUEUE Q-348): the step is the sheet's snap grid.
    pub sheet: bool,
}

/// Why OK of the grid editor changes nothing: the board's grid is another one now.
const GRID_CHANGED: &str =
    "This grid was changed or removed on the board meanwhile (an undo?) – Cancel and open it again";

/// Pending "delete grid" confirmation.
#[derive(Debug, Clone)]
pub struct GridDelete {
    pub doc: String,
    pub index: usize,
    /// The grid as it was when the question came up; another one in its place is not deleted.
    pub grid: BoardGrid,
}

/// What the Grid Manager asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GridCmd {
    Add,
    Edit(usize),
    Delete(usize),
    /// Move one place up (`true` = higher priority) in the list.
    Priority(usize, bool),
    /// Enabled / Comp / Non Comp of a local grid changed.
    Flags(usize, bool, bool, bool),
    /// A new local polar grid (Polar Grid Editor).
    AddPolar,
    /// One colour for both levels of grid `i` (the Grid Manager swatch).
    Color(usize, i64),
}

/// A length on the file resolution (1e-4 mil): a value the PcbDoc cannot hold would fail the writer's self-check.
fn file_res(c: Coord) -> Coord {
    crate::route::file_len(c)
}

/// Steps typed in the grid's unit when no unit is given.
fn unit_of(metric: bool) -> Coord {
    if metric {
        UNITS_PER_MM
    } else {
        UNITS_PER_MIL
    }
}

/// The grids after a change of the global step (G menu / Snap Grid dialog): `x` / `y` None keep that axis.
pub fn with_global_step(
    mut grids: Vec<BoardGrid>,
    x: Option<Coord>,
    y: Option<Coord>,
    metric: bool,
) -> Vec<BoardGrid> {
    if let Some(g) = grids.first_mut() {
        if let Some(x) = x {
            g.step_x = x;
        }
        if let Some(y) = y {
            g.step_y = y;
        }
        g.metric = metric;
    }
    grids
}

/// A new local grid at `at` (priority 1, the others move down one place; the global grid keeps 50).
pub fn with_new_grid(mut grids: Vec<BoardGrid>, g: BoardGrid) -> Vec<BoardGrid> {
    for x in grids.iter_mut().skip(1) {
        x.priority += 1;
    }
    let mut g = g;
    g.priority = 1;
    grids.push(g);
    grids
}

/// Swap the priorities of local grid `i` and its neighbour in priority order (`up` = towards 1).
pub fn with_priority_move(mut grids: Vec<BoardGrid>, i: usize, up: bool) -> Vec<BoardGrid> {
    let mut order: Vec<usize> = (1..grids.len()).collect();
    order.sort_by_key(|&k| (grids[k].priority, k));
    let Some(pos) = order.iter().position(|&k| k == i) else {
        return grids;
    };
    let other = if up {
        pos.checked_sub(1).map(|p| order[p])
    } else {
        order.get(pos + 1).copied()
    };
    if let Some(o) = other {
        let (a, b) = (grids[i].priority, grids[o].priority);
        if a == b {
            grids[i].priority = if up { b - 1 } else { b + 1 };
        } else {
            grids[i].priority = b;
            grids[o].priority = a;
        }
    }
    grids
}

/// The next free "New Cartesian Grid" name.
fn new_grid_name(grids: &[BoardGrid]) -> String {
    new_name(grids, "New Cartesian Grid")
}

/// The next free `base`, `base 2`, … name.
fn new_name(grids: &[BoardGrid], base: &str) -> String {
    let mut n = 1;
    loop {
        let name = if n == 1 {
            base.to_string()
        } else {
            format!("{base} {n}")
        };
        if !grids.iter().any(|g| g.name == name) {
            return name;
        }
        n += 1;
    }
}

/// Grid Manager rows (Properties › Board with nothing selected): priority, name, step, Enabled / Comp / Non Comp; the
/// selected row is `sel`. Buttons Add Cartesian Grid, Properties…, Delete, priority up / down.
pub(crate) fn grid_manager_ui(
    ui: &mut egui::Ui,
    board: &tr_model::Board,
    sel: &mut usize,
) -> Option<GridCmd> {
    let grids = board.grids_or_default();
    if *sel >= grids.len() {
        *sel = 0;
    }
    let mut cmd = None;
    crate::inspector_section(ui, "GRID MANAGER");
    let mut order: Vec<usize> = (1..grids.len()).collect();
    order.sort_by_key(|&k| (grids[k].priority, k));
    order.push(0); // the global grid is listed last (fixed priority 50)
    egui::Grid::new("grid_manager")
        .num_columns(5)
        .striped(true)
        .show(ui, |ui| {
            ui.label("Prio");
            ui.label("Name");
            ui.label("Step");
            ui.label("Comp");
            ui.label("Non Comp");
            ui.end_row();
            for &i in &order {
                let g = &grids[i];
                ui.label(g.priority.to_string());
                let r = ui.selectable_label(*sel == i, &g.name);
                if r.clicked() {
                    *sel = i;
                }
                if r.double_clicked() {
                    cmd = Some(GridCmd::Edit(i));
                }
                ui.horizontal(|ui| {
                    ui.label(g.step_text());
                    // one colour for both levels of the grid (reference: the Grid Manager swatch)
                    let mut c = color_of(g.color);
                    if ui
                        .color_edit_button_srgba(&mut c)
                        .on_hover_text(format!("{}: colour of the fine and coarse levels", g.name))
                        .changed()
                    {
                        cmd = Some(GridCmd::Color(i, color_code(c)));
                    }
                });
                if i == 0 {
                    // the global grid always applies (cannot be disabled)
                    ui.add_enabled(false, egui::Checkbox::new(&mut true.clone(), ""));
                    ui.add_enabled(false, egui::Checkbox::new(&mut true.clone(), ""));
                } else {
                    let (mut c, mut n) = (g.comp && g.enabled, g.non_comp && g.enabled);
                    let rc = ui
                        .checkbox(&mut c, "")
                        .on_hover_text(format!("{}: applies to component actions", g.name));
                    let rn = ui
                        .checkbox(&mut n, "")
                        .on_hover_text(format!("{}: applies to all other actions", g.name));
                    if rc.changed() || rn.changed() {
                        // both off = the grid is disabled (kept, not applied)
                        cmd = Some(GridCmd::Flags(i, c || n, c, n));
                    }
                }
                ui.end_row();
            }
        });
    ui.horizontal_wrapped(|ui| {
        if ui
            .button("Add Cartesian Grid")
            .on_hover_text("New local grid at the board origin, priority 1")
            .clicked()
        {
            cmd = Some(GridCmd::Add);
        }
        if ui
            .button("Add Polar Grid")
            .on_hover_text("New local polar grid at the board origin, priority 1")
            .clicked()
        {
            cmd = Some(GridCmd::AddPolar);
        }
    });
    // a second row: the panel does not wrap a row of buttons by itself
    ui.horizontal(|ui| {
        if ui
            .button("Properties…")
            .on_hover_text(
                "Edit the selected grid (Ctrl+G over the board edits the grid under the cursor)",
            )
            .clicked()
        {
            cmd = Some(GridCmd::Edit(*sel));
        }
        if ui
            .add_enabled(*sel != 0, egui::Button::new("Delete"))
            .on_hover_text("Delete the selected local grid (the global grid cannot be deleted)")
            .clicked()
        {
            cmd = Some(GridCmd::Delete(*sel));
        }
        if ui
            .add_enabled(*sel != 0, egui::Button::new("Up"))
            .on_hover_text("Raise the priority of the selected grid")
            .clicked()
        {
            cmd = Some(GridCmd::Priority(*sel, true));
        }
        if ui
            .add_enabled(*sel != 0, egui::Button::new("Down"))
            .on_hover_text("Lower the priority of the selected grid")
            .clicked()
        {
            cmd = Some(GridCmd::Priority(*sel, false));
        }
    });
    cmd
}

/// A short text field (the Properties panel keeps its width): like `crate::prop_text` – the typed text is kept until
/// the field is left, then handed out when it differs.
fn narrow_field(
    ui: &mut egui::Ui,
    salt: impl std::hash::Hash + std::fmt::Debug,
    value: &str,
) -> Option<String> {
    let id = ui.make_persistent_id(salt);
    let mut buf = ui
        .data(|d| d.get_temp::<String>(id))
        .unwrap_or_else(|| value.to_string());
    let r = ui.add(
        egui::TextEdit::singleline(&mut buf)
            .id(id.with("edit"))
            .desired_width(72.0),
    );
    if r.has_focus() || r.changed() || buf != value {
        ui.data_mut(|d| d.insert_temp(id, buf.clone()));
    }
    if r.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(id));
        if buf != value {
            return Some(buf);
        }
    }
    None
}

/// Guide Manager rows (Properties › Board with nothing selected, under the Grid Manager): Enabled, kind, X, Y (in the
/// board units), colour, delete; buttons Add (a kind at the board origin, then edited here) and Place (Place › Work
/// Guides of that kind).
pub(crate) fn guide_manager_ui(
    ui: &mut egui::Ui,
    board: &tr_model::Board,
    metric: bool,
) -> Option<GuideCmd> {
    let mut cmd = None;
    crate::inspector_section(ui, "GUIDE MANAGER");
    let guides = board.guides();
    let org = board.origin();
    if guides.is_empty() {
        ui.add(egui::Label::new("No snap guides yet.").wrap());
    } else {
        // two lines per guide (the panel is narrow): Enabled + kind, colour, Delete…; then X / Y
        for (i, g) in guides.iter().enumerate() {
            ui.horizontal(|ui| {
                let mut on = g.enabled;
                if ui
                    .checkbox(&mut on, g.kind.label())
                    .on_hover_text(format!("Guide {}: snaps the cursor when on", i + 1))
                    .changed()
                {
                    cmd = Some(GuideCmd::Set(
                        i,
                        SnapGuide {
                            enabled: on,
                            ..g.clone()
                        },
                    ));
                }
                let mut c = color_of(g.color);
                if ui
                    .color_edit_button_srgba(&mut c)
                    .on_hover_text(format!("Colour of guide {}", i + 1))
                    .changed()
                {
                    cmd = Some(GuideCmd::Set(
                        i,
                        SnapGuide {
                            color: color_code(c),
                            ..g.clone()
                        },
                    ));
                }
                if ui
                    .button("Delete…")
                    .on_hover_text(format!("Delete guide {} (asks first)", i + 1))
                    .clicked()
                {
                    cmd = Some(GuideCmd::Delete(i));
                }
            });
            ui.horizontal(|ui| {
                for (axis, v, o) in [("x", g.at.x, org.x), ("y", g.at.y, org.y)] {
                    // a horizontal guide has no X, a vertical one no Y
                    let used = !((axis == "x" && g.kind == GuideKind::Horizontal)
                        || (axis == "y" && g.kind == GuideKind::Vertical));
                    if !used {
                        continue;
                    }
                    ui.label(if axis == "x" { "X" } else { "Y" });
                    let shown = format_length(v - o, metric);
                    if let Some(n) = narrow_field(ui, ("guide", i, axis), &shown)
                        .and_then(|t| parse_length(&t, unit_of(metric)))
                        .and_then(|n| n.checked_add(o))
                        .map(file_res)
                    {
                        let mut ng = g.clone();
                        if axis == "x" {
                            ng.at.x = n;
                        } else {
                            ng.at.y = n;
                        }
                        cmd = Some(GuideCmd::Set(i, ng));
                    }
                }
            });
        }
    }
    ui.horizontal_wrapped(|ui| {
        ui.menu_button("Add Guide", |ui| {
            for k in GuideKind::ALL {
                if ui
                    .button(k.label())
                    .on_hover_text("A new guide at the board origin; type its X / Y in the list")
                    .clicked()
                {
                    cmd = Some(GuideCmd::Add(k));
                    ui.close();
                }
            }
        });
        ui.menu_button("Place Guide", |ui| {
            for k in GuideKind::ALL {
                if ui
                    .button(k.label())
                    .on_hover_text("Click on the board to place guides of this kind; Esc ends")
                    .clicked()
                {
                    cmd = Some(GuideCmd::Place(k));
                    ui.close();
                }
            }
        });
    });
    cmd
}

/// The G menu (over the board): the standard steps of the document's unit for X and Y, the same for X or Y alone,
/// Set Global Snap Grid… and Grid Properties. Returns the choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GridMenuCmd {
    /// Global step (X, Y; None = keep), metric.
    Step(Option<Coord>, Option<Coord>, bool),
    SnapDialog,
    Properties,
}

pub(crate) fn grid_menu_ui(
    ui: &mut egui::Ui,
    metric: bool,
    cur: &BoardGrid,
) -> Option<GridMenuCmd> {
    let mut out = None;
    let steps: Vec<(String, Coord)> = if metric {
        METRIC_STEPS_MM
            .iter()
            .map(|v| (format!("{v} mm"), tr_model::units::mm(*v)))
            .collect()
    } else {
        IMPERIAL_STEPS_MIL
            .iter()
            .map(|v| (format!("{v} mil"), tr_model::units::mil(*v)))
            .collect()
    };
    for (label, v) in &steps {
        let on = cur.step_x == *v && cur.step_y == *v;
        if ui.selectable_label(on, label).clicked() {
            out = Some(GridMenuCmd::Step(Some(*v), Some(*v), metric));
        }
    }
    ui.separator();
    ui.menu_button("Snap Grid X", |ui| {
        for (label, v) in &steps {
            if ui.selectable_label(cur.step_x == *v, label).clicked() {
                out = Some(GridMenuCmd::Step(Some(*v), None, metric));
            }
        }
    });
    ui.menu_button("Snap Grid Y", |ui| {
        for (label, v) in &steps {
            if ui.selectable_label(cur.step_y == *v, label).clicked() {
                out = Some(GridMenuCmd::Step(None, Some(*v), metric));
            }
        }
    });
    ui.separator();
    if ui.button("Set Global Snap Grid…  Ctrl+Shift+G").clicked() {
        out = Some(GridMenuCmd::SnapDialog);
    }
    if ui.button("Grid Properties…  Ctrl+G").clicked() {
        out = Some(GridMenuCmd::Properties);
    }
    out
}

impl TracetiumApp {
    /// Replace the grids of a board as one undo step.
    pub(crate) fn set_board_grids(
        &mut self,
        doc: &str,
        grids: Vec<BoardGrid>,
        label: &str,
    ) -> bool {
        let Some(ed) = self.project.as_mut().and_then(|p| p.board_editor(doc)) else {
            return false;
        };
        if ed.board.grids() == grids.as_slice() {
            return false;
        }
        ed.edit_with(label, |b| {
            b.set_grids(grids);
        });
        true
    }

    fn board_grids(&self, doc: &str) -> Option<Vec<BoardGrid>> {
        match self.project.as_ref()?.boards.get(doc)? {
            Ok(lb) => Some(lb.board().grids_or_default()),
            Err(_) => None,
        }
    }

    fn board_origin(&self, doc: &str) -> Point {
        self.project
            .as_ref()
            .and_then(|p| {
                p.boards
                    .get(doc)?
                    .as_ref()
                    .ok()
                    .map(|lb| lb.board().origin())
            })
            .unwrap_or(Point::ORIGIN)
    }

    fn board_guides(&self, doc: &str) -> Option<Vec<SnapGuide>> {
        match self.project.as_ref()?.boards.get(doc)? {
            Ok(lb) => Some(lb.board().guides().to_vec()),
            Err(_) => None,
        }
    }

    /// Replace the snap guides of a board as one undo step.
    pub(crate) fn set_board_guides(
        &mut self,
        doc: &str,
        guides: Vec<SnapGuide>,
        label: &str,
    ) -> bool {
        let Some(ed) = self.project.as_mut().and_then(|p| p.board_editor(doc)) else {
            return false;
        };
        if ed.board.guides() == guides.as_slice() {
            return false;
        }
        ed.edit_with(label, |b| {
            b.set_guides(guides);
        });
        true
    }

    /// Run a Guide Manager command.
    pub fn guide_cmd(&mut self, doc: &str, cmd: GuideCmd) {
        let Some(mut guides) = self.board_guides(doc) else {
            return;
        };
        match cmd {
            GuideCmd::Add(k) => {
                guides.push(SnapGuide::new(k, self.board_origin(doc)));
                self.set_board_guides(doc, guides, "Add Guide");
            }
            GuideCmd::Place(k) => {
                self.active_doc = Some(doc.to_string());
                self.tool = Some(crate::Tool::WorkGuide(k));
            }
            GuideCmd::Set(i, g) => {
                if let Some(x) = guides.get_mut(i) {
                    *x = g;
                    self.set_board_guides(doc, guides, "Change Guide");
                }
            }
            GuideCmd::Delete(i) => {
                if i < guides.len() {
                    self.guide_delete = Some(GuideDelete {
                        doc: doc.to_string(),
                        indices: vec![i],
                        guides: vec![guides[i].clone()],
                    });
                }
            }
            GuideCmd::DeleteMany(mut v) => {
                v.retain(|i| *i < guides.len());
                v.sort_unstable();
                v.dedup();
                if !v.is_empty() {
                    self.guide_delete = Some(GuideDelete {
                        doc: doc.to_string(),
                        guides: v.iter().map(|i| guides[*i].clone()).collect(),
                        indices: v,
                    });
                }
            }
            GuideCmd::SetMany(v) => {
                let mut changed = false;
                for (i, g) in v {
                    if let Some(x) = guides.get_mut(i) {
                        changed |= *x != g;
                        *x = g;
                    }
                }
                if changed {
                    self.set_board_guides(doc, guides, "Change Guide");
                }
            }
        }
    }

    /// View › Grids › Toggle Visible Grid Kind: the fine level of the global grid Lines ↔ Dots (one undo step).
    pub fn toggle_visible_grid_kind(&mut self, doc: &str) {
        let Some(mut g) = self.board_grids(doc) else {
            return;
        };
        g[0].fine = if g[0].fine == GridDraw::Lines {
            GridDraw::Dots
        } else {
            GridDraw::Lines
        };
        let k = g[0].fine.label();
        if self.set_board_grids(doc, g, "Change Grid") {
            self.messages.push(format!("Visible grid: {k}"));
        }
    }

    /// Run a Grid Manager command.
    pub(crate) fn grid_cmd(&mut self, doc: &str, cmd: GridCmd) {
        let Some(grids) = self.board_grids(doc) else {
            return;
        };
        match cmd {
            GridCmd::Add => {
                let origin = self
                    .project
                    .as_ref()
                    .and_then(|p| {
                        p.boards
                            .get(doc)?
                            .as_ref()
                            .ok()
                            .map(|lb| lb.board().origin())
                    })
                    .unwrap_or(Point::ORIGIN);
                let metric = grids[0].metric;
                let g = BoardGrid::local(&new_grid_name(&grids), origin, metric);
                self.grid_editor = Some(GridEditor {
                    doc: doc.to_string(),
                    index: None,
                    base: g.clone(),
                    grid: g,
                    link: true,
                    error: None,
                    pick: None,
                    picked: Vec::new(),
                });
            }
            GridCmd::AddPolar => {
                let origin = self.board_origin(doc);
                let metric = grids[0].metric;
                let g = BoardGrid::local_polar(&new_name(&grids, "New Polar Grid"), origin, metric);
                self.grid_editor = Some(GridEditor {
                    doc: doc.to_string(),
                    index: None,
                    base: g.clone(),
                    grid: g,
                    link: true,
                    error: None,
                    pick: None,
                    picked: Vec::new(),
                });
            }
            GridCmd::Color(i, c) => {
                let mut g = grids;
                if let Some(x) = g.get_mut(i) {
                    x.color = c;
                    x.color_large = c;
                }
                self.set_board_grids(doc, g, "Change Grid");
            }
            GridCmd::Edit(i) => {
                if let Some(g) = grids.get(i) {
                    self.grid_editor = Some(GridEditor {
                        doc: doc.to_string(),
                        index: Some(i),
                        link: g.step_x == g.step_y,
                        base: g.clone(),
                        grid: g.clone(),
                        error: None,
                        pick: None,
                        picked: Vec::new(),
                    });
                }
            }
            GridCmd::Delete(i) => {
                if i > 0 {
                    if let Some(g) = grids.get(i) {
                        self.grid_delete = Some(GridDelete {
                            doc: doc.to_string(),
                            index: i,
                            grid: g.clone(),
                        });
                    }
                }
            }
            GridCmd::Priority(i, up) => {
                let g = with_priority_move(grids, i, up);
                self.set_board_grids(doc, g, "Grid Priority");
            }
            GridCmd::Flags(i, en, c, n) => {
                let mut g = grids;
                if let Some(x) = g.get_mut(i) {
                    x.enabled = en;
                    if en {
                        x.comp = c;
                        x.non_comp = n;
                    }
                }
                self.set_board_grids(doc, g, "Change Grid");
            }
        }
    }

    /// Run a G-menu choice for the board `doc`; `at` = the cursor (Grid Properties edits the grid there).
    pub fn grid_menu_cmd(&mut self, doc: &str, cmd: GridMenuCmd, at: Option<Point>) {
        let Some(grids) = self.board_grids(doc) else {
            return;
        };
        match cmd {
            GridMenuCmd::Step(x, y, metric) => {
                let g = with_global_step(grids, x, y, metric);
                let text = g[0].step_text();
                if self.set_board_grids(doc, g, "Set Snap Grid") {
                    self.messages.push(format!("Snap grid: {text}"));
                }
            }
            GridMenuCmd::SnapDialog => {
                let g0 = &grids[0];
                self.snap_grid_dialog = Some(SnapGridDialog {
                    doc: doc.to_string(),
                    text: format_length(g0.step_x, g0.metric),
                    error: None,
                    sheet: false,
                });
            }
            GridMenuCmd::Properties => {
                let i = at
                    .and_then(|p| tr_model::grid::grid_index_at(&grids, p, false))
                    .unwrap_or(0);
                self.grid_cmd(doc, GridCmd::Edit(i));
            }
        }
    }

    /// The grid windows (called once per frame with the other dialogs).
    pub(crate) fn grid_windows(&mut self, ui: &mut egui::Ui) {
        self.snap_grid_window(ui);
        self.grid_editor_window(ui);
        self.grid_delete_window(ui);
        self.guide_delete_window(ui);
    }

    fn guide_delete_window(&mut self, ui: &mut egui::Ui) {
        let Some(d) = self.guide_delete.clone() else {
            return;
        };
        let mut open = true;
        let mut run = None;
        let resp = prompt_window(ui.ctx(), "Delete Guide")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos(egui::pos2(360.0, 220.0))
            .show(ui.ctx(), |ui| {
                ui.label(match d.indices.as_slice() {
                    [i] => format!("Delete snap guide {}?", i + 1),
                    v => format!("Delete {} snap guides?", v.len()),
                });
                ui.horizontal(|ui| {
                    if ui.button("Yes").on_hover_text("Delete (Enter)").clicked() {
                        run = Some(true);
                    }
                    if ui.button("No").on_hover_text("Keep it (Esc)").clicked() {
                        run = Some(false);
                    }
                });
                if !ui.ctx().egui_wants_keyboard_input()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    run = Some(true);
                }
            });
        esc_closes(ui.ctx(), &resp, &mut open);
        if !open || run.is_some() {
            self.guide_delete = None;
        }
        if run == Some(true) {
            if let Some(mut g) = self.board_guides(&d.doc) {
                let n0 = g.len();
                // from the highest index down so the lower ones keep their place
                for (i, asked) in d.indices.iter().zip(&d.guides).rev() {
                    if g.get(*i) == Some(asked) {
                        g.remove(*i);
                    }
                }
                if g.len() != n0 {
                    self.set_board_guides(&d.doc, g, "Delete Guide");
                    // Q-110 / Q-128: the deleted guides are no longer selected on the board
                    set_guide_selection(ui.ctx(), &d.doc, Vec::new());
                }
            }
        }
    }

    fn snap_grid_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut d) = self.snap_grid_dialog.take() else {
            return;
        };
        let mut open = true;
        let mut ok = false;
        let mut cancel = false;
        let resp = dialog_window(ui.ctx(), "Snap Grid")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos(egui::pos2(360.0, 220.0))
            .show(ui.ctx(), |ui| {
                ui.label(if d.sheet {
                    "Snap grid step of this sheet (mil, or type mm):"
                } else {
                    "Global snap grid step (a unit typed – mm / mil – also sets the board units):"
                });
                let r = ui.add(
                    egui::TextEdit::singleline(&mut d.text)
                        .id(egui::Id::new("snap_grid_value"))
                        .desired_width(160.0),
                );
                if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    ok = true;
                }
                if let Some(e) = &d.error {
                    ui.colored_label(crate::theme::palette(ui.ctx()).err, e);
                }
                ui.horizontal(|ui| {
                    if ui
                        .button("OK")
                        .on_hover_text("Set the step (Enter)")
                        .clicked()
                    {
                        ok = true;
                    }
                    if ui
                        .button("Cancel")
                        .on_hover_text("Close without a change (Esc)")
                        .clicked()
                    {
                        cancel = true;
                    }
                });
                if !ui.ctx().egui_wants_keyboard_input()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    ok = true;
                }
            });
        esc_closes(ui.ctx(), &resp, &mut open);
        if !open || cancel {
            return;
        }
        if ok && d.sheet {
            match crate::sheetgrid::parse_sheet_step(&d.text) {
                Some(v) => {
                    let ed = self.project.as_mut().and_then(|p| p.sheets.get_mut(&d.doc));
                    if let Some(Ok(ed)) = ed {
                        let m = crate::sheetgrid::set_snap_step(ed, &d.doc, v);
                        self.messages.push(m);
                    }
                }
                None => {
                    d.error = Some("Enter a step between 0 and 1000 mil (e.g. 25, 1.27mm)".into());
                    self.snap_grid_dialog = Some(d);
                }
            }
            return;
        }
        if ok {
            let t = d.text.trim().to_ascii_lowercase();
            let unit_mm = t.ends_with("mm");
            let unit_mil = t.ends_with("mil") || t.ends_with("mils");
            let metric = if unit_mm {
                true
            } else if unit_mil {
                false
            } else {
                !crate::board_units_mil(ui.ctx())
            };
            match parse_length(&t, unit_of(metric)).filter(|v| *v > 0 && *v <= 1000 * UNITS_PER_MIL)
            {
                Some(v) => {
                    if unit_mm || unit_mil {
                        crate::set_board_units_mil(ui.ctx(), !metric);
                    }
                    self.grid_menu_cmd(&d.doc, GridMenuCmd::Step(Some(v), Some(v), metric), None);
                }
                None => {
                    d.error = Some("Enter a step between 0 and 1000 mil (e.g. 0.5mm, 5mil)".into());
                    self.snap_grid_dialog = Some(d);
                }
            }
            return;
        }
        self.snap_grid_dialog = Some(d);
    }

    fn grid_editor_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut e) = self.grid_editor.take() else {
            return;
        };
        // a value being picked in the board view: the window steps aside until the clicks are done or Esc
        if e.pick.is_some() {
            if self.tool.is_none() {
                // the pick tool ended without its points (Esc, another tool): back to the editor unchanged
                e.pick = None;
                e.picked.clear();
            } else {
                self.grid_editor = Some(e);
                return;
            }
        }
        let global = e.index == Some(0);
        let polar = e.grid.polar.is_some();
        let mut open = true;
        let mut ok = false;
        let mut cancel = false;
        let mut pick: Option<GridPick> = None;
        let metric = e.grid.metric;
        let org = self.board_origin(&e.doc);
        let len_text = |c: Coord| format_length(c, metric);
        let title = if polar {
            "Polar Grid Editor"
        } else {
            "Cartesian Grid Editor"
        };
        let pick_button = |ui: &mut egui::Ui, p: GridPick, out: &mut Option<GridPick>| {
            let hint = if p.points() == 1 {
                "The editor steps aside: click the point on the board (Esc comes back)"
            } else {
                "The editor steps aside: click two points on the board (Esc comes back)"
            };
            if ui.button(p.label()).on_hover_text(hint).clicked() {
                *out = Some(p);
            }
        };
        let resp = dialog_window(ui.ctx(), title)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos(egui::pos2(340.0, 100.0))
            .show(ui.ctx(), |ui| {
                let link = e.link;
                let g = &mut e.grid;
                crate::inspector_section(ui, "SETTINGS");
                egui::Grid::new("grid_editor_settings")
                    .num_columns(2)
                    .show(ui, |ui| {
                        ui.label("Name");
                        ui.add_enabled(
                            !global,
                            egui::TextEdit::singleline(&mut g.name)
                                .id(egui::Id::new("grid_name"))
                                .desired_width(180.0),
                        );
                        ui.end_row();
                        ui.label("Unit");
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut g.metric, false, "Imperial");
                            ui.radio_value(&mut g.metric, true, "Metric");
                        });
                        ui.end_row();
                        if !global && !polar {
                            ui.label("Rotation");
                            if let Some(v) = crate::propfield::prop_value_of(
                                ui,
                                "grid_rot",
                                &format!("{}", g.rotation),
                                ("Rotation", Some("the grid")),
                                crate::propfield::angle_reason,
                            ) {
                                g.rotation = v.rem_euclid(360.0);
                            }
                            ui.end_row();
                        }
                    });
                if let Some(pg) = g.polar.as_mut() {
                    crate::inspector_section(ui, "STEPS");
                    egui::Grid::new("grid_editor_polar_steps")
                        .num_columns(2)
                        .show(ui, |ui| {
                            ui.label("Angular Step");
                            if let Some(v) = crate::propfield::prop_value_of(
                                ui,
                                "grid_astep",
                                &format!("{}°", trim_num(pg.angular_step)),
                                ("Angular Step", Some("the grid")),
                                |t| {
                                    crate::propfield::angle_reason(t).and_then(
                                        crate::propfield::num_check(
                                            |v| v > 0.0 && v <= 360.0,
                                            "must be above 0 and at most 360",
                                        ),
                                    )
                                },
                            ) {
                                pg.angular_step = v;
                            }
                            ui.end_row();
                            ui.label("Radial Step");
                            if let Some(v) = crate::propfield::prop_value_of(
                                ui,
                                "grid_rstep",
                                &len_text(pg.radial_step),
                                ("Radial Step", Some("the grid")),
                                |t| {
                                    crate::propfield::length_reason(t, unit_of(metric))
                                        .map(file_res)
                                        .and_then(crate::propfield::above_zero)
                                },
                            ) {
                                pg.radial_step = v;
                            }
                            ui.end_row();
                        });
                    pick_button(ui, GridPick::RadialStep, &mut pick);
                } else {
                    crate::inspector_section(ui, "STEPS");
                    egui::Grid::new("grid_editor_steps")
                        .num_columns(2)
                        .show(ui, |ui| {
                            ui.label("Step X");
                            // steps need not be whole file units (the record stores them as decimals)
                            if let Some(v) = crate::propfield::prop_value_of(
                                ui,
                                "grid_sx",
                                &len_text(g.step_x),
                                ("Step X", Some("the grid")),
                                |t| {
                                    crate::propfield::length_reason(t, unit_of(metric))
                                        .and_then(crate::propfield::above_zero)
                                },
                            ) {
                                g.step_x = v;
                                if link {
                                    g.step_y = v;
                                }
                            }
                            ui.end_row();
                            ui.label("Step Y");
                            ui.add_enabled_ui(!link, |ui| {
                                if let Some(v) = crate::propfield::prop_value_of(
                                    ui,
                                    "grid_sy",
                                    &len_text(g.step_y),
                                    ("Step Y", Some("the grid")),
                                    |t| {
                                        crate::propfield::length_reason(t, unit_of(metric))
                                            .and_then(crate::propfield::above_zero)
                                    },
                                ) {
                                    g.step_y = v;
                                }
                            });
                            ui.end_row();
                        });
                    if ui
                        .checkbox(&mut e.link, "Link X / Y")
                        .on_hover_text("Step Y follows Step X")
                        .changed()
                        && e.link
                    {
                        e.grid.step_y = e.grid.step_x;
                    }
                    // linked: only the X variants (they set both)
                    ui.horizontal_wrapped(|ui| {
                        pick_button(ui, GridPick::StepX, &mut pick);
                        if !e.link {
                            pick_button(ui, GridPick::StepY, &mut pick);
                        }
                        pick_button(ui, GridPick::StepXFromDx, &mut pick);
                        if !e.link {
                            pick_button(ui, GridPick::StepYFromDy, &mut pick);
                            pick_button(ui, GridPick::StepsFromDelta, &mut pick);
                        }
                    });
                }
                let g = &mut e.grid;
                if !global {
                    crate::inspector_section(ui, "ORIGIN");
                    egui::Grid::new("grid_editor_origin")
                        .num_columns(2)
                        .show(ui, |ui| {
                            for (label, key, v, o) in [
                                ("Origin X", "grid_ox", &mut g.origin.x, org.x),
                                ("Origin Y", "grid_oy", &mut g.origin.y, org.y),
                            ] {
                                ui.label(label);
                                if let Some(n) = crate::propfield::prop_value_of(
                                    ui,
                                    key,
                                    &len_text(*v - o),
                                    (label, Some("the grid")),
                                    |t| {
                                        crate::propfield::length_reason(t, unit_of(metric))
                                            .map(|n| file_res(n.saturating_add(o)))
                                    },
                                ) {
                                    *v = n;
                                }
                                ui.end_row();
                            }
                        });
                    pick_button(ui, GridPick::Origin, &mut pick);
                    if let Some(pg) = g.polar.as_mut() {
                        crate::inspector_section(ui, "ANGULAR RANGE");
                        egui::Grid::new("grid_editor_arange")
                            .num_columns(2)
                            .show(ui, |ui| {
                                for (label, key, v) in [
                                    ("Start Angle", "grid_a0", &mut pg.start_angle),
                                    ("End Angle", "grid_a1", &mut pg.end_angle),
                                ] {
                                    ui.label(label);
                                    if let Some(n) = crate::propfield::prop_value_of(
                                        ui,
                                        key,
                                        &format!("{}°", trim_num(*v)),
                                        (label, Some("the grid")),
                                        crate::propfield::angle_reason,
                                    ) {
                                        *v = n;
                                    }
                                    ui.end_row();
                                }
                            });
                        ui.label("Equal angles = the full circle");
                        crate::inspector_section(ui, "RADIAL RANGE");
                        egui::Grid::new("grid_editor_rrange")
                            .num_columns(2)
                            .show(ui, |ui| {
                                for (label, key, v) in [
                                    ("Min Radius", "grid_r0", &mut pg.radial_min),
                                    ("Max Radius", "grid_r1", &mut pg.radial_max),
                                ] {
                                    ui.label(label);
                                    if let Some(n) = crate::propfield::prop_value_of(
                                        ui,
                                        key,
                                        &len_text(*v),
                                        (label, Some("the grid")),
                                        |t| {
                                            crate::propfield::length_reason(t, unit_of(metric))
                                                .map(file_res)
                                                .and_then(crate::propfield::len_check(
                                                    |v| v >= 0,
                                                    "must not be below 0",
                                                ))
                                        },
                                    ) {
                                        *v = n;
                                    }
                                    ui.end_row();
                                }
                            });
                    } else {
                        crate::inspector_section(ui, "EXTENTS");
                        egui::Grid::new("grid_editor_extents")
                            .num_columns(2)
                            .show(ui, |ui| {
                                for (label, key, v) in [
                                    ("Width", "grid_qx", &mut g.extent_x),
                                    ("Height", "grid_qy", &mut g.extent_y),
                                ] {
                                    ui.label(label);
                                    if let Some(n) = crate::propfield::prop_value_of(
                                        ui,
                                        key,
                                        &len_text(*v),
                                        (label, Some("the grid")),
                                        |t| {
                                            crate::propfield::length_reason(t, unit_of(metric))
                                                .map(file_res)
                                        },
                                    ) {
                                        *v = n;
                                    }
                                    ui.end_row();
                                }
                                ui.label("Quadrants");
                                ui.horizontal(|ui| {
                                    for (bit, name) in
                                        [(1u8, "UL"), (0, "UR"), (2, "LL"), (3, "LR")]
                                    {
                                        let mut on = g.quadrants & (1 << bit) != 0;
                                        if ui
                                            .checkbox(&mut on, name)
                                            .on_hover_text(
                                                "Quadrant around the origin the grid covers",
                                            )
                                            .changed()
                                        {
                                            g.quadrants ^= 1 << bit;
                                        }
                                    }
                                });
                                ui.end_row();
                            });
                        ui.horizontal_wrapped(|ui| {
                            pick_button(ui, GridPick::Width, &mut pick);
                            pick_button(ui, GridPick::Height, &mut pick);
                            pick_button(ui, GridPick::WidthHeight, &mut pick);
                        });
                    }
                    ui.horizontal(|ui| {
                        ui.label("Applies to");
                        ui.checkbox(&mut g.comp, "Comp");
                        ui.checkbox(&mut g.non_comp, "Non Comp");
                    });
                }
                crate::inspector_section(ui, "DISPLAY");
                egui::Grid::new("grid_editor_display")
                    .num_columns(3)
                    .show(ui, |ui| {
                        for (label, key, v, c) in [
                            ("Fine", "grid_fine", &mut g.fine, &mut g.color),
                            ("Coarse", "grid_coarse", &mut g.coarse, &mut g.color_large),
                        ] {
                            ui.label(label);
                            egui::ComboBox::from_id_salt(key)
                                .selected_text(v.label())
                                .show_ui(ui, |ui| {
                                    for k in GridDraw::ALL {
                                        ui.selectable_value(v, k, k.label());
                                    }
                                });
                            ui.horizontal(|ui| {
                                let mut col = color_of(*c);
                                if ui
                                    .color_edit_button_srgba(&mut col)
                                    .on_hover_text(format!(
                                        "Choose the colour of the {label} level"
                                    ))
                                    .changed()
                                {
                                    *c = color_code(col);
                                }
                                if ui.small_button("Lighter").clicked() {
                                    *c = shade(*c, true);
                                }
                                if ui.small_button("Darker").clicked() {
                                    *c = shade(*c, false);
                                }
                            });
                            ui.end_row();
                        }
                        ui.label("Multiplier");
                        egui::ComboBox::from_id_salt("grid_mult")
                            .selected_text(format!("{}x Grid Step", g.mult_large))
                            .show_ui(ui, |ui| {
                                for m in [2, 5, 10] {
                                    ui.selectable_value(
                                        &mut g.mult_large,
                                        m,
                                        format!("{m}x Grid Step"),
                                    );
                                }
                            });
                        if ui
                            .button("Reset to Default")
                            .on_hover_text("Default colours of both levels")
                            .clicked()
                        {
                            g.color = GRID_COLOR;
                            g.color_large = GRID_COLOR_LARGE;
                        }
                        ui.end_row();
                    });
                if let Some(err) = &e.error {
                    ui.colored_label(crate::theme::palette(ui.ctx()).err, err);
                }
                ui.horizontal(|ui| {
                    if ui.button("OK").on_hover_text("Apply (Enter)").clicked() {
                        ok = true;
                    }
                    if ui
                        .button("Cancel")
                        .on_hover_text("Close without a change (Esc)")
                        .clicked()
                    {
                        cancel = true;
                    }
                });
                if !ui.ctx().egui_wants_keyboard_input()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    ok = true;
                }
            });
        esc_closes(ui.ctx(), &resp, &mut open);
        if !open || cancel {
            return;
        }
        if let Some(p) = pick {
            // the board view takes the clicks (tool GridPick); the window comes back with the value
            e.pick = Some(p);
            e.picked.clear();
            e.error = None;
            self.active_doc = Some(e.doc.clone());
            self.tool = Some(crate::Tool::GridPick);
            self.grid_editor = Some(e);
            return;
        }
        if ok {
            if e.grid.name.trim().is_empty() {
                e.error = Some("The grid needs a name".into());
                self.grid_editor = Some(e);
                return;
            }
            if let Some(pg) = &e.grid.polar {
                if pg.radial_max < pg.radial_min {
                    e.error = Some("Max Radius is below Min Radius".into());
                    self.grid_editor = Some(e);
                    return;
                }
            }
            let Some(grids) = self.board_grids(&e.doc) else {
                return;
            };
            let (new, label) = match e.index {
                None => (with_new_grid(grids, e.grid.clone()), "Add Grid"),
                Some(i) => {
                    let mut g = grids;
                    match g.get_mut(i) {
                        Some(x) if *x == e.base => *x = e.grid.clone(),
                        _ => {
                            e.error = Some(GRID_CHANGED.into());
                            self.grid_editor = Some(e);
                            return;
                        }
                    }
                    (g, "Change Grid")
                }
            };
            self.set_board_grids(&e.doc, new, label);
            return;
        }
        self.grid_editor = Some(e);
    }

    /// A click of the board view while a grid editor picks a value: the point is kept; with all points the value is
    /// set and the editor comes back (returns true – the pick tool ends).
    pub(crate) fn grid_pick_click(editor: &mut GridEditor, at: Point) -> bool {
        let Some(p) = editor.pick else {
            return true;
        };
        editor.picked.push(at);
        if editor.picked.len() < p.points() {
            return false;
        }
        let pts = std::mem::take(&mut editor.picked);
        editor.pick = None;
        if let Err(m) = apply_pick(&mut editor.grid, editor.link, p, &pts) {
            editor.error = Some(m);
        } else {
            editor.error = None;
        }
        true
    }

    fn grid_delete_window(&mut self, ui: &mut egui::Ui) {
        let Some(d) = self.grid_delete.clone() else {
            return;
        };
        let mut open = true;
        let mut run = None;
        let resp = prompt_window(ui.ctx(), "Delete Grid")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos(egui::pos2(360.0, 220.0))
            .show(ui.ctx(), |ui| {
                ui.label(format!("Delete the grid \"{}\"?", d.grid.name));
                ui.horizontal(|ui| {
                    if ui.button("Yes").clicked() {
                        run = Some(true);
                    }
                    if ui.button("No").clicked() {
                        run = Some(false);
                    }
                });
                if !ui.ctx().egui_wants_keyboard_input()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    run = Some(true);
                }
            });
        esc_closes(ui.ctx(), &resp, &mut open);
        if !open || run.is_some() {
            self.grid_delete = None;
        }
        if run == Some(true) {
            if let Some(mut g) = self.board_grids(&d.doc) {
                if d.index > 0 && g.get(d.index) == Some(&d.grid) {
                    g.remove(d.index);
                    self.set_board_grids(&d.doc, g, "Delete Grid");
                } else {
                    self.messages.push(format!(
                        "Delete Grid: nothing deleted, \"{}\" was changed or removed on the board meanwhile",
                        d.grid.name
                    ));
                }
            }
        }
    }
}

/// Visible grid of a board (drawn under the board's objects): the fine level of every enabled grid where its step
/// is at least 6 px on screen, the coarse level (multiplier × step) likewise; the global grid only over the board
/// shape's box, a local grid over its own area (a rotated grid along its own axes, a polar grid as rings and spokes
/// over its ranges). Only the part in view is drawn, at most ~15 000 marks per level. The enabled snap guides on top
/// (a linear guide across the view, a point guide as a small cross in a circle).
pub fn paint_grids(painter: &egui::Painter, view: &tr_render::View, board: &tr_model::Board) {
    paint_grids_with(painter, view, board, board.guides(), &[], None);
}

/// [`paint_grids`] with the guides to draw given (Q-110: a guide being dragged stands at its live point), the selected
/// guides (drawn thicker with a handle at their point) and the guide under the pointer (Q-128: drawn lighter and
/// thicker). A Lines level of a local Cartesian grid is drawn only in its enabled quadrants and gives way where a
/// local grid of higher priority takes over (Q-128); the global grid's marks give way to every enabled local grid.
/// Returns per grid how many marks gave way (line pieces cut away, dots left out).
pub fn paint_grids_with(
    painter: &egui::Painter,
    view: &tr_render::View,
    board: &tr_model::Board,
    guides: &[SnapGuide],
    selected: &[usize],
    hovered: Option<usize>,
) -> Vec<usize> {
    let grids = board.grids_or_default();
    // Q-128: per grid, the marks that gave way to a grid of higher priority (the paint report)
    let mut yielded = vec![0usize; grids.len()];
    let bb = board.bbox();
    let col = |c: i64, a: f32| {
        let x = color_of(c);
        egui::Color32::from_rgb(x.r().max(70), x.g().max(70), x.b().max(70)).gamma_multiply(a)
    };
    // the world rectangle in view
    let clip = painter.clip_rect();
    let (w0, w1) = (
        view.to_world(clip.left_top()),
        view.to_world(clip.right_bottom()),
    );
    let (vx0, vx1) = (w0.x.min(w1.x), w0.x.max(w1.x));
    let (vy0, vy1) = (w0.y.min(w1.y), w0.y.max(w1.y));
    for (i, g) in grids.iter().enumerate() {
        if i > 0 && !g.enabled {
            continue;
        }
        if let Some(pg) = &g.polar {
            paint_polar(painter, view, g, pg, &col);
            continue;
        }
        // the grid's area in its own axes (relative to the origin)
        let rot = if i == 0 { 0.0 } else { g.rotation };
        let (s, c) = rot.to_radians().sin_cos();
        let to_world = |lx: f64, ly: f64| {
            Point::new(
                g.origin.x + (lx * c - ly * s).round() as Coord,
                g.origin.y + (lx * s + ly * c).round() as Coord,
            )
        };
        let to_local = |x: f64, y: f64| {
            let (dx, dy) = (x - g.origin.x as f64, y - g.origin.y as f64);
            (dx * c + dy * s, -dx * s + dy * c)
        };
        let (mut x0, mut y0, mut x1, mut y1) = if i == 0 {
            (
                (bb.min.x - g.origin.x) as f64,
                (bb.min.y - g.origin.y) as f64,
                (bb.max.x - g.origin.x) as f64,
                (bb.max.y - g.origin.y) as f64,
            )
        } else {
            let q = |b: u8| g.quadrants & (1 << b) != 0;
            let (ex, ey) = (g.extent_x as f64, g.extent_y as f64);
            (
                if q(1) || q(2) { -ex } else { 0.0 },
                if q(2) || q(3) { -ey } else { 0.0 },
                if q(0) || q(3) { ex } else { 0.0 },
                if q(0) || q(1) { ey } else { 0.0 },
            )
        };
        // only the part in view: the view's corners in the grid's axes
        let corners = [
            to_local(vx0 as f64, vy0 as f64),
            to_local(vx1 as f64, vy0 as f64),
            to_local(vx0 as f64, vy1 as f64),
            to_local(vx1 as f64, vy1 as f64),
        ];
        let fold = |f: fn(f64, f64) -> f64, k: usize| {
            corners
                .iter()
                .map(|p| if k == 0 { p.0 } else { p.1 })
                .reduce(f)
                .unwrap_or(0.0)
        };
        x0 = x0.max(fold(f64::min, 0));
        x1 = x1.min(fold(f64::max, 0));
        y0 = y0.max(fold(f64::min, 1));
        y1 = y1.min(fold(f64::max, 1));
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        // the quadrant mask of a local grid: a mark is drawn only where the grid applies; a mark of the global grid
        // only where no enabled local grid takes over (the local grid is drawn there instead)
        // Q-128: the grids this one gives way to (every enabled local grid for the global one; the local grids of
        // higher priority for a local one)
        let locals: Vec<&BoardGrid> = higher_locals(&grids, i);
        let gave_way = std::cell::Cell::new(0usize);
        let inside = |lx: f64, ly: f64| {
            let w = to_world(lx, ly);
            if i > 0 {
                let q = match (lx >= 0.0, ly >= 0.0) {
                    (true, true) => 0,
                    (false, true) => 1,
                    (false, false) => 2,
                    (true, false) => 3,
                };
                if g.quadrants & (1 << q) == 0 {
                    return false;
                }
            }
            if locals.iter().any(|x| x.contains(w)) {
                gave_way.set(gave_way.get() + 1);
                return false;
            }
            true
        };
        for (level, mult, kind, cc, alpha) in [
            (0, 1, g.fine, g.color, 0.55),
            (1, g.mult_large.max(1), g.coarse, g.color_large, 0.8),
        ] {
            if kind == GridDraw::None {
                continue;
            }
            let (sx, sy) = ((g.step_x * mult) as f64, (g.step_y * mult) as f64);
            if sx.min(sy) * view.scale < 6.0 {
                continue;
            }
            let (kx0, kx1) = ((x0 / sx).ceil() as i64, (x1 / sx).floor() as i64);
            let (ky0, ky1) = ((y0 / sy).ceil() as i64, (y1 / sy).floor() as i64);
            let (nx, ny) = ((kx1 - kx0 + 1).max(0), (ky1 - ky0 + 1).max(0));
            let colr = col(cc, alpha);
            match kind {
                GridDraw::Lines => {
                    if nx + ny > 4000 {
                        continue;
                    }
                    // Q-110: one line as its drawn pieces – a local grid's in its enabled quadrants, the global
                    // grid's where no enabled local grid takes over
                    let seg = |p0: (f64, f64), p1: (f64, f64)| {
                        let (w0, w1) = (to_world(p0.0, p0.1), to_world(p1.0, p1.1));
                        let spans = uncovered_spans(
                            (w0.x as f64, w0.y as f64),
                            (w1.x as f64, w1.y as f64),
                            &locals,
                        );
                        // Q-128: a line not drawn whole gave way to a grid of higher priority
                        if spans != [(0.0, 1.0)] {
                            gave_way.set(gave_way.get() + 1);
                        }
                        for (t0, t1) in spans {
                            let at = |t: f64| {
                                view.to_screen(to_world(
                                    p0.0 + t * (p1.0 - p0.0),
                                    p0.1 + t * (p1.1 - p0.1),
                                ))
                            };
                            painter.line_segment([at(t0), at(t1)], (0.5, colr));
                        }
                    };
                    for k in kx0..=kx1 {
                        let x = k as f64 * sx;
                        if i == 0 {
                            seg((x, y0), (x, y1));
                        } else {
                            for (a, b) in quadrant_spans(g.quadrants, true, x, y0, y1) {
                                seg((x, a), (x, b));
                            }
                        }
                    }
                    for k in ky0..=ky1 {
                        let y = k as f64 * sy;
                        if i == 0 {
                            seg((x0, y), (x1, y));
                        } else {
                            for (a, b) in quadrant_spans(g.quadrants, false, y, x0, x1) {
                                seg((a, y), (b, y));
                            }
                        }
                    }
                }
                _ => {
                    if nx * ny > 15_000 {
                        continue;
                    }
                    let r = if level == 1 { 1.2 } else { 0.8 };
                    let mut mesh = egui::Mesh::default();
                    for a in kx0..=kx1 {
                        for b in ky0..=ky1 {
                            let (lx, ly) = (a as f64 * sx, b as f64 * sy);
                            if !inside(lx, ly) {
                                continue;
                            }
                            let p = view.to_screen(to_world(lx, ly));
                            if clip.contains(p) {
                                mesh.add_colored_rect(
                                    egui::Rect::from_center_size(p, egui::vec2(2.0 * r, 2.0 * r)),
                                    colr,
                                );
                            }
                        }
                    }
                    painter.add(egui::Shape::mesh(mesh));
                }
            }
        }
        yielded[i] = gave_way.get();
    }
    paint_guides(
        painter,
        view,
        guides,
        selected,
        hovered,
        (vx0, vy0, vx1, vy1),
    );
    yielded
}

/// A polar grid: rings every radial step and spokes every angular step over its ranges (the coarse level every
/// multiplier-th ring / spoke); dots where rings and spokes cross.
fn paint_polar(
    painter: &egui::Painter,
    view: &tr_render::View,
    g: &BoardGrid,
    pg: &PolarGrid,
    col: &dyn Fn(i64, f32) -> egui::Color32,
) {
    let o = g.origin;
    let at = |r: f64, a: f64| {
        let t = a.to_radians();
        view.to_screen(Point::new(
            o.x + (r * t.cos()).round() as Coord,
            o.y + (r * t.sin()).round() as Coord,
        ))
    };
    let span = pg.span();
    let full = span >= 360.0;
    let rs = pg.radial_step.max(1) as f64;
    let st = pg.angular_step.max(1e-3);
    let (rmin, rmax) = (
        pg.radial_min as f64,
        pg.radial_max.max(pg.radial_min) as f64,
    );
    for (level, mult, kind, cc, alpha) in [
        (0, 1, g.fine, g.color, 0.55),
        (1, g.mult_large.max(1), g.coarse, g.color_large, 0.8),
    ] {
        if kind == GridDraw::None || rs * mult as f64 * view.scale < 6.0 {
            continue;
        }
        let colr = col(cc, alpha);
        let rings: Vec<f64> = (0..)
            .map(|k| rmin + (k * mult) as f64 * rs)
            .take_while(|r| *r <= rmax + 0.5)
            .take(2000)
            .collect();
        let n_sp = ((span / st).floor() as i64 / mult + 1).clamp(1, 3600);
        let spokes: Vec<f64> = (0..n_sp)
            .map(|k| pg.start_angle + (k * mult) as f64 * st)
            .filter(|a| full || (*a - pg.start_angle) <= span + 1e-9)
            .collect();
        match kind {
            GridDraw::Lines => {
                if rings.len() + spokes.len() > 4000 {
                    continue;
                }
                for &r in &rings {
                    if r < 0.5 {
                        continue;
                    }
                    let seg = ((span * r * view.scale) / 40.0).clamp(12.0, 360.0) as usize;
                    let pts: Vec<egui::Pos2> = (0..=seg)
                        .map(|k| at(r, pg.start_angle + span * k as f64 / seg as f64))
                        .collect();
                    painter.add(egui::Shape::line(pts, (0.5, colr)));
                }
                for &a in &spokes {
                    painter.line_segment([at(rmin, a), at(rmax, a)], (0.5, colr));
                }
            }
            _ => {
                if rings.len() * spokes.len() > 15_000 {
                    continue;
                }
                let r0 = if level == 1 { 1.2 } else { 0.8 };
                let mut mesh = egui::Mesh::default();
                for &r in &rings {
                    for &a in &spokes {
                        let p = at(r, a);
                        if painter.clip_rect().contains(p) {
                            mesh.add_colored_rect(
                                egui::Rect::from_center_size(p, egui::vec2(2.0 * r0, 2.0 * r0)),
                                colr,
                            );
                        }
                        if r < 0.5 {
                            break;
                        }
                    }
                }
                painter.add(egui::Shape::mesh(mesh));
            }
        }
    }
}

/// The enabled snap guides: a linear guide as a dashed-looking thin line across the view, a point guide as a cross in
/// a circle.
fn paint_guides(
    painter: &egui::Painter,
    view: &tr_render::View,
    guides: &[SnapGuide],
    selected: &[usize],
    hovered: Option<usize>,
    (vx0, vy0, vx1, vy1): (Coord, Coord, Coord, Coord),
) {
    let span = ((vx1 - vx0) as f64).hypot((vy1 - vy0) as f64);
    let (cx, cy) = (((vx0 + vx1) / 2) as f64, ((vy0 + vy1) / 2) as f64);
    for (gi, g) in guides.iter().enumerate().filter(|(_, g)| g.enabled) {
        // Q-110 / Q-128: a selected guide thicker, with a handle at its point; the guide under the pointer lighter
        // and thicker (hover highlight)
        let sel = selected.contains(&gi);
        let hov = hovered == Some(gi);
        let c = if hov {
            color_of(g.color).lerp_to_gamma(egui::Color32::WHITE, 0.45)
        } else {
            color_of(g.color)
        };
        let width = match (sel, hov) {
            (true, _) => 2.5,
            (false, true) => 2.0,
            _ => 1.0,
        };
        let stroke = egui::Stroke::new(width, c);
        if sel {
            painter.rect_stroke(
                egui::Rect::from_center_size(view.to_screen(g.at), egui::vec2(8.0, 8.0)),
                0.0,
                egui::Stroke::new(1.5, egui::Color32::WHITE),
                egui::StrokeKind::Middle,
            );
        }
        let (ax, ay) = (g.at.x as f64, g.at.y as f64);
        let dir = match g.kind {
            GuideKind::Horizontal => (1.0, 0.0),
            GuideKind::Vertical => (0.0, 1.0),
            GuideKind::Plus45 => (1.0, 1.0),
            GuideKind::Minus45 => (1.0, -1.0),
            GuideKind::Point => {
                let p = view.to_screen(g.at);
                painter.circle_stroke(p, 5.0, stroke);
                painter.line_segment([p - egui::vec2(7.0, 0.0), p + egui::vec2(7.0, 0.0)], stroke);
                painter.line_segment([p - egui::vec2(0.0, 7.0), p + egui::vec2(0.0, 7.0)], stroke);
                continue;
            }
        };
        let n = (dir.0 as f64).hypot(dir.1);
        let (ux, uy) = (dir.0 / n, dir.1 / n);
        // the point of the line nearest to the view centre, then the view's diagonal both ways
        let t = (cx - ax) * ux + (cy - ay) * uy;
        let (px, py) = (ax + t * ux, ay + t * uy);
        let p = |k: f64| {
            view.to_screen(Point::new(
                (px + k * span * ux).round() as Coord,
                (py + k * span * uy).round() as Coord,
            ))
        };
        painter.line_segment([p(-1.0), p(1.0)], stroke);
    }
}

/// QUEUE Q-128: memory key of the snap guides selected on board `doc` (ascending indices into `Board::guides`).
fn guide_sel_id(doc: &str) -> egui::Id {
    egui::Id::new(("bguide_sel", doc))
}

/// QUEUE Q-128: the snap guides selected on board `doc` (click, Shift+click, area selection), ascending.
pub fn guide_selection(ctx: &egui::Context, doc: &str) -> Vec<usize> {
    ctx.data(|d| d.get_temp::<Vec<usize>>(guide_sel_id(doc)))
        .unwrap_or_default()
}

/// QUEUE Q-128: replace the guide selection of board `doc` (sorted, without duplicates; empty = none).
pub fn set_guide_selection(ctx: &egui::Context, doc: &str, mut v: Vec<usize>) {
    v.sort_unstable();
    v.dedup();
    ctx.data_mut(|d| {
        if v.is_empty() {
            d.remove::<Vec<usize>>(guide_sel_id(doc));
        } else {
            d.insert_temp(guide_sel_id(doc), v);
        }
    });
}

/// QUEUE Q-128: Shift+click on guide `gi` adds it to the guide selection, or takes it out when it is in it.
/// The selected snap guides of board `doc` (valid indices, ascending) – Q-136 copy / duplicate.
pub fn selected_guides(ctx: &egui::Context, doc: &str, guides: &[SnapGuide]) -> Vec<SnapGuide> {
    let mut v: Vec<usize> = guide_selection(ctx, doc)
        .into_iter()
        .filter(|i| *i < guides.len())
        .collect();
    v.sort_unstable();
    v.dedup();
    v.into_iter().map(|i| guides[i].clone()).collect()
}

pub fn toggle_guide(sel: &mut Vec<usize>, gi: usize) {
    if let Some(k) = sel.iter().position(|x| *x == gi) {
        sel.remove(k);
    } else {
        sel.push(gi);
        sel.sort_unstable();
    }
}

/// Unit direction of a linear guide ((0, 0) for a point guide).
fn guide_dir(kind: GuideKind) -> (f64, f64) {
    let h = std::f64::consts::FRAC_1_SQRT_2;
    match kind {
        GuideKind::Horizontal => (1.0, 0.0),
        GuideKind::Vertical => (0.0, 1.0),
        GuideKind::Plus45 => (h, h),
        GuideKind::Minus45 => (h, -h),
        GuideKind::Point => (0.0, 0.0),
    }
}

/// QUEUE Q-128: the enabled snap guides an area selection takes (the board's rubber band, same rules as for objects):
/// left→right (`touching` false) = inside – a point guide whose point lies in the frame (a linear guide is endless and
/// never lies inside); right→left (`touching`) = touching – also every linear guide that crosses the frame. Disabled
/// guides are not drawn and are not taken.
pub fn guides_in_area(guides: &[SnapGuide], area: tr_model::Rect, touching: bool) -> Vec<usize> {
    let (x0, x1) = (area.min.x.min(area.max.x), area.min.x.max(area.max.x));
    let (y0, y1) = (area.min.y.min(area.max.y), area.min.y.max(area.max.y));
    guides
        .iter()
        .enumerate()
        .filter(|(_, g)| g.enabled)
        .filter(|(_, g)| {
            if !g.kind.is_linear() {
                return (x0..=x1).contains(&g.at.x) && (y0..=y1).contains(&g.at.y);
            }
            if !touching {
                return false;
            }
            // the frame's corners on both sides of the line (or one on it) = the line crosses the frame
            let (dx, dy) = guide_dir(g.kind);
            let side = |x: Coord, y: Coord| ((x - g.at.x) as f64) * dy - ((y - g.at.y) as f64) * dx;
            let s = [side(x0, y0), side(x1, y0), side(x0, y1), side(x1, y1)];
            s.iter().any(|v| *v >= 0.0) && s.iter().any(|v| *v <= 0.0)
        })
        .map(|(i, _)| i)
        .collect()
}

/// QUEUE Q-128: Ctrl+arrow on the selected guides – each moves by (`dx`, `dy`) (a horizontal guide only up / down,
/// a vertical one only left / right, the others both ways), onto the file resolution. Returns how many moved.
pub fn nudge_guides(guides: &mut [SnapGuide], sel: &[usize], dx: Coord, dy: Coord) -> usize {
    let mut n = 0;
    for &i in sel {
        let Some(g) = guides.get_mut(i) else {
            continue;
        };
        let (mx, my) = match g.kind {
            GuideKind::Horizontal => (0, dy),
            GuideKind::Vertical => (dx, 0),
            _ => (dx, dy),
        };
        if mx == 0 && my == 0 {
            continue;
        }
        // only the moved coordinate goes onto the file resolution (the other one stays as it was)
        let q = |v: Coord, d: Coord| if d == 0 { v } else { file_res(v + d) };
        g.at = Point::new(q(g.at.x, mx), q(g.at.y, my));
        n += 1;
    }
    n
}

/// QUEUE Q-128: the enabled local grids that take over from local grid `i` where their areas overlap – those with a
/// lower priority number, or the same number and listed before it (as [`tr_model::grid::grid_index_at`] chooses).
/// The global grid (index 0) gives way to every local grid (see [`uncovered_spans`]).
pub fn higher_locals(grids: &[BoardGrid], i: usize) -> Vec<&BoardGrid> {
    let Some(me) = grids.get(i) else {
        return Vec::new();
    };
    if i == 0 {
        return grids.iter().skip(1).filter(|x| x.enabled).collect();
    }
    grids
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(j, x)| *j != i && x.enabled && (x.priority, *j) < (me.priority, i))
        .map(|(_, x)| x)
        .collect()
}

/// QUEUE Q-128: what the last frame drew of the grids and guides on a board, for tests and ui-scripts: the guide
/// under the pointer (hover highlight), the selected guides, and per grid how many of its marks (line pieces cut
/// away / dots left out) gave way to a grid of higher priority.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GridPaint {
    pub hovered: Option<usize>,
    pub selected: Vec<usize>,
    pub yielded: Vec<usize>,
}

fn grid_paint_id(doc: &str) -> egui::Id {
    egui::Id::new(("grid_paint_report", doc))
}

/// QUEUE Q-128: the [`GridPaint`] report of the last frame of board `doc`.
pub fn grid_paint(ctx: &egui::Context, doc: &str) -> Option<GridPaint> {
    ctx.data(|d| d.get_temp::<GridPaint>(grid_paint_id(doc)))
}

pub(crate) fn set_grid_paint(ctx: &egui::Context, doc: &str, r: GridPaint) {
    ctx.data_mut(|d| d.insert_temp(grid_paint_id(doc), r));
}

/// QUEUE Q-128: the status bar text while the pointer is over snap guide `i` (select tool).
pub fn guide_hover_hint(i: usize, g: &SnapGuide) -> String {
    format!(
        "Snap guide {} ({}): click selects, Shift+click adds, drag moves, double-click opens its properties",
        i + 1,
        g.kind.label()
    )
}

/// QUEUE Q-128: Properties › Snap Guide – the guides selected on the board (one or several): Kind, X, Y (in the board
/// units), Color, Enabled. A value the selected guides do not share is shown as "*" and is kept until it is set;
/// every change is ONE undo step ("Change Guide") for all of them. X is not used by horizontal guides, Y not by
/// vertical ones (the row is left out when no selected guide uses it).
pub(crate) fn guide_properties_ui(
    ui: &mut egui::Ui,
    board: &tr_model::Board,
    sel: &[usize],
    metric: bool,
) -> Option<GuideCmd> {
    let guides = board.guides();
    let org = board.origin();
    let picked: Vec<(usize, &SnapGuide)> = sel
        .iter()
        .filter_map(|i| Some((*i, guides.get(*i)?)))
        .collect();
    let (first_i, first) = *picked.first()?;
    let mut cmd = None;
    crate::inspector_section(ui, "SNAP GUIDE");
    // Q-110: the label names the one guide (ui-scripts wait for it)
    if picked.len() == 1 {
        ui.strong(format!(
            "Selected: guide {} ({})",
            first_i + 1,
            first.kind.label()
        ));
    } else {
        ui.strong(format!("Selected: {} guides", picked.len()));
    }
    let same = |f: &dyn Fn(&SnapGuide) -> String| {
        let v = f(first);
        picked.iter().all(|(_, g)| f(g) == v).then_some(v)
    };
    let apply = |f: &dyn Fn(&mut SnapGuide)| {
        Some(GuideCmd::SetMany(
            picked
                .iter()
                .map(|(i, g)| {
                    let mut ng = (*g).clone();
                    f(&mut ng);
                    (*i, ng)
                })
                .collect(),
        ))
    };
    egui::Grid::new("guide_props")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Kind");
            let kind_text = same(&|g| g.kind.label().to_string()).unwrap_or_else(|| "*".into());
            egui::ComboBox::from_id_salt("guide_props_kind")
                .selected_text(kind_text)
                .show_ui(ui, |ui| {
                    for k in GuideKind::ALL {
                        if ui.selectable_label(false, k.label()).clicked() {
                            cmd = apply(&|g| g.kind = k);
                        }
                    }
                });
            ui.end_row();
            for (axis, label) in [("x", "Guide X"), ("y", "Guide Y")] {
                let uses = |g: &SnapGuide| {
                    !((axis == "x" && g.kind == GuideKind::Horizontal)
                        || (axis == "y" && g.kind == GuideKind::Vertical))
                };
                let users: Vec<&SnapGuide> =
                    picked.iter().map(|(_, g)| *g).filter(|g| uses(g)).collect();
                let Some(u0) = users.first() else {
                    continue;
                };
                let val = |g: &SnapGuide| if axis == "x" { g.at.x } else { g.at.y };
                let o = if axis == "x" { org.x } else { org.y };
                let text = if users.iter().all(|g| val(g) == val(u0)) {
                    format_length(val(u0) - o, metric)
                } else {
                    "*".to_string()
                };
                ui.label(label).on_hover_text(if axis == "x" {
                    "X of the guide's point (horizontal guides have none)"
                } else {
                    "Y of the guide's point (vertical guides have none)"
                });
                if let Some(n) = narrow_field(ui, ("guide_props", axis, sel.to_vec()), &text)
                    .filter(|t| t.trim() != "*")
                    .and_then(|t| parse_length(&t, unit_of(metric)))
                    .and_then(|n| n.checked_add(o))
                    .map(file_res)
                {
                    cmd = apply(&|g| {
                        if uses(g) {
                            if axis == "x" {
                                g.at.x = n;
                            } else {
                                g.at.y = n;
                            }
                        }
                    });
                }
                ui.end_row();
            }
            ui.label("Color");
            let mut c = color_of(first.color);
            if ui
                .color_edit_button_srgba(&mut c)
                .on_hover_text(if same(&|g| g.color.to_string()).is_some() {
                    "Colour of the selected guides"
                } else {
                    "Colour of the selected guides (now mixed: *)"
                })
                .changed()
            {
                let code = color_code(c);
                cmd = apply(&|g| g.color = code);
            }
            ui.end_row();
            ui.label("Enabled");
            let mixed = same(&|g| g.enabled.to_string()).is_none();
            let mut on = first.enabled && !mixed;
            if ui
                .add(egui::Checkbox::new(&mut on, "").indeterminate(mixed))
                .on_hover_text("Off: the guide is not drawn and does not pull the cursor")
                .changed()
            {
                cmd = apply(&|g| g.enabled = on);
            }
            ui.end_row();
        });
    if ui
        .button("Delete…")
        .on_hover_text(
            "Delete the selected guides (asks first; Delete over the board does the same)",
        )
        .clicked()
    {
        cmd = Some(GuideCmd::DeleteMany(
            picked.iter().map(|(i, _)| *i).collect(),
        ));
    }
    cmd
}

/// QUEUE Q-110: the spans `[lo, hi]` (along the line) of one Lines line of a local Cartesian grid that lie in its
/// enabled quadrants – a vertical line at local x = `at` (spans along local y) or a horizontal one at local y = `at`
/// (spans along local x); `lo` ≤ 0 ≤ `hi` are the drawn extents. A line on an axis borders the quadrants on both
/// sides and is drawn where either side is enabled.
pub fn quadrant_spans(quadrants: u8, vertical: bool, at: f64, lo: f64, hi: f64) -> Vec<(f64, f64)> {
    const EPS: f64 = 1e-6;
    let q = |b: u8| quadrants & (1 << b) != 0;
    let (pos_side, neg_side) = (at >= -EPS, at <= EPS);
    // vertical: the upper half (+y) is quadrant 0 right of the axis, 1 left of it; the lower half 3 / 2
    // horizontal: the right half (+x) is quadrant 0 above the axis, 3 below it; the left half 1 / 2
    let (plus, minus) = if vertical {
        (
            (pos_side && q(0)) || (neg_side && q(1)),
            (pos_side && q(3)) || (neg_side && q(2)),
        )
    } else {
        (
            (pos_side && q(0)) || (neg_side && q(3)),
            (pos_side && q(1)) || (neg_side && q(2)),
        )
    };
    let spans: Vec<(f64, f64)> = match (minus, plus) {
        (true, true) => vec![(lo, hi)],
        (true, false) => vec![(lo, hi.min(0.0))],
        (false, true) => vec![(lo.max(0.0), hi)],
        (false, false) => vec![],
    };
    spans.into_iter().filter(|(a, b)| b > a).collect()
}

/// QUEUE Q-110: the parts of the world segment `a`→`b` (as parameter ranges on 0..1) that no grid of `locals` covers –
/// a Lines line of the Global Board Snap Grid gives way where an enabled local grid takes over (the local grid is
/// drawn there instead). The segment is cut where it crosses an area border of a local grid (the extents and axes of
/// a Cartesian grid in its own axes, the radial range circles and the angular range rays of a polar one); a piece is
/// covered when its middle lies in a local grid.
pub fn uncovered_spans(a: (f64, f64), b: (f64, f64), locals: &[&BoardGrid]) -> Vec<(f64, f64)> {
    if locals.is_empty() {
        return vec![(0.0, 1.0)];
    }
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let mut ts: Vec<f64> = vec![0.0, 1.0];
    let mut cut = |t: f64| {
        if t.is_finite() && t > 0.0 && t < 1.0 {
            ts.push(t);
        }
    };
    for g in locals {
        let (ox, oy) = (g.origin.x as f64, g.origin.y as f64);
        let (ax, ay) = (a.0 - ox, a.1 - oy);
        if let Some(pg) = &g.polar {
            // |a + t d| = r
            let qa = dx * dx + dy * dy;
            if qa > 0.0 {
                for r in [pg.radial_min as f64, pg.radial_max as f64] {
                    let qb = 2.0 * (ax * dx + ay * dy);
                    let qc = ax * ax + ay * ay - r * r;
                    let disc = qb * qb - 4.0 * qa * qc;
                    if disc >= 0.0 {
                        let sq = disc.sqrt();
                        cut((-qb - sq) / (2.0 * qa));
                        cut((-qb + sq) / (2.0 * qa));
                    }
                }
            }
            // the lines through the origin along the start / end angle
            for ang in [pg.start_angle, pg.end_angle] {
                let (uy, ux) = ang.to_radians().sin_cos();
                let den = dx * uy - dy * ux;
                if den.abs() > 1e-12 {
                    cut(-(ax * uy - ay * ux) / den);
                }
            }
        } else {
            let (s, c) = g.rotation.to_radians().sin_cos();
            let loc = |x: f64, y: f64| (x * c + y * s, -x * s + y * c);
            let (la, lb) = (loc(ax, ay), loc(ax + dx, ay + dy));
            for v in [-(g.extent_x as f64), 0.0, g.extent_x as f64] {
                if (lb.0 - la.0).abs() > 1e-12 {
                    cut((v - la.0) / (lb.0 - la.0));
                }
            }
            for v in [-(g.extent_y as f64), 0.0, g.extent_y as f64] {
                if (lb.1 - la.1).abs() > 1e-12 {
                    cut((v - la.1) / (lb.1 - la.1));
                }
            }
        }
    }
    ts.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
    ts.dedup_by(|x, y| (*x - *y).abs() < 1e-12);
    let mut out: Vec<(f64, f64)> = Vec::new();
    for w in ts.windows(2) {
        let (t0, t1) = (w[0], w[1]);
        if t1 - t0 < 1e-12 {
            continue;
        }
        let tm = (t0 + t1) / 2.0;
        let m = Point::new(
            (a.0 + tm * dx).round() as Coord,
            (a.1 + tm * dy).round() as Coord,
        );
        if locals.iter().any(|g| g.contains(m)) {
            continue;
        }
        match out.last_mut() {
            Some(last) if (last.1 - t0).abs() < 1e-12 => last.1 = t1,
            _ => out.push((t0, t1)),
        }
    }
    out
}

/// QUEUE Q-110: the snap guide under the pointer at world point `p` (`scale` = screen pixels per world unit): an
/// enabled point guide within 6 px, with `linear` also an enabled linear guide within 4 px – a point guide wins, then
/// the nearest. Disabled guides are not drawn and cannot be picked.
pub fn guide_at(guides: &[SnapGuide], p: Point, scale: f64, linear: bool) -> Option<usize> {
    let scale = scale.max(1e-12);
    guides
        .iter()
        .enumerate()
        .filter(|(_, g)| g.enabled && (linear || !g.kind.is_linear()))
        .map(|(i, g)| (i, g, g.distance(p) * scale))
        .filter(|(_, g, px)| *px <= if g.kind.is_linear() { 4.0 } else { 6.0 })
        .min_by(|x, y| {
            (x.1.kind.is_linear(), x.2)
                .partial_cmp(&(y.1.kind.is_linear(), y.2))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(i, _, _)| i)
}

/// QUEUE Q-110: a snap guide being dragged on the board (select tool): which one, where the press was, where the
/// guide stood and where it stands now (shown live; the release stores it as ONE undo step "Move Guide", Esc /
/// right-click puts it back).
#[derive(Debug, Clone, PartialEq)]
pub struct GuideDrag {
    pub index: usize,
    pub start: Point,
    pub at0: Point,
    pub at: Point,
}

impl GuideDrag {
    pub fn new(index: usize, start: Point, at0: Point) -> GuideDrag {
        GuideDrag {
            index,
            start,
            at0,
            at: at0,
        }
    }
    /// The guide's point for the pointer at `w`: its old point moved with the pointer, onto the snap grid there
    /// (a non-component action); a horizontal guide keeps its X, a vertical one its Y (they move across only).
    pub fn moved(&self, kind: GuideKind, grids: &[BoardGrid], w: Point) -> Point {
        let to = Point::new(
            self.at0.x + (w.x - self.start.x),
            self.at0.y + (w.y - self.start.y),
        );
        let q = tr_model::grid::snap_point(grids, to, false);
        match kind {
            GuideKind::Horizontal => Point::new(self.at0.x, q.y),
            GuideKind::Vertical => Point::new(q.x, self.at0.y),
            _ => q,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::units::{mil, mm};

    #[test]
    fn global_step_and_priorities() {
        let g = vec![BoardGrid::global(mil(5.0))];
        let g = with_global_step(g, Some(mm(0.5)), Some(mm(0.5)), true);
        assert_eq!(g[0].step_x, mm(0.5));
        assert!(g[0].metric);
        let g = with_new_grid(g, BoardGrid::local("A", Point::ORIGIN, true));
        let g = with_new_grid(g, BoardGrid::local("B", Point::ORIGIN, true));
        // B is the newest: priority 1, A moved to 2, global stays 50
        assert_eq!(
            g.iter().map(|x| x.priority).collect::<Vec<_>>(),
            vec![50, 2, 1]
        );
        let g = with_priority_move(g, 1, true);
        assert_eq!(
            g.iter().map(|x| x.priority).collect::<Vec<_>>(),
            vec![50, 1, 2]
        );
        let g = with_priority_move(g, 1, true); // already first: unchanged
        assert_eq!(g[1].priority, 1);
        assert_eq!(new_grid_name(&g), "New Cartesian Grid");
    }

    #[test]
    fn local_lines_stay_in_their_quadrants() {
        // quadrants 0 (upper right) and 2 (lower left) only
        let q = 0b0101;
        // a vertical line right of the axis: only the upper half
        assert_eq!(quadrant_spans(q, true, 5.0, -10.0, 10.0), vec![(0.0, 10.0)]);
        // left of the axis: only the lower half
        assert_eq!(
            quadrant_spans(q, true, -5.0, -10.0, 10.0),
            vec![(-10.0, 0.0)]
        );
        // on the axis it borders both: the whole line
        assert_eq!(
            quadrant_spans(q, true, 0.0, -10.0, 10.0),
            vec![(-10.0, 10.0)]
        );
        // a horizontal line above the axis: only the right half; below: only the left half
        assert_eq!(quadrant_spans(q, false, 3.0, -8.0, 8.0), vec![(0.0, 8.0)]);
        assert_eq!(quadrant_spans(q, false, -3.0, -8.0, 8.0), vec![(-8.0, 0.0)]);
        // all four: the full line; none: nothing; a span cut to nothing by the view is dropped
        assert_eq!(
            quadrant_spans(0b1111, true, 5.0, -10.0, 10.0),
            vec![(-10.0, 10.0)]
        );
        assert!(quadrant_spans(0, true, 5.0, -10.0, 10.0).is_empty());
        assert!(quadrant_spans(q, true, 5.0, -10.0, -2.0).is_empty());
    }

    #[test]
    fn global_lines_give_way_to_local_grids() {
        let mut g = BoardGrid::local("A", Point::new(mm(10.0), mm(0.0)), true);
        g.extent_x = mm(2.0);
        g.extent_y = mm(2.0);
        g.quadrants = 0b1111;
        // a line along y = 0 from x = 0 to 20 mm: the local grid covers 8..12 mm
        let sp = uncovered_spans((0.0, 0.0), (mm(20.0) as f64, 0.0), &[&g]);
        assert_eq!(sp.len(), 2);
        assert!((sp[0].0 - 0.0).abs() < 1e-9 && (sp[0].1 - 0.4).abs() < 1e-6);
        assert!((sp[1].0 - 0.6).abs() < 1e-6 && (sp[1].1 - 1.0).abs() < 1e-9);
        // only the upper right quadrant: a line at y = -1 mm passes below it untouched
        g.quadrants = 0b0001;
        let sp = uncovered_spans(
            (0.0, mm(-1.0) as f64),
            (mm(20.0) as f64, mm(-1.0) as f64),
            &[&g],
        );
        assert_eq!(sp, vec![(0.0, 1.0)]);
        // a polar grid (ring 2..4 mm, 0..90°) around (0, 0): the line y = 1 mm loses x ≈ 1.73..3.87 mm
        let mut p = BoardGrid::local_polar("P", Point::ORIGIN, true);
        if let Some(pg) = p.polar.as_mut() {
            pg.radial_min = mm(2.0);
            pg.radial_max = mm(4.0);
            pg.start_angle = 0.0;
            pg.end_angle = 90.0;
        }
        let sp = uncovered_spans(
            (mm(-10.0) as f64, mm(1.0) as f64),
            (mm(10.0) as f64, mm(1.0) as f64),
            &[&p],
        );
        let x = |t: f64| -10.0 + 20.0 * t;
        assert_eq!(sp.len(), 2);
        assert!((x(sp[0].1) - 3f64.sqrt()).abs() < 1e-3);
        assert!((x(sp[1].0) - 15f64.sqrt()).abs() < 1e-3);
        // no local grid: the whole line
        assert_eq!(
            uncovered_spans((0.0, 0.0), (1.0, 0.0), &[]),
            vec![(0.0, 1.0)]
        );
    }

    #[test]
    fn guides_are_picked_and_dragged() {
        let gs = vec![
            SnapGuide::new(GuideKind::Horizontal, Point::new(0, mm(5.0))),
            SnapGuide::new(GuideKind::Point, Point::new(mm(3.0), mm(5.0))),
        ];
        // 10 px per mm
        let scale = 10.0 / mm(1.0) as f64;
        // near the line only: the line (within 4 px), not beyond
        assert_eq!(
            guide_at(&gs, Point::new(mm(20.0), mm(5.3)), scale, true),
            Some(0)
        );
        assert_eq!(
            guide_at(&gs, Point::new(mm(20.0), mm(5.5)), scale, true),
            None
        );
        assert_eq!(
            guide_at(&gs, Point::new(mm(20.0), mm(5.3)), scale, false),
            None
        );
        // at the point guide it wins over the line
        assert_eq!(
            guide_at(&gs, Point::new(mm(3.2), mm(5.0)), scale, true),
            Some(1)
        );
        // a disabled guide is not picked
        let mut off = gs.clone();
        off[0].enabled = false;
        assert_eq!(
            guide_at(&off, Point::new(mm(20.0), mm(5.3)), scale, true),
            None
        );
        // dragging: a horizontal guide moves across only, onto the grid (global 1 mm)
        let grids = vec![BoardGrid::global(mm(1.0))];
        let d = GuideDrag::new(0, Point::new(mm(7.0), mm(5.0)), gs[0].at);
        assert_eq!(
            d.moved(GuideKind::Horizontal, &grids, Point::new(mm(9.4), mm(7.8))),
            Point::new(0, file_res(mm(8.0)))
        );
        let d = GuideDrag::new(1, Point::new(mm(3.0), mm(5.0)), gs[1].at);
        assert_eq!(
            d.moved(GuideKind::Point, &grids, Point::new(mm(5.2), mm(2.9))),
            Point::new(file_res(mm(5.0)), file_res(mm(3.0)))
        );
        let v = SnapGuide::new(GuideKind::Vertical, Point::new(mm(2.0), mm(1.0)));
        let d = GuideDrag::new(0, v.at, v.at);
        assert_eq!(
            d.moved(GuideKind::Vertical, &grids, Point::new(mm(4.1), mm(9.0))),
            Point::new(file_res(mm(4.0)), mm(1.0))
        );
    }

    #[test]
    fn q128_guides_in_an_area() {
        let gs = vec![
            SnapGuide::new(GuideKind::Vertical, Point::new(mm(10.0), 0)),
            SnapGuide::new(GuideKind::Point, Point::new(mm(30.0), mm(20.0))),
            SnapGuide::new(GuideKind::Horizontal, Point::new(0, mm(25.0))),
            SnapGuide::new(GuideKind::Plus45, Point::new(0, 0)),
        ];
        let r = |x0: f64, y0: f64, x1: f64, y1: f64| {
            tr_model::Rect::new(Point::new(mm(x0), mm(y0)), Point::new(mm(x1), mm(y1)))
        };
        // inside: only the point guide in the frame (an endless line never lies inside)
        assert_eq!(
            guides_in_area(&gs, r(5.0, 15.0, 35.0, 22.0), false),
            vec![1]
        );
        // touching: the vertical line x = 10 crosses it too; the +45° line y = x crosses 15..22 at x 15..22
        assert_eq!(
            guides_in_area(&gs, r(5.0, 15.0, 35.0, 22.0), true),
            vec![0, 1, 3]
        );
        // a frame away from every line: nothing; corners given the other way round work the same
        assert!(guides_in_area(&gs, r(12.0, 2.0, 28.0, 8.0), true).is_empty());
        assert_eq!(
            guides_in_area(&gs, r(35.0, 22.0, 5.0, 15.0), false),
            vec![1]
        );
        // a disabled guide is not taken
        let mut off = gs.clone();
        off[1].enabled = false;
        assert!(guides_in_area(&off, r(5.0, 15.0, 35.0, 22.0), false).is_empty());
    }

    #[test]
    fn q128_nudge_and_toggle() {
        let mut gs = vec![
            SnapGuide::new(GuideKind::Vertical, Point::new(mm(10.0), mm(3.0))),
            SnapGuide::new(GuideKind::Horizontal, Point::new(mm(1.0), mm(5.0))),
            SnapGuide::new(GuideKind::Point, Point::new(mm(30.0), mm(20.0))),
        ];
        // right by 1 mm: the vertical and the point guide move, the horizontal one cannot move sideways
        assert_eq!(nudge_guides(&mut gs, &[0, 1, 2], mm(1.0), 0), 2);
        assert_eq!(gs[0].at, Point::new(file_res(mm(11.0)), mm(3.0)));
        assert_eq!(gs[1].at, Point::new(mm(1.0), mm(5.0)));
        assert_eq!(gs[2].at, Point::new(file_res(mm(31.0)), mm(20.0)));
        // up by 2 mm: only the selected horizontal guide
        assert_eq!(nudge_guides(&mut gs, &[1], 0, mm(2.0)), 1);
        assert_eq!(gs[1].at.y, file_res(mm(7.0)));
        // an index past the end is ignored
        assert_eq!(nudge_guides(&mut gs, &[7], mm(1.0), mm(1.0)), 0);
        let mut sel = vec![2];
        toggle_guide(&mut sel, 0);
        assert_eq!(sel, vec![0, 2]);
        toggle_guide(&mut sel, 2);
        assert_eq!(sel, vec![0]);
    }

    #[test]
    fn q128_local_lines_give_way_to_higher_priority() {
        let mut a = BoardGrid::local("A", Point::ORIGIN, true);
        a.priority = 2;
        let mut b = BoardGrid::local("B", Point::new(mm(10.0), 0), true);
        b.priority = 1;
        let mut c = BoardGrid::local("C", Point::new(mm(50.0), 0), true);
        c.priority = 2;
        c.enabled = false;
        let grids = vec![BoardGrid::global(mm(1.0)), a.clone(), b.clone(), c];
        // A gives way to B (priority 1), not to the disabled C; B gives way to nothing; the global grid to A and B
        let names = |v: Vec<&BoardGrid>| v.iter().map(|g| g.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(higher_locals(&grids, 1)), vec!["B"]);
        assert!(higher_locals(&grids, 2).is_empty());
        assert_eq!(names(higher_locals(&grids, 0)), vec!["A", "B"]);
        // equal priority: the grid listed first wins (as the snap does)
        let mut g2 = grids.clone();
        g2[2].priority = 2;
        assert!(higher_locals(&g2, 1).is_empty());
        assert_eq!(names(higher_locals(&g2, 2)), vec!["A"]);
        // a line of A along y = 5 mm from x = -20 to 20 mm: B covers x = -15.4 .. 35.4 mm, so A keeps -20 .. -15.4
        let sp = uncovered_spans(
            (mm(-20.0) as f64, mm(5.0) as f64),
            (mm(20.0) as f64, mm(5.0) as f64),
            &higher_locals(&grids, 1),
        );
        assert_eq!(sp.len(), 1);
        let x = |t: f64| -20.0 + 40.0 * t;
        assert!((x(sp[0].1) - (10.0 - 25.4)).abs() < 1e-3, "{sp:?}");
    }
}
