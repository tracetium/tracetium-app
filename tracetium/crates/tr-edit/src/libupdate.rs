//! Tools › Update From Libraries (QUEUE Q-492): a placed part against its library component – what differs, and the
//! change that takes the library's side of the differences the user picked.
//!
//! The library component comes in clipboard form (`objects[0]` = the component, owners = indices). It is turned and
//! mirrored like the placed part first, so that a turned part without a real difference has none. The placed part keeps
//! its record: designator, place, turn, mirroring, shown part and unique ID stay; a pin both sides have keeps its
//! record too. Parameters are only added or given the library's value – a parameter the library does not have stays.
//!
//! UNVERIFIED (own choices, not measured in RefEDA): which attributes count as a difference (see [`Shape`],
//! [`pin_changes`], [`Model`]); a Comment of the library that is not set (`*` or empty) is none; fonts are not
//! compared, because the font numbers of a library and of a sheet belong to different tables; places and visibility of
//! parameters are the sheet's.
//!
//! Licence: MIT OR Apache-2.0.

use crate::{connection_points, mirror_object, rotate_object_quarters, translate};
use std::collections::{BTreeMap, BTreeSet};
use tr_model::line_dots::on_segment;
use tr_model::sch::{LineStyle, SchId, SchKind, SchObject, Sheet};
use tr_model::units::{Coord, Point};

/// One kind of difference: what the user takes or leaves as a whole.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum What {
    Graphics,
    Pins,
    Description,
    /// The parameter of this name.
    Parameter(String),
    Footprint,
}

/// A difference between a placed part and its library component.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    pub what: What,
    /// One line: `1 pin changed`, `10k → 22k`.
    pub text: String,
    /// The single changes behind the line.
    pub details: Vec<String>,
    /// Pins that would come off or land on something else.
    pub contacts: Vec<String>,
    /// Taking it replaces a text the sheet has.
    pub replaces_text: bool,
    /// Why it cannot be taken.
    pub blocked: Option<&'static str>,
}

/// The change of a sheet: for [`crate::SheetEditor::change_and_add`]. `added` follows the sheet's objects, so their
/// owners are right only for the sheet the change was made from.
#[derive(Debug, Clone, Default)]
pub struct Change {
    pub changed: Vec<SchObject>,
    pub added: Vec<SchObject>,
    /// Those of `added` that the sheet had before under another ID: they keep their `UniqueID`.
    pub moved: BTreeSet<SchId>,
}

/// Why graphics with a picture are left alone.
const PICTURE: &str =
    "The library symbol holds a picture, which cannot be brought to the sheet yet";
/// Why a parameter is left alone.
const LOCKED: &str = "The value is locked on the sheet";
const DESCRIPTION: &str = "ComponentDescription";

fn is_body(k: SchKind) -> bool {
    use SchKind::*;
    matches!(
        k,
        Label
            | Bezier
            | Polyline
            | Polygon
            | Ellipse
            | Piechart
            | RoundRect
            | EllipticalArc
            | Arc
            | Line
            | Rectangle
            | TextFrame
            | Image
            | Other(3) // an IEEE symbol
    )
}

/// Graphics that can be filled and so hide what was drawn before them.
fn is_closed(k: SchKind) -> bool {
    use SchKind::*;
    matches!(
        k,
        Polygon | Ellipse | Piechart | RoundRect | Rectangle | TextFrame
    )
}

/// The parts a component has (`PartCount` is stored as parts + 1).
fn parts(c: &SchObject) -> i32 {
    c.part_count.saturating_sub(1).max(1)
}

fn modes(c: &SchObject) -> i64 {
    c.props.get_i64("DisplayModeCount").unwrap_or(1).max(1)
}

