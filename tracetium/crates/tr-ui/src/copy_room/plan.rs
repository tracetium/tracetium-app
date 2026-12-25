//! What a copy of one channel's layout onto the others changes.
//!
//! A channel is everything placed from one sheet symbol. The link of a component to the schematic
//! ([`tr_model::SourceLink::unique_id`]) is the path of sheet symbols down to it and then its own id, so two components
//! are the same part of two channels when what follows the path of the channel is equal. Neither order nor designator
//! nor place counts.
//!
//! In each target one component stays where it is and gives the place and the angle; everything else is arranged around
//! it as in the source. The nets of the copied tracks, arcs and vias come from the pins of the paired components.

use super::present::{Place as Spot, Present};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use tr_model::units::{file_len, file_unit, norm_deg, read_refeda, FILE_UNIT_KICAD};
use tr_model::{
    Arc, Board, BoardBuilder, Component, ComponentId, Coord, NetId, ObjectId, Point, PolygonId,
    Rect, Side, TextId, TextRole, Track, Via,
};

/// The path of sheet symbols, or what follows it.
pub type Path = Vec<String>;

/// Everything placed from one sheet symbol.
#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    pub path: Path,
    /// The name of its room or component class, else its parts.
    pub name: String,
    /// The components by what follows the path. More than one = copies on the board nobody can tell apart.
    parts: BTreeMap<Path, Vec<ComponentId>>,
    /// The corners of its room, when the board has one that holds the components.
    room: Option<Vec<Point>>,
}

/// What the window asks for.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub source: Path,
    pub targets: BTreeSet<Path>,
    /// The part everything is arranged around; None or not in a target = the one [`plan`] chooses.
    pub anchor: Option<Path>,
    pub routing: bool,
    pub texts: bool,
    /// Take the present tracks, arcs and vias of the targets away.
    pub clear: bool,
}

/// What happens to a part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status {
    /// Arranged as in the source.
    Paired,
    /// Stays, the others are arranged around it.
    Anchor,
    /// Arranged, but with another footprint than in the source.
    OtherFootprint,
    /// Locked on the board: it stays.
    Locked,
    /// Only in the source or only in the target.
    Alone,
    /// The board has more than one component with this link.
    Twice,
}

/// One line of the list: a part of the source and of the target.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub status: Status,
    pub source: String,
    pub target: String,
    /// The target has another footprint, whatever the status.
    pub other_footprint: bool,
}

/// Where a component goes.
#[derive(Debug, Clone, PartialEq)]
struct Place {
    id: ComponentId,
    at: Point,
    rotation: f64,
    side: Side,
}

/// The copy onto one channel.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Target {
    pub name: String,
    pub rows: Vec<Row>,
    /// Nets of the source whose tracks and vias are not copied: the pins do not say which net it is in the target.
    pub no_net: Vec<String>,
    places: Vec<Place>,
    texts: Vec<(TextId, Point, f64)>,
    tracks: Vec<Track>,
    arcs: Vec<Arc>,
    vias: Vec<Via>,
    remove: BTreeSet<ObjectId>,
}

impl Target {
    pub fn count(&self, status: Status) -> usize {
        self.rows.iter().filter(|r| r.status == status).count()
    }

    /// Components that are arranged.
    pub fn arranged(&self) -> usize {
        self.places.len()
    }

    /// Tracks, arcs and vias that are added.
    pub fn added(&self) -> usize {
        self.tracks.len() + self.arcs.len() + self.vias.len()
    }

    /// Tracks, arcs and vias that go.
    pub fn removed(&self) -> usize {
        self.remove.len()
    }
}

/// The copies, one for each target.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plan {
    pub targets: Vec<Target>,
}

/// The steps of a link: the sheet symbols, then the component.
fn steps(c: &Component) -> Path {
    let link = c.source.as_ref().map_or("", |s| s.unique_id.as_str());
    let steps = link.split(['\\', '/']).filter(|s| !s.is_empty());
    steps.map(str::to_string).collect()
}

