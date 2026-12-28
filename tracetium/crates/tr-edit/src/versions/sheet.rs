//! Two versions of a schematic sheet ([`sheets`]).
//!
//! The properties kept with an object are compared too, so a key that Tracetium does not interpret is still seen.
//! They have to be in step with the typed fields: give this module sheets as a file stores them (the caller reads the
//! edited sheet back from its written form). Not compared: the bytes of embedded pictures.

use super::{apart, moved, sorted, Change, Detail, Difference, ObjRef};
use crate::autotext::placed_by_hand;
use crate::turning::{turn_objects, Turn};
use std::collections::{BTreeMap, HashMap, HashSet};
use tr_model::sch::{SchId, SchKind, SchObject, Sheet};
use tr_model::units::{norm_deg, to_mil, to_refeda};
use tr_model::Point;

/// Properties that say nothing of their own: record bookkeeping, and values the typed fields below already hold.
const COVERED: &[&str] = &[
    "RECORD",
    "OwnerIndex",
    "IndexInSheet",
    "OwnerIndexAdditionalList",
    "UniqueID",
    "Location.X",
    "Location.Y",
    "Corner.X",
    "Corner.Y",
    "XSize",
    "YSize",
    "DistanceFromTop",
    "LocationCount",
    "Orientation",
    "IsMirrored",
    "Color",
    "AreaColor",
    "LineWidth",
    "FontID",
    "Justification",
    "Alignment",
    "IsHidden",
    "ShowName",
    "ReadOnlyState",
    "PinConglomerate",
    "PinLength",
    "Electrical",
    "Radius",
    "SecondaryRadius",
    "Width",
    "Height",
    "StartAngle",
    "EndAngle",
    "Text",
    "Name",
    "LibReference",
    "Side",
    "Style",
    "PartCount",
    "CurrentPartId",
    "DisplayMode",
    "IsSolid",
    "OwnerPartId",
    "OwnerPartDisplayMode",
];

/// `X12`, `Y3`: a vertex, held by the typed vertices.
fn is_vertex(key: &str) -> bool {
    key.strip_prefix(['X', 'x', 'Y', 'y'])
        .is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit()))
}

/// The key when it says something the typed fields do not.
fn own_key<'a>(o: &SchObject, key: &'a str) -> Option<&'a str> {
    let base = key.strip_suffix("_Frac").unwrap_or(key);
    let base = base.strip_prefix("%UTF8%").unwrap_or(base);
    let covered = COVERED.iter().any(|c| c.eq_ignore_ascii_case(base))
        || is_vertex(base)
        // a pin's designator is its typed text; the key means something else in no other record
        || (o.kind == SchKind::Pin && base.eq_ignore_ascii_case("Designator"));
    (!covered).then_some(key)
}

/// The kind in words.
fn kind_name(o: &SchObject) -> String {
    let known = match o.kind {
        SchKind::PowerPort if o.is_off_sheet_connector() => "Off Sheet Connector",
        SchKind::PowerPort => "Power Port",
        SchKind::NetLabel => "Net Label",
        SchKind::SheetSymbol => "Sheet Symbol",
        SchKind::SheetEntry => "Sheet Entry",
        SchKind::SheetName => "Sheet Name",
        SchKind::SheetFileName => "Sheet File Name",
        SchKind::Label => "Text",
        SchKind::TextFrame => "Text Frame",
        SchKind::NoErc => "No ERC",
        SchKind::BusEntry => "Bus Entry",
        SchKind::ParameterSet => "Parameter Set",
        SchKind::RoundRect => "Rounded Rectangle",
        SchKind::EllipticalArc => "Elliptical Arc",
        SchKind::CompileMask => "Compile Mask",
        SchKind::Implementation => "Model",
        SchKind::Other(n) => return format!("Object (record {n})"),
        k => return format!("{k:?}"),
    };
    known.to_string()
}

/// A value of one property, and whether it can be shown to a person.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Value {
    Shown(String),
    /// Only equality matters (vertices).
    Opaque(String),
}

type Fields = Vec<(String, Value)>;

