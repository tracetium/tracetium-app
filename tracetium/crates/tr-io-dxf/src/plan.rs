//! The drawing in board units on board layers, and the board shape its closed outlines make.
use crate::{Across, Corner, Drawing, Entity, Shape, TextItem, Unit, Up};
use std::collections::BTreeMap;
use tr_model::contour_edit::{arc_center_for_sweep, segments_touch};
use tr_model::outline::{trace, Seg, TraceError};
use tr_model::shape::arc_sweep;
use tr_model::units::{
    file_len, file_unit, norm_deg, to_mm, Coord, FILE_UNIT_KICAD, MAX_REFEDA, UNITS_PER_MM,
    UNITS_PER_UM,
};
use tr_model::{ArcEdge, Contour, Layer, Point, Rect, Vertex};

/// Where the objects of one drawing layer go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Target {
    /// Not imported.
    #[default]
    None,
    Layer(Layer),
    /// Its closed outlines are the board shape and the board cutouts.
    BoardShape,
}

/// The point of the drawing that comes to [`Options::at`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Place {
    /// 0 / 0 of the drawing.
    #[default]
    DrawingZero,
    /// The lower left corner of what is imported.
    LowerLeft,
}

/// How a drawing is placed.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub unit: Unit,
    /// Board size to drawing size (1 = as drawn).
    pub scale: f64,
    pub place: Place,
    /// Absolute board point.
    pub at: Point,
    /// Width of lines the drawing gives none.
    pub line_width: Coord,
    /// One per layer of the drawing; a missing one is [`Target::None`].
    pub targets: Vec<Target>,
}

/// What a plan may hold at most.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Tracks, arcs and texts together.
    pub objects: usize,
    /// Lines and arcs that are joined to outlines.
    pub outline_pieces: usize,
    /// Points of all outlines with their arcs as chords.
    pub outline_points: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            objects: 200_000,
            outline_pieces: 5_000,
            outline_points: 10_000,
        }
    }
}

/// A track to place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlannedTrack {
    pub layer: Layer,
    pub start: Point,
    pub end: Point,
    pub width: Coord,
}

/// An arc to place, counter-clockwise from `start` to `end` in degrees; 0 to 360 is a full circle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlannedArc {
    pub layer: Layer,
    pub center: Point,
    pub radius: Coord,
    pub start: f64,
    pub end: f64,
    pub width: Coord,
}

/// One line of text to place.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedText {
    pub layer: Layer,
    /// Left end of the base line.
    pub at: Point,
    pub height: Coord,
    pub rotation: f64,
    pub mirrored: bool,
    pub text: String,
}

/// The board shape of a drawing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardShape {
    pub outline: Contour,
    /// The outlines inside it.
    pub cutouts: Vec<Contour>,
}

/// Why the chosen layers give no board shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShapeProblem {
    /// The place on the board, when there is one.
    pub at: Option<Point>,
    pub text: String,
}

/// A drawing ready to be placed.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub tracks: Vec<PlannedTrack>,
    pub arcs: Vec<PlannedArc>,
    pub texts: Vec<PlannedText>,
    /// `Ok(None)` = no layer is chosen for the board shape.
    pub shape: Result<Option<BoardShape>, ShapeProblem>,
    /// What cannot be placed: why (plural, as shown to the user) → how many objects.
    pub left_out: BTreeMap<&'static str, usize>,
    /// More objects than [`Limits::objects`]; the plan stops there and is not to be placed.
    pub too_many: bool,
    /// The box around everything planned (texts by their anchors only).
    pub bounds: Rect,
}

impl Plan {
    /// Tracks, arcs and texts.
    pub fn objects(&self) -> usize {
        self.tracks.len() + self.arcs.len() + self.texts.len()
    }
    /// Nothing to place and no board shape.
    pub fn is_empty(&self) -> bool {
        self.objects() == 0 && !matches!(self.shape, Ok(Some(_)))
    }
}

/// Ends of outline pieces closer than this are one corner: drawings in inches with four decimals miss by 2.5 µm.
pub const JOIN: Coord = 5 * UNITS_PER_UM;
/// An arc closer to its chord than this is a line: its centre would be far away and mean nothing.
const FLAT: f64 = 0.5 * UNITS_PER_UM as f64;
/// Chord error of the checks on outlines.
const CHECK: Coord = 10 * UNITS_PER_UM;

