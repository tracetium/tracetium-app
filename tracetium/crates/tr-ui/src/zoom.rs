//! View zoom commands of sheets and boards (QUEUE Q-147, P-env-0136 + P-shortcuts-0034): View › Fit Document, Fit All
//! Objects, Area, Around Point, Selected Objects, Zoom In, Zoom Out, Zoom Last – from the View menu and from the Z
//! pop-up menu at the pointer – and the keyboard: PgUp / PgDn zoom at the cursor, Shift+PgUp a finer step in,
//! Shift+PgDn a larger step out, Ctrl+PgUp 400 %, Ctrl+PgDn fit all objects, Home centres the view at the cursor.
//!
//! A command is a request kept per document in the egui memory; the document's own view runs it in its next frame
//! (`run`, called by `navigate`), where the view, the document area and the boxes of its objects are known.

use tr_model::units::{Point, Rect};
use tr_render::View;

/// One zoom command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoomCmd {
    /// The whole sheet / board area.
    FitDocument,
    /// Every object of the document.
    FitAll,
    /// Next: two corners (click, click – or one drag) of the area to show.
    Area,
    /// Next: the centre, then how far the view reaches from it.
    AroundPoint,
    /// The selected objects.
    Selected,
    In,
    Out,
    /// The view before the last zoom command (again: back).
    Last,
}

impl ZoomCmd {
    /// Menu order (View menu and Z pop-up).
    pub const ALL: [ZoomCmd; 8] = [
        ZoomCmd::FitDocument,
        ZoomCmd::FitAll,
        ZoomCmd::Area,
        ZoomCmd::AroundPoint,
        ZoomCmd::Selected,
        ZoomCmd::In,
        ZoomCmd::Out,
        ZoomCmd::Last,
    ];

    /// The menu text (with the key where one exists).
    pub fn label(self) -> &'static str {
        match self {
            ZoomCmd::FitDocument => "Fit Document  V, D",
            ZoomCmd::FitAll => "Fit All Objects  V, F / Ctrl+PgDn",
            ZoomCmd::Area => "Area",
            ZoomCmd::AroundPoint => "Around Point",
            ZoomCmd::Selected => "Selected Objects",
            ZoomCmd::In => "Zoom In  PgUp",
            ZoomCmd::Out => "Zoom Out  PgDn",
            ZoomCmd::Last => "Zoom Last",
        }
    }

    /// The hint while the command waits for points on the canvas.
    pub fn hint(mode: u8) -> &'static str {
        match mode {
            MODE_AREA => "Zoom Area: click or drag from the first corner",
            MODE_AREA_2 => "Zoom Area: click the opposite corner",
            MODE_POINT => "Zoom Around Point: click the centre",
            MODE_POINT_2 => "Zoom Around Point: click how far the view reaches",
            _ => "",
        }
    }
}

const MODE_AREA: u8 = 1;
const MODE_AREA_2: u8 = 2;
const MODE_POINT: u8 = 3;
const MODE_POINT_2: u8 = 4;

/// Zoom step of PgUp / PgDn; Shift+PgUp zooms in by the finer step, Shift+PgDn out by the larger one.
pub const STEP: f64 = 1.25;
pub const FINE_IN: f64 = 1.1;
pub const COARSE_OUT: f64 = 0.5;

fn cmd_id(doc: &str) -> egui::Id {
    egui::Id::new(("zoom_cmd", doc))
}
fn mode_id(doc: &str) -> egui::Id {
    egui::Id::new(("zoom_mode", doc))
}
fn anchor_id(doc: &str) -> egui::Id {
    egui::Id::new(("zoom_anchor", doc))
}
fn last_id(doc: &str) -> egui::Id {
    egui::Id::new(("view_last", doc))
}
fn menu_req_id(doc: &str) -> egui::Id {
    egui::Id::new(("zoom_menu_req", doc))
}
fn menu_id(doc: &str) -> egui::Id {
    egui::Id::new(("zoom_menu", doc))
}