/// The rooms of the board: name, the component class it holds, corners.
fn rooms(b: &Board) -> Vec<(String, String, Vec<Point>)> {
    let kind = |r: &&tr_model::Rule| {
        let kind = r.param("RULEKIND").unwrap_or_default();
        kind.eq_ignore_ascii_case("RoomDefinition")
    };
    let room = |r: &tr_model::Rule| {
        let scope = r.scope_text(1)?;
        let open = scope.to_ascii_lowercase().find("incomponentclass(")?;
        let class = scope.get(open..)?.split('\'').nth(1)?;
        let length = |key: String| {
            let text = r.param(&key)?.trim().strip_suffix("mil")?;
            read_refeda(text.trim().parse::<f64>().ok()? * 10_000.0)
        };
        let corner = |n: usize| {
            let (x, y) = (length(format!("VX{n}"))?, length(format!("VY{n}"))?);
            Some(Point::new(x, y))
        };
        let corners: Vec<Point> = (0..).map_while(corner).collect();
        Some((r.name.clone(), class.to_string(), corners))
    };
    b.rules().iter().filter(kind).filter_map(room).collect()
}

/// Is `p` inside the closed line through `corners`, or on it?
fn inside(corners: &[Point], p: Point) -> bool {
    let mut odd = false;
    for (i, a) in corners.iter().enumerate() {
        let b = corners[(i + 1) % corners.len()];
        let side = tr_model::units::cross(b - *a, p - *a);
        if side == 0 && Rect::new(*a, b).contains(p) {
            return true;
        }
        if (a.y > p.y) != (b.y > p.y) && (side > 0) == (b.y > a.y) {
            odd = !odd;
        }
    }
    odd
}

/// The channels a layout can be copied from or to: those with a part that another channel has, too.
pub fn channels(b: &Board) -> Vec<Channel> {
    let mut all: BTreeMap<Path, BTreeMap<Path, Vec<ComponentId>>> = BTreeMap::new();
    for c in b.components().iter() {
        let steps = steps(c);
        for at in 1..steps.len() {
            let (path, part) = steps.split_at(at);
            let parts = all.entry(path.to_vec()).or_default();
            parts.entry(part.to_vec()).or_default().push(c.id);
        }
    }
    let mut seen: HashMap<&Path, usize> = HashMap::new();
    for part in all.values().flat_map(BTreeMap::keys) {
        *seen.entry(part).or_default() += 1;
    }
    let shared = |parts: &BTreeMap<Path, Vec<ComponentId>>| parts.keys().any(|p| seen[p] > 1);
    let rooms = rooms(b);
    let mut out: Vec<Channel> = all
        .iter()
        .filter(|(_, parts)| shared(parts))
        .map(|(path, parts)| named(b, &rooms, path, parts))
        .collect();
    out.sort_by(|a, b| {
        let key = |c: &Channel| (c.name.to_lowercase(), c.path.clone());
        key(a).cmp(&key(b))
    });
    out
}

fn named(
    b: &Board,
    rooms: &[(String, String, Vec<Point>)],
    path: &Path,
    parts: &BTreeMap<Path, Vec<ComponentId>>,
) -> Channel {
    let own = parts
        .values()
        .flatten()
        .filter_map(|id| b.component(*id))
        .collect::<Vec<_>>();
    let names: BTreeSet<&str> = own.iter().map(|c| c.designator.as_str()).collect();
    let holds = |c: &&tr_model::ComponentClass| {
        let members = c.members.iter().map(String::as_str);
        !c.auto && members.collect::<BTreeSet<_>>() == names
    };
    // the reference tool marks the classes it makes from the sheets as its own, so these count when a room names them
    let of_room = rooms.iter().find(|(_, class, _)| {
        let class = b.component_classes().iter().find(|c| c.name == *class);
        class.is_some_and(|c| {
            c.members
                .iter()
                .map(String::as_str)
                .collect::<BTreeSet<_>>()
                == names
        })
    });
    let class = b.component_classes().iter().find(holds);
    let mut sorted: Vec<&str> = names.iter().copied().collect();
    sorted.sort_by_key(|n| (n.len(), *n));
    let some = sorted.iter().take(3).copied().collect::<Vec<_>>();
    let more = if sorted.len() > some.len() {
        ", …"
    } else {
        ""
    };
    let listed = || format!("{}{more} ({} parts)", some.join(", "), sorted.len());
    let name = of_room
        .map(|r| r.0.clone())
        .or_else(|| class.map(|c| c.name.clone()))
        .filter(|n| !n.is_empty());
    let room = of_room.map(|r| r.2.clone());
    let room = room.filter(|r| r.len() > 2 && own.iter().all(|c| inside(r, c.position)));
    Channel {
        path: path.clone(),
        name: name.unwrap_or_else(listed),
        parts: parts.clone(),
        room,
    }
}

