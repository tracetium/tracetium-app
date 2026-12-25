//! The block view of a multi-board assembly tab (QUEUE Q-215 phase 4b step b, spec §7e.5): every board entry is a
//! block, the connector references are ports on its edges, a connection is a line. The picture comes from
//! [`tr_model::assembly_view::layout`]; this module only draws it and turns the pointer into the document's own
//! commands – it keeps no second copy of the assembly.
//!
//! * View: wheel scrolls, Ctrl+wheel zooms about the pointer, middle / right drag pans, PgUp / PgDn zoom, **Fit**
//!   shows every block (the zoom commands of `zoom.rs`).
//! * Selection is the tab's one selection: a click on a block, a port or a line selects what the same row of the
//!   tables selects (Ctrl / Shift+click adds a second port), a click on empty space selects nothing.
//! * Dragging a block moves it (a preview while dragging, ONE undo step "Move Block MB1" at release, 2.54 mm grid).
//! * Dragging a port onto a port of another board is Connect Direct; what [`tr_model::assembly_view::port_drop`]
//!   refuses is said in the status bar while the pointer is over that port and after the drop. Esc cancels a drag.
//! * Step c: the last Check Assembly marks the ports and blocks its findings are about (worst severity; hover = the
//!   texts, click = the Messages row; drawn hollow once the assembly changed since the check), a selected system
//!   net highlights the ports and lines it runs through, the arrow keys move the selected block one grid step.
//! * Every block, port and line is an AccessKit node with a unique name (`Block MB1`, `Port MB1:J2`,
//!   `Connection MB1:J1 – MB2:J1`) for screen readers and the ui-script.
//!
//! Licence: MIT OR Apache-2.0.

use egui::{Pos2, Rect, Sense, Stroke, Vec2};
use tr_model::assembly::ConnectionKind;
use tr_model::assembly_check as check;
use tr_model::assembly_view::{self as av, PortDrop, Side};
use tr_model::our_id::OurId;
use tr_model::units::{Coord, Point, Rect as WRect};
use tr_render::View;

use crate::assembly_cmds::AsmCmd;
use crate::assembly_doc::{AssemblyDoc, DocReply, MenuCmd};
use crate::zoom;

/// What an assembly tab shows under its tool row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewMode {
    /// Only the tables (boards, connectors, connections, pin map).
    Tables,
    /// Only the block view (the pin map of a selected connection is shown under it).
    BlockView,
    /// Only the 3D view: the boards placed in space ([`crate::assembly_3d`], Q-215 ph5 c).
    View3d,
    /// Tables on the left; on the right the view shown last, the block view or the 3D view.
    #[default]
    Both,
}

impl ViewMode {
    pub const ALL: [ViewMode; 4] = [
        ViewMode::Tables,
        ViewMode::BlockView,
        ViewMode::View3d,
        ViewMode::Both,
    ];

    /// The text of the switch.
    pub fn label(self) -> &'static str {
        match self {
            ViewMode::Tables => "Tables",
            ViewMode::BlockView => "Block View",
            ViewMode::View3d => "3D",
            ViewMode::Both => "Both",
        }
    }

    /// The hover text of the switch.
    pub fn hint(self) -> &'static str {
        match self {
            ViewMode::Tables => "Show only the tables of boards, connectors and connections",
            ViewMode::BlockView => {
                "Show only the block view: boards as blocks, connectors as ports, connections and harnesses as lines (key 2)"
            }
            ViewMode::View3d => {
                "Show only the 3D view: every board that is read, where Properties › Placement puts it (key 3)"
            }
            ViewMode::Both => {
                "Show the tables on the left and, on the right, the view shown last (block view or 3D)"
            }
        }
    }
}

/// A drag that is running in the block view.
#[derive(Debug, Clone, PartialEq)]
pub enum Drag {
    /// A block follows the pointer: `by` = how far the pointer went since the press (screen points).
    Block { board: OurId, by: Vec2 },
    /// A line is pulled out of the port of connector reference `from`.
    Port { from: OurId },
}

/// What the block view of one tab remembers between frames.
#[derive(Debug, Clone, Default)]
pub struct CanvasState {
    /// Pan / zoom of the last frame (`None` = not drawn yet: the first frame fits every block). World Y of this
    /// view is the layout's Y negated (the layout's Y runs down, a [`View`]'s up) – see [`world`].
    pub view: Option<View>,
    pub drag: Option<Drag>,
    /// The sentence the status bar shows for this view: why a port drop is refused (kept after the drop until the
    /// next click or drag in the view), or what releasing the button would connect.
    pub status: Option<String>,
    /// The user zoomed, panned or moved a block: the view is kept. Until then (and again after Fit) every frame
    /// shows all blocks – a board added to an untouched view is in sight.
    pub touched: bool,
    /// What the selected system net highlights in the view, as a sentence (`None`: no system net is selected).
    pub net_note: Option<String>,
}

/// The status bar text of the focused assembly tab, if its block view has one.
pub fn status(doc: Option<&AssemblyDoc>) -> Option<&str> {
    doc.filter(|d| d.shows_block_view())
        .and_then(|d| d.canvas.status.as_deref().or(d.canvas.net_note.as_deref()))
}

/// A point of the layout (Y down) as the point of a [`View`] (Y up).
pub fn world(p: [Coord; 2]) -> Point {
    Point::new(p[0], p[1].saturating_neg())
}

