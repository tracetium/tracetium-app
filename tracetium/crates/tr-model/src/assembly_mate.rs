//! Where a board goes when its connectors are plugged into the connectors of another board of the assembly
//! ([`mate`]): the pins that the direct connections join lie over each other, and the sides that carry the
//! connectors face each other. Nothing here reads a file or changes the assembly.
//!
//! * Pins: a pin is where its pads are (their mean place when several have its number). The turn and the shift of the
//!   board are the ones with the smallest sum of squared distances between joined pins; a turn within 0.01° of a
//!   whole quarter turn is taken as that quarter turn, so the stored matrix is exact. The place is rounded to 1 µm.
//! * [`FIT`]: joined pins further apart than this do not lie over each other – the connectors are joined by a cable,
//!   or the pin map is mirrored. Of several connections between the two boards the one with the most pairs that fits
//!   counts, and every other one that fits together with it.
//! * Sides: a connector points away from the side its component is on. A through-hole one may be soldered in from
//!   the other side. One row of pins fits either way up, so the sides are chosen for all connections between the two
//!   boards together: the most pins over each other, then the sides the files give.
//! * Distance: neither board file says how deep a plug goes into its socket. The boards are put as far apart as the
//!   taller of the joined connectors is high ([`NO_HEIGHT`] when no height is known); the caller says so.
//! * A connector is taken as pointing straight away from its board. An angled one leaves its board lying flat too.
//!
//! Licence: MIT OR Apache-2.0.

use std::collections::{BTreeMap, BTreeSet};

use crate::assembly::{
    pin_order, Assembly, Connection, ConnectionKind, ConnectorRef, Transform, ROTATION_ONE,
};
use crate::assembly_check::BoardFacts;
use crate::board::Board;
use crate::ids::ComponentId;
use crate::our_id::OurId;
use crate::units::{to_mm, Coord, UNITS_PER_MM};
use crate::Side;

/// Largest distance of two joined pins that still lie over each other: 1 mm (the pads of a plug and its socket are
/// often not in the same place).
pub const FIT: Coord = UNITS_PER_MM;
/// The distance between two boards whose connectors have no height: 10 mm.
pub const NO_HEIGHT: Coord = 10 * UNITS_PER_MM;
/// The thickness of a board whose stack-up has none, as the 3D view draws it: 1.6 mm.
const NO_THICKNESS: Coord = 16 * UNITS_PER_MM / 10;

/// Where a component is on its board, as far as plugging it in needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seat {
    pub side: Side,
    /// Every pin is a through hole.
    pub through: bool,
    /// How far it stands out from its side of the board; 0 = not known.
    pub height: Coord,
    /// Pin number → place on the board.
    pub pins: BTreeMap<String, [Coord; 2]>,
}

/// The thickness of `board` and the seats of its components by designator (a repeated designator is left out: it
/// says no place).
pub fn seats(board: &Board) -> (Coord, BTreeMap<String, Seat>) {
    let mut pads: BTreeMap<ComponentId, BTreeMap<&str, ([i128; 2], i128)>> = BTreeMap::new();
    for pad in board.pads().iter() {
        if let (Some(c), false) = (pad.component, pad.name.is_empty()) {
            let (sum, n) = pads
                .entry(c)
                .or_default()
                .entry(pad.name.as_str())
                .or_default();
            sum[0] += i128::from(pad.position.x);
            sum[1] += i128::from(pad.position.y);
            *n += 1;
        }
    }
    let mut surface: BTreeSet<ComponentId> = BTreeSet::new();
    for pad in board.pads().iter() {
        if let (Some(c), None) = (pad.component, &pad.hole) {
            surface.insert(c);
        }
    }
    let mut heights: BTreeMap<ComponentId, Coord> = BTreeMap::new();
    for body in board.bodies().iter() {
        if let Some(c) = body.component {
            let h = heights.entry(c).or_default();
            *h = (*h).max(body.overall);
        }
    }
    let mut out: BTreeMap<String, Option<Seat>> = BTreeMap::new();
    for c in board.components().iter() {
        let pins = pads.remove(&c.id).unwrap_or_default();
        let seat = Seat {
            side: c.side,
            through: !pins.is_empty() && !surface.contains(&c.id),
            height: heights
                .get(&c.id)
                .copied()
                .unwrap_or(0)
                .max(c.height)
                .max(0),
            pins: pins
                .into_iter()
                .map(|(name, (sum, n))| (name.to_string(), sum.map(|v| (v / n) as Coord)))
                .collect(),
        };
        out.entry(c.designator.clone())
            .and_modify(|s| *s = None)
            .or_insert(Some(seat));
    }
    let thickness = match board.stackup().thickness() {
        t if t > 0 => t,
        _ => NO_THICKNESS,
    };
    (
        thickness,
        out.into_iter().filter_map(|(k, s)| Some((k, s?))).collect(),
    )
}

