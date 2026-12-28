//! Route › Fanout (QUEUE Q-507): a short track and a via for every SMD pad with a net of the selected components.
//!
//! The window plans the stubs on a thread of its own ([`tr_fanout::fanout`]), shows them on the board, and lists the
//! pads that have no place with the reason. Nothing changes before the button is pressed; then it is ONE undo step,
//! together with the pours the new copper goes through (Tools › PCB Preferences › Repour Polygons After Modification).

use crate::{measure, propfield, TracetiumApp};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use tr_check::fit::Fit;
use tr_fanout::fanout::{apply, plan, Direction, Options, Plan, Sizes, Stub};
use tr_model::units::{file_unit, mm, Rect};
use tr_model::{Board, ComponentId, ObjectId, Point, RuleType};

/// The menu item.
pub const ITEM: &str = "Fanout…";
/// What the menu item does.
pub const HINT: &str = "A short track and a via for every SMD pad of the selected components.";

/// Why the selection `sel` of the board `b` cannot be fanned out.
pub(crate) fn refused(b: &tr_model::Board, sel: &[ObjectId]) -> Option<&'static str> {
    let parts = super::components(b, sel);
    if parts.is_empty() {
        return Some("Select a component first.");
    }
    let smd = |p: &tr_model::Pad| p.is_smd() && p.component.is_some_and(|c| parts.contains(&c));
    (!b.pads().iter().any(smd)).then_some("The selected components have no SMD pads.")
}
/// Title of the window, name of the undo step and head of the Messages lines.
pub const TITLE: &str = "Fanout";
/// Pads without a place that get a Messages row of their own.
const ROWS: usize = 50;

/// What a plan is for: the options and the revision of the board.
type For = (Options, u64);

