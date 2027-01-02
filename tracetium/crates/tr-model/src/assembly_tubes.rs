//! The cables of a multi-board assembly as round tubes ([`runs`]): between which places each one runs, how thick it
//! is and where its wires lie in it. The way in between is found elsewhere (`tr_3d::route`); nothing here is stored.
//!
//! * A cable runs between two connectors of a harness that wires join, when both are plugged into a board that is
//!   read or into a connector of a mechanical part. A harness with three connectors has up to three cables. A wire with a free end is not in one.
//! * A cable leaves its connector straight away from the side of the board the connector is on, in the middle of the
//!   pins its wires go to. An angled connector is not recognised.
//! * A wire is as thick as its file says; else as its conductor needs with an insulation of 0.3 mm; else 1.6 mm.
//!   The wires lie side by side around the middle of the cable; the cable is as thick as they need.
//!
//! Licence: MIT OR Apache-2.0.

use std::collections::BTreeMap;

use crate::assembly::{Assembly, ROTATION_ONE};
use crate::assembly_check::{BoardFacts, Harnesses};
use crate::harness::Wire;
use crate::our_id::OurId;
use crate::units::{to_mm, Coord};
use crate::Side;

/// Radius of a wire whose file gives neither its diameter nor its conductor, mm.
pub const WIRE_RADIUS: f64 = 0.8;
/// Insulation around a conductor of a known cross-section, mm.
const INSULATION: f64 = 0.3;

/// Which cable of the assembly: the harness entry and the two connectors of the harness, the smaller ID first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RunId {
    pub harness: OurId,
    pub connectors: [OurId; 2],
}

/// Where a cable leaves a connector of a board, in the space of the assembly (mm).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Exit {
    /// The connector reference it is plugged into.
    pub connector: OurId,
    pub at: [f64; 3],
    /// Unit vector out of the connector.
    pub out: [f64; 3],
}

/// A wire of a cable.
#[derive(Debug, Clone, PartialEq)]
pub struct Strand {
    pub wire: OurId,
    /// As the harness file names it.
    pub colour: String,
    /// Its middle from the middle of the cable, mm.
    pub offset: [f64; 2],
    pub radius: f64,
    /// The pins it goes to, in the space of the assembly, in the order of [`RunId::connectors`].
    pub pins: [[f64; 3]; 2],
    /// Per end: it goes all the way to its pin, a place of its own on a mechanical part. `false`: it ends over the pin,
    /// level with the end of the cable.
    pub to_pin: [bool; 2],
}

/// A cable between two connectors.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    pub id: RunId,
    /// `W1`, or `W1 P1–P3` when the harness has more than two connectors.
    pub name: String,
    /// In the order of [`RunId::connectors`].
    pub exits: [Exit; 2],
    pub strands: Vec<Strand>,
    pub radius: f64,
    /// The points of the stored route (mm), from the first exit to the second; none = the program finds the way.
    pub via: Vec<[f64; 3]>,
}

/// The radius of `wire`, mm.
pub fn wire_radius(wire: &Wire) -> f64 {
    if wire.diameter > 0 {
        to_mm(wire.diameter) / 2.0
    } else if wire.area > 0 {
        // stored in µm²
        (wire.area as f64 / 1e6 / std::f64::consts::PI).sqrt() + INSULATION
    } else {
        WIRE_RADIUS
    }
}

/// Places for the middles of wires with these radii, the thick ones in the middle, and the radius around all.
fn bundle(radii: &[f64]) -> (Vec<[f64; 2]>, f64) {
    let pitch = 2.0 * radii.iter().copied().fold(0.0, f64::max);
    let rings = (0..).find(|r| 3 * r * (r + 1) + 1 >= radii.len() as i64);
    let rings = rings.unwrap_or(0);
    let mut places: Vec<[f64; 2]> = (-rings..=rings)
        .flat_map(|i| (-rings..=rings).map(move |k| (i, k)))
        .map(|(i, k)| (i as f64, k as f64))
        .map(|(i, k)| [pitch * (i + k / 2.0), pitch * k * 0.75f64.sqrt()])
        .collect();
    places.sort_by(|a, b| {
        let key = |p: &[f64; 2]| ((p[0].hypot(p[1]) * 1e6).round(), p[1].atan2(p[0]));
        key(a).partial_cmp(&key(b)).expect("finite")
    });
    places.truncate(radii.len());
    let n = places.len().max(1) as f64;
    let mean = [0, 1].map(|c| places.iter().map(|p| p[c]).sum::<f64>() / n);
    for p in &mut places {
        *p = [p[0] - mean[0], p[1] - mean[1]];
    }
    // the wires that need the most room get the inner places
    let mut order: Vec<usize> = (0..radii.len()).collect();
    order.sort_by(|a, b| radii[*b].total_cmp(&radii[*a]).then(a.cmp(b)));
    let mut out = vec![[0.0; 2]; radii.len()];
    for (place, wire) in places.into_iter().zip(order) {
        out[wire] = place;
    }
    let around = out.iter().zip(radii).map(|(p, r)| p[0].hypot(p[1]) + r);
    let radius = around.fold(0.0, f64::max);
    (out, radius)
}

