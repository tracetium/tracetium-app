//! Automatic place of a component's designator and comment strings on a board (Q-137): a number from 1 to 9 on the
//! string says where it stands around the component (`NAMEAUTOPOSITION` / `COMMENTAUTOPOSITION` of a PcbDoc, 0 or
//! missing = placed by hand).
//!
//! Measured in the reference tool 26.10.1 (2026-12-25, stroke font, over 1100 strings). The place is worked out anew
//! when the component is rotated or flipped, not when it is moved, takes another footprint or its string gets other
//! words. The gap of 20 mil lies between the outline of the component and the outline of the string, which has the
//! whole stroke width around its axes:
//! - a level string stands above (1, 4, 7) or below (3, 6, 9) by the left edge, centred or by the right edge, an
//!   upright one stands in the corners beside the component by the upper (1, 7) or lower edge (3, 9);
//! - 2 left and 8 right, centred in height; 5 in the middle of the component;
//! - on the bottom side left and right change places;
//! - two visible strings at the same place make room for each other ([`make_room`]);
//! - the position of a string is a whole mil, and it is rounded again when the string makes room.
//!
//! The angle of a visible string goes to the nearest quarter turn and does not follow the component. A hidden string
//! stays where it is altogether when the component is rotated. A flip mirrors both; the visible one is then placed by
//! the rule of the side the component comes from.
use crate::board::BoardBuilder;
use crate::ids::{ComponentId, TextId};
use crate::pcb::{Font, Pad, PadShape, PadShapeKind, PadStack, Text, TextRole};
use crate::units::{file_len, norm_deg, Angle, Coord, Point, Rect, UNITS_PER_MIL};
use crate::{Board, Layer, Side};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Gap between the outline of the component and the outline of the string.
const GAP: Coord = 20 * UNITS_PER_MIL;
/// Height of a digit of the stroke font in text heights.
const DIGIT: f64 = 0.999677;
/// Letters that reach below the line, by a third of a digit.
const DESCENDERS: [char; 5] = ['g', 'j', 'p', 'q', 'y'];
/// Farther out a coordinate is damage; the string stays where it is.
const FAR: Coord = 1 << 50;

/// Where a string stands in one direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Along {
    Low,
    Middle,
    High,
}

/// The number of an automatic place, 1 to 9.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AutoPlace(u8);

impl AutoPlace {
    /// `None` for 0 (placed by hand) and for a number the file format does not know.
    pub fn from_code(n: i64) -> Option<AutoPlace> {
        u8::try_from(n)
            .ok()
            .filter(|n| (1..=9).contains(n))
            .map(AutoPlace)
    }

    /// All places, in the order of their numbers.
    pub fn all() -> impl Iterator<Item = AutoPlace> {
        (1..=9).map(AutoPlace)
    }

    /// The name the reference tool documents for the place.
    pub fn name(self) -> &'static str {
        match self.0 {
            1 => "Left-Above",
            2 => "Left-Center",
            3 => "Left-Below",
            4 => "Center-Above",
            5 => "Center",
            6 => "Center-Below",
            7 => "Right-Above",
            8 => "Right-Center",
            _ => "Right-Below",
        }
    }

    /// The number in the file.
    pub fn code(self) -> u8 {
        self.0
    }

    /// Across and up, on a board seen from the top.
    fn place(self, side: Side) -> (Along, Along) {
        let across = match ((self.0 - 1) / 3, side) {
            (1, _) => Along::Middle,
            (0, Side::Top) | (2, Side::Bottom) => Along::Low,
            _ => Along::High,
        };
        let up = match (self.0 - 1) % 3 {
            0 => Along::High,
            1 => Along::Middle,
            _ => Along::Low,
        };
        (across, up)
    }
}

