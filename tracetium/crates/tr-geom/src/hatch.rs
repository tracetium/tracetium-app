//! Hatched pours as measured on RefEDA (Q-438, Q-485).
//!
//! A hatched pour is drawn with round-ended strokes of the line width `w`:
//!
//! * closed outlines: along the polygon edge itself (the copper reaches `w / 2` over it, [`drawn_outline`]) and
//!   around everything the pour keeps clear of, with the axis at clearance + `w / 2`;
//! * the grid lines on whole multiples of the pitch in board coordinates, from outline to outline. At 45° the
//!   pitch is measured across the lines.
//!
//! In terms of areas: with `S` the copper of the solid pour opened by `w / 2` (a stroke fits everywhere), the
//! copper is `S` without the grid cells, and the cells end `w` short of the edge of `S`.
//!
//! The spokes of a thermal relief are strokes from the land to the end of the gap. A spoke is whole or not there
//! (Q-449). Measured: with a foreign track across it, it stands as soon as the outlines around the land and around
//! the track just touch; with the end of a foreign track beside it, only the limits for two line widths. Both hold
//! when a spoke stands that keeps the clearance with its round end and meets an outline, see [`Relief`].
//!
//! A later pour that gives way to a hatched one sees its strokes: a hatched pour of the same net keeps the
//! clearance from the closed outlines only, on both sides of them, and runs on inside the grid; any other pour
//! stays out of the whole hatched area ([`hatched_obstacle`]).
use crate::board::{same_net, Part};
use crate::boolean::{self, Join, Shapes, GRID, IP};
use crate::dist::point_in_rings;
use crate::index::ObjId;
use crate::model::{copper_index, from_model, pour_opts};
use crate::pour::{
    connect_mode, is_sliver, rect_shapes, relief_ring, rings_of, Hatch, HatchLines, PadConnect,
    PourOpts,
};
use crate::range::{bounded_gap, grown_ring};
use crate::shape::{BBox, Coord, Pt, Shape, MM, NM, UM};
use crate::spoke_block::axis_end;
use crate::spokes::{land_spokes, SpokeLine};
use std::f64::consts::SQRT_2;
use tr_model::PourFill;

/// Seams between the tiles of a stored pour and the rounding of diagonal cells are closed by this much.
const SEAM: Coord = 10 * GRID;
/// Chord tolerance of hatched pours: their strokes are true arcs, so the arc approximation of the pour does not apply,
/// and a coarser one would shift the measured limits of the spokes (0.14 mil from the nearest measured case).
const STROKE_TOL: Coord = 1270 * NM;
/// How far a spoke may be from an outline and still meet it, and into a clearance and still keep it: rounding.
const TOUCH: Coord = UM;
/// Line widths of a damaged file end here (no board has such a line).
const MAX_LENGTH: Coord = 500 * MM;

/// The chord tolerance of a pour with settings `s`, `tol` unless it is hatched.
pub(crate) fn stroke_tol(s: &tr_model::PourSettings, tol: Coord) -> Coord {
    hatch_of(s).map_or(tol, |_| tol.min(STROKE_TOL))
}

/// How far from a change the strokes of a hatched pour can differ (0 for a solid pour): the opening and the cells look
/// one line width around them, a spoke its whole length, which is within the reach `pour` of the pour or, for a land with
/// a relief of its own, within 1 mm. (A longer one across a tile seam may be judged by a part of it. The margin does not
/// follow such reliefs, so that a pour kept up to date by edits is the same to the last digit as a new one.) Tile
/// margins use it.
pub(crate) fn stroke_reach(opts: &PourOpts, pour: Coord) -> Coord {
    opts.hatch.map_or(0, |h| h.line + pour.max(MM))
}

/// How much farther than its clearance an earlier hatched pour acts on this one: the inner side of its outline.
pub(crate) fn outline_reach(opts: &PourOpts) -> Coord {
    let widest = opts.hatched_pours.iter().map(|(_, h)| h.line).max();
    widest.map_or(0, |w| w.max(0) + 2 * opts.tol)
}

