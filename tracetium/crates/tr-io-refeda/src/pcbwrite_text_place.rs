//! PcbDoc writer: the second place of a board text (Q-137). A child module of `pcbwrite` (G23 split).
//!
//! The geometry block of a `Texts6` record holds a second point, i32 x at 232 and i32 y at 236. Measured in the
//! reference tool 26.10.1 (2026-12-24): on opening, this absolute point replaces the position (bytes 13 / 17), so
//! zeros put the text at (0, 0) – free strings, designators and comments alike. `00 00 00 80 00 00 00 80` (i32::MIN
//! twice) = "no second place"; all 7439 texts of the 264 boards saved by that tool that were looked at hold it.
//! A text saved by that tool repeats its position at 244 / 248; alone it does not decide where the text opens.
//! Older, shorter blocks have no such fields.
//!
//! A text aligned in another way than left bottom has 1 in byte 240, and then 244 / 248 is its alignment point.
//! Measured (2026-12-24): on opening the tool puts the text by that point and works its position out anew, from the
//! size of the string. So the point has to change with the text ([`alignment_follows`]). Byte 132 names the alignment:
//! 3 left bottom, 5 centre, 8 right centre, …; with 0 in byte 240 the position counts whatever byte 132 says.

use super::*;

const PLACE: std::ops::Range<usize> = 232..240;
const NO_PLACE: [u8; 8] = [0, 0, 0, 0x80, 0, 0, 0, 0x80];
const POSITION: std::ops::Range<usize> = 13..21;
/// The position once more.
const REPEATED: std::ops::Range<usize> = 244..252;

/// 1: the point at 244 / 248 places the text.
const ALIGNED: usize = 240;
const ALIGNMENT: usize = 132;
const LEFT_BOTTOM: u8 = 3;

/// The text of geometry block `g` stands at its position (bytes 13 / 17), aligned left bottom.
pub(crate) fn stands_at_position(g: &mut [u8]) {
    if let Some(p) = g.get_mut(PLACE) {
        p.copy_from_slice(&NO_PLACE);
    }
    if g.len() >= REPEATED.end {
        g.copy_within(POSITION, REPEATED.start);
        if g[ALIGNED] != 0 {
            g[ALIGNED] = 0;
            g[ALIGNMENT] = LEFT_BOTTOM;
        }
    }
}

/// The text of geometry block `g` was given a new position alone. An alignment point is left to [`alignment_follows`].
pub(super) fn moved_alone(g: &mut [u8]) {
    if g.len() < REPEATED.end || g[ALIGNED] == 0 {
        stands_at_position(g);
    } else {
        g[PLACE].copy_from_slice(&NO_PLACE);
    }
}

/// Text record `r` was `before` until its properties were edited (`resized`: its string, size, stroke width or font). It
/// stands at its position now; make its alignment point say the same. Returns true when the text is aligned left bottom
/// from now on: where the point lies depends on the size of the string as the reference tool draws it, which we do not
/// know, and a wrong one would put the text elsewhere there.
pub(super) fn alignment_follows(before: &[u8], r: &mut [u8], resized: bool) -> crate::Result<bool> {
    let g = geometry(r)?;
    if g.len() < REPEATED.end || g[ALIGNED] == 0 {
        return Ok(false);
    }
    let from = 5 + POSITION.start;
    let point = 5 + REPEATED.start;
    let offset = |k: usize| -> crate::Result<f64> {
        Ok((get_i32(before, point + k)? - get_i32(before, from + k)?) as f64)
    };
    // as (along the text, across it)
    let (sin, cos) = get_f64(before, 5 + 27)?.to_radians().sin_cos();
    let (x, y) = (offset(0)?, offset(4)?);
    let (mut u, v) = (x * cos + y * sin, y * cos - x * sin);
    if before.get(5 + 35) != Some(&g[35]) {
        u = -u;
    }
    let (sin, cos) = get_f64(g, 27)?.to_radians().sin_cos();
    // (a saturating cast: a damaged angle or offset ends outside i32 and aligns the text anew)
    let at = |k: usize, d: f64| -> crate::Result<Option<i32>> {
        let to = get_i32(g, POSITION.start + k)?.saturating_add(d.round() as i64);
        Ok(i32::try_from(to).ok())
    };
    let to = (at(0, u * cos - v * sin)?, at(4, u * sin + v * cos)?);
    // (a damaged angle before the edit leaves no offset to turn: aligned anew as well)
    let known = sin.is_finite() && u.is_finite() && v.is_finite();
    let (Some(x), Some(y), true) = (to.0, to.1, !resized && known) else {
        stands_at_position(g);
        return Ok(true);
    };
    set_i32(g, REPEATED.start, x.into())?;
    set_i32(g, REPEATED.start + 4, y.into())?;
    Ok(false)
}

