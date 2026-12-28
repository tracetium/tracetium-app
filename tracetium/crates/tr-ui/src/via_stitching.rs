//! Tools › Via Stitching (QUEUE Q-490): vias of one net in a grid wherever its copper lies on several layers.
//!
//! * Add Stitching Vias… opens a window with the net, the layers, the grid and the size. The vias that fit are counted
//!   and shown on the board as rings before anything is changed; the count runs on a thread of its own and starts again
//!   when an option or the board changes. Which vias fit is decided in [`plan`].
//! * Place puts them on the board as ONE undo step.
//! * Remove Stitching Vias takes a group away. How a file marks such a group is not known, so none is written: the
//!   groups live as long as the board is open, afterwards the vias are ordinary ones. The window says so.
//!
//! UNVERIFIED: where the grid of the reference tool starts, and which vias it leaves out.

pub mod plan;

use crate::project::footprint_key;
use crate::{measure, propfield, TracetiumApp};
use plan::{Options, Plan};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;
use tr_model::units::{file_len, mm};
use tr_model::{Board, Coord, NetId, ObjectId, Point, ViaId};

/// Title of the window.
pub const TITLE: &str = "Add Stitching Vias";
/// The other command.
pub const REMOVE: &str = "Remove Stitching Vias";
/// What becomes of a group.
pub const ORDINARY: &str =
    "The board file keeps no group: once the board is closed, they are ordinary vias.";

const NO_BOARD: &str = "Open a board first.";
const NO_COPPER: &str =
    "No net has copper areas on two layers. Pour its polygons first, or place fills or solid regions.";

/// Vias placed by one run. They are known by place, size and net: ids change when the board is saved.
#[derive(Debug, Clone, PartialEq)]
struct Group {
    doc: String,
    net: String,
    at: BTreeSet<(Coord, Coord)>,
    diameter: Coord,
    hole: Coord,
}

impl Group {
    /// The vias of the group that are still as they were placed; locked ones do not count.
    fn vias(&self, b: &Board) -> Vec<ObjectId> {
        let mine = |v: &&tr_model::Via| {
            let net = v
                .net
                .and_then(|n| b.net(n))
                .is_some_and(|n| n.name == self.net);
            let size = (v.diameter, v.hole) == (self.diameter, self.hole);
            let at = (v.position.x, v.position.y);
            size && net && v.component.is_none() && !v.flags.locked && self.at.contains(&at)
        };
        b.vias().iter().filter(mine).map(|v| v.id.into()).collect()
    }
}