/// A character of the default stroke font: its step to the next character and the width of its strokes, in sixths of
/// the digit height (all printable ASCII characters measured). `None` for a character that was not measured.
fn glyph(c: char) -> Option<(u32, u32)> {
    Some(match c {
        '!' => (2, 0),
        '|' => (3, 0),
        '\'' => (4, 1),
        '.' | ':' | ';' => (5, 1),
        '(' | ')' | '1' | 'I' | '[' | ']' | 'f' | 'i' | 'l' | 't' => (5, 2),
        '>' => (5, 3),
        ',' | '`' | 'j' => (6, 2),
        '<' | 'k' | 'r' | '{' | '}' => (6, 3),
        '%' => (7, 5),
        '"' => (8, 5),
        ' '..='~' => (6, 4),
        _ => return None,
    })
}

/// Box of a string with its stroke width and the border of an inverted one, from its position, before it is mirrored
/// and turned. `None` when its size in the reference tool is not known: another font than the stroke font, several
/// lines, a character that was not measured.
fn text_box(t: &Text) -> Option<Rect> {
    if t.font != Font::Stroke || t.text.is_empty() || t.height.max(t.stroke_width) > FAR {
        return None;
    }
    let (mut width, mut at) = (0, 0u32);
    for c in t.text.chars() {
        let (step, strokes) = glyph(c)?;
        width = width.max(at.saturating_add(strokes));
        at = at.saturating_add(step);
    }
    let sixth = DIGIT * t.height as f64 / 6.0;
    let sixths = |n: f64| (n * sixth).round() as Coord;
    let below = if t.text.contains(DESCENDERS) {
        2.0
    } else {
        0.0
    };
    let axes = Rect::new(
        Point::new(0, sixths(-below)),
        Point::new(sixths(f64::from(width)), sixths(6.0)),
    );
    let (across, up) = t.inverted.unwrap_or((0, 0));
    let border = |v: Coord| t.stroke_width.max(0) + v.clamp(0, FAR);
    let border = Point::new(border(across), border(up));
    Some(Rect::new(axes.min - border, axes.max + border))
}

/// Upright box around `r` (relative to a point) after it is turned by `deg`.
fn turned(r: Rect, deg: Angle) -> Rect {
    let mut out = Rect::EMPTY;
    for p in [
        r.min,
        Point::new(r.max.x, r.min.y),
        r.max,
        Point::new(r.min.x, r.max.y),
    ] {
        out.include(p.rotated(Point::ORIGIN, deg));
    }
    out
}

/// Upright box of pad shape `s` around the pad centre, grown by `mask`.
fn shape_box(s: &PadShape, deg: Angle, mask: Coord) -> Rect {
    let (kind, x, y, offset) = match s {
        PadShape::Custom { shape } => {
            return shape.outer.rotated(Point::ORIGIN, deg).bbox().inflate(mask);
        }
        PadShape::Simple {
            kind,
            size_x,
            size_y,
            offset,
        } => (*kind, *size_x, *size_y, *offset),
    };
    let short = x.min(y).max(0);
    // the round corners keep their extent in every direction; a cut corner counts as a square one
    let round = match kind {
        PadShapeKind::Round => short / 2,
        PadShapeKind::RoundedRect { radius_pct } => {
            short / 2 * Coord::from(radius_pct.min(100)) / 100
        }
        PadShapeKind::Rect | PadShapeKind::Octagon | PadShapeKind::Chamfered { .. } => 0,
    };
    // the mask opening of a square corner is square
    let (core, round) = match round {
        0 => (mask, 0),
        _ => (-round, round + mask),
    };
    let half = Point::new((x / 2 + core).max(0), (y / 2 + core).max(0));
    let core = Rect::new(offset - half, offset + half);
    turned(core, deg).inflate(round)
}