/// Turn `o` about the origin by `turns`, before or after mirroring it. A line keeps its two ends (the general rule
/// orders them as the corners of a box) and an ellipse turned by 90° has its two radii exchanged.
fn turn(o: &mut SchObject, turns: u8) {
    let ends = (o.kind == SchKind::Line).then_some((o.location, o.corner));
    rotate_object_quarters(o, Point::ORIGIN, turns);
    let r = |p: Point| (0..turns).fold(p, |q, _| Point::new(-q.y, q.x));
    if let Some((a, b)) = ends {
        (o.location, o.corner) = (r(a), b.map(r));
    }
    if turns % 2 == 1 {
        for (a, b) in [
            ("Radius", "SecondaryRadius"),
            ("Radius_Frac", "SecondaryRadius_Frac"),
            ("CornerXRadius", "CornerYRadius"),
            ("CornerXRadius_Frac", "CornerYRadius_Frac"),
        ] {
            if matches!(
                o.kind,
                SchKind::Ellipse | SchKind::EllipticalArc | SchKind::RoundRect
            ) {
                let (x, y) = (
                    o.props.get(a).map(String::from),
                    o.props.get(b).map(String::from),
                );
                for (k, v) in [(a, y), (b, x)] {
                    match v {
                        Some(v) => o.props.set(k, v),
                        None => o.props.remove(k),
                    }
                }
            }
        }
        if matches!(o.kind, SchKind::Ellipse | SchKind::EllipticalArc) {
            std::mem::swap(&mut o.radius, &mut o.radius2);
        }
    }
}

fn mirror(o: &mut SchObject) {
    let ends = (o.kind == SchKind::Line).then_some((o.location, o.corner));
    mirror_object(o, Point::ORIGIN, true);
    let m = |p: Point| Point::new(-p.x, p.y);
    if let Some((a, b)) = ends {
        (o.location, o.corner) = (m(a), b.map(m));
    }
}

/// The library component as it would lie at the placed part's place. A mirrored part is stored flipped after its turn;
/// one mirrored first and turned then in this program has the same two values but lies the other way round when the
/// turn is 90° or 270°, so there the way that more pins and graphics agree with is taken.
fn laid(sheet: &Sheet, part: &SchObject, lib: &[SchObject]) -> Vec<SchObject> {
    let origin = lib.first().map_or(Point::ORIGIN, |c| c.location);
    let lay = |flip_first: bool| -> Vec<SchObject> {
        let mut v = lib.to_vec();
        for o in &mut v {
            translate(o, Point::ORIGIN - origin);
            if part.mirrored && flip_first {
                mirror(o);
            }
            turn(o, part.orientation & 3);
            if part.mirrored && !flip_first {
                mirror(o);
            }
            translate(o, part.location);
        }
        v
    };
    let usual = lay(false);
    if !part.mirrored || part.orientation.is_multiple_of(2) {
        return usual;
    }
    let pins: Vec<PinPlace> = sheet.children(part.id).filter_map(pin_place).collect();
    let body: Vec<Shape> = sheet.children(part.id).filter_map(shape).collect();
    let agree = |v: &[SchObject]| {
        let p = v.iter().filter_map(pin_place).filter(|p| pins.contains(p));
        let b = v.iter().filter_map(shape).filter(|s| body.contains(s));
        (p.count(), b.count())
    };
    let other = lay(true);
    if agree(&other) > agree(&usual) {
        other
    } else {
        usual
    }
}

type PinPlace = (String, i32, i32, Point, u8);

fn pin_place(o: &SchObject) -> Option<PinPlace> {
    (o.kind == SchKind::Pin).then(|| {
        let (part, mode) = (o.owner_part.max(0), o.owner_display_mode);
        (o.text.clone(), part, mode, o.location, o.orientation)
    })
}

/// What a body graphic looks like – equal for two graphics that need no update.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Shape {
    kind: u32,
    part: i32,
    mode: i32,
    /// Ends of a line, corners of a box (lower left, upper right), vertices, a place.
    points: Vec<(Coord, Coord)>,
    radii: [Coord; 2],
    /// Corner radii, scale, symbol number.
    numbers: [i64; 3],
    /// Start and end in thousandths of a degree, (0, 360000) for the full circle.
    angles: (i64, i64),
    colors: [u32; 2],
    solid: bool,
    width: u8,
    line_style: u8,
    text: String,
    turn: (u8, u8),
    hidden: bool,
}