/// A count that is running.
struct Job {
    of: (Options, u64),
    stop: Arc<AtomicBool>,
    rx: Receiver<Result<Option<Plan>, String>>,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Job {
    fn start(board: &Board, options: &Options, revision: u64) -> Option<Job> {
        let (tx, rx) = std::sync::mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (b, o, s) = (board.clone(), options.clone(), stop.clone());
        let unit = tr_model::units::file_unit();
        let run = move || {
            tr_model::units::set_file_unit(unit); // each thread has its own
            let _ = tx.send(plan::plan(&b, &o, &s));
        };
        let name = "via-stitching".to_string();
        std::thread::Builder::new().name(name).spawn(run).ok()?;
        Some(Job {
            of: (options.clone(), revision),
            stop,
            rx,
        })
    }
}

/// The open window.
pub struct Window {
    pub doc: String,
    /// The nets to choose from: with copper areas on two layers at least.
    nets: Vec<(NetId, String, BTreeSet<u8>)>,
    /// Pours, fills and solid regions that were selected when the window opened.
    selected: Vec<ObjectId>,
    options: Options,
    job: Option<Job>,
    /// The last count and what it was for.
    found: Option<((Options, u64), Result<Plan, String>)>,
}

/// The window and the groups placed in this session.
#[derive(Default)]
pub struct Stitching {
    pub window: Option<Window>,
    groups: Vec<Group>,
}

impl Stitching {
    /// Forgets the groups of the board `doc`, or of all boards.
    pub(crate) fn forget(&mut self, doc: Option<&str>) {
        self.groups.retain(|g| doc.is_some_and(|d| g.doc != d));
    }
}

/// The nets a stitching via can join, by name.
fn nets_of(b: &Board) -> Vec<(NetId, String, BTreeSet<u8>)> {
    let all = plan::layers_by_net(b).into_iter();
    let mut out: Vec<_> = all
        .filter(|(_, layers)| layers.len() > 1)
        .filter_map(|(id, layers)| Some((id, b.net(id)?.name.clone(), layers)))
        .collect();
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

/// `1 via`, `2 vias`.
fn vias(n: usize) -> String {
    format!("{n} via{}", if n == 1 { "" } else { "s" })
}

/// How many vias fit and why the others do not.
fn count_text(p: &Plan) -> String {
    let fit = match p.at.len() {
        1 => "1 via fits.".to_string(),
        n => format!("{n} vias fit."),
    };
    if p.left() == 0 {
        let nowhere = "No via fits: the chosen copper lies nowhere over each other on all layers.";
        return if p.at.is_empty() {
            nowhere.to_string()
        } else {
            fit
        };
    }
    let why = p.left_out.iter().map(|(why, n)| format!("{n} {why}"));
    let why: Vec<String> = why.collect();
    format!("{fit} Left out: {}.", why.join(", "))
}

impl Window {
    fn new(doc: &str, b: &Board, selection: &[ObjectId]) -> Option<Window> {
        let nets = nets_of(b);
        let selected: Vec<ObjectId> = selection
            .iter()
            .copied()
            .filter(|id| plan::area_net(b, *id).is_some())
            .collect();
        let wanted = selected.first().and_then(|id| plan::area_net(b, *id));
        let most = nets.iter().max_by_key(|n| n.2.len()).map(|n| n.0)?;
        let net = wanted
            .filter(|w| nets.iter().any(|n| n.0 == *w))
            .unwrap_or(most);
        let layers = nets.iter().find(|n| n.0 == net)?.2.clone();
        let (d, h) = b.via_style(Some(net));
        let mut w = Window {
            doc: doc.to_string(),
            nets,
            selected,
            options: Options {
                net,
                layers,
                pitch: file_len(mm(2.5)),
                offset_rows: false,
                diameter: file_len(d.preferred),
                hole: file_len(h.preferred),
                inside: None,
            },
            job: None,
            found: None,
        };
        if wanted == Some(net) {
            w.only_selected(b, true);
        }
        Some(w)
    }

    /// The selected areas of the net that is chosen.
    fn areas(&self, b: &Board) -> Vec<ObjectId> {
        let mine = |id: &ObjectId| plan::area_net(b, *id) == Some(self.options.net);
        self.selected.iter().copied().filter(mine).collect()
    }

    fn only_selected(&mut self, b: &Board, on: bool) {
        let areas = self.areas(b);
        self.options.inside = (on && !areas.is_empty()).then_some(areas);
    }

    /// The count for the options as they are now, when it is ready; starts it when nobody has.
    fn count(&mut self, b: &Board, revision: u64) -> Option<&Result<Plan, String>> {
        let now = (self.options.clone(), revision);
        if let Some(job) = &self.job {
            match job.rx.try_recv() {
                Ok(done) => {
                    let of = job.of.clone();
                    self.found = done.transpose().map(|r| (of, r));
                    self.job = None;
                }
                Err(TryRecvError::Disconnected) => {
                    let why = "The vias could not be counted.".to_string();
                    self.found = Some((job.of.clone(), Err(why)));
                    self.job = None;
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if self.found.as_ref().is_some_and(|f| f.0 == now) {
            return self.found.as_ref().map(|f| &f.1);
        }
        if self.job.as_ref().is_none_or(|j| j.of != now) {
            self.job = Job::start(b, &self.options, revision);
        }
        None
    }

    /// The fields. The net and its layers, where, the grid, the size.
    fn form(&mut self, ui: &mut egui::Ui, b: &Board, mil: bool) {
        egui::Grid::new("via_stitching_form")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label("Net");
                self.net_field(ui, b);
                ui.end_row();
                ui.label("Layers");
                self.layer_field(ui, b);
                ui.end_row();
                ui.label("Area");
                let mut only = self.options.inside.is_some();
                let has = !self.areas(b).is_empty();
                let tick = ui
                    .add_enabled(has, egui::Checkbox::new(&mut only, "Selected copper only"))
                    .on_hover_text("Off: wherever the net has copper on all these layers.")
                    .on_disabled_hover_text(
                        "Select pours, fills or solid regions of the net before you open this window.",
                    );
                if tick.changed() {
                    self.only_selected(b, only);
                }
                ui.end_row();
                let o = &mut self.options;
                length(ui, "Grid", &mut o.pitch, mil);
                ui.label("Rows");
                ui.checkbox(&mut o.offset_rows, "Offset every second row")
                    .on_hover_text("Every second row starts half a grid step to the right.");
                ui.end_row();
                length(ui, "Diameter", &mut o.diameter, mil);
                length(ui, "Hole", &mut o.hole, mil);
            });
    }

    fn net_field(&mut self, ui: &mut egui::Ui, b: &Board) {
        let name = |id: NetId| b.net(id).map(|n| n.name.clone()).unwrap_or_default();
        let before = self.options.net;
        egui::ComboBox::from_id_salt("via_stitching_net")
            .selected_text(name(before))
            .show_ui(ui, |ui| {
                for (id, name, _) in &self.nets {
                    ui.selectable_value(&mut self.options.net, *id, name);
                }
            });
        if self.options.net != before {
            self.net_changed(b);
        }
    }

    /// Another net: its layers, its size of vias, its part of the selection.
    fn net_changed(&mut self, b: &Board) {
        let net = self.options.net;
        let layers = self.nets.iter().find(|n| n.0 == net);
        self.options.layers = layers.map(|n| n.2.clone()).unwrap_or_default();
        let (d, h) = b.via_style(Some(net));
        self.options.diameter = file_len(d.preferred);
        self.options.hole = file_len(h.preferred);
        self.only_selected(b, self.options.inside.is_some());
    }

    fn layer_field(&mut self, ui: &mut egui::Ui, b: &Board) {
        let own = self.nets.iter().find(|n| n.0 == self.options.net);
        let Some((_, _, own)) = own else { return };
        ui.vertical(|ui| {
            for l in own {
                let mut on = self.options.layers.contains(l);
                let name = b.stackup().layer_name(tr_model::Layer::Copper(*l));
                let tick = ui.checkbox(&mut on, name).on_hover_text(
                    "On: a via is placed only where the net has copper on this layer, too.",
                );
                if tick.changed() {
                    match on {
                        true => self.options.layers.insert(*l),
                        false => self.options.layers.remove(l),
                    };
                }
            }
        });
    }
}

/// One row with a length above 0.
fn length(ui: &mut egui::Ui, label: &str, value: &mut Coord, mil: bool) {
    ui.label(label);
    let unit = if mil {
        tr_model::units::UNITS_PER_MIL
    } else {
        tr_model::units::UNITS_PER_MM
    };
    let read = |t: &str| {
        let v = propfield::length_reason(t, unit).map(file_len)?;
        propfield::len_check(
            |v| v > 0 && v <= mm(100.0),
            "must be above 0 and at most 100mm",
        )(v)
    };
    let shown = measure::one(*value, mil);
    let field = (label, Some(TITLE));
    if let Some(v) = propfield::prop_value_of(ui, ("via_stitching", label), &shown, field, read) {
        *value = v;
    }
    ui.end_row();
}

/// The rings on the board.
struct Rings {
    doc: String,
    at: Vec<Point>,
    diameter: Coord,
    hole: Coord,
}

type Preview = Arc<Rings>;

fn preview(ctx: &egui::Context, doc: &str) -> Option<Preview> {
    let p = ctx.data(|d| d.get_temp::<Preview>(egui::Id::new(TITLE)));
    p.filter(|p| p.doc == doc)
}

fn set_preview(ctx: &egui::Context, p: Option<Rings>) {
    let id = egui::Id::new(TITLE);
    ctx.data_mut(|d| match p {
        Some(p) => {
            d.insert_temp(id, Arc::new(p));
        }
        None => d.remove::<Preview>(id),
    });
}

/// The vias the open window would place on `doc`, as drawn in the last frame.
pub fn previewed(ctx: &egui::Context, doc: &str) -> usize {
    preview(ctx, doc).map_or(0, |p| p.at.len())
}

/// Draws the preview over the canvas of board `doc`.
pub(crate) fn paint(ui: &egui::Ui, painter: &egui::Painter, view: &tr_render::View, doc: &str) {
    let Some(p) = preview(ui.ctx(), doc) else {
        return;
    };
    let line = egui::Stroke::new(1.5, egui::Color32::WHITE);
    let size = |d: Coord| (d as f64 / 2.0 * view.scale) as f32;
    for at in &p.at {
        let c = view.to_screen(*at);
        if view.screen.expand(size(p.diameter)).contains(c) {
            painter.circle_stroke(c, size(p.diameter).max(1.5), line);
            painter.circle_stroke(c, size(p.hole), line);
        }
    }
}

impl TracetiumApp {
    /// The board in front, or why the commands do not work here.
    fn stitch_front(&self) -> Result<(String, &crate::project::LoadedBoard), &'static str> {
        let doc = self.active_doc.as_ref().ok_or(NO_BOARD)?;
        let p = self.project.as_ref().ok_or(NO_BOARD)?;
        let Some(Ok(lb)) = p.boards.get(doc) else {
            return Err(NO_BOARD);
        };
        if footprint_key(doc).is_some() {
            return Err("A footprint has no poured copper to stitch.");
        }
        Ok((doc.clone(), lb))
    }

    fn stitch_refused(&self) -> Option<&'static str> {
        let (_, lb) = match self.stitch_front() {
            Ok(front) => front,
            Err(why) => return Some(why),
        };
        let nets = plan::layers_by_net(lb.board());
        nets.values().all(|l| l.len() < 2).then_some(NO_COPPER)
    }

    /// The group Remove would take away: that of a selected via, else the only one there is.
    fn stitch_group(&self) -> Result<(String, Vec<ObjectId>, String), &'static str> {
        let (doc, lb) = self.stitch_front()?;
        let b = lb.board();
        let groups = self.stitching.groups.iter().filter(|g| g.doc == doc);
        let mut groups: Vec<(&Group, Vec<ObjectId>)> = groups
            .map(|g| (g, g.vias(b)))
            .filter(|(_, v)| !v.is_empty())
            .collect();
        if groups.is_empty() {
            return Err("No stitching vias were added since the board was opened.");
        }
        let selection = self
            .project
            .as_ref()
            .and_then(|p| p.board_selection.get(&doc));
        let picked = |(_, v): &(&Group, Vec<ObjectId>)| {
            selection.is_some_and(|s| s.iter().any(|id| v.contains(id)))
        };
        let at = match groups.iter().position(picked) {
            Some(i) => i,
            None if groups.len() == 1 => 0,
            None => return Err("There are several groups. Select a via of the one to remove."),
        };
        let (g, v) = groups.swap_remove(at);
        Ok((doc, v, g.net.clone()))
    }

