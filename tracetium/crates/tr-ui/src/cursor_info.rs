//! QUEUE Q-495: the data at the pointer on a board – a small panel at the canvas' upper left corner (Shift+H: position,
//! distance from the last click, grid, layer and what lies under the pointer) and a soft highlight of the net under the
//! pointer. Two switches of the View menu, both off by default and kept with the placement settings; neither touches
//! the selection or the nets highlighted by Ctrl + click.
//!
//! UNVERIFIED against the reference tool (nothing of it is measured), our choices: the place, the rows and their
//! wording, off by default, the strength of the highlight, no highlight while a Ctrl + click highlight is shown. While
//! a routing command runs Shift+H stays the switch of its own display ([`crate::route::hud`]).

use crate::project::LoadedBoard;
use crate::{activebar, board_origin, overlay, BoardPlaceDefaults};
use tr_model::grid::format_length;
use tr_model::{Board, Coord, Layer, NetId, ObjKind, ObjectId, Point};
use tr_render::board_hover::{paint_tint, Copper, HoverIndex};

/// Distance of the panel from the corner of the canvas, in points.
const MARGIN: f32 = 8.0;

/// What the answer below the pointer depends on: the board's revision, the point, the reach, the active layer, the
/// visible copper layers and the unit.
type Key = (u64, Point, Coord, Option<Layer>, Vec<bool>, bool);

/// The state of one open board; it goes with the board.
#[derive(Default)]
pub struct CursorInfo {
    last_click: Option<Point>,
    /// The snapped pointer, as the status bar shows it; the last one after it left the canvas.
    at: Option<Point>,
    key: Option<Key>,
    /// Rows about the objects under the pointer, and the net there.
    rows: Vec<String>,
    net: Option<NetId>,
    index: Option<(u64, HoverIndex)>,
    scene: Option<(u64, NetId, tr_render::board::BoardScene)>,
}

/// What the last frame showed on a board (tests).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    /// The net drawn highlighted.
    pub net: Option<NetId>,
    /// The rows of the panel; empty = no panel.
    pub rows: Vec<String>,
}

fn shown_id(doc: &str) -> egui::Id {
    egui::Id::new(("cursor_info_shown", doc))
}

/// What the last frame showed on board `doc`.
pub fn shown(ctx: &egui::Context, doc: &str) -> Shown {
    ctx.data(|d| d.get_temp(shown_id(doc))).unwrap_or_default()
}

fn note(ctx: &egui::Context, doc: &str, change: impl FnOnce(&mut Shown)) {
    ctx.data_mut(|d| change(d.get_temp_mut_or_default(shown_id(doc))));
}

fn window_id() -> egui::Id {
    egui::Id::new("cursor_info_window_open")
}

/// Start of a frame: was a dialog in front in the last one? The canvases are drawn before the dialogs.
pub(crate) fn note_window(ctx: &egui::Context, open: bool) {
    ctx.data_mut(|d| d.insert_temp(window_id(), open));
}

fn window_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(window_id()).unwrap_or(false))
        || !crate::dialog::tool_windows(ctx).is_empty()
        || egui::Popup::is_any_open(ctx)
}

/// What the canvas is doing.
pub(crate) struct Canvas<'a> {
    pub doc: &'a str,
    pub view: &'a tr_render::View,
    pub visible: &'a dyn Fn(Layer) -> bool,
    pub current: Option<Layer>,
    /// A routing or tuning command, or a drag by the router: Shift+H is theirs.
    pub routing: bool,
    /// The pick list is open.
    pub choosing: bool,
    /// Nets are highlighted by Ctrl + click.
    pub highlighted: bool,
}

