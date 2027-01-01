//! `.kicad_pcb` → [`tr_model::Board`].
//!
//! Board coordinates in the file: millimetres, X right, **Y down**. Model: 10 pm integers, **Y up**:
//! `y_model = −y_file` (exact; a board has no page flip). Angles: the file's degrees are counter-clockwise on the
//! screen, and so are the model's – the value is taken as it is.
//!
//! Footprints: the children of a footprint (pads, graphics, texts) carry positions relative to the footprint's
//! `at`, not yet rotated; pad and text angles already include the footprint's rotation (OBSERVED: a footprint at
//! 180° holds pads `(at x y 180)`). A footprint on the back side stores its children already mirrored (OBSERVED:
//! the same library footprint on `B.Cu` has every local Y negated), so one rule places everything:
//! `world = at + R(angle) · (x, −y)`. The model keeps absolute positions.
//!
//! Every model object remembers the list it came from ([`Link`]) so that a later save can patch exactly that list.
//! Lists without a model object are counted in [`BoardFile::kept`] and stay in the file untouched; things that
//! are read in a simplified form are counted in [`BoardFile::approximated`].

use crate::num::{decimal, mm_to_coord};
use crate::pcb_stack::{read_stackup, BoardThickness};
use crate::range::{reach, MAX_REACH};
use crate::sexpr::{Doc, Node, ParseError};
use std::collections::{BTreeMap, HashMap};
use tr_model::units::{Coord, Point, UNITS_PER_MM};
use tr_model::{
    Board, BoardBuilder, ComponentId, ComponentKind, ConnectStyle, Contour, Expansion, Hole,
    HoleKind, KeepoutGeom, Layer, LayerSet, NetId, ObjectId, PadShape, PadShapeKind, PourSettings,
    RegionKind, Shape, Side, TextRole, Vertex,
};

/// Where a model object lives in the file: index into the root list's items, and for a footprint's child the
/// index into the footprint list's items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Root(u32),
    InFootprint(u32, u32),
}

/// One row of the `layers` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerRow {
    pub ordinal: u32,
    /// Canonical name (`F.Cu`, `Edge.Cuts` …) – what every other list of the file uses.
    pub name: String,
    /// `signal`, `power`, `mixed`, `jumper` or `user`.
    pub kind: String,
    pub user_name: Option<String>,
    /// The model layer, `None` when the model has no place for it.
    pub layer: Option<Layer>,
}

#[derive(Debug)]
pub struct BoardFile {
    /// The file, every byte.
    pub doc: Doc,
    /// `(version N)`.
    pub version: u32,
    pub board: Board,
    /// Model object → its list.
    pub links: Vec<(ObjectId, Link)>,
    pub layers: Vec<LayerRow>,
    /// Root-level lists that have no model object (kind → count): kept in the file untouched.
    pub kept: Vec<(String, usize)>,
    /// What was read in a simplified form (what → count), for the open report and the tests.
    pub approximated: Vec<(String, usize)>,
    /// What of the layer stack-up is not in the file or could not be used, and what the model has instead: one
    /// sentence each, for the user. Empty when the whole stack-up came from the file.
    pub stack_notes: Vec<String>,
}

#[derive(Debug)]
pub enum ReadError {
    Parse(ParseError),
    /// Not a board of this format (root list name found).
    NotBoard(String),
    /// Written by a release older than 6.0 (version token found).
    TooOld(u32),
    /// A position or size beyond [`crate::range::MAX_COORD`] (the sentence which one).
    OutOfRange(String),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadError::Parse(e) => write!(f, "{e}"),
            ReadError::OutOfRange(e) => write!(f, "the file is damaged – {e}"),
            ReadError::NotBoard(r) => {
                write!(f, "not a KiCad board (the file starts with \"{r}\")")
            }
            ReadError::TooOld(v) => write!(
                f,
                "this board was written by KiCad 5 or older (format {v}) – open and save it once in KiCad 6 or newer, then open it here"
            ),
        }
    }
}

impl std::error::Error for ReadError {}

/// Oldest board format read (the 6.0 release wrote 20211014; shipped 6.0 demo files carry 20210424 and later).
pub const MIN_PCB_VERSION: u32 = 20_210_424;

/// The model's mechanical layer number of a non-copper layer the model has no own kind for (fixed table – the
/// file's layer is always found by NAME, never by this number).
pub fn mechanical_number(name: &str) -> Option<u16> {
    Some(match name {
        "Edge.Cuts" => 1,
        "Margin" => 2,
        "Dwgs.User" => 3,
        "Cmts.User" => 4,
        "Eco1.User" => 5,
        "Eco2.User" => 6,
        "F.Adhes" => 7,
        "B.Adhes" => 8,
        "F.Fab" => 13,
        "B.Fab" => 14,
        "F.CrtYd" => 15,
        "B.CrtYd" => 16,
        _ => {
            let n: u16 = name.strip_prefix("User.")?.parse().ok()?;
            if !(1..=45).contains(&n) {
                return None;
            }
            16 + n
        }
    })
}

/// Position of a copper layer name in the stack: `F.Cu` first, `In<n>.Cu` by n, `B.Cu` last.
fn copper_rank(name: &str) -> Option<u32> {
    match name {
        "F.Cu" => Some(0),
        "B.Cu" => Some(u32::MAX),
        _ => name
            .strip_prefix("In")?
            .strip_suffix(".Cu")?
            .parse::<u32>()
            .ok(),
    }
}

struct Layers {
    rows: Vec<LayerRow>,
    by_name: HashMap<String, Layer>,
    copper: u8,
}