/// The points of an object in one order: a line is the same line from its other end, unless its ends look different.
fn path(o: &SchObject) -> Vec<Point> {
    use SchKind as K;
    let mut v = match o.kind {
        // drawn from the location to the corner
        K::BusEntry | K::Line => std::iter::once(o.location).chain(o.corner).collect(),
        _ => o.points.clone(),
    };
    let line = matches!(
        o.kind,
        K::Wire | K::Bus | K::BusEntry | K::Line | K::Polyline | K::Bezier
    );
    let pointed = ["StartLineShape", "EndLineShape"]
        .iter()
        .any(|k| o.props.get(k).is_some_and(|v| !matches!(v, "" | "0")));
    let key = |p: &Point| near(*p);
    if line && !pointed && v.iter().rev().map(key).lt(v.iter().map(key)) {
        v.reverse();
    }
    v
}

/// The place an object is moved by: the first point of its line, else its location.
fn anchor(o: &SchObject) -> Point {
    path(o).first().copied().unwrap_or(o.location)
}

/// Is the corner the other end of a line, not of a box?
fn ends_at_corner(o: &SchObject) -> bool {
    matches!(o.kind, SchKind::BusEntry | SchKind::Line)
}

/// A child whose stored location means nothing (its place follows from the owner).
fn placeless(o: &SchObject) -> bool {
    o.kind.is_non_graphical() || o.kind == SchKind::SheetEntry
}

fn near(p: Point) -> (i64, i64) {
    (to_refeda(p.x), to_refeda(p.y))
}

fn lens(c: i64) -> String {
    format!("{:.1} mil", to_mil(c))
}

fn colour(c: u32) -> String {
    let [r, g, b, _] = c.to_le_bytes();
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// Does the object show a text in the sheet font `font_id`?
fn has_font(o: &SchObject) -> bool {
    o.props.get("FontID").is_some()
}

/// Everything about one object except where it is. `free_text` = without how a text stands that is placed
/// automatically.
fn fields(sheet: &Sheet, o: &SchObject, free_text: bool) -> Fields {
    let mut v: Fields = Vec::new();
    let mut add = |k: &str, s: String| v.push((k.to_string(), Value::Shown(s)));
    let yes = |b: bool| if b { "yes" } else { "no" }.to_string();
    match o.kind {
        SchKind::Pin => {
            add("designator", o.text.clone());
            add("name", o.name.clone());
            add("length", lens(o.pin_length));
            add(
                "electrical type",
                o.electrical.map(|e| format!("{e:?}")).unwrap_or_default(),
            );
            add("name shown", yes(o.show_name));
            add("designator shown", yes(o.show_designator));
        }
        SchKind::Component => {
            add("symbol", o.name.clone());
            add("part", o.current_part.to_string());
            add("number of parts", o.part_count.to_string());
            add("display mode", o.display_mode.to_string());
        }
        SchKind::Parameter => {
            add("value", o.text.clone());
            add("parameter name", o.name.clone());
            add("name shown", yes(o.param_name_shown));
        }
        _ => {
            add("text", o.text.clone());
            add("name", o.name.clone());
        }
    }
    add("hidden", yes(o.hidden));
    add(
        "locked",
        match (o.locked, o.half_lock) {
            (true, _) => "yes".into(),
            (false, Some(h)) => format!("{h:?}"),
            (false, None) => "no".into(),
        },
    );
    add("colour", colour(o.color));
    add("fill colour", colour(o.area_color));
    add("filled", yes(o.solid));
    add("line width", o.line_width.to_string());
    if has_font(o) {
        let f = sheet.font(o.font_id);
        add(
            "font",
            f.map(|f| {
                let mut s = format!("{} {}", f.name, f.size);
                for (on, word) in [
                    (f.bold, " bold"),
                    (f.italic, " italic"),
                    (f.underline, " underlined"),
                ] {
                    if on {
                        s.push_str(word);
                    }
                }
                s
            })
            .unwrap_or_default(),
        );
    }
    match o.kind {
        SchKind::SheetEntry => {
            add("side", o.style.to_string());
            add("distance from top", lens(o.radius));
        }
        SchKind::Port => {
            add("width", lens(o.radius));
            add("height", lens(o.radius2));
            add("style", o.style.to_string());
        }
        _ => {
            add("style", o.style.to_string());
            add("radius", lens(o.radius));
            add("second radius", lens(o.radius2));
        }
    }
    if o.owner.is_some() {
        add("part of the component", o.owner_part.to_string());
        add("mode of the component", o.owner_display_mode.to_string());
    }
    if !free_text {
        add("orientation", format!("{}°", i32::from(o.orientation) * 90));
        add("mirrored", yes(o.mirrored));
        add("justification", o.justification.to_string());
        add("start angle", format!("{:.3}°", o.start_angle));
        add("end angle", format!("{:.3}°", o.end_angle));
        let a = anchor(o);
        let shape: Vec<_> = o
            .corner
            .filter(|_| !ends_at_corner(o))
            .into_iter()
            .chain(path(o))
            .map(|p| near(apart(p, a)))
            .collect();
        v.push(("shape".into(), Value::Opaque(format!("{shape:?}"))));
    }
    let mut own: Vec<(&str, &str)> = o
        .props
        .0
        .iter()
        .filter_map(|(k, val)| own_key(o, k).map(|k| (k, val.as_str())))
        .collect();
    own.sort_unstable();
    v.extend(
        own.into_iter()
            .map(|(k, val)| (k.to_string(), Value::Shown(val.to_string()))),
    );
    v
}

/// The fields that differ. A key one side does not have reads as empty there.
fn differing(a: &Fields, b: &Fields) -> Vec<Detail> {
    let shown = |v: Option<&Value>| match v {
        Some(Value::Shown(s)) => s.clone(),
        _ => String::new(),
    };
    let mut out = Vec::new();
    let find = |f: &Fields, k: &str| f.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    for (k, va) in a {
        let vb = find(b, k);
        if vb.as_ref() == Some(va) {
            continue;
        }
        out.push(match va {
            Value::Opaque(_) => Detail::said(format!("{k} changed")),
            Value::Shown(_) => Detail::of(k.clone(), shown(Some(va)), shown(vb.as_ref())),
        });
    }
    for (k, vb) in b {
        if find(a, k).is_none() {
            out.push(Detail::of(k.clone(), "", shown(Some(vb))));
        }
    }
    // an empty value and a missing key are the same to a reader
    out.retain(|d| !(d.old.is_empty() && d.new.is_empty() && !d.what.ends_with(" changed")));
    out
}

/// A top-level object with everything it owns, in record order.
struct Unit<'a> {
    root: &'a SchObject,
    parts: Vec<&'a SchObject>,
}