/// The hatched pours of the board that lie on the layer of `p` (sorted by id), see [`PourOpts::hatched_pours`].
pub(crate) fn hatched_pours(b: &tr_model::Board, p: &tr_model::Polygon) -> Vec<(ObjId, Hatch)> {
    let mut v: Vec<(ObjId, Hatch)> = b
        .polygons()
        .iter()
        .filter(|q| q.layer == p.layer && q.id != p.id)
        .filter_map(|q| Some((q.id.0, hatch_of(&q.settings)?)))
        .collect();
    v.sort_unstable_by_key(|(id, _)| *id);
    v
}

/// The hatch of a pour's settings; `None` for the other fill modes.
pub fn hatch_of(s: &tr_model::PourSettings) -> Option<Hatch> {
    let PourFill::Hatched {
        track_width,
        grid,
        hatch_45,
        lines,
    } = s.fill
    else {
        return None;
    };
    Some(Hatch {
        line: track_width.clamp(0, MAX_LENGTH),
        pitch: grid.max(0),
        diagonal: hatch_45,
        lines: match lines {
            tr_model::HatchLines::Both => HatchLines::Both,
            tr_model::HatchLines::Horizontal => HatchLines::Horizontal,
            tr_model::HatchLines::Vertical => HatchLines::Vertical,
        },
    })
}

/// The area the strokes of pour `p` can reach: the outline of a hatched pour is drawn on the polygon edge, so its
/// copper reaches half a line over it. `z` (the polygon) as it is for the other fill modes.
pub(crate) fn drawn_outline(z: Shapes, p: &tr_model::Polygon, tol: Coord) -> Shapes {
    match hatch_of(&p.settings) {
        Some(h) if h.line > 1 => boolean::offset(&z, h.line / 2, round(tol)),
        _ => z,
    }
}

fn round(tol: Coord) -> Join {
    Join::Round(tol.max(100))
}

/// The thermal relief of one land in a hatched pour.
pub(crate) struct Relief {
    /// The land with its gap.
    area: Shapes,
    land: Shapes,
    /// The spokes, each from inside the land to the end of the gap with a round end.
    spokes: Vec<Shapes>,
}

impl Relief {
    pub fn new(
        land: &Shape,
        gap: Coord,
        spoke_hw: Coord,
        lines: Vec<SpokeLine>,
        opts: &PourOpts,
    ) -> Self {
        let area = relief_ring(land, gap, opts.tol, true, opts.relief_shape);
        let land = boolean::to_polys(land, opts.tol, false);
        let spoke = |l: SpokeLine| {
            let end = axis_end(l, &area).filter(|_| spoke_hw > 0)?;
            let (a, b, hw) = (l.0, end, spoke_hw);
            Some(boolean::to_polys(
                &Shape::Capsule { a, b, hw },
                opts.tol,
                false,
            ))
        };
        Relief {
            spokes: lines.into_iter().filter_map(spoke).collect(),
            area,
            land,
        }
    }

    /// The land and the spokes that stand: nothing cuts into a standing spoke (`free`: what the pour may cover), and
    /// it meets the strokes `drawn` around it.
    fn copper(&self, free: &Shapes, drawn: &Shapes) -> Shapes {
        let mut out = self.land.clone();
        for s in &self.spokes {
            // only what is outside the land counts, but the copper overlaps the land: no crack along its edge
            let out_of_land = boolean::difference(s, &self.land);
            let cut = boolean::difference(&out_of_land, free);
            let cut = boolean::offset(&cut, -TOUCH / 2, Join::Miter(0.5));
            let near = boolean::offset(&out_of_land, TOUCH, Join::Miter(0.5));
            if cut.is_empty() && !boolean::intersection(&near, drawn).is_empty() {
                out.extend(s.iter().cloned());
            }
        }
        out
    }
}

