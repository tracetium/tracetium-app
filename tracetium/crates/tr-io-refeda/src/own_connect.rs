//! Pour connection set on a pad or via itself (Q-438), in its `Pads6` geometry block or `Vias6` record. Measured in the
//! reference tool 26.10.1: the setting replaces the PolygonConnect rule for that land in polygons, on inner signal
//! layers too; an inner plane keeps following its rule.
//!
//! A record says how many items it has and how long one is; an item names its layer. Item layer 0 stands for every
//! layer of a simple pad or a via and for the middle of a Top-Middle-Bottom pad; a Full Stack pad does not use it.
//!
//! Conductors moved by hand (Edit Points) are kept in the `CustomReliefs` stream (`moved_conductors`). They are read
//! for simple pads and vias; the item of a single layer keeps the conductors of its other values and that is reported.
//! A copy and a flipped land have no points of their own, so their records say that nothing was moved.
use crate::moved_conductors::Points;
use crate::pcbdoc::Rec;
use std::collections::HashMap;
use tr_model::units::from_refeda;
use tr_model::{ConnectDetail, ConnectStyle, LayerConnect, LayerConnects};

/// Where a kind of record keeps the number of its items, and the length of one (u32) in front of the first.
struct Place {
    count: usize,
    size: usize,
}
/// In the pad geometry block (202 bytes without an item, 236 with one).
const PAD: Place = Place {
    count: 176,
    size: 202,
};
/// In the via record (321 bytes without an item, 351 with one).
const VIA: Place = Place {
    count: 300,
    size: 304,
};
/// Records up to these lengths have no items.
const PAD_PLAIN: usize = 202;
const VIA_PLAIN: usize = 321;
const ITEM: usize = 30;

// offsets in an item
const STYLE: usize = 5;
const GAP: usize = 6;
const WIDTH: usize = 10;
const RIGHT_ANGLE: usize = 14;
const CONDUCTORS: usize = 15;
/// Unknown; 200000 in items with moved conductors, else 0.
const MOVED_VALUE: usize = 19;
const AUTO: usize = 23;
const MIN_DISTANCE: usize = 24;
const MIN_DISTANCE_ON: usize = 28;
const MOVED: usize = 29;

/// Pad geometry byte: 0 simple, 1 Top-Middle-Bottom, 2 Full Stack.
const PAD_MODE: usize = 62;
const TOP: u32 = 1;
const BOTTOM: u32 = 32;

/// Longest gap, width or Min Distance taken from a file (1/10000 mil): 10 000 mil, more than any board needs. The pour
/// cannot compute with much more.
const MAX_LEN: i32 = 100_000_000;

/// An item: its layer number, the connection, and whether conductors were moved by hand.
type Item = (u32, LayerConnect, bool);

