//! Two versions of a board ([`boards`]).
//!
//! Lengths are compared on the length grid of the board file (1e-4 mil), so a board just saved equals the board in the
//! editor. Not compared: snap grids, guides, design rule check options and the data of embedded 3D models (a body
//! names its model).

use super::{apart, moved, sorted, Change, Detail, Difference, ObjRef};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use tr_model::units::{to_mm, to_refeda};
use tr_model::{
    bounds, Angle, Board, BoardBuilder, Component, ComponentId, Contour, Coord, Layer, NetId,
    ObjectId, Point, PrimFlags, Rect, Shape, StackEntry,
};

/// Largest offset (internal units, 10 nm) between two places inside a component that still count as one: each version
/// rounds the component and its parts to the file grid on its own.
const TOL: Coord = 1000;
/// Largest offset between two angles that still count as one, in degrees.
const ANGLE_TOL: f64 = 0.01;

/// One primitive reduced to what is compared.
#[derive(Debug, Clone, PartialEq)]
struct Item {
    kind: &'static str,
    name: String,
    id: ObjRef,
    at: Point,
    /// Every place of the object (ends, centre, outline).
    places: Vec<Point>,
    angles: Vec<Angle>,
    /// Named values that do not depend on the place.
    fields: Vec<(&'static str, String)>,
    /// Tracks and arcs: the ends another object can share.
    ends: Vec<Point>,
}

impl Item {
    fn new(kind: &'static str, id: impl Into<ObjectId>, at: Point) -> Item {
        Item {
            kind,
            name: String::new(),
            id: ObjRef::Board(id.into()),
            at,
            places: vec![at],
            angles: Vec::new(),
            fields: Vec::new(),
            ends: Vec::new(),
        }
    }
    fn field(&mut self, k: &'static str, v: impl Into<String>) {
        self.fields.push((k, v.into()));
    }
    fn len(&mut self, k: &'static str, v: Coord) {
        self.field(k, mm_text(v));
    }
    fn flags(&mut self, f: PrimFlags) {
        self.field("locked", yes(f.locked));
        self.field("keep-out", yes(f.keepout));
    }
    fn place_key(&self) -> Vec<(i64, i64)> {
        self.places.iter().map(|p| near(*p)).collect()
    }
    fn angle_key(&self) -> Vec<i64> {
        self.angles.iter().map(|a| centideg(*a)).collect()
    }
    fn field_of(&self, k: &str) -> &str {
        self.fields
            .iter()
            .find(|(n, _)| *n == k)
            .map_or("", |(_, v)| v)
    }
}

fn near(p: Point) -> (i64, i64) {
    (to_refeda(p.x), to_refeda(p.y))
}

/// The same place inside a component.
fn close(p: Point, q: Point) -> bool {
    let d = apart(p, q);
    d.x.abs() <= TOL && d.y.abs() <= TOL
}

/// Hundredths of a degree in 0 .. 36000.
fn centideg(a: Angle) -> i64 {
    ((a * 100.0).round() as i64).rem_euclid(36_000)
}

fn mm_text(v: Coord) -> String {
    format!("{:.4} mm", to_mm(v))
}

fn yes(b: bool) -> &'static str {
    if b {
        "yes"
    } else {
        "no"
    }
}

fn contour_points(c: &Contour) -> Vec<Point> {
    let mut v = Vec::with_capacity(c.vertices.len());
    for x in &c.vertices {
        v.push(x.p);
        if let Some(a) = x.arc {
            v.push(a.center);
        }
    }
    v
}

/// Can lengths, areas and boxes of the contour be computed with whole numbers? (A damaged file can name any place.)
fn computable(c: &Contour) -> bool {
    const FAR: u64 = 1 << 50;
    contour_points(c)
        .iter()
        .all(|p| p.x.unsigned_abs() < FAR && p.y.unsigned_abs() < FAR)
}

fn clockwise(c: &Contour) -> bool {
    if computable(c) {
        return c.signed_area2() < 0;
    }
    let n = c.vertices.len();
    let at = |i: usize| c.vertices[i % n].p;
    let edge = |i| {
        let (p, q) = (at(i), at(i + 1));
        p.x as f64 * q.y as f64 - p.y as f64 * q.x as f64
    };
    (0..n).map(edge).sum::<f64>() < 0.0
}

/// The box of a contour; of its corners alone when they are too far to compute with its arcs.
fn extent(c: &Contour) -> Rect {
    if computable(c) {
        return c.bbox();
    }
    let mut r = Rect::EMPTY;
    c.vertices.iter().for_each(|v| r.include(v.p));
    r
}

/// The point halfway between two others.
fn halfway(p: Point, q: Point) -> Point {
    let mid = |a: Coord, b: Coord| ((i128::from(a) + i128::from(b)) / 2) as Coord;
    Point::new(mid(p.x, q.x), mid(p.y, q.y))
}

/// The same closed outline in one way of writing it: counter-clockwise from its lowest left corner. Programs write a
/// ring from another corner or the other way round without changing it.
fn ring(c: &Contour) -> Contour {
    let mut v = c.vertices.clone();
    if clockwise(c) {
        // the arc of a vertex belongs to the edge behind it: reversed, it moves on to the next vertex
        let n = v.len();
        v = (0..n)
            .rev()
            .map(|i| {
                let mut x = c.vertices[i];
                x.arc = c.vertices[(i + n - 1) % n].arc.map(|mut a| {
                    a.ccw = !a.ccw;
                    a
                });
                x
            })
            .collect();
    }
    if let Some(k) = (0..v.len()).min_by_key(|i| near(v[*i].p)) {
        v.rotate_left(k);
    }
    Contour { vertices: v }
}

fn expansion(e: tr_model::Expansion) -> String {
    match e {
        tr_model::Expansion::FromRules => "from the rules".into(),
        tr_model::Expansion::Manual(v) => mm_text(v),
        tr_model::Expansion::None => "none".into(),
    }
}

/// The land of a pad in words; what a free-form land looks like is in [`free_lands`].
fn land(s: &tr_model::PadShape) -> String {
    match s {
        tr_model::PadShape::Simple {
            kind,
            size_x,
            size_y,
            offset,
        } => {
            let mut t = format!("{kind:?} {:.4} × {:.4} mm", to_mm(*size_x), to_mm(*size_y));
            if *offset != Point::ORIGIN {
                t.push_str(&format!(
                    " offset {:.4}, {:.4} mm",
                    to_mm(offset.x),
                    to_mm(offset.y)
                ));
            }
            t
        }
        tr_model::PadShape::Custom { shape } => {
            format!("custom, {} corners", shape.outer.len())
        }
    }
}

/// The pour connection set on a pad or via itself, as a value.
fn connection(c: tr_model::ConnectStyle, d: tr_model::ConnectDetail) -> String {
    let len = |v: Option<Coord>| v.map(mm_text);
    format!(
        "{c:?} {:?} {:?} {:?}",
        d.angle,
        len(d.auto),
        len(d.closed_gap)
    )
}

