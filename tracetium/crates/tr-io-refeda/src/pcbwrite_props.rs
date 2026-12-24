//! New field values of single records of the file, and the patches of a record that need more than one field.
use super::{err, masks, pad_geometry_offset};
use crate::pcbdoc::{Rec, PRIM_UNLOCKED};

/// New field values of one binary record: i32 values at body offsets (RefEDA units), optional layer byte and net index.
#[derive(Debug, Clone, Default)]
pub(super) struct PropPatch {
    pub i32s: Vec<(usize, i64)>,
    /// f64 fields (body offset, value) – fill rotation (UX baseline gap 8b).
    pub f64s: Vec<(usize, f64)>,
    /// byte fields (body offset, value) – string mirror (UX baseline gap 8c).
    pub u8s: Vec<(usize, u8)>,
    pub layer: Option<u8>,
    pub net: Option<u16>,
    /// Locked / unlocked (Properties › Locked, R3): the head flag bit [`PRIM_UNLOCKED`].
    pub locked: Option<bool>,
    /// Changed solder / paste mask of a pad or via (Q-284).
    pub masks: Option<masks::MaskPatch>,
    /// The pad or via lost its moved thermal relief conductors and stayed on its side (Q-438).
    pub forget_moved: bool,
}

impl PropPatch {
    /// The settings a framed record keeps in several places: lock flag, masks, moved conductors.
    pub fn patch_settings(&self, rec: Rec, ix: usize, r: &mut Vec<u8>) -> crate::Result<()> {
        if let Some(l) = self.locked {
            set_locked(rec, r, l)?;
        }
        if let Some(m) = &self.masks {
            masks::patch_masks(rec, ix, r, m)?;
        }
        if self.forget_moved {
            let head = match rec {
                Rec::Pads => pad_geometry_offset(r)?,
                _ => 5,
            };
            crate::own_connect::forget_moved_in(rec, r, head);
        }
        Ok(())
    }
}

fn set_locked(rec: Rec, r: &mut [u8], locked: bool) -> crate::Result<()> {
    // head flags: body offset 1 – for a pad the body is its geometry block (after the 4 string blocks)
    let fo = if rec == Rec::Pads {
        pad_geometry_offset(r)? + 1
    } else {
        6
    };
    if r.len() < fo + 2 {
        return Err(err("record too short for the lock flag"));
    }
    let mut f = u16::from_le_bytes([r[fo], r[fo + 1]]);
    if locked {
        f &= !PRIM_UNLOCKED;
    } else {
        f |= PRIM_UNLOCKED;
    }
    r[fo..fo + 2].copy_from_slice(&f.to_le_bytes());
    Ok(())
}