/// How many points [`Contour::flatten`] gives for `c` with `tol`, without making them: one per corner and the inner
/// points of each arc, split as [`tr_model::shape::arc_points`] splits it.
fn flat_len(c: &Contour, tol: Coord) -> usize {
    let n = c.vertices.len();
    let mut count = 0usize;
    for (i, v) in c.vertices.iter().enumerate() {
        count = count.saturating_add(1);
        let Some(a) = v.arc else { continue };
        let r = (v.p - a.center).len();
        if r < 1.0 {
            continue;
        }
        let tol = tol.max(1) as f64;
        let step = if tol >= r {
            std::f64::consts::FRAC_PI_2
        } else {
            2.0 * (1.0 - tol / r).acos()
        };
        let next = c.vertices[(i + 1) % n].p;
        let parts = (arc_sweep(a.center, v.p, next, a.ccw).abs() / step).ceil();
        // NaN and huge counts are as many as the limit can never take
        let inner = if parts.is_finite() && parts < 1e15 {
            (parts as usize).saturating_sub(1)
        } else {
            usize::MAX
        };
        count = count.saturating_add(inner);
    }
    count
}

const OUTSIDE: &str = "objects beyond the largest size of a board";
const TINY: &str = "objects smaller than the grid of the file";
const WIDE: &str = "objects with an arc too large for a board file";
const TEXT_ON_SHAPE: &str = "texts on a layer for the board shape";

/// The drawing placed by `o`. Lengths lie on the grid of the board file ([`file_len`]). `measure` gives the width of a
/// line of text at a height.
pub fn plan(d: &Drawing, o: &Options, measure: &dyn Fn(&str, Coord) -> Coord) -> Plan {
    plan_with(d, o, measure, Limits::default())
}

/// [`plan`] with limits of the caller's.
pub fn plan_with(
    d: &Drawing,
    o: &Options,
    measure: &dyn Fn(&str, Coord) -> Coord,
    limits: Limits,
) -> Plan {
    let mut p = Planner {
        k: o.unit.in_mm() * o.scale * UNITS_PER_MM as f64,
        zero: (0.0, 0.0),
        o,
        measure,
        reach: if file_unit() == FILE_UNIT_KICAD {
            Coord::from(i32::MAX) * FILE_UNIT_KICAD
        } else {
            MAX_REFEDA
        },
        segs: Vec::new(),
        rings: Vec::new(),
        out: Plan {
            tracks: Vec::new(),
            arcs: Vec::new(),
            texts: Vec::new(),
            shape: Ok(None),
            left_out: BTreeMap::new(),
            too_many: false,
            bounds: Rect::EMPTY,
        },
    };
    let target = |e: &Entity| o.targets.get(e.layer).copied().unwrap_or_default();
    if !(p.k.is_finite() && p.k > 0.0) {
        return p.out;
    }
    if o.place == Place::LowerLeft {
        p.zero = lower_left(d.entities.iter().filter(|e| target(e) != Target::None));
    }
    let mut wants_shape = false;
    // an outline piece that cannot be placed: the outline is not the drawn one without it
    let mut lost = false;
    for e in &d.entities {
        let r = match target(e) {
            Target::None => continue,
            Target::Layer(l) => p.object(l, &e.shape),
            Target::BoardShape => {
                wants_shape = true;
                let r = p.piece(&e.shape);
                lost |= r.is_err_and(|why| why == OUTSIDE || why == WIDE);
                r
            }
        };
        if let Err(why) = r {
            *p.out.left_out.entry(why).or_default() += 1;
        }
        if p.out.objects() > limits.objects {
            p.out.too_many = true;
            break;
        }
    }
    if wants_shape && !p.out.too_many {
        p.out.shape = shape_of(&p.segs, std::mem::take(&mut p.rings), limits, lost).map(Some);
    }
    p.bound();
    p.out
}