/// Shift+H, the objects under the pointer and the soft highlight of their net; call it over the copper and below the
/// selection.
pub(crate) fn update(
    ui: &egui::Ui,
    painter: &egui::Painter,
    resp: &egui::Response,
    lb: &mut LoadedBoard,
    on: &mut BoardPlaceDefaults,
    c: &Canvas<'_>,
) {
    let ctx = ui.ctx();
    let shift_h = |i: &egui::InputState| {
        i.modifiers.shift
            && !i.modifiers.ctrl
            && !i.modifiers.command
            && !i.modifiers.alt
            && i.key_pressed(egui::Key::H)
    };
    if resp.hovered() && !c.routing && !ctx.egui_wants_keyboard_input() && ui.input(shift_h) {
        on.cursor_info = !on.cursor_info;
    }
    let (rev, busy) = (lb.ed.revision, c.routing || lb.ed.dragging() || c.choosing);
    let info = &mut lb.cursor_info;
    if !on.cursor_info && !on.hover_net {
        *info = CursorInfo {
            last_click: info.last_click,
            ..Default::default()
        };
        note(ctx, c.doc, |s| s.net = None);
        return;
    }
    let held = resp.is_pointer_button_down_on() || resp.dragged();
    if !busy && !held && !window_open(ctx) {
        info.look(
            &lb.ed.board,
            rev,
            resp.hover_pos(),
            c,
            crate::board_units_mil(ctx),
        );
    }
    let (board, whole) = (&lb.ed.board, &lb.scene);
    let net = info
        .net
        .filter(|n| on.hover_net && !c.highlighted && board.net(*n).is_some());
    match net {
        None => info.scene = None,
        Some(n) => {
            let fresh = matches!(&info.scene, Some((r, of, _)) if *r == rev && *of == n);
            if !fresh && lb.scene_rev == rev && lb.ghost.is_empty() {
                let index = match info.index.take() {
                    Some((r, index)) if r == rev => index,
                    _ => HoverIndex::new(board),
                };
                info.scene = Some((rev, n, index.net_scene(board, whole, n)));
                info.index = Some((rev, index));
            }
            if let Some((_, _, scene)) = &info.scene {
                paint_tint(
                    painter,
                    c.view,
                    scene,
                    c.visible,
                    tr_render::palette::PCB_HOVER_NET,
                );
            }
        }
    }
    note(ctx, c.doc, |s| s.net = net);
}

impl CursorInfo {
    /// Look under the pointer again, when something changed since the last time.
    fn look(
        &mut self,
        board: &Board,
        rev: u64,
        pointer: Option<egui::Pos2>,
        c: &Canvas<'_>,
        mil: bool,
    ) {
        let Some(p) = pointer.map(|p| c.view.to_world(p)) else {
            (self.key, self.net) = (None, None);
            self.rows.clear();
            return;
        };
        // closer than a click: two objects next to each other are both under the pointer in turn
        let tol = (2.0 / c.view.scale) as Coord;
        let layers = (0..board.copper_count())
            .map(Layer::Copper)
            .chain([Layer::MultiLayer])
            .map(c.visible)
            .collect();
        let key = (rev, p, tol, c.current, layers, mil);
        if self.key.as_ref() == Some(&key) {
            return;
        }
        self.key = Some(key);
        if self.index.as_ref().is_none_or(|(r, _)| *r != rev) {
            self.index = Some((rev, HoverIndex::new(board)));
        }
        let Some((_, index)) = &self.index else {
            return;
        };
        let copper = index.copper_at(board, p, tol, c.visible, c.current);
        let component = copper
            .and_then(|x| x.component)
            .or_else(|| index.component_at(p));
        self.net = copper.and_then(|x| x.net);
        self.rows = rows(board, copper, component, mil);
    }
}

/// The rows about what lies under the pointer.
fn rows(
    board: &Board,
    copper: Option<Copper>,
    component: Option<tr_model::ComponentId>,
    mil: bool,
) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(x) = copper {
        out.push(format!("Net {}", board.net_name(x.net).unwrap_or("No Net")));
        out.extend(copper_row(board, x.id, &|v| format_length(v, !mil)));
    }
    if let Some(c) = component.and_then(|c| board.component(c)) {
        out.push(match c.comment.is_empty() {
            true => format!("Component {}", c.designator),
            false => format!("Component {} – {}", c.designator, c.comment),
        });
    }
    if out.is_empty() {
        out.push("Nothing under the pointer".to_string());
    }
    out
}

fn copper_row(board: &Board, id: ObjectId, len: &dyn Fn(Coord) -> String) -> Option<String> {
    let layer = |l: Layer| board.stackup().layer_name(l);
    Some(match board.kind_of(id)? {
        ObjKind::Track => {
            let t = board.track(tr_model::TrackId(id.0))?;
            format!("Track width {} on {}", len(t.width), layer(t.layer))
        }
        ObjKind::Arc => {
            let a = board.arc(tr_model::ArcId(id.0))?;
            format!("Arc width {} on {}", len(a.width), layer(a.layer))
        }
        ObjKind::Via => {
            let v = board.via(tr_model::ViaId(id.0))?;
            let (from, to) = (layer(Layer::Copper(v.from)), layer(Layer::Copper(v.to)));
            let (size, hole) = (len(v.diameter), len(v.hole));
            format!("Via {size}, hole {hole}, {from} to {to}")
        }
        ObjKind::Pad => {
            let p = board.pad(tr_model::PadId(id.0))?;
            match p.hole.filter(|h| h.diameter > 0) {
                Some(h) => format!("Pad {}, hole {}", p.name, len(h.diameter)),
                None => format!("Pad {}", p.name),
            }
        }
        ObjKind::Polygon => {
            let g = board.polygon(tr_model::PolygonId(id.0))?;
            format!("Polygon {} on {}", g.name, layer(g.layer))
        }
        ObjKind::Fill => format!(
            "Fill on {}",
            layer(board.fill(tr_model::FillId(id.0))?.layer)
        ),
        ObjKind::Region => {
            let r = board.region(tr_model::RegionId(id.0))?;
            format!("Region on {}", layer(r.layer))
        }
        _ => return None,
    })
}

