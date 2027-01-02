//! Brand slice 4b (owner 2026-11-05 15:57): the floating tool bar over the canvas ("Active Bar" of the reference
//! tool). Centered at the top of the active document canvas, a bg1 pill with an ln2 border and one 16 px TrIcon
//! button per group; the active tool is highlighted with the accent. A small corner triangle marks a group with more
//! tools: click runs the shown tool, right-click (or press-and-hold) opens the group list, the picked tool becomes the
//! group's face (remembered per editor kind for the session). Every tool here is also in the menus (Place / Tools).

use crate::{icons, theme, Tab, Tool, TracetiumApp};
use egui::{Id, Pos2, Rect, Sense, Stroke, Vec2};

/// One tool of a group.
#[derive(Clone, Copy)]
pub struct BarTool {
    /// Name + shortcut as in the menu (tooltip and group list).
    pub label: &'static str,
    pub glyph: &'static str,
    pub act: fn(&mut TracetiumApp),
    pub active: fn(&Option<Tool>) -> bool,
}

/// Editor kinds with their own bar.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum BarKind {
    Sheet,
    LibComponent,
    Board,
    Footprint,
}

macro_rules! tool {
    ($label:expr, $glyph:expr, $pat:pat, $set:expr) => {
        BarTool {
            label: $label,
            glyph: $glyph,
            act: |a: &mut TracetiumApp| a.tool = Some($set),
            active: |t: &Option<Tool>| matches!(t, Some($pat)),
        }
    };
}

const SELECT: BarTool = BarTool {
    label: "Select  Esc",
    glyph: "select",
    act: |a: &mut TracetiumApp| a.tool = None,
    active: |t: &Option<Tool>| t.is_none(),
};

const PART: BarTool = BarTool {
    label: "Part…  P, P",
    glyph: "part",
    act: |a: &mut TracetiumApp| a.open_place_part(),
    active: |_| false,
};

const POWER_PORT: BarTool = BarTool {
    label: "Power Port  P, O",
    glyph: "power",
    act: |a: &mut TracetiumApp| a.tool = Some(a.sheet_defaults.power_tool()),
    active: |t: &Option<Tool>| matches!(t, Some(Tool::PowerPort(_))),
};