/// The lower left corner of the lines (without lines: of the text anchors), in drawing units.
fn lower_left<'a>(entities: impl Iterator<Item = &'a Entity>) -> (f64, f64) {
    let none = (f64::INFINITY, f64::INFINITY);
    let (mut lines, mut texts) = (none, none);
    let include = |m: &mut (f64, f64), x: f64, y: f64| *m = (m.0.min(x), m.1.min(y));
    for e in entities {
        match &e.shape {
            Shape::Path { corners, closed } => {
                for (a, b) in edges(corners, *closed) {
                    include(&mut lines, a.x, a.y);
                    include(&mut lines, b.x, b.y);
                    if let Some(c) = bulge_arc((a.x, a.y), (b.x, b.y), a.bulge) {
                        let (s, e) = c.angles((a.x, a.y), (b.x, b.y));
                        arc_low(&mut lines, c.center, c.radius, s, e);
                    }
                }
            }
            Shape::Circle { x, y, radius } => include(&mut lines, x - radius, y - radius),
            Shape::Arc {
                x,
                y,
                radius,
                start,
                end,
            } => arc_low(&mut lines, (*x, *y), *radius, *start, *end),
            Shape::Text(t) => include(&mut texts, t.x, t.y),
        }
    }
    if lines.0.is_finite() {
        lines
    } else if texts.0.is_finite() {
        texts
    } else {
        (0.0, 0.0)
    }
}

/// Lowers `m` to the lower left corner of an arc.
fn arc_low(m: &mut (f64, f64), c: (f64, f64), r: f64, start: f64, end: f64) {
    let sweep = full_turn(start, end);
    for a in [start, start + sweep] {
        let (s, k) = a.to_radians().sin_cos();
        *m = (m.0.min(c.0 + r * k), m.1.min(c.1 + r * s));
    }
    if (180.0 - start).rem_euclid(360.0) < sweep {
        m.0 = m.0.min(c.0 - r);
    }
    if (270.0 - start).rem_euclid(360.0) < sweep {
        m.1 = m.1.min(c.1 - r);
    }
}

/// Counter-clockwise from `start` to `end` in degrees; equal angles are a full circle.
fn full_turn(start: f64, end: f64) -> f64 {
    let s = (end - start).rem_euclid(360.0);
    if s < 1e-9 {
        360.0
    } else {
        s
    }
}

/// The edges of a path: the corner an edge leaves and the one it ends in.
fn edges(corners: &[Corner], closed: bool) -> impl Iterator<Item = (Corner, Corner)> + '_ {
    let n = corners.len();
    let count = if closed { n } else { n.saturating_sub(1) };
    (0..count).map(move |i| (corners[i], corners[(i + 1) % n]))
}

struct BulgeArc {
    center: (f64, f64),
    radius: f64,
    ccw: bool,
}

impl BulgeArc {
    /// Counter-clockwise start and end angle for an arc from `a` to `b`.
    fn angles(&self, a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
        let at = |p: (f64, f64)| {
            (p.1 - self.center.1)
                .atan2(p.0 - self.center.0)
                .to_degrees()
        };
        if self.ccw {
            (at(a), at(b))
        } else {
            (at(b), at(a))
        }
    }
}

/// The arc from `a` to `b` whose bulge is tan(sweep / 4); `None` = a straight edge or no length.
fn bulge_arc(a: (f64, f64), b: (f64, f64), bulge: f64) -> Option<BulgeArc> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let chord = dx.hypot(dy);
    if bulge == 0.0 || chord <= 0.0 {
        return None;
    }
    // the centre lies on the left of a → b by chord / 2 · cot(sweep / 2)
    let side = (1.0 - bulge * bulge) / (4.0 * bulge);
    let radius = chord * (1.0 + bulge * bulge) / (4.0 * bulge.abs());
    let center = ((a.0 + b.0) / 2.0 - dy * side, (a.1 + b.1) / 2.0 + dx * side);
    (radius.is_finite() && center.0.is_finite() && center.1.is_finite()).then_some(BulgeArc {
        center,
        radius,
        ccw: bulge > 0.0,
    })
}

struct Planner<'a> {
    /// Board units in one drawing unit.
    k: f64,
    zero: (f64, f64),
    o: &'a Options,
    measure: &'a dyn Fn(&str, Coord) -> Coord,
    /// The largest coordinate the board file holds.
    reach: Coord,
    /// Pieces of outlines and the outlines that are closed by themselves.
    segs: Vec<Seg>,
    rings: Vec<Contour>,
    out: Plan,
}

