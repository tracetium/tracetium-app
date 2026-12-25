//! Mechanical parts of a multi-board assembly: a chassis, a bracket, a battery – anything with a shape and no board.
//! An entry refers to a STEP file (`.step`, `.stp`) and says where it stands and how it looks. The file is only read.
//!
//! * One file may be used by several entries (four equal wheels), each with its own ID, designator and placement.
//! * The placement is that of a board: `p_assembly = rotation · p_file + origin`, millimetres of the STEP file.
//! * The look belongs to the entry: one colour for the whole part instead of those in the file, and how opaque it is.

use std::collections::BTreeSet;

use crate::assembly::{
    check_path, check_text, Assembly, AssemblyError, ErrorKind, Fault, Transform,
};
use crate::our_id::{self, IdKind, IdSource, OurId};

/// How opaque a part is when nothing else is said, percent.
pub const OPAQUE: u8 = 100;

/// A mechanical part of the assembly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartUse {
    id: OurId,
    /// User text, unique among the parts of the assembly, e.g. `Chassis`.
    pub designator: String,
    /// The STEP file, relative to the assembly file, `/` separators.
    pub file: String,
    pub transform: Transform,
    /// The colour of the whole part, red, green, blue (sRGB); `None` = the colours in the file.
    pub colour: Option<[u8; 3]>,
    /// 1 (nearly invisible) to [`OPAQUE`], percent.
    pub opacity: u8,
}

impl PartUse {
    /// An entry at the origin of the assembly that looks as its file says.
    pub fn new(ids: &mut dyn IdSource, designator: &str, file: &str) -> PartUse {
        PartUse::with_id(our_id::mint(IdKind::PartUse, ids), designator, file)
    }

    pub(crate) fn with_id(id: OurId, designator: &str, file: &str) -> PartUse {
        PartUse {
            id,
            designator: designator.to_string(),
            file: file.to_string(),
            transform: Transform::IDENTITY,
            colour: None,
            opacity: OPAQUE,
        }
    }

    pub fn id(&self) -> OurId {
        self.id
    }

    fn fault(&self) -> Option<Fault> {
        let value = |field, why: String| Some(Fault::new(ErrorKind::Value, field, why));
        if self.id.kind() != IdKind::PartUse {
            return Some(Fault::new(ErrorKind::Id, "id", "not a part ID"));
        }
        if let Err(why) = check_text(&self.designator) {
            return value("designator", why);
        }
        if let Err(why) = check_path(&self.file) {
            return value("file", why);
        }
        if let Err(why) = self.transform.check() {
            return value("transform.rotation", why);
        }
        if !(1..=OPAQUE).contains(&self.opacity) {
            return value("opacity", format!("must be 1 to {OPAQUE}"));
        }
        None
    }
}

/// `#rrggbb` of a colour.
pub fn colour_text([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// The colour written as `#rrggbb`.
pub fn colour_of_text(text: &str) -> Option<[u8; 3]> {
    let hex = text.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
    Some([r, g, b])
}

pub(crate) fn duplicate_designator(designator: &str) -> Fault {
    Fault::new(
        ErrorKind::Value,
        "designator",
        format!("part designator '{designator}' is used twice"),
    )
}

impl Assembly {
    /// The mechanical parts of the assembly in ID order.
    pub fn parts(&self) -> impl Iterator<Item = &PartUse> {
        self.parts.values()
    }

    pub fn part(&self, id: OurId) -> Option<&PartUse> {
        self.parts.get(&id)
    }

    /// Designator and placement of board entry or mechanical part `id`.
    pub fn placed(&self, id: OurId) -> Option<(&str, Transform)> {
        let board = self.board(id).map(|b| (b.designator.as_str(), b.transform));
        board.or_else(|| self.part(id).map(|p| (p.designator.as_str(), p.transform)))
    }

    /// The designator a new part named `name` gets: that name, or `name 2`, `name 3`, … when it is taken.
    pub fn next_part_designator(&self, name: &str) -> String {
        let name = if name.trim().is_empty() {
            "Part"
        } else {
            name.trim()
        };
        std::iter::once(name.to_string())
            .chain((2u64..).map(|n| format!("{name} {n}")))
            .find(|x| self.parts.values().all(|p| p.designator != *x))
            .unwrap_or_default()
    }

    /// Puts a part entry in, a new one or one taken out by [`Assembly::remove_part`] (undo).
    pub fn restore_part(&mut self, entry: PartUse) -> Result<(), AssemblyError> {
        let id = entry.id;
        let taken = |p: &PartUse| p.id != id && p.designator == entry.designator;
        if self.parts.values().any(taken) {
            return Err(duplicate_designator(&entry.designator).at("parts", Some(id)));
        }
        self.insert_part_unique(entry)
            .map_err(|fault| fault.at("parts", Some(id)))
    }

    pub fn remove_part(&mut self, id: OurId) -> Result<PartUse, AssemblyError> {
        self.parts.remove(&id).ok_or_else(|| {
            Fault::new(ErrorKind::UnknownReference, "", "no such part").at("parts", Some(id))
        })
    }

    /// Replaces a part entry by another state of it (same ID). A refusal changes nothing.
    pub fn set_part(&mut self, entry: PartUse) -> Result<(), AssemblyError> {
        let id = entry.id;
        let old = self.remove_part(id)?;
        self.restore_part(entry).inspect_err(|_| {
            self.parts.insert(id, old);
        })
    }

    /// Adds an entry whose designator the caller already knows to be free (the reader keeps its own set).
    pub(crate) fn insert_part_unique(&mut self, entry: PartUse) -> Result<(), Fault> {
        if let Some(fault) = entry.fault() {
            return Err(fault);
        }
        if self.parts.contains_key(&entry.id) {
            return Err(Fault::new(
                ErrorKind::DuplicateId,
                "id",
                format!("{} is used twice", entry.id),
            ));
        }
        self.parts.insert(entry.id, entry);
        Ok(())
    }

    /// The part list of [`Assembly::validate`].
    pub(crate) fn validate_parts(&self) -> Result<(), AssemblyError> {
        let mut names = BTreeSet::new();
        for entry in self.parts.values() {
            let fault = entry.fault().or_else(|| {
                (!names.insert(entry.designator.as_str()))
                    .then(|| duplicate_designator(&entry.designator))
            });
            if let Some(fault) = fault {
                return Err(fault.at("parts", Some(entry.id)));
            }
        }
        Ok(())
    }
}
