//! QUEUE Q-308: the text fields of the Properties panel. A typed value is kept while the field has the keyboard and
//! applied on Enter, Tab or any other way of leaving the field (also when Ctrl+S, closing or Exit make it give up
//! the keyboard first, Q-212). A value the field cannot take ("12.5m" in Location X) used to vanish without a word;
//! [`prop_value`] now keeps the old value, marks the field (error border, one red line under it, the same text on
//! hover) and queues one Messages line naming the field, the object and the document. The note stays until the
//! field is edited again, a valid value is applied or the panel shows other objects / another document ([`begin`]).

use std::hash::{Hash, Hasher};

use egui::{Id, RichText, Ui};
use tr_model::units::Coord;

/// Longest length a field takes (10 m) – far beyond any sheet or board, short of overflowing the coordinates.
const MAX_LENGTH: Coord = 10_000 * tr_model::units::UNITS_PER_MM;

/// What the panel shows: the document and the selected object(s) – named in the Messages line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Scope {
    doc: String,
    object: String,
    key: u64,
}

/// Refused values of the panel (egui temp data): the notes under their fields and the Messages lines the app has
/// not taken yet.
#[derive(Clone, Debug, Default)]
struct Refusals {
    scope: Scope,
    /// (field, the note under it, its Messages line).
    notes: Vec<(Id, String, String)>,
    queue: Vec<String>,
}

fn refusals_id() -> Id {
    Id::new("tr_ui_prop_refusals")
}

fn with<R>(ctx: &egui::Context, f: impl FnOnce(&mut Refusals) -> R) -> R {
    ctx.data_mut(|d| f(d.get_temp_mut_or_default::<Refusals>(refusals_id())))
}

/// Start the fields of a schematic or library sheet: `doc` and the selection `sel` name the refused values; a
/// different document or selection than the last frame's drops the notes still shown.
pub(crate) fn begin_sheet(
    ctx: &egui::Context,
    doc: &str,
    sheet: &tr_model::sch::Sheet,
    sel: &[tr_model::sch::SchId],
) {
    let object = match sel {
        [] => "Document Options".to_string(),
        [id] => sheet
            .get(*id)
            .filter(|o| o.kind == tr_model::sch::SchKind::Component)
            .and_then(|o| {
                sheet
                    .children(o.id)
                    .find(|c| c.kind == tr_model::sch::SchKind::Designator)
                    .map(|c| c.text.clone())
            })
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| crate::sheet_obj_label(sheet, *id)),
        many => format!("{} objects", many.len()),
    };
    let mut h = std::collections::hash_map::DefaultHasher::new();
    sel.iter().map(|i| i.0).collect::<Vec<_>>().hash(&mut h);
    begin(ctx, doc, &object, h.finish());
}

/// Start the fields of the panel for `object` of `doc` (a path or a tab name); `key` tells selections with the same name apart.
pub(crate) fn begin(ctx: &egui::Context, doc: &str, object: &str, key: u64) {
    let scope = Scope {
        doc: crate::tab_name(doc).to_string(),
        object: object.to_string(),
        key,
    };
    with(ctx, |r| {
        if r.scope != scope {
            r.scope = scope;
            r.notes.clear();
        }
    });
}

/// The Messages lines of values refused since the last call (the app appends them to Messages once per frame).
pub(crate) fn take_messages(ctx: &egui::Context) -> Vec<String> {
    with(ctx, |r| std::mem::take(&mut r.queue))
}

/// Another project replaces the open one (Q-308 step 3): the Messages lines of the refused values whose notes are
/// still shown under their fields – the Messages of the replaced project are emptied, and these lines go into the
/// opened project's so a value typed right before File › Recent Projects / a dropped project is not refused
/// without a word. The notes end here (their panel is gone); lines not taken yet are not told twice.
pub(crate) fn take_shown(ctx: Option<&egui::Context>) -> Vec<String> {
    ctx.map_or_else(Vec::new, |ctx| with(ctx, shown_lines))
}