/// Ask the view of `doc` to run `cmd` in its next frame.
pub fn request(ctx: &egui::Context, doc: &str, cmd: ZoomCmd) {
    ctx.memory_mut(|m| m.data.insert_temp(cmd_id(doc), cmd));
    ctx.request_repaint();
}

/// Ask the view of `doc` to open the Z pop-up menu at the pointer.
pub fn request_menu(ctx: &egui::Context, doc: &str) {
    ctx.memory_mut(|m| m.data.insert_temp(menu_req_id(doc), true));
    ctx.request_repaint();
}

/// The Area / Around Point step `doc` waits for (`None` = none).
pub fn waiting(ctx: &egui::Context, doc: &str) -> Option<&'static str> {
    let m = ctx.memory(|m| m.data.get_temp::<u8>(mode_id(doc)).unwrap_or(0));
    (m != 0).then(|| ZoomCmd::hint(m))
}

/// Zoom percent of a view scale: 100 % = real size on a 96 dpi screen.
pub fn percent(scale: f64) -> f64 {
    scale / real_scale() * 100.0
}

fn real_scale() -> f64 {
    (96.0 / 25.4) / tr_model::units::mm(1.0) as f64
}

/// The rectangle of two corners, or `None` when they coincide; a zero side takes the other side's length.
pub fn area_rect(a: Point, b: Point) -> Option<Rect> {
    let (w, h) = ((a.x - b.x).abs(), (a.y - b.y).abs());
    if w == 0 && h == 0 {
        return None;
    }
    let (w, h) = (if w == 0 { h } else { w }, if h == 0 { w } else { h });
    let c = Point::new((a.x + b.x) / 2, (a.y + b.y) / 2);
    Some(Rect::new(
        Point::new(c.x - w / 2, c.y - h / 2),
        Point::new(c.x + w / 2, c.y + h / 2),
    ))
}

/// The square around `centre` that reaches `edge` (the larger of the two distances), or `None` at the centre itself.
pub fn around_rect(centre: Point, edge: Point) -> Option<Rect> {
    let r = (edge.x - centre.x).abs().max((edge.y - centre.y).abs());
    (r > 0).then(|| {
        Rect::new(
            Point::new(centre.x - r, centre.y - r),
            Point::new(centre.x + r, centre.y + r),
        )
    })
}

/// Show `r` (a box of selected objects may be a point or a line: the view then keeps its scale and centres it).
fn show(view: &mut View, r: Rect) {
    if r.width() > 0 && r.height() > 0 {
        view.fit(r, 0.03);
    } else {
        let c = r.center();
        view.center = (c.x as f64, c.y as f64);
    }
}

