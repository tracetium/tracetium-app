//! The file before the removal pass took records out of it: a pad that was cut and pasted is copied from the record it
//! had there (Q-518).
use super::{frames, masks, Framing};
use crate::pcbdoc::SourceMap;
use tr_model::{Board, Pad};

pub(super) struct Before<'a> {
    pub board: &'a Board,
    pub map: &'a SourceMap,
    /// The records of `Pads6`.
    pub pads: Vec<Vec<u8>>,
}

impl Before<'_> {
    /// The record a new pad can be copied from and the move it needs.
    pub fn pad(&self, p: &Pad) -> crate::Result<Option<(&[u8], Option<super::Xf>)>> {
        let recs: Vec<&[u8]> = self.pads.iter().map(Vec::as_slice).collect();
        let source = masks::pad_source(p, &recs, self.board, self.map)?;
        Ok(source.and_then(|(ix, _, turn)| Some((self.pads.get(ix)?.as_slice(), turn))))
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