/// The groups of one editor kind (only tools the editor has; the rest of the design's groups follow with them).
pub fn groups(kind: BarKind) -> Vec<Vec<BarTool>> {
    match kind {
        BarKind::Sheet => vec![
            vec![SELECT],
            vec![PART],
            vec![
                tool!("Wire  P, W", "wire", Tool::Wire(_), Tool::Wire(Vec::new())),
                tool!("Bus  P, B", "bus", Tool::Bus(_), Tool::Bus(Vec::new())),
                tool!(
                    "Bus Entry  P, U",
                    "chevr",
                    Tool::BusEntry(_),
                    Tool::BusEntry(0)
                ),
            ],
            vec![POWER_PORT],
            vec![
                tool!(
                    "Net Label  P, N",
                    "netlabel",
                    Tool::NetLabel,
                    Tool::NetLabel
                ),
                tool!("Port  P, R", "port", Tool::Port, Tool::Port),
                tool!(
                    "Off Sheet Connector",
                    "port",
                    Tool::OffSheet(_),
                    Tool::OffSheet(0)
                ),
            ],
            vec![
                tool!(
                    "Sheet Symbol  P, S",
                    "filesch",
                    Tool::SheetSymbol(_),
                    Tool::SheetSymbol(None)
                ),
                tool!(
                    "Sheet Entry  P, A",
                    "port",
                    Tool::SheetEntry,
                    Tool::SheetEntry
                ),
            ],
            vec![
                tool!("Generic No ERC  P, V, N", "noerc", Tool::NoErc, Tool::NoErc),
                tool!(
                    "Compile Mask  P, V, C",
                    "max",
                    Tool::CompileMask(_),
                    Tool::CompileMask(None)
                ),
                // QUEUE Q-171: Place › Directives › Parameter Set / Differential Pair on the bar too
                tool!(
                    "Parameter Set  P, V, P",
                    "netlabel",
                    Tool::Directive(false, _),
                    Tool::Directive(false, 0)
                ),
                tool!(
                    "Differential Pair  P, V, F",
                    "netlabel",
                    Tool::Directive(true, _),
                    Tool::Directive(true, 0)
                ),
            ],
            // Place › Drawing Tools (RefEDA's drawing group on the schematic Active Bar)
            vec![
                tool!(
                    "Line  P, D, L",
                    "min",
                    Tool::SchLine(..),
                    Tool::SchLine(Vec::new(), false)
                ),
                tool!(
                    "Polygon  P, D, Y",
                    "polygon",
                    Tool::SchPolygon(_),
                    Tool::SchPolygon(Vec::new())
                ),
                tool!(
                    "Rectangle  P, D, R",
                    "max",
                    Tool::SchRect(_),
                    Tool::SchRect(None)
                ),
                tool!(
                    "Ellipse  P, D, E",
                    "measure",
                    Tool::SchEllipse(..),
                    Tool::SchEllipse(None, None)
                ),
                tool!(
                    "Arc  P, D, A",
                    "measure",
                    Tool::SchArc(..),
                    Tool::SchArc(None, None, None)
                ),
            ],
            vec![
                tool!("Text String  P, T", "text", Tool::Text, Tool::Text),
                tool!(
                    "Text Frame  P, F",
                    "text",
                    Tool::TextFrame(_),
                    Tool::TextFrame(None)
                ),
            ],
            vec![tool!(
                "Junction  P, J",
                "junction",
                Tool::Junction,
                Tool::Junction
            )],
        ],
        BarKind::LibComponent => vec![
            vec![SELECT],
            vec![tool!("Pin  P, P", "pin", Tool::Pin(_), Tool::Pin(0))],
            vec![
                tool!("Line  P, L", "min", Tool::LibLine(_), Tool::LibLine(None)),
                tool!(
                    "Rectangle  P, R",
                    "max",
                    Tool::LibRect(_),
                    Tool::LibRect(None)
                ),
                tool!(
                    "Polygon  P, D, Y",
                    "polygon",
                    Tool::SchPolygon(_),
                    Tool::SchPolygon(Vec::new())
                ),
                tool!(
                    "Ellipse  P, D, E",
                    "measure",
                    Tool::SchEllipse(..),
                    Tool::SchEllipse(None, None)
                ),
                tool!(
                    "Arc  P, D, A",
                    "measure",
                    Tool::SchArc(..),
                    Tool::SchArc(None, None, None)
                ),
            ],
        ],
        BarKind::Board | BarKind::Footprint => {
            let mut g = vec![
                vec![SELECT],
                vec![
                    tool!(
                        "Interactive Routing  Ctrl+W",
                        "route",
                        Tool::BoardRoute,
                        Tool::BoardRoute
                    ),
                    tool!(
                        "Interactive Differential Pair Routing",
                        "layers",
                        Tool::BoardPairRoute,
                        Tool::BoardPairRoute
                    ),
                    tool!(
                        "Interactive Length Tuning",
                        "tune",
                        Tool::BoardTune,
                        Tool::BoardTune
                    ),
                    tool!(
                        "Interactive Differential Pair Length Tuning",
                        "tune",
                        Tool::BoardPairTune,
                        Tool::BoardPairTune
                    ),
                    tool!(
                        "Interactive Pair Skew Tuning",
                        "tune",
                        Tool::BoardSkewTune,
                        Tool::BoardSkewTune
                    ),
                ],
                vec![tool!("Via  P, V", "via", Tool::BoardVia, Tool::BoardVia)],
                vec![
                    tool!(
                        "Line  P, L",
                        "min",
                        Tool::BoardTrack(..),
                        Tool::BoardTrack(Vec::new(), None)
                    ),
                    tool!(
                        "Arc (Center)  P, A",
                        "redo",
                        Tool::BoardArc(..),
                        Tool::BoardArc(None, None)
                    ),
                    tool!(
                        "Fill  P, F",
                        "max",
                        Tool::BoardFill(_),
                        Tool::BoardFill(None)
                    ),
                    tool!(
                        "String  P, S",
                        "text",
                        Tool::BoardString(..),
                        Tool::BoardString(0.0, false, None)
                    ),
                    tool!(
                        "Solid Region  P, R",
                        "polygon",
                        Tool::BoardRegion(..),
                        Tool::BoardRegion(Vec::new(), None)
                    ),
                    tool!(
                        "Polygon Pour  P, G",
                        "polygon",
                        Tool::BoardPolygon(..),
                        Tool::BoardPolygon(Default::default(), None)
                    ),
                    tool!(
                        "Linear Dimension  P, D, L",
                        "min",
                        Tool::BoardDimension(..),
                        Tool::BoardDimension(None, None, 0.0)
                    ),
                ],
            ];
            // Place › Pad: footprints and boards (Q-071)
            g[2].push(tool!("Pad  P, P", "plus", Tool::BoardPad, Tool::BoardPad));
            // Q-109: the two cutout tools next to Polygon Pour (boards only – a footprint has no pours to cut)
            if kind == BarKind::Board {
                if let Some(grp) = g
                    .iter_mut()
                    .find(|grp| grp.iter().any(|t| t.label.starts_with("Polygon Pour  ")))
                {
                    grp.push(BarTool {
                        label: "Polygon Pour Cutout  P, Y",
                        glyph: "polygon",
                        act: |a: &mut TracetiumApp| {
                            a.cutout_tool_bar(tr_model::RegionKind::PolygonCutout)
                        },
                        active: |t: &Option<Tool>| {
                            matches!(
                                t,
                                Some(Tool::BoardCutout(_, tr_model::RegionKind::PolygonCutout))
                            )
                        },
                    });
                    grp.push(BarTool {
                        label: "Board Cutout  D, S, C",
                        glyph: "polygon",
                        act: |a: &mut TracetiumApp| {
                            a.cutout_tool_bar(tr_model::RegionKind::BoardCutout)
                        },
                        active: |t: &Option<Tool>| {
                            matches!(
                                t,
                                Some(Tool::BoardCutout(_, tr_model::RegionKind::BoardCutout))
                            )
                        },
                    });
                }
            }
            g
        }
    }
}

