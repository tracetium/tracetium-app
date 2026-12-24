//! Saving an edited board: the file's own tree is patched, never regenerated (the board twin of `sch_write`).
//!
//! [`patch`] compares the edited board with the board as it was read, object by object (ids never change), and
//! rewrites only the arguments of the lists whose object changed: a moved footprint is ONE line – its children
//! are relative to it in the file. Untouched lists keep their bytes; the format version, ids and everything the
//! model does not hold stay as they are.
//!
//! All or nothing: a change this writer cannot express yet is reported and NOTHING is written. The written text is
//! read again and compared with the edited board before it is handed out.
//!
//! What can be saved today: moving, rotating and flipping footprints (to the other side: [`flip_footprint`]), new
//! reference / value texts; tracks, through vias and track arcs (new, edited, deleted); free graphics – lines,
//! arcs, circles, texts in the stroke font, filled polygons and rectangles (new, edited, deleted; an unfilled
//! rectangle or polygon as a whole: moved or deleted); zones – outline, net, layers, name, priority, clearance,
//! minimum width and pad connection of an existing one, new ones, deleted ones. A zone whose shape or settings
//! changed is written WITHOUT its stored fill (the other program fills it again on request): the stored fill
//! belongs to the old shape. Everything else (editing a footprint's own pads and graphics, new footprints, the
//! board shape edited without `Edge.Cuts` graphics, a flipped footprint that holds a shape whose mirrored form
//! was not measured) is refused with a sentence.

use crate::num::{coord_to_mm, decimal, mm_to_coord};
use crate::pcb_read::{read_pcb_bytes, BoardFile, Link};
use crate::sch_write::new_uuid;
use crate::sexpr::{Doc, Kind, Node};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use tr_model::units::UNITS_PER_MM;
use tr_model::units::{Coord, Point};
use tr_model::{Board, Layer, NetId, ObjKind, ObjectId, Side};

pub use crate::sch_write::Patched;

/// Board coordinates are written with at most six decimals of a millimetre (1 nm, what the files hold).
const DECIMALS: usize = 6;
/// First format version of the newer writing dialect (8.0).
const NEW_DIALECT: u32 = 20_231_120;
/// First format version whose graphics carry `(stroke (width …) (type …))` (7.0); older ones a bare `(width …)`.
const STROKE_FORM: u32 = 20_221_018;

fn mm(c: Coord) -> String {
    coord_to_mm(c, DECIMALS)
}

/// `c` as the file can hold it: rounded to the nanometre. The editors may leave a point a fraction of a nanometre
/// off (their geometry also serves a format with another resolution); two values that are written with the same
/// digits are the same value here.
fn nm(c: Coord) -> Coord {
    mm_to_coord(&mm(c)).unwrap_or(c)
}

/// An angle as the files spell it: no trailing zeros, no `-0`.
fn angle_text(a: f64) -> String {
    let r = (a * 1e6).round() / 1e6;
    let r = if r == 0.0 { 0.0 } else { r };
    let s = format!("{r:.6}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.to_string()
}

struct Ctx<'a> {
    src: &'a str,
    changed: usize,
}

impl Ctx<'_> {
    fn set_coord(&mut self, n: &mut Node, i: usize, c: Coord) -> bool {
        if n.arg(self.src, i).and_then(|v| mm_to_coord(&v)) == Some(nm(c)) {
            return false;
        }
        n.set_arg(i, &mm(c))
    }
    /// `(name x y …)` of `n` := the model point `p` (root frame: Y mirrored).
    fn set_point(&mut self, n: &mut Node, name: &str, p: Point) -> Result<bool, String> {
        let src = self.src;
        let Some(at) = n.child_mut(src, name) else {
            return Err(format!("the list has no ({name} …)"));
        };
        let a = self.set_coord(at, 0, p.x);
        let b = self.set_coord(at, 1, -p.y);
        Ok(a || b)
    }
    /// Shift `(name x y …)` of a root-level list by the model vector `d`.
    fn shift_point(&mut self, n: &mut Node, name: &str, d: Point) -> Result<bool, String> {
        let src = self.src;
        let Some(at) = n.child_mut(src, name) else {
            return Err(format!("the list has no ({name} …)"));
        };
        let (Some(x), Some(y)) = (
            at.arg(src, 0).and_then(|v| mm_to_coord(&v)),
            at.arg(src, 1).and_then(|v| mm_to_coord(&v)),
        ) else {
            return Err(format!("({name} …) holds no numbers"));
        };
        let a = self.set_coord(at, 0, x + d.x);
        let b = self.set_coord(at, 1, y - d.y);
        Ok(a || b)
    }
    fn set_mm(&mut self, n: &mut Node, name: &str, c: Coord) -> Result<bool, String> {
        let src = self.src;
        let Some(l) = n.child_mut(src, name) else {
            return Err(format!("the list has no ({name} …)"));
        };
        Ok(self.set_coord(l, 0, c))
    }
    /// Shift the two numbers of the list `xy` itself (`(xy x y)`, `(start x y)` …) by the model vector `d`.
    fn shift_xy(&mut self, xy: &mut Node, d: Point) -> Result<bool, String> {
        let src = self.src;
        let (Some(x), Some(y)) = (
            xy.arg(src, 0).and_then(|v| mm_to_coord(&v)),
            xy.arg(src, 1).and_then(|v| mm_to_coord(&v)),
        ) else {
            return Err("a point list holds no numbers".into());
        };
        let a = self.set_coord(xy, 0, x + d.x);
        let b = self.set_coord(xy, 1, y - d.y);
        Ok(a || b)
    }
    /// Shift every `(xy …)` of the `(pts …)` list of `n` by the model vector `d`.
    fn shift_pts(&mut self, n: &mut Node, d: Point) -> Result<bool, String> {
        let src = self.src;
        let Some(pts) = n.child_mut(src, "pts") else {
            return Err("the list has no (pts …)".into());
        };
        let mut any = false;
        for q in pts.items_mut().into_iter().flatten().skip(1) {
            if q.is(src, "xy") {
                any |= self.shift_xy(q, d)?;
            } else if q.is_list() {
                return Err("its outline holds arcs".into());
            }
        }
        Ok(any)
    }
    /// The line width of a graphic: `(stroke (width w) …)`, in older files `(width w)`.
    fn set_width(&mut self, n: &mut Node, c: Coord) -> Result<bool, String> {
        let src = self.src;
        let l = if n.child(src, "stroke").is_some() {
            n.child_mut(src, "stroke")
                .and_then(|s| s.child_mut(src, "width"))
        } else {
            n.child_mut(src, "width")
        };
        let Some(l) = l else {
            return Err("the list has no line width".into());
        };
        Ok(self.set_coord(l, 0, c))
    }
    /// `(pts (xy …) …)` of `n` := the model points `points`. The file's own `xy` lists are reused in order (a point
    /// that did not move keeps its bytes), extra ones are copies of the last, surplus ones leave.
    fn set_pts(&mut self, n: &mut Node, points: &[Point]) -> Result<bool, String> {
        let src = self.src;
        let Some(pts) = n.child_mut(src, "pts") else {
            return Err("the list has no (pts …)".into());
        };
        let Some(items) = pts.items_mut() else {
            return Err("(pts …) is not a list".into());
        };
        if items.iter().skip(1).any(|q| !q.is(src, "xy")) {
            return Err("its outline holds arcs".into());
        }
        if items.len() < 2 || points.is_empty() {
            return Err("an outline without points".into());
        }
        let mut any = false;
        if items.len() - 1 > points.len() {
            items.truncate(points.len() + 1);
            any = true;
        }
        while items.len() - 1 < points.len() {
            let mut q = items[items.len() - 1].clone();
            q.detach(src);
            items.push(q);
            any = true;
        }
        for (q, p) in items.iter_mut().skip(1).zip(points) {
            let a = self.set_coord(q, 0, p.x);
            let b = self.set_coord(q, 1, -p.y);
            any |= a || b;
        }
        Ok(any)
    }
}

/// The model point of `(name x y …)` in a root-level list.
fn node_point(n: &Node, src: &str, name: &str) -> Option<Point> {
    let c = n.child(src, name)?;
    Some(Point::new(
        mm_to_coord(&c.arg(src, 0)?)?,
        -mm_to_coord(&c.arg(src, 1)?)?,
    ))
}

/// The sweep of a model arc in degrees, counter-clockwise from its start angle: (0, 360]. Equal angles are the
/// full circle (the reference format's convention, which the model follows).
fn sweep(a: &tr_model::Arc) -> f64 {
    let s = (a.end_angle - a.start_angle).rem_euclid(360.0);
    if s < 1e-9 {
        360.0
    } else {
        s
    }
}

fn full_circle(a: &tr_model::Arc) -> bool {
    sweep(a) >= 360.0 - 1e-9
}

/// Start, middle and end point of a model arc – what the files store.
fn arc_points(a: &tr_model::Arc) -> (Point, Point, Point) {
    (
        a.point_at(a.start_angle),
        a.point_at(a.start_angle + sweep(a) / 2.0),
        a.point_at(a.start_angle + sweep(a)),
    )
}

/// Where the reader puts the model point of a text relative to the file's anchor (`pcb_read`: the anchor is the
/// middle of the text unless `justify` says otherwise, the model's point the lower left corner of the first line;
/// the width is estimated from the character count). The same arithmetic as the reader's, on the list as it is
/// NOW, for the given text: a save that changes the text, its size, angle or mirror moves the anchor by the
/// difference, so the model point stays where the user left it.
fn text_offset(n: &Node, src: &str, text: &str, h: Coord, angle: f64, mirrored: bool) -> Point {
    let eff = n.child(src, "effects");
    let wd = eff
        .and_then(|e| e.child(src, "font"))
        .and_then(|f| f.child(src, "size"))
        .and_then(|s| s.arg(src, 1))
        .and_then(|v| mm_to_coord(&v))
        .unwrap_or(UNITS_PER_MM);
    let just = eff.and_then(|e| e.child(src, "justify"));
    let jf = |w: &str| just.is_some_and(|j| j.has_flag(src, w));
    let chars = text.lines().next().unwrap_or("").chars().count() as f64;
    let est_w = chars * wd as f64 * 0.85;
    let dx = if jf("left") {
        0.0
    } else if jf("right") {
        -est_w
    } else {
        -est_w / 2.0
    };
    let dy = if jf("bottom") {
        0.0
    } else if jf("top") {
        -(h as f64)
    } else {
        -(h as f64) / 2.0
    };
    let dx = if mirrored { -dx } else { dx };
    let (s, c) = angle.to_radians().sin_cos();
    Point::new(
        (dx * c - dy * s).round() as Coord,
        (dx * s + dy * c).round() as Coord,
    )
}

/// A list `(name arg …)` with bare-atom arguments, behind the whitespace `lead`.
fn named(name: &str, args: &[&str], lead: &str) -> Node {
    let mut items = vec![Node::atom(name).with_lead("")];
    items.extend(args.iter().map(|a| Node::atom(*a)));
    Node::list(items).with_lead(lead)
}

/// Add or remove the bare word `word` among the arguments of `list` (in front of its first child list).
fn set_flag(list: &mut Node, src: &str, word: &str, on: bool) -> bool {
    if list.has_flag(src, word) == on {
        return false;
    }
    let Some(items) = list.items_mut() else {
        return false;
    };
    if on {
        let at = items
            .iter()
            .skip(1)
            .position(|x| x.is_list())
            .map_or(items.len(), |k| k + 1);
        items.insert(at, Node::atom(word));
    } else {
        let mut k = 0;
        items.retain(|x| {
            k += 1;
            k == 1 || !matches!(&x.kind, Kind::Atom(a) if a.get(src) == word)
        });
    }
    true
}

/// Put the list `new` into `n` in front of its first child named one of `before` (taking that child's leading
/// whitespace, so it lands on a line of its own where the file writes one list per line); at the end otherwise.
fn insert_before(n: &mut Node, src: &str, before: &[&str], mut new: Node) {
    let Some(items) = n.items_mut() else { return };
    let at = items
        .iter()
        .position(|c| before.iter().any(|b| c.is(src, b)))
        .unwrap_or(items.len());
    let lead = items
        .get(at)
        .or_else(|| items.last())
        .map(|c| c.lead.get(src).to_string())
        .unwrap_or_else(|| " ".into());
    new.lead = crate::sexpr::Text::own(lead);
    items.insert(at, new);
}

/// The lists a footprint's `path` / `attr` stand in front of (the texts and everything drawn).
const FOOTPRINT_BODY: [&str; 14] = [
    "attr",
    "fp_text",
    "fp_text_box",
    "fp_line",
    "fp_rect",
    "fp_circle",
    "fp_arc",
    "fp_poly",
    "fp_curve",
    "pad",
    "zone",
    "group",
    "embedded_fonts",
    "model",
];

/// The link of a footprint list to its symbol := `link` (the model's `\\A\\B`; empty = no link): the `(path "/A/B")`
/// list is rewritten, added in front of `attr` (where the program's own boards keep it) or taken out.
fn set_path(node: &mut Node, src: &str, link: &str) -> bool {
    let value = link.replace('\\', "/");
    if value.is_empty() {
        let had = node.child(src, "path").is_some();
        drop_children(node, src, "path");
        return had;
    }
    if let Some(p) = node.child_mut(src, "path") {
        if p.arg(src, 0).as_deref() == Some(value.as_str()) {
            return false;
        }
        return p.set_arg(0, &value);
    }
    let list = Node::list(vec![
        Node::atom("path").with_lead(""),
        Node::string(&value).with_lead(" "),
    ]);
    // a property with a place is a text of the footprint (8.0+): the link goes in front of the hidden ones'
    // followers, i.e. in front of `attr`; without one, in front of whatever is drawn first
    insert_before(node, src, &FOOTPRINT_BODY, list);
    true
}

/// The angle argument of an `(at x y [angle])` list.
fn at_angle(at: &Node, src: &str) -> f64 {
    at.arg(src, 2).and_then(|a| decimal(&a)).unwrap_or(0.0)
}

/// Set the angle of an `(at x y [angle] [unlocked])` list; the argument is added when the list has none (in front
/// of a word such as `unlocked`, which older files write inside the list).
fn set_at_angle(at: &mut Node, src: &str, a: f64) -> bool {
    if (at_angle(at, src) - a).abs() < 1e-9 {
        return false;
    }
    let text = angle_text(a);
    let has_number = at.arg(src, 2).is_some_and(|v| decimal(&v).is_some());
    if has_number {
        return at.set_arg(2, &text);
    }
    match at.items_mut() {
        Some(items) if items.len() >= 3 => {
            items.insert(3, Node::atom(text));
            true
        }
        _ => false,
    }
}

/// The name of the same layer on the other side of the board: `F.x` ↔ `B.x`, every other name as it is. `None` =
/// an inner copper layer (which inner layer it becomes on the other side is not measured).
fn other_side(name: &str) -> Option<String> {
    if let Some(rest) = name.strip_prefix("F.") {
        Some(format!("B.{rest}"))
    } else if let Some(rest) = name.strip_prefix("B.") {
        Some(format!("F.{rest}"))
    } else if name.starts_with("In") && name.ends_with(".Cu") {
        None
    } else {
        Some(name.to_string())
    }
}

/// A number of the file with the other sign, digits untouched (`0.4` ↔ `-0.4`; a zero stays as written).
fn negated(v: &str) -> String {
    if let Some(rest) = v.strip_prefix('-') {
        rest.to_string()
    } else if v.chars().all(|c| matches!(c, '0' | '.' | '+')) {
        v.to_string()
    } else {
        format!("-{}", v.trim_start_matches('+'))
    }
}

/// `(name x y …)`: y := −y.
fn negate_y(n: &mut Node, src: &str) {
    if let Some(y) = n.arg(src, 1).map(|v| negated(&v)) {
        n.set_arg(1, &y);
    }
}