/// A plan that is being made.
struct Job {
    of: For,
    stop: Arc<AtomicBool>,
    rx: Receiver<Plan>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Job {
    fn start(b: &Board, parts: &[ComponentId], of: For) -> Option<Job> {
        let (tx, rx) = std::sync::mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (b, parts, o, s) = (b.clone(), parts.to_vec(), of.0, stop.clone());
        std::thread::Builder::new()
            .name("fanout".into())
            .spawn(move || {
                let _ = tx.send(plan(&b, &parts, &o, &s));
            })
            .ok()?;
        Some(Job { of, stop, rx })
    }
}

/// The open window.
pub struct Window {
    pub doc: String,
    parts: Vec<ComponentId>,
    options: Options,
    job: Option<Job>,
    found: Option<(For, Result<Plan, &'static str>)>,
}

impl Window {
    /// The plan for the options as they are now, when it is ready; starts it when nobody has.
    fn plan(&mut self, b: &Board, revision: u64) -> Option<&Result<Plan, &'static str>> {
        const FAILED: &str = "The fanout could not be planned.";
        let now = (self.options, revision);
        if let Some(job) = &self.job {
            match job.rx.try_recv() {
                Ok(p) => {
                    self.found = (!p.stopped).then_some((job.of, Ok(p)));
                    self.job = None;
                }
                Err(TryRecvError::Disconnected) => {
                    self.found = Some((job.of, Err(FAILED)));
                    self.job = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if self.found.as_ref().is_some_and(|f| f.0 == now) {
            return self.found.as_ref().map(|f| &f.1);
        }
        if self.job.as_ref().is_none_or(|j| j.of != now) {
            self.job = Job::start(b, &self.parts, now);
        }
        None
    }

    fn form(&mut self, ui: &mut egui::Ui, mil: bool) {
        let o = &mut self.options;
        egui::Grid::new("fanout_form")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label("Direction");
                ui.horizontal(|ui| {
                    for (d, label, hint) in [
                        (Direction::Out, "Out", "Away from the middle of the component."),
                        (Direction::In, "In", "Towards the middle of the component."),
                        (
                            Direction::Alternate,
                            "Alternate",
                            "One pad out, the next one in. Gives the vias of a narrow row more room.",
                        ),
                    ] {
                        ui.radio_value(&mut o.direction, d, label).on_hover_text(hint);
                    }
                });
                ui.end_row();
                ui.label("Sizes");
                ui.horizontal(|ui| {
                    for (s, label) in [
                        (Sizes::Preferred, "Preferred"),
                        (Sizes::Minimum, "Minimum"),
                    ] {
                        ui.radio_value(&mut o.sizes, s, label).on_hover_text(
                            "Track width and via size from the rules Width and Routing Via Style of each net.",
                        );
                    }
                });
                ui.end_row();
                ui.label("Longest stub").on_hover_text(
                    "From the edge of the pad to the middle of the via. The balls of a grid always go to the middle between four balls.",
                );
                let unit = if mil {
                    tr_model::units::UNITS_PER_MIL
                } else {
                    tr_model::units::UNITS_PER_MM
                };
                let read = |t: &str| {
                    let v = propfield::length_reason(t, unit)?;
                    propfield::len_check(
                        |v| v > 0 && v <= mm(20.0),
                        "must be above 0 and at most 20mm",
                    )(v)
                };
                let shown = measure::one(o.max_length, mil);
                let field = ("Longest stub", Some(TITLE));
                if let Some(v) =
                    propfield::prop_value_of(ui, ("fanout", "length"), &shown, field, read)
                {
                    o.max_length = v;
                }
                ui.end_row();
            });
    }
}

/// `1 pad`, `2 pads`.
fn pads(n: usize) -> String {
    format!("{n} pad{}", if n == 1 { "" } else { "s" })
}

/// The counts of a plan in words.
fn summary(p: &Plan) -> String {
    let mut s = match p.stubs.len() {
        0 => "No pad gets a via.".to_string(),
        1 => "1 pad gets a via.".to_string(),
        n => format!("{n} pads get a via."),
    };
    if p.routed > 0 {
        s += &format!(" {} already routed.", pads(p.routed));
    }
    if p.no_net > 0 {
        s += &format!(" {} without a net.", pads(p.no_net));
    }
    s
}

/// What the canvas shows while the window is open.
struct Shown {
    doc: String,
    stubs: Vec<Stub>,
    no_place: Vec<Point>,
}

fn shown(ctx: &egui::Context, doc: &str) -> Option<Arc<Shown>> {
    let p = ctx.data(|d| d.get_temp::<Arc<Shown>>(egui::Id::new(TITLE)));
    p.filter(|p| p.doc == doc)
}

fn show(ctx: &egui::Context, p: Option<Shown>) {
    let id = egui::Id::new(TITLE);
    ctx.data_mut(|d| match p {
        Some(p) => {
            d.insert_temp(id, Arc::new(p));
        }
        None => d.remove::<Arc<Shown>>(id),
    });
}

/// How many stubs and pads without a place the canvas of board `doc` shows, as drawn in the last frame.
pub fn previewed(ctx: &egui::Context, doc: &str) -> (usize, usize) {
    shown(ctx, doc).map_or((0, 0), |p| (p.stubs.len(), p.no_place.len()))
}

/// Draws the preview over the canvas of board `doc`: stubs with their vias, a cross on every pad without a place.
pub(crate) fn paint(ui: &egui::Ui, painter: &egui::Painter, view: &tr_render::View, doc: &str) {
    let Some(p) = shown(ui.ctx(), doc) else {
        return;
    };
    let line = egui::Stroke::new(1.5, egui::Color32::WHITE);
    let size = |d: tr_model::Coord| (d as f64 / 2.0 * view.scale) as f32;
    for s in &p.stubs {
        let pts: Vec<egui::Pos2> = s.path.iter().map(|q| view.to_screen(*q)).collect();
        if !view
            .screen
            .expand(size(s.diameter))
            .intersects(egui::Rect::from_points(&pts))
        {
            continue;
        }
        let c = view.to_screen(s.via);
        painter.add(egui::Shape::line(pts, line));
        painter.circle_stroke(c, size(s.diameter).max(1.5), line);
        painter.circle_stroke(c, size(s.hole), line);
    }
    for q in &p.no_place {
        let c = view.to_screen(*q);
        if view.screen.contains(c) {
            for d in [egui::vec2(5.0, 5.0), egui::vec2(5.0, -5.0)] {
                painter.line_segment([c - d, c + d], line);
            }
        }
    }
}

impl TracetiumApp {
    pub(crate) fn fanout_refused(&self) -> Option<&'static str> {
        let (doc, lb) = match self.route_front() {
            Ok(x) => x,
            Err(why) => return Some(why),
        };
        refused(lb.board(), self.route_selection(&doc))
    }

    /// Opens the window for the selected components of the board in front.
    pub fn open_fanout(&mut self) {
        if let Some(why) = self.fanout_refused() {
            return self.messages.push(format!("{TITLE}: {why}"));
        }
        let Ok((doc, lb)) = self.route_front() else {
            return;
        };
        let parts = super::components(lb.board(), self.route_selection(&doc));
        self.fanout = Some(Window {
            doc,
            parts: parts.into_iter().collect(),
            options: Options {
                file_unit: file_unit(),
                ..Options::default()
            },
            job: None,
            found: None,
        });
    }