fn units(sheet: &Sheet) -> Vec<Unit<'_>> {
    let mut children: HashMap<SchId, Vec<&SchObject>> = HashMap::new();
    for o in sheet.live() {
        if let Some(w) = o.owner {
            children.entry(w).or_default().push(o);
        }
    }
    let is_root = |o: &SchObject| {
        o.kind != SchKind::Sheet
            && match o.owner {
                // what the sheet record itself owns stands on its own, and so does an object whose owner is gone
                Some(w) => sheet.get(w).is_none_or(|w| w.kind == SchKind::Sheet),
                None => true,
            }
    };
    let mut seen: HashSet<SchId> = HashSet::new();
    let mut out = Vec::new();
    // Objects that own each other (a damaged file) have no top: the first one of the circle takes its place, so
    // that they are compared too. They come last, when everything with a real owner was reached.
    let circles = sheet.live().filter(|o| o.kind != SchKind::Sheet);
    for root in sheet.live().filter(|o| is_root(o)).chain(circles) {
        if !seen.insert(root.id) {
            continue;
        }
        let mut parts = Vec::new();
        let mut open = vec![root.id];
        while let Some(w) = open.pop() {
            for c in children.get(&w).into_iter().flatten() {
                // a damaged file can make objects own each other
                if seen.insert(c.id) {
                    parts.push(*c);
                    open.push(c.id);
                }
            }
        }
        parts.sort_by_key(|c| c.id);
        out.push(Unit { root, parts });
    }
    out
}