fn shape(o: &SchObject) -> Option<Shape> {
    if !is_body(o.kind) {
        return None;
    }
    let xy = |p: Point| (p.x, p.y);
    let mut points: Vec<_> = std::iter::once(o.location)
        .chain(o.corner)
        .map(xy)
        .collect();
    if o.kind == SchKind::Line {
        points.sort_unstable(); // a line has no direction
    } else if let (a, Some(b)) = (o.location, o.corner) {
        points = vec![(a.x.min(b.x), a.y.min(b.y)), (a.x.max(b.x), a.y.max(b.y))];
    }
    if !o.points.is_empty() {
        points = o.points.iter().copied().map(xy).collect();
    }
    let arc = matches!(
        o.kind,
        SchKind::Arc | SchKind::EllipticalArc | SchKind::Piechart
    );
    let angles = if arc {
        let m = |a: f64| (a.rem_euclid(360.0) * 1000.0).round() as i64 % 360_000;
        match (m(o.start_angle), m(o.end_angle)) {
            (a, b) if a == b => (0, 360_000),
            v => v,
        }
    } else {
        (0, 0)
    };
    let n = |k: &str| o.props.get_i64(k).unwrap_or(0);
    let text = match o.kind {
        SchKind::Image => o.props.get("FileName").unwrap_or("").to_string(),
        _ => o.text.clone(),
    };
    Some(Shape {
        kind: o.kind.record(),
        part: o.owner_part.max(0),
        mode: o.owner_display_mode,
        points,
        radii: [o.radius, o.radius2],
        numbers: [n("CornerXRadius"), n("CornerYRadius"), n("Symbol")],
        angles,
        colors: [o.color, o.area_color],
        solid: o.solid,
        width: o.line_width,
        line_style: match o.line_style() {
            LineStyle::Solid => 0,
            LineStyle::Dashed => 1,
            LineStyle::Dotted => 2,
            LineStyle::DashDot => 3,
        },
        text,
        turn: (o.orientation, o.justification),
        hidden: o.hidden,
    })
}

/// Which pin a pin is: part, display mode, designator.
fn pin_key(o: &SchObject) -> (i32, i32, &str) {
    (o.owner_part.max(0), o.owner_display_mode, o.text.as_str())
}

