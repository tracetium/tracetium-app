//! PcbDoc writer: the second place of a board text (Q-137). A child module of `pcbwrite` (G23 split).
//!
//! The geometry block of a `Texts6` record holds a second point, i32 x at 232 and i32 y at 236. Measured in the
//! reference tool 26.10.1 (2026-12-24): on opening, this absolute point replaces the position (bytes 13 / 17), so
//! zeros put the text at (0, 0) – free strings, designators and comments alike. `00 00 00 80 00 00 00 80` (i32::MIN
//! twice) = "no second place"; all 7439 texts of the 264 boards saved by that tool that were looked at hold it.
//! A text saved by that tool repeats its position at 244 / 248; alone it does not decide where the text opens.
//! Older, shorter blocks have no such fields.

use super::*;

const PLACE: std::ops::Range<usize> = 232..240;
const NO_PLACE: [u8; 8] = [0, 0, 0, 0x80, 0, 0, 0, 0x80];
const POSITION: std::ops::Range<usize> = 13..21;
/// The position once more.
const REPEATED: std::ops::Range<usize> = 244..252;

/// The text of geometry block `g` stands at its position (bytes 13 / 17).
pub(crate) fn stands_at_position(g: &mut [u8]) {
    if let Some(p) = g.get_mut(PLACE) {
        p.copy_from_slice(&NO_PLACE);
    }
    if g.len() >= REPEATED.end {
        g.copy_within(POSITION, REPEATED.start);
    }
}

fn is_zero(g: &[u8], at: std::ops::Range<usize>) -> bool {
    g.get(at).is_some_and(|p| *p == [0; 8])
}

/// Geometry block of a `Texts6` record.
pub(super) fn geometry(r: &mut [u8]) -> crate::Result<&mut [u8]> {
    let end = u32_at(r, 1)?.checked_add(5);
    end.and_then(|e| r.get_mut(5..e))
        .ok_or_else(|| err("text record too short"))
}

/// The other points of text record `r` go with the text, whose position `xf` has moved already. Zeros in the second
/// place are what this writer once left there: no place.
pub(super) fn move_other_points(r: &mut [u8], xf: &Xf) -> crate::Result<()> {
    let g = geometry(r)?;
    if is_zero(g, PLACE) {
        stands_at_position(g);
        return Ok(());
    }
    if g.get(PLACE).is_some_and(|p| *p != NO_PLACE) {
        xf_i32(g, PLACE.start, xf)?;
    }
    if g.len() >= REPEATED.end {
        xf_i32(g, REPEATED.start, xf)?;
    }
    Ok(())
}

/// Both blocks of `Texts6` record `r` have the bytes their lengths state.
fn is_whole(r: &[u8]) -> bool {
    let end = |at: usize| u32_at(r, at).ok()?.checked_add(at)?.checked_add(4);
    end(1).and_then(end) == Some(r.len())
}

/// A text of the stream `Texts6` has the zeros [`repair_zero_places`] takes away.
pub(crate) fn has_zero_place(texts: &[u8]) -> bool {
    (frames(texts, Framing::Blocks(2)).into_iter()).any(|(s, e)| {
        let r = &texts[s..e];
        let end = u32_at(r, 1).ok().and_then(|n| n.checked_add(5));
        end.and_then(|e| r.get(5..e))
            .is_some_and(|g| is_zero(g, PLACE))
    })
}

/// Texts written with zeros by an earlier version stand at their position, so saving such a board repairs it. A
/// damaged end of the stream stays as it is and is named in the notes.
pub(super) fn repair_zero_places(streams: &mut [(String, Vec<u8>)], stats: &mut PcbWriteStats) {
    let texts = streams
        .iter_mut()
        .find(|(n, _)| n.trim_start_matches('/') == "Texts6/Data");
    let Some((_, data)) = texts else {
        return;
    };
    let mut repaired = 0;
    let mut damaged = None;
    for (k, (s, e)) in frames(data, Framing::Blocks(2)).into_iter().enumerate() {
        if damaged.is_none() && !is_whole(&data[s..e]) {
            damaged = Some(k + 1);
        }
        let Ok(g) = geometry(&mut data[s..e]) else {
            continue;
        };
        if is_zero(g, PLACE) {
            stands_at_position(g);
            repaired += 1;
        }
    }
    if let Some(k) = damaged {
        stats.notes.push(format!(
            "the texts of the file are damaged from text record {k} on, that part was kept as it is"
        ));
    }
    if repaired > 0 {
        stats.patched += repaired;
        stats.streams.push("Texts6/Data".into());
    }
}

/// A `Texts6` record to start a new stroke text from when the file has none to copy: the 252-byte geometry block of
/// the reference files with every field zero (stroke font, not inverted, no barcode) and an empty string;
/// [`super::new_text_record`] fills in the rest.
pub(super) fn blank_text_record() -> Vec<u8> {
    let mut r = vec![5u8];
    r.extend(252u32.to_le_bytes());
    let mut g = vec![0u8; 252];
    g[1..3].copy_from_slice(&0x000cu16.to_le_bytes());
    g[3..13].copy_from_slice(&[0xff; 10]);
    r.extend(g);
    r.extend(1u32.to_le_bytes());
    r.push(0);
    r
}