/// The rectangle Fit shows: every block and line end with one grid step of air, never narrower than four blocks –
/// a single block is not blown up to the size of the tab.
fn fit_rect(layout: &av::BlockView) -> WRect {
    let (lo, hi) = layout
        .bounds()
        .unwrap_or(([0, 0], [av::BLOCK_WIDTH, av::MIN_HEIGHT]));
    let min_w = 4 * av::BLOCK_WIDTH;
    let min_h = 4 * av::MIN_HEIGHT;
    let grow_x = ((min_w - (hi[0] - lo[0])) / 2).max(av::GRID);
    let grow_y = ((min_h - (hi[1] - lo[1])) / 2).max(av::GRID);
    WRect::new(
        world([lo[0] - grow_x, lo[1] - grow_y]),
        world([hi[0] + grow_x, hi[1] + grow_y]),
    )
}

/// Distance of `p` from the segment `a`–`b`.
fn segment_distance(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    if len2 <= f32::EPSILON {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// What the pointer asked for in one frame (applied after the picture is drawn).
enum Act {
    Board(OurId),
    Connector(OurId, bool),
    Connection(OurId),
    Harness(OurId),
    Clear,
    Move(OurId, [Coord; 2]),
    Drop(OurId, OurId),
    /// Double-click / Rename of a block: the designator editor of its table row.
    Rename(OurId),
    RemoveBoard(OurId),
    /// Placement… of a block: its board entry selected, the Properties panel to the front.
    Placement(OurId),
    ConnectSelected,
    ConnectHarness,
    RemoveConnectors,
    Disconnect,
    RemoveHarness,
    Fit,
    Reply(DocReply),
}

/// `1 port`, `3 ports`.
fn counted(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

/// The sentence for a selected system net: what the view highlights.
pub fn net_note(name: &str, reach: &check::Reach) -> String {
    format!(
        "System net {name}: {} and {} highlighted in the block view",
        counted(reach.connectors.len(), "port", "ports"),
        counted(reach.connections.len(), "connection", "connections"),
    )
}

/// The check marks of the last Check Assembly, as the view draws them.
struct CheckMarks<'a> {
    findings: &'a [check::Finding],
    marks: &'a check::Marks,
    /// The check still describes the document; else the marks are drawn hollow and say so.
    current: bool,
}

/// Draws the check mark of the findings `list` at `at` (`name` = `MB1:J1` / `MB1`): a filled disc with `!` for an
/// error, a triangle with `!` for a warning, a disc with `i` for information – shape and letter differ, not only
/// the colour. A click asks for the Messages row of the first finding of the worst severity; the right-click menu
/// lists every finding (each item shows its row) and offers Check Assembly. Returns what was asked for.
#[allow(clippy::too_many_arguments)]
fn check_mark(
    ui: &egui::Ui,
    painter: &egui::Painter,
    id: egui::Id,
    at: Pos2,
    name: &str,
    list: &[usize],
    cm: &CheckMarks,
    sense: Sense,
) -> Option<DocReply> {
    let worst = check::Marks::worst(cm.findings, list)?;
    let of = |s: check::Severity| {
        list.iter()
            .filter(|i| cm.findings.get(**i).is_some_and(|f| f.severity == s))
            .count()
    };
    let vis = ui.visuals();
    let (colour, glyph) = match worst {
        check::Severity::Error => (vis.error_fg_color, "!"),
        check::Severity::Warning => (vis.warn_fg_color, "!"),
        check::Severity::Info => (vis.hyperlink_color, "i"),
    };
    let grey = vis.widgets.noninteractive.fg_stroke.color;
    let (fill, edge, ink) = if cm.current {
        (colour, colour, vis.extreme_bg_color)
    } else {
        (vis.extreme_bg_color, grey, grey)
    };
    let r = 7.0;
    if worst == check::Severity::Warning {
        let tri = vec![
            at + egui::vec2(0.0, -r - 1.0),
            at + egui::vec2(r + 1.0, r - 1.0),
            at + egui::vec2(-r - 1.0, r - 1.0),
        ];
        painter.add(egui::Shape::convex_polygon(
            tri,
            fill,
            Stroke::new(1.5, edge),
        ));
    } else {
        painter.circle(at, r, fill, Stroke::new(1.5, edge));
    }
    painter.text(
        at + egui::vec2(
            0.0,
            if worst == check::Severity::Warning {
                1.0
            } else {
                0.0
            },
        ),
        egui::Align2::CENTER_CENTER,
        glyph,
        egui::FontId::proportional(11.0),
        ink,
    );
    let resp = ui.interact(Rect::from_center_size(at, Vec2::splat(16.0)), id, sense);
    let label = format!(
        "Check mark {name}: {}",
        crate::assembly_doc::count_text(
            of(check::Severity::Error),
            of(check::Severity::Warning),
            of(check::Severity::Info)
        )
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
    let first = list
        .iter()
        .copied()
        .find(|i| cm.findings.get(*i).is_some_and(|f| f.severity == worst));
    let mut asked = if resp.clicked() {
        first.map(|i| DocReply::Menu(MenuCmd::ShowFinding(i)))
    } else {
        None
    };
    let tag_of = |s: check::Severity| match s {
        check::Severity::Error => "Error",
        check::Severity::Warning => "Warning",
        check::Severity::Info => "Info",
    };
    resp.context_menu(|ui| {
        for i in list {
            let Some(f) = cm.findings.get(*i) else {
                continue;
            };
            if ui
                .button(format!("[{}] {}", tag_of(f.severity), f.text))
                .on_hover_text("Show this finding in Messages and select the row it is about")
                .clicked()
            {
                asked = Some(DocReply::Menu(MenuCmd::ShowFinding(*i)));
                ui.close();
            }
        }
        ui.separator();
        if ui
            .button("Check Assembly")
            .on_hover_text("Run the check again; the marks and Messages show the new result")
            .clicked()
        {
            asked = Some(DocReply::Check);
            ui.close();
        }
    });
    let mut lines: Vec<String> = Vec::new();
    if !cm.current {
        lines.push(
            "From the last check – the assembly or its boards changed since; run Check Assembly again"
                .into(),
        );
    }
    for f in list.iter().filter_map(|i| cm.findings.get(*i)) {
        lines.push(format!("[{}] {}", tag_of(f.severity), f.text));
    }
    lines.push(if list.len() > 1 {
        "Click to show the most serious one in Messages · right-click lists them all".into()
    } else {
        "Click to show it in Messages".into()
    });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(lines.join("\n"));
    asked
}

/// One line as drawn: a connection, or a harness with a line from each of its ends to the handle.
struct LinkShape {
    /// The connection or the harness entry.
    id: OurId,
    name: String,
    /// Corner points on the screen, a list for each line.
    paths: Vec<Vec<Pos2>>,
    handle: Pos2,
    kind: Line,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Line {
    Direct,
    /// A connection of the kind harness: a stub that ends in the open.
    Stub,
    /// A harness entry, drawn thicker with its designator on the handle.
    Cable,
}

impl LinkShape {
    fn segments(&self) -> impl Iterator<Item = [Pos2; 2]> + '_ {
        self.paths
            .iter()
            .flat_map(|p| p.windows(2).map(|w| [w[0], w[1]]))
    }

    fn is_at(&self, p: Pos2) -> bool {
        self.segments()
            .any(|[a, b]| segment_distance(p, a, b) <= 5.0)
    }

    fn select(&self) -> Act {
        match self.kind {
            Line::Cable => Act::Harness(self.id),
            Line::Direct | Line::Stub => Act::Connection(self.id),
        }
    }
}

/// Draws the block view of `doc` into the rest of `ui` and applies what the pointer did. Returns what the app has
/// to do (Messages lines, the commands of the right-click menus that need the app).
const HINT: &str = "Drag a block (or arrow keys) to move it · drag a port onto a port of another board to connect · Ctrl+wheel zooms";

pub fn show(ui: &mut egui::Ui, doc: &mut AssemblyDoc, keys: bool) -> Vec<DocReply> {
    let mut out = Vec::new();
    let key = format!("assembly-canvas:{}", doc.path.display());
    // the arrow keys move the selected block one grid step (not while a text field has the keyboard)
    if keys && doc.rename.is_none() && doc.confirm_remove.is_none() && !ui.ctx().text_edit_focused()
    {
        if let Some(id) = doc.selected {
            let by = ui.input_mut(|i| {
                let mut by = [0i8; 2];
                for (k, dx, dy) in [
                    (egui::Key::ArrowLeft, -1, 0),
                    (egui::Key::ArrowRight, 1, 0),
                    (egui::Key::ArrowUp, 0, -1),
                    (egui::Key::ArrowDown, 0, 1),
                ] {
                    if i.consume_key(egui::Modifiers::NONE, k) {
                        by = [dx, dy];
                    }
                }
                by
            });
            if by != [0, 0] {
                match doc.nudge_block(id, by) {
                    Ok(()) => doc.canvas.touched = true,
                    Err(e) => out.push(DocReply::Message(e)),
                }
            }
        }
    }
    // a selected system net: the ports and lines it runs through are highlighted
    let reach = doc.system_net_reach();
    doc.canvas.net_note = reach.as_ref().map(|(name, r)| net_note(name, r));
    let reach = reach.map(|(_, r)| r).unwrap_or_default();
    // the width the tab gives the view: a hint longer than that is cut with "…" (full text in its hover) – a row
    // wider than the pane would make the view wider than what is on screen (seen in the installed window: the fit
    // put a block under the neighbouring panel)
    let width = ui.available_width();
    ui.horizontal(|ui| {
        if ui
            .button("Fit")
            .on_hover_text("Show every block (Ctrl+PgDn with the pointer over the view)")
            .clicked()
        {
            doc.canvas.touched = false;
        }
        ui.add(egui::Label::new(egui::RichText::new(HINT).weak()).truncate())
            .on_hover_text(HINT);
    });
    let layout = av::layout(doc.assembly());
    let size =
        egui::vec2(width.min(ui.available_width()), ui.available_height()).max(Vec2::splat(40.0));
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Other, true, "Block view canvas")
    });
    let fit = fit_rect(&layout);
    let mut view = match doc.canvas.view.filter(|_| doc.canvas.touched) {
        Some(mut v) => {
            v.screen = rect;
            v
        }
        None => {
            let mut v = View::new(rect);
            v.fit(fit, 0.03);
            v
        }
    };
    let shown = view;
    let picking = zoom::run(ui, &resp, &mut view, fit, &key, &|| fit, &|| None);
    if ui.rect_contains_pointer(rect) {
        let (scroll, mods, pinch) =
            ui.input(|i| (i.smooth_scroll_delta, i.modifiers, i.zoom_delta()));
        let anchor = ui.input(|i| i.pointer.hover_pos()).unwrap_or(rect.center());
        if mods.ctrl || mods.command {
            if scroll.y != 0.0 {
                view.zoom_at(anchor, (1.0015f64).powf(scroll.y as f64));
            }
        } else if mods.shift {
            view.pan(egui::vec2(scroll.y + scroll.x, 0.0));
        } else if scroll != Vec2::ZERO {
            view.pan(scroll);
        }
        if pinch != 1.0 {
            view.zoom_at(anchor, pinch as f64);
        }
    }
    let pans = |r: &egui::Response| {
        r.dragged_by(egui::PointerButton::Middle) || r.dragged_by(egui::PointerButton::Secondary)
    };
    let mut pan = if pans(&resp) {
        resp.drag_delta()
    } else {
        Vec2::ZERO
    };

    let vis = ui.visuals().clone();
    let line = vis.widgets.noninteractive.fg_stroke.color;
    let accent = vis.selection.stroke.color;
    let text = vis.text_color();
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, vis.extreme_bg_color);
    let sp = |p: [Coord; 2]| view.to_screen(world(p));
    let font = egui::FontId::proportional((view.len(av::HEADER) * 0.5).clamp(8.0, 15.0));
    let readable = view.len(av::HEADER) >= 9.0;
    let sense = if picking {
        Sense::hover()
    } else {
        Sense::click_and_drag()
    };
    let pointer = ui.input(|i| i.pointer.latest_pos());
    let press = ui.input(|i| i.pointer.press_origin());
    let mut drag = doc.canvas.drag.clone();
    let mut status = doc.canvas.status.clone();
    let mut acts: Vec<Act> = Vec::new();
    let current = doc.check_is_current();
    let cm = doc.last_check.as_ref().map(|c| CheckMarks {
        findings: &c.findings,
        marks: &c.marks,
        current,
    });
    let glow = accent.gamma_multiply(0.45);
    if drag.is_some() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        drag = None;
        status = None;
    }

    // lines first (under the blocks): corner points, then one handle per line
    let lead = view.len(2 * av::GRID);
    let out_of = |side: Side| match side {
        Side::Left => egui::vec2(-lead, 0.0),
        Side::Right => egui::vec2(lead, 0.0),
    };
    let shapes: Vec<LinkShape> = layout
        .links
        .iter()
        .filter_map(|l| {
            let n = doc.assembly().connection(l.connection)?;
            let (a, b) = (sp(l.from), sp(l.to));
            let (points, handle) = match l.to_side {
                Some(side) => {
                    let (a2, b2) = (a + out_of(l.from_side), b + out_of(side));
                    (vec![a, a2, b2, b], a2 + (b2 - a2) * 0.5)
                }
                None => (vec![a, b], a + (b - a) * 0.5),
            };
            Some(LinkShape {
                id: l.connection,
                name: doc.ed.connection_name(n),
                paths: vec![points],
                handle,
                kind: match l.kind {
                    ConnectionKind::Direct => Line::Direct,
                    ConnectionKind::Harness => Line::Stub,
                },
            })
        })
        .chain(layout.cables.iter().filter_map(|c| {
            let entry = doc.assembly().harness(c.harness)?;
            let handle = sp(c.hub);
            let path = |(at, side): &([Coord; 2], Side)| {
                let at = sp(*at);
                vec![at, at + out_of(*side), handle]
            };
            Some(LinkShape {
                id: c.harness,
                name: entry.designator.clone(),
                paths: c.ends.iter().map(path).collect(),
                handle,
                kind: Line::Cable,
            })
        }))
        .collect();
    let selected_harness = doc.sel_harness.as_ref().map(|s| s.harness);
    for s in &shapes {
        let cable = s.kind == Line::Cable;
        let selected = [doc.sel_connection, selected_harness].contains(&Some(s.id));
        let r = ui.interact(
            Rect::from_center_size(s.handle, Vec2::splat(18.0)),
            egui::Id::new(("assembly_link", &key, s.id)),
            if picking {
                Sense::hover()
            } else {
                Sense::click()
            },
        );
        let what = if cable { "Cable" } else { "Connection" };
        let label = format!("{what} {}", s.name);
        r.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, &label)
        });
        if r.clicked() || r.secondary_clicked() {
            acts.push(s.select());
        }
        r.context_menu(|ui| {
            let mut item = |cmd: AsmCmd, act: Act| {
                if ui.button(cmd.label()).on_hover_text(cmd.hover()).clicked() {
                    acts.push(s.select());
                    acts.push(act);
                    ui.close();
                }
            };
            if cable {
                item(AsmCmd::RemoveHarness, Act::RemoveHarness);
            } else {
                item(AsmCmd::Disconnect, Act::Disconnect);
                if s.kind == Line::Direct {
                    item(AsmCmd::ConnectHarness, Act::ConnectHarness);
                }
            }
        });
        let near = pointer.is_some_and(|p| drag.is_none() && rect.contains(p) && s.is_at(p));
        let thicker = if cable { 2.0 } else { 0.0 };
        let stroke = if selected {
            Stroke::new(3.0 + thicker, accent)
        } else if near || r.hovered() {
            Stroke::new(2.5 + thicker, line)
        } else {
            Stroke::new(1.5 + thicker, line)
        };
        if reach.connections.contains(&s.id) || reach.wires.iter().any(|(h, _)| *h == s.id) {
            for w in s.segments() {
                painter.line_segment(w, Stroke::new(8.0 + thicker, glow));
            }
        }
        for w in s.segments() {
            painter.line_segment(w, stroke);
        }
        if cable {
            // the designator on the cable, as on a tag
            let tag = painter.layout_no_wrap(s.name.clone(), font.clone(), text);
            let at = Rect::from_center_size(s.handle, tag.size() + egui::vec2(10.0, 4.0));
            painter.rect(
                at,
                3.0,
                vis.extreme_bg_color,
                Stroke::new(1.5, stroke.color),
                egui::StrokeKind::Inside,
            );
            painter.galley(at.min + egui::vec2(5.0, 2.0), tag, text);
        } else {
            painter.circle_filled(s.handle, 3.5, stroke.color);
        }
        if s.kind == Line::Stub {
            let end = s
                .paths
                .last()
                .and_then(|p| p.last())
                .copied()
                .unwrap_or(s.handle);
            painter.circle_stroke(end, 4.0, stroke);
            if readable {
                painter.text(
                    end + egui::vec2(0.0, 6.0),
                    egui::Align2::CENTER_TOP,
                    "harness",
                    font.clone(),
                    text,
                );
            }
        }
        r.on_hover_text(if cable {
            let ends = doc.harness_ends_text(s.id);
            format!(
                "Harness {}: {ends} – click to show its connectors and wires",
                s.name
            )
        } else {
            format!("{} – click to show its pin map", s.name)
        });
    }

    // blocks and their ports
    let mut ports: Vec<(OurId, Rect, Pos2)> = Vec::new();
    let mut released_port: Option<OurId> = None;
    for b in &layout.blocks {
        let r = Rect::from_min_max(sp(b.at), sp([b.at[0] + b.size[0], b.at[1] + b.size[1]]));
        let selected = doc.selected == Some(b.board);
        let entry = doc.assembly().board(b.board);
        let board_status = doc.status(b.board);
        let resp_b = ui.interact(r, egui::Id::new(("assembly_block", &key, b.board)), sense);
        let label = format!("Block {}", b.designator);
        resp_b.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, &label)
        });
        if pans(&resp_b) {
            pan += resp_b.drag_delta();
        }
        if resp_b.double_clicked() {
            acts.push(Act::Rename(b.board));
        } else if resp_b.clicked() || resp_b.secondary_clicked() {
            acts.push(Act::Board(b.board));
        }
        resp_b.context_menu(|ui| {
            let items = [
                (
                    "Import Connectors…",
                    "Take the connectors of the boards into the assembly (the boards are only read)",
                    Act::Reply(DocReply::Menu(MenuCmd::ImportConnectors)),
                ),
                (
                    "Rename",
                    "Edit the designator of this board entry (also double-click)",
                    Act::Rename(b.board),
                ),
                (
                    "Placement…",
                    "Where this board is in the space of the assembly: X / Y / Z and rotation, in Properties",
                    Act::Placement(b.board),
                ),
                (
                    AsmCmd::OpenBoard.label(),
                    AsmCmd::OpenBoard.hover(),
                    Act::Reply(DocReply::Menu(MenuCmd::OpenBoard(b.board))),
                ),
                (
                    "Remove Board",
                    "Remove this board entry from the assembly (the board files stay)",
                    Act::RemoveBoard(b.board),
                ),
                (
                    "Reload Boards",
                    "Read the board projects again",
                    Act::Reply(DocReply::Menu(MenuCmd::ReloadBoards)),
                ),
            ];
            for (label, hint, act) in items {
                if ui.button(label).on_hover_text(hint).clicked() {
                    acts.push(act);
                    ui.close();
                }
            }
        });
        if resp_b.drag_started_by(egui::PointerButton::Primary) {
            drag = Some(Drag::Block {
                board: b.board,
                by: Vec2::ZERO,
            });
            status = None;
            acts.push(Act::Board(b.board));
        }
        if let Some(Drag::Block { board, by }) = &mut drag {
            if *board == b.board {
                if resp_b.dragged_by(egui::PointerButton::Primary) {
                    if let (Some(p), Some(o)) = (pointer, press) {
                        *by = p - o;
                    }
                }
                let to = [
                    av::snap(b.at[0] + (by.x as f64 / view.scale).round() as Coord),
                    av::snap(b.at[1] + (by.y as f64 / view.scale).round() as Coord),
                ];
                if resp_b.drag_stopped() {
                    acts.push(Act::Move(b.board, to));
                    drag = None;
                } else {
                    // the preview: where the block lands when the button is released now
                    let ghost = Rect::from_min_size(sp(to), r.size());
                    painter.rect_stroke(
                        ghost,
                        4.0,
                        Stroke::new(1.5, accent),
                        egui::StrokeKind::Inside,
                    );
                }
            }
        }
        let frame = if selected {
            Stroke::new(2.5, accent)
        } else if !board_status.is_ok() {
            Stroke::new(1.5, vis.error_fg_color)
        } else {
            Stroke::new(1.2, line)
        };
        painter.rect_filled(r, 4.0, vis.widgets.noninteractive.bg_fill);
        let head = Rect::from_min_max(r.min, Pos2::new(r.max.x, r.min.y + view.len(av::HEADER)));
        painter.rect_filled(head, 4.0, vis.widgets.inactive.bg_fill);
        painter.rect_stroke(r, 4.0, frame, egui::StrokeKind::Inside);
        if readable {
            let stem = entry
                .and_then(|e| std::path::Path::new(&e.board).file_stem())
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let title = if stem.is_empty() {
                b.designator.clone()
            } else {
                format!("{} · {stem}", b.designator)
            };
            painter.with_clip_rect(r.intersect(rect)).text(
                head.center(),
                egui::Align2::CENTER_CENTER,
                title,
                font.clone(),
                text,
            );
        }
        if let Some(e) = entry {
            resp_b
                .on_hover_cursor(egui::CursorIcon::Grab)
                .on_hover_text(format!(
                    "{} – {} · {}\n{}\nDrag to move the block · the arrow keys move the selected block one grid step",
                    b.designator,
                    e.project,
                    e.board,
                    board_status.text()
                ));
        }
        let rad = (view.len(av::GRID) * 0.45).clamp(3.5, 9.0);
        for p in &b.ports {
            let c = sp(p.at);
            let hit = Rect::from_center_size(c, Vec2::splat((2.0 * rad + 6.0).max(16.0)));
            let name = doc.ed.end_name(p.connector);
            let selected = doc.sel_connectors.contains(&p.connector);
            let resp_p = ui.interact(
                hit,
                egui::Id::new(("assembly_port", &key, p.connector)),
                sense,
            );
            let label = format!("Port {name}");
            resp_p.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::SelectableLabel,
                    true,
                    selected,
                    &label,
                )
            });
            if pans(&resp_p) {
                pan += resp_p.drag_delta();
            }
            if resp_p.clicked() {
                let add =
                    ui.input(|i| i.modifiers.command || i.modifiers.ctrl || i.modifiers.shift);
                acts.push(Act::Connector(p.connector, add));
            } else if resp_p.secondary_clicked() && !selected {
                acts.push(Act::Connector(p.connector, false));
            }
            resp_p.context_menu(|ui| {
                let pair = doc.connect_pair().is_ok();
                if ui
                    .add_enabled(pair, egui::Button::new("Connect Direct"))
                    .on_hover_text("Join the two selected connectors pin to pin")
                    .on_disabled_hover_text(
                        "Select two ports first (Ctrl+click adds the second) – or drag this port onto the other one",
                    )
                    .clicked()
                {
                    acts.push(Act::ConnectSelected);
                    ui.close();
                }
                let harness = AsmCmd::ConnectHarness;
                if ui
                    .add_enabled(harness.enabled(doc), egui::Button::new(harness.label()))
                    .on_hover_text(harness.hover())
                    .on_disabled_hover_text(harness.needs())
                    .clicked()
                {
                    acts.push(Act::ConnectHarness);
                    ui.close();
                }
                if ui
                    .button("Remove Connector")
                    .on_hover_text(
                        "Remove the selected connectors and their connections from the assembly (the boards stay)",
                    )
                    .clicked()
                {
                    acts.push(Act::RemoveConnectors);
                    ui.close();
                }
            });
            if resp_p.drag_started_by(egui::PointerButton::Primary) {
                drag = Some(Drag::Port { from: p.connector });
                status = None;
            }
            if resp_p.drag_stopped() && drag == Some(Drag::Port { from: p.connector }) {
                released_port = Some(p.connector);
            }
            let stroke = if selected {
                Stroke::new(2.5, accent)
            } else {
                Stroke::new(1.5, line)
            };
            let fill = if p.connected {
                stroke.color
            } else {
                vis.extreme_bg_color
            };
            let on_net = reach.connectors.contains(&p.connector);
            if on_net {
                painter.circle_stroke(c, rad + 4.0, Stroke::new(3.5, glow));
            }
            painter.circle(c, rad, fill, stroke);
            if readable {
                let (at, align) = match p.side {
                    Side::Left => (c + egui::vec2(rad + 4.0, 0.0), egui::Align2::LEFT_CENTER),
                    Side::Right => (c - egui::vec2(rad + 4.0, 0.0), egui::Align2::RIGHT_CENTER),
                };
                painter.with_clip_rect(r.intersect(rect)).text(
                    at,
                    align,
                    &p.designator,
                    font.clone(),
                    text,
                );
            }
            let pins = doc
                .assembly()
                .connector(p.connector)
                .map_or(0, |x| x.pins().len());
            resp_p
                .on_hover_cursor(egui::CursorIcon::Crosshair)
                .on_hover_text(format!(
                    "{name} – {pins} pin(s), {}{}\nDrag onto a port of another board to connect",
                    if p.connected {
                        "connected"
                    } else {
                        "not connected"
                    },
                    if on_net {
                        ", on the selected system net"
                    } else {
                        ""
                    }
                ));
            ports.push((p.connector, hit, c));
            // the check mark of the port: outside the block, above the line that leaves the port
            if let Some((cm, list)) = cm
                .as_ref()
                .and_then(|cm| Some((cm, cm.marks.connectors.get(&p.connector)?)))
            {
                let out_x = match p.side {
                    Side::Left => -(rad + 7.0),
                    Side::Right => rad + 7.0,
                };
                if let Some(r) = check_mark(
                    ui,
                    &painter,
                    egui::Id::new(("assembly_port_mark", &key, p.connector)),
                    c + egui::vec2(out_x, -(rad + 5.0)),
                    &name,
                    list,
                    cm,
                    sense,
                ) {
                    acts.push(Act::Reply(r));
                }
            }
        }
        // the check mark of the block: findings about the board entry itself (its board was not read)
        if let Some((cm, list)) = cm
            .as_ref()
            .and_then(|cm| Some((cm, cm.marks.boards.get(&b.board)?)))
        {
            if let Some(r) = check_mark(
                ui,
                &painter,
                egui::Id::new(("assembly_block_mark", &key, b.board)),
                r.right_top(),
                &b.designator,
                list,
                cm,
                sense,
            ) {
                acts.push(Act::Reply(r));
            }
        }
    }

    // a port being dragged: the rubber line, the port under the pointer and what a drop there would do
    if let Some(Drag::Port { from }) = drag.clone() {
        let target = pointer.and_then(|p| {
            ports
                .iter()
                .find(|(id, hit, _)| *id != from && hit.contains(p))
                .map(|(id, hit, _)| (*id, *hit))
        });
        let verdict = target.map(|(id, hit)| (id, hit, av::port_drop(doc.assembly(), from, id)));
        if released_port == Some(from) {
            if let Some((id, ..)) = verdict {
                acts.push(Act::Drop(from, id));
            } else {
                status = None;
            }
            drag = None;
        } else {
            let start = ports.iter().find(|(id, ..)| *id == from).map(|x| x.2);
            if let (Some(a), Some(p)) = (start, pointer) {
                painter.line_segment([a, p], Stroke::new(2.0, accent));
            }
            status = match verdict {
                Some((_, hit, PortDrop::Refused(why))) => {
                    painter.rect_stroke(
                        hit,
                        3.0,
                        Stroke::new(2.5, vis.error_fg_color),
                        egui::StrokeKind::Outside,
                    );
                    Some(why)
                }
                Some((id, hit, PortDrop::Connect)) => {
                    painter.rect_stroke(
                        hit,
                        3.0,
                        Stroke::new(2.5, accent),
                        egui::StrokeKind::Outside,
                    );
                    Some(format!(
                        "Release to connect {} – {}",
                        doc.ed.end_name(from),
                        doc.ed.end_name(id)
                    ))
                }
                _ => Some(
                    "Drop on a port of another board to connect the two connectors – Esc cancels"
                        .into(),
                ),
            };
        }
    }

    // a click on empty space: the line under the pointer, else nothing is selected
    if resp.clicked() && !picking {
        let hit = resp
            .interact_pointer_pos()
            .and_then(|p| shapes.iter().find(|s| s.is_at(p)));
        acts.push(match hit {
            Some(s) => s.select(),
            None => Act::Clear,
        });
    }
    let has_boards = !layout.blocks.is_empty();
    resp.context_menu(|ui| {
        if ui
            .button("Add Board Project…")
            .on_hover_text("Reference a board of a board project; it becomes a block here")
            .clicked()
        {
            acts.push(Act::Reply(DocReply::Menu(MenuCmd::AddBoard)));
            ui.close();
        }
        if ui.button("Fit").on_hover_text("Show every block").clicked() {
            acts.push(Act::Fit);
            ui.close();
        }
        if ui
            .add_enabled(has_boards, egui::Button::new("Check Assembly"))
            .on_hover_text("Check connectors, pin maps and joined nets; findings go to Messages")
            .on_disabled_hover_text("Add a board first")
            .clicked()
        {
            acts.push(Act::Reply(DocReply::Check));
            ui.close();
        }
    });
    if !has_boards {
        let at = Rect::from_center_size(rect.center(), egui::vec2(rect.width().min(460.0), 70.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
            ui.vertical_centered(|ui| {
                ui.label("No blocks yet – every board added to the assembly becomes a block here.");
                if ui
                    .button("+ Add Board Project…")
                    .on_hover_text("Reference a board of a board project (.PrjPcb / .kicad_pro); the project is only read")
                    .clicked()
                {
                    acts.push(Act::Reply(DocReply::Menu(MenuCmd::AddBoard)));
                }
            });
        });
    }

    if pan != Vec2::ZERO {
        view.pan(pan);
    }
    if view != shown || acts.iter().any(|a| matches!(a, Act::Move(..))) {
        doc.canvas.touched = true;
    }
    doc.canvas.view = Some(view);
    doc.canvas.drag = drag;
    doc.canvas.status = status;
    for act in acts {
        match act {
            Act::Board(id) => {
                if doc.selected != Some(id) {
                    doc.select_board(id);
                }
                doc.canvas.status = None;
            }
            Act::Connector(id, add) => {
                doc.select_connector(id, add);
                doc.canvas.status = None;
            }
            Act::Connection(id) => {
                doc.select_connection(id);
                doc.canvas.status = None;
            }
            Act::Harness(id) => {
                doc.select_harness(id);
                doc.canvas.status = None;
            }
            Act::Clear => {
                doc.clear_selection();
                doc.canvas.status = None;
            }
            Act::Move(id, to) => {
                if let Err(e) = doc.move_block(id, to) {
                    out.push(DocReply::Message(e));
                }
            }
            Act::Drop(from, onto) => match doc.drop_port(from, onto) {
                Ok(_) => doc.canvas.status = None,
                Err(why) => doc.canvas.status = Some(why),
            },
            Act::Rename(id) => {
                // the designator is edited in its table row: the tables are shown when they were hidden
                if doc.view_mode == ViewMode::BlockView {
                    doc.set_view_mode(ViewMode::Both);
                }
                doc.select_board(id);
                doc.begin_rename(id);
            }
            Act::Placement(id) => {
                doc.select_board(id);
                out.push(DocReply::Menu(MenuCmd::Placement));
            }
            Act::RemoveBoard(id) => {
                doc.select_board(id);
                if let Err(e) = doc.request_remove_board(id) {
                    out.push(DocReply::Message(e));
                }
            }
            Act::ConnectHarness => out.push(DocReply::Message(
                doc.connect_with_harness().unwrap_or_else(|e| e),
            )),
            Act::RemoveHarness => {
                if let Err(e) = doc.remove_selected_harness() {
                    out.push(DocReply::Message(e));
                }
            }
            Act::ConnectSelected => {
                if let Err(e) = doc.connect_selected() {
                    out.push(DocReply::Message(e));
                }
            }
            Act::RemoveConnectors => {
                if let Err(e) = doc.remove_selected_connectors() {
                    out.push(DocReply::Message(e));
                }
            }
            Act::Disconnect => {
                if let Err(e) = doc.disconnect_selected() {
                    out.push(DocReply::Message(e));
                }
            }
            Act::Fit => doc.canvas.touched = false,
            Act::Reply(r) => out.push(r),
        }
    }
    // the sentence of a drag – or of the selected system net – is also shown where the user looks: in the view
    // itself (and in the status bar)
    if let Some(s) = doc.canvas.status.as_ref().or(doc.canvas.net_note.as_ref()) {
        // wrapped to the width of the view: a long sentence is read whole, not cut by the edge
        let galley = painter.layout(
            s.clone(),
            egui::FontId::proportional(13.0),
            text,
            (rect.width() - 16.0).max(40.0),
        );
        let at = rect.left_bottom() + egui::vec2(8.0, -6.0 - galley.size().y);
        painter.galley(at, galley, text);
    }
    out
}

