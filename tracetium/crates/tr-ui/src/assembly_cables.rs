//! The cables of the harnesses in the 3D view of a multi-board assembly: every wire a round line in its colour, on a
//! way around the boards, their parts and the other cables ([`tr_3d::route`]).
//!
//! * The ways are looked for on a worker thread after every change of the boards or the harnesses. A cable goes
//!   through the points of its stored route.
//! * A cable leaves its connector at the top, or at a side when there is no room above. The place is taken from the
//!   drawn connector; without a 3D model the height in the board file counts.
//! * At its ends every wire comes out over its own pin, or at the place its pin has on a mechanical part, and joins the
//!   others. What is beside a wide connector or between such places is not looked at.
//! * A colour the file names in words the program does not know is drawn grey.

use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;

use tr_3d::collide::Placed as Solid;
use tr_3d::geom::{any_perp, v3, Transform as Place, V3};
use tr_3d::route::{lay, Cable, End};
use tr_model::assembly::Assembly;
use tr_model::assembly_tubes::{Run, RunId, Strand};
use tr_model::our_id::OurId;

use crate::assembly_3d::COLLIDES;
use crate::assembly_collide::{of_cables, place, Collision, Placed, Thing};
use crate::view3d::{Camera, Part, Scene3d, Tri, TOP_BODY};

/// Flat sides of a drawn wire.
const SIDES: usize = 8;
/// Colour of a wire without a known colour (linear RGB).
const NO_COLOUR: [f32; 3] = [0.2, 0.2, 0.2];
/// A cable is hit this many points beside it.
const SLACK: f32 = 4.0;

/// A cable on its way through the assembly.
#[derive(Clone, Debug, PartialEq)]
pub struct Tube {
    pub id: RunId,
    /// `W1`, or `W1 P1–P3` in a harness with more than two connectors.
    pub name: String,
    /// The connector references it is plugged into, in the order of [`RunId::connectors`].
    pub ends: [OurId; 2],
    /// The middle line, mm in the assembly.
    pub points: Vec<[f64; 3]>,
    pub radius: f64,
    /// The points of its route that are stored in the assembly: it goes through them wherever the boards are.
    pub via: Vec<[f64; 3]>,
    /// It runs into nothing. `false`: there is no way, it is drawn straight on where it is missing.
    pub free: bool,
}

/// The board and the connector on it, or the mechanical part, a cable is plugged into.
pub(crate) type Into = (OurId, Option<String>);

/// What the ways depend on.
#[derive(Clone)]
struct Setup {
    runs: Vec<Run>,
    boards: Vec<Placed>,
    /// Per run, per end: what it is plugged into.
    into: Vec<[Option<Into>; 2]>,
}

impl Setup {
    fn same(&self, o: &Setup) -> bool {
        self.runs == o.runs && self.same_boards(o)
    }

    /// The same ways: at most the colours of the wires are others.
    fn same_ways(&self, o: &Setup) -> bool {
        let plain = |r: &Run| {
            let mut r = r.clone();
            r.strands.iter_mut().for_each(|s| s.colour.clear());
            r
        };
        self.runs.len() == o.runs.len()
            && self
                .runs
                .iter()
                .zip(&o.runs)
                .all(|(a, b)| plain(a) == plain(b))
            && self.same_boards(o)
    }

    /// The boards and parts are the ones of `asm`, where it has them; `unread` ones are not in here.
    fn fits(&self, asm: &Assembly, unread: usize) -> bool {
        let of = |id: OurId| {
            let board = asm.board(id).map(|b| b.transform);
            board.or_else(|| asm.part(id).map(|p| p.transform))
        };
        let all = asm.boards().count() + asm.parts().count();
        all == self.boards.len() + unread
            && self.boards.iter().all(|b| of(b.id) == Some(b.transform))
    }

    /// The same cables between the same places, whatever their routes and wires.
    fn same_places(&self, o: &Setup) -> bool {
        self.runs.len() == o.runs.len()
            && self
                .runs
                .iter()
                .zip(&o.runs)
                .all(|(a, b)| a.id == b.id && a.exits == b.exits)
            && self.same_boards(o)
    }