/// AccessKit name of a group's face button (ui-scripts click it).
pub fn face_name(t: &BarTool) -> String {
    format!(
        "Active Bar: {}",
        t.label.split("  ").next().unwrap_or(t.label)
    )
}

/// AccessKit name of an entry in an open group list.
pub fn item_name(t: &BarTool) -> String {
    format!(
        "Active Bar › {}",
        t.label.split("  ").next().unwrap_or(t.label)
    )
}

const BTN: f32 = 26.0;
/// Offset of the bar from the canvas top.
const TOP: f32 = 8.0;
/// Height of the band at the top of a document canvas the floating bar may cover (offset + button + frame margins +
/// stroke, rounded up). Scripted pointer steps (the binary's ui driver) never click inside it.
pub const BAR_BAND: f32 = TOP + BTN + 2.0 * 3.0 + 2.0 + 6.0;

/// Kind of the bar shown over the editor of `doc` (`board`: a board / footprint tab, else a sheet / symbol tab).
pub fn kind_of(doc: &str, board: bool) -> BarKind {
    match (
        board,
        crate::project::footprint_key(doc).is_some(),
        crate::project::lib_component_key(doc).is_some(),
    ) {
        (true, true, _) => BarKind::Footprint,
        (true, false, _) => BarKind::Board,
        (false, _, true) => BarKind::LibComponent,
        (false, _, false) => BarKind::Sheet,
    }
}

