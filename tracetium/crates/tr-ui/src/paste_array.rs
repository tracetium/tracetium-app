//! Edit › Paste Special… › Paste Array… on a board or a footprint (QUEUE Q-506): the window with the numbers, the preview
//! of every copy under the pointer, and the click that places them all as one undo step. The places and the names come
//! from [`tr_edit::PasteArray`]; the preview is drawn from the same calculation.
//!
//! As the reference tool does (measured in 26.10.1): a line takes one click, the first copy goes there; a circle takes
//! its centre first and then the first copy. OUR choices: the centre can also come from the window, and the pad increment
//! starts at the span of the copied pad numbers, so a copied pair 1, 2 goes on with 3, 4.
use crate::{project::LoadedBoard, propfield, Action, BoardPasteReq, TracetiumApp};
use std::sync::Arc;
use tr_edit::{BoardClip, BoardEditor, PasteArray, PasteOptions, Spread};
use tr_model::units::{mm, Point};
use tr_model::{Board, BoardBuilder, Layer, ObjectId};

const NAME: &str = "Paste Array";
/// The most copies of one array.
const MOST: u32 = 1000;
/// The most objects one array may add.
const MOST_OBJECTS: usize = 50_000;
/// The preview draws at most about this many objects; a larger array shows its first copies.
const PREVIEW_OBJECTS: usize = 4_000;
/// No copy may stand further from the origin than this: a board file has no room for it.
const REACH: i64 = 2000 * tr_model::units::UNITS_PER_MM;

/// The Paste Array window: the document it is open for, and the fields it keeps for the next time.
#[derive(Clone, Debug)]
pub struct Setup {
    pub doc: Option<String>,
    /// The document an array waits on for its click; a closed document or project takes the array with it.
    pub placing: Option<String>,
    count: String,
    circle: bool,
    x: String,
    y: String,
    angle: String,
    turn: bool,
    typed_center: bool,
    center_x: String,
    center_y: String,
    designator_step: String,
    pad_step: String,
    /// Give the first field the keyboard (once).
    focus: bool,
    /// The line about names, and what it was worked out for.
    names: Option<(NamesFor, String)>,
}

/// Count, designator step, pad step, revision of the board.
type NamesFor = (u32, u32, u32, u64);

impl Default for Setup {
    fn default() -> Self {
        let text = |s: &str| s.to_string();
        Setup {
            doc: None,
            placing: None,
            count: text("5"),
            circle: false,
            x: text("2.54mm"),
            y: text("0mm"),
            angle: text("45"),
            turn: true,
            typed_center: false,
            center_x: text("0mm"),
            center_y: text("0mm"),
            designator_step: text("1"),
            pad_step: text("1"),
            focus: false,
            names: None,
        }
    }
}

/// What the window asks for; the centre of a circle may still be missing.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Plan {
    array: PasteArray,
    center: Option<Point>,
}

/// An array on its way onto the board of one document.
#[derive(Clone)]
struct Placing {
    doc: String,
    clip: Arc<BoardClip>,
    plan: Plan,
    opts: BoardPasteReq,
    /// Designators and pad names in the order the copies are made.
    labels: Arc<Vec<String>>,
    /// What was drawn last, and for which pointer position.
    drawn: Option<(Point, Arc<Preview>)>,
}

/// The outlines of the copies in board coordinates, and the names next to them.
#[derive(Default)]
struct Preview {
    lines: Vec<Vec<Point>>,
    names: Vec<(Point, String)>,
}

fn placing_id() -> egui::Id {
    egui::Id::new("paste_array_placing")
}

fn waiting(ctx: &egui::Context, doc: &str) -> Option<Placing> {
    ctx.data(|d| d.get_temp::<Placing>(placing_id()))
        .filter(|p| p.doc == doc)
}

/// Is an array waiting for its click on `doc`? The click is then not a selection.
pub(crate) fn placing(ctx: &egui::Context, doc: &str) -> bool {
    waiting(ctx, doc).is_some()
}

/// How many objects one copy of `clip` adds.
fn objects_of(clip: &BoardClip) -> usize {
    let parts: usize = clip.components.iter().map(|c| c.parts.len()).sum();
    clip.len() + clip.dimensions.len() + parts
}