/// The place where a pin is on the side its connector is on.
fn pin_place(
    asm: &Assembly,
    boards: &BTreeMap<OurId, Result<BoardFacts, String>>,
    connector: OurId,
    pin: &str,
) -> Option<[f64; 3]> {
    let c = asm.connector(connector)?;
    let facts = boards.get(&c.board())?.as_ref().ok()?;
    let seat = facts.seat(&c.designator)?;
    let p = seat.pins.get(pin)?;
    let z = match seat.side {
        Side::Top => to_mm(facts.thickness()),
        Side::Bottom => 0.0,
    };
    let t = &asm.board(c.board())?.transform;
    Some(t.apply_mm([to_mm(p[0]), to_mm(p[1]), z]))
}

/// The own place of a pin of a connector of a mechanical part.
fn own_place(asm: &Assembly, connector: OurId, pin: &str) -> Option<[f64; 3]> {
    let (part, c) = asm.part_connector(connector)?;
    Some(part.transform.apply_mm(c.pin_place(pin)?.map(to_mm)))
}

/// The end of wire `n` at a connector whose pins have no places of their own (one of a mechanical part): the wires lie
/// side by side.
fn beside(exit: &Exit, n: usize, radii: &[f64]) -> [f64; 3] {
    let out = exit.out;
    // across the direction the cable leaves in, level where that is possible
    let across = match out[0].hypot(out[1]) {
        flat if flat > 1e-3 => [-out[1] / flat, out[0] / flat, 0.0],
        _ => [1.0, 0.0, 0.0],
    };
    let width: f64 = radii.iter().sum();
    let middle = 2.0 * radii[..n].iter().sum::<f64>() + radii[n] - width;
    [0, 1, 2].map(|k| exit.at[k] + across[k] * middle)
}

/// The place where a cable with wires to `pins` leaves connector reference `connector`.
fn exit(
    asm: &Assembly,
    boards: &BTreeMap<OurId, Result<BoardFacts, String>>,
    connector: OurId,
    pins: &[&str],
) -> Option<Exit> {
    if let Some((part, c)) = asm.part_connector(connector) {
        let unit = |v: i64| v as f64 / ROTATION_ONE as f64;
        let turn = &part.transform.rotation;
        let out = c.out().map(unit);
        return Some(Exit {
            connector,
            at: part.transform.apply_mm(c.at.map(to_mm)),
            out: [0, 1, 2].map(|i| (0..3).map(|k| unit(turn[i][k]) * out[k]).sum()),
        });
    }
    let c = asm.connector(connector)?;
    let facts = boards.get(&c.board())?.as_ref().ok()?;
    let seat = facts.seat(&c.designator)?;
    let mut at: Vec<[Coord; 2]> = pins
        .iter()
        .filter_map(|p| seat.pins.get(*p).copied())
        .collect();
    if at.is_empty() {
        at = seat.pins.values().copied().collect();
    }
    if at.is_empty() {
        return None;
    }
    let n = at.len() as f64;
    let mean = |k: usize| at.iter().map(|p| to_mm(p[k])).sum::<f64>() / n;
    let (z, up) = match seat.side {
        Side::Top => (to_mm(facts.thickness()) + to_mm(seat.height), 1.0),
        Side::Bottom => (-to_mm(seat.height), -1.0),
    };
    let t = &asm.board(c.board())?.transform;
    Some(Exit {
        connector,
        at: t.apply_mm([mean(0), mean(1), z]),
        out: [0, 1, 2].map(|i| up * t.rotation[i][2] as f64 / ROTATION_ONE as f64),
    })
}