/// Ends a refusal line shown in another project than the one it is about (that project may hold the same names).
pub const BEFORE_OPEN: &str = " – in the project that was open before this one";

fn shown_lines(r: &mut Refusals) -> Vec<String> {
    r.queue.clear();
    r.notes
        .drain(..)
        .map(|(_, _, line)| format!("{line}{BEFORE_OPEN}"))
        .collect()
}

fn note_of(ctx: &egui::Context, id: Id) -> Option<String> {
    with(ctx, |r| {
        r.notes
            .iter()
            .find(|(i, _, _)| *i == id)
            .map(|(_, n, _)| n.clone())
    })
}

fn clear_note(ctx: &egui::Context, id: Id) {
    with(ctx, |r| r.notes.retain(|(i, _, _)| *i != id));
}

fn refuse(
    ctx: &egui::Context,
    id: Id,
    (field, object): (&str, Option<&str>),
    typed: &str,
    kept: &str,
    why: &str,
) {
    with(ctx, |r| {
        let note = format!("\"{typed}\" refused – {why}; kept {kept}");
        let line = format!(
            "[Warning] {field} of {} ({}): {note}",
            object.unwrap_or(&r.scope.object),
            r.scope.doc
        );
        r.queue.push(line.clone());
        r.notes.retain(|(i, _, _)| *i != id);
        r.notes.push((id, note, line));
    });
    ctx.request_repaint();
}

/// A text typed into an editor on the canvas (not a Properties field, Q-328) that `object` of `doc` cannot store:
/// queues the Messages line `[Warning] <field> of <object> (<doc>): "<typed>" refused – <why>; kept <kept>` and
/// returns the note the canvas shows next to the object. A long typed text is cut to 40 characters in both.
pub(crate) fn refuse_on_canvas(
    ctx: &egui::Context,
    doc: &str,
    (field, object): (&str, &str),
    typed: &str,
    kept: &str,
    why: &str,
) -> String {
    let short = |t: &str| {
        if t.chars().count() > 40 {
            format!("{}…", t.chars().take(40).collect::<String>())
        } else {
            t.to_string()
        }
    };
    let note = format!("\"{}\" refused – {why}; kept {}", short(typed), short(kept));
    with(ctx, |r| {
        r.queue.push(format!(
            "[Warning] {field} of {object} ({}): {note}",
            crate::tab_name(doc)
        ))
    });
    ctx.request_repaint();
    note
}

/// The bare text field: typing is kept while it has the keyboard (the panel is rebuilt every frame); leaving it
/// returns the new text when it differs from `value`.
fn edit(ui: &mut Ui, id: Id, value: &str, rows: usize) -> (Option<String>, egui::Response) {
    let mut buf = ui
        .data(|d| d.get_temp::<String>(id))
        .unwrap_or_else(|| value.to_string());
    let field = if rows > 1 {
        egui::TextEdit::multiline(&mut buf)
            .desired_rows(rows)
            .desired_width(180.0)
    } else {
        // 150 px, or narrower where a caller sets a smaller `text_edit_width` (Parameters grid, Q-340)
        egui::TextEdit::singleline(&mut buf).desired_width(ui.spacing().text_edit_width.min(150.0))
    };
    let r = ui.add(field.id(id.with("edit")));
    // keep the typed text until the field is left – not only while `has_focus()` says so: in the installed app on a
    // window without OS keyboard focus (e.g. under Xvfb) egui edits the field while reporting no focus
    if r.has_focus() || r.changed() || buf != value {
        ui.data_mut(|d| d.insert_temp(id, buf.clone()));
    }
    let mut out = None;
    if r.lost_focus() {
        ui.data_mut(|d| d.remove::<String>(id));
        if buf != value {
            out = Some(buf);
        }
    }
    (out, r)
}

