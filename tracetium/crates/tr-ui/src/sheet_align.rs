//! Edit › Align (QUEUE Q-406) and Edit › Move › Move Selection by X, Y… (Q-407) on schematic sheets and library
//! symbols: the selected objects are lined up, spread evenly, put on the snap grid or moved by a typed distance –
//! one undo step each, also from the right-click menu.
//!
//! From the public documentation of the reference tool: the outermost object gives the edge, a centre is the middle
//! between the outermost objects, distributing keeps the outermost two and spaces the others evenly, Align To Grid
//! goes to the nearest point of the snap grid, "Move primitives to grid" does that after an alignment, and none of
//! these commands keeps the connections. Because a torn connection is easy to miss, OUR message counts the connection
//! points that came apart or came about.
//!
//! OUR choices (UNVERIFIED against the reference tool): the edges of a part are those of its body and pins without
//! its texts, of a power port those of its symbol without the name; "evenly" = equal gaps between the objects;
//! centres and gaps are rounded to 1 mil; the grid takes the reference point of an object ([`anchor`]) and every
//! vertex of a wire. Sheet entries stay on their sheet symbol and auto-junctions follow the wires, neither is aligned.
//! A sheet object has no lock in this program, so none is respected.

use std::collections::BTreeSet;
use tr_edit::{ContactChange, SheetEditor};
use tr_model::sch::{SchId, SchKind, SchObject, Sheet};
use tr_model::units::{mil, Coord, Point, Rect};
use tr_render::pick;

/// Name of the command and of its window.
pub const MOVE_NAME: &str = "Move Selection by X, Y";

/// What happens along one axis. `Low` = left / bottom, `High` = right / top.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Axis {
    #[default]
    Keep,
    Low,
    Center,
    High,
    Distribute,
}

/// One alignment: a menu command or what the Align Objects window asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Align {
    pub horizontal: Axis,
    pub vertical: Axis,
    /// Put every object on the snap grid afterwards.
    pub to_grid: bool,
}

/// A command of the Align menu or the Move submenu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    /// Open the Align Objects window.
    Window,
    Align(&'static Item),
    /// Open the Move Selection by X, Y window.
    MoveBy,
}

/// A direct command of the Align menu.
#[derive(Debug, PartialEq, Eq)]
pub struct Item {
    /// Menu item and name of the undo step.
    pub name: &'static str,
    /// The key pressed with Ctrl+Shift.
    key: Option<egui::Key>,
    pub align: Align,
    hover: &'static str,
}

const fn item(
    name: &'static str,
    key: Option<egui::Key>,
    (horizontal, vertical, to_grid): (Axis, Axis, bool),
    hover: &'static str,
) -> Item {
    Item {
        name,
        key,
        align: Align {
            horizontal,
            vertical,
            to_grid,
        },
        hover,
    }
}

/// The direct commands in menu order. Distribute Vertically has no key: Ctrl+Shift+V is a paste for the system.
pub const ITEMS: [Item; 9] = [
    item(
        "Align Left",
        Some(egui::Key::L),
        (Axis::Low, Axis::Keep, false),
        "Left edges to the left edge of the leftmost object.",
    ),
    item(
        "Align Right",
        Some(egui::Key::R),
        (Axis::High, Axis::Keep, false),
        "Right edges to the right edge of the rightmost object.",
    ),
    item(
        "Align Horizontal Centers",
        None,
        (Axis::Center, Axis::Keep, false),
        "Centers in one column, halfway between the outermost objects.",
    ),
    item(
        "Distribute Horizontally",
        Some(egui::Key::H),
        (Axis::Distribute, Axis::Keep, false),
        "Equal gaps from left to right; the leftmost and the rightmost object stay.",
    ),
    item(
        "Align Top",
        Some(egui::Key::T),
        (Axis::Keep, Axis::High, false),
        "Top edges to the top edge of the topmost object.",
    ),
    item(
        "Align Bottom",
        Some(egui::Key::B),
        (Axis::Keep, Axis::Low, false),
        "Bottom edges to the bottom edge of the lowest object.",
    ),
    item(
        "Align Vertical Centers",
        None,
        (Axis::Keep, Axis::Center, false),
        "Centers in one row, halfway between the outermost objects.",
    ),
    item(
        "Distribute Vertically",
        None,
        (Axis::Keep, Axis::Distribute, false),
        "Equal gaps from top to bottom; the topmost and the lowest object stay.",
    ),
    item(
        "Align To Grid",
        Some(egui::Key::D),
        (Axis::Keep, Axis::Keep, true),
        "Every object to the nearest point of the snap grid.",
    ),
];

