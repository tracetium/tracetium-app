//! The first object of a kind. RefEDA keeps no storage for a kind a board has none of (no `Vias6`, no `Components6`
//! …). The writer appends to the streams of a file, so a missing one is put in empty first.

/// Puts the storages in `kinds` (name, needed) that have no `Data` in `streams` in there without a record; their
/// counts are set with those of the others (`renumber_side_streams`). A `ShapeBased…` storage repeats the records of
/// its plain one: name it first, it is put in only where the plain one is missing too.
///
/// A storage with a `Header` and no `Data` is taken as empty only when that count is whole and zero. Any other one
/// (a count of fewer than 4 bytes, or one that says the storage holds objects) is a damaged file: the save is refused
/// rather than a count written beside records the file never had.
pub(super) fn add_missing(
    streams: &mut Vec<(String, Vec<u8>)>,
    kinds: &[(&str, bool)],
) -> crate::Result<()> {
    for (stem, _) in kinds.iter().filter(|(_, needed)| *needed) {
        let has = |name: &str| streams.iter().any(|(n, _)| n == name);
        if has(&format!("/{stem}/Data"))
            || (stem.strip_prefix("ShapeBased")).is_some_and(|p| has(&format!("/{p}/Data")))
        {
            continue;
        }
        let header = format!("/{stem}/Header");
        match streams.iter().find(|(n, _)| *n == header) {
            None => streams.push((header, 0u32.to_le_bytes().to_vec())),
            Some((_, count)) => match count.first_chunk::<4>() {
                Some(c) if u32::from_le_bytes(*c) == 0 => {}
                Some(c) => {
                    let n = u32::from_le_bytes(*c);
                    return Err(crate::Error::Format(format!(
                        "the file is damaged: {stem} counts {n} objects but holds no records; nothing was saved"
                    )));
                }
                None => {
                    let n = count.len();
                    return Err(crate::Error::Format(format!(
                        "the file is damaged: the count of {stem} has {n} bytes instead of 4 and there are no \
                         records; nothing was saved"
                    )));
                }
            },
        }
        streams.push((format!("/{stem}/Data"), Vec::new()));
    }
    Ok(())
}