/// Every name of a `(layer "F.x" …)` / `(layers "F.Cu" "F.Mask" …)` list of `n` goes to the other side.
fn flip_layers(n: &mut Node, src: &str) -> Result<(), String> {
    for list in ["layer", "layers"] {
        let Some(l) = n.child_mut(src, list) else {
            continue;
        };
        let names: Vec<(usize, String)> = l
            .args()
            .iter()
            .enumerate()
            .filter_map(|(i, a)| a.value(src).map(|v| (i, v.into_owned())))
            .collect();
        for (i, name) in names {
            match other_side(&name) {
                Some(o) if o != name => {
                    l.set_arg(i, &o);
                }
                Some(_) => {}
                None => return Err(format!("something on the inner layer {name}")),
            }
        }
    }
    Ok(())
}

/// Mirror one graphic list (`fp_line`, `fp_rect`, `fp_circle`, `fp_poly`, `fp_arc` and the `gr_*` shapes of a
/// custom pad) in the footprint's own frame: every point's y changes its sign; an arc also swaps its start and its
/// end (OBSERVED on boards that hold the same library footprint on both sides).
fn mirror_shape(n: &mut Node, src: &str) -> Result<(), String> {
    let head = n.head(src).unwrap_or("").to_string();
    if n.child(src, "angle").is_some() {
        return Err(format!("a ({head} …) written with an angle"));
    }
    let Some(items) = n.items_mut() else {
        return Ok(());
    };
    for c in items.iter_mut().skip(1) {
        match c.head(src) {
            Some("start" | "end" | "mid" | "center") => negate_y(c, src),
            Some("pts") => {
                let Some(pts) = c.items_mut() else { continue };
                for p in pts.iter_mut().skip(1) {
                    match p.head(src) {
                        Some("xy") => negate_y(p, src),
                        Some(other) => {
                            return Err(format!("a ({head} …) outline with a ({other} …) piece"))
                        }
                        None => {}
                    }
                }
            }
            _ => {}
        }
    }
    if head.ends_with("arc") {
        let get = |n: &Node, name: &str| {
            n.child(src, name)
                .and_then(|c| Some((c.arg(src, 0)?.into_owned(), c.arg(src, 1)?.into_owned())))
        };
        let (Some(s), Some(e)) = (get(n, "start"), get(n, "end")) else {
            return Err(format!("a ({head} …) without start and end"));
        };
        for (name, v) in [("start", e), ("end", s)] {
            if let Some(c) = n.child_mut(src, name) {
                c.set_arg(0, &v.0);
                c.set_arg(1, &v.1);
            }
        }
    }
    Ok(())
}

/// A footprint's text (`fp_text`, `property` with a position) on the other side: layer, y, the angle becomes its
/// negative and `(justify … mirror)` is switched (OBSERVED: `left bottom` at 0° relative to the footprint is
/// `left bottom mirror` at 180° on the back). A cached outline of the drawn text is dropped – it shows the old side.
fn flip_text(t: &mut Node, src: &str) -> Result<(), String> {
    flip_layers(t, src)?;
    let Some(at) = t.child_mut(src, "at") else {
        return Ok(());
    };
    negate_y(at, src);
    let a = (-at_angle(at, src)).rem_euclid(360.0);
    set_at_angle(at, src, a);
    let Some(effects) = t.child_mut(src, "effects") else {
        return Err("a text without (effects …)".into());
    };
    let Some(items) = effects.items_mut() else {
        return Err("a text without (effects …)".into());
    };
    match items.iter().position(|c| c.is(src, "justify")) {
        Some(i) => {
            let Some(words) = items[i].items_mut() else {
                return Err("a text with an unreadable (justify …)".into());
            };
            match words.iter().position(|w| w.raw(src) == Some("mirror")) {
                Some(m) => {
                    words.remove(m);
                    if words.len() == 1 {
                        items.remove(i);
                    }
                }
                None => words.push(Node::atom("mirror")),
            }
        }
        None => {
            // after (font …), with the white space (font …) has in front: fits either writing dialect
            let font = items.iter().position(|c| c.is(src, "font"));
            let lead = font.map_or(" ".to_string(), |i| items[i].lead.get(src).to_string());
            let list = Node::list(vec![
                Node::atom("justify").with_lead(""),
                Node::atom("mirror"),
            ]);
            items.insert(font.map_or(1, |i| i + 1), list.with_lead(lead));
        }
    }
    if let Some(items) = t.items_mut() {
        items.retain(|c| !c.is(src, "render_cache"));
    }
    Ok(())
}