impl Unit<'_> {
    fn child_text(&self, k: SchKind) -> Option<&str> {
        self.parts
            .iter()
            .find(|c| c.kind == k)
            .map(|c| c.text.as_str())
    }
    fn name(&self) -> String {
        let o = self.root;
        let s = match o.kind {
            SchKind::Component => self
                .child_text(SchKind::Designator)
                .filter(|t| !t.is_empty())
                .unwrap_or(&o.name),
            SchKind::SheetSymbol => self.child_text(SchKind::SheetName).unwrap_or(""),
            SchKind::Port | SchKind::Parameter | SchKind::ParameterSet if !o.name.is_empty() => {
                &o.name
            }
            _ => &o.text,
        };
        let line = s.lines().next().unwrap_or("").trim();
        if line.chars().count() > 40 {
            format!("{}…", line.chars().take(40).collect::<String>())
        } else {
            line.to_string()
        }
    }
    /// The whole content including the place: equal text = the same object.
    fn exact(&self, sheet: &Sheet) -> String {
        let one = |o: &SchObject| {
            let place = (!placeless(o)).then(|| near(anchor(o)));
            format!("{:?}{place:?}{:?}", o.kind, fields(sheet, o, false))
        };
        let mut s = one(self.root);
        for c in &self.parts {
            s.push_str(&one(c));
        }
        s
    }
    fn difference(&self, change: Change) -> Difference {
        let r = Some(ObjRef::Sheet(self.root.id));
        Difference {
            change,
            kind: kind_name(self.root),
            name: self.name(),
            details: Vec::new(),
            old: r.filter(|_| change == Change::Removed),
            new: r.filter(|_| change == Change::Added),
            at: Some(anchor(self.root)),
        }
    }
}

/// How a part of a unit is named in a detail: "pin 3", "Comment", "footprint".
fn part_name(o: &SchObject) -> String {
    match o.kind {
        SchKind::Pin => format!("pin {}", o.text),
        SchKind::Parameter => o.name.clone(),
        SchKind::Designator => "designator".into(),
        SchKind::SheetEntry => format!("entry {}", o.name),
        SchKind::Implementation => "model".into(),
        _ => kind_name(o).to_lowercase(),
    }
}

/// What the parts of two units are paired by: a second `key` tells pins, parameters and entries apart by name.
fn part_key(o: &SchObject) -> (u32, String) {
    let name = match o.kind {
        SchKind::Pin => o.text.clone(),
        SchKind::Parameter => o.name.to_ascii_lowercase(),
        SchKind::SheetEntry => o.name.clone(),
        _ => String::new(),
    };
    (o.kind.record(), name)
}

/// The parts that only the user sees as a drawing: many differences in them are told as one.
fn is_drawing(o: &SchObject) -> bool {
    !o.kind.is_non_graphical()
        && !matches!(
            o.kind,
            SchKind::Pin
                | SchKind::Parameter
                | SchKind::Designator
                | SchKind::SheetEntry
                | SchKind::SheetName
                | SchKind::SheetFileName
        )
}

/// The place of `p` from `from`, held where turning it cannot overflow.
fn beside(p: Point, from: Point) -> Point {
    let d = apart(p, from);
    let hold = |v: i64| v.clamp(-i64::MAX / 4, i64::MAX / 4);
    Point::new(hold(d.x), hold(d.y))
}

/// The parts of a unit with their places counted from the anchor of its root, which comes first.
fn from_anchor(u: &Unit) -> Vec<SchObject> {
    let from = anchor(u.root);
    let of = |o: &&SchObject| {
        let mut o = SchObject::clone(o);
        o.location = beside(o.location, from);
        o.corner = o.corner.map(|p| beside(p, from));
        o.points.iter_mut().for_each(|p| *p = beside(*p, from));
        o
    };
    std::iter::once(&u.root).chain(&u.parts).map(of).collect()
}

/// The parts of the old unit as they are when it is turned and mirrored like the new one, with their places from the
/// anchor. Two ways lead to a mirrored part, and a text can stand differently after each; none: no turn leads there.
fn turned_parts(sheet: &Sheet, a: &Unit, b: &Unit) -> Vec<Vec<SchObject>> {
    let old = from_anchor(a);
    let mut out = Vec::new();
    for mirror in [None, Some(Turn::MirrorX), Some(Turn::MirrorY)] {
        for quarters in 0..4 {
            let turn = |v: &mut [SchObject]| {
                for t in mirror.into_iter().chain([Turn::Quarters(quarters)]) {
                    turn_objects(v, &sheet.fonts, Point::ORIGIN, t);
                }
            };
            let mut root = [old[0].clone()];
            turn(&mut root);
            let new = b.root;
            if (root[0].orientation, root[0].mirrored) == (new.orientation, new.mirrored) {
                let mut v = old.clone();
                turn(&mut v);
                out.push(v.split_off(1));
            }
        }
    }
    out
}