impl Layers {
    fn read(root: &Node, src: &str) -> Layers {
        let mut rows: Vec<LayerRow> = Vec::new();
        if let Some(t) = root.child(src, "layers") {
            for r in t.args() {
                let (Some(ord), Some(name)) = (r.head(src), r.arg(src, 0)) else {
                    continue;
                };
                rows.push(LayerRow {
                    ordinal: ord.parse().unwrap_or(0),
                    name: name.into_owned(),
                    kind: r.arg(src, 1).map(|k| k.into_owned()).unwrap_or_default(),
                    user_name: r.arg(src, 2).map(|k| k.into_owned()),
                    layer: None,
                });
            }
        }
        if rows.is_empty() {
            // a file without the table: the two outer copper layers
            for (o, n) in [(0, "F.Cu"), (31, "B.Cu")] {
                rows.push(LayerRow {
                    ordinal: o,
                    name: n.into(),
                    kind: "signal".into(),
                    user_name: None,
                    layer: None,
                });
            }
        }
        let mut cu: Vec<(u32, String)> = rows
            .iter()
            .filter_map(|r| copper_rank(&r.name).map(|k| (k, r.name.clone())))
            .collect();
        cu.sort();
        let copper = cu.len().clamp(1, 255) as u8;
        let mut by_name = HashMap::new();
        for (i, (_, n)) in cu.iter().enumerate() {
            by_name.insert(n.clone(), Layer::Copper(i.min(254) as u8));
        }
        for (n, l) in [
            ("F.SilkS", Layer::Overlay(Side::Top)),
            ("B.SilkS", Layer::Overlay(Side::Bottom)),
            ("F.Paste", Layer::Paste(Side::Top)),
            ("B.Paste", Layer::Paste(Side::Bottom)),
            ("F.Mask", Layer::SolderMask(Side::Top)),
            ("B.Mask", Layer::SolderMask(Side::Bottom)),
        ] {
            by_name.insert(n.to_string(), l);
        }
        for r in &mut rows {
            if !by_name.contains_key(&r.name) {
                if let Some(m) = mechanical_number(&r.name) {
                    by_name.insert(r.name.clone(), Layer::Mechanical(m));
                }
            }
            r.layer = by_name.get(&r.name).copied();
        }
        Layers {
            rows,
            by_name,
            copper,
        }
    }
    fn get(&self, name: &str) -> Option<Layer> {
        self.by_name
            .get(name)
            .copied()
            .or_else(|| mechanical_number(name).map(Layer::Mechanical))
    }
    fn of(&self, n: &Node, src: &str) -> Option<Layer> {
        self.get(&n.child(src, "layer")?.arg(src, 0)?)
    }
}

/// Footprint placement: `world = at + R(angle) · (x, −y)`.
#[derive(Clone, Copy)]
struct Frame {
    at: Point,
    /// (sin, cos) of the footprint angle; exact for multiples of 90°.
    sc: (f64, f64),
    root: bool,
}

impl Frame {
    const ROOT: Frame = Frame {
        at: Point::ORIGIN,
        sc: (0.0, 1.0),
        root: true,
    };
    fn new(at: Point, angle: f64) -> Frame {
        let a = angle.rem_euclid(360.0);
        let sc = if a == 0.0 {
            (0.0, 1.0)
        } else if a == 90.0 {
            (1.0, 0.0)
        } else if a == 180.0 {
            (0.0, -1.0)
        } else if a == 270.0 {
            (-1.0, 0.0)
        } else {
            a.to_radians().sin_cos()
        };
        Frame {
            at,
            sc,
            root: false,
        }
    }
    /// File point (x, y in model units, Y still down) → model point.
    fn pt(&self, x: Coord, y: Coord) -> Point {
        if self.root {
            return Point::new(x, -y);
        }
        let (s, c) = self.sc;
        let (lx, ly) = (x as f64, -y as f64);
        Point::new(
            self.at.x + reach(lx * c - ly * s),
            self.at.y + reach(lx * s + ly * c),
        )
    }
}

struct Reader<'a> {
    src: &'a str,
    b: BoardBuilder,
    layers: Layers,
    nets: HashMap<u32, NetId>,
    links: Vec<(ObjectId, Link)>,
    approx: BTreeMap<String, usize>,
    /// Board outline pieces from `Edge.Cuts`.
    edge: Vec<Edge>,
}

/// One piece of the board outline.
#[derive(Clone, Copy, Debug)]
struct Edge {
    a: Point,
    b: Point,
    /// (centre, counter-clockwise from a to b)
    arc: Option<(Point, bool)>,
}

fn xy(n: &Node, src: &str) -> Option<(Coord, Coord)> {
    Some((mm_to_coord(&n.arg(src, 0)?)?, mm_to_coord(&n.arg(src, 1)?)?))
}

fn mm_child(n: &Node, src: &str, name: &str) -> Option<Coord> {
    mm_to_coord(&n.child(src, name)?.arg(src, 0)?)
}

/// Centre, radius and direction of the arc through three model points; `None` when they lie on one line.
/// Computed relative to the start point, so the size of the coordinates does not cost precision.
pub fn arc_three(s: Point, m: Point, e: Point) -> Option<(Point, Coord, bool)> {
    let (bx, by) = ((m.x - s.x) as f64, (m.y - s.y) as f64);
    let (cx, cy) = ((e.x - s.x) as f64, (e.y - s.y) as f64);
    let d = 2.0 * (bx * cy - by * cx);
    if d.abs() < 1.0 {
        return None;
    }
    let (b2, c2) = (bx * bx + by * by, cx * cx + cy * cy);
    let ux = (cy * b2 - by * c2) / d;
    let uy = (bx * c2 - cx * b2) / d;
    let r = (ux * ux + uy * uy).sqrt();
    // so flat that it is a straight line at any size a board can have
    if r > MAX_REACH as f64 {
        return None;
    }
    // cross of (m − s) and (e − m): positive = counter-clockwise turn
    let ccw = bx * (cy - by) - by * (cx - bx) > 0.0;
    Some((Point::new(s.x + reach(ux), s.y + reach(uy)), reach(r), ccw))
}

fn angle_of(c: Point, p: Point) -> f64 {
    ((p.y - c.y) as f64)
        .atan2((p.x - c.x) as f64)
        .to_degrees()
        .rem_euclid(360.0)
}

impl<'a> Reader<'a> {
    fn note(&mut self, what: &str) {
        *self.approx.entry(what.to_string()).or_default() += 1;
    }

