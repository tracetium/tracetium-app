//! The commit step of the schematic placement tools: what a click of Place › Wire / Bus / Net Label / Power Port /
//! Part puts into the sheet, as ONE undo step with the tool's label. The canvas handler calls these on the click; a
//! caller without a pointer (the MCP tools of crate tr-mcp) calls the same functions, so both paths give the same
//! objects and the same undo history.

use tr_edit::{BoardEditor, SheetEditor};
use tr_io_refeda::schdoc::new;
use tr_model::sch::{HalfLock, SchId, SchKind, SchObject};
use tr_model::units::Point;
use tr_model::{Coord, Layer, NetId, PadId, TrackId, ViaId};

/// End of Place › Wire / Place › Bus: the vertices become one wire (bus) with line width class `width`
/// (0 Smallest … 3 Large; the placement default of the tool). A wire that continues another one becomes part of it
/// (Q-477): the ID is that of the wire on the sheet afterwards.
pub fn wire(ed: &mut SheetEditor, pts: &[Point], width: u8, bus: bool) -> SchId {
    let (mut o, label) = if bus {
        (new::bus(pts), "Place Bus")
    } else {
        (new::wire(pts), "Place Wire")
    };
    if o.line_width != width.min(3) {
        o.line_width = width.min(3);
        o.touch();
    }
    ed.place_line(o, label)
}

/// The net label a click of Place › Net Label makes, with its undo label.
pub fn net_label_object(at: Point, name: &str) -> (SchObject, &'static str) {
    (new::net_label(at, name), "Place Net Label")
}

/// The power port a click of Place › Power Port makes (style = stored ordinal, orientation in 90° steps), with its
/// undo label.
pub fn power_port_object(
    at: Point,
    name: &str,
    style: i32,
    orientation: u8,
) -> (SchObject, &'static str) {
    (
        new::power_port(at, name, style, orientation),
        "Place Power Port",
    )
}

/// The Off Sheet Connector a click of Place › Off Sheet Connector makes (style = 0 Left, 1 Right, orientation in 90°
/// steps), with its undo label.
pub fn off_sheet_object(
    at: Point,
    name: &str,
    style: i32,
    orientation: u8,
) -> (SchObject, &'static str) {
    (
        new::off_sheet_connector(at, name, style, orientation),
        "Place Off Sheet Connector",
    )
}

/// The port a click of Place › Port makes, with its undo label.
pub fn port_object(at: Point, name: &str) -> (SchObject, &'static str) {
    (new::port(at, name), "Place Port")
}

/// The Generic No ERC directive a click of Place › Directives › Generic No ERC makes (`color` = the placement
/// default, RefEDA colour number; `suppress_all` = Suppress All Violations), with its undo label.
pub fn no_erc_object(at: Point, color: u32, suppress_all: bool) -> (SchObject, &'static str) {
    let mut o = new::no_erc(at);
    o.color = color;
    o.props.set("Color", color.to_string());
    if !suppress_all {
        o.props.remove("SuppressAll");
    }
    o.touch();
    (o, "Place Generic No ERC")
}

/// Symbol styles of a Generic No ERC marker (record 22 key `Symbol`) as the corpus stores them (Q-027: 45 Checkbox,
/// 37 Thin Cross, 10 Small Cross, 2 Thick Cross of the corpus markers); the first is the factory default.
pub const NO_ERC_SYMBOLS: [&str; 4] = ["Checkbox", "Thin Cross", "Small Cross", "Thick Cross"];

/// The marker of [`no_erc_object`] with its Symbol style set (an unknown style keeps the factory Checkbox).
pub fn no_erc_object_styled(
    at: Point,
    color: u32,
    suppress_all: bool,
    symbol: &str,
) -> (SchObject, &'static str) {
    let (mut o, label) = no_erc_object(at, color, suppress_all);
    if let Some(sym) = NO_ERC_SYMBOLS.iter().find(|s| **s == symbol) {
        o.props.set("Symbol", *sym);
        o.touch();
    }
    (o, label)
}

/// The manual junction a click of Place › Junction makes (`color` = the placement default), with its undo label.
pub fn junction_object(at: Point, color: u32) -> (SchObject, &'static str) {
    let mut o = new::junction(at);
    o.color = color;
    o.props.set("Color", color.to_string());
    o.touch();
    (o, "Place Junction")
}

/// Parameter names a Parameter Set directive is read by (QUEUE Q-054, `tr_conn::classes`).
pub const DIRECTIVE_NET_CLASS: &str = "ClassName";
pub const DIRECTIVE_PAIR: &str = "DifferentialPair";
pub const DIRECTIVE_PAIR_CLASS: &str = "DifferentialPairClassName";

/// The directive a click of Place › Directives › Parameter Set (`pair` = false) / Differential Pair (`pair` = true)
/// makes, as clipboard objects, with its undo label: label `Parameter Set` / `DIFFPAIR`, a `DifferentialPair` =
/// `True` parameter for a pair, a `ClassName` parameter when `net_class` is not blank and – for a pair – a
/// `DifferentialPairClassName` parameter when `pair_class` is not blank.
pub fn directive_objects(
    at: Point,
    pair: bool,
    orientation: u8,
    net_class: &str,
    pair_class: &str,
) -> (Vec<SchObject>, &'static str) {
    let ok = |t: &str| !t.trim().is_empty() && !t.contains('|');
    let mut params: Vec<(&str, &str)> = Vec::new();
    if pair {
        params.push((DIRECTIVE_PAIR, "True"));
    }
    if ok(net_class) {
        params.push((DIRECTIVE_NET_CLASS, net_class.trim()));
    }
    if pair && ok(pair_class) {
        params.push((DIRECTIVE_PAIR_CLASS, pair_class.trim()));
    }
    let (mut objs, label) = if pair {
        (
            new::parameter_set(at, "DIFFPAIR", &params),
            "Place Differential Pair",
        )
    } else {
        (
            new::parameter_set(at, "Parameter Set", &params),
            "Place Parameter Set",
        )
    };
    if let Some(o) = objs.first_mut() {
        o.orientation = orientation % 4;
        o.props.set("Orientation", (orientation % 4).to_string());
        o.touch();
    }
    (objs, label)
}

/// Click of Place › Directives › Parameter Set / Differential Pair: the directive with its hot spot on `at`,
/// turned by `orientation` × 90°. Returns the directive's id.
pub fn directive(
    ed: &mut SheetEditor,
    at: Point,
    pair: bool,
    orientation: u8,
    net_class: &str,
    pair_class: &str,
) -> Option<SchId> {
    let (objs, label) = directive_objects(at, pair, orientation, net_class, pair_class);
    let first = objs.first()?.location;
    ed.paste(&objs, at - first, label).first().copied()
}