/// The pour connections set per layer; empty = the rules alone.
fn by_layer(c: &tr_model::LayerConnects) -> String {
    let named = [("top", c.top), ("mid", c.mid), ("bottom", c.bottom)];
    let named = named.map(|(k, c)| (k.to_string(), c));
    let inner = c.inner.iter().map(|(k, c)| (k.to_string(), Some(*c)));
    (named.into_iter().chain(inner))
        .filter_map(|(k, c)| Some(format!("{k}: {}; ", connection(c?.style, c?.detail))))
        .collect()
}

fn pad_shape(s: &tr_model::PadStack) -> String {
    use tr_model::PadStack as P;
    match s {
        P::Smd { shape, .. } => land(shape),
        P::Through {
            top,
            mid,
            bottom,
            per_layer,
            remove_unused_inner,
        } => {
            let mut t = land(top);
            if mid != top || bottom != top {
                t.push_str(&format!(" / {} / {}", land(mid), land(bottom)));
            }
            for (k, s) in per_layer {
                t.push_str(&format!(" / layer {}: {}", k + 1, land(s)));
            }
            if *remove_unused_inner {
                t.push_str(", unused inner lands removed");
            }
            t
        }
    }
}

/// The free-form lands of a pad: every ring with its corners and arcs, whichever way it was written.
fn free_lands(s: &tr_model::PadStack) -> String {
    use tr_model::{PadShape, PadStack as P};
    let one = |s: &PadShape| {
        let PadShape::Custom { shape } = s else {
            return String::new();
        };
        let of = |c: &Contour| {
            let p: Vec<_> = contour_points(c).into_iter().map(near).collect();
            format!("{}{p:?}", turns(c))
        };
        let shape = written_one_way(shape);
        let holes: Vec<String> = shape.holes.iter().map(of).collect();
        format!("{} {}", of(&shape.outer), holes.join(" "))
    };
    match s {
        P::Smd { shape, .. } => one(shape),
        P::Through {
            top,
            mid,
            bottom,
            per_layer,
            ..
        } => {
            let inner = per_layer.iter().map(|(k, s)| (*k, one(s)));
            let inner: String = inner
                .filter(|(_, s)| !s.is_empty())
                .map(|(k, s)| format!("/{k} {s}"))
                .collect();
            let v = [one(top), one(mid), one(bottom)];
            if v.iter().all(String::is_empty) {
                inner
            } else {
                format!("{}{inner}", v.join("/"))
            }
        }
    }
}

/// A shape with every ring written one way and its holes in one order.
fn written_one_way(s: &Shape) -> Shape {
    let mut holes: Vec<Contour> = s.holes.iter().map(ring).collect();
    let key = |c: &Contour| -> Vec<_> { contour_points(c).into_iter().map(near).collect() };
    holes.sort_by_cached_key(|c| (key(c), turns(c)));
    Shape {
        outer: ring(&s.outer),
        holes,
    }
}

/// The arcs of every ring of a shape; one character per corner, so it also tells which corner is of which ring.
fn ring_turns(s: &Shape) -> String {
    let all = std::iter::once(&s.outer).chain(&s.holes).map(turns);
    all.collect::<Vec<_>>().join("|")
}

/// A number that tells poured copper apart: its corners, arcs and rings. Copper has too many corners to keep them as
/// text.
fn digest(copper: &[Shape]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for s in copper {
        ring_turns(s).hash(&mut h);
        shape_points(s)
            .into_iter()
            .for_each(|q| near(q).hash(&mut h));
    }
    h.finish()
}

fn shape_points(s: &Shape) -> Vec<Point> {
    let mut v = contour_points(&s.outer);
    s.holes.iter().for_each(|h| v.extend(contour_points(h)));
    v
}

/// The direction of the arcs of a contour – the points alone do not tell it.
fn turns(c: &Contour) -> String {
    c.vertices
        .iter()
        .map(|v| match v.arc {
            None => '-',
            Some(a) if a.ccw => 'l',
            Some(_) => 'r',
        })
        .collect()
}

/// One board with what the comparison asks of it often.
struct Side<'a> {
    b: &'a Board,
    /// Net names of this version → what they are called in the comparison (renamed nets).
    net_names: HashMap<NetId, String>,
}

