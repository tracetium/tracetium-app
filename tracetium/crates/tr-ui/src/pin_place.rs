//! Library editor Place › Pin (Q-342): separate increments of the next pin's designator and name (negative counts
//! down), the X / Y mirror keys, the Alt axis lock (shared with board Place › Pad / Via and board drags) and the
//! floating pin preview.
use crate::{SheetPlaceDefaults, Tool};
use tr_model::sch::{SchKind, Sheet};
use tr_model::Point;

/// The designators this Place › Pin session placed, newest last. Transient: egui temp memory per document, dropped as
/// soon as another tool is active – never saved, so an automatic designator never becomes a stored default.
pub type PinRun = Vec<String>;

/// Messages line when a descending increment would go below 0.
pub const STOPS_AT_0: &str = "Pin increment stops at 0";

fn stepped(s: &str, step: i32) -> (String, bool) {
    let digits = s.chars().rev().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 {
        return (s.to_string(), false);
    }
    let (head, num) = s.split_at(s.len() - digits);
    match num.parse::<u64>() {
        Ok(v) => {
            let n = v as i128 + step as i128;
            (format!("{head}{:0width$}", n.max(0), width = digits), n < 0)
        }
        Err(_) => (s.to_string(), false),
    }
}

/// `s` with its trailing number moved by `step` (zero padding kept; below 0 it stays at 0); a name without a trailing
/// number stays as it is.
pub fn step_name(s: &str, step: i32) -> String {
    stepped(s, step).0
}

/// The next name after `s` for repeated placement: a trailing number counts up by one (zero padding kept), other names
/// stay (RefEDA "Primary increment" 1).
pub fn next_place_name(s: &str) -> String {
    step_name(s, 1)
}

fn designators(sheet: &Sheet) -> Vec<&str> {
    sheet
        .objects
        .iter()
        .filter(|x| !x.deleted && x.kind == SchKind::Pin)
        .filter_map(|x| x.props.get("Designator"))
        .collect()
}

/// The automatic designator of the next pin: the newest pin of this session still on the sheet (Ctrl+Z pops) moved by
/// the designator increment, else the highest numeric designator + 1. `bool` = clamped at 0.
fn auto_designator(pins: &[&str], run: &mut PinRun, step: i32) -> (String, bool) {
    while run.last().is_some_and(|r| !pins.contains(&r.as_str())) {
        run.pop();
    }
    match run.last() {
        Some(last) => stepped(last, step),
        None => {
            let max = pins.iter().filter_map(|p| p.parse::<u32>().ok()).max();
            ((max.unwrap_or(0) as u64 + 1).to_string(), false)
        }
    }
}

fn advance(slot: &mut Option<String>, step: i32, msg: &mut Option<String>) -> Option<String> {
    let nm = slot.as_mut()?;
    let cur = nm.clone();
    let (next, clamped) = stepped(&cur, step);
    if clamped {
        *msg = Some(STOPS_AT_0.into());
    }
    *nm = next;
    Some(cur)
}

/// Designator and name of the next library pin (Q-010, Q-342): a typed Designator / Name is used and moves by its
/// increment for the next pin; otherwise the automatic designator and a name equal to the designator. The third value
/// is a Messages line (clamped at 0, or a descending designator that is already used in the symbol).
pub fn take_pin_names(
    d: &mut SheetPlaceDefaults,
    sheet: &Sheet,
    run: &mut PinRun,
) -> (String, String, Option<String>) {
    let pins = designators(sheet);
    let mut msg = None;
    let des = match advance(&mut d.pin_designator, d.pin_des_step, &mut msg) {
        Some(t) => t,
        None => {
            let (t, clamped) = auto_designator(&pins, run, d.pin_des_step);
            if clamped {
                msg = Some(STOPS_AT_0.into());
            }
            t
        }
    };
    if d.pin_des_step < 0 && pins.contains(&des.as_str()) {
        msg = Some(format!(
            "Pin designator {des} is already used in this symbol"
        ));
    }
    run.push(des.clone());
    let name = advance(&mut d.pin_name, d.pin_name_step, &mut msg).unwrap_or_else(|| des.clone());
    (des, name, msg)
}

