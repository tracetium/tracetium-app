//! Un-Route: the routing copper to remove.
//!
//! Routing copper is a track, an arc or a via with a net on the copper layers that belongs to no component and to no
//! polygon pour and is no keep-out. Pours, fills, regions, pads and copper without a net always stay. A locked object
//! stays too and is named.

use std::collections::BTreeSet;
use tr_geom::conn::OnlineConn;
use tr_model::{
    ArcId, Board, ComponentId, Coord, Layer, NetId, ObjKind, ObjectId, PadId, Point, TrackId, ViaId,
};

/// Ends closer than this lie in the same place: a piece that meets the middle of a via, pieces sorted at one end.
const SAME_PLACE: f64 = tr_model::units::UNITS_PER_UM as f64;
/// Half of the smallest step of a coordinate. A piece is closer to one point than to another when the distances
/// differ by more than this, so a jog of any length that a file can hold is seen as a piece of its own.
const HALF_UNIT: f64 = 0.5;

/// What to un-route.
#[derive(Debug, Clone, PartialEq)]
pub enum Scope {
    /// All routing of the board.
    All,
    /// All routing of these nets.
    Nets(BTreeSet<NetId>),
    /// The connections these tracks, arcs and vias are part of: each up to the next pads or branches.
    Connections(Vec<ObjectId>),
    /// The connections that start at the pads of these components.
    Components(BTreeSet<ComponentId>),
}

/// The answer of [`find`]. Both lists are sorted.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    pub remove: Vec<ObjectId>,
    /// Locked objects in the scope: they stay.
    pub locked: Vec<ObjectId>,
}

/// One routing object: net and lock. `None` = the object is no routing copper.
pub fn routing(board: &Board, id: ObjectId) -> Option<(NetId, bool)> {
    let copper = |l: Layer| matches!(l, Layer::Copper(_));
    let own = |c: Option<ComponentId>, f: &tr_model::PrimFlags| {
        c.is_none() && !f.polygon_fill && !f.keepout
    };
    match board.kind_of(id)? {
        ObjKind::Track => board
            .track(TrackId(id.0))
            .filter(|t| copper(t.layer) && t.pour.is_none() && own(t.component, &t.flags))
            .and_then(|t| Some((t.net?, t.flags.locked))),
        ObjKind::Arc => board
            .arc(ArcId(id.0))
            .filter(|a| copper(a.layer) && own(a.component, &a.flags))
            .and_then(|a| Some((a.net?, a.flags.locked))),
        ObjKind::Via => board
            .via(ViaId(id.0))
            .filter(|v| own(v.component, &v.flags))
            .and_then(|v| Some((v.net?, v.flags.locked))),
        _ => None,
    }
}

fn all_routing(board: &Board) -> impl Iterator<Item = (ObjectId, NetId, bool)> + '_ {
    let ids = board
        .tracks()
        .iter()
        .map(|t| ObjectId::from(t.id))
        .chain(board.arcs().iter().map(|a| a.id.into()))
        .chain(board.vias().iter().map(|v| v.id.into()));
    ids.filter_map(|id| routing(board, id).map(|(n, l)| (id, n, l)))
}

/// The routing copper of `scope`.
pub fn find(board: &Board, scope: &Scope) -> Found {
    let ids: BTreeSet<ObjectId> = match scope {
        Scope::All => all_routing(board).map(|x| x.0).collect(),
        Scope::Nets(nets) => all_routing(board)
            .filter(|x| nets.contains(&x.1))
            .map(|x| x.0)
            .collect(),
        Scope::Connections(seeds) => {
            let walk = Walk::new(board);
            let mut out = BTreeSet::new();
            for s in seeds.iter().filter(|s| routing(board, **s).is_some()) {
                walk.connection(*s, &mut out);
            }
            out
        }
        Scope::Components(comps) => {
            let walk = Walk::new(board);
            let mut out = BTreeSet::new();
            let pads = board
                .pads()
                .iter()
                .filter(|p| p.component.is_some_and(|c| comps.contains(&c)));
            for p in pads {
                for s in walk.routing_at(p.id.into()) {
                    walk.connection(s, &mut out);
                }
            }
            out
        }
    };
    let mut f = Found::default();
    for id in ids {
        match routing(board, id) {
            Some((_, true)) => f.locked.push(id),
            Some(_) => f.remove.push(id),
            None => {}
        }
    }
    f
}

/// Walks from one piece of routing to the next.
struct Walk<'b> {
    board: &'b Board,
    conn: OnlineConn,
}

/// What lies at one end of a track or arc.
enum Next {
    /// A pad, nothing, or a branch: the connection ends here.
    End,
    On(ObjectId),
}