/// A box is the same box from any of its corners, and a full circle the same circle from any angle.
fn plain_form(o: &mut SchObject) {
    if let (Some(c), false) = (o.corner, ends_at_corner(o)) {
        let p = o.location;
        o.location = Point::new(p.x.min(c.x), p.y.min(c.y));
        o.corner = Some(Point::new(p.x.max(c.x), p.y.max(c.y)));
    }
    let sweep = o.end_angle - o.start_angle;
    (o.start_angle, o.end_angle) = if sweep != 0.0 && norm_deg(sweep) == 0.0 {
        (0.0, 360.0)
    } else {
        (norm_deg(o.start_angle), norm_deg(o.end_angle))
    };
}

fn compare_units(sa: &Sheet, a: &Unit, sb: &Sheet, b: &Unit) -> Vec<Detail> {
    let (ra, rb) = (a.root, b.root);
    let mut out = Vec::new();
    let turned = ra.orientation != rb.orientation || ra.mirrored != rb.mirrored;
    let own = differing(&fields(sa, ra, false), &fields(sb, rb, false));
    // the first vertex was dragged: the vertices after it moved against it, the wire did not move as a whole
    let reshaped = own.iter().any(|d| d.what == "shape changed") && !path(ra).is_empty();
    if near(anchor(ra)) != near(anchor(rb)) && !reshaped {
        out.push(moved(anchor(ra), anchor(rb)));
    }
    out.extend(own);

    // a turned part is compared as it looks turned
    let mut now = from_anchor(b).split_off(1);
    let mut was = match turned {
        true => turned_parts(sa, a, b),
        false => Vec::new(),
    };
    if was.is_empty() {
        was.push(from_anchor(a).split_off(1));
    } else {
        was.iter_mut()
            .flatten()
            .chain(&mut now)
            .for_each(plain_form);
    }
    let ways = was
        .iter()
        .map(|was| part_details(sa, was, sb, &now, turned));
    out.extend(ways.min_by_key(Vec::len).unwrap_or_default());
    out
}

/// How the parts of a unit differ, their places counted from its anchor.
fn part_details(
    sa: &Sheet,
    pa: &[SchObject],
    sb: &Sheet,
    pb: &[SchObject],
    turned: bool,
) -> Vec<Detail> {
    let mut out = Vec::new();
    // the texts of a turned part that are placed automatically go where they find room (KiCad sheets have no such texts)
    let sheet_format = sa.header.get("HEADER").is_some();
    let auto = |o: &SchObject| {
        turned
            && sheet_format
            && matches!(o.kind, SchKind::Designator | SchKind::Parameter)
            && !placed_by_hand(o)
    };
    let of = |s: &Sheet, o: &SchObject| fields(s, o, auto(o));
    let at_place = |x: &SchObject, y: &SchObject| {
        placeless(x) || (auto(x) && auto(y)) || near(anchor(x)) == near(anchor(y))
    };
    let same = |x: &SchObject, y: &SchObject| of(sa, x) == of(sb, y) && at_place(x, y);
    // the parts of both versions that share a key
    type Parts<'p> = (Vec<&'p SchObject>, Vec<&'p SchObject>);
    let mut left: BTreeMap<(u32, String), Parts> = BTreeMap::new();
    for c in pa {
        left.entry(part_key(c)).or_default().0.push(c);
    }
    for c in pb {
        left.entry(part_key(c)).or_default().1.push(c);
    }
    let mut drawing = false;
    for (va, mut vb) in left.into_values() {
        let mut rest = Vec::new();
        for x in va {
            // the parts nearly always keep their order: the first one behind those that found no partner
            let hit = Some(rest.len())
                .filter(|k| vb.get(*k).is_some_and(|y| same(x, y)))
                .or_else(|| vb.iter().position(|y| same(x, y)));
            match hit {
                Some(k) => drop(vb.remove(k)),
                None => rest.push(x),
            }
        }
        if rest.first().or(vb.first()).is_some_and(|c| is_drawing(c)) {
            drawing = true;
            continue;
        }
        let both = rest.len().min(vb.len());
        for (x, y) in rest.iter().zip(&vb) {
            for mut d in differing(&of(sa, x), &of(sb, y)) {
                let part = part_name(x);
                d.what = match d.what.as_str() {
                    "value" | "text" => part,
                    w => format!("{part} {w}"),
                };
                out.push(d);
            }
            if !at_place(x, y) {
                out.push(Detail::said(format!("{} moved", part_name(x))));
            }
        }
        for x in &rest[both..] {
            out.push(Detail::said(format!("{} removed", part_name(x))));
        }
        for y in &vb[both..] {
            out.push(Detail::said(format!("{} added", part_name(y))));
        }
    }
    if drawing {
        out.push(Detail::said("drawing changed"));
    }
    out
}