/// The hatched copper of a pour. `free`: what the solid pour would be without any thermal relief; `cells`: the grid
/// cells ([`hatch_holes`]) of the region.
pub(crate) fn hatched_copper(
    free: &Shapes,
    reliefs: &[Relief],
    cells: &[Vec<IP>],
    line: Coord,
    opts: &PourOpts,
) -> Shapes {
    let tol = opts.tol;
    let base = if reliefs.is_empty() {
        free.clone()
    } else {
        boolean::difference(free, &boolean::union_all(reliefs.iter().map(|r| &r.area)))
    };
    // the axes of the strokes run inside `axes`, their copper is `drawn`; a strip as wide as the line holds a stroke,
    // also when chords make it a little narrower
    let hw = (line / 2 - tol / 2 - TOUCH).max(1);
    let axes = boolean::offset(&base, -hw, round(tol));
    let drawn = boolean::offset(&axes, hw, round(tol));
    let inner = boolean::offset(&axes, hw - line, round(tol));
    let cells: Shapes = cells.iter().map(|c| vec![c.clone()]).collect();
    let mut holes = boolean::intersection(&inner, &cells);
    holes.retain(|h| !is_sliver(h));
    // never more than the solid pour: the chords of the outward offset may pass its edge by the grid
    let out = boolean::union_minus_within(&drawn, &Vec::new(), &holes, &base);
    if reliefs.is_empty() {
        return out;
    }
    let boxes = boolean::shape_bboxes(free);
    let own: Vec<Shapes> = reliefs
        .iter()
        .map(|r| {
            // only what lies around the land
            let bb = boolean::shape_bboxes(&r.area)
                .into_iter()
                .reduce(|a, b| a.union(b));
            let Some(bb) = bb.map(|b| b.inflate(line + 2 * tol)) else {
                return Vec::new();
            };
            if !boxes.iter().any(|b| b.intersects(&bb)) {
                return Vec::new();
            }
            let near = |s: &Shapes| boolean::intersection_local(s, &rect_shapes(bb));
            r.copper(&near(free), &near(&out))
        })
        .collect();
    let own = boolean::intersection(&boolean::union_all(own.iter()), free);
    // where a clearance cuts into a land the rest can be thinner than the pour allows
    let h = opts.min_width.min(line) / 2;
    let own = match h {
        0 => own,
        _ => boolean::offset(&boolean::offset(&own, -h, Join::Miter(0.5)), h, round(tol)),
    };
    boolean::union(&out, &own)
}

/// Whether `hole` is a grid cell of `h` (or what the outlines leave of one): it lies in one cell and has part of its
/// edge on a grid line. A hole around an obstacle is bounded by an outline all around.
fn is_cell(hole: &[Pt], h: &Hatch) -> bool {
    let (g, hw) = (h.pitch as f64, h.line as f64 / 2.0);
    if h.pitch <= h.line || hole.len() < 3 {
        return false;
    }
    let eps = (2 * SEAM) as f64;
    let diagonal = h.diagonal && h.lines == HatchLines::Both;
    let axis = |k: usize| -> Vec<f64> {
        hole.iter()
            .map(|p| {
                let (x, y) = (p.x as f64, p.y as f64);
                match (diagonal, k) {
                    (true, 0) => (x + y) / SQRT_2,
                    (true, _) => (y - x) / SQRT_2,
                    (false, 0) => x,
                    (false, _) => y,
                }
            })
            .collect()
    };
    let mut on_line = false;
    for (k, off) in [(0, HatchLines::Horizontal), (1, HatchLines::Vertical)] {
        if h.lines == off {
            continue; // no lines across this axis
        }
        let v = axis(k);
        let (lo, hi) = v
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
        let c = ((lo + hi) / 2.0 / g).floor() * g;
        let (a, b) = (c + hw, c + g - hw);
        if lo < a - eps || hi > b + eps {
            return false;
        }
        // an edge, not a corner alone
        let n = v.len();
        on_line |= (0..n).any(|i| {
            let (p, q) = (v[i], v[(i + 1) % n]);
            let on = |w: f64| (p - w).abs() <= eps && (q - w).abs() <= eps;
            (on(a) || on(b)) && (hole[i] - hole[(i + 1) % n]).len() > 2.0 * eps
        });
    }
    on_line
}

