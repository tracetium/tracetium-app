//! The footprints on a board against the footprints of their libraries: which parts were placed from another state of
//! the library, and the exchange. A part keeps its place, turn, side, strings, parameters and nets, as when the
//! schematic gives it another footprint.
use crate::sync::{swap_footprint, Footprint, FootprintSource};
use std::collections::{BTreeMap, HashMap};
use tr_model::units::{Coord, UNITS_PER_MM};
use tr_model::{Board, BoardBuilder, BodyModel, ComponentId, PadStack, Rect, TextRole};

/// Two lengths this close are the same: a turned part is rounded to the length grid of its file.
const SAME: Coord = UNITS_PER_MM / 300;

/// What of a footprint differs from its library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FootprintPart {
    Pads,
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

/// One object of a footprint: what must be equal, and the lengths that may differ by [`SAME`].
type Item = (FootprintPart, String, Vec<Coord>);

fn lengths(r: Rect) -> Vec<Coord> {
    vec![r.min.x, r.min.y, r.max.x, r.max.y]
}

/// The objects of every component of `b`. The designator and comment strings belong to the board, not to the footprint.
fn items(b: &Board) -> HashMap<ComponentId, Vec<Item>> {
    let mut out: HashMap<ComponentId, Vec<Item>> = HashMap::new();
    let mut add = |c: Option<ComponentId>, part, key: String, at: Vec<Coord>| {
        if let Some(c) = c {
            out.entry(c).or_default().push((part, key, at));
        }
    };
    for p in b.pads().iter() {
        let side = match &p.stack {
            PadStack::Smd { .. } => "smd",
            PadStack::Through { .. } => "through",
        };
        let mut at = lengths(p.bbox());
        at.extend([p.position.x, p.position.y]);
        at.push(p.hole.as_ref().map_or(0, |h| h.diameter));
        let key = format!("{} {side}", p.name);
        add(p.component, FootprintPart::Pads, key, at);
    }
    for v in b.vias().iter() {
        let key = String::new();
        add(v.component, FootprintPart::Vias, key, lengths(v.bbox()));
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
    for f in b.fills().iter() {
        let key = format!("fill {:?}", f.layer);
        let at = lengths(f.contour().bbox());
        add(f.component, FootprintPart::Drawing, key, at);
    }
    for r in b.regions().iter() {
        let key = format!("region {:?} {:?}", r.layer, r.kind);
        let at = lengths(r.shape.bbox());
        add(r.component, FootprintPart::Drawing, key, at);
    }
    for t in b.texts().iter().filter(|t| t.role == TextRole::Free) {
        let key = format!("text {:?} {}", t.layer, t.text);
        let at = vec![t.position.x, t.position.y, t.height];
        add(t.component, FootprintPart::Drawing, key, at);
    }
    for x in b.bodies().iter() {
        let key = match &x.model {
            // whole hundredths of a degree
            BodyModel::Step { model_id } => {
                let turns = x.rotation.map(|r| (r * 100.0).round().rem_euclid(36_000.0));
                format!("{model_id} {turns:?}")
            }
            BodyModel::Extruded => "extruded".into(),
        };
        let mut at = vec![x.position.x, x.position.y, x.dz, x.standoff, x.overall];
        if x.model == BodyModel::Extruded {
            at.extend(lengths(x.outline.bbox()));
        }
        add(x.component, FootprintPart::Model, key, at);
    }
    out
}

/// The kinds in which two footprints differ.
fn differences(old: &[Item], new: &[Item]) -> Vec<FootprintPart> {
    let same = |a: &Item, b: &Item| {
        (a.0, &a.1) == (b.0, &b.1)
            && a.2.len() == b.2.len()
            && a.2
                .iter()
                .zip(&b.2)
                .all(|(x, y)| x.abs_diff(*y) <= SAME as u64)
    };
    let mut left: Vec<&Item> = new.iter().collect();
    let mut out = Vec::new();
    for a in old {
        match left.iter().position(|b| same(a, b)) {
            Some(k) => {
                left.swap_remove(k);
            }
            None => out.push(a.0),
        }
    }
    out.extend(left.into_iter().map(|b| b.0));
    out.sort();
    out.dedup();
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
        if let Some(id) = swap_footprint(&mut b, c.id, fp, &c.footprint, &c.library) {
            swapped.push((c, id, blocked));
        }
    }
    let (old, new) = (items(board), items(&b.build()));
    let of = |m: &'_ HashMap<ComponentId, Vec<Item>>, c| m.get(&c).cloned().unwrap_or_default();
    for (c, id, blocked) in swapped {
        let differences = differences(&of(&old, c.id), &of(&new, id));
        if differences.is_empty() {
            out.same += 1;
            continue;
        }
        out.outdated.push(Outdated {
            component: c.id,
            designator: c.designator.clone(),
            footprint: c.footprint.clone(),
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
