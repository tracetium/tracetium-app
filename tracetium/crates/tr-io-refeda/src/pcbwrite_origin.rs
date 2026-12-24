//! The relative origin of a board in the board record: `ORIGINX` / `ORIGINY` of `Board6/Data` (QUEUE Q-395).
//!
//! Only the two values change; every other key of the record keeps its bytes and its place. The objects of the board
//! are stored in absolute coordinates and stay as they are.
//!
//! Licence: MIT OR Apache-2.0.

use crate::pcbwrite::{mil_text, set_or_add_key};
use tr_model::units::{from_refeda, to_refeda};
use tr_model::Board;

const NAME: &str = "Board6/Data";

fn refused(why: &str) -> crate::Error {
    crate::Error::Format(format!("the origin of the board cannot be saved: {why}"))
}

/// Write a changed origin into the board record. `Ok(true)` = the stream was changed.
pub(crate) fn patch_origin(
    streams: &mut [(String, Vec<u8>)],
    orig: &Board,
    edited: &Board,
) -> crate::Result<bool> {
    let o = edited.origin();
    if orig.origin() == o {
        return Ok(false);
    }
    for v in [o.x, o.y] {
        let steps = i32::try_from(to_refeda(v)).map_err(|_| refused("it is out of the range"))?;
        if from_refeda(steps.into()) != v {
            return Err(refused(
                "it does not lie on the 0.0001 mil grid of the file",
            ));
        }
    }
    let (_, data) = streams
        .iter_mut()
        .find(|(n, _)| n.trim_start_matches('/') == NAME)
        .ok_or_else(|| refused("the file has no board record"))?;
    let len = data
        .first_chunk::<4>()
        .and_then(|b| usize::try_from(u32::from_le_bytes(*b)).ok())
        .filter(|n| *n > 0)
        .ok_or_else(|| refused("the board record is empty"))?;
    let end = len
        .checked_add(4)
        .filter(|end| *end <= data.len())
        .ok_or_else(|| refused("the board record is cut off"))?;
    let mut body = data[4..end].to_vec();
    set_or_add_key(&mut body, "ORIGINX", &mil_text(o.x));
    set_or_add_key(&mut body, "ORIGINY", &mil_text(o.y));
    let new_len = u32::try_from(body.len()).map_err(|_| refused("the board record is too long"))?;
    let mut out = new_len.to_le_bytes().to_vec();
    out.extend_from_slice(&body);
    out.extend_from_slice(&data[end..]);
    *data = out;
    Ok(true)
}

/// The difference of the origin after writing, if any.
pub(crate) fn origin_difference(back: &Board, edited: &Board) -> Option<String> {
    (back.origin() != edited.origin())
        .then(|| format!("origin: {:?} vs {:?}", back.origin(), edited.origin()))
}
