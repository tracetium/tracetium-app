//! PcbDoc writer: changed solder-mask and paste-mask settings of the pads and vias of the file (Q-284), patched into
//! their own records. A record whose masks did not change is not touched, whatever mode or dormant value it holds.
//! A child module of `pcbwrite` (G23 split); it uses the writer's record helpers.
//!
//! Offsets as the reader takes them (`pcbdoc`): pad geometry block – paste i32 @86 / mode @101, solder i32 @90 / mode
//! @102; via body – solder i32 @54 / mode @66; head flag bits 0x20 / 0x40 tent the top / bottom side, but only while
//! the solder-mask mode is manual. A through-hole pad and a via hold a second solder value for the bottom side (pad i32
//! @121, via i32 @242); it counts only while the flag byte before it is 1, else the first value is both sides'. The
//! model has one value per object, so a changed mask is written as one value for both sides.
//!
//! Measured in the reference tool 26.10.1 (Q-284, 2026-12-23): manual, tented, separate sides and back to the rules.
//! Files written here open there with the masks they were given; "no opening" shows as a manual value and has none.
//! The paste of a through-hole pad also needs its switch (geometry byte 185, see `pcbdoc::PAD_PASTE_SWITCH`): a block
//! of 103 bytes ends before it and is lengthened to the tool's own 202 bytes when the pad gets a manual paste.
//! A solder value can count from the edge of the hole (pad byte 125, via byte 258): a changed solder mask always sets
//! the switch to what the model says, else the tool would measure the new value from the wrong edge.

use super::*;
use crate::hole_masks::{PAD_FROM_HOLE, VIA_FROM_HOLE};
use crate::pcbdoc::{
    PAD_BOTTOM, PAD_NO_OPENING, PAD_PASTE_SWITCH, PASTE_BOTTOM, PASTE_TOP, VIA_TENTED_BOTTOM,
    VIA_TENTED_TOP,
};
use tr_model::{Expansion, Side};

/// Mode byte of a manual value.
const MODE_MANUAL: u8 = 2;
/// Mode byte of a mask that follows the rules; the value next to it is the rule's (measured after a manual mask was
/// given back to the rules, pads and vias).
const MODE_FROM_RULES: u8 = 1;
/// (value, mode byte) offsets in the geometry block of a pad, and the length that holds them.
const PAD_PASTE: (usize, usize) = (86, 101);
const PAD_SOLDER: (usize, usize) = (90, 102);
const PAD_MASK_END: usize = 103;
/// Value of the paste switch: the value next to it counts / no value (as the tool writes them).
const PASTE_VALUE: u8 = 3;
const PASTE_NO_VALUE: u8 = 1;
/// Layer byte of a through-hole pad.
const THROUGH_HOLE: u8 = 74;
/// The geometry block of a through-hole pad from byte 103 on, as the tool writes it with the paste from the rules
/// (measured); empty here: the GUID @126 and the paste switch.
const TH_TAIL: &str = concat!(
    "01000000000000000000000f000301000000000000000000000000000000000000",
    "000000000000af9de7f96ff8dc4fb73478283d36dca300000000ffffff7fffffff",
    "7f00011a0000000000000000000000010000000000000000000000000000000000",
);
/// Flag byte "the bottom side has its own solder value" of a via, as `pcbdoc::PAD_BOTTOM` of a pad.
const VIA_BOTTOM: usize = 241;
/// (value, mode byte) offsets in the body of a via.
const VIA_SOLDER: (usize, usize) = (54, 66);
/// Switch "the solder value counts from the edge of the hole" of a via (measured, Q-284).
const VIA_HOLE_EDGE: usize = 258;

/// The changed mask settings of one record; `None` = that setting did not change.
#[derive(Debug, Clone, Default)]
pub(super) struct MaskPatch {
    solder: Option<Setting>,
    /// Pads only.
    paste: Option<Setting>,
    /// Vias only: the tenting bits after the edit (top, bottom).
    tented: Option<(bool, bool)>,
}

