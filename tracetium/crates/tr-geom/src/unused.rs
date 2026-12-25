//! Unused inner pad shapes (RefEDA pad option "remove unused pad shapes",
//! tr-model `PadStack::Through { remove_unused_inner: true }`): a plated
//! through pad keeps its land on an inner **signal** layer only where
//! same-net copper on that layer touches the land. Elsewhere only the plated
//! barrel (the drill) remains, and DRC, pour and outputs must see the barrel,
//! not the land (DESIGN.md §6.2).
//!
//! What connects a land (same as the LOUT output lane, so DRC and Gerber
//! agree): tracks, arcs, fills, copper regions, poured copper, lands of vias
//! on that layer – all with *equal* `Option<NetId>` (an unnetted pad is kept
//! only by unnetted copper). Other pads never keep a land, so stripping one
//! pad never changes whether another pad's land is used: the result is
//! order-independent and needs no fixed-point iteration. Touch = exact
//! edge-to-edge distance 0 ([`crate::conn::touch_on`]). Outer layers, plane
//! layers, SMD pads, pads without a plated hole and pads without the flag are
//! never stripped.
//!
//! Pours: usage is decided on the copper present in the geometry board (for a
//! stored board: the stored fills). A same-net pour over the pad connects it
//! (thermal spokes touch the land), so pouring with full lands first and
//! stripping afterwards gives the same used set; other-net pours keep the
//! clearance they took to the full land (UNVERIFIED against the reference
//! pour, which may re-pour after the removal).

use crate::board::{GeomBoard, Kind};
use crate::conn::touch_on;
use crate::index::{LayerId, ObjId};
use crate::model::pad_obj;
use crate::shape::BBox;
use tr_model::{Board, CopperKind, Pad, PadStack};

/// Bit mask of the layers on which `p` may lose its land: inner signal
/// layers of a plated through pad flagged `remove_unused_inner` (0 if none).
pub fn removable_layers(b: &Board, p: &Pad) -> u64 {
    let n = b.copper_count();
    let flagged = matches!(
        p.stack,
        PadStack::Through {
            remove_unused_inner: true,
            ..
        }
    );
    let plated = p.hole.as_ref().is_some_and(|h| h.plated && h.diameter > 0);
    if !flagged || !plated || n < 3 {
        return 0;
    }
    let st = b.stackup();
    (1..n - 1)
        .filter(|&l| st.copper_kind(l) != Some(CopperKind::Plane))
        .fold(0, |m, l| m | 1 << l)
}

/// Same-net copper other than pads touches the copper of `id` on `layer`.
pub fn land_used(g: &GeomBoard, id: ObjId, layer: LayerId) -> bool {
    let Some(o) = g.get(id) else { return false };
    let Some(part) = o.part_on(layer) else {
        return false;
    };
    if part.npth {
        return false;
    }
    g.index.query_box(layer, part.core.bbox()).any(|other| {
        other != id
            && g.get(other)
                .is_some_and(|x| x.kind != Kind::Pad && x.net == o.net)
            && touch_on(g, layer, id, other)
    })
}

/// Bit mask of the removable layers of `p` whose land is unused in `g`
/// (`g` must hold the pad with its full lands).
fn unused_mask(g: &GeomBoard, p: &Pad, removable: u64) -> u64 {
    let mut m = 0;
    let mut r = removable;
    while r != 0 {
        let l = r.trailing_zeros() as LayerId;
        r &= r - 1;
        if g.get(p.id.0).is_some_and(|o| o.part_on(l).is_some()) && !land_used(g, p.id.0, l) {
            m |= 1 << l;
        }
    }
    m
}