impl<'a> Side<'a> {
    fn new(b: &'a Board) -> Side<'a> {
        let net_names = b.nets().iter().map(|n| (n.id, n.name.clone())).collect();
        Side { b, net_names }
    }
    fn net(&self, n: Option<NetId>) -> String {
        match n {
            None => "No Net".into(),
            Some(n) => self.net_names.get(&n).cloned().unwrap_or_default(),
        }
    }
    fn layer(&self, l: Layer) -> String {
        self.b.stackup().layer_name(l)
    }

    /// Every primitive, by the component that owns it (`None` = free). The copper of poured polygons belongs to its
    /// polygon and is not listed.
    fn items(&self) -> HashMap<Option<ComponentId>, Vec<Item>> {
        let b = self.b;
        let mut out: HashMap<Option<ComponentId>, Vec<Item>> = HashMap::new();
        let mut push = |c: Option<ComponentId>, i: Item| {
            // an owner that is gone (a damaged file) must not hide its objects
            let c = c.filter(|c| b.component(*c).is_some());
            out.entry(c).or_default().push(i);
        };
        for x in b.pads() {
            let mut i = Item::new("Pad", x.id, x.position);
            i.name = x.name.clone();
            i.angles = vec![x.rotation];
            i.field("name", x.name.clone());
            i.field("net", self.net(x.net));
            i.field(
                "layer",
                match &x.stack {
                    tr_model::PadStack::Smd { layer, .. } => self.layer(*layer),
                    tr_model::PadStack::Through { .. } => self.layer(Layer::MultiLayer),
                },
            );
            i.field("shape", pad_shape(&x.stack));
            i.field("land outline", free_lands(&x.stack));
            let hole = |h: &tr_model::Hole| {
                let kind = match h.kind {
                    tr_model::HoleKind::Round => String::new(),
                    k => format!(" {k:?}"),
                };
                let plated = if h.plated { "plated" } else { "not plated" };
                format!("{}{kind} {plated}", mm_text(h.diameter))
            };
            i.field("hole", x.hole.as_ref().map(hole).unwrap_or_default());
            let rest = x
                .hole
                .map(|h| format!("{:?}{:?}{:?}", h.offset, h.tol_plus, h.tol_minus));
            i.field("hole offset and tolerance", rest.unwrap_or_default());
            i.field("solder mask", expansion(x.solder_mask));
            i.field("paste mask", expansion(x.paste_mask));
            i.field("mask sides", format!("{:?}", x.mask_sides()));
            i.field("clearance", x.clearance.map(mm_text).unwrap_or_default());
            let own = x.connect.map(|c| connection(c, x.connect_detail));
            i.field(
                "connection",
                own.unwrap_or_else(|| by_layer(&x.layer_connects)),
            );
            i.flags(x.flags);
            push(x.component, i);
        }
        for x in b.tracks().iter().filter(|x| !x.flags.polygon_fill) {
            let mut i = Item::new("Track", x.id, x.start);
            i.name = self.layer(x.layer);
            i.places = vec![x.start, x.end];
            i.ends = i.places.clone();
            i.field("layer", self.layer(x.layer));
            i.field("net", self.net(x.net));
            i.len("width", x.width);
            i.flags(x.flags);
            push(x.component, i);
        }
        for x in b.arcs().iter().filter(|x| !x.flags.polygon_fill) {
            let mut i = Item::new("Arc", x.id, x.center);
            i.name = self.layer(x.layer);
            i.ends = vec![x.start_point(), x.end_point()];
            i.places.extend(i.ends.iter().copied());
            i.field("layer", self.layer(x.layer));
            i.field("net", self.net(x.net));
            i.len("width", x.width);
            i.len("radius", x.radius);
            // a full circle and an empty arc have the same ends
            let sweep = (x.end_angle - x.start_angle).abs();
            i.field("full circle", yes(sweep >= 360.0 - ANGLE_TOL));
            i.flags(x.flags);
            push(x.component, i);
        }
        for x in b.vias() {
            let mut i = Item::new("Via", x.id, x.position);
            i.field("net", self.net(x.net));
            i.len("diameter", x.diameter);
            i.len("hole", x.hole);
            let n = b.copper_count();
            i.field(
                "layers",
                format!(
                    "{} – {}",
                    Layer::Copper(x.from).default_name(n),
                    Layer::Copper(x.to).default_name(n)
                ),
            );
            i.field("diameter by layer", format!("{:?}", x.per_layer));
            i.field("solder mask", expansion(x.solder_mask));
            i.field("tented top", yes(x.tented_top));
            i.field("tented bottom", yes(x.tented_bottom));
            let own = x.connect.map(|c| connection(c, x.connect_detail));
            i.field("connection", own.unwrap_or_default());
            i.flags(x.flags);
            push(x.component, i);
        }
        for x in b.fills() {
            // its corners say everything; one too far to turn keeps its angle beside them
            let whole = Contour::rect(Rect::new(x.corner1, x.corner2));
            let (c, angle) = if computable(&whole) {
                (ring(&x.contour()), None)
            } else {
                (whole, Some(x.rotation))
            };
            let mut i = Item::new("Fill", x.id, extent(&c).min);
            i.name = self.layer(x.layer);
            i.places = contour_points(&c);
            i.field("layer", self.layer(x.layer));
            i.field("net", self.net(x.net));
            i.angles.extend(angle);
            i.flags(x.flags);
            push(x.component, i);
        }
        for x in b.regions().iter().filter(|x| !x.flags.polygon_fill) {
            let kind = match x.kind {
                tr_model::RegionKind::Copper => "Region",
                tr_model::RegionKind::PolygonCutout => "Polygon Cutout",
                tr_model::RegionKind::BoardCutout => "Board Cutout",
                tr_model::RegionKind::Cavity => "Cavity",
                tr_model::RegionKind::Named => "Named Region",
            };
            let mut i = Item::new(kind, x.id, extent(&x.shape.outer).min);
            // the corners of a part turn with it: its rings stay as they are written
            let shape = if x.component.is_some() {
                x.shape.clone()
            } else {
                written_one_way(&x.shape)
            };
            i.name = self.layer(x.layer);
            i.places = shape_points(&shape);
            i.field("layer", self.layer(x.layer));
            i.field("net", self.net(x.net));
            i.field("arcs", ring_turns(&shape));
            i.field("holes", x.shape.holes.len().to_string());
            i.len("cavity height", x.cavity_height);
            i.flags(x.flags);
            push(x.component, i);
        }
        for x in b.texts() {
            let mut i = Item::new("Text", x.id, x.position);
            i.name = match x.role {
                tr_model::TextRole::Free => x.text.lines().next().unwrap_or("").to_string(),
                role => format!("{role:?}"),
            };
            i.angles = vec![x.rotation];
            // a designator string follows its component, which says so itself
            if x.role == tr_model::TextRole::Free {
                i.field("text", x.text.clone());
            }
            i.field("role", format!("{:?}", x.role));
            i.field("layer", self.layer(x.layer));
            i.len("height", x.height);
            i.len("stroke width", x.stroke_width);
            i.field("mirrored", yes(x.mirrored));
            i.field("hidden", yes(x.hidden));
            i.field("font", format!("{:?}", x.font));
            i.field("barcode", format!("{:?}", x.barcode));
            i.field("inverted", format!("{:?}", x.inverted));
            i.flags(x.flags);
            push(x.component, i);
        }
        for x in b.keepouts() {
            use tr_model::KeepoutGeom as G;
            let mut angles = Vec::new();
            let (kind, places, more) = match &x.geom {
                G::Area(s) => ("Keep-out Area", shape_points(s), ring_turns(s)),
                G::Track { start, end, width } => {
                    ("Keep-out Track", vec![*start, *end], mm_text(*width))
                }
                G::Arc {
                    center,
                    radius,
                    start_angle,
                    end_angle,
                    width,
                } => {
                    angles.push(*start_angle);
                    let more = format!(
                        "{} {} {:.2}",
                        mm_text(*radius),
                        mm_text(*width),
                        end_angle - start_angle
                    );
                    ("Keep-out Arc", vec![*center], more)
                }
            };
            let at = places.first().copied().unwrap_or_default();
            let mut i = Item::new(kind, x.id, at);
            i.places = places;
            i.angles = angles;
            i.field("size", more);
            i.field("layers", format!("{:?}", x.layers));
            i.field("restrictions", format!("{:?}", x.restrict));
            push(x.component, i);
        }
        for x in b.bodies() {
            let mut i = Item::new("3D Body", x.id, x.position);
            i.places.extend(contour_points(&x.outline));
            i.field("arcs", turns(&x.outline));
            i.angles = vec![x.rotation[2]];
            i.field("layer", self.layer(x.layer));
            i.field("side", format!("{:?}", x.side));
            i.field("model", format!("{:?}", x.model));
            i.field(
                "tilt",
                format!("{:.2}° {:.2}°", x.rotation[0], x.rotation[1]),
            );
            i.len("Z offset", x.dz);
            i.len("standoff", x.standoff);
            i.len("overall height", x.overall);
            push(x.component, i);
        }
        out
    }

    /// The polygons with their poured copper, the board cutouts and the dimensions: objects no component owns.
    fn areas(&self) -> Vec<Item> {
        let b = self.b;
        let mut hatch: HashMap<tr_model::PolygonId, usize> = HashMap::new();
        for t in b.tracks() {
            if let Some(p) = t.pour {
                *hatch.entry(p).or_default() += 1;
            }
        }
        let mut out = Vec::new();
        for x in b.polygons() {
            let mut i = Item::new("Polygon", x.id, extent(&x.outline).min);
            i.name = x.name.clone();
            let outline = ring(&x.outline);
            i.places = contour_points(&outline);
            i.field("name", x.name.clone());
            i.field("layer", self.layer(x.layer));
            i.field("net", self.net(x.net));
            i.field("arcs", turns(&outline));
            let s = &x.settings;
            i.field("fill mode", format!("{:?}", s.fill));
            i.field("pour order", s.priority.to_string());
            i.field("pour over", s.pour_over().label());
            i.field("remove dead copper", yes(s.remove_dead_copper));
            i.field("smallest island", format!("{}", s.min_island_area));
            i.len("smallest neck", s.min_neck);
            i.field("neck from the rules", yes(s.neck_from_rule));
            i.len("arc tolerance", s.arc_tolerance);
            i.len("outline width", s.outline_width);
            i.field("connection", format!("{:?}", s.connect));
            i.field("clearance", s.clearance.map(mm_text).unwrap_or_default());
            i.field("shelved", yes(x.shelved));
            i.field("ignore violations", yes(x.ignore_violations));
            i.flags(x.flags);
            i.field(POURED, poured(x, hatch.get(&x.id).copied().unwrap_or(0)));
            out.push(i);
        }
        for (id, c) in b.board_cutouts() {
            // a cutout stored as a region is compared with the regions
            if b.regions().iter().any(|r| ObjectId::from(r.id) == id) {
                continue;
            }
            let mut i = Item::new("Board Cutout", id, extent(c).min);
            let c = ring(c);
            i.places = contour_points(&c);
            i.field("arcs", turns(&c));
            out.push(i);
        }
        for (n, d) in b.dimensions().iter().enumerate() {
            let at = d.lines.first().map(|l| l.start);
            let at = at.or(d.text.as_ref().map(|t| t.position));
            let mut i = Item::new("Dimension", ObjectId(0), at.unwrap_or_default());
            i.id = ObjRef::Dimension(n);
            i.name = d.text.as_ref().map(|t| t.text.clone()).unwrap_or_default();
            i.places = d.lines.iter().flat_map(|l| [l.start, l.end]).collect();
            i.field("layer", self.layer(d.layer));
            i.field("kind", d.kind.to_string());
            i.field("text", i.name.clone());
            let widths: Vec<_> = d.lines.iter().map(|l| to_refeda(l.width)).collect();
            i.field("line widths", format!("{widths:?}"));
            if let Some(t) = &d.text {
                i.places.push(t.position);
                i.angles = vec![t.rotation];
                i.len("text height", t.height);
                i.len("text stroke", t.stroke_width);
                i.field("font", format!("{:?}", t.font));
            }
            out.push(i);
        }
        out
    }
}

/// Field of a polygon that says what its copper is, compared only ([`OPAQUE`]).
const POURED: &str = "poured copper";
/// Fields whose values mean nothing to a reader: only "changed" is told.
const OPAQUE: &[&str] = &[
    POURED,
    "arcs",
    "land outline",
    "size",
    "restrictions",
    "connection",
    "mask sides",
    "hole offset and tolerance",
    "diameter by layer",
    "fill mode",
    "font",
    "barcode",
    "inverted",
    "model",
    "line widths",
];

/// The poured copper of a polygon as a value: its number of pieces, hatch lines and corners.
fn poured(p: &tr_model::Polygon, hatch: usize) -> String {
    let Some(f) = &p.fill else {
        return format!("none {hatch}");
    };
    format!("{} {hatch} {:x}", f.len(), digest(f))
}

/// The fields that differ; a value that means nothing to a reader is only said to have changed.
fn differing(a: &Item, b: &Item) -> Vec<Detail> {
    let mut out = Vec::new();
    for (k, va) in &a.fields {
        let vb = b.field_of(k);
        if va == vb {
            continue;
        }
        out.push(if OPAQUE.contains(k) {
            Detail::said(format!("{k} changed"))
        } else {
            Detail::of(*k, va.clone(), vb)
        });
    }
    for (k, vb) in &b.fields {
        if !vb.is_empty() && !a.fields.iter().any(|(n, _)| n == k) {
            out.push(Detail::of(*k, "", vb.clone()));
        }
    }
    out
}

/// How the place of a paired object differs.
fn place_details(a: &Item, b: &Item) -> Vec<Detail> {
    let mut out = Vec::new();
    let swapped = |x: &Item, y: &Item| {
        let (x, y) = (x.place_key(), y.place_key());
        x.len() == 2 && y.len() == 2 && x[0] == y[1] && x[1] == y[0]
    };
    if a.kind == "Track" && swapped(a, b) {
        // the same track written from its other end
        return out;
    }
    if a.places.len() != b.places.len() {
        out.push(Detail::said("outline changed"));
    } else if a.place_key() != b.place_key() {
        let d = apart(b.at, a.at);
        let whole = (a.places.iter().zip(&b.places)).all(|(p, q)| close(apart(*q, *p), d));
        // the lengths of two edges beside each other: a rectangle that keeps them was turned
        let edges = |i: &Item| {
            let len = |k: usize| {
                let d = apart(i.places[k + 1], i.places[k]);
                to_mm(d.x).hypot(to_mm(d.y))
            };
            let (p, q) = (len(0), len(1));
            (p.min(q), p.max(q))
        };
        let turned = || {
            let ((p, q), (r, s)) = (edges(a), edges(b));
            let tol = to_mm(2 * TOL);
            (p - r).abs() <= tol && (q - s).abs() <= tol
        };
        if whole {
            out.push(moved(a.at, b.at));
        } else if a.kind == "Fill" && a.places.len() == 4 && turned() {
            out.push(Detail::said("rotated"));
        } else if a.ends.len() == 2 {
            out.push(Detail::said("end moved"));
        } else {
            out.push(Detail::said("outline changed"));
        }
    }
    if a.angle_key() != b.angle_key() {
        out.push(Detail::said("rotated"));
    }
    out
}

/// Pairs of the free objects `a` (old) and `b` (new), as indices into `b`.
fn pair_items(a: &[Item], b: &[Item]) -> Vec<Option<usize>> {
    let mut to: Vec<Option<usize>> = vec![None; a.len()];
    let mut used = vec![false; b.len()];

    // 1. the same object at the same place
    type Exact<'x> = (
        &'x str,
        Vec<(i64, i64)>,
        Vec<i64>,
        &'x [(&'static str, String)],
    );
    fn exact(i: &Item) -> Exact<'_> {
        (i.kind, i.place_key(), i.angle_key(), &i.fields)
    }
    let mut same: HashMap<Exact, Vec<usize>> = HashMap::new();
    for (j, x) in b.iter().enumerate().rev() {
        same.entry(exact(x)).or_default().push(j);
    }
    for (i, x) in a.iter().enumerate() {
        if let Some(j) = same.get_mut(&exact(x)).and_then(Vec::pop) {
            to[i] = Some(j);
            used[j] = true;
        }
    }
    // 2.–6. weaker and weaker keys, each only where one object is left with it on both sides
    type Key<'k> = &'k dyn Fn(&Item) -> Option<String>;
    let keys: [Key; 6] = [
        // the same place and layer: a track with another width or net, a pad with another shape
        &|i| {
            let mut p = i.place_key();
            if i.ends.len() == 2 && i.places.len() == 2 {
                p.sort_unstable();
            }
            Some(format!("{}{:?}{}", i.kind, p, i.field_of("layer")))
        },
        // its own name: polygons, pads, texts, dimensions
        &|i| {
            let named = matches!(i.kind, "Polygon" | "Pad" | "Text" | "Dimension");
            (named && !i.name.is_empty())
                .then(|| format!("{}|{}|{}", i.kind, i.name, i.field_of("layer")))
        },
        // an area whose lower left corner stayed where it was
        &|i| {
            let area = i.ends.is_empty();
            area.then(|| format!("{}{:?}{}", i.kind, near(i.at), i.field_of("layer")))
        },
        // the first / the second end stayed where it was
        &|i| {
            let e = i.ends.first()?;
            Some(end_key(i, *e))
        },
        &|i| {
            let e = i.ends.get(1)?;
            Some(end_key(i, *e))
        },
        // moved: nothing else is left with these values
        &|i| Some(format!("{}{:?}", i.kind, i.fields)),
    ];
    for key in keys {
        let mut m: HashMap<String, (Vec<usize>, Vec<usize>)> = HashMap::new();
        for (i, x) in a.iter().enumerate().filter(|(i, _)| to[*i].is_none()) {
            if let Some(k) = key(x) {
                m.entry(k).or_default().0.push(i);
            }
        }
        for (j, x) in b.iter().enumerate().filter(|(j, _)| !used[*j]) {
            if let Some(k) = key(x) {
                m.entry(k).or_default().1.push(j);
            }
        }
        for (x, y) in m.into_values() {
            if let ([i], [j]) = (&x[..], &y[..]) {
                to[*i] = Some(*j);
                used[*j] = true;
            }
        }
    }
    to
}