/// The outcome of [`mate`].
#[derive(Debug, Clone, PartialEq)]
pub struct Mated {
    /// The new placement of the moved board.
    pub transform: Transform,
    /// The connections whose pins lie over each other: connector of the moved board, connector of the other one.
    pub connectors: Vec<(OurId, OurId)>,
    /// The other direct connections between the two boards: their pins are not over each other.
    pub missed: Vec<(OurId, OurId)>,
    /// The direct connections with a connector that is not on its board any more.
    pub gone: Vec<(OurId, OurId)>,
    /// The distance between the two facing sides.
    pub gap: Coord,
    /// The distance is the height of a connector; `false` = [`NO_HEIGHT`].
    pub gap_known: bool,
    /// The largest distance of two joined pins, mm.
    pub off_mm: f64,
}

/// The end of `n` on `moved` and the one on the other board, for a direct connection between two boards.
fn ends<'a>(
    asm: &'a Assembly,
    n: &Connection,
    moved: OurId,
) -> Option<(&'a ConnectorRef, &'a ConnectorRef)> {
    if n.kind() != ConnectionKind::Direct {
        return None;
    }
    let (a, b) = (asm.connector(n.a())?, asm.connector(n.b()?)?);
    match (a.board() == moved, b.board() == moved) {
        (true, false) => Some((a, b)),
        (false, true) => Some((b, a)),
        _ => None,
    }
}

/// The boards that direct connections join to `board`, the one with the most joined pins first, then in designator
/// order.
pub fn mates_of(asm: &Assembly, board: OurId) -> Vec<OurId> {
    let mut pins: BTreeMap<OurId, usize> = BTreeMap::new();
    for n in asm.connections() {
        if let Some((_, other)) = ends(asm, n, board) {
            *pins.entry(other.board()).or_default() += n.pin_map().len();
        }
    }
    let name = |id: OurId| asm.board(id).map_or("", |b| b.designator.as_str());
    let mut out: Vec<(OurId, usize)> = pins.into_iter().collect();
    out.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| pin_order(name(a.0), name(b.0)))
            .then_with(|| a.0.cmp(&b.0))
    });
    out.into_iter().map(|(id, _)| id).collect()
}

/// Two joined pins, mm: of the moved board and of the other one.
type Pair = ([f64; 2], [f64; 2]);

/// A flat turn and shift: `q = turn · (x, flip · y) + shift` (mm).
struct Flat {
    /// Cosine and sine of the turn.
    turn: [f64; 2],
    shift: [f64; 2],
    /// Largest distance of a pair after it.
    off: f64,
}

/// The best flat turn and shift of `pairs` (moved, other), after mirroring Y when `flip` is −1. `None` when the pins
/// do not say how the board is turned (fewer than two different places).
fn fit(pairs: &[Pair], flip: f64) -> Option<Flat> {
    let n = pairs.len() as f64;
    if pairs.len() < 2 {
        return None;
    }
    let from = |p: [f64; 2]| [p[0], flip * p[1]];
    let mean = |f: &dyn Fn(&Pair) -> [f64; 2]| {
        let s = pairs
            .iter()
            .map(f)
            .fold([0.0; 2], |s, p| [s[0] + p[0], s[1] + p[1]]);
        [s[0] / n, s[1] / n]
    };
    let (a, b) = (mean(&|p| from(p.0)), mean(&|p| p.1));
    let (mut dot, mut cross, mut spread) = (0.0, 0.0, 0.0);
    for (p, q) in pairs {
        let p = from(*p);
        let (px, py, qx, qy) = (p[0] - a[0], p[1] - a[1], q[0] - b[0], q[1] - b[1]);
        dot += px * qx + py * qy;
        cross += px * qy - py * qx;
        spread += px * px + py * py;
    }
    if spread < 1e-6 || dot.hypot(cross) < 1e-9 {
        return None;
    }
    let degrees = cross.atan2(dot).to_degrees();
    let quarter = (degrees / 90.0).round();
    let turn = if (degrees - quarter * 90.0).abs() < 0.01 {
        match (quarter as i32).rem_euclid(4) {
            0 => [1.0, 0.0],
            1 => [0.0, 1.0],
            2 => [-1.0, 0.0],
            _ => [0.0, -1.0],
        }
    } else {
        let r = degrees.to_radians();
        [r.cos(), r.sin()]
    };
    let turned = |p: [f64; 2]| {
        [
            turn[0] * p[0] - turn[1] * p[1],
            turn[1] * p[0] + turn[0] * p[1],
        ]
    };
    let ta = turned(a);
    let shift = [b[0] - ta[0], b[1] - ta[1]];
    let off = pairs
        .iter()
        .map(|(p, q)| {
            let t = turned(from(*p));
            (t[0] + shift[0] - q[0]).hypot(t[1] + shift[1] - q[1])
        })
        .fold(0.0, f64::max);
    Some(Flat { turn, shift, off })
}

