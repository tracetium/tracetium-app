//! Where the spokes of a pour's thermal reliefs sit: at a fixed number of
//! angles, or one in the middle of every edge of the land ("Conductors Auto"
//! of a polygon connect rule, Q-438). Shared by the pour and the
//! starved-thermal check.
//!
//! Measured in RefEDA on 557 stored reliefs (Q-438):
//!
//! * an edge is a straight side or a quarter arc of the outline; its spoke
//!   runs along the middle of the edge, square to it, and turns with the land;
//! * an edge shorter than the conductor gets no spoke;
//! * with a Min Distance the longest edge comes first and an edge is added
//!   only when it is far enough from every chosen one – along the outline,
//!   between the middles, less the conductor width; equal is enough.

use crate::board::{Kind, Obj};
use crate::index::LayerId;
use crate::moved_spokes::moved_spokes;
use crate::pour::{anchor_of, PadConnect, PourOpts, ReliefShape, SpokeOrigin};
use crate::shape::*;
use std::f64::consts::{FRAC_1_SQRT_2, FRAC_PI_2, SQRT_2};

/// Start point and direction (radians, board frame) of one spoke.
pub(crate) type SpokeLine = (Pt, f64);

/// Min Distance of the land kinds with Conductors Auto (0 = no minimum);
/// `None` = the kind has a fixed number of spokes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AutoSpokes {
    pub pad: Option<Coord>,
    pub smd: Option<Coord>,
    pub via: Option<Coord>,
}

/// Angle of the first spoke of a relief whose rule says `angle_deg`: two
/// conductors at "90" lie at 0 and 180° (measured).
pub(crate) fn spoke_angle(spokes: u8, angle_deg: f64) -> f64 {
    if spokes == 2 && angle_deg == 90.0 {
        0.0
    } else {
        angle_deg
    }
}

/// The spokes of land `shape` of `o` under the relief `mode`
/// ([`crate::pour::connect_mode`]). A relief set on the land itself says
/// itself whether it has Conductors Auto; a shape without a measured answer
/// (custom outlines) keeps the fixed number.
pub(crate) fn land_spokes(
    o: &Obj,
    layer: LayerId,
    shape: &Shape,
    mode: PadConnect,
    opts: &PourOpts,
) -> Vec<SpokeLine> {
    let PadConnect::Thermal {
        spoke_hw,
        spokes,
        angle_deg,
        ..
    } = mode
    else {
        return Vec::new();
    };
    // a region that takes the pad's role has no points: they belong to the pad's own outline
    if o.connect.is_some() && !o.conductor_points.is_empty() {
        let moved = moved_spokes(shape, o.rot_deg, &o.conductor_points, spoke_hw);
        if let Some(lines) = moved {
            return lines;
        }
    }
    let (own, detail) = o.connect_on(layer);
    let auto = match o.kind {
        _ if own.is_some() => detail.auto,
        Kind::Via => opts.auto_spokes.via,
        Kind::Pad if o.smd => opts.auto_spokes.smd,
        Kind::Pad => opts.auto_spokes.pad,
        _ => None,
    };
    if let Some(edges) = auto.and_then(|min| edge_spokes(shape, o.rot_deg, spoke_hw, min)) {
        return edges;
    }
    let c = spoke_origin(o, shape, opts);
    spoke_lines(shape, c, angle_deg, spokes, spoke_hw, opts.relief_shape)
}

/// One edge of a land's outline.
struct Edge {
    len: f64,
    /// Middle of the edge along the outline.
    at: f64,
    /// Spoke start inside the land and direction in degrees, land frame.
    start: (f64, f64),
    dir: f64,
}

/// A round land narrower than this many conductor widths gets two spokes
/// instead of four (measured with a 10 mil conductor: two up to 15.4 mil,
/// four from 15.8 mil; other widths are not measured).
const ROUND_FOUR_SPOKES: f64 = 1.56;

/// Spokes by the land's edges; `None` = the outline has no measured answer.
/// `rot_deg` turns a round land, the other shapes carry their rotation.
pub(crate) fn edge_spokes(
    land: &Shape,
    rot_deg: f64,
    spoke_hw: Coord,
    min_distance: Coord,
) -> Option<Vec<SpokeLine>> {
    let width = 2.0 * spoke_hw as f64;
    let (c, rot, edges, outline) = land_edges(land, rot_deg)?;
    // lengths are computed: a unit of the boolean grid is no difference
    let slack = crate::boolean::GRID as f64;
    let mut order: Vec<&Edge> = edges.iter().filter(|e| e.len + slack >= width).collect();
    // longest first; edges of one length keep the outline's order
    order.sort_by(|a, b| b.len.total_cmp(&a.len));
    for same in order.chunk_by_mut(|a, b| a.len - b.len <= slack) {
        same.sort_by(|a, b| a.at.total_cmp(&b.at));
    }
    if let Shape::Circle { r, .. } = land {
        if 2.0 * (*r as f64) < ROUND_FOUR_SPOKES * width {
            order = order.into_iter().step_by(2).collect();
        }
    }
    let apart = |a: &Edge, b: &Edge| {
        let d = (a.at - b.at).abs();
        d.min(outline - d) - width + slack >= min_distance as f64
    };
    let mut chosen: Vec<&Edge> = Vec::new();
    for e in order {
        if min_distance <= 0 || chosen.iter().all(|x| apart(x, e)) {
            chosen.push(e);
        }
    }
    let (sn, cs) = rot.to_radians().sin_cos();
    Some(
        chosen
            .into_iter()
            .map(|e| {
                let (x, y) = e.start;
                let start = Pt::new(
                    c.x + (x * cs - y * sn).round() as Coord,
                    c.y + (x * sn + y * cs).round() as Coord,
                );
                (start, (e.dir + rot).to_radians())
            })
            .collect(),
    )
}

