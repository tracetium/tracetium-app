//! Paste Array (QUEUE Q-506): several copies of the board clipboard in one undo step, in a line (count, step X and Y)
//! or on a circle (centre, angle between the copies, each copy turned with the circle or not), with the numbers of the
//! designators and of the free pads counting on from copy to copy.
//!
//! Every copy is placed from the original, never from the copy before it, so nothing adds up: copy `k` stands at
//! exactly
//! `k` steps, on a circle at `k` times the angle, on the length grid of the file.
//!
//! As the reference tool does (measured in 26.10.1): the first copy is not turned, designators count on from the
//! original at the given step and skip taken ones. OUR choice, different there: pad numbers of any number of copied
//! pads move on by whole steps until none of them is taken by another free pad.
use crate::board::{paste_into, BoardClip, BoardEditor, PasteOptions};
use std::collections::HashSet;
use tr_model::units::{file_len, norm_deg, Angle, Point};
use tr_model::{Board, BoardBuilder, HoleKind, ObjKind, ObjectId, Pad, PadShape, PadStack};

/// Where the copies stand.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spread {
    /// Each copy one step further than the one before.
    Line { step: Point },
    /// The first copy where it is placed, the others around `center`, `step_deg` apart (counter-clockwise).
    Circle {
        center: Point,
        step_deg: Angle,
        /// Turn each copy with the circle; off = every copy keeps the direction of the original.
        turn: bool,
    },
}

/// What to paste how many times.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PasteArray {
    pub count: u32,
    pub spread: Spread,
    /// The designators of the copies count on by this much (0 is read as 1).
    pub designator_step: u32,
    /// The names of free pads count on by this much; 0 = every copy keeps the names.
    pub pad_step: u32,
}

/// The result of [`BoardEditor::paste_array`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pasted {
    pub objects: Vec<ObjectId>,
    /// Indices of the new dimensions in `Board::dimensions`.
    pub dimensions: Vec<usize>,
    /// Dimensions left out of the turned copies: the record of a dimension can be moved, not turned.
    pub dimensions_left_out: usize,
}

/// A name in front of its trailing number, and the number. `None` = no number, or one too long to count with.
fn numbered(name: &str) -> Option<(&str, u64)> {
    let digits = name
        .bytes()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .count();
    let (stem, number) = name.split_at(name.len() - digits);
    Some((stem, number.parse().ok()?))
}

/// `name` counted on by `by`; a name without a number stays.
fn counted_on(name: &str, by: u64) -> String {
    match numbered(name) {
        Some((stem, n)) if by > 0 => format!("{stem}{}", n.saturating_add(by)),
        _ => name.to_string(),
    }
}

/// The next designator after `d`, `step` further each time, that is not in `taken`.
fn free_designator(d: &str, step: u64, taken: &HashSet<String>) -> String {
    let (stem, mut n) = numbered(d).unwrap_or((d, 0));
    loop {
        n = n.saturating_add(step);
        let name = format!("{stem}{n}");
        if n == u64::MAX || !taken.contains(&name) {
            return name;
        }
    }
}

impl PasteArray {
    /// Where the reference point of copy `k` stands and how far the copy is turned, the first one being at `first`.
    pub fn place(&self, first: Point, k: u32) -> (Point, Angle) {
        let times = i64::from(k);
        match self.spread {
            Spread::Line { step } => {
                let at = |a: i64, step: i64| a.saturating_add(file_len(step).saturating_mul(times));
                (Point::new(at(first.x, step.x), at(first.y, step.y)), 0.0)
            }
            Spread::Circle {
                center,
                step_deg,
                turn,
            } => {
                let deg = f64::from(k) * step_deg;
                let p = on_grid(first.rotated(center, deg));
                (p, if turn { stored_deg(deg) } else { 0.0 })
            }
        }
    }

    /// How many steps the pad names of the first copy are counted on: the fewest that leave no copy with a name of
    /// another free pad of `board`. A pad cut out of a footprint gives its own number back to the first copy.
    fn first_pad_step(&self, board: &Board, clip: &BoardClip) -> u64 {
        let step = u64::from(self.pad_step);
        let taken: HashSet<&str> = board
            .pads()
            .iter()
            .filter(|p| p.component.is_none())
            .map(|p| p.name.as_str())
            .collect();
        let names: Vec<&str> = clip
            .pads
            .iter()
            .map(|(p, _)| p.name.as_str())
            .filter(|n| numbered(n).is_some())
            .collect();
        if step == 0 || names.is_empty() {
            return 0;
        }
        let clash = |m: u64| {
            (0..u64::from(self.count)).any(|k| {
                names
                    .iter()
                    .any(|n| taken.contains(counted_on(n, (m + k) * step).as_str()))
            })
        };
        // a taken name stands in the way of one start per pad and copy
        let most = (taken.len() * names.len()) as u64 * u64::from(self.count);
        (0..=most).find(|m| !clash(*m)).unwrap_or(0)
    }