fn i32_at(b: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// The bytes of the record's items; `None` = the record does not hold what it announces.
fn item_range(r: &[u8], place: &Place, plain: usize) -> Option<std::ops::Range<usize>> {
    let count = match r.get(place.count) {
        Some(n) if r.len() > plain => usize::from(*n),
        // items announced in a record too short to hold them: damaged, never "no items"
        Some(n) if *n != 0 => return None,
        _ => 0,
    };
    let from = place.size + 4;
    if count == 0 {
        return Some(0..0);
    }
    let to = from + count * ITEM;
    (i32_at(r, place.size)? == ITEM as i32 && to <= r.len()).then_some(from..to)
}

fn items(r: &[u8], place: &Place, plain: usize) -> Option<Vec<Item>> {
    let bytes = r.get(item_range(r, place, plain)?)?;
    bytes.chunks_exact(ITEM).map(item).collect()
}

/// `None` = a value the reference tool does not store.
fn item(b: &[u8]) -> Option<Item> {
    let len = |at: usize| {
        let v = i32_at(b, at)?;
        (0..=MAX_LEN)
            .contains(&v)
            .then(|| from_refeda(i64::from(v)))
    };
    let (air_gap, conductor_width) = (len(GAP)?, len(WIDTH)?);
    let mut detail = ConnectDetail::default();
    let style = match b[STYLE] {
        0 => {
            detail.angle = Some(if b[RIGHT_ANGLE] == 0 { 45.0 } else { 90.0 });
            if b[AUTO] != 0 {
                let on = b[MIN_DISTANCE_ON] != 0;
                detail.auto = Some(if on { len(MIN_DISTANCE)? } else { 0 });
            }
            ConnectStyle::Relief {
                conductor_width,
                entries: Some(b[CONDUCTORS]).filter(|n| matches!(n, 2 | 4))?,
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
    let moved = b[MOVED] != 0 && matches!(style, ConnectStyle::Relief { .. });
    let layer = i32_at(b, 0)?.cast_unsigned();
    Some((layer, LayerConnect { style, detail }, moved))
}

pub(crate) fn not_moved(what: &str) -> String {
    format!("{what} with moved thermal relief conductors (drawn at their places before the move)")
}

fn report(what: &str, items: Option<&[Item]>, skipped: &mut Vec<String>) {
    match items {
        None => skipped.push(format!(
            "polygon connection set on a {what}: its values cannot be read (the rule is used)"
        )),
        Some(items) if items.iter().any(|i| i.2) => skipped.push(not_moved(what)),
        Some(_) => {}
    }
}

pub(crate) fn read_pad(
    p: &mut tr_model::Pad,
    geometry: &[u8],
    copper: &HashMap<u8, u8>,
    points: Option<Points>,
    skipped: &mut Vec<String>,
) {
    let mut found = items(geometry, &PAD, PAD_PLAIN);
    let mode = geometry.get(PAD_MODE).copied().unwrap_or(0);
    // what the pad's stack mode does not use stays out
    let used = |layer: u32| match mode {
        0 => layer == 0,
        1 => matches!(layer, 0 | TOP | BOTTOM),
        _ => (TOP..=BOTTOM).contains(&layer),
    };
    if let Some(v) = &mut found {
        v.retain(|i| used(i.0));
        if let ([item], 0) = (&mut v[..], mode) {
            p.conductor_points = take_points(item, points, crate::moved_conductors::sides(p));
        }
    }
    report("pad", found.as_deref(), skipped);
    let mut on = LayerConnects::default();
    for (layer, connect, _) in found.unwrap_or_default() {
        match layer {
            0 if mode == 0 => (p.connect, p.connect_detail) = (Some(connect.style), connect.detail),
            0 => on.mid = Some(connect),
            TOP => on.top = Some(connect),
            BOTTOM => on.bottom = Some(connect),
            n => {
                let index = u8::try_from(n).ok().and_then(|n| copper.get(&n));
                if let Some(index) = index {
                    on.inner.insert(*index, connect);
                }
            }
        }
    }
    p.layer_connects = on;
}

/// The points of an item with moved conductors that can be drawn; the item then has nothing left to report.
fn take_points(item: &mut Item, points: Option<Points>, sides: Option<u8>) -> Points {
    let sides = sides.unwrap_or(0);
    match points {
        // the reference tool skips a point on a side the land does not have
        Some(mut p) if item.2 && p.iter().any(|p| p.edge < sides) => {
            p.retain(|p| p.edge < sides);
            item.2 = false;
            p
        }
        _ => Points::new(),
    }
}

/// The connection of a via record; `Err` = it cannot be read.
fn via_connect(record: &[u8]) -> Result<Option<Item>, ()> {
    let items = items(record, &VIA, VIA_PLAIN).ok_or(())?;
    let every_layer = items.iter().find(|i| i.0 == 0).copied();
    // items of single layers only are not measured for vias
    if every_layer.is_none() && !items.is_empty() {
        return Err(());
    }
    Ok(every_layer)
}

pub(crate) fn read_via(
    v: &mut tr_model::Via,
    record: &[u8],
    points: Option<Points>,
    skipped: &mut Vec<String>,
) {
    let mut found = via_connect(record);
    if let Ok(Some(item)) = &mut found {
        v.conductor_points = take_points(item, points, Some(crate::moved_conductors::ROUND_SIDES));
    }
    let list = found.map(|i| i.into_iter().collect::<Vec<_>>());
    report("via", list.as_deref().ok(), skipped);
    if let Ok(Some((_, connect, _))) = found {
        (v.connect, v.connect_detail) = (Some(connect.style), connect.detail);
    }
}

/// The framed `Vias6` records a new via `v` may be a copy of: those with its own connection, so it neither gets nor
/// loses one. A connection that no via of the file has cannot be written.
pub(crate) fn vias_like<'a>(v: &tr_model::Via, recs: &[&'a [u8]]) -> crate::Result<Vec<&'a [u8]>> {
    let detail = v.connect_detail;
    let wanted = v.connect.map(|style| LayerConnect { style, detail });
    let like = |r: &&&[u8]| {
        let own = via_connect(r.get(5..).unwrap_or(&[]));
        own.is_ok_and(|i| i.map(|i| i.1) == wanted)
    };
    let like: Vec<&[u8]> = recs.iter().filter(like).copied().collect();
    if like.is_empty() && wanted.is_some() {
        return Err(crate::Error::Format(
            "a new via with its own polygon connection needs such a via in the file".into(),
        ));
    }
    Ok(like)
}

/// Whether a new pad may be a copy of this framed `Pads6` record: not when its connection cannot be read, the new pad
/// would silently get it.
pub(crate) fn pad_can_be_copied(record: &[u8]) -> bool {
    crate::pcbwrite::pad_geometry_offset(record)
        .ok()
        .and_then(|g| record.get(g..g + usize::try_from(i32_at(record, g - 4)?).ok()?))
        .is_some_and(|geometry| items(geometry, &PAD, PAD_PLAIN).is_some())
}

/// A pad or via record of a copied component keeps no conductors moved by hand (`g` = where its head starts). One whose
/// own connection cannot be read is refused, the copy would silently get it.
pub(crate) fn forget_moved_on_copy(rec: Rec, r: &mut [u8], g: usize) -> crate::Result<()> {
    let unreadable = |what: &str| {
        crate::Error::Format(format!(
            "a copied component has a {what} whose own polygon connection cannot be read"
        ))
    };
    match rec {
        Rec::Pads => {
            let geometry = crate::pcbwrite::masks::pad_geometry(r)?;
            items(geometry, &PAD, PAD_PLAIN).ok_or_else(|| unreadable("pad"))?;
            forget_moved_on_pad(geometry);
        }
        Rec::Vias => {
            let record = r.get_mut(g..).ok_or_else(|| unreadable("via"))?;
            via_connect(record).map_err(|_| unreadable("via"))?;
            forget_moved_on_via(record);
        }
        _ => {}
    }
    Ok(())
}

pub(crate) fn forget_moved_on_pad(geometry: &mut [u8]) {
    forget_moved(geometry, &PAD, PAD_PLAIN);
}

pub(crate) fn forget_moved_on_via(record: &mut [u8]) {
    forget_moved(record, &VIA, VIA_PLAIN);
}

/// In a pad or via record of the file itself; `head` = where its head (a pad's geometry block) starts.
pub(crate) fn forget_moved_in(rec: Rec, record: &mut [u8], head: usize) {
    let end = match rec {
        Rec::Pads => {
            i32_at(record, head - 4).and_then(|n| head.checked_add(usize::try_from(n).ok()?))
        }
        Rec::Vias => Some(record.len()),
        _ => None,
    };
    let Some(block) = end.and_then(|end| record.get_mut(head..end)) else {
        return;
    };
    if rec == Rec::Pads {
        forget_moved_on_pad(block);
    } else {
        forget_moved_on_via(block);
    }
}

fn forget_moved(r: &mut [u8], place: &Place, plain: usize) {
    let range = item_range(r, place, plain).unwrap_or(0..0);
    for b in r[range].chunks_exact_mut(ITEM) {
        if b[MOVED] != 0 {
            b[MOVED] = 0;
            b[MOVED_VALUE..MOVED_VALUE + 4].fill(0);
        }
    }
}

/// The items of a pad of a flipped component change their layers. One that would come to a plane layer cannot be
/// kept: planes have no such setting in the model.
pub(crate) fn flip_pad(
    geometry: &mut [u8],
    flipped: &dyn Fn(u8) -> crate::Result<u8>,
) -> crate::Result<()> {
    forget_moved_on_pad(geometry);
    let range = item_range(geometry, &PAD, PAD_PLAIN).unwrap_or(0..0);
    for b in geometry[range].chunks_exact_mut(ITEM) {
        let layer = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        let new = match layer {
            TOP => BOTTOM,
            BOTTOM => TOP,
            2..BOTTOM => match u32::from(flipped(layer as u8)?) {
                new @ 2..BOTTOM => new,
                _ => return Err(crate::Error::Format(
                    "a pad of a flipped component has its own polygon connection on an inner layer that has a plane on the other side – remove that connection or keep the component on its side".into(),
                )),
            },
            other => other,
        };
        b[..4].copy_from_slice(&new.to_le_bytes());
    }
    Ok(())
}