    /// Tools › Via Stitching.
    pub(crate) fn stitching_menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Via Stitching", |ui| {
            let mut item = |label: &str, refused: Option<&str>, hint: &str| {
                let r = ui
                    .add_enabled(refused.is_none(), egui::Button::new(label))
                    .on_hover_text(hint)
                    .on_disabled_hover_text(refused.unwrap_or_default());
                if r.clicked() {
                    ui.close();
                }
                r.clicked()
            };
            let hint = "Vias of one net in a grid, wherever its copper lies on several layers.";
            if item("Add Stitching Vias…", self.stitch_refused(), hint) {
                self.open_stitching();
            }
            let hint =
                "The vias of one run of Add Stitching Vias: of the one you selected a via of.";
            if item(REMOVE, self.stitch_group().err(), hint) {
                self.remove_stitching();
            }
        });
    }

    /// Opens the window for the board in front.
    pub(crate) fn open_stitching(&mut self) {
        let window = self.stitch_front().map(|(doc, lb)| {
            let selected = self.project.as_ref().map(|p| p.board_selection.get(&doc));
            let selected = selected.flatten().cloned().unwrap_or_default();
            Window::new(&doc, lb.board(), &selected)
        });
        match window {
            Ok(Some(w)) => self.stitching.window = Some(w),
            Ok(None) => self.messages.push(format!("{TITLE}: {NO_COPPER}")),
            Err(why) => self.messages.push(format!("{TITLE}: {why}")),
        }
    }

    /// Takes the group away as one undo step.
    pub(crate) fn remove_stitching(&mut self) {
        let (doc, ids, net) = match self.stitch_group() {
            Ok(group) => group,
            Err(why) => return self.messages.push(format!("{REMOVE}: {why}")),
        };
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let Some(ed) = p.board_editor(&doc) else {
            return;
        };
        if ed.dragging() {
            return;
        }
        let n = ed.delete(&ids, REMOVE);
        if let Some(s) = p.board_selection.get_mut(&doc) {
            s.retain(|id| !ids.contains(id));
        }
        let text = format!("{REMOVE}: {} of {net} removed", vias(n));
        self.messages.push(text);
    }

    fn place_stitching(&mut self, w: &Window, at: &[Point]) {
        let editor = self.project.as_mut().and_then(|p| p.board_editor(&w.doc));
        let Some(ed) = editor.filter(|ed| !ed.dragging()) else {
            return;
        };
        let o = &w.options;
        let net = ed.board.net(o.net).map(|n| n.name.clone());
        let placed: Vec<ViaId> = ed.edit_with(TITLE, |b| plan::add(b, o, at));
        let net = net.unwrap_or_default();
        let n = vias(placed.len());
        let text = format!("{TITLE}: {n} of {net} placed. {ORDINARY}");
        self.messages.push(text);
        self.stitching.groups.push(Group {
            doc: w.doc.clone(),
            net,
            at: at.iter().map(|p| (p.x, p.y)).collect(),
            diameter: o.diameter,
            hole: o.hole,
        });
    }

    /// The window. It stays while another document is in front, and counts only for its own board.
    pub(crate) fn stitching_window(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let Some(mut w) = self.stitching.window.take() else {
            return set_preview(&ctx, None);
        };
        let boards = self.project.as_ref().map(|p| p.boards.get(&w.doc));
        let Some(Some(Ok(lb))) = boards else {
            return set_preview(&ctx, None);
        };
        let (mut open, mut place, mut close) = (true, false, false);
        let mil = crate::board_units_mil(&ctx);
        let (b, revision) = (lb.board(), lb.ed.revision);
        let mut shown = None;
        let dlg = crate::dialog_window(&ctx, TITLE)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(&ctx, |ui| {
                ui.set_max_width(360.0);
                w.form(ui, b, mil);
                ui.separator();
                let (text, fits) = match w.count(b, revision) {
                    None => {
                        ctx.request_repaint_after(std::time::Duration::from_millis(50));
                        ("Counting the vias that fit…".to_string(), 0)
                    }
                    Some(Err(why)) => (why.clone(), 0),
                    Some(Ok(p)) => {
                        shown = Some(p.at.clone());
                        (count_text(p), p.at.len())
                    }
                };
                ui.label(text);
                ui.weak(ORDINARY);
                ui.horizontal(|ui| {
                    let label = match fits {
                        0 => "Place Vias".to_string(),
                        n => format!("Place {}", vias(n).replace("via", "Via")),
                    };
                    place = ui
                        .add_enabled(fits > 0, egui::Button::new(label))
                        .on_hover_text("One undo step.")
                        .on_disabled_hover_text("No via to place, see above.")
                        .clicked();
                    close = ui.button("Close").clicked();
                });
            });
        crate::esc_closes(&ctx, &dlg, &mut open);
        let keep = open && !close && !place;
        let rings = shown.as_ref().filter(|_| keep).map(|at| Rings {
            doc: w.doc.clone(),
            at: at.clone(),
            diameter: w.options.diameter,
            hole: w.options.hole,
        });
        set_preview(&ctx, rings);
        if place {
            self.place_stitching(&w, &shown.unwrap_or_default());
        } else if keep {
            self.stitching.window = Some(w);
        }
    }
}