/// Pairs of indices, made from what is left on both sides.
struct Pairing {
    a: Vec<Option<usize>>,
    b_used: Vec<bool>,
}

impl Pairing {
    fn pair(&mut self, i: usize, j: usize) {
        self.a[i] = Some(j);
        self.b_used[j] = true;
    }
    /// Pair what has the same key and is the only one left with it on both sides.
    fn unique<K: std::hash::Hash + Eq>(
        &mut self,
        ka: impl Fn(usize) -> Option<K>,
        kb: impl Fn(usize) -> Option<K>,
    ) {
        let mut m: HashMap<K, (Vec<usize>, Vec<usize>)> = HashMap::new();
        for i in (0..self.a.len()).filter(|i| self.a[*i].is_none()) {
            if let Some(k) = ka(i) {
                m.entry(k).or_default().0.push(i);
            }
        }
        for j in (0..self.b_used.len()).filter(|j| !self.b_used[*j]) {
            if let Some(k) = kb(j) {
                m.entry(k).or_default().1.push(j);
            }
        }
        for (x, y) in m.into_values() {
            if let ([i], [j]) = (&x[..], &y[..]) {
                self.pair(*i, *j);
            }
        }
    }
}

/// The page itself: size, border, grids, title block.
fn page(a: &Sheet, b: &Sheet) -> Option<Difference> {
    let of = |s: &Sheet| -> Fields {
        let mut v: Fields = vec![(
            "size".into(),
            Value::Shown(format!(
                "{:.0} × {:.0} mil",
                to_mil(s.width),
                to_mil(s.height)
            )),
        )];
        v.push(("page colour".into(), Value::Shown(colour(s.area_color))));
        v.push((
            "border".into(),
            Value::Shown(if s.border { "yes" } else { "no" }.into()),
        ));
        // the font table is compared through the texts that use it; its numbers alone say nothing
        let font = |k: &str| {
            let k = k.to_ascii_lowercase();
            [
                "fontname",
                "size",
                "bold",
                "italic",
                "underline",
                "rotation",
                "strikeout",
            ]
            .iter()
            .any(|p| {
                k.strip_prefix(p)
                    .is_some_and(|r| !r.is_empty() && r.bytes().all(|c| c.is_ascii_digit()))
            }) || k == "fontidcount"
        };
        if let Some(o) = s.objects.first().filter(|o| o.kind == SchKind::Sheet) {
            let mut own: Vec<(String, Value)> = o
                .props
                .0
                .iter()
                .filter(|(k, _)| own_key(o, k).is_some() && !font(k))
                .map(|(k, val)| (k.clone(), Value::Shown(val.clone())))
                .collect();
            own.sort_by(|x, y| x.0.cmp(&y.0));
            v.extend(own);
        }
        v
    };
    let details = differing(&of(a), &of(b));
    (!details.is_empty()).then(|| Difference {
        change: Change::Changed,
        kind: "Page".into(),
        name: String::new(),
        details,
        old: None,
        new: None,
        at: None,
    })
}

