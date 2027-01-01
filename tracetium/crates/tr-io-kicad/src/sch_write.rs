//! Saving an edited sheet: the file's own tree is patched, never regenerated.
//!
//! [`patch`] compares the edited model sheet with the sheet as it was read (object by object – ids are positions
//! and never change) and rewrites exactly the arguments of the lists whose object changed: a moved label is two
//! numbers in one line. Untouched lists go out with the bytes they were read with; the format version, the uuids
//! and everything the model does not know stay as they are.
//!
//! All or nothing: a change this writer cannot express yet is reported and NOTHING is written – a file is never
//! saved with a part of the user's edits silently missing. Before the text is handed out it is read again with
//! the reader and compared with the edited sheet; a difference is an error, not a file.
//!
//! What can be saved today: moving wires, buses, bus entries, junctions, no-connects, labels of every kind, free
//! text, symbols
//! (with their fields), power symbols and sheet symbols (with their pins); resizing a sheet symbol; a pin of a sheet
//! symbol slid along its side or put on another side, deleted, or new; wires that gained corners; new text of
//! labels and of symbol fields (reference, value, others); renamed, deleted and new fields of a symbol
//! ([`crate::sch_fields`]); deleting any of these; new wires, buses, junctions,
//! no-connects and local labels; turning and mirroring; new symbols, power symbols, global and hierarchical labels
//! as copies of one the sheet already holds (paste, duplicate); new free text. Everything else (symbols from a library, resizing …) is refused with a
//! sentence naming the object.
//!
//! A sheet file that is used several times keeps one reference per placement: a changed reference goes into the
//! `(path …)` list of the placement the sheet shows ([`SheetFile::shown`]) and nowhere else; the symbol's own
//! `Reference` property – a copy of the first placement listed – follows only when that is the one shown.

use crate::num::{coord_to_mm, mm_to_coord};
use crate::sch_fields::{self, differences, Changes};
use crate::sch_place::{Placing, Template};
use crate::sch_read::{
    field_base, field_view, justify, read_sch_bytes, Link, Placement, SheetFile,
};
use crate::sexpr::{Doc, Kind, Node};
use std::collections::BTreeMap;
use tr_model::sch::{SchKind, SchObject, Sheet};
use tr_model::units::{Coord, Point};

/// The result of [`patch`]: the new file text and what was done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patched {
    pub text: String,
    /// Lists with a rewritten argument.
    pub changed: usize,
    /// Lists added (new objects, extra pieces of a wire that gained corners).
    pub added: usize,
    /// Lists removed.
    pub deleted: usize,
    /// What the user must know about this save, as sentences (a board: zones written without their stored fill).
    pub notes: Vec<String>,
}

impl Patched {
    /// Lists were added or removed: object ids of a fresh read differ from the edited sheet's.
    pub fn structural(&self) -> bool {
        self.added + self.deleted > 0
    }
}

/// First format version of the newer writing dialect (8.0: one list per line, tab indent, quoted uuids).
pub(crate) const NEW_DIALECT: u32 = 20_231_120;
/// First format version that stores a symbol's references inside the symbol (`instances`).
pub const INSTANCES_IN_SYMBOL: u32 = 20_230_121;

/// A random version-4 uuid. The randomness comes from the standard library's per-process hash keys (seeded by the
/// operating system), mixed with the clock and a counter – no crate needed.
pub fn new_uuid() -> String {
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let word = |salt: u64| {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(salt);
        h.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos()),
        );
        h.write_u32(std::process::id());
        h.finish()
    };
    let (a, b) = (word(0x9E37_79B9_7F4A_7C15), word(0xC2B2_AE3D_27D4_EB4F));
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&a.to_be_bytes());
    bytes[8..].copy_from_slice(&b.to_be_bytes());
    bytes[6] = (bytes[6] & 0x0F) | 0x40;
    bytes[8] = (bytes[8] & 0x3F) | 0x80;
    let hex: String = bytes.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// Sheet coordinates are written with at most four decimals of a millimetre (what the files hold).
pub(crate) const DECIMALS: usize = 4;

struct Ctx<'a> {
    src: &'a str,
    flip: Coord,
    changed: usize,
}

impl Ctx<'_> {
    /// Set argument `i` of `n` to the coordinate `c` – only when the number there means something else.
    fn set_coord(&mut self, n: &mut Node, i: usize, c: Coord) -> bool {
        let old = n.arg(self.src, i).and_then(|v| mm_to_coord(&v));
        if old == Some(c) {
            return false;
        }
        n.set_arg(i, &coord_to_mm(c, DECIMALS))
    }
    /// `(name x y …)` of `n` := the model point `p`.
    fn set_point(&mut self, n: &mut Node, name: &str, p: Point) -> Result<bool, String> {
        let (src, flip) = (self.src, self.flip);
        let Some(at) = n.child_mut(src, name) else {
            return Err(format!("the list has no ({name} …)"));
        };
        let a = self.set_coord(at, 0, p.x);
        let b = self.set_coord(at, 1, flip - p.y);
        Ok(a || b)
    }
    /// The two points of a `(pts (xy …) (xy …))` list.
    fn set_segment(&mut self, n: &mut Node, a: Point, b: Point) -> Result<bool, String> {
        let (src, flip) = (self.src, self.flip);
        let Some(pts) = n.child_mut(src, "pts") else {
            return Err("the list has no (pts …)".into());
        };
        let Some(items) = pts.items_mut() else {
            return Err("(pts …) is not a list".into());
        };
        let mut xy: Vec<&mut Node> = items
            .iter_mut()
            .skip(1)
            .filter(|c| c.is(src, "xy"))
            .collect();
        if xy.len() != 2 {
            return Err(format!("(pts …) holds {} points, not 2", xy.len()));
        }
        let mut any = false;
        for (node, p) in xy.iter_mut().zip([a, b]) {
            any |= self.set_coord(node, 0, p.x);
            any |= self.set_coord(node, 1, flip - p.y);
        }
        Ok(any)
    }
}

/// Characters a net name cannot carry as they are (the files spell them as `{slash}` … – not written yet).
fn plain_name(s: &str) -> bool {
    !s.is_empty()
        && !s.chars().any(|c| {
            matches!(
                c,
                '/' | '\\' | ':' | '"' | '<' | '>' | '{' | '}' | ' ' | '\t' | '\n' | '\r'
            )
        })
}

/// One of the eight ways a symbol can be turned over on a sheet: an optional flip of x, then `turns` quarter turns
/// counter-clockwise (model axes, Y up).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Turn {
    turns: u8,
    flip: bool,
}

/// The symbol lies as it did.
const STILL: Turn = Turn {
    turns: 0,
    flip: false,
};

impl Turn {
    fn apply(self, p: Point) -> Point {
        let mut q = if self.flip { Point::new(-p.x, p.y) } else { p };
        for _ in 0..self.turns % 4 {
            q = Point::new(-q.y, q.x);
        }
        q
    }
}

/// Does the turn `t` about the symbol origin carry the child `cb` of a symbol at `b_origin` onto the child `ce` of
/// a symbol at `e_origin`? (Anchor, corner box and every point. A line has no anchor: its location only repeats a point,
/// and the editor leaves one at the sheet origin where it is.)
fn carried(t: Turn, b_origin: Point, e_origin: Point, cb: &SchObject, ce: &SchObject) -> bool {
    let was = |p: Point| t.apply(p - b_origin);
    let is = |p: Point| p - e_origin;
    let boxed = |p: Point, q: Point| (p.x.min(q.x), p.y.min(q.y), p.x.max(q.x), p.y.max(q.y));
    let anchor = match (cb.corner, ce.corner) {
        (Some(c0), Some(c1)) => boxed(was(cb.location), was(c0)) == boxed(is(ce.location), is(c1)),
        (None, None) => {
            (cb.kind.is_drawn_by_points() && !cb.points.is_empty())
                || was(cb.location) == is(ce.location)
        }
        _ => false,
    };
    anchor
        && cb.points.len() == ce.points.len()
        && cb
            .points
            .iter()
            .zip(&ce.points)
            .all(|(p, q)| was(*p) == is(*q))
}

/// How the editor turned the symbol whose object is `edited.objects[i]` (root list `r`): the one rotation / mirror
/// that carries every pin and body graphic of the symbol as read onto where it lies now. The editor turns a symbol
/// by turning each of its children on the sheet, so the children say exactly what was done; the symbol's own
/// rotation number and mirror flag only choose between candidates that fit equally (a symmetric symbol).
fn turn_of(file: &SheetFile, edited: &Sheet, i: usize, r: u32) -> Result<Turn, String> {
    let base = &file.sheet;
    let (b, e) = (&base.objects[i], &edited.objects[i]);
    let by_flags = Turn {
        turns: (4 + e.orientation % 4 - b.orientation % 4) % 4,
        flip: b.mirrored != e.mirrored,
    };
    let mut candidates = vec![by_flags];
    for flip in [false, true] {
        for turns in 0..4 {
            let t = Turn { turns, flip };
            if t != by_flags {
                candidates.push(t);
            }
        }
    }
    let n = base.objects.len().min(edited.objects.len());
    let children: Vec<usize> = (0..n)
        .filter(|k| {
            file.links.get(*k) == Some(&Link::Derived { root: r })
                && !base.objects[*k].deleted
                && !edited.objects[*k].deleted
        })
        .collect();
    let fits = |t: Turn| {
        children.iter().all(|k| {
            carried(
                t,
                b.location,
                e.location,
                &base.objects[*k],
                &edited.objects[*k],
            )
        })
    };
    candidates.into_iter().find(|t| fits(*t)).ok_or_else(|| {
        "its pins and graphics lie as no rotation or mirror of the symbol".to_string()
    })
}

/// The placement stored in a `(symbol …)` list: the angle of `(at x y angle)` and `(mirror x|y)`.
fn placement_of(node: &Node, src: &str) -> Placement {
    let angle = node
        .child(src, "at")
        .and_then(|a| a.arg(src, 2))
        .and_then(|a| a.parse::<f64>().ok())
        .map_or(0, |a| a.round() as i32)
        .rem_euclid(360);
    let mirror = node.prop(src, "mirror").unwrap_or_default().into_owned();
    Placement {
        angle,
        mirror_x: mirror == "x",
        mirror_y: mirror == "y",
    }
}

/// The placement that shows a symbol stored as `was` after the editor turned it by `t`. The files spell a placement
/// as an angle plus at most one mirror; of the spellings that mean the same, the one without a mirror is taken
/// first, then the one that keeps the angle the file has.
fn turned_placement(was: Placement, t: Turn) -> Placement {
    let (ex, ey) = (Point::new(1, 0), Point::new(0, 1));
    let want = (t.apply(was.apply(ex)), t.apply(was.apply(ey)));
    let angles = [was.angle, 0, 90, 180, 270];
    let mirrors = [(was.mirror_x, was.mirror_y), (true, false), (false, true)];
    // no mirror at any angle; then a mirror at the angle the file has; then any mirror at any angle
    let none = angles.iter().map(|a| (*a, (false, false)));
    let same_angle = mirrors.iter().map(|m| (was.angle, *m));
    let rest = mirrors
        .iter()
        .flat_map(|m| angles.iter().map(move |a| (*a, *m)));
    for (angle, (mirror_x, mirror_y)) in none.chain(same_angle).chain(rest) {
        let p = Placement {
            angle,
            mirror_x,
            mirror_y,
        };
        if (p.apply(ex), p.apply(ey)) == want {
            return p;
        }
    }
    was
}