/// The name Properties › Parameters › Add gives a part's new parameter: the first free `Parameter<k>`.
pub fn free_parameter_name(sheet: &tr_model::sch::Sheet, owner: SchId) -> String {
    let taken: Vec<String> = sheet
        .children(owner)
        .filter(|c| !c.deleted && c.kind == SchKind::Parameter)
        .map(|c| c.name.to_ascii_lowercase())
        .collect();
    (1..)
        .map(|k| format!("Parameter{k}"))
        .find(|n| !taken.contains(&n.to_ascii_lowercase()))
        .unwrap_or_default()
}

/// Properties › Parameters › Add of a part: a new parameter `name` = `value` at the part's own location, hidden
/// unless `visible`, as ONE undo step ("Add Parameter"). None when `owner` is not a part of the sheet.
pub fn add_parameter(
    ed: &mut SheetEditor,
    owner: SchId,
    name: &str,
    value: &str,
    visible: bool,
) -> Option<SchId> {
    let o = ed.sheet.get(owner)?;
    if o.kind != SchKind::Component || o.deleted {
        return None;
    }
    let p = new_parameter(o, name, value, visible);
    Some(ed.add(p, "Add Parameter"))
}

/// A new parameter `name` = `value` of `part`, at the part's own location.
pub(crate) fn new_parameter(part: &SchObject, name: &str, value: &str, visible: bool) -> SchObject {
    let mut p = new::parameter(part.id, part.location, name, value);
    p.hidden = !visible;
    p
}

/// Give a parameter another name.
pub(crate) fn set_parameter_name(o: &mut SchObject, name: &str) {
    o.name = name.to_string();
    o.props.set("Name", name);
}

/// Properties › Parameters of a part, one row: a new value ("Change <name>") and / or the Visible box
/// ("Show <name>" / "Hide <name>" when only that changes) as ONE undo step. Returns the undo label; None when the
/// parameter does not exist or nothing would change.
pub fn change_parameter(
    ed: &mut SheetEditor,
    id: SchId,
    value: Option<&str>,
    visible: Option<bool>,
) -> Option<String> {
    let c = ed.sheet.get(id)?;
    if c.kind != SchKind::Parameter {
        return None;
    }
    // a read-only value stays; the Visible box still works (Q-340)
    let value = value
        .filter(|v| *v != c.text && !c.value_locked())
        .map(str::to_string);
    let hidden = visible.map(|v| !v).filter(|h| *h != c.hidden);
    let label = match (&value, hidden) {
        (None, None) => return None,
        (None, Some(h)) => format!("{} {}", if h { "Hide" } else { "Show" }, c.name),
        (Some(_), _) => format!("Change {}", c.name),
    };
    ed.modify(id, &label, |x| {
        if let Some(v) = &value {
            x.text = v.clone();
        }
        if let Some(h) = hidden {
            x.hidden = h;
        }
    });
    Some(label)
}

/// Properties › Parameters of a part, the ✕ of a row: the parameter is removed as ONE undo step
/// ("Remove Parameter"). A locked one is removed like any other (measured, Q-355: the lock does not protect the row).
/// False when `id` is not a parameter.
pub fn remove_parameter(ed: &mut SheetEditor, id: SchId) -> bool {
    if ed
        .sheet
        .get(id)
        .is_none_or(|c| c.kind != SchKind::Parameter)
    {
        return false;
    }
    ed.delete(&[id], "Remove Parameter");
    true
}

/// Is `id` a parameter whose value is read-only: locked (Q-340), or only its value is?
pub fn parameter_value_locked(sheet: &tr_model::sch::Sheet, id: SchId) -> bool {
    sheet
        .get(id)
        .is_some_and(|c| c.kind == SchKind::Parameter && c.value_locked())
}

/// The Messages line of a new value refused by the parameter `c` (Q-340).
pub fn locked_reason(c: &SchObject) -> String {
    let name = &c.name;
    if c.lock_closed() {
        format!("parameter {name} is locked – unlock it to edit")
    } else {
        format!(
            "the value of parameter {name} is locked – lock and unlock the parameter to edit it"
        )
    }
}

/// Why the text of `id` cannot be edited: a parameter with a read-only value, or the designator of a part with the lock of its
/// designator (measured: no edit in Properties and none on the sheet). None when it can.
pub fn text_locked_reason(sheet: &tr_model::sch::Sheet, id: SchId) -> Option<String> {
    let o = sheet.get(id)?;
    if parameter_value_locked(sheet, id) {
        return Some(locked_reason(o));
    }
    let part = o.owner.filter(|_| o.kind == SchKind::Designator)?;
    let part = sheet.get(part).filter(|c| c.kind == SchKind::Component)?;
    tr_edit::annotate::PartLock::Designator
        .is_on(part)
        .then(|| format!("designator {} is locked – unlock it to edit", o.text))
}

/// Lock / Unlock of a parameter row as ONE undo step ("Lock <name>" / "Unlock <name>"). None when `id` is not a
/// parameter or nothing would change. A parameter with only its name or value read-only (`half_lock`) counts as
/// unlocked; after locking and unlocking it both are free (measured). A Comment differs (measured): a read-only value
/// is its closed lock, and unlocked it keeps `ReadOnlyState=1`. UNVERIFIED: the 1 when it is unlocked from 2.
pub fn set_parameter_locked(ed: &mut SheetEditor, id: SchId, locked: bool) -> Option<String> {
    let c = ed.sheet.get(id)?;
    if c.kind != SchKind::Parameter || c.lock_closed() == locked {
        return None;
    }
    let kicad = crate::kicad::is_kicad_document(&ed.sheet.file_name);
    // only of a part: a directive's own parameter of that name can be renamed, so its unlocked name must be free
    let of_part = c.is_comment()
        && c.owner
            .and_then(|w| ed.sheet.get(w))
            .is_some_and(|w| w.kind == SchKind::Component);
    let left = (!locked && of_part && !kicad).then_some(HalfLock::Name);
    let label = format!("{} {}", if locked { "Lock" } else { "Unlock" }, c.name);
    ed.modify(id, &label, |x| {
        x.locked = locked;
        x.half_lock = left;
    });
    Some(label)
}

/// Show Parameter Name of a parameter row on / off as ONE undo step. None when `id` is not a parameter or nothing
/// would change.
pub fn set_parameter_show_name(ed: &mut SheetEditor, id: SchId, shown: bool) -> Option<String> {
    let c = ed.sheet.get(id)?;
    if c.kind != SchKind::Parameter || c.param_name_shown == shown {
        return None;
    }
    let label = format!(
        "{} Parameter Name {}",
        if shown { "Show" } else { "Hide" },
        c.name
    );
    ed.modify(id, &label, |x| x.param_name_shown = shown);
    Some(label)
}

