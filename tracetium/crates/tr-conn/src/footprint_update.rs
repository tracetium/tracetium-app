//! The footprints on a board against the footprints of their libraries: which parts were placed from another state of
//! the library, and the exchange. A part keeps its place, turn, side, strings, parameters and nets, as when the
//! schematic gives it another footprint.
use crate::sync::{swap_footprint, Footprint, FootprintSource};
use std::collections::{BTreeMap, HashMap};
use tr_model::pcb::{HoleKind, Pad, PadShape, PadShapeKind};
use tr_model::shape::{arc_sweep, Contour, Shape};
use tr_model::units::{Coord, UNITS_PER_MM};
use tr_model::{Board, BoardBuilder, BodyModel, ComponentId, PadStack, Point, Rect, TextRole};

/// Two lengths this close are the same: a turned part is rounded to the length grid of its file.
const SAME: Coord = UNITS_PER_MM / 300;

/// What of a footprint differs from its library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FootprintPart {
    Pads,
    /// Solder mask and paste of the pads.
    Masks,
    Vias,
    /// Lines, arcs, fills, regions and free texts.
    Drawing,
    /// The 3D bodies and models.
    Model,
}

/// A part whose footprint is not the one of its library.
#[derive(Debug, Clone, PartialEq)]
pub struct Outdated {
    pub component: ComponentId,
    pub designator: String,
    pub footprint: String,
    /// The library the footprint was found in: another one than the part names when that one is not there.
    pub library: String,
    /// What differs, in order, each kind once.
    pub differences: Vec<FootprintPart>,
    /// Why the footprint cannot be exchanged (`None`: it can).
    pub blocked: Option<String>,
}

/// The parts of a board against their libraries.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Comparison {
    pub outdated: Vec<Outdated>,
    /// Parts whose footprint is as in the library.
    pub same: usize,
    /// Why a footprint could not be compared, and the designators of its parts.
    pub missing: BTreeMap<String, Vec<String>>,
}

/// One object of a footprint.
#[derive(Debug, Clone)]
struct Item {
    part: FootprintPart,
    /// What must be equal.
    key: String,
    /// The lengths that may differ by [`SAME`].
    at: Vec<Coord>,
    /// Outlines, whose points may differ by [`SAME`]; an outline may start at any of its corners and run either way.
    outlines: Vec<Vec<Point>>,
}

fn lengths(r: Rect) -> Vec<Coord> {
    vec![r.min.x, r.min.y, r.max.x, r.max.y]
}

/// An angle as two lengths, so that 0° and 360° are the same: a hundredth of a degree is [`SAME`].
fn direction(degrees: f64) -> [Coord; 2] {
    let r = SAME as f64 * 18_000.0 / std::f64::consts::PI;
    let (s, c) = degrees.to_radians().sin_cos();
    [(r * c).round() as Coord, (r * s).round() as Coord]
}

/// The corners of a closed outline, with the point halfway along every arc.
fn corners(c: &Contour) -> Vec<Point> {
    let v = &c.vertices;
    let mut out = Vec::with_capacity(v.len());
    for (i, a) in v.iter().enumerate() {
        out.push(a.p);
        if let Some(arc) = a.arc {
            let half = arc_sweep(arc.center, a.p, v[(i + 1) % v.len()].p, arc.ccw) / 2.0;
            out.push(a.p.rotated(arc.center, half.to_degrees()));
        }
    }
    out
}

fn outlines(s: &Shape) -> Vec<Vec<Point>> {
    let all = std::iter::once(&s.outer).chain(&s.holes);
    all.map(corners).collect()
}

/// The shape of a pad on one layer, turned as the pad is.
fn add_shape(item: &mut Item, layer: &str, shape: &PadShape, rotation: f64) {
    match shape {
        PadShape::Simple {
            kind,
            size_x,
            size_y,
            offset,
        } => {
            item.key += &format!(" {layer} {kind:?}");
            let o = offset.rotated(Point::ORIGIN, rotation);
            item.at.extend([*size_x, *size_y, o.x, o.y]);
            // half a turn gives the same shape, unless single corners are cut
            item.at.extend(match kind {
                PadShapeKind::Round if size_x == size_y => [0, 0],
                PadShapeKind::Chamfered { .. } => direction(rotation),
                _ => direction(2.0 * rotation),
            });
        }
        PadShape::Custom { shape } => {
            item.key += &format!(" {layer} custom");
            let turn = |p: Point| p.rotated(Point::ORIGIN, rotation);
            let all = outlines(shape).into_iter();
            item.outlines
                .extend(all.map(|o| o.into_iter().map(turn).collect()));
        }
    }
}

