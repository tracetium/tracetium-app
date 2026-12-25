//! The first object of a kind. RefEDA keeps no storage for a kind a board has none of (no `Vias6`, no `Components6`
//! …). The writer appends to the streams of a file, so a missing one is put in empty first.

/// Puts the storages in `kinds` (name, needed) that have no `Data` in `streams` in there without a record; their
/// counts are set with those of the others (`renumber_side_streams`). A `ShapeBased…` storage repeats the records of
/// its plain one: name it first, it is put in only where the plain one is missing too.
pub(super) fn add_missing(streams: &mut Vec<(String, Vec<u8>)>, kinds: &[(&str, bool)]) {
    for (stem, _) in kinds.iter().filter(|(_, needed)| *needed) {
        let has = |name: &str| streams.iter().any(|(n, _)| n == name);
        if has(&format!("/{stem}/Data"))
            || (stem.strip_prefix("ShapeBased")).is_some_and(|p| has(&format!("/{p}/Data")))
        {
            continue;
        }
        let header = format!("/{stem}/Header");
        if !has(&header) {
            streams.push((header, 0u32.to_le_bytes().to_vec()));
        }
        streams.push((format!("/{stem}/Data"), Vec::new()));
    }
}