/// A mask setting with the values the file stores for it.
#[derive(Debug, Clone, Copy)]
struct Setting {
    own: Expansion,
    /// The value of the object – of its top side, if it has two.
    value: i32,
    bottom: i32,
}

impl Setting {
    /// `rule` = what the rules give the object (top, bottom); used only when it follows them.
    fn new(own: Expansion, rule: (Option<Coord>, Option<Coord>)) -> crate::Result<Setting> {
        let (value, bottom) = match own {
            Expansion::Manual(v) | Expansion::FromHole(v) => (manual_value(v)?, manual_value(v)?),
            Expansion::None => (PAD_NO_OPENING, PAD_NO_OPENING),
            Expansion::FromRules => (rule_value(rule.0)?, rule_value(rule.1)?),
        };
        Ok(Setting { own, value, bottom })
    }
}

/// `p` with its own solder-mask setting ([`Board::own_solder_mask`]): what a new pad's record must say (review PR 189
/// r1-2: a pasted pad closed by the rule of its new side is still "from the rules").
pub(super) fn own_pad(b: &Board, p: &tr_model::Pad) -> tr_model::Pad {
    let mut p = p.clone();
    p.solder_mask = b.own_solder_mask(&p);
    p
}

/// Mask changes of the pads and vias of the file: `edited` against `expect`, the file's board with every other change
/// (moves, flips, rules) already made. Records them in `props` and makes them in `expect`.
pub(super) fn plan_masks(
    expect: &mut BoardBuilder,
    edited: &Board,
    map: &crate::pcbdoc::SourceMap,
    props: &mut HashMap<(Rec, usize), PropPatch>,
) -> crate::Result<()> {
    let rec_of = |id: tr_model::ObjectId| -> crate::Result<(Rec, usize)> {
        map.recs
            .get(&id.0)
            .copied()
            .ok_or_else(|| err("a pad or via whose mask changed has no source record"))
    };
    for x in edited.pads().iter() {
        let Some(o) = expect.board().pad(x.id) else {
            continue; // an added pad
        };
        let (old, new) = (expect.board().own_solder_mask(o), edited.own_solder_mask(x));
        let (solder, paste) = (old != new, o.paste_mask != x.paste_mask);
        if !solder && !paste {
            continue;
        }
        let ruled = tr_model::Pad {
            solder_mask: Expansion::FromRules,
            paste_mask: Expansion::FromRules,
            ..x.clone()
        };
        let sides = match x.stack {
            tr_model::PadStack::Smd { layer, .. } if layer != tr_model::Layer::Copper(0) => {
                (Side::Bottom, Side::Bottom)
            }
            _ => (Side::Top, Side::Bottom),
        };
        let rule = |f: fn(&Board, &tr_model::Pad, Side) -> Option<Coord>| {
            (f(edited, &ruled, sides.0), f(edited, &ruled, sides.1))
        };
        let solder = solder.then(|| Setting::new(new, rule(Board::mask_expansion_on)));
        let paste = paste.then(|| Setting::new(x.paste_mask, rule(Board::paste_expansion_on)));
        props.entry(rec_of(x.id.into())?).or_default().masks = Some(MaskPatch {
            solder: solder.transpose()?,
            paste: paste.transpose()?,
            tented: None,
        });
        if let Some(p) = expect.pad_mut(x.id) {
            (p.solder_mask, p.paste_mask) = (x.solder_mask, x.paste_mask);
        }
    }
    for x in edited.vias().iter() {
        let Some(o) = expect.board().via(x.id) else {
            continue; // an added via
        };
        let solder = o.solder_mask != x.solder_mask;
        let tents = (x.tented_top, x.tented_bottom);
        // the tenting of a via that follows the rules is what the rules say, not a setting of the via
        let ruled = x.solder_mask == Expansion::FromRules;
        if !solder && (ruled || (o.tented_top, o.tented_bottom) == tents) {
            continue;
        }
        let by_rule = tr_model::Via {
            solder_mask: Expansion::FromRules,
            tented_top: false,
            tented_bottom: false,
            ..x.clone()
        };
        let rule = |side| edited.via_mask_expansion_on(&by_rule, side);
        let solder = solder
            .then(|| Setting::new(x.solder_mask, (rule(Side::Top), rule(Side::Bottom))))
            .transpose()?;
        props.entry(rec_of(x.id.into())?).or_default().masks = Some(MaskPatch {
            solder,
            paste: None,
            tented: Some(if ruled { (false, false) } else { tents }),
        });
        if let Some(v) = expect.via_mut(x.id) {
            v.solder_mask = x.solder_mask;
            (v.tented_top, v.tented_bottom) = tents;
        }
    }
    Ok(())
}

