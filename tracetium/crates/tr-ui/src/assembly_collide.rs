//! Collisions between the boards of a multi-board assembly (QUEUE Q-237): which part of one board runs into which part
//! of another one, shown in the 3D view, and the stop in front of a collision when a board is placed.
//!
//! The solids are those the 3D view draws. Parts of ONE board against each other are the business of that board's own
//! rule check. Two connectors joined by a Direct connection are meant to be inside each other. A part without a 3D
//! model has no shape and is not checked; the view says how many there are.
//!
//! A cable looks for its own way around everything ([`crate::assembly_cables`]) and follows a moved board, so it stops
//! no board. Where there is no way, [`of_cables`] says what it runs into.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

use tr_3d::collide::{self, overlap, tube_overlap, tubes_overlap, Box3, Overlap, Solid, Tube};
use tr_3d::geom::{v3, Transform as Place};
use tr_3d::route::{GAP, LEAD};
use tr_model::assembly::{Assembly, Axis, ConnectionKind, Transform, ROTATION_ONE};
use tr_model::assembly_tubes::RunId;
use tr_model::our_id::OurId;
use tr_model::units::{Coord, UNITS_PER_MM};
use tr_out::assembly::natural_cmp;

use crate::assembly_cables::{Cables, Tube as Cable};
use crate::assembly_doc::AssemblyDoc;
use crate::view3d::Scene3d;

/// A board stops on multiples of this from where it was, in front of a collision.
const STEP: Coord = UNITS_PER_MM / 100;

/// Places looked at between where a board is and where it should go.
const LOOKS: i64 = 64;

/// Collisions named in the line under the 3D view; the rest is in its menu.
const SHOWN: usize = 3;

/// The solids of one board document in the frame of that board.
#[derive(Default)]
pub struct BoardSolids {
    /// The board itself first, then its parts by designator.
    pub solids: Vec<(Option<String>, Solid)>,
}

impl BoardSolids {
    pub fn of(scene: &Scene3d) -> BoardSolids {
        let solids = scene
            .solids
            .iter()
            .map(|s| {
                let tris = &scene.tris[s.start..s.end];
                let tris = tris
                    .iter()
                    .map(|t| t.p.map(|p| v3(p[0].into(), p[1].into(), p[2].into())));
                (s.part.clone(), Solid::new(tris))
            })
            .filter(|(_, s)| !s.is_empty())
            .collect();
        BoardSolids { solids }
    }
}

/// What can run into something.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Thing {
    /// A board entry, or its part with this designator.
    Board(OurId, Option<String>),
    /// A cable and its name.
    Cable(RunId, String),
    /// Nothing is hit, there is only no room: what a cable without a free way may say.
    NoWay,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Collision {
    pub a: Thing,
    pub b: Thing,
    /// Where, in the assembly (mm).
    pub at: [f32; 3],
    /// How deep, mm.
    pub depth: f64,
}

/// A board of the assembly with its solids.
#[derive(Clone)]
pub struct Placed {
    pub id: OurId,
    pub transform: Transform,
    pub solids: Arc<BoardSolids>,
}

/// What is checked: the boards that are read, and the connectors that belong into each other.
#[derive(Clone, Default)]
pub struct Setup {
    pub boards: Vec<Placed>,
    mated: BTreeSet<(Thing, Thing)>,
}

pub(crate) fn place(t: &Transform) -> Place {
    let o = t.origin.map(|v| v as f64 / UNITS_PER_MM as f64);
    Place {
        r: t.rotation
            .map(|row| row.map(|v| v as f64 / ROTATION_ONE as f64)),
        t: v3(o[0], o[1], o[2]),
    }
}

impl Setup {
    pub fn new(asm: &Assembly, boards: Vec<Placed>) -> Setup {
        let thing = |id: OurId| {
            asm.connector(id)
                .map(|c| Thing::Board(c.board(), Some(c.designator.clone())))
        };
        let mated = asm
            .connections()
            .filter(|c| c.kind() == ConnectionKind::Direct)
            .filter_map(|c| Some((thing(c.a())?, thing(c.b()?)?)))
            .flat_map(|(a, b)| [(a.clone(), b.clone()), (b, a)])
            .collect();
        Setup { boards, mated }
    }