/// Write a placement into a `(symbol …)` list: the angle argument of `(at …)` and the `(mirror …)` list, which is
/// added after `(at …)` with the white space of its neighbour, changed, or taken out. Returns whether text changed.
fn set_placement(node: &mut Node, src: &str, p: Placement) -> Result<bool, String> {
    let was = placement_of(node, src);
    if was == p {
        return Ok(false);
    }
    let Some(items) = node.items_mut() else {
        return Err("the symbol is not a list".into());
    };
    let Some(at_index) = items.iter().position(|c| c.is(src, "at")) else {
        return Err("the symbol has no (at …)".into());
    };
    if was.angle != p.angle {
        let at = &mut items[at_index];
        let text = p.angle.to_string();
        if !at.set_arg(2, &text) {
            match at.items_mut() {
                Some(a) if a.len() == 3 => a.push(Node::atom(text)),
                _ => return Err("(at …) of the symbol has no place for an angle".into()),
            }
        }
    }
    let word = match (p.mirror_x, p.mirror_y) {
        (true, _) => Some("x"),
        (_, true) => Some("y"),
        _ => None,
    };
    let have = items.iter().position(|c| c.is(src, "mirror"));
    match (have, word) {
        (Some(k), None) => {
            items.remove(k);
        }
        (Some(k), Some(w)) => {
            if !items[k].set_arg(0, w) {
                return Err("(mirror …) of the symbol has no argument".into());
            }
        }
        (None, Some(w)) => {
            let lead = items
                .get(at_index + 1)
                .map_or(" ".to_string(), |next| next.lead.get(src).to_string());
            let list = Node::list(vec![Node::atom("mirror").with_lead(""), Node::atom(w)]);
            items.insert(at_index + 1, list.with_lead(lead));
        }
        (None, None) => {}
    }
    Ok(true)
}

/// Text upside down or reading downwards does not exist in the file format: the same box, drawn readable.
fn readable(orientation: u8, justification: u8) -> (u8, u8) {
    if orientation % 4 >= 2 {
        (orientation % 4 - 2, 8 - justification.min(8))
    } else {
        (orientation % 4, justification.min(8))
    }
}

/// Make a symbol field (`(property …)` list) show with the model orientation and justification of `e` under the
/// symbol placement `place`: the field's angle (third number of `(at …)`) and the words of its `(justify …)` list
/// inside `(effects …)`, both stored in the symbol's frame ([`field_view`]). The editor keeps a field's side when
/// its symbol is mirrored; the file then needs the other word. A centred field has no `(justify …)` list.
/// Returns whether the list changed.
fn show_field(
    field: &mut Node,
    src: &str,
    place: Placement,
    e: &SchObject,
) -> Result<bool, String> {
    let want = readable(e.orientation, e.justification);
    let angle_now = field
        .child(src, "at")
        .and_then(|a| a.arg(src, 2))
        .and_then(|a| a.parse::<f64>().ok())
        .map_or(0, |a| a.round() as i32)
        .rem_euclid(360);
    let (side_now, height_now) = justify(field, src);
    if field_view(place, angle_now, side_now, height_now) == want {
        return Ok(false);
    }
    let mut found = None;
    for angle in [0, 90] {
        for side in 0..3u8 {
            for height in 0..3u8 {
                if field_view(place, angle, side, height) == want {
                    found = Some((angle, side, height));
                }
            }
        }
    }
    let Some((angle, side, height)) = found else {
        return Err("no field angle shows the text as edited".into());
    };
    if angle != angle_now {
        let Some(at) = field.child_mut(src, "at") else {
            return Err("the list has no (at …)".into());
        };
        if !at.set_arg(2, &angle.to_string()) {
            match at.items_mut() {
                Some(items) if items.len() == 3 => items.push(Node::atom(angle.to_string())),
                _ => return Err("(at …) has no place for an angle".into()),
            }
        }
    }
    if (side, height) != (side_now, height_now) {
        let Some(effects) = field.child_mut(src, "effects") else {
            return Err("the field has no (effects …) to hold its justification".into());
        };
        let Some(items) = effects.items_mut() else {
            return Err("the field's (effects …) is not a list".into());
        };
        let have = items.iter().position(|c| c.is(src, "justify"));
        let mirror = have.is_some_and(|i| items[i].has_flag(src, "mirror"));
        let mut words: Vec<Node> = Vec::new();
        match side {
            0 => words.push(Node::atom("left")),
            2 => words.push(Node::atom("right")),
            _ => {}
        }
        match height {
            0 => words.push(Node::atom("bottom")),
            2 => words.push(Node::atom("top")),
            _ => {}
        }
        if mirror {
            words.push(Node::atom("mirror"));
        }
        match (have, words.is_empty()) {
            (Some(i), true) => {
                items.remove(i);
            }
            (Some(i), false) => {
                if let Kind::List { items: j, .. } = &mut items[i].kind {
                    j.truncate(1);
                    j.extend(words);
                }
            }
            (None, false) => {
                // after (font …), with the white space (font …) has in front: fits either writing dialect
                let font = items.iter().position(|c| c.is(src, "font"));
                let lead = font.map_or(" ".to_string(), |i| items[i].lead.get(src).to_string());
                let mut all = vec![Node::atom("justify").with_lead("")];
                all.extend(words);
                items.insert(font.map_or(1, |i| i + 1), Node::list(all).with_lead(lead));
            }
            (None, true) => {}
        }
    }
    Ok(true)
}

/// A label turned by the editor: the angle of `(at x y angle)` and the side word of `(justify …)` – the files
/// write `left` for 0° and 90°, `right` for 180° and 270° (counted over shipped projects).
fn set_label_angle(
    node: &mut Node,
    src: &str,
    quarter: u8,
    with_side: bool,
) -> Result<bool, String> {
    let angle = (quarter as u32 % 4) * 90;
    let Some(at) = node.child_mut(src, "at") else {
        return Err("the list has no (at …)".into());
    };
    let text = angle.to_string();
    let old = at.arg(src, 2).map(|a| a.into_owned());
    if old.as_deref() == Some(text.as_str()) {
        return Ok(false);
    }
    if !at.set_arg(2, &text) {
        match at.items_mut() {
            Some(a) if a.len() == 3 => a.push(Node::atom(text)),
            _ => return Err("(at …) has no place for an angle".into()),
        }
    }
    if with_side {
        let side = if angle >= 180 { "right" } else { "left" };
        if let Some(just) = node
            .child_mut(src, "effects")
            .and_then(|e| e.child_mut(src, "justify"))
        {
            for word in just.items_mut().into_iter().flatten().skip(1) {
                if matches!(word.raw(src), Some("left" | "right")) {
                    word.set_raw(side);
                }
            }
        }
    }
    Ok(true)
}

/// A new sheet symbol (Q-354 D5), written from its own model object and its `Sheetname` / `Sheetfile` fields where
/// they sit, with its own uuid (a child sheet's placement chain names it) and the next page number. Not yet: pins,
/// more fields, a sheet placed several times (one stored placement per path would be needed).
fn new_sheet_symbol(
    version: u32,
    le: &str,
    edited: &Sheet,
    e: &SchObject,
    flip: Coord,
    placing: &crate::sch_place::Placing,
    sheets_before: usize,
) -> Result<Node, String> {
    let kids: Vec<&SchObject> = edited
        .objects
        .iter()
        .filter(|c| c.owner == Some(e.id) && !c.deleted)
        .collect();
    if kids.iter().any(|c| c.kind == SchKind::SheetEntry) {
        return Err("a new sheet symbol with pins is not saved yet".into());
    }
    if kids.iter().any(|c| c.kind == SchKind::Parameter) {
        return Err(
            "a new sheet symbol with more fields than its name and file is not saved yet".into(),
        );
    }
    let field = |k: SchKind| kids.iter().find(|c| c.kind == k);
    let (Some(name), Some(file)) = (field(SchKind::SheetName), field(SchKind::SheetFileName))
    else {
        return Err("a sheet symbol needs its sheet name and file name".into());
    };
    let [path] = placing.paths else {
        return Err(
            "this sheet is used several times (or opened without its project) – a new sheet symbol is not saved yet"
                .into(),
        );
    };
    let size = e
        .corner
        .map(|c| c - e.location)
        .filter(|d| d.x > 0 && d.y < 0)
        .ok_or("a sheet symbol needs a width and a height")?;
    let uuid = match e.props.get("UniqueID") {
        Some(u) if !u.is_empty() => u.to_string(),
        _ => new_uuid(),
    };
    let page = (sheets_before + 2).to_string();
    let at = |p: Point| (p.x, flip - p.y);
    crate::blank::sheet_symbol_node(
        version,
        le,
        &crate::blank::NewSymbol {
            at: at(e.location),
            size: (size.x, -size.y),
            name: (&name.text, at(name.location)),
            file: (&file.text, at(file.location)),
            project: placing.project,
            path,
            page: &page,
            uuid: &uuid,
        },
    )
}

fn describe(o: &SchObject) -> String {
    let what = match o.kind {
        SchKind::Component => "symbol",
        SchKind::Designator => "reference",
        SchKind::Parameter => "field",
        SchKind::Wire => "wire",
        SchKind::Bus => "bus",
        SchKind::Junction => "junction",
        SchKind::NoErc => "no-connect",
        SchKind::BusEntry => "bus entry",
        SchKind::NetLabel => "label",
        SchKind::Port => "hierarchical label",
        SchKind::PowerPort => "power / global label",
        SchKind::Label => "text",
        SchKind::SheetSymbol => "sheet symbol",
        SchKind::SheetEntry => "sheet pin",
        SchKind::SheetName => "sheet name",
        SchKind::SheetFileName => "sheet file name",
        _ => "object",
    };
    // a field is known by its name, everything else by the text it shows
    let by_name = o.text.is_empty() || (o.kind == SchKind::Parameter && !o.name.is_empty());
    let t = if by_name { &o.name } else { &o.text };
    if t.is_empty() {
        what.to_string()
    } else {
        format!("{what} {t}")
    }
}

/// A symbol by its reference: `symbol R7 (Device:R)`.
fn describe_symbol(sheet: &Sheet, o: &SchObject) -> String {
    let reference = sheet
        .objects
        .iter()
        .find(|c| !c.deleted && c.owner == Some(o.id) && c.kind == SchKind::Designator)
        .map(|c| c.text.as_str())
        .unwrap_or_default();
    format!("symbol {reference} ({})", o.name)
}

/// A new root-level list in the file's own dialect. `body` uses `{nl}` for a line break with one more indent step
/// than the list itself, `{nl2}` for two steps … (7.0 dialect) or is given per dialect by the callers.
fn template(version: u32, line_end: &str, old: &str, new: &str) -> Option<Node> {
    let text = if version >= NEW_DIALECT { new } else { old };
    let text = text.replace('\n', line_end);
    let d = Doc::parse(text.clone()).ok()?;
    let mut n = d.nodes.first()?.clone();
    n.detach(&text);
    Some(n)
}

fn mm(c: Coord) -> String {
    coord_to_mm(c, DECIMALS)
}

/// A new wire or bus between two model points.
fn new_line(version: u32, le: &str, kind: &str, a: Point, b: Point, flip: Coord) -> Option<Node> {
    let (x1, y1, x2, y2) = (mm(a.x), mm(flip - a.y), mm(b.x), mm(flip - b.y));
    let u = new_uuid();
    template(
        version,
        le,
        &format!(
            "\n  ({kind} (pts (xy {x1} {y1}) (xy {x2} {y2}))\n    (stroke (width 0) (type default))\n    (uuid {u})\n  )"
        ),
        &format!(
            "\n\t({kind}\n\t\t(pts\n\t\t\t(xy {x1} {y1}) (xy {x2} {y2})\n\t\t)\n\t\t(stroke\n\t\t\t(width 0)\n\t\t\t(type default)\n\t\t)\n\t\t(uuid \"{u}\")\n\t)"
        ),
    )
}