    /// The clipboard as each copy pastes it: designators and pad names counted on. With `keep_designators` every copy
    /// keeps the copied ones.
    fn copies(&self, board: &Board, clip: &BoardClip, keep_designators: bool) -> Vec<BoardClip> {
        let pad_start = self.first_pad_step(board, clip);
        let mut taken: HashSet<String> = board
            .components()
            .iter()
            .map(|c| c.designator.clone())
            .collect();
        (0..u64::from(self.count))
            .map(|k| {
                let mut copy = clip.clone();
                for (p, _) in &mut copy.pads {
                    p.name = counted_on(&p.name, (pad_start + k) * u64::from(self.pad_step));
                }
                for c in &mut copy.components {
                    if keep_designators {
                        continue;
                    }
                    let step = u64::from(self.designator_step.max(1));
                    let new = free_designator(&c.comp.designator, step, &taken);
                    taken.insert(new.clone());
                    for t in &mut c.parts.texts {
                        if t.role == tr_model::TextRole::Designator && t.text == c.comp.designator {
                            t.text.clone_from(&new);
                        }
                    }
                    c.comp.designator = new;
                }
                copy
            })
            .collect()
    }

    /// The names the copies get on `board`, copy by copy: (designators, names of free pads).
    pub fn names(
        &self,
        board: &Board,
        clip: &BoardClip,
        keep_designators: bool,
    ) -> Vec<(Vec<String>, Vec<String>)> {
        let of = |c: BoardClip| {
            let parts = c.components.into_iter().map(|x| x.comp.designator);
            (
                parts.collect(),
                c.pads.into_iter().map(|p| p.0.name).collect(),
            )
        };
        self.copies(board, clip, keep_designators)
            .into_iter()
            .map(of)
            .collect()
    }
}

impl BoardEditor {
    /// Edit › Paste Special › Paste Array: the clipboard pasted `array.count` times as ONE undo step, the reference
    /// point of the first copy at `first`. `opts` and `shift_record` as in [`BoardEditor::paste_special`]; `then` runs
    /// on the new objects inside the same step.
    #[allow(clippy::too_many_arguments)]
    pub fn paste_array(
        &mut self,
        clip: &BoardClip,
        first: Point,
        array: &PasteArray,
        label: &str,
        opts: PasteOptions,
        shift_record: impl Fn(&mut [(String, String)], Point),
        then: impl FnOnce(&mut BoardBuilder, &[ObjectId]),
    ) -> Pasted {
        let mut out = Pasted::default();
        if clip.is_empty() || array.count == 0 {
            return out;
        }
        let first = on_grid(first);
        let anchor = clip.anchor.unwrap_or(first);
        let copies = array.copies(&self.board, clip, opts.duplicate_designator);
        // the copies already have their designators
        let opts = PasteOptions {
            duplicate_designator: true,
            ..opts
        };
        self.edit_with(label, |b| {
            for (k, mut copy) in (0..).zip(copies) {
                let (at, deg) = array.place(first, k);
                if deg != 0.0 {
                    out.dimensions_left_out += copy.dimensions.len();
                    copy.dimensions.clear();
                }
                let offset = Point::new(at.x - anchor.x, at.y - anchor.y);
                let (new, dims) = paste_into(b, &copy, offset, opts, &shift_record);
                if deg != 0.0 {
                    // the copy already stands in its place: it turns about its own reference point
                    for id in &new {
                        turn(b, *id, at, deg);
                    }
                }
                out.objects.extend(new);
                out.dimensions.extend(dims);
            }
            then(b, &out.objects);
        });
        out
    }
}

/// An angle as every record of a PcbDoc can hold it: a 3D body keeps three decimals. The place of a copy comes from the
/// exact angle, only its own turn is rounded.
fn stored_deg(deg: Angle) -> Angle {
    norm_deg((deg * 1e3).round() / 1e3)
}

fn on_grid(p: Point) -> Point {
    Point::new(file_len(p.x), file_len(p.y))
}

/// Is the pad the same at every angle (round copper and a round hole in its middle)? Its rotation then says nothing.
fn is_round(p: &Pad) -> bool {
    let round = |s: &PadShape| {
        matches!(s, PadShape::Simple { kind: tr_model::PadShapeKind::Round, size_x, size_y, offset }
            if size_x == size_y && *offset == Point::ORIGIN)
    };
    let hole = p.hole.as_ref();
    hole.is_none_or(|h| h.kind == HoleKind::Round && h.offset == Point::ORIGIN)
        && match &p.stack {
            PadStack::Smd { shape, .. } => round(shape),
            PadStack::Through {
                top,
                mid,
                bottom,
                per_layer,
                ..
            } => per_layer.is_empty() && [top, mid, bottom].into_iter().all(round),
        }
}

