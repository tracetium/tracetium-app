//! PcbDoc / PcbLib writer: changed size, shape, hole, layer and rotation of a free pad of the file, patched into its
//! own record. A child module of `pcbwrite` (G23 split); it uses the writer's record helpers.
//!
//! Offsets as the reader takes them (`pcbdoc`): geometry block – layer @0, sizes i32 @21 to @44 (top, middle, bottom),
//! hole @45, shape codes @49 to @51, rotation f64 @52, plated @60, stack mode @62, V7 layer code @114. Per-layer block:
//! 29 inner sizes x @0 and y @116, their shape codes @232, hole type @262, "has rounded corners" @531, 32 shape codes
//! @532 (9 = rounded rectangle) and corner radii in percent @564, then at @628 `u32 entries | u32 15` and per entry
//! `u32 layer | u8 shape | i32 x | i32 y | u8 radius | u8`. What stands there for a rounded shape is what the reference
//! tool's footprint wizard writes, for any other shape what the tool itself saved for 754 pads with shifted copper
//! (table @532 all 1, radii 0, the entry's radius 50).

use super::*;
use tr_model::{Hole, HoleKind, Pad, PadShape, PadShapeKind, PadStack};

const SIZES: [usize; 3] = [21, 29, 37];
const HOLE: usize = 45;
const SHAPES: std::ops::Range<usize> = 49..52;
const ROTATION: usize = 52;
const PLATED: usize = 60;
const STACK_MODE: usize = 62;
const V7_LAYER: usize = 114;
/// Shortest geometry block the reader takes.
const GEOMETRY_MIN: usize = 62;
/// Layer byte of a through-hole pad.
const THROUGH_HOLE: u8 = 74;

// per-layer block
const INNER: usize = 29;
const INNER_Y: usize = 116;
const INNER_SHAPES: usize = 232;
const HOLE_TYPE: std::ops::Range<usize> = 262..275;
const ROUNDED: usize = 531;
const ALL_SHAPES: std::ops::Range<usize> = 532..564;
const RADII: std::ops::Range<usize> = 564..596;
const ENTRIES: usize = 628;
const ENTRY: usize = 15;
const FULL_BLOCK: usize = ENTRIES + 8 + ENTRY;
const ROUNDED_RECT: u8 = 9;
/// Radius the tool keeps in the entry of a shape without rounded corners.
const NO_RADIUS: u8 = 50;

/// Length of the geometry block the reference tool writes.
const GEOMETRY: usize = 202;
/// Bytes 61 to 201 of the geometry block of a new round through-hole pad with nothing set by hand, as the reference
/// tool saved it (26.10.1); empty here: the template id @126. The library id @142 is the one `masks::grow` writes, so
/// that all pads of a board name one library.
const NEW_PAD_TAIL: &str = concat!(
    "00000000000000a08601000400a0860100400d0300400d03000000000000000000000000000000000101000000000000",
    "00000000000f000301000000000000000000000000000000000000000000000000af9de7f96ff8dc4fb73478283d36dc",
    "a300000000ffffff7fffffff7f00011a0000000000000000000000010100000000000000000000000000000000",
);
/// Id of the pad template, the same for pads of one size, shape and hole.
const TEMPLATE_ID: usize = 126;
const PASTE_SWITCH: usize = 185;

/// The rest of the geometry block `g` of the new pad `p` on `layer`; `g` ends with the plating @60.
pub(super) fn finish_new_geometry(g: &mut Vec<u8>, layer: u8, p: &Pad) {
    debug_assert_eq!(g.len(), PLATED + 1);
    g.extend(crate::pcblib::hex(NEW_PAD_TAIL));
    let like = format!("{:?} {:?}", p.stack, p.hole);
    let id = |seed: u64| crate::pcblib::fnv64(like.as_bytes(), seed).to_le_bytes();
    let t = &mut g[TEMPLATE_ID..TEMPLATE_ID + 16];
    t[..8].copy_from_slice(&id(1));
    t[8..].copy_from_slice(&id(2));
    t[7] = (t[7] & 0x0f) | 0x40; // the form of the tool's own ids, as `fresh_guid`
    t[8] = (t[8] & 0x3f) | 0x80;
    if layer != THROUGH_HOLE {
        set_v7_new(g, V7_LAYER, layer);
        g[PASTE_SWITCH] = 3; // the paste value counts, as the tool writes it for every surface pad
    }
}