/// The pad increment to start with: the span of the copied pad numbers, 1 without any.
fn span_of_pads(clip: &BoardClip) -> u64 {
    let number = |s: &str| -> Option<u64> {
        let digits = s.bytes().rev().take_while(|c| c.is_ascii_digit()).count();
        s[s.len() - digits..].parse().ok()
    };
    let numbers = || clip.pads.iter().filter_map(|(p, _)| number(&p.name));
    match (numbers().min(), numbers().max()) {
        (Some(low), Some(high)) => (high - low).saturating_add(1).min(u64::from(MOST)),
        _ => 1,
    }
}

fn whole(text: &str, low: u32, high: u32) -> Result<u32, String> {
    let n = text.trim().parse::<u32>().ok();
    n.filter(|n| (low..=high).contains(n))
        .ok_or_else(|| format!("must be a whole number from {low} to {high}"))
}

fn degrees(text: &str) -> Result<f64, String> {
    let t = text.trim().trim_end_matches('°').replace(',', ".");
    let v = t.trim().parse::<f64>().ok();
    v.filter(|v| v.is_finite() && v.abs() <= 360.0)
        .ok_or_else(|| "must be a number from -360 to 360".into())
}

impl Setup {
    /// What the fields say, or the first field that says nothing usable. `origin` is where the shown coordinates start.
    fn plan(&self, origin: Point) -> Result<Plan, String> {
        let field = |name: &str| {
            let name = name.to_string();
            move |e: String| format!("{name}: {e}")
        };
        let length = |name: &str, text: &str| {
            propfield::board_length_reason(text)
                .and_then(propfield::len_check(
                    |v| v.abs() <= REACH,
                    "must be at most 2000mm",
                ))
                .map_err(field(name))
        };
        let count = whole(&self.count, 1, MOST).map_err(field("Number of copies"))?;
        let (spread, center) = if self.circle {
            let step_deg = degrees(&self.angle).map_err(field("Angle between copies"))?;
            let center = if self.typed_center {
                let x = length("Center X", &self.center_x)?;
                let y = length("Center Y", &self.center_y)?;
                Some(Point::new(x + origin.x, y + origin.y))
            } else {
                None
            };
            let spread = Spread::Circle {
                center: center.unwrap_or_default(),
                step_deg,
                turn: self.turn,
            };
            if step_deg == 0.0 && count > 1 {
                return Err("Angle between copies: 0 puts all copies in one place".into());
            }
            (spread, center)
        } else {
            let step = Point::new(length("Step X", &self.x)?, length("Step Y", &self.y)?);
            if step == Point::ORIGIN && count > 1 {
                return Err("Step X and Step Y: 0 puts all copies in one place".into());
            }
            (Spread::Line { step }, None)
        };
        Ok(Plan {
            array: PasteArray {
                count,
                spread,
                designator_step: whole(&self.designator_step, 1, MOST)
                    .map_err(field("Designator increment"))?,
                pad_step: whole(&self.pad_step, 0, MOST).map_err(field("Pad number increment"))?,
            },
            center,
        })
    }
}

/// `names` as one short text: all of them, or the first three and the last.
fn short(names: &[String]) -> String {
    match names {
        [first @ .., last] if first.len() > 4 => format!("{} … {last}", first[..3].join(", ")),
        _ => names.join(", "),
    }
}

/// The names the copies get, in the order the copies are made: (designators, pad names).
fn names_of(
    plan: &Plan,
    board: &Board,
    clip: &BoardClip,
    duplicate: bool,
) -> (Vec<String>, Vec<String>) {
    let mut all = (Vec::new(), Vec::new());
    for (parts, pads) in plan.array.names(board, clip, duplicate) {
        all.0.extend(parts);
        all.1.extend(pads);
    }
    all
}

/// The line under the fields: which designators and pad numbers the copies get.
fn names_line(plan: &Plan, board: &Board, clip: &BoardClip, duplicate: bool) -> String {
    let (parts, pads) = names_of(plan, board, clip, duplicate);
    let mut out = Vec::new();
    if !parts.is_empty() {
        out.push(format!("Designators: {}", short(&parts)));
    }
    if !pads.is_empty() {
        out.push(format!("Pad numbers: {}", short(&pads)));
    }
    let mut unique: Vec<&String> = pads.iter().collect();
    unique.sort_unstable();
    unique.dedup();
    if unique.len() < pads.len() && plan.array.pad_step > 0 {
        out.push("Some pad numbers repeat – a larger pad number increment keeps them apart".into());
    }
    out.join("\n")
}