    fn same_boards(&self, o: &Setup) -> bool {
        self.boards.len() == o.boards.len()
            && self.boards.iter().zip(&o.boards).all(|(a, b)| {
                a.id == b.id && a.transform == b.transform && Arc::ptr_eq(&a.solids, &b.solids)
            })
    }

    fn tubes(&self) -> Vec<Tube> {
        let places: Vec<Place> = self.boards.iter().map(|b| place(&b.transform)).collect();
        let mut solids: Vec<Solid> = Vec::new();
        let mut names: Vec<(OurId, Option<&str>)> = Vec::new();
        for (b, at) in self.boards.iter().zip(&places) {
            for (part, solid) in &b.solids.solids {
                solids.push(Solid { solid, at });
                names.push((b.id, part.as_deref()));
            }
        }
        let point = |p: [f64; 3]| v3(p[0], p[1], p[2]);
        let end = |run: usize, side: usize| {
            let exit = &self.runs[run].exits[side];
            let (at, out) = (point(exit.at), point(exit.out));
            let mut own: Vec<usize> = match &self.into[run][side] {
                Some((board, Some(part))) => (0..names.len())
                    .filter(|i| names[*i] == (*board, Some(part.as_str())))
                    .collect(),
                _ => Vec::new(),
            };
            // the box of the connector as it is drawn: up, right and back in its board, from the pins
            let right = any_perp(out);
            let axes = [out, right, out.cross(right)];
            let mut reach = [[f64::INFINITY, f64::NEG_INFINITY]; 3];
            for i in &own {
                let (Some(b), t) = (solids[*i].solid.bounds(), solids[*i].at) else {
                    continue;
                };
                for c in 0..8 {
                    let k = |bit: usize, lo: f64, hi: f64| if c >> bit & 1 == 0 { lo } else { hi };
                    let corner = t.apply(v3(
                        k(0, b.min.x, b.max.x),
                        k(1, b.min.y, b.max.y),
                        k(2, b.min.z, b.max.z),
                    ));
                    for (axis, r) in axes.iter().zip(&mut reach) {
                        let d = (corner - at).dot(*axis);
                        *r = [r[0].min(d), r[1].max(d)];
                    }
                }
            }
            let mut exits = vec![(at, out)];
            if reach[0][1].is_finite() {
                exits = vec![(at + out * reach[0][1], out)];
                // no room above: out of the side that is nearest to the pins
                let half = at + out * ((reach[0][0].max(0.0) + reach[0][1]) / 2.0);
                let mut sides: Vec<(f64, V3)> = [1, 2]
                    .into_iter()
                    .flat_map(|k| [(-reach[k][0], -axes[k]), (reach[k][1], axes[k])])
                    .collect();
                sides.sort_by(|a, b| a.0.total_cmp(&b.0));
                exits.extend(sides.into_iter().map(|(d, way)| (half + way * d, way)));
            }
            // cables of one connector share its key
            let key = self
                .runs
                .iter()
                .flat_map(|r| r.exits.iter().map(|e| e.connector))
                .position(|c| c == exit.connector)
                .unwrap_or(0) as u64;
            // a wire soldered to the board starts on it, one of a mechanical part anywhere on that
            if let Some((of, part)) = &self.into[run][side] {
                let bare =
                    |i: &usize| names[*i].0 == *of && (part.is_none() || names[*i].1.is_none());
                own.extend((0..names.len()).filter(bare));
            }
            End { exits, key, own }
        };
        let cables: Vec<Cable> = (0..self.runs.len())
            .map(|i| Cable {
                ends: [end(i, 0), end(i, 1)],
                radius: self.runs[i].radius,
                via: self.runs[i].via.iter().map(|p| point(*p)).collect(),
            })
            .collect();
        self.runs
            .iter()
            .zip(lay(&cables, &solids))
            .map(|(r, laid)| Tube {
                id: r.id,
                name: r.name.clone(),
                ends: [r.exits[0].connector, r.exits[1].connector],
                points: laid.points.iter().map(|p| p.arr()).collect(),
                radius: r.radius,
                via: r.via.clone(),
                free: laid.free,
            })
            .collect()
    }
}