/// A Properties text field bound to `value` (free text: every text is taken): Enter or leaving the field returns the
/// new text when it differs from `value`. Parsed values (lengths, angles, counts) use [`prop_value`] – a parsed
/// field built on this one would drop a value it cannot take without a word (Q-308).
pub(crate) fn prop_text(
    ui: &mut Ui,
    salt: impl Hash + std::fmt::Debug,
    value: &str,
) -> Option<String> {
    let id = ui.make_persistent_id(salt);
    edit(ui, id, value, 1).0
}

/// [`prop_text`] for a text that a record of a sheet or a symbol library stores ([`bar_reason`]); `field` is the row
/// label.
pub(crate) fn sheet_text(
    ui: &mut Ui,
    salt: impl Hash + std::fmt::Debug,
    value: &str,
    field: &str,
) -> Option<String> {
    let parse = |t: &str| bar_reason(t).map(|_| t.to_string());
    value_field(ui, salt, value, (field, None), 1, parse)
}

/// [`sheet_text`] with several lines.
pub(crate) fn sheet_lines(
    ui: &mut Ui,
    salt: impl Hash + std::fmt::Debug,
    value: &str,
    field: &str,
) -> Option<String> {
    let parse = |t: &str| bar_reason(t).map(|_| t.to_string());
    value_field(ui, salt, value, (field, None), 3, parse)
}

/// A Properties field holding a parsed value (a length, a number): `parse` turns the committed text into the value
/// or says in a few words why it cannot (`Err`). `field` is the row label ("Location X"). A refused text keeps
/// `value` and shows why under the field and in Messages.
pub(crate) fn prop_value<T>(
    ui: &mut Ui,
    salt: impl Hash + std::fmt::Debug,
    value: &str,
    field: &str,
    parse: impl FnOnce(&str) -> Result<T, String>,
) -> Option<T> {
    prop_value_of(ui, salt, value, (field, None), parse)
}

/// [`prop_value`] for a field outside the Properties panel (a window such as the grid editor): `object` names what
/// the field belongs to in the Messages line instead of the panel's selection.
pub(crate) fn prop_value_of<T>(
    ui: &mut Ui,
    salt: impl Hash + std::fmt::Debug,
    value: &str,
    (field, object): (&str, Option<&str>),
    parse: impl FnOnce(&str) -> Result<T, String>,
) -> Option<T> {
    value_field(ui, salt, value, (field, object), 1, parse)
}

fn value_field<T>(
    ui: &mut Ui,
    salt: impl Hash + std::fmt::Debug,
    value: &str,
    (field, object): (&str, Option<&str>),
    rows: usize,
    parse: impl FnOnce(&str) -> Result<T, String>,
) -> Option<T> {
    let id = ui.make_persistent_id(salt);
    let ctx = ui.ctx().clone();
    let body = |ui: &mut Ui| {
        let (typed, r) = edit(ui, id, value, rows);
        if r.changed() {
            clear_note(&ctx, id);
        }
        let note = note_of(&ctx, id);
        if let Some(n) = &note {
            let err = crate::theme::palette(&ctx).err;
            ui.painter().rect_stroke(
                r.rect,
                2.0,
                egui::Stroke::new(1.5, err),
                egui::StrokeKind::Outside,
            );
            r.on_hover_text(n.as_str());
            ui.add(egui::Label::new(RichText::new(n.as_str()).small().color(err)).wrap());
        }
        let typed = typed?;
        match parse(&typed) {
            Ok(v) => {
                clear_note(&ctx, id);
                Some(v)
            }
            Err(why) => {
                refuse(&ctx, id, (field, object), &typed, value, &why);
                None
            }
        }
    };
    if note_of(&ctx, id).is_some() {
        ui.vertical(|ui| {
            ui.set_max_width(220.0);
            body(ui)
        })
        .inner
    } else {
        body(ui)
    }
}