impl Channel {
    /// Does it have a part of `other`? A channel inside another one is not its sibling.
    pub fn is_sibling(&self, other: &Channel) -> bool {
        let apart = !self.path.starts_with(&other.path) && !other.path.starts_with(&self.path);
        apart && self.parts.keys().any(|p| other.parts.contains_key(p))
    }

    pub fn holds(&self, id: ComponentId) -> bool {
        self.parts.values().flatten().any(|c| *c == id)
    }

    /// The parts with their designators.
    pub fn parts<'a>(&'a self, b: &'a Board) -> impl Iterator<Item = (&'a Path, &'a str)> {
        let one = |(p, ids): (&'a Path, &'a Vec<ComponentId>)| {
            let c = ids.first().and_then(|id| b.component(*id))?;
            Some((p, c.designator.as_str()))
        };
        self.parts.iter().filter_map(one)
    }

    /// The only component of a part.
    fn one<'a>(&self, b: &'a Board, part: &Path) -> Option<&'a Component> {
        match self.parts.get(part)?.as_slice() {
            [id] => b.component(*id),
            _ => None,
        }
    }

    /// The land it takes: its room, else the box around the pads and lines of its components.
    fn area(&self, b: &Board) -> Vec<Point> {
        if let Some(room) = &self.room {
            return room.clone();
        }
        let ids: BTreeSet<ComponentId> = self.parts.values().flatten().copied().collect();
        let own = |c: Option<ComponentId>| c.is_some_and(|c| ids.contains(&c));
        let pads = b.pads().iter().filter(|p| own(p.component));
        let tracks = b.tracks().iter().filter(|t| own(t.component));
        let boxes = pads.map(|p| p.bbox()).chain(tracks.map(|t| t.bbox()));
        let r = boxes.fold(Rect::EMPTY, |a, r| a.union(r));
        if r.is_empty() {
            return Vec::new();
        }
        let corner = |x, y| Point::new(x, y);
        vec![
            r.min,
            corner(r.max.x, r.min.y),
            r.max,
            corner(r.min.x, r.max.y),
        ]
    }
}

/// From the source to a target: mirrored about the anchor when the sides differ, turned, moved.
struct Move {
    from: Point,
    to: Point,
    mirror: bool,
    turn: f64,
    copper: u8,
}

impl Move {
    fn new(from: &Component, to: &Component, copper: u8) -> Move {
        let mirror = from.side != to.side;
        let start = if mirror {
            180.0 - from.rotation
        } else {
            from.rotation
        };
        Move {
            from: from.position,
            to: to.position,
            mirror,
            turn: norm_deg(to.rotation - start),
            copper,
        }
    }

    fn point(&self, p: Point) -> Point {
        let p = if self.mirror {
            p.mirrored_x(self.from.x)
        } else {
            p
        };
        let p = p.rotated(self.from, self.turn) + (self.to - self.from);
        Point::new(file_len(p.x), file_len(p.y))
    }

    fn layer(&self, l: tr_model::Layer) -> tr_model::Layer {
        if self.mirror {
            l.flipped(self.copper)
        } else {
            l
        }
    }