/// Gives a copy `g` of the short geometry block an older version wrote for a new pad the rest of the block.
pub(super) fn whole_geometry(g: &mut Vec<u8>, ix: usize) -> crate::Result<()> {
    if g.len() >= GEOMETRY {
        return Ok(());
    }
    // `masks::grow` works on a framed record: type and six blocks, the geometry is the fifth
    let mut r = vec![2u8];
    r.extend([0u8; 16]);
    let len = u32::try_from(g.len()).map_err(|_| err("pad geometry too long"))?;
    r.extend(len.to_le_bytes());
    let at = r.len();
    r.append(g);
    masks::grow(&mut r, ix)?;
    *g = r.split_off(at);
    Ok(())
}

/// One shape for every layer of the pad.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Shape {
    /// 1 round, 2 rectangle, 3 octagon; a rounded rectangle has 1.
    code: u8,
    /// Corner radius in percent of a rounded rectangle.
    radius: Option<u8>,
    x: i32,
    y: i32,
}

/// The kind of a hole: type @262, slot length @263 and rotation against the pad @267 of the per-layer block. A round
/// hole has zeros there; the reference tool itself takes the block away with the slot (measured).
#[derive(Debug, Clone, Copy, PartialEq)]
struct HoleType {
    code: u8,
    length: i32,
    rotation: f64,
    /// The shape for a record that has no per-layer block yet; `None` = the pad has no single shape.
    block: Option<Shape>,
}

/// The changed fields of a pad record; `None` = that field did not change.
#[derive(Debug, Clone, Default)]
pub(super) struct PadPatch {
    layer: Option<u8>,
    /// Diameter (0 = no hole) and plating.
    hole: Option<(i32, bool)>,
    hole_type: Option<HoleType>,
    shape: Option<Shape>,
    rotation: Option<f64>,
    /// A surface pad became a through-hole pad or the other way round: its paste follows the rules from then on, and
    /// this is the value the rules give.
    crossed: Option<i32>,
}

/// The shape a pad has on all its layers.
fn one_shape(p: &Pad) -> Option<&PadShape> {
    match &p.stack {
        PadStack::Smd { shape, .. } => Some(shape),
        PadStack::Through {
            top,
            mid,
            bottom,
            per_layer,
            ..
        } => (top == mid && top == bottom && per_layer.is_empty()).then_some(top),
    }
}

fn offset(s: &PadShape) -> Option<Point> {
    match s {
        PadShape::Simple { offset, .. } => Some(*offset),
        PadShape::Custom { .. } => None,
    }
}

/// The stored length of `v`, above zero.
fn length(p: &Pad, v: Coord) -> crate::Result<i32> {
    i32::try_from(to_refeda(v))
        .ok()
        .filter(|v| *v > 0)
        .ok_or_else(|| err(format!("pad {}: a size the file cannot hold", p.name)))
}

fn stored_shape(p: &Pad, s: &PadShape) -> crate::Result<Shape> {
    let PadShape::Simple {
        kind,
        size_x,
        size_y,
        ..
    } = s
    else {
        return Err(err(format!(
            "pad {}: a free shape cannot be saved by itself yet",
            p.name
        )));
    };
    let (code, radius) = match kind {
        PadShapeKind::Round => (1, None),
        PadShapeKind::Rect => (2, None),
        PadShapeKind::Octagon => (3, None),
        PadShapeKind::RoundedRect { radius_pct } => (1, Some((*radius_pct).min(100))),
        PadShapeKind::Chamfered { .. } => {
            return Err(err(format!(
                "pad {}: a shape with cut corners cannot be saved in this file",
                p.name
            )))
        }
    };
    Ok(Shape {
        code,
        radius,
        x: length(p, *size_x)?,
        y: length(p, *size_y)?,
    })
}