/// A length typed into a field (see [`crate::parse_length`]: number, optional unit, bare number in `default_unit`)
/// or why it is not one: empty, not a number, unknown unit, too large. Negative lengths are taken (a location may
/// be below 0) – range limits are the caller's, in its own words.
pub fn length_reason(text: &str, default_unit: Coord) -> Result<Coord, String> {
    let t = text.trim();
    if t.is_empty() {
        return Err("empty – type a length, e.g. 100mil or 2.54mm".into());
    }
    if let Some(v) = crate::parse_length(t, default_unit) {
        return if v.unsigned_abs() > MAX_LENGTH.unsigned_abs() {
            Err("too large – at most 10000mm".into())
        } else {
            Ok(v)
        };
    }
    let s = t.replace(',', ".");
    let split = s
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+')))
        .unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    if !num.is_empty() && num.parse::<f64>().is_ok_and(f64::is_finite) {
        Err(format!(
            "unknown unit \"{}\" – use mm, mil, in or um",
            unit.trim()
        ))
    } else {
        Err("not a number – type e.g. 100mil or 2.54mm".into())
    }
}

/// `Ok(v)` when `v` is above 0, else the refusal reason (sizes, grids).
pub fn above_zero(v: Coord) -> Result<Coord, String> {
    if v > 0 {
        Ok(v)
    } else {
        Err("must be above 0".into())
    }
}

/// A length typed into a board field: mm unless a unit is typed, snapped to the resolution of the board file.
pub fn board_length_reason(text: &str) -> Result<Coord, String> {
    length_reason(text, tr_model::units::UNITS_PER_MM).map(crate::route::file_len)
}

/// A track, arc or slice width typed on the board: above 0, at most 100 mm.
pub fn width_reason(text: &str) -> Result<Coord, String> {
    board_length_reason(text).and_then(len_check(
        |v| v > 0 && v <= tr_model::units::mm(100.0),
        "must be above 0 and at most 100mm",
    ))
}

/// The depth of a cavity: 0 to 10 mm.
pub fn cavity_height_reason(text: &str) -> Result<Coord, String> {
    board_length_reason(text).and_then(len_check(
        |v| (0..=tr_model::units::mm(10.0)).contains(&v),
        "must be 0 to 10mm",
    ))
}

/// A width, gap or arc radius of differential pair routing: above 0, at most `max_mm`.
pub fn pair_length_reason(text: &str, max_mm: f64) -> Result<Coord, String> {
    length_reason(text, tr_model::units::UNITS_PER_MM).and_then(len_check(
        |v| v > 0 && v <= tr_model::units::mm(max_mm),
        format!("must be above 0 and at most {max_mm}mm"),
    ))
}

/// The length of a pin being placed: 1 to 10000 mil (mil unless a unit is typed).
pub fn pin_length_reason(text: &str) -> Result<Coord, String> {
    length_reason(text, tr_model::units::UNITS_PER_MIL).and_then(len_check(
        |v| (tr_model::units::mil(1.0)..=tr_model::units::mil(10000.0)).contains(&v),
        "must be 1mil to 10000mil",
    ))
}

/// The "Rotation" field of one object: any angle in degrees ([`angle_reason`]).
pub(crate) fn rotation(ui: &mut Ui, salt: impl Hash + std::fmt::Debug, value: &str) -> Option<f64> {
    prop_value(ui, salt, value, "Rotation", angle_reason)
}

/// A range limit of one length field in its own words: `Ok(v)` when `ok(v)`, else `why`.
pub fn len_check(
    ok: impl FnOnce(Coord) -> bool,
    why: impl Into<String>,
) -> impl FnOnce(Coord) -> Result<Coord, String> {
    move |v| if ok(v) { Ok(v) } else { Err(why.into()) }
}

/// A range limit of one number field (angle, area) in its own words: `Ok(v)` when `ok(v)`, else `why`.
pub fn num_check(
    ok: impl FnOnce(f64) -> bool,
    why: impl Into<String>,
) -> impl FnOnce(f64) -> Result<f64, String> {
    move |v| if ok(v) { Ok(v) } else { Err(why.into()) }
}