/// Properties › Parameters, the Name cell: the parameter is renamed to `name` as ONE undo step ("Rename
/// Parameter"). None when `id` is not a parameter, its name is read-only (Q-340) or stays the same.
pub fn rename_parameter(ed: &mut SheetEditor, id: SchId, name: &str) -> Option<&'static str> {
    let c = ed.sheet.get(id)?;
    if c.kind != SchKind::Parameter || c.name_locked() || c.name == name {
        return None;
    }
    ed.modify(id, "Rename Parameter", |x| set_parameter_name(x, name));
    Some("Rename Parameter")
}

/// The two clicks of Place › Directives › Compile Mask: a mask over the rectangle with the opposite corners `a` and
/// `c`. `None` when the corners share an x or a y – the tool then waits for another click and places nothing.
pub fn compile_mask(ed: &mut SheetEditor, a: Point, c: Point) -> Option<SchId> {
    compile_mask_styled(ed, a, c, MaskLook::default())
}

/// What Place › Directives › Compile Mask gives the next mask (Q-119: edited while the placement is paused by Tab):
/// collapsed state, border colour (`Color`) and fill colour (`AreaColor`), RefEDA colour numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaskLook {
    pub collapsed: bool,
    pub border: u32,
    pub fill: u32,
}

impl Default for MaskLook {
    /// The factory look: active, the colours of the corpus mask (128 / 16448250).
    fn default() -> Self {
        MaskLook {
            collapsed: false,
            border: 128,
            fill: 16448250,
        }
    }
}

/// [`compile_mask`] with the placement defaults of the tool (Q-119). One undo step "Place Compile Mask".
pub fn compile_mask_styled(
    ed: &mut SheetEditor,
    a: Point,
    c: Point,
    look: MaskLook,
) -> Option<SchId> {
    if a.x == c.x || a.y == c.y {
        return None;
    }
    let mut o = new::compile_mask(a, c);
    o.color = look.border;
    o.props.set("Color", look.border.to_string());
    o.area_color = look.fill;
    o.props.set("AreaColor", look.fill.to_string());
    if look.collapsed {
        o.props.set("Collapsed", "T");
    }
    Some(ed.add(o, "Place Compile Mask"))
}

/// Properties › Width / Height of compile masks (Q-119): each mask keeps its location (lower-left corner), the
/// opposite corner moves. `None` keeps that size. Sizes of zero or less, ids that are not masks and a change that
/// changes nothing are refused (false). One undo step "Change Size" for all of `ids`.
pub fn set_mask_size(
    ed: &mut SheetEditor,
    ids: &[SchId],
    width: Option<tr_model::Coord>,
    height: Option<tr_model::Coord>,
) -> bool {
    if width.is_some_and(|w| w <= 0) || height.is_some_and(|h| h <= 0) || ids.is_empty() {
        return false;
    }
    let mut changed = false;
    for id in ids {
        let Some(o) = ed.sheet.get(*id) else {
            return false;
        };
        let Some(c) = o.corner else {
            return false;
        };
        if o.kind != SchKind::CompileMask {
            return false;
        }
        let (w0, h0) = ((c.x - o.location.x).abs(), (c.y - o.location.y).abs());
        changed |= width.is_some_and(|w| w != w0) || height.is_some_and(|h| h != h0);
    }
    if !changed {
        return false;
    }
    ed.modify_many(ids, "Change Size", |x| {
        let Some(c) = x.corner else {
            return;
        };
        let lo = Point::new(x.location.x.min(c.x), x.location.y.min(c.y));
        let w = width.unwrap_or((c.x - x.location.x).abs());
        let h = height.unwrap_or((c.y - x.location.y).abs());
        x.location = lo;
        x.corner = Some(lo + Point::new(w, h));
    });
    true
}

/// Properties › Collapsed and Disabled of compile masks: a collapsed mask is disabled (hides nothing) without being
/// deleted. One undo step for all of `ids`. Stored as `Collapsed=T`, the key only when true (MEASURED, Q-133).
pub fn set_masks_collapsed(ed: &mut SheetEditor, ids: &[SchId], collapsed: bool) {
    ed.modify_many(ids, "Change Collapsed", |x| {
        if collapsed {
            x.props.set("Collapsed", "T");
        } else {
            x.props.remove("Collapsed");
        }
    });
}

/// Properties › Border of compile masks (Q-133): the combo Smallest / Small / Medium / Large = key `LineWidth`
/// 0..3 (MEASURED: Medium = `LineWidth=2`, the key written only when ≠ 0 – the writer omits it for Smallest).
/// Widths above Large and ids that are not masks are refused (false), as is a change that changes nothing. One undo
/// step "Change Border" for all of `ids`.
pub fn set_masks_border(ed: &mut SheetEditor, ids: &[SchId], width: u8) -> bool {
    if width > 3 || ids.is_empty() {
        return false;
    }
    let mut changed = false;
    for id in ids {
        match ed.sheet.get(*id) {
            Some(o) if o.kind == SchKind::CompileMask => changed |= o.line_width != width,
            _ => return false,
        }
    }
    if !changed {
        return false;
    }
    ed.modify_many(ids, "Change Border", |x| x.line_width = width);
    true
}

/// Click of Place › Port.
pub fn port(ed: &mut SheetEditor, at: Point, name: &str) -> SchId {
    let (o, label) = port_object(at, name);
    ed.add(o, label)
}

/// Place › Port with the I/O type (0 unspecified, 1 output, 2 input, 3 bidirectional) and, when given, the fixed
/// width that Properties would set while the placement is paused – one undo step like the click (MCP, Q-405).
pub fn typed_port(
    ed: &mut SheetEditor,
    at: Point,
    name: &str,
    io_type: u8,
    width: Option<Coord>,
) -> SchId {
    let label = port_object(at, name).1;
    ed.add(new::port_typed(at, name, io_type, width), label)
}

/// Click of Place › Directives › Generic No ERC.
pub fn no_erc(ed: &mut SheetEditor, at: Point, color: u32, suppress_all: bool) -> SchId {
    let (o, label) = no_erc_object(at, color, suppress_all);
    ed.add(o, label)
}

/// Click of Place › Junction.
pub fn junction(ed: &mut SheetEditor, at: Point, color: u32) -> SchId {
    let (o, label) = junction_object(at, color);
    ed.add(o, label)
}