/// Added to every hover text of these commands.
const NO_WIRES: &str = "Attached wires do not follow. One undo step.";
const NO_SHEET: &str = "Open a schematic sheet first.";

impl Item {
    fn caption(&self) -> String {
        match self.key {
            Some(k) => format!("{}  Ctrl+Shift+{}", self.name, k.name()),
            None => self.name.to_string(),
        }
    }
}

impl Align {
    /// How many objects it needs.
    fn needs(&self) -> usize {
        match (self.horizontal, self.vertical) {
            (Axis::Distribute, _) | (_, Axis::Distribute) => 3,
            (Axis::Keep, Axis::Keep) => 1,
            _ => 2,
        }
    }

    /// Why it cannot run on `n` objects.
    fn refused(&self, n: usize) -> Option<&'static str> {
        (n < self.needs()).then(|| match self.needs() {
            3 => "Select at least three objects first.",
            2 => "Select at least two objects first.",
            _ => "Select the objects first.",
        })
    }
}

/// The windows of these commands (session only).
#[derive(Clone, Debug, Default)]
pub struct SheetAlign {
    /// The Align Objects window: its document and what is chosen.
    pub align: Option<(String, Align)>,
    pub move_by: Option<MoveBy>,
}

/// The Move Selection by X, Y window.
#[derive(Clone, Debug)]
pub struct MoveBy {
    pub doc: String,
    pub x: String,
    pub y: String,
    /// Give the X field the keyboard (once).
    focus: bool,
}

/// The selected objects these commands act on: visible objects, a part as a whole (its own text alone when only the
/// text is selected), without sheet entries that are not moved with their sheet symbol and without auto-junctions.
pub fn objects(sheet: &Sheet, sel: &[SchId]) -> Vec<SchId> {
    let root = pick::lib_root(sheet);
    let chosen: BTreeSet<SchId> = sel.iter().copied().filter(|i| Some(*i) != root).collect();
    let inside = |o: &SchObject| {
        let mut owner = o.owner;
        // a file with owners in a circle ends the walk
        for _ in 0..8 {
            let Some(w) = owner else { return false };
            if chosen.contains(&w) {
                return true;
            }
            owner = sheet.get(w).and_then(|o| o.owner);
        }
        false
    };
    chosen
        .iter()
        .filter_map(|i| sheet.get(*i))
        .filter(|o| {
            !o.deleted
                && !o.kind.is_non_graphical()
                && o.kind != SchKind::SheetEntry
                && (o.kind != SchKind::Junction || tr_edit::junctions::is_manual(o))
                && !inside(o)
        })
        .map(|o| o.id)
        .collect()
}

/// The box of an object whose edges are aligned.
pub fn edges(sheet: &Sheet, o: &SchObject) -> Rect {
    let drawn = match o.kind {
        // the symbol alone: its name must not push the connection points of two ports apart
        SchKind::PowerPort | SchKind::ParameterSet => {
            let mut bare = o.clone();
            bare.text.clear();
            bare.name.clear();
            pick::extent_box(sheet, &bare)
        }
        _ => pick::extent_box(sheet, o),
    };
    drawn.unwrap_or_else(|| pick::object_box(sheet, o.id))
}