/// The area inside the closed outlines of a hatched pour's copper, that is the copper with its grid cells filled.
pub fn filled_grid(copper: &Shapes, h: &Hatch) -> Shapes {
    // tiles of a stored pour are one area again
    let mut s = boolean::offset(&boolean::normalize(copper.clone()), SEAM, Join::Miter(0.5));
    for shape in &mut s {
        let mut k = 0;
        shape.retain(|ring| {
            k += 1;
            let r: Vec<Pt> = ring.iter().map(|p| boolean::pt(*p)).collect();
            k == 1 || !is_cell(&r, h)
        });
    }
    boolean::offset(
        &boolean::union_all([&s].into_iter()),
        -SEAM,
        Join::Miter(0.5),
    )
}

/// What this pour keeps clear of an earlier hatched pour `id` it does not connect to, grown by the clearance `cl`:
/// the band of its closed outlines for a hatched pour of the same net (`own`), its whole area for any other pour.
/// `None`: the object is no such pour.
pub(crate) fn hatched_obstacle(
    id: ObjId,
    part: &Part,
    own: bool,
    cl: Coord,
    opts: &PourOpts,
    qbb: BBox,
) -> Option<Shapes> {
    let k = opts
        .hatched_pours
        .binary_search_by_key(&id, |(i, _)| *i)
        .ok()?;
    let h = &opts.hatched_pours[k].1;
    if !matches!(part.shape, Shape::Polygon(_)) {
        return None;
    }
    // whole cells are needed to tell a cell from an outline
    let near = qbb.inflate(2 * h.pitch.max(h.line) + 2 * h.line);
    let copper = boolean::intersection(
        &boolean::to_polys(&part.shape, opts.tol, true),
        &rect_shapes(near),
    );
    let mut area = filled_grid(&copper, h);
    if own && opts.hatch.is_some() {
        let inside = boolean::offset(&area, -h.line, round(opts.tol));
        area = boolean::difference(&area, &inside);
    }
    Some(boolean::inflated_area(&area, bounded_gap(cl), opts.tol))
}

/// The strokes a hatched pour is drawn with: the axes of the closed outlines (closed rings) and the grid lines within
/// them, each as wide as the line of the hatch, and the spokes with their own width.
#[derive(Clone, Debug, Default)]
pub struct Strokes {
    pub outlines: Vec<Vec<Pt>>,
    pub grid: Vec<(Pt, Pt)>,
    pub spokes: Vec<(Pt, Pt, Coord)>,
}

