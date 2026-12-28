//! tr-model board → per-file layer images (the primitive lists the Gerber writer serialises).

use std::borrow::Cow;
use std::collections::HashSet;

use tr_model::{
    Board, ComponentId, Contour, Coord, Hole, HoleKind, Layer, NetId, Pad, PadShape, RegionKind,
    Shape, Side,
};

use crate::cutin::cut_in;
use crate::expansion::{pad_opening, Mask};
use crate::geom::{nm, pt, Nm, Pt};
use crate::gerber::{ApFunc, ApShape, ApertureTable, LayerImage, Prim, RVert};
use crate::pads::{pad_geom, shrink_outline, PadAp, ARC_TOL};

/// One output layer (one Gerber file).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum OutLayer {
    /// Copper, tr-model stack index (0 = top).
    Copper(u8),
    Mask(Side),
    Paste(Side),
    Silk(Side),
    /// Board outline + cut-outs.
    Profile,
    /// Drill drawing with symbols + legend (output-only, `%TF.FileFunction,Drawing*%`, the reference's
    /// "Drill Drawing" layer).
    DrillMap,
    /// Drill guide: a cross per hit (output-only, `%TF.FileFunction,Drillmap*%`, the reference's "Drill Guide").
    DrillGuide,
    /// Mechanical layer n (1-based, tr-model `Layer::Mechanical`): its free tracks, arcs, fills, regions and texts,
    /// `%TF.FileFunction,Other,<layer name>*%` (spaces → '_') like the reference's Gerber X2 output (main R20261103T0608,
    /// a local reference test).
    Mechanical(u16),
}

/// X2 `.FileFunction` field for a mechanical layer: its stack name (else "Mechanical_<n>"), characters the attribute
/// syntax reserves (`,` `*` `%`) and spaces as '_'.
pub fn mechanical_function_name(board: &Board, n: u16) -> String {
    let name = board
        .stackup()
        .mechanical
        .iter()
        .find(|(k, _)| *k == n)
        .map(|(_, s)| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("Mechanical {n}"));
    name.chars()
        .map(|c| {
            if c == ' ' || c == ',' || c == '*' || c == '%' {
                '_'
            } else {
                c
            }
        })
        .collect()
}

/// Profile stroke width (0.1 mm; the spec only asks for a thin line).
pub const PROFILE_WIDTH: Nm = 100_000;

pub fn side_text(s: Side) -> &'static str {
    match s {
        Side::Top => "Top",
        Side::Bottom => "Bot",
    }
}

fn outer_index(board: &Board, s: Side) -> u8 {
    match s {
        Side::Top => 0,
        Side::Bottom => board.copper_count().saturating_sub(1),
    }
}

/// Model contour → region vertices (exact arcs).
pub fn contour_rverts(c: &Contour) -> Vec<RVert> {
    let mut v: Vec<RVert> = c
        .vertices
        .iter()
        .map(|v| RVert {
            p: pt(v.p),
            arc: v.arc.map(|a| (pt(a.center), a.ccw)),
        })
        .collect();
    // Drop zero-length straight edges created by rounding.
    let n = v.len();
    if n > 2 {
        let keep: Vec<bool> = (0..n)
            .map(|i| v[i].arc.is_some() || v[i].p != v[(i + 1) % n].p)
            .collect();
        let mut k = keep.iter();
        v.retain(|_| *k.next().unwrap());
    }
    v
}

/// Shape (outer + holes) → one region contour: exact arcs without holes, cut-ins with holes (arcs flattened at
/// [`ARC_TOL`] first – the cut-in bridging works on straight edges).
pub fn shape_region(s: &Shape) -> Vec<RVert> {
    if s.holes.is_empty() {
        return contour_rverts(&s.outer);
    }
    let flat = |c: &Contour| -> Vec<Pt> {
        let mut v: Vec<Pt> = c.flatten(ARC_TOL).into_iter().map(pt).collect();
        v.dedup();
        if v.len() > 1 && v.first() == v.last() {
            v.pop();
        }
        v
    };
    let holes: Vec<Vec<Pt>> = s.holes.iter().map(flat).collect();
    cut_in(&flat(&s.outer), &holes)
        .into_iter()
        .map(RVert::line)
        .collect()
}

/// A model region / fill as valid Gerber region(s) ([`crate::regions::region_contours`]); empty and repaired
/// shapes are counted in `skipped`.
pub fn push_valid_region(img: &mut LayerImage, s: &Shape, net: Option<NetId>) {
    let (pieces, fix) = crate::regions::region_contours(s);
    if let Some(what) = fix.report() {
        *img.skipped.entry(what).or_default() += 1;
    }
    let start = img.prims.len();
    let many = pieces.len() > 1;
    for pts in pieces {
        img.prims.push(Prim::Region {
            pts,
            net,
            pad: None,
        });
    }
    // a net-less region repaired into several pieces (e.g. a traced logo pixel group touching itself at a corner) is
    // ONE surface in RefEDA's ODB++ export – its pieces are the islands (a reference board top overlay: a 26-vertex
    // figure-eight region = one surface with 2 islands); ODB++ reads the run like a text run
    if many && net.is_none() {
        img.text_runs.push((start, img.prims.len()));
    }
}

/// Gerber only: the copper pad of an unplated hole that swallows it ([`npth_without_copper`]) is flashed on its copper
/// layers anyway – RefEDA's released Gerber X2 copper files flash every such pad (corpus R20261104T1510: the 12
/// mounting-hole pads of one board on every copper layer, `ComponentPad` aperture of the pad size). ODB++ adds them
/// itself (`npth_flashes`), so the shared layer image leaves them out.
pub fn flash_npth_pads(img: &mut LayerImage, board: &tr_model::Board, layer: OutLayer) {
    let OutLayer::Copper(i) = layer else {
        return;
    };
    let n = board.copper_count();
    let unused = crate::unused::removed_on_layer(board, i);
    for p in board.pads().iter() {
        let Some(shape) = p.shape_on(i, n) else {
            continue;
        };
        if unused.contains(&p.id) || !npth_without_copper(p, shape) {
            continue;
        }
        let g = pad_geom(shape, p.rotation, 0);
        if g.ap.is_empty() {
            continue;
        }
        let ap = img.apertures.get_pad(g.ap, ApFunc::ComponentPad);
        img.prims.push(Prim::Flash {
            ap,
            at: pt(p.position) + g.offset,
            net: p.net,
            pad: p.component.map(|_| p.id),
        });
    }
}

/// centre, width, height and net of a fill flashed by [`flash_mask_paste_fills`].
type FillFlash = (Pt, Nm, Nm, Option<NetId>);