fn end_key(i: &Item, end: Point) -> String {
    let e = near(end);
    format!(
        "{}{e:?}{}|{}",
        i.kind,
        i.field_of("layer"),
        i.field_of("net")
    )
}

fn difference(change: Change, i: &Item) -> Difference {
    Difference {
        change,
        kind: i.kind.to_string(),
        name: i.name.clone(),
        details: Vec::new(),
        old: (change == Change::Removed).then_some(i.id),
        new: (change == Change::Added).then_some(i.id),
        at: Some(i.at),
    }
}

fn compare_items(a: &[Item], b: &[Item], out: &mut Vec<Difference>) {
    let to = pair_items(a, b);
    let mut used = vec![false; b.len()];
    for (x, j) in a.iter().zip(&to) {
        let Some(j) = *j else {
            out.push(difference(Change::Removed, x));
            continue;
        };
        used[j] = true;
        let y = &b[j];
        let mut details = place_details(x, y);
        details.extend(differing(x, y));
        if !details.is_empty() {
            let mut d = difference(Change::Changed, y);
            d.name = x.name.clone();
            d.details = details;
            d.old = Some(x.id);
            d.new = Some(y.id);
            out.push(d);
        }
    }
    for (y, _) in b.iter().zip(&used).filter(|(_, u)| !**u) {
        out.push(difference(Change::Added, y));
    }
}