/// The cables of the assembly as they are drawn.
#[derive(Default)]
pub struct Cables {
    of: Option<Setup>,
    tubes: Vec<Tube>,
    /// What the cables without a free way run into.
    found: Vec<Collision>,
    /// The search broke off.
    failed: bool,
    running: Option<(Setup, Receiver<Laid>)>,
}

/// The cables and what those without a free way run into.
type Laid = (Vec<Tube>, Vec<Collision>);

impl Cables {
    /// Takes the ways found and starts looking when something has changed. `true`: [`Self::tubes`] are others.
    pub fn update(&mut self, asm: &Assembly, runs: Vec<Run>, boards: &[Placed]) -> bool {
        let into = |c: OurId| match asm.part_connector(c) {
            Some((part, _)) => Some((part.id(), None)),
            None => asm
                .connector(c)
                .map(|c| (c.board(), Some(c.designator.clone()))),
        };
        let now = Setup {
            into: runs
                .iter()
                .map(|r| [into(r.exits[0].connector), into(r.exits[1].connector)])
                .collect(),
            runs,
            boards: boards.to_vec(),
        };
        let mut news = false;
        if let Some((setup, rx)) = self.running.take() {
            match rx.try_recv() {
                Ok((tubes, found)) => {
                    news = true;
                    (self.of, self.tubes, self.found) = (Some(setup), tubes, found);
                    self.failed = false;
                }
                Err(TryRecvError::Empty) => self.running = Some((setup, rx)),
                // the search broke off: not again until something changes
                Err(TryRecvError::Disconnected) => {
                    self.tubes.clear();
                    self.found.clear();
                    self.failed = true;
                    self.of = Some(setup);
                    news = true;
                }
            }
        }
        if self.of.as_ref().is_some_and(|s| s.same(&now)) {
            return news;
        }
        // without cables drawn a search is still to end
        if !self.tubes.is_empty() && self.of.as_ref().is_some_and(|s| s.same_ways(&now)) {
            (self.of, self.running) = (Some(now), None);
            return true;
        }
        if self.of.as_ref().is_some_and(|s| s.same_places(&now)) {
            // a route or a wire is another one: the cables stay as they are until the new ways are found
            for t in &mut self.tubes {
                if let Some(r) = now.runs.iter().find(|r| r.id == t.id) {
                    t.via.clone_from(&r.via);
                }
            }
        } else if !self.tubes.is_empty() {
            // they would hang in the air where the boards were
            self.tubes.clear();
            self.found.clear();
            news = true;
        }
        if now.runs.is_empty() {
            (self.of, self.running) = (Some(now), None);
            self.failed = false;
        } else if self.running.is_none() {
            let (tx, rx) = std::sync::mpsc::channel();
            let setup = now.clone();
            std::thread::spawn(move || {
                let tubes = setup.tubes();
                let found = of_cables(&tubes, &setup.boards, &setup.into);
                let _ = tx.send((tubes, found));
            });
            self.running = Some((now, rx));
        }
        news
    }

    pub fn tubes(&self) -> &[Tube] {
        &self.tubes
    }

    /// How long every wire is on its way, mm, by harness entry and wire; `None`: there is no free way for its cable.
    /// Nothing while the ways are not those of `runs` in `asm` as they are now. `unread` boards and parts are not
    /// drawn.
    pub fn wire_ways(
        &self,
        asm: &Assembly,
        runs: Vec<Run>,
        unread: usize,
    ) -> Option<BTreeMap<(OurId, OurId), Option<f64>>> {
        let of = self.of.as_ref()?;
        let now = Setup {
            runs,
            boards: of.boards.clone(),
            into: Vec::new(),
        };
        if self.running.is_some() || self.failed || !of.same_ways(&now) || !of.fits(asm, unread) {
            return None;
        }
        let mut ways = BTreeMap::new();
        for (tube, run) in self.tubes.iter().zip(&of.runs) {
            let line: Vec<V3> = tube.points.iter().map(|p| v3(p[0], p[1], p[2])).collect();
            for s in &run.strands {
                let wire = strand(&line, s);
                let long: f64 = wire.windows(2).map(|w| (w[1] - w[0]).len()).sum();
                ways.insert((run.id.harness, s.wire), tube.free.then_some(long));
            }
        }
        Some(ways)
    }

    /// What the cables without a free way run into; of the ways found last.
    pub fn found(&self) -> &[Collision] {
        &self.found
    }