    /// The window. It stays while another document is in front and plans only for its own board.
    pub(crate) fn fanout_window(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let Some(mut w) = self.fanout.take() else {
            return show(&ctx, None);
        };
        let board = self.project.as_ref().and_then(|p| p.boards.get(&w.doc));
        let Some(Ok(lb)) = board else {
            return show(&ctx, None);
        };
        let (b, revision) = (lb.board(), lb.ed.revision);
        w.parts.retain(|c| b.component(*c).is_some());
        if w.parts.is_empty() {
            return show(&ctx, None);
        }
        let names: Vec<&str> = w
            .parts
            .iter()
            .filter_map(|c| b.component(*c))
            .map(|c| c.designator.as_str())
            .collect();
        let names = match names.len() {
            n if n > 8 => format!("{} and {} more", names[..8].join(", "), n - 8),
            _ => names.join(", "),
        };
        let mil = crate::board_units_mil(&ctx);
        let (mut open, mut go, mut close) = (true, false, false);
        let mut ready: Option<Plan> = None;
        let dlg = crate::dialog_window(&ctx, TITLE)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(&ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(format!("Components: {names}"));
                w.form(ui, mil);
                ui.separator();
                match w.plan(b, revision) {
                    None => {
                        ctx.request_repaint_after(std::time::Duration::from_millis(50));
                        ui.label("Looking for places…");
                    }
                    Some(Err(why)) => {
                        ui.label(*why);
                    }
                    Some(Ok(p)) => {
                        ui.label(summary(p));
                        no_place_list(ui, p);
                        ready = Some(p.clone());
                    }
                }
                if !no_antennae_rule(b) {
                    ui.weak("Net Antennae lists the new stubs until they are routed.");
                }
                let n = ready.as_ref().map_or(0, |p| p.stubs.len());
                ui.horizontal(|ui| {
                    let label = match n {
                        0 => "Fan Out".to_string(),
                        1 => "Fan Out 1 Pad".to_string(),
                        n => format!("Fan Out {n} Pads"),
                    };
                    go = ui
                        .add_enabled(n > 0, egui::Button::new(label))
                        .on_hover_text("One undo step.")
                        .on_disabled_hover_text("No pad to fan out, see above.")
                        .clicked();
                    close = ui.button("Close").clicked();
                });
            });
        crate::esc_closes(&ctx, &dlg, &mut open);
        let keep = open && !close && !go;
        let marks = ready.as_ref().filter(|_| keep).map(|p| Shown {
            doc: w.doc.clone(),
            stubs: p.stubs.clone(),
            no_place: p
                .no_place
                .iter()
                .filter_map(|n| Some(b.pad(n.pad)?.position))
                .collect(),
        });
        show(&ctx, marks);
        match ready {
            Some(p) if go => self.place_fanout(&w.doc, &p),
            _ if keep => self.fanout = Some(w),
            _ => {}
        }
    }

    /// Puts the plan on the board as one undo step, with the pours it goes through.
    fn place_fanout(&mut self, doc: &str, p: &Plan) {
        let repour = !self.board_defaults.no_auto_repour;
        let board = self.project.as_mut().and_then(|x| x.boards.get_mut(doc));
        let Some(Ok(lb)) = board else { return };
        if lb.ed.dragging() {
            return;
        }
        let (new, pours) = lb.ed.edit_with(TITLE, |b| {
            let new = apply(b, &p.stubs);
            let hit = Fit::pours_hit(b.board(), &new);
            if repour {
                let set = crate::pour_edit::repour_set(b.board(), &hit, Rect::EMPTY);
                crate::pour_edit::repour_in(b, &set);
            }
            (new, hit)
        });
        let mut text = format!("{TITLE}: {} fanned out", pads(p.stubs.len()));
        if !pours.is_empty() {
            let n = pours.len();
            let polygons = format!("{n} polygon{}", if n == 1 { "" } else { "s" });
            if repour {
                text += &format!(", {polygons} poured again");
            } else {
                text += &format!(
                    "; {polygons} to pour again (Tools › Polygon Pours › Repour Modified)"
                );
                lb.modified_pours.extend(pours);
            }
        }
        if !p.no_place.is_empty() {
            text += &format!("; {} without a place", pads(p.no_place.len()));
        }
        let mut lines = vec![super::row(doc, lb.board(), text, &new)];
        for n in p.no_place.iter().take(ROWS) {
            let text = format!("{TITLE}: {}: {}", n.name, n.reason);
            lines.push(super::row(doc, lb.board(), text, &[ObjectId::from(n.pad)]));
        }
        if p.no_place.len() > ROWS {
            let more = p.no_place.len() - ROWS;
            lines.push(crate::messages::Message {
                text: format!("{TITLE}: and {more} more pads without a place"),
                target: None,
            });
        }
        for l in lines {
            self.push_message_at(l);
        }
    }
}

/// The board has no Net Antennae rule that is on.
fn no_antennae_rule(b: &Board) -> bool {
    !b.rules_of_type(&RuleType::NetAntennae)
        .iter()
        .any(|r| r.enabled)
}

/// The pads that have no place, with the reasons.
fn no_place_list(ui: &mut egui::Ui, p: &Plan) {
    if p.no_place.is_empty() {
        return;
    }
    let head = match p.no_place.len() {
        1 => "1 pad has no place:".to_string(),
        n => format!("{n} pads have no place:"),
    };
    ui.colored_label(ui.visuals().warn_fg_color, head);
    let height = ui.text_style_height(&egui::TextStyle::Body);
    egui::ScrollArea::vertical()
        .id_salt("fanout_no_place")
        .max_height(150.0)
        .auto_shrink([false, true])
        .show_rows(ui, height, p.no_place.len(), |ui, rows| {
            for n in &p.no_place[rows] {
                let text = format!("{}: {}", n.name, n.reason);
                ui.add(egui::Label::new(&text).truncate())
                    .on_hover_text(text);
            }
        });
}