/// [`Strokes`] of the hatched pour `p`, whose copper is `fill`. Empty for the other fill modes.
pub fn strokes(b: &tr_model::Board, p: &tr_model::Polygon, fill: &Shapes) -> Strokes {
    let mut out = Strokes::default();
    let Some(h) = hatch_of(&p.settings) else {
        return out;
    };
    let mut inside = filled_grid(fill, &h);
    let opts = pour_opts(b, p);
    let reliefs = reliefs_of(b, p, &opts);
    if !reliefs.is_empty() {
        let areas = boolean::union_all(reliefs.iter().map(|r| &r.area));
        inside = boolean::difference(&inside, &areas);
    }
    let rings: Vec<Vec<Vec<Pt>>> = fill.iter().map(|s| rings_of(s)).collect();
    for r in &reliefs {
        // a spoke that stands has copper in the middle of the gap
        let stands = |s: &&(Pt, Pt)| {
            let l = (s.1 - s.0).len().max(1.0);
            let k = 1.0 - r.gap as f64 / 2.0 / l;
            let at = |a: Coord, b: Coord| a + ((b - a) as f64 * k).round() as Coord;
            let q = Pt::new(at(s.0.x, s.1.x), at(s.0.y, s.1.y));
            rings.iter().any(|piece| point_in_rings(q, piece))
        };
        let standing = r.axes.iter().filter(stands);
        out.spokes.extend(standing.map(|s| (s.0, s.1, r.width)));
    }
    let axes = boolean::offset(&inside, -(h.line / 2).max(1), round(opts.tol));
    let mut edges: Vec<(Pt, Pt)> = Vec::new();
    for ring in axes.iter().flatten() {
        let mut r: Vec<Pt> = ring.iter().map(|p| boolean::pt(*p)).collect();
        edges.extend((0..r.len()).map(|i| (r[i], r[(i + 1) % r.len()])));
        // no stroke shorter than 1 µm
        let first = r[0];
        r.dedup_by(|b, a| (*b - *a).len() < UM as f64);
        while r.len() > 1 && (r[r.len() - 1] - first).len() < UM as f64 {
            r.pop();
        }
        if r.len() > 1 {
            out.outlines.push(r);
        }
    }
    if h.pitch <= 0 {
        return out;
    }
    let s = 1.0 / SQRT_2;
    let (across_x, across_y) = if h.diagonal && h.lines == HatchLines::Both {
        ((s, s), (-s, s))
    } else {
        ((1.0, 0.0), (0.0, 1.0))
    };
    if h.lines != HatchLines::Horizontal {
        out.grid.extend(lines_across(&edges, across_x, h.pitch));
    }
    if h.lines != HatchLines::Vertical {
        out.grid.extend(lines_across(&edges, across_y, h.pitch));
    }
    out
}

/// The thermal relief of one land and the axes of its spokes.
struct LandRelief {
    area: Shapes,
    axes: Vec<(Pt, Pt)>,
    width: Coord,
    gap: Coord,
}

/// The thermal reliefs pour `p` gives the lands of its net.
fn reliefs_of(b: &tr_model::Board, p: &tr_model::Polygon, opts: &PourOpts) -> Vec<LandRelief> {
    let Some(layer) = copper_index(p.layer, b.copper_count()) else {
        return Vec::new();
    };
    let of = |o: &crate::board::Obj| {
        let part = o.part_on(layer).filter(|q| !q.hole)?;
        let mode = connect_mode(o, layer, opts);
        let PadConnect::Thermal { gap, spoke_hw, .. } = mode else {
            return None;
        };
        let area = relief_ring(&part.shape, gap, opts.tol, true, opts.relief_shape);
        let lines = land_spokes(o, layer, &part.shape, mode, opts);
        let axes = lines
            .into_iter()
            .filter_map(|l| Some((l.0, axis_end(l, &area)?)))
            .collect();
        Some(LandRelief {
            area,
            axes,
            width: 2 * spoke_hw,
            gap,
        })
    };
    let g = from_model(b);
    g.iter()
        .filter(|o| same_net(o.net, p.net))
        .filter_map(of)
        .collect()
}

/// The parts of the lines `n`·p = k·`pitch` inside the even-odd area of `edges`.
fn lines_across(edges: &[(Pt, Pt)], (nx, ny): (f64, f64), pitch: Coord) -> Vec<(Pt, Pt)> {
    let pitch = pitch as f64;
    // (line, position along it)
    let mut cuts: Vec<(i64, f64)> = Vec::new();
    let at = |p: Pt| {
        let (x, y) = (p.x as f64, p.y as f64);
        (x * nx + y * ny, y * nx - x * ny)
    };
    for (a, b) in edges {
        let ((da, ta), (db, tb)) = (at(*a), at(*b));
        let (lo, hi) = (da.min(db), da.max(db));
        // half open, so that a corner on a line counts once
        let mut k = (lo / pitch).ceil() as i64;
        while (k as f64) * pitch < hi {
            let d = k as f64 * pitch;
            cuts.push((k, ta + (tb - ta) * (d - da) / (db - da)));
            k += 1;
        }
    }
    cuts.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let back = |k: i64, t: f64| {
        let d = k as f64 * pitch;
        Pt::new(
            (d * nx - t * ny).round() as Coord,
            (d * ny + t * nx).round() as Coord,
        )
    };
    cuts.chunk_by(|a, b| a.0 == b.0)
        .flat_map(|line| line.chunks_exact(2))
        .map(|c| (back(c[0].0, c[0].1), back(c[1].0, c[1].1)))
        .filter(|(a, b)| (*b - *a).len() >= UM as f64)
        .collect()
}