/// The pins of both sides that belong together: `(placed, library)`. Pins that share a designator pair up with the one
/// at the same place first, then in their order.
fn pair_pins<'a>(
    old: &[&'a SchObject],
    new: &[&'a SchObject],
) -> Vec<(Option<&'a SchObject>, Option<&'a SchObject>)> {
    let mut left: Vec<&SchObject> = new.to_vec();
    let mut out: Vec<(Option<&SchObject>, Option<&SchObject>)> =
        old.iter().map(|o| (Some(*o), None)).collect();
    for same_place in [true, false] {
        for (o, n) in out.iter_mut().filter(|(_, n)| n.is_none()) {
            let Some(o) = *o else { continue };
            let hit = left.iter().position(|x| {
                pin_key(x) == pin_key(o) && (!same_place || pin_place(x) == pin_place(o))
            });
            *n = hit.map(|k| left.remove(k));
        }
    }
    out.extend(left.into_iter().map(|n| (None, Some(n))));
    out
}

fn description(o: &SchObject) -> &str {
    o.props.get("Description").unwrap_or("")
}

/// The attributes in which a placed pin differs from the library's.
fn pin_changes(o: &SchObject, n: &SchObject) -> Vec<String> {
    let mut v = Vec::new();
    if o.location != n.location || o.orientation != n.orientation {
        v.push("place".to_string());
    }
    if o.pin_length != n.pin_length {
        v.push("length".to_string());
    }
    if o.name != n.name {
        v.push(format!("name {} → {}", shown(&o.name), shown(&n.name)));
    }
    if o.electrical != n.electrical {
        v.push("electrical type".to_string());
    }
    if o.hidden != n.hidden {
        v.push(if n.hidden { "hidden" } else { "visible" }.to_string());
    }
    if (o.show_name, o.show_designator) != (n.show_name, n.show_designator) {
        v.push("shown texts".to_string());
    }
    if description(o) != description(n) {
        v.push("description".to_string());
    }
    v
}

fn shown(t: &str) -> &str {
    if t.is_empty() {
        "(empty)"
    } else {
        t
    }
}

fn count(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// `2 pins changed, 1 pin added`.
fn counts(one: &str, n: [usize; 3]) -> Vec<String> {
    let verbs = ["changed", "added", "removed"];
    n.iter()
        .zip(verbs)
        .filter(|(n, _)| **n > 0)
        .map(|(n, verb)| format!("{} {verb}", count(*n, one)))
        .collect()
}

/// What lies at the end of a pin: every object outside the part that connects there.
fn touching(sheet: &Sheet, part: SchId, at: Point) -> BTreeSet<SchId> {
    sheet
        .live()
        .filter(|o| o.owner != Some(part))
        .filter(|o| {
            let line = matches!(o.kind, SchKind::Wire);
            connection_points(sheet, o).contains(&at)
                || (line && o.points.windows(2).any(|w| on_segment(at, w[0], w[1])))
        })
        .map(|o| o.id)
        .collect()
}

/// The shown pins that connect to something else once the library's pins are taken.
fn contact_changes(
    sheet: &Sheet,
    part: &SchObject,
    pairs: &[(Option<&SchObject>, Option<&SchObject>)],
) -> Vec<String> {
    let on_sheet = |o: &SchObject| {
        (o.owner_part <= 0 || o.owner_part == part.current_part.max(1))
            && o.owner_display_mode == part.display_mode
    };
    let at = |o: &Option<&SchObject>| {
        o.filter(|o| on_sheet(o))
            .and_then(|o| Some((o.text.clone(), o.checked_pin_end()?)))
    };
    let mut out = Vec::new();
    for (o, n) in pairs {
        let (was, will) = (at(o), at(n));
        if was.as_ref().map(|w| w.1) == will.as_ref().map(|w| w.1) {
            continue;
        }
        let ids = |x: &Option<(String, Point)>| {
            x.as_ref()
                .map(|(_, p)| touching(sheet, part.id, *p))
                .unwrap_or_default()
        };
        let (before, after) = (ids(&was), ids(&will));
        let pin = was.or(will).map(|w| w.0).unwrap_or_default();
        if before.difference(&after).next().is_some() {
            out.push(format!("Pin {pin} comes off what it is connected to"));
        }
        if after.difference(&before).next().is_some() {
            out.push(format!("Pin {pin} lands on another connection"));
        }
    }
    out
}

/// A footprint model as far as it is compared: name, library, current one, and the pads its pins go to.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Model {
    name: String,
    library: String,
    current: bool,
    map: Vec<(String, Vec<String>)>,
}

/// The footprint models (`Implementation` records of the type PCBLIB) of the component `part` in `objects`.
fn models(objects: &[SchObject], part: SchId) -> Vec<&SchObject> {
    let live = || objects.iter().filter(|o| !o.deleted);
    let lists: Vec<SchId> = live()
        .filter(|o| o.kind == SchKind::ImplementationList && o.owner == Some(part))
        .map(|o| o.id)
        .collect();
    live()
        .filter(|o| {
            let footprint = |t: &str| t.trim().eq_ignore_ascii_case("PCBLIB");
            o.kind == SchKind::Implementation
                && o.owner.is_some_and(|w| w == part || lists.contains(&w))
                && o.props.get("ModelType").is_some_and(footprint)
        })
        .collect()
}

/// An object and everything it owns, owners first (`objects[i].id` need not be `i`).
fn family<'a>(objects: &'a [SchObject], top: &'a SchObject) -> Vec<&'a SchObject> {
    let mut out = vec![top];
    let mut k = 0;
    while let Some(id) = out.get(k).map(|o| o.id) {
        let more = objects.iter().filter(|o| !o.deleted && o.owner == Some(id));
        // a damaged file can name owners in a circle
        let more: Vec<&SchObject> = more.filter(|o| out.iter().all(|x| x.id != o.id)).collect();
        out.extend(more);
        k += 1;
    }
    out
}

fn model(objects: &[SchObject], m: &SchObject) -> Model {
    let text = |k: &str| m.props.get(k).unwrap_or("").trim().to_string();
    let mut map: Vec<(String, Vec<String>)> = family(objects, m)
        .iter()
        .filter(|o| o.kind == SchKind::ImplMap)
        .map(|o| {
            let pin = o.props.get("DesIntf").unwrap_or("").to_string();
            let n = o.props.get_i64("DesImpCount").unwrap_or(0).clamp(0, 10_000);
            let pads = (0..n).filter_map(|i| o.props.get(&format!("DesImp{i}")));
            (pin, pads.map(String::from).collect())
        })
        .collect();
    map.sort();
    Model {
        name: text("ModelName"),
        library: text("ModelDatafileEntity0").to_ascii_lowercase(),
        current: m.props.flag("IsCurrent"),
        map,
    }
}

fn model_list(v: &[Model]) -> String {
    let one = |m: &Model| match (m.current, v.len()) {
        (true, 2..) => format!("{} (current)", m.name),
        _ => m.name.clone(),
    };
    match v {
        [] => "none".into(),
        _ => v.iter().map(one).collect::<Vec<_>>().join(", "),
    }
}

/// The parameters of the library a sheet can take: with a name, the first of each name.
fn library_parameters(lib: &[SchObject]) -> Vec<&SchObject> {
    let mut seen = BTreeSet::new();
    lib.iter()
        .filter(|o| o.kind == SchKind::Parameter && o.owner == Some(SchId(0)))
        .filter(|o| !o.name.trim().is_empty())
        .filter(|o| !(o.name.eq_ignore_ascii_case("Comment") && matches!(o.text.trim(), "" | "*")))
        .filter(|o| seen.insert(o.name.to_lowercase()))
        .collect()
}

fn parameter<'a>(sheet: &'a Sheet, part: SchId, name: &str) -> Option<&'a SchObject> {
    sheet
        .children(part)
        .find(|o| o.kind == SchKind::Parameter && o.name.to_lowercase() == name.to_lowercase())
}

