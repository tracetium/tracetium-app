//! Polygon pours cut, joined and taken apart (QUEUE Q-053 spec §4.3–4.6): Place › Slice Polygon Pour, Polygon
//! Actions › Combine Selected Polygons, Subtract Polygons From Selected, Explode Selected Polygons To Free
//! Primitives. The geometry is `tr_geom::outline_ops`; this module turns its pieces into pours, cutout regions and
//! undo steps.
//!
//! Shared rules:
//! * a pour outline has no holes: a hole of a result becomes a Polygon Cutout region on the pour's layer;
//! * the largest piece keeps the pour (id, name, order); every other piece is a new pour with the same settings, net
//!   and flags, named by Auto Naming, poured right after it (same pour-order number, higher id);
//! * arc edges stay true arcs in the results (Q-109: `outline_ops` turns the chords of an operand's arc back into
//!   one arc edge); outlines made of lines only keep their corners exactly (then put on the file grid);
//! * one undo step per command that also holds the repour (Repour Polygons After Modification on), else the pours are
//!   listed as modified – every piece included.
//!
//! The functions taking a [`LoadedBoard`] have no window: the MCP tools and the tests call them.

use crate::pour_edit::{self, outline_box, repour_in, repour_set};
use crate::pour_left::{contours_refused, left_pours, outlines_refused};
use crate::project::LoadedBoard;
use tr_geom::outline_ops::{self, Piece};
use tr_model::units::{to_mm, Coord, Point};
use tr_model::{Board, BoardBuilder, Contour, Layer, ObjectId, PolygonId, Rect, RegionKind};

/// Start value of the slice width (10 mil – the reference's own start value is UNVERIFIED).
pub const SLICE_WIDTH_MIL: f64 = 10.0;

fn tol_of(p: &tr_model::Polygon) -> Coord {
    p.settings.arc_tolerance.max(1)
}