fn run_id(doc: &str) -> egui::Id {
    egui::Id::new(("pin_run", doc))
}

/// [`take_pin_names`] with the session run of `doc` kept in egui temp memory.
pub fn take_pin_names_in(
    ctx: &egui::Context,
    doc: &str,
    d: &mut SheetPlaceDefaults,
    sheet: &Sheet,
) -> (String, String, Option<String>) {
    let mut run: PinRun = ctx
        .memory(|m| m.data.get_temp(run_id(doc)))
        .unwrap_or_default();
    let r = take_pin_names(d, sheet, &mut run);
    ctx.memory_mut(|m| m.data.insert_temp(run_id(doc), run));
    r
}

/// The automatic designator the next pin of `doc` gets (shown in the paused Properties).
pub fn next_auto(ctx: &egui::Context, doc: &str, sheet: &Sheet, step: i32) -> String {
    let mut run: PinRun = ctx
        .memory(|m| m.data.get_temp(run_id(doc)))
        .unwrap_or_default();
    auto_designator(&designators(sheet), &mut run, step).0
}

/// X / Y pressed this frame without modifiers – (false, false) while a field has the keyboard (Tab pause edits).
pub fn xy_keys(ui: &egui::Ui) -> (bool, bool) {
    if ui.memory(|m| m.focused().is_some()) {
        return (false, false);
    }
    ui.input(|i| {
        let free = !i.modifiers.any();
        (
            free && i.key_pressed(egui::Key::X),
            free && i.key_pressed(egui::Key::Y),
        )
    })
}

/// X mirrors a horizontal orientation (0 <-> 2), Y a vertical one (1 <-> 3) – the rule of the directive (Q-171).
pub fn mirror_key(o: &mut u8, x: bool, y: bool) {
    if (x && o.is_multiple_of(2)) || (y && *o % 2 == 1) {
        *o = (*o + 2) % 4;
    }
}

/// Alt held while placing a pad, a via, a fill or a pin (RefEDA, P-pcb-0479, P-library-0091): the cursor moves only
/// horizontally or vertically from where Alt went down – the axis is picked by the first movement; releasing Alt frees
/// it again.
pub fn alt_axis(ui: &egui::Ui, doc: &str, tool: Option<&Tool>, c: Point) -> Point {
    let id = egui::Id::new(("alt_axis", doc));
    let on = matches!(
        tool,
        Some(Tool::BoardPad | Tool::BoardVia | Tool::BoardFill(_) | Tool::Pin(_))
    ) && ui.input(|i| i.modifiers.alt);
    if !on {
        ui.memory_mut(|m| m.data.remove::<(Point, u8)>(id));
        return c;
    }
    let held = ui.memory(|m| m.data.get_temp::<(Point, u8)>(id));
    let (state, out) = axis_step(held, c, c);
    ui.memory_mut(|m| m.data.insert_temp(id, state));
    out
}

/// One frame of the Alt axis lock: `held` is the state of the frame before (anchor, axis: 0 = not picked yet,
/// 1 = horizontal, 2 = vertical), `from` the anchor when Alt goes down now, `c` the wanted point. Returns the new
/// state and the point on the axis.
fn axis_step(held: Option<(Point, u8)>, from: Point, c: Point) -> ((Point, u8), Point) {
    let (a, mut axis) = held.unwrap_or((from, 0));
    if axis == 0 {
        let (dx, dy) = ((c.x - a.x).abs(), (c.y - a.y).abs());
        if dx != dy {
            axis = if dx > dy { 1 } else { 2 };
        }
    }
    let out = match axis {
        1 => Point::new(c.x, a.y),
        2 => Point::new(a.x, c.y),
        _ => a,
    };
    ((a, axis), out)
}