/// The mask settings of the added via `v` of the board `b` in its framed record `r`, a copy of another via's: that one
/// may have a manual mask where the new one follows the rules, or the other way round.
pub(super) fn new_via_masks(r: &mut [u8], v: &tr_model::Via, b: &Board) -> crate::Result<()> {
    let g = r.get_mut(5..).unwrap_or_default();
    let ruled = v.solder_mask == Expansion::FromRules;
    if ruled && g.get(VIA_SOLDER.1) != Some(&MODE_MANUAL) {
        return Ok(());
    }
    let by_rule = tr_model::Via {
        solder_mask: Expansion::FromRules,
        tented_top: false,
        tented_bottom: false,
        ..v.clone()
    };
    let rule = |side| b.via_mask_expansion_on(&by_rule, side);
    let sides = (rule(Side::Top), rule(Side::Bottom));
    let mask = MaskPatch {
        solder: Some(Setting::new(v.solder_mask, sides)?),
        paste: None,
        tented: Some((!ruled && v.tented_top, !ruled && v.tented_bottom)),
    };
    if let Some(x) = g.get_mut(VIA_HOLE_EDGE) {
        *x = 0;
    }
    patch_via(g, &mask)
}

/// The solder-mask value of its own in the geometry block of a new pad, for both sides; a value the file cannot hold
/// and one from the hole edge of a pad without a hole are refused.
pub(super) fn new_pad_solder(g: &mut [u8], own: Expansion) -> crate::Result<()> {
    if !matches!(own, Expansion::Manual(_) | Expansion::FromHole(_)) {
        return Ok(());
    }
    let mask = MaskPatch {
        solder: Some(Setting::new(own, (None, None))?),
        ..MaskPatch::default()
    };
    patch_pad(g, &mask)
}

/// Write the changed masks into a framed `Pads6` / `Vias6` record. The record keeps its length – one too short to hold
/// the settings is refused – unless a through-hole pad gets a manual paste (see [`lengthen`]).
/// `ix` = index of the record in its stream.
pub(super) fn patch_masks(
    rec: Rec,
    ix: usize,
    r: &mut Vec<u8>,
    m: &MaskPatch,
) -> crate::Result<()> {
    match rec {
        Rec::Pads => {
            if matches!(m.paste, Some(p) if matches!(p.own, Expansion::Manual(_)))
                || matches!(m.solder, Some(p) if matches!(p.own, Expansion::FromHole(_)))
            {
                lengthen(r, ix)?;
            }
            patch_pad(pad_geometry(r)?, m)
        }
        Rec::Vias => patch_via(r.get_mut(5..).unwrap_or_default(), m),
        _ => Err(err("a mask setting of an object that is no pad or via")),
    }
}

