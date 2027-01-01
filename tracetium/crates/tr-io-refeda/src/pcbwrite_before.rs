//! The file before the removal pass took records out of it: a pad that was cut and pasted is copied from the record it
//! had there (Q-518), a component that was cut and pasted from the component.
use super::{frames, masks, Framing, PcbWriteStats, Xf};
use crate::pcbdoc::SourceMap;
use tr_model::{Board, BoardBuilder, Pad};

pub(super) struct Before<'a> {
    pub board: &'a Board,
    pub map: &'a SourceMap,
    /// The records of `Pads6`.
    pub pads: Vec<Vec<u8>>,
}

impl Before<'_> {
    /// The record a new pad can be copied from, and how the copy is turned.
    pub fn pad(&self, p: &Pad) -> crate::Result<Option<(&[u8], Option<Xf>)>> {
        let recs: Vec<&[u8]> = self.pads.iter().map(Vec::as_slice).collect();
        let source = masks::pad_source(p, &recs, self.board, self.map)?;
        Ok(source.and_then(|(ix, _, turn)| Some((*recs.get(ix)?, turn))))
    }
}

pub(super) fn pad_records(streams: &[(String, Vec<u8>)]) -> Vec<Vec<u8>> {
    let data = streams
        .iter()
        .find(|(n, _)| n.trim_start_matches('/') == "Pads6/Data");
    let Some((_, d)) = data else {
        return Vec::new();
    };
    let records = frames(d, Framing::Blocks(6)).into_iter();
    records.map(|(s, e)| d[s..e].to_vec()).collect()
}

/// Saves a board with components that are copies of components it has no more (Cut and Paste): once with the originals,
/// which the copies are written from, then without them. `None`: no added component can be such a copy.
pub(super) fn save_copies_of_removed(
    orig: &Board,
    edited: &Board,
    template: &[u8],
    path: &std::path::Path,
) -> Option<crate::Result<PcbWriteStats>> {
    let added = edited.components().iter();
    let added: Vec<_> = added
        .filter(|c| orig.component(c.id).is_none())
        .map(|c| &c.footprint)
        .collect();
    let gone: Vec<_> = (orig.components().iter())
        .filter(|c| edited.component(c.id).is_none() && added.contains(&&c.footprint))
        .map(|c| c.id)
        .collect();
    if gone.is_empty() {
        return None;
    }
    let mut both = BoardBuilder::from_board(edited.clone());
    for c in &gone {
        both.put_back_component(orig, *c);
    }
    let both = both.build();
    let all = both.components().iter();
    let places: Vec<usize> = all
        .enumerate()
        .filter(|(_, c)| gone.contains(&c.id))
        .map(|(n, _)| n)
        .collect();
    Some(save_twice(&both, &places, template, path))
}

/// Saves `both`, then the file without its components number `places`.
fn save_twice(
    both: &Board,
    places: &[usize],
    template: &[u8],
    path: &std::path::Path,
) -> crate::Result<PcbWriteStats> {
    let first = crate::temp::Temp::beside(path, "PcbDoc")?;
    let mut stats = super::write_pcbdoc(both, template, first.path())?;
    let file = std::fs::read(first.path())?;
    let (back, _) = crate::pcbdoc::read_pcbdoc_bytes(both.name(), &file)?;
    let all = back.components().as_slice();
    let ids = places.iter().filter_map(|n| all.get(*n)).map(|c| c.id);
    let ids: Vec<_> = ids.collect();
    let mut rest = BoardBuilder::from_board(back);
    for id in ids {
        rest.remove(id);
    }
    let last = super::write_pcbdoc(&rest.build(), &file, path)?;
    stats.patched += last.patched;
    stats.added += last.added;
    stats.deleted += last.deleted;
    stats.renumbered = true;
    stats.streams.extend(last.streams);
    stats.streams.sort_unstable();
    stats.streams.dedup();
    stats.notes.extend(last.notes);
    stats.notes.dedup();
    Ok(stats)
}