/// The hole of `x` as the record of `o` can take it.
fn stored_hole(o: &Pad, x: &Pad) -> crate::Result<(i32, bool)> {
    let no = |why: &str| err(format!("pad {}: {why}", x.name));
    match (&x.stack, &x.hole) {
        // the tool marks every surface pad as plated
        (PadStack::Smd { .. }, None) => Ok((0, true)),
        (PadStack::Smd { .. }, Some(_)) => Err(no("a surface pad cannot have a hole")),
        (PadStack::Through { .. }, None) => Err(no("a through-hole pad needs a hole")),
        (PadStack::Through { .. }, Some(h)) => {
            let like = o.hole.unwrap_or(Hole::round(h.diameter, h.plated));
            let same = Hole {
                diameter: h.diameter,
                plated: h.plated,
                kind: h.kind,
                ..like
            };
            if same != *h {
                return Err(no(
                    "a hole beside the middle of its pad cannot be saved yet",
                ));
            }
            Ok((length(x, h.diameter)?, h.plated))
        }
    }
}

/// The kind of hole of `x` for its record.
fn stored_hole_type(x: &Pad, h: &Hole) -> crate::Result<HoleType> {
    let (code, length, rotation) = match h.kind {
        HoleKind::Round => (0, 0, 0.0),
        HoleKind::Square => {
            return Err(err(format!(
                "pad {}: a square hole cannot be saved yet",
                x.name
            )))
        }
        HoleKind::Slot { length, .. } if length < h.diameter => {
            return Err(err(format!(
                "pad {}: the slot is shorter than it is wide",
                x.name
            )))
        }
        HoleKind::Slot {
            length: l,
            rotation,
        } => (2, length(x, l)?, rotation),
    };
    if !rotation.is_finite() {
        return Err(err(format!("pad {}: the angle of its slot", x.name)));
    }
    Ok(HoleType {
        code,
        length,
        rotation,
        block: one_shape(x).and_then(|s| stored_shape(x, s).ok()),
    })
}

/// What has to change in the record of `o` for the pad to be like `x`, `None` = nothing. Position, name, net and masks
/// are not looked at. `rule_paste` = the paste the rules give `x`.
fn change(
    o: &Pad,
    x: &Pad,
    copper: &HashMap<u8, u8>,
    rule_paste: impl FnOnce() -> crate::Result<i32>,
) -> crate::Result<Option<PadPatch>> {
    if (&o.stack, o.hole, o.rotation) == (&x.stack, x.hole, x.rotation) {
        return Ok(None);
    }
    let mut p = PadPatch {
        rotation: (o.rotation != x.rotation).then_some(x.rotation),
        ..PadPatch::default()
    };
    if o.hole != x.hole {
        p.hole = Some(stored_hole(o, x)?);
        let was = o.hole.map_or(HoleKind::Round, |h| h.kind);
        if let Some(h) = x.hole {
            let slot = matches!(h.kind, HoleKind::Slot { .. });
            if was != h.kind {
                p.hole_type = Some(stored_hole_type(x, &h)?);
            } else if slot {
                stored_hole_type(x, &h)?; // its width changed: is it still a slot?
            }
        }
    }
    if o.stack == x.stack {
        return Ok(Some(p));
    }
    let (Some(was), Some(now)) = (one_shape(o), one_shape(x)) else {
        return Err(err(format!(
            "pad {}: a pad with other shapes on other layers cannot be changed and saved yet",
            x.name
        )));
    };
    if was != now {
        if offset(was) != offset(now) {
            return Err(err(format!(
                "pad {}: moving the copper against the hole cannot be saved yet",
                x.name
            )));
        }
        p.shape = Some(stored_shape(x, now)?);
    }
    let layer_of = |p: &Pad| match p.stack {
        PadStack::Smd { layer, .. } => crate::pcbdoc::layer_id(layer, copper)
            .filter(|l| matches!(l, 1 | 32))
            .ok_or_else(|| {
                err(format!(
                    "pad {}: a surface pad must be on the top or bottom layer",
                    p.name
                ))
            }),
        PadStack::Through { .. } => Ok(THROUGH_HOLE),
    };
    if o.is_smd() != x.is_smd() {
        if o.mask_sides() != Default::default() {
            return Err(err(format!(
                "pad {}: its masks differ between top and bottom, so its layer cannot be changed and saved yet",
                x.name
            )));
        }
        p.crossed = Some(rule_paste()?);
        p.hole = Some(stored_hole(o, x)?);
        p.layer = Some(layer_of(x)?);
    } else if let (PadStack::Smd { layer: a, .. }, PadStack::Smd { layer: b, .. }) =
        (&o.stack, &x.stack)
    {
        if a != b {
            p.layer = Some(layer_of(x)?);
        }
    }
    Ok(Some(p))
}