/// A plain number typed into a field, with or without its `suffix` ("°", "%", "mm²"; decimal comma taken), or why
/// it is not one; `hint` says what to type.
pub fn number_reason(text: &str, suffix: &str, hint: &str) -> Result<f64, String> {
    let t = text.trim();
    let t = t.strip_suffix(suffix).unwrap_or(t).trim().replace(',', ".");
    if t.is_empty() {
        return Err(format!("empty – {hint}"));
    }
    match t.parse::<f64>() {
        Ok(v) if v.is_finite() => Ok(v),
        _ => Err(format!("not a number – {hint}")),
    }
}

/// An angle in degrees typed into a field ("45", "45°", "-12,5") or why it is not one. Any finite angle is taken –
/// the field turns it into its own range.
pub fn angle_reason(text: &str) -> Result<f64, String> {
    number_reason(text, "°", "type an angle in degrees, e.g. 45")
}

/// A whole number from 0 to `max` typed into a field, with or without its `suffix`, or why it is not one.
pub fn count_reason(text: &str, suffix: &str, max: u32) -> Result<u32, String> {
    let t = text.trim();
    let t = t.strip_suffix(suffix).unwrap_or(t).trim();
    if t.is_empty() {
        return Err(format!("empty – type a whole number from 0 to {max}"));
    }
    match t.parse::<u32>() {
        Ok(v) if v <= max => Ok(v),
        Ok(_) => Err(format!("too large – at most {max}")),
        Err(_) => Err(format!("not a whole number from 0 to {max}")),
    }
}

/// The field of several objects: "*" (shown while their values differ) typed or left is no change (`Ok(None)`),
/// any other text goes through `parse`.
pub fn unless_star<T>(
    text: &str,
    parse: impl FnOnce(&str) -> Result<T, String>,
) -> Result<Option<T>, String> {
    if text.trim() == "*" {
        Ok(None)
    } else {
        parse(text).map(Some)
    }
}

/// Start the fields of the board panel: `sel` / `dims` (selected objects and dimensions) name the refused values.
pub(crate) fn begin_board(
    ctx: &egui::Context,
    doc: &str,
    board: &tr_model::Board,
    sel: Option<&Vec<tr_model::ObjectId>>,
    dims: &[usize],
) {
    let sel = sel.map_or(&[][..], |v| v.as_slice());
    let object = match (sel, dims) {
        ([], []) => "Board".to_string(),
        ([id], []) => crate::board_obj_label(board, *id),
        ([], [_]) => "Dimension".to_string(),
        _ => format!("{} objects", sel.len() + dims.len()),
    };
    let mut h = std::collections::hash_map::DefaultHasher::new();
    sel.iter().map(|i| i.0).collect::<Vec<_>>().hash(&mut h);
    dims.hash(&mut h);
    begin(ctx, doc, &object, h.finish());
}

/// What a free-text field can store (Q-327): the file records of names, designators and strings cannot hold every
/// text. Each field keeps the limits it had; [`text_reason`] says which one a typed text breaks instead of
/// dropping it without a word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextLimits {
    /// an empty text is taken (a class name that is cleared)
    pub empty: bool,
    /// longest text in characters (`usize::MAX` = no limit)
    pub max: usize,
    /// "|" is refused (it separates the fields of a record)
    pub no_pipe: bool,
    /// a text starting with "." is refused (".Designator" and the like are special strings)
    pub no_dot: bool,
    /// only Latin-1 characters and no NUL (a font name stored as a byte string)
    pub latin1: bool,
    /// only characters of Windows-1252 (a pad designator: the board file has no other place for it)
    pub code_page: bool,
}