/// The grid cells of a pour's hatch that touch `region` of a zone with the box `zone`.
pub(crate) fn cells(h: Option<Hatch>, zone: BBox, region: BBox) -> Vec<Vec<IP>> {
    let min = Pt::new(zone.min.x.max(region.min.x), zone.min.y.max(region.min.y));
    let max = Pt::new(zone.max.x.min(region.max.x), zone.max.y.min(region.max.y));
    h.map_or_else(Vec::new, |h| hatch_holes(BBox { min, max }, &h))
}

/// The cells of the grid of `h` that touch `region`: the squares (strips for lines of one direction) between lines
/// `h.line` wide on the whole multiples of `h.pitch` in board coordinates. Every vertex is computed from the cell's
/// numbers alone, so tiles agree with the untiled pour.
pub fn hatch_holes(region: BBox, h: &Hatch) -> Vec<Vec<IP>> {
    let (line, g) = (h.line, h.pitch);
    let mut out = Vec::new();
    if g <= line || line < 0 || region.min.x > region.max.x || region.min.y > region.max.y {
        return out;
    }
    let ring = |p: [(Coord, Coord); 4]| grown_ring(p.map(|(x, y)| Pt::new(x, y)).to_vec());
    if h.diagonal && h.lines == HatchLines::Both {
        // cell (i, j) spans i·g … (i + 1)·g across one family of lines, j across the other; q = g / √2
        let q = g as f64 / SQRT_2;
        let hd = ((g - line) as f64 / SQRT_2).floor() as Coord; // half diagonal
        let num = |x: Coord, y: Coord| ((x + y) as f64 / q / 2.0, (y - x) as f64 / q / 2.0);
        let (i0, i1) = (
            num(region.min.x, region.min.y).0,
            num(region.max.x, region.max.y).0,
        );
        let (j0, j1) = (
            num(region.max.x, region.min.y).1,
            num(region.min.x, region.max.y).1,
        );
        for i in i0.floor() as i64 - 1..=i1.ceil() as i64 {
            for j in j0.floor() as i64 - 1..=j1.ceil() as i64 {
                let x = ((i - j) as f64 * q).round() as Coord;
                let y = ((i + j + 1) as f64 * q).round() as Coord;
                if BBox::around(Pt::new(x, y), hd, hd).intersects(&region) {
                    out.push(ring([(x, y - hd), (x + hd, y), (x, y + hd), (x - hd, y)]));
                }
            }
        }
        return out;
    }
    let half = line / 2;
    // the gaps between the lines across one axis; without such lines one gap over the whole region
    let gaps = |lo: Coord, hi: Coord, lined: bool| -> Vec<(Coord, Coord)> {
        if !lined {
            return vec![(lo - g, hi + g)];
        }
        (lo.div_euclid(g)..=hi.div_euclid(g))
            .map(|k| (k * g + half, (k + 1) * g - (line - half)))
            .collect()
    };
    let xs = gaps(
        region.min.x,
        region.max.x,
        h.lines != HatchLines::Horizontal,
    );
    let ys = gaps(region.min.y, region.max.y, h.lines != HatchLines::Vertical);
    for &(y0, y1) in &ys {
        for &(x0, x1) in &xs {
            out.push(ring([(x0, y0), (x1, y0), (x1, y1), (x0, y1)]));
        }
    }
    out
}
