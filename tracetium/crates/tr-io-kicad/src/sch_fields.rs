//! What an edit changed on a sheet object, and the fields of a symbol as lists of their own: the part of
//! [`crate::sch_write`] that decides that no change is lost without a word.
//!
//! [`differences`] takes every member of the model object apart by name, so a member added to the model later does
//! not compile here until somebody decides whether the file can hold it. A change no handler of the writer knows
//! is refused by its name; what a KiCad sheet has no place for and what is not part of the drawing (the lock of a
//! field, the grids) is saved without it and said in [`crate::sch_write::Patched::notes`].
//!
//! Fields: a symbol's `(property "name" "value" …)` can be renamed, deleted and added. The fields every symbol has
//! (reference, value, footprint, datasheet and, from format 8.0 on, description) keep their names and stay. A new
//! field is a copy of the list of a field of the same visibility, so it is written in the dialect of its file.

use crate::sch_read::{field_base, field_hidden, Link, Placement, SheetFile};
use crate::sch_write::{INSTANCES_IN_SYMBOL, NEW_DIALECT};
use crate::sexpr::Node;
use tr_model::sch::{SchId, SchKind, SchObject, Sheet};

/// The property keys the editor keeps beside a typed member of the object (which [`differences`] compares).
const TYPED_KEYS: [&str; 20] = [
    "AreaColor",
    "Color",
    "CurrentPartId",
    "Designator",
    "Electrical",
    "FontID",
    "IsHidden",
    "IsSolid",
    "Justification",
    "LineWidth",
    "Location.X",
    "Location.Y",
    "Name",
    "Orientation",
    "OwnerIndex",
    "OwnerPartId",
    "RECORD",
    "ShowName",
    "Style",
    "Text",
];

/// The locks of the editor: session settings on a KiCad sheet, which has no key for them.
const LOCK_KEYS: [&str; 2] = ["DesignatorLocked", "PartIDLocked"];

/// What an edit changed on one object.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Changes {
    /// Members of the object, by the word a refusal names them with.
    pub members: Vec<&'static str>,
    /// Keys of its property list that no member stands for.
    pub keys: Vec<String>,
    /// A lock was set or taken off.
    pub lock: bool,
}

/// What differs between the read and the edited object (what no handler writes included).
pub(crate) fn differences(b: &SchObject, e: &SchObject) -> Changes {
    // every member by name: a new one must be compared below or listed here with the reason why not
    let SchObject {
        id: _,      // the position in the list
        kind: _,    // no edit changes it
        raw: _,     // the record of another file format
        deleted: _, // handled before
        owner,
        owner_part,
        owner_display_mode,
        location,
        corner,
        points,
        radius,
        radius2,
        start_angle,
        end_angle,
        color,
        area_color,
        solid,
        line_width,
        text,
        name,
        font_id,
        orientation,
        justification,
        hidden,
        mirrored,
        current_part,
        part_count,
        display_mode,
        pin_length,
        electrical,
        show_name,
        show_designator,
        locked,
        param_name_shown,
        style,
        props,
    } = e;
    // a label and a pin of a sheet symbol hold one string twice; the text is what is written
    let one_string = matches!(
        e.kind,
        SchKind::NetLabel
            | SchKind::Port
            | SchKind::PowerPort
            | SchKind::Label
            | SchKind::SheetEntry
    );
    // the radius of a pin of a sheet symbol is its distance along the side: part of its position
    let distance = e.kind == SchKind::SheetEntry && b.radius != *radius;
    let members: Vec<&'static str> = [
        (b.location != *location || distance, "position"),
        (b.points != *points, "points"),
        (b.corner != *corner, "size"),
        (b.text != *text, "text"),
        (b.name != *name && !(one_string && name == text), "name"),
        (b.orientation != *orientation, "rotation"),
        (b.mirrored != *mirrored, "mirror"),
        (b.hidden != *hidden, "visibility"),
        (b.current_part != *current_part, "unit"),
        (b.display_mode != *display_mode, "body style"),
        (b.style != *style, "style"),
        (b.justification != *justification, "justification"),
        (b.font_id != *font_id, "font"),
        (b.color != *color || b.area_color != *area_color, "colour"),
        (b.line_width != *line_width, "line width"),
        (
            (b.radius != *radius && !distance) || b.radius2 != *radius2,
            "radius",
        ),
        (
            b.start_angle != *start_angle || b.end_angle != *end_angle,
            "arc angles",
        ),
        (b.solid != *solid, "fill"),
        (b.pin_length != *pin_length, "pin length"),
        (b.electrical != *electrical, "electrical type"),
        (
            b.show_name != *show_name || b.show_designator != *show_designator,
            "shown pin texts",
        ),
        (b.param_name_shown != *param_name_shown, "shown field name"),
        (b.part_count != *part_count, "number of units"),
        (
            b.owner != *owner
                || b.owner_part != *owner_part
                || b.owner_display_mode != *owner_display_mode,
            "owner",
        ),
    ]
    .into_iter()
    .filter_map(|(differs, word)| differs.then_some(word))
    .collect();

    let is_one_of = |list: &[&str], key: &str| list.iter().any(|k| k.eq_ignore_ascii_case(key));
    let mut keys: Vec<String> = Vec::new();
    let mut lock = b.locked != *locked;
    for (key, _) in b.props.0.iter().chain(&props.0) {
        if b.props.get(key) == props.get(key) || keys.iter().any(|k| k.eq_ignore_ascii_case(key)) {
            continue;
        }
        if is_one_of(&LOCK_KEYS, key) {
            lock = true;
        } else if members.is_empty() || !is_one_of(&TYPED_KEYS, key) {
            keys.push(key.clone());
        }
    }
    Changes {
        members,
        keys,
        lock,
    }
}