/// Upright box of a pad with its solder mask openings.
fn pad_box(b: &Board, p: &Pad) -> Rect {
    let mask = |side| b.mask_expansion_on(p, side).unwrap_or(0).clamp(0, FAR);
    let shape = |s: &PadShape, m| shape_box(s, p.rotation, m);
    let r = match &p.stack {
        PadStack::Smd { layer, shape: s } => {
            let side = if *layer == Layer::Copper(0) {
                Side::Top
            } else {
                Side::Bottom
            };
            shape(s, mask(side))
        }
        PadStack::Through {
            top,
            mid,
            bottom,
            per_layer,
            ..
        } => per_layer.values().chain([mid]).map(|s| shape(s, 0)).fold(
            shape(top, mask(Side::Top)).union(shape(bottom, mask(Side::Bottom))),
            Rect::union,
        ),
    };
    Rect {
        min: p.position + r.min,
        max: p.position + r.max,
    }
}

/// Upright box of a track of width `w` with square ends (measured on turned silkscreen lines).
fn line_box(from: Point, to: Point, w: Coord) -> Rect {
    let d = to - from;
    let len = (d.x as f64).hypot(d.y as f64);
    let (c, s) = if len > 0.0 {
        (d.x as f64 / len, d.y as f64 / len)
    } else {
        (1.0, 0.0)
    };
    let grow = (w.max(0) as f64 / 2.0 * (c.abs() + s.abs())).round() as Coord;
    Rect::new(from, to).inflate(grow)
}

/// Outlines the automatic places of the components `of` are measured from, in one pass over the board: their pads with
/// the mask, what they have on the silkscreen and on mechanical layers, and their 3D bodies. A component without any
/// of them is not listed.
fn outlines(b: &Board, of: &BTreeSet<ComponentId>) -> BTreeMap<ComponentId, Rect> {
    let drawn = |l: Layer| matches!(l, Layer::Overlay(_) | Layer::Mechanical(_));
    let mut out: BTreeMap<ComponentId, Rect> = BTreeMap::new();
    let mut add = |c: Option<ComponentId>, bbox: &dyn Fn() -> Rect| {
        if let Some(c) = c.filter(|c| of.contains(c)) {
            let r = out.entry(c).or_insert(Rect::EMPTY);
            *r = r.union(bbox());
        }
    };
    for p in b.pads().iter() {
        add(p.component, &|| pad_box(b, p));
    }
    macro_rules! drawings {
        ($($store:ident: $bbox:expr),*) => {$(
            for o in b.$store().iter().filter(|o| drawn(o.layer)) {
                add(o.component, &|| $bbox(o));
            }
        )*};
    }
    drawings!(
        tracks: |o: &crate::Track| line_box(o.start, o.end, o.width),
        arcs: |o: &crate::Arc| o.bbox(),
        fills: |o: &crate::Fill| o.contour().bbox(),
        regions: |o: &crate::Region| o.shape.bbox()
    );
    for o in b.bodies().iter() {
        add(o.component, &|| o.outline.bbox());
    }
    let near = |v: Coord| (-FAR..=FAR).contains(&v);
    out.retain(|_, r| !r.is_empty() && [r.min.x, r.min.y, r.max.x, r.max.y].into_iter().all(near));
    out
}

/// [`outlines`] of one component.
fn outline(b: &Board, c: ComponentId) -> Option<Rect> {
    outlines(b, &BTreeSet::from([c])).remove(&c)
}

/// The nearest whole mil, a half goes to the even one (measured).
fn whole_mil(v: Coord) -> Coord {
    let (down, rest) = (v.div_euclid(UNITS_PER_MIL), v.rem_euclid(UNITS_PER_MIL));
    let up = match (2 * rest).cmp(&UNITS_PER_MIL) {
        std::cmp::Ordering::Less => 0,
        std::cmp::Ordering::Equal => down.rem_euclid(2),
        std::cmp::Ordering::Greater => 1,
    };
    (down + up) * UNITS_PER_MIL
}

/// A visible string on its way to its automatic place.
struct Placed {
    id: TextId,
    role: TextRole,
    place: AutoPlace,
    /// Outline of the string from its position.
    size: Rect,
    angle: Angle,
    upright: bool,
    at: Point,
}

