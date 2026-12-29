//! Connectors of a mechanical part of an assembly: the lead of a battery, the tags of a motor, the plug of a camera –
//! places where a cable of a harness ends that are on no board. The STEP file does not say where they are; the entry
//! of the part does.
//!
//! * The place and the direction the cable leaves in are in the coordinates of the STEP file, so they move with the
//!   part.
//! * A pin can have a place of its own, e.g. each of the two tags of a motor. Its wire goes there from the end of the
//!   cable. The wires of the other pins end side by side.
//! * An end of a harness is plugged into one as into a connector of a board ([`crate::assembly_harness`]). Its pins
//!   have no nets.

use std::collections::{BTreeMap, BTreeSet};

use crate::assembly::{
    check_origin, check_text, pin_order, Assembly, AssemblyError, ErrorKind, Fault, ROTATION_ONE,
};
use crate::assembly_part::PartUse;
use crate::our_id::{self, IdKind, IdSource, OurId};
use crate::units::Coord;

/// The largest number of connectors of one part.
pub const MAX_CONNECTORS: usize = 1_000;

/// A connector of a mechanical part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartConnector {
    id: OurId,
    /// User text, unique among the connectors of the part, e.g. `J1`.
    pub designator: String,
    pins: Vec<String>,
    /// Where the wires of single pins end; the keys are in `pins`.
    places: BTreeMap<String, [Coord; 3]>,
    /// Where the cable ends, in the coordinates of the STEP file.
    pub at: [Coord; 3],
    /// The direction the cable leaves in, a vector of length [`ROTATION_ONE`] in the coordinates of the STEP file.
    out: [i64; 3],
}

impl PartConnector {
    pub fn new(ids: &mut dyn IdSource, designator: &str, at: [Coord; 3]) -> PartConnector {
        PartConnector::with_id(our_id::mint(IdKind::PartConnector, ids), designator, at)
    }

    pub(crate) fn with_id(id: OurId, designator: &str, at: [Coord; 3]) -> PartConnector {
        PartConnector {
            id,
            designator: designator.to_string(),
            pins: Vec::new(),
            places: BTreeMap::new(),
            at,
            out: [0, 0, ROTATION_ONE],
        }
    }

    pub fn id(&self) -> OurId {
        self.id
    }

    /// The pin numbers in [`pin_order`].
    pub fn pins(&self) -> &[String] {
        &self.pins
    }

    /// The place of a pin that is not in `pins` is forgotten.
    pub fn set_pins(&mut self, mut pins: Vec<String>) {
        pins.sort_by(|a, b| pin_order(a, b));
        self.places.retain(|pin, _| pins.contains(pin));
        self.pins = pins;
    }

    /// Where the wire of `pin` ends, in the coordinates of the STEP file; `None`: beside the others at [`Self::at`].
    pub fn pin_place(&self, pin: &str) -> Option<[Coord; 3]> {
        self.places.get(pin).copied()
    }

    /// Gives `pin` a place of its own or takes it away; `false`: the connector has no such pin.
    pub fn set_pin_place(&mut self, pin: &str, at: Option<[Coord; 3]>) -> bool {
        match at {
            _ if !self.pins.iter().any(|p| p == pin) => return false,
            Some(at) => self.places.insert(pin.to_string(), at),
            None => self.places.remove(pin),
        };
        true
    }

    pub fn out(&self) -> [i64; 3] {
        self.out
    }

    /// As stored in a file; [`Assembly::validate`] says whether it is a direction.
    pub(crate) fn set_out(&mut self, out: [i64; 3]) {
        self.out = out;
    }

    /// The cable leaves along `way` (any length); `false`: that is no direction, nothing is changed.
    pub fn point_along(&mut self, way: [f64; 3]) -> bool {
        let len = way.iter().map(|v| v * v).sum::<f64>().sqrt();
        if !len.is_finite() || len < 1e-9 {
            return false;
        }
        self.out = way.map(|v| (v / len * ROTATION_ONE as f64).round() as i64);
        true
    }