    /// Whether `other` gives the same answer.
    fn same(&self, other: &Setup) -> bool {
        self.mated == other.mated
            && self.boards.len() == other.boards.len()
            && self.boards.iter().zip(&other.boards).all(|(a, b)| {
                a.id == b.id && a.transform == b.transform && Arc::ptr_eq(&a.solids, &b.solids)
            })
    }

    /// The collisions of two boards. With `first` one is enough.
    fn between(&self, a: &Placed, b: &Placed, first: bool) -> Vec<Collision> {
        let (ta, tb) = (place(&a.transform), place(&b.transform));
        let boxes = |p: &Placed, t: &Place| -> Vec<Option<Box3>> {
            let solids = p.solids.solids.iter();
            solids
                .map(|(_, s)| s.bounds().map(|x| x.placed(t)))
                .collect()
        };
        let (boxes_a, boxes_b) = (boxes(a, &ta), boxes(b, &tb));
        let mut found: BTreeMap<(Thing, Thing), Overlap> = BTreeMap::new();
        for ((name_a, solid_a), box_a) in a.solids.solids.iter().zip(&boxes_a) {
            for ((name_b, solid_b), box_b) in b.solids.solids.iter().zip(&boxes_b) {
                let near = matches!((box_a, box_b), (Some(x), Some(y)) if x.meets(y));
                if !near {
                    continue;
                }
                let thing = |p: &Placed, name: &Option<String>| Thing::Board(p.id, name.clone());
                let pair = (thing(a, name_a), thing(b, name_b));
                if self.mated.contains(&pair) {
                    continue;
                }
                if let Some(o) = overlap((solid_a, &ta), (solid_b, &tb)) {
                    let deepest = found.entry(pair).or_insert(o);
                    if o.depth > deepest.depth {
                        *deepest = o;
                    }
                    if first {
                        return collisions(found);
                    }
                }
            }
        }
        collisions(found)
    }

    /// Every collision, in the order of the boards and the natural order of the parts.
    pub fn collisions(&self) -> Vec<Collision> {
        let n = self.boards.len();
        let pairs: Vec<(usize, usize)> = (0..n)
            .flat_map(|i| (i + 1..n).map(move |k| (i, k)))
            .collect();
        let next = Mutex::new(pairs.iter().enumerate());
        let done = Mutex::new(BTreeMap::new());
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
        std::thread::scope(|s| {
            for _ in 0..threads.min(pairs.len()) {
                s.spawn(|| loop {
                    let job = next.lock().unwrap_or_else(|e| e.into_inner()).next();
                    let Some((k, (i, j))) = job else { break };
                    let v = self.between(&self.boards[*i], &self.boards[*j], false);
                    done.lock().unwrap_or_else(|e| e.into_inner()).insert(k, v);
                });
            }
        });
        let done = done.into_inner().unwrap_or_else(|e| e.into_inner());
        done.into_values().flatten().collect()
    }

    /// The first collision of board `id` at `to` with a board it is clear of now. A board it already runs into does
    /// not hold it: that one is being taken out.
    fn new_collision(&self, id: OurId, to: Transform, clear_of: &[usize]) -> Option<Collision> {
        let me = self.boards.iter().find(|b| b.id == id)?;
        let moved = Placed {
            transform: to,
            ..me.clone()
        };
        clear_of.iter().find_map(|i| {
            self.between(&moved, &self.boards[*i], true)
                .into_iter()
                .next()
        })
    }

    fn clear_of(&self, id: OurId) -> Vec<usize> {
        let Some(me) = self.boards.iter().find(|b| b.id == id) else {
            return Vec::new();
        };
        (0..self.boards.len())
            .filter(|i| self.boards[*i].id != id)
            .filter(|i| self.between(me, &self.boards[*i], true).is_empty())
            .collect()
    }

    /// Whether board `id` may be turned to `to`: the collision that is new there.
    pub fn turned(&self, id: OurId, to: Transform) -> Option<Collision> {
        self.new_collision(id, to, &self.clear_of(id))
    }