/// Run the zoom commands, keys and the Area / Around Point picks of one document view. `fit` = the document area,
/// `objects` = the box of every object, `selected` = the box of the selection (`None` = nothing selected). Returns
/// whether the canvas must ignore the pointer this frame (a pick is running).
pub(crate) fn run(
    ui: &egui::Ui,
    resp: &egui::Response,
    view: &mut View,
    fit: Rect,
    doc: &str,
    objects: &dyn Fn() -> Rect,
    selected: &dyn Fn() -> Option<Rect>,
) -> bool {
    let before = *view;
    let mut discrete = false;
    let anchor = resp.hover_pos().unwrap_or(resp.rect.center());
    // the pointer position of the last frame the canvas was hovered: a menu command zooms there
    let hover_id = egui::Id::new(("zoom_hover", doc));
    if let Some(p) = resp.hover_pos() {
        ui.memory_mut(|m| m.data.insert_temp(hover_id, p));
    }
    let at = ui
        .memory(|m| m.data.get_temp::<egui::Pos2>(hover_id))
        .filter(|p| resp.rect.contains(*p))
        .unwrap_or(resp.rect.center());
    let mut back = false;
    if let Some(cmd) = ui.memory(|m| m.data.get_temp::<ZoomCmd>(cmd_id(doc))) {
        ui.memory_mut(|m| m.data.remove::<ZoomCmd>(cmd_id(doc)));
        match cmd {
            ZoomCmd::FitDocument => {
                view.fit(fit, 0.03);
                discrete = true;
            }
            ZoomCmd::FitAll => {
                let r = objects();
                if !r.is_empty() {
                    show(view, r);
                    discrete = true;
                }
            }
            ZoomCmd::Selected => {
                if let Some(r) = selected() {
                    show(view, r);
                    discrete = true;
                }
            }
            ZoomCmd::In => {
                view.zoom_at(at, STEP);
                discrete = true;
            }
            ZoomCmd::Out => {
                view.zoom_at(at, 1.0 / STEP);
                discrete = true;
            }
            ZoomCmd::Last => back = true,
            ZoomCmd::Area => {
                ui.memory_mut(|m| m.data.insert_temp(mode_id(doc), MODE_AREA));
            }
            ZoomCmd::AroundPoint => {
                ui.memory_mut(|m| m.data.insert_temp(mode_id(doc), MODE_POINT));
            }
        }
    }
    let typing = ui.ctx().egui_wants_keyboard_input();
    if resp.hovered() && !typing {
        let (up, down, home, mods) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::PageUp),
                i.key_pressed(egui::Key::PageDown),
                i.key_pressed(egui::Key::Home) && !i.modifiers.any(),
                i.modifiers,
            )
        });
        let ctrl = mods.ctrl || mods.command;
        if up {
            if ctrl {
                // Ctrl+PgUp: 400 % about the cursor
                view.zoom_at(anchor, 4.0 * real_scale() / view.scale);
            } else if mods.shift {
                view.zoom_at(anchor, FINE_IN);
            } else {
                view.zoom_at(anchor, STEP);
            }
            discrete = true;
        }
        if down {
            if ctrl {
                let r = objects();
                if !r.is_empty() {
                    show(view, r);
                }
            } else if mods.shift {
                view.zoom_at(anchor, COARSE_OUT);
            } else {
                view.zoom_at(anchor, 1.0 / STEP);
            }
            discrete = true;
        }
        if home {
            // Home: the point under the cursor moves to the centre of the view
            let w = view.to_world(anchor);
            view.center = (w.x as f64, w.y as f64);
            discrete = true;
        }
    }
    // Z pop-up menu at the pointer (typed through the shortcut chords)
    if ui.memory(|m| m.data.get_temp::<bool>(menu_req_id(doc)).unwrap_or(false)) {
        ui.memory_mut(|m| m.data.remove::<bool>(menu_req_id(doc)));
        let pos = resp.hover_pos().unwrap_or(at);
        ui.memory_mut(|m| m.data.insert_temp(menu_id(doc), pos));
    }
    if let Some(pos) = ui.memory(|m| m.data.get_temp::<egui::Pos2>(menu_id(doc))) {
        let has_sel = selected().is_some();
        let has_last = ui.memory(|m| m.data.get_temp::<View>(last_id(doc)).is_some());
        let area = egui::Area::new(menu_id(doc).with("area"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ui.ctx(), |ui| {
                egui::Frame::menu(ui.style())
                    .show(ui, |ui| {
                        ui.set_min_width(200.0);
                        ui.label(egui::RichText::new("Zoom").strong());
                        let mut out = None;
                        for cmd in ZoomCmd::ALL {
                            let on = match cmd {
                                ZoomCmd::Selected => has_sel,
                                ZoomCmd::Last => has_last,
                                _ => true,
                            };
                            if ui.add_enabled(on, egui::Button::new(cmd.label())).clicked() {
                                out = Some(cmd);
                            }
                        }
                        out
                    })
                    .inner
            });
        let outside = ui.input(|i| i.pointer.any_pressed())
            && ui
                .input(|i| i.pointer.interact_pos())
                .and_then(|p| ui.ctx().layer_id_at(p))
                .is_none_or(|l| l.order != egui::Order::Foreground);
        if let Some(cmd) = area.inner {
            ui.memory_mut(|m| m.data.remove::<egui::Pos2>(menu_id(doc)));
            request(ui.ctx(), doc, cmd);
        } else if outside || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            ui.memory_mut(|m| m.data.remove::<egui::Pos2>(menu_id(doc)));
        }
    }
    // Area / Around Point: the picks go to an overlay above the canvas, so no click selects or places anything
    let mode = ui.memory(|m| m.data.get_temp::<u8>(mode_id(doc)).unwrap_or(0));
    let picking = mode != 0;
    if picking {
        let o = ui.interact(
            resp.rect,
            egui::Id::new(("zoom_overlay", doc)),
            egui::Sense::click_and_drag(),
        );
        let hint = ZoomCmd::hint(mode);
        o.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Other, true, hint));
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new(("zoom_band", doc)),
        ));
        let painter = painter.with_clip_rect(resp.rect);
        painter.text(
            resp.rect.left_top() + egui::vec2(8.0, 8.0),
            egui::Align2::LEFT_TOP,
            format!("{hint} · Esc / right-click cancels"),
            egui::FontId::proportional(13.0),
            egui::Color32::from_rgb(255, 220, 120),
        );
        let stop = |ui: &egui::Ui| {
            ui.memory_mut(|m| {
                m.data.remove::<u8>(mode_id(doc));
                m.data.remove::<[i64; 2]>(anchor_id(doc));
            })
        };
        let esc = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        let first = ui.memory(|m| m.data.get_temp::<[i64; 2]>(anchor_id(doc)));
        let pos = o.interact_pointer_pos().or(o.hover_pos());
        if esc || o.secondary_clicked() {
            stop(ui);
        } else if mode == MODE_AREA || mode == MODE_POINT {
            let start = if o.drag_started() {
                o.interact_pointer_pos()
                    .map(|p| ui.input(|i| i.pointer.press_origin()).unwrap_or(p))
            } else if o.clicked() {
                pos
            } else {
                None
            };
            if let Some(p) = start {
                let w = view.to_world(p);
                ui.memory_mut(|m| {
                    m.data.insert_temp(anchor_id(doc), [w.x, w.y]);
                    m.data.insert_temp(mode_id(doc), mode + 1);
                });
            }
        } else if let (Some([x, y]), Some(p)) = (first, pos) {
            let a = Point::new(x, y);
            let b = view.to_world(p);
            let r = if mode == MODE_AREA_2 {
                area_rect(a, b)
            } else {
                around_rect(a, b)
            };
            if o.clicked() || o.drag_stopped() {
                if let Some(r) = r {
                    view.fit(r, 0.0);
                    discrete = true;
                }
                stop(ui);
            } else if let Some(r) = r {
                let s = egui::Rect::from_two_pos(view.to_screen(r.min), view.to_screen(r.max));
                painter.rect_stroke(
                    s,
                    0.0,
                    egui::Stroke::new(1.0, egui::Color32::from_rgb(255, 220, 120)),
                    egui::StrokeKind::Middle,
                );
            }
        }
    }
    if back {
        if let Some(last) = ui.memory(|m| m.data.get_temp::<View>(last_id(doc))) {
            view.scale = last.scale;
            view.center = last.center;
            ui.memory_mut(|m| m.data.insert_temp(last_id(doc), before));
        }
    } else if discrete && *view != before {
        ui.memory_mut(|m| m.data.insert_temp(last_id(doc), before));
    }
    picking
}

/// After a fit / jump request changed the view: keep the view before it for Zoom Last.
pub(crate) fn remember(ui: &egui::Ui, doc: &str, before: View, view: &View) {
    if *view != before {
        ui.memory_mut(|m| m.data.insert_temp(last_id(doc), before));
    }
}