/// Objects whose text is edited in place (F2, or click – pause – click): text strings, text frames, net labels,
/// power ports, ports, designators and parameters such as the comment.
pub fn text_editable(k: SchKind) -> bool {
    matches!(
        k,
        SchKind::TextFrame
            | SchKind::Label
            | SchKind::NetLabel
            | SchKind::PowerPort
            | SchKind::Port
            | SchKind::Designator
            | SchKind::Parameter
    )
}

/// Accepting an in-place text edit: `stored` (line breaks of a text frame already written as `~1`) becomes the
/// object's text – a port's name – as ONE undo step ("Edit Text" / "Edit Name"). Returns the undo label; None when
/// the object does not exist or its text is locked ([`text_locked_reason`]).
pub fn edit_text(ed: &mut SheetEditor, id: SchId, stored: &str) -> Option<&'static str> {
    if text_locked_reason(&ed.sheet, id).is_some() {
        return None;
    }
    let is_name = ed.sheet.get(id)?.kind == SchKind::Port;
    let label = if is_name { "Edit Name" } else { "Edit Text" };
    ed.modify(id, label, |x| write_text(x, is_name, stored));
    Some(label)
}

/// Put `stored` in the name (`is_name`) or the text of `x`. A KiCad port, label or sheet pin holds its one string in
/// both; its writer compares the text, so both follow.
pub fn write_text(x: &mut SchObject, is_name: bool, stored: &str) {
    let both = x.name == x.text
        && matches!(
            x.kind,
            SchKind::NetLabel
                | SchKind::Label
                | SchKind::PowerPort
                | SchKind::Port
                | SchKind::SheetEntry
        );
    if both || !is_name {
        x.text = stored.to_string();
    }
    if both || is_name {
        x.name = stored.to_string();
    }
    if x.kind != SchKind::Pin {
        // (the writer puts the fields of a pin where they belong)
        x.props
            .set(if is_name { "Name" } else { "Text" }, stored.to_string());
    }
}

/// The form an in-place edit stores for the typed text: a multi-line object (text frame) keeps its line breaks as
/// `~1`, every other object drops them.
pub fn stored_text(typed: &str, multiline: bool) -> String {
    if multiline {
        typed.replace("\r\n", "\n").replace('\n', "~1")
    } else {
        typed.replace(['\r', '\n'], "")
    }
}

/// Click of Place › Bus Entry: a 45° entry (100 × 100 mil) from `at`, turned by `orientation` quarter turns
/// (0 = up-right, counter-clockwise – Space in the tool).
pub fn bus_entry(ed: &mut SheetEditor, at: Point, orientation: u8) -> SchId {
    ed.add(
        new::bus_entry(at, at + crate::bus_entry_dir(orientation)),
        "Place Bus Entry",
    )
}

/// The free text a click of Place › Text String makes, with its undo label.
pub fn text_string_object(at: Point, text: &str) -> (SchObject, &'static str) {
    (new::text(at, text), "Place Text String")
}

/// Click of Place › Text String.
pub fn text_string(ed: &mut SheetEditor, at: Point, text: &str) -> SchId {
    let (o, label) = text_string_object(at, text);
    ed.add(o, label)
}

/// Second corner of Place › Text Frame: the frame between the opposite corners `a` and `c` with `text` (line
/// breaks stored as `~1`). None when the corners share an X or a Y – the tool waits for another corner.
pub fn text_frame(ed: &mut SheetEditor, a: Point, c: Point, text: &str) -> Option<SchId> {
    text_frame_with(ed, a, c, text, |_| {})
}

/// [`text_frame`] with Properties set on the new frame before it is placed (the MCP tool's colours, fill and
/// alignment) – still one undo step "Place Text Frame".
pub fn text_frame_with(
    ed: &mut SheetEditor,
    a: Point,
    c: Point,
    text: &str,
    style: impl FnOnce(&mut SchObject),
) -> Option<SchId> {
    if a.x == c.x || a.y == c.y {
        return None;
    }
    let mut o = new::text_frame(a, c, text);
    style(&mut o);
    Some(ed.add(o, "Place Text Frame"))
}

/// A new drawing of Place › Drawing Tools: free on a sheet, a part of the symbol in the library editor.
fn drawing(ed: &SheetEditor, o: SchObject) -> SchObject {
    if ed.sheet.file_name.ends_with(".SchLib") {
        new::in_symbol(o)
    } else {
        o
    }
}

/// End of Place › Drawing Tools › Line (Esc / double click): the polyline through `pts` with the Line tool's
/// paused-Properties width. None for fewer than two vertices – nothing is placed.
pub fn draw_line(
    ed: &mut SheetEditor,
    pts: &[Point],
    d: &crate::SheetPlaceDefaults,
) -> Option<SchId> {
    draw_line_with(ed, pts, d, |_| {})
}

/// [`draw_line`] with Properties set on the new line before it is placed (the end shapes of the MCP tool) – still one
/// undo step "Place Line".
pub fn draw_line_with(
    ed: &mut SheetEditor,
    pts: &[Point],
    d: &crate::SheetPlaceDefaults,
    style: impl FnOnce(&mut SchObject),
) -> Option<SchId> {
    if pts.len() < 2 {
        return None;
    }
    let mut o = drawing(ed, new::polyline(pts));
    crate::apply_draw_defaults(&mut o, d, 0);
    style(&mut o);
    Some(ed.add(o, "Place Line"))
}

/// End of Place › Drawing Tools › Polygon: the closed polygon through `pts` with the tool's width and fill.
/// None for fewer than three vertices.
pub fn draw_polygon(
    ed: &mut SheetEditor,
    pts: &[Point],
    d: &crate::SheetPlaceDefaults,
) -> Option<SchId> {
    if pts.len() < 3 {
        return None;
    }
    let mut o = drawing(ed, new::polygon(pts));
    crate::apply_draw_defaults(&mut o, d, 1);
    Some(ed.add(o, "Place Polygon"))
}

/// Second corner of Place › Drawing Tools › Rectangle. None when the corners share an X or a Y – the tool waits
/// for another corner.
pub fn draw_rect(
    ed: &mut SheetEditor,
    a: Point,
    c: Point,
    d: &crate::SheetPlaceDefaults,
) -> Option<SchId> {
    if a.x == c.x || a.y == c.y {
        return None;
    }
    let mut o = drawing(ed, new::rect(a, c));
    crate::apply_draw_defaults(&mut o, d, 2);
    Some(ed.add(o, "Place Rectangle"))
}

/// Third click of Place › Drawing Tools › Ellipse: centre `m`, X radius `rx`, Y radius `ry`. None when a radius
/// is not positive.
pub fn draw_ellipse(
    ed: &mut SheetEditor,
    m: Point,
    rx: Coord,
    ry: Coord,
    d: &crate::SheetPlaceDefaults,
) -> Option<SchId> {
    if rx <= 0 || ry <= 0 {
        return None;
    }
    let mut o = drawing(ed, new::ellipse(m, rx, ry));
    crate::apply_draw_defaults(&mut o, d, 3);
    Some(ed.add(o, "Place Ellipse"))
}