    /// Board `id` goes along `axis` to `to`: the free place nearest to it on the way back, and what is in front of
    /// it. `None`: the way ends free.
    pub fn stopped(&self, id: OurId, axis: Axis, to: Coord) -> Option<(Coord, Collision)> {
        let me = self.boards.iter().find(|b| b.id == id)?;
        let clear_of = self.clear_of(id);
        let from = me.transform.origin[axis.index()];
        let hit = |v: Coord| {
            let mut t = me.transform;
            t.origin[axis.index()] = v;
            self.new_collision(id, t, &clear_of)
        };
        let mut in_front = hit(to)?;
        let way = to - from;
        let at = |n: i64| from + n * STEP * way.signum();
        // counted in steps from where the board is: step 0 is free, `bad` is not
        let mut bad = way.abs() / STEP + 1;
        let look = (bad / LOOKS).max(1);
        let mut free = 0;
        let mut n = bad - 1;
        while n > 0 {
            match hit(at(n)) {
                Some(c) => (bad, in_front) = (n, c),
                None => {
                    free = n;
                    break;
                }
            }
            n -= look;
        }
        while bad - free > 1 {
            let mid = free + (bad - free) / 2;
            match hit(at(mid)) {
                Some(c) => (bad, in_front) = (mid, c),
                None => free = mid,
            }
        }
        Some((at(free), in_front))
    }
}

fn collisions(found: BTreeMap<(Thing, Thing), Overlap>) -> Vec<Collision> {
    let mut v: Vec<Collision> = found
        .into_iter()
        .map(|((a, b), o)| Collision {
            a,
            b,
            at: o.at.arr().map(|v| v as f32),
            depth: o.depth,
        })
        .collect();
    let by_name = |a: &Thing, b: &Thing| match (a, b) {
        (Thing::Board(_, Some(a)), Thing::Board(_, Some(b)))
        | (Thing::Cable(_, a), Thing::Cable(_, b)) => natural_cmp(a, b),
        _ => rank(a).cmp(&rank(b)),
    };
    v.sort_by(|x, y| by_name(&x.a, &y.a).then_with(|| by_name(&x.b, &y.b)));
    v
}

/// Boards before parts before cables.
fn rank(t: &Thing) -> u8 {
    match t {
        Thing::Board(_, None) => 0,
        Thing::Board(_, Some(_)) => 1,
        Thing::Cable(..) => 2,
        Thing::NoWay => 3,
    }
}

/// `tube` without the first `by` mm at its end `k` (0 or 1), along its middle.
fn shortened(tube: &Tube, k: usize, by: f64) -> Tube {
    let mut points = tube.points.clone();
    if k == 0 {
        points.reverse();
    }
    let mut left = by;
    while let [.., b, a] = points[..] {
        let len = (b - a).len();
        points.pop();
        if len > left {
            points.push(a + (b - a) * (left / len));
            break;
        }
        left -= len;
    }
    if k == 0 {
        points.reverse();
    }
    Tube {
        points,
        radius: tube.radius,
    }
}

/// What the cables without a free way run into; a cable that only has too little room says so, so every one of them
/// is named. `into`: board and designator of the connectors at the two ends of each cable. Its round end is in its
/// own connector and board where it leaves them, that much of it does not count for these two. Close to a shared
/// connector two cables may lie on each other.
pub(crate) fn of_cables(
    cables: &[Cable],
    boards: &[Placed],
    into: &[[Option<(OurId, String)>; 2]],
) -> Vec<Collision> {
    let places: Vec<Place> = boards.iter().map(|b| place(&b.transform)).collect();
    let tubes: Vec<Tube> = cables
        .iter()
        .map(|c| Tube {
            points: c.points.iter().map(|p| v3(p[0], p[1], p[2])).collect(),
            radius: c.radius,
        })
        .collect();
    let near = |i: usize, k: usize, by: f64| {
        let p = [tubes[i].points.first(), tubes[i].points.last()][k].copied()?;
        Some(Box3 { min: p, max: p }.grown(by))
    };
    let thing = |i: usize| Thing::Cable(cables[i].id, cables[i].name.clone());
    let mut all = Vec::new();
    for (i, tube) in tubes.iter().enumerate() {
        if cables[i].free {
            continue;
        }
        for (b, at) in boards.iter().zip(&places) {
            let mut found = BTreeMap::new();
            for (part, solid) in &b.solids.solids {
                let mut open = tube.clone();
                for (k, end) in into[i].iter().enumerate() {
                    let own = |c: &(OurId, String)| {
                        c.0 == b.id && part.as_ref().is_none_or(|p| *p == c.1)
                    };
                    if end.as_ref().is_some_and(own) {
                        open = shortened(&open, k, tube.radius + GAP);
                    }
                }
                let o = tube_overlap(&open, collide::Placed { solid, at }, &[]);
                let Some(o) = o else { continue };
                let deepest = found
                    .entry((thing(i), Thing::Board(b.id, part.clone())))
                    .or_insert(o);
                if o.depth > deepest.depth {
                    *deepest = o;
                }
            }
            all.extend(collisions(found));
        }
        let mut found = BTreeMap::new();
        for (k, other) in tubes.iter().enumerate() {
            // two cables without a way are compared once
            if k == i || (k < i && !cables[k].free) {
                continue;
            }
            // as wide as the search for a way leaves it alone
            let wide = 3.0 * tube.radius.max(other.radius) + LEAD;
            let mut shared = Vec::new();
            for (x, y) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                if cables[i].ends[x] == cables[k].ends[y] {
                    shared.extend([near(i, x, wide), near(k, y, wide)].into_iter().flatten());
                }
            }
            if let Some(o) = tubes_overlap(tube, other, &shared) {
                found.insert((thing(i), thing(k)), o);
            }
        }
        all.extend(collisions(found));
        let named = all.iter().any(|c| [&c.a, &c.b].contains(&&thing(i)));
        if !named {
            let middle = cables[i].points.get(cables[i].points.len() / 2);
            all.push(Collision {
                a: thing(i),
                b: Thing::NoWay,
                at: middle.map_or([0.0; 3], |p| p.map(|v| v as f32)),
                depth: 0.0,
            });
        }
    }
    all
}