fn field(ui: &mut egui::Ui, name: &str, text: &mut String, focus: bool, enter: &mut bool) {
    let label = ui.label(name);
    let id = egui::Id::new(("tr_paste_array", name));
    let r = egui::TextEdit::singleline(text)
        .id(id)
        .desired_width(90.0)
        .show(ui);
    let f = r.response.response.labelled_by(label.id);
    if focus {
        f.request_focus();
    }
    if f.gained_focus() || focus {
        let all = egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            egui::text::CCursor::new(text.chars().count()),
        );
        let mut state = r.state;
        state.cursor.set_char_range(Some(all));
        state.store(ui.ctx(), id);
    }
    *enter |= f.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
}

/// What of the clipboard the window needs to know.
#[derive(Clone, Copy)]
struct Holds {
    /// Components whose designators count on (not with Duplicate designator).
    parts: bool,
    keeps_designators: bool,
    pads: bool,
    dimensions: bool,
}

impl Setup {
    /// The fields of the window; Enter in one of them sets `enter`.
    fn fields(&mut self, ui: &mut egui::Ui, holds: Holds, enter: &mut bool) {
        let focus = std::mem::take(&mut self.focus);
        egui::Grid::new("tr_paste_array_count")
            .num_columns(2)
            .show(ui, |ui| {
                field(ui, "Number of copies", &mut self.count, focus, enter);
                ui.end_row();
            });
        ui.horizontal(|ui| {
            ui.radio_value(&mut self.circle, false, "In a line");
            ui.radio_value(&mut self.circle, true, "In a circle");
        });
        egui::Grid::new("tr_paste_array_place")
            .num_columns(2)
            .show(ui, |ui| {
                if !self.circle {
                    field(ui, "Step X", &mut self.x, false, enter);
                    ui.end_row();
                    field(ui, "Step Y", &mut self.y, false, enter);
                    ui.end_row();
                    return;
                }
                field(ui, "Angle between copies", &mut self.angle, false, enter);
                let count = whole(&self.count, 1, MOST);
                if ui
                    .add_enabled(count.is_ok(), egui::Button::new("Full circle"))
                    .on_hover_text("360° shared out evenly between the copies")
                    .on_disabled_hover_text("Type the number of copies first")
                    .clicked()
                {
                    let deg = 360.0 / f64::from(count.unwrap_or(1));
                    self.angle = tr_model::grid::trim_num((deg * 1e9).round() / 1e9);
                }
                ui.end_row();
            });
        if self.circle {
            ui.checkbox(&mut self.turn, "Turn each copy with the circle")
                .on_hover_text("Off = every copy keeps the direction of the original");
            ui.checkbox(&mut self.typed_center, "Type the center")
                .on_hover_text("Off = the first click on the board is the center of the circle");
            if self.typed_center {
                egui::Grid::new("tr_paste_array_center")
                    .num_columns(2)
                    .show(ui, |ui| {
                        field(ui, "Center X", &mut self.center_x, false, enter);
                        ui.end_row();
                        field(ui, "Center Y", &mut self.center_y, false, enter);
                        ui.end_row();
                    });
            }
            if self.turn && holds.dimensions {
                ui.label("Dimensions do not turn: only the first copy has them.");
            }
        }
        egui::Grid::new("tr_paste_array_names")
            .num_columns(2)
            .show(ui, |ui| {
                if holds.parts {
                    let name = "Designator increment";
                    if holds.keeps_designators {
                        ui.label(name);
                        ui.label("not used, Duplicate designator is on");
                    } else {
                        field(ui, name, &mut self.designator_step, false, enter);
                    }
                    ui.end_row();
                }
                if holds.pads {
                    field(ui, "Pad number increment", &mut self.pad_step, false, enter);
                    ui.end_row();
                }
            });
    }
}

impl TracetiumApp {
    /// Paste Special… › Paste Array…: open the window for board `doc`.
    pub(crate) fn open_paste_array(&mut self, doc: String) {
        let w = &mut self.paste_array;
        w.pad_step = span_of_pads(&self.board_clipboard).to_string();
        w.doc = Some(doc);
        w.focus = true;
        w.names = None;
    }