fn new_point(version: u32, le: &str, kind: &str, p: Point, flip: Coord) -> Option<Node> {
    let (x, y) = (mm(p.x), mm(flip - p.y));
    let u = new_uuid();
    if kind == "junction" {
        template(
            version,
            le,
            &format!("\n  (junction (at {x} {y}) (diameter 0) (color 0 0 0 0)\n    (uuid {u})\n  )"),
            &format!(
                "\n\t(junction\n\t\t(at {x} {y})\n\t\t(diameter 0)\n\t\t(color 0 0 0 0)\n\t\t(uuid \"{u}\")\n\t)"
            ),
        )
    } else {
        template(
            version,
            le,
            &format!("\n  (no_connect (at {x} {y}) (uuid {u}))"),
            &format!("\n\t(no_connect\n\t\t(at {x} {y})\n\t\t(uuid \"{u}\")\n\t)"),
        )
    }
}

fn new_label(version: u32, le: &str, o: &SchObject, flip: Coord) -> Option<Node> {
    let (x, y) = (mm(o.location.x), mm(flip - o.location.y));
    let angle = (o.orientation as u32 & 3) * 90;
    let just = if angle >= 180 { "right" } else { "left" };
    let u = new_uuid();
    let mut n = template(
        version,
        le,
        &format!(
            "\n  (label \"x\" (at {x} {y} {angle}) (fields_autoplaced)\n    (effects (font (size 1.27 1.27)) (justify {just} bottom))\n    (uuid {u})\n  )"
        ),
        &format!(
            "\n\t(label \"x\"\n\t\t(at {x} {y} {angle})\n\t\t(effects\n\t\t\t(font\n\t\t\t\t(size 1.27 1.27)\n\t\t\t)\n\t\t\t(justify {just} bottom)\n\t\t)\n\t\t(uuid \"{u}\")\n\t)"
        ),
    )?;
    n.set_arg(0, &o.text);
    Some(n)
}

/// Fresh uuids for a copied `(symbol …)` list: its own and those of its `(pin "n" (uuid …))` lists.
fn fresh_uuids(node: &mut Node, src: &str) {
    if let Some(u) = node.child_mut(src, "uuid") {
        u.set_arg(0, &new_uuid());
    }
    for pin in node.items_mut().into_iter().flatten() {
        if pin.is(src, "pin") {
            if let Some(u) = pin.child_mut(src, "uuid") {
                u.set_arg(0, &new_uuid());
            }
        }
    }
}

/// Where a sheet pin sits: on the edge of its sheet symbol given by its side (0 left, 1 right, 2 top, 3 bottom), at
/// its distance below the top edge (left / right) or right of the left edge (top / bottom). This – not the pin's
/// own `location` – is what the editors move and draw; `None` for anything that is no pin of a sheet symbol.
fn entry_point(sheet: &Sheet, e: &SchObject) -> Option<Point> {
    if e.kind != SchKind::SheetEntry {
        return None;
    }
    let sym = e.owner.and_then(|s| sheet.get(s))?;
    let c = sym.corner?;
    Some(match e.style {
        1 => Point::new(c.x, sym.location.y - e.radius),
        2 => Point::new(sym.location.x + e.radius, sym.location.y),
        3 => Point::new(sym.location.x + e.radius, c.y),
        _ => Point::new(sym.location.x, sym.location.y - e.radius),
    })
}

/// A sheet pin put on another side of its sheet symbol: the angle of `(at x y angle)` IS the side for the other
/// program (measured, command-line tool 10.0.6: a pin written with 0 is moved onto the right edge when the sheet is
/// saved, 180 onto the left, 270 onto the bottom edge; 90 stays on the top edge) – and the side word of its text as
/// the shipped files write it (left edge `left`, right edge `right`, bottom `left`; top: no shipped example, `right`).
fn set_pin_side(node: &mut Node, src: &str, side: i32) -> Result<(), String> {
    let (angle, word) = match side {
        1 => ("0", "right"),
        2 => ("90", "right"),
        3 => ("270", "left"),
        _ => ("180", "left"),
    };
    let Some(at) = node.child_mut(src, "at") else {
        return Err("the pin has no (at …)".into());
    };
    if !at.set_arg(2, angle) {
        match at.items_mut() {
            Some(a) if a.len() == 3 => a.push(Node::atom(angle)),
            _ => return Err("(at …) has no place for an angle".into()),
        }
    }
    if let Some(just) = node
        .child_mut(src, "effects")
        .and_then(|e| e.child_mut(src, "justify"))
    {
        for w in just.items_mut().into_iter().flatten().skip(1) {
            if matches!(w.raw(src), Some("left" | "right")) {
                w.set_raw(word);
            }
        }
    }
    Ok(())
}

/// A new pin of a sheet symbol: a copy of a pin list the file already holds (`model`: one of the same sheet symbol
/// first – the file's own dialect and font), else a list in the dialect of the file's version; named, shaped, placed
/// and sided as the new object, with a new uuid.
fn new_sheet_pin(
    version: u32,
    le: &str,
    src: &str,
    model: Option<&Node>,
    e: &SchObject,
    at: Point,
    cx: &mut Ctx,
) -> Result<Node, String> {
    if !plain_name(&e.text) {
        return Err(format!(
            "the name \"{}\" holds a character net names are written with in a special form",
            e.text
        ));
    }
    let mut node = match model {
        Some(m) => {
            let mut n = m.clone();
            n.detach(src);
            n
        }
        None => template(
            version,
            le,
            "\n    (pin \"x\" input (at 0 0 180)\n      (effects (font (size 1.27 1.27)) (justify left))\n      (uuid 0)\n    )",
            "\n\t\t(pin \"x\" input\n\t\t\t(at 0 0 180)\n\t\t\t(uuid \"0\")\n\t\t\t(effects\n\t\t\t\t(font\n\t\t\t\t\t(size 1.27 1.27)\n\t\t\t\t)\n\t\t\t\t(justify left)\n\t\t\t)\n\t\t)",
        )
        .ok_or("no template for a sheet pin")?,
    };
    let shape = match (e.props.get("KiCadShape"), e.props.get("IOType")) {
        (Some(s @ ("input" | "output" | "bidirectional" | "tri_state" | "passive")), _) => s,
        (_, Some("1")) => "output",
        (_, Some("2")) => "input",
        (_, Some("3")) => "bidirectional",
        _ => "passive",
    };
    if !(node.set_arg(0, &e.text) && node.set_arg(1, shape)) {
        return Err("the copied pin list has no name and shape".into());
    }
    if !node
        .child_mut(src, "uuid")
        .is_some_and(|u| u.set_arg(0, &new_uuid()))
    {
        return Err("the copied pin list has no (uuid …)".into());
    }
    cx.set_point(&mut node, "at", at)?;
    set_pin_side(&mut node, src, e.style)?;
    Ok(node)
}

/// The sheet paths a symbol's field `e` has stored annotation for, in file order (the symbol's `(path …)` lists).
fn stored_paths(file: &SheetFile, base: &Sheet, e: &SchObject) -> Vec<String> {
    let uuid = e
        .owner
        .and_then(|o| base.get(o))
        .and_then(|p| p.props.get("UniqueID"))
        .unwrap_or_default();
    file.instances
        .iter()
        .filter(|x| x.symbol == uuid)
        .map(|x| x.path.clone())
        .collect()
}

/// Set the reference and / or the unit of every placement stored inside a `(symbol …)` list. Returns the number of
/// placements.
fn set_instances(node: &mut Node, src: &str, reference: Option<&str>, unit: Option<i32>) -> usize {
    match node.child_mut(src, "instances") {
        Some(inst) => set_instance_list(inst, src, reference, unit),
        None => 0,
    }
}

/// [`set_instances`] on the `(instances …)` list itself.
pub(crate) fn set_instance_list(
    inst: &mut Node,
    src: &str,
    reference: Option<&str>,
    unit: Option<i32>,
) -> usize {
    let mut count = 0;
    for project in inst.items_mut().into_iter().flatten() {
        if !project.is(src, "project") {
            continue;
        }
        for path in project.items_mut().into_iter().flatten() {
            if !path.is(src, "path") {
                continue;
            }
            count += 1;
            if let (Some(reference), Some(rf)) = (reference, path.child_mut(src, "reference")) {
                rf.set_arg(0, reference);
            }
            if let (Some(unit), Some(u)) = (unit, path.child_mut(src, "unit")) {
                u.set_arg(0, &unit.to_string());
            }
        }
    }
    count
}

/// The root index a new list named `name` goes behind: the last list of its kind; else in front of the first
/// symbol / sheet / instance table; else last.
pub(crate) fn place_after(items: &[Node], src: &str, name: &str) -> Option<u32> {
    items
        .iter()
        .rposition(|c| c.is(src, name))
        .map(|k| k as u32)
        .or_else(|| {
            items
                .iter()
                .position(|c| {
                    c.head(src).is_some_and(|h| {
                        matches!(
                            h,
                            "symbol"
                                | "sheet"
                                | "sheet_instances"
                                | "symbol_instances"
                                | "embedded_fonts"
                        )
                    })
                })
                .map(|k| k.saturating_sub(1) as u32)
                .or_else(|| (items.len() as u32).checked_sub(1))
        })
}

/// A symbol that is new on the sheet (pasted, duplicated): a copy of the list of a symbol the file already holds
/// with the same library symbol – the file's own dialect, fields and pin lists – with new uuids, placed, turned and
/// lettered as the new object is. `Err` = why it cannot be written.
fn new_symbol(
    file: &SheetFile,
    edited: &Sheet,
    e: &SchObject,
    cx: &mut Ctx,
) -> Result<Node, String> {
    let base = &file.sheet;
    let n = base.objects.len();
    if file.version < INSTANCES_IN_SYMBOL {
        return Err(
            "this file keeps references in a table of the root sheet (6.0 format) – a new symbol is not saved yet"
                .into(),
        );
    }
    let lib_id = e.props.get("LibReference").unwrap_or_default();
    let uid = e.props.get("UniqueID").unwrap_or_default();
    let kids: Vec<&SchObject> = edited
        .objects
        .iter()
        .skip(n)
        .filter(|o| !o.deleted && o.owner == Some(e.id))
        .collect();
    let is_field = |o: &SchObject| matches!(o.kind, SchKind::Designator | SchKind::Parameter);
    let drawn: Vec<&SchObject> = kids.iter().copied().filter(|o| !is_field(o)).collect();
    let fields: Vec<&SchObject> = kids.iter().copied().filter(|o| is_field(o)).collect();
    // the symbols of the file with this library symbol; the one it was copied from first
    let mut candidates: Vec<(usize, u32)> = (0..n)
        .filter_map(|k| {
            let b = &base.objects[k];
            match file.links.get(k) {
                Some(Link::Root(r))
                    if b.kind == SchKind::Component
                        && !b.deleted
                        && b.props.get("LibReference").unwrap_or_default() == lib_id =>
                {
                    Some((k, *r))
                }
                _ => None,
            }
        })
        .collect();
    candidates.sort_by_key(|(k, _)| base.objects[*k].props.get("UniqueID") != Some(uid));
    if candidates.is_empty() {
        return Err(format!(
            "a new symbol is saved as a copy of a symbol of the same sheet, and this sheet holds no \"{lib_id}\""
        ));
    }
    // the first symbol of the file that the copy can be written from; else the reason the nearest one cannot
    let mut first_error: Option<String> = None;
    for (k, r) in candidates {
        match symbol_copy(file, e, &drawn, &fields, Model { k, r, fresh: false }, cx) {
            Some(Ok(node)) => return Ok(node),
            Some(Err(why)) => {
                first_error.get_or_insert(why);
            }
            None => {}
        }
    }
    Err(first_error.unwrap_or_else(|| {
        format!(
            "its pins and graphics are not those of a \"{lib_id}\" of this sheet (a new symbol is saved as a copy of one)"
        )
    }))
}