/// `MB1 U3`, `MB1 board` for the board itself, `Chassis` for a mechanical part, `cable W1`.
pub fn thing_text(asm: &Assembly, t: &Thing) -> String {
    let board = |id| asm.placed(id).map_or("?", |p| p.0);
    match t {
        // a mechanical part is one thing
        Thing::Board(id, None) if asm.part(*id).is_some() => board(*id).to_string(),
        Thing::Board(id, Some(p)) => format!("{} {p}", board(*id)),
        Thing::Board(id, None) => format!("{} board", board(*id)),
        Thing::Cable(_, name) => format!("cable {name}"),
        Thing::NoWay => "no free way".into(),
    }
}

/// `MB1 U3 – MB2 board`
pub fn collision_text(asm: &Assembly, c: &Collision) -> String {
    format!("{} – {}", thing_text(asm, &c.a), thing_text(asm, &c.b))
}

/// The collisions of the assembly as it is drawn; looked for on a worker thread after every change.
#[derive(Default)]
pub struct Checker {
    /// What `found` is about.
    of: Option<Setup>,
    found: Vec<Collision>,
    /// The check broke off; it is not tried again for the same boards.
    failed: bool,
    running: Option<(Setup, Receiver<Vec<Collision>>)>,
}

impl Checker {
    /// Takes a finished check and starts one when `now` is something new. `true`: [`Self::found`] is another one.
    pub fn update(&mut self, now: &Setup) -> bool {
        let mut news = false;
        if let Some((setup, rx)) = self.running.take() {
            match rx.try_recv() {
                Ok(found) => {
                    news = true;
                    (self.of, self.found, self.failed) = (Some(setup), found, false);
                }
                Err(TryRecvError::Empty) => self.running = Some((setup, rx)),
                Err(TryRecvError::Disconnected) => {
                    news = true;
                    (self.of, self.found, self.failed) = (Some(setup), Vec::new(), true);
                }
            }
        }
        let known = self.of.as_ref().is_some_and(|s| s.same(now));
        if !known && !self.found.is_empty() {
            // the boards are somewhere else by now
            self.found.clear();
            news = true;
        }
        if !known && self.running.is_none() {
            let (tx, rx) = std::sync::mpsc::channel();
            let setup = now.clone();
            std::thread::spawn(move || {
                let _ = tx.send(setup.collisions());
            });
            self.running = Some((now.clone(), rx));
        }
        news
    }

    pub fn found(&self) -> &[Collision] {
        &self.found
    }

    pub fn running(&self) -> bool {
        self.running.is_some()
    }
}