/// The objects of the second list (`Sheet::additional`): same content or not.
fn additional(a: &Sheet, b: &Sheet, out: &mut Vec<Difference>) {
    let key = |s: &Sheet, o: &SchObject| {
        format!("{:?}{:?}{:?}", o.kind, near(anchor(o)), fields(s, o, false))
    };
    let mut left: HashMap<String, Vec<usize>> = HashMap::new();
    for (j, o) in b.additional.iter().enumerate().rev() {
        left.entry(key(b, o)).or_default().push(j);
    }
    let mut push = |o: &SchObject, i: usize, change: Change| {
        let r = Some(ObjRef::Additional(i));
        out.push(Difference {
            change,
            kind: kind_name(o),
            name: o.text.clone(),
            details: Vec::new(),
            old: r.filter(|_| change == Change::Removed),
            new: r.filter(|_| change == Change::Added),
            at: Some(anchor(o)),
        });
    };
    for (i, o) in a.additional.iter().enumerate() {
        if left.get_mut(&key(a, o)).and_then(Vec::pop).is_none() {
            push(o, i, Change::Removed);
        }
    }
    let mut rest: Vec<usize> = left.into_values().flatten().collect();
    rest.sort_unstable();
    for j in rest {
        push(&b.additional[j], j, Change::Added);
    }
}

/// Compare the version `a` (old) of a sheet with the version `b` (new).
pub fn sheets(a: &Sheet, b: &Sheet) -> Vec<Difference> {
    let (ua, ub) = (units(a), units(b));
    let mut p = Pairing {
        a: vec![None; ua.len()],
        b_used: vec![false; ub.len()],
    };
    let exact_a: Vec<String> = ua.iter().map(|u| u.exact(a)).collect();
    let exact_b: Vec<String> = ub.iter().map(|u| u.exact(b)).collect();

    // 1. the same stored id, then the same content at the same place (an id can be missing or doubled)
    let uid = |u: &Unit| {
        let id = u.root.props.get("UniqueID").filter(|s| !s.is_empty())?;
        Some((u.root.kind, id.to_string()))
    };
    p.unique(|i| uid(&ua[i]), |j| uid(&ub[j]));
    let mut same: HashMap<&str, Vec<usize>> = HashMap::new();
    for j in (0..ub.len()).rev().filter(|j| !p.b_used[*j]) {
        same.entry(&exact_b[j]).or_default().push(j);
    }
    for (i, exact) in exact_a.iter().enumerate() {
        if p.a[i].is_none() {
            if let Some(j) = same.get_mut(exact.as_str()).and_then(Vec::pop) {
                p.pair(i, j);
            }
        }
    }
    // 2. the same kind at the same place, with the same name when several stand there
    let at = |u: &Unit| (u.root.kind, near(anchor(u.root)));
    p.unique(
        |i| Some((at(&ua[i]), ua[i].name())),
        |j| Some((at(&ub[j]), ub[j].name())),
    );
    p.unique(|i| Some(at(&ua[i])), |j| Some(at(&ub[j])));
    // 3. the only one left with its name
    let named = |u: &Unit| Some((u.root.kind, u.name())).filter(|(_, n)| !n.is_empty());
    p.unique(|i| named(&ua[i]), |j| named(&ub[j]));
    // 4. a line that kept one of its ends (a wire that follows a moved part)
    let end = |u: &Unit, last: bool| {
        let line = matches!(
            u.root.kind,
            SchKind::Wire | SchKind::Bus | SchKind::BusEntry | SchKind::Polyline
        );
        let pts = &u.root.points;
        let at = if last { pts.last() } else { pts.first() };
        at.filter(|_| line).map(|q| (u.root.kind, near(*q)))
    };
    for (old, new) in [(false, false), (true, true), (false, true), (true, false)] {
        p.unique(|i| end(&ua[i], old), |j| end(&ub[j], new));
    }

    let mut out = Vec::new();
    for (i, u) in ua.iter().enumerate() {
        match p.a[i] {
            None => out.push(u.difference(Change::Removed)),
            Some(j) if exact_a[i] == exact_b[j] => {}
            Some(j) => {
                let details = compare_units(a, u, b, &ub[j]);
                // only the record order differs: the same picture and the same data
                if !details.is_empty() {
                    let mut d = ub[j].difference(Change::Changed);
                    d.name = u.name();
                    d.details = details;
                    d.old = Some(ObjRef::Sheet(u.root.id));
                    d.new = Some(ObjRef::Sheet(ub[j].root.id));
                    out.push(d);
                }
            }
        }
    }
    for (j, u) in ub.iter().enumerate() {
        if !p.b_used[j] {
            out.push(u.difference(Change::Added));
        }
    }
    additional(a, b, &mut out);
    out.extend(page(a, b));
    sorted(out)
}