    pub(crate) fn paste_array_window(&mut self, ui: &mut egui::Ui) {
        if self.paste_array.placing.is_none() {
            ui.data_mut(|d| d.remove::<Placing>(placing_id()));
        }
        let Some(doc) = self.paste_array.doc.clone() else {
            return;
        };
        let board = self.project.as_ref().and_then(|p| p.boards.get(&doc));
        let (Some(Ok(lb)), false) = (board, self.board_clipboard.is_empty()) else {
            self.paste_array.doc = None;
            return;
        };
        let clip = &self.board_clipboard;
        let w = &mut self.paste_array;
        let comps = !clip.components.is_empty();
        let mut req = self.paste_special_opts;
        req.duplicate_designator &= comps;
        req.add_to_class &= comps;
        req.create_nets = req.keep_nets;
        let holds = Holds {
            parts: comps,
            keeps_designators: req.duplicate_designator,
            pads: !clip.pads.is_empty(),
            dimensions: !clip.dimensions.is_empty(),
        };
        let (mut open, mut enter, mut ok, mut cancel) = (true, false, false, false);
        let mut chosen = None;
        let dlg = crate::prompt_window(ui.ctx(), NAME)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                w.fields(ui, holds, &mut enter);
                ui.label("Lengths in mm, or type the unit: 100mil, 0.1in.");
                let plan = w.plan(lb.board().origin()).and_then(|plan| {
                    let n = objects_of(clip).saturating_mul(plan.array.count as usize);
                    if n > MOST_OBJECTS {
                        return Err(format!(
                            "Number of copies: {n} new objects, at most {MOST_OBJECTS} at once"
                        ));
                    }
                    Ok(plan)
                });
                match &plan {
                    Ok(plan) => {
                        let a = plan.array;
                        let key = (a.count, a.designator_step, a.pad_step, lb.ed.revision);
                        if w.names.as_ref().is_none_or(|(k, _)| *k != key) {
                            let line = names_line(plan, lb.board(), clip, req.duplicate_designator);
                            w.names = Some((key, line));
                        }
                        let line = w.names.as_ref().map_or("", |x| x.1.as_str());
                        if !line.is_empty() {
                            ui.label(line);
                        }
                    }
                    Err(e) => {
                        ui.colored_label(crate::theme::palette(ui.ctx()).err, e);
                    }
                }
                ui.separator();
                let why = plan.as_ref().err().cloned().unwrap_or_default();
                ui.horizontal(|ui| {
                    ok = ui
                        .add_enabled(plan.is_ok(), egui::Button::new("Place Array"))
                        .on_hover_text(
                            "Show the copies under the pointer; a click places them (Enter)",
                        )
                        .on_disabled_hover_text(why)
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                });
                ok |= plan.is_ok()
                    && (enter
                        || (!ui.ctx().egui_wants_keyboard_input()
                            && ui.input(|i| i.key_pressed(egui::Key::Enter))));
                chosen = plan.ok();
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if let (true, Some(plan)) = (ok, chosen) {
            let (mut labels, pads) = names_of(&plan, lb.board(), clip, req.duplicate_designator);
            labels.extend(pads);
            let next = Placing {
                doc: doc.clone(),
                clip: Arc::new(clip.clone()),
                plan,
                opts: req,
                labels: Arc::new(labels),
                drawn: None,
            };
            self.messages.push(next.hint());
            ui.data_mut(|d| d.insert_temp(placing_id(), next));
            self.paste_array.placing = Some(doc);
        }
        if !open || cancel || ok {
            self.paste_array.doc = None;
        }
    }
}

/// What the canvas hands to [`interact`].
pub(crate) struct Input<'a> {
    pub doc: &'a str,
    /// The pointer over the board, snapped.
    pub pointer: Option<Point>,
    /// The layer of Paste on current layer.
    pub layer: Option<Layer>,
    /// Pour the pasted pours again at once.
    pub repour: bool,
    /// Another tool is active on the board.
    pub busy: bool,
}

impl Placing {
    /// Does the next click give the centre of the circle?
    fn wants_center(&self) -> bool {
        matches!(self.plan.array.spread, Spread::Circle { .. }) && self.plan.center.is_none()
    }

    fn hint(&self) -> String {
        let what = if self.wants_center() {
            "click the center of the circle"
        } else {
            "click where the first copy goes"
        };
        format!("{NAME}: {what}, Esc or right-click cancels")
    }

    fn array(&self) -> PasteArray {
        let mut a = self.plan.array;
        if let (Spread::Circle { center, .. }, Some(c)) = (&mut a.spread, self.plan.center) {
            *center = c;
        }
        a
    }