    /// `(net 3 "GND")`, `(net 3)` or, in the newest files, `(net "GND")`.
    fn net(&mut self, n: &Node) -> Option<NetId> {
        let c = n.child(self.src, "net")?;
        let a0 = c.arg(self.src, 0)?;
        let is_number = c.args().first().is_some_and(|x| {
            x.raw(self.src)
                .is_some_and(|r| !r.starts_with('"') && r.parse::<u32>().is_ok())
        });
        if is_number {
            let id: u32 = a0.parse().ok()?;
            if let Some(k) = self.nets.get(&id) {
                return Some(*k);
            }
            let name = c.arg(self.src, 1)?;
            if id == 0 || name.is_empty() {
                return None;
            }
            let k = self.b.net(&name);
            self.nets.insert(id, k);
            Some(k)
        } else if a0.is_empty() {
            None
        } else {
            Some(self.b.net(&a0))
        }
    }

    /// Stroke width: `(stroke (width w) …)` or the older `(width w)`.
    fn width(&self, n: &Node) -> Coord {
        n.child(self.src, "stroke")
            .and_then(|s| mm_child(s, self.src, "width"))
            .or_else(|| mm_child(n, self.src, "width"))
            .unwrap_or(0)
    }

    /// Is the shape filled? `(fill solid)` / `(fill yes)`; the older files have no list and fill polygons always.
    fn filled(&self, n: &Node, default: bool) -> bool {
        match n.child(self.src, "fill") {
            Some(f) => {
                let v = f.arg(self.src, 0).unwrap_or_default();
                v == "solid" || v == "yes"
            }
            None => default,
        }
    }

    fn pts(&self, n: &Node, fr: &Frame) -> Vec<Point> {
        let Some(p) = n.child(self.src, "pts") else {
            return Vec::new();
        };
        p.children(self.src, "xy")
            .filter_map(|q| xy(q, self.src))
            .map(|(x, y)| fr.pt(x, y))
            .collect()
    }

    fn track(
        &mut self,
        layer: Layer,
        a: Point,
        b: Point,
        w: Coord,
        comp: Option<ComponentId>,
        link: Link,
    ) {
        if layer == Layer::Mechanical(1) {
            self.edge.push(Edge { a, b, arc: None });
        }
        let id = self.b.add_track(layer, a, b, w, None);
        if let (Some(c), Some(t)) = (comp, self.b.track_mut(id)) {
            t.component = Some(c);
        }
        self.links.push((id.into(), link));
    }

    #[allow(clippy::too_many_arguments)]
    fn arc(
        &mut self,
        layer: Layer,
        s: Point,
        m: Point,
        e: Point,
        w: Coord,
        net: Option<NetId>,
        comp: Option<ComponentId>,
        link: Link,
    ) {
        let Some((c, r, ccw)) = arc_three(s, m, e) else {
            // three points on one line: a straight piece
            let id = self.b.add_track(layer, s, e, w, net);
            if let (Some(cm), Some(t)) = (comp, self.b.track_mut(id)) {
                t.component = Some(cm);
            }
            self.links.push((id.into(), link));
            return;
        };
        if layer == Layer::Mechanical(1) {
            self.edge.push(Edge {
                a: s,
                b: e,
                arc: Some((c, ccw)),
            });
        }
        let (a0, a1) = if ccw {
            (angle_of(c, s), angle_of(c, e))
        } else {
            (angle_of(c, e), angle_of(c, s))
        };
        let id = self.b.add_arc(layer, c, r, a0, a1, w, net);
        if let (Some(cm), Some(t)) = (comp, self.b.arc_mut(id)) {
            t.component = Some(cm);
        }
        self.links.push((id.into(), link));
    }

    /// `gr_*` / `fp_*` graphics.
    fn graphic(&mut self, n: &Node, kind: &str, fr: &Frame, comp: Option<ComponentId>, link: Link) {
        let src = self.src;
        let Some(layer) = self.layers.of(n, src) else {
            self.note("graphic on a layer the model has no place for");
            return;
        };
        let w = self.width(n);
        let p = |name: &str| {
            n.child(src, name)
                .and_then(|c| xy(c, src))
                .map(|(x, y)| fr.pt(x, y))
        };
        match kind {
            "line" => {
                if let (Some(a), Some(b)) = (p("start"), p("end")) {
                    self.track(layer, a, b, w, comp, link);
                }
            }
            "arc" => match (p("start"), p("mid"), p("end")) {
                (Some(s), Some(m), Some(e)) => self.arc(layer, s, m, e, w, None, comp, link),
                (Some(c), None, Some(s)) => {
                    // the older form: (start = centre) (end = first point) (angle = sweep, clockwise positive)
                    let sweep = n
                        .child(src, "angle")
                        .and_then(|a| a.arg(src, 0))
                        .and_then(|a| decimal(&a))
                        .unwrap_or(0.0);
                    let rot = |deg: f64| s.rotated(c, deg);
                    self.arc(
                        layer,
                        s,
                        rot(-sweep / 2.0),
                        rot(-sweep),
                        w,
                        None,
                        comp,
                        link,
                    );
                }
                _ => {}
            },
            "circle" => {
                if let (Some(c), Some(e)) = (p("center"), p("end")) {
                    let r = reach(((e.x - c.x) as f64).hypot((e.y - c.y) as f64));
                    if self.filled(n, false) {
                        let id = self.b.add_region(
                            layer,
                            Shape::new(Contour::circle(c, r + w / 2)),
                            RegionKind::Copper,
                            None,
                        );
                        if let (Some(cm), Some(t)) = (comp, self.b.region_mut(id)) {
                            t.component = Some(cm);
                        }
                        self.links.push((id.into(), link));
                    } else {
                        let id = self.b.add_arc(layer, c, r, 0.0, 360.0, w, None);
                        if let (Some(cm), Some(t)) = (comp, self.b.arc_mut(id)) {
                            t.component = Some(cm);
                        }
                        self.links.push((id.into(), link));
                    }
                    if layer == Layer::Mechanical(1) {
                        let (a, b) = (Point::new(c.x + r, c.y), Point::new(c.x - r, c.y));
                        self.edge.push(Edge {
                            a,
                            b,
                            arc: Some((c, true)),
                        });
                        self.edge.push(Edge {
                            a: b,
                            b: a,
                            arc: Some((c, true)),
                        });
                    }
                }
            }
            "rect" | "poly" => {
                let pts: Vec<Point> = if kind == "rect" {
                    // the corners in the file frame first: a rotated footprint turns the rectangle
                    match (
                        n.child(src, "start").and_then(|c| xy(c, src)),
                        n.child(src, "end").and_then(|c| xy(c, src)),
                    ) {
                        (Some((x0, y0)), Some((x1, y1))) => {
                            vec![fr.pt(x0, y0), fr.pt(x1, y0), fr.pt(x1, y1), fr.pt(x0, y1)]
                        }
                        _ => Vec::new(),
                    }
                } else {
                    self.pts(n, fr)
                };
                if pts.len() < 2 {
                    return;
                }
                if self.filled(n, kind == "poly" && n.child(src, "stroke").is_none())
                    && pts.len() >= 3
                {
                    let id = self.b.add_region(
                        layer,
                        Shape::new(Contour::from_points(pts.iter().copied())),
                        RegionKind::Copper,
                        None,
                    );
                    if let (Some(cm), Some(t)) = (comp, self.b.region_mut(id)) {
                        t.component = Some(cm);
                    }
                    self.links.push((id.into(), link));
                    if layer == Layer::Mechanical(1) {
                        for i in 0..pts.len() {
                            self.edge.push(Edge {
                                a: pts[i],
                                b: pts[(i + 1) % pts.len()],
                                arc: None,
                            });
                        }
                    }
                } else {
                    for i in 0..pts.len() {
                        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
                        self.track(layer, a, b, w, comp, link);
                    }
                }
            }
            "curve" => {
                let c = self.pts(n, fr);
                if c.len() == 4 {
                    self.note("bezier curve drawn as 16 straight pieces");
                    let at = |t: f64| {
                        let u = 1.0 - t;
                        let f = |a: Coord, b: Coord, cc: Coord, d: Coord| {
                            (u * u * u * a as f64
                                + 3.0 * u * u * t * b as f64
                                + 3.0 * u * t * t * cc as f64
                                + t * t * t * d as f64)
                                .round() as Coord
                        };
                        Point::new(
                            f(c[0].x, c[1].x, c[2].x, c[3].x),
                            f(c[0].y, c[1].y, c[2].y, c[3].y),
                        )
                    };
                    let mut prev = c[0];
                    for i in 1..=16 {
                        let q = if i == 16 { c[3] } else { at(i as f64 / 16.0) };
                        self.track(layer, prev, q, w, comp, link);
                        prev = q;
                    }
                }
            }
            _ => {}
        }
    }