    /// The search for the ways broke off: the cables are not looked at.
    pub fn failed(&self) -> bool {
        self.failed
    }

    pub fn running(&self) -> bool {
        self.running.is_some()
    }

    /// Adds the wires of every cable to `scene`, one [`Part`] per cable; one that runs into something is red.
    pub fn draw(&self, scene: &mut Scene3d) {
        let Some(setup) = self.of.as_ref().filter(|_| !self.tubes.is_empty()) else {
            return;
        };
        for (tube, run) in self.tubes.iter().zip(&setup.runs) {
            let line: Vec<V3> = tube.points.iter().map(|p| v3(p[0], p[1], p[2])).collect();
            let start = scene.tris.len();
            let hits = |t: &Thing| matches!(t, Thing::Cable(id, _) if *id == tube.id);
            let red = self.found.iter().any(|c| hits(&c.a) || hits(&c.b));
            for s in &run.strands {
                let wire = strand(&line, s);
                let colour = if red { COLLIDES } else { colour(&s.colour) };
                sweep(&wire, s.radius, colour, &mut scene.tris);
            }
            let mid = tube.points[tube.points.len() / 2];
            scene.parts.push(Part {
                start,
                end: scene.tris.len(),
                normal: [0.0, 0.0, 1.0],
                center: mid.map(|v| v as f32),
                alpha: 1.0,
            });
        }
        scene.finish();
    }