/// What the user has to know about `n` texts [`alignment_follows`] aligned anew.
pub(super) fn aligned_anew(n: usize) -> Option<String> {
    match n {
        0 => None,
        1 => Some(
            "1 text with a new string, size or font is aligned left bottom now, at the same place".into(),
        ),
        _ => Some(format!(
            "{n} texts with a new string, size or font are aligned left bottom now, at the same place"
        )),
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
/// place would put it at (0, 0) again: no place.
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

/// The parts of a geometry block that Tracetium left zero until 2026-12-24: the size of the string, its alignment, both
/// points and what lies between. The other bytes hold what a text can have there (the font, the wide string, the
/// layer).
const LEFT_ZERO: [std::ops::Range<usize>; 3] = [111..115, 119..226, 230..252];

/// `g` is a text as Tracetium wrote it until 2026-12-24, and it opens at (0, 0) instead of at its position. The
/// reference tool fills in the size and the alignment of every text it saves, so a text of its own never looks like
/// this, even with zeros in the second place. A text that does stand at (0, 0) needs no repair.
fn lost_its_place(g: &[u8]) -> bool {
    let zero = |at: &std::ops::Range<usize>| g[at.clone()].iter().all(|b| *b == 0);
    g.len() == 252 && LEFT_ZERO.iter().all(zero) && !is_zero(g, POSITION)
}

/// The record type byte of a text.
const TEXT_RECORD: u8 = 5;

/// `r` is a whole record of a text that [`repair_zero_places`] puts back to its position.
fn needs_repair(r: &[u8]) -> bool {
    let end = || u32_at(r, 1).ok()?.checked_add(5);
    is_whole(r)
        && r[0] == TEXT_RECORD
        && end().and_then(|e| r.get(5..e)).is_some_and(lost_its_place)
}

/// The stream `Texts6` holds a text that [`repair_zero_places`] repairs.
pub(crate) fn has_zero_place(texts: &[u8]) -> bool {
    (frames(texts, Framing::Blocks(2)).into_iter()).any(|(s, e)| needs_repair(&texts[s..e]))
}

/// Texts that an earlier version wrote without their place stand at their position from now on, and the notes say so.
/// Only a whole record of the text type is repaired; every other record stays byte for byte. A damaged end of the
/// stream and a record of an unknown type stay as they are and are named in the notes.
pub(super) fn repair_zero_places(streams: &mut [(String, Vec<u8>)], stats: &mut PcbWriteStats) {
    let texts = streams
        .iter_mut()
        .find(|(n, _)| n.trim_start_matches('/') == "Texts6/Data");
    let Some((_, data)) = texts else {
        return;
    };
    let mut repaired = 0;
    let mut damaged = None;
    let mut unknown = None;
    for (k, (s, e)) in frames(data, Framing::Blocks(2)).into_iter().enumerate() {
        let r = &mut data[s..e];
        if !is_whole(r) {
            damaged = damaged.or(Some(k + 1));
            continue;
        }
        if r[0] != TEXT_RECORD {
            unknown = unknown.or(Some((k + 1, r[0])));
            continue;
        }
        if !needs_repair(r) {
            continue;
        }
        if let Ok(g) = geometry(r) {
            stands_at_position(g);
            repaired += 1;
        }
    }
    if let Some(k) = damaged {
        stats.notes.push(format!(
            "the texts of the file are damaged from text record {k} on, that part was kept as it is"
        ));
    }
    if let Some((k, t)) = unknown {
        stats.notes.push(format!(
            "text record {k} is of an unknown type {t}, it and any other such record were kept as they are"
        ));
    }
    if repaired > 0 {
        stats.patched += repaired;
        stats.streams.push("Texts6/Data".into());
        let texts = if repaired == 1 {
            "1 text".into()
        } else {
            format!("{repaired} texts")
        };
        stats.notes.push(format!(
            "{texts} written by an earlier version of Tracetium would have opened at (0, 0) in other programs, \
             this is repaired now"
        ));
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