/// The point of an object that goes to the grid: the wired end of a pin, the first vertex of a line, else its location.
pub fn anchor(o: &SchObject) -> Point {
    match o.kind {
        SchKind::Pin => o.pin_end(),
        _ => o.points.first().copied().unwrap_or(o.location),
    }
}

fn to_mil(v: Coord) -> Coord {
    let m = mil(1.0);
    (v + m / 2).div_euclid(m) * m
}

/// The moves along one axis; `spans` = low and high edge of every object.
fn moves(axis: Axis, spans: &[(Coord, Coord)]) -> Vec<Coord> {
    let low = spans.iter().map(|s| s.0).min().unwrap_or(0);
    let high = spans.iter().map(|s| s.1).max().unwrap_or(0);
    // twice the centre: whole numbers
    let mid = |s: &(Coord, Coord)| s.0 + s.1;
    match axis {
        Axis::Keep => vec![0; spans.len()],
        Axis::Low => spans.iter().map(|s| low - s.0).collect(),
        Axis::High => spans.iter().map(|s| high - s.1).collect(),
        Axis::Center => spans
            .iter()
            .map(|s| to_mil((low + high - mid(s)) / 2))
            .collect(),
        Axis::Distribute => {
            let mut order: Vec<usize> = (0..spans.len()).collect();
            order.sort_by_key(|i| mid(&spans[*i]));
            let mut d = vec![0; spans.len()];
            let (Some(first), Some(last)) = (order.first(), order.last()) else {
                return d;
            };
            let gaps = order.len().max(2) as Coord - 1;
            let sizes: Coord = spans.iter().map(|s| s.1 - s.0).sum();
            let free = spans[*last].1 - spans[*first].0 - sizes; // negative: equal overlaps
            let mut at = spans[*first].0;
            for (k, i) in order.iter().enumerate() {
                if k > 0 && k + 1 < order.len() {
                    let gap = i128::from(free) * k as i128 / i128::from(gaps); // at most `free`
                    d[*i] = to_mil(at + gap as Coord - spans[*i].0);
                }
                at += spans[*i].1 - spans[*i].0;
            }
            d
        }
    }
}

/// `p` on the grid `step`.
fn on_grid(p: Point, step: Coord) -> Point {
    let near = |v: Coord| (v + step / 2).div_euclid(step) * step;
    Point::new(near(p.x), near(p.y))
}

/// What a command did, for its message.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Done {
    /// Objects the command acted on, and how many of them changed their place.
    pub count: usize,
    pub moved: usize,
    pub contacts: ContactChange,
    /// Objects that lay on the snap grid before and do not now.
    pub off_grid: usize,
}

impl Done {
    /// The Messages line.
    pub fn text(&self, name: &str) -> String {
        let n = |n: usize, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
        if self.moved == 0 {
            return format!("{name}: already there, nothing changed");
        }
        let mut s = format!("{name}: {} moved", n(self.moved, "object"));
        if self.contacts.lost > 0 {
            s += &format!(
                "; {} came apart (wires do not follow)",
                n(self.contacts.lost, "connection point")
            );
        }
        if self.contacts.made > 0 {
            s += &format!(
                "; {} came about, check the nets",
                n(self.contacts.made, "new connection point")
            );
        }
        if self.off_grid > 0 {
            s += &format!(
                "; {} now off the snap grid (Align To Grid puts them back)",
                n(self.off_grid, "object")
            );
        }
        s
    }
}