fn patch_pad(g: &mut [u8], m: &MaskPatch) -> crate::Result<()> {
    if g.len() < PAD_MASK_END {
        return Err(err(
            "the record of this pad has no place for a mask setting of its own",
        ));
    }
    if let Some(p) = m.paste {
        let was_manual = g[PAD_PASTE.1] == MODE_MANUAL;
        put_mask(g, PAD_PASTE, &p)?;
        put_paste_switch(g, &p, was_manual);
    }
    if let Some(p) = m.solder {
        let was_manual = g[PAD_SOLDER.1] == MODE_MANUAL;
        put_mask(g, PAD_SOLDER, &p)?;
        if g[0] == THROUGH_HOLE {
            put_bottom(g, PAD_BOTTOM, p.bottom)?;
        } else if matches!(p.own, Expansion::FromHole(_)) {
            return Err(err(
                "a surface pad has no hole its solder mask could count from",
            ));
        }
        put_from_hole(g, PAD_FROM_HOLE, p.own)?;
        let (top, bottom) = tenting(g);
        if !was_manual || p.own == Expansion::FromRules {
            // bits of a mask that follows the rules have no meaning: they must not get one with the manual mode (the
            // value alone says what the pad is), and none are left behind when the pad goes back
            set_tenting(g, false, false);
        } else if matches!(p.own, Expansion::Manual(_) | Expansion::FromHole(_)) {
            // open the sides the pad has: a surface pad its own, a through-hole pad tented on both sides both. One
            // tented side of a through-hole pad stays – the model does not know it, so it was not edited.
            match g[0] {
                74 if top && bottom => set_tenting(g, false, false),
                74 => {}
                32 => set_tenting(g, top, false),
                _ => set_tenting(g, false, bottom),
            }
        }
    }
    Ok(())
}

fn patch_via(g: &mut [u8], m: &MaskPatch) -> crate::Result<()> {
    if g.len() <= VIA_SOLDER.1 {
        return Err(err(
            "the record of this via has no place for a mask setting of its own",
        ));
    }
    if let Some(p) = m.solder {
        put_mask(g, VIA_SOLDER, &p)?;
        put_bottom(g, VIA_BOTTOM, p.bottom)?;
        put_from_hole(g, VIA_FROM_HOLE, p.own)?;
    }
    if let Some((top, bottom)) = m.tented {
        // both bits, also when only the value changed: a via that followed the rules may carry set bits which had no
        // meaning until now
        set_tenting(g, top, bottom);
    }
    Ok(())
}

/// Value and mode byte of one mask; the block is long enough for both.
fn put_mask(g: &mut [u8], (value, mode): (usize, usize), p: &Setting) -> crate::Result<()> {
    let to = if p.own == Expansion::FromRules {
        // "no opening" stored without the manual mode: how the tool gives such a mask back to the rules is not known
        if g[mode] != MODE_MANUAL {
            return Err(err(
                "this mask cannot be set back to the rules and saved yet",
            ));
        }
        MODE_FROM_RULES
    } else {
        MODE_MANUAL
    };
    set_i32(g, value, p.value.into())?;
    g[mode] = to;
    Ok(())
}

/// The paste switch that goes with a changed paste. A block that ends before it has none.
fn put_paste_switch(g: &mut [u8], p: &Setting, was_manual: bool) {
    const SIDES: u8 = PASTE_TOP | PASTE_BOTTOM;
    let hole = g[0] == THROUGH_HOLE;
    let Some(b) = g.get_mut(PAD_PASTE_SWITCH) else {
        return;
    };
    let (keep, new) = match p.own {
        // a through-hole pad with paste on one side only keeps that: the model does not know it, so it was not edited
        Expansion::Manual(_) if hole && was_manual && *b & SIDES != 0 => (*b & SIDES, PASTE_VALUE),
        Expansion::Manual(_) if hole => (SIDES, PASTE_VALUE),
        Expansion::Manual(_) | Expansion::FromHole(_) => (0, PASTE_VALUE),
        Expansion::None => (0, PASTE_NO_VALUE),
        // a surface pad has paste by the rules; for a through-hole pad only the rule itself counts
        Expansion::FromRules => (0, if hole { PASTE_NO_VALUE } else { PASTE_VALUE }),
    };
    // the bits above were never seen set and stay
    *b = (*b & 0xe0) | keep | new;
}