    fn fault(&self) -> Option<(&'static str, String)> {
        if let Err(why) = check_text(&self.designator) {
            return Some(("designator", why));
        }
        if let Err(why) = check_origin(self.at) {
            return Some(("at", why));
        }
        for (pin, at) in &self.places {
            if let Err(why) = check_origin(*at) {
                return Some(("places", format!("pin {pin}: {why}")));
            }
        }
        let mut seen = BTreeSet::new();
        for pin in &self.pins {
            if let Err(why) = check_text(pin) {
                return Some(("pins", why));
            }
            if !seen.insert(pin) {
                return Some(("pins", format!("pin {pin} is listed twice")));
            }
        }
        if self
            .out
            .iter()
            .any(|v| v.unsigned_abs() > ROTATION_ONE as u64)
        {
            return Some(("out", format!("an entry is outside ±{ROTATION_ONE}")));
        }
        let one = i128::from(ROTATION_ONE).pow(2);
        let len: i128 = self.out.iter().map(|v| i128::from(*v).pow(2)).sum();
        if (len - one).abs() > one / 1_000_000 {
            return Some(("out", format!("must have the length {ROTATION_ONE}")));
        }
        None
    }
}

/// What is wrong with the connectors of a part.
pub(crate) fn fault(list: &[PartConnector]) -> Option<Fault> {
    let value = |why: String| Some(Fault::new(ErrorKind::Value, "connectors", why));
    if list.len() > MAX_CONNECTORS {
        return value(format!("a part has at most {MAX_CONNECTORS} connectors"));
    }
    let (mut names, mut ids) = (BTreeSet::new(), BTreeSet::new());
    for c in list {
        if c.id.kind() != IdKind::PartConnector {
            return Some(Fault::new(
                ErrorKind::Id,
                "connectors",
                "not the ID of a connector of a part",
            ));
        }
        if let Some((field, why)) = c.fault() {
            return value(format!("{field} of {}: {why}", c.designator));
        }
        if !names.insert(c.designator.as_str()) {
            return value(format!("connector '{}' is used twice", c.designator));
        }
        if !ids.insert(c.id) {
            return Some(Fault::new(
                ErrorKind::DuplicateId,
                "connectors",
                format!("{} is used twice", c.id),
            ));
        }
    }
    None
}

impl PartUse {
    pub fn connector(&self, id: OurId) -> Option<&PartConnector> {
        self.connectors.iter().find(|c| c.id == id)
    }

    /// The designator a new connector gets: `J<n>` with the smallest free n ≥ 1.
    pub fn next_connector(&self) -> String {
        (1u64..)
            .map(|n| format!("J{n}"))
            .find(|name| self.connectors.iter().all(|c| c.designator != *name))
            .unwrap_or_default()
    }
}

impl Assembly {
    /// The connector `id` of a mechanical part, with its part.
    pub fn part_connector(&self, id: OurId) -> Option<(&PartUse, &PartConnector)> {
        let part = self.part(*self.part_connectors.get(&id)?)?;
        Some((part, part.connector(id)?))
    }

    /// A harness can be plugged into `id`: a connector reference of a board, or a connector of a mechanical part.
    pub fn takes_plug(&self, id: OurId) -> bool {
        self.connector(id).is_some() || self.part_connector(id).is_some()
    }

    /// The pins of what [`Self::takes_plug`].
    pub fn plug_pins(&self, id: OurId) -> &[String] {
        let board = self.connector(id).map(|c| c.pins());
        board
            .or_else(|| self.part_connector(id).map(|(_, c)| c.pins()))
            .unwrap_or_default()
    }

    /// `MB1:J3` of a connector of a board, `Motor:J1` of a connector of a mechanical part.
    pub fn plug_name(&self, id: OurId) -> Option<String> {
        if let Some((p, c)) = self.part_connector(id) {
            return Some(format!("{}:{}", p.designator, c.designator));
        }
        let c = self.connector(id)?;
        Some(match self.board(c.board()) {
            Some(b) => format!("{}:{}", b.designator, c.designator),
            None => c.designator.clone(),
        })
    }

    /// `Err` when a harness is plugged into a connector that part `id` has and its new state `new` has not: the harness
    /// would hang on nothing.
    pub(crate) fn not_plugged(
        &self,
        id: OurId,
        new: Option<&PartUse>,
    ) -> Result<(), AssemblyError> {
        let gone = |c: &OurId| {
            self.part_connectors.get(c) == Some(&id)
                && new.is_none_or(|n| n.connector(*c).is_none())
        };
        match self.harnesses().find(|h| h.ends().values().any(gone)) {
            Some(h) => Err(Fault::new(
                ErrorKind::Referenced,
                "connectors",
                format!("harness {} is plugged into it", h.designator),
            )
            .at("parts", Some(id))),
            None => Ok(()),
        }
    }
}