/// The cables of the assembly in the order of their designators (module text).
pub fn runs(
    asm: &Assembly,
    boards: &BTreeMap<OurId, Result<BoardFacts, String>>,
    harnesses: &Harnesses,
) -> Vec<Run> {
    let mut out = Vec::new();
    for entry in asm.harnesses() {
        let Some(Ok(harness)) = harnesses.get(&entry.id()) else {
            continue;
        };
        type Joined<'a> = (Vec<&'a Wire>, [Vec<&'a str>; 2]);
        let mut pairs: BTreeMap<[OurId; 2], Joined> = BTreeMap::new();
        for wire in harness.wires_in_order() {
            let (Some(a), Some(b)) = (wire.from.pin(), wire.to.pin()) else {
                continue;
            };
            if a.connector == b.connector {
                continue;
            }
            let (a, b) = if a.connector < b.connector {
                (a, b)
            } else {
                (b, a)
            };
            let (wires, pins) = pairs.entry([a.connector, b.connector]).or_default();
            wires.push(wire);
            pins[0].push(&a.pin);
            pins[1].push(&b.pin);
        }
        for (connectors, (wires, pins)) in pairs {
            let end = |i: usize| {
                let into = *entry.ends().get(&connectors[i])?;
                exit(asm, boards, into, &pins[i])
            };
            let (Some(first), Some(second)) = (end(0), end(1)) else {
                continue;
            };
            let radii: Vec<f64> = wires.iter().map(|w| wire_radius(w)).collect();
            let place = |exit: &Exit, wire: usize, pin: &str| {
                own_place(asm, exit.connector, pin)
                    .or_else(|| pin_place(asm, boards, exit.connector, pin))
                    .unwrap_or_else(|| beside(exit, wire, &radii))
            };
            let own = |exit: &Exit, pin: &str| own_place(asm, exit.connector, pin).is_some();
            let (places, radius) = bundle(&radii);
            let name = |id: OurId| harness.connector(id).map_or("?", |c| c.designator.as_str());
            let [a, b] = connectors;
            out.push(Run {
                id: RunId {
                    harness: entry.id(),
                    connectors,
                },
                name: if harness.connectors.len() > 2 {
                    format!("{} {}–{}", entry.designator, name(a), name(b))
                } else {
                    entry.designator.clone()
                },
                exits: [first, second],
                strands: wires
                    .iter()
                    .zip(places)
                    .zip(&radii)
                    .enumerate()
                    .map(|(i, ((w, offset), radius))| Strand {
                        pins: [place(&first, i, pins[0][i]), place(&second, i, pins[1][i])],
                        to_pin: [own(&first, pins[0][i]), own(&second, pins[1][i])],
                        wire: w.id,
                        colour: w.colour.clone(),
                        offset,
                        radius: *radius,
                    })
                    .collect(),
                radius,
                via: entry
                    .route(a, b)
                    .into_iter()
                    .flatten()
                    .map(|p| p.map(to_mm))
                    .collect(),
            });
        }
    }
    out.sort_by(|a, b| crate::assembly::pin_order(&a.name, &b.name).then(a.id.cmp(&b.id)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wires_of_a_bundle_do_not_run_into_each_other() {
        for n in 1..40usize {
            let radii: Vec<f64> = (0..n).map(|i| 0.4 + 0.1 * (i % 5) as f64).collect();
            let (at, radius) = bundle(&radii);
            for i in 0..n {
                assert!(at[i][0].hypot(at[i][1]) + radii[i] <= radius + 1e-9);
                for k in 0..i {
                    let d = (at[i][0] - at[k][0]).hypot(at[i][1] - at[k][1]);
                    assert!(d + 1e-9 >= radii[i] + radii[k], "{n} wires: {i} and {k}");
                }
            }
            // not much looser than the area of the wires asks for
            let area: f64 = radii.iter().map(|r| r * r).sum();
            assert!(radius <= 2.2 * area.sqrt() + 1e-9, "{n}: {radius}");
        }
        assert_eq!(bundle(&[0.7]), (vec![[0.0, 0.0]], 0.7));
        assert_eq!(bundle(&[]).1, 0.0);
    }
}