impl Planner<'_> {
    /// A length on the grid of the file, `None` = beyond what a board file holds.
    fn len(&self, v: f64) -> Option<Coord> {
        (v.is_finite() && v.abs() <= self.reach as f64).then(|| file_len(v.round() as Coord))
    }
    /// A drawing point in board units, not rounded.
    fn raw(&self, x: f64, y: f64) -> (f64, f64) {
        (
            self.o.at.x as f64 + (x - self.zero.0) * self.k,
            self.o.at.y as f64 + (y - self.zero.1) * self.k,
        )
    }
    fn point(&self, p: (f64, f64)) -> Option<Point> {
        Some(Point::new(self.len(p.0)?, self.len(p.1)?))
    }
    fn width(&self, drawn: f64) -> Coord {
        let w = drawn * self.k;
        match self.len(w) {
            Some(w) if w > 0 => w,
            _ => self.o.line_width,
        }
    }

    /// The edges of a path on the board; edges without length are left out.
    fn path(&self, corners: &[Corner], closed: bool) -> Result<Vec<Edge>, &'static str> {
        // a circle drawn as two half circles
        if let ([a, b], true) = (corners, closed) {
            if a.bulge.abs() == 1.0 && a.bulge == b.bulge {
                let (pa, pb) = (self.raw(a.x, a.y), self.raw(b.x, b.y));
                let middle = ((pa.0 + pb.0) / 2.0, (pa.1 + pb.1) / 2.0);
                let r = (pb.0 - pa.0).hypot(pb.1 - pa.1) / 2.0;
                return Ok(vec![Edge {
                    a: self.point(pa).ok_or(OUTSIDE)?,
                    b: self.point(pa).ok_or(OUTSIDE)?,
                    arc: Some(self.circle(middle, r)?),
                    width: self.width(a.width),
                }]);
            }
        }
        let mut out = Vec::with_capacity(corners.len());
        for (a, b) in edges(corners, closed) {
            let (fa, fb) = (self.raw(a.x, a.y), self.raw(b.x, b.y));
            let (pa, pb) = (
                self.point(fa).ok_or(OUTSIDE)?,
                self.point(fb).ok_or(OUTSIDE)?,
            );
            if pa == pb {
                continue;
            }
            let chord = (fb.0 - fa.0).hypot(fb.1 - fa.1);
            let arc = bulge_arc(fa, fb, a.bulge).filter(|_| a.bulge.abs() * chord / 2.0 >= FLAT);
            let arc = match arc {
                None => None,
                Some(c) => {
                    let (start, end) = c.angles(fa, fb);
                    Some(ArcOf {
                        center: self.point(c.center).ok_or(WIDE)?,
                        radius: self.len(c.radius).ok_or(WIDE)?,
                        start,
                        end,
                        ccw: c.ccw,
                    })
                }
            };
            out.push(Edge {
                a: pa,
                b: pb,
                arc,
                width: self.width(a.width),
            });
        }
        if out.is_empty() {
            return Err(TINY);
        }
        Ok(out)
    }

    fn circle(&self, center: (f64, f64), radius: f64) -> Result<ArcOf, &'static str> {
        let r = self.len(radius).ok_or(OUTSIDE)?;
        if r <= 0 {
            return Err(TINY);
        }
        let c = self.point(center).ok_or(OUTSIDE)?;
        self.inside(c, r)?;
        Ok(ArcOf {
            center: c,
            radius: r,
            start: 0.0,
            end: 360.0,
            ccw: true,
        })
    }

    /// Does the whole circle lie on what a board file holds?
    fn inside(&self, c: Point, r: Coord) -> Result<(), &'static str> {
        let far = |v: Coord| v.saturating_abs().saturating_add(r) > self.reach;
        if far(c.x) || far(c.y) {
            return Err(OUTSIDE);
        }
        Ok(())
    }

    /// An arc given by its centre and angles, with its ends.
    fn arc(&self, c: (f64, f64), radius: f64, start: f64, end: f64) -> Result<Edge, &'static str> {
        let (c, radius) = (self.raw(c.0, c.1), radius * self.k);
        let mut of = self.circle(c, radius)?;
        let sweep = full_turn(start, end);
        let at = |deg: f64| {
            let (s, k) = deg.to_radians().sin_cos();
            self.point((c.0 + radius * k, c.1 + radius * s))
                .ok_or(OUTSIDE)
        };
        let a = at(start)?;
        let mut b = a;
        if sweep < 360.0 {
            b = at(end)?;
            if a == b && sweep < 180.0 {
                return Err(TINY);
            }
            (of.start, of.end) = (start, end);
        }
        Ok(Edge {
            a,
            b,
            arc: Some(of),
            width: self.width(0.0),
        })
    }

    fn object(&mut self, layer: Layer, s: &Shape) -> Result<(), &'static str> {
        match s {
            Shape::Path { corners, closed } => {
                for e in self.path(corners, *closed)? {
                    self.put(layer, e);
                }
            }
            Shape::Circle { x, y, radius } => {
                let e = self.arc((*x, *y), *radius, 0.0, 360.0)?;
                self.put(layer, e);
            }
            Shape::Arc {
                x,
                y,
                radius,
                start,
                end,
            } => {
                let e = self.arc((*x, *y), *radius, *start, *end)?;
                self.put(layer, e);
            }
            Shape::Text(t) => self.text(layer, t)?,
        }
        Ok(())
    }

    fn put(&mut self, layer: Layer, e: Edge) {
        match e.arc {
            None => self.out.tracks.push(PlannedTrack {
                layer,
                start: e.a,
                end: e.b,
                width: e.width,
            }),
            Some(a) => {
                let (start, end) = if e.a == e.b {
                    (0.0, 360.0)
                } else {
                    (norm_deg(a.start), norm_deg(a.end))
                };
                self.out.arcs.push(PlannedArc {
                    layer,
                    center: a.center,
                    radius: a.radius,
                    start,
                    end,
                    width: e.width,
                });
            }
        }
    }

    fn text(&mut self, layer: Layer, t: &TextItem) -> Result<(), &'static str> {
        let height = self.len(t.height * self.k).ok_or(OUTSIDE)?;
        if height <= 0 {
            return Err(TINY);
        }
        let step = t.line_step * self.k;
        let below = step * (t.lines.len().saturating_sub(1)) as f64;
        // the base line of the first line over the anchor
        let first = match t.up {
            Up::Baseline => 0.0,
            Up::Bottom => below,
            Up::Middle => (below - height as f64) / 2.0,
            Up::Top => -(height as f64),
        };
        let (sin, cos) = t.rotation.to_radians().sin_cos();
        let anchor = self.raw(t.x, t.y);
        let mut lines = Vec::new();
        for (i, words) in t.lines.iter().enumerate() {
            if words.trim().is_empty() {
                continue;
            }
            let back = match t.across {
                Across::Left => 0.0,
                Across::Centre => (self.measure)(words, height) as f64 / 2.0,
                Across::Right => (self.measure)(words, height) as f64,
            };
            // a mirrored text runs the other way from its anchor
            let x = if t.mirrored { back } else { -back };
            let y = first - step * i as f64;
            let at = (anchor.0 + x * cos - y * sin, anchor.1 + x * sin + y * cos);
            lines.push(PlannedText {
                layer,
                at: self.point(at).ok_or(OUTSIDE)?,
                height,
                rotation: norm_deg(t.rotation),
                mirrored: t.mirrored,
                text: words.clone(),
            });
        }
        self.out.texts.append(&mut lines);
        Ok(())
    }

    /// An object on a layer for the board shape: a closed one is an outline, the rest are pieces to be joined.
    fn piece(&mut self, s: &Shape) -> Result<(), &'static str> {
        let (edges, closed) = match s {
            Shape::Path { corners, closed } => (self.path(corners, *closed)?, *closed),
            Shape::Circle { x, y, radius } => {
                (vec![self.arc((*x, *y), *radius, 0.0, 360.0)?], true)
            }
            Shape::Arc {
                x,
                y,
                radius,
                start,
                end,
            } => (vec![self.arc((*x, *y), *radius, *start, *end)?], false),
            Shape::Text(_) => return Err(TEXT_ON_SHAPE),
        };
        if let [Edge {
            a,
            b,
            arc: Some(arc),
            ..
        }] = edges.as_slice()
        {
            if a == b {
                self.rings.push(Contour::circle(arc.center, arc.radius));
                return Ok(());
            }
        }
        let edge_arc = |e: &Edge| {
            e.arc.map(|a| ArcEdge {
                center: a.center,
                ccw: a.ccw,
            })
        };
        if closed {
            self.rings.push(Contour {
                vertices: edges
                    .iter()
                    .map(|e| Vertex {
                        p: e.a,
                        arc: edge_arc(e),
                    })
                    .collect(),
            });
        } else {
            self.segs.extend(edges.iter().map(|e| Seg {
                a: e.a,
                b: e.b,
                arc: edge_arc(e),
            }));
        }
        Ok(())
    }

    fn bound(&mut self) {
        let mut r = Rect::EMPTY;
        for t in &self.out.tracks {
            r.include(t.start);
            r.include(t.end);
        }
        for a in &self.out.arcs {
            let sweep = full_turn(a.start, a.end);
            let mut at = |deg: f64| {
                let (s, k) = deg.to_radians().sin_cos();
                let r0 = a.radius as f64;
                r.include(Point::new(
                    a.center.x + (r0 * k).round() as Coord,
                    a.center.y + (r0 * s).round() as Coord,
                ));
            };
            at(a.start);
            at(a.end);
            for q in [0.0, 90.0, 180.0, 270.0] {
                if (q - a.start).rem_euclid(360.0) < sweep {
                    at(q);
                }
            }
        }
        for t in &self.out.texts {
            r.include(t.at);
        }
        if let Ok(Some(s)) = &self.out.shape {
            r = r.union(s.outline.bbox());
        }
        self.out.bounds = r;
    }
}