fn names(board: &Board, ids: &[PolygonId]) -> String {
    ids.iter()
        .filter_map(|id| board.polygon(*id).map(|p| p.name.clone()))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Put the pieces of a cut pour into a running edit: the first piece is the pour's new outline, the others become new
/// pours right after it, every hole a Polygon Cutout region. The fills are cleared (the caller pours). Returns the
/// pours (the kept one first) and how many cutout regions were made.
fn put_pieces(b: &mut BoardBuilder, base: PolygonId, pieces: &[Piece]) -> (Vec<PolygonId>, usize) {
    let Some(src) = b.board().polygon(base).cloned() else {
        return (Vec::new(), 0);
    };
    let mut ids = Vec::new();
    let mut cutouts = 0;
    for (k, piece) in pieces.iter().enumerate() {
        let outline = crate::outline_edit::on_file_grid(&piece.outer);
        if k == 0 {
            if let Some(p) = b.polygon_mut(base) {
                p.outline = outline;
                p.fill = None;
            }
            ids.push(base);
        } else {
            let name = b.board().free_polygon_name(src.layer, src.net);
            let id = b.add_polygon(&name, src.layer, outline, src.net, src.settings);
            if let Some(p) = b.polygon_mut(id) {
                p.flags = src.flags;
                p.auto_name = true;
                p.ignore_violations = src.ignore_violations;
            }
            ids.push(id);
        }
        for h in &piece.holes {
            b.add_region(
                src.layer,
                tr_model::Shape::new(pour_edit::region_ring(h)),
                RegionKind::PolygonCutout,
                None,
            );
            cutouts += 1;
        }
    }
    (ids, cutouts)
}

/// Pour `ids` and the pours poured after them in `area` again inside a running edit (auto repour).
fn repour_after(b: &mut BoardBuilder, ids: &[PolygonId], area: Rect) {
    let set = repour_set(b.board(), ids, area);
    repour_in(b, &set);
}

/// After a command that handled its own repour: the cutout regions it made are known to the cutout watch, and
/// without auto repour the pours are listed as modified.
fn finish(lb: &mut LoadedBoard, auto_repour: bool, ids: &[PolygonId]) {
    if !auto_repour {
        lb.modified_pours.extend(
            ids.iter()
                .copied()
                .filter(|id| lb.ed.board.polygon(*id).is_some()),
        );
    }
    pour_edit::note_cutouts(lb);
}

// ------------------------------------------------------------------------------------------------------- slice

/// One pour a slice path cuts apart.
#[derive(Debug, Clone)]
pub struct SliceHit {
    pub id: PolygonId,
    pub name: String,
    pub pieces: Vec<Piece>,
    pub slivers: usize,
}

/// The unshelved pours of `layer` that the line path `path`, `width` wide, cuts into two or more pieces (spec §4.3).
/// A path that only notches a pour, or misses it, is no hit.
pub fn slice_hits(board: &Board, layer: Layer, path: &[Point], width: Coord) -> Vec<SliceHit> {
    if path.len() < 2 || width <= 0 || path_refused(path, width).is_some() {
        return Vec::new();
    }
    tr_geom::model::pour_order(board)
        .into_iter()
        .filter_map(|id| board.polygon(id))
        .filter(|p| p.layer == layer && !p.shelved)
        .filter(|p| outlines_refused(board, &[p.id]).is_none())
        .filter_map(|p| {
            let cut = outline_ops::slice(&p.outline, path, width, tol_of(p));
            (cut.pieces.len() >= 2).then(|| SliceHit {
                id: p.id,
                name: p.name.clone(),
                pieces: cut.pieces,
                slivers: cut.slivers,
            })
        })
        .collect()
}

fn path_refused(path: &[Point], width: Coord) -> Option<String> {
    let band = Contour::from_points(path.iter().copied());
    let band = Contour::rect(band.bbox().inflate(width));
    contours_refused("the line", [&band])
}

/// Why the line of a slice cuts nothing apart.
pub fn slice_miss(board: &Board, layer: Layer, path: &[Point], width: Coord) -> String {
    let on = board.polygons().iter();
    let on = on.filter(|p| p.layer == layer && !p.shelved);
    let ids: Vec<PolygonId> = on.map(|p| p.id).collect();
    if let Some(why) = path_refused(path, width) {
        return format!("Slice Polygon Pour: {why}");
    }
    let far = outlines_refused(board, &ids);
    let far = far.map_or(String::new(), |why| format!(". Not looked at: {why}"));
    format!(
        "Slice Polygon Pour: the line cuts no polygon pour of {} apart (it must start and end outside the pour) – nothing changed{far}",
        board.stackup().layer_name(layer)
    )
}

/// The question of the Confirm window for these hits.
pub fn slice_question(hits: &[SliceHit]) -> String {
    let pieces: usize = hits.iter().map(|h| h.pieces.len()).sum();
    format!(
        "Slice {} polygon pour(s) into {pieces} pieces? ({})",
        hits.len(),
        hits.iter()
            .map(|h| h.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// Place › Slice Polygon Pour, confirmed: every hit pour is cut – ONE undo step "Slice Polygon Pour". Returns the
/// Messages line, or `None` when the path cuts nothing apart (nothing changed).
pub fn slice_apply(
    lb: &mut LoadedBoard,
    layer: Layer,
    path: &[Point],
    width: Coord,
    auto_repour: bool,
) -> Option<String> {
    let hits = slice_hits(lb.board(), layer, path, width);
    if hits.is_empty() {
        return None;
    }
    let area = hits
        .iter()
        .filter_map(|h| lb.board().polygon(h.id))
        .fold(Rect::EMPTY, |a, p| a.union(outline_box(&p.outline)));
    let hits2 = hits.clone();
    let all: Vec<PolygonId> = lb.ed.edit_with("Slice Polygon Pour", move |b| {
        let mut all = Vec::new();
        for h in &hits2 {
            all.extend(put_pieces(b, h.id, &h.pieces).0);
        }
        if auto_repour {
            repour_after(b, &all, area);
        }
        all
    });
    finish(lb, auto_repour, &all);
    let pieces: usize = hits.iter().map(|h| h.pieces.len()).sum();
    let slivers: usize = hits.iter().map(|h| h.slivers).sum();
    let mut m = format!(
        "Slice Polygon Pour: {} polygon pour(s) cut into {pieces} pieces, {} mm apart ({})",
        hits.len(),
        fmt_mm(width),
        names(lb.board(), &all)
    );
    tail(&mut m, slivers, auto_repour);
    Some(m)
}

fn fmt_mm(v: Coord) -> String {
    let s = format!("{:.4}", to_mm(v));
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn tail(m: &mut String, slivers: usize, auto_repour: bool) {
    if slivers > 0 {
        m.push_str(&format!("; {slivers} sliver(s) under 1 µm² dropped"));
    }
    if !auto_repour {
        m.push_str("; not poured again – Tools › Polygon Pours › Repour Modified");
    }
}

// ----------------------------------------------------------------------------------------------------- combine

/// Polygon Actions › Combine Selected Polygons (spec §4.4): among the unshelved pours of `sel` (selection order),
/// every group of pours of ONE layer whose outlines overlap or share a piece of an edge becomes one pour – the first
/// selected of the group keeps its id and properties and gets the union outline, the others are removed, holes
/// become Polygon Cutout regions. ONE undo step. `Err` (nothing changed) when no two of them overlap.
/// Returns the Messages line and the pours that are left of the groups.
pub fn combine(
    lb: &mut LoadedBoard,
    sel: &[PolygonId],
    auto_repour: bool,
) -> Result<(String, Vec<PolygonId>), String> {
    let board = lb.board();
    let pours: Vec<&tr_model::Polygon> = sel
        .iter()
        .filter_map(|id| board.polygon(*id))
        .filter(|p| !p.shelved)
        .collect();
    if let Some(why) = outlines_refused(board, sel) {
        return Err(why);
    }
    let mut layers: Vec<Layer> = pours.iter().map(|p| p.layer).collect();
    layers.sort();
    layers.dedup();
    // (kept pour, removed pours, outline, holes)
    let mut plans: Vec<(PolygonId, Vec<PolygonId>, Contour, Vec<Contour>)> = Vec::new();
    let mut area = Rect::EMPTY;
    let mut dropped_nets: Vec<String> = Vec::new();
    for layer in layers {
        let on: Vec<&&tr_model::Polygon> = pours.iter().filter(|p| p.layer == layer).collect();
        if on.len() < 2 {
            continue;
        }
        let outlines: Vec<Contour> = on.iter().map(|p| p.outline.clone()).collect();
        let tol = on.iter().map(|p| tol_of(p)).min().unwrap_or(1);
        for g in outline_ops::union_groups(&outlines, tol) {
            if g.members.len() < 2 {
                continue;
            }
            let keep = on[g.members[0]];
            for &m in &g.members {
                area = area.union(outline_box(&on[m].outline));
                if m != g.members[0] && on[m].net != keep.net {
                    dropped_nets.push(format!(
                        "{} ({})",
                        on[m].name,
                        board.net_name(on[m].net).unwrap_or("No Net")
                    ));
                }
            }
            plans.push((
                keep.id,
                g.members[1..].iter().map(|&m| on[m].id).collect(),
                g.outer,
                g.holes,
            ));
        }
    }
    if plans.is_empty() {
        return Err(
            "the selected polygon pours do not overlap or touch along an edge (pours of different layers never combine) – nothing changed"
                .to_string(),
        );
    }
    let kept: Vec<PolygonId> = plans.iter().map(|p| p.0).collect();
    let removed: usize = plans.iter().map(|p| p.1.len()).sum();
    let cutouts: usize = plans.iter().map(|p| p.3.len()).sum();
    let kept2 = kept.clone();
    lb.ed.edit_with("Combine Selected Polygons", move |b| {
        for (keep, gone, outer, holes) in &plans {
            let piece = Piece {
                outer: outer.clone(),
                holes: holes.clone(),
                area: 0.0,
            };
            put_pieces(b, *keep, std::slice::from_ref(&piece));
            for id in gone {
                b.remove(*id);
            }
        }
        if auto_repour {
            repour_after(b, &kept2, area);
        }
    });
    finish(lb, auto_repour, &kept);
    let mut m = format!(
        "Combine Selected Polygons: {} group(s) – {} polygon pour(s) joined into {}",
        kept.len(),
        removed + kept.len(),
        names(lb.board(), &kept)
    );
    if cutouts > 0 {
        m.push_str(&format!(
            "; {cutouts} enclosed hole(s) kept as polygon pour cutout(s)"
        ));
    }
    if !dropped_nets.is_empty() {
        m.push_str(&format!(
            "; the net of the kept pour wins – net dropped: {}",
            dropped_nets.join(", ")
        ));
    }
    tail(&mut m, 0, auto_repour);
    Ok((m, kept))
}

// ---------------------------------------------------------------------------------------------------- subtract

/// The pour another than `base` on the base's layer whose outline holds `at` (smallest first) – what a click of
/// Subtract Polygons From Selected picks.
pub fn pour_under(board: &Board, base: PolygonId, at: Point) -> Option<PolygonId> {
    let layer = board.polygon(base)?.layer;
    board
        .polygons()
        .iter()
        .filter(|p| p.id != base && p.layer == layer && pour_edit::inside(&p.outline, at))
        .min_by_key(|p| {
            let bb = outline_box(&p.outline);
            (bb.width() as i128) * (bb.height() as i128)
        })
        .map(|p| p.id)
}

/// One click of Polygon Actions › Subtract Polygons From Selected (spec §4.5): `clicked` is subtracted from `base` –
/// ONE undo step "Subtract Polygon"; `clicked` itself is not changed. A piece of the base is its new outline, more
/// pieces are new pours, a `clicked` fully inside becomes a Polygon Cutout region. `Err` (nothing changed) when they
/// are on different layers, do not overlap, or nothing of the base would be left.
pub fn subtract(
    lb: &mut LoadedBoard,
    base: PolygonId,
    clicked: PolygonId,
    auto_repour: bool,
) -> Result<String, String> {
    let board = lb.board();
    let (Some(b0), Some(c0)) = (board.polygon(base), board.polygon(clicked)) else {
        return Err("the polygon pour is gone".to_string());
    };
    if base == clicked {
        return Err("click another polygon pour than the selected one".to_string());
    }
    if b0.layer != c0.layer {
        return Err(format!(
            "{} is on another layer than {} – nothing changed",
            c0.name, b0.name
        ));
    }
    if let Some(why) = outlines_refused(board, &[base, clicked]) {
        return Err(why);
    }
    let tol = tol_of(b0).min(tol_of(c0));
    if outline_ops::common_area(&b0.outline, &c0.outline, tol) <= 0.0 {
        return Err(format!(
            "{} does not overlap {} – nothing changed",
            c0.name, b0.name
        ));
    }
    let cut = outline_ops::subtract(&b0.outline, std::slice::from_ref(&c0.outline), tol);
    if cut.pieces.is_empty() {
        return Err(format!(
            "{} covers {} – nothing would be left of it; nothing changed",
            c0.name, b0.name
        ));
    }
    let area = outline_box(&b0.outline);
    let (base_name, cut_name) = (b0.name.clone(), c0.name.clone());
    let pieces = cut.pieces.clone();
    let (ids, cutouts) = lb.ed.edit_with("Subtract Polygon", move |b| {
        let (ids, cutouts) = put_pieces(b, base, &pieces);
        if auto_repour {
            repour_after(b, &ids, area);
        }
        (ids, cutouts)
    });
    finish(lb, auto_repour, &ids);
    let mut m = format!("Subtract Polygons From Selected: {cut_name} subtracted from {base_name}");
    if ids.len() > 1 {
        m.push_str(&format!(
            " – it is {} polygon pours now ({})",
            ids.len(),
            names(lb.board(), &ids)
        ));
    }
    if cutouts > 0 {
        m.push_str(&format!(
            "; {cutouts} polygon pour cutout(s) made where it lies inside"
        ));
    }
    tail(&mut m, cut.slivers, auto_repour);
    Ok(m)
}

// ----------------------------------------------------------------------------------------------------- explode

/// What one pour explodes into: copper regions (solid), tracks (hatched lattice / outline band) and arcs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Exploded {
    pub regions: Vec<tr_model::Shape>,
    pub tracks: Vec<(Point, Point, Coord)>,
    pub arcs: Vec<(Point, Coord, f64, f64, Coord)>,
    /// The first `border` tracks run along the pour's border (Q-121: the zone-box frame of a lattice, every track of
    /// an outline-only pour) – RefEDA marks them with head flag 0x0002 (N-051).
    pub border: usize,
}

fn in_copper(fill: &[tr_model::Shape], q: Point) -> bool {
    fill.iter()
        .any(|s| pour_edit::inside(&s.outer, q) && !s.holes.iter().any(|h| pour_edit::inside(h, q)))
}

/// Distance from `q` to the segment a–b.
fn seg_dist(q: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let (qx, qy) = ((q.x - a.x) as f64, (q.y - a.y) as f64);
    let l2 = dx * dx + dy * dy;
    let u = if l2 > 0.0 {
        ((qx * dx + qy * dy) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ((qx - u * dx).powi(2) + (qy - u * dy).powi(2)).sqrt()
}

/// The pieces of the segment a–b whose centre line runs inside the copper `fill`; an end where the copper stops is
/// pulled back until the round end of the track just reaches the copper edge: by `hw` where the edge is square to the
/// line, by `hw / sin θ` where it meets the line at the angle θ, and on until the end is `hw` from every copper edge
/// (R-Q-126: a 45° bar ending at a box edge reached 0.29·hw out of the copper). A piece shorter than 1 µm, or one
/// whose ends cannot keep `hw` from the edges, is no track.
fn clip_to_copper(fill: &[tr_model::Shape], a: Point, b: Point, hw: Coord) -> Vec<(Point, Point)> {
    let len = (b - a).len();
    if len <= 0.0 {
        return Vec::new();
    }
    // (t along a–b, sin of the angle between the line and the edge crossed there)
    let mut ts: Vec<(f64, f64)> = vec![(0.0, 1.0), (1.0, 1.0)];
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    for sh in fill {
        for ring in std::iter::once(&sh.outer).chain(sh.holes.iter()) {
            let pts = ring.flatten(tr_model::units::UNITS_PER_UM);
            let n = pts.len();
            for i in 0..n {
                let (p, q) = (pts[i], pts[(i + 1) % n]);
                let (ex, ey) = ((q.x - p.x) as f64, (q.y - p.y) as f64);
                let den = dx * ey - dy * ex;
                if den.abs() < 1e-9 {
                    continue;
                }
                let (fx, fy) = ((p.x - a.x) as f64, (p.y - a.y) as f64);
                let t = (fx * ey - fy * ex) / den;
                let u = (fx * dy - fy * dx) / den;
                if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
                    let el = (ex * ex + ey * ey).sqrt();
                    ts.push((t, (den.abs() / (len * el)).clamp(0.0, 1.0)));
                }
            }
        }
    }
    ts.sort_by(|x, y| x.0.total_cmp(&y.0));
    // crossings at one point (a vertex of the copper edge): the flatter edge decides the pull-back
    let mut merged: Vec<(f64, f64)> = Vec::with_capacity(ts.len());
    for (t, sn) in ts {
        match merged.last_mut() {
            Some(l) if (t - l.0).abs() * len < 1.0 => l.1 = l.1.min(sn),
            _ => merged.push((t, sn)),
        }
    }
    let at = |t: f64| {
        Point::new(
            a.x + (dx * t).round() as Coord,
            a.y + (dy * t).round() as Coord,
        )
    };
    // an edge flatter than 1:8 to the line runs along it rather than ending it: pulled back by 8·hw at most
    let back = |sn: f64| hw as f64 / sn.max(0.125) / len;
    // then on until the end is `hw` from every copper edge (a round hole or a corner beside the end is nearer than the
    // edge that stops the line)
    let rings: Vec<Vec<Point>> = fill
        .iter()
        .flat_map(|sh| std::iter::once(&sh.outer).chain(sh.holes.iter()))
        .map(|r| r.flatten(tr_model::units::UNITS_PER_UM))
        .collect();
    let edge_dist = |q: Point| -> f64 {
        let mut best = f64::MAX;
        for r in &rings {
            let n = r.len();
            for i in 0..n {
                best = best.min(seg_dist(q, r[i], r[(i + 1) % n]));
            }
        }
        best
    };
    let need = hw as f64 - (tr_model::units::UNITS_PER_UM / 2) as f64;
    let settle = |mut t: f64, dir: f64, limit: f64| -> Option<f64> {
        for _ in 0..40 {
            if (limit - t) * dir < 0.0 {
                return None;
            }
            let d = edge_dist(at(t));
            if d >= need {
                return Some(t);
            }
            t += dir * (hw as f64 - d + tr_model::units::UNITS_PER_UM as f64) / len;
        }
        None
    };
    let mut out = Vec::new();
    for w in merged.windows(2) {
        let ((mut t0, s0), (mut t1, s1)) = (w[0], w[1]);
        if !in_copper(fill, at((t0 + t1) / 2.0)) {
            continue;
        }
        let (lo, hi) = (t0, t1);
        if t0 > 0.0 {
            match settle(t0 + back(s0), 1.0, hi) {
                Some(t) => t0 = t,
                None => continue,
            }
        }
        if t1 < 1.0 {
            match settle(t1 - back(s1), -1.0, lo) {
                Some(t) => t1 = t,
                None => continue,
            }
        }
        // R-Q-126: a piece shorter than 1 µm (a perpendicular crossing of a copper bar pulled back at both ends) is
        // no track – the copper it would cover is left to [`uncovered`]
        if (t1 - t0) * len >= tr_model::units::UNITS_PER_UM as f64 && at(t0) != at(t1) {
            out.push((at(t0), at(t1)));
        }
    }
    out
}

/// The free primitives a poured pour explodes into (spec §4.6 + Q-109): a solid pour → its copper as regions (outer
/// clockwise, holes counter-clockwise); a hatched pour → TRACKS of the hatch width on the centre lines of the hatch
/// (the lattice and its border along the ZONE box – the outline clipped by the board edge clearance, cut-outs and
/// keep-outs, the box the pour engine anchors its hatch at, `tr_geom::pour::hatch_holes`) where they run in the copper
/// bars; an outline-only pour → the centre line of its outline band as tracks and arcs (an arc that leaves the copper
/// is cut into tracks). Q-126 / R-Q-126: copper wider than a bar (no whole hole fits there: along the box, the outline,
/// the remainder strip of a box that is no whole number of pitches) gets no track through it – it and every other
/// piece the tracks do not cover become free regions ([`uncovered`]), one per solid piece instead of slices.
pub fn exploded(board: &Board, p: &tr_model::Polygon) -> Exploded {
    // R-Q-126: the lattice is anchored at the zone box like the pour's (not the outline box: the board edge
    // clearance or a cut-out moves its corner, and the lines would run through the holes)
    let tol = tr_geom::model::pour_tol(p.settings.arc_tolerance);
    let zb = tr_geom::model::zone_of(board, p, tol).bbox;
    exploded_at(p, tr_model::Rect::new(zb.min, zb.max))
}

/// [`exploded`] with the lattice of a hatched pour anchored at the box `bb`.
fn exploded_at(p: &tr_model::Polygon, bb: tr_model::Rect) -> Exploded {
    let fill: Vec<tr_model::Shape> = p.fill.clone().unwrap_or_default();
    let mut e = Exploded::default();
    match p.settings.fill {
        tr_model::PourFill::Solid => {
            e.regions = fill
                .iter()
                .map(|s| tr_model::Shape {
                    outer: s.outer.cw(),
                    holes: s.holes.iter().map(|h| h.ccw()).collect(),
                })
                .collect();
        }
        tr_model::PourFill::Hatched {
            track_width,
            grid,
            hatch_45,
            lines,
        } => {
            let w = track_width.max(1);
            let hw = w / 2;
            let (x0, y0, x1, y1) = (bb.min.x + hw, bb.min.y + hw, bb.max.x - hw, bb.max.y - hw);
            let mut lines_v: Vec<(Point, Point)> = vec![
                (Point::new(x0, y0), Point::new(x1, y0)),
                (Point::new(x1, y0), Point::new(x1, y1)),
                (Point::new(x1, y1), Point::new(x0, y1)),
                (Point::new(x0, y1), Point::new(x0, y0)),
            ];
            let pitch = grid.max(w + 1);
            let diag = hatch_45 && lines == tr_model::HatchLines::Both;
            if diag {
                // bars between the diamond holes: dx + dy = (2i + 1)·q and dy − dx = (2j + 1)·q, q = pitch / √2
                let q = pitch as f64 / std::f64::consts::SQRT_2;
                let (wd, ht) = ((bb.max.x - bb.min.x) as f64, (bb.max.y - bb.min.y) as f64);
                let o = bb.min;
                let kmax = ((wd + ht) / q).ceil() as i64 + 1;
                for k in 0..=kmax {
                    let c = (2 * k + 1) as f64 * q;
                    // dx + dy = c, clipped to the box
                    let (xa, xb) = ((c - ht).max(0.0), c.min(wd));
                    if xa < xb {
                        lines_v.push((
                            Point::new(o.x + xa as Coord, o.y + (c - xa) as Coord),
                            Point::new(o.x + xb as Coord, o.y + (c - xb) as Coord),
                        ));
                    }
                }
                for k in -kmax..=kmax {
                    let c = (2 * k + 1) as f64 * q;
                    // dy − dx = c
                    let (xa, xb) = ((-c).max(0.0), (ht - c).min(wd));
                    if xa < xb {
                        lines_v.push((
                            Point::new(o.x + xa as Coord, o.y + (c + xa) as Coord),
                            Point::new(o.x + xb as Coord, o.y + (c + xb) as Coord),
                        ));
                    }
                }
            } else {
                if lines != tr_model::HatchLines::Horizontal {
                    let mut x = x0 + pitch;
                    while x < x1 {
                        lines_v.push((Point::new(x, y0), Point::new(x, y1)));
                        x += pitch;
                    }
                }
                if lines != tr_model::HatchLines::Vertical {
                    let mut y = y0 + pitch;
                    while y < y1 {
                        lines_v.push((Point::new(x0, y), Point::new(x1, y)));
                        y += pitch;
                    }
                }
            }
            // R-Q-126: the tracks run only in the bars – solid copper (where a disc wider than a crossing of two bars
            // fits: radius 3/4 of the bar width, a crossing holds w/√2) stops them, so it stays in one piece
            let bars = bar_copper(&fill, w * 3 / 4);
            for (k, (a, b)) in lines_v.into_iter().enumerate() {
                if k == 4 {
                    // Q-121: the four frame lines come first
                    e.border = e.tracks.len();
                }
                // R-Q-126: each line reaches a bar width past the box, so an end on the copper edge is a copper stop
                // (pulled back) and never a free line end
                let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
                let l = (dx * dx + dy * dy).sqrt().max(1.0);
                let (ex, ey) = (
                    (dx / l * w as f64).round() as Coord,
                    (dy / l * w as f64).round() as Coord,
                );
                let (a, b) = (
                    Point::new(a.x - ex, a.y - ey),
                    Point::new(b.x + ex, b.y + ey),
                );
                for (s, t) in clip_to_copper(&bars, a, b, hw) {
                    e.tracks.push((s, t, w));
                }
            }
            // Q-126: what the tracks do not cover (the solid copper, the corners beside track ends) becomes free
            // copper regions – for every hatch mode (a 90° box that is no whole number of pitches leaves a strip)
            e.regions = uncovered(&fill, &e.tracks);
        }
        tr_model::PourFill::None => {
            let w = p.settings.outline_width.max(1);
            let hw = w / 2;
            let tol = tr_model::units::UNITS_PER_UM;
            for c in tr_geom::outline_ops::grown(&p.outline, -hw, tol) {
                let n = c.vertices.len();
                for i in 0..n {
                    let v = c.vertices[i];
                    let next = c.vertices[(i + 1) % n].p;
                    match v.arc {
                        Some(arc) => {
                            let pts: Vec<Point> = std::iter::once(v.p)
                                .chain(tr_model::shape::arc_points(
                                    arc.center, v.p, next, arc.ccw, tol,
                                ))
                                .chain(std::iter::once(next))
                                .collect();
                            if pts.iter().all(|q| in_copper(&fill, *q)) {
                                let ang = |q: Point| {
                                    ((q.y - arc.center.y) as f64)
                                        .atan2((q.x - arc.center.x) as f64)
                                        .to_degrees()
                                        .rem_euclid(360.0)
                                };
                                let (s0, e0) = if arc.ccw {
                                    (ang(v.p), ang(next))
                                } else {
                                    (ang(next), ang(v.p))
                                };
                                let r = crate::route::file_len(
                                    (v.p - arc.center).len().round() as Coord
                                );
                                e.arcs.push((arc.center, r, s0, e0, w));
                            } else {
                                for seg in pts.windows(2) {
                                    for (s, t) in clip_to_copper(&fill, seg[0], seg[1], hw) {
                                        e.tracks.push((s, t, w));
                                    }
                                }
                            }
                        }
                        None => {
                            for (s, t) in clip_to_copper(&fill, v.p, next, hw) {
                                e.tracks.push((s, t, w));
                            }
                        }
                    }
                }
            }
        }
    }
    if matches!(p.settings.fill, tr_model::PourFill::None) {
        e.border = e.tracks.len();
    }
    e
}

/// Why [`exploded`] cannot take the pour `p` apart even on a board without far objects: the pour, the board shape or
/// its copper reaches farther than the polygon engine. `None` = it can.
fn copper_out_of_reach(board: &Board, p: &tr_model::Polygon) -> Option<String> {
    // every contour of the stored copper, holes too: `exploded` hands all of them to the engine
    let copper = p
        .fill
        .iter()
        .flatten()
        .flat_map(|s| std::iter::once(&s.outer).chain(&s.holes));
    let shape = tr_geom::reach::shape_hinders(board, p).then(|| board.outline());
    let own = std::iter::once(&p.outline).chain(copper);
    contours_refused(&p.name, own.chain(shape))
}

/// Why the copper of the hatched or outline-only pour `p` cannot be computed (it, the board shape, its copper or an
/// object in or beside it reaches farther than the polygon engine), `None` = it can. `left` = [`left_pours`].
fn out_of_reach(
    board: &Board,
    p: &tr_model::Polygon,
    left: &std::collections::BTreeMap<tr_model::PolygonId, tr_geom::reach::LeftWhy>,
) -> Option<String> {
    copper_out_of_reach(board, p).or_else(|| {
        left.contains_key(&p.id).then(|| {
            let far = tr_geom::reach::REACH_TEXT;
            format!("{} cannot be computed: an object in or beside it reaches farther than {far} – nothing changed", p.name)
        })
    })
}

/// Most of the hatch bars a save may lose beside a far object: a lattice at the right place leaves only bits at track
/// ends, one shifted across a direction leaves about half.
const MAX_BARS_LOST: f64 = 0.2;

/// The part of the hatch bars of `fill` that `tracks` leave uncovered, 0 to 1.
fn bars_lost(fill: &[tr_model::Shape], tracks: &[(Point, Point, Coord)], w: Coord) -> f64 {
    let area = |s: &[tr_model::Shape]| tr_geom::boolean::area(&to_bo(s));
    let bars = bar_copper(fill, w * 3 / 4);
    let all = area(&bars);
    if all <= 0.0 {
        return 0.0;
    }
    area(&uncovered(&bars, tracks)) / all
}

/// [`exploded`] for a pour with an object in or beside it that reaches farther than the polygon engine. The object may
/// have grown after the pour or come after it, and that moves the lattice: of the places the lattice can be at, the
/// one whose tracks cover the copper best. Refused when the tracks would lose more than [`MAX_BARS_LOST`] of the bars.
fn exploded_beside_far(board: &Board, p: &tr_model::Polygon) -> Result<Exploded, String> {
    let tr_model::PourFill::Hatched { track_width, .. } = p.settings.fill else {
        return Ok(exploded_at(p, p.outline.bbox()));
    };
    let fill = p.fill.as_deref().unwrap_or_default();
    let tries = tr_geom::reach_cut::lattice_boxes(board, p).into_iter();
    let tries = tries.map(|bb| {
        let e = exploded_at(p, bb);
        (bars_lost(fill, &e.tracks, track_width.max(1)), e)
    });
    let best = tries.min_by(|a, b| a.0.total_cmp(&b.0));
    match best {
        Some((lost, e)) if lost <= MAX_BARS_LOST => Ok(e),
        _ => Err(format!(
            "the hatch of {} cannot be found in its copper: an object in or beside it reaches farther than {}. Move \
             or delete the object, then repour",
            p.name,
            tr_geom::reach::REACH_TEXT
        )),
    }
}

/// Q-121 part 2: the board in the form a RefEDA file keeps it – a poured hatched / outline-only pour has its copper
/// as tracks carrying the pour (`Track::pour`, `polygon_fill`; border tracks `pour_outline`), the lattice / band of
/// [`exploded`], and no areas (N-051, measured: hatch tracks 0x000C, border 0x000E, no region). The tracks of any
/// poured pour that came from the file go (the pour is written anew). Copper the lattice tracks do not cover (the
/// solid pieces `exploded` gives as regions) is NOT saved – how RefEDA keeps such copper of a hatched pour is not
/// measured. `Ok(None)` = nothing to change. A poured hatched / outline-only pour that cannot be taken apart
/// ([`copper_out_of_reach`]) is refused with the reason: the engine would panic, and its copper cannot be written. Any
/// other far object is no reason to refuse by itself: a pour beside it keeps the copper it had, and its tracks are looked
/// for in that copper ([`exploded_beside_far`]).
pub fn file_form(board: &Board) -> Result<Option<Board>, String> {
    let poured: Vec<&tr_model::Polygon> = board
        .polygons()
        .iter()
        .filter(|p| p.fill.as_ref().is_some_and(|f| !f.is_empty()))
        .collect();
    let is_poured = |id: tr_model::PolygonId| poured.iter().any(|p| p.id == id);
    let hatch = |p: &tr_model::Polygon| !matches!(p.settings.fill, tr_model::PourFill::Solid);
    if !poured.iter().any(|p| hatch(p))
        && !board.tracks().iter().any(|t| t.pour.is_some_and(is_poured))
    {
        return Ok(None);
    }
    let mut b = tr_model::BoardBuilder::from_board(board.clone());
    let stale: Vec<tr_model::TrackId> = board
        .tracks()
        .iter()
        .filter(|t| t.pour.is_some_and(is_poured))
        .map(|t| t.id)
        .collect();
    for t in stale {
        b.remove(t);
    }
    let poured: Vec<_> = poured.into_iter().filter(|p| hatch(p)).collect();
    if let Some(why) = poured.iter().find_map(|p| copper_out_of_reach(board, p)) {
        return Err(why);
    }
    let tr_geom::reach::Pourable { board: near, left } = tr_geom::reach::pourable(board);
    for p in poured {
        let e = if left.contains_key(&p.id) {
            exploded_beside_far(board, p)?
        } else {
            exploded(&near, p)
        };
        if !e.arcs.is_empty() {
            return Err(format!(
                "the outline-only pour {} has arc edges – its border arcs cannot be saved yet (not measured, Q-121)",
                p.name
            ));
        }
        // on the file grid (RefEDA units, 1e-4 mil): what the writer stores is what the reopened board holds
        let snap = |q: Point| Point::new(crate::route::file_len(q.x), crate::route::file_len(q.y));
        for (k, (s, t, w)) in e.tracks.iter().enumerate() {
            let (s, t) = (snap(*s), snap(*t));
            if s == t {
                continue;
            }
            let id = b.add_track(p.layer, s, t, crate::route::file_len(*w), p.net);
            if let Some(x) = b.track_mut(id) {
                x.flags.polygon_fill = true;
                x.flags.pour_outline = k < e.border;
                x.pour = Some(p.id);
            }
        }
        if let Some(x) = b.polygon_mut(p.id) {
            x.fill = None;
            if let tr_model::PourFill::Hatched { track_width, .. } = x.settings.fill {
                // one TRACKWIDTH in the file holds the lattice's width and the outline width
                x.settings.outline_width = track_width;
            }
        }
    }
    Ok(Some(b.build()))
}

/// Model shapes → overlay shapes (chords of 1 µm).
fn to_bo(fill: &[tr_model::Shape]) -> tr_geom::boolean::Shapes {
    use tr_geom::boolean as bo;
    let tol = tr_model::units::UNITS_PER_UM;
    let ring =
        |c: &tr_model::Contour| -> Vec<bo::IP> { c.flatten(tol).into_iter().map(bo::ip).collect() };
    bo::normalize(
        fill.iter()
            .map(|s| {
                std::iter::once(ring(&s.outer))
                    .chain(s.holes.iter().map(ring))
                    .collect()
            })
            .collect(),
    )
}

/// Overlay shapes → model shapes (outer clockwise, holes counter-clockwise).
fn from_bo(rest: &tr_geom::boolean::Shapes) -> Vec<tr_model::Shape> {
    use tr_geom::boolean as bo;
    let to_contour = |r: &Vec<bo::IP>| {
        tr_model::Contour::from_points(r.iter().map(|q| bo::pt(*q)).collect::<Vec<Point>>())
    };
    rest.iter()
        .filter(|sh| !sh.is_empty() && sh[0].len() >= 3)
        .map(|sh| tr_model::Shape {
            outer: to_contour(&sh[0]).cw(),
            holes: sh[1..]
                .iter()
                .filter(|h| h.len() >= 3)
                .map(|h| to_contour(h).ccw())
                .collect(),
        })
        .collect()
}

/// The hatch bars of `fill` (R-Q-126): the copper minus its solid part, the opening by a disc of radius `r` (what
/// discs of radius `r` that lie inside the copper cover). A bar of width w and the crossing of two (w/√2) hold no disc
/// of radius 3w/4; copper where no whole hole fits does.
pub fn bar_copper(fill: &[tr_model::Shape], r: Coord) -> Vec<tr_model::Shape> {
    use tr_geom::boolean as bo;
    let copper = to_bo(fill);
    let round = bo::Join::Round(tr_model::units::UNITS_PER_UM);
    let opened = bo::offset(&bo::offset(&copper, -r, round), r, round);
    let solid = bo::intersection(&opened, &copper);
    from_bo(&bo::difference(&copper, &solid))
}

/// The copper of `fill` that the round-ended `tracks` leave uncovered (Q-126), as region shapes (outer clockwise,
/// holes counter-clockwise). Pieces thinner than 2 µm (the hatch bars' rounding to the 1 nm grid, the chords of the
/// track ends) are dropped by an opening of 1 µm.
pub fn uncovered(
    fill: &[tr_model::Shape],
    tracks: &[(Point, Point, Coord)],
) -> Vec<tr_model::Shape> {
    use tr_geom::boolean as bo;
    let tol = tr_model::units::UNITS_PER_UM;
    let copper = to_bo(fill);
    let bars: bo::Shapes = tracks
        .iter()
        .map(|(a, b, w)| {
            vec![bo::convex_round(&[*a, *b], *w as f64 / 2.0, tol, true)
                .into_iter()
                .map(bo::ip)
                .collect()]
        })
        .collect();
    let covered = bo::union_all(std::iter::once(&bars));
    let rest = bo::difference(&copper, &covered);
    let miter = bo::Join::Miter(0.1);
    let rest = bo::offset(&bo::offset(&rest, -tol, miter), tol, miter);
    from_bo(&rest)
}

/// Explode Selected Polygons To Free Primitives (spec §4.6, Q-109): every selected pour WITH copper becomes the free
/// primitives of [`exploded`] with its net and layer, the pour is removed; ONE undo step for the selection. Pours
/// without copper are kept and named; none with copper → refused. Returns the message and the new objects.
pub fn explode(lb: &mut LoadedBoard, sel: &[PolygonId]) -> Result<(String, Vec<ObjectId>), String> {
    let board = lb.board();
    let mut with: Vec<PolygonId> = Vec::new();
    let mut without: Vec<String> = Vec::new();
    for id in sel {
        let Some(p) = board.polygon(*id) else {
            continue;
        };
        if !p.shelved && p.fill.as_ref().is_some_and(|f| !f.is_empty()) {
            with.push(p.id);
        } else {
            without.push(p.name.clone());
        }
    }
    if with.is_empty() {
        return Err(if without.is_empty() {
            "select a poured polygon pour first".to_string()
        } else {
            format!(
                "{} has no copper (shelved or not poured) – nothing to explode",
                without.join(", ")
            )
        });
    }
    // a hatched or outline-only pour is taken apart by computing with its copper, a solid one is only copied
    let left = left_pours(board);
    for id in &with {
        let computed = |p: &&tr_model::Polygon| p.settings.fill != tr_model::PourFill::Solid;
        if let Some(why) = board
            .polygon(*id)
            .filter(computed)
            .and_then(|p| out_of_reach(board, p, &left))
        {
            return Err(why);
        }
    }
    let done = names(board, &with);
    let segments = with
        .iter()
        .filter_map(|id| board.polygon(*id))
        .filter(|p| p.settings.fill == tr_model::PourFill::Solid)
        .flat_map(|p| p.fill.iter().flatten())
        .any(|s| crate::region_segments::loses_arcs(&s.holes));
    let with2 = with.clone();
    let g = |q: Point| Point::new(crate::route::file_len(q.x), crate::route::file_len(q.y));
    let made: Vec<ObjectId> = lb
        .ed
        .edit_with("Explode Polygons To Free Primitives", move |b| {
            let mut out: Vec<ObjectId> = Vec::new();
            for id in &with2 {
                let Some(p) = b.board().polygon(*id).cloned() else {
                    continue;
                };
                let e = exploded(b.board(), &p);
                // every corner on the file grid (1 nm on a KiCad board, 1e-4 mil on a binary one), like the tracks: a region the writer can hold as it is
                // (Q-520: arcs in a hole become segments, the form the file has for them)
                let area = |c: &tr_model::Contour| c.len() >= 3 && c.signed_area().abs() >= 1.0;
                let regions = e.regions.iter().filter_map(|s| {
                    let (mut shape, _) = crate::region_segments::region_shape(&s.outer, &s.holes);
                    shape.holes.retain(area);
                    area(&shape.outer).then_some(shape)
                });
                for shape in regions {
                    out.push(
                        b.add_region(p.layer, shape, RegionKind::Copper, p.net)
                            .into(),
                    );
                }
                let gw = |w: Coord| crate::route::file_len(w);
                for (s, t, w) in e.tracks {
                    out.push(b.add_track(p.layer, g(s), g(t), gw(w), p.net).into());
                }
                for (c, r, s0, e0, w) in e.arcs {
                    out.push(b.add_arc(p.layer, g(c), r, s0, e0, gw(w), p.net).into());
                }
                b.remove(*id);
            }
            out
        });
    let count = |k: tr_model::ObjKind| {
        made.iter()
            .filter(|i| lb.board().kind_of(**i) == Some(k))
            .count()
    };
    let (nr, nt, na) = (
        count(tr_model::ObjKind::Region),
        count(tr_model::ObjKind::Track),
        count(tr_model::ObjKind::Arc),
    );
    let mut parts: Vec<String> = Vec::new();
    if nr > 0 {
        parts.push(format!("{nr} free region(s)"));
    }
    if nt > 0 {
        parts.push(format!("{nt} track(s)"));
    }
    if na > 0 {
        parts.push(format!("{na} arc(s)"));
    }
    let mut m = format!(
        "Explode Polygons To Free Primitives: {} polygon pour(s) ({done}) became {}",
        with.len(),
        if parts.is_empty() {
            "nothing".to_string()
        } else {
            parts.join(", ")
        }
    );
    if !without.is_empty() {
        m.push_str(&format!(
            "; kept, no copper to explode: {}",
            without.join(", ")
        ));
    }
    if segments {
        m.push_str(". ");
        m.push_str(&crate::region_segments::note("Free regions"));
    }
    Ok((m, made))
}

// ------------------------------------------------------------------------------------------------ the app glue

/// The slice waiting for its Confirm answer.
#[derive(Debug, Clone, PartialEq)]
pub struct SlicePending {
    pub doc: String,
    pub layer: Layer,
    pub path: Vec<Point>,
    pub width: Coord,
    pub question: String,
}

impl crate::TracetiumApp {
    /// The slice width in use (Tab › Width while slicing; start value [`SLICE_WIDTH_MIL`]).
    pub fn slice_width(&self) -> Coord {
        self.board_defaults
            .slice_width
            .unwrap_or(tr_model::units::mil(SLICE_WIDTH_MIL))
    }

    fn board_mut(&mut self, doc: &str) -> Option<&mut LoadedBoard> {
        match self.project.as_mut()?.boards.get_mut(doc) {
            Some(Ok(lb)) => Some(lb),
            _ => None,
        }
    }

    /// End of a slice path (right-click / Esc of Place › Slice Polygon Pour): the pours of `layer` it cuts apart are
    /// named in a Confirm window; a path that cuts nothing apart changes nothing and says so.
    pub fn slice_command(&mut self, doc: &str, layer: Layer, path: Vec<Point>) {
        let width = self.slice_width();
        let Some(lb) = self.board_mut(doc) else {
            return;
        };
        if !matches!(layer, Layer::Copper(_)) {
            self.messages.push(
                "Slice Polygon Pour: the current layer is not a copper layer – nothing changed"
                    .to_string(),
            );
            return;
        }
        let hits = slice_hits(lb.board(), layer, &path, width);
        if hits.is_empty() {
            let why = slice_miss(lb.board(), layer, &path, width);
            self.messages.push(why);
            return;
        }
        self.slice_pending = Some(SlicePending {
            doc: doc.to_string(),
            layer,
            path,
            width,
            question: slice_question(&hits),
        });
    }

    /// The Confirm window of a slice: Yes (Enter) cuts, No (Esc) changes nothing.
    pub(crate) fn slice_window(&mut self, ui: &mut egui::Ui) {
        let Some(pend) = self.slice_pending.clone() else {
            return;
        };
        let mut open = true;
        let mut answer = None;
        let dlg = crate::dialog_window(ui.ctx(), "Slice Polygon Pour")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos(egui::pos2(360.0, 220.0))
            .show(ui.ctx(), |ui| {
                ui.label(&pend.question);
                ui.horizontal(|ui| {
                    if ui.button("Yes").clicked() {
                        answer = Some(true);
                    }
                    if ui.button("No").clicked() {
                        answer = Some(false);
                    }
                });
                if !ui.ctx().egui_wants_keyboard_input()
                    && ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    answer = Some(true);
                }
            });
        crate::esc_closes(ui.ctx(), &dlg, &mut open);
        if !open || answer.is_some() {
            self.slice_pending = None;
        }
        if answer == Some(true) {
            let auto = !self.board_defaults.no_auto_repour;
            let m = self
                .board_mut(&pend.doc)
                .and_then(|lb| slice_apply(lb, pend.layer, &pend.path, pend.width, auto));
            self.messages.push(m.unwrap_or_else(|| {
                "Slice Polygon Pour: the pours changed meanwhile – nothing cut".to_string()
            }));
        } else if !open || answer == Some(false) {
            self.messages
                .push("Slice Polygon Pour: cancelled – nothing changed".to_string());
        }
    }

    /// Polygon Actions › Combine Selected Polygons on the board's selection (selection order decides who is kept).
    pub fn combine_polygons(&mut self, doc: &str) {
        let sel = self.selected_polygons(doc);
        let auto = !self.board_defaults.no_auto_repour;
        let Some(lb) = self.board_mut(doc) else {
            return;
        };
        match combine(lb, &sel, auto) {
            Ok((m, kept)) => {
                self.messages.push(m);
                if let Some(p) = self.project.as_mut() {
                    p.board_selection.insert(
                        doc.to_string(),
                        kept.into_iter().map(ObjectId::from).collect(),
                    );
                }
            }
            Err(why) => self
                .messages
                .push(format!("Combine Selected Polygons: {why}")),
        }
    }

    /// One click of Subtract Polygons From Selected.
    pub fn subtract_polygon(&mut self, doc: &str, base: PolygonId, clicked: PolygonId) {
        let auto = !self.board_defaults.no_auto_repour;
        let Some(lb) = self.board_mut(doc) else {
            return;
        };
        let m = match subtract(lb, base, clicked, auto) {
            Ok(m) => m,
            Err(why) => format!("Subtract Polygons From Selected: {why}"),
        };
        self.messages.push(m);
    }

    /// Explode Selected Polygons To Free Primitives on the board's selection; the regions become the selection.
    pub fn explode_polygons(&mut self, doc: &str) {
        let sel = self.selected_polygons(doc);
        let Some(lb) = self.board_mut(doc) else {
            return;
        };
        match explode(lb, &sel) {
            Ok((m, made)) => {
                self.messages.push(m);
                if let Some(p) = self.project.as_mut() {
                    p.board_selection.insert(doc.to_string(), made);
                }
            }
            Err(why) => self
                .messages
                .push(format!("Explode Polygons To Free Primitives: {why}")),
        }
    }
}