/// Give a through-hole pad whose geometry block ends before the paste switch the rest of the block (the switch "From
/// Hole Edge" is in it too). Its GUID comes from the record and its index, so that the same edit of the same file
/// always gives the same bytes.
fn lengthen(r: &mut Vec<u8>, ix: usize) -> crate::Result<()> {
    if pad_geometry(r)?.first() != Some(&THROUGH_HOLE) {
        return Ok(());
    }
    grow(r, ix)
}

/// [`lengthen`] for a pad of any layer: the rest of a surface pad's block differs in its layer code and paste switch.
pub(super) fn grow(r: &mut Vec<u8>, ix: usize) -> crate::Result<()> {
    let at = pad_geometry_offset(r)?;
    let g = pad_geometry(r)?;
    let n = g.len();
    if !(PAD_MASK_END..=PAD_PASTE_SWITCH).contains(&n) {
        return Ok(());
    }
    let layer = g[0];
    let mut guid = [0u8; 16];
    for (half, seed) in guid.chunks_mut(8).zip([1, 2]) {
        let h = crate::pcblib::fnv64(&(ix as u64).to_le_bytes(), seed);
        half.copy_from_slice(&crate::pcblib::fnv64(g, h).to_le_bytes());
    }
    guid[7] = (guid[7] & 0x0f) | 0x40; // the form of the tool's own ids, as `fresh_guid`
    guid[8] = (guid[8] & 0x3f) | 0x80;
    let solder: [u8; 4] = [g[90], g[91], g[92], g[93]];
    let mut tail = crate::pcblib::hex(TH_TAIL);
    let mut put = |o: usize, v: &[u8]| {
        tail[o - PAD_MASK_END..o - PAD_MASK_END + v.len()].copy_from_slice(v);
    };
    put(PAD_BOTTOM + 1, &solder);
    put(126, &guid);
    if layer != THROUGH_HOLE {
        if let Some(code) = v7_code(layer) {
            put(114, &code.to_le_bytes());
        }
        put(PAD_PASTE_SWITCH, &[PASTE_VALUE]);
    }
    let tail = &tail[n - PAD_MASK_END..];
    let len = u32::try_from(n + tail.len()).map_err(|_| err("pad geometry too long"))?;
    r.splice(at + n..at + n, tail.iter().copied());
    r[at - 4..at].copy_from_slice(&len.to_le_bytes());
    Ok(())
}

/// The value the paste rules give the pad `p` of the board `b`, as the file stores it.
pub(super) fn paste_by_rule(b: &Board, p: &tr_model::Pad) -> crate::Result<i32> {
    let side = match p.stack {
        tr_model::PadStack::Smd { layer, .. } if layer != tr_model::Layer::Copper(0) => {
            Side::Bottom
        }
        _ => Side::Top,
    };
    let ruled = tr_model::Pad {
        paste_mask: Expansion::FromRules,
        ..p.clone()
    };
    rule_value(b.paste_expansion_on(&ruled, side))
}

/// A pad goes to the layer `to`: a manual solder mask that is closed by the tenting bits stays closed there. Bits
/// without a manual mode have no meaning and stay.
pub(super) fn tenting_on_layer(g: &mut [u8], to: u8) {
    if g.get(PAD_SOLDER.1) != Some(&MODE_MANUAL) {
        return;
    }
    let (top, bottom) = tenting(g);
    let closed = match g[0] {
        THROUGH_HOLE => top && bottom,
        32 => bottom,
        _ => top,
    };
    set_tenting(
        g,
        closed && to != 32,
        closed && matches!(to, 32 | THROUGH_HOLE),
    );
}