/// The changed free pads of the file: `edited` against `expect`, the file's board with the moves and flips already
/// made. Records the changes in `props` and makes them in `expect`; comes before [`masks::plan_masks`].
pub(super) fn plan_pads(
    expect: &mut BoardBuilder,
    edited: &Board,
    map: &crate::pcbdoc::SourceMap,
    props: &mut HashMap<(Rec, usize), PropPatch>,
) -> crate::Result<()> {
    for x in edited.pads().iter().filter(|x| x.component.is_none()) {
        let Some(o) = expect.board().pad(x.id) else {
            continue; // an added pad
        };
        let paste = || masks::paste_by_rule(edited, x);
        let Some(patch) = change(o, x, &map.copper, paste)? else {
            continue;
        };
        let rec = map
            .recs
            .get(&tr_model::ObjectId::from(x.id).0)
            .copied()
            .ok_or_else(|| err("changed pad has no source record"))?;
        let crossed = patch.crossed.is_some();
        props.entry(rec).or_default().pad = Some(patch);
        if let Some(p) = expect.pad_mut(x.id) {
            (p.stack, p.hole, p.rotation) = (x.stack.clone(), x.hole, x.rotation);
            if crossed {
                p.paste_mask = tr_model::Expansion::FromRules;
                p.read_sides = Default::default();
            }
            // the rule of the new side may close an opening or give it back
            expect.retent_by_rule(x.id);
        }
    }
    Ok(())
}

/// Write the changed fields into the framed `Pads6` record `r`; `ix` = its index in the stream.
pub(super) fn patch(r: &mut Vec<u8>, ix: usize, p: &PadPatch) -> crate::Result<()> {
    let g = masks::pad_geometry(r)?;
    if g.len() < GEOMETRY_MIN {
        return Err(err("the record of this pad is too short to be changed"));
    }
    if let Some(a) = p.rotation {
        set_f64(g, ROTATION, a)?;
    }
    if let Some((d, plated)) = p.hole {
        set_i32(g, HOLE, d.into())?;
        g[PLATED] = u8::from(plated);
    }
    if let Some(l) = p.layer {
        masks::tenting_on_layer(g, l);
        g[0] = l;
        set_v7_new(g, V7_LAYER, l);
    }
    if let Some(rule) = p.crossed {
        masks::crossed(g, rule)?;
        if g[0] != THROUGH_HOLE {
            // no slot or square hole is left behind in a pad without a hole
            if let Some(b) = per_layer(r)?.get_mut(HOLE_TYPE) {
                b.fill(0);
            }
        }
    }
    if let Some(s) = p.shape {
        put_shape(r, ix, s, false)?;
    }
    match p.hole_type {
        Some(h) => put_hole_type(r, ix, h),
        None => Ok(()),
    }
}

fn put_hole_type(r: &mut Vec<u8>, ix: usize, h: HoleType) -> crate::Result<()> {
    if per_layer(r)?.is_empty() {
        if h.code == 0 {
            return Ok(());
        }
        let shape = h.block.ok_or_else(|| {
            err("a pad with other shapes on other layers cannot get this hole and be saved yet")
        })?;
        put_shape(r, ix, shape, true)?;
    }
    let b = per_layer(r)?
        .get_mut(HOLE_TYPE)
        .ok_or_else(|| err("the record of this pad is too short for this kind of hole"))?;
    b[0] = h.code;
    b[1..5].copy_from_slice(&h.length.to_le_bytes());
    b[5..].copy_from_slice(&h.rotation.to_le_bytes());
    Ok(())
}