/// Put every unit of `ids` where `place` moves it (the object itself, its move) and record one undo step `name`.
fn apply(
    ed: &mut SheetEditor,
    ids: &[SchId],
    name: &str,
    step: Coord,
    place: impl Fn(usize, &SchObject) -> SchObject,
) -> Done {
    let mut done = Done {
        count: ids.len(),
        ..Default::default()
    };
    let mut changed = Vec::new();
    for (k, id) in ids.iter().enumerate() {
        let Some(o) = ed.sheet.get(*id) else { continue };
        let new = place(k, o);
        if new.location == o.location && new.points == o.points {
            continue;
        }
        done.moved += 1;
        let (from, to) = (anchor(o), anchor(&new));
        done.off_grid += usize::from(on_grid(from, step) == from && on_grid(to, step) != to);
        let d = new.location - o.location;
        for i in ed.with_descendants(&[*id]) {
            let mut c = ed.sheet.objects[i].clone();
            if c.id != *id {
                tr_edit::translate(&mut c, d);
                changed.push(c);
            }
        }
        changed.push(new);
    }
    done.contacts = ed.place_without_wires(changed, name).unwrap_or_default();
    done
}

/// `o` moved by `d`.
fn moved(o: &SchObject, d: Point) -> SchObject {
    let mut n = o.clone();
    if d != Point::ORIGIN {
        tr_edit::translate(&mut n, d);
    }
    n
}

/// `o` with its [`anchor`] on the grid; a wire / bus with every vertex on it, unless it would shrink to a point.
fn gridded(o: SchObject, step: Coord) -> SchObject {
    if matches!(o.kind, SchKind::Wire | SchKind::Bus) {
        let mut pts: Vec<Point> = o.points.iter().map(|p| on_grid(*p, step)).collect();
        pts.dedup();
        if pts.len() >= 2 {
            let mut n = o;
            if n.points != pts {
                n.points = pts;
                n.touch();
            }
            return n;
        }
    }
    let a = anchor(&o);
    moved(&o, on_grid(a, step) - a)
}

/// Align the selected objects as one undo step `name`; `step` = the snap grid of the sheet. `Err` = why not.
pub fn align(
    ed: &mut SheetEditor,
    sel: &[SchId],
    what: Align,
    step: Coord,
    name: &str,
) -> Result<Done, &'static str> {
    let ids = objects(&ed.sheet, sel);
    if let Some(why) = what.refused(ids.len()) {
        return Err(why);
    }
    let boxes: Vec<Rect> = ids
        .iter()
        .filter_map(|i| ed.sheet.get(*i))
        .map(|o| edges(&ed.sheet, o))
        .collect();
    let along = |f: fn(&Rect) -> (Coord, Coord)| boxes.iter().map(f).collect::<Vec<_>>();
    let dx = moves(what.horizontal, &along(|r| (r.min.x, r.max.x)));
    let dy = moves(what.vertical, &along(|r| (r.min.y, r.max.y)));
    let step = step.max(1);
    Ok(apply(ed, &ids, name, step, |k, o| {
        let n = moved(o, Point::new(dx[k], dy[k]));
        if what.to_grid {
            gridded(n, step)
        } else {
            n
        }
    }))
}

/// Move the selected objects by `d` as one undo step. `Err` = why not.
pub fn move_by(
    ed: &mut SheetEditor,
    sel: &[SchId],
    d: Point,
    step: Coord,
) -> Result<Done, &'static str> {
    let ids = objects(&ed.sheet, sel);
    if ids.is_empty() {
        return Err("Select the objects first.");
    }
    Ok(apply(ed, &ids, MOVE_NAME, step.max(1), |_, o| moved(o, d)))
}