struct Edge {
    a: Point,
    b: Point,
    arc: Option<ArcOf>,
    width: Coord,
}

#[derive(Clone, Copy)]
struct ArcOf {
    center: Point,
    radius: Coord,
    /// Degrees, counter-clockwise from start to end; `ccw` = the edge runs that way.
    start: f64,
    end: f64,
    ccw: bool,
}

fn problem(at: Option<Point>, text: impl Into<String>) -> ShapeProblem {
    ShapeProblem {
        at,
        text: text.into(),
    }
}

/// The board shape made by joined pieces and closed outlines: the largest one with the others inside it.
fn shape_of(
    segs: &[Seg],
    rings: Vec<Contour>,
    limits: Limits,
    lost: bool,
) -> Result<BoardShape, ShapeProblem> {
    if lost {
        return Err(problem(
            None,
            "Some objects on the layer for the board shape are too large for a board. Check the unit and the scale.",
        ));
    }
    if segs.len() > limits.outline_pieces {
        return Err(problem(
            None,
            format!(
                "The layer for the board shape has {} loose lines; up to {} are joined to an outline.",
                segs.len(),
                limits.outline_pieces
            ),
        ));
    }
    let mut all = rings;
    if !segs.is_empty() {
        let traced = trace(segs, JOIN).map_err(|e| {
            let text = match e {
                TraceError::Empty => "The lines for the board shape have no length.".to_string(),
                TraceError::Gap { gap: Some(g), .. } => format!(
                    "The outline for the board shape is open: the nearest other open end is {:.3} mm away.",
                    to_mm(g)
                ),
                TraceError::Gap { gap: None, .. } => {
                    "The outline for the board shape is open.".to_string()
                }
                TraceError::Branch { .. } => {
                    "More than two lines for the board shape meet in one point.".to_string()
                }
                TraceError::NotSimple { .. } => CROSSES.to_string(),
            };
            problem(e.at(), text)
        })?;
        all.extend(traced.into_iter().map(centred));
    }
    if all.is_empty() {
        return Err(problem(None, "The layer for the board shape has no lines."));
    }
    // counted before anything is computed or allocated: dropping corners on a straight edge takes long for many of
    // them, and the count is an upper bound of the points flattening gives after it
    let mut points = 0usize;
    for c in &all {
        points = points.saturating_add(flat_len(c, CHECK));
        if points > limits.outline_points {
            return Err(problem(
                None,
                "The outlines for the board shape have too many corners.",
            ));
        }
    }
    let mut flat: Vec<(Contour, Vec<Point>)> = Vec::with_capacity(all.len());
    for c in all {
        let c = c.normalised().ccw();
        let f = c.flatten(CHECK);
        flat.push((c, f));
    }
    // the joined ones were checked already, the closed ones were not
    for (c, _) in &flat {
        if !c.is_simple(CHECK) {
            let at = c.bad_edges(CHECK).first().and_then(|i| c.vertices.get(*i));
            return Err(problem(at.or(c.vertices.first()).map(|v| v.p), CROSSES));
        }
    }
    let largest = (0..flat.len())
        .max_by(|a, b| {
            let area = |i: &usize| flat[*i].0.signed_area().abs();
            // of two equal ones the first
            area(a).total_cmp(&area(b)).then(b.cmp(a))
        })
        .unwrap_or(0);
    let (outline, edge) = flat.swap_remove(largest);
    // an outline that is drawn twice
    let mut inner: Vec<(Contour, Vec<Point>)> = Vec::with_capacity(flat.len());
    for f in flat {
        let same = |o: &Contour| same_outline(o, &f.0);
        if !same(&outline) && !inner.iter().any(|i| same(&i.0)) {
            inner.push(f);
        }
    }
    for (i, (_, f)) in inner.iter().enumerate() {
        let at = f.first().copied();
        if !at.is_some_and(|p| inside(&edge, p)) || touch(&edge, f) {
            return Err(problem(
                at,
                "The layer for the board shape has an outline that is not inside the largest one.",
            ));
        }
        for (_, other) in &inner[..i] {
            let nested = at.is_some_and(|p| inside(other, p))
                || other.first().is_some_and(|p| inside(f, *p));
            if nested || touch(other, f) {
                return Err(problem(
                    at,
                    "Two cutouts of the board shape overlap or lie in one another.",
                ));
            }
        }
    }
    Ok(BoardShape {
        outline,
        cutouts: inner.into_iter().map(|i| i.0).collect(),
    })
}