/// The per-layer block of a framed pad record, empty when it has none.
fn per_layer(r: &mut [u8]) -> crate::Result<&mut [u8]> {
    let g = pad_geometry_offset(r)?;
    let at = g + u32_at(r, g - 4)?;
    let n = u32_at(r, at)?;
    (at + 4)
        .checked_add(n)
        .and_then(|end| r.get_mut(at + 4..end))
        .ok_or_else(|| err("pad record truncated"))
}

/// The entries at the end of a per-layer block, each without its layer; empty when the block ends before them.
fn entries(per: &mut [u8]) -> crate::Result<Vec<&mut [u8]>> {
    if per.len() < ENTRIES + 8 {
        return Ok(Vec::new());
    }
    let (n, size) = (u32_at(per, ENTRIES)?, u32_at(per, ENTRIES + 4)?);
    let list = per.get_mut(ENTRIES + 8..).unwrap_or_default();
    if n > list.len() / ENTRY || (n > 0 && size != ENTRY) {
        return Err(err("the shapes per layer of a pad cannot be read"));
    }
    Ok((list.chunks_exact_mut(ENTRY).take(n))
        .map(|e| &mut e[4..])
        .collect())
}

/// Whether a pad whose stack mode allows it has the same shape everywhere in its record: the tables and entries of the
/// per-layer block among themselves and against the outer shape. The editor shows the top, one inner and the bottom
/// layer: a difference it cannot show must not be written over.
fn same_everywhere(g: &[u8], per: &mut [u8]) -> crate::Result<bool> {
    let all_same = |b: &[u8], n: usize| b.chunks_exact(n).all(|c| c == &b[..n]);
    let mut same = all_same(&g[SIZES[0]..HOLE], 8) && all_same(&g[SHAPES], 1);
    if per.len() >= RADII.end {
        same &= all_same(&per[..4 * INNER], 4)
            && all_same(&per[INNER_Y..INNER_Y + 4 * INNER], 4)
            && per[..4] == g[SIZES[0]..SIZES[0] + 4]
            && per[INNER_Y..INNER_Y + 4] == g[SIZES[0] + 4..SIZES[0] + 8]
            && all_same(&per[INNER_SHAPES..INNER_SHAPES + INNER], 1)
            && per[INNER_SHAPES] == g[SHAPES.start]
            && all_same(&per[ALL_SHAPES], 1)
            && all_same(&per[RADII], 1);
        let rounded = per[ALL_SHAPES.start] == ROUNDED_RECT;
        let mut outer = vec![if rounded {
            ROUNDED_RECT
        } else {
            g[SHAPES.start]
        }];
        outer.extend_from_slice(&g[SIZES[0]..SIZES[1]]);
        // the radius of an entry without rounded corners has no meaning
        let n = outer.len();
        let radius = rounded.then_some(per[RADII.start]);
        same &= (entries(per)?.iter()).all(|e| e[..n] == outer && radius.is_none_or(|r| e[n] == r));
    }
    Ok(same)
}