/// The fields and the drawn children of the new symbol `e` (objects behind the file's own).
fn new_children<'a>(
    file: &SheetFile,
    edited: &'a Sheet,
    e: &SchObject,
) -> (Vec<&'a SchObject>, Vec<&'a SchObject>) {
    let n = file.sheet.objects.len();
    let is_field = |o: &SchObject| matches!(o.kind, SchKind::Designator | SchKind::Parameter);
    let kids = || {
        edited
            .objects
            .iter()
            .skip(n)
            .filter(|o| !o.deleted && o.owner == Some(e.id))
    };
    (
        kids().filter(|o| !is_field(o)).collect(),
        kids().filter(|o| is_field(o)).collect(),
    )
}

/// The template of a symbol fresh from the library ([`crate::sch_place::template`]), made once per save.
fn template_of<'t>(
    file: &SheetFile,
    lib_id: &str,
    placing: &Placing,
    made: &'t mut Vec<Result<Template, (String, String)>>,
) -> Result<&'t Template, String> {
    let at = made.iter().position(|t| match t {
        Ok(t) => t.lib_id == lib_id,
        Err((id, _)) => id == lib_id,
    });
    let at = match at {
        Some(k) => k,
        None => {
            made.push(
                crate::sch_place::template(file, lib_id, placing)
                    .map_err(|why| (lib_id.to_string(), why)),
            );
            made.len() - 1
        }
    };
    made[at].as_ref().map_err(|(_, why)| why.clone())
}

/// A symbol that is new on the sheet and no copy of one of its symbols (Place › Part): written from the template
/// of its library symbol. `None` = the new symbol's pins and graphics are not the template's.
fn new_symbol_from_library(
    file: &SheetFile,
    edited: &Sheet,
    e: &SchObject,
    placing: &Placing,
    made: &mut Vec<Result<Template, (String, String)>>,
    cx: &mut Ctx,
) -> Option<Result<Node, String>> {
    let lib_id = e.props.get("LibReference").unwrap_or_default();
    let t = match template_of(file, lib_id, placing, made) {
        Ok(t) => t,
        Err(why) => return Some(Err(why)),
    };
    if t.file.sheet.objects[t.object].kind != SchKind::Component {
        return None;
    }
    let (drawn, fields) = new_children(file, edited, e);
    symbol_copy(
        &t.file,
        e,
        &drawn,
        &fields,
        Model {
            k: t.object,
            r: t.root,
            fresh: true,
        },
        cx,
    )
}

/// The list a new symbol is copied from: object `k` of the file, its root list `r`; `fresh` = a template fresh from
/// the library ([`crate::sch_place`]) rather than a symbol of the sheet.
#[derive(Clone, Copy)]
struct Model {
    k: usize,
    r: u32,
    fresh: bool,
}

/// [`new_symbol`] from one symbol of the file (object `k`, root list `r`). `None` = the new symbol's pins and
/// graphics are not this symbol's turned or mirrored.
fn symbol_copy(
    file: &SheetFile,
    e: &SchObject,
    drawn: &[&SchObject],
    fields: &[&SchObject],
    from: Model,
    cx: &mut Ctx,
) -> Option<Result<Node, String>> {
    let Model { k, r, fresh } = from;
    let base = &file.sheet;
    let n = base.objects.len();
    let src0 = file.doc.src();
    let b = &base.objects[k];
    let model = file.doc.root()?.items().get(r as usize)?;
    let b_drawn: Vec<&SchObject> = (0..n)
        .filter(|c| file.links.get(*c) == Some(&Link::Derived { root: r }))
        .map(|c| &base.objects[c])
        .filter(|o| !o.deleted)
        .collect();
    if b_drawn.len() != drawn.len() || b_drawn.iter().zip(drawn).any(|(x, y)| x.kind != y.kind) {
        return None;
    }
    let by_flags = Turn {
        turns: (4 + e.orientation % 4 - b.orientation % 4) % 4,
        flip: b.mirrored != e.mirrored,
    };
    let mut turns = vec![by_flags];
    for flip in [false, true] {
        for q in 0..4 {
            let t = Turn { turns: q, flip };
            if t != by_flags {
                turns.push(t);
            }
        }
    }
    let t = turns.into_iter().find(|t| {
        b_drawn
            .iter()
            .zip(drawn)
            .all(|(cb, ce)| carried(*t, b.location, e.location, cb, ce))
    })?;
    let mut work = || -> Result<Node, String> {
        let mut node = model.clone();
        node.detach(src0);
        let src = cx.src;
        fresh_uuids(&mut node, src);
        cx.set_point(&mut node, "at", e.location)?;
        // unit and body style
        if e.current_part != b.current_part {
            let ok = node
                .child_mut(src, "unit")
                .is_some_and(|u| u.set_arg(0, &e.current_part.to_string()));
            if !ok {
                return Err("the copied symbol has no (unit …) to hold its unit".into());
            }
        }
        if e.display_mode != b.display_mode {
            let text = (e.display_mode + 1).to_string();
            let mut ok = false;
            for name in ["convert", "body_style"] {
                if let Some(c) = node.child_mut(src, name) {
                    ok = c.set_arg(0, &text);
                }
            }
            if !ok {
                return Err("the copied symbol has no list to hold its body style".into());
            }
        }
        // fields: the same lists as the copied symbol's, in the same order (a copy keeps the order; two fields
        // may carry the same name)
        let b_fields: Vec<(u32, &SchObject)> = (0..n)
            .filter_map(|c| match file.links.get(c) {
                Some(Link::Inner { root, item }) if *root == r && !base.objects[c].deleted => {
                    Some((*item, &base.objects[c]))
                }
                _ => None,
            })
            .collect();
        if b_fields.len() != fields.len() {
            return Err("a copied symbol with fields added or removed is not saved yet".into());
        }
        let place = turned_placement(placement_of(&node, src), t);
        let mut reference = None;
        for (f, (item, bf)) in fields.iter().zip(&b_fields) {
            if bf.name != f.name {
                return Err(format!(
                    "its field \"{}\" is not a field of the copied symbol",
                    f.name
                ));
            }
            if bf.hidden != f.hidden {
                return Err(format!("showing / hiding its field \"{}\"", f.name));
            }
            let Some(field) = node.items_mut().and_then(|c| c.get_mut(*item as usize)) else {
                return Err("a field list of the copied symbol is missing".into());
            };
            if field.arg(src, 1).as_deref() != Some(f.text.as_str()) && !field.set_arg(1, &f.text) {
                return Err("the field has no value argument".into());
            }
            cx.set_point(field, "at", f.location)?;
            show_field(field, src, place, f)?;
            if f.kind == SchKind::Designator {
                reference = Some(f.text.clone());
            }
        }
        set_placement(&mut node, src, place)?;
        let unit = (e.current_part != b.current_part).then_some(e.current_part);
        let placements = set_instances(&mut node, src, reference.as_deref(), unit);
        // a symbol fresh from the library stays unlettered (`R?`) in every placement of its sheet
        let unlettered = fresh && reference.as_deref().is_some_and(|r| r.ends_with('?'));
        if placements > 1 && !unlettered {
            return Err(format!(
                "this sheet is used {placements} times – a new symbol with a reference per placement is not saved yet"
            ));
        }
        if reference.is_none() && placements > 0 {
            return Err("the new symbol has no reference".into());
        }
        Ok(node)
    };
    Some(work())
}

/// A new power symbol: a copy of the list of a power symbol of the file with the same library symbol and net
/// name, with new uuids and the reference `reference`, its pin on the new object's spot.
fn new_power_symbol(
    file: &SheetFile,
    e: &SchObject,
    reference: &str,
    cx: &mut Ctx,
) -> Result<Node, String> {
    let base = &file.sheet;
    if file.version < INSTANCES_IN_SYMBOL {
        return Err(
            "this file keeps references in a table of the root sheet (6.0 format) – a new power symbol is not saved yet"
                .into(),
        );
    }
    let src0 = file.doc.src();
    let roots = file.doc.root().map(|r| r.items()).unwrap_or_default();
    let found = base
        .objects
        .iter()
        .enumerate()
        .find_map(|(k, b)| match file.links.get(k) {
            Some(Link::Root(r))
                if b.kind == SchKind::PowerPort
                    && !b.deleted
                    && b.props.get("KiCadKind") == Some("power_symbol")
                    && b.name == e.name
                    && b.text == e.text =>
            {
                roots.get(*r as usize).map(|m| (b, m))
            }
            _ => None,
        });
    let Some((b, model)) = found else {
        return Err(format!(
            "a new power symbol is saved as a copy of one of the same sheet, and this sheet holds no \"{}\" named {}",
            e.name, e.text
        ));
    };
    power_copy(src0, b, model, e, reference, false, cx)
}

/// [`new_power_symbol`] from the power symbol `b` (list `model` of the text `src0`). `fresh`: the list is a
/// template fresh from the library – on a sheet used several times it stays `#PWR?` in every placement.
fn power_copy(
    src0: &str,
    b: &SchObject,
    model: &Node,
    e: &SchObject,
    reference: &str,
    fresh: bool,
    cx: &mut Ctx,
) -> Result<Node, String> {
    let mut node = model.clone();
    node.detach(src0);
    let (src, flip) = (cx.src, cx.flip);
    fresh_uuids(&mut node, src);
    let origin = |n: &Node| -> Option<Point> {
        let at = n.child(src, "at")?;
        Some(Point::new(
            mm_to_coord(&at.arg(src, 0)?)?,
            flip - mm_to_coord(&at.arg(src, 1)?)?,
        ))
    };
    let t = Turn {
        turns: (4 + e.orientation % 4 - b.orientation % 4) % 4,
        flip: false,
    };
    let o_was = origin(&node).ok_or("the symbol has no (at …)")?;
    let o_now = e.location - t.apply(b.location - o_was);
    cx.set_point(&mut node, "at", o_now)?;
    if t.turns != 0 {
        let p = turned_placement(placement_of(&node, src), t);
        set_placement(&mut node, src, p)?;
    }
    let many = set_instances(&mut node, src, Some(reference), None) > 1;
    if many && !fresh {
        return Err(
            "this sheet is used several times – a new power symbol is not saved yet".into(),
        );
    }
    let reference = if many { "#PWR?" } else { reference };
    if many {
        set_instances(&mut node, src, Some(reference), None);
    }
    for c in node.items_mut().into_iter().flatten() {
        if !c.is(src, "property") {
            continue;
        }
        if let Some(f_was) = origin(c) {
            cx.set_point(c, "at", o_now + t.apply(f_was - o_was))?;
        }
        if c.arg(src, 0).as_deref() == Some("Reference") {
            c.set_arg(1, reference);
        }
    }
    Ok(node)
}

/// The highest number of the `#PWR<n>` references of the file and how many digits it is written with.
fn last_power_reference(file: &SheetFile) -> (u32, usize) {
    let src = file.doc.src();
    let mut best = (0, 2);
    for sym in file.doc.root().map(|r| r.items()).unwrap_or_default() {
        if !sym.is(src, "symbol") {
            continue;
        }
        let mut seen = |text: &str| {
            if let Some(d) = text.strip_prefix("#PWR") {
                if let Ok(v) = d.parse::<u32>() {
                    if v >= best.0 {
                        best = (v, d.len());
                    }
                }
            }
        };
        for p in sym.children(src, "property") {
            if p.arg(src, 0).as_deref() == Some("Reference") {
                if let Some(v) = p.arg(src, 1) {
                    seen(&v);
                }
            }
        }
        if let Some(inst) = sym.child(src, "instances") {
            for project in inst.children(src, "project") {
                for path in project.children(src, "path") {
                    if let Some(v) = path.prop(src, "reference") {
                        seen(&v);
                    }
                }
            }
        }
    }
    best
}