/// The items of the Align menu for `n` selected objects (`None` = no sheet in front).
fn align_items(ui: &mut egui::Ui, n: Option<usize>) -> Option<Cmd> {
    let why = |a: &Align| match n {
        None => Some(NO_SHEET),
        Some(n) => a.refused(n),
    };
    let mut cmd = None;
    let mut button = |ui: &mut egui::Ui, text: &str, hover: &str, why: Option<&str>, c: Cmd| {
        let r = ui
            .add_enabled(why.is_none(), egui::Button::new(text))
            .on_hover_text(format!("{hover} {NO_WIRES}"))
            .on_disabled_hover_text(why.unwrap_or_default());
        if r.clicked() {
            cmd = Some(c);
            ui.close();
        }
    };
    let hover = "Both directions and the grid in one step.";
    let any = Align::default();
    button(ui, "Align…", hover, why(&any), Cmd::Window);
    for (k, i) in ITEMS.iter().enumerate() {
        if k % 4 == 0 {
            ui.separator();
        }
        button(ui, &i.caption(), i.hover, why(&i.align), Cmd::Align(i));
    }
    cmd
}

/// The item Move Selection by X, Y… for `n` selected objects (`None` = no sheet in front).
fn move_item(ui: &mut egui::Ui, n: Option<usize>) -> Option<Cmd> {
    let why = match n {
        None => Some(NO_SHEET),
        Some(0) => Some("Select the objects first."),
        _ => None,
    };
    let r = ui
        .add_enabled(why.is_none(), egui::Button::new(format!("{MOVE_NAME}…")))
        .on_hover_text(format!("Move by a typed distance. {NO_WIRES}"))
        .on_disabled_hover_text(why.unwrap_or_default());
    r.clicked().then(|| {
        ui.close();
        Cmd::MoveBy
    })
}

/// Align ⏵ and Move Selection by X, Y… of the right-click menu on a sheet.
pub(crate) fn context_items(ui: &mut egui::Ui, sheet: &Sheet, sel: &[SchId]) -> Option<Cmd> {
    let n = Some(objects(sheet, sel).len());
    let mut cmd = None;
    ui.separator();
    ui.menu_button("Align", |ui| cmd = align_items(ui, n));
    move_item(ui, n).or(cmd)
}

impl crate::TracetiumApp {
    /// The sheet or library symbol in front.
    fn align_front(&self) -> Option<String> {
        let d = self.active_doc.clone()?;
        let p = self.project.as_ref()?;
        matches!(p.sheets.get(&d), Some(Ok(_))).then_some(d)
    }

    /// Selected objects of `doc` the commands act on.
    fn align_count(&self, doc: &str) -> usize {
        let Some(p) = &self.project else { return 0 };
        match (p.sheets.get(doc), p.selection.get(doc)) {
            (Some(Ok(ed)), Some(sel)) => objects(&ed.sheet, sel).len(),
            _ => 0,
        }
    }

    /// Edit › Align ⏵.
    pub(crate) fn align_menu(&mut self, ui: &mut egui::Ui) {
        let doc = self.align_front();
        let n = doc.as_ref().map(|d| self.align_count(d));
        let mut cmd = None;
        ui.menu_button("Align", |ui| cmd = align_items(ui, n));
        if let (Some(d), Some(c)) = (doc, cmd) {
            self.align_command(&d, c);
        }
    }

    /// Edit › Move › Move Selection by X, Y….
    pub(crate) fn move_by_menu(&mut self, ui: &mut egui::Ui) {
        let doc = self.align_front();
        let n = doc.as_ref().map(|d| self.align_count(d));
        if let (Some(c), Some(d)) = (move_item(ui, n), doc) {
            self.align_command(&d, c);
        }
        ui.separator();
    }

    /// Ctrl+Shift+L, R, H, T, B, D on the sheet in front (no tool running, no text field with the keyboard).
    pub(crate) fn align_keys(&mut self, ctx: &egui::Context) {
        let m = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
        if self.tool.is_some() || !ctx.input(|i| i.modifiers.matches_exact(m)) {
            return;
        }
        let Some(d) = self.align_front() else { return };
        for i in &ITEMS {
            if i.key
                .is_some_and(|k| ctx.input_mut(|s| s.consume_key(m, k)))
            {
                self.align_command(&d, Cmd::Align(i));
                self.last_shortcut = i.key.map(|k| format!("Ctrl+Shift+{}", k.name()));
            }
        }
    }

