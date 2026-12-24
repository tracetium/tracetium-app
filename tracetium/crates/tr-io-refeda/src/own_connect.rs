//! Pour connection set on a pad or via itself (Q-438), read from its `Pads6` geometry block or `Vias6` record. Measured
//! in the reference tool 26.10.1: the setting replaces the PolygonConnect rule for that land in polygons, an inner
//! plane keeps following its rule. The 30 bytes that hold it are the same for both, only their place differs.
//!
//! Conductors moved by hand (Edit Points) are kept in the `CustomReliefs` stream; they are not read, the land gets
//! the conductors of its other values and that is reported.
use tr_model::units::from_refeda;
use tr_model::{ConnectDetail, ConnectStyle};

/// Bit of the second head byte that says, together with the flag byte, that the setting is used.
const OWN: u8 = 1;
/// Flag byte and first byte of the setting in the pad geometry block (202 bytes without the setting, 236 with it).
const PAD_FLAG: usize = 176;
const PAD_BLOCK: usize = 206;
/// The same in the via record (321 bytes without the setting, 351 with it).
const VIA_FLAG: usize = 300;
const VIA_BLOCK: usize = 308;
/// Length of the setting; a u32 in front of it says so.
const LEN: usize = 30;

type Own = (Option<ConnectStyle>, ConnectDetail);

pub(crate) fn of_pad(geometry: &[u8], skipped: &mut Vec<String>) -> Own {
    own(geometry, PAD_FLAG, PAD_BLOCK, "pad", skipped)
}

pub(crate) fn of_via(record: &[u8], skipped: &mut Vec<String>) -> Own {
    own(record, VIA_FLAG, VIA_BLOCK, "via", skipped)
}

/// The framed `Vias6` records a new via `v` may be a copy of: those with its own connection, so it neither gets nor
/// loses one. A connection that no via of the file has cannot be written.
pub(crate) fn vias_like<'a>(v: &tr_model::Via, recs: &[&'a [u8]]) -> crate::Result<Vec<&'a [u8]>> {
    let like: Vec<&[u8]> = recs
        .iter()
        .filter(|r| {
            of_via(r.get(5..).unwrap_or(&[]), &mut Vec::new()) == (v.connect, v.connect_detail)
        })
        .copied()
        .collect();
    if like.is_empty() && v.connect.is_some() {
        return Err(crate::Error::Format(
            "a new via with its own polygon connection needs such a via in the file".into(),
        ));
    }
    Ok(like)
}

fn own(r: &[u8], flag: usize, block: usize, what: &str, skipped: &mut Vec<String>) -> Own {
    let used = r.get(1).is_some_and(|b| b & OWN != 0) && r.get(flag) == Some(&1);
    if !used {
        return Own::default();
    }
    let setting = r
        .get(block..block + LEN)
        .filter(|_| r[block - 4..block] == (LEN as u32).to_le_bytes())
        .and_then(parse);
    match setting {
        Some((own, moved)) => {
            if moved {
                skipped.push(format!(
                    "{what} with moved thermal relief conductors (drawn at their places before the move)"
                ));
            }
            own
        }
        None => {
            skipped.push(format!(
                "polygon connection set on a {what}: its values cannot be read (the rule is used)"
            ));
            Own::default()
        }
    }
}

/// The setting and whether its conductors were moved by hand; `None` = a value the reference tool does not store.
fn parse(b: &[u8]) -> Option<(Own, bool)> {
    let len = |at: usize| {
        let v = i32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?);
        (v >= 0).then(|| from_refeda(i64::from(v)))
    };
    let (air_gap, conductor_width) = (len(6)?, len(10)?);
    let mut detail = ConnectDetail::default();
    let style = match b[5] {
        0 => {
            detail.angle = Some(if b[14] == 0 { 45.0 } else { 90.0 });
            if b[23] != 0 {
                detail.auto = Some(if b[28] != 0 { len(24)? } else { 0 });
            }
            ConnectStyle::Relief {
                conductor_width,
                entries: Some(b[15]).filter(|n| matches!(n, 2 | 4))?,
                air_gap,
            }
        }
        1 => ConnectStyle::Direct,
        2 => {
            detail.closed_gap = Some(air_gap);
            ConnectStyle::NoConnect
        }
        _ => return None,
    };
    let moved = b[29] != 0 && matches!(style, ConnectStyle::Relief { .. });
    Some(((Some(style), detail), moved))
}