/// Every unused land `(pad id, layer)`, sorted. `g` must hold full lands
/// (e.g. straight from [`crate::model::from_model`]).
pub fn unused_lands(g: &GeomBoard, b: &Board) -> Vec<(ObjId, LayerId)> {
    let mut out = Vec::new();
    for p in b.pads().iter() {
        let r = removable_layers(b, p);
        if r == 0 {
            continue;
        }
        let mut m = unused_mask(g, p, r);
        while m != 0 {
            out.push((p.id.0, m.trailing_zeros() as LayerId));
            m &= m - 1;
        }
    }
    out.sort_unstable();
    out
}

/// Re-decide the lands of the flagged pads whose (full) bbox meets one of
/// `changed` – or of all flagged pads when `changed` is `None` – and replace
/// unused lands by the barrel in `g`. Call after [`crate::model::sync`] with
/// the bboxes it returned (and the changed tiles of re-poured fills).
/// Returns the bboxes of pads whose geometry changed (for re-pour / DRC).
pub fn refresh_unused(g: &mut GeomBoard, b: &Board, changed: Option<&[BBox]>) -> Vec<BBox> {
    let n = b.copper_count();
    let planes = crate::plane::plane_mask(b);
    let mut out = Vec::new();
    for p in b.pads().iter() {
        let r = removable_layers(b, p);
        if r == 0 {
            continue;
        }
        let pb = BBox::from(p.bbox());
        if let Some(ch) = changed {
            if !ch.iter().any(|c| c.intersects(&pb)) {
                continue;
            }
        }
        let Some(full) = pad_obj(p, n, planes) else {
            continue;
        };
        let before = g.get(p.id.0).map_or(0, |o| stripped_mask(o, &full, n));
        g.upsert(full);
        let m = unused_mask(g, p, r);
        if m != 0 {
            if let Some(s) = pad_obj(p, n, m | planes) {
                g.upsert(s);
            }
        }
        // report only real changes of the stripped set
        if before != m {
            out.push(pb);
        }
    }
    out
}

/// Layers on which `cur` has a different part than `full` (= stripped).
fn stripped_mask(cur: &crate::board::Obj, full: &crate::board::Obj, n: u8) -> u64 {
    let mut m = 0;
    for l in 0..n {
        if let (Some(a), Some(b)) = (cur.part_on(l), full.part_on(l)) {
            if a.shape != b.shape || a.npth != b.npth {
                m |= 1 << l;
            }
        }
    }
    m
}

/// [`crate::model::from_model`] with unused inner pad shapes removed.
pub fn from_model_resolved(b: &Board) -> GeomBoard {
    let mut g = crate::model::from_model(b);
    // decide on the full board first (pads never keep lands), then strip
    let lands = unused_lands(&g, b);
    let n = b.copper_count();
    let planes = crate::plane::plane_mask(b);
    let mut i = 0;
    while i < lands.len() {
        let id = lands[i].0;
        let mut m = 0u64;
        while i < lands.len() && lands[i].0 == id {
            m |= 1 << lands[i].1;
            i += 1;
        }
        if let Some(p) = b.pad(tr_model::PadId(id)) {
            if let Some(s) = pad_obj(p, n, m | planes) {
                g.upsert(s);
            }
        }
    }
    g
}

/// [`from_model_resolved`] without the named regions: the copper that is made. The rule check takes them as copper,
/// but they are on no output (Q-520), so they carry no current.
pub fn made_copper(b: &Board) -> GeomBoard {
    let mut g = from_model_resolved(b);
    let named = |r: &&tr_model::Region| r.kind == tr_model::RegionKind::Named;
    for r in b.regions().iter().filter(named) {
        g.remove(r.id.0);
    }
    g
}

/// Unused inner pad shapes of a model board as `(pad, copper index)`, sorted
/// – the presence query for outputs (Gerber / ODB++ / IPC-2581 / 3D) so they
/// draw exactly what [`crate::stored::check_stored`] checks.
pub fn unused_inner_pads(b: &Board) -> Vec<(tr_model::PadId, u8)> {
    let g = crate::model::from_model(b);
    unused_lands(&g, b)
        .into_iter()
        .map(|(id, l)| (tr_model::PadId(id), l))
        .collect()
}