    fn component(&self, from: &Component, to: ComponentId) -> Place {
        let (angle, side) = if self.mirror {
            (180.0 - from.rotation, from.side.flip())
        } else {
            (from.rotation, from.side)
        };
        Place {
            id: to,
            at: self.point(from.position),
            rotation: norm_deg(angle + self.turn),
            side,
        }
    }

    fn track(&self, t: &Track, net: NetId) -> Track {
        Track {
            layer: self.layer(t.layer),
            start: self.point(t.start),
            end: self.point(t.end),
            net: Some(net),
            union_index: 0,
            ..t.clone()
        }
    }

    fn arc(&self, a: &Arc, net: NetId) -> Arc {
        let (start, end) = if self.mirror {
            (180.0 - a.end_angle, 180.0 - a.start_angle)
        } else {
            (a.start_angle, a.end_angle)
        };
        let full = a.start_angle == a.end_angle || (a.end_angle - a.start_angle).abs() >= 360.0;
        let (start_angle, end_angle) = if full {
            (a.start_angle, a.end_angle)
        } else {
            (norm_deg(start + self.turn), norm_deg(end + self.turn))
        };
        Arc {
            layer: self.layer(a.layer),
            center: self.point(a.center),
            start_angle,
            end_angle,
            net: Some(net),
            union_index: 0,
            ..a.clone()
        }
    }

    fn via(&self, v: &Via, net: NetId) -> Via {
        let mut out = Via {
            position: self.point(v.position),
            net: Some(net),
            ..v.clone()
        };
        if self.mirror {
            let other = |l: u8| (self.copper.max(1) - 1).saturating_sub(l);
            (out.from, out.to) = (other(v.to), other(v.from));
            out.per_layer = v.per_layer.iter().map(|(l, d)| (other(*l), *d)).collect();
            // the masks that the rules give belong to the side, not to the via
            if v.solder_mask != tr_model::Expansion::FromRules {
                (out.tented_top, out.tented_bottom) = (v.tented_bottom, v.tented_top);
            }
        }
        out
    }
}

/// The free tracks, arcs and vias of the board: id, net, locked, the points that say where it is.
fn routed(b: &Board) -> Vec<(ObjectId, NetId, bool, [Point; 2])> {
    let tracks = b.tracks().iter().filter(|t| {
        t.component.is_none() && t.pour.is_none() && !t.flags.polygon_fill && t.layer.is_copper()
    });
    let arcs = b
        .arcs()
        .iter()
        .filter(|a| a.component.is_none() && !a.flags.polygon_fill && a.layer.is_copper());
    let vias = b.vias().iter().filter(|v| v.component.is_none());
    let one = |id: ObjectId, net: Option<NetId>, locked, at| Some((id, net?, locked, at));
    let tracks = tracks.map(|t| one(t.id.into(), t.net, t.flags.locked, [t.start, t.end]));
    let arcs = arcs.map(|a| {
        let ends = [a.start_point(), a.end_point()];
        one(a.id.into(), a.net, a.flags.locked, ends)
    });
    let vias = vias.map(|v| one(v.id.into(), v.net, v.flags.locked, [v.position; 2]));
    tracks.chain(arcs).chain(vias).flatten().collect()
}

/// The nets all pins of which belong to the channel.
fn private_nets(b: &Board, c: &Channel) -> BTreeSet<NetId> {
    let mut own = BTreeSet::new();
    let mut shared = BTreeSet::new();
    let ids: BTreeSet<ComponentId> = c.parts.values().flatten().copied().collect();
    for p in b.pads().iter() {
        let mine = p.component.is_some_and(|c| ids.contains(&c));
        let set = if mine { &mut own } else { &mut shared };
        set.extend(p.net);
    }
    own.difference(&shared).copied().collect()
}