impl crate::TracetiumApp {
    /// A command of a right-click menu / the empty-state button of the block view that the app carries out.
    pub(crate) fn assembly_canvas_command(&mut self, key: &str, cmd: MenuCmd) {
        match cmd {
            MenuCmd::AddBoard => self.open_add_board(key),
            MenuCmd::ImportConnectors => self.open_import_connectors(key),
            MenuCmd::ReloadBoards => self.assembly_reload(key),
            MenuCmd::ExportStep => {
                self.assembly_export_step(key);
            }
            MenuCmd::ExportBom => {
                self.assembly_export_bom(key);
            }
            MenuCmd::StepLive(on) => {
                if let Some(path) = self.assembly_docs.get(key).map(|d| d.path.clone()) {
                    self.set_step_live(&path, on);
                }
            }
            MenuCmd::Placement => self.assembly_show_placement(key),
            MenuCmd::PutOn => self.assembly_put_on(key),
            MenuCmd::BrowsePart => self.assembly_browse_part(key),
            MenuCmd::OpenBoard(id) => self.assembly_open_board(key, id),
            MenuCmd::ShowFinding(i) => {
                self.assembly_check_mark(key, i);
            }
        }
    }

    /// A click on a check mark of the block view: finding `i` of the last check of assembly `key` – the Messages
    /// panel comes to the front with the row of that finding selected and in sight, and the row of the assembly
    /// the finding is about is selected (what a double-click on that Messages row does). When Messages hold other
    /// lines by now, only the row of the assembly is selected and one Messages line says why.
    pub fn assembly_check_mark(&mut self, key: &str, i: usize) -> bool {
        let Some(f) = self
            .assembly_docs
            .get(key)
            .and_then(|d| d.last_check.as_ref())
            .and_then(|c| c.findings.get(i))
            .cloned()
        else {
            return false;
        };
        let want = crate::messages::Target::Assembly {
            key: key.to_string(),
            row: f.target.clone(),
        };
        let line = (0..self.messages.len()).find(|l| {
            self.message_target(*l) == Some(&want) && self.messages[*l].ends_with(&f.text)
        });
        self.show_panel(crate::Tab::Messages);
        if let Some(ctx) = self.egui_ctx.clone() {
            let mut st = crate::messages::state(&ctx);
            st.tab = crate::messages::PanelTab::Messages;
            st.filter = crate::messages::Filter::All;
            st.query.clear();
            st.reveal = true;
            crate::messages::set_state(&ctx, st);
        }
        match line {
            Some(line) => self.message_jump(line),
            None => {
                let shown = self.assembly_show_finding(key, &f.target);
                self.messages.push(
                    "The Messages rows of the last check were replaced – run Check Assembly again to list them"
                        .into(),
                );
                shown
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_y_is_negated_for_the_view() {
        assert_eq!(world([5, 7]), Point::new(5, -7));
        assert_eq!(world([0, Coord::MIN]), Point::new(0, Coord::MAX));
    }

    #[test]
    fn fit_never_blows_a_single_block_up() {
        let r = fit_rect(&av::BlockView::default());
        assert!(r.width() >= 4 * av::BLOCK_WIDTH, "{r:?}");
        assert!(r.height() >= 4 * av::MIN_HEIGHT, "{r:?}");
    }

    #[test]
    fn distance_from_a_segment() {
        let (a, b) = (Pos2::new(0.0, 0.0), Pos2::new(10.0, 0.0));
        assert_eq!(segment_distance(Pos2::new(5.0, 3.0), a, b), 3.0);
        assert_eq!(segment_distance(Pos2::new(-4.0, 0.0), a, b), 4.0);
        assert_eq!(segment_distance(Pos2::new(1.0, 1.0), a, a), 2f32.sqrt());
    }
}