impl TextLimits {
    /// A value a sheet record can hold: everything but a "|", empty and long texts too.
    pub(crate) const VALUE: Self = Self {
        empty: true,
        no_pipe: true,
        ..Self::NOT_EMPTY
    };
    /// These limits for a text of the sheet or symbol being worked on ([`bar_reason`]).
    pub fn on_sheet(self) -> Self {
        Self {
            no_pipe: self.no_pipe || !keeps_bar(),
            ..self
        }
    }
    /// Not empty, nothing else checked.
    pub const NOT_EMPTY: Self = Self {
        empty: false,
        max: usize::MAX,
        no_pipe: false,
        no_dot: false,
        latin1: false,
        code_page: false,
    };
    /// A name or designator of a record: not empty, at most 255 characters, no "|".
    pub const NAME: Self = Self {
        max: 255,
        no_pipe: true,
        ..Self::NOT_EMPTY
    };
    /// A pad designator: not empty, at most 255 characters of Windows-1252.
    pub const PAD_NAME: Self = Self {
        max: 255,
        code_page: true,
        ..Self::NOT_EMPTY
    };
    /// A string of a record: not empty, at most 255 characters ("|" is kept).
    pub const STRING: Self = Self {
        max: 255,
        ..Self::NOT_EMPTY
    };
    /// A board string: not empty, at most 255 characters, not a special string starting with ".".
    pub const BOARD_STRING: Self = Self {
        no_dot: true,
        ..Self::STRING
    };
    /// A net class / pair class / label name: may be cleared, at most 255 characters, no "|".
    pub const CLASS_NAME: Self = Self {
        empty: true,
        ..Self::NAME
    };
    /// The text of a text frame: not empty, at most 8000 characters, no "|".
    pub const TEXT_FRAME: Self = Self {
        max: 8000,
        ..Self::NAME
    };
    /// A font name: not empty, no "|", Latin-1 only.
    pub const FONT_NAME: Self = Self {
        no_pipe: true,
        latin1: true,
        ..Self::NOT_EMPTY
    };
    /// A designator / comment of a board part: not empty, not a special string.
    pub const BOARD_NAME: Self = Self {
        no_dot: true,
        ..Self::NOT_EMPTY
    };
    /// A polygon pour name: not empty, no "|".
    pub const POUR_NAME: Self = Self {
        no_pipe: true,
        ..Self::NOT_EMPTY
    };
}

const NO_BAR: &str = "\"|\" cannot be stored (it separates the fields of the file record)";

/// A `.kicad_sch` file keeps a "|", the records of the other sheets and symbol libraries end the text there.
fn keeps_bar() -> bool {
    tr_model::units::file_unit() == tr_model::units::FILE_UNIT_KICAD
}

/// Why the document being worked on cannot store `text` in a sheet object: it holds a "|".
pub fn bar_reason(text: &str) -> Result<(), String> {
    if text.contains('|') && !keeps_bar() {
        return Err(NO_BAR.into());
    }
    Ok(())
}

/// [`text_reason`] for a field that may show several objects (`many`): there "*" (their values differ) is no
/// change (`Ok(None)`), see [`unless_star`].
pub fn text_of_many(text: &str, many: bool, limits: TextLimits) -> Result<Option<String>, String> {
    if many {
        unless_star(text, |t| text_reason(t, limits))
    } else {
        text_reason(text, limits).map(Some)
    }
}