/// The library component in the form everything here works with: the ID of each object is its index.
fn numbered(lib: &[SchObject]) -> Vec<SchObject> {
    let mut v = lib.to_vec();
    for (i, o) in v.iter_mut().enumerate() {
        o.id = SchId(i as u32);
    }
    v
}

/// The placed part and its library component laid over it, or why the two cannot be compared.
fn both<'a>(
    sheet: &'a Sheet,
    part: SchId,
    lib: &[SchObject],
) -> Result<(&'a SchObject, Vec<SchObject>), String> {
    let c = sheet
        .get(part)
        .filter(|o| o.kind == SchKind::Component)
        .ok_or("the part is not on the sheet any more")?;
    let l = lib
        .first()
        .filter(|o| o.kind == SchKind::Component)
        .ok_or("the library component is empty")?;
    if c.current_part > parts(l) {
        return Err(format!(
            "the library component has {}, the sheet shows part {}",
            count(parts(l) as usize, "part"),
            c.current_part
        ));
    }
    if i64::from(c.display_mode) >= modes(l) {
        return Err("the library component does not have the display mode the sheet shows".into());
    }
    Ok((c, laid(sheet, c, &numbered(lib))))
}

/// What differs between the placed part and the library component `lib`. An error says why they cannot be compared.
pub fn compare(sheet: &Sheet, part: SchId, lib: &[SchObject]) -> Result<Vec<Difference>, String> {
    let (c, lib) = both(sheet, part, lib)?;
    let l = &lib[0];
    let mut out = Vec::new();
    let plain = |what: What, text: String| Difference {
        what,
        text,
        details: Vec::new(),
        contacts: Vec::new(),
        replaces_text: false,
        blocked: None,
    };

    // graphics
    let mut old: Vec<Shape> = sheet.children(part).filter_map(shape).collect();
    let mut new: Vec<Shape> = body_of(&lib).filter_map(shape).collect();
    let (all_old, all_new) = (old.len(), new.len());
    old.sort();
    new.sort();
    if old != new || modes(c) != modes(l) {
        let mut rest = new.clone();
        old.retain(|s| match rest.iter().position(|r| r == s) {
            Some(k) => {
                rest.remove(k);
                false
            }
            None => true,
        });
        let changed = old.len().min(rest.len());
        let mut details = counts(
            "object",
            [changed, rest.len() - changed, old.len() - changed],
        );
        if modes(c) != modes(l) {
            details.push(format!("display modes {} → {}", modes(c), modes(l)));
        }
        let picture = body_of(&lib).any(|o| o.kind == SchKind::Image);
        out.push(Difference {
            blocked: picture.then_some(PICTURE),
            details: vec![format!(
                "{} on the sheet, {} in the library",
                count(all_old, "object"),
                count(all_new, "object")
            )],
            ..plain(What::Graphics, details.join(", "))
        });
    }

    // pins
    let old: Vec<&SchObject> = sheet
        .children(part)
        .filter(|o| o.kind == SchKind::Pin)
        .collect();
    let new: Vec<&SchObject> = lib.iter().filter(|o| o.kind == SchKind::Pin).collect();
    let pairs = pair_pins(&old, &new);
    let (mut n, mut details) = ([0; 3], Vec::new());
    for (o, l) in &pairs {
        match (o, l) {
            (Some(o), Some(l)) => {
                let v = pin_changes(o, l);
                if !v.is_empty() {
                    n[0] += 1;
                    details.push(format!("Pin {}: {}", o.text, v.join(", ")));
                }
            }
            (None, Some(l)) => {
                n[1] += 1;
                details.push(format!("Pin {} ({}) added", l.text, shown(&l.name)));
            }
            (Some(o), None) => {
                n[2] += 1;
                details.push(format!("Pin {} ({}) removed", o.text, shown(&o.name)));
            }
            (None, None) => {}
        }
    }
    let mut text = counts("pin", n);
    if parts(c) != parts(l) {
        text.push(format!("parts {} → {}", parts(c), parts(l)));
    }
    if !text.is_empty() {
        out.push(Difference {
            details,
            contacts: contact_changes(sheet, c, &pairs),
            ..plain(What::Pins, text.join(", "))
        });
    }

    // texts
    let was = c.props.get(DESCRIPTION).unwrap_or("");
    let is = l.props.get(DESCRIPTION).unwrap_or("");
    if !is.is_empty() && was != is {
        out.push(Difference {
            replaces_text: !was.is_empty(),
            ..plain(What::Description, format!("{} → {is}", shown(was)))
        });
    }
    for p in library_parameters(&lib) {
        let what = What::Parameter(p.name.clone());
        match parameter(sheet, part, &p.name) {
            None => out.push(plain(what, format!("new, {}", shown(&p.text)))),
            Some(o) if o.text != p.text => out.push(Difference {
                replaces_text: !o.text.is_empty(),
                blocked: o.value_locked().then_some(LOCKED),
                ..plain(what, format!("{} → {}", shown(&o.text), shown(&p.text)))
            }),
            Some(_) => {}
        }
    }

    // footprint
    let list = |objects: &[SchObject], part: SchId| {
        let mut v: Vec<Model> = models(objects, part)
            .into_iter()
            .map(|m| model(objects, m))
            .collect();
        v.sort_by_key(|m| (!m.current, m.clone()));
        v
    };
    let (old, new) = (list(&sheet.objects, part), list(&lib, SchId(0)));
    if old != new {
        let (a, b) = (model_list(&old), model_list(&new));
        let text = if a == b {
            format!("{b}: other library or pin map")
        } else {
            format!("{a} → {b}")
        };
        out.push(plain(What::Footprint, text));
    }
    Ok(out)
}