/// Centre, rotation, edges and outline length of a land.
fn land_edges(land: &Shape, rot_deg: f64) -> Option<(Pt, f64, Vec<Edge>, f64)> {
    // half extents, corner size, length of one corner, index of the first edge
    let (c, rot, hx, hy, k, corner, first) = match land {
        Shape::Circle { c, r } => (*c, rot_deg, *r, *r, *r, FRAC_PI_2 * *r as f64, 3),
        Shape::Capsule { a, b, hw } => {
            let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
            let c = Pt::new(a.x + (b.x - a.x) / 2, a.y + (b.y - a.y) / 2);
            let hx = hw + (dx.hypot(dy) / 2.0).round() as Coord;
            let rot = dy.atan2(dx).to_degrees();
            (c, rot, hx, *hw, *hw, FRAC_PI_2 * *hw as f64, 0)
        }
        Shape::Rect {
            c,
            hx,
            hy,
            rot_deg,
            corner,
        } => {
            let (k, len, first) = match corner {
                Corner::Sharp => (0, 0.0, 2),
                Corner::Round(r) => (*r, FRAC_PI_2 * *r as f64, 0),
                Corner::Chamfer(k) => (*k, SQRT_2 * *k as f64, 0),
            };
            (*c, *rot_deg, *hx, *hy, k, len, first)
        }
        Shape::Octagon { c, hx, hy, rot_deg } => {
            let k = Shape::octagon_leg(*hx, *hy);
            (*c, *rot_deg, *hx, *hy, k, SQRT_2 * k as f64, 0)
        }
        Shape::Arc { .. } | Shape::Polygon(_) => return None,
    };
    let (hx, hy, k) = (hx as f64, hy as f64, k as f64);
    let (side_x, side_y) = (2.0 * (hx - k), 2.0 * (hy - k));
    // a diagonal spoke's line crosses the long axis here, whatever the corner
    let (lx, ly) = ((hx - hy).max(0.0), (hy - hx).max(0.0));
    // counter-clockwise from the bottom side; `first` picks which of several
    // equally long edges is chosen first: a sharp rectangle starts with its
    // right side, an octagon with the bottom one (both measured), a round
    // land with its 45° arc
    let all = [
        (side_x, (0.0, 0.0), 270.0),
        (corner, (lx, -ly), 315.0),
        (side_y, (0.0, 0.0), 0.0),
        (corner, (lx, ly), 45.0),
        (side_x, (0.0, 0.0), 90.0),
        (corner, (-lx, ly), 135.0),
        (side_y, (0.0, 0.0), 180.0),
        (corner, (-lx, -ly), 225.0),
    ];
    let mut at = 0.0;
    let mut edges = Vec::with_capacity(all.len());
    for i in 0..all.len() {
        let (len, start, dir) = all[(first + i) % all.len()];
        // a side or corner the shape does not have
        if len > crate::boolean::GRID as f64 {
            edges.push(Edge {
                len,
                at: at + len / 2.0,
                start,
                dir,
            });
        }
        at += len;
    }
    Some((c, rot, edges, at))
}

/// Start point and direction (radians) of each relief spoke of land `pad`
/// whose spokes leave from `c` at `angle_deg + k·360°/n`: the ray from `c`,
/// or under [`ReliefShape::corner_spokes`] for a diagonal spoke of a
/// non-square rectangle the line through the rectangle's corner in that
/// direction, started `2 spoke_hw` (+ the corner size) inside the corner so
/// the channel's back edge lies in the land. Shared by the pour and the
/// starved-thermal check.
pub(crate) fn spoke_lines(
    pad: &Shape,
    c: Pt,
    angle_deg: f64,
    spokes: u8,
    spoke_hw: Coord,
    rs: ReliefShape,
) -> Vec<(Pt, f64)> {
    (0..spokes)
        .map(|k| {
            let a_deg = angle_deg + 360.0 * k as f64 / spokes as f64;
            let a = a_deg.to_radians();
            if rs.corner_spokes {
                if let Some(s) = corner_spoke_start(pad, a_deg, spoke_hw) {
                    return (s, a);
                }
            }
            (c, a)
        })
        .collect()
}