/// The part a target is arranged around: a locked one first, as it cannot move, then the one with the most pads.
fn anchor_of(b: &Board, source: &Channel, target: &Channel, wanted: Option<&Path>) -> Option<Path> {
    let both = |p: &&Path| source.one(b, p).is_some() && target.one(b, p).is_some();
    if let Some(p) = wanted.filter(both) {
        return Some(p.clone());
    }
    let pads = |id: ComponentId| {
        let own = b.pads().iter().filter(|p| p.component == Some(id));
        own.count()
    };
    let parts = source.parts.keys().filter(both);
    // the first of equals
    let best = parts.rev().max_by_key(|p| {
        let c = target.one(b, p);
        c.map(|c| (c.locked, pads(c.id)))
    });
    best.cloned()
}

/// The copy of `o` on the board as it is; an empty plan when the source is gone.
pub fn plan(b: &Board, o: &Options) -> Plan {
    let channels = channels(b);
    let Some(source) = channels.iter().find(|c| c.path == o.source) else {
        return Plan::default();
    };
    let chosen = |c: &&Channel| o.targets.contains(&c.path) && c.is_sibling(source);
    let routed = routed(b);
    let mut present = Present::new(b, routed.iter().map(|r| (r.0, r.1)));
    let targets = channels.iter().filter(chosen);
    Plan {
        targets: targets
            .filter_map(|t| onto(b, o, [source, t], &routed, &mut present))
            .collect(),
    }
}

type Routed = (ObjectId, NetId, bool, [Point; 2]);

fn onto(
    b: &Board,
    o: &Options,
    [source, target]: [&Channel; 2],
    routed: &[Routed],
    present: &mut Present,
) -> Option<Target> {
    let anchor = anchor_of(b, source, target, o.anchor.as_ref())?;
    let (from, to) = (source.one(b, &anchor)?, target.one(b, &anchor)?);
    let go = Move::new(from, to, b.copper_count());
    let mut out = Target {
        name: target.name.clone(),
        ..Target::default()
    };
    let mut pairs: Vec<(&Component, &Component)> = Vec::new();
    let parts: BTreeSet<&Path> = source.parts.keys().chain(target.parts.keys()).collect();
    for part in parts {
        let names = |c: &Channel| {
            let ids = c.parts.get(part).into_iter().flatten();
            let names = ids.filter_map(|id| b.component(*id));
            let names: Vec<&str> = names.map(|c| c.designator.as_str()).collect();
            names.join(", ")
        };
        let pair = source.one(b, part).zip(target.one(b, part));
        let status = match pair {
            Some(_) if *part == anchor => Status::Anchor,
            Some((_, t)) if t.locked => Status::Locked,
            Some((s, t)) if s.footprint != t.footprint => Status::OtherFootprint,
            Some(_) => Status::Paired,
            None if source.parts.contains_key(part) && target.parts.contains_key(part) => {
                Status::Twice
            }
            None => Status::Alone,
        };
        out.rows.push(Row {
            status,
            source: names(source),
            target: names(target),
            other_footprint: pair.is_some_and(|(s, t)| s.footprint != t.footprint),
        });
        let Some((s, t)) = pair else { continue };
        pairs.push((s, t));
        if matches!(status, Status::Paired | Status::OtherFootprint) {
            out.places.push(go.component(s, t.id));
        }
    }
    out.rows.sort_by(|x, y| {
        x.source
            .is_empty()
            .cmp(&y.source.is_empty())
            .then(x.source.cmp(&y.source))
    });
    if o.texts {
        out.texts = texts(b, &go, &pairs);
    }
    if o.routing {
        let nets = nets(b, &pairs);
        copy_routing(b, source, routed, &go, &nets, &mut out);
        if o.clear {
            let ids: BTreeSet<ComponentId> = pairs.iter().map(|(_, t)| t.id).collect();
            let own = |p: &&tr_model::Pad| p.component.is_some_and(|c| ids.contains(&c));
            let pads = b.pads().iter().filter(own).map(|p| p.id.into()).collect();
            let copied: BTreeSet<NetId> = nets.values().flatten().copied().collect();
            let whole = &private_nets(b, target) & &copied;
            out.remove = present.of_pads(&pads, &whole);
            for locked in routed.iter().filter(|r| r.2) {
                out.remove.remove(&locked.0);
            }
        }
        keep_equal(present, &mut out);
    }
    Some(out)
}

