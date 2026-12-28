//! The routing a target has before the copy: which of it goes, and which already lies where the copy would put it.

use std::collections::{BTreeSet, HashMap};
use tr_geom::board::GeomBoard;
use tr_model::{Arc, Board, Layer, NetId, ObjectId, PadId, Point, Track, Via};

/// Where a track, an arc or a via lies: equal for two objects that lie on each other.
#[derive(PartialEq, Eq, Hash)]
pub(super) struct Place(u8, NetId, [i64; 7]);

fn copper(l: Layer) -> i64 {
    match l {
        Layer::Copper(n) => i64::from(n),
        _ => -1,
    }
}

impl Place {
    pub fn track(t: &Track) -> Option<Place> {
        let (a, b) = ((t.start.x, t.start.y), (t.end.x, t.end.y));
        let (a, b) = (a.min(b), a.max(b));
        let numbers = [copper(t.layer), a.0, a.1, b.0, b.1, t.width, 0];
        Some(Place(0, t.net?, numbers))
    }

    pub fn arc(a: &Arc) -> Option<Place> {
        // to a thousandth of a degree
        let angle = |d: f64| ((d * 1000.0).round() as i64).rem_euclid(360_000);
        let (from, to) = (angle(a.start_angle), angle(a.end_angle));
        let c = a.center;
        let numbers = [copper(a.layer), c.x, c.y, a.radius, a.width, from, to];
        Some(Place(1, a.net?, numbers))
    }

    pub fn via(v: &Via) -> Option<Place> {
        let Point { x, y } = v.position;
        let span = (i64::from(v.from), i64::from(v.to));
        let numbers = [x, y, v.diameter, v.hole, span.0, span.1, 0];
        Some(Place(2, v.net?, numbers))
    }
}

/// The free routing of a board and what touches what.
pub(super) struct Present<'a> {
    board: &'a Board,
    geometry: Option<GeomBoard>,
    nets: HashMap<ObjectId, NetId>,
    touching: HashMap<ObjectId, Vec<ObjectId>>,
    places: HashMap<Place, ObjectId>,
}

impl<'a> Present<'a> {
    pub fn new(board: &'a Board, routed: impl Iterator<Item = (ObjectId, NetId)>) -> Present<'a> {
        let nets: HashMap<ObjectId, NetId> = routed.collect();
        let free = |id: ObjectId| nets.contains_key(&id);
        let mut places = HashMap::new();
        let mut put = |id: ObjectId, place: Option<Place>| {
            if let Some(place) = place.filter(|_| free(id)) {
                places.insert(place, id);
            }
        };
        let (tracks, arcs, vias) = (board.tracks(), board.arcs(), board.vias());
        tracks
            .iter()
            .for_each(|t| put(t.id.into(), Place::track(t)));
        arcs.iter().for_each(|a| put(a.id.into(), Place::arc(a)));
        vias.iter().for_each(|v| put(v.id.into(), Place::via(v)));
        Present {
            board,
            geometry: None,
            nets,
            touching: HashMap::new(),
            places,
        }
    }

    /// The object that lies at `place`.
    pub fn at(&self, place: &Place) -> Option<ObjectId> {
        self.places.get(place).copied()
    }

    /// Routing and pads of its own net that touch `id`.
    fn neighbours(&mut self, id: ObjectId) -> &[ObjectId] {
        let (board, nets) = (self.board, &self.nets);
        let geometry = &mut self.geometry;
        self.touching.entry(id).or_insert_with(|| {
            let g = geometry.get_or_insert_with(|| tr_geom::model::from_model(board));
            let pad = |id: ObjectId| board.pad(PadId(id.0)).and_then(|p| p.net);
            let net = |id: ObjectId| nets.get(&id).copied().or_else(|| pad(id));
            let own = net(id);
            let near = tr_geom::conn::touching(g, id.0);
            let near = near.into_iter().map(ObjectId);
            near.filter(|n| own.is_some() && net(*n) == own).collect()
        })
    }

    /// The routing reached from `from` without passing through a pad, and the pads it ends at.
    fn reach(&mut self, from: Vec<ObjectId>) -> (BTreeSet<ObjectId>, BTreeSet<ObjectId>) {
        let (mut seen, mut pads) = (BTreeSet::new(), BTreeSet::new());
        let mut todo = from;
        while let Some(id) = todo.pop() {
            for n in self.neighbours(id).to_vec() {
                if !self.nets.contains_key(&n) {
                    pads.insert(n);
                } else if seen.insert(n) {
                    todo.push(n);
                }
            }
        }
        (seen, pads)
    }

    /// The routing that hangs on the pads `own` alone, and that of the nets `whole` which hangs on no pad or on `own`.
    /// What another pad needs, stays.
    pub fn of_pads(
        &mut self,
        own: &BTreeSet<ObjectId>,
        whole: &BTreeSet<NetId>,
    ) -> BTreeSet<ObjectId> {
        let of_net = self.nets.iter().filter(|(_, n)| whole.contains(n));
        let mut from: Vec<ObjectId> = of_net.map(|(id, _)| *id).collect();
        let mut found: BTreeSet<ObjectId> = from.iter().copied().collect();
        from.extend(own);
        let (reached, pads) = self.reach(from);
        found.extend(reached);
        let others = pads.difference(own).copied().collect();
        let (needed, _) = self.reach(others);
        found.difference(&needed).copied().collect()
    }
}