/// Alt held while objects are dragged on a board, or a pasted copy follows the pointer (Q-344): the move `d`
/// (already on the snap grid) changes only horizontally or vertically from `from`, the move of the frame before –
/// so Alt held from the press keeps the object's own row or column, and Alt pressed on the way keeps the row or
/// column reached there. The axis wins over a polar grid. Releasing Alt frees the move; Alt released in the very
/// frame of the mouse button that drops the objects still counts, so they do not jump on the drop.
pub fn drag_axis(ui: &egui::Ui, doc: &str, from: Option<Point>, d: Point) -> Point {
    let id = drag_axis_id(doc);
    let held = ui.memory(|m| m.data.get_temp::<(Point, u8)>(id));
    let on = ui.input(|i| {
        let button = egui::PointerButton::Primary;
        i.modifiers.alt
            || (held.is_some()
                && (i.pointer.button_released(button) || i.pointer.button_pressed(button)))
    });
    let Some(from) = from.filter(|_| on) else {
        end_drag_axis(ui, doc);
        return d;
    };
    let (state, out) = axis_step(held, from, d);
    ui.memory_mut(|m| m.data.insert_temp(id, state));
    out
}

/// No drag any more: the next one picks its own axis, also when Alt stays down in between.
pub fn end_drag_axis(ui: &egui::Ui, doc: &str) {
    ui.memory_mut(|m| m.data.remove::<(Point, u8)>(drag_axis_id(doc)));
}

fn drag_axis_id(doc: &str) -> egui::Id {
    egui::Id::new(("alt_axis_drag", doc))
}

/// Sheet / library canvas cursor, every frame after the grid and hot-spot snap: the Alt axis applied last (a hot spot
/// off the axis loses its red cross) and the pin session run dropped when Place › Pin is not active.
pub fn sheet_cursor(
    ui: &egui::Ui,
    doc: &str,
    tool: Option<&Tool>,
    cursor: &mut Option<Point>,
    hotspot: &mut Option<Point>,
) {
    if !matches!(tool, Some(Tool::Pin(_))) {
        ui.memory_mut(|m| m.data.remove::<PinRun>(run_id(doc)));
    }
    if let Some(c) = *cursor {
        let a = alt_axis(ui, doc, tool, c);
        if a != c {
            *cursor = Some(a);
            *hotspot = None;
        }
    }
}

/// The two ends of the floating pin: the cursor (location) and the electrical end (location + length in direction
/// `o`, as `SchObject::pin_end`).
pub fn preview_ends(c: Point, o: u8, len: tr_model::Coord) -> (Point, Point) {
    let d = match o & 3 {
        0 => Point::new(len, 0),
        1 => Point::new(0, len),
        2 => Point::new(-len, 0),
        _ => Point::new(0, -len),
    };
    (c, c + d)
}

/// The floating pin on the cursor: body from the location to the electrical end, a dot at the electrical end.
pub fn draw_preview(
    painter: &egui::Painter,
    view: &tr_render::View,
    c: Point,
    o: u8,
    len: tr_model::Coord,
    col: egui::Color32,
) {
    let (a, b) = preview_ends(c, o, len);
    let (a, b) = (view.to_screen(a), view.to_screen(b));
    painter.line_segment([a, b], (2.0, col));
    painter.circle_filled(b, 2.5, col);
}

/// Status bar while Place › Pin is active: the orientation, so X / Y / Space show a change off the canvas too.
pub fn hint(o: u8) -> String {
    format!(
        "Pin  {}° · click places · Space / Shift+Space rotate · X / Y mirror · Alt: axis · Tab properties · Esc finish",
        (o % 4) as u32 * 90
    )
}

/// An increment: a whole number from -1000 to 1000, not 0.
pub fn step_reason(t: &str) -> Result<i32, String> {
    match t.trim().parse::<i32>() {
        Ok(v) if v != 0 && v.abs() <= 1000 => Ok(v),
        _ => Err("an increment is a whole number from -1000 to 1000, not 0".into()),
    }
}

