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

/// The header counts the entries of the table.
pub(super) fn count_entries(streams: &mut [(String, Vec<u8>)]) {
    let Some((_, table)) = streams.iter().find(|(n, _)| n == DATA) else {
        return;
    };
    let entries = crate::pcbdoc::wide_strings(table).len() as u32;
    if let Some((_, header)) = streams.iter_mut().find(|(n, _)| n == HEADER) {
        *header = entries.to_le_bytes().to_vec();
    }
}