/// A new global label, hierarchical label or free text: a copy of the list of an object of the same kind the file
/// already holds (its dialect, font and inner lists), with a new uuid and the new text, place, angle and shape.
/// `None` = the sheet holds no object of that kind to copy.
fn new_text_copy(file: &SheetFile, e: &SchObject, cx: &mut Ctx) -> Option<Result<Node, String>> {
    let base = &file.sheet;
    let src0 = file.doc.src();
    let roots = file.doc.root().map(|r| r.items()).unwrap_or_default();
    let kind_of = |o: &SchObject| o.props.get("KiCadKind").unwrap_or_default().to_string();
    let shape_of = |o: &SchObject| o.props.get("KiCadShape").unwrap_or_default().to_string();
    let mut found: Vec<(&SchObject, &Node)> = base
        .objects
        .iter()
        .enumerate()
        .filter_map(|(k, b)| match file.links.get(k) {
            Some(Link::Root(r)) if b.kind == e.kind && !b.deleted && kind_of(b) == kind_of(e) => {
                roots.get(*r as usize).map(|m| (b, m))
            }
            _ => None,
        })
        .collect();
    // the nearest relative first: same shape, same angle
    found.sort_by_key(|(b, _)| {
        (
            b.text != e.text,
            shape_of(b) != shape_of(e),
            b.orientation != e.orientation,
        )
    });
    let (b, model) = found.first().copied()?;
    let mut work = || -> Result<Node, String> {
        let mut node = model.clone();
        node.detach(src0);
        let (src, flip) = (cx.src, cx.flip);
        if let Some(u) = node.child_mut(src, "uuid") {
            u.set_arg(0, &new_uuid());
        }
        if b.text != e.text {
            // a name the sheet already spells goes out as the file spells it; a new one must need no special form
            if e.kind != SchKind::Label && !plain_name(&e.text) {
                return Err(format!(
                    "the name \"{}\" holds a character net names are written with in a special form",
                    e.text
                ));
            }
            if !node.set_arg(0, &e.text) {
                return Err("the list has no text argument".into());
            }
        }
        if shape_of(b) != shape_of(e) {
            let ok = node
                .child_mut(src, "shape")
                .is_some_and(|c| c.set_arg(0, &shape_of(e)));
            if !ok {
                return Err("the copied label has no (shape …)".into());
            }
        }
        cx.set_point(&mut node, "at", e.location)?;
        if b.orientation != e.orientation {
            set_label_angle(&mut node, src, e.orientation, e.kind != SchKind::Label)?;
        }
        // lists inside (the sheet references of a global label) keep their place relative to the label
        let d = e.location - b.location;
        for c in node.items_mut().into_iter().flatten() {
            if !c.is(src, "property") {
                continue;
            }
            let was = c.child(src, "at").and_then(|at| {
                Some(Point::new(
                    mm_to_coord(&at.arg(src, 0)?)?,
                    flip - mm_to_coord(&at.arg(src, 1)?)?,
                ))
            });
            if let Some(was) = was {
                cx.set_point(c, "at", was + d)?;
            }
        }
        Ok(node)
    };
    Some(work())
}

/// A new free text from a template of the file's dialect (a sheet without any text to copy).
fn new_text(version: u32, le: &str, o: &SchObject, flip: Coord) -> Option<Node> {
    let (x, y) = (mm(o.location.x), mm(flip - o.location.y));
    let angle = (o.orientation as u32 & 3) * 90;
    let u = new_uuid();
    let mut n = template(
        version,
        le,
        &format!(
            "\n  (text \"x\" (at {x} {y} {angle})\n    (effects (font (size 1.27 1.27)) (justify left bottom))\n    (uuid {u})\n  )"
        ),
        &format!(
            "\n\t(text \"x\"\n\t\t(exclude_from_sim no)\n\t\t(at {x} {y} {angle})\n\t\t(effects\n\t\t\t(font\n\t\t\t\t(size 1.27 1.27)\n\t\t\t)\n\t\t\t(justify left bottom)\n\t\t)\n\t\t(uuid \"{u}\")\n\t)"
        ),
    )?;
    n.set_arg(0, &o.text);
    Some(n)
}

/// Patch the file of `file` so that it holds `edited`. `Err` = the sentences of what cannot be saved yet (nothing
/// is to be written then).
pub fn patch(file: &SheetFile, edited: &Sheet) -> Result<Patched, Vec<String>> {
    patch_with(file, edited, &Placing::default())
}