    /// `gr_text` / `fp_text` / a footprint `property` with a position.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        n: &Node,
        value: &str,
        fr: &Frame,
        comp: Option<ComponentId>,
        role: TextRole,
        hidden: bool,
        link: Link,
    ) {
        let src = self.src;
        let Some(layer) = self.layers.of(n, src) else {
            return;
        };
        let Some(at) = n.child(src, "at") else {
            return;
        };
        let Some((x, y)) = xy(at, src) else { return };
        let angle = at.arg(src, 2).and_then(|a| decimal(&a)).unwrap_or(0.0);
        let eff = n.child(src, "effects");
        let font = eff.and_then(|e| e.child(src, "font"));
        let (h, wd) = font
            .and_then(|f| f.child(src, "size"))
            .and_then(|s| xy(s, src))
            .unwrap_or((UNITS_PER_MM, UNITS_PER_MM));
        let thick = font
            .and_then(|f| mm_child(f, src, "thickness"))
            .unwrap_or(h / 8);
        let just = eff.and_then(|e| e.child(src, "justify"));
        let jf = |w: &str| just.is_some_and(|j| j.has_flag(src, w));
        let mirrored = jf("mirror");
        // The file's anchor is the middle of the text unless `justify` says otherwise; the model's anchor is the
        // lower left corner of the first line. The width of the drawn text is not known here (it depends on the
        // font), so the corner is estimated from the character count – positions are close, not exact.
        let chars = value.lines().next().unwrap_or("").chars().count() as f64;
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
        let anchor = fr.pt(x, y);
        let pos = Point::new(
            anchor.x + reach(dx * c - dy * s),
            anchor.y + reach(dx * s + dy * c),
        );
        self.note("text anchor estimated from the character count");
        let id = self.b.add_text(layer, pos, h, value);
        if let Some(t) = self.b.text_mut(id) {
            t.stroke_width = thick;
            t.rotation = angle.rem_euclid(360.0);
            t.mirrored = mirrored;
            t.component = comp;
            t.role = role;
            t.hidden = hidden;
        }
        self.links.push((id.into(), link));
    }

    /// The model layers a pad's `(layers …)` names, and whether it has a mask / paste opening per side.
    fn pad_layers(&self, n: &Node) -> (Vec<Layer>, bool, bool) {
        let src = self.src;
        let mut out = Vec::new();
        let (mut mask, mut paste) = (false, false);
        let Some(l) = n.child(src, "layers") else {
            return (out, mask, paste);
        };
        for a in l.args() {
            let Some(name) = a.value(src) else { continue };
            match name.as_ref() {
                "*.Cu" => out.push(Layer::MultiLayer),
                "F&B.Cu" => {
                    out.push(Layer::Copper(0));
                    out.push(Layer::Copper(self.layers.copper - 1));
                }
                "*.Mask" => mask = true,
                "*.Paste" => paste = true,
                other => {
                    if other.ends_with(".Mask") {
                        mask = true;
                    } else if other.ends_with(".Paste") {
                        paste = true;
                    }
                    if let Some(x) = self.layers.get(other) {
                        out.push(x);
                    }
                }
            }
        }
        (out, mask, paste)
    }

    fn pad(&mut self, n: &Node, fr: &Frame, comp: Option<ComponentId>, link: Link) {
        let src = self.src;
        let name = n.arg(src, 0).unwrap_or_default().into_owned();
        let kind = n.arg(src, 1).unwrap_or_default().into_owned();
        let shape = n.arg(src, 2).unwrap_or_default().into_owned();
        let Some(at) = n.child(src, "at") else { return };
        let Some((x, y)) = xy(at, src) else { return };
        let angle = at.arg(src, 2).and_then(|a| decimal(&a)).unwrap_or(0.0);
        let pos = fr.pt(x, y);
        let (sx, sy) = n
            .child(src, "size")
            .and_then(|s| xy(s, src))
            .unwrap_or((0, 0));
        let drill = n.child(src, "drill");
        // (drill d) | (drill oval w h) with an optional (offset x y): the copper shape's shift from the hole
        let offset = drill
            .and_then(|d| d.child(src, "offset"))
            .and_then(|o| xy(o, src))
            .map(|(ox, oy)| Point::new(ox, -oy))
            .unwrap_or(Point::ORIGIN);
        let ratio = |name: &str| {
            n.child(src, name)
                .and_then(|r| r.arg(src, 0))
                .and_then(|r| decimal(&r))
        };
        let pct = |r: f64| (r * 200.0).round().clamp(0.0, 100.0) as u8;
        let shape_kind = match shape.as_str() {
            "circle" | "oval" => PadShapeKind::Round,
            "rect" => PadShapeKind::Rect,
            "roundrect" => {
                let chamfer = ratio("chamfer_ratio").unwrap_or(0.0);
                let corners = n.child(src, "chamfer").map(|c| {
                    let f = |w: &str, bit: u8| if c.has_flag(src, w) { bit } else { 0 };
                    f("top_left", 1)
                        | f("top_right", 2)
                        | f("bottom_left", 4)
                        | f("bottom_right", 8)
                });
                match corners {
                    Some(bits) if bits != 0 && chamfer > 0.0 => {
                        if ratio("roundrect_rratio").unwrap_or(0.0) > 0.0 {
                            self.note(
                                "pad with rounded and chamfered corners read as chamfered only",
                            );
                        }
                        PadShapeKind::Chamfered {
                            chamfer_pct: pct(chamfer),
                            corners: bits,
                        }
                    }
                    _ => PadShapeKind::RoundedRect {
                        radius_pct: pct(ratio("roundrect_rratio").unwrap_or(0.25)),
                    },
                }
            }
            "trapezoid" => {
                self.note("trapezoid pad read as its rectangle");
                PadShapeKind::Rect
            }
            "custom" => {
                self.note("custom pad read as its anchor shape");
                let circle = n
                    .child(src, "options")
                    .and_then(|o| o.child(src, "anchor"))
                    .is_some_and(|a| a.arg(src, 0).as_deref() == Some("circle"));
                if circle {
                    PadShapeKind::Round
                } else {
                    PadShapeKind::Rect
                }
            }
            _ => PadShapeKind::Rect,
        };
        let pshape = PadShape::Simple {
            kind: shape_kind,
            size_x: sx,
            size_y: sy,
            offset,
        };
        let net = self.net(n);
        let (layers, mask, paste) = self.pad_layers(n);
        let through = kind == "thru_hole" || kind == "np_thru_hole";
        let id = if through {
            let mut hole = Hole::round(0, kind == "thru_hole");
            if let Some(d) = drill {
                if d.has_flag(src, "oval") {
                    let w = d.arg(src, 1).and_then(|v| mm_to_coord(&v)).unwrap_or(0);
                    let h = d.arg(src, 2).and_then(|v| mm_to_coord(&v)).unwrap_or(w);
                    hole.diameter = w.min(h);
                    if w != h {
                        hole.kind = HoleKind::Slot {
                            length: w.max(h),
                            rotation: if w > h { 0.0 } else { 90.0 },
                        };
                    }
                } else {
                    hole.diameter = d.arg(src, 0).and_then(|v| mm_to_coord(&v)).unwrap_or(0);
                }
            }
            self.b.add_th_pad(comp, &name, pos, pshape, hole, net)
        } else {
            let Some(layer) = layers.iter().copied().find(|l| l.is_copper()) else {
                // an aperture on paste / mask only: no copper object in the model
                self.note("pad without copper (paste or mask aperture) not shown");
                return;
            };
            self.b.add_smd_pad(comp, &name, pos, layer, pshape, net)
        };
        let mask_margin = mm_child(n, src, "solder_mask_margin");
        let paste_margin = mm_child(n, src, "solder_paste_margin");
        let clearance = mm_child(n, src, "clearance");
        if let Some(p) = self.b.pad_mut(id) {
            p.rotation = angle.rem_euclid(360.0);
            p.solder_mask = match (mask, mask_margin) {
                (false, _) => Expansion::None,
                (true, Some(m)) => Expansion::Manual(m),
                (true, None) => Expansion::FromRules,
            };
            p.paste_mask = match (paste, paste_margin) {
                (false, _) if !through => Expansion::None,
                (_, Some(m)) => Expansion::Manual(m),
                _ => Expansion::FromRules,
            };
            p.clearance = clearance;
        }
        self.links.push((id.into(), link));
    }

    fn footprint(&mut self, n: &Node, ri: u32) {
        let src = self.src;
        let full = n.arg(src, 0).unwrap_or_default().into_owned();
        let (library, name) = match full.split_once(':') {
            Some((l, f)) => (l.to_string(), f.to_string()),
            None => (String::new(), full.clone()),
        };
        let at = n.child(src, "at");
        let (x, y) = at.and_then(|a| xy(a, src)).unwrap_or((0, 0));
        let angle = at
            .and_then(|a| a.arg(src, 2))
            .and_then(|a| decimal(&a))
            .unwrap_or(0.0);
        let pos = Point::new(x, -y);
        let side = match n.child(src, "layer").and_then(|l| l.arg(src, 0)).as_deref() {
            Some("B.Cu") => Side::Bottom,
            _ => Side::Top,
        };
        // reference / value: `(fp_text reference "R1" …)` up to 7.0, `(property "Reference" "R1" …)` from 8.0
        let mut reference = String::new();
        let mut value = String::new();
        let mut params: Vec<(String, String)> = Vec::new();
        for c in n.args() {
            match c.head(src) {
                Some("fp_text") => {
                    let v = c.arg(src, 1).unwrap_or_default().into_owned();
                    match c.arg(src, 0).as_deref() {
                        Some("reference") => reference = v,
                        Some("value") => value = v,
                        _ => {}
                    }
                }
                Some("property") => {
                    let k = c.arg(src, 0).unwrap_or_default().into_owned();
                    let v = c.arg(src, 1).unwrap_or_default().into_owned();
                    match k.as_str() {
                        "Reference" if c.child(src, "at").is_some() => reference = v,
                        "Value" if c.child(src, "at").is_some() => value = v,
                        _ => params.push((k, v)),
                    }
                }
                _ => {}
            }
        }
        let cid = self
            .b
            .add_component(&reference, &name, pos, angle.rem_euclid(360.0), side);
        let attr = n.child(src, "attr");
        let af = |w: &str| attr.is_some_and(|a| a.has_flag(src, w));
        let locked = n.has_flag(src, "locked")
            || n.child(src, "locked")
                .is_some_and(|l| l.arg(src, 0).as_deref() == Some("yes"));
        if let Some(c) = self.b.component_mut(cid) {
            c.library = library;
            c.comment = value.clone();
            c.locked = locked;
            c.kind = if af("board_only") {
                ComponentKind::Mechanical
            } else if af("exclude_from_bom") {
                ComponentKind::StandardNoBom
            } else {
                ComponentKind::Standard
            };
            for (k, v) in &params {
                c.parameters.insert(k.clone(), v.clone());
            }
            // the link to the footprint's symbol: `(path "/<sheet symbol>…/<symbol>")` – the ids of the sheet
            // symbols on the way down from the root sheet, then the symbol's own (the model's form of that path)
            if let Some(path) = n.child(src, "path").and_then(|p| p.arg(src, 0)) {
                if !path.is_empty() {
                    c.source = Some(tr_model::SourceLink {
                        unique_id: path.replace('/', "\\"),
                        footprint_library: c.library.clone(),
                        ..Default::default()
                    });
                }
            }
            if let Some(a) = attr {
                let words: Vec<String> = a
                    .args()
                    .iter()
                    .filter_map(|w| w.value(src).map(|v| v.into_owned()))
                    .collect();
                c.parameters.insert("KiCadAttr".into(), words.join(" "));
            }
        }
        self.links.push((cid.into(), Link::Root(ri)));
        let fr = Frame::new(pos, angle);
        for (ci, c) in n.items().iter().enumerate() {
            let link = Link::InFootprint(ri, ci as u32);
            let Some(head) = c.head(src) else { continue };
            match head {
                "pad" => self.pad(c, &fr, Some(cid), link),
                "fp_line" | "fp_arc" | "fp_circle" | "fp_rect" | "fp_poly" | "fp_curve" => {
                    self.graphic(c, &head[3..], &fr, Some(cid), link)
                }
                "fp_text" => {
                    let kind = c.arg(src, 0).unwrap_or_default().into_owned();
                    let v = c.arg(src, 1).unwrap_or_default().into_owned();
                    let role = match kind.as_str() {
                        "reference" => TextRole::Designator,
                        "value" => TextRole::Comment,
                        _ => TextRole::Free,
                    };
                    let hidden = c.has_flag(src, "hide")
                        || c.child(src, "effects")
                            .is_some_and(|e| e.has_flag(src, "hide"));
                    let v = if v == "${REFERENCE}" {
                        reference.clone()
                    } else if v == "${VALUE}" {
                        value.clone()
                    } else {
                        v
                    };
                    self.text(c, &v, &fr, Some(cid), role, hidden, link);
                }
                "property" if c.child(src, "at").is_some() => {
                    let k = c.arg(src, 0).unwrap_or_default().into_owned();
                    let v = c.arg(src, 1).unwrap_or_default().into_owned();
                    let role = match k.as_str() {
                        "Reference" => TextRole::Designator,
                        "Value" => TextRole::Comment,
                        _ => TextRole::Free,
                    };
                    let hidden = c
                        .child(src, "hide")
                        .is_some_and(|h| h.arg(src, 0).as_deref() != Some("no"))
                        || c.has_flag(src, "hide")
                        || c.child(src, "effects").is_some_and(|e| {
                            e.has_flag(src, "hide")
                                || e.child(src, "hide")
                                    .is_some_and(|h| h.arg(src, 0).as_deref() != Some("no"))
                        });
                    // only the reference and the value are drawn as the component's own strings
                    if role != TextRole::Free {
                        self.text(c, &v, &fr, Some(cid), role, hidden, link);
                    }
                }
                "zone" => self.note("zone or rule area inside a footprint not read"),
                _ => {}
            }
        }
    }

    /// A rule area on the board: one keep-out on all its copper layers.
    fn rule_area(&mut self, n: &Node, ko: &Node, ri: u32) {
        let src = self.src;
        let layers = self.zone_layers(n);
        let copper: Vec<Layer> = layers
            .into_iter()
            .map(|(_, l)| l)
            .filter(|l| l.is_copper())
            .collect();
        let restrict = crate::rule_area::restrict(ko, src);
        if restrict.components {
            self.note("rule area forbids footprints: not checked");
        }
        let Some(shape) = crate::rule_area::area(n, src) else {
            self.note("rule area without a usable outline: not checked");
            return;
        };
        let set = match copper.as_slice() {
            [] => {
                self.note("rule area without a copper layer: not checked");
                return;
            }
            [one] => LayerSet::One(*one),
            _ => LayerSet::List(copper),
        };
        let id = self.b.add_keepout(set, KeepoutGeom::Area(shape), restrict);
        self.links.push((id.into(), Link::Root(ri)));
    }

    /// The layers of a zone that the model has, with their names in the file.
    fn zone_layers(&self, n: &Node) -> Vec<(String, Layer)> {
        let src = self.src;
        let mut layers: Vec<(String, Layer)> = Vec::new();
        for key in ["layer", "layers"] {
            if let Some(l) = n.child(src, key) {
                for a in l.args() {
                    let Some(name) = a.value(src) else { continue };
                    if name == "F&B.Cu" || name == "*.Cu" {
                        for r in &self.layers.rows {
                            if let Some(x @ Layer::Copper(_)) = r.layer {
                                layers.push((r.name.clone(), x));
                            }
                        }
                    } else if let Some(x) = self.layers.get(&name) {
                        layers.push((name.into_owned(), x));
                    }
                }
            }
        }
        layers
    }

    fn zone(&mut self, n: &Node, ri: u32) {
        let src = self.src;
        if let Some(ko) = n.child(src, "keepout") {
            self.rule_area(n, ko, ri);
            return;
        }
        let net = self.net(n).or_else(|| {
            let name = n.child(src, "net_name")?.arg(src, 0)?;
            (!name.is_empty()).then(|| self.b.net(&name))
        });
        let layers = self.zone_layers(n);
        let outline: Vec<Point> = n
            .child(src, "polygon")
            .map(|p| self.pts(p, &Frame::ROOT))
            .unwrap_or_default();
        if outline.len() < 3 || layers.is_empty() {
            return;
        }
        if n.children(src, "polygon").count() > 1 {
            self.note("zone with several outlines: the first one is shown");
        }
        let mut st = PourSettings {
            priority: n
                .child(src, "priority")
                .and_then(|p| p.arg(src, 0))
                .and_then(|p| p.parse().ok())
                .unwrap_or(0),
            min_neck: mm_child(n, src, "min_thickness").unwrap_or(0),
            ..Default::default()
        };
        let fill = n.child(src, "fill");
        if let Some(cp) = n.child(src, "connect_pads") {
            st.clearance = mm_child(cp, src, "clearance");
            let mode = cp.args().iter().find_map(|a| {
                (!a.is_list())
                    .then(|| a.value(src).map(|v| v.into_owned()))
                    .flatten()
            });
            let relief = ConnectStyle::Relief {
                conductor_width: fill
                    .and_then(|f| mm_child(f, src, "thermal_bridge_width"))
                    .unwrap_or(UNITS_PER_MM / 2),
                entries: 4,
                air_gap: fill
                    .and_then(|f| mm_child(f, src, "thermal_gap"))
                    .unwrap_or(UNITS_PER_MM / 2),
            };
            st.connect = Some(match mode.as_deref() {
                Some("yes") => ConnectStyle::Direct,
                Some("no") => ConnectStyle::NoConnect,
                Some(_) => {
                    self.note("zone connection thru_hole_only read as thermal relief");
                    relief
                }
                None => relief,
            });
        }
        let name = n
            .child(src, "name")
            .and_then(|x| x.arg(src, 0))
            .map(|x| x.into_owned())
            .unwrap_or_default();
        for (lname, layer) in layers {
            let id = self.b.add_polygon(
                &name,
                layer,
                Contour::from_points(outline.iter().copied()),
                net,
                st,
            );
            // the fill as the file stores it
            let shapes: Vec<Shape> = n
                .children(src, "filled_polygon")
                .filter(|f| {
                    f.child(src, "layer")
                        .and_then(|l| l.arg(src, 0))
                        .is_none_or(|l| l == lname.as_str())
                })
                .map(|f| self.pts(f, &Frame::ROOT))
                .filter(|p| p.len() >= 3)
                .map(|p| Shape::new(Contour::from_points(p)))
                .collect();
            if let Some(p) = self.b.polygon_mut(id) {
                if !shapes.is_empty() {
                    p.fill = Some(shapes);
                }
            }
            self.links.push((id.into(), Link::Root(ri)));
        }
    }

    /// Closed loops of the `Edge.Cuts` pieces: the largest becomes the board outline, the others cut-outs.
    fn outline(&mut self) {
        const TOL: Coord = UNITS_PER_MM / 1000;
        let near = |p: Point, q: Point| (p.x - q.x).abs() <= TOL && (p.y - q.y).abs() <= TOL;
        let mut left: Vec<Edge> = std::mem::take(&mut self.edge)
            .into_iter()
            .filter(|e| e.arc.is_some() || !near(e.a, e.b))
            .collect();
        let mut loops: Vec<Contour> = Vec::new();
        let mut open = 0usize;
        while let Some(first) = left.pop() {
            let start = first.a;
            let mut verts = vec![Vertex {
                p: first.a,
                arc: first
                    .arc
                    .map(|(center, ccw)| tr_model::ArcEdge { center, ccw }),
            }];
            let mut end = first.b;
            let mut closed = near(end, start);
            while !closed {
                let Some(i) = left.iter().position(|e| near(e.a, end) || near(e.b, end)) else {
                    break;
                };
                let e = left.swap_remove(i);
                let (from, to, arc) = if near(e.a, end) {
                    (e.a, e.b, e.arc)
                } else {
                    (e.b, e.a, e.arc.map(|(c, ccw)| (c, !ccw)))
                };
                verts.push(Vertex {
                    p: from,
                    arc: arc.map(|(center, ccw)| tr_model::ArcEdge { center, ccw }),
                });
                end = to;
                closed = near(end, start);
            }
            if closed && (verts.len() >= 3 || verts.iter().any(|v| v.arc.is_some())) {
                loops.push(Contour { vertices: verts });
            } else {
                open += 1;
            }
        }
        if open > 0 {
            *self
                .approx
                .entry("board outline pieces that do not close a loop".into())
                .or_default() += open;
        }
        if loops.is_empty() {
            return;
        }
        let area = |c: &Contour| {
            let p = c.flatten(UNITS_PER_MM / 100);
            let mut a = 0.0f64;
            for i in 0..p.len() {
                let (u, v) = (p[i], p[(i + 1) % p.len()]);
                a += u.x as f64 * v.y as f64 - v.x as f64 * u.y as f64;
            }
            a.abs()
        };
        let mut best = 0;
        let mut best_a = -1.0;
        for (i, l) in loops.iter().enumerate() {
            let a = area(l);
            if a > best_a {
                best = i;
                best_a = a;
            }
        }
        let main = loops.swap_remove(best);
        self.b.outline(main);
        for l in loops {
            self.b.add_cutout(l);
        }
    }
}