/// `a · b` of two stored rotations.
fn product(a: &[[i64; 3]; 3], b: &[[i64; 3]; 3]) -> [[i64; 3]; 3] {
    let one = i128::from(ROTATION_ONE);
    [0, 1, 2].map(|i| {
        [0, 1, 2].map(|j| {
            let v: i128 = (0..3)
                .map(|k| i128::from(a[i][k]) * i128::from(b[k][j]))
                .sum();
            // nearest, both signs alike
            let half = if v < 0 { -one / 2 } else { one / 2 };
            ((v + half) / one) as i64
        })
    })
}

/// The placement of board entry `moved` plugged into board entry `other`, which stays where it is (module text).
/// `Err` says in a sentence why there is none.
pub fn mate(
    asm: &Assembly,
    boards: &BTreeMap<OurId, Result<BoardFacts, String>>,
    moved: OurId,
    other: OurId,
) -> Result<Mated, String> {
    let entry = |id: OurId| {
        asm.board(id)
            .ok_or_else(|| "the board is not in the assembly any more".to_string())
    };
    let (m, o) = (entry(moved)?, entry(other)?);
    let read = |id: OurId, name: &str| match boards.get(&id) {
        Some(Ok(f)) => Ok(f),
        Some(Err(why)) => Err(format!("{name} is not read: {why}")),
        None => Err(format!("{name} is not read")),
    };
    let (mf, of) = (read(moved, &m.designator)?, read(other, &o.designator)?);

    // every connection between the two whose connectors are on the boards
    struct Joint {
        ends: (OurId, OurId),
        names: String,
        /// The sides the two connectors point away from: as the files say, then what through holes allow besides.
        sides: Vec<(Side, Side)>,
        height: Coord,
        pairs: Vec<Pair>,
    }
    let back = |side: Side| match side {
        Side::Top => Side::Bottom,
        Side::Bottom => Side::Top,
    };
    let mut joints: Vec<Joint> = Vec::new();
    let mut gone: Vec<(OurId, OurId)> = Vec::new();
    let mut why = format!("{} and {} are not connected", m.designator, o.designator);
    for n in asm.connections() {
        let Some((a, b)) = ends(asm, n, moved).filter(|(_, b)| b.board() == other) else {
            continue;
        };
        let names = format!(
            "{}:{} and {}:{}",
            m.designator, a.designator, o.designator, b.designator
        );
        let (Some(sa), Some(sb)) = (mf.seat(&a.designator), of.seat(&b.designator)) else {
            why = format!("{names}: a connector is not on its board – Reload Boards");
            gone.push((a.id(), b.id()));
            continue;
        };
        let mm = |p: &[Coord; 2]| p.map(to_mm);
        let swap = n.a() != a.id();
        let pairs: Vec<_> = n
            .pin_map()
            .iter()
            .filter_map(|(x, y)| {
                let (x, y) = if swap { (y, x) } else { (x, y) };
                Some((mm(sa.pins.get(x)?), mm(sb.pins.get(y)?)))
            })
            .collect();
        joints.push(Joint {
            ends: (a.id(), b.id()),
            names,
            sides: [
                Some((sa.side, sb.side)),
                sa.through.then(|| (back(sa.side), sb.side)),
                sb.through.then(|| (sa.side, back(sb.side))),
            ]
            .into_iter()
            .flatten()
            .collect(),
            height: sa.height.max(sb.height),
            pairs,
        });
    }
    joints.sort_by_key(|j| std::cmp::Reverse(j.pairs.len()));

    // facing sides: connectors on the same side of both boards mean that one board lies upside down on the other
    let flip = |sides: (Side, Side)| if sides.0 == sides.1 { -1.0 } else { 1.0 };
    let limit = to_mm(FIT);
    // one row of pins fits with either side down, so the sides are chosen for all connections together: the most pins
    // over each other, then the sides the files give for the most of them, then the better fit
    struct Choice {
        flat: Flat,
        sides: (Side, Side),
        joints: Vec<usize>,
        /// Pins over each other, connections whose files give these sides.
        score: (usize, usize),
    }
    let mut best: Option<Choice> = None;
    let mut tried: Vec<(Side, Side)> = Vec::new();
    for sides in joints.iter().flat_map(|j| j.sides.iter().copied()) {
        if tried.contains(&sides) {
            continue;
        }
        tried.push(sides);
        let may: Vec<usize> = (0..joints.len())
            .filter(|&i| joints[i].sides.contains(&sides) && !joints[i].pairs.is_empty())
            .collect();
        for &start in &may {
            let on = |pairs: &[Pair]| fit(pairs, flip(sides)).filter(|f| f.off <= limit);
            let mut pairs = joints[start].pairs.clone();
            let Some(mut flat) = on(&pairs) else {
                continue;
            };
            let mut taken = vec![start];
            for &i in may.iter().filter(|&&i| i != start) {
                let before = pairs.len();
                pairs.extend_from_slice(&joints[i].pairs);
                match on(&pairs) {
                    Some(f) => {
                        flat = f;
                        taken.push(i);
                    }
                    None => pairs.truncate(before),
                }
            }
            let as_filed = taken.iter().filter(|&&i| joints[i].sides[0] == sides);
            let score = (pairs.len(), as_filed.count());
            let all = taken.len() == may.len();
            if best.as_ref().is_none_or(|b| {
                score > b.score || (score == b.score && flat.off + 1e-6 < b.flat.off)
            }) {
                best = Some(Choice {
                    flat,
                    sides,
                    joints: taken,
                    score,
                });
            }
            if all {
                break;
            }
        }
    }
    let Some(Choice {
        flat,
        sides,
        joints: taken,
        ..
    }) = best
    else {
        if let Some(j) = joints.first() {
            why = match fit(&j.pairs, flip(j.sides[0])) {
                Some(f) => format!(
                    "the pins of {} do not lie over each other (up to {:.1} mm apart) – they are joined by a cable, \
                     or the pin map is mirrored",
                    j.names, f.off
                ),
                None => format!(
                    "{} have fewer than two joined pins, which does not say how the board is turned",
                    j.names
                ),
            };
        }
        return Err(why);
    };
    let height = taken.iter().map(|&i| joints[i].height).max().unwrap_or(0);
    let connectors: Vec<_> = taken.iter().map(|&i| joints[i].ends).collect();
    let missed = (0..joints.len())
        .filter(|i| !taken.contains(i))
        .map(|i| joints[i].ends)
        .collect();

    // the moved board in the coordinates of the other one
    let s = flip(sides);
    let gap = if height > 0 { height } else { NO_HEIGHT };
    let face = |side: Side, thickness: Coord| match side {
        Side::Top => thickness,
        Side::Bottom => 0,
    };
    let out = match sides.1 {
        Side::Top => 1.0,
        Side::Bottom => -1.0,
    };
    let z = to_mm(face(sides.1, of.thickness())) + out * to_mm(gap)
        - s * to_mm(face(sides.0, mf.thickness()));
    let unit = |v: f64| (v * ROTATION_ONE as f64).round() as i64;
    let [cos, sin] = flat.turn;
    let within = [
        [unit(cos), unit(-sin * s), 0],
        [unit(sin), unit(cos * s), 0],
        [0, 0, unit(s)],
    ];
    let at = o
        .transform
        .apply_mm([flat.shift[0], flat.shift[1], z])
        .map(|v| (v * 1000.0).round() * (UNITS_PER_MM / 1000) as f64);
    if at.iter().any(|v| !v.is_finite() || v.abs() > 1e18) {
        return Err("the place is out of range".to_string());
    }
    Ok(Mated {
        transform: Transform {
            origin: at.map(|v| v as Coord),
            rotation: product(&o.transform.rotation, &within),
        },
        connectors,
        missed,
        gone,
        gap,
        gap_known: height > 0,
        off_mm: flat.off,
    })
}