    /// A palette command on the sheet in front.
    pub(crate) fn align_palette(&mut self, c: Cmd) {
        let name = if c == Cmd::MoveBy { MOVE_NAME } else { "Align" };
        match self.align_front() {
            None => self.messages.push(format!("{name}: {NO_SHEET}")),
            Some(d) if self.align_count(&d) == 0 => self
                .messages
                .push(format!("{name}: Select the objects first.")),
            Some(d) => self.align_command(&d, c),
        }
    }

    /// Run a command on the selection of `doc`, or open its window.
    pub(crate) fn align_command(&mut self, doc: &str, c: Cmd) {
        match c {
            Cmd::Window => {
                self.sheet_align.align = Some((doc.to_string(), Align::default()));
            }
            Cmd::MoveBy => {
                self.sheet_align.move_by = Some(MoveBy {
                    doc: doc.to_string(),
                    x: "0mil".into(),
                    y: "0mil".into(),
                    focus: true,
                });
            }
            Cmd::Align(i) => self.align_run(doc, i.name, |ed, sel, step| {
                align(ed, sel, i.align, step, i.name)
            }),
        }
    }

    fn align_run(
        &mut self,
        doc: &str,
        name: &str,
        f: impl FnOnce(&mut SheetEditor, &[SchId], Coord) -> Result<Done, &'static str>,
    ) {
        let Some(p) = self.project.as_mut() else {
            return;
        };
        let sel = p.selection.get(doc).cloned().unwrap_or_default();
        let Some(Ok(ed)) = p.sheets.get_mut(doc) else {
            return;
        };
        if ed.dragging() {
            return;
        }
        let step = crate::sheetgrid::sheet_snap_of(doc, &ed.sheet).step;
        match f(ed, &sel, step) {
            Ok(done) => {
                let text = done.text(name);
                if done.contacts != ContactChange::default() {
                    use crate::toast::{Toast, ToastKind};
                    self.toast = Some(Toast::new(text.clone(), ToastKind::Warning));
                }
                self.messages.push(text);
            }
            Err(why) => self.messages.push(format!("{name}: {why}")),
        }
    }

    /// The Align Objects and the Move Selection by X, Y window.
    pub(crate) fn align_windows(&mut self, ui: &mut egui::Ui) {
        self.align_window(ui);
        self.move_by_window(ui);
    }

    fn align_window(&mut self, ui: &mut egui::Ui) {
        let Some((doc, mut a)) = self.sheet_align.align.take() else {
            return;
        };
        if self.align_front().as_ref() != Some(&doc) {
            return; // another document came to the front, or the project was closed
        }
        let n = self.align_count(&doc);
        let (mut open, mut ok, mut cancel) = (true, false, false);
        let dlg = crate::prompt_window(ui.ctx(), "Align Objects")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                ui.horizontal_top(|ui| {
                    for (title, axis, low, center, high) in [
                        (
                            "Horizontal Alignment",
                            &mut a.horizontal,
                            (Axis::Low, "Left"),
                            "Center",
                            (Axis::High, "Right"),
                        ),
                        (
                            "Vertical Alignment",
                            &mut a.vertical,
                            (Axis::High, "Top"),
                            "Middle",
                            (Axis::Low, "Bottom"),
                        ),
                    ] {
                        ui.vertical(|ui| {
                            ui.strong(title);
                            for (v, text) in [
                                (Axis::Keep, "No Change"),
                                low,
                                (Axis::Center, center),
                                high,
                                (Axis::Distribute, "Distribute Equally"),
                            ] {
                                ui.radio_value(axis, v, text);
                            }
                        });
                    }
                });
                ui.checkbox(&mut a.to_grid, "Move Objects to Grid")
                    .on_hover_text("Then put every object on the nearest point of the snap grid.");
                ui.label("Attached wires do not follow.");
                let why = if a == Align::default() {
                    Some("Choose what to align first.")
                } else {
                    a.refused(n)
                };
                ui.horizontal(|ui| {
                    ok = ui
                        .add_enabled(why.is_none(), egui::Button::new("OK"))
                        .on_hover_text("Align (Enter)")
                        .on_disabled_hover_text(why.unwrap_or_default())
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                    ui.label(format!("{n} selected"));
                });
                ok |= why.is_none()
                    && !ui.ctx().egui_wants_keyboard_input()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if ok {
            self.align_run(&doc, "Align Objects", |ed, sel, step| {
                align(ed, sel, a, step, "Align Objects")
            });
        } else if open && !cancel {
            self.sheet_align.align = Some((doc, a));
        }
    }