/// Is the change `member` of a drawn pin or graphic of a symbol one that turning or moving the symbol makes?
pub(crate) fn follows_its_symbol(kind: SchKind, member: &str) -> bool {
    match member {
        "position" | "points" | "size" => true,
        "rotation" => matches!(kind, SchKind::Pin | SchKind::PowerPort | SchKind::Label),
        "arc angles" => kind == SchKind::Arc,
        _ => false,
    }
}

/// Changes of the sheet itself: `Err` = what a save would lose, `Ok(true)` = only the grids of the editor changed.
pub(crate) fn sheet_changes(
    base: &Sheet,
    edited: &Sheet,
    record: &Changes,
) -> Result<bool, String> {
    let is_grid = |key: &String| key.to_ascii_lowercase().contains("grid");
    let mut lost: Vec<String> = record.members.iter().map(|m| m.to_string()).collect();
    if (base.width, base.height) != (edited.width, edited.height) {
        lost.push("size".into());
    }
    if base.area_color != edited.area_color || base.border != edited.border {
        lost.push("look".into());
    }
    if record.lock {
        lost.push("lock".into());
    }
    lost.extend(record.keys.iter().filter(|k| !is_grid(k)).cloned());
    if lost.is_empty() {
        Ok(record.keys.iter().any(is_grid))
    } else {
        Err(format!("sheet options: changed {}", lost.join(", ")))
    }
}

/// Is `o` a field of a symbol of `sheet`?
pub(crate) fn is_symbol_field(sheet: &Sheet, o: &SchObject) -> bool {
    matches!(o.kind, SchKind::Designator | SchKind::Parameter)
        && o.owner.is_some_and(|c| {
            sheet
                .objects
                .get(c.0 as usize)
                .is_some_and(|c| c.kind == SchKind::Component)
        })
}

/// A field every symbol of this format has, by the name the model gives it.
fn mandatory(version: u32, o: &SchObject) -> bool {
    o.kind == SchKind::Designator
        || matches!(o.name.as_str(), "Comment" | "Footprint" | "Datasheet")
        || (version >= NEW_DIALECT && o.name == "Description")
}

/// Names that mean a field every symbol has – to the file or to the model.
const TAKEN_NAMES: [&str; 7] = [
    "Reference",
    "Value",
    "Footprint",
    "Datasheet",
    "Description",
    "Designator",
    "Comment",
];