/// Paused Place › Pin Properties (Tab): the Designator Increment and Name Increment rows (inside the grid).
pub fn paused_rows(ui: &mut egui::Ui, d: &mut SheetPlaceDefaults) {
    let rows = [
        (
            "Designator Increment",
            "pl_pin_des_step",
            "Added to the number at the end of the designator after each pin; negative counts down",
            &mut d.pin_des_step,
        ),
        (
            "Name Increment",
            "pl_pin_name_step",
            "Added to the number at the end of the name after each pin; negative counts down",
            &mut d.pin_name_step,
        ),
    ];
    for (label, salt, hover, step) in rows {
        ui.label(label).on_hover_text(hover);
        if let Some(v) =
            crate::propfield::prop_value(ui, salt, &step.to_string(), label, step_reason)
        {
            *step = v;
        }
        ui.end_row();
    }
}

/// Selected-pin Properties: the Rotation row (0 / 90 / 180 / 270 Degrees, the low two bits of the orientation) – the pin
/// turns about its location, one undo step "Change Pin Rotation" (Q-342 step 2, review finding Q-342-p2-2).
pub fn rotation_row(
    ui: &mut egui::Ui,
    ed: &mut tr_edit::SheetEditor,
    o: &tr_model::sch::SchObject,
) {
    ui.label("Rotation");
    let mut rot = o.orientation & 3;
    egui::ComboBox::from_id_salt(("pin_rot", o.id.0))
        .selected_text(format!("{} Degrees", rot as u32 * 90))
        .show_ui(ui, |ui| {
            for k in 0..4u8 {
                ui.selectable_value(&mut rot, k, format!("{} Degrees", k as u32 * 90));
            }
        });
    if rot != o.orientation & 3 {
        ed.modify(o.id, "Change Pin Rotation", |x| {
            x.orientation = (x.orientation & !3) | rot
        });
    }
    ui.end_row();
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::sch::{SchId, SchObject};

    fn sheet(des: &[&str]) -> Sheet {
        let mut s = Sheet {
            file_name: "T.SchLib".into(),
            width: 0,
            height: 0,
            fonts: Vec::new(),
            snap_grid: 0,
            visible_grid: 0,
            area_color: 0,
            border: false,
            objects: Vec::new(),
            header: Default::default(),
            raw_header: None,
            additional: Vec::new(),
        };
        for (k, d) in des.iter().enumerate() {
            let mut p = SchObject::new(SchId(k as u32), SchKind::Pin);
            p.props.set("Designator", *d);
            s.objects.push(p);
        }
        s
    }

    #[test]
    fn step_name_moves_the_trailing_number_and_keeps_its_width() {
        assert_eq!(step_name("1", 1), "2");
        assert_eq!(step_name("7", -1), "6");
        assert_eq!(step_name("1", 2), "3");
        assert_eq!(step_name("A07", -2), "A05");
        assert_eq!(step_name("0", -1), "0");
        assert_eq!(stepped("0", -1), ("0".into(), true));
        assert_eq!(step_name("CLK", -3), "CLK");
        assert_eq!(next_place_name("ADDR09"), "ADDR10");
        assert_eq!(step_reason(" -5 "), Ok(-5));
        for bad in ["0", "1001", "-1001", "2147483648", "x", "1.5"] {
            assert!(step_reason(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn mirror_key_flips_only_the_matching_axis() {
        for (o, x, y, want) in [
            (0, true, false, 2),
            (2, true, false, 0),
            (1, true, false, 1),
            (3, true, false, 3),
            (1, false, true, 3),
            (3, false, true, 1),
            (0, false, true, 0),
            (2, false, true, 2),
        ] {
            let mut v = o;
            mirror_key(&mut v, x, y);
            assert_eq!(v, want, "o {o} x {x} y {y}");
        }
    }

    #[test]
    fn take_pin_names_steps_designator_and_name_separately() {
        // default steps (1): the old results – next free number, name follows it
        let mut s = sheet(&["1", "2"]);
        let mut d = SheetPlaceDefaults::default();
        let mut run = PinRun::new();
        let (des, name, msg) = take_pin_names(&mut d, &s, &mut run);
        assert_eq!((des.as_str(), name.as_str(), msg), ("3", "3", None));
        assert_eq!(
            d.pin_designator, None,
            "an automatic designator is never stored"
        );
        // designator step 2, typed name D7 with step -1: 3,5,7 / D7,D6,D5
        let mut s2 = sheet(&["1", "2"]);
        let mut run = PinRun::new();
        d.pin_des_step = 2;
        d.pin_name = Some("D7".into());
        d.pin_name_step = -1;
        let mut got = Vec::new();
        for _ in 0..3 {
            let (des, name, msg) = take_pin_names(&mut d, &s2, &mut run);
            assert_eq!(msg, None);
            s2 = sheet(&[designators(&s2), vec![des.as_str()]].concat());
            got.push((des, name));
        }
        let want = [("3", "D7"), ("5", "D6"), ("7", "D5")];
        assert_eq!(
            got.iter()
                .map(|(a, b)| (a.as_str(), b.as_str()))
                .collect::<Vec<_>>(),
            want
        );
        // Ctrl+Z removed pin 7: the next one follows 5 again
        s2 = sheet(&["1", "2", "3", "5"]);
        assert_eq!(take_pin_names(&mut d, &s2, &mut run).0, "7");
        // descending into an existing designator: placed, with a Messages line; and the 0 clamp
        s.objects.truncate(2);
        let mut run = vec!["2".to_string()];
        d.pin_des_step = -1;
        let (des, _, msg) = take_pin_names(&mut d, &s, &mut run);
        assert_eq!(des, "1");
        assert_eq!(
            msg.as_deref(),
            Some("Pin designator 1 is already used in this symbol")
        );
        let mut run = vec!["0".to_string()];
        let s0 = sheet(&["0"]);
        let (des, _, msg) = take_pin_names(&mut d, &s0, &mut run);
        assert_eq!(
            (des.as_str(), msg.as_deref()),
            ("0", Some("Pin designator 0 is already used in this symbol"))
        );
        let mut run = vec!["0".to_string()];
        d.pin_des_step = 1;
        d.pin_name = Some("N0".into());
        d.pin_name_step = -1;
        let (_, name, msg) = take_pin_names(&mut d, &s0, &mut run);
        assert_eq!((name.as_str(), msg.as_deref()), ("N0", Some(STOPS_AT_0)));
    }

    #[test]
    fn preview_reaches_the_electrical_end() {
        let c = Point::new(100, 200);
        assert_eq!(preview_ends(c, 0, 30), (c, Point::new(130, 200)));
        assert_eq!(preview_ends(c, 1, 30).1, Point::new(100, 230));
        assert_eq!(preview_ends(c, 2, 30).1, Point::new(70, 200));
        assert_eq!(preview_ends(c, 3, 30).1, Point::new(100, 170));
        let mut o = SchObject::new(SchId(1), SchKind::Pin);
        (o.location, o.pin_length, o.orientation) = (c, 30, 2);
        assert_eq!(preview_ends(c, 2, 30).1, o.pin_end());
        assert!(hint(2).starts_with("Pin  180°"));
    }

    #[test]
    fn axis_step_picks_the_axis_of_the_first_movement_and_keeps_it() {
        let (o, p) = (Point::ORIGIN, Point::new);
        // from the anchor: mostly right = horizontal, mostly up = vertical; later movement does not change it
        let (st, d) = axis_step(None, o, p(30, 10));
        assert_eq!((st, d), ((o, 1), p(30, 0)));
        assert_eq!(axis_step(Some(st), p(30, 0), p(40, 900)).1, p(40, 0));
        let (st, d) = axis_step(None, o, p(-10, -30));
        assert_eq!((st, d), ((o, 2), p(0, -30)));
        assert_eq!(axis_step(Some(st), p(0, -30), p(900, 5)).1, p(0, 5));
        // no movement, or exactly 45°: it waits at the anchor
        let (st, d) = axis_step(None, o, p(20, -20));
        assert_eq!((st, d), ((o, 0), o));
        assert_eq!(axis_step(Some(st), o, p(20, -21)), ((o, 2), p(0, -21)));
        // Alt down on the way: the row / column reached there; pressed again: a new anchor
        let a = p(100, 50);
        assert_eq!(axis_step(None, a, p(104, 70)), ((a, 2), p(100, 70)));
        assert_eq!(axis_step(None, p(7, 8), p(90, 9)), ((p(7, 8), 1), p(90, 8)));
    }
}