/// Where the designators and comments of the components go. Those of a locked component stay with it.
fn texts(b: &Board, go: &Move, pairs: &[(&Component, &Component)]) -> Vec<(TextId, Point, f64)> {
    let mut of: HashMap<(ComponentId, bool), &tr_model::Text> = HashMap::new();
    for t in b.texts().iter().filter(|t| t.role != TextRole::Free) {
        if let Some(c) = t.component {
            of.insert((c, t.role == TextRole::Designator), t);
        }
    }
    let mut out = Vec::new();
    for (s, t) in pairs.iter().filter(|(_, t)| !t.locked) {
        for role in [true, false] {
            if let (Some(from), Some(to)) = (of.get(&(s.id, role)), of.get(&(t.id, role))) {
                let angle = if go.mirror {
                    -from.rotation
                } else {
                    from.rotation
                };
                let angle = norm_deg(angle + go.turn);
                out.push((to.id, go.point(from.position), angle));
            }
        }
    }
    out
}

/// The net of the target for each net of the source, by the pins of the pairs. None = the pins disagree, or the pin has
/// no net in the target.
fn nets(b: &Board, pairs: &[(&Component, &Component)]) -> BTreeMap<NetId, Option<NetId>> {
    let mut pins: HashMap<(ComponentId, &str), Option<NetId>> = HashMap::new();
    for p in b.pads().iter() {
        if let Some(c) = p.component {
            let net = pins.entry((c, p.name.as_str())).or_insert(p.net);
            *net = net.or(p.net);
        }
    }
    let mut found: BTreeMap<NetId, BTreeSet<Option<NetId>>> = BTreeMap::new();
    for (s, t) in pairs {
        for p in b.pads().iter().filter(|p| p.component == Some(s.id)) {
            if let (Some(from), Some(to)) = (p.net, pins.get(&(t.id, p.name.as_str()))) {
                found.entry(from).or_default().insert(*to);
            }
        }
    }
    let one = |to: BTreeSet<Option<NetId>>| match to.len() {
        1 => to.into_iter().next().flatten(),
        _ => None,
    };
    found
        .into_iter()
        .map(|(from, to)| (from, one(to)))
        .collect()
}

fn copy_routing(
    b: &Board,
    source: &Channel,
    routed: &[Routed],
    go: &Move,
    nets: &BTreeMap<NetId, Option<NetId>>,
    out: &mut Target,
) {
    let here = source.area(b);
    let within = |at: &[Point; 2]| at.iter().all(|p| inside(&here, *p));
    let own = private_nets(b, source);
    let mine = |r: &&Routed| own.contains(&r.1) || within(&r.3);
    let mut no_net = BTreeSet::new();
    for (id, net, _, _) in routed.iter().filter(mine) {
        let Some(Some(to)) = nets.get(net) else {
            no_net.insert(b.net_name(Some(*net)).unwrap_or_default().to_string());
            continue;
        };
        if let Some(t) = b.track(tr_model::TrackId(id.0)) {
            out.tracks.push(go.track(t, *to));
        } else if let Some(a) = b.arcs().get(tr_model::ArcId(id.0)) {
            out.arcs.push(go.arc(a, *to));
        } else if let Some(v) = b.via(tr_model::ViaId(id.0)) {
            out.vias.push(go.via(v, *to));
        }
    }
    out.no_net = no_net.into_iter().collect();
}

/// What already lies where the copy would put it, stays and is not added again.
fn keep_equal(present: &Present, out: &mut Target) {
    let remove = &mut out.remove;
    let mut new = |place: Option<Spot>| {
        let there = place.and_then(|p| present.at(&p));
        if let Some(id) = there {
            remove.remove(&id);
        }
        there.is_none()
    };
    out.tracks.retain(|t| new(Spot::track(t)));
    out.arcs.retain(|a| new(Spot::arc(a)));
    out.vias.retain(|v| new(Spot::via(v)));
}