/// Screen box of the bar of `kind` over `canvas`: centered, [`TOP`] below the canvas top; one [`BTN`] button per
/// group (+ the Selection Filter button on sheets and boards), 2 pt apart, 5 × 3 pt frame margin and a 1 pt stroke.
/// Other canvas overlays (the beta notice) keep out of it.
pub fn bar_rect(kind: BarKind, canvas: Rect) -> Rect {
    let filter = matches!(kind, BarKind::Board | BarKind::Sheet);
    let count = groups(kind).len() + usize::from(filter);
    let width = count as f32 * (BTN + 2.0) + 10.0;
    let height = BTN + 2.0 * 3.0 + 2.0;
    Rect::from_min_size(
        Pos2::new(canvas.center().x - width / 2.0, canvas.top() + TOP),
        Vec2::new(width, height),
    )
}

fn face_key(kind: BarKind, group: usize) -> Id {
    Id::new(("tr_activebar_face", format!("{kind:?}"), group))
}

impl TracetiumApp {
    /// Q-298: `doc` is the tab in front of its leaf in the main window. The bar is painted on the main window, so a
    /// document behind an assembly / harness library / Start tab or in an extra window gets none (`active_doc`
    /// keeps naming the document drawn last there).
    fn doc_in_front(&self, doc: &str) -> bool {
        let tab = Tab::Document(doc.to_string());
        let Some(path) = self.dock.find_tab(&tab) else {
            return false;
        };
        self.dock
            .leaf(path.node_path())
            .ok()
            .is_some_and(|l| l.tabs().get(l.active.0) == Some(&tab))
    }

    /// Kind of the focused document's editor, if it has a bar.
    fn bar_kind(&self) -> Option<BarKind> {
        let doc = self.active_doc.as_deref()?;
        if !self.doc_in_front(doc) {
            return None;
        }
        if self.active_board.as_deref() == Some(doc) {
            return Some(if crate::project::footprint_key(doc).is_some() {
                BarKind::Footprint
            } else {
                BarKind::Board
            });
        }
        if self.active_sheet.as_deref() == Some(doc) {
            return Some(if crate::project::lib_component_key(doc).is_some() {
                BarKind::LibComponent
            } else {
                BarKind::Sheet
            });
        }
        None
    }