const CROSSES: &str = "The outline for the board shape crosses itself.";

/// The arcs of a joined outline with centres that fit both ends: a corner moves by up to [`JOIN`] when it is joined.
fn centred(mut c: Contour) -> Contour {
    let n = c.vertices.len();
    for i in 0..n {
        let (a, b) = (c.vertices[i], c.vertices[(i + 1) % n].p);
        if let Some(e) = a.arc {
            let off = (a.p - e.center).len() - (b - e.center).len();
            if off.abs() > 0.1 * UNITS_PER_UM as f64 {
                let sweep = arc_sweep(e.center, a.p, b, e.ccw);
                if let Some(center) = arc_center_for_sweep(a.p, b, sweep) {
                    let center = Point::new(file_len(center.x), file_len(center.y));
                    c.vertices[i].arc = Some(ArcEdge { center, ccw: e.ccw });
                }
            }
        }
    }
    c
}

/// The same corners in the same order, whichever comes first (both counter-clockwise).
fn same_outline(a: &Contour, b: &Contour) -> bool {
    let n = a.len();
    n == b.len()
        && b.vertices
            .iter()
            .position(|v| Some(v) == a.vertices.first())
            .is_some_and(|k| (0..n).all(|i| a.vertices[i] == b.vertices[(i + k) % n]))
}

