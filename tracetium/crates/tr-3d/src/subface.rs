//! SUBFACE and CONNECTED_FACE_SUB_SET (ISO 10303-42 topology subsets) are
//! lowered in a copy of the file to entities the mesher reads:
//!
//! * `SUBFACE(name, bounds, parent)` → `FACE_SURFACE(name, bounds, geometry,
//!   same_sense)` with the geometry of the first ADVANCED_FACE / FACE_SURFACE
//!   up the parent chain (through further SUBFACEs and ORIENTED_FACEs; every
//!   ORIENTED_FACE with orientation .F. flips the sense). A subface's bounds
//!   lie on its parent's surface and it has its parent's normal, which is the
//!   surface normal times the parent's same_sense.
//! * `CONNECTED_FACE_SUB_SET(name, faces, parent)` → `OPEN_SHELL(name, faces)`.
//!
//! Records are rewritten in place (same ids), so every reference stays valid.

use crate::p21::{Param, Record, StepFile};

/// Result of [`lower`].
#[derive(Debug, Default)]
pub struct Lowered {
    pub file: StepFile,
    /// Records rewritten.
    pub lowered: usize,
    /// SUBFACEs whose parent chain has no readable face (left as they are).
    pub skipped: usize,
}

/// (geometry, same_sense) of the face at the end of `id`'s parent chain.
fn face_geometry(f: &StepFile, id: u64, depth: usize) -> Option<(u64, bool)> {
    if depth > 32 {
        return None;
    }
    let r = f.get(id)?;
    if let Some(p) = r.part("SUBFACE") {
        return face_geometry(f, p.params.get(2)?.as_ref_id()?, depth + 1);
    }
    if let Some(p) = r.part("ORIENTED_FACE") {
        let (g, s) = face_geometry(f, p.params.get(2)?.as_ref_id()?, depth + 1)?;
        let o = p.params.get(3).and_then(|x| x.as_enum()) != Some("F");
        return Some((g, s == o));
    }
    let p = r.part("ADVANCED_FACE").or_else(|| r.part("FACE_SURFACE"))?;
    Some((
        p.params.get(2)?.as_ref_id()?,
        p.params.get(3).and_then(|x| x.as_enum()) != Some("F"),
    ))
}

/// Lower SUBFACEs and CONNECTED_FACE_SUB_SETs; `None` when the file has none.
pub fn lower(f: &StepFile) -> Option<Lowered> {
    let subs: Vec<u64> = f.ids_of("SUBFACE").collect();
    let sets: Vec<u64> = f.ids_of("CONNECTED_FACE_SUB_SET").collect();
    if subs.is_empty() && sets.is_empty() {
        return None;
    }
    let mut out = Lowered {
        file: f.clone(),
        ..Default::default()
    };
    for id in subs {
        let Some(Record::Simple(p)) = f.get(id) else {
            out.skipped += 1;
            continue;
        };
        let Some((g, s)) = p
            .params
            .get(2)
            .and_then(|x| x.as_ref_id())
            .and_then(|parent| face_geometry(f, parent, 0))
        else {
            out.skipped += 1;
            continue;
        };
        let name = p.params.first().cloned().unwrap_or_else(|| Param::text(""));
        let bounds = p.params.get(1).cloned().unwrap_or(Param::List(vec![]));
        let sense = Param::Enum(if s { "T" } else { "F" }.into());
        out.file.entities.insert(
            id,
            Record::simple("FACE_SURFACE", vec![name, bounds, Param::Ref(g), sense]),
        );
        out.lowered += 1;
    }
    for id in sets {
        let Some(Record::Simple(p)) = f.get(id) else {
            continue;
        };
        let name = p.params.first().cloned().unwrap_or_else(|| Param::text(""));
        let faces = p.params.get(1).cloned().unwrap_or(Param::List(vec![]));
        out.file
            .entities
            .insert(id, Record::simple("OPEN_SHELL", vec![name, faces]));
        out.lowered += 1;
    }
    Some(out)
}