/// A surface pad became a through-hole pad or the other way round, `g` with its new layer: the paste follows the rules
/// (`rule` = their value) with the switch the tool writes for that kind of pad, the solder mask has one value.
pub(super) fn crossed(g: &mut [u8], rule: i32) -> crate::Result<()> {
    if g.len() < PAD_MASK_END {
        return Err(err(
            "the record of this pad is too short for a change of its layer",
        ));
    }
    set_i32(g, PAD_PASTE.0, rule.into())?;
    g[PAD_PASTE.1] = MODE_FROM_RULES;
    let hole = g[0] == THROUGH_HOLE;
    if let Some(b) = g.get_mut(PAD_PASTE_SWITCH) {
        *b = if hole { PASTE_NO_VALUE } else { PASTE_VALUE };
    }
    let solder = i32::from_le_bytes([g[90], g[91], g[92], g[93]]);
    put_bottom(g, PAD_BOTTOM, solder)
}

/// One value for both sides: the flag of a separate bottom value off, and the value there as the tool writes it.
fn put_bottom(g: &mut [u8], flag: usize, value: i32) -> crate::Result<()> {
    if g.len() >= flag + 5 {
        g[flag] = 0;
        set_i32(g, flag + 1, value.into())?;
    }
    Ok(())
}

/// The switch "From Hole Edge" that goes with a changed solder mask; a record that ends before it can only be without.
fn put_from_hole(g: &mut [u8], at: usize, own: Expansion) -> crate::Result<()> {
    let on = matches!(own, Expansion::FromHole(_));
    match g.get_mut(at) {
        Some(b) => *b = on.into(),
        None if on => {
            return Err(err(
                "the record has no place for a solder mask that counts from the hole edge",
            ))
        }
        None => {}
    }
    Ok(())
}

/// The stored value of a manual mask. A value the file cannot hold exactly is refused.
fn manual_value(v: Coord) -> crate::Result<i32> {
    i32::try_from(to_refeda(v))
        .ok()
        .filter(|raw| *raw > PAD_NO_OPENING && from_refeda((*raw).into()) == v)
        .ok_or_else(|| {
            err("a mask expansion must be a multiple of 0.0001 mil within the file's range")
        })
}

/// The stored copy of a rule's value (rounded to the file's unit: the mode byte says that the rule itself counts).
fn rule_value(v: Option<Coord>) -> crate::Result<i32> {
    i32::try_from(to_refeda(v.unwrap_or(0)))
        .map_err(|_| err("the expansion of a mask rule is outside the file's range"))
}

/// The geometry block of a framed pad record, cut to its stored length.
pub(crate) fn pad_geometry(r: &mut [u8]) -> crate::Result<&mut [u8]> {
    let at = pad_geometry_offset(r)?;
    let n = u32_at(r, at - 4)?;
    at.checked_add(n)
        .and_then(|end| r.get_mut(at..end))
        .ok_or_else(|| err("pad geometry truncated"))
}

/// Tenting bits (top, bottom) of a record head; `g` starts at the head and is longer than it.
fn tenting(g: &[u8]) -> (bool, bool) {
    let f = u16::from_le_bytes([g[1], g[2]]);
    (f & VIA_TENTED_TOP != 0, f & VIA_TENTED_BOTTOM != 0)
}

/// Set both tenting bits, keep every other head flag.
fn set_tenting(g: &mut [u8], top: bool, bottom: bool) {
    let mut f = u16::from_le_bytes([g[1], g[2]]) & !(VIA_TENTED_TOP | VIA_TENTED_BOTTOM);
    if top {
        f |= VIA_TENTED_TOP;
    }
    if bottom {
        f |= VIA_TENTED_BOTTOM;
    }
    g[1..3].copy_from_slice(&f.to_le_bytes());
}

/// A pad or via of a flipped component: the tenting of a manual solder mask changes sides. Bits without a manual mode
/// have no meaning and stay. The manual paste of a through-hole pad changes sides the same way.
pub(super) fn flip_tenting(rec: Rec, r: &mut [u8]) -> crate::Result<()> {
    let (g, mode) = match rec {
        Rec::Pads => (pad_geometry(r)?, PAD_SOLDER.1),
        _ => (r.get_mut(5..).unwrap_or_default(), VIA_SOLDER.1),
    };
    if g.get(mode) == Some(&MODE_MANUAL) {
        let (top, bottom) = tenting(g);
        set_tenting(g, bottom, top);
    }
    if rec == Rec::Pads
        && g.first() == Some(&THROUGH_HOLE)
        && g.get(PAD_PASTE.1) == Some(&MODE_MANUAL)
    {
        if let Some(b) = g.get_mut(PAD_PASTE_SWITCH) {
            let (top, bottom) = (*b & PASTE_TOP != 0, *b & PASTE_BOTTOM != 0);
            if top != bottom {
                *b ^= PASTE_TOP | PASTE_BOTTOM;
            }
        }
    }
    Ok(())
}