impl Walk<'_> {
    fn new(board: &Board) -> Walk<'_> {
        Walk {
            board,
            conn: OnlineConn::full(&tr_geom::model::from_model(board)),
        }
    }

    /// The net of a pad or of a piece of routing.
    fn net(&self, id: ObjectId) -> Option<NetId> {
        match self.board.kind_of(id)? {
            ObjKind::Pad => self.board.pad(PadId(id.0))?.net,
            _ => routing(self.board, id).map(|r| r.0),
        }
    }

    /// Routing copper of the same net that touches `id`. Copper of another net that touches it is a short: the
    /// connection does not go on through it.
    fn routing_at(&self, id: ObjectId) -> Vec<ObjectId> {
        let Some(net) = self.net(id) else {
            return Vec::new();
        };
        self.conn
            .neighbours(id.0)
            .iter()
            .map(|n| ObjectId(*n))
            .filter(|n| routing(self.board, *n).is_some_and(|r| r.0 == net))
            .collect()
    }

    /// Ends and half width of a track or arc.
    fn ends(&self, id: ObjectId) -> Option<([Point; 2], Coord)> {
        match self.board.kind_of(id)? {
            ObjKind::Track => self
                .board
                .track(TrackId(id.0))
                .map(|t| ([t.start, t.end], t.width / 2)),
            ObjKind::Arc => self.board.arc(ArcId(id.0)).map(|a| {
                (
                    [a.point_at(a.start_angle), a.point_at(a.end_angle)],
                    a.width / 2,
                )
            }),
            _ => None,
        }
    }

    /// Does the copper of `id` reach the point `p` with half width `hw`? A pad counts by its box: only pads that touch
    /// the track are asked.
    fn reaches(&self, id: ObjectId, p: Point, hw: Coord) -> bool {
        match self.board.kind_of(id) {
            Some(ObjKind::Pad) => self
                .board
                .pad(PadId(id.0))
                .is_some_and(|x| x.bbox().inflate(hw).contains(p)),
            Some(ObjKind::Via) => self
                .board
                .via(ViaId(id.0))
                .is_some_and(|v| (v.position - p).len() <= (v.diameter / 2 + hw) as f64),
            Some(ObjKind::Track) => self.board.track(TrackId(id.0)).is_some_and(|t| {
                tr_route::geom::dist_point_seg(p, t.start, t.end) <= (t.width / 2 + hw) as f64
            }),
            Some(ObjKind::Arc) => self.board.arc(ArcId(id.0)).is_some_and(|a| {
                let near = |q: Point| (q - p).len() <= (a.width / 2 + hw) as f64;
                near(a.point_at(a.start_angle)) || near(a.point_at(a.end_angle)) || {
                    let r = (p - a.center).len() - a.radius as f64;
                    r.abs() <= (a.width / 2 + hw) as f64 && a.bbox().inflate(hw).contains(p)
                }
            }),
            _ => false,
        }
    }

    /// How many other pieces of routing hang on the track or arc `id` away from both of its ends.
    fn branches_on(&self, id: ObjectId) -> bool {
        let Some((ends, hw)) = self.ends(id) else {
            return false;
        };
        self.routing_at(id)
            .iter()
            .any(|o| !ends.iter().any(|e| self.reaches(*o, *e, hw)))
    }

    /// How far the centre line of `id` (the centre of a via) is from `p`.
    fn distance(&self, id: ObjectId, p: Point) -> f64 {
        let d = match self.board.kind_of(id) {
            Some(ObjKind::Via) => self.board.via(ViaId(id.0)).map(|v| (v.position - p).len()),
            Some(ObjKind::Track) => self
                .board
                .track(TrackId(id.0))
                .map(|t| tr_route::geom::dist_point_seg(p, t.start, t.end)),
            Some(ObjKind::Arc) => self.board.arc(ArcId(id.0)).map(|a| {
                let v = p - a.center;
                let angle = (v.y as f64).atan2(v.x as f64).to_degrees();
                let sweep = (a.end_angle - a.start_angle).rem_euclid(360.0);
                if sweep == 0.0 || (angle - a.start_angle).rem_euclid(360.0) <= sweep {
                    (v.len() - a.radius as f64).abs()
                } else {
                    let to = |q: Point| (q - p).len();
                    to(a.point_at(a.start_angle)).min(to(a.point_at(a.end_angle)))
                }
            }),
            _ => None,
        };
        d.unwrap_or(f64::INFINITY)
    }

    /// The pieces of `near` that really start at `p`. Copper is wider than a short piece is long, so the piece behind a
    /// short one reaches `p` too: whatever is closer to the far end of a piece that lies nearer to `p` hangs on that
    /// piece, and what meets `p` in the middle of a via hangs on the via. `from` = the piece the walk comes from.
    fn starting_at(&self, p: Point, near: Vec<ObjectId>, from: Option<ObjectId>) -> Vec<ObjectId> {
        // nearest first; in the same place a via goes before tracks and arcs, and those by their exact distance
        let mut near: Vec<(i64, bool, i64, ObjectId)> = near
            .into_iter()
            .map(|o| {
                let d = self.distance(o, p);
                let steps = (d / SAME_PLACE).round() as i64;
                (steps, self.ends(o).is_some(), d.round() as i64, o)
            })
            .collect();
        near.sort();
        let far_end = |o: ObjectId| {
            let (e, _) = self.ends(o)?;
            let far = |i: usize| (e[i] - p).len();
            Some(if far(0) > far(1) { e[0] } else { e[1] })
        };
        let hangs = |o: ObjectId, on: ObjectId| match far_end(on) {
            Some(f) => self.distance(o, f) + HALF_UNIT < self.distance(o, p),
            None => self
                .board
                .via(ViaId(on.0))
                .is_some_and(|v| self.distance(o, v.position) <= self.distance(o, p) + SAME_PLACE),
        };
        let mut out = Vec::new();
        for (i, (_, _, _, o)) in near.iter().enumerate() {
            let before = near[..i].iter().map(|x| x.3).chain(from);
            if !before.into_iter().any(|m| hangs(*o, m)) {
                out.push(*o);
            }
        }
        out
    }

    fn at_end(&self, id: ObjectId, end: Point, hw: Coord) -> Next {
        let mut here = self.routing_at(id);
        here.retain(|o| self.reaches(*o, end, hw));
        let here = self.starting_at(end, here, Some(id));
        let [next] = here[..] else {
            return Next::End;
        };
        // at a pad the connection ends, except for a last short piece inside it: that one belongs to what arrives there
        let touching = self.conn.neighbours(id.0);
        let mut pads = touching.iter().filter_map(|n| self.board.pad(PadId(*n)));
        if let Some(pad) = pads.find(|x| self.reaches(x.id.into(), end, hw)) {
            let last_piece = |o: ObjectId| {
                self.ends(o).is_some_and(|(e, _)| {
                    let deep = |q: Point| (q - pad.position).len();
                    e.iter().all(|q| pad.bbox().contains(*q) || *q == end)
                        && e.iter().any(|q| deep(*q) < deep(end))
                })
            };
            if !last_piece(next) && !last_piece(id) {
                return Next::End;
            }
        }
        self.passable(next, end, hw)
    }

    /// `next` belongs to the connection that arrives at it in `at`: a via with one other connection, or a track that
    /// ends there and carries no branch.
    fn passable(&self, next: ObjectId, at: Point, hw: Coord) -> Next {
        let ok = match self.ends(next) {
            None => self.at_via(next).len() <= 2 && !self.on_pad(next),
            Some((ends, w)) => {
                ends.iter().any(|e| (*e - at).len() <= (w + hw) as f64) && !self.branches_on(next)
            }
        };
        if ok {
            Next::On(next)
        } else {
            Next::End
        }
    }

    /// The pieces that start at a via.
    fn at_via(&self, id: ObjectId) -> Vec<ObjectId> {
        let Some(v) = self.board.via(ViaId(id.0)) else {
            return Vec::new();
        };
        self.starting_at(v.position, self.routing_at(id), None)
    }

    /// A via that sits in a pad is part of the pad.
    fn on_pad(&self, id: ObjectId) -> bool {
        self.conn
            .neighbours(id.0)
            .iter()
            .any(|n| self.board.kind_of(ObjectId(*n)) == Some(ObjKind::Pad))
    }

    /// The connection `seed` is part of, into `out`.
    fn connection(&self, seed: ObjectId, out: &mut BTreeSet<ObjectId>) {
        let mut todo = vec![seed];
        let mut seen = BTreeSet::from([seed]);
        while let Some(id) = todo.pop() {
            out.insert(id);
            let next: Vec<ObjectId> = match self.ends(id) {
                Some((ends, hw)) => ends
                    .iter()
                    .filter_map(|e| match self.at_end(id, *e, hw) {
                        Next::On(n) => Some(n),
                        Next::End => None,
                    })
                    .collect(),
                None => {
                    let r = self.at_via(id);
                    let v = self.board.via(ViaId(id.0));
                    match v {
                        // a picked via takes both of its sides; one with more connections is taken alone
                        Some(v) if r.len() <= 2 => r
                            .into_iter()
                            .filter(|n| {
                                matches!(self.passable(*n, v.position, v.diameter / 2), Next::On(_))
                            })
                            .collect(),
                        _ => Vec::new(),
                    }
                }
            };
            for n in next {
                if seen.insert(n) {
                    todo.push(n);
                }
            }
        }
    }
}