/// `text` when a field with `limits` can store it, else why not in a few words (empty, too long, "|", a leading
/// ".", a character outside Latin-1).
pub fn text_reason(text: &str, limits: TextLimits) -> Result<String, String> {
    let n = text.chars().count();
    if !limits.empty && text.is_empty() {
        Err("the field cannot be empty – type a text".into())
    } else if n > limits.max {
        Err(format!("{n} characters – at most {}", limits.max))
    } else if limits.no_pipe && text.contains('|') {
        Err(NO_BAR.into())
    } else if limits.no_dot && text.starts_with('.') {
        Err("a text starting with \".\" is a special string (.Designator, .Comment …)".into())
    } else if limits.latin1 && text.chars().any(|c| c == '\0' || c as u32 > 0xFF) {
        Err("only Latin-1 characters can be stored".into())
    } else if let Some(c) =
        (text.chars()).find(|c| limits.code_page && !tr_io_refeda::records::in_code_page(*c))
    {
        Err(format!("{c:?} cannot be stored in a pad designator"))
    } else {
        Ok(text.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::units::{mil, mm, UNITS_PER_MIL};

    #[test]
    fn a_project_change_takes_the_lines_of_the_shown_notes_once() {
        let mut r = Refusals::default();
        let line = "[Warning] Location X of R1 (Child.SchDoc): \"12.5m\" refused".to_string();
        r.notes
            .push((Id::new("x"), "\"12.5m\" refused".into(), line.clone()));
        r.queue.push(line.clone());
        assert_eq!(shown_lines(&mut r), vec![format!("{line}{BEFORE_OPEN}")]);
        assert!(r.queue.is_empty(), "the same line is not told again");
        assert!(shown_lines(&mut r).is_empty(), "the notes ended");
    }

    #[test]
    fn a_length_with_a_known_unit_or_none_is_taken() {
        assert_eq!(length_reason("2.54mm", UNITS_PER_MIL), Ok(mm(2.54)));
        assert_eq!(length_reason(" 100 ", UNITS_PER_MIL), Ok(mil(100.0)));
        assert_eq!(length_reason("1,5mm", UNITS_PER_MIL), Ok(mm(1.5)));
    }

    #[test]
    fn a_negative_length_is_taken() {
        assert_eq!(length_reason("-100mil", UNITS_PER_MIL), Ok(mil(-100.0)));
    }

    #[test]
    fn an_unknown_unit_is_named() {
        let e = length_reason("12.5m", UNITS_PER_MIL).unwrap_err();
        assert!(e.starts_with("unknown unit \"m\""), "{e}");
    }

    #[test]
    fn text_without_a_number_is_not_a_number() {
        for t in ["abc", "-", "mm", "1.2.3mm"] {
            let e = length_reason(t, UNITS_PER_MIL).unwrap_err();
            assert!(e.starts_with("not a number"), "{t}: {e}");
        }
    }

    #[test]
    fn an_empty_field_is_refused_as_empty() {
        assert!(length_reason("  ", UNITS_PER_MIL)
            .unwrap_err()
            .starts_with("empty"));
    }

    #[test]
    fn a_length_beyond_ten_metres_is_too_large() {
        assert!(length_reason("10001mm", UNITS_PER_MIL)
            .unwrap_err()
            .starts_with("too large"));
        assert_eq!(length_reason("10000mm", UNITS_PER_MIL), Ok(mm(10_000.0)));
    }

    #[test]
    fn a_board_length_is_in_mm_unless_a_unit_is_typed() {
        assert_eq!(
            board_length_reason("0.2"),
            Ok(crate::route::file_len(tr_model::units::mm(0.2)))
        );
        assert_eq!(board_length_reason("10mil"), Ok(tr_model::units::mil(10.0)));
        let why = board_length_reason("0.2xx").unwrap_err();
        assert!(why.starts_with("unknown unit \"xx\""), "{why}");
    }

    #[test]
    fn the_named_board_limits_say_their_range() {
        assert_eq!(width_reason("0.2"), board_length_reason("0.2"));
        assert_eq!(
            width_reason("0"),
            Err("must be above 0 and at most 100mm".to_string())
        );
        assert_eq!(
            width_reason("101"),
            Err("must be above 0 and at most 100mm".to_string())
        );
        assert_eq!(cavity_height_reason("0"), Ok(0));
        assert_eq!(
            cavity_height_reason("10.5"),
            Err("must be 0 to 10mm".to_string())
        );
        assert_eq!(
            pair_length_reason("11", 10.0),
            Err("must be above 0 and at most 10mm".to_string())
        );
        assert_eq!(
            pair_length_reason("0.15", 10.0),
            Ok(tr_model::units::mm(0.15))
        );
        assert_eq!(pin_length_reason("300"), Ok(tr_model::units::mil(300.0)));
        assert_eq!(
            pin_length_reason("0"),
            Err("must be 1mil to 10000mil".to_string())
        );
    }

    #[test]
    fn a_range_limit_says_its_own_words() {
        let hole = tr_model::units::mm(0.3);
        let larger = |v| len_check(|v| v > hole, "must be larger than the hole")(v);
        assert_eq!(
            larger(tr_model::units::mm(0.6)),
            Ok(tr_model::units::mm(0.6))
        );
        assert_eq!(
            larger(hole),
            Err("must be larger than the hole".to_string())
        );
        assert_eq!(
            num_check(|v| v > 0.0, "must be above 0")(0.0),
            Err("must be above 0".to_string())
        );
    }

    #[test]
    fn an_angle_is_taken_with_or_without_the_degree_sign() {
        assert_eq!(angle_reason("45"), Ok(45.0));
        assert_eq!(angle_reason(" 45° "), Ok(45.0));
        assert_eq!(angle_reason("-12,5"), Ok(-12.5));
        assert_eq!(angle_reason("450"), Ok(450.0));
    }

    #[test]
    fn text_that_is_no_angle_is_refused() {
        assert!(angle_reason("").unwrap_err().starts_with("empty"));
        assert!(angle_reason("abc").unwrap_err().starts_with("not a number"));
        assert!(angle_reason("45deg")
            .unwrap_err()
            .starts_with("not a number"));
        assert!(angle_reason("inf").unwrap_err().starts_with("not a number"));
    }

    #[test]
    fn a_count_is_a_whole_number_up_to_its_limit() {
        assert_eq!(count_reason("50%", "%", 100), Ok(50));
        assert_eq!(count_reason("0", "%", 100), Ok(0));
        assert!(count_reason("101", "%", 100)
            .unwrap_err()
            .starts_with("too large"));
        assert!(count_reason("12.5", "%", 100)
            .unwrap_err()
            .starts_with("not a whole number"));
        assert!(count_reason("-1", "%", 100)
            .unwrap_err()
            .starts_with("not a whole number"));
        assert!(count_reason("", "%", 100).unwrap_err().starts_with("empty"));
    }

    #[test]
    fn a_star_left_in_a_field_of_several_objects_changes_nothing() {
        assert_eq!(unless_star("*", angle_reason), Ok(None));
        assert_eq!(unless_star(" * ", angle_reason), Ok(None));
        assert_eq!(unless_star("90", angle_reason), Ok(Some(90.0)));
        assert!(unless_star("x", angle_reason).is_err());
    }

    #[test]
    fn zero_and_below_are_not_above_zero() {
        assert_eq!(above_zero(1), Ok(1));
        assert!(above_zero(0).is_err());
        assert!(above_zero(-5).is_err());
    }

    #[test]
    fn a_text_says_which_limit_it_breaks() {
        assert_eq!(text_reason("R1", TextLimits::NAME), Ok("R1".into()));
        let e = text_reason("", TextLimits::NAME).unwrap_err();
        assert!(e.starts_with("the field cannot be empty"), "{e}");
        let long = "x".repeat(256);
        assert_eq!(
            text_reason(&long, TextLimits::NAME).unwrap_err(),
            "256 characters – at most 255"
        );
        assert!(text_reason(&"x".repeat(255), TextLimits::NAME).is_ok());
        let e = text_reason("A|B", TextLimits::NAME).unwrap_err();
        assert!(e.starts_with("\"|\" cannot be stored"), "{e}");
        assert_eq!(text_reason("A|B", TextLimits::STRING), Ok("A|B".into()));
        let e = text_reason(".Designator", TextLimits::BOARD_STRING).unwrap_err();
        assert!(e.contains("special string"), "{e}");
        let font = TextLimits {
            latin1: true,
            ..TextLimits::NAME
        };
        assert!(text_reason("Ärial", font).is_ok());
        assert!(text_reason("Ar\u{0100}al", font)
            .unwrap_err()
            .contains("Latin-1"));
        let class = TextLimits {
            empty: true,
            ..TextLimits::NAME
        };
        assert_eq!(text_reason("", class), Ok(String::new()));
        let pad = TextLimits::PAD_NAME;
        assert_eq!(text_reason("Ž1", pad), Ok("Ž1".into()));
        let e = text_reason("Ω1", pad).unwrap_err();
        assert_eq!(e, "'Ω' cannot be stored in a pad designator");
    }
}