/// Pairs of the components: by the unique id of the schematic part, else by designator, else by footprint and place.
fn pair_components(a: &Board, b: &Board) -> Vec<(ComponentId, ComponentId)> {
    type Key<'k> = &'k dyn Fn(&Component) -> Option<String>;
    let keys: [Key; 3] = [
        &|c| {
            let s = c.source.as_ref()?;
            (!s.unique_id.is_empty()).then(|| s.unique_id.clone())
        },
        &|c| (!c.designator.is_empty()).then(|| c.designator.clone()),
        &|c| Some(format!("{}{:?}{:?}", c.footprint, near(c.position), c.side)),
    ];
    let mut done_a: BTreeSet<ComponentId> = BTreeSet::new();
    let mut done_b: BTreeSet<ComponentId> = BTreeSet::new();
    let mut out = Vec::new();
    for key in keys {
        let mut m: BTreeMap<String, (Vec<ComponentId>, Vec<ComponentId>)> = BTreeMap::new();
        for c in a.components().iter().filter(|c| !done_a.contains(&c.id)) {
            if let Some(k) = key(c) {
                m.entry(k).or_default().0.push(c.id);
            }
        }
        for c in b.components().iter().filter(|c| !done_b.contains(&c.id)) {
            if let Some(k) = key(c) {
                m.entry(k).or_default().1.push(c.id);
            }
        }
        for (x, y) in m.into_values() {
            if let ([x], [y]) = (&x[..], &y[..]) {
                done_a.insert(*x);
                done_b.insert(*y);
                out.push((*x, *y));
            }
        }
    }
    out
}

/// Nets that only changed their name: every pad of the old net that still exists is on one and the same net, and
/// neither name exists in the other version. (old, new)
fn renamed_nets(a: &Board, b: &Board, pairs: &[(ComponentId, ComponentId)]) -> Vec<(NetId, NetId)> {
    let mut pads: HashMap<(ComponentId, &str), Vec<Option<NetId>>> = HashMap::new();
    for p in b.pads() {
        if let Some(c) = p.component {
            pads.entry((c, &p.name)).or_default().push(p.net);
        }
    }
    let partner: HashMap<ComponentId, ComponentId> = pairs.iter().copied().collect();
    let mut votes: BTreeMap<NetId, BTreeSet<Option<NetId>>> = BTreeMap::new();
    for p in a.pads() {
        let (Some(n), Some(c)) = (p.net, p.component.and_then(|c| partner.get(&c))) else {
            continue;
        };
        if let Some(v) = pads.get(&(*c, p.name.as_str())) {
            votes.entry(n).or_default().extend(v.iter().copied());
        }
    }
    let mut out: Vec<(NetId, NetId)> = Vec::new();
    for (old, v) in votes {
        let mut v = v.into_iter();
        let (Some(Some(new)), None) = (v.next(), v.next()) else {
            continue;
        };
        let gone = a.net(old).is_some_and(|n| b.net_by_name(&n.name).is_none());
        let fresh = b.net(new).is_some_and(|n| a.net_by_name(&n.name).is_none());
        if gone && fresh {
            out.push((old, new));
        }
    }
    // two old nets on one new net were joined, not renamed
    let mut count: HashMap<NetId, usize> = HashMap::new();
    out.iter()
        .for_each(|(_, n)| *count.entry(*n).or_default() += 1);
    out.retain(|(_, n)| count[n] == 1);
    out
}