impl Placed {
    /// `t` at its place as if it were alone. `None` when its size is not known.
    fn alone(t: &Text, outline: Rect, side: Side) -> Option<Placed> {
        let (_, place) = t.auto_place_of_component()?;
        let mut size = text_box(t)?;
        if t.mirrored {
            size = Rect::new(
                Point::new(-size.max.x, size.min.y),
                Point::new(-size.min.x, size.max.y),
            );
        }
        let angle = norm_deg((t.rotation / 90.0).round_ties_even() * 90.0);
        let size = turned(size, angle);
        let upright = angle % 180.0 != 0.0;
        let (across, up) = place.place(side);
        let beside = up == Along::Middle || (upright && across != Along::Middle);
        // lower edge of the string in one direction: outside the component or along its edge
        let edge = |a: Along, outside: bool, (lo, hi): (Coord, Coord), len: Coord| match a {
            Along::Middle => (lo + hi - len).div_euclid(2),
            Along::Low if outside => lo - GAP - len,
            Along::High if outside => hi + GAP,
            Along::Low => lo,
            Along::High => hi - len,
        };
        let x = edge(across, beside, (outline.min.x, outline.max.x), size.width());
        let y = edge(up, !beside, (outline.min.y, outline.max.y), size.height());
        Some(Placed {
            id: t.id,
            role: t.role,
            place,
            size,
            angle,
            upright,
            at: Point::new(whole_mil(x - size.min.x), whole_mil(y - size.min.y)),
        })
    }
}

/// The designator `d` and the comment `c` at the same place, a gap between them. Two level strings: the designator
/// above; two upright ones: the designator left of the comment on the board, on both sides; one of each: the upright
/// one next to the component at 2 and 8, the level one at 4 and 6, at 5 the upright one above. In the middle of the
/// component the gap is centred. In the corners a level and an upright string do not meet.
fn make_room(d: &mut Placed, c: &mut Placed, side: Side) {
    let (across, up) = d.place.place(side);
    let mixed = d.upright != c.upright;
    // the string farther along the axis, the other one, the axis
    let (high, low, along_x) = match (mixed, d.upright) {
        (false, false) => (d, c, false),
        (false, true) => (c, d, true),
        (true, _) => {
            let along_x = up == Along::Middle && across != Along::Middle;
            if across != Along::Middle && !along_x {
                return;
            }
            let (upright, level) = if d.upright { (d, c) } else { (c, d) };
            // next to the component: the upright one beside it, the level one above and below it
            let upright_high = match (along_x, across, up) {
                (true, Along::High, _) => false,
                (true, ..) => true,
                (_, _, Along::Low) => false,
                _ => true,
            };
            if upright_high {
                (upright, level, along_x)
            } else {
                (level, upright, along_x)
            }
        }
    };
    let length = |p: &Placed| {
        if along_x {
            p.size.width()
        } else {
            p.size.height()
        }
    };
    let (up_by, down_by) = match if along_x { across } else { up } {
        Along::High => (length(low) + GAP, 0),
        Along::Low => (0, length(high) + GAP),
        Along::Middle => ((length(high) + GAP) / 2, (length(low) + GAP) / 2),
    };
    for (p, by) in [(high, up_by), (low, -down_by)] {
        let v = if along_x { &mut p.at.x } else { &mut p.at.y };
        *v = whole_mil(*v + by);
    }
}

/// The visible ones of the strings of one component with an automatic place, at their places.
fn visible(texts: &[&Text], outline: Rect, side: Side) -> Vec<Placed> {
    let shown = texts.iter().filter(|t| !t.hidden);
    let mut placed: Vec<Placed> = shown
        .filter_map(|t| Placed::alone(t, outline, side))
        .collect();
    placed.sort_by_key(|p| p.role != TextRole::Designator);
    if let [d, c] = &mut placed[..] {
        if d.place == c.place && d.role != c.role {
            make_room(d, c, side);
        }
    }
    placed
}