/// Fourth click of Place › Drawing Tools › Arc: centre `m`, radius `r`, from `start` to `end` degrees
/// counter-clockwise. None when the radius is not positive.
pub fn draw_arc(
    ed: &mut SheetEditor,
    m: Point,
    r: Coord,
    start: f64,
    end: f64,
    d: &crate::SheetPlaceDefaults,
) -> Option<SchId> {
    if r <= 0 {
        return None;
    }
    let mut o = drawing(ed, new::arc(m, r, start, end));
    crate::apply_draw_defaults(&mut o, d, 4);
    Some(ed.add(o, "Place Arc"))
}

/// A length of a sheet drawing as the canvas tools store it: rounded to the file's fraction step (1e-4 mil).
pub fn draw_length(v: f64) -> Coord {
    let f = tr_io_refeda::schdoc::FRAC as f64;
    ((v / f).round() * f) as Coord
}

/// An angle of a sheet arc as the Arc tool stores it: 0…360°, rounded to 0.001°.
pub fn draw_angle(deg: f64) -> f64 {
    let a = (deg.rem_euclid(360.0) * 1000.0).round() / 1000.0;
    if a >= 360.0 {
        0.0
    } else {
        a
    }
}

/// The lower right corner that the second click of Place › Sheet Symbol gives for the cursor `c` and the upper left
/// corner `a`: the symbol grows right and down only and is never under 100 mil (measured), so a drag left or up, or a
/// second click at the same place, makes the smallest one.
pub fn sheet_symbol_corner(a: Point, c: Point) -> Point {
    let least = tr_model::units::mil(100.0);
    Point::new(c.x.max(a.x + least), c.y.min(a.y - least))
}

/// Second corner of Place › Sheet Symbol: the symbol between the opposite corners `a` and `c` with its sheet name
/// (designator) and the file name of the child sheet. Returns the top-level ids (the symbol first); empty when
/// the corners share an X or a Y – the tool waits for another corner.
pub fn sheet_symbol(
    ed: &mut SheetEditor,
    a: Point,
    c: Point,
    name: &str,
    file: &str,
) -> Vec<SchId> {
    if a.x == c.x || a.y == c.y {
        return Vec::new();
    }
    let mut objs = new::sheet_symbol(
        Point::new(a.x.min(c.x), a.y.max(c.y)),
        (a.x - c.x).abs(),
        (a.y - c.y).abs(),
        name,
        file,
    );
    if ed.sheet.file_name.ends_with(".kicad_sch") {
        // the two texts are named fields there, and the file name stands below the symbol
        for o in &mut objs {
            match o.kind {
                SchKind::SheetName => o.name = "Sheetname".into(),
                SchKind::SheetFileName => {
                    o.name = "Sheetfile".into();
                    o.location.y = a.y.min(c.y) - tr_model::units::mil(100.0);
                }
                _ => {}
            }
        }
    }
    ed.paste(&objs, Point::new(0, 0), "Place Sheet Symbol")
}

/// I/O Type choices of a sheet entry, in the stored order (0 unspecified, 1 output, 2 input, 3 bidirectional).
pub const ENTRY_IO_TYPES: [&str; 4] = ["Unspecified", "Output", "Input", "Bidirectional"];

/// The sheet entry Place › Sheet Entry makes on the sheet symbol `owner` (`side` 0 left, 1 right, 2 top, 3 bottom;
/// `distance` along the side; `io_type` = index into [`ENTRY_IO_TYPES`]), with its undo label. `kicad` = the sheet
/// is a KiCad sheet: the object is a pin of the sheet symbol with that format's shape word (unspecified = passive);
/// otherwise the reference format's record.
pub fn sheet_entry_object(
    kicad: bool,
    owner: SchId,
    side: i32,
    distance: Coord,
    name: &str,
    io_type: u8,
) -> (SchObject, &'static str) {
    let o = if kicad {
        let shape = ["passive", "output", "input", "bidirectional"][(io_type.min(3)) as usize];
        tr_io_kicad::sch_read::new_sheet_pin(owner, side, distance, name, shape)
    } else {
        new::sheet_entry(owner, side, distance, name, io_type)
    };
    (o, "Place Sheet Entry")
}

/// Click of Place › Sheet Entry at `at`: the entry lands on the nearest edge of the sheet symbol under the point
/// ([`tr_edit::entry_slot`]; a KiCad sheet offers all four sides, a sheet of the reference format left / right) as
/// ONE undo step. `None` (nothing placed) away from every sheet symbol.
pub fn sheet_entry(
    ed: &mut SheetEditor,
    kicad: bool,
    at: Point,
    name: &str,
    io_type: u8,
) -> Option<SchId> {
    let (owner, side, distance) = tr_edit::entry_slot(&ed.sheet, at, kicad)?;
    let (o, label) = sheet_entry_object(kicad, owner, side, distance, name, io_type);
    Some(ed.add(o, label))
}

/// The PCB model a part goes to the board with – what Properties › Footprint shows: the model marked current
/// among the part's PCBLIB models, else the first one. Returns (the model's object, the footprint name); None for
/// a part without a PCB model.
pub fn current_footprint(sheet: &tr_model::sch::Sheet, part: SchId) -> Option<(SchId, String)> {
    let models: Vec<&SchObject> = sheet
        .children(part)
        .filter(|c| !c.deleted && c.kind == SchKind::ImplementationList)
        .flat_map(|l| sheet.children(l.id))
        .filter(|m| {
            !m.deleted
                && m.kind == SchKind::Implementation
                && m.props.get("ModelType") == Some("PCBLIB")
        })
        .collect();
    models
        .iter()
        .find(|m| m.props.get("IsCurrent") == Some("T"))
        .or(models.first())
        .map(|m| (m.id, m.props.get("ModelName").unwrap_or("").to_string()))
}

/// Accepting Properties › Footprint of a part: the current PCB model is renamed to `name` (trimmed) as ONE undo
/// step "Change Footprint". Returns the name it had; None when nothing changed – the part has no PCB model, the
/// name is empty or it is the name the model already has.
pub fn change_footprint(ed: &mut SheetEditor, part: SchId, name: &str) -> Option<String> {
    let (model, before) = current_footprint(&ed.sheet, part)?;
    let name = name.trim().to_string();
    if name.is_empty() || name == before {
        return None;
    }
    ed.modify(model, "Change Footprint", |x| {
        x.props.set("ModelName", name.clone())
    });
    Some(before)
}