fn pad_item(p: &Pad) -> Item {
    let mut item = Item {
        part: FootprintPart::Pads,
        key: p.name.clone(),
        at: vec![p.position.x, p.position.y],
        outlines: Vec::new(),
    };
    match &p.stack {
        PadStack::Smd { layer, shape } => {
            add_shape(&mut item, &format!("{layer:?}"), shape, p.rotation);
        }
        PadStack::Through {
            top,
            mid,
            bottom,
            per_layer,
            ..
        } => {
            for (layer, shape) in [("top", top), ("mid", mid), ("bottom", bottom)] {
                add_shape(&mut item, layer, shape, p.rotation);
            }
            for (layer, shape) in per_layer {
                add_shape(&mut item, &layer.to_string(), shape, p.rotation);
            }
        }
    }
    if let Some(h) = &p.hole {
        let o = h.offset.rotated(Point::ORIGIN, p.rotation);
        item.at.extend([h.diameter, o.x, o.y]);
        let kind = match h.kind {
            HoleKind::Round => "round",
            HoleKind::Square => "square",
            HoleKind::Slot { length, rotation } => {
                item.at.push(length);
                item.at.extend(direction(2.0 * (p.rotation + rotation)));
                "slot"
            }
        };
        item.key += &format!(" hole {kind} plated {}", h.plated);
    }
    item
}

/// The objects of every component of `b`. The designator and comment strings belong to the board, not to the footprint.
fn items(b: &Board) -> HashMap<ComponentId, Vec<Item>> {
    let mut out: HashMap<ComponentId, Vec<Item>> = HashMap::new();
    let mut put = |c: Option<ComponentId>, item: Item| {
        if let Some(c) = c {
            out.entry(c).or_default().push(item);
        }
    };
    for p in b.pads().iter() {
        put(p.component, pad_item(p));
        let mask = Item {
            part: FootprintPart::Masks,
            key: format!(
                "{} {:?} {:?} {:?}",
                p.name,
                p.solder_mask,
                p.paste_mask,
                p.mask_sides()
            ),
            at: Vec::new(),
            outlines: Vec::new(),
        };
        put(p.component, mask);
    }
    for r in b.regions().iter() {
        let region = Item {
            part: FootprintPart::Drawing,
            key: format!("region {:?} {:?}", r.layer, r.kind),
            at: vec![r.cavity_height],
            outlines: outlines(&r.shape),
        };
        put(r.component, region);
    }
    for f in b.fills().iter() {
        // the turned corners: a turn keeps the box of a square
        let fill = Item {
            part: FootprintPart::Drawing,
            key: format!("fill {:?}", f.layer),
            at: Vec::new(),
            outlines: vec![corners(&f.contour())],
        };
        put(f.component, fill);
    }
    for x in b.bodies().iter() {
        let mut item = Item {
            part: FootprintPart::Model,
            key: format!("{:?} {:?}", x.layer, x.side),
            at: vec![x.position.x, x.position.y, x.dz, x.standoff, x.overall],
            outlines: Vec::new(),
        };
        match &x.model {
            BodyModel::Step { model_id } => {
                item.key += &format!(" {model_id}");
                // as directions: 0.004° and 0.006° are the same turn, 359.996° and 0° too
                item.at
                    .extend(x.rotation.iter().flat_map(|r| direction(*r)));
            }
            BodyModel::Extruded => {
                item.key += " extruded";
                item.outlines.push(corners(&x.outline));
            }
        }
        put(x.component, item);
    }
    let mut add = |c, part, key: String, at: Vec<Coord>| {
        let outlines = Vec::new();
        put(
            c,
            Item {
                part,
                key,
                at,
                outlines,
            },
        );
    };
    for v in b.vias().iter() {
        let key = format!(
            "{}-{} {:?} {} {}",
            v.from, v.to, v.solder_mask, v.tented_top, v.tented_bottom
        );
        // the land on every spanned layer, so that a size on another layer is a change
        let mut at = vec![v.position.x, v.position.y, v.hole];
        let span = v.from.min(v.to)..=v.from.max(v.to);
        at.extend(span.filter_map(|k| v.diameter_on(k)));
        add(v.component, FootprintPart::Vias, key, at);
    }
    for t in b.tracks().iter() {
        let at = vec![t.start.x, t.start.y, t.end.x, t.end.y, t.width];
        let key = format!("track {:?}", t.layer);
        add(t.component, FootprintPart::Drawing, key, at);
    }
    for a in b.arcs().iter() {
        let mut at = lengths(a.bbox());
        at.extend([a.center.x, a.center.y, a.radius, a.width]);
        let key = format!("arc {:?}", a.layer);
        add(a.component, FootprintPart::Drawing, key, at);
    }
    for t in b.texts().iter().filter(|t| t.role == TextRole::Free) {
        let key = format!("text {:?} {}", t.layer, t.text);
        let mut at = vec![t.position.x, t.position.y, t.height, t.stroke_width];
        at.extend(direction(t.rotation));
        add(t.component, FootprintPart::Drawing, key, at);
    }
    out
}

