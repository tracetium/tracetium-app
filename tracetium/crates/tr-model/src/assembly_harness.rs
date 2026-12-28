//! Harnesses in a multi-board assembly: an entry of the assembly refers to a harness file (`.TrHar`,
//! [`crate::harness`]) and says which connector of the harness is plugged into which connector of a board or of a
//! mechanical part, and the way the cable takes in the space of the assembly. The file itself is only read.
//!
//! * One harness file may be used by several entries (two equal cables), each with its own ID and designator.
//! * An end that is not plugged in is simply absent. A connector takes at most one end of an entry.
//! * A route belongs to two connectors of the harness: all wires between them run together. It holds the points the
//!   cable passes between the two connectors; without a route the program finds a way itself.

use std::collections::BTreeMap;

use crate::assembly::{check_path, check_text, Assembly, AssemblyError, ErrorKind, Fault};
use crate::our_id::{self, IdKind, IdSource, OurId};
use crate::units::Coord;

/// The points of a route in the space of the assembly, internal units.
pub type Via = Vec<[Coord; 3]>;

/// The largest number of points of one route.
pub const MAX_VIA: usize = 10_000;

/// A harness of the assembly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessUse {
    id: OurId,
    /// User text, unique among the harnesses of the assembly, e.g. `W1`.
    pub designator: String,
    /// The harness file, relative to the assembly file, `/` separators.
    pub file: String,
    ends: BTreeMap<OurId, OurId>,
    routes: BTreeMap<(OurId, OurId), Via>,
}

impl HarnessUse {
    pub fn new(ids: &mut dyn IdSource, designator: &str, file: &str) -> HarnessUse {
        HarnessUse {
            id: our_id::mint(IdKind::HarnessUse, ids),
            designator: designator.to_string(),
            file: file.to_string(),
            ends: BTreeMap::new(),
            routes: BTreeMap::new(),
        }
    }

    pub(crate) fn with_id(id: OurId, designator: &str, file: &str) -> HarnessUse {
        HarnessUse {
            id,
            designator: designator.to_string(),
            file: file.to_string(),
            ends: BTreeMap::new(),
            routes: BTreeMap::new(),
        }
    }

    pub fn id(&self) -> OurId {
        self.id
    }

    /// Connector of the harness → connector reference of the assembly it is plugged into.
    pub fn ends(&self) -> &BTreeMap<OurId, OurId> {
        &self.ends
    }

    /// Plugs connector `end` of the harness into connector reference `into`; `None` pulls it out. Returns what it
    /// was plugged into before. The routes of an end that changes its place are forgotten: they led there.
    pub fn plug(&mut self, end: OurId, into: Option<OurId>) -> Option<OurId> {
        let before = match into {
            Some(connector) => self.ends.insert(end, connector),
            None => self.ends.remove(&end),
        };
        if before != into {
            self.routes.retain(|(a, b), _| *a != end && *b != end);
        }
        before
    }

    /// The routes by their two harness connectors, the smaller ID first; the points run from the first to the second.
    pub fn routes(&self) -> &BTreeMap<(OurId, OurId), Via> {
        &self.routes
    }

    /// The points between connectors `a` and `b` of the harness, in the direction from `a` to `b`.
    pub fn route(&self, a: OurId, b: OurId) -> Option<Via> {
        let via = self.routes.get(&(a.min(b), a.max(b)))?;
        Some(if a <= b {
            via.clone()
        } else {
            via.iter().rev().copied().collect()
        })
    }

    /// Stores the points from `a` to `b`; `None` forgets the route. An empty list is a route: straight on.
    pub fn set_route(&mut self, a: OurId, b: OurId, via: Option<Via>) {
        let key = (a.min(b), a.max(b));
        match via {
            Some(mut via) => {
                if a > b {
                    via.reverse();
                }
                self.routes.insert(key, via);
            }
            None => {
                self.routes.remove(&key);
            }
        }
    }