fn body_of(lib: &[SchObject]) -> impl Iterator<Item = &SchObject> {
    lib.iter()
        .filter(|o| is_body(o.kind) && o.owner == Some(SchId(0)))
}

/// The pins of `part` with a filled shape of the same symbol part and display mode after them.
fn covered_pins<'a>(
    objects: impl DoubleEndedIterator<Item = &'a SchObject>,
    part: SchId,
) -> BTreeSet<SchId> {
    let mut out = BTreeSet::new();
    let mut shapes: Vec<(i32, i32)> = Vec::new();
    for o in objects.rev() {
        if o.deleted || o.owner != Some(part) {
            continue;
        }
        let view = (o.owner_part, o.owner_display_mode);
        // part 0 and below: drawn in every part
        let together = |s: &(i32, i32)| s.1 == view.1 && (s.0 == view.0 || s.0 <= 0 || view.0 <= 0);
        if is_closed(o.kind) {
            shapes.push(view);
        } else if o.kind == SchKind::Pin && shapes.iter().any(together) {
            out.insert(o.id);
        }
    }
    out
}

/// Collects the objects of one change of `sheet`.
struct Making<'a> {
    sheet: &'a Sheet,
    changed: BTreeMap<SchId, SchObject>,
    added: Vec<SchObject>,
    /// See [`Change::moved`].
    moved: BTreeSet<SchId>,
}