fn near(a: Coord, b: Coord) -> bool {
    a.abs_diff(b) <= SAME as u64
}

/// The same outline, wherever it starts and whichever way it runs.
fn same_outline(a: &[Point], b: &[Point]) -> bool {
    let n = a.len();
    let at = |p: &Point, q: &Point| near(p.x, q.x) && near(p.y, q.y);
    n == b.len()
        && (n == 0
            || (0..n).any(|s| {
                (0..n).all(|i| at(&a[i], &b[(s + i) % n]))
                    || (0..n).all(|i| at(&a[i], &b[(s + n - i) % n]))
            }))
}

fn same_item(a: &Item, b: &Item) -> bool {
    (a.part, &a.key) == (b.part, &b.key)
        && a.at.len() == b.at.len()
        && a.at.iter().zip(&b.at).all(|(x, y)| near(*x, *y))
        && a.outlines.len() == b.outlines.len()
        && a.outlines
            .iter()
            .zip(&b.outlines)
            .all(|(x, y)| same_outline(x, y))
}

/// The kinds in which two footprints differ.
fn differences(old: &[Item], new: &[Item]) -> Vec<FootprintPart> {
    let mut left: Vec<&Item> = new.iter().collect();
    let mut out = Vec::new();
    for a in old {
        match left.iter().position(|b| same_item(a, b)) {
            Some(k) => {
                left.swap_remove(k);
            }
            None => out.push(a.part),
        }
    }
    out.extend(left.into_iter().map(|b| b.part));
    out.sort();
    out.dedup();
    // the mask of a pad that came or went is no change of its own
    let pads = |v: &[Item]| v.iter().filter(|i| i.part == FootprintPart::Pads).count();
    if pads(old) != pads(new) {
        out.retain(|p| *p != FootprintPart::Masks);
    }
    out
}

/// The footprints of `lib` by name and library, each asked for once.
struct Asked<'a> {
    lib: &'a dyn FootprintSource,
    seen: HashMap<(String, String), Result<Footprint, String>>,
}

impl<'a> Asked<'a> {
    fn new(lib: &'a dyn FootprintSource) -> Asked<'a> {
        Asked {
            lib,
            seen: HashMap::new(),
        }
    }

    fn get(&mut self, name: &str, library: &str) -> &Result<Footprint, String> {
        self.seen
            .entry((name.to_string(), library.to_string()))
            .or_insert_with(|| self.lib.find(name, library))
    }
}

/// Compares every part of `board` with the footprint of its name in `lib`. Nothing is changed.
pub fn compare(board: &Board, lib: &dyn FootprintSource) -> Comparison {
    let mut out = Comparison::default();
    let mut asked = Asked::new(lib);
    let mut b = BoardBuilder::from_board(board.clone());
    let mut swapped = Vec::new();
    for c in board.components().iter() {
        let fp = match asked.get(&c.footprint, &c.library) {
            Ok(fp) => fp,
            Err(why) => {
                let list = out.missing.entry(why.clone()).or_default();
                list.push(c.designator.clone());
                continue;
            }
        };
        let gone: Vec<&str> = board
            .pads_of(c.id)
            .filter(|p| p.net.is_some() && !fp.parts.pads.iter().any(|q| q.name == p.name))
            .map(|p| p.name.as_str())
            .collect();
        let blocked = (!gone.is_empty()).then(|| {
            let list = gone.join(", ");
            format!("the library footprint has no pad {list}, which has a net on the board")
        });
        let library = fp.component.library.clone();
        if let Some(id) = swap_footprint(&mut b, c.id, fp, &c.footprint, &c.library) {
            swapped.push((c, id, blocked, library));
        }
    }
    let (old, new) = (items(board), items(&b.build()));
    let of = |m: &'_ HashMap<ComponentId, Vec<Item>>, c| m.get(&c).cloned().unwrap_or_default();
    for (c, id, blocked, library) in swapped {
        let differences = differences(&of(&old, c.id), &of(&new, id));
        if differences.is_empty() {
            out.same += 1;
            continue;
        }
        out.outdated.push(Outdated {
            component: c.id,
            designator: c.designator.clone(),
            footprint: c.footprint.clone(),
            library,
            differences,
            blocked,
        });
    }
    out
}

/// Gives `components` the footprints of `lib`; the new ids of the parts that were exchanged. A part whose footprint is
/// not in `lib` stays as it is.
pub fn update(
    b: &mut BoardBuilder,
    components: &[ComponentId],
    lib: &dyn FootprintSource,
) -> Vec<ComponentId> {
    let mut asked = Asked::new(lib);
    let mut out = Vec::new();
    for id in components {
        let Some(c) = b.board().component(*id).cloned() else {
            continue;
        };
        if let Ok(fp) = asked.get(&c.footprint, &c.library) {
            out.extend(swap_footprint(b, *id, fp, &c.footprint, &c.library));
        }
    }
    out
}
