//! Which names a component or a footprint of a library file can have.
use crate::{Error, Result};

/// Do two names stand for one storage of the compound file? It tells no case apart, in letters with accents as well.
pub fn same_name(a: &str, b: &str) -> bool {
    a.to_uppercase() == b.to_uppercase() || a.to_lowercase() == b.to_lowercase()
}

/// Does one of the `streams` of a library file (path and content) lie in the storage `name`?
pub(crate) fn is_taken(streams: &[(String, Vec<u8>)], name: &str) -> bool {
    streams.iter().any(|(path, _)| {
        let storage = path.trim_start_matches('/').split('/').next();
        storage.is_some_and(|s| same_name(s, name))
    })
}

/// Names of the compound file itself, and those the library keeps for other storages and streams.
pub(crate) const KEPT: [&str; 7] = [
    ".",
    "..",
    "FileHeader",
    "FileVersionInfo",
    "Library",
    "SectionKeys",
    "Storage",
];

/// Checks the name of a new library item. It is the name of a storage of the compound file, which has at most 31
/// characters without `/ \\ : !`, and a value of a text record, which ends at `|` or NUL.
pub(crate) fn check(kind: &str, name: &str) -> Result<()> {
    let refused = |c: char| matches!(c, '/' | '\\' | ':' | '!' | '|') || c.is_control();
    if name.is_empty() || name.encode_utf16().count() > 31 || name.contains(refused) {
        return Err(Error::Format(format!(
            "{kind} name {name:?}: 1–31 characters without / \\ : ! | or control characters"
        )));
    }
    if KEPT.iter().any(|k| same_name(k, name)) {
        return Err(Error::Format(format!(
            "{kind} name {name:?}: the library file uses this name itself"
        )));
    }
    Ok(())
}

/// As [`check`]. The list of footprints and the name in front of a footprint hold one byte per character, so a letter
/// outside Latin-1 would be stored as `?`.
pub(crate) fn check_footprint(name: &str) -> Result<()> {
    check("footprint", name)?;
    match name.chars().find(|c| *c as u32 > 0xFF) {
        Some(c) => Err(Error::Format(format!(
            "footprint name {name:?}: a PCB library cannot store the character {c}"
        ))),
        None => Ok(()),
    }
}