fn corner_spoke_start(pad: &Shape, a_deg: f64, spoke_hw: Coord) -> Option<Pt> {
    if let Shape::Capsule { a, b, .. } = pad {
        // the round end's centre lies on the line (measured on ovals, Q-438)
        let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let axis = dy.atan2(dx).to_degrees();
        // both ends are rounded to whole units, which turns the axis of a
        // slightly oval land the more the closer they are
        let rounding = (2.0 / dx.hypot(dy).max(1.0)).to_degrees().clamp(1e-6, 1.0);
        let rel = (a_deg - axis).rem_euclid(360.0);
        let diagonal = a != b && ((rel % 90.0) - 45.0).abs() <= rounding;
        let to_b = !(90.0..270.0).contains(&rel);
        return diagonal.then_some(if to_b { *b } else { *a });
    }
    let Shape::Rect {
        c,
        hx,
        hy,
        rot_deg,
        corner,
    } = pad
    else {
        return None;
    };
    if hx == hy {
        return None;
    }
    let rel = (a_deg - rot_deg).rem_euclid(360.0);
    if ((rel % 90.0) - 45.0).abs() > 1e-6 {
        return None;
    }
    let (sx, sy) = (
        rel.to_radians().cos().signum(),
        rel.to_radians().sin().signum(),
    );
    let csz = match corner {
        Corner::Sharp => 0,
        Corner::Round(r) | Corner::Chamfer(r) => *r,
    };
    // t = 2 hw: the back edge lies hw / √2 inside both pad edges (robust
    // against rounding on rotated pads)
    let t = (2 * spoke_hw + 2 * csz).max(1) as f64;
    let r2 = FRAC_1_SQRT_2;
    // local frame: start = corner − u·t, back edge = start ± n·hw
    let (lx, ly) = (sx * (*hx as f64 - t * r2), sy * (*hy as f64 - t * r2));
    let back = [
        (
            lx - sy * spoke_hw as f64 * r2,
            ly + sx * spoke_hw as f64 * r2,
        ),
        (
            lx + sy * spoke_hw as f64 * r2,
            ly - sx * spoke_hw as f64 * r2,
        ),
    ];
    let (ca, sa) = (rot_deg.to_radians().cos(), rot_deg.to_radians().sin());
    let w = |x: f64, y: f64| {
        Pt::new(
            c.x + (x * ca - y * sa).round() as Coord,
            c.y + (x * sa + y * ca).round() as Coord,
        )
    };
    if back
        .iter()
        .any(|&(x, y)| crate::dist::distance(pad, &Shape::Circle { c: w(x, y), r: 0 }) > 0.0)
    {
        return None;
    }
    Some(w(lx, ly))
}

/// Spoke channel length from `c`: past the farthest corner of the pad's
/// bbox `pb` and the relief ring (`2 gap + spoke_hw` beyond it). For `c`
/// at the bbox centre this is at least the old `max(w, h) + 2 gap + spoke_hw`
/// bound minus nothing that matters (the ring lies within `gap` of the bbox).
pub(crate) fn spoke_reach(pb: &BBox, c: Pt, gap: Coord, spoke_hw: Coord) -> Coord {
    let far = [pb.min.x, pb.max.x]
        .iter()
        .flat_map(|&x| {
            [pb.min.y, pb.max.y]
                .map(move |y| (((x - c.x) as f64).powi(2) + ((y - c.y) as f64).powi(2)).sqrt())
        })
        .fold(0.0, f64::max);
    let old = (pb.max.x - pb.min.x).max(pb.max.y - pb.min.y);
    (far.ceil() as Coord).max(old) + 2 * gap + spoke_hw
}

/// Where the spokes of object `o`'s land `shape` leave from: the pad anchor
/// for a custom pad shape under [`SpokeOrigin::Anchor`], else the shape's
/// own centre ([`spoke_centre`]). Shared by the pour and the starved-thermal
/// check.
pub(crate) fn spoke_origin(o: &Obj, shape: &Shape, opts: &PourOpts) -> Pt {
    match (opts.spoke_origin, o.anchor) {
        (SpokeOrigin::Anchor, Some(a)) => a,
        _ => spoke_centre(shape),
    }
}

/// Where relief spokes leave from: the pad centre; a polygon (custom pad
/// shape, RefEDA region linked to a pad) has no stored centre – its bbox
/// centre, not a boundary vertex (run 43; before, spokes started at the
/// first outline vertex). Shared by the pour and the starved-thermal check.
pub(crate) fn spoke_centre(s: &Shape) -> Pt {
    match s {
        Shape::Polygon(_) => {
            let pb = s.bbox();
            Pt::new(
                pb.min.x + (pb.max.x - pb.min.x) / 2,
                pb.min.y + (pb.max.y - pb.min.y) / 2,
            )
        }
        // an oval's spokes leave from its middle, not from one end
        Shape::Capsule { a, b, .. } => Pt::new(a.x + (b.x - a.x) / 2, a.y + (b.y - a.y) / 2),
        _ => anchor_of(s),
    }
}