/// Makes the copies.
pub fn apply(b: &mut BoardBuilder, p: &Plan) {
    for id in p.targets.iter().flat_map(|t| &t.remove) {
        b.remove(*id);
    }
    for t in &p.targets {
        for place in &t.places {
            put(b, place);
        }
        for (id, at, angle) in &t.texts {
            if let Some(x) = b.text_mut(*id) {
                (x.position, x.rotation) = (*at, *angle);
            }
        }
        for x in &t.tracks {
            let id = b.add_track(x.layer, x.start, x.end, x.width, x.net);
            if let Some(n) = b.track_mut(id) {
                *n = Track { id, ..x.clone() };
            }
        }
        for x in &t.arcs {
            let (from, to) = (x.start_angle, x.end_angle);
            let id = b.add_arc(x.layer, x.center, x.radius, from, to, x.width, x.net);
            if let Some(n) = b.arc_mut(id) {
                *n = Arc { id, ..x.clone() };
            }
        }
        for x in &t.vias {
            let id = b.add_via_span(x.position, x.diameter, x.hole, x.from, x.to, x.net);
            if let Some(n) = b.via_mut(id) {
                *n = Via { id, ..x.clone() };
            }
        }
    }
}

fn put(b: &mut BoardBuilder, p: &Place) {
    let Some(c) = b.board().component(p.id) else {
        return;
    };
    let at = c.position;
    if c.side != p.side {
        b.flip_component(p.id, at.x);
    }
    let now = b.board().component(p.id).map_or(0.0, |c| c.rotation);
    let turn = norm_deg(p.rotation - now);
    if turn != 0.0 {
        b.rotate_component(p.id, at, turn);
    }
    b.translate(p.id, p.at - at);
    if (turn / 90.0).fract() != 0.0 && file_unit() != FILE_UNIT_KICAD {
        tr_io_refeda::pcbwrite::snap_component_to_file_grid(b, p.id);
    }
}

/// The pours whose surroundings the copy changed: they have to be poured again.
pub fn pours_nearby(before: &Board, after: &Board, p: &Plan) -> Vec<PolygonId> {
    let mut areas: Vec<Rect> = Vec::new();
    let mut objects: Vec<ObjectId> = Vec::new();
    for t in &p.targets {
        objects.extend(t.places.iter().map(|p| ObjectId::from(p.id)));
        areas.extend(t.tracks.iter().map(Track::bbox));
        areas.extend(t.arcs.iter().map(Arc::bbox));
        areas.extend(t.vias.iter().map(Via::bbox));
        objects.extend(&t.remove);
    }
    for b in [before, after] {
        let ids: BTreeSet<ObjectId> = objects.iter().copied().collect();
        let gone = |id: ObjectId| ids.contains(&id);
        let own = |c: Option<ComponentId>| c.is_some_and(|c| gone(c.into()));
        areas.extend(
            b.pads()
                .iter()
                .filter(|x| own(x.component))
                .map(|x| x.bbox()),
        );
        let tracks = b.tracks().iter();
        let tracks = tracks.filter(|x| own(x.component) || gone(x.id.into()));
        areas.extend(tracks.map(|x| x.bbox()));
        areas.extend(b.arcs().iter().filter(|x| gone(x.id.into())).map(Arc::bbox));
        areas.extend(b.vias().iter().filter(|x| gone(x.id.into())).map(Via::bbox));
    }
    let gap: Coord = tr_model::mil(20.0);
    let near = |r: Rect| areas.iter().any(|a| a.inflate(gap).intersects(&r));
    let pours = after.polygons().iter();
    let pours = pours.filter(|p| p.layer.is_copper() && near(p.outline.bbox()));
    pours.map(|p| p.id).collect()
}