    /// What is wrong with the entry in `asm` (not looking at the harness file).
    fn fault(&self, asm: &Assembly) -> Option<Fault> {
        let value = |field, why: String| Some(Fault::new(ErrorKind::Value, field, why));
        if self.id.kind() != IdKind::HarnessUse {
            return Some(Fault::new(ErrorKind::Id, "id", "not a harness entry ID"));
        }
        if let Err(why) = check_text(&self.designator) {
            return value("designator", why);
        }
        if let Err(why) = check_path(&self.file) {
            return value("file", why);
        }
        let mut taken: BTreeMap<OurId, OurId> = BTreeMap::new();
        for (end, connector) in &self.ends {
            if end.kind() != IdKind::HarnessConnector {
                return Some(Fault::new(
                    ErrorKind::Id,
                    "ends",
                    "not a harness connector ID",
                ));
            }
            if !asm.takes_plug(*connector) {
                return Some(Fault::new(
                    ErrorKind::UnknownReference,
                    "ends",
                    format!("no connector reference {connector} in this assembly"),
                ));
            }
            if taken.insert(*connector, *end).is_some() {
                return value(
                    "ends",
                    format!("two ends are plugged into connector reference {connector}"),
                );
            }
        }
        for ((a, b), via) in &self.routes {
            if a == b || [a, b].iter().any(|x| x.kind() != IdKind::HarnessConnector) {
                return value(
                    "routes",
                    "a route runs between two connectors of the harness".to_string(),
                );
            }
            if via.len() > MAX_VIA {
                return value("routes", format!("a route has more than {MAX_VIA} points"));
            }
            if let Some(Err(why)) = via.iter().map(|p| check_point(*p)).find(Result::is_err) {
                return value("routes", why);
            }
        }
        None
    }
}

/// `Err(reason)` unless `p` is within the space of an assembly (every axis within ±10 m, as a board's origin).
pub fn check_point(p: [Coord; 3]) -> Result<(), String> {
    crate::assembly::check_origin(p).map_err(|_| {
        "a route point lies outside the assembly: every axis has to stay within ±10 000 mm of the assembly's origin"
            .to_string()
    })
}

pub(crate) fn duplicate_designator(designator: &str) -> Fault {
    Fault::new(
        ErrorKind::Value,
        "designator",
        format!("harness designator '{designator}' is used twice"),
    )
}

impl Assembly {
    /// The harnesses of the assembly in ID order.
    pub fn harnesses(&self) -> impl Iterator<Item = &HarnessUse> {
        self.harnesses.values()
    }

    pub fn harness(&self, id: OurId) -> Option<&HarnessUse> {
        self.harnesses.get(&id)
    }

    /// The designator a new harness gets: `W<n>` with the smallest free n ≥ 1.
    pub fn next_harness_designator(&self) -> String {
        (1u64..)
            .map(|n| format!("W{n}"))
            .find(|name| self.harnesses.values().all(|h| h.designator != *name))
            .unwrap_or_default()
    }

    /// Puts a harness entry in, a new one or one taken out by [`Assembly::remove_harness`] (undo).
    pub fn restore_harness(&mut self, entry: HarnessUse) -> Result<(), AssemblyError> {
        let id = entry.id;
        self.insert_harness(entry)
            .map_err(|fault| fault.at("harnesses", Some(id)))
    }

    pub fn remove_harness(&mut self, id: OurId) -> Result<HarnessUse, AssemblyError> {
        self.harnesses.remove(&id).ok_or_else(|| {
            Fault::new(ErrorKind::UnknownReference, "", "no such harness").at("harnesses", Some(id))
        })
    }

    /// Replaces a harness entry by another state of it (same ID). A refusal changes nothing.
    pub fn set_harness(&mut self, entry: HarnessUse) -> Result<(), AssemblyError> {
        let id = entry.id;
        let old = self.remove_harness(id)?;
        self.restore_harness(entry).inspect_err(|_| {
            self.harnesses.insert(id, old);
        })
    }

    fn insert_harness(&mut self, entry: HarnessUse) -> Result<(), Fault> {
        if self
            .harnesses
            .values()
            .any(|h| h.id != entry.id && h.designator == entry.designator)
        {
            return Err(duplicate_designator(&entry.designator));
        }
        self.insert_harness_unique(entry)
    }

    /// Adds an entry whose designator the caller already knows to be free (the reader keeps its own set).
    pub(crate) fn insert_harness_unique(&mut self, entry: HarnessUse) -> Result<(), Fault> {
        if let Some(fault) = entry.fault(self) {
            return Err(fault);
        }
        if self.harnesses.contains_key(&entry.id) {
            return Err(Fault::new(
                ErrorKind::DuplicateId,
                "id",
                format!("{} is used twice", entry.id),
            ));
        }
        self.harnesses.insert(entry.id, entry);
        Ok(())
    }

    /// Takes every route out: what is left says how the assembly is connected, not where its cables lie.
    pub fn forget_routes(&mut self) {
        for h in self.harnesses.values_mut() {
            h.routes.clear();
        }
    }

    /// The harness part of [`Assembly::validate`].
    pub(crate) fn validate_harnesses(&self) -> Result<(), AssemblyError> {
        let mut names = std::collections::BTreeSet::new();
        for entry in self.harnesses.values() {
            let fault = entry.fault(self).or_else(|| {
                (!names.insert(entry.designator.as_str()))
                    .then(|| duplicate_designator(&entry.designator))
            });
            if let Some(fault) = fault {
                return Err(fault.at("harnesses", Some(entry.id)));
            }
        }
        Ok(())
    }
}