/// A pad on the other side: layers, y, angle `180° − angle` with the pad's own frame mirrored in y (OBSERVED: a
/// pad turned by p against its footprint on the front is turned by −p on the back, and the outline of a custom pad
/// has every y negated). Pads whose shape is not symmetric in a way that was measured are refused.
fn flip_pad(p: &mut Node, src: &str) -> Result<(), String> {
    let name = p.arg(src, 0).unwrap_or_default().into_owned();
    let refuse = |what: &str| {
        Err(format!(
            "pad {name} {what} (not saved on the other side yet)"
        ))
    };
    if p.arg(src, 2).as_deref() == Some("trapezoid") || p.child(src, "rect_delta").is_some() {
        return refuse("is a trapezoid");
    }
    if p.child(src, "chamfer")
        .is_some_and(|c| !c.args().is_empty())
    {
        return refuse("has chamfered corners");
    }
    if p.child(src, "padstack").is_some() {
        return refuse("has another shape per layer");
    }
    let shifted = p
        .child(src, "drill")
        .and_then(|d| d.child(src, "offset"))
        .is_some_and(|o| {
            (0..2).any(|i| {
                o.arg(src, i)
                    .and_then(|v| decimal(&v))
                    .is_some_and(|v| v != 0.0)
            })
        });
    if shifted {
        return refuse("has its hole off the middle");
    }
    flip_layers(p, src).map_err(|w| format!("pad {name}: {w}"))?;
    if let Some(at) = p.child_mut(src, "at") {
        negate_y(at, src);
        let a = (180.0 - at_angle(at, src)).rem_euclid(360.0);
        set_at_angle(at, src, a);
    }
    if let Some(prims) = p.child_mut(src, "primitives").and_then(|l| l.items_mut()) {
        for g in prims.iter_mut().skip(1) {
            match g.head(src) {
                Some("gr_line" | "gr_rect" | "gr_circle" | "gr_poly" | "gr_arc") => {
                    mirror_shape(g, src).map_err(|w| format!("pad {name}: {w}"))?
                }
                Some(other @ ("gr_curve" | "gr_text" | "gr_vector")) => {
                    return Err(format!(
                        "pad {name} holds a ({other} …) piece (not saved on the other side yet)"
                    ))
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// Lists of a footprint that say nothing about a place or a side: they stay as they are when it is flipped.
const SIDELESS: [&str; 30] = [
    "uuid",
    "tstamp",
    "tedit",
    "descr",
    "tags",
    "path",
    "sheetname",
    "sheetfile",
    "attr",
    "locked",
    "placed",
    "model",
    "group",
    "embedded_fonts",
    "embedded_files",
    "component_classes",
    "duplicate_pad_numbers_are_jumpers",
    "jumper_pad_groups",
    "net_tie_pad_groups",
    "solder_mask_margin",
    "solder_paste_margin",
    "solder_paste_margin_ratio",
    "solder_paste_ratio",
    "clearance",
    "zone_connect",
    "units",
    "autoplace_cost90",
    "autoplace_cost180",
    "thermal_width",
    "thermal_gap",
];

/// Move a `(footprint …)` list to the other side of the board, mirrored left ↔ right about its own point (the
/// editor's flip): the footprint's layer, its angle `180° − angle`, and every child as the other program stores a
/// footprint of the back side – children's y negated, `F.*` ↔ `B.*`, pads and texts as [`flip_pad`] / [`flip_text`].
/// The 3D model lines stay (they are relative to the footprint, whatever its side). Anything whose mirrored form
/// was not measured is refused by name.
fn flip_footprint(node: &mut Node, src: &str) -> Result<(), String> {
    flip_layers(node, src)?;
    if let Some(at) = node.child_mut(src, "at") {
        let a = (180.0 - at_angle(at, src)).rem_euclid(360.0);
        let a = if a > 180.0 { a - 360.0 } else { a };
        set_at_angle(at, src, a);
    }
    let Some(children) = node.items_mut() else {
        return Ok(());
    };
    for c in children.iter_mut().skip(1) {
        let Some(head) = c.head(src).map(str::to_string) else {
            continue;
        };
        match head.as_str() {
            "layer" | "at" => {}
            "pad" => flip_pad(c, src)?,
            "fp_text" | "property" => flip_text(c, src)?,
            "fp_line" | "fp_rect" | "fp_circle" | "fp_poly" | "fp_arc" => {
                flip_layers(c, src)?;
                mirror_shape(c, src)?;
            }
            h if SIDELESS.contains(&h) => {}
            other => {
                return Err(format!(
                    "it holds a ({other} …) list (not saved on the other side yet)"
                ))
            }
        }
    }
    Ok(())
}

/// How the file names nets inside its lists: by the number of the root-level table, or by name (newest files).
struct Nets {
    by_name: Option<HashMap<String, u32>>,
}

/// Every net name an object of `b` that the writer writes stands on: free tracks, arcs and vias, pads, pours.
fn nets_in_use(b: &Board) -> BTreeSet<String> {
    let mut v: BTreeSet<String> = BTreeSet::new();
    let mut add = |n: Option<NetId>| {
        if let Some(name) = b.net_name(n) {
            if !name.is_empty() {
                v.insert(name.to_string());
            }
        }
    };
    b.tracks().iter().for_each(|t| add(t.net));
    b.arcs().iter().for_each(|t| add(t.net));
    b.vias().iter().for_each(|t| add(t.net));
    b.pads().iter().for_each(|t| add(t.net));
    b.polygons().iter().for_each(|t| add(t.net));
    v
}

/// The pad list's own net: numbered files `(net N "name")`, files that name nets `(net "name")`; a pad without
/// a net has no such list (OBSERVED in both forms). A new list goes in front of the pad's function / type / id.
fn set_pad_net(nets: &Nets, pad: &mut Node, src: &str, name: &str) -> Result<bool, String> {
    if name.is_empty() {
        let Some(items) = pad.items_mut() else {
            return Ok(false);
        };
        let n0 = items.len();
        items.retain(|c| !c.is(src, "net"));
        return Ok(items.len() != n0);
    }
    // MEASURED (10.0.6 re-save of a board with such a pad): the other program drops the net of an unplated hole
    if pad.arg(src, 1).as_deref() == Some("np_thru_hole") {
        return Err("an unplated hole carries no net on a KiCad board".into());
    }
    let number = match &nets.by_name {
        Some(table) => Some(
            *table
                .get(name)
                .ok_or_else(|| format!("the net {name} is not in the file's net table"))?,
        ),
        None => None,
    };
    if pad.child(src, "net").is_none() {
        let mut items = vec![Node::atom("net").with_lead("")];
        if let Some(n) = number {
            items.push(Node::atom(n.to_string()));
        }
        items.push(Node::string(name));
        insert_before(
            pad,
            src,
            &[
                "pinfunction",
                "pintype",
                "die_length",
                "solder_mask_margin",
                "solder_paste_margin",
                "solder_paste_margin_ratio",
                "clearance",
                "zone_connect",
                "thermal_bridge_width",
                "thermal_bridge_angle",
                "thermal_gap",
                "custom",
                "options",
                "primitives",
                "remove_unused_layers",
                "keep_end_layers",
                "zone_layer_connections",
                "padstack",
                "teardrops",
                "tstamp",
                "uuid",
            ],
            Node::list(items),
        );
        return Ok(true);
    }
    let Some(l) = pad.child_mut(src, "net") else {
        return Ok(false);
    };
    match number {
        Some(n) => {
            let same = l.arg(src, 0).and_then(|v| v.parse::<u32>().ok()) == Some(n)
                && l.arg(src, 1).as_deref() == Some(name);
            if same {
                return Ok(false);
            }
            let a = l.set_arg(0, &n.to_string());
            let b = if l.args().len() >= 2 {
                l.set_arg(1, name)
            } else {
                if let Some(items) = l.items_mut() {
                    items.push(Node::string(name));
                }
                true
            };
            Ok(a || b)
        }
        None => {
            if l.arg(src, 0).as_deref() == Some(name) {
                return Ok(false);
            }
            Ok(l.set_arg(0, name))
        }
    }
}

/// Turn the lists of a footprint by `turn` degrees: its own angle, and the angle of every pad and text (they
/// include the footprint's – OBSERVED).
fn turn_footprint(node: &mut Node, src: &str, turn: f64) -> bool {
    let turn = turn.rem_euclid(360.0);
    if turn.abs() < 1e-9 || (turn - 360.0).abs() < 1e-9 {
        return false;
    }
    let mut any = false;
    if let Some(at) = node.child_mut(src, "at") {
        let a = at_angle(at, src) + turn;
        let a = if a > 180.0 { a - 360.0 } else { a };
        any |= set_at_angle(at, src, a);
    }
    if let Some(children) = node.items_mut() {
        for c in children.iter_mut().skip(1) {
            let named = c
                .head(src)
                .is_some_and(|h| matches!(h, "pad" | "fp_text" | "property" | "fp_text_box"));
            if !named {
                continue;
            }
            if let Some(at) = c.child_mut(src, "at") {
                let a = (at_angle(at, src) + turn).rem_euclid(360.0);
                any |= set_at_angle(at, src, a);
            }
        }
    }
    any
}

/// The reference (`old_kind` "reference" / `prop` "Reference") or value text of a footprint list := `new`.
pub(crate) fn set_footprint_text(
    node: &mut Node,
    src: &str,
    old_kind: &str,
    prop: &str,
    new: &str,
) -> bool {
    let mut done = false;
    if let Some(children) = node.items_mut() {
        for c in children.iter_mut().skip(1) {
            let is_old_form = c.is(src, "fp_text") && c.arg(src, 0).as_deref() == Some(old_kind);
            let is_new_form = c.is(src, "property")
                && c.arg(src, 0).as_deref() == Some(prop)
                && c.child(src, "at").is_some();
            if is_old_form || is_new_form {
                done |= c.set_arg(1, new);
            }
        }
    }
    done
}

impl Nets {
    fn read(root: &Node, src: &str) -> Nets {
        let table: HashMap<String, u32> = root
            .children(src, "net")
            .filter_map(|n| {
                Some((
                    n.arg(src, 1)?.into_owned(),
                    n.arg(src, 0)?.parse::<u32>().ok()?,
                ))
            })
            .collect();
        Nets {
            by_name: (!table.is_empty()).then_some(table),
        }
    }
    /// Rewrite `(net …)` of `n` for the net `name` ("" = no net). `Err` when the file's table has no such net.
    fn set(&self, n: &mut Node, src: &str, name: &str) -> Result<bool, String> {
        let Some(l) = n.child_mut(src, "net") else {
            return Err("the list has no (net …)".into());
        };
        match &self.by_name {
            Some(table) => {
                let id = if name.is_empty() {
                    0
                } else {
                    *table
                        .get(name)
                        .ok_or_else(|| format!("the net {name} is not in the file's net table"))?
                };
                if l.arg(src, 0).and_then(|v| v.parse::<u32>().ok()) == Some(id) {
                    return Ok(false);
                }
                Ok(l.set_arg(0, &id.to_string()))
            }
            None => {
                if l.arg(src, 0).as_deref() == Some(name) {
                    return Ok(false);
                }
                Ok(l.set_arg(0, name))
            }
        }
    }
}

fn layer_name(file: &BoardFile, l: Layer) -> Option<&str> {
    file.layers
        .iter()
        .find(|r| r.layer == Some(l))
        .map(|r| r.name.as_str())
}

/// `(layer "name")` of `n` := the file's name of the model layer.
fn set_layer(file: &BoardFile, n: &mut Node, src: &str, layer: Layer) -> Result<bool, String> {
    let Some(name) = layer_name(file, layer) else {
        return Err("moved to a layer the file does not have".into());
    };
    let Some(l) = n.child_mut(src, "layer") else {
        return Err("the list has no (layer …)".into());
    };
    if l.arg(src, 0).as_deref() == Some(name) {
        return Ok(false);
    }
    Ok(l.set_arg(0, name))
}

/// Fresh ids for `n` and every list below it (a copied zone or footprint holds several).
fn set_uuids_deep(n: &mut Node, src: &str) {
    set_uuid(n, src);
    if let Some(items) = n.items_mut() {
        for c in items.iter_mut().skip(1).filter(|c| c.is_list()) {
            if !c.is(src, "uuid") && !c.is(src, "tstamp") {
                set_uuids_deep(c, src);
            }
        }
    }
}

/// Take the lock words out of a copied list: a copy is not locked because its source is.
fn drop_lock(n: &mut Node, src: &str) {
    if let Some(c) = n.items_mut() {
        let mut k = 0;
        c.retain(|x| {
            k += 1;
            k == 1
                || !(matches!(&x.kind, Kind::Atom(a) if a.get(src) == "locked")
                    || x.is(src, "locked"))
        });
    }
}

fn set_uuid(n: &mut Node, src: &str) {
    for key in ["uuid", "tstamp"] {
        if let Some(u) = n.child_mut(src, key) {
            u.set_arg(0, &new_uuid());
            return;
        }
    }
}

fn template(version: u32, line_end: &str, old: &str, new: &str) -> Option<Node> {
    let text = if version >= NEW_DIALECT { new } else { old };
    let text = text.replace('\n', line_end);
    let d = Doc::parse(text.clone()).ok()?;
    let mut n = d.nodes.first()?.clone();
    n.detach(&text);
    Some(n)
}

/// Why the footprint `id` of `file` cannot be saved on the other side of the board, if it cannot: the sentence
/// [`patch`] would give after a flip (the footprint holds a shape whose mirrored form was not measured).
pub fn flip_refusal(file: &BoardFile, id: tr_model::ComponentId) -> Option<String> {
    let src = file.doc.src();
    let r = file.links.iter().find_map(|(i, l)| match l {
        Link::Root(r) if i.0 == id.0 => Some(*r),
        _ => None,
    })?;
    let mut node = file.doc.root()?.items().get(r as usize)?.clone();
    flip_footprint(&mut node, src).err()
}

/// Why an edit of the zone of the pour `id` cannot be saved, if it cannot, whatever the edit: the sentence
/// [`patch`] would give (the list holds several outlines, or an outline with arcs – the reader shows such a zone
/// by its first outline's corner points).
pub fn zone_refusal(file: &BoardFile, id: tr_model::PolygonId) -> Option<String> {
    let src = file.doc.src();
    let r = file.links.iter().find_map(|(i, l)| match l {
        Link::Root(r) if i.0 == id.0 => Some(*r),
        _ => None,
    })?;
    let node = file.doc.root()?.items().get(r as usize)?;
    if node.children(src, "polygon").count() != 1 {
        return Some(
            "it has several outlines in the file – only a zone with one outline is edited".into(),
        );
    }
    let pts = node.child(src, "polygon")?.child(src, "pts")?;
    pts.args()
        .iter()
        .any(|q| !q.is(src, "xy"))
        .then(|| "its outline holds arcs".into())
}

fn net_name(b: &Board, n: Option<NetId>) -> String {
    b.net_name(n).unwrap_or("").to_string()
}

/// The corner points of a solid shape the files can hold as one `gr_poly`: no holes, straight edges.
fn solid_points(shape: &tr_model::Shape) -> Result<Vec<Point>, String> {
    if !shape.holes.is_empty() {
        return Err("a filled shape with holes – a KiCad graphic polygon has none".into());
    }
    if shape.outer.has_arcs() {
        return Err("a filled shape with arc edges is not saved yet".into());
    }
    if shape.outer.len() < 3 {
        return Err("a filled shape with fewer than three corners".into());
    }
    Ok(shape.outer.vertices.iter().map(|v| v.p).collect())
}

/// Two pours of ONE zone list agree in everything the list holds once (the layer is theirs alone, the net is
/// compared by name where two boards meet).
fn same_zone(a: &tr_model::Polygon, b: &tr_model::Polygon) -> bool {
    a.outline == b.outline
        && a.name == b.name
        && a.settings == b.settings
        && a.flags == b.flags
        && a.shelved == b.shelved
        && a.ignore_violations == b.ignore_violations
}

/// The file's names of the layers of the pours of one zone, in the order of the file's layer table.
fn zone_layers(file: &BoardFile, pours: &[&tr_model::Polygon]) -> Result<Vec<String>, String> {
    let mut rows: Vec<usize> = Vec::new();
    for p in pours {
        let Some(k) = file.layers.iter().position(|r| r.layer == Some(p.layer)) else {
            return Err("on a layer the file does not have".into());
        };
        if !p.layer.is_copper() {
            return Err("on a layer without copper".into());
        }
        if rows.contains(&k) {
            return Err("two pours of one zone on one layer".into());
        }
        rows.push(k);
    }
    rows.sort_unstable();
    Ok(rows
        .into_iter()
        .map(|k| file.layers[k].name.clone())
        .collect())
}

/// Write the pour `e` into the zone list `node`. `was` = the pour as read with its board (only what differs is
/// touched); `None` = a new zone (everything is set). `layers` = the new layer list when it changed.
/// Returns (something was rewritten, the stored fill was dropped).
#[allow(clippy::too_many_arguments)]
fn write_zone(
    cx: &mut Ctx,
    nets: &Nets,
    node: &mut Node,
    edited: &Board,
    was: Option<(&tr_model::Polygon, &Board)>,
    e: &tr_model::Polygon,
    layers: Option<&[String]>,
) -> Result<(bool, bool), String> {
    let src = cx.src;
    let b = was.map(|(b, _)| b);
    let new = b.is_none();
    if e.outline.has_arcs() {
        return Err(
            "its outline holds arcs – a zone outline is saved with straight edges only".into(),
        );
    }
    if e.outline.len() < 3 {
        return Err("its outline has fewer than three corners".into());
    }
    // what the format has a place for: priority, clearance, minimum width, pad connection
    let from = b.map(|b| b.settings).unwrap_or_default();
    let mut mapped = from;
    mapped.priority = e.settings.priority;
    mapped.min_neck = e.settings.min_neck;
    mapped.clearance = e.settings.clearance;
    mapped.connect = e.settings.connect;
    if mapped != e.settings {
        return Err(
            "a pour setting a KiCad zone does not store (priority, clearance, minimum width and the pad connection are saved)"
                .into(),
        );
    }
    let (flags, shelved, ignore) = b
        .map(|b| (b.flags, b.shelved, b.ignore_violations))
        .unwrap_or_default();
    if (flags, shelved, ignore) != (e.flags, e.shelved, e.ignore_violations) {
        return Err(
            "shelved, locked or 'ignore violations' – a KiCad zone does not store these".into(),
        );
    }
    let mut any = false;
    let mut refill = false;
    if let Some(names) = layers {
        let key = if names.len() == 1 { "layer" } else { "layers" };
        let at = node
            .items()
            .iter()
            .position(|c| c.is(src, "layer") || c.is(src, "layers"))
            .ok_or("the list has no (layer …)")?;
        let lead = node.items()[at].lead.get(src).to_string();
        let mut l = Node::list(
            std::iter::once(Node::atom(key).with_lead(""))
                .chain(names.iter().map(|n| Node::string(n)))
                .collect(),
        );
        l.lead = crate::sexpr::Text::own(lead);
        if let Some(items) = node.items_mut() {
            items[at] = l;
        }
        any = true;
        refill = true;
    }
    let name = net_name(edited, e.net);
    if was.is_none_or(|(b, bb)| net_name(bb, b.net) != name) {
        if nets.by_name.is_some() {
            any |= nets.set(node, src, &name)?;
            if let Some(nn) = node.child_mut(src, "net_name") {
                if nn.arg(src, 0).as_deref() != Some(name.as_str()) {
                    any |= nn.set_arg(0, &name);
                }
            }
        } else if name.is_empty() {
            // a file that names nets inside its lists: a zone without a net has no (net …) at all (MEASURED 10.0.6)
            if let Some(items) = node.items_mut() {
                let n0 = items.len();
                items.retain(|c| !c.is(src, "net"));
                any |= items.len() != n0;
            }
        } else if node.child(src, "net").is_some() {
            any |= nets.set(node, src, &name)?;
        } else {
            let mut l = Node::list(vec![Node::atom("net").with_lead(""), Node::string(&name)]);
            let lead = node
                .items()
                .get(1)
                .map(|c| c.lead.get(src).to_string())
                .unwrap_or_else(|| " ".into());
            l.lead = crate::sexpr::Text::own(lead);
            if let Some(items) = node.items_mut() {
                items.insert(1.min(items.len()), l);
            }
            any = true;
        }
        refill = true;
    }
    if b.is_none_or(|b| b.name != e.name) {
        if e.name.is_empty() {
            if let Some(items) = node.items_mut() {
                let n0 = items.len();
                items.retain(|c| !c.is(src, "name"));
                any |= items.len() != n0;
            }
        } else if let Some(l) = node.child_mut(src, "name") {
            if l.arg(src, 0).as_deref() != Some(e.name.as_str()) {
                any |= l.set_arg(0, &e.name);
            }
        } else {
            let l = Node::list(vec![
                Node::atom("name").with_lead(""),
                Node::string(&e.name),
            ]);
            insert_before(node, src, &["hatch", "priority", "connect_pads"], l);
            any = true;
        }
    }
    if b.is_none_or(|b| b.settings.priority != e.settings.priority) {
        let p = e.settings.priority;
        let mut done = false;
        if p == 0 {
            if let Some(items) = node.items_mut() {
                let n0 = items.len();
                items.retain(|c| !c.is(src, "priority"));
                done = items.len() != n0;
            }
        } else if let Some(l) = node.child_mut(src, "priority") {
            if l.arg(src, 0).as_deref() != Some(p.to_string().as_str()) {
                done = l.set_arg(0, &p.to_string());
            }
        } else {
            insert_before(
                node,
                src,
                &["connect_pads", "min_thickness"],
                named("priority", &[&p.to_string()], " "),
            );
            done = true;
        }
        // which zone fills first where two overlap: the stored fills no longer hold
        any |= done;
        refill |= done;
    }
    if b.is_none_or(|b| b.settings.clearance != e.settings.clearance) {
        // "from the rules" is clearance 0 in the format
        let c = e.settings.clearance.unwrap_or(0);
        let cp = node
            .child_mut(src, "connect_pads")
            .ok_or("the list has no (connect_pads …)")?;
        any |= cx.set_mm(cp, "clearance", c)?;
        refill = true;
    }
    if b.is_none_or(|b| b.settings.min_neck != e.settings.min_neck) {
        // a new pour without a minimum width keeps the value of the list it was copied from: the format has no "off"
        if !(new && e.settings.min_neck == 0) {
            any |= cx.set_mm(node, "min_thickness", e.settings.min_neck)?;
            refill = true;
        }
    }
    if b.is_none_or(|b| b.settings.connect != e.settings.connect) {
        match e.settings.connect {
            None if new => {}
            None => {
                return Err(
                    "pad connection 'from the rules' – a KiCad zone always stores its own".into(),
                )
            }
            Some(style) => {
                let cp = node
                    .child_mut(src, "connect_pads")
                    .ok_or("the list has no (connect_pads …)")?;
                let word = match style {
                    tr_model::ConnectStyle::Direct => Some("yes"),
                    tr_model::ConnectStyle::NoConnect => Some("no"),
                    tr_model::ConnectStyle::Relief { .. } => None,
                };
                for w in ["yes", "no", "thru_hole_only", "full", "thermal_reliefs"] {
                    if Some(w) != word {
                        any |= set_flag(cp, src, w, false);
                    }
                }
                if let Some(w) = word {
                    any |= set_flag(cp, src, w, true);
                }
                if let tr_model::ConnectStyle::Relief {
                    conductor_width,
                    entries,
                    air_gap,
                } = style
                {
                    if entries != 4 {
                        return Err("a thermal relief with other than 4 spokes".into());
                    }
                    let fill = node
                        .child_mut(src, "fill")
                        .ok_or("the list has no (fill …)")?;
                    any |= cx.set_mm(fill, "thermal_gap", air_gap)?;
                    any |= cx.set_mm(fill, "thermal_bridge_width", conductor_width)?;
                }
                refill = true;
            }
        }
    }
    if b.is_none_or(|b| b.outline != e.outline) {
        if node.children(src, "polygon").count() != 1 {
            return Err(
                "it has several outlines in the file – only a zone with one outline is edited"
                    .into(),
            );
        }
        let pts: Vec<Point> = e.outline.vertices.iter().map(|v| v.p).collect();
        let poly = node
            .child_mut(src, "polygon")
            .ok_or("the list has no (polygon …)")?;
        any |= cx.set_pts(poly, &pts)?;
        refill = true;
    }
    // the stored fill belongs to the shape and settings as read: an edited zone goes out unfilled
    let mut dropped = false;
    if refill && !new {
        if let Some(items) = node.items_mut() {
            let n0 = items.len();
            items.retain(|c| !c.is(src, "filled_polygon") && !c.is(src, "fill_segments"));
            dropped |= items.len() != n0;
        }
        if let Some(fill) = node.child_mut(src, "fill") {
            dropped |= set_flag(fill, src, "yes", false);
        }
        any |= dropped;
    }
    Ok((any, dropped))
}

/// A new list: a copy of `sibling` (a list of the kind in the same file – its quoting, indentation and optional
/// lists are that file's writer's own), else the band's template.
fn copy_or(
    sibling: Option<&Node>,
    src: &str,
    template: impl FnOnce() -> Option<Node>,
) -> Option<Node> {
    match sibling {
        Some(c) => {
            let mut n = c.clone();
            n.detach(src);
            drop_lock(&mut n, src);
            Some(n)
        }
        None => template(),
    }
}

/// Take every child list named `name` out of `n`.
fn drop_children(n: &mut Node, src: &str, name: &str) {
    if let Some(items) = n.items_mut() {
        items.retain(|x| !x.is(src, name));
    }
}

/// A template's `(net 0)` in a file that names nets inside its lists: the argument becomes a quoted string.
fn net_form(n: &mut Node, src: &str, numbered: bool) {
    if numbered {
        return;
    }
    if let Some(items) = n.child_mut(src, "net").and_then(|l| l.items_mut()) {
        if let Some(a) = items.get_mut(1) {
            if matches!(a.kind, Kind::Atom(_)) {
                let lead = a.lead.get(src).to_string();
                *a = Node::string("").with_lead(lead);
            }
        }
    }
}

/// The word a graphic's `(fill …)` uses for "filled" in this file: the file's own graphics say it (`yes` / `no`
/// in the newest files, `solid` / `none` before); a file without any: by its format version.
fn fill_words(root_items: &[Node], src: &str, version: u32) -> (&'static str, &'static str) {
    fn find(items: &[Node], src: &str, depth: u8) -> Option<bool> {
        for c in items.iter().skip(1) {
            let Some(h) = c.head(src) else { continue };
            if h.starts_with("gr_") || h.starts_with("fp_") {
                match c.child(src, "fill").and_then(|f| f.arg(src, 0)).as_deref() {
                    Some("yes" | "no") => return Some(true),
                    Some("solid" | "none") => return Some(false),
                    _ => {}
                }
            } else if h == "footprint" && depth == 0 {
                if let Some(x) = find(c.items(), src, 1) {
                    return Some(x);
                }
            }
        }
        None
    }
    // 9.0 (20241229) writes yes / no – OBSERVED in its shipped files; 8.0 solid / none
    if find(root_items, src, 0).unwrap_or(version >= 20_241_229) {
        ("yes", "no")
    } else {
        ("solid", "none")
    }
}

/// Patch the file of `file` so that it holds `edited`. `Err` = the sentences of what cannot be saved yet (nothing
/// is to be written then).
pub fn patch(file: &BoardFile, edited: &Board) -> Result<Patched, Vec<String>> {
    patch_with(file, edited, &|_, _| None)
}

/// [`patch`] with the project's footprint libraries: `library(nickname, name)` = the text of that footprint's file
/// (`None`: no such library or file here). A footprint that is new on the board is written from its library file
/// when that file still has the placed footprint's pads and shapes; else from a footprint of the board itself.
pub fn patch_with(
    file: &BoardFile,
    edited: &Board,
    library: &dyn Fn(&str, &str) -> Option<String>,
) -> Result<Patched, Vec<String>> {
    let base = &file.board;
    let mut doc = file.doc.clone();
    let src_owned = doc.src().to_string();
    let src = src_owned.as_str();
    let le = doc.line_end();
    let version = file.version;
    let mut problems: Vec<String> = Vec::new();
    let mut cx = Ctx { src, changed: 0 };
    let Some(root) = doc.root_mut() else {
        return Err(vec!["the file has no root list".into()]);
    };
    let mut nets = Nets::read(root, src);
    let Some(items) = root.items_mut() else {
        return Err(vec!["the file's root is not a list".into()]);
    };
    // nets the edited board uses and the file's table lacks: new rows behind the last one (Q-120 part 4c)
    let mut net_rows: Vec<Node> = Vec::new();
    let last_net_row = items
        .iter()
        .enumerate()
        .filter(|(_, c)| c.is(src, "net"))
        .map(|(k, _)| k as u32)
        .next_back();
    if let (Some(table), Some(last)) = (nets.by_name.as_mut(), last_net_row) {
        let mut next = table.values().copied().max().unwrap_or(0) + 1;
        // (a name the board as READ already used without a table row – a zone's stale net name – is the file's
        // own state: no row for it, and a board that was not edited stays byte for byte)
        let had = nets_in_use(base);
        for name in nets_in_use(edited) {
            if table.contains_key(&name) || had.contains(&name) {
                continue;
            }
            let mut row = items[last as usize].clone();
            row.detach(src);
            row.set_arg(0, &next.to_string());
            row.set_arg(1, &name);
            net_rows.push(row);
            table.insert(name, next);
            next += 1;
        }
    }
    let nets = nets;
    let head_of = |items: &[Node], r: u32| {
        items
            .get(r as usize)
            .and_then(|n| n.head(src))
            .unwrap_or("")
            .to_string()
    };

    // every model object of one root list, and whether it is still there
    let mut of_root: BTreeMap<u32, Vec<ObjectId>> = BTreeMap::new();
    let mut linked: BTreeSet<u64> = BTreeSet::new();
    for (id, link) in &file.links {
        linked.insert(id.0);
        if let Link::Root(r) = link {
            of_root.entry(*r).or_default().push(*id);
        }
    }
    let alive = |id: ObjectId| edited.kind_of(id).is_some();
    // footprints that changed their side: everything below compares the edited board with the board as read AFTER
    // the editor's own flip of those footprints (about their own points), so a flip may come with a move / a turn
    let flipped_ids: Vec<tr_model::ComponentId> = base
        .components()
        .iter()
        .filter(|b| edited.component(b.id).is_some_and(|e| e.side != b.side))
        .map(|b| b.id)
        .collect();
    let flipped_base;
    let cmp: &Board = if flipped_ids.is_empty() {
        base
    } else {
        let mut bb = tr_model::BoardBuilder::from_board(base.clone());
        for c in &flipped_ids {
            let x = base.component(*c).map(|c| c.position.x).unwrap_or(0);
            bb.flip_component(*c, x);
        }
        flipped_base = bb.build();
        &flipped_base
    };
    let mut remove: BTreeSet<u32> = BTreeSet::new();
    let far = |a: Point, b: Point| (a.x - b.x).abs() as i128 + (a.y - b.y).abs() as i128;
    // lists that hold several model tracks (the outline of an unfilled rectangle / polygon, a flattened curve):
    // the vector ALL their pieces moved by, `None` when they did anything else
    let mut whole_move: BTreeMap<u32, Option<Point>> = BTreeMap::new();
    for (r, ids) in &of_root {
        if ids.len() < 2 {
            continue;
        }
        let mut d: Option<Point> = None;
        let mut ok = true;
        for id in ids {
            match (
                base.track(tr_model::TrackId(id.0)),
                edited.track(tr_model::TrackId(id.0)),
            ) {
                (Some(b), Some(e)) => {
                    let v = e.start - b.start;
                    let mut t = b.clone();
                    t.start = b.start + v;
                    t.end = b.end + v;
                    if &t != e || d.is_some_and(|x| x != v) {
                        ok = false;
                        break;
                    }
                    d = Some(v);
                }
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        whole_move.insert(*r, if ok { d } else { None });
    }
    let mut moved_whole: BTreeSet<u32> = BTreeSet::new();
    // footprints that moved / turned: their children follow without a list of their own changing
    let mut moved_footprints: BTreeSet<u32> = BTreeSet::new();

    // pass 1: footprints and the free objects
    for (id, link) in &file.links {
        let Link::Root(r) = *link else { continue };
        let kind = base.kind_of(*id);
        if !alive(*id) {
            let all_gone = of_root[&r].iter().all(|x| !alive(*x));
            if all_gone {
                remove.insert(r);
            } else if head_of(items, r) == "zone" {
                // one layer of a zone on several layers: the zone pass takes the layer out of the list
            } else {
                problems.push(format!(
                    "a part of one {} list was deleted – delete the whole object",
                    head_of(items, r)
                ));
            }
            continue;
        }
        let head = head_of(items, r);
        let Some(node) = items.get_mut(r as usize) else {
            continue;
        };
        let mut result: Result<bool, String> = Ok(false);
        match kind {
            Some(ObjKind::Component) => {
                let (Some(b), Some(e)) = (
                    cmp.component(tr_model::ComponentId(id.0)),
                    edited.component(tr_model::ComponentId(id.0)),
                ) else {
                    continue;
                };
                let mut any = false;
                if flipped_ids.contains(&b.id) {
                    if let Err(w) = flip_footprint(node, src) {
                        problems.push(format!(
                            "footprint {}: moved to the other side of the board – {w}",
                            e.designator
                        ));
                        continue;
                    }
                    moved_footprints.insert(r);
                    any = true;
                }
                if b.position != e.position {
                    match cx.set_point(node, "at", e.position) {
                        Ok(a) => any |= a,
                        Err(w) => result = Err(w),
                    }
                    moved_footprints.insert(r);
                }
                let turn = (e.rotation - b.rotation).rem_euclid(360.0);
                if turn.abs() > 1e-9 && (turn - 360.0).abs() > 1e-9 {
                    moved_footprints.insert(r);
                    // the footprint's own angle, and every child angle (they include the footprint's)
                    if let Some(at) = node.child_mut(src, "at") {
                        let a = at_angle(at, src) + turn;
                        let a = if a > 180.0 { a - 360.0 } else { a };
                        any |= set_at_angle(at, src, a);
                    }
                    if let Some(children) = node.items_mut() {
                        for c in children.iter_mut().skip(1) {
                            let named = c.head(src).is_some_and(|h| {
                                matches!(h, "pad" | "fp_text" | "property" | "fp_text_box")
                            });
                            if !named {
                                continue;
                            }
                            if let Some(at) = c.child_mut(src, "at") {
                                let a = (at_angle(at, src) + turn).rem_euclid(360.0);
                                any |= set_at_angle(at, src, a);
                            }
                        }
                    }
                }
                // reference / value texts
                for (old, new, old_kind, prop) in [
                    (&b.designator, &e.designator, "reference", "Reference"),
                    (&b.comment, &e.comment, "value", "Value"),
                ] {
                    if old == new {
                        continue;
                    }
                    let mut done = false;
                    if let Some(children) = node.items_mut() {
                        for c in children.iter_mut().skip(1) {
                            let is_old_form =
                                c.is(src, "fp_text") && c.arg(src, 0).as_deref() == Some(old_kind);
                            let is_new_form = c.is(src, "property")
                                && c.arg(src, 0).as_deref() == Some(prop)
                                && c.child(src, "at").is_some();
                            if is_old_form || is_new_form {
                                done |= c.set_arg(1, new);
                            }
                        }
                    }
                    if done {
                        any = true;
                    } else {
                        result = Err(format!("no {old_kind} text to change"));
                    }
                }
                let link = |c: &tr_model::Component| {
                    c.source
                        .as_ref()
                        .map(|s| s.unique_id.clone())
                        .unwrap_or_default()
                };
                if link(b) != link(e) {
                    any |= set_path(node, src, &link(e));
                }
                if b.locked != e.locked {
                    result = Err("changed its lock".into());
                }
                if result.is_ok() {
                    result = Ok(any);
                }
                if let Err(w) = &result {
                    problems.push(format!("footprint {}: {w}", e.designator));
                    continue;
                }
            }
            Some(ObjKind::Track) => {
                let (Some(b), Some(e)) = (
                    base.track(tr_model::TrackId(id.0)),
                    edited.track(tr_model::TrackId(id.0)),
                ) else {
                    continue;
                };
                if b == e {
                    continue;
                }
                if head != "segment" && head != "gr_line" {
                    // one list, several model pieces (the outline of a rectangle / polygon, a flattened curve):
                    // saved when the whole list moved, by its first piece
                    match whole_move.get(&r) {
                        Some(Some(d)) => {
                            if moved_whole.insert(r) {
                                let d = *d;
                                let done = match head.as_str() {
                                    "gr_rect" => cx.shift_point(node, "start", d).and_then(|a| {
                                        Ok(cx.shift_point(node, "end", d)? || a)
                                    }),
                                    _ => cx.shift_pts(node, d),
                                };
                                match done {
                                    Ok(true) => cx.changed += 1,
                                    Ok(false) => {}
                                    Err(w) => problems.push(format!("a {head} graphic: {w}")),
                                }
                            }
                        }
                        _ => problems.push(format!(
                            "an edge of a {head} graphic was changed (the whole graphic can be moved or deleted)"
                        )),
                    }
                    continue;
                }
                let mut any = false;
                let mut step = |r: Result<bool, String>| match r {
                    Ok(a) => any |= a,
                    Err(w) => result = Err(w),
                };
                if b.start != e.start {
                    step(cx.set_point(node, "start", e.start));
                }
                if b.end != e.end {
                    step(cx.set_point(node, "end", e.end));
                }
                if b.width != e.width {
                    if head == "segment" {
                        step(cx.set_mm(node, "width", e.width));
                    } else {
                        step(cx.set_width(node, e.width));
                    }
                }
                if b.layer != e.layer {
                    if head == "segment" && !e.layer.is_copper() {
                        step(Err("a track moved to a layer without copper – delete it and draw a line there".into()));
                    } else {
                        step(set_layer(file, node, src, e.layer));
                    }
                }
                if b.net != e.net {
                    if head == "segment" {
                        step(nets.set(node, src, &net_name(edited, e.net)));
                    } else {
                        step(Err("a net on a graphic line".into()));
                    }
                }
                if b.flags != e.flags {
                    step(Err("changed its lock".into()));
                }
                if result.is_ok() {
                    result = Ok(any);
                }
                if let Err(w) = &result {
                    problems.push(format!("track: {w}"));
                    continue;
                }
            }
            Some(ObjKind::Via) => {
                let (Some(b), Some(e)) = (
                    base.via(tr_model::ViaId(id.0)),
                    edited.via(tr_model::ViaId(id.0)),
                ) else {
                    continue;
                };
                if b == e {
                    continue;
                }
                let mut any = false;
                let mut step = |r: Result<bool, String>| match r {
                    Ok(a) => any |= a,
                    Err(w) => result = Err(w),
                };
                if b.position != e.position {
                    step(cx.set_point(node, "at", e.position));
                }
                if b.diameter != e.diameter {
                    step(cx.set_mm(node, "size", e.diameter));
                }
                if b.hole != e.hole {
                    step(cx.set_mm(node, "drill", e.hole));
                }
                if b.net != e.net {
                    step(nets.set(node, src, &net_name(edited, e.net)));
                }
                if (b.from, b.to) != (e.from, e.to) {
                    step(Err("changed its layer span".into()));
                }
                if (
                    b.tented_top,
                    b.tented_bottom,
                    &b.solder_mask,
                    &b.flags,
                    &b.per_layer,
                ) != (
                    e.tented_top,
                    e.tented_bottom,
                    &e.solder_mask,
                    &e.flags,
                    &e.per_layer,
                ) {
                    step(Err("changed tenting, mask or lock".into()));
                }
                if result.is_ok() {
                    result = Ok(any);
                }
                if let Err(w) = &result {
                    problems.push(format!("via: {w}"));
                    continue;
                }
            }
            Some(ObjKind::Arc) => {
                let (Some(b), Some(e)) = (
                    base.arc(tr_model::ArcId(id.0)),
                    edited.arc(tr_model::ArcId(id.0)),
                ) else {
                    continue;
                };
                if b == e {
                    continue;
                }
                let d = e.center - b.center;
                let same_geom = b.radius == e.radius
                    && b.start_angle == e.start_angle
                    && b.end_angle == e.end_angle;
                let mut any = false;
                let mut step = |r: Result<bool, String>| match r {
                    Ok(a) => any |= a,
                    Err(w) => result = Err(w),
                };
                match head.as_str() {
                    "arc" | "gr_arc" => {
                        let has_mid = node.child(src, "mid").is_some();
                        if full_circle(e) {
                            step(Err(
                                "made a full circle – delete it and place a circle".into()
                            ));
                        } else if same_geom {
                            let names: &[&str] = if has_mid {
                                &["start", "mid", "end"]
                            } else {
                                &["start", "end"]
                            };
                            if d != Point::ORIGIN {
                                for name in names {
                                    step(cx.shift_point(node, name, d));
                                }
                            }
                        } else if !has_mid {
                            step(Err("changed the shape of an arc stored in the older form (centre, end, angle)".into()));
                        } else {
                            // which end of the list is the model's start (the file may hold the arc either way round)
                            let (bs, bm, be) = arc_points(b);
                            let (es, em, ee) = arc_points(e);
                            let swapped = node_point(node, src, "start")
                                .is_some_and(|f| far(f, bs) > far(f, be));
                            let (n0, n1) = if swapped {
                                ("end", "start")
                            } else {
                                ("start", "end")
                            };
                            if bs != es {
                                step(cx.set_point(node, n0, es));
                            }
                            if bm != em {
                                step(cx.set_point(node, "mid", em));
                            }
                            if be != ee {
                                step(cx.set_point(node, n1, ee));
                            }
                        }
                        if b.net != e.net {
                            if head == "arc" {
                                step(nets.set(node, src, &net_name(edited, e.net)));
                            } else {
                                step(Err("a net on a graphic arc".into()));
                            }
                        }
                    }
                    "gr_circle" => {
                        if !full_circle(e) {
                            step(Err(
                                "a circle cut to an arc – delete it and place an arc".into()
                            ));
                        } else if b.radius == e.radius {
                            if d != Point::ORIGIN {
                                step(cx.shift_point(node, "center", d));
                                step(cx.shift_point(node, "end", d));
                            }
                        } else {
                            if d != Point::ORIGIN {
                                step(cx.set_point(node, "center", e.center));
                            }
                            step(cx.set_point(
                                node,
                                "end",
                                Point::new(e.center.x + e.radius, e.center.y),
                            ));
                        }
                        if b.net != e.net {
                            step(Err("a net on a circle".into()));
                        }
                    }
                    _ => step(Err(format!("a part of a {head} graphic was changed"))),
                }
                if b.width != e.width {
                    if head == "arc" {
                        step(cx.set_mm(node, "width", e.width));
                    } else {
                        step(cx.set_width(node, e.width));
                    }
                }
                if b.layer != e.layer {
                    if head == "arc" && !e.layer.is_copper() {
                        step(Err("a track arc moved to a layer without copper".into()));
                    } else {
                        step(set_layer(file, node, src, e.layer));
                    }
                }
                if b.flags != e.flags {
                    step(Err("changed its lock".into()));
                }
                if result.is_ok() {
                    result = Ok(any);
                }
                if let Err(w) = &result {
                    problems.push(format!("arc: {w}"));
                    continue;
                }
            }
            Some(ObjKind::Text) => {
                let (Some(b), Some(e)) = (
                    base.texts().get(tr_model::TextId(id.0)),
                    edited.texts().get(tr_model::TextId(id.0)),
                ) else {
                    continue;
                };
                if b == e {
                    continue;
                }
                let mut t = b.clone();
                t.position = e.position;
                t.text = e.text.clone();
                t.height = e.height;
                t.stroke_width = e.stroke_width;
                t.rotation = e.rotation;
                t.mirrored = e.mirrored;
                t.layer = e.layer;
                if &t != e || head != "gr_text" {
                    problems.push(format!(
                        "text {}: changed font, visibility or lock (text, position, size, thickness, angle, layer and mirror are saved)",
                        e.text
                    ));
                    continue;
                }
                let mut any = false;
                let mut step = |r: Result<bool, String>| match r {
                    Ok(a) => any |= a,
                    Err(w) => result = Err(w),
                };
                let off_b = text_offset(node, src, &b.text, b.height, b.rotation, b.mirrored);
                if b.text != e.text {
                    step(Ok(node.set_arg(0, &e.text)));
                }
                if b.height != e.height || b.stroke_width != e.stroke_width {
                    match node
                        .child_mut(src, "effects")
                        .and_then(|x| x.child_mut(src, "font"))
                    {
                        Some(font) => {
                            if b.height != e.height {
                                match font.child_mut(src, "size") {
                                    Some(size) => {
                                        // (size height width): the width keeps its share of the height
                                        let wd = size
                                            .arg(src, 1)
                                            .and_then(|v| mm_to_coord(&v))
                                            .unwrap_or(b.height);
                                        let wd = if wd == b.height || b.height == 0 {
                                            e.height
                                        } else {
                                            (wd as f64 * e.height as f64 / b.height as f64).round()
                                                as Coord
                                        };
                                        let a = cx.set_coord(size, 0, e.height);
                                        let w = cx.set_coord(size, 1, wd);
                                        step(Ok(a || w));
                                    }
                                    None => step(Err("no (size …) to change".into())),
                                }
                            }
                            if b.stroke_width != e.stroke_width {
                                if font.child(src, "thickness").is_none() {
                                    insert_before(
                                        font,
                                        src,
                                        &["bold", "italic"],
                                        named("thickness", &["0"], " "),
                                    );
                                }
                                step(cx.set_mm(font, "thickness", e.stroke_width));
                            }
                        }
                        None => step(Err("no (font …) to change".into())),
                    }
                }
                if (b.rotation - e.rotation).rem_euclid(360.0) > 1e-9 {
                    match node.child_mut(src, "at") {
                        Some(at) => {
                            if (at_angle(at, src) - e.rotation).rem_euclid(360.0) > 1e-9 {
                                step(Ok(set_at_angle(at, src, e.rotation)));
                            }
                        }
                        None => step(Err("the list has no (at …)".into())),
                    }
                }
                if b.mirrored != e.mirrored {
                    match node.child_mut(src, "effects") {
                        Some(eff) => {
                            if eff.child(src, "justify").is_none() {
                                insert_before(eff, src, &["hide"], named("justify", &[], " "));
                            }
                            if let Some(j) = eff.child_mut(src, "justify") {
                                step(Ok(set_flag(j, src, "mirror", e.mirrored)));
                                // an empty (justify) is not a list the other program writes
                                if j.args().is_empty() {
                                    if let Some(items) = eff.items_mut() {
                                        items.retain(|x| {
                                            !(x.is(src, "justify") && x.args().is_empty())
                                        });
                                    }
                                }
                            }
                        }
                        None => step(Err("no (effects …) to change".into())),
                    }
                }
                if b.layer != e.layer {
                    step(set_layer(file, node, src, e.layer));
                }
                // the anchor follows the model point through the reader's own offset, before and after
                let off_e = text_offset(node, src, &e.text, e.height, e.rotation, e.mirrored);
                let delta = (e.position - off_e) - (b.position - off_b);
                if delta != Point::ORIGIN {
                    step(cx.shift_point(node, "at", delta));
                }
                if result.is_ok() {
                    result = Ok(any);
                }
                if let Err(w) = &result {
                    problems.push(format!("text {}: {w}", e.text));
                    continue;
                }
            }
            // zones: one list may hold several model pours (one per layer) – the zone pass below
            Some(ObjKind::Polygon) => continue,
            Some(ObjKind::Region) => {
                let (Some(b), Some(e)) = (
                    base.region(tr_model::RegionId(id.0)),
                    edited.region(tr_model::RegionId(id.0)),
                ) else {
                    continue;
                };
                if b == e {
                    continue;
                }
                let mut any = false;
                let mut step = |r: Result<bool, String>| match r {
                    Ok(a) => any |= a,
                    Err(w) => result = Err(w),
                };
                if (b.kind, b.net, b.component, &b.flags, b.pad, b.cavity_height)
                    != (e.kind, e.net, e.component, &e.flags, e.pad, e.cavity_height)
                {
                    step(Err("changed kind, net or lock".into()));
                }
                if b.shape != e.shape {
                    match head.as_str() {
                        "gr_poly" => match solid_points(&e.shape) {
                            Ok(pts) => step(cx.set_pts(node, &pts)),
                            Err(w) => step(Err(w)),
                        },
                        "gr_rect" => {
                            let v = &e.shape.outer.vertices;
                            let rect = e.shape.holes.is_empty()
                                && v.len() == 4
                                && v.iter().all(|x| x.arc.is_none())
                                && v[0].p.y == v[1].p.y
                                && v[1].p.x == v[2].p.x
                                && v[2].p.y == v[3].p.y
                                && v[3].p.x == v[0].p.x;
                            if rect {
                                step(cx.set_point(node, "start", v[0].p));
                                step(cx.set_point(node, "end", v[2].p));
                            } else {
                                step(Err("a filled rectangle that is no longer one – delete it and draw a region".into()));
                            }
                        }
                        "gr_circle" => {
                            let d = e.shape.bbox().min - b.shape.bbox().min;
                            if e.shape.holes.is_empty()
                                && b.shape.outer.translated(d) == e.shape.outer
                            {
                                step(cx.shift_point(node, "center", d));
                                step(cx.shift_point(node, "end", d));
                            } else {
                                step(Err(
                                    "a filled circle changed its shape (it can be moved)".into()
                                ));
                            }
                        }
                        _ => step(Err(format!("a filled {head} graphic was changed"))),
                    }
                }
                if b.layer != e.layer {
                    step(set_layer(file, node, src, e.layer));
                }
                if result.is_ok() {
                    result = Ok(any);
                }
                if let Err(w) = &result {
                    problems.push(format!("filled shape: {w}"));
                    continue;
                }
            }
            _ => continue,
        }
        if result == Ok(true) {
            cx.changed += 1;
        }
    }

    // pass 2: children of footprints – they may only follow their footprint
    for (id, link) in &file.links {
        let Link::InFootprint(r, _) = *link else {
            continue;
        };
        if remove.contains(&r) {
            continue;
        }
        let owner = || {
            of_root
                .get(&r)
                .and_then(|v| v.first())
                .and_then(|c| base.component(tr_model::ComponentId(c.0)))
                .map(|c| c.designator.clone())
                .unwrap_or_default()
        };
        if !alive(*id) {
            problems.push(format!(
                "footprint {}: one of its own pads / graphics was deleted",
                owner()
            ));
            continue;
        }
        // a pad on another net (the change order's pin moves, a removed net): the pad's own net list
        let mut pad_as_read = base.pad(tr_model::PadId(id.0)).cloned();
        if let (Some(b), Some(e)) = (
            cmp.pad(tr_model::PadId(id.0)),
            edited.pad(tr_model::PadId(id.0)),
        ) {
            let name = net_name(edited, e.net);
            if net_name(cmp, b.net) != name {
                let Link::InFootprint(_, ci) = *link else {
                    continue;
                };
                let pad = items
                    .get_mut(r as usize)
                    .and_then(|f| f.items_mut())
                    .and_then(|c| c.get_mut(ci as usize))
                    .filter(|p| {
                        p.is(src, "pad") && p.arg(src, 0).as_deref() == Some(b.name.as_str())
                    });
                match pad {
                    Some(pad) => match set_pad_net(&nets, pad, src, &name) {
                        Ok(true) => cx.changed += 1,
                        Ok(false) => {}
                        Err(w) => {
                            problems.push(format!("footprint {}: pad {}: {w}", owner(), e.name))
                        }
                    },
                    None => problems.push(format!(
                        "footprint {}: pad {} changed its net – its list was not found",
                        owner(),
                        e.name
                    )),
                }
                if let Some(p) = pad_as_read.as_mut() {
                    p.net = e.net;
                }
            }
        }
        if moved_footprints.contains(&r) {
            // (pad nets are handled above)
            if let (Some(b), Some(e)) = (
                cmp.pad(tr_model::PadId(id.0)),
                edited.pad(tr_model::PadId(id.0)),
            ) {
                if b.name != e.name || b.stack != e.stack || b.hole != e.hole {
                    problems.push(format!("footprint {}: pad {} was changed", owner(), e.name));
                }
            }
            continue;
        }
        let same = match base.kind_of(*id) {
            Some(ObjKind::Pad) => pad_as_read.as_ref() == edited.pad(tr_model::PadId(id.0)),
            Some(ObjKind::Track) => {
                base.track(tr_model::TrackId(id.0)) == edited.track(tr_model::TrackId(id.0))
            }
            Some(ObjKind::Arc) => {
                base.arc(tr_model::ArcId(id.0)) == edited.arc(tr_model::ArcId(id.0))
            }
            Some(ObjKind::Text) => {
                base.texts().get(tr_model::TextId(id.0))
                    == edited.texts().get(tr_model::TextId(id.0))
            }
            Some(ObjKind::Region) => {
                base.region(tr_model::RegionId(id.0)) == edited.region(tr_model::RegionId(id.0))
            }
            _ => true,
        };
        if !same {
            problems.push(format!(
                "footprint {}: one of its own pads / graphics / texts was changed",
                owner()
            ));
        }
    }

    // pass 2b: zones – one list holds one model pour per layer of its layer list
    let mut unfilled = 0usize;
    let mut layers_gone = 0usize;
    for (r, ids) in &of_root {
        if remove.contains(r) || head_of(items, *r) != "zone" {
            continue;
        }
        let was: Vec<&tr_model::Polygon> = ids
            .iter()
            .filter_map(|i| base.polygon(tr_model::PolygonId(i.0)))
            .collect();
        let now: Vec<&tr_model::Polygon> = ids
            .iter()
            .filter_map(|i| edited.polygon(tr_model::PolygonId(i.0)))
            .collect();
        let (Some(b), Some(e)) = (was.first(), now.first()) else {
            continue;
        };
        let zname = if e.name.is_empty() {
            "(unnamed)"
        } else {
            &e.name
        };
        if now.iter().any(|p| !same_zone(p, e)) {
            problems.push(format!(
                "zone {zname}: its layers were edited differently – one zone has one outline, one net and one set of settings"
            ));
            continue;
        }
        let layers_of = |v: &[&tr_model::Polygon]| {
            let mut l: Vec<Layer> = v.iter().map(|p| p.layer).collect();
            l.sort();
            l
        };
        let layers_changed = layers_of(&was) != layers_of(&now);
        if !layers_changed && same_zone(b, e) && net_name(base, b.net) == net_name(edited, e.net) {
            continue;
        }
        let layers = match zone_layers(file, &now) {
            Ok(l) => l,
            Err(w) => {
                problems.push(format!("zone {zname}: {w}"));
                continue;
            }
        };
        let Some(node) = items.get_mut(*r as usize) else {
            continue;
        };
        match write_zone(
            &mut cx,
            &nets,
            node,
            edited,
            Some((b, base)),
            e,
            layers_changed.then_some(layers.as_slice()),
        ) {
            Ok((any, refill)) => {
                if any {
                    cx.changed += 1;
                }
                if refill {
                    unfilled += 1;
                }
                layers_gone += was.len().saturating_sub(now.len());
            }
            Err(w) => problems.push(format!("zone {zname}: {w}")),
        }
    }

    // the board shape lives in the Edge.Cuts graphics; a shape edited in the model alone has no list to go to
    if base.shape() != edited.shape() {
        let edge = |b: &Board| {
            let mut v: Vec<String> = b
                .tracks()
                .iter()
                .filter(|t| t.layer == Layer::Mechanical(1))
                .map(|t| format!("{:?} {:?}", t.start, t.end))
                .chain(
                    b.arcs()
                        .iter()
                        .filter(|a| a.layer == Layer::Mechanical(1))
                        .map(|a| {
                            format!(
                                "{:?} {} {} {}",
                                a.center, a.radius, a.start_angle, a.end_angle
                            )
                        }),
                )
                .collect();
            v.sort();
            v
        };
        if edge(base) == edge(edited) {
            problems.push(
                "the board shape was changed – on a KiCad board the shape is the Edge.Cuts graphics: edit those lines and arcs"
                    .into(),
            );
        }
    }
    // (a deleted rule area went with its list in pass 1)
    let same = |e: &tr_model::Keepout| base.keepouts().get(e.id) == Some(e);
    if !edited.keepouts().iter().all(same) {
        problems.push(
            "a keep-out was added or changed – rule areas of a KiCad board are not saved yet"
                .into(),
        );
    }
    if base.dimensions() != edited.dimensions() {
        problems.push(
            "a dimension was added or changed – dimensions of a KiCad board are not saved yet"
                .into(),
        );
    }

    // pass 3: new objects
    let mut added = 0usize;
    let mut insert: BTreeMap<u32, Vec<Node>> = BTreeMap::new();
    let last_of = |items: &[Node], name: &str| -> Option<u32> {
        items
            .iter()
            .enumerate()
            .filter(|(_, c)| c.is(src, name))
            .map(|(k, _)| k as u32)
            .next_back()
    };
    // Where a new list of a kind goes: behind the last list of the kind; else where the other program's own
    // files have that kind – graphics behind the footprints, copper behind the graphics, zones behind the copper.
    let place = |items: &[Node], name: &str| -> Option<u32> {
        const GRAPHICS: [&str; 7] = [
            "gr_line",
            "gr_arc",
            "gr_circle",
            "gr_rect",
            "gr_poly",
            "gr_curve",
            "gr_text",
        ];
        const HEADER: [&str; 6] = ["footprint", "net", "setup", "layers", "general", "version"];
        const COPPER: [&str; 3] = ["segment", "arc", "via"];
        let last_any = |names: &[&str]| -> Option<u32> {
            items
                .iter()
                .enumerate()
                .filter(|(_, c)| names.iter().any(|n| c.is(src, n)))
                .map(|(k, _)| k as u32)
                .next_back()
        };
        let graphic = GRAPHICS.contains(&name);
        last_of(items, name)
            .or_else(|| {
                if graphic || name == "footprint" {
                    None
                } else if name == "zone" {
                    last_any(&COPPER)
                } else {
                    last_of(items, "segment")
                        .or_else(|| last_of(items, "via"))
                        .or_else(|| last_of(items, "arc"))
                }
            })
            .or_else(|| {
                if name == "footprint" {
                    None
                } else {
                    last_any(&GRAPHICS)
                }
            })
            .or_else(|| last_any(&HEADER))
            .or_else(|| (items.len() as u32).checked_sub(1))
    };
    let numbered = nets.by_name.is_some();
    let id_key = if version >= NEW_DIALECT {
        "uuid"
    } else {
        "tstamp"
    };
    // A new track or through via takes the list of a DELETED one that differs from it only in where it lies
    // (track: same net, layer and width; via: same net, size and hole): the router rebuilds what it drags as new
    // objects, and the list – its uuid, its lock, its membership in a group – is the object's identity in the file
    // (R-kicad §6.1). The deleted list nearest to the new object first.
    let mut reused: BTreeSet<u64> = BTreeSet::new();
    {
        let single = |r: &u32| match of_root.get(r).map(|v| v.as_slice()) {
            Some([id]) => Some(*id),
            _ => None,
        };
        // deleted tracks by what a new track must share with them (layer, width, net name): a board redrawn as a
        // whole pairs every track without comparing each with all
        let mut free_tracks: Vec<Option<(u32, &tr_model::Track)>> = remove
            .iter()
            .filter(|r| head_of(items, **r) == "segment")
            .filter_map(|r| Some((*r, base.track(tr_model::TrackId(single(r)?.0))?)))
            .filter(|(_, b)| b.component.is_none())
            .map(Some)
            .collect();
        let mut by_kind: HashMap<(Layer, Coord, String), Vec<usize>> = HashMap::new();
        for (k, f) in free_tracks.iter().enumerate() {
            if let Some((_, b)) = f {
                by_kind
                    .entry((b.layer, b.width, net_name(base, b.net)))
                    .or_default()
                    .push(k);
            }
        }
        for t in edited.tracks().iter().filter(|t| !linked.contains(&t.id.0)) {
            if t.component.is_some() || !t.layer.is_copper() {
                continue;
            }
            let Some(bucket) = by_kind.get(&(t.layer, t.width, net_name(edited, t.net))) else {
                continue;
            };
            let best = bucket
                .iter()
                .filter_map(|k| free_tracks[*k].map(|(_, b)| (*k, b)))
                .min_by_key(|(_, b)| {
                    (far(b.start, t.start) + far(b.end, t.end))
                        .min(far(b.start, t.end) + far(b.end, t.start))
                })
                .map(|(k, _)| k);
            let Some((r, _)) = best.and_then(|k| free_tracks[k].take()) else {
                continue;
            };
            let Some(node) = items.get_mut(r as usize) else {
                continue;
            };
            let moved = cx
                .set_point(node, "start", t.start)
                .and_then(|a| Ok(cx.set_point(node, "end", t.end)? || a));
            match moved {
                Ok(any) => {
                    remove.remove(&r);
                    reused.insert(t.id.0);
                    if any {
                        cx.changed += 1;
                    }
                }
                Err(w) => problems.push(format!("a track drawn again: {w}")),
            }
        }
        let mut free_vias: Vec<(u32, &tr_model::Via)> = remove
            .iter()
            .filter(|r| head_of(items, **r) == "via")
            .filter_map(|r| Some((*r, base.via(tr_model::ViaId(single(r)?.0))?)))
            .collect();
        for v in edited.vias().iter().filter(|v| !linked.contains(&v.id.0)) {
            if !v.is_through(edited.copper_count()) {
                continue;
            }
            let name = net_name(edited, v.net);
            let best = free_vias
                .iter()
                .enumerate()
                .filter(|(_, (_, b))| {
                    b.is_through(base.copper_count())
                        && b.diameter == v.diameter
                        && b.hole == v.hole
                        && net_name(base, b.net) == name
                })
                .min_by_key(|(_, (_, b))| far(b.position, v.position))
                .map(|(k, _)| k);
            let Some(k) = best else { continue };
            let (r, _) = free_vias.remove(k);
            let Some(node) = items.get_mut(r as usize) else {
                continue;
            };
            match cx.set_point(node, "at", v.position) {
                Ok(any) => {
                    remove.remove(&r);
                    reused.insert(v.id.0);
                    if any {
                        cx.changed += 1;
                    }
                }
                Err(w) => problems.push(format!("a via placed again: {w}")),
            }
        }
    }
    let mut new_lines: Vec<&tr_model::Track> = Vec::new();
    for t in edited
        .tracks()
        .iter()
        .filter(|t| !linked.contains(&t.id.0) && !reused.contains(&t.id.0))
    {
        if t.component.is_some() {
            // a footprint's own graphic: with its footprint, below
            continue;
        }
        if !t.layer.is_copper() {
            new_lines.push(t);
            continue;
        }
        let Some(lname) = layer_name(file, t.layer) else {
            problems.push("a new track on a layer the file does not have".into());
            continue;
        };
        let node = match last_of(items, "segment") {
            Some(k) => {
                let mut n = items[k as usize].clone();
                n.detach(src);
                // a copy of a sibling: its lock is not the new track's
                if let Some(c) = n.items_mut() {
                    c.retain(|x| !matches!(&x.kind, Kind::Atom(a) if a.get(src) == "locked"));
                    c.retain(|x| !x.is(src, "locked"));
                }
                Some(n)
            }
            None => {
                let u = new_uuid();
                template(
                    version,
                    le,
                    &format!("\n  (segment (start 0 0) (end 0 0) (width 0) (layer \"F.Cu\") (net 0) (tstamp {u}))"),
                    &format!("\n\t(segment\n\t\t(start 0 0)\n\t\t(end 0 0)\n\t\t(width 0)\n\t\t(layer \"F.Cu\")\n\t\t(net 0)\n\t\t(uuid \"{u}\")\n\t)"),
                )
            }
        };
        let Some(mut node) = node else {
            problems.push("a new track: no list to copy".into());
            continue;
        };
        net_form(&mut node, src, numbered);
        let r = (|| -> Result<(), String> {
            cx.set_point(&mut node, "start", t.start)?;
            cx.set_point(&mut node, "end", t.end)?;
            cx.set_mm(&mut node, "width", t.width)?;
            node.child_mut(src, "layer")
                .map(|l| l.set_arg(0, lname))
                .ok_or("no (layer …)")?;
            nets.set(&mut node, src, &net_name(edited, t.net))?;
            Ok(())
        })();
        if let Err(w) = r {
            problems.push(format!("a new track: {w}"));
            continue;
        }
        if node.child(src, id_key).is_some()
            || node.child(src, "uuid").is_some()
            || node.child(src, "tstamp").is_some()
        {
            set_uuid(&mut node, src);
        }
        match place(items, "segment") {
            Some(k) => {
                insert.entry(k).or_default().push(node);
                added += 1;
            }
            None => problems.push("a new track: the file has no place for it".into()),
        }
    }
    for v in edited
        .vias()
        .iter()
        .filter(|v| !linked.contains(&v.id.0) && !reused.contains(&v.id.0))
    {
        if !v.is_through(edited.copper_count()) {
            problems.push("a new blind / buried via – only through vias are saved".into());
            continue;
        }
        let through_sibling = items.iter().enumerate().rev().find(|(_, c)| {
            c.is(src, "via")
                && !c.has_flag(src, "blind")
                && !c.has_flag(src, "micro")
                && c.child(src, "layers").is_some_and(|l| {
                    l.arg(src, 0).as_deref() == Some("F.Cu")
                        && l.arg(src, 1).as_deref() == Some("B.Cu")
                })
        });
        let node = match through_sibling {
            Some((_, c)) => {
                let mut n = c.clone();
                n.detach(src);
                if let Some(ch) = n.items_mut() {
                    ch.retain(|x| !matches!(&x.kind, Kind::Atom(a) if matches!(a.get(src), "locked" | "free")));
                    ch.retain(|x| !x.is(src, "locked") && !x.is(src, "free"));
                }
                Some(n)
            }
            None => {
                let u = new_uuid();
                template(
                    version,
                    le,
                    &format!("\n  (via (at 0 0) (size 0) (drill 0) (layers \"F.Cu\" \"B.Cu\") (net 0) (tstamp {u}))"),
                    &format!("\n\t(via\n\t\t(at 0 0)\n\t\t(size 0)\n\t\t(drill 0)\n\t\t(layers \"F.Cu\" \"B.Cu\")\n\t\t(net 0)\n\t\t(uuid \"{u}\")\n\t)"),
                )
            }
        };
        let Some(mut node) = node else {
            problems.push("a new via: no list to copy".into());
            continue;
        };
        net_form(&mut node, src, numbered);
        let r = (|| -> Result<(), String> {
            cx.set_point(&mut node, "at", v.position)?;
            cx.set_mm(&mut node, "size", v.diameter)?;
            cx.set_mm(&mut node, "drill", v.hole)?;
            nets.set(&mut node, src, &net_name(edited, v.net))?;
            Ok(())
        })();
        if let Err(w) = r {
            problems.push(format!("a new via: {w}"));
            continue;
        }
        set_uuid(&mut node, src);
        match place(items, "via") {
            Some(k) => {
                insert.entry(k).or_default().push(node);
                added += 1;
            }
            None => problems.push("a new via: the file has no place for it".into()),
        }
    }
    // new graphics, texts, filled shapes and zones (R-kicad §9a, Q-120 part 4)
    let stroke = version >= STROKE_FORM;
    let (filled_word, unfilled_word) = fill_words(items, src, version);
    let last_where = |items: &[Node], name: &str, fits: &dyn Fn(&Node) -> bool| -> Option<Node> {
        items
            .iter()
            .rev()
            .find(|c| c.is(src, name) && fits(c))
            .cloned()
    };
    let is_filled = |c: &Node| {
        matches!(
            c.child(src, "fill").and_then(|f| f.arg(src, 0)).as_deref(),
            Some("solid" | "yes")
        )
    };
    let mut fresh: Vec<(&'static str, Node)> = Vec::new();
    for t in new_lines {
        let u = new_uuid();
        let node = copy_or(
            last_where(items, "gr_line", &|_| true).as_ref(),
            src,
            || {
                template(
                version,
                le,
                &if stroke {
                    format!("\n  (gr_line (start 0 0) (end 0 0)\n    (stroke (width 0) (type solid)) (layer \"F.Cu\") (tstamp {u}))")
                } else {
                    format!("\n  (gr_line (start 0 0) (end 0 0) (layer \"F.Cu\") (width 0) (tstamp {u}))")
                },
                &format!("\n\t(gr_line\n\t\t(start 0 0)\n\t\t(end 0 0)\n\t\t(stroke\n\t\t\t(width 0)\n\t\t\t(type solid)\n\t\t)\n\t\t(layer \"F.Cu\")\n\t\t(uuid \"{u}\")\n\t)"),
            )
            },
        );
        let Some(mut node) = node else {
            problems.push("a new line: no list to copy".into());
            continue;
        };
        drop_children(&mut node, src, "net");
        let r = (|| -> Result<(), String> {
            if t.net.is_some() {
                return Err("it has a net, on a layer without copper".into());
            }
            if t.flags != tr_model::PrimFlags::default() {
                return Err("it is locked".into());
            }
            cx.set_point(&mut node, "start", t.start)?;
            cx.set_point(&mut node, "end", t.end)?;
            cx.set_width(&mut node, t.width)?;
            set_layer(file, &mut node, src, t.layer)?;
            Ok(())
        })();
        match r {
            Ok(()) => fresh.push(("gr_line", node)),
            Err(w) => problems.push(format!("a new line: {w}")),
        }
    }
    for a in edited
        .arcs()
        .iter()
        .filter(|a| a.component.is_none() && !linked.contains(&a.id.0))
    {
        let u = new_uuid();
        let full = full_circle(a);
        let (kind, node) = if full {
            (
                "gr_circle",
                copy_or(
                    last_where(items, "gr_circle", &|c| !is_filled(c)).as_ref(),
                    src,
                    || {
                        template(
                            version,
                            le,
                            &if stroke {
                                format!("\n  (gr_circle (center 0 0) (end 0 0)\n    (stroke (width 0) (type solid)) (fill none) (layer \"F.Cu\") (tstamp {u}))")
                            } else {
                                format!("\n  (gr_circle (center 0 0) (end 0 0) (layer \"F.Cu\") (width 0) (fill none) (tstamp {u}))")
                            },
                            &format!("\n\t(gr_circle\n\t\t(center 0 0)\n\t\t(end 0 0)\n\t\t(stroke\n\t\t\t(width 0)\n\t\t\t(type solid)\n\t\t)\n\t\t(fill {unfilled_word})\n\t\t(layer \"F.Cu\")\n\t\t(uuid \"{u}\")\n\t)"),
                        )
                    },
                ),
            )
        } else if a.layer.is_copper() {
            (
                "arc",
                copy_or(
                    last_where(items, "arc", &|c| c.child(src, "mid").is_some()).as_ref(),
                    src,
                    || {
                        template(
                            version,
                            le,
                            &format!("\n  (arc (start 0 0) (mid 0 0) (end 0 0) (width 0) (layer \"F.Cu\") (net 0) (tstamp {u}))"),
                            &format!("\n\t(arc\n\t\t(start 0 0)\n\t\t(mid 0 0)\n\t\t(end 0 0)\n\t\t(width 0)\n\t\t(layer \"F.Cu\")\n\t\t(net 0)\n\t\t(uuid \"{u}\")\n\t)"),
                        )
                    },
                ),
            )
        } else {
            (
                "gr_arc",
                copy_or(
                    last_where(items, "gr_arc", &|c| c.child(src, "mid").is_some()).as_ref(),
                    src,
                    || {
                        template(
                            version,
                            le,
                            &if stroke {
                                format!("\n  (gr_arc (start 0 0) (mid 0 0) (end 0 0)\n    (stroke (width 0) (type solid)) (layer \"F.Cu\") (tstamp {u}))")
                            } else {
                                format!("\n  (gr_arc (start 0 0) (mid 0 0) (end 0 0) (layer \"F.Cu\") (width 0) (tstamp {u}))")
                            },
                            &format!("\n\t(gr_arc\n\t\t(start 0 0)\n\t\t(mid 0 0)\n\t\t(end 0 0)\n\t\t(stroke\n\t\t\t(width 0)\n\t\t\t(type solid)\n\t\t)\n\t\t(layer \"F.Cu\")\n\t\t(uuid \"{u}\")\n\t)"),
                        )
                    },
                ),
            )
        };
        let Some(mut node) = node else {
            problems.push("a new arc: no list to copy".into());
            continue;
        };
        if kind == "arc" {
            net_form(&mut node, src, numbered);
        } else {
            drop_children(&mut node, src, "net");
        }
        let r = (|| -> Result<(), String> {
            if a.flags != tr_model::PrimFlags::default() {
                return Err("it is locked".into());
            }
            if kind == "gr_circle" {
                if a.net.is_some() {
                    return Err("a circle with a net".into());
                }
                cx.set_point(&mut node, "center", a.center)?;
                cx.set_point(
                    &mut node,
                    "end",
                    Point::new(a.center.x + a.radius, a.center.y),
                )?;
                cx.set_width(&mut node, a.width)?;
            } else {
                let (p0, pm, p1) = arc_points(a);
                cx.set_point(&mut node, "start", p0)?;
                cx.set_point(&mut node, "mid", pm)?;
                cx.set_point(&mut node, "end", p1)?;
                if kind == "arc" {
                    cx.set_mm(&mut node, "width", a.width)?;
                    nets.set(&mut node, src, &net_name(edited, a.net))?;
                } else {
                    if a.net.is_some() {
                        return Err("it has a net, on a layer without copper".into());
                    }
                    cx.set_width(&mut node, a.width)?;
                }
            }
            set_layer(file, &mut node, src, a.layer)?;
            Ok(())
        })();
        match r {
            Ok(()) => fresh.push((kind, node)),
            Err(w) => problems.push(format!("a new arc: {w}")),
        }
    }
    for t in edited
        .texts()
        .iter()
        .filter(|t| t.component.is_none() && !linked.contains(&t.id.0))
    {
        let u = new_uuid();
        // always the template: the anchor of (justify left bottom) IS the model's point, whatever the file's
        // other texts use
        let node = template(
            version,
            le,
            &format!("\n  (gr_text \"\" (at 0 0) (layer \"F.Cu\") (tstamp {u})\n    (effects (font (size 1 1) (thickness 0.15)) (justify left bottom))\n  )"),
            &format!("\n\t(gr_text \"\"\n\t\t(at 0 0)\n\t\t(layer \"F.Cu\")\n\t\t(uuid \"{u}\")\n\t\t(effects\n\t\t\t(font\n\t\t\t\t(size 1 1)\n\t\t\t\t(thickness 0.15)\n\t\t\t)\n\t\t\t(justify left bottom)\n\t\t)\n\t)"),
        );
        let Some(mut node) = node else {
            problems.push("a new text: no template".into());
            continue;
        };
        let r = (|| -> Result<(), String> {
            if t.font != tr_model::Font::Stroke || t.barcode.is_some() || t.inverted.is_some() {
                return Err("a system font, barcode or inverted text – only the stroke font is saved on a KiCad board".into());
            }
            if t.hidden
                || t.role != tr_model::TextRole::Free
                || t.flags != tr_model::PrimFlags::default()
            {
                return Err("hidden, locked or a component string without its component".into());
            }
            node.set_arg(0, &t.text);
            cx.set_point(&mut node, "at", t.position)?;
            if let Some(at) = node.child_mut(src, "at") {
                set_at_angle(at, src, t.rotation.rem_euclid(360.0));
            }
            set_layer(file, &mut node, src, t.layer)?;
            let eff = node.child_mut(src, "effects").ok_or("no (effects …)")?;
            if t.mirrored {
                if let Some(j) = eff.child_mut(src, "justify") {
                    if let Some(items) = j.items_mut() {
                        items.push(Node::atom("mirror"));
                    }
                }
            }
            let font = eff.child_mut(src, "font").ok_or("no (font …)")?;
            if let Some(size) = font.child_mut(src, "size") {
                cx.set_coord(size, 0, t.height);
                cx.set_coord(size, 1, t.height);
            }
            // no line width in the model: the reader's own default for a text without one
            let thick = if t.stroke_width > 0 {
                t.stroke_width
            } else {
                t.height / 8
            };
            cx.set_mm(font, "thickness", thick)?;
            Ok(())
        })();
        match r {
            Ok(()) => fresh.push(("gr_text", node)),
            Err(w) => problems.push(format!("a new text {}: {w}", t.text)),
        }
    }
    // filled shapes: regions, and rectangles (fills) – an unrotated rectangle as a filled gr_rect
    let mut solids: Vec<(Layer, Result<Vec<Point>, String>, bool)> = Vec::new();
    for g in edited
        .regions()
        .iter()
        .filter(|g| g.component.is_none() && !linked.contains(&g.id.0))
    {
        let pts = if g.kind != tr_model::RegionKind::Copper {
            Err("a cut-out or cavity region – only solid regions are saved".into())
        } else if g.net.is_some() || g.pad.is_some() || g.flags != tr_model::PrimFlags::default() {
            Err(
                "a region with a net, a pad shape or a lock – draw a zone for copper on a net"
                    .into(),
            )
        } else {
            solid_points(&g.shape)
        };
        solids.push((g.layer, pts, false));
    }
    for f in edited.fills().iter().filter(|f| f.component.is_none()) {
        let pts = if f.net.is_some() || f.flags != tr_model::PrimFlags::default() {
            Err("a rectangle with a net or a lock – draw a zone for copper on a net".into())
        } else {
            Ok(f.contour().vertices.iter().map(|v| v.p).collect())
        };
        solids.push((f.layer, pts, f.rotation.rem_euclid(180.0) == 0.0));
    }
    for (layer, pts, as_rect) in solids {
        let pts = match pts {
            Ok(p) => p,
            Err(w) => {
                problems.push(format!("a new filled shape: {w}"));
                continue;
            }
        };
        let u = new_uuid();
        let (kind, node) = if as_rect {
            (
                "gr_rect",
                copy_or(
                    last_where(items, "gr_rect", &is_filled).as_ref(),
                    src,
                    || {
                        template(
                        version,
                        le,
                        &if stroke {
                            format!("\n  (gr_rect (start 0 0) (end 0 0)\n    (stroke (width 0) (type solid)) (fill solid) (layer \"F.Cu\") (tstamp {u}))")
                        } else {
                            format!("\n  (gr_rect (start 0 0) (end 0 0) (layer \"F.Cu\") (width 0) (fill solid) (tstamp {u}))")
                        },
                        &format!("\n\t(gr_rect\n\t\t(start 0 0)\n\t\t(end 0 0)\n\t\t(stroke\n\t\t\t(width 0)\n\t\t\t(type solid)\n\t\t)\n\t\t(fill {filled_word})\n\t\t(layer \"F.Cu\")\n\t\t(uuid \"{u}\")\n\t)"),
                    )
                    },
                ),
            )
        } else {
            (
                "gr_poly",
                copy_or(
                    last_where(items, "gr_poly", &is_filled).as_ref(),
                    src,
                    || {
                        template(
                        version,
                        le,
                        &if stroke {
                            format!("\n  (gr_poly\n    (pts\n      (xy 0 0)\n    )\n    (stroke (width 0) (type solid)) (fill solid) (layer \"F.Cu\") (tstamp {u}))")
                        } else {
                            format!("\n  (gr_poly (pts (xy 0 0)) (layer \"F.Cu\") (width 0) (fill solid) (tstamp {u}))")
                        },
                        &format!("\n\t(gr_poly\n\t\t(pts\n\t\t\t(xy 0 0)\n\t\t)\n\t\t(stroke\n\t\t\t(width 0)\n\t\t\t(type solid)\n\t\t)\n\t\t(fill {filled_word})\n\t\t(layer \"F.Cu\")\n\t\t(uuid \"{u}\")\n\t)"),
                    )
                    },
                ),
            )
        };
        let Some(mut node) = node else {
            problems.push("a new filled shape: no list to copy".into());
            continue;
        };
        drop_children(&mut node, src, "net");
        let r = (|| -> Result<(), String> {
            if as_rect {
                // corners 0 and 2 of the rectangle's contour are opposite
                cx.set_point(&mut node, "start", pts[0])?;
                cx.set_point(&mut node, "end", pts[2])?;
            } else {
                cx.set_pts(&mut node, &pts)?;
            }
            // the reader takes the corner points as the shape: no line width around them
            cx.set_width(&mut node, 0)?;
            set_layer(file, &mut node, src, layer)?;
            Ok(())
        })();
        match r {
            Ok(()) => fresh.push((kind, node)),
            Err(w) => problems.push(format!("a new filled shape: {w}")),
        }
    }
    for z in edited
        .polygons()
        .iter()
        .filter(|z| !linked.contains(&z.id.0))
    {
        let zname = if z.name.is_empty() {
            "(unnamed)"
        } else {
            &z.name
        };
        let layers = match zone_layers(file, &[z]) {
            Ok(l) => l,
            Err(w) => {
                problems.push(format!("a new zone {zname}: {w}"));
                continue;
            }
        };
        let u = new_uuid();
        let plain = |c: &Node| {
            c.child(src, "keepout").is_none()
                && c.child(src, "attr").is_none()
                && c.children(src, "polygon").count() == 1
                && c.child(src, "connect_pads").is_some()
                && c.child(src, "fill").is_some()
                && c.child(src, "min_thickness").is_some()
        };
        let node = copy_or(last_where(items, "zone", &plain).as_ref(), src, || {
            let mut n = template(
                version,
                le,
                &format!("\n  (zone (net 0) (net_name \"\") (layer \"F.Cu\") (tstamp {u}) (hatch edge 0.5)\n    (connect_pads (clearance 0))\n    (min_thickness 0.25) (filled_areas_thickness no)\n    (fill (thermal_gap 0.5) (thermal_bridge_width 0.5))\n    (polygon\n      (pts\n        (xy 0 0)\n      )\n    )\n  )"),
                &format!("\n\t(zone\n\t\t(net 0)\n\t\t(net_name \"\")\n\t\t(layer \"F.Cu\")\n\t\t(uuid \"{u}\")\n\t\t(hatch edge 0.5)\n\t\t(connect_pads\n\t\t\t(clearance 0)\n\t\t)\n\t\t(min_thickness 0.25)\n\t\t(filled_areas_thickness no)\n\t\t(fill\n\t\t\t(thermal_gap 0.5)\n\t\t\t(thermal_bridge_width 0.5)\n\t\t)\n\t\t(polygon\n\t\t\t(pts\n\t\t\t\t(xy 0 0)\n\t\t\t)\n\t\t)\n\t)"),
            )?;
            if !numbered {
                // a file that names nets inside its lists: (net "name") only, none for a zone without a net
                drop_children(&mut n, src, "net");
                drop_children(&mut n, src, "net_name");
            }
            Some(n)
        });
        let Some(mut node) = node else {
            problems.push(format!("a new zone {zname}: no list to copy"));
            continue;
        };
        // a copy starts unfilled, unnamed, without a priority: the new pour's own values follow
        for name in ["filled_polygon", "fill_segments", "name", "priority"] {
            drop_children(&mut node, src, name);
        }
        if let Some(fill) = node.child_mut(src, "fill") {
            set_flag(fill, src, "yes", false);
        }
        match write_zone(&mut cx, &nets, &mut node, edited, None, z, Some(&layers)) {
            Ok(_) => {
                fresh.push(("zone", node));
                unfilled += 1;
            }
            Err(w) => problems.push(format!("a new zone {zname}: {w}")),
        }
    }
    // new footprints: a copy of a footprint of the file with the same library and name (Q-120 part 4c)
    for c in edited
        .components()
        .iter()
        .filter(|c| !linked.contains(&c.id.0))
    {
        let what = if c.library.is_empty() {
            c.footprint.clone()
        } else {
            format!("{}:{}", c.library, c.footprint)
        };
        let same_name: Vec<&tr_model::Component> = base
            .components()
            .iter()
            .filter(|d| d.footprint == c.footprint && d.library == c.library)
            .collect();
        // Footprints of one name may differ on a board (edited in place; OBSERVED: a shipped demo board holds four
        // different shapes all named POLY): the donor is one with the copy's pads – the same names in the same
        // order at the same places in the footprint's own frame (`Component::rotation`: a footprint of the back is
        // mirrored in Y first; the editor's paste may leave a copy a nanometre off).
        let own_frame = |b: &Board, x: &tr_model::Component| -> Vec<(String, f64, f64)> {
            let (sn, cs) = (-x.rotation).to_radians().sin_cos();
            b.pads_of(x.id)
                .map(|p| {
                    let (dx, dy) = (
                        (p.position.x - x.position.x) as f64,
                        (p.position.y - x.position.y) as f64,
                    );
                    let (lx, ly) = (dx * cs - dy * sn, dx * sn + dy * cs);
                    (
                        p.name.clone(),
                        lx,
                        if x.side == Side::Bottom { -ly } else { ly },
                    )
                })
                .collect()
        };
        let mine = own_frame(edited, c);
        let link = c
            .source
            .as_ref()
            .map(|s| s.unique_id.clone())
            .unwrap_or_default();
        // (1) the library file (Q-120 part 5)
        let mut library_said: Option<String> = None;
        if let Some(text) = library(&c.library, &c.footprint) {
            let from_library = (|| -> Result<Node, String> {
                let mut node = crate::pcb_lib::board_list(version, le, &text, &c.library)?;
                // what the board reader makes of that list must be the placed footprint: its pads (names, order,
                // places in the footprint's own frame) and as many shapes of every kind
                let one = crate::pcb_lib::alone(file, vec![node.clone()])?;
                let lc = one
                    .board
                    .components()
                    .iter()
                    .next()
                    .ok_or("the footprint file holds no footprint")?;
                let theirs = own_frame(&one.board, lc);
                if theirs.len() != mine.len()
                    || theirs.iter().zip(&mine).any(|(a, b)| {
                        a.0 != b.0 || (a.1 - b.1).abs() > 300.0 || (a.2 - b.2).abs() > 300.0
                    })
                {
                    return Err(
                        "its library file holds other pads than the placed footprint".into(),
                    );
                }
                let count = |b: &Board, id: tr_model::ComponentId| {
                    let p = b.component_parts(id);
                    [
                        p.tracks.len(),
                        p.arcs.len(),
                        p.texts.len(),
                        p.fills.len(),
                        p.regions.len(),
                    ]
                };
                if count(&one.board, lc.id) != count(edited, c.id) {
                    return Err(
                        "its library file holds other shapes than the placed footprint".into(),
                    );
                }
                let mut rotation = 0.0;
                if c.side == Side::Bottom {
                    flip_footprint(&mut node, src)?;
                    rotation = 180.0;
                }
                cx.set_point(&mut node, "at", c.position)?;
                turn_footprint(&mut node, src, c.rotation - rotation);
                for (new, old_kind, prop) in [
                    (&c.designator, "reference", "Reference"),
                    (&c.comment, "value", "Value"),
                ] {
                    if !set_footprint_text(&mut node, src, old_kind, prop, new) {
                        return Err(format!("its library file has no {old_kind} text"));
                    }
                }
                let ours: Vec<&tr_model::Pad> = edited.pads_of(c.id).collect();
                let lists = node
                    .items_mut()
                    .map(|x| {
                        x.iter_mut()
                            .filter(|p| p.is(src, "pad"))
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                if lists.len() != ours.len() {
                    return Err("its library file holds pads the board cannot show".into());
                }
                for (pad, list) in ours.iter().zip(lists) {
                    set_pad_net(&nets, list, src, &net_name(edited, pad.net))?;
                }
                set_path(&mut node, src, &link);
                // where the file's footprints stand
                let lead = items
                    .iter()
                    .rev()
                    .find(|x| x.is(src, "footprint"))
                    .map(|x| x.lead.get(src).to_string())
                    .unwrap_or_else(|| {
                        format!("{le}{}", if version >= NEW_DIALECT { "\t" } else { "  " })
                    });
                node.lead = crate::sexpr::Text::own(lead);
                Ok(node)
            })();
            match from_library {
                Ok(node) => {
                    fresh.push(("footprint", node));
                    continue;
                }
                Err(w) => library_said = Some(w),
            }
        }
        let library_said = library_said
            .map(|w| format!(" (library: {w})"))
            .unwrap_or_default();
        let donors: Vec<&tr_model::Component> = same_name
            .iter()
            .copied()
            .filter(|d| {
                let theirs = own_frame(base, d);
                theirs.len() == mine.len()
                    && theirs.iter().zip(&mine).all(|(a, b)| {
                        a.0 == b.0 && (a.1 - b.1).abs() <= 300.0 && (a.2 - b.2).abs() <= 300.0
                    })
            })
            .collect();
        if donors.is_empty() && !same_name.is_empty() {
            problems.push(format!(
                "footprint {} ({what}): it differs from every footprint of that name in the file (other pads){library_said}",
                c.designator
            ));
            continue;
        }
        // of those: the same side first (no flip), then the same attributes (the list's `attr` words)
        let attr = |x: &tr_model::Component| x.parameters.get("KiCadAttr").cloned();
        let Some(donor) = donors
            .iter()
            .max_by_key(|d| (d.side == c.side, attr(d) == attr(c)))
        else {
            problems.push(format!(
                "footprint {} ({what}): no footprint of that name in the file to copy, and no file of it in the project's footprint libraries{library_said}",
                c.designator
            ));
            continue;
        };
        let root_of = |id: u64| {
            file.links.iter().find_map(|(i, l)| match l {
                Link::Root(r) if i.0 == id => Some(*r),
                _ => None,
            })
        };
        let Some(dr) = root_of(donor.id.0) else {
            continue;
        };
        // the donor's list as the FILE holds it (not as this save may already have edited it)
        let Some(mut node) = file
            .doc
            .root()
            .and_then(|x| x.items().get(dr as usize))
            .cloned()
        else {
            continue;
        };
        node.detach(src);
        let r = (|| -> Result<(), String> {
            let mut rotation = donor.rotation;
            if donor.side != c.side {
                flip_footprint(&mut node, src)
                    .map_err(|w| format!("its source on the board lies on the other side – {w}"))?;
                // the editor's own flip: 180° − θ (`BoardBuilder::flip_component`)
                rotation = (180.0 - rotation).rem_euclid(360.0);
            }
            cx.set_point(&mut node, "at", c.position)?;
            turn_footprint(&mut node, src, c.rotation - rotation);
            for (old, new, old_kind, prop) in [
                (&donor.designator, &c.designator, "reference", "Reference"),
                (&donor.comment, &c.comment, "value", "Value"),
            ] {
                if old != new && !set_footprint_text(&mut node, src, old_kind, prop, new) {
                    return Err(format!("no {old_kind} text to set"));
                }
            }
            // pad nets by pad order: the copy has the donor's pads
            let theirs: Vec<(&tr_model::Pad, u32)> = file
                .links
                .iter()
                .filter_map(|(i, l)| match l {
                    Link::InFootprint(r, ci) if *r == dr => {
                        Some((base.pad(tr_model::PadId(i.0))?, *ci))
                    }
                    _ => None,
                })
                .collect();
            let ours: Vec<&tr_model::Pad> = edited.pads_of(c.id).collect();
            if ours.len() != theirs.len()
                || ours.iter().zip(&theirs).any(|(a, (b, _))| a.name != b.name)
            {
                return Err(format!(
                    "it differs from the footprint of that name in the file ({} pads against {})",
                    ours.len(),
                    theirs.len()
                ));
            }
            for (pad, (_, ci)) in ours.iter().zip(&theirs) {
                let list = node
                    .items_mut()
                    .and_then(|x| x.get_mut(*ci as usize))
                    .filter(|p| p.is(src, "pad"))
                    .ok_or("a pad list of its source was not found")?;
                set_pad_net(&nets, list, src, &net_name(edited, pad.net))?;
            }
            // the copy's own attributes where its donor has others (smd, exclude_from_pos_files, dnp …)
            if attr(donor) != attr(c) {
                let words: Vec<String> = attr(c)
                    .unwrap_or_default()
                    .split_whitespace()
                    .map(str::to_string)
                    .collect();
                if let Some(items) = node.items_mut() {
                    let at = items.iter().position(|x| x.is(src, "attr"));
                    let lead = at
                        .map(|k| items[k].lead.get(src).to_string())
                        .or_else(|| {
                            items
                                .iter()
                                .find(|x| x.is(src, "at"))
                                .map(|x| x.lead.get(src).to_string())
                        })
                        .unwrap_or_else(|| " ".into());
                    let refs: Vec<&str> = words.iter().map(String::as_str).collect();
                    let list = named("attr", &refs, &lead);
                    match (at, words.is_empty()) {
                        (Some(k), true) => {
                            items.remove(k);
                        }
                        (Some(k), false) => items[k] = list,
                        (None, true) => {}
                        (None, false) => {
                            // behind the footprint's texts, in front of its graphics and pads
                            let k = items
                                .iter()
                                .position(|x| {
                                    x.head(src).is_some_and(|h| {
                                        matches!(
                                            h,
                                            "fp_line"
                                                | "fp_rect"
                                                | "fp_circle"
                                                | "fp_arc"
                                                | "fp_poly"
                                                | "fp_curve"
                                                | "pad"
                                                | "zone"
                                                | "group"
                                                | "model"
                                                | "embedded_fonts"
                                        )
                                    })
                                })
                                .unwrap_or(items.len());
                            items.insert(k, list);
                        }
                    }
                }
            }
            // a copy is not locked, is not the footprint of the donor's symbol, and is in none of its groups
            drop_lock(&mut node, src);
            for name in ["path", "sheetname", "sheetfile", "group"] {
                drop_children(&mut node, src, name);
            }
            // … unless a change order placed it for a symbol of its own
            set_path(&mut node, src, &link);
            Ok(())
        })();
        match r {
            Ok(()) => fresh.push(("footprint", node)),
            Err(w) => problems.push(format!("footprint {} ({what}): {w}", c.designator)),
        }
    }
    for (kind, mut node) in fresh {
        set_uuids_deep(&mut node, src);
        match place(items, kind) {
            Some(k) => {
                insert.entry(k).or_default().push(node);
                added += 1;
            }
            None => problems.push(format!("a new {kind}: the file has no place for it")),
        }
    }
    if let (Some(last), false) = (last_net_row, net_rows.is_empty()) {
        added += net_rows.len();
        insert.entry(last).or_default().extend(net_rows);
    }
    let free_pads = edited
        .pads()
        .iter()
        .filter(|c| c.component.is_none() && !linked.contains(&c.id.0))
        .count();
    if free_pads > 0 {
        problems.push(format!(
            "{free_pads} new free pad(s) – a KiCad board holds pads only inside footprints"
        ));
    }

    if !problems.is_empty() {
        problems.sort();
        problems.dedup();
        return Err(problems);
    }

    let deleted = remove.len() + layers_gone;
    let mut notes: Vec<String> = Vec::new();
    if unfilled > 0 {
        notes.push(format!(
            "{unfilled} zone{} must be filled again in KiCad (Edit › Fill All Zones)",
            if unfilled == 1 { "" } else { "s" }
        ));
    }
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
        if remove.contains(&r) && (r as usize) < items.len() {
            items.remove(r as usize);
        }
    }
    let changed = cx.changed;
    let text = doc.write();
    check(&text, edited)?;
    Ok(Patched {
        text,
        changed,
        added,
        deleted,
        notes,
    })
}

/// What a board holds, in a form that does not depend on ids: one line per object the writer handles. The pads
/// of footprints are compared apart ([`pads_differ`]): a rotation is computed in floating point on both sides.
fn picture(b: &Board) -> Vec<String> {
    let mut v = Vec::new();
    for c in b.components().iter() {
        v.push(format!(
            "footprint {} {} {},{} {:.4} {}",
            c.designator,
            c.comment,
            nm(c.position.x),
            nm(c.position.y),
            c.rotation.rem_euclid(360.0),
            if c.side == Side::Top { "top" } else { "bottom" }
        ));
    }
    for t in b.tracks().iter().filter(|t| t.component.is_none()) {
        let key = |p: Point| (nm(p.x), nm(p.y));
        let (p, q) = if key(t.start) <= key(t.end) {
            (t.start, t.end)
        } else {
            (t.end, t.start)
        };
        v.push(format!(
            "track {:?} {},{} {},{} {} {}",
            t.layer,
            nm(p.x),
            nm(p.y),
            nm(q.x),
            nm(q.y),
            nm(t.width),
            net_name(b, t.net)
        ));
    }
    for x in b.vias().iter() {
        v.push(format!(
            "via {},{} {} {} {}-{} {}",
            nm(x.position.x),
            nm(x.position.y),
            nm(x.diameter),
            nm(x.hole),
            x.from,
            x.to,
            net_name(b, x.net)
        ));
    }
    for a in b.arcs().iter().filter(|a| a.component.is_none()) {
        // centre and radius come from three points in floating point: compared by [`near`] in `check`
        v.push(format!(
            "arc {:?} {} {}",
            a.layer,
            a.width,
            net_name(b, a.net)
        ));
    }
    // free texts and arcs are compared apart ([`near_differ`]): their points pass through floating point
    let solid = |layer: Layer, c: &tr_model::Contour| {
        let r = c.bbox();
        format!(
            "solid {:?} {} {},{} {},{}",
            layer,
            c.len(),
            nm(r.min.x),
            nm(r.min.y),
            nm(r.max.x),
            nm(r.max.y)
        )
    };
    for g in b.regions().iter().filter(|g| g.component.is_none()) {
        v.push(solid(g.layer, &g.shape.outer));
    }
    for f in b.fills().iter().filter(|f| f.component.is_none()) {
        v.push(solid(f.layer, &f.contour()));
    }
    for z in b.polygons().iter() {
        let r = z.outline.bbox();
        // ("clearance from the rules" is 0 in the file)
        v.push(format!(
            "zone {:?} {} {} {},{} {},{} {:?} priority {} clearance {}",
            z.layer,
            net_name(b, z.net),
            z.outline.len(),
            nm(r.min.x),
            nm(r.min.y),
            nm(r.max.x),
            nm(r.max.y),
            z.name,
            z.settings.priority,
            nm(z.settings.clearance.unwrap_or(0))
        ));
    }
    for k in b.keepouts().iter() {
        let tr_model::KeepoutGeom::Area(s) = &k.geom else {
            continue;
        };
        let ring = |c: &tr_model::Contour| -> Vec<(Coord, Coord, bool)> {
            let v = c.vertices.iter();
            v.map(|v| (nm(v.p.x), nm(v.p.y), v.arc.is_some())).collect()
        };
        let holes: Vec<_> = s.holes.iter().map(ring).collect();
        v.push(format!(
            "rule area {:?} {:?} {:?} {holes:?}",
            k.layers,
            k.restrict,
            ring(&s.outer)
        ));
    }
    v.sort();
    v
}

/// Two coordinates that differ by rounding only (under one nanometre plus the rounding of a rotation).
fn near(a: Coord, b: Coord) -> bool {
    (a - b).abs() <= 105
}

/// Does the pad look the same after half a turn about its own point: plain round / rectangular / rounded copper
/// centred on the point on every layer, and a hole (if any) centred too.
fn half_turn_same(p: &tr_model::Pad) -> bool {
    let plain = |s: &tr_model::PadShape| {
        matches!(
            s,
            tr_model::PadShape::Simple {
                kind: tr_model::PadShapeKind::Round
                    | tr_model::PadShapeKind::Rect
                    | tr_model::PadShapeKind::RoundedRect { .. },
                offset,
                ..
            } if *offset == Point::ORIGIN
        )
    };
    let copper = match &p.stack {
        tr_model::PadStack::Smd { shape, .. } => plain(shape),
        tr_model::PadStack::Through {
            top,
            mid,
            bottom,
            per_layer,
            ..
        } => plain(top) && plain(mid) && plain(bottom) && per_layer.values().all(plain),
    };
    copper && p.hole.as_ref().is_none_or(|h| h.offset == Point::ORIGIN)
}

/// The first pad that is not where the edited board has it, if any. Pads in file order per footprint; with
/// `any_order` the pads of one name are taken by place instead – another program's re-save sorts the pads of a
/// footprint, so two pads without a name (holes) may have changed places in the list (MEASURED: the re-save of
/// release 10.0).
fn pads_differ(want: &Board, got: &Board, any_order: bool) -> Option<String> {
    if want.components().len() != got.components().len() {
        return Some("another number of footprints".into());
    }
    // by name, then by place: another program's re-save may list the footprints in another order
    let sorted = |b: &'_ Board| -> Vec<tr_model::Component> {
        let mut v: Vec<tr_model::Component> = b.components().iter().cloned().collect();
        v.sort_by(|x, y| {
            (&x.designator, nm(x.position.x), nm(x.position.y)).cmp(&(
                &y.designator,
                nm(y.position.x),
                nm(y.position.y),
            ))
        });
        v
    };
    for (a, b) in sorted(want).iter().zip(sorted(got).iter()) {
        let (mut pa, mut pb): (Vec<_>, Vec<_>) =
            (want.pads_of(a.id).collect(), got.pads_of(b.id).collect());
        if any_order {
            // (stable: pads of one name at one place keep their file order)
            let key = |p: &&tr_model::Pad| (p.name.clone(), nm(p.position.x), nm(p.position.y));
            pa.sort_by_key(key);
            pb.sort_by_key(key);
        }
        if a.designator != b.designator || pa.len() != pb.len() {
            return Some(format!("footprint {} / {}", a.designator, b.designator));
        }
        for (p, q) in pa.iter().zip(&pb) {
            let same = p.name == q.name
                && near(p.position.x, q.position.x)
                && near(p.position.y, q.position.y)
                && net_name(want, p.net) == net_name(got, q.net)
                && {
                    let turn = (p.rotation - q.rotation)
                        .rem_euclid(360.0)
                        .min((q.rotation - p.rotation).rem_euclid(360.0));
                    // half a turn is no difference for a pad that looks the same after it (the editor's flip and
                    // the file spell the turn of a pad on the back side half a turn apart)
                    turn < 1e-6 || ((turn - 180.0).abs() < 1e-6 && half_turn_same(p))
                };
            if !same {
                return Some(format!(
                    "pad {}.{}: ({}, {}) {}° against ({}, {}) {}°",
                    a.designator,
                    p.name,
                    p.position.x,
                    p.position.y,
                    p.rotation,
                    q.position.x,
                    q.position.y,
                    q.rotation
                ));
            }
        }
    }
    None
}

/// Free arcs and free texts of the two boards, matched by their points within rounding (a list of one board may
/// lie anywhere in the other's order: a new graphic arc is written in front of the track arcs). An arc is its
/// three points – a shallow arc's centre moves far when one point is rounded to the file's nanometre; a text is
/// its point (the anchor's offset is computed in floating point on both sides). `Some` = the first object of
/// `want` that `got` does not show.
fn near_differ(want: &Board, got: &Board) -> Option<String> {
    type Item = (String, [Coord; 6]);
    let items = |b: &Board| -> Vec<Item> {
        let mut v: Vec<Item> = Vec::new();
        for a in b.arcs().iter().filter(|a| a.component.is_none()) {
            let (s, m, e) = arc_points(a);
            // start and end may be stored either way round: only what does not depend on the order
            v.push((
                format!("arc {:?} {} {}", a.layer, nm(a.width), net_name(b, a.net)),
                [
                    m.x,
                    m.y,
                    s.x + e.x,
                    s.y + e.y,
                    (s.x - e.x).abs(),
                    (s.y - e.y).abs(),
                ],
            ));
        }
        for t in b.texts().iter().filter(|t| t.component.is_none()) {
            v.push((
                format!(
                    "text {:?} {:?} {} {} {}",
                    t.layer,
                    t.text,
                    nm(t.height),
                    (t.rotation.rem_euclid(360.0) * 1e4).round() as i64 % 3_600_000,
                    t.mirrored
                ),
                [t.position.x, t.position.y, 0, 0, 0, 0],
            ));
        }
        v
    };
    let (w, g) = (items(want), items(got));
    if w.len() != g.len() {
        return Some(format!("{} arcs and texts against {}", w.len(), g.len()));
    }
    let mut by_key: HashMap<&str, Vec<(Coord, usize)>> = HashMap::new();
    for (k, (key, vals)) in g.iter().enumerate() {
        by_key.entry(key.as_str()).or_default().push((vals[0], k));
    }
    for v in by_key.values_mut() {
        v.sort_unstable();
    }
    const TOL: Coord = 2 * 105;
    let mut used = vec![false; g.len()];
    for (key, vals) in &w {
        let hit = by_key.get(key.as_str()).and_then(|bucket| {
            let from = bucket.partition_point(|(x, _)| *x < vals[0] - TOL);
            bucket[from..]
                .iter()
                .take_while(|(x, _)| *x <= vals[0] + TOL)
                .map(|(_, k)| *k)
                .find(|k| !used[*k] && g[*k].1.iter().zip(vals).all(|(a, b)| (a - b).abs() <= TOL))
        });
        match hit {
            Some(k) => used[k] = true,
            None => return Some(format!("{key} at ({}, {})", vals[0], vals[1])),
        }
    }
    None
}

/// Does the board file `text` show `board` – the comparison [`patch`] makes before it hands a text out, for a
/// caller that has another program's rewrite of a saved file (the black-box bench: the other program's own
/// re-save of what this writer wrote must still be the edited board). The other program draws its teardrop zones
/// again whenever it saves: those are left out here. `Err` = what differs.
pub fn shows(text: &str, board: &Board) -> Result<(), Vec<String>> {
    compare(text, board, true)
}

/// The written text, read again, must show the edited board.
fn check(text: &str, edited: &Board) -> Result<(), Vec<String>> {
    compare(text, edited, false)
}

fn compare(text: &str, edited: &Board, theirs: bool) -> Result<(), Vec<String>> {
    let again = read_pcb_bytes(edited.name(), text.as_bytes().to_vec()).map_err(|e| {
        vec![format!(
            "the patched file does not read back: {e} (nothing written)"
        )]
    })?;
    if let Some(what) =
        pads_differ(edited, &again.board, theirs).or_else(|| near_differ(edited, &again.board))
    {
        return Err(vec![format!(
            "the patched file does not show the edited board (nothing written) – {what}"
        )]);
    }
    let (mut want, mut got) = (picture(edited), picture(&again.board));
    if theirs {
        // (the other program's teardrop zones: named `$teardrop_…` in its older files, unnamed in the newest; their
        // priorities start at 30000 – OBSERVED in the shipped boards of 9.0 and 10.0)
        let own = |l: &String| {
            let teardrop = l.contains("\"$teardrop_")
                || l.split(" priority ")
                    .nth(1)
                    .and_then(|x| x.split(' ').next())
                    .and_then(|x| x.parse::<u32>().ok())
                    .is_some_and(|p| p >= 30_000);
            !(l.starts_with("zone ") && teardrop)
        };
        want.retain(own);
        got.retain(own);
    }
    if want != got {
        // what one side holds more often than the other (two equal lines are two objects)
        let only = |a: &[String], b: &[String]| {
            let mut n: HashMap<&String, i64> = HashMap::new();
            for x in b {
                *n.entry(x).or_default() += 1;
            }
            let mut out: Vec<&String> = Vec::new();
            for x in a {
                let c = n.entry(x).or_default();
                *c -= 1;
                if *c < 0 && out.len() < 3 {
                    out.push(x);
                }
            }
            out.into_iter().cloned().collect::<Vec<_>>().join("; ")
        };
        return Err(vec![format!(
            "the patched file does not show the edited board (nothing written) – edited only: {} – file only: {}",
            only(&want, &got),
            only(&got, &want)
        )]);
    }
    Ok(())
}