    /// The cable under `pos` that is nearest to the viewer, with how near its middle line is there (the depth of
    /// [`Camera::project`]).
    pub fn pick_near(
        &self,
        cam: &Camera,
        rect: egui::Rect,
        pos: egui::Pos2,
    ) -> Option<(f32, &Tube)> {
        let mut best: Option<(f32, &Tube)> = None;
        for t in &self.tubes {
            let reach = (t.radius as f32 * cam.scale).max(SLACK);
            for w in t.points.windows(2) {
                let [a, b] = [w[0], w[1]].map(|p| cam.project(p.map(|v| v as f32), rect));
                let d = b.0 - a.0;
                let len = d.length_sq();
                let k = if len > 0.0 {
                    ((pos - a.0).dot(d) / len).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let near = a.1 + (b.1 - a.1) * k;
                if (a.0 + d * k).distance(pos) <= reach && best.is_none_or(|(n, _)| near > n) {
                    best = Some((near, t));
                }
            }
        }
        best
    }
}

/// The names of the colours [`colour`] knows.
pub(crate) const COLOURS: [&str; 12] = [
    "black",
    "brown",
    "red",
    "orange",
    "yellow",
    "green",
    "blue",
    "violet",
    "grey",
    "white",
    "pink",
    "turquoise",
];

/// The colour of a wire by its name in the harness file (linear RGB). Of two (`white/blue`) the first is the
/// insulation, the second a stripe that is not drawn.
pub(crate) fn colour(name: &str) -> [f32; 3] {
    let name = name.to_lowercase();
    let first = name.split(['/', '-', ' ']).find(|w| !w.is_empty());
    match first.unwrap_or("") {
        "black" | "bk" => [0.012, 0.012, 0.012],
        "brown" | "bn" => [0.13, 0.045, 0.015],
        "red" | "rd" => [0.6, 0.012, 0.012],
        "orange" | "og" => [0.85, 0.2, 0.01],
        "yellow" | "ye" => [0.85, 0.65, 0.01],
        "green" | "gn" => [0.02, 0.32, 0.05],
        "blue" | "bu" => [0.015, 0.08, 0.6],
        "violet" | "purple" | "vt" => [0.2, 0.03, 0.4],
        "grey" | "gray" | "gy" => NO_COLOUR,
        "white" | "wh" => [0.8, 0.8, 0.8],
        "pink" | "pk" => [0.8, 0.25, 0.35],
        "turquoise" | "tq" => [0.02, 0.45, 0.45],
        _ => NO_COLOUR,
    }
}

/// The line without points that lie on each other.
fn plain(line: &[V3]) -> Vec<V3> {
    let mut line = line.to_vec();
    line.dedup_by(|a, b| (*a - *b).len() < 1e-6);
    line
}

/// Along the line and out of two of its sides, at every point; carried along the line without turning around it.
fn frames(line: &[V3]) -> Vec<[V3; 3]> {
    let way = |i: usize| (line[i + 1] - line[i]).norm();
    let last = line.len() - 1;
    let mut side = any_perp(way(0));
    (0..=last)
        .map(|i| {
            let along = match i {
                0 => way(0),
                _ if i == last => way(last - 1),
                _ => {
                    let sum = way(i - 1) + way(i);
                    if sum.len() < 1e-6 {
                        way(i)
                    } else {
                        sum.norm()
                    }
                }
            };
            let flat = side - along * side.dot(along);
            side = if flat.len() < 1e-6 {
                any_perp(along)
            } else {
                flat.norm()
            };
            [along, side, along.cross(side)]
        })
        .collect()
}

/// The middle line of the wire `s` beside the middle of its cable `line`; it starts and ends over or at
/// its pins.
fn strand(line: &[V3], s: &Strand) -> Vec<V3> {
    let (offset, pins) = (s.offset, s.pins.map(|p| v3(p[0], p[1], p[2])));
    let line = plain(line);
    if line.len() < 3 {
        return line;
    }
    let mut wire: Vec<V3> = line
        .iter()
        .zip(frames(&line))
        .map(|(p, [_, side, up])| *p + side * offset[0] + up * offset[1])
        .collect();
    let n = line.len();
    // at the pin, or over it and level with the end of the cable, and a little way straight out
    let over = |end: V3, next: V3, pin: V3, to_pin: bool| {
        let out = (next - end).norm();
        let level = pin + out * (end - pin).dot(out);
        [
            if to_pin { pin } else { level },
            level + out * ((next - end).len() * 0.4),
        ]
    };
    let first = over(line[0], line[1], pins[0], s.to_pin[0]);
    let last = over(line[n - 1], line[n - 2], pins[1], s.to_pin[1]);
    wire.splice(n - 1..n, [last[1], last[0]]);
    wire.splice(0..1, first);
    wire
}

/// A round line along `line`.
fn sweep(line: &[V3], radius: f64, color: [f32; 3], out: &mut Vec<Tri>) {
    let line = plain(line);
    if line.len() < 2 {
        return;
    }
    // the directions out of the sides of the wire, at every point of the line
    let rings: Vec<[(V3, V3); SIDES]> = line
        .iter()
        .zip(frames(&line))
        .map(|(mid, [_, side, up])| {
            std::array::from_fn(|k| {
                let (s, c) = (std::f64::consts::TAU * k as f64 / SIDES as f64).sin_cos();
                let n = side * c + up * s;
                (*mid + n * radius, n)
            })
        })
        .collect();
    let last = line.len() - 1;
    let way = |i: usize| (line[i + 1] - line[i]).norm();
    let p = |v: V3| v.arr().map(|c| c as f32);
    let n = |v: V3| v.arr().map(|c| (c * 127.0).round() as i8);
    let mut tri = |t: [(V3, V3); 3]| {
        out.push(Tri {
            p: t.map(|c| p(c.0)),
            color,
            group: TOP_BODY,
            n: t.map(|c| n(c.1)),
        });
    };
    for w in rings.windows(2) {
        for k in 0..SIDES {
            let l = (k + 1) % SIDES;
            tri([w[0][k], w[0][l], w[1][l]]);
            tri([w[0][k], w[1][l], w[1][k]]);
        }
    }
    for (ring, out) in [(&rings[0], way(0) * -1.0), (&rings[last], way(last - 1))] {
        for k in 1..SIDES - 1 {
            tri([0, k, k + 1].map(|i| (ring[i].0, out)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wire_is_as_thick_as_it_says_and_keeps_its_place() {
        let line = [v3(0.0, 0.0, 0.0), v3(0.0, 0.0, 10.0), v3(20.0, 0.0, 10.0)];
        let mut tris = Vec::new();
        sweep(&line[..2], 0.5, [1.0; 3], &mut tris);
        let far = tris.iter().flat_map(|t| t.p);
        let out = far.map(|p| p[0].hypot(p[1])).fold(0f32, f32::max);
        assert!((out - 0.5).abs() < 1e-4, "{out}");
        assert_eq!(tris.len(), 2 * SIDES + 2 * (SIDES - 2));
        let one = tris.len();
        sweep(&line, 0.5, [1.0; 3], &mut tris);
        assert_eq!(tris.len() - one, 4 * SIDES + 2 * (SIDES - 2));
        // out of one piece into the next the sides do not turn: no triangle crosses the wire
        for t in &tris[one..one + 4 * SIDES] {
            let d =
                |a: usize, b: usize| (0..3).map(|k| (t.p[a][k] - t.p[b][k]).powi(2)).sum::<f32>();
            assert!([d(0, 1), d(1, 2), d(2, 0)].iter().any(|v| *v < 0.5));
        }
    }

    #[test]
    fn a_wire_starts_over_its_pin_and_joins_the_cable() {
        let line = [
            v3(0.0, 0.0, 5.0),
            v3(0.0, 0.0, 10.0),
            v3(20.0, 0.0, 10.0),
            v3(20.0, 0.0, 5.0),
        ];
        let mut s = Strand {
            wire: tr_model::our_id::mint(
                tr_model::our_id::IdKind::Connector,
                &mut tr_model::our_id::SeededIds::new(1),
            ),
            colour: String::new(),
            offset: [0.0; 2],
            radius: 0.5,
            pins: [[3.0, 1.0, 0.0], [18.0, 0.0, 0.0]],
            to_pin: [false; 2],
        };
        let wire = strand(&line, &s);
        assert_eq!(
            wire[0],
            v3(3.0, 1.0, 5.0),
            "level with the end of the cable"
        );
        assert_eq!(wire[1], v3(3.0, 1.0, 7.0));
        assert_eq!(wire[2], line[1]);
        assert_eq!(*wire.last().unwrap(), v3(18.0, 0.0, 5.0));
        assert_eq!(wire.len(), 6);
        // a pin with a place of its own: all the way there
        s.to_pin = [true, false];
        let to_pin = strand(&line, &s);
        assert_eq!(to_pin[0], v3(3.0, 1.0, 0.0));
        assert_eq!(to_pin[1..], wire[1..]);
    }

    #[test]
    fn a_colour_changed_while_no_cable_is_drawn_does_not_end_the_search() {
        use tr_model::our_id::{mint, IdKind, SeededIds};
        let mut ids = SeededIds::new(1);
        let asm = Assembly::new("Sys", &mut ids).unwrap();
        let connectors = [0, 1].map(|_| mint(IdKind::Connector, &mut ids));
        let run = |x: f64, colour: &str| Run {
            id: RunId {
                harness: connectors[0],
                connectors,
            },
            name: "W1".into(),
            exits: [0, 1].map(|k| tr_model::assembly_tubes::Exit {
                connector: connectors[k],
                at: [x + 40.0 * k as f64, 0.0, 0.0],
                out: [0.0, 0.0, 1.0],
            }),
            strands: vec![tr_model::assembly_tubes::Strand {
                wire: connectors[0],
                colour: colour.into(),
                offset: [0.0; 2],
                radius: 0.5,
                pins: [[x, 0.0, 0.0], [x + 40.0, 0.0, 0.0]],
                to_pin: [false; 2],
            }],
            radius: 0.5,
            via: Vec::new(),
        };
        let mut cables = Cables::default();
        let settle = |cables: &mut Cables, x: f64, colour: &str| {
            for _ in 0..2000 {
                cables.update(&asm, vec![run(x, colour)], &[]);
                if !cables.running() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert!(!cables.running());
        };
        settle(&mut cables, 0.0, "red");
        assert_eq!(cables.tubes().len(), 1);
        // the end moves, and before the new way is found it is back with another colour
        cables.update(&asm, vec![run(30.0, "red")], &[]);
        assert!(cables.tubes().is_empty());
        settle(&mut cables, 0.0, "blue");
        assert_eq!(cables.tubes().len(), 1);
    }

    #[test]
    fn colours_by_name() {
        assert_eq!(colour("Red"), colour("red/black"));
        assert_eq!(colour("BU"), colour("blue"));
        assert_eq!(colour(""), NO_COLOUR);
        assert_eq!(colour("mauve"), NO_COLOUR);
        assert_ne!(colour("white"), colour("black"));
    }
}