/// Is `p` inside the polygon (even-odd)?
fn inside(poly: &[Point], p: Point) -> bool {
    let mut odd = false;
    for (i, a) in poly.iter().enumerate() {
        let b = poly[(i + 1) % poly.len()];
        if (a.y > p.y) != (b.y > p.y) {
            let x = a.x as f64 + (p.y - a.y) as f64 * (b.x - a.x) as f64 / (b.y - a.y) as f64;
            odd ^= (p.x as f64) < x;
        }
    }
    odd
}

/// Do the edges of two polygons touch?
fn touch(a: &[Point], b: &[Point]) -> bool {
    let box_of = |p: &[Point]| {
        let mut r = Rect::EMPTY;
        p.iter().for_each(|p| r.include(*p));
        r
    };
    let (ra, rb) = (box_of(a), box_of(b));
    let apart = |p: Rect, q: Rect| {
        p.max.x < q.min.x || q.max.x < p.min.x || p.max.y < q.min.y || q.max.y < p.min.y
    };
    if apart(ra, rb) {
        return false;
    }
    let edges = |p: &[Point], near: Rect| -> Vec<(Point, Point)> {
        (0..p.len())
            .map(|i| (p[i], p[(i + 1) % p.len()]))
            .filter(|(s, e)| !apart(Rect::new(*s, *e), near))
            .collect()
    };
    let (ea, eb) = (edges(a, rb), edges(b, ra));
    ea.iter()
        .any(|(p, q)| eb.iter().any(|(r, s)| segments_touch(*p, *q, *r, *s)))
}