impl Making<'_> {
    /// The object as it will be, to change it further.
    fn edit(&mut self, id: SchId) -> Option<&mut SchObject> {
        if let std::collections::btree_map::Entry::Vacant(e) = self.changed.entry(id) {
            e.insert(self.sheet.get(id)?.clone());
        }
        self.changed.get_mut(&id)
    }
    fn delete(&mut self, id: SchId) {
        if let Some(o) = self.edit(id) {
            o.deleted = true;
        }
    }
    /// Add a copy of a library object; returns its ID on the sheet.
    fn add(&mut self, o: &SchObject, owner: SchId) -> SchId {
        let id = SchId((self.sheet.objects.len() + self.added.len()) as u32);
        let mut n = o.clone();
        (n.id, n.owner, n.deleted) = (id, Some(owner), false);
        self.added.push(n);
        id
    }

    fn take(&mut self, c: &SchObject, lib: &[SchObject], what: &What) {
        let (sheet, part) = (self.sheet, c.id);
        let l = &lib[0];
        match what {
            What::Graphics => {
                self.take_body(part, lib);
                if let (true, Some(c)) = (modes(c) != modes(l), self.edit(part)) {
                    c.props.set("DisplayModeCount", modes(l).to_string());
                }
            }
            What::Pins => {
                let is_pin = |o: &&SchObject| o.kind == SchKind::Pin;
                let old: Vec<&SchObject> = sheet.children(part).filter(is_pin).collect();
                let new: Vec<&SchObject> = lib.iter().filter(is_pin).collect();
                for (o, l) in pair_pins(&old, &new) {
                    match (o, l) {
                        (Some(o), Some(l)) if !pin_changes(o, l).is_empty() => {
                            if let Some(o) = self.edit(o.id) {
                                take_pin(o, l);
                            }
                        }
                        (Some(o), None) => self.delete(o.id),
                        (None, Some(l)) => {
                            self.add(l, part);
                        }
                        _ => {}
                    }
                }
                if let (true, Some(c)) = (parts(c) != parts(l), self.edit(part)) {
                    c.part_count = l.part_count;
                    c.props.set("PartCount", l.part_count.to_string());
                }
            }
            What::Description => {
                let text = l.props.get(DESCRIPTION).unwrap_or("").to_string();
                if let Some(c) = self.edit(part) {
                    c.props.set(DESCRIPTION, text);
                }
            }
            What::Parameter(name) => {
                let hit = library_parameters(lib)
                    .into_iter()
                    .find(|p| p.name.to_lowercase() == name.to_lowercase());
                let Some(p) = hit else { return };
                match parameter(sheet, part, name) {
                    Some(o) => {
                        if let Some(o) = self.edit(o.id) {
                            o.text = p.text.clone();
                        }
                    }
                    None => {
                        self.add(p, part);
                    }
                }
            }
            What::Footprint => self.take_footprints(part, lib),
        }
    }

    /// The library's graphics in the records of the old ones, in the order of the library.
    fn take_body(&mut self, part: SchId, lib: &[SchObject]) {
        let sheet = self.sheet;
        let mut old = sheet.children(part).filter(|o| is_body(o.kind));
        for new in body_of(lib) {
            let Some(o) = old.next() else {
                self.add(new, part);
                continue;
            };
            let mut n = new.clone();
            (n.id, n.owner, n.deleted) = (o.id, Some(part), false);
            match o.props.get("UniqueID") {
                Some(u) => n.props.set("UniqueID", u.to_string()),
                None => n.props.remove("UniqueID"),
            }
            self.changed.insert(o.id, n);
        }
        for o in old {
            self.delete(o.id);
        }
    }

    /// The sheet draws in record order, so a filled shape that comes after a pin covers its name. When the update put
    /// one there, the graphics and pins of the part share their records out again: the graphics first, then the pins
    /// with what they own. A pin that had one after it before keeps its place, as in a library drawn that way.
    fn pins_after_body(&mut self, part: SchId) {
        let now = (self.sheet.objects.iter())
            .map(|o| self.changed.get(&o.id).unwrap_or(o))
            .chain(&self.added);
        let before = covered_pins(self.sheet.objects.iter(), part);
        if covered_pins(now.clone(), part).is_subset(&before) {
            return;
        }
        let now: Vec<SchObject> = now.filter(|o| !o.deleted).cloned().collect();
        let children = |of: fn(SchKind) -> bool| {
            (now.iter()).filter(move |o| o.owner == Some(part) && of(o.kind))
        };
        let (body, pins) = (children(is_body), children(|k| k == SchKind::Pin));
        let order: Vec<&SchObject> = body.chain(pins).flat_map(|o| family(&now, o)).collect();
        let mut places: Vec<SchId> = order.iter().map(|o| o.id).collect();
        places.sort_unstable();
        let place: BTreeMap<SchId, SchId> = order.iter().map(|o| o.id).zip(places).collect();
        let first_added = self.sheet.objects.len();
        for o in order {
            let mut n = o.clone();
            n.id = place[&o.id];
            n.owner = o.owner.map(|w| place.get(&w).copied().unwrap_or(w));
            match (n.id.0 as usize).checked_sub(first_added) {
                Some(i) => {
                    if (o.id.0 as usize) < first_added {
                        self.moved.insert(n.id);
                    }
                    self.added[i] = n;
                }
                None => {
                    self.changed.insert(n.id, n);
                }
            }
        }
    }

    /// The library's footprint models in place of the placed part's; models of another type stay.
    fn take_footprints(&mut self, part: SchId, lib: &[SchObject]) {
        let sheet = self.sheet;
        for m in models(&sheet.objects, part) {
            for o in family(&sheet.objects, m) {
                self.delete(o.id);
            }
        }
        let new = models(lib, SchId(0));
        if new.is_empty() {
            return;
        }
        let is_list = |o: &&SchObject| o.kind == SchKind::ImplementationList;
        let list = match sheet.children(part).find(is_list) {
            Some(o) => o.id,
            None => match lib.iter().find(is_list) {
                Some(l) => self.add(l, part),
                None => part,
            },
        };
        for m in new {
            let mut ids: BTreeMap<SchId, SchId> = BTreeMap::new();
            for o in family(lib, m) {
                let owner = o.owner.and_then(|w| ids.get(&w).copied()).unwrap_or(list);
                ids.insert(o.id, self.add(o, owner));
            }
        }
    }
}