/// The rows of the panel ([`draw`] shows them). `cursor` = the snapped pointer; a click moves the point the distance
/// counts from, also while the panel is off.
pub(crate) fn collect(
    ctx: &egui::Context,
    resp: &egui::Response,
    lb: &mut LoadedBoard,
    on: bool,
    cursor: Option<Point>,
    c: &Canvas<'_>,
) {
    let info = &mut lb.cursor_info;
    info.at = cursor.or(info.at);
    if resp.clicked() {
        info.last_click = cursor.or(info.last_click);
    }
    let board = &lb.ed.board;
    let mil = crate::board_units_mil(ctx);
    let mut lines = Vec::new();
    if on {
        if let Some(at) = info.at {
            lines.push(pair("X", "Y", board_origin::shown(board, at), mil));
            lines.push(match info.last_click {
                Some(p) => pair("dX", "dY", at - p, mil) + " from the last click",
                None => "Click the board to measure from there".to_string(),
            });
            lines.push(format!("Grid {}", board.grid_at(at, false).status_text()));
        }
        lines.extend(
            c.current
                .map(|l| format!("Layer {}", board.stackup().layer_name(l))),
        );
        lines.extend(info.rows.iter().cloned());
    }
    note(ctx, c.doc, |s| s.rows = lines);
}

/// Two coordinates with the digits of the status bar.
fn pair(x: &str, y: &str, p: Point, mil: bool) -> String {
    let len = |v: Coord| match mil {
        true => format!("{:.1} mil", tr_model::units::to_mil(v)),
        false => format!("{:.3} mm", tr_model::units::to_mm(v)),
    };
    format!("{x} {}  {y} {}", len(p.x), len(p.y))
}

/// Name of the panel among the overlays of the canvas.
const PANEL: &str = "cursor information";

/// Draw the panel at the upper left corner of the canvas `screen`, below the overlays that are there already; call it
/// after them. It belongs to the canvas, so menus and dialogs open over it; its frame and text take the colours of the
/// theme and the pointer goes through it.
pub(crate) fn draw(ui: &mut egui::Ui, doc: &str, screen: egui::Rect) {
    let lines = shown(ui.ctx(), doc).rows;
    if lines.is_empty() {
        return;
    }
    let frame = egui::Frame::popup(ui.style());
    let font = egui::TextStyle::Small.resolve(ui.style());
    let colour = ui.visuals().text_color();
    let width_of = |l: &String| {
        let text = ui.painter().layout_no_wrap(l.clone(), font.clone(), colour);
        text.size().x
    };
    let width = lines.iter().map(width_of).fold(0.0, f32::max) + frame.total_margin().sum().x;
    let mut area = screen.shrink(MARGIN);
    let columns = egui::Rangef::new(area.left(), area.left() + width);
    // the tool bar is drawn after the canvases, at a fixed place
    let bar = activebar::bar_rect(activebar::kind_of(doc, true), screen);
    let drawn = overlay::drawn(ui.ctx(), doc, PANEL);
    for r in drawn.iter().map(|o| o.rect).chain([bar]) {
        if r.x_range().intersects(columns) {
            area.min.y = area.min.y.max(r.bottom() + MARGIN);
        }
    }
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area));
    child.set_clip_rect(screen.intersect(ui.clip_rect()));
    let shown = frame.show(&mut child, |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        for l in lines {
            let text = egui::RichText::new(l).small();
            ui.add(egui::Label::new(text).selectable(false).extend());
        }
    });
    let content = shown.response.rect - frame.total_margin();
    overlay::record(
        ui.ctx(),
        overlay::Overlay {
            name: PANEL,
            doc: doc.to_string(),
            canvas: screen,
            rect: shown.response.rect,
            content,
        },
    );
}

/// The two switches in the View menu. `off` = why they are greyed.
pub(crate) fn view_items(ui: &mut egui::Ui, on: &mut BoardPlaceDefaults, off: Option<&str>) {
    let rows = [
        (
            &mut on.cursor_info,
            "Cursor Information  Shift+H",
            "A panel in the corner of the board: position, distance from the last click, grid, layer and what lies under the pointer.",
        ),
        (
            &mut on.hover_net,
            "Highlight Net Under Cursor",
            "Brightens the copper of the net under the pointer. The selection and the nets highlighted by Ctrl + click stay as they are.",
        ),
    ];
    for (on, label, what) in rows {
        let row = ui
            .add_enabled(off.is_none(), egui::Button::selectable(*on, label))
            .on_hover_text(what)
            .on_disabled_hover_text(off.unwrap_or_default());
        if row.clicked() {
            *on = !*on;
            ui.close();
        }
    }
}