    /// The outlines of the copies with the first one at `first`, on a board that holds nothing else.
    fn preview(&self, first: Point, copper: u8) -> Preview {
        let mut array = self.array();
        let shown = (PREVIEW_OBJECTS / objects_of(&self.clip).max(1)).max(2);
        array.count = array.count.min(u32::try_from(shown).unwrap_or(u32::MAX));
        let mut ed = BoardEditor::new(BoardBuilder::new(copper.max(2), 0).build());
        let opts = PasteOptions {
            keep_nets: false,
            duplicate_designator: true,
            ..PasteOptions::default()
        };
        let skip = |_: &mut [(String, String)], _: Point| {};
        ed.paste_array(&self.clip, first, &array, NAME, opts, skip, |_, _| {});
        let b = &ed.board;
        let parts = b.components().iter().map(|c| c.position);
        let pads = b.pads().iter().filter(|p| p.component.is_none());
        let all_parts = self.clip.components.len() * self.plan.array.count as usize;
        let part_names = self.labels.iter().take(all_parts);
        let pad_names = self.labels.iter().skip(all_parts);
        Preview {
            lines: outlines(b),
            names: parts
                .zip(part_names.cloned())
                .chain(pads.map(|p| p.position).zip(pad_names.cloned()))
                .collect(),
        }
    }
}

/// Simple outlines of everything on `b`.
fn outlines(b: &Board) -> Vec<Vec<Point>> {
    let mut out = Vec::new();
    let boxed = |c: Point, hx: i64, hy: i64, deg: f64| -> Vec<Point> {
        [(-hx, -hy), (hx, -hy), (hx, hy), (-hx, hy), (-hx, -hy)]
            .map(|(x, y)| Point::new(c.x + x, c.y + y).rotated(c, deg))
            .to_vec()
    };
    let arc = |c: Point, r: i64, start: f64, sweep: f64| -> Vec<Point> {
        let n = ((sweep.abs() / 15.0).ceil() as u32).max(1);
        (0..=n)
            .map(|k| {
                let a = (start + sweep * f64::from(k) / f64::from(n)).to_radians();
                let at = |v: f64| (r as f64 * v).round() as i64;
                Point::new(c.x + at(a.cos()), c.y + at(a.sin()))
            })
            .collect()
    };
    let closed = |c: &tr_model::Contour| {
        let mut p = c.flatten(mm(0.05));
        p.extend(p.first().copied());
        p
    };
    for p in b.pads().iter() {
        let shape = match &p.stack {
            tr_model::PadStack::Smd { shape, .. } => shape,
            tr_model::PadStack::Through { top, .. } => top,
        };
        let (hx, hy, off) = shape.half_extent();
        let c = Point::new(p.position.x + off.x, p.position.y + off.y);
        out.push(boxed(c.rotated(p.position, p.rotation), hx, hy, p.rotation));
    }
    for t in b.tracks().iter() {
        out.push(vec![t.start, t.end]);
    }
    for a in b.arcs().iter() {
        let sweep = (a.end_angle - a.start_angle).rem_euclid(360.0);
        let sweep = if sweep == 0.0 { 360.0 } else { sweep };
        out.push(arc(a.center, a.radius, a.start_angle, sweep));
    }
    for v in b.vias().iter() {
        out.push(arc(v.position, v.diameter / 2, 0.0, 360.0));
    }
    for f in b.fills().iter() {
        let c = Point::new(
            (f.corner1.x + f.corner2.x) / 2,
            (f.corner1.y + f.corner2.y) / 2,
        );
        let half = |a: i64, b: i64| (a - b).abs() / 2;
        let (hx, hy) = (
            half(f.corner1.x, f.corner2.x),
            half(f.corner1.y, f.corner2.y),
        );
        out.push(boxed(c, hx, hy, f.rotation));
    }
    for r in b.regions().iter() {
        out.push(closed(&r.shape.outer));
    }
    for p in b.polygons().iter() {
        out.push(closed(&p.outline));
    }
    for t in b.texts().iter().filter(|t| t.component.is_none()) {
        let r = tr_render::board_pick::text_box(t);
        out.push(closed(&tr_model::Contour::rect(r)));
    }
    for d in b.dimensions().iter() {
        out.extend(d.lines.iter().map(|l| vec![l.start, l.end]));
    }
    out
}