/// Can the field `o` be called what it is called now? `Err` = the reason why not.
fn name_fits(edited: &Sheet, o: &SchObject) -> Result<(), String> {
    let name = o.name.as_str();
    if name.trim().is_empty() {
        return Err("a field needs a name".into());
    }
    if name.trim() != name || name.chars().any(char::is_control) {
        return Err(format!(
            "the field name {name:?} starts or ends with a space or holds a line break"
        ));
    }
    if TAKEN_NAMES.iter().any(|t| t.eq_ignore_ascii_case(name)) {
        return Err(format!(
            "\"{name}\" is the name of a field every symbol has"
        ));
    }
    if name.starts_with("ki_") {
        return Err(format!(
            "\"{name}\": names that start with \"ki_\" belong to the program itself"
        ));
    }
    let twice = edited.objects.iter().any(|c| {
        !c.deleted
            && c.id != o.id
            && c.owner == o.owner
            && c.kind == SchKind::Parameter
            && c.name.eq_ignore_ascii_case(name)
    });
    if twice {
        return Err(format!("its symbol has another field \"{name}\""));
    }
    Ok(())
}

/// Does a design variant stored with the symbol speak about its field `name`?
fn in_a_variant(symbol: &Node, src: &str, name: &str) -> bool {
    fn walk(n: &Node, src: &str, name: &str, inside: bool) -> bool {
        let inside = inside || n.is(src, "variant");
        n.args().iter().any(|c| {
            if c.is_list() {
                walk(c, src, name, inside)
            } else {
                inside && c.value(src).as_deref() == Some(name)
            }
        })
    }
    symbol
        .child(src, "instances")
        .is_some_and(|i| walk(i, src, name, false))
}

/// Can the field `b` of the list `symbol` leave it (deleted, or under this name)?
fn may_leave(version: u32, b: &SchObject, symbol: &Node, src: &str) -> Result<(), String> {
    if mandatory(version, b) {
        return Err("it belongs to its symbol – every symbol keeps this field and its name".into());
    }
    if in_a_variant(symbol, src, &b.name) {
        return Err("a design variant of its symbol uses this field – not saved yet".into());
    }
    Ok(())
}

/// The field `b`, called `e.name` now: the name argument of its list `item` of `symbol`.
pub(crate) fn rename(
    version: u32,
    edited: &Sheet,
    b: &SchObject,
    e: &SchObject,
    symbol: &mut Node,
    item: u32,
    src: &str,
) -> Result<(), String> {
    may_leave(version, b, symbol, src)
        .and_then(|()| name_fits(edited, e))
        .map_err(|why| format!("renamed to \"{}\": {why}", e.name))?;
    let field = symbol
        .items_mut()
        .and_then(|c| c.get_mut(item as usize))
        .ok_or("its list is missing")?;
    let at = field_base(field, src);
    if field.set_arg(at, &e.name) {
        Ok(())
    } else {
        Err("the field has no name argument".into())
    }
}

/// Can the field `b` of the list `symbol` be taken out?
pub(crate) fn can_delete(
    version: u32,
    b: &SchObject,
    symbol: Option<&Node>,
    src: &str,
) -> Result<(), String> {
    if version < INSTANCES_IN_SYMBOL {
        return Err("fields of a file in the 6.0 format are numbered – not saved yet".into());
    }
    may_leave(
        version,
        b,
        symbol.ok_or("its symbol's list is missing")?,
        src,
    )
}

/// The list of the new field `e` of the symbol at root index `root`, still without its place: a copy of a list of
/// the same visibility, of the same symbol first.
fn copied_list(file: &SheetFile, e: &SchObject, root: u32) -> Option<Node> {
    let src = file.doc.src();
    let roots = file.doc.root()?.items();
    let own = roots.get(root as usize);
    let model = own
        .into_iter()
        .chain(roots.iter().filter(|n| n.is(src, "symbol")))
        .flat_map(|s| s.items().iter().rev())
        .find(|p| {
            p.is(src, "property") && field_base(p, src) == 0 && field_hidden(p, src) == e.hidden
        })?;
    let mut node = model.clone();
    node.detach(src);
    Some(node)
}