    fn move_by_window(&mut self, ui: &mut egui::Ui) {
        let Some(mut w) = self.sheet_align.move_by.take() else {
            return;
        };
        if self.align_front().as_ref() != Some(&w.doc) {
            return;
        }
        let n = self.align_count(&w.doc);
        let (mut open, mut enter, mut ok, mut cancel) = (true, false, false, false);
        let mut to = None;
        let dlg = crate::prompt_window(ui.ctx(), MOVE_NAME)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                let first = std::mem::take(&mut w.focus);
                let mut why = None;
                let mut field = |ui: &mut egui::Ui, name: &str, text: &mut String, hint: &str| {
                    let label = ui.label(name);
                    let id = egui::Id::new(("tr_move_by", name));
                    let r = egui::TextEdit::singleline(text)
                        .id(id)
                        .desired_width(110.0)
                        .show(ui);
                    let f = r.response.response.labelled_by(label.id);
                    if first && name == "X" {
                        f.request_focus();
                    }
                    if f.gained_focus() || (first && name == "X") {
                        let mut state = r.state;
                        state
                            .cursor
                            .set_char_range(Some(egui::text::CCursorRange::two(
                                egui::text::CCursor::new(0),
                                egui::text::CCursor::new(text.chars().count()),
                            )));
                        state.store(ui.ctx(), id);
                    }
                    enter |= f.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    ui.label(hint);
                    ui.end_row();
                    match crate::propfield::length_reason(text, mil(1.0)) {
                        Ok(v) => v,
                        Err(e) => {
                            why.get_or_insert(format!("{name}: {e}"));
                            0
                        }
                    }
                };
                let d = egui::Grid::new("tr_move_by_grid")
                    .num_columns(3)
                    .show(ui, |ui| {
                        let x = field(ui, "X", &mut w.x, "to the right, − to the left");
                        let y = field(ui, "Y", &mut w.y, "up, − down");
                        Point::new(x, y)
                    })
                    .inner;
                ui.label("In mil, or type the unit: 2.54mm, 0.1in. Attached wires do not follow.");
                if let Some(e) = &why {
                    ui.colored_label(crate::theme::palette(ui.ctx()).err, e);
                } else if n == 0 {
                    why = Some("Select the objects first.".into());
                } else if d == Point::ORIGIN {
                    why = Some("Type a distance first.".into());
                }
                ui.horizontal(|ui| {
                    ok = ui
                        .add_enabled(why.is_none(), egui::Button::new("OK"))
                        .on_hover_text("Move (Enter)")
                        .on_disabled_hover_text(why.clone().unwrap_or_default())
                        .clicked();
                    cancel = ui.button("Cancel").clicked();
                    ui.label(format!("{n} selected"));
                });
                if why.is_none() {
                    to = Some(d);
                }
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        match to.filter(|_| ok || enter) {
            Some(d) => self.align_run(&w.doc, MOVE_NAME, |ed, sel, step| move_by(ed, sel, d, step)),
            None if open && !cancel => {
                w.focus = enter; // Enter with nothing to do: the field keeps the keyboard
                self.sheet_align.move_by = Some(w);
            }
            None => {}
        }
    }
}