    /// Draw the bar over the focused document's canvas (after the dock area – it floats above it).
    pub(crate) fn active_bar(&mut self, ctx: &egui::Context) {
        let Some(kind) = self.bar_kind() else {
            return;
        };
        // no tool bar over a board in 3D Layout Mode (its tools edit the 2D board)
        if self.active_doc.as_ref().is_some_and(|d| {
            self.project
                .as_ref()
                .is_some_and(|p| p.view3d.get(d).is_some_and(|v| v.on))
        }) {
            return;
        }
        let Some(screen) = self
            .active_doc
            .as_ref()
            .and_then(|d| self.project.as_ref()?.views.get(d))
            .map(|v| v.screen)
        else {
            return;
        };
        let groups = groups(kind);
        let pal = theme::palette(ctx);
        // Selection Filter button (UX baseline gap 16) on schematic sheets and boards
        let filt_board = match kind {
            BarKind::Board => Some(true),
            BarKind::Sheet => Some(false),
            _ => None,
        };
        let filt_id = Id::new("tr_activebar_filter");
        let mut filt_open: bool = ctx.data(|d| d.get_temp::<bool>(filt_id)).unwrap_or(false);
        let mut filt_rect: Option<Rect> = None;
        let pos = bar_rect(kind, screen).min;
        let open_id = Id::new("tr_activebar_open");
        let mut open: Option<usize> = ctx.data(|d| d.get_temp::<Option<usize>>(open_id)).flatten();
        let mut run: Option<(usize, usize)> = None;
        let mut group_rects = Vec::new();
        let shown = egui::Area::new(Id::new("tr_activebar"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(pal.bg1)
                    .stroke(Stroke::new(1.0, pal.ln2))
                    .corner_radius(8.0)
                    .inner_margin(egui::Margin::symmetric(5, 3))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(2.0, 0.0);
                        ui.horizontal(|ui| {
                            if let Some(b) = filt_board {
                                let (rect, resp) =
                                    ui.allocate_exact_size(Vec2::splat(BTN), Sense::click());
                                resp.widget_info(|| {
                                    egui::WidgetInfo::labeled(
                                        egui::WidgetType::Button,
                                        true,
                                        "Selection Filter",
                                    )
                                });
                                // accent while some kinds are locked against selection
                                let limited = if b {
                                    !self.sel_filter.board_is_all()
                                } else {
                                    !self.sel_filter.sheet_is_all()
                                };
                                let p = ui.painter();
                                if limited || filt_open {
                                    p.rect_filled(rect, 5.0, pal.ac_soft());
                                } else if resp.hovered() {
                                    p.rect_filled(rect, 5.0, pal.bg3);
                                }
                                icons::paint(
                                    p,
                                    Rect::from_center_size(rect.center(), Vec2::splat(16.0)),
                                    "filter",
                                    if limited { pal.ac } else { pal.tx },
                                );
                                if resp.clicked() {
                                    filt_open = !filt_open;
                                    open = None;
                                }
                                resp.on_hover_text(
                                    "Selection Filter – object kinds that can be selected",
                                );
                                filt_rect = Some(rect);
                            }
                            for (gi, g) in groups.iter().enumerate() {
                                let face = ctx
                                    .data(|d| d.get_temp::<usize>(face_key(kind, gi)))
                                    .unwrap_or(0)
                                    .min(g.len() - 1);
                                let t = g[face];
                                let (rect, resp) =
                                    ui.allocate_exact_size(Vec2::splat(BTN), Sense::click());
                                let name = face_name(&t);
                                resp.widget_info(|| {
                                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name)
                                });
                                let active = g.iter().any(|x| (x.active)(&self.tool));
                                let p = ui.painter();
                                if active {
                                    p.rect_filled(rect, 5.0, pal.ac_soft());
                                    p.rect_stroke(
                                        rect,
                                        5.0,
                                        Stroke::new(1.0, pal.ac),
                                        egui::StrokeKind::Inside,
                                    );
                                } else if resp.hovered() {
                                    p.rect_filled(rect, 5.0, pal.bg3);
                                }
                                let ink = if active { pal.ac } else { pal.tx };
                                icons::paint(
                                    p,
                                    Rect::from_center_size(rect.center(), Vec2::splat(16.0)),
                                    t.glyph,
                                    ink,
                                );
                                if g.len() > 1 {
                                    // corner triangle: the group has more tools
                                    let (r, b) = (rect.right() - 2.0, rect.bottom() - 2.0);
                                    p.add(egui::Shape::convex_polygon(
                                        vec![
                                            Pos2::new(r, b - 5.0),
                                            Pos2::new(r, b),
                                            Pos2::new(r - 5.0, b),
                                        ],
                                        pal.tx3,
                                        Stroke::NONE,
                                    ));
                                }
                                let held = resp.is_pointer_button_down_on()
                                    && ui.input(|i| {
                                        i.pointer
                                            .press_start_time()
                                            .is_some_and(|t0| i.time - t0 > 0.45)
                                    });
                                if g.len() > 1 && (resp.secondary_clicked() || held) {
                                    open = Some(gi);
                                } else if resp.clicked() {
                                    run = Some((gi, face));
                                    open = None;
                                }
                                resp.on_hover_text(t.label);
                                group_rects.push(rect);
                            }
                        });
                    });
            });
        if let Some(doc) = self.active_doc.clone() {
            let rect = shown.response.rect;
            crate::overlay::record(
                ctx,
                crate::overlay::Overlay {
                    name: "tool bar",
                    doc,
                    canvas: screen,
                    rect,
                    content: rect,
                },
            );
        }
        if let Some(gi) = open.filter(|g| *g < groups.len()) {
            let anchor = group_rects
                .get(gi)
                .map(|r| r.left_bottom() + Vec2::new(0.0, 4.0))
                .unwrap_or(pos);
            let mut close = false;
            let resp = egui::Area::new(Id::new("tr_activebar_group"))
                .order(egui::Order::Tooltip)
                .fixed_pos(anchor)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(pal.bg1)
                        .stroke(Stroke::new(1.0, pal.ln2))
                        .corner_radius(6.0)
                        .inner_margin(egui::Margin::same(4))
                        .show(ui, |ui| {
                            for (ti, t) in groups[gi].iter().enumerate() {
                                let (rect, r) =
                                    ui.allocate_exact_size(Vec2::new(230.0, 24.0), Sense::click());
                                let name = item_name(t);
                                r.widget_info(|| {
                                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name)
                                });
                                let p = ui.painter();
                                if r.hovered() {
                                    p.rect_filled(rect, 4.0, pal.bg3);
                                }
                                let g = Rect::from_min_size(
                                    rect.min + Vec2::new(6.0, 4.0),
                                    Vec2::splat(16.0),
                                );
                                icons::paint(p, g, t.glyph, pal.tx);
                                p.text(
                                    rect.min + Vec2::new(30.0, 12.0),
                                    egui::Align2::LEFT_CENTER,
                                    t.label,
                                    egui::TextStyle::Body.resolve(ui.style()),
                                    pal.tx,
                                );
                                if r.clicked() {
                                    run = Some((gi, ti));
                                    close = true;
                                }
                            }
                        });
                })
                .response;
            if close || (resp.clicked_elsewhere() && !ctx.input(|i| i.pointer.secondary_released()))
            {
                open = None;
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                open = None;
            }
        }
        if let (true, Some(b), Some(fr)) = (filt_open, filt_board, filt_rect) {
            let mut f = self.sel_filter;
            let resp = egui::Area::new(Id::new("tr_activebar_filter_pop"))
                .order(egui::Order::Tooltip)
                .fixed_pos(fr.left_bottom() + Vec2::new(0.0, 4.0))
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(pal.bg1)
                        .stroke(Stroke::new(1.0, pal.ln2))
                        .corner_radius(6.0)
                        .inner_margin(egui::Margin::same(6))
                        .show(ui, |ui| {
                            ui.set_max_width(300.0);
                            crate::selection_filter_ui(ui, &mut f, b);
                        });
                })
                .response;
            self.sel_filter = f;
            let on_button = ctx
                .input(|i| i.pointer.interact_pos())
                .is_some_and(|p| fr.contains(p));
            if (resp.clicked_elsewhere() && !on_button)
                || ctx.input(|i| i.key_pressed(egui::Key::Escape))
            {
                filt_open = false;
            }
        }
        ctx.data_mut(|d| d.insert_temp(filt_id, filt_open));
        if let Some((gi, ti)) = run {
            ctx.data_mut(|d| d.insert_temp(face_key(kind, gi), ti));
            (groups[gi][ti].act)(self);
            open = None;
        }
        ctx.data_mut(|d| d.insert_temp(open_id, open));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_bar_glyph_exists_and_labels_are_unique() {
        for k in [
            BarKind::Sheet,
            BarKind::LibComponent,
            BarKind::Board,
            BarKind::Footprint,
        ] {
            let gs = groups(k);
            let mut names = std::collections::HashSet::new();
            for g in &gs {
                assert!(!g.is_empty());
                for t in g {
                    assert!(icons::glyph(t.glyph).is_some(), "{k:?}: glyph {}", t.glyph);
                    assert!(names.insert(face_name(t)), "{k:?}: duplicate {}", t.label);
                }
            }
        }
    }
}