/// The line about collisions under the 3D view. Returns the collision that was clicked.
pub fn line(
    ui: &mut egui::Ui,
    asm: &Assembly,
    checker: &Checker,
    cables: &Cables,
    unchecked: &[String],
) -> Option<Collision> {
    let mut clicked = None;
    let found: Vec<&Collision> = checker.found().iter().chain(cables.found()).collect();
    ui.horizontal(|ui| {
        if checker.running() || cables.running() {
            ui.weak("Looking for collisions…");
            return;
        }
        if checker.failed || cables.failed() {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "The search for collisions failed",
            );
        } else if found.is_empty() {
            ui.label("No collisions");
        } else {
            let s = if found.len() == 1 { "" } else { "s" };
            ui.colored_label(
                ui.visuals().error_fg_color,
                format!("{} collision{s}", found.len()),
            )
            .on_hover_text(
                "Boards and parts that run into each other, drawn red. Two connectors joined by a Direct connection \
                 may be inside each other. A cable goes around everything by itself and is listed when it finds no way. \
                 Overlaps up to 0.1 mm count as touching.",
            );
        }
        let mut entry = |ui: &mut egui::Ui, c: &Collision| {
            let hit = ui
                .link(collision_text(asm, c))
                .on_hover_text(match c.b {
                    Thing::NoWay => {
                        format!("It needs {GAP} mm of room on every side – click shows the cable")
                    }
                    _ => format!("{:.2} mm deep – click shows it", c.depth),
                })
                .clicked();
            if hit {
                clicked = Some(c.clone());
            }
            hit
        };
        for c in found.iter().take(SHOWN) {
            entry(ui, c);
        }
        if found.len() > SHOWN {
            ui.menu_button(format!("and {} more", found.len() - SHOWN), |ui| {
                egui::ScrollArea::vertical()
                    .max_height(300.0)
                    .show(ui, |ui| {
                        for c in &found[SHOWN..] {
                            if entry(ui, c) {
                                ui.close();
                            }
                        }
                    });
            });
        }
        if !unchecked.is_empty() {
            let n = unchecked.len();
            let s = if n == 1 { "" } else { "s" };
            let mut names = unchecked[..n.min(60)].join(", ");
            if n > 60 {
                names.push_str(&format!(" and {} more", n - 60));
            }
            ui.weak(format!("{n} part{s} without a 3D model not checked"))
                .on_hover_text(names);
        }
    });
    clicked
}

impl AssemblyDoc {
    /// The boards as the 3D view has them; `None` while one of them is still being read or built.
    fn collision_setup(&self) -> Option<Setup> {
        (!self.view3d.building()).then(|| self.view3d.setup(self.assembly()))
    }

    /// What is said about a board that goes somewhere while the shapes are not known yet.
    pub(crate) fn not_looked(&self) -> Option<String> {
        (self.stop_at_collisions && self.collision_setup().is_none())
            .then(|| "Not checked for collisions: the boards are still being read".to_string())
    }

    /// Where board `id` may go along `axis` instead of `to`, and why not further. `None`: to `to`, because it is free
    /// there, Stop at Collisions is off, or the shapes are not known yet.
    pub(crate) fn stop_before(&self, id: OurId, axis: Axis, to: Coord) -> Option<(Coord, String)> {
        if !self.stop_at_collisions {
            return None;
        }
        let (at, c) = self.collision_setup()?.stopped(id, axis, to)?;
        Some((at, collision_text(self.assembly(), &c)))
    }