/// Turn one pasted object by `deg` about `center`, its points on the length grid of the file (its writer refuses
/// others).
fn turn(b: &mut BoardBuilder, id: ObjectId, center: Point, deg: Angle) {
    match b.board().kind_of(id) {
        Some(ObjKind::Component) => {
            let c = tr_model::ComponentId(id.0);
            let Some(from) = b.board().component(c).map(|x| x.position) else {
                return;
            };
            // first to its place on the grid, then about itself: its pads and body then stand to the component as in a
            // turned component of the file, whatever the reference point of the copy is
            let to = on_grid(from.rotated(center, deg));
            b.translate(id, to - from);
            b.rotate_component(c, to, deg);
            let parts = b.board().component_parts(c);
            let ids = parts.pads.iter().map(|x| ObjectId::from(x.id));
            let ids = ids
                .chain(parts.tracks.iter().map(|x| x.id.into()))
                .chain(parts.arcs.iter().map(|x| x.id.into()))
                .chain(parts.fills.iter().map(|x| x.id.into()))
                .chain(parts.regions.iter().map(|x| x.id.into()))
                .chain(parts.texts.iter().map(|x| x.id.into()))
                .chain(parts.bodies.iter().map(|x| x.id.into()))
                .chain(parts.vias.iter().map(|x| x.id.into()));
            for id in ids.collect::<Vec<_>>() {
                turn_primitive(b, id, to, 0.0);
            }
            if let Some(x) = b.component_mut(c) {
                x.position = to;
            }
        }
        _ => turn_primitive(b, id, center, deg),
    }
}

/// [`turn`] for anything but a component; 0° only puts the points on the grid.
fn turn_primitive(b: &mut BoardBuilder, id: ObjectId, center: Point, deg: Angle) {
    let at = |p: Point| on_grid(p.rotated(center, deg));
    let angle = |a: Angle| if deg == 0.0 { a } else { stored_deg(a + deg) };
    let contour = |c: &tr_model::Contour| {
        let mut c = c.clone();
        for v in &mut c.vertices {
            v.p = at(v.p);
            if let Some(a) = v.arc.as_mut() {
                a.center = at(a.center);
            }
        }
        c
    };
    let shape = |s: &tr_model::Shape| tr_model::Shape {
        outer: contour(&s.outer),
        holes: s.holes.iter().map(contour).collect(),
    };
    match b.board().kind_of(id) {
        Some(ObjKind::Pad) => {
            if let Some(x) = b.pad_mut(tr_model::PadId(id.0)) {
                x.position = at(x.position);
                if x.component.is_some() || !is_round(x) {
                    x.rotation = angle(x.rotation);
                }
            }
        }
        Some(ObjKind::Track) => {
            if let Some(x) = b.track_mut(tr_model::TrackId(id.0)) {
                x.start = at(x.start);
                x.end = at(x.end);
            }
        }
        Some(ObjKind::Arc) => {
            if let Some(x) = b.arc_mut(tr_model::ArcId(id.0)) {
                x.center = at(x.center);
                // a whole circle stays one: 0 and 360 would both turn into the same angle
                if (x.end_angle - x.start_angle).abs() < 360.0 {
                    x.start_angle = angle(x.start_angle);
                    x.end_angle = angle(x.end_angle);
                }
            }
        }
        Some(ObjKind::Via) => {
            if let Some(x) = b.via_mut(tr_model::ViaId(id.0)) {
                x.position = at(x.position);
            }
        }
        Some(ObjKind::Fill) => {
            if let Some(x) = b.fill_mut(tr_model::FillId(id.0)) {
                let (c1, _) = tr_model::board::rotate_fill(x.corner1, x.corner2, center, deg);
                // both corners move alike, so the size stays
                let d = on_grid(c1) - x.corner1;
                x.corner1 = x.corner1 + d;
                x.corner2 = x.corner2 + d;
                x.rotation = angle(x.rotation);
            }
        }
        Some(ObjKind::Text) => {
            if let Some(x) = b.text_mut(tr_model::TextId(id.0)) {
                x.position = at(x.position);
                x.rotation = angle(x.rotation);
            }
        }
        Some(ObjKind::Region) => {
            if let Some(x) = b.region_mut(tr_model::RegionId(id.0)) {
                x.shape = shape(&x.shape);
            }
        }
        Some(ObjKind::Polygon) => {
            if let Some(x) = b.polygon_mut(tr_model::PolygonId(id.0)) {
                x.outline = contour(&x.outline);
                x.fill = x.fill.as_ref().map(|f| f.iter().map(&shape).collect());
            }
        }
        // only of a component, which has turned it already
        Some(ObjKind::Body) => {
            if let Some(x) = b.body_mut(tr_model::BodyId(id.0)) {
                x.position = on_grid(x.position);
                x.outline = contour(&x.outline);
            }
        }
        _ => {}
    }
}