/// The parts of a component: which differ, told by kind. `place` = where a point of the old part has to be now, `turn`
/// = how much its angles have grown.
fn compare_parts(
    a: &[Item],
    b: &[Item],
    place: &dyn Fn(Point) -> Point,
    turn: Angle,
) -> Vec<Detail> {
    let at_place = |x: &Item, y: &Item| {
        let n = x.places.len();
        // the corners of a rectangle count from another one when it was turned
        let from = if x.kind == "Fill" { n.max(1) } else { 1 };
        n == y.places.len()
            && (0..from).any(|k| {
                let there = y.places.iter().cycle().skip(k);
                (x.places.iter().zip(there)).all(|(p, q)| close(place(*p), *q))
            })
            && x.angles.len() == y.angles.len()
            && x.angles.iter().zip(&y.angles).all(|(p, q)| {
                let d = (p + turn - q).rem_euclid(360.0);
                d.min(360.0 - d) <= ANGLE_TOL
            })
    };
    let same =
        |x: &Item, y: &Item| at_place(x, y) && (x.fields == y.fields || differing(x, y).is_empty());

    type Group<'x> = (Vec<&'x Item>, Vec<&'x Item>);
    let mut groups: BTreeMap<(&str, &str), Group> = BTreeMap::new();
    // pads and the component's own strings have names, the rest is told apart by place only
    fn key(i: &Item) -> (&'static str, &str) {
        (
            i.kind,
            if matches!(i.kind, "Pad" | "Text") {
                &i.name
            } else {
                ""
            },
        )
    }
    a.iter()
        .for_each(|x| groups.entry(key(x)).or_default().0.push(x));
    b.iter()
        .for_each(|x| groups.entry(key(x)).or_default().1.push(x));
    let mut out = Vec::new();
    // A logo has thousands of nameless parts, so each looks only at the parts that can be the same: those in its cell
    // of the plane or a cell beside it.
    let cell = |i: &Item, old: bool| -> (i64, i64) {
        let p = match &i.places[..] {
            [p, _, q, _] if i.kind == "Fill" => halfway(*p, *q),
            v => v.first().copied().unwrap_or_default(),
        };
        let p = if old { place(p) } else { p };
        const SIZE: Coord = 2 * TOL;
        (p.x.div_euclid(SIZE), p.y.div_euclid(SIZE))
    };
    for ((kind, name), (va, vb)) in groups {
        let mut cells: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (k, y) in vb.iter().enumerate() {
            cells.entry(cell(y, false)).or_default().push(k);
        }
        let mut left = vec![true; vb.len()];
        let mut rest: Vec<&Item> = Vec::new();
        for x in va {
            let (cx, cy) = cell(x, true);
            let near = (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (cx + dx, cy + dy)));
            let keys: Vec<(i64, i64)> = near.collect();
            let hit = (keys.iter())
                .filter_map(|c| cells.get(c)?.iter().find(|k| same(x, vb[**k])).copied())
                .min();
            let Some(hit) = hit else {
                rest.push(x);
                continue;
            };
            left[hit] = false;
            for c in &keys {
                if let Some(c) = cells.get_mut(c) {
                    c.retain(|k| *k != hit);
                }
            }
        }
        let vb: Vec<&Item> = (vb.into_iter().zip(left))
            .filter_map(|(y, left)| left.then_some(y))
            .collect();
        if rest.is_empty() && vb.is_empty() {
            continue;
        }
        let part = format!("{} {name}", kind.to_lowercase());
        let part = part.trim();
        if name.is_empty() {
            let (r, n) = (rest.len(), vb.len());
            out.push(Detail::said(if r == n {
                format!("{part}: {n} changed")
            } else {
                format!("{part}: {r} replaced by {n}")
            }));
            continue;
        }
        let both = rest.len().min(vb.len());
        for (x, y) in rest.iter().zip(&vb) {
            if !at_place(x, y) {
                out.push(Detail::said(format!("{part} moved")));
            }
            for mut d in differing(x, y) {
                d.what = format!("{part} {}", d.what);
                out.push(d);
            }
        }
        rest[both..]
            .iter()
            .for_each(|_| out.push(Detail::said(format!("{part} removed"))));
        vb[both..]
            .iter()
            .for_each(|_| out.push(Detail::said(format!("{part} added"))));
    }
    out
}

fn component_details(a: &Component, b: &Component) -> Vec<Detail> {
    let mut out = Vec::new();
    if near(a.position) != near(b.position) {
        out.push(moved(a.position, b.position));
    }
    if centideg(a.rotation) != centideg(b.rotation) {
        out.push(Detail::of(
            "rotation",
            format!("{:.2}°", a.rotation),
            format!("{:.2}°", b.rotation),
        ));
    }
    let mut text = |k: &str, x: String, y: String| {
        if x != y {
            out.push(Detail::of(k, x, y));
        }
    };
    text("side", format!("{:?}", a.side), format!("{:?}", b.side));
    text("designator", a.designator.clone(), b.designator.clone());
    text("comment", a.comment.clone(), b.comment.clone());
    text("footprint", a.footprint.clone(), b.footprint.clone());
    text("library", a.library.clone(), b.library.clone());
    text("locked", yes(a.locked).into(), yes(b.locked).into());
    text("height", mm_text(a.height), mm_text(b.height));
    text("type", format!("{:?}", a.kind), format!("{:?}", b.kind));
    type Params = BTreeMap<String, String>;
    let own = |c: &Component| -> Params {
        let user = c.user_parameters.iter().flatten().cloned();
        c.parameters.clone().into_iter().chain(user).collect()
    };
    let (pa, pb) = (own(a), own(b));
    for k in pa.keys().chain(pb.keys()).collect::<BTreeSet<_>>() {
        let get = |p: &Params| p.get(k).cloned().unwrap_or_default();
        text(k, get(&pa), get(&pb));
    }
    out
}

/// Named groups (nets, classes): what is only in one version, and what has other members.
fn by_name(
    kind: &str,
    a: BTreeMap<String, String>,
    b: BTreeMap<String, String>,
    out: &mut Vec<Difference>,
) {
    let mut push = |change, name: &str, details| {
        out.push(Difference {
            change,
            kind: kind.to_string(),
            name: name.to_string(),
            details,
            old: None,
            new: None,
            at: None,
        })
    };
    for (n, x) in &a {
        match b.get(n) {
            None => push(Change::Removed, n, Vec::new()),
            Some(y) if x == y => {}
            Some(y) => {
                let d = Detail::of("members", x.as_str(), y.as_str());
                push(Change::Changed, n, vec![d]);
            }
        }
    }
    for n in b.keys().filter(|n| !a.contains_key(*n)) {
        push(Change::Added, n, Vec::new());
    }
}