/// The objects that give `part` its first PCB model, the footprint `name` of the library file `lib` (empty = not
/// named): the part's implementation list, when it has none yet, and the model. `next` = the index the first of them
/// gets in the sheet.
pub(crate) fn footprint_model(
    sheet: &tr_model::sch::Sheet,
    part: SchId,
    name: &str,
    lib: &str,
    next: u32,
) -> Vec<SchObject> {
    let mut out = Vec::new();
    let list = sheet
        .children(part)
        .find(|o| !o.deleted && o.kind == SchKind::ImplementationList)
        .map(|o| o.id);
    let list = list.unwrap_or_else(|| {
        let mut l = SchObject::new(SchId(0), SchKind::ImplementationList);
        l.owner = Some(part);
        l.props.set("RECORD", "44".to_string());
        l.props.set("OwnerIndex", part.0.to_string());
        out.push(l);
        SchId(next)
    });
    let mut m = SchObject::new(SchId(0), SchKind::Implementation);
    m.owner = Some(list);
    m.props.set("RECORD", "45".to_string());
    m.props.set("OwnerIndex", list.0.to_string());
    m.props.set("ModelName", name.to_string());
    m.props.set("ModelType", "PCBLIB".to_string());
    m.props.set("DatafileCount", "1".to_string());
    m.props.set("ModelDatafileKind0", "PCBLib".to_string());
    if !lib.is_empty() {
        m.props.set("ModelDatafileEntity0", lib.to_string());
    }
    m.props.set("IsCurrent", "T".to_string());
    m.props.set(
        "UniqueID",
        crate::eco::new_unique_id(next as u64 + out.len() as u64),
    );
    out.push(m);
    out
}

/// Accepting Properties › Footprint of a part without a PCB model: the part gets the footprint `name` (trimmed) as
/// ONE undo step "Add Footprint". False when nothing changed – the part has a PCB model, the name is
/// empty, too long or holds a `|`.
pub fn add_footprint(ed: &mut SheetEditor, part: SchId, name: &str) -> bool {
    let Some(name) = clip_text(name) else {
        return false;
    };
    if current_footprint(&ed.sheet, part).is_some() {
        return false;
    }
    let next = ed.sheet.objects.len() as u32;
    let new = footprint_model(&ed.sheet, part, &name, "", next);
    ed.change_and_add(Vec::new(), new, "Add Footprint");
    true
}

/// What gives `part` the footprint `name`: its current PCB model renamed, else its first PCB model (`next` as for
/// [`footprint_model`]). (Changed objects, new objects); both empty when the part has this footprint already.
pub(crate) fn footprint_change(
    sheet: &tr_model::sch::Sheet,
    part: SchId,
    name: &str,
    next: u32,
) -> (Option<SchObject>, Vec<SchObject>) {
    match current_footprint(sheet, part) {
        Some((_, before)) if before == name => (None, Vec::new()),
        Some((model, _)) => {
            let mut m = sheet.get(model).cloned();
            if let Some(m) = &mut m {
                m.props.set("ModelName", name.to_string());
            }
            (m, Vec::new())
        }
        None => (None, footprint_model(sheet, part, name, "", next)),
    }
}

/// Accepting Properties › Footprint of several selected parts: every part of `parts` gets the footprint `name`
/// (trimmed), as ONE undo step "Change Footprint". Returns how many parts changed; 0 also when no file can hold the
/// name ([`clip_text`]).
pub fn set_footprints(ed: &mut SheetEditor, parts: &[SchId], name: &str) -> usize {
    let Some(name) = clip_text(name) else {
        return 0;
    };
    let (mut changed, mut added, mut n) = (Vec::new(), Vec::new(), 0);
    for part in parts {
        let next = (ed.sheet.objects.len() + added.len()) as u32;
        let (model, new) = footprint_change(&ed.sheet, *part, &name, next);
        n += usize::from(model.is_some() || !new.is_empty());
        changed.extend(model);
        added.extend(new);
    }
    if n > 0 {
        ed.change_and_add(changed, added, "Change Footprint");
    }
    n
}

/// Click of Place › Net Label.
pub fn net_label(ed: &mut SheetEditor, at: Point, name: &str) -> SchId {
    let (o, label) = net_label_object(at, name);
    ed.add(o, label)
}

/// Click of Place › Power Port.
pub fn power_port(
    ed: &mut SheetEditor,
    at: Point,
    name: &str,
    style: i32,
    orientation: u8,
) -> SchId {
    let (o, label) = power_port_object(at, name, style, orientation);
    ed.add(o, label)
}

/// Click of Place › Off Sheet Connector.
pub fn off_sheet_connector(
    ed: &mut SheetEditor,
    at: Point,
    name: &str,
    style: i32,
    orientation: u8,
) -> SchId {
    let (o, label) = off_sheet_object(at, name, style, orientation);
    ed.add(o, label)
}

/// Click of Place › Part: the part on the cursor (`clip`, clipboard form: objects[0] = the component, owners =
/// indices into the clip) lands with its component anchor on `at`, every object with a fresh unique id. Returns the
/// top-level ids (the component first). An empty clip places nothing.
pub fn part(ed: &mut SheetEditor, name: &str, clip: &[SchObject], at: Point) -> Vec<SchId> {
    let Some(first) = clip.first() else {
        return Vec::new();
    };
    let mut objs = clip.to_vec();
    tr_io_refeda::schdoc::fresh_unique_ids(&mut objs);
    ed.paste(&objs, at - first.location, &format!("Place Part {name}"))
}

/// A designator / comment text the placement Properties take: trimmed, not empty, at most 255 characters, no `|`.
pub fn clip_text(text: &str) -> Option<String> {
    let t = text.trim();
    (!t.is_empty() && t.chars().count() <= 255 && !t.contains('|')).then(|| t.to_string())
}

/// Properties › Designator of the part on the cursor. False when the text is not acceptable or the library part has
/// no designator.
pub fn set_clip_designator(clip: &mut [SchObject], text: &str) -> bool {
    let (Some(t), Some(d)) = (
        clip_text(text),
        clip.iter_mut().find(|o| o.kind == SchKind::Designator),
    ) else {
        return false;
    };
    d.text = t;
    d.touch();
    true
}