    /// What board `id` would run into when it is turned to `to`.
    pub(crate) fn turn_blocked(&self, id: OurId, to: Transform) -> Option<String> {
        if !self.stop_at_collisions {
            return None;
        }
        let c = self.collision_setup()?.turned(id, to)?;
        Some(collision_text(self.assembly(), &c))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tr_model::our_id::OsIds;

    /// A board 40 × 40 × 1.6 mm with a part of 10 × 10 × 5 mm on it.
    fn board(part: &str) -> Arc<BoardSolids> {
        let block = |min: [f64; 2], max: [f64; 2], z0: f64, z1: f64| {
            let line = |start| tr_3d::brep::Seg::Line { start };
            let outline = vec![
                line(min),
                line([max[0], min[1]]),
                line(max),
                line([min[0], max[1]]),
            ];
            let mesh = tr_3d::view::extrusion_mesh(&[outline], z0, z1, 0.05);
            Solid::of_mesh(&mesh, &Place::IDENTITY)
        };
        Arc::new(BoardSolids {
            solids: vec![
                (None, block([0.0, 0.0], [40.0, 40.0], 0.0, 1.6)),
                (
                    Some(part.into()),
                    block([5.0, 15.0], [15.0, 25.0], 1.6, 6.6),
                ),
            ],
        })
    }

    /// Two boards with a connector each; the second one upside down, `up` mm above the first.
    fn sandwich(up: i64, joined: bool) -> (Assembly, Setup) {
        let mut asm = Assembly::new("Stack", &mut OsIds).unwrap();
        let mut boards = Vec::new();
        let mut connectors = Vec::new();
        for (name, part) in [("MB1", "J1"), ("MB2", "J7")] {
            let id = asm
                .add_board(&mut OsIds, &format!("{name}.PrjPcb"), "a.PcbDoc")
                .unwrap();
            let b = asm.board_mut(id).unwrap();
            b.designator = name.into();
            if name == "MB2" {
                b.transform = b.transform.quarter_turned(Axis::X, 2);
                b.transform.origin = [0, 40 * UNITS_PER_MM, up * UNITS_PER_MM];
            }
            boards.push(Placed {
                id,
                transform: b.transform,
                solids: board(part),
            });
            connectors.push(
                asm.add_connector(&mut OsIds, id, part, None, &["1"])
                    .unwrap(),
            );
        }
        if joined {
            asm.connect_direct(&mut OsIds, connectors[0], connectors[1])
                .unwrap();
        }
        let setup = Setup::new(&asm, boards);
        (asm, setup)
    }

    fn texts(asm: &Assembly, s: &Setup) -> Vec<String> {
        s.collisions()
            .iter()
            .map(|c| collision_text(asm, c))
            .collect()
    }

    #[test]
    fn connectors_that_are_joined_belong_into_each_other() {
        let (asm, apart) = sandwich(14, false);
        assert_eq!(texts(&asm, &apart), Vec::<String>::new());
        let (asm, close) = sandwich(10, false);
        assert_eq!(texts(&asm, &close), ["MB1 J1 – MB2 J7"]);
        // the parts share a block 3.2 mm high
        let depth = close.collisions()[0].depth;
        assert!(depth > tr_3d::collide::TOLERANCE && depth < 3.21, "{depth}");
        let (asm, joined) = sandwich(10, true);
        assert_eq!(texts(&asm, &joined), Vec::<String>::new());
        // too close: each connector is in the other board
        let (asm, joined) = sandwich(6, true);
        assert_eq!(
            texts(&asm, &joined),
            ["MB1 board – MB2 J7", "MB1 J1 – MB2 board"]
        );
    }

    #[test]
    fn a_board_stops_at_the_last_free_place() {
        let (_, s) = sandwich(30, false);
        let id = s.boards[1].id;
        let z = |mm: f64| (mm * UNITS_PER_MM as f64).round() as Coord;
        let (at, c) = s.stopped(id, Axis::Z, z(10.0)).unwrap();
        // 6.6 mm of part and board on both sides, 0.1 mm count as touching
        assert!((at - z(13.1)).abs() <= STEP, "{at}");
        assert_eq!(
            (c.a, c.b),
            (
                Thing::Board(id, Some("J7".into())),
                Thing::Board(s.boards[0].id, Some("J1".into()))
            )
        );
        assert_eq!(s.stopped(id, Axis::Z, z(13.2)), None);
        assert_eq!(s.stopped(id, Axis::Z, z(-40.0)), None);
        // sideways, from where the parts are beside each other
        let mut s = s;
        s.boards[1].transform.origin = [z(20.0), z(40.0), z(10.0)];
        let (at, _) = s.stopped(id, Axis::X, z(0.0)).unwrap();
        assert!((at - z(9.9)).abs() <= STEP, "{at}");
        // a board that is in another one is not held
        s.boards[1].transform.origin = [0, z(40.0), z(10.0)];
        assert_eq!(s.stopped(id, Axis::X, z(5.0)), None);
    }

    /// Cables from J1 to J7 of two boards that stand apart, straight through what is in between.
    #[test]
    fn a_cable_without_a_way_names_what_it_runs_into() {
        let (asm, s) = sandwich(30, false);
        let ends: Vec<OurId> = s
            .boards
            .iter()
            .map(|b| {
                let c = asm.connectors().find(|c| c.board() == b.id);
                c.unwrap().id()
            })
            .collect();
        let into = [("J1", 0), ("J7", 1)].map(|(d, b)| Some((s.boards[b].id, d.to_string())));
        let cable = |name: &str, points: &[[f64; 3]], free: bool| Cable {
            id: RunId {
                harness: ends[0],
                connectors: [ends[0], ends[1]],
            },
            name: name.into(),
            ends: [ends[0], ends[1]],
            points: points.to_vec(),
            radius: 1.0,
            via: vec![],
            free,
        };
        let said = |cables: &[Cable]| -> Vec<String> {
            let into = vec![into.clone(); cables.len()];
            let v = of_cables(cables, &s.boards, &into);
            v.iter().map(|c| collision_text(&asm, c)).collect()
        };
        let none: Vec<String> = vec![];
        // from the top of J1 (z 6.6) up to J7 (z 23.4): the connectors are its own
        let up = [[10.0, 20.0, 6.6], [10.0, 20.0, 23.4]];
        assert_eq!(said(&[cable("W1", &up, false)]), ["cable W1 – no free way"]);
        // a wire soldered to its board starts on it; far from its ends the board counts
        let away = [[30.0, 5.0, 1.6], [30.0, 5.0, 15.0]];
        assert_eq!(
            said(&[cable("W1", &away, false)]),
            ["cable W1 – no free way"]
        );
        // back into its own board and its own connector
        let back = [away[0], [30.0, 5.0, 4.6], [30.0, 5.0, 0.8]];
        assert_eq!(said(&[cable("W1", &back, false)]), ["cable W1 – MB1 board"]);
        let own = [
            up[0],
            [10.0, 20.0, 12.0],
            [2.0, 20.0, 12.0],
            [2.0, 20.0, 4.0],
            [20.0, 20.0, 4.0],
        ];
        assert_eq!(said(&[cable("W1", &own, false)]), ["cable W1 – MB1 J1"]);
        let through = [
            [10.0, 20.0, 6.6],
            [10.0, 20.0, 15.0],
            [35.0, 35.0, 15.0],
            [35.0, 35.0, -15.0],
            [70.0, 35.0, -15.0],
            [70.0, 20.0, 24.0],
        ];
        assert_eq!(
            said(&[cable("W1", &through, false)]),
            ["cable W1 – MB1 board"]
        );
        // a cable that found its way is not looked at, but counts for one that did not
        assert_eq!(said(&[cable("W1", &through, true)]), none);
        let across = [[60.0, 35.0, 0.0], [60.0, 35.0, -15.0], [60.0, 0.0, -15.0]];
        for free in [true, false] {
            assert_eq!(
                said(&[cable("W2", &through, free), cable("W10", &across, false)])
                    .last()
                    .map(String::as_str),
                Some(if free {
                    "cable W10 – cable W2"
                } else {
                    "cable W2 – cable W10"
                })
            );
        }
        // close to the connector they share two cables may touch, further out not
        let short = [up[0], [10.0, 20.0, 12.0], [40.0, 60.0, 12.0]];
        assert_eq!(
            said(&[cable("W1", &up, true), cable("W2", &short, false)]),
            ["cable W2 – no free way"]
        );
        let long = [up[0], [10.0, 20.0, 16.0], [40.0, 60.0, 16.0]];
        assert_eq!(
            said(&[cable("W1", &up, true), cable("W2", &long, false)]),
            ["cable W2 – cable W1"]
        );
    }

    /// A check that breaks off is reported and not started again and again for the same boards.
    #[test]
    fn a_check_that_breaks_off_ends() {
        let (_, setup) = sandwich(10, false);
        let (tx, rx) = std::sync::mpsc::channel();
        drop(tx);
        let mut c = Checker {
            running: Some((setup.clone(), rx)),
            ..Checker::default()
        };
        assert!(c.update(&setup));
        assert!(c.failed && !c.running());
        assert!(!c.update(&setup) && !c.running());
        // moved boards are looked at again
        let (_, moved) = sandwich(14, false);
        c.update(&moved);
        assert!(c.running());
    }

    /// A very long way does not take longer than a short one.
    #[test]
    fn the_whole_range_of_places() {
        let (_, mut s) = sandwich(30, false);
        let id = s.boards[1].id;
        let far = tr_model::assembly::PLACEMENT_LIMIT;
        s.boards[1].transform.origin[2] = far;
        let (at, _) = s.stopped(id, Axis::Z, 10 * UNITS_PER_MM).unwrap();
        assert!((at - 131 * UNITS_PER_MM / 10).abs() <= STEP, "{at}");
    }
}