/// Everything of the board that is no object on it.
fn settings(a: &Side, b: &Side, renamed: &[(NetId, NetId)], out: &mut Vec<Difference>) {
    let row = |kind: &str, details: Vec<Detail>, at: Option<Point>, r: Option<ObjRef>| Difference {
        change: Change::Changed,
        kind: kind.into(),
        name: String::new(),
        details,
        old: r,
        new: r,
        at,
    };
    // the outline
    let ends = |s: &Side| {
        let c = ring(s.b.outline());
        let p: Vec<_> = contour_points(&c).into_iter().map(near).collect();
        (p, turns(&c))
    };
    if ends(a) != ends(b) {
        let size = |s: &Side| {
            let r = extent(s.b.outline());
            if r.is_empty() {
                "none".to_string()
            } else {
                let d = apart(r.max, r.min);
                format!("{:.3} × {:.3} mm", to_mm(d.x), to_mm(d.y))
            }
        };
        let (x, y) = (size(a), size(b));
        let d = if x == y {
            Detail::said("shape changed")
        } else {
            Detail::of("size", x, y)
        };
        let at = extent(b.b.outline());
        out.push(row(
            "Board Outline",
            vec![d],
            (!at.is_empty()).then(|| halfway(at.min, at.max)),
            Some(ObjRef::Board(Board::OUTLINE_ID)),
        ));
    }
    if near(a.b.origin()) != near(b.b.origin()) {
        let d = vec![moved(a.b.origin(), b.b.origin())];
        out.push(row("Board Origin", d, Some(b.b.origin()), None));
    }
    let unit = |s: &Side| if s.b.shows_mil() { "mil" } else { "mm" };
    if unit(a) != unit(b) {
        let d = vec![Detail::of("unit", unit(a), unit(b))];
        out.push(row("Board", d, None, None));
    }
    stack(a.b, b.b, out);

    // the nets: renamed ones first, they are neither removed nor added
    let mut old: BTreeMap<String, String> = Default::default();
    let mut new: BTreeMap<String, String> = Default::default();
    for (s, m, side) in [(a, &mut old, 0), (b, &mut new, 1)] {
        for n in s.b.nets() {
            let told = |(x, y): &(NetId, NetId)| [*x, *y][side] == n.id;
            if !renamed.iter().any(told) {
                m.insert(n.name.clone(), String::new());
            }
        }
    }
    by_name("Net", old, new, out);
    for (x, y) in renamed {
        let name = |s: &Side, n: NetId| s.b.net(n).map(|n| n.name.clone()).unwrap_or_default();
        let (x, y) = (name(a, *x), name(b, *y));
        let mut d = row("Net", vec![Detail::of("name", x.clone(), y)], None, None);
        d.name = x;
        out.push(d);
    }

    let list = |mut v: Vec<String>| {
        v.sort();
        v.join(", ")
    };
    let classes = |s: &Side| {
        let of = |c: &tr_model::NetClass| {
            let nets = c.nets.iter().map(|n| s.net(Some(*n))).collect();
            (c.name.clone(), list(nets))
        };
        s.b.net_classes().iter().map(of).collect()
    };
    by_name("Net Class", classes(a), classes(b), out);
    let parts = |s: &Side| {
        let c = s.b.component_classes().iter();
        c.map(|c| (c.name.clone(), list(c.members.clone())))
            .collect()
    };
    by_name("Component Class", parts(a), parts(b), out);
    for (kind, of) in [
        (
            "Differential Pair Class",
            Board::diff_pair_classes as fn(&Board) -> &[tr_model::DiffPairClass],
        ),
        ("Polygon Class", Board::polygon_classes),
    ] {
        let get = |s: &Side| {
            let c = of(s.b).iter();
            c.map(|c| (c.name.clone(), list(c.members.clone())))
                .collect()
        };
        by_name(kind, get(a), get(b), out);
    }
    let pairs = |s: &Side| {
        let of = |p: &tr_model::DiffPair| {
            let nets = format!("{}, {}", s.net(Some(p.positive)), s.net(Some(p.negative)));
            (p.name.clone(), nets)
        };
        s.b.diff_pairs().iter().map(of).collect()
    };
    by_name("Differential Pair", pairs(a), pairs(b), out);
    rules(a.b, b.b, out);
}

/// Keys every record of a board has; they say nothing about a rule.
const RULE_NOISE: &[&str] = &[
    "SELECTION",
    "LAYER",
    "LOCKED",
    "POLYGONOUTLINE",
    "USERROUTED",
    "KEEPOUT",
    "UNIONINDEX",
    "UNIQUEID",
];

/// The design rules by name (rules of one name by their order), with a detail per value of the record that differs.
fn rules(a: &Board, b: &Board, out: &mut Vec<Difference>) {
    type Values = BTreeMap<String, String>;
    let of = |b: &Board| -> BTreeMap<(String, usize), Values> {
        let mut m = BTreeMap::new();
        let mut count: HashMap<&str, usize> = HashMap::new();
        for r in b.rules().iter().filter(|r| !r.is_derived()) {
            let mut v: Values = (r.raw.iter())
                .map(|(k, v)| (k.to_ascii_uppercase(), v.clone()))
                .filter(|(k, _)| !RULE_NOISE.contains(&k.as_str()))
                .collect();
            if r.raw.is_empty() {
                // a rule without a record of the file: the typed values
                let scopes = format!("{:?} / {:?}", r.scope1, r.scope2);
                v.insert("ENABLED".into(), r.enabled.to_string());
                v.insert("PRIORITY".into(), r.priority.to_string());
                v.insert("SCOPES".into(), scopes);
                v.insert("VALUES".into(), format!("{:?}", r.kind));
            }
            let nth = count.entry(&r.name).or_default();
            m.insert((r.name.clone(), *nth), v);
            *nth += 1;
        }
        m
    };
    let (old, new) = (of(a), of(b));
    for name in old.keys().chain(new.keys()).collect::<BTreeSet<_>>() {
        let (change, details) = match (old.get(name), new.get(name)) {
            (Some(x), Some(y)) => {
                let mut d = Vec::new();
                for k in x.keys().chain(y.keys()).collect::<BTreeSet<_>>() {
                    let get = |v: &Values| v.get(k).cloned().unwrap_or_default();
                    if get(x) != get(y) {
                        d.push(Detail::of(k.as_str(), get(x), get(y)));
                    }
                }
                if d.is_empty() {
                    continue;
                }
                (Change::Changed, d)
            }
            (Some(_), None) => (Change::Removed, Vec::new()),
            _ => (Change::Added, Vec::new()),
        };
        out.push(Difference {
            change,
            kind: "Design Rule".into(),
            name: name.0.clone(),
            details,
            old: None,
            new: None,
            at: None,
        });
    }
}