/// Read a board file.
pub fn read_pcb_bytes(name: &str, bytes: Vec<u8>) -> Result<BoardFile, ReadError> {
    let doc = Doc::parse_bytes(bytes).map_err(ReadError::Parse)?;
    let src = doc.src();
    let root = doc
        .root()
        .ok_or_else(|| ReadError::NotBoard(String::new()))?;
    if !root.is(src, "kicad_pcb") {
        return Err(ReadError::NotBoard(
            root.head(src).unwrap_or_default().to_string(),
        ));
    }
    let version = root
        .prop(src, "version")
        .and_then(|v| v.parse::<u32>().ok())
        .unwrap_or(0);
    if version < MIN_PCB_VERSION {
        return Err(ReadError::TooOld(version));
    }
    crate::range::check(root, src).map_err(ReadError::OutOfRange)?;
    let layers = Layers::read(root, src);
    let total = BoardThickness::read(root, src, layers.copper);
    let thickness = total.divided;
    let mut b = BoardBuilder::new(layers.copper, thickness);
    b.name(name);
    // the stack: copper layers under the file's own names; the other layers the model shows as mechanical
    let mut stack = tr_model::Stackup::simple(layers.copper, thickness);
    let cu_names: HashMap<u8, String> = layers
        .rows
        .iter()
        .filter_map(|r| match r.layer {
            Some(Layer::Copper(i)) => Some((i, r.name.clone())),
            _ => None,
        })
        .collect();
    for e in &mut stack.entries {
        if let tr_model::StackEntry::Copper { index, name, .. } = e {
            if let Some(n) = cu_names.get(index) {
                *name = n.clone();
            }
        }
    }
    let stack_notes = read_stackup(
        root,
        src,
        |name| match layers.get(name) {
            Some(Layer::Copper(i)) => Some(i),
            _ => None,
        },
        &total,
        &mut stack,
    );
    stack.mechanical = layers
        .rows
        .iter()
        .filter_map(|r| match r.layer {
            Some(Layer::Mechanical(m)) => Some((m, r.name.clone())),
            _ => None,
        })
        .collect();
    stack.mechanical.sort();
    stack.mechanical_pairs = vec![(13, 14), (15, 16), (7, 8)];
    // Q-122: the courtyard layers (F.CrtYd / B.CrtYd → 15 / 16) are courtyard-type layers for Component Clearance
    stack.mechanical_kinds = [(15, "CourtyardTop"), (16, "CourtyardBottom")]
        .into_iter()
        .map(|(n, k)| (n, k.to_string()))
        .collect();
    b.stackup(stack);
    let mut r = Reader {
        src,
        b,
        layers,
        nets: HashMap::new(),
        links: Vec::new(),
        approx: BTreeMap::new(),
        edge: Vec::new(),
    };
    let mut kept: Vec<(String, usize)> = Vec::new();
    // the net table first: ids are used before and after it in no fixed order
    for n in root.children(src, "net") {
        if let (Some(id), Some(name)) = (
            n.arg(src, 0).and_then(|i| i.parse::<u32>().ok()),
            n.arg(src, 1),
        ) {
            if id != 0 && !name.is_empty() {
                let k = r.b.net(&name);
                r.nets.insert(id, k);
            }
        }
    }
    for (i, n) in root.items().iter().enumerate() {
        let i = i as u32;
        let Some(head) = n.head(src) else { continue };
        match head {
            "version" | "generator" | "generator_version" | "layers" | "net" | "general"
            | "paper" => {}
            "footprint" => r.footprint(n, i),
            "segment" => {
                let (Some(layer), Some(a), Some(e)) = (
                    r.layers.of(n, src),
                    n.child(src, "start").and_then(|c| xy(c, src)),
                    n.child(src, "end").and_then(|c| xy(c, src)),
                ) else {
                    continue;
                };
                let w = mm_child(n, src, "width").unwrap_or(0);
                let net = r.net(n);
                let id =
                    r.b.add_track(layer, Point::new(a.0, -a.1), Point::new(e.0, -e.1), w, net);
                let locked = n.has_flag(src, "locked");
                if let (true, Some(t)) = (locked, r.b.track_mut(id)) {
                    t.flags.locked = true;
                }
                r.links.push((id.into(), Link::Root(i)));
            }
            "arc" => {
                let p = |name: &str| {
                    n.child(src, name)
                        .and_then(|c| xy(c, src))
                        .map(|(x, y)| Point::new(x, -y))
                };
                let (Some(layer), Some(s), Some(m), Some(e)) =
                    (r.layers.of(n, src), p("start"), p("mid"), p("end"))
                else {
                    continue;
                };
                let w = mm_child(n, src, "width").unwrap_or(0);
                let net = r.net(n);
                r.arc(layer, s, m, e, w, net, None, Link::Root(i));
            }
            "via" => {
                let Some((x, y)) = n.child(src, "at").and_then(|c| xy(c, src)) else {
                    continue;
                };
                let size = mm_child(n, src, "size").unwrap_or(0);
                let drill = mm_child(n, src, "drill").unwrap_or(0);
                let net = r.net(n);
                let span: Vec<u8> = n
                    .child(src, "layers")
                    .map(|l| {
                        l.args()
                            .iter()
                            .filter_map(|a| a.value(src))
                            .filter_map(|a| match r.layers.get(&a) {
                                Some(Layer::Copper(k)) => Some(k),
                                _ => None,
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let (from, to) = match (span.iter().min(), span.iter().max()) {
                    (Some(a), Some(b)) => (*a, *b),
                    _ => (0, r.layers.copper - 1),
                };
                let id =
                    r.b.add_via_span(Point::new(x, -y), size, drill, from, to, net);
                r.links.push((id.into(), Link::Root(i)));
            }
            "zone" => r.zone(n, i),
            "gr_line" | "gr_arc" | "gr_circle" | "gr_rect" | "gr_poly" | "gr_curve" => {
                r.graphic(n, &head[3..], &Frame::ROOT, None, Link::Root(i))
            }
            "gr_text" => {
                let v = n.arg(src, 0).unwrap_or_default().into_owned();
                let hidden = n.has_flag(src, "hide");
                r.text(
                    n,
                    &v,
                    &Frame::ROOT,
                    None,
                    TextRole::Free,
                    hidden,
                    Link::Root(i),
                );
            }
            other => match kept.iter_mut().find(|(k, _)| k == other) {
                Some((_, c)) => *c += 1,
                None => kept.push((other.to_string(), 1)),
            },
        }
    }
    r.outline();
    let Reader {
        b,
        layers,
        links,
        approx,
        ..
    } = r;
    Ok(BoardFile {
        version,
        board: b.build(),
        links,
        layers: layers.rows,
        kept,
        approximated: approx.into_iter().collect(),
        stack_notes,
        doc,
    })
}