/// Give a placed pin what the library's pin has; its record keeps everything else.
fn take_pin(o: &mut SchObject, l: &SchObject) {
    (o.location, o.orientation) = (l.location, l.orientation);
    o.pin_length = l.pin_length;
    o.name = l.name.clone();
    o.electrical = l.electrical;
    o.hidden = l.hidden;
    (o.show_name, o.show_designator) = (l.show_name, l.show_designator);
    match description(l) {
        "" => o.props.remove("Description"),
        t => o.props.set("Description", t),
    }
}

/// The change that takes the picked differences of several parts of one sheet: `(part, library component, picked)`.
/// What cannot be taken (blocked, or gone since the comparison) is left out.
pub fn take(sheet: &Sheet, picked: &[(SchId, &[SchObject], Vec<What>)]) -> Change {
    let mut m = Making {
        sheet,
        changed: BTreeMap::new(),
        added: Vec::new(),
        moved: BTreeSet::new(),
    };
    for (part, lib, what) in picked {
        let Ok(differences) = compare(sheet, *part, lib) else {
            continue;
        };
        let Ok((c, lib)) = both(sheet, *part, lib) else {
            continue;
        };
        let mut body = false;
        for d in differences {
            if d.blocked.is_none() && what.contains(&d.what) {
                m.take(c, &lib, &d.what);
                body |= d.what == What::Graphics;
            }
        }
        if body {
            m.pins_after_body(*part);
        }
    }
    Change {
        changed: m.changed.into_values().collect(),
        added: m.added,
        moved: m.moved,
    }
}