/// The layer stack: one difference with a detail per layer that differs.
fn stack(a: &Board, b: &Board, out: &mut Vec<Difference>) {
    let (sa, sb) = (a.stackup(), b.stackup());
    if sa == sb {
        return;
    }
    let mut d = Vec::new();
    let mut text = |k: &str, x: String, y: String| {
        if x != y {
            d.push(Detail::of(k, x, y));
        }
    };
    text(
        "copper layers",
        sa.copper_count().to_string(),
        sb.copper_count().to_string(),
    );
    text(
        "board thickness",
        mm_text(sa.board_thickness()),
        mm_text(sb.board_thickness()),
    );
    let entry = |e: Option<&StackEntry>| match e {
        None => String::new(),
        Some(StackEntry::Copper {
            name,
            kind,
            thickness,
            plane_net,
            ..
        }) => {
            let net = plane_net.as_deref().unwrap_or_default();
            format!("{name} ({kind:?} {} {net})", mm_text(*thickness))
        }
        Some(StackEntry::Dielectric {
            name,
            kind,
            thickness,
            dk,
            df,
            material,
        }) => format!(
            "{name} ({kind:?} {} {material} {dk} {df})",
            mm_text(*thickness)
        ),
    };
    for i in 0..sa.entries.len().max(sb.entries.len()) {
        text(
            &format!("layer {}", i + 1),
            entry(sa.entries.get(i)),
            entry(sb.entries.get(i)),
        );
    }
    let mech = |s: &tr_model::Stackup| {
        let v: Vec<String> = s
            .mechanical
            .iter()
            .map(|(n, t)| format!("{n} {t}"))
            .collect();
        v.join(", ")
    };
    text("mechanical layers", mech(sa), mech(sb));
    if d.is_empty() {
        d.push(Detail::said("layer settings changed"));
    }
    out.push(Difference {
        change: Change::Changed,
        kind: "Layer Stack".into(),
        name: String::new(),
        details: d,
        old: None,
        new: None,
        at: None,
    });
}

/// The pairs whose component changed sides.
fn crossed<'a>(
    a: &'a Board,
    b: &'a Board,
    pairs: &'a [(ComponentId, ComponentId)],
) -> impl Iterator<Item = (&'a Component, &'a Component)> {
    let of = |(x, y): &(ComponentId, ComponentId)| Some((a.component(*x)?, b.component(*y)?));
    pairs
        .iter()
        .filter_map(of)
        .filter(|(x, y)| x.side != y.side)
}

/// The old board with every component that changed sides flipped, turned and moved to where it is now (`None`: there
/// is none), and the components that lie too far away for that.
fn turned_over(
    a: &Board,
    b: &Board,
    pairs: &[(ComponentId, ComponentId)],
) -> (Option<Board>, BTreeSet<ComponentId>) {
    let mut unknown = BTreeSet::new();
    let mut over: Option<BoardBuilder> = None;
    for (x, y) in crossed(a, b, pairs) {
        let parts = a.component_parts(x.id);
        if !(bounds::fits(x) && bounds::fits(y) && bounds::fits(&parts)) {
            unknown.insert(x.id);
            continue;
        }
        let over = over.get_or_insert_with(|| BoardBuilder::from_board(a.clone()));
        over.flip_component(x.id, x.position.x);
        let turn = y.rotation - over.board().component(x.id).map_or(0.0, |c| c.rotation);
        over.rotate_component(x.id, x.position, turn);
        over.translate(x.id, y.position - x.position);
    }
    (over.map(BoardBuilder::build), unknown)
}

/// Compare the version `a` (old) of a board with the version `b` (new).
pub fn boards(a: &Board, b: &Board) -> Vec<Difference> {
    let mut out = Vec::new();
    let pairs = pair_components(a, b);
    let renamed = renamed_nets(a, b, &pairs);
    let (mut sa, sb) = (Side::new(a), Side::new(b));
    for (old, new) in &renamed {
        sa.net_names.insert(*old, sb.net(Some(*new)));
    }
    let (mut ia, mut ib) = (sa.items(), sb.items());
    let (over, unknown) = turned_over(a, b, &pairs);
    if let Some(over) = &over {
        // a part that went to the other side is compared as it looks there
        let mut s = Side::new(over);
        s.net_names = sa.net_names.clone();
        let mut there = s.items();
        for x in crossed(a, b, &pairs).map(|(x, _)| x.id) {
            ia.insert(Some(x), there.remove(&Some(x)).unwrap_or_default());
        }
    }

    let mut done: (BTreeSet<ComponentId>, BTreeSet<ComponentId>) = Default::default();
    for (x, y) in pairs {
        done.0.insert(x);
        done.1.insert(y);
        let (Some(cx), Some(cy)) = (a.component(x), b.component(y)) else {
            continue;
        };
        let mut details = component_details(cx, cy);
        let (px, py) = (ia.remove(&Some(x)), ib.remove(&Some(y)));
        let (px, py) = (px.unwrap_or_default(), py.unwrap_or_default());
        if unknown.contains(&x) {
            details.push(Detail::said(
                "its parts are not compared: a place is outside the coordinate range",
            ));
        } else if cx.side != cy.side {
            details.extend(compare_parts(&px, &py, &|p| p, 0.0));
        } else {
            let turn = cy.rotation - cx.rotation;
            let place = |p: Point| {
                if turn == 0.0 && cx.position == cy.position {
                    return p;
                }
                let d = apart(p, cx.position).rotated(Point::ORIGIN, turn);
                let (x, y) = (cy.position.x, cy.position.y);
                Point::new(d.x.saturating_add(x), d.y.saturating_add(y))
            };
            details.extend(compare_parts(&px, &py, &place, turn));
        }
        if !details.is_empty() {
            out.push(Difference {
                change: Change::Changed,
                kind: "Component".into(),
                name: cx.designator.clone(),
                details,
                old: Some(ObjRef::Board(x.into())),
                new: Some(ObjRef::Board(y.into())),
                at: Some(cy.position),
            });
        }
    }
    for (board, done, change) in [(a, &done.0, Change::Removed), (b, &done.1, Change::Added)] {
        for c in board.components().iter().filter(|c| !done.contains(&c.id)) {
            let r = Some(ObjRef::Board(c.id.into()));
            out.push(Difference {
                change,
                kind: "Component".into(),
                name: c.designator.clone(),
                details: Vec::new(),
                old: r.filter(|_| change == Change::Removed),
                new: r.filter(|_| change == Change::Added),
                at: Some(c.position),
            });
        }
    }
    let free = |side: &Side, items: &mut HashMap<Option<ComponentId>, Vec<Item>>| {
        let mut v = items.remove(&None).unwrap_or_default();
        v.extend(side.areas());
        v
    };
    let (fa, fb) = (free(&sa, &mut ia), free(&sb, &mut ib));
    compare_items(&fa, &fb, &mut out);
    settings(&sa, &sb, &renamed, &mut out);
    sorted(out)
}
