//! New records of keep-outs: objects that were pasted, or deleted, saved and brought back by Undo. A record that stays in
//! the file keeps its bytes.

use super::{set_key, set_or_add_key, template_record};
use tr_model::{PrimFlags, Region, RegionKind};

/// Sets the head flag of a keep-out and, at body byte `at` when the record has one, the kinds it forbids. `head_into`
/// writes every new record as no keep-out.
pub(super) fn mark(r: &mut [u8], f: &PrimFlags, at: usize) {
    if !f.keepout {
        return;
    }
    r[7] |= 0x02;
    if let Some(b) = r.get_mut(at.saturating_add(5)) {
        *b = f.keepout_restrictions();
    }
}

/// [`template_record`] for an object with the flags `f`. `None`, too, when the record is too short for the restrictions
/// at body byte `at`: such a record of an old file always forbids everything.
pub(super) fn template<'a>(
    recs: &[&'a [u8]],
    prefer_len: Option<usize>,
    f: &PrimFlags,
    at: usize,
) -> Option<&'a [u8]> {
    let restricted = f.keepout && f.keepout_allows != 0;
    template_record(recs, prefer_len).filter(|r| !restricted || r.len() > 5 + at)
}

fn is_solid_keepout(rg: &Region) -> bool {
    rg.flags.keepout && rg.kind == RegionKind::Copper
}

/// The record of a free keep-out region, to copy for the keep-out region `rg`.
pub(super) fn region_template<'a, 'b>(rg: &Region, recs: &'b [&'a [u8]]) -> Option<&'b &'a [u8]> {
    let fits = |r: &&&[u8]| {
        let Some((head, rest)) = r.get(5..).and_then(|b| b.split_at_checked(22)) else {
            return false;
        };
        let len = u32::from_le_bytes([head[18], head[19], head[20], head[21]]) as usize;
        head[2] & 0x02 != 0
            && head[5..9] == [0xff; 4]
            && rest.get(..len).is_some_and(|p| {
                let p = String::from_utf8_lossy(p);
                p.split('|').any(|kv| kv == "KIND=0")
                    && !p.contains("PADINDEX")
                    && !p.contains("ISBOARDCUTOUT=TRUE")
            })
    };
    recs.iter().find(|r| is_solid_keepout(rg) && fits(r))
}

/// The keys of a new region record that a keep-out has; `layer` = the name of its layer.
pub(super) fn region_keys(props: &mut Vec<u8>, rg: &Region, layer: &str) {
    if is_solid_keepout(rg) {
        // absent in a record copied from plain copper: left out
        let _ = set_key(props, "LAYER", |_| layer.to_string());
    }
    if is_solid_keepout(rg) || (rg.flags.keepout && rg.flags.keepout_allows != 0) {
        let mask = rg.flags.keepout_restrictions().to_string();
        set_or_add_key(props, "KEEPOUTRESTRICTIONS", &mask);
    }
}