/// Properties › Comment of the part on the cursor. A library part without a Comment parameter (a library
/// may hold such parts) gets one owned by the component, as Properties › Parameters › Add makes it
/// (hidden, record 41 – Q-361). False when the text is not acceptable or the clip has no component.
pub fn set_clip_comment(clip: &mut Vec<SchObject>, text: &str) -> bool {
    let Some(t) = clip_text(text) else {
        return false;
    };
    if let Some(c) = clip
        .iter_mut()
        .find(|o| o.kind == SchKind::Parameter && o.name.eq_ignore_ascii_case("Comment"))
    {
        c.text = t;
        c.touch();
        return true;
    }
    let Some(at) = clip
        .first()
        .filter(|o| o.kind == SchKind::Component)
        .map(|o| o.location)
    else {
        return false;
    };
    // clipboard form: owners are indices into the clip, the component is index 0
    clip.push(new::parameter(SchId(0), at, "Comment", &t));
    true
}

/// The power port style with this name as the Style list shows it (any case), as its stored ordinal.
pub fn power_style_by_name(name: &str) -> Option<i32> {
    tr_render::power::STYLES
        .iter()
        .find(|(_, n)| n.eq_ignore_ascii_case(name.trim()))
        .map(|(s, _)| *s)
}

/// Names of the power port styles in the order of the Style list.
pub fn power_style_names() -> Vec<&'static str> {
    tr_render::power::STYLES.iter().map(|(_, n)| *n).collect()
}

// ---------------------------------------------------------------------------------------------------- boards

/// Properties › Rotation of a board component: turned by `deg` (CCW) about its reference point as ONE undo step
/// "Rotate". Quarter turns are the editor's own rotation; any other angle is a snapshot step whose coordinates are
/// snapped to the file resolution (the PcbDoc writer rounds the same way). Returns whether a step was made.
pub fn rotate_component(ed: &mut BoardEditor, id: tr_model::ObjectId, deg: f64) -> bool {
    rotate_component_on(ed, id, deg, true)
}

/// [`rotate_component`] with the snap of a free angle to the PcbDoc resolution as a choice: a board whose file
/// stores nanometres (a KiCad board) keeps the exact values (`snap_to_file_grid` false).
pub fn rotate_component_on(
    ed: &mut BoardEditor,
    id: tr_model::ObjectId,
    deg: f64,
    snap_to_file_grid: bool,
) -> bool {
    if (deg / 90.0).fract().abs() < 1e-9 {
        return ed.rotate_by(&[id], deg, "Rotate");
    }
    let c = tr_model::ComponentId(id.0);
    if ed.board.component(c).is_none() {
        return false;
    }
    ed.edit_with("Rotate", |b| {
        let Some(at) = b.board().component(c).map(|x| x.position) else {
            return;
        };
        b.rotate_component(c, at, deg);
        if snap_to_file_grid {
            tr_io_refeda::pcbwrite::snap_component_to_file_grid(b, c);
        }
    });
    true
}

/// Click of Place › Via: a through via at `at` on `net` (the net of the copper under the click). Diameter and hole
/// are the placement defaults when set, else the preferred values of the routing via style rule that applies to
/// the net; `snap` puts both onto the length grid of the caller.
pub fn via(
    ed: &mut BoardEditor,
    at: Point,
    net: Option<NetId>,
    diameter: Option<Coord>,
    hole: Option<Coord>,
    snap: impl Fn(Coord) -> Coord,
) -> ViaId {
    let (d, h) = ed.board.via_style(net);
    let d = snap(diameter.unwrap_or(d.preferred));
    // R-Q-115: the hole stays below the diameter AFTER both are on the file's grid (two sizes that snap to the same
    // value would otherwise give hole == diameter): the largest grid length below the diameter
    let mut h = snap(hole.unwrap_or(h.preferred));
    let mut k = 1;
    while h >= d && k < d {
        h = snap(d - k);
        k *= 2;
    }
    ed.add_via(at, d, h, net, "Place Via")
}

/// End of Place › Track: the corners `pts` become track segments on `layer` and `net` as ONE undo step. Width =
/// the placement default when set, else the preferred width of the width rule that applies to the net there.
pub fn track(
    ed: &mut BoardEditor,
    layer: Layer,
    pts: &[Point],
    net: Option<NetId>,
    width: Option<Coord>,
) -> Vec<TrackId> {
    // R-Q-115: onto the file's length grid (a width typed on a KiCad board – 1 nm – is no 1e-4 mil length of a PcbDoc
    // and its writer would refuse it), like free_pad
    let w =
        crate::route::file_len(width.unwrap_or_else(|| ed.board.width_rule(net, layer).preferred));
    let segs: Vec<_> = pts
        .windows(2)
        .map(|ab| (layer, ab[0], ab[1], w, net))
        .collect();
    ed.add_tracks(&segs, "Place Track")
}

/// Place › Line on a layer without copper (Q-120): the pieces through `pts` as graphic lines on `layer`, no net,
/// `width` or 10 mil – ONE undo step "Place Line".
pub fn line(
    ed: &mut BoardEditor,
    layer: Layer,
    pts: &[Point],
    width: Option<Coord>,
) -> Vec<TrackId> {
    let w = width.unwrap_or(tr_model::units::mil(10.0));
    let segs: Vec<_> = pts
        .windows(2)
        .map(|ab| (layer, ab[0], ab[1], w, None))
        .collect();
    ed.add_tracks(&segs, "Place Line")
}

/// Third click of Place › Arc (Center): the arc about `center` with `radius` from angle `start` to `end` (degrees,
/// counter-clockwise from +X) and line width `width` on `layer`, without a net – ONE undo step. None when the
/// radius is not positive or the two angles are the same (the tool then starts over).
pub fn board_arc(
    ed: &mut BoardEditor,
    layer: Layer,
    center: Point,
    radius: Coord,
    start: f64,
    end: f64,
    width: Coord,
) -> Option<tr_model::ArcId> {
    if radius <= 0 || (end - start).abs() <= 1e-9 {
        return None;
    }
    Some(ed.add_arc(layer, center, radius, start, end, width, None, "Place Arc"))
}

/// Second corner of Place › Fill: the rectangle between the opposite corners `a` and `c` on `layer` – ONE undo
/// step. None when the corners share an X or a Y (the tool waits for a real corner).
pub fn board_fill(
    ed: &mut BoardEditor,
    layer: Layer,
    a: Point,
    c: Point,
) -> Option<tr_model::FillId> {
    if a.x == c.x || a.y == c.y {
        return None;
    }
    Some(ed.add_fill(layer, a, c, "Place Fill"))
}

/// End of Place › Solid Region: the closed outline through `pts` on `layer` with `net` – ONE undo step. None for
/// fewer than three corners or corners on one line (the tool then drops the outline).
pub fn board_region(
    ed: &mut BoardEditor,
    layer: Layer,
    pts: &[Point],
    net: Option<NetId>,
) -> Option<tr_model::RegionId> {
    if pts.len() < 3 || crate::ring_area2(pts) == 0 {
        return None;
    }
    Some(ed.add_region(layer, pts, net, "Place Solid Region"))
}