/// [`patch`] with what symbols fresh from a library need (Place › Part): the symbol libraries a part may have been
/// taken from and, for the first symbol of a sheet, the design's sheet paths. A new symbol is written as a copy
/// of a symbol of the sheet with the same library symbol when one fits (paste, duplicate), else from the template
/// of its library symbol ([`crate::sch_place`]); a library symbol the sheet does not hold yet is embedded.
pub fn patch_with(
    file: &SheetFile,
    edited: &Sheet,
    placing: &Placing,
) -> Result<Patched, Vec<String>> {
    let base = &file.sheet;
    let mut doc = file.doc.clone();
    let src_owned = doc.src().to_string();
    let src = src_owned.as_str();
    let le = doc.line_end();
    let version = file.version;
    let flip = file.flip_y;
    let n = base.objects.len();
    if edited.objects.len() < n {
        return Err(vec![
            "the edited sheet holds fewer objects than the file (internal error)".into(),
        ]);
    }
    let mut problems: Vec<String> = Vec::new();
    let mut cx = Ctx {
        src,
        flip,
        changed: 0,
    };
    // root index → nodes to insert after it; root indices to remove
    let mut insert: BTreeMap<u32, Vec<Node>> = BTreeMap::new();
    let mut remove: Vec<u32> = Vec::new();
    let mut gone_uuids: Vec<String> = Vec::new();
    let mut added = 0usize;
    // pins of sheet symbols: (root index, item index) to take out; (root index, new pin list) to put in
    let mut inner_remove: Vec<(u32, u32)> = Vec::new();
    let mut inner_insert: Vec<(u32, Node)> = Vec::new();
    // fields of symbols to take out: (root index, item index)
    let mut field_remove: Vec<(u32, u32)> = Vec::new();
    // symbols whose drawn pins or graphics were edited (they may only follow their symbol); true = one was turned
    let mut redrawn: BTreeMap<u32, bool> = BTreeMap::new();
    // changes a KiCad sheet has no place for
    let (mut locks, mut grids) = (0usize, false);
    // root index → the placement a turned symbol gets
    let mut placements: Vec<(u32, Placement)> = Vec::new();
    // templates of symbols fresh from a library, and the library symbols to embed for them
    let mut templates: Vec<Result<Template, (String, String)>> = Vec::new();
    let mut embedded: Vec<String> = Vec::new();
    let root_of = |i: usize| match file.links.get(i) {
        Some(Link::Root(r)) => Some(*r),
        Some(Link::Inner { root, .. }) | Some(Link::Derived { root }) => Some(*root),
        _ => None,
    };
    // is the root list of object i removed by this save?
    let root_deleted = |i: usize| {
        let Some(r) = root_of(i) else { return false };
        (0..n).any(|k| {
            file.links[k] == Link::Root(r) && edited.objects[k].deleted && !base.objects[k].deleted
        })
    };
    let Some(root) = doc.root_mut() else {
        return Err(vec!["the file has no root list".into()]);
    };
    let Some(items) = root.items_mut() else {
        return Err(vec!["the file's root is not a list".into()]);
    };

    for i in 0..n {
        let (b, e) = (&base.objects[i], &edited.objects[i]);
        let link = file.links.get(i).copied().unwrap_or(Link::None);
        if b.deleted {
            continue;
        }
        if e.deleted {
            match link {
                Link::Root(r) => {
                    remove.push(r);
                    if let Some(u) = b.props.get("UniqueID").filter(|u| !u.is_empty()) {
                        gone_uuids.push(u.to_string());
                    }
                }
                // a pin of a sheet symbol leaves its symbol's list
                Link::Inner { root, item } if b.kind == SchKind::SheetEntry => {
                    if !root_deleted(i) {
                        inner_remove.push((root, item));
                    }
                }
                // a field leaves its symbol's list
                Link::Inner { root, item } if sch_fields::is_symbol_field(base, b) => {
                    if !root_deleted(i) {
                        match sch_fields::can_delete(version, b, items.get(root as usize), src) {
                            Ok(()) => field_remove.push((root, item)),
                            Err(why) => {
                                problems.push(format!("deleting the {}: {why}", describe(b)))
                            }
                        }
                    }
                }
                Link::Inner { .. } | Link::Derived { .. } => {
                    if !root_deleted(i) {
                        problems.push(format!(
                            "deleting the {} alone (it belongs to its symbol)",
                            describe(b)
                        ));
                    }
                }
                Link::None => problems.push(format!("deleting the {}", describe(b))),
            }
            continue;
        }
        let changes = differences(b, e);
        if i == 0 && e.kind == SchKind::Sheet {
            match sch_fields::sheet_changes(base, edited, &changes) {
                Ok(only_grids) => grids = only_grids,
                Err(why) => problems.push(why),
            }
            continue;
        }
        let Changes {
            members: mut diff,
            keys,
            lock,
        } = changes;
        locks += usize::from(lock);
        if !keys.is_empty() {
            let keys = keys.join(", ");
            problems.push(format!("{}: changed property {keys}", describe(e)));
        }
        // a pin of a sheet symbol is placed by its side and its distance along it (and by its symbol's outline)
        if e.kind == SchKind::SheetEntry
            && entry_point(base, b) != entry_point(edited, e)
            && !diff.contains(&"position")
        {
            diff.push("position");
        }
        if diff.is_empty() {
            continue;
        }
        let refuse = |problems: &mut Vec<String>, fields: &[&str]| {
            problems.push(format!("{}: changed {}", describe(e), fields.join(", ")));
        };
        match link {
            Link::None => refuse(&mut problems, &diff),
            // pins and body graphics are drawn from the library symbol: they follow their symbol
            Link::Derived { root } => {
                let own: Vec<&str> = diff
                    .iter()
                    .copied()
                    .filter(|f| !sch_fields::follows_its_symbol(e.kind, f))
                    .collect();
                if own.is_empty() {
                    *redrawn.entry(root).or_default() |=
                        diff.contains(&"rotation") || diff.contains(&"arc angles");
                } else {
                    refuse(&mut problems, &own);
                }
            }
            Link::Root(r) => {
                let Some(node) = items.get_mut(r as usize) else {
                    problems.push(format!("{}: its list is missing", describe(e)));
                    continue;
                };
                let is_power_symbol = e.kind == SchKind::PowerPort
                    && b.props.get("KiCadKind") == Some("power_symbol");
                let (ok_fields, result): (&[&str], Result<bool, String>) = match e.kind {
                    SchKind::Wire | SchKind::Bus => {
                        let p = &e.points;
                        if p.len() < 2 {
                            (&[], Err("fewer than two points".into()))
                        } else {
                            let r0 = cx.set_segment(node, p[0], p[1]);
                            // corners gained while dragging: one more list per extra piece, each a copy of this one
                            let mut extra = Vec::new();
                            if r0.is_ok() {
                                for w in p.windows(2).skip(1) {
                                    let mut c = node.clone();
                                    c.detach(src);
                                    let _ = cx.set_segment(&mut c, w[0], w[1]);
                                    if let Some(u) = c.child_mut(src, "uuid") {
                                        u.set_arg(0, &new_uuid());
                                    }
                                    extra.push(c);
                                }
                            }
                            added += extra.len();
                            if !extra.is_empty() {
                                insert.entry(r).or_default().extend(extra);
                            }
                            (&["position", "points"], r0)
                        }
                    }
                    SchKind::Junction | SchKind::NoErc => {
                        (&["position"], cx.set_point(node, "at", e.location))
                    }
                    SchKind::BusEntry => {
                        let size = |o: &SchObject| o.corner.map(|c| c - o.location);
                        if size(b) != size(e) {
                            (&["position"], Err("turning a bus entry".into()))
                        } else {
                            (&["position", "size"], cx.set_point(node, "at", e.location))
                        }
                    }
                    SchKind::NetLabel | SchKind::Port | SchKind::Label | SchKind::PowerPort
                        if !is_power_symbol =>
                    {
                        let mut r = cx.set_point(node, "at", e.location);
                        if b.orientation != e.orientation {
                            let turned =
                                set_label_angle(node, src, e.orientation, e.kind != SchKind::Label);
                            r = match (r, turned) {
                                (Ok(a), Ok(t)) => Ok(a || t),
                                (Err(w), _) | (_, Err(w)) => Err(w),
                            };
                        }
                        if r.is_ok() && b.text != e.text {
                            if e.kind != SchKind::Label && !plain_name(&e.text) {
                                r = Err(format!(
                                    "the new name \"{}\" holds a character net names are written with in a special form",
                                    e.text
                                ));
                            } else if node.set_arg(0, &e.text) {
                                r = Ok(true);
                            } else {
                                r = Err("the list has no text argument".into());
                            }
                        }
                        (&["position", "text", "rotation"], r)
                    }
                    SchKind::PowerPort => {
                        // a power symbol: the model point is its pin. Moved: the symbol and its fields move by the
                        // same. Turned (the editor turns it about any centre): the symbol's origin and its fields
                        // go round with the pin, the stored placement takes the quarter turns.
                        let turns = (4 + e.orientation % 4 - b.orientation % 4) % 4;
                        let t = Turn { turns, flip: false };
                        let origin = |n: &Node| -> Option<Point> {
                            let at = n.child(src, "at")?;
                            Some(Point::new(
                                mm_to_coord(&at.arg(src, 0)?)?,
                                flip - mm_to_coord(&at.arg(src, 1)?)?,
                            ))
                        };
                        match origin(node) {
                            None => (&[], Err("the symbol has no (at …)".into())),
                            Some(o_was) => {
                                let o_now = e.location - t.apply(b.location - o_was);
                                let mut any = false;
                                let mut why = None;
                                match cx.set_point(node, "at", o_now) {
                                    Ok(a) => any |= a,
                                    Err(w) => why = Some(w),
                                }
                                if turns != 0 {
                                    let p = turned_placement(placement_of(node, src), t);
                                    match set_placement(node, src, p) {
                                        Ok(a) => any |= a,
                                        Err(w) => why = Some(w),
                                    }
                                }
                                if let Some(children) = node.items_mut() {
                                    for c in children.iter_mut().filter(|c| c.is(src, "property")) {
                                        if let Some(f_was) = origin(c) {
                                            let f_now = o_now + t.apply(f_was - o_was);
                                            any |= cx.set_point(c, "at", f_now).unwrap_or(false);
                                        }
                                    }
                                }
                                match why {
                                    Some(w) => (&["position", "rotation"], Err(w)),
                                    None => (&["position", "rotation"], Ok(any)),
                                }
                            }
                        }
                    }
                    SchKind::Component => {
                        let root_index = r;
                        let mut res = cx.set_point(node, "at", e.location);
                        if let (Ok(moved), true) = (
                            res.clone(),
                            b.orientation != e.orientation || b.mirrored != e.mirrored,
                        ) {
                            // written after the walk: a `(mirror …)` list added or taken out shifts the places
                            // of the symbol's fields, which the objects still to come are found by
                            let turn = turn_of(file, edited, i, root_index).and_then(|t| {
                                if t == STILL {
                                    Err("its pins and graphics did not turn with it".to_string())
                                } else {
                                    Ok(t)
                                }
                            });
                            res = turn.map(|t| {
                                let was = placement_of(node, src);
                                let p = turned_placement(was, t);
                                if p != was {
                                    placements.push((root_index, p));
                                }
                                moved || p != was
                            });
                        }
                        // another unit of a symbol of several: `(unit n)` of the symbol and of its placement
                        if res.is_ok() && b.current_part != e.current_part {
                            let uuid = b.props.get("UniqueID").unwrap_or_default();
                            // a sheet placed several times: the symbol is the same unit in every placement in
                            // real files – then all of them follow; placements that differ are left alone
                            let mut units = file
                                .instances
                                .iter()
                                .filter(|x| x.symbol == uuid)
                                .map(|x| x.unit);
                            let first = units.next();
                            let mixed = units.any(|u| Some(u) != first);
                            res = if version < INSTANCES_IN_SYMBOL {
                                Err("this file keeps units in a table of the root sheet (6.0 format) – changing the unit is not saved yet".into())
                            } else if mixed {
                                Err("the placements of this sheet show different units of this symbol – changing the unit is not saved yet".into())
                            } else if node
                                .child_mut(src, "unit")
                                .is_some_and(|u| u.set_arg(0, &e.current_part.to_string()))
                            {
                                set_instances(node, src, None, Some(e.current_part));
                                Ok(true)
                            } else {
                                Err("the symbol has no (unit …)".into())
                            };
                        }
                        // the other body style, where the symbol's list names its style
                        if res.is_ok() && b.display_mode != e.display_mode {
                            let text = (e.display_mode + 1).to_string();
                            let mut done = false;
                            for name in ["convert", "body_style"] {
                                if let Some(c) = node.child_mut(src, name) {
                                    done = c.set_arg(0, &text);
                                }
                            }
                            res = if done {
                                Ok(true)
                            } else {
                                Err("its list does not name a body style – choosing the alternate one is not saved yet".into())
                            };
                        }
                        (
                            &["position", "rotation", "mirror", "unit", "body style"],
                            res,
                        )
                    }
                    SchKind::SheetSymbol => {
                        // `(at x y)` is the top-left corner, `(size w h)` reaches right and down from it; the
                        // pins follow through their own lists (side + distance, see `entry_point`)
                        let size = |o: &SchObject| o.corner.map(|c| c - o.location);
                        let mut res = cx.set_point(node, "at", e.location);
                        if res.is_ok() && size(b) != size(e) {
                            res = match (size(e), node.child_mut(src, "size")) {
                                (Some(d), Some(sz)) if d.x > 0 && d.y < 0 => {
                                    let w = cx.set_coord(sz, 0, d.x);
                                    let h = cx.set_coord(sz, 1, -d.y);
                                    res.map(|moved| moved || w || h)
                                }
                                (Some(_), Some(_)) => {
                                    Err("a sheet symbol needs a width and a height".into())
                                }
                                _ => Err("the sheet symbol has no (size …)".into()),
                            };
                        }
                        (&["position", "size"], res)
                    }
                    _ => (&[], Ok(false)),
                };
                let left: Vec<&str> = diff
                    .iter()
                    .copied()
                    .filter(|f| !ok_fields.contains(f))
                    .collect();
                match result {
                    Err(why) => problems.push(format!("{}: {why}", describe(e))),
                    Ok(any) => {
                        if !left.is_empty() {
                            refuse(&mut problems, &left);
                        } else if any {
                            cx.changed += 1;
                        }
                    }
                }
            }
            Link::Inner { root: r, item } => {
                let symbol_field = sch_fields::is_symbol_field(edited, e);
                let mut any = false;
                let mut why: Option<String> = None;
                if symbol_field && b.name != e.name {
                    if let Some(symbol) = items.get_mut(r as usize) {
                        match sch_fields::rename(version, edited, b, e, symbol, item, src) {
                            Ok(()) => any = true,
                            Err(w) => why = Some(w),
                        }
                    }
                }
                let Some(node) = items
                    .get_mut(r as usize)
                    .and_then(|p| p.items_mut())
                    .and_then(|c| c.get_mut(item as usize))
                else {
                    problems.push(format!("{}: its list is missing", describe(e)));
                    continue;
                };
                let sheet_pin = e.kind == SchKind::SheetEntry;
                let mut left: Vec<&str> = diff
                    .iter()
                    .copied()
                    .filter(|f| {
                        !matches!(*f, "position" | "text")
                            && !(symbol_field
                                && matches!(*f, "name" | "rotation" | "justification"))
                            && !(sheet_pin && *f == "style")
                    })
                    .collect();
                // A field stands along or across its symbol (the file's 0 or 90, relative to the symbol; the other
                // program draws it readable either way). It went round with a turned symbol by itself; turned on
                // its own by a quarter it changes between the two.
                let quarter =
                    |x: &SchObject, y: &SchObject| (4 + y.orientation % 4 - x.orientation % 4) % 2;
                let owner_quarter = e.owner.map_or(0, |o| {
                    let k = o.0 as usize;
                    if k < n {
                        quarter(&base.objects[k], &edited.objects[k])
                    } else {
                        0
                    }
                });
                if symbol_field && quarter(b, e) != owner_quarter {
                    let now = node
                        .child(src, "at")
                        .and_then(|a| a.arg(src, 2))
                        .and_then(|a| a.parse::<f64>().ok())
                        .map_or(0, |a| a.round() as i32)
                        .rem_euclid(180);
                    let text = if now == 0 { "90" } else { "0" };
                    match node.child_mut(src, "at") {
                        Some(at) => {
                            if at.set_arg(2, text) {
                                any = true;
                            } else {
                                match at.items_mut() {
                                    Some(a) if a.len() == 3 => {
                                        a.push(Node::atom(text));
                                        any = true;
                                    }
                                    _ => why = Some("(at …) has no place for an angle".into()),
                                }
                            }
                        }
                        None => why = Some("the list has no (at …)".into()),
                    }
                }
                if sheet_pin {
                    // a pin of a sheet symbol sits where its side and its distance along that side put it
                    match (entry_point(base, b), entry_point(edited, e)) {
                        (was, Some(now)) => {
                            if was != Some(now) {
                                match cx.set_point(node, "at", now) {
                                    Ok(a) => any |= a,
                                    Err(w) => why = Some(w),
                                }
                            }
                            if b.style != e.style {
                                match set_pin_side(node, src, e.style) {
                                    Ok(()) => any = true,
                                    Err(w) => why = Some(w),
                                }
                            }
                        }
                        (_, None) => why = Some("the pin has lost its sheet symbol".into()),
                    }
                } else if b.location != e.location {
                    match cx.set_point(node, "at", e.location) {
                        Ok(a) => any |= a,
                        Err(w) => why = Some(w),
                    }
                }
                let mut new_reference: Option<String> = None;
                let mut placement_reference: Option<(String, String)> = None;
                if b.text != e.text {
                    match e.kind {
                        SchKind::SheetFileName => {
                            left.push("text (the file a sheet symbol points to)")
                        }
                        SchKind::SheetEntry => {
                            if plain_name(&e.text) && node.set_arg(0, &e.text) {
                                any = true;
                            } else {
                                why = Some(format!("the new pin name \"{}\"", e.text));
                            }
                        }
                        SchKind::Designator | SchKind::Parameter | SchKind::SheetName => {
                            let value_at = field_base(node, src) + 1;
                            let per_instance =
                                matches!(e.name.as_str(), "Designator" | "Comment" | "Footprint");
                            if symbol_field && per_instance && version < INSTANCES_IN_SYMBOL {
                                why = Some(
                                    "this file keeps references and values in a table of the root sheet (6.0 format) – changing them is not saved yet"
                                        .into(),
                                );
                            } else if symbol_field
                                && e.kind == SchKind::Designator
                                && stored_paths(file, base, e).len() > 1
                            {
                                // A sheet placed several times (or shared with another project): the reference
                                // belongs to the placement the sheet shows. The symbol's own `Reference` property
                                // is a copy of the first placement listed (measured: the other program writes it
                                // so when it saves the sheet) – it follows only when that is the placement shown.
                                let stored = stored_paths(file, base, e);
                                match &file.shown {
                                    Some(shown) if stored.iter().any(|p| p == shown) => {
                                        let first = stored.first() == Some(shown);
                                        if first && !node.set_arg(value_at, &e.text) {
                                            why = Some("the field has no value argument".into());
                                        }
                                        any = true;
                                        placement_reference = Some((shown.clone(), e.text.clone()));
                                    }
                                    Some(_) => {
                                        why = Some(
                                            "the symbol holds no reference for the sheet placement shown (the placement was never annotated in KiCad) – not saved yet"
                                                .into(),
                                        )
                                    }
                                    None => {
                                        why = Some(format!(
                                            "this sheet is used {} times – open it through its project to edit the reference of one placement",
                                            stored.len()
                                        ))
                                    }
                                }
                            } else if node.set_arg(value_at, &e.text) {
                                any = true;
                                if e.kind == SchKind::Designator {
                                    new_reference = Some(e.text.clone());
                                }
                            } else {
                                why = Some("the field has no value argument".into());
                            }
                        }
                        _ => left.push("text"),
                    }
                }
                // one placement's reference: only the `(path …)` list of the placement shown
                if let Some((shown, reference)) = placement_reference {
                    let mut set = 0;
                    if let Some(inst) = items
                        .get_mut(r as usize)
                        .and_then(|sym| sym.child_mut(src, "instances"))
                    {
                        for project in inst.items_mut().into_iter().flatten() {
                            if !project.is(src, "project") {
                                continue;
                            }
                            for path in project.items_mut().into_iter().flatten() {
                                if path.is(src, "path")
                                    && path.arg(src, 0).as_deref() == Some(shown.as_str())
                                    && path
                                        .child_mut(src, "reference")
                                        .is_some_and(|rf| rf.set_arg(0, &reference))
                                {
                                    set += 1;
                                }
                            }
                        }
                    }
                    if set != 1 && why.is_none() {
                        why = Some(format!(
                            "the reference of the placement shown was found {set} times in the symbol's list"
                        ));
                    }
                }
                // the reference of the symbol's placement(s): `(instances (project "p" (path "/…" (reference "R1") …)))`
                if let Some(reference) = new_reference {
                    if let Some(sym) = items.get_mut(r as usize) {
                        if let Some(inst) = sym.child_mut(src, "instances") {
                            for project in inst.items_mut().into_iter().flatten() {
                                if !project.is(src, "project") {
                                    continue;
                                }
                                for path in project.items_mut().into_iter().flatten() {
                                    if path.is(src, "path") {
                                        if let Some(rf) = path.child_mut(src, "reference") {
                                            rf.set_arg(0, &reference);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                match why {
                    Some(w) => problems.push(format!("{}: {w}", describe(e))),
                    None if !left.is_empty() => refuse(&mut problems, &left),
                    None => {
                        if any {
                            cx.changed += 1;
                        }
                    }
                }
            }
        }
    }

    // Fields of symbols as the editor shows them: their angle and (justify …) words are stored in the symbol's
    // frame, so a mirrored symbol, a field turned half round or a new justification need other words. Done before
    // the placements go in – the fields are still at the places the file's objects are linked to.
    for k in 0..n {
        let Some(Link::Inner { root, item }) = file.links.get(k).copied() else {
            continue;
        };
        let (b, e) = (&base.objects[k], &edited.objects[k]);
        if b.deleted
            || e.deleted
            || !sch_fields::is_symbol_field(edited, e)
            || remove.contains(&root)
        {
            continue;
        }
        let turned = placements.iter().find(|(r, _)| *r == root).map(|(_, p)| *p);
        if turned.is_none() && b.orientation == e.orientation && b.justification == e.justification
        {
            continue;
        }
        let Some(symbol) = items.get_mut(root as usize) else {
            continue;
        };
        let place = turned.unwrap_or_else(|| placement_of(symbol, src));
        let Some(field) = symbol.items_mut().and_then(|c| c.get_mut(item as usize)) else {
            continue;
        };
        match show_field(field, src, place, e) {
            // counted here only when the walk above had nothing to write for this field
            Ok(true) if b.location == e.location && b.text == e.text && b.name == e.name => {
                cx.changed += 1
            }
            Ok(_) => {}
            Err(why) => problems.push(format!("{}: {why}", describe(e))),
        }
    }

    // drawn pins and graphics of a symbol lie where the symbol puts them, or the file would show others
    for (r, turned) in redrawn {
        if remove.contains(&r) {
            continue;
        }
        let Some(k) = sch_fields::symbol_of(file, r) else {
            continue;
        };
        // the turn must be the one the file gets: the placement written for the symbol, or none when the symbol
        // keeps its own – a child that only fits some other turn of a symmetric symbol was moved alone
        let placed = placements.iter().find(|(q, _)| *q == r).map(|(_, p)| *p);
        let was = items.get(r as usize).map(|node| placement_of(node, src));
        let why = match turn_of(file, edited, k, r) {
            Ok(t) if turned && t == STILL => "one of its pins or graphics was turned alone".into(),
            Ok(t) if placed.is_none() && t != STILL => {
                "one of its pins or graphics was moved alone".into()
            }
            Ok(t) if placed.is_some() && was.map(|w| turned_placement(w, t)) != placed => {
                "one of its pins or graphics was moved alone".into()
            }
            Ok(_) => continue,
            Err(why) => why,
        };
        problems.push(format!(
            "{}: {why}",
            describe_symbol(edited, &edited.objects[k])
        ));
    }

    // deleted fields leave now: every place inside a symbol's list is used, and a `(mirror …)` list that comes or
    // goes with the placements would shift them
    field_remove.sort_unstable();
    field_remove.dedup();
    for (r, k) in field_remove.iter().rev() {
        if let Some(list) = items.get_mut(*r as usize).and_then(|c| c.items_mut()) {
            if (*k as usize) < list.len() {
                list.remove(*k as usize);
            }
        }
    }

    for (r, p) in placements {
        if let Some(node) = items.get_mut(r as usize) {
            if let Err(why) = set_placement(node, src, p) {
                problems.push(why);
            }
        }
    }

    // new objects
    let last_of = |items: &[Node], names: &[&str]| -> Option<u32> {
        items
            .iter()
            .enumerate()
            .filter(|(_, c)| c.head(src).is_some_and(|h| names.contains(&h)))
            .map(|(k, _)| k as u32)
            .next_back()
    };
    let (mut power_number, power_digits) = last_power_reference(file);
    let mut new_sheets = 0usize;
    for e in edited.objects.iter().skip(n).filter(|e| !e.deleted) {
        // a new pin on a sheet symbol the file already holds
        if let (SchKind::SheetEntry, Some(owner)) = (e.kind, e.owner) {
            let k = owner.0 as usize;
            if k < n && !edited.objects[k].deleted {
                let made = match (file.links.get(k), entry_point(edited, e)) {
                    (Some(Link::Root(r)), Some(at)) => {
                        let pins = |node: &Node| -> Option<Node> {
                            node.items().iter().rfind(|c| c.is(src, "pin")).cloned()
                        };
                        let model = items
                            .get(*r as usize)
                            .and_then(pins)
                            .or_else(|| items.iter().filter(|c| c.is(src, "sheet")).find_map(pins));
                        new_sheet_pin(version, le, src, model.as_ref(), e, at, &mut cx)
                            .map(|node| (*r, node))
                    }
                    _ => Err("its sheet symbol has no list of its own in the file".into()),
                };
                match made {
                    Ok(x) => {
                        inner_insert.push(x);
                        added += 1;
                    }
                    Err(why) => problems.push(format!("new {}: {why}", describe(e))),
                }
                continue;
            }
        }
        if let Some(owner) = e.owner {
            let k = owner.0 as usize;
            if k >= n || edited.objects[k].deleted {
                // children of a new object are reported with it
                continue;
            }
            // a new field of a symbol the file already holds
            let made = match file.links.get(k) {
                Some(Link::Root(r)) if sch_fields::is_symbol_field(edited, e) => {
                    match items.get_mut(*r as usize) {
                        Some(symbol) => {
                            let place = placement_of(symbol, src);
                            sch_fields::add(file, edited, e, *r, symbol, place, |node, place| {
                                cx.set_point(node, "at", e.location)?;
                                show_field(node, src, place, e).map(|_| ())
                            })
                        }
                        None => Err("its symbol's list is missing".into()),
                    }
                }
                _ => Err("the file has no place for it in its owner – not saved yet".into()),
            };
            match made {
                Ok(()) => added += 1,
                Err(why) => problems.push(format!("new {}: {why}", describe(e))),
            }
            continue;
        }
        let (name, nodes): (&str, Vec<Node>) = match e.kind {
            SchKind::Wire | SchKind::Bus => {
                let name = if e.kind == SchKind::Wire {
                    "wire"
                } else {
                    "bus"
                };
                let v: Vec<Node> = e
                    .points
                    .windows(2)
                    .filter(|w| w[0] != w[1])
                    .filter_map(|w| new_line(version, le, name, w[0], w[1], flip))
                    .collect();
                (name, v)
            }
            SchKind::Junction => (
                "junction",
                new_point(version, le, "junction", e.location, flip)
                    .into_iter()
                    .collect(),
            ),
            SchKind::NoErc => (
                "no_connect",
                new_point(version, le, "no_connect", e.location, flip)
                    .into_iter()
                    .collect(),
            ),
            SchKind::NetLabel if plain_name(&e.text) => (
                "label",
                new_label(version, le, e, flip).into_iter().collect(),
            ),
            SchKind::PowerPort | SchKind::Port | SchKind::Label
                if match e.kind {
                    SchKind::PowerPort => e.props.get("KiCadKind") == Some("global_label"),
                    SchKind::Port => e.props.get("SinglePoint") == Some("T"),
                    _ => true,
                } =>
            {
                let name = match e.kind {
                    SchKind::PowerPort => "global_label",
                    SchKind::Port => "hierarchical_label",
                    _ => "text",
                };
                let made = match new_text_copy(file, e, &mut cx) {
                    Some(r) => r,
                    None if e.kind == SchKind::Label && version >= INSTANCES_IN_SYMBOL => {
                        new_text(version, le, e, flip).ok_or_else(|| "no template".to_string())
                    }
                    None => Err(format!(
                        "it is saved as a copy of a {} of the same sheet, and this sheet holds none",
                        name.replace('_', " ")
                    )),
                };
                match made {
                    Ok(node) => (name, vec![node]),
                    Err(why) => {
                        problems.push(format!("new {}: {why}", describe(e)));
                        continue;
                    }
                }
            }
            SchKind::Component => match new_symbol(file, edited, e, &mut cx) {
                Ok(node) => ("symbol", vec![node]),
                Err(why) => {
                    // no copy of a symbol of the sheet: fresh from its library symbol
                    let lib_id = e.props.get("LibReference").unwrap_or_default();
                    let on_sheet = base.objects.iter().any(|b| {
                        b.kind == SchKind::Component
                            && !b.deleted
                            && b.props.get("LibReference").unwrap_or_default() == lib_id
                    });
                    match new_symbol_from_library(file, edited, e, placing, &mut templates, &mut cx)
                    {
                        Some(Ok(node)) => {
                            if !embedded.iter().any(|x| x == lib_id) {
                                embedded.push(lib_id.to_string());
                            }
                            ("symbol", vec![node])
                        }
                        other => {
                            // why the library symbol's own list cannot be written; for a symbol whose
                            // library symbol could not be had at all, why the copy was not written
                            let built = templates
                                .iter()
                                .any(|t| matches!(t, Ok(t) if t.lib_id == lib_id));
                            let why = match other {
                                Some(Err(w)) if built || !on_sheet => w,
                                _ => why,
                            };
                            problems.push(format!("new {}: {why}", describe_symbol(edited, e)));
                            continue;
                        }
                    }
                }
            },
            SchKind::PowerPort if e.props.get("KiCadKind") == Some("power_symbol") => {
                power_number += 1;
                let reference = format!("#PWR{power_number:0power_digits$}");
                match new_power_symbol(file, e, &reference, &mut cx) {
                    Ok(node) => ("symbol", vec![node]),
                    Err(why) => {
                        // fresh from its library symbol
                        let made = match template_of(file, &e.name, placing, &mut templates) {
                            Ok(t) => {
                                let b = &t.file.sheet.objects[t.object];
                                let model = t
                                    .file
                                    .doc
                                    .root()
                                    .and_then(|r| r.items().get(t.root as usize));
                                match model {
                                    Some(model)
                                        if b.kind == SchKind::PowerPort && b.text == e.text =>
                                    {
                                        power_copy(
                                            t.file.doc.src(),
                                            b,
                                            model,
                                            e,
                                            &reference,
                                            true,
                                            &mut cx,
                                        )
                                    }
                                    _ => Err(why),
                                }
                            }
                            Err(w) => Err(w),
                        };
                        match made {
                            Ok(node) => {
                                if !embedded.iter().any(|x| x == &e.name) {
                                    embedded.push(e.name.clone());
                                }
                                ("symbol", vec![node])
                            }
                            Err(why) => {
                                problems.push(format!("new power symbol {}: {why}", e.text));
                                continue;
                            }
                        }
                    }
                }
            }
            SchKind::SheetSymbol => {
                let before = items.iter().filter(|c| c.is(src, "sheet")).count() + new_sheets;
                match new_sheet_symbol(version, le, edited, e, flip, placing, before) {
                    Ok(node) => {
                        new_sheets += 1;
                        ("sheet", vec![node])
                    }
                    Err(why) => {
                        problems.push(format!("new {}: {why}", describe(e)));
                        continue;
                    }
                }
            }
            _ => {
                problems.push(format!(
                    "new {} – placing this kind of object on a KiCad sheet is not saved yet",
                    describe(e)
                ));
                continue;
            }
        };
        if nodes.is_empty() {
            problems.push(format!("new {}: nothing to write", describe(e)));
            continue;
        }
        if version < INSTANCES_IN_SYMBOL && last_of(items, &[name]).is_none() {
            problems.push(format!(
                "new {}: the 6.0 format is written only by copying an object of the same kind, and this sheet has none",
                describe(e)
            ));
            continue;
        }
        let after = place_after(items, src, name);
        let Some(after) = after else {
            problems.push(format!("new {}: the file has no place for it", describe(e)));
            continue;
        };
        added += nodes.len();
        insert.entry(after).or_default().extend(nodes);
    }

    if !problems.is_empty() {
        problems.sort();
        problems.dedup();
        return Err(problems);
    }

    // library symbols the sheet did not hold: embedded once each, behind the symbols `lib_symbols` holds
    for lib_id in &embedded {
        let node = templates.iter().find_map(|t| match t {
            Ok(t) if &t.lib_id == lib_id => t.lib_symbol.clone(),
            _ => None,
        });
        if let (Some(node), Some(lib)) = (node, items.iter_mut().find(|c| c.is(src, "lib_symbols")))
        {
            crate::sch_place::embed(lib, src, node, le, version);
            added += 1;
        }
    }
    // a removed symbol / sheet also leaves the 6.0 tables of the root sheet (`(path "/<uuid>" …)` entries)
    if !gone_uuids.is_empty() {
        for table in items.iter_mut().filter(|c| {
            c.head(src)
                .is_some_and(|h| h == "symbol_instances" || h == "sheet_instances")
        }) {
            if let Some(rows) = table.items_mut() {
                rows.retain(|row| {
                    !row.is(src, "path")
                        || !row.arg(src, 0).is_some_and(|p| {
                            gone_uuids.iter().any(|u| p.ends_with(&format!("/{u}")))
                        })
                });
            }
        }
    }
    // pins of sheet symbols first (inside their lists; root indices are still the file's): new pins go behind the
    // last pin of the list – else in front of its `(instances …)`, else last –, then the removed ones leave, from
    // the back
    for (r, node) in inner_insert {
        let Some(list) = items.get_mut(r as usize).and_then(|c| c.items_mut()) else {
            continue;
        };
        let at = list
            .iter()
            .rposition(|c| c.is(src, "pin"))
            .map(|k| k + 1)
            .or_else(|| list.iter().position(|c| c.is(src, "instances")))
            .unwrap_or(list.len());
        list.insert(at, node);
    }
    inner_remove.sort_unstable();
    inner_remove.dedup();
    for (r, k) in inner_remove.iter().rev() {
        if let Some(list) = items.get_mut(*r as usize).and_then(|c| c.items_mut()) {
            if (*k as usize) < list.len() {
                list.remove(*k as usize);
            }
        }
    }
    // insert and remove from the back, so that the indices in front stay valid
    remove.sort_unstable();
    remove.dedup();
    let deleted = remove.len() + inner_remove.len() + field_remove.len();
    let mut steps: Vec<u32> = insert
        .keys()
        .copied()
        .chain(remove.iter().copied())
        .collect();
    steps.sort_unstable();
    steps.dedup();
    for r in steps.into_iter().rev() {
        if let Some(new) = insert.remove(&r) {
            let at = (r as usize + 1).min(items.len());
            for (k, node) in new.into_iter().enumerate() {
                items.insert(at + k, node);
            }
        }
        if remove.binary_search(&r).is_ok() && (r as usize) < items.len() {
            items.remove(r as usize);
        }
    }
    let changed = cx.changed;
    let text = doc.write();
    check(&text, file, edited)?;
    Ok(Patched {
        text,
        changed,
        added,
        deleted,
        notes: sch_fields::notes(locks, grids),
    })
}

/// What a sheet holds, in a form that does not depend on object order or ids: one line per live object.
fn picture(s: &Sheet) -> Vec<String> {
    let mut v = Vec::new();
    for o in s.live() {
        let p = |q: Point| format!("{},{}", q.x, q.y);
        match o.kind {
            SchKind::Wire | SchKind::Bus => {
                for w in o.points.windows(2).filter(|w| w[0] != w[1]) {
                    let (a, b) = if (w[0].x, w[0].y) <= (w[1].x, w[1].y) {
                        (w[0], w[1])
                    } else {
                        (w[1], w[0])
                    };
                    v.push(format!("{:?} {} {}", o.kind, p(a), p(b)));
                }
            }
            // where a pin lies and which way it points says how its symbol is turned
            SchKind::Pin => v.push(format!(
                "Pin {} {} {:?}",
                p(o.location),
                o.orientation % 4,
                o.text
            )),
            SchKind::NetLabel | SchKind::Port | SchKind::PowerPort | SchKind::Label => {
                // a hidden power pin is drawn from the library symbol, like the pins
                if o.props.get("KiCadKind") == Some("hidden_power_pin") {
                    continue;
                }
                // text drawn from a library symbol keeps the library's angle in the model
                let quarter = if o.owner.is_some() {
                    0
                } else {
                    o.orientation % 4
                };
                v.push(format!(
                    "{:?} {} {} {:?}",
                    o.kind,
                    p(o.location),
                    quarter,
                    o.text
                ));
            }
            // a field of a symbol: also its name, whether it shows, the way it reads and the side it hangs to
            SchKind::Designator | SchKind::Parameter
                if o.owner
                    .is_some_and(|c| s.get(c).is_some_and(|c| c.kind == SchKind::Component)) =>
            {
                let (turn, side) = readable(o.orientation, o.justification);
                v.push(format!(
                    "{:?} {:?} {} {turn} {side} {} {:?}",
                    o.kind,
                    o.name,
                    p(o.location),
                    if o.hidden { "hidden" } else { "shown" },
                    o.text
                ));
            }
            // which unit and body style of its library symbol a symbol shows
            SchKind::Component => v.push(format!(
                "Component {} {:?} unit {} style {}",
                p(o.location),
                o.text,
                o.current_part,
                o.display_mode
            )),
            // a pin of a sheet symbol: where its side and distance put it, and the side
            SchKind::SheetEntry if entry_point(s, o).is_some() => v.push(format!(
                "SheetEntry {} side {} {:?}",
                p(entry_point(s, o).unwrap_or(o.location)),
                o.style,
                o.text
            )),
            SchKind::Junction
            | SchKind::NoErc
            | SchKind::BusEntry
            | SchKind::Designator
            | SchKind::Parameter
            | SchKind::SheetSymbol
            | SchKind::SheetEntry
            | SchKind::SheetName
            | SchKind::SheetFileName => {
                v.push(format!("{:?} {} {:?}", o.kind, p(o.location), o.text));
            }
            _ => {}
        }
    }
    v.sort();
    v
}

/// The written text, read again, must show the edited sheet.
fn check(text: &str, file: &SheetFile, edited: &Sheet) -> Result<(), Vec<String>> {
    let again = read_sch_bytes(&file.sheet.file_name, text.as_bytes().to_vec()).map_err(|e| {
        vec![format!(
            "the patched file does not read back: {e} (nothing written)"
        )]
    })?;
    // The fields a design keeps per placement (reference, value, footprint) show the first placement's values in
    // the model; where the user did not change them the file must still hold what it held.
    let mut expected = edited.clone();
    let alone = read_sch_bytes(&file.sheet.file_name, file.doc.write().into_bytes()).ok();
    if let Some(alone) = &alone {
        for (i, o) in expected.objects.iter_mut().enumerate() {
            let (Some(b), Some(a)) = (file.sheet.objects.get(i), alone.sheet.objects.get(i)) else {
                break;
            };
            if matches!(o.kind, SchKind::Designator | SchKind::Parameter) && o.text == b.text {
                o.text = a.text.clone();
            } else if o.kind == SchKind::Designator && stored_paths(file, &file.sheet, b).len() > 1
            {
                // an edited reference of one placement of several: the placement's list must hold it; the
                // symbol's own property holds it only when that placement is the first one listed
                let stored = stored_paths(file, &file.sheet, b);
                let uuid = b
                    .owner
                    .and_then(|c| file.sheet.get(c))
                    .and_then(|c| c.props.get("UniqueID"))
                    .unwrap_or_default();
                let in_table = again.instances.iter().any(|x| {
                    x.symbol == uuid
                        && Some(&x.path) == file.shown.as_ref()
                        && x.reference == o.text
                });
                if !in_table {
                    return Err(vec![format!(
                        "the patched file does not hold the reference {} for the placement shown (nothing written)",
                        o.text
                    )]);
                }
                if stored.first() != file.shown.as_ref() {
                    o.text = a.text.clone();
                }
            }
        }
    }
    let (want, got) = (picture(&expected), picture(&again.sheet));
    if want != got {
        let only = |a: &[String], b: &[String]| {
            a.iter()
                .filter(|x| !b.contains(x))
                .take(3)
                .cloned()
                .collect::<Vec<_>>()
                .join("; ")
        };
        return Err(vec![format!(
            "the patched file does not show the edited sheet (nothing written) – edited only: {} – file only: {}",
            only(&want, &got),
            only(&got, &want)
        )]);
    }
    Ok(())
}
