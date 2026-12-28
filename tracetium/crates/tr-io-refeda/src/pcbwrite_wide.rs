//! The table of the Unicode texts of a board, `WideStrings6`: one entry for each text record, which names it by its
//! index (geometry byte 115). Every board RefEDA saves has the table. A board made here has none until a text needs a
//! character its 8-bit string cannot hold.
use super::{frames, u32_at, Framing};

const DATA: &str = "/WideStrings6/Data";
const HEADER: &str = "/WideStrings6/Header";
/// Offset of the index in a framed `Texts6` record: type byte, block length, then the geometry.
const INDEX_AT: usize = 1 + 4 + 115;

/// Puts the table in `streams` when there is none, with the 8-bit string of every text record. A record without
/// room for an index (an older form) keeps only its 8-bit string.
pub(super) fn add_table(streams: &mut Vec<(String, Vec<u8>)>) -> crate::Result<()> {
    if streams.iter().any(|(n, _)| n == DATA) {
        return Ok(());
    }
    let mut table = Vec::new();
    let mut next = 0u32;
    if let Some((_, texts)) = streams.iter_mut().find(|(n, _)| n == "/Texts6/Data") {
        for (start, end) in frames(texts, Framing::Blocks(2)) {
            let record = &mut texts[start..end];
            let geometry = u32_at(record, 1)?;
            if geometry < 119 || record.len() < INDEX_AT + 4 {
                continue;
            }
            let text = record.get(5 + geometry + 4..).and_then(|block| {
                let (&n, rest) = block.split_first()?;
                rest.get(..usize::from(n))
            });
            let text: String = text
                .unwrap_or_default()
                .iter()
                .map(|&b| b as char)
                .collect();
            push_entry(&mut table, next, &text);
            record[INDEX_AT..INDEX_AT + 4].copy_from_slice(&next.to_le_bytes());
            next += 1;
        }
    }
    streams.retain(|(n, _)| n != HEADER);
    streams.push((HEADER.to_string(), next.to_le_bytes().to_vec()));
    streams.push((DATA.to_string(), table));
    Ok(())
}

/// One entry: `u32 index | u32 byte length | UTF-16LE text and NUL`; an empty text has the length 2 and no bytes.
pub(super) fn push_entry(table: &mut Vec<u8>, index: u32, text: &str) {
    let bytes: Vec<u8> = (text.encode_utf16().chain([0]))
        .flat_map(u16::to_le_bytes)
        .collect();
    table.extend(index.to_le_bytes());
    table.extend((bytes.len() as u32).to_le_bytes());
    if !text.is_empty() {
        table.extend(bytes);
    }
}

/// The count the header holds and the number of entries that lie in the table, when the two differ (QUEUE Q-548: a
/// board saved by an older build after a new text or a copied component; RefEDA then shows every text of the board
/// from its 8-bit string). `None` when they agree and when nothing can be said: no table, no header, a header shorter
/// than the count, a table whose entries do not fill it exactly.
pub(super) fn wrong_count(streams: &[(String, Vec<u8>)]) -> Option<(u32, u32)> {
    let (_, table) = streams.iter().find(|(n, _)| n == DATA)?;
    let (_, header) = streams.iter().find(|(n, _)| n == HEADER)?;
    wrong_count_of(table, header)
}

/// [`wrong_count`] of the two streams of the table.
pub(crate) fn wrong_count_of(table: &[u8], header: &[u8]) -> Option<(u32, u32)> {
    let held = u32::from_le_bytes(header.get(..4)?.try_into().ok()?);
    let entries = entries_in(table)?;
    (held != entries).then_some((held, entries))
}

/// The end of a save. An unchanged table with the right count keeps its header as read (bytes the model does not hold
/// are not dropped); a table this save `edited` gets its count; a count the file held `wrong` (`wrong_count`, taken
/// before the save touched the table) is repaired on every save, only its 4 bytes, and `notes` says so (QUEUE Q-548).
pub(super) fn finish(
    streams: &mut Vec<(String, Vec<u8>)>,
    edited: bool,
    wrong: Option<(u32, u32)>,
    notes: &mut Vec<String>,
) -> crate::Result<()> {
    if edited || wrong.is_some() {
        count_entries(streams)?;
    }
    if let Some((held, entries)) = wrong {
        notes.push(format!(
            "The file counted its Unicode texts wrong ({held} in the header, {entries} in the table); \
             this save repaired the count."
        ));
    }
    Ok(())
}

/// After this save changed the table, or found a wrong count: the header counts its entries. Only the count (the
/// first 4 bytes) is patched, and only when it differs; the rest of the header stays as read. Entries are counted as
/// they lie in the table (two entries with the same index count twice). A table whose entries do not fill it exactly,
/// or a header shorter than the count, is refused, so a damaged table never gets a count that hides it. A missing
/// header is written as a board made here has it.
fn count_entries(streams: &mut Vec<(String, Vec<u8>)>) -> crate::Result<()> {
    let Some((_, table)) = streams.iter().find(|(n, _)| n == DATA) else {
        return Ok(());
    };
    let entries = entries_in(table).ok_or_else(|| {
        super::err("the table of Unicode texts (WideStrings6) is damaged – the board is not saved")
    })?;
    let Some((_, header)) = streams.iter_mut().find(|(n, _)| n == HEADER) else {
        streams.push((HEADER.to_string(), entries.to_le_bytes().to_vec()));
        return Ok(());
    };
    let Some(count) = header.get_mut(..4) else {
        return Err(super::err(
            "the header of the Unicode texts (WideStrings6) is too short – the board is not saved",
        ));
    };
    if *count != entries.to_le_bytes() {
        count.copy_from_slice(&entries.to_le_bytes());
    }
    Ok(())
}

/// The number of entries of a table that its entries fill exactly; `None` when the last one is cut off.
fn entries_in(table: &[u8]) -> Option<u32> {
    let (mut at, mut entries) = (0usize, 0u32);
    while at < table.len() {
        let len = u32::from_le_bytes(table.get(at + 4..at + 8)?.try_into().ok()?);
        let payload = if len == 2 {
            0
        } else {
            usize::try_from(len).ok()?
        };
        at = at.checked_add(8)?.checked_add(payload)?;
        if at > table.len() {
            return None;
        }
        entries = entries.checked_add(1)?;
    }
    Some(entries)
}