impl Text {
    /// The automatic place of a designator or comment string; `None` when it was placed by hand.
    pub fn auto_place_of_component(&self) -> Option<(ComponentId, AutoPlace)> {
        self.component
            .filter(|_| self.is_component_string())
            .zip(self.auto_place)
    }
}

impl Board {
    /// One of the strings of component `c` has an automatic place.
    pub fn has_auto_texts(&self, c: ComponentId) -> bool {
        self.texts()
            .iter()
            .any(|t| t.auto_place_of_component().is_some_and(|(o, _)| o == c))
    }

    /// Why the designator or comment string of `c` cannot be given an automatic place; `None` = it can.
    pub fn auto_place_refused(&self, c: ComponentId, role: TextRole) -> Option<&'static str> {
        self.auto_places_refused(&[c], role).remove(&c)
    }

    /// The components of `comps` whose designator or comment string cannot be given an automatic place, each with the
    /// reason. One pass over the board, whatever the number of components.
    pub fn auto_places_refused(
        &self,
        comps: &[ComponentId],
        role: TextRole,
    ) -> BTreeMap<ComponentId, &'static str> {
        let of: BTreeSet<ComponentId> = comps.iter().copied().collect();
        let outlines = outlines(self, &of);
        // is the size of every string of the component known?
        let mut known: BTreeMap<ComponentId, bool> = BTreeMap::new();
        for (c, t) in self.strings_of(&of, role) {
            *known.entry(c).or_insert(true) &= text_box(t).is_some();
        }
        let why = |c: &ComponentId| match known.get(c) {
            None => Some("The component has no such string."),
            Some(false) => {
                Some("An automatic place needs a string of one line in the stroke font.")
            }
            Some(true) if outlines.contains_key(c) => None,
            _ => Some("The component has no pads, silkscreen or body the string could stand by."),
        };
        of.iter().filter_map(|c| Some((*c, why(c)?))).collect()
    }

    /// The designator or comment strings of the components `of`, special strings left out, in one pass.
    pub fn strings_of<'a>(
        &'a self,
        of: &'a BTreeSet<ComponentId>,
        role: TextRole,
    ) -> impl Iterator<Item = (ComponentId, &'a Text)> + 'a {
        let own = move |t: &&Text| t.role == role && t.is_component_string();
        let texts = self.texts().iter().filter(own);
        texts.filter_map(move |t| Some((t.component.filter(|c| of.contains(c))?, t)))
    }

    /// The designator or comment strings of `c`, special strings left out.
    pub fn component_strings(
        &self,
        c: ComponentId,
        role: TextRole,
    ) -> impl Iterator<Item = &Text> + '_ {
        let of =
            move |t: &&Text| t.component == Some(c) && t.role == role && t.is_component_string();
        self.texts().iter().filter(of)
    }

    fn auto_texts(&self, c: ComponentId) -> Vec<Text> {
        let of_c = |t: &&Text| t.auto_place_of_component().is_some_and(|(o, _)| o == c);
        self.texts().iter().filter(of_c).cloned().collect()
    }
}

impl BoardBuilder {
    /// [`BoardBuilder::rotate_component`] as a command of the user: strings with an automatic place take their place
    /// around the turned component, hidden ones stay.
    pub fn turn_component(&mut self, c: ComponentId, center: Point, deg: Angle) -> bool {
        let before = self.board().auto_texts(c);
        if before.is_empty() {
            return self.rotate_component(c, center, deg);
        }
        let has_outline = outline(self.board(), c).is_some();
        if !self.rotate_component(c, center, deg) {
            return false;
        }
        for old in &before {
            // one whose place is not known goes with the component like a string placed by hand
            if !old.hidden && !(has_outline && text_box(old).is_some()) {
                continue;
            }
            if let Some(t) = self.text_mut(old.id) {
                (t.position, t.rotation) = (old.position, old.rotation);
            }
        }
        self.place_visible(c, None);
        true
    }