/// A field the user added to a symbol the file holds: its list goes behind the last field of `symbol`. `place` and
/// `finish` put the list where the field lies and turn it (the writer's own helpers).
pub(crate) fn add(
    file: &SheetFile,
    edited: &Sheet,
    e: &SchObject,
    root: u32,
    symbol: &mut Node,
    place: Placement,
    finish: impl FnOnce(&mut Node, Placement) -> Result<(), String>,
) -> Result<(), String> {
    let src = file.doc.src();
    if file.version < INSTANCES_IN_SYMBOL {
        return Err("fields of a file in the 6.0 format are numbered – not saved yet".into());
    }
    name_fits(edited, e)?;
    if e.param_name_shown {
        return Err("showing the name of a field is not saved yet".into());
    }
    let mut node = copied_list(file, e, root).ok_or_else(|| {
        format!(
            "it is saved as a copy of a {} field of the same sheet, and this sheet holds none",
            if e.hidden { "hidden" } else { "visible" }
        )
    })?;
    if !(node.set_arg(0, &e.name) && node.set_arg(1, &e.text)) {
        return Err("the copied field has no name and value".into());
    }
    if let Some(shown) = node.child_mut(src, "show_name") {
        shown.set_arg(0, "no");
    }
    finish(&mut node, place)?;
    let items = symbol.items_mut().ok_or("the symbol is not a list")?;
    let at = items
        .iter()
        .rposition(|c| c.is(src, "property"))
        .map(|k| k + 1)
        .ok_or("the symbol has no fields")?;
    items.insert(at, node);
    Ok(())
}

/// The object index of the symbol whose list is root index `root`.
pub(crate) fn symbol_of(file: &SheetFile, root: u32) -> Option<usize> {
    file.links.iter().position(|l| *l == Link::Root(root))
}

/// The sentences for what a save left out because a KiCad sheet has no place for it.
pub(crate) fn notes(locks: usize, grids: bool) -> Vec<String> {
    let mut v = Vec::new();
    match locks {
        0 => {}
        1 => v.push("a KiCad sheet stores no locks: 1 changed lock is not in the file".into()),
        n => v.push(format!(
            "a KiCad sheet stores no locks: {n} changed locks are not in the file"
        )),
    }
    if grids {
        v.push("a KiCad sheet stores no grids: the changed grids are not in the file".into());
    }
    v
}

/// One sentence for every field that was renamed or deleted on one unit of a part while other units of it on this
/// sheet still have a field of the old name: the file then holds both, and a parts list may show either.
pub(crate) fn fields_left_on_other_units(base: &Sheet, edited: &Sheet) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for (b, e) in base.objects.iter().zip(&edited.objects) {
        let gone = e.deleted || !b.name.eq_ignore_ascii_case(&e.name);
        if b.deleted || b.kind != SchKind::Parameter || !gone || !is_symbol_field(base, b) {
            continue;
        }
        let Some(part) = e.owner.and_then(|o| reference(edited, o)) else {
            continue;
        };
        let left = edited
            .objects
            .iter()
            .filter(|o| {
                !o.deleted
                    && o.kind == SchKind::Parameter
                    && o.owner != e.owner
                    && o.name.eq_ignore_ascii_case(&b.name)
                    && o.owner.and_then(|c| reference(edited, c)) == Some(part)
            })
            .count();
        let note = match left {
            0 => continue,
            1 => format!("{part}: 1 other unit still has the field \"{}\"", b.name),
            n => format!(
                "{part}: {n} other units still have the field \"{}\"",
                b.name
            ),
        };
        if !v.contains(&note) {
            v.push(note);
        }
    }
    v
}

/// The reference of the symbol `symbol`; `None` when it is gone or not numbered yet, so that nothing says which
/// units belong together.
fn reference(sheet: &Sheet, symbol: SchId) -> Option<&str> {
    let live = sheet.objects.get(symbol.0 as usize)?;
    if live.deleted || live.kind != SchKind::Component {
        return None;
    }
    let text = sheet
        .objects
        .iter()
        .find(|d| !d.deleted && d.kind == SchKind::Designator && d.owner == Some(symbol))?
        .text
        .as_str();
    (!text.is_empty() && !text.ends_with('?')).then_some(text)
}