/// Gerber only: fills at 0 / 90 / 180 / 270° on a paste, solder-mask or COPPER layer become one rectangle flash at
/// the fill's centre instead of a region – RefEDA's own released Gerber X2 files flash them (corpus R20261104T1510:
/// 14 paste windows + 1 mask fill on two boards; R20261104T1709: all 6 + 46 copper fills of the same two boards,
/// outer and inner layers, each a `%ADD..R,<w>X<h>*%` D03 at the centre, no G36). On copper the aperture is
/// `.AperFunction,Conductor` (a fill with a net) or `NonConductor` (a fill without a net, e.g. inside a footprint),
/// and the flash keeps the fill's net. Other layers and arbitrary angles keep the region. ODB++ does the same itself
/// (its `fill_of`).
pub fn flash_mask_paste_fills(img: &mut LayerImage, board: &tr_model::Board, layer: OutLayer) {
    let (ml, copper) = match layer {
        OutLayer::Mask(s) => (Layer::SolderMask(s), false),
        OutLayer::Paste(s) => (Layer::Paste(s), false),
        OutLayer::Copper(i) => (Layer::Copper(i), true),
        _ => return,
    };
    let mut want: Vec<(Vec<RVert>, FillFlash)> = Vec::new();
    for fl in board
        .fills()
        .iter()
        .filter(|f| f.layer == ml && !f.flags.keepout)
    {
        let r = fl.rotation.rem_euclid(360.0);
        let q = (r / 90.0).round();
        if (r - q * 90.0).abs() > 1e-6 {
            continue;
        }
        let (a, b) = (pt(fl.corner1), pt(fl.corner2));
        let (mut w, mut h) = ((a.x - b.x).abs(), (a.y - b.y).abs());
        if w == 0 || h == 0 {
            continue;
        }
        if q as i64 % 2 == 1 {
            std::mem::swap(&mut w, &mut h);
        }
        let (pieces, _) = crate::regions::region_contours(&Shape::new(fl.contour()));
        if pieces.len() != 1 {
            continue;
        }
        let c = pt(tr_model::Rect::new(fl.corner1, fl.corner2).center());
        want.push((pieces.into_iter().next().unwrap(), (c, w, h, fl.net)));
    }
    if want.is_empty() {
        return;
    }
    for i in 0..img.prims.len() {
        let hit = match &img.prims[i] {
            Prim::Region { pts, .. } => want
                .iter()
                .position(|(r, _)| r == pts)
                .map(|k| want.swap_remove(k).1),
            _ => None,
        };
        if let Some((at, w, h, net)) = hit {
            let f = match (copper, net) {
                (false, _) => ApFunc::None,
                (true, Some(_)) => ApFunc::Conductor,
                (true, None) => ApFunc::NonConductor,
            };
            let ap = img.apertures.get(ApShape::Rect(w, h), f);
            img.prims[i] = Prim::Flash {
                ap,
                at,
                net: if copper { net } else { None },
                pad: None,
            };
        }
    }
}