    /// [`BoardBuilder::flip_component`] as a command of the user: visible strings with an automatic place are placed
    /// anew, by the rule of the side the component leaves (measured; the next rotation places them by the new side).
    pub fn turn_over_component(&mut self, c: ComponentId, axis_x: Coord) -> bool {
        let from = self.board().component(c).map(|x| x.side);
        if !self.flip_component(c, axis_x) {
            return false;
        }
        self.place_visible(c, from);
        true
    }

    /// [`BoardBuilder::set_text_places`] of one component.
    pub fn set_text_place(
        &mut self,
        c: ComponentId,
        role: TextRole,
        place: Option<AutoPlace>,
    ) -> bool {
        self.set_text_places(&[c], role, place)
    }

    /// Gives the designator or comment strings of `comps` an automatic place and puts them there, or leaves them where
    /// they are and placed by hand (`None`). `false` = nothing changed; a component of
    /// [`Board::auto_places_refused`] stays as it is. A hidden string is placed as if it were alone, so that it stands
    /// right when it is shown. The reference tool leaves it where it was, also after it is shown (measured); its file
    /// holds the position either way.
    pub fn set_text_places(
        &mut self,
        comps: &[ComponentId],
        role: TextRole,
        place: Option<AutoPlace>,
    ) -> bool {
        let b = self.board();
        let mut of: BTreeSet<ComponentId> = comps.iter().copied().collect();
        if place.is_some() {
            let refused = b.auto_places_refused(comps, role);
            of.retain(|c| !refused.contains_key(c));
        }
        let own = b.strings_of(&of, role);
        let own = own.filter(|(_, t)| t.auto_place != place);
        let own: Vec<(ComponentId, TextId)> = own.map(|(c, t)| (c, t.id)).collect();
        for (_, id) in &own {
            if let Some(t) = self.text_mut(*id) {
                t.auto_place = place;
            }
        }
        if place.is_some() {
            let changed: BTreeSet<ComponentId> = own.iter().map(|(c, _)| *c).collect();
            let b = self.board();
            let outlines = outlines(b, &changed);
            let hidden = own.iter().filter_map(|(c, id)| {
                let t = b.texts().get(*id).filter(|t| t.hidden)?;
                Placed::alone(t, *outlines.get(c)?, b.component(*c)?.side)
            });
            let mut placed: Vec<Placed> = hidden.collect();
            let mut texts: BTreeMap<ComponentId, Vec<&Text>> = BTreeMap::new();
            for t in b.texts().iter() {
                if let Some((c, _)) = t.auto_place_of_component() {
                    if changed.contains(&c) {
                        texts.entry(c).or_default().push(t);
                    }
                }
            }
            for (c, texts) in texts {
                if let Some((comp, outline)) = b.component(c).zip(outlines.get(&c)) {
                    placed.extend(visible(&texts, *outline, comp.side));
                }
            }
            self.put(placed);
        }
        !own.is_empty()
    }

    /// The visible strings of `c` with an automatic place go there. `side`: other than the side of the component. A
    /// string or component without a known size stays.
    fn place_visible(&mut self, c: ComponentId, side: Option<Side>) {
        let b = self.board();
        let texts = b.auto_texts(c);
        if texts.is_empty() {
            return;
        }
        let Some((comp, outline)) = b.component(c).zip(outline(b, c)) else {
            return;
        };
        let texts: Vec<&Text> = texts.iter().collect();
        self.put(visible(&texts, outline, side.unwrap_or(comp.side)));
    }

    fn put(&mut self, placed: Vec<Placed>) {
        for p in placed {
            if let Some(t) = self.text_mut(p.id) {
                t.position = Point::new(file_len(p.at.x), file_len(p.at.y));
                t.rotation = p.angle;
            }
        }
    }
}