/// What a click of Place › String puts on the board.
pub struct BoardString<'a> {
    pub layer: Layer,
    pub at: Point,
    pub height: Coord,
    pub stroke_width: Coord,
    pub text: &'a str,
    /// Degrees counter-clockwise (Space turns the string on the cursor by 90).
    pub rotation: f64,
    pub mirrored: bool,
}

/// Click of Place › String – ONE undo step.
pub fn board_string(ed: &mut BoardEditor, s: &BoardString) -> tr_model::TextId {
    ed.edit_with("Place String", |b| {
        let id = b.add_text(s.layer, s.at, s.height, s.text);
        if let Some(t) = b.text_mut(id) {
            t.stroke_width = s.stroke_width;
            t.rotation = s.rotation;
            t.mirrored = s.mirrored;
        }
        id
    })
}

/// The designator Place › Pad gives the next free pad of a board when none was typed: the highest number among
/// the free pads + 1.
pub fn next_free_pad_name(board: &tr_model::Board) -> String {
    let next = board
        .pads()
        .iter()
        .filter(|p| p.component.is_none())
        .filter_map(|p| p.name.parse::<u32>().ok())
        .max()
        .unwrap_or(0)
        + 1;
    next.to_string()
}

/// Third click of Place › Dimension › Linear on a board: a linear dimension on `layer` between the reference points
/// `r0` and `r1`, measured along `angle` (degrees: 0 horizontal, 90 vertical), its dimension line through `at` – ONE
/// undo step "Place Dimension". Returns its index in `Board::dimensions`; None when the points have no length along
/// that direction or the layer cannot hold a dimension (an inner copper layer).
pub fn linear_dimension(
    ed: &mut BoardEditor,
    layer: Layer,
    r0: Point,
    r1: Point,
    at: Point,
    angle: f64,
) -> Option<usize> {
    let (d, rec) = tr_io_refeda::pcbdoc::new_linear_dimension(&ed.board, layer, r0, r1, at, angle)?;
    Some(ed.add_dimension(d, rec, "Place Dimension"))
}

/// Click of Place › Pad on a board: a free round through-hole pad `name` at `at` on `net` (the net of the copper
/// under the click). Size and hole are the placement defaults when set, else 60 / 30 mil; both go onto the file's
/// own length grid.
pub fn free_pad(
    ed: &mut BoardEditor,
    at: Point,
    name: &str,
    size: Option<Coord>,
    hole: Option<Coord>,
    net: Option<NetId>,
) -> PadId {
    let fr = |v: Coord| crate::route::file_len(v);
    let size = fr(size.unwrap_or(tr_model::units::mil(60.0)));
    let hole = fr(hole.unwrap_or(tr_model::units::mil(30.0)));
    ed.edit_with("Place Pad", |b| {
        b.add_th_pad(
            None,
            name,
            at,
            tr_model::PadShape::round(size),
            tr_model::Hole::round(hole.min(size), true),
            net,
        )
    })
}

/// Click of Place › Pad: a free pad like `like` with the designator `name` at `at` on `net`, ONE undo step.
pub fn pad_like(
    ed: &mut BoardEditor,
    like: &tr_model::Pad,
    at: Point,
    name: &str,
    net: Option<NetId>,
) -> PadId {
    ed.edit_with("Place Pad", |b| {
        let id = b.add_pad_like(like, at, name);
        if let Some(p) = b.pad_mut(id) {
            p.net = net;
        }
        // a mask rule may close the opening on this layer, as it is when the saved board is read again
        b.retent_by_rule(id);
        id
    })
}

/// Close of Place › Polygon Pour: the closed outline `c` becomes a solid pour on `layer` and `net`, put on the
/// file's 1e-4 mil grid (the polygon record stores mil text), named by the naming scheme and poured at once – ONE
/// undo step "Place Polygon Pour".
pub fn polygon_pour(
    ed: &mut BoardEditor,
    layer: Layer,
    c: &tr_model::Contour,
    net: Option<NetId>,
) -> tr_model::PolygonId {
    let c = crate::outline_edit::on_file_grid(c);
    let name = crate::new_polygon_name(&ed.board, layer, net);
    ed.add_polygon_outline(
        layer,
        c,
        net,
        &name,
        |b, id| {
            crate::repour(b, Some(&[id]))
                .0
                .polygon(id)
                .and_then(|p| p.fill.clone())
        },
        "Place Polygon Pour",
    )
}

/// Close of Design › Board Shape › Redefine Board Shape: `c` replaces the board shape as ONE undo step "Redefine
/// Board Shape". With `auto_repour` the pours the edge can touch are poured again in that step, else they are
/// listed as modified (Repour Modified). Returns the Messages sentence about objects now outside the shape.
pub fn board_shape(
    lb: &mut crate::project::LoadedBoard,
    c: tr_model::Contour,
    auto_repour: bool,
) -> Option<String> {
    let touched =
        crate::pour_edit::commit_board_shape(&mut lb.ed, c, auto_repour, "Redefine Board Shape");
    if !auto_repour {
        lb.modified_pours.extend(touched);
    }
    crate::pour_edit::outside_message(lb.board())
}

/// Close of Place › Polygon Pour Cutout / Design › Board Shape › Define Board Cutout (Q-053 spec §4.1): the closed
/// outline `c` becomes a free region of `kind` – a polygon pour cutout on `layer` (a copper layer; refused with the
/// reason otherwise), a board cutout on Multi-Layer whatever layer is current – without a net, with straight edges
/// on the file's 1e-4 mil grid ([`crate::pour_edit::region_ring`]), as ONE undo step named after the command. The pours it reaches follow by the cutout watch
/// ([`crate::pour_edit::watch_cutouts`]) inside the same step.
pub fn cutout(
    ed: &mut BoardEditor,
    layer: Layer,
    c: &tr_model::Contour,
    kind: tr_model::RegionKind,
) -> Result<tr_model::RegionId, String> {
    let (layer, label) = match kind {
        tr_model::RegionKind::BoardCutout => (Layer::MultiLayer, "Define Board Cutout"),
        tr_model::RegionKind::PolygonCutout => {
            if !matches!(layer, Layer::Copper(_)) {
                return Err("the current layer is not a copper layer – nothing placed".to_string());
            }
            (layer, "Place Polygon Pour Cutout")
        }
        tr_model::RegionKind::Copper
        | tr_model::RegionKind::Cavity
        | tr_model::RegionKind::Named => return Err("not a cutout kind".to_string()),
    };
    let outer = crate::pour_edit::region_ring(c);
    Ok(ed.edit_with(label, |b| {
        b.add_region(layer, tr_model::Shape::new(outer), kind, None)
    }))
}