/// Gerber only: copper surfaces written like RefEDA's released Gerber X2 copper files. Per net, RefEDA writes the
/// UNION of the net's poured polygons and its free copper regions (R20261105T0508, two corpus boards: a free region
/// inside a same-net pour is not written, an overlapping one grows the pour island, overlapping same-net regions
/// become one region – the same per-net surface the ODB++ export writes); each connected piece as a dark region
/// (outer contour only), followed by one clear (`%LPC*%`) block with its holes, all before the tracks / pads / vias
/// (corpus R20261104T1709 c2). Pieces inside another piece's hole come in a later dark / clear block (nesting
/// level). A hole whose box still touches copper written dark before its clear block would erase it, so its piece
/// keeps the cut-in form (same copper, conservative box test). The shared layer image (ODB++ / IPC-2581) is not
/// changed; negative images and images that already switch polarity are left alone. Arcs of the merged contours are
/// flattened at [`crate::pads::ARC_TOL`] (like the ODB++ surfaces).
pub fn split_pour_holes(img: &mut LayerImage, board: &tr_model::Board, layer: OutLayer) {
    let OutLayer::Copper(i) = layer else {
        return;
    };
    if img.negative || img.prims.iter().any(|p| matches!(p, Prim::Polarity { .. })) {
        return;
    }
    let skip: std::collections::HashSet<tr_model::RegionId> =
        custom_pad_regions(board, i).into_values().collect();
    let ps = crate::odbpp::PourSurfaces::of_layer_excluding(board, i, &skip);
    if ps.shapes.is_empty() {
        return;
    }
    // drop every image region that is part of a net surface (exact vertices, like the ODB++ writer)
    let mut rest: Vec<Prim> = Vec::with_capacity(img.prims.len());
    let mut removed = 0usize;
    // old prim index → index in `rest` (text runs are lines, never removed here, so they stay contiguous)
    let mut new_ix: Vec<Option<usize>> = Vec::with_capacity(img.prims.len());
    for p in std::mem::take(&mut img.prims) {
        if let Prim::Region { pts, .. } = &p {
            if let Some(f) = pts.first() {
                if ps
                    .by_region
                    .get(&(f.p, pts.len()))
                    .is_some_and(|v| v.iter().any(|(r, _)| r == pts))
                {
                    removed += 1;
                    new_ix.push(None);
                    continue;
                }
            }
        }
        new_ix.push(Some(rest.len()));
        rest.push(p);
    }
    if removed == 0 {
        img.prims = rest;
        return;
    }
    let remap_runs = |runs: &mut Vec<(usize, usize)>, offset: usize| {
        let old = std::mem::take(runs);
        for (a, b) in old {
            if let (Some(Some(na)), Some(Some(nb))) = (new_ix.get(a), new_ix.get(b - 1)) {
                if nb + 1 - na == b - a {
                    runs.push((na + offset, nb + 1 + offset));
                }
            }
        }
    };
    type B = (Nm, Nm, Nm, Nm);
    let bbox = |r: &[RVert]| -> B {
        r.iter().fold((Nm::MAX, Nm::MAX, Nm::MIN, Nm::MIN), |b, v| {
            (
                b.0.min(v.p.x),
                b.1.min(v.p.y),
                b.2.max(v.p.x),
                b.3.max(v.p.y),
            )
        })
    };
    let inside = |a: &B, h: &B| h.0 <= a.0 && h.1 <= a.1 && h.2 >= a.2 && h.3 >= a.3;
    let touch = |a: &B, h: &B| a.0 <= h.2 && h.0 <= a.2 && a.1 <= h.3 && h.1 <= a.3;
    // pieces without holes cannot erase anything: written after every clear block (like the free regions before);
    // only holed pieces go through the nesting levels below
    let (found, plain): (Vec<_>, Vec<_>) = ps.shapes.iter().partition(|f| !f.3.is_empty());
    let boxes: Vec<B> = found.iter().map(|f| bbox(&f.2)).collect();
    let hole_boxes: Vec<Vec<B>> = found
        .iter()
        .map(|f| f.3.iter().map(|h| bbox(h)).collect())
        .collect();
    let mut level = vec![0usize; found.len()];
    for _ in 0..8 {
        let mut changed = false;
        for q in 0..found.len() {
            for p in 0..found.len() {
                if p != q
                    && level[q] <= level[p]
                    && hole_boxes[p].iter().any(|h| inside(&boxes[q], h))
                {
                    level[q] = level[p] + 1;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let mut order: Vec<usize> = (0..found.len()).collect();
    order.sort_by_key(|&n| (level[n], found[n].0));
    // (piece index, box) of the pieces written dark so far
    let mut dark_boxes: Vec<(usize, B)> = Vec::new();
    let mut out: Vec<Prim> = Vec::with_capacity(rest.len() + found.len() * 4);
    let mut g = 0;
    while g < order.len() {
        let key = (level[order[g]], found[order[g]].0);
        let end = g + order[g..]
            .iter()
            .take_while(|&&n| (level[n], found[n].0) == key)
            .count();
        let group = &order[g..end];
        let mut clear: Vec<Prim> = Vec::new();
        for &n in group {
            let (_, net, outer, holes) = &found[n];
            let hb_index =
                |n: usize, hb: &B| hole_boxes[n].iter().position(|x| x == hb).unwrap_or(0);
            let safe = hole_boxes[n].iter().all(|hb| {
                // a piece of the same surface is disjoint copper: at risk only when it lies inside the hole (box
                // inside the hole's box); a piece of another surface whose box touches the hole's box is tested
                // exactly (overlapping copper of two nets – a design error – must still come out right)
                let hit = |pm: usize, b: &B| {
                    if found[pm].0 == found[n].0 {
                        inside(b, hb)
                    } else {
                        touch(b, hb) && rings_overlap(&found[pm].2, &found[n].3[hb_index(n, hb)])
                    }
                };
                !dark_boxes.iter().any(|(pm, b)| hit(*pm, b))
                    && !group.iter().any(|&m| m != n && hit(m, &boxes[m]))
            });
            if safe || holes.is_empty() {
                out.push(Prim::Region {
                    pts: outer.clone(),
                    net: Some(*net),
                    pad: None,
                });
                for h in holes {
                    clear.push(Prim::Region {
                        pts: h.clone(),
                        net: Some(*net),
                        pad: None,
                    });
                }
            } else {
                let o: Vec<Pt> = outer.iter().map(|v| v.p).collect();
                let hs: Vec<Vec<Pt>> = holes
                    .iter()
                    .map(|h| h.iter().map(|v| v.p).collect())
                    .collect();
                out.push(Prim::Region {
                    pts: cut_in(&o, &hs).into_iter().map(RVert::line).collect(),
                    net: Some(*net),
                    pad: None,
                });
            }
        }
        if !clear.is_empty() {
            out.push(Prim::Polarity { dark: false });
            out.append(&mut clear);
            out.push(Prim::Polarity { dark: true });
        }
        dark_boxes.extend(group.iter().map(|&n| (n, boxes[n])));
        g = end;
    }
    for (_, net, outer, _) in plain {
        out.push(Prim::Region {
            pts: outer.clone(),
            net: Some(*net),
            pad: None,
        });
    }
    remap_runs(&mut img.text_runs, out.len());
    out.append(&mut rest);
    img.prims = out;
}

/// Do two closed straight-edged rings share area or touch (an edge crossing, or one ring's vertex inside the other)?
fn rings_overlap(a: &[RVert], b: &[RVert]) -> bool {
    let inside = |p: Pt, r: &[RVert]| {
        let mut c = false;
        for i in 0..r.len() {
            let (u, v) = (r[i].p, r[(i + 1) % r.len()].p);
            if (u.y > p.y) != (v.y > p.y) {
                let x = u.x as f64 + (p.y - u.y) as f64 * (v.x - u.x) as f64 / (v.y - u.y) as f64;
                if (p.x as f64) < x {
                    c = !c;
                }
            }
        }
        c
    };
    let cross = |o: Pt, a: Pt, b: Pt| -> i128 {
        (a.x - o.x) as i128 * (b.y - o.y) as i128 - (a.y - o.y) as i128 * (b.x - o.x) as i128
    };
    let seg = |p1: Pt, p2: Pt, q1: Pt, q2: Pt| {
        let (d1, d2) = (cross(q1, q2, p1), cross(q1, q2, p2));
        let (d3, d4) = (cross(p1, p2, q1), cross(p1, p2, q2));
        ((d1 > 0 && d2 < 0) || (d1 < 0 && d2 > 0)) && ((d3 > 0 && d4 < 0) || (d3 < 0 && d4 > 0))
    };
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if inside(a[0].p, b) || inside(b[0].p, a) {
        return true;
    }
    let (na, nb) = (a.len(), b.len());
    (0..na).any(|i| {
        let (p1, p2) = (a[i].p, a[(i + 1) % na].p);
        let (lx, hx) = (p1.x.min(p2.x), p1.x.max(p2.x));
        let (ly, hy) = (p1.y.min(p2.y), p1.y.max(p2.y));
        (0..nb).any(|j| {
            let (q1, q2) = (b[j].p, b[(j + 1) % nb].p);
            q1.x.max(q2.x) >= lx
                && q1.x.min(q2.x) <= hx
                && q1.y.max(q2.y) >= ly
                && q1.y.min(q2.y) <= hy
                && seg(p1, p2, q1, q2)
        })
    })
}

pub fn push_contour_strokes(img: &mut LayerImage, ap: u32, c: &Contour) {
    push_rvert_strokes(img, ap, &contour_rverts(c));
}

/// Stroke the validated board profile ([`crate::regions::board_profile`]: outline + cut-outs as drawn when valid,
/// else the rebuilt profile) and count its report entries in `skipped` – the profile layer, the drill map and the
/// PDF show the same edge as the IPC-2581 / ODB++ profile.
pub fn push_profile_strokes(img: &mut LayerImage, ap: u32, board: &tr_model::Board) {
    let prof = crate::regions::board_profile(board);
    push_rvert_strokes(img, ap, &prof.outer);
    for c in &prof.cutouts {
        push_rvert_strokes(img, ap, c);
    }
    for what in prof.report {
        *img.skipped.entry(what).or_default() += 1;
    }
}

/// Stroke a closed vertex contour (exact arcs) with aperture `ap`.
pub fn push_rvert_strokes(img: &mut LayerImage, ap: u32, v: &[RVert]) {
    let n = v.len();
    for i in 0..n {
        let (a, b) = (v[i].p, v[(i + 1) % n].p);
        match v[i].arc {
            None => {
                if a != b {
                    img.prims.push(Prim::Line {
                        ap,
                        a,
                        b,
                        net: None,
                    })
                }
            }
            Some((center, ccw)) => push_arc(&mut img.prims, ap, a, b, center, ccw, None),
        }
    }
}

/// Arc stroke; a full circle (start == end) is split into two halves for reader portability.
fn push_arc(
    prims: &mut Vec<Prim>,
    ap: u32,
    start: Pt,
    end: Pt,
    center: Pt,
    ccw: bool,
    net: Option<NetId>,
) {
    if start == end {
        let opp = Pt::new(2 * center.x - start.x, 2 * center.y - start.y);
        for (s, e) in [(start, opp), (opp, start)] {
            prims.push(Prim::Arc {
                ap,
                start: s,
                end: e,
                center,
                ccw,
                net,
            });
        }
    } else {
        prims.push(Prim::Arc {
            ap,
            start,
            end,
            center,
            ccw,
            net,
        });
    }
}

/// The layer image splits a full circle into two half arcs ([`push_arc`]); the Gerber and ODB++ writers write a full
/// circle as ONE arc with start = end, like RefEDA (oracle refout: ODB++ overlay / solder-mask arc counts half of ours on
/// all three boards; Gerber X2 of a reference board Mechanical 1 / 13 – RefEDA lane result A20261107T0422 – one G03 per circle). Two
/// consecutive complementary halves (same aperture, centre, direction, net) merge.
pub fn merge_full_circles(prims: &[Prim]) -> std::borrow::Cow<'_, [Prim]> {
    let half_pair = |a: &Prim, b: &Prim| match (a, b) {
        (
            Prim::Arc {
                ap,
                start,
                end,
                center,
                ccw,
                net,
            },
            Prim::Arc {
                ap: ap2,
                start: s2,
                end: e2,
                center: c2,
                ccw: w2,
                net: n2,
            },
        ) => {
            ap == ap2
                && center == c2
                && ccw == w2
                && net == n2
                && start != end
                && end == s2
                && e2 == start
                && start.x + end.x == 2 * center.x
                && start.y + end.y == 2 * center.y
        }
        _ => false,
    };
    if !prims.windows(2).any(|w| half_pair(&w[0], &w[1])) {
        return std::borrow::Cow::Borrowed(prims);
    }
    let mut out = Vec::with_capacity(prims.len());
    let mut i = 0;
    while i < prims.len() {
        if i + 1 < prims.len() && half_pair(&prims[i], &prims[i + 1]) {
            if let Prim::Arc {
                ap,
                start,
                center,
                ccw,
                net,
                ..
            } = &prims[i]
            {
                out.push(Prim::Arc {
                    ap: *ap,
                    start: *start,
                    end: *start,
                    center: *center,
                    ccw: *ccw,
                    net: *net,
                });
            }
            i += 2;
        } else {
            out.push(prims[i].clone());
            i += 1;
        }
    }
    std::borrow::Cow::Owned(out)
}

/// Is `pad` an unplated hole whose copper would be swallowed by the hole (mounting hole)? Then no copper flash.
pub(crate) fn npth_without_copper(pad: &Pad, shape: &PadShape) -> bool {
    match pad.hole {
        Some(Hole {
            plated: false,
            diameter,
            ..
        }) => {
            let (hx, hy, _) = shape.half_extent();
            2 * hx.min(hy) <= diameter
        }
        _ => false,
    }
}

/// Build the image of one output layer.
/// Custom pad shapes on copper layer `i` that the Gerber writer flashes as one outline macro at the pad position
/// (RefEDA `CUSTOMSHAPE<n>`, refout R20261106T2109): pad → its linked copper region (`Region::pad`), only when the
/// pad has exactly one such region with a valid outer contour and the pad has a shape on the layer.
pub(crate) fn custom_pad_regions(
    board: &Board,
    i: u8,
) -> std::collections::HashMap<tr_model::PadId, tr_model::RegionId> {
    let n = board.copper_count();
    let mut by_pad: std::collections::HashMap<tr_model::PadId, Vec<&tr_model::Region>> =
        Default::default();
    for r in board.regions().iter() {
        if let (Some(pid), true) = (r.pad, r.layer == Layer::Copper(i)) {
            if r.kind == RegionKind::Copper && !r.flags.keepout {
                by_pad.entry(pid).or_default().push(r);
            }
        }
    }
    by_pad
        .into_iter()
        .filter_map(|(pid, rs)| {
            let [r] = rs.as_slice() else { return None };
            let p = board.pad(pid)?;
            p.shape_on(i, n)?;
            (r.shape.outer.flatten(ARC_TOL).len() >= 3).then_some((pid, r.id))
        })
        .collect()
}

/// `.FileFunction` of a layer's file and whether its `.FilePolarity` is `Negative` – what [`layer_image`] writes and
/// the Gerber job file lists.
pub(crate) fn layer_file_attrs(board: &Board, layer: OutLayer) -> (String, bool) {
    let n = board.copper_count();
    match layer {
        OutLayer::Copper(i) => {
            let pos = if i == 0 {
                "Top"
            } else if i + 1 == n {
                "Bot"
            } else {
                "Inr"
            };
            let kind = match board.stackup().copper_kind(i) {
                Some(tr_model::CopperKind::Plane) => "Plane",
                _ => "Signal",
            };
            (format!("Copper,L{},{pos},{kind}", i + 1), false)
        }
        OutLayer::Mask(s) => (format!("Soldermask,{}", side_text(s)), true),
        OutLayer::Paste(s) => (format!("Paste,{}", side_text(s)), false),
        OutLayer::Silk(s) => (format!("Legend,{}", side_text(s)), false),
        OutLayer::Profile => ("Profile,NP".to_string(), false),
        OutLayer::Mechanical(m) => (
            format!("Other,{}", mechanical_function_name(board, m)),
            false,
        ),
        OutLayer::DrillMap => ("Drawing".to_string(), false),
        OutLayer::DrillGuide => ("Drillmap".to_string(), false),
    }
}

pub fn layer_image(board: &Board, layer: OutLayer) -> LayerImage {
    layer_image_fitted(board, layer, &Default::default())
}

/// [`layer_image`] for an assembly variant: on a paste layer the pads and the free paste primitives (tracks, arcs,
/// fills, regions, texts) of the components in `omit` (not fitted) are left out. Every other layer ignores `omit`
/// (the bare board is the same for every variant); an empty `omit` is [`layer_image`] byte for byte.
pub(crate) fn layer_image_fitted(
    board: &Board,
    layer: OutLayer,
    omit: &HashSet<ComponentId>,
) -> LayerImage {
    let omitted = |c: Option<ComponentId>| {
        matches!(layer, OutLayer::Paste(_)) && c.is_some_and(|c| omit.contains(&c))
    };
    if layer == OutLayer::DrillMap {
        return crate::drillmap::drill_map_image(board);
    }
    if layer == OutLayer::DrillGuide {
        return crate::drillmap::drill_guide_image(board);
    }
    let n = board.copper_count();
    let (ff, negative) = layer_file_attrs(board, layer);
    let copper = matches!(layer, OutLayer::Copper(_));
    let mut img = LayerImage {
        file_function: ff,
        negative,
        copper,
        apertures: ApertureTable::default(),
        prims: Vec::new(),
        skipped: Default::default(),
        comments: Vec::new(),
        text_runs: Vec::new(),
    };
    if let OutLayer::Copper(i) = layer {
        if board.stackup().copper_kind(i) == Some(tr_model::CopperKind::Plane) {
            crate::plane::plane_image(board, i, &mut img);
            return img;
        }
    }
    let skip =
        |img: &mut LayerImage, what: &'static str| *img.skipped.entry(what).or_default() += 1;

    // The model layer whose free primitives (tracks, arcs, fills, regions) land on this file.
    let model_layer = match layer {
        OutLayer::Copper(i) => Some(Layer::Copper(i)),
        OutLayer::Mask(s) => Some(Layer::SolderMask(s)),
        OutLayer::Paste(s) => Some(Layer::Paste(s)),
        OutLayer::Silk(s) => Some(Layer::Overlay(s)),
        OutLayer::Mechanical(m) => Some(Layer::Mechanical(m)),
        _ => None,
    };

    // custom pad shapes on copper (R20261106T2109, a reference board: RefEDA flashes the copper region linked to a
    // pad (`Region::pad`) as one outline macro at the pad position – `CUSTOMSHAPE<n>` – instead of the tiny anchor
    // flash + a G36 region): regions drawn that way are left out of the free regions below
    let mut custom_flashed: std::collections::HashSet<tr_model::RegionId> = Default::default();
    match layer {
        OutLayer::Copper(i) => {
            let custom = custom_pad_regions(board, i);
            let unused = crate::unused::removed_on_layer(board, i);
            if !unused.is_empty() {
                img.comments.push(format!(
                    "{} unused inner pad shape(s) removed (no same-net copper on this layer)",
                    unused.len()
                ));
            }
            for p in board.pads().iter() {
                let Some(shape) = p.shape_on(i, n) else {
                    continue;
                };
                if unused.contains(&p.id) {
                    continue;
                }
                if npth_without_copper(p, shape) {
                    continue;
                }
                let f = if p.hole.is_some() {
                    ApFunc::ComponentPad
                } else {
                    ApFunc::SmdPad
                };
                // one linked region with a valid outline → flashed as the pad's outline macro
                if let Some(r) = custom.get(&p.id).and_then(|&rid| board.region(rid)) {
                    let at = pt(p.position);
                    let rel = |c: &tr_model::Contour| -> Vec<Pt> {
                        c.flatten(ARC_TOL).into_iter().map(|q| pt(q) - at).collect()
                    };
                    let mut cs = vec![rel(&r.shape.outer)];
                    cs.extend(r.shape.holes.iter().map(rel));
                    cs.retain(|c| c.len() >= 3);
                    {
                        let ap = img.apertures.get_pad(PadAp::Outline(cs), f);
                        img.prims.push(Prim::Flash {
                            ap,
                            at,
                            net: p.net.or(r.net),
                            pad: p.component.map(|_| p.id),
                        });
                        custom_flashed.insert(r.id);
                        continue;
                    }
                }
                let g = pad_geom(shape, p.rotation, 0);
                if g.ap.is_empty() {
                    skip(&mut img, "pad with an empty or zero-size shape");
                    continue;
                }
                let ap = img.apertures.get_pad(g.ap, f);
                img.prims.push(Prim::Flash {
                    ap,
                    at: pt(p.position) + g.offset,
                    net: p.net,
                    pad: p.component.map(|_| p.id),
                });
            }
            for v in board.vias().iter() {
                if let Some(d) = v.diameter_on(i) {
                    let ap = img.apertures.get(ApShape::Circle(nm(d)), ApFunc::ViaPad);
                    img.prims.push(Prim::Flash {
                        ap,
                        at: pt(v.position),
                        net: v.net,
                        pad: None,
                    });
                }
            }
            for poly in board
                .polygons()
                .iter()
                .filter(|p| p.layer == Layer::Copper(i))
            {
                match &poly.fill {
                    Some(shapes) => {
                        for s in shapes {
                            img.prims.push(Prim::Region {
                                pts: shape_region(s),
                                net: poly.net,
                                pad: None,
                            });
                        }
                    }
                    None => skip(&mut img, "polygon without computed fill"),
                }
            }
        }
        OutLayer::Mask(s) | OutLayer::Paste(s) => {
            let li = outer_index(board, s);
            let paste = matches!(layer, OutLayer::Paste(_));
            let which = if paste { Mask::Paste } else { Mask::Solder };
            // Erosions of identical custom outlines (same footprint, same rotation) computed once.
            let mut shrunk: std::collections::HashMap<(Vec<Vec<Pt>>, Nm), Vec<u32>> =
                Default::default();
            // custom pad shapes (R20261104T1510, corpus vs RefEDA's released Gerber X2): the copper region linked
            // to a pad (`Region::pad`) is the pad's shape – RefEDA writes its mask opening as that region grown by
            // the mask expansion (one G36) and no opening for the tiny anchor pad on mask or paste (paste comes
            // from the footprint's own paste region)
            let cl = tr_model::Layer::Copper(li);
            let mut custom: std::collections::HashMap<tr_model::PadId, Vec<&tr_model::Region>> =
                Default::default();
            for r in board.regions().iter() {
                if let (Some(pid), true) = (r.pad, r.layer == cl) {
                    custom.entry(pid).or_default().push(r);
                }
            }
            for p in board.pads().iter() {
                if p.shape_on(li, n).is_none() {
                    continue;
                }
                if paste && (p.hole.is_some() || omitted(p.component)) {
                    continue;
                }
                let Some((land, grow)) = pad_opening(board, p, which, s) else {
                    continue;
                };
                // an opening that counts from the edge of the hole has nothing of the pad's shape
                let own_land = matches!(land, Cow::Borrowed(_));
                let p = land.as_ref();
                let Some(shape) = p.shape_on(li, n) else {
                    continue;
                };
                if let Some(rs) = custom.get(&p.id).filter(|_| own_land) {
                    // paste: only a pad with its own (manual) paste expansion gets the region eroded / grown by it
                    // (a reference board R20261106T2109: a −0.349 mm manual expansion → RefEDA's round-cornered
                    // Minkowski erosion of the custom shape); otherwise the footprint's own paste region is the paste
                    if !paste || matches!(p.paste_mask, tr_model::Expansion::Manual(_)) {
                        for r in rs {
                            let (pieces, _) = crate::regions::region_contours(&r.shape);
                            for piece in pieces {
                                let c: Vec<Pt> = piece.iter().map(|v| v.p).collect();
                                let grown = if grow > 0 {
                                    crate::pads::grow_outline(&[c], nm(grow))
                                } else {
                                    shrink_outline(&[c], nm(-grow))
                                };
                                for sh in grown {
                                    let Some((outer, holes)) = sh.split_first() else {
                                        continue;
                                    };
                                    let pts = if holes.is_empty() {
                                        outer.clone()
                                    } else {
                                        cut_in(outer, holes)
                                    };
                                    img.prims.push(Prim::Region {
                                        pts: pts.into_iter().map(RVert::line).collect(),
                                        net: None,
                                        pad: Some(p.id),
                                    });
                                }
                            }
                        }
                    }
                    continue;
                }
                let g = pad_geom(shape, p.rotation, grow);
                if g.ap.is_empty() {
                    skip(&mut img, "pad opening with an empty or zero-size shape");
                    continue;
                }
                let at = pt(p.position) + g.offset;
                if g.grow_ignored {
                    if let (true, PadAp::Outline(cs)) = (grow > 0, &g.ap) {
                        // Exact positive offset without polygon clipping: shape ⊕ disk(e) = shape ∪ every
                        // boundary edge stroked with a round aperture of diameter 2e (holes shrink by e).
                        let sap = img
                            .apertures
                            .get(ApShape::Circle(nm(2 * grow)), ApFunc::None);
                        for c in cs {
                            for k in 0..c.len() {
                                img.prims.push(Prim::Line {
                                    ap: sap,
                                    a: at + c[k],
                                    b: at + c[(k + 1) % c.len()],
                                    net: None,
                                });
                            }
                        }
                    } else if let (true, PadAp::Outline(cs)) = (grow < 0, &g.ap) {
                        // Exact erosion (polygon offset): may split into several pieces or vanish.
                        let key = (cs.clone(), nm(-grow));
                        if !shrunk.contains_key(&key) {
                            let aps = shrink_outline(cs, key.1)
                                .into_iter()
                                .map(|piece| {
                                    img.apertures.get_pad(PadAp::Outline(piece), ApFunc::None)
                                })
                                .collect();
                            shrunk.insert(key.clone(), aps);
                        }
                        for &ap in &shrunk[&key] {
                            img.prims.push(Prim::Flash {
                                ap,
                                at,
                                net: None,
                                pad: p.component.map(|_| p.id),
                            });
                        }
                        continue;
                    }
                }
                let ap = img.apertures.get_pad(g.ap, ApFunc::None);
                img.prims.push(Prim::Flash {
                    ap,
                    at,
                    net: None,
                    pad: p.component.map(|_| p.id),
                });
            }
            if !paste {
                for v in board.vias().iter() {
                    let tented = match s {
                        Side::Top => v.tented_top,
                        Side::Bottom => v.tented_bottom,
                    };
                    if tented {
                        continue;
                    }
                    let Some((v, grow)) = board.via_mask_opening(v, s) else {
                        continue;
                    };
                    let Some(d) = v.diameter_on(li) else {
                        continue;
                    };
                    let dia: Coord = d + 2 * grow;
                    if dia <= 0 {
                        continue;
                    }
                    let ap = img.apertures.get(ApShape::Circle(nm(dia)), ApFunc::None);
                    img.prims.push(Prim::Flash {
                        ap,
                        at: pt(v.position),
                        net: None,
                        pad: None,
                    });
                }
            }
        }
        OutLayer::Profile => {
            let ap = img
                .apertures
                .get(ApShape::Circle(PROFILE_WIDTH), ApFunc::Profile);
            push_profile_strokes(&mut img, ap, board);
        }
        OutLayer::Silk(_) | OutLayer::DrillMap | OutLayer::DrillGuide | OutLayer::Mechanical(_) => {
        }
    }

    if let Some(ml) = model_layer {
        let f = if copper {
            ApFunc::Conductor
        } else {
            ApFunc::None
        };
        for t in board
            .tracks()
            .iter()
            .filter(|t| t.layer == ml && !t.flags.keepout && !omitted(t.component))
        {
            let ap = img.apertures.get(ApShape::Circle(nm(t.width)), f);
            img.prims.push(Prim::Line {
                ap,
                a: pt(t.start),
                b: pt(t.end),
                net: t.net,
            });
        }
        for a in board
            .arcs()
            .iter()
            .filter(|a| a.layer == ml && !a.flags.keepout && !omitted(a.component))
        {
            if a.radius <= 0 {
                skip(&mut img, "zero-radius arc");
                continue;
            }
            let ap = img.apertures.get(ApShape::Circle(nm(a.width)), f);
            let full = tr_model::units::norm_deg(a.end_angle - a.start_angle) == 0.0;
            let start = pt(a.start_point());
            let end = if full { start } else { pt(a.end_point()) };
            push_arc(&mut img.prims, ap, start, end, pt(a.center), true, a.net);
        }
        for fl in board
            .fills()
            .iter()
            .filter(|f| f.layer == ml && !f.flags.keepout && !omitted(f.component))
        {
            push_valid_region(&mut img, &Shape::new(fl.contour()), fl.net);
        }
        for r in board
            .regions()
            .iter()
            .filter(|r| r.layer == ml && r.kind == RegionKind::Copper && !r.flags.keepout)
            .filter(|r| !custom_flashed.contains(&r.id) && !omitted(r.component))
        {
            push_valid_region(&mut img, &r.shape, r.net);
        }
        let tf = if copper {
            ApFunc::NonConductor
        } else {
            ApFunc::None
        };
        let ob = board.outline().bbox();
        let outline_box = (!ob.is_empty()).then(|| (pt(ob.min), pt(ob.max)));
        for t in board
            .texts()
            .iter()
            .filter(|t| t.layer == ml && !t.flags.keepout && !omitted(t.component))
        {
            // tr-model 0.8.0 `Text::hidden`: a designator / comment the component does not show (NAMEON /
            // COMMENTON false) is not drawn on any output (MODEL_REQUESTS #21c). Intended, so not counted as skipped.
            if t.hidden {
                continue;
            }
            push_text(&mut img, board, t, tf, outline_box);
        }
        // Dimension objects (tr-model `Dimension`): RefEDA plots the lines it generates for a dimension as draws with
        // the line width and the value text like any other board text on the dimension's layer. Same code paths as
        // the free tracks / texts above, so apertures, polarity, origin and mirroring stay consistent.
        // UNVERIFIED against a RefEDA Gerber of a board with dimensions (arrow strokes / text placement).
        for dm in board.dimensions().iter().filter(|d| d.layer == ml) {
            for ln in &dm.lines {
                let ap = img.apertures.get(ApShape::Circle(nm(ln.width)), f);
                img.prims.push(Prim::Line {
                    ap,
                    a: pt(ln.start),
                    b: pt(ln.end),
                    net: None,
                });
            }
            for a in dm.arcs.iter().filter(|a| a.radius > 0) {
                let ap = img.apertures.get(ApShape::Circle(nm(a.width)), f);
                let (start, end) = (pt(a.at(0.0)), pt(a.at(a.sweep)));
                push_arc(&mut img.prims, ap, start, end, pt(a.center), true, None);
            }
            for dt in dm.texts() {
                push_text(
                    &mut img,
                    board,
                    &dimension_text(dm.layer, dt),
                    tf,
                    outline_box,
                );
            }
        }
    }
    img
}

/// The value text of a dimension as a free board text (so every output draws it through the board-text path).
pub fn dimension_text(layer: Layer, dt: &tr_model::DimText) -> tr_model::Text {
    tr_model::Text {
        id: tr_model::TextId(0),
        layer,
        position: dt.position,
        height: dt.height,
        stroke_width: dt.stroke_width,
        rotation: dt.rotation,
        mirrored: false,
        text: dt.text.clone(),
        font: dt.font.clone(),
        component: None,
        role: tr_model::TextRole::Free,
        flags: Default::default(),
        hidden: false,
        barcode: None,
        inverted: None,
    }
}

/// Barcode text → one region per bar ([`crate::barcode`]); unknown kinds, characters the symbology cannot
/// encode and zero sizes are skipped and counted.
fn push_barcode(img: &mut LayerImage, board: &Board, t: &tr_model::Text, kind: &str, f: ApFunc) {
    use crate::barcode::{bars, bars_sym, modules, text_line, Fail, Kind, Sym};
    let Some(k) = Kind::parse(kind) else {
        *img.skipped
            .entry("barcode of an unsupported kind (not drawn)")
            .or_default() += 1;
        return;
    };
    let s = crate::font::resolve(board, t);
    let mut line = None;
    let res = match &t.barcode {
        None => bars(
            k,
            &s,
            pt(t.position),
            nm(t.stroke_width),
            nm(t.height),
            t.rotation,
            t.mirrored,
        ),
        // tr-model 0.9.0 parameters (MODEL_REQUESTS #25)
        Some(p) => modules(k, &s).and_then(|m| {
            let n = m.iter().map(|&w| w as u32).sum();
            let sym = Sym::from_params(p, nm(t.stroke_width), nm(t.height), n);
            let bars = bars_sym(k, &s, pt(t.position), sym, t.rotation, t.mirrored)?;
            if p.show_text {
                line = Some(text_line(
                    &s,
                    pt(t.position),
                    sym,
                    n,
                    t.rotation,
                    t.mirrored,
                ));
            }
            Ok(bars)
        }),
    };
    match res {
        Ok(q) => {
            for r in q {
                img.prims.push(Prim::Region {
                    pts: r.iter().map(|p| RVert::line(*p)).collect(),
                    net: None,
                    pad: None,
                });
            }
            // human-readable line (BarcodeParams::show_text, lane convention – barcode::text_line)
            if let Some((laid, w)) = line {
                if laid.missing > 0 {
                    *img.skipped
                        .entry("text character without glyph (drawn as ?)")
                        .or_default() += laid.missing;
                }
                if !laid.strokes.is_empty() {
                    let ap = img.apertures.get(ApShape::Circle(w), f);
                    for poly in &laid.strokes {
                        for seg in poly.windows(2) {
                            img.prims.push(Prim::Line {
                                ap,
                                a: seg[0],
                                b: seg[1],
                                net: None,
                            });
                        }
                    }
                }
            }
        }
        Err(Fail::BadChar) => {
            *img.skipped
                .entry("barcode text with characters the symbology cannot encode (not drawn)")
                .or_default() += 1
        }
        Err(Fail::Empty) | Err(Fail::NoSize) => {
            *img.skipped
                .entry("barcode text without content or size (not drawn)")
                .or_default() += 1
        }
    }
}

/// Note: a text whose ink leaves the board outline's bounding box (still drawn).
/// Note for an inverted text (`Text::inverted`, tr-model 0.10.0) that could not get its knock-out box: drawn as
/// plain ink. Since run 24 only when the image is in a clear-polarity run at that point (never on the layers built
/// here today) – every other inverted text is drawn as a dark box with the strokes in clear polarity.
/// Note: a TrueType text drawn from the installed font's glyph outlines (regions; crate::ttfont).
pub const TEXT_TRUETYPE_OUTLINED: &str = "TrueType text drawn from the installed font's outlines";
/// Note: a TrueType text whose font is not installed – drawn with the stroke font (inverted: stroke knock-out box).
pub const TEXT_TRUETYPE_STROKE: &str = "TrueType text drawn with the stroke font";
pub const TEXT_INVERTED_PLAIN: &str = "inverted text drawn without its knock-out box";
pub const TEXT_OUTSIDE_OUTLINE: &str = "text ink outside the board outline (drawn)";
/// Note: a stroke text whose stroke width is at least its height (glyphs collapse to dots; still drawn).
pub const TEXT_STROKE_GE_HEIGHT: &str =
    "text stroke width >= text height: glyphs collapse to a bar (drawn)";

/// Stroke-font text → line primitives (round aperture = stroke width). TrueType text is drawn with the stroke
/// font and counted; barcodes go to [`push_barcode`].
fn push_text(
    img: &mut LayerImage,
    board: &Board,
    t: &tr_model::Text,
    f: ApFunc,
    outline_box: Option<(Pt, Pt)>,
) {
    use tr_model::Font;
    match &t.font {
        Font::Stroke => {}
        Font::TrueType { name, bold, italic } => {
            // Outlines from the installed font (crate::ttfont). Inverted TrueType text: a dark box (outline extent
            // in the text frame + the margins) with the glyph regions in clear polarity – same scheme as the stroke
            // path below; the clear glyphs lie inside the box, so they erase nothing outside it.
            let spec = crate::ttfont::FontSpec {
                family: name,
                bold: *bold,
                italic: *italic,
            };
            let s = crate::font::resolve(board, t);
            if let Some(pieces) = crate::ttfont::outline_pieces(
                spec,
                &s,
                pt(t.position),
                nm(t.height),
                t.rotation,
                t.mirrored,
            ) {
                let knock = match t.inverted {
                    Some(m) if image_is_dark(img) => crate::ttfont::outline_pieces(
                        spec,
                        &s,
                        Pt::new(0, 0),
                        nm(t.height),
                        0.0,
                        false,
                    )
                    .map(|local| {
                        inverted_box_tt(
                            &local,
                            pt(t.position),
                            nm(t.height),
                            t.rotation,
                            t.mirrored,
                            m,
                        )
                    }),
                    Some(_) => {
                        *img.skipped.entry(TEXT_INVERTED_PLAIN).or_default() += 1;
                        None
                    }
                    None => None,
                };
                if let Some((lo, hi)) = outline_box {
                    let out = match &knock {
                        Some(bx) => bx.iter().collect::<Vec<_>>(),
                        None => pieces.iter().flatten().flatten().collect(),
                    }
                    .into_iter()
                    .any(|p| p.x < lo.x || p.x > hi.x || p.y < lo.y || p.y > hi.y);
                    if out {
                        *img.skipped.entry(TEXT_OUTSIDE_OUTLINE).or_default() += 1;
                    }
                }
                let inv_start = img.prims.len();
                if let Some(bx) = &knock {
                    img.prims.push(Prim::Region {
                        pts: bx.iter().map(|p| RVert::line(*p)).collect(),
                        net: None,
                        pad: None,
                    });
                    img.prims.push(Prim::Polarity { dark: false });
                }
                if knock.is_some() && !island_in_counter(&pieces) {
                    // RefEDA probe R20261106T2109 (TTINV): dark box (LPD) → glyph outlines clear (LPC) → glyph
                    // counters dark again (LPD), each contour its own region (no cut-in).
                    for sh in &pieces {
                        img.prims.push(Prim::Region {
                            pts: sh[0].iter().map(|p| RVert::line(*p)).collect(),
                            net: None,
                            pad: None,
                        });
                    }
                    img.prims.push(Prim::Polarity { dark: true });
                    for h in pieces.iter().flat_map(|sh| &sh[1..]) {
                        img.prims.push(Prim::Region {
                            pts: h.iter().map(|p| RVert::line(*p)).collect(),
                            net: None,
                            pad: None,
                        });
                    }
                    // the whole inverted text is one run: ODB++ writes it as ONE surface (box island, glyph holes,
                    // counter islands) like RefEDA's export (a reference board top overlay)
                    img.text_runs.push((inv_start, img.prims.len()));
                } else {
                    // without a knock-out box: one run per text LINE (RefEDA's ODB++ export writes a multi-line
                    // TrueType text as one surface per line – a reference board bottom overlay, 4 lines → 4 surfaces)
                    let per_line = if knock.is_none() {
                        crate::ttfont::outline_line_pieces(
                            spec,
                            &s,
                            pt(t.position),
                            nm(t.height),
                            t.rotation,
                            t.mirrored,
                        )
                        .filter(|l| l.len() > 1)
                    } else {
                        None
                    };
                    let groups = per_line.unwrap_or_else(|| vec![pieces]);
                    for pieces in groups {
                        let run_start = img.prims.len();
                        for sh in pieces {
                            let pts = if sh.len() == 1 {
                                sh[0].iter().map(|p| RVert::line(*p)).collect()
                            } else {
                                crate::cutin::cut_in(&sh[0], &sh[1..])
                                    .into_iter()
                                    .map(RVert::line)
                                    .collect()
                            };
                            img.prims.push(Prim::Region {
                                pts,
                                net: None,
                                pad: None,
                            });
                        }
                        if knock.is_some() {
                            img.prims.push(Prim::Polarity { dark: true });
                        } else if img.prims.len() > run_start {
                            // one text run like the stroke texts: ODB++ writes the glyph regions of one TrueType text as
                            // ONE surface (RefEDA's export – oracle refout overlays)
                            img.text_runs.push((run_start, img.prims.len()));
                        }
                    }
                }
                *img.skipped.entry(TEXT_TRUETYPE_OUTLINED).or_default() += 1;
                return;
            }
            *img.skipped.entry(TEXT_TRUETYPE_STROKE).or_default() += 1
        }
        Font::Barcode { kind } => {
            push_barcode(img, board, t, kind, f);
            return;
        }
    }
    let s = crate::font::resolve(board, t);
    let w = nm(t.stroke_width).max(0);
    let laid = crate::font::layout(&s, pt(t.position), nm(t.height), w, t.rotation, t.mirrored);
    if laid.missing > 0 {
        *img.skipped
            .entry("text character without glyph (drawn as ?)")
            .or_default() += laid.missing;
    }
    if laid.strokes.is_empty() {
        return;
    }
    // Owner feedback (bottom-silk "grain"): diagnostics, the geometry is unchanged. A stroke at least as wide as the
    // text height leaves no room for the glyphs (unit 0, font.rs) – every character collapses to one dot of the
    // stroke width, i.e. a solid bar.
    if nm(t.height) > 0 && w >= nm(t.height) {
        *img.skipped.entry(TEXT_STROKE_GE_HEIGHT).or_default() += 1;
    }
    // Ink (strokes ± w/2) not inside the board outline's bounding box – e.g. a mirrored text whose anchor sits
    // near the left board edge runs left of it (font.rs: mirrored text runs left of the anchor).
    // Inverted text (run 24): a dark box (ink extent in the text frame + the margins) with the strokes knocked out
    // in clear polarity. The clear strokes lie inside the box, so they erase nothing outside it.
    let knock = match t.inverted {
        Some(m) if image_is_dark(img) => Some(inverted_box(
            &s,
            pt(t.position),
            nm(t.height),
            w,
            t.rotation,
            t.mirrored,
            m,
        )),
        Some(_) => {
            *img.skipped.entry(TEXT_INVERTED_PLAIN).or_default() += 1;
            None
        }
        None => None,
    };
    if let Some((lo, hi)) = outline_box {
        let h = w / 2;
        let out = match &knock {
            Some(bx) => bx
                .iter()
                .any(|p| p.x < lo.x || p.x > hi.x || p.y < lo.y || p.y > hi.y),
            None => laid
                .strokes
                .iter()
                .flatten()
                .any(|p| p.x - h < lo.x || p.x + h > hi.x || p.y - h < lo.y || p.y + h > hi.y),
        };
        if out {
            *img.skipped.entry(TEXT_OUTSIDE_OUTLINE).or_default() += 1;
        }
    }
    if let Some(bx) = &knock {
        img.prims.push(Prim::Region {
            pts: bx.iter().map(|p| RVert::line(*p)).collect(),
            net: None,
            pad: None,
        });
        img.prims.push(Prim::Polarity { dark: false });
    }
    let ap = img.apertures.get(ApShape::Circle(w), f);
    let run_start = img.prims.len();
    for poly in &laid.strokes {
        for seg in poly.windows(2) {
            img.prims.push(Prim::Line {
                ap,
                a: seg[0],
                b: seg[1],
                net: None,
            });
        }
    }
    if knock.is_some() {
        img.prims.push(Prim::Polarity { dark: true });
    } else if img.prims.len() > run_start {
        img.text_runs.push((run_start, img.prims.len()));
    }
}

/// Whether a glyph piece lies inside another piece's counter (box test): then the RefEDA order "outlines clear,
/// counters dark" would cover that piece, and the inverted text keeps the cut-in form.
fn island_in_counter(pieces: &[Vec<Vec<Pt>>]) -> bool {
    let bbox = |c: &[Pt]| {
        c.iter().fold([Nm::MAX, Nm::MAX, Nm::MIN, Nm::MIN], |b, p| {
            [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)]
        })
    };
    pieces.iter().enumerate().any(|(i, sh)| {
        let o = bbox(&sh[0]);
        pieces.iter().enumerate().any(|(j, other)| {
            i != j
                && other[1..].iter().any(|h| {
                    let hb = bbox(h);
                    o[0] >= hb[0] && o[1] >= hb[1] && o[2] <= hb[2] && o[3] <= hb[3]
                })
        })
    })
}

/// Whether the image currently draws dark (no `Polarity { dark: false }` after the last dark switch).
fn image_is_dark(img: &LayerImage) -> bool {
    img.prims
        .iter()
        .rev()
        .find_map(|p| match p {
            Prim::Polarity { dark } => Some(*dark),
            _ => None,
        })
        .unwrap_or(true)
}

/// Knock-out box of an inverted text: the ink extent of the strokes (± half the stroke width) in the text's own
/// frame, grown by the margins `(mx, my)`, placed like the text (mirror local X, then rotate CCW about the anchor –
/// font.rs). Four corners, counter-clockwise in board coordinates. A text without ink gets the margins around a
/// zero-width cell of the text height at the anchor (`push_text` draws nothing for such a text). Ink extent, not the
/// character cells: RefEDA's exact box size is UNVERIFIED (no corpus Gerber with an inverted text).
pub fn inverted_box(
    text: &str,
    anchor: Pt,
    height: Nm,
    stroke: Nm,
    rotation: f64,
    mirrored: bool,
    (mx, my): (tr_model::Coord, tr_model::Coord),
) -> [Pt; 4] {
    let local = crate::font::layout(text, Pt::new(0, 0), height, stroke, 0.0, false);
    let h = stroke / 2;
    let mut b = [Nm::MAX, Nm::MAX, Nm::MIN, Nm::MIN];
    for p in local.strokes.iter().flatten() {
        b = [
            b[0].min(p.x - h),
            b[1].min(p.y - h),
            b[2].max(p.x + h),
            b[3].max(p.y + h),
        ];
    }
    if b[0] > b[2] {
        b = [0, 0, 0, height.max(0)];
    }
    place_box(b, anchor, rotation, mirrored, (mx, my))
}

/// Knock-out box of an inverted TrueType text drawn from the installed font: the extent of the glyph outlines
/// `local` (laid out at the origin, rotation 0, not mirrored – crate::ttfont::outline_pieces) grown by the margins,
/// placed like the text. RefEDA probe R20261106T2109 (TTINV, Arial / Consolas, rot 0 / 90, bottom mirrored, overlay):
/// the dark box == the plain text's bounding rectangle (glyph ink extent, first glyph's ink at the anchor) + the
/// InvertedTTTextBorder on every side, exact to 0.01 µm.
pub fn inverted_box_tt(
    local: &[Vec<Vec<Pt>>],
    anchor: Pt,
    height: Nm,
    rotation: f64,
    mirrored: bool,
    margins: (tr_model::Coord, tr_model::Coord),
) -> [Pt; 4] {
    let mut b = [Nm::MAX, Nm::MAX, Nm::MIN, Nm::MIN];
    for p in local.iter().flatten().flatten() {
        b = [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)];
    }
    if b[0] > b[2] {
        b = [0, 0, 0, height.max(0)];
    }
    place_box(b, anchor, rotation, mirrored, margins)
}

/// Local box `[x0, y0, x1, y1]` grown by the margins, mirrored (local X) and rotated CCW about the anchor; four
/// corners counter-clockwise in board coordinates.
fn place_box(
    b: [Nm; 4],
    anchor: Pt,
    rotation: f64,
    mirrored: bool,
    (mx, my): (tr_model::Coord, tr_model::Coord),
) -> [Pt; 4] {
    let (mx, my) = (nm(mx).max(0), nm(my).max(0));
    let b = [b[0] - mx, b[1] - my, b[2] + mx, b[3] + my];
    let (c, s) = crate::font::cos_sin(rotation);
    let sx = if mirrored { -1.0 } else { 1.0 };
    let place = |lx: Nm, ly: Nm| -> Pt {
        let x = sx * lx as f64;
        let y = ly as f64;
        Pt::new(
            anchor.x + (x * c - y * s).round() as Nm,
            anchor.y + (x * s + y * c).round() as Nm,
        )
    };
    let mut q = [
        place(b[0], b[1]),
        place(b[2], b[1]),
        place(b[2], b[3]),
        place(b[0], b[3]),
    ];
    if mirrored {
        // mirroring reverses the orientation
        q.reverse();
    }
    q
}

/// Effective drill position and slot end points of a pad hole (absolute, nm). `None` end = round hit.
pub fn hole_geometry(p: &Pad, h: &Hole) -> (Pt, Option<(Pt, Pt)>) {
    let c = p.position + crate::geom::rot(h.offset, p.rotation);
    match h.kind {
        HoleKind::Round | HoleKind::Square => (pt(c), None),
        HoleKind::Slot { length, rotation } => {
            let half = (length - h.diameter).max(0) / 2;
            if half == 0 {
                return (pt(c), None);
            }
            let d = crate::geom::rot(tr_model::Point::new(half, 0), p.rotation + rotation);
            (pt(c), Some((pt(c - d), pt(c + d))))
        }
    }
}