/// One frame of the canvas while an array waits for its click. The new objects and dimensions when it was placed.
pub(crate) fn interact(
    ui: &egui::Ui,
    resp: &egui::Response,
    input: &Input<'_>,
    lb: &mut LoadedBoard,
    actions: &mut Vec<Action>,
) -> Option<(Vec<ObjectId>, Vec<usize>)> {
    let id = placing_id();
    let mut p = waiting(ui.ctx(), input.doc)?;
    let mut say = |s: String| actions.push(Action::Message(s));
    let end = || ui.data_mut(|d| d.remove::<Placing>(id));
    let (esc, press) = ui.input(|i| {
        (
            i.key_pressed(egui::Key::Escape)
                || i.pointer.button_pressed(egui::PointerButton::Secondary),
            i.pointer.button_pressed(egui::PointerButton::Primary),
        )
    });
    if esc || input.busy {
        say(format!("{NAME} cancelled – nothing pasted"));
        end();
        return None;
    }
    let at = input.pointer?;
    if !(press && resp.hovered()) {
        let copper = lb.board().copper_count();
        if !p.wants_center() && p.drawn.as_ref().is_none_or(|(old, _)| *old != at) {
            p.drawn = Some((at, Arc::new(p.preview(at, copper))));
            ui.data_mut(|d| d.insert_temp(id, p));
        }
        return None;
    }
    if p.wants_center() {
        p.plan.center = Some(at);
        say(p.hint());
        ui.data_mut(|d| d.insert_temp(id, p));
        return None;
    }
    let array = p.array();
    let far = |k: u32| {
        let q = array.place(at, k).0;
        q.x.abs() > REACH || q.y.abs() > REACH
    };
    if (0..array.count).any(far) {
        say(format!(
            "{NAME}: some copies would stand more than 2000 mm from the origin – nothing pasted yet"
        ));
        return None;
    }
    let r = p.opts;
    let opts = PasteOptions {
        current_layer: if r.on_layer { input.layer } else { None },
        keep_nets: r.keep_nets,
        duplicate_designator: r.duplicate_designator,
        create_nets: r.create_nets,
        add_to_class: r.add_to_class,
    };
    let missing = if opts.keep_nets {
        p.clip.missing_nets(lb.board())
    } else {
        Vec::new()
    };
    let mut pours = Vec::new();
    let done = lb.ed.paste_array(
        &p.clip,
        at,
        &array,
        NAME,
        opts,
        tr_io_refeda::pcbwrite::shift_dimension_record,
        |b, new| pours = crate::pour_edit::repour_pasted(b, new, input.repour),
    );
    if !input.repour {
        lb.modified_pours.extend(pours);
    }
    let names = match p.labels.as_slice() {
        [] => String::new(),
        names => format!(" ({})", short(names)),
    };
    say(format!("{NAME}: {} copies placed{names}", array.count));
    if !missing.is_empty() {
        say(format!(
            "{NAME}: new net(s) {} added to this board",
            missing.join(", ")
        ));
    }
    if r.on_layer && input.layer.is_none() {
        say(format!(
            "{NAME}: no current layer – the copies keep their layers"
        ));
    }
    if done.dimensions_left_out > 0 {
        say(format!(
            "{NAME}: {} dimension(s) left out of the turned copies",
            done.dimensions_left_out
        ));
    }
    end();
    Some((done.objects, done.dimensions))
}

/// Draw the waiting array over the board of `doc`.
pub(crate) fn paint(ui: &egui::Ui, painter: &egui::Painter, view: &tr_render::View, doc: &str) {
    let Some(p) = waiting(ui.ctx(), doc) else {
        return;
    };
    // the status bar says what the next click does
    ui.data_mut(|d| d.insert_temp(egui::Id::new(("board_drag_hint", doc)), p.hint()));
    let line = egui::Stroke::new(1.0, egui::Color32::WHITE);
    if let (Spread::Circle { .. }, Some(c)) = (p.plan.array.spread, p.plan.center) {
        let c = view.to_screen(c);
        for arm in [egui::vec2(8.0, 0.0), egui::vec2(0.0, 8.0)] {
            painter.line_segment([c - arm, c + arm], line);
        }
    }
    let Some((_, preview)) = &p.drawn else {
        return;
    };
    for l in &preview.lines {
        let points: Vec<egui::Pos2> = l.iter().map(|q| view.to_screen(*q)).collect();
        painter.add(egui::Shape::line(points, line));
    }
    for (at, name) in &preview.names {
        painter.text(
            view.to_screen(*at),
            egui::Align2::CENTER_CENTER,
            name,
            egui::FontId::proportional(12.0),
            egui::Color32::WHITE,
        );
    }
}