/// First pad added to `orig` whose masks have other sides in the written board `a` than in the edited one, `b`. A pad of
/// the file is not compared: what an edit does to its sides is up to the record.
pub(super) fn added_sides_difference(a: &Board, b: &Board, orig: &Board) -> Option<String> {
    (a.pads().iter().zip(b.pads().iter()))
        .find(|(p, q)| orig.pad(q.id).is_none() && p.mask_sides() != q.mask_sides())
        .map(|(p, q)| {
            let sides = (p.mask_sides(), q.mask_sides());
            format!("sides of the masks of pad {}: {sides:?}", q.name)
        })
}

/// The `Pads6` record a new pad is copied from, whether its head must be patched (sources 1 and 2 of
/// [`new_pad_record`]) and the move that makes it the new pad; `None` = the file has no such pad. `p` holds its own
/// solder-mask setting ([`own_pad`]); the pads of `orig` are compared by theirs: closed by hand and closed by the rule
/// is not the same.
pub(super) fn pad_source(
    p: &tr_model::Pad,
    recs: &[&[u8]],
    orig: &Board,
    map: &crate::pcbdoc::SourceMap,
) -> crate::Result<Option<(usize, bool, Option<Xf>)>> {
    let same = |q: &tr_model::Pad| {
        let mut a = own_pad(orig, q);
        a.id = p.id;
        a.position = p.position;
        a.name = p.name.clone();
        a.read_sides = p.read_sides; // compared below
        &a == p
    };
    let similar =
        |q: &tr_model::Pad| q.rotation == p.rotation && turned_pads::alike(&own_pad(orig, q), p);
    // a record whose own polygon connection cannot be read is no pattern: the new pad would get it
    let rec_of = |q: &tr_model::Pad| {
        let ix = map.recs.get(&tr_model::ObjectId::from(q.id).0)?.1;
        crate::own_connect::pad_can_be_copied(recs.get(ix)?).then_some(ix)
    };
    // the sides of the masks go with a copied pad: a record whose sides differ in another way is no source for it, or
    // the new pad would get or lose the paste or the opening of one side
    let sides = p.mask_sides();
    let sided = || (orig.pads().iter()).filter(|q| q.mask_sides() == sides);
    let exact = (sided().filter(|q| q.component.is_none() && same(q))).find_map(rec_of);
    let source = exact.map(|ix| (ix, false, None)).or_else(|| {
        let mut like = sided().filter(|q| similar(q));
        like.find_map(rec_of).map(|ix| (ix, true, None))
    });
    let source = source.or_else(|| {
        let (q, xf) = turned_pads::source(p, orig, |q| rec_of(q).is_some())?;
        rec_of(q).map(|ix| (ix, true, Some(xf)))
    });
    if source.is_none() && sides != Default::default() {
        return Err(no_source(p));
    }
    Ok(source)
}

/// The refusal of a copied pad whose sides no pad of the file has.
fn no_source(p: &tr_model::Pad) -> crate::Error {
    let mil = |v: tr_model::Coord| to_refeda(v) as f64 / 10_000.0;
    err(format!(
        "the copied pad {} at {:.1}, {:.1} mil has different masks on top and bottom, and this file has no \
         pad with the same ones to take them from: delete the copy, or copy the pad with its masks as they \
         are in the file",
        p.name,
        mil(p.position.x),
        mil(p.position.y)
    ))
}