/// Writes the shape `s` for every layer. A record without a per-layer block gets one for rounded corners, or when
/// `with_block` asks for it.
fn put_shape(r: &mut Vec<u8>, ix: usize, s: Shape, with_block: bool) -> crate::Result<()> {
    let geometry = masks::pad_geometry(r)?.to_vec();
    let per = per_layer(r)?;
    if geometry.get(STACK_MODE).is_some_and(|m| *m != 0) && !same_everywhere(&geometry, per)? {
        return Err(err(
            "a pad with other shapes on inner layers cannot be changed and saved yet",
        ));
    }
    if per.is_empty() && (with_block || s.radius.is_some()) {
        masks::grow(r, ix)?;
        let at = {
            let g = pad_geometry_offset(r)?;
            g + u32_at(r, g - 4)?
        };
        let mut block = vec![0u8; FULL_BLOCK];
        block[ENTRIES..ENTRIES + 12].copy_from_slice(&[
            1,
            0,
            0,
            0,
            ENTRY as u8,
            0,
            0,
            0,
            4,
            0,
            0x80,
            1,
        ]);
        let mut framed = (FULL_BLOCK as u32).to_le_bytes().to_vec();
        framed.extend(block);
        r.splice(at..at + 4, framed);
    }
    let g = masks::pad_geometry(r)?;
    for at in SIZES {
        set_i32(g, at, s.x.into())?;
        set_i32(g, at + 4, s.y.into())?;
    }
    g[SHAPES].fill(s.code);
    let per = per_layer(r)?;
    if per.is_empty() {
        return Ok(());
    }
    if per.len() < RADII.end {
        return Err(err(
            "the shapes per layer of this pad are too short to be changed",
        ));
    }
    for k in 0..INNER {
        set_i32(per, 4 * k, s.x.into())?;
        set_i32(per, INNER_Y + 4 * k, s.y.into())?;
    }
    per[INNER_SHAPES..INNER_SHAPES + INNER].fill(s.code);
    per[ROUNDED] = u8::from(s.radius.is_some());
    per[ALL_SHAPES].fill(s.radius.map_or(1, |_| ROUNDED_RECT));
    per[RADII].fill(s.radius.unwrap_or(0));
    for e in entries(per)? {
        e[0] = s.radius.map_or(s.code, |_| ROUNDED_RECT);
        set_i32(e, 1, s.x.into())?;
        set_i32(e, 5, s.y.into())?;
        e[9] = s.radius.unwrap_or(NO_RADIUS);
    }
    Ok(())
}

/// Gives the fresh record `r` of the pad `p` its rounded corners and its slot.
pub(super) fn finish_fresh(r: &mut Vec<u8>, p: &Pad) -> crate::Result<()> {
    let seed = usize::try_from(p.id.0).unwrap_or(0);
    let corners = |s: &PadShape| match s {
        PadShape::Simple { kind, .. } => matches!(kind, PadShapeKind::RoundedRect { .. }),
        PadShape::Custom { .. } => false,
    };
    let rounded = match &p.stack {
        PadStack::Smd { shape, .. } => corners(shape),
        PadStack::Through {
            top, mid, bottom, ..
        } => [top, mid, bottom].into_iter().any(corners),
    };
    if rounded {
        let s = one_shape(p).ok_or_else(|| {
            err("a new pad of this shape needs a pad of the same shape in the file")
        })?;
        put_shape(r, seed, stored_shape(p, s)?, false)?;
    }
    match p.hole.filter(|h| h.kind != HoleKind::Round) {
        Some(h) => put_hole_type(r, seed, stored_hole_type(p, &h)?),
        None => Ok(()),
    }
}

/// A record of the file for the new pad `p` that no pad of the file equals: that of a pad of the same kind which
/// differs in size, shape, hole or layer only, with these changed. `None` = the file has none.
pub(super) fn from_other_size(
    p: &Pad,
    recs: &[&[u8]],
    orig: &Board,
    map: &crate::pcbdoc::SourceMap,
) -> Option<Vec<u8>> {
    let like = |q: &&Pad| {
        q.is_smd() == p.is_smd()
            && q.rotation == p.rotation
            && orig.own_solder_mask(q) == p.solder_mask
            && q.paste_mask == p.paste_mask
            && q.mask_sides() == p.mask_sides()
            && q.clearance == p.clearance
            && (q.connect, q.connect_detail) == (p.connect, p.connect_detail)
            && q.layer_connects == p.layer_connects
            && !q.flags.keepout
    };
    orig.pads().iter().filter(like).find_map(|q| {
        let ix = map.recs.get(&tr_model::ObjectId::from(q.id).0)?.1;
        let rec = recs.get(ix)?;
        if !crate::own_connect::pad_can_be_copied(rec) {
            return None;
        }
        // the paste value is asked for only when a pad changes its kind, which `like` leaves out
        let changed = change(q, p, &map.copper, || Ok(0)).ok()??;
        let mut r = rec.to_vec();
        patch(&mut r, usize::try_from(p.id.0).ok()?, &changed).ok()?;
        Some(r)
    })
}
