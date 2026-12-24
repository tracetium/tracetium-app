//! `CustomReliefs`: where the thermal relief conductors of pads and vias were moved to by hand. Its text records name
//! their pad or via by the number of its record (`OBJECTID` + `PRIMITIVEINDEX`, measured in the reference tool 26.10.1,
//! Q-438), so a deleted pad or via takes its records along and the later ones are renumbered. The record of a pad or
//! via that lost its moved conductors on the board (its component was flipped) goes too.
use super::{err, frames, refresh_len, set_key, Framing, PcbWriteStats, Structure};
use crate::pcbdoc::{Rec, SourceMap};
use std::collections::HashSet;
use tr_model::{Board, ObjectId};

const DATA: &str = "CustomReliefs/Data";
const HEADER: &str = "CustomReliefs/Header";

/// Records of the pads and vias that had moved conductors when the file was read and have none now.
pub(super) fn forgotten(orig: &Board, edited: &Board, map: &SourceMap) -> HashSet<(Rec, usize)> {
    let pads = orig.pads().iter().filter(|p| {
        let now = edited.pad(p.id);
        !p.conductor_points.is_empty() && now.is_some_and(|q| q.conductor_points.is_empty())
    });
    let vias = orig.vias().iter().filter(|v| {
        let now = edited.via(v.id);
        !v.conductor_points.is_empty() && now.is_some_and(|w| w.conductor_points.is_empty())
    });
    pads.map(|p| ObjectId::from(p.id))
        .chain(vias.map(|v| ObjectId::from(v.id)))
        .filter_map(|id| map.recs.get(&id.0).copied())
        .collect()
}

pub(super) fn renumber(
    streams: &mut [(String, Vec<u8>)],
    st: &Structure,
    forgotten: &HashSet<(Rec, usize)>,
    stats: &mut PcbWriteStats,
) -> crate::Result<()> {
    if st.del_pads.is_empty() && st.del_vias.is_empty() && forgotten.is_empty() {
        return Ok(());
    }
    let find = |streams: &[(String, Vec<u8>)], key: &str| {
        streams
            .iter()
            .position(|(n, _)| n.trim_start_matches('/') == key)
    };
    let Some(at) = find(streams, DATA) else {
        return Ok(());
    };
    let data = &streams[at].1;
    let unreadable = || {
        err("the moved thermal relief conductors of this file cannot be read – no pad or via can be deleted from it and no such component flipped")
    };
    let records = frames(data, Framing::Text);
    // `frames` ends a record that runs past the stream at its end
    let whole = |&(s, e): &(usize, usize)| {
        u32::try_from(e - s - 4).is_ok_and(|n| data[s..s + 4] == n.to_le_bytes())
    };
    if records.last().map_or(0, |r| r.1) != data.len() || !records.iter().all(whole) {
        return Err(unreadable());
    }
    let mut out = Vec::with_capacity(data.len());
    let mut count = 0u32;
    for (s, e) in records {
        let mut body = data[s + 4..e].to_vec();
        let text = String::from_utf8_lossy(&body).into_owned();
        let value = |key: &str| {
            let mut pairs = text.trim_end_matches('\0').split('|');
            pairs.find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))
        };
        let (rec, deleted) = match value("OBJECTID") {
            Some("Pad") => (Rec::Pads, &st.del_pads),
            Some("Via") => (Rec::Vias, &st.del_vias),
            _ => return Err(unreadable()),
        };
        let index: usize = value("PRIMITIVEINDEX")
            .and_then(|v| v.parse().ok())
            .ok_or_else(unreadable)?;
        if deleted.contains(&index) || forgotten.contains(&(rec, index)) {
            continue;
        }
        let before = deleted.range(..index).count();
        if before > 0 {
            set_key(&mut body, "PRIMITIVEINDEX", |_| {
                (index - before).to_string()
            })?;
        }
        let mut record = data[s..s + 4].to_vec();
        record.extend(body);
        refresh_len(&mut record, Framing::Text);
        out.extend(record);
        count += 1;
    }
    if out == *data {
        return Ok(());
    }
    streams[at].1 = out;
    stats.streams.push(DATA.into());
    let header = find(streams, HEADER).and_then(|h| streams[h].1.get_mut(..4));
    header
        .ok_or_else(unreadable)?
        .copy_from_slice(&count.to_le_bytes());
    Ok(())
}
