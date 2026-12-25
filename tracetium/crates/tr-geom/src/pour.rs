//! Copper pour (PROTOTYPE / feasibility spike for the 500 ms budget).
//!
//! Pipeline (single i_overlay pass for the big boolean, deterministic):
//! 1. obstacles = other-net objects on the layer inflated by their clearance
//!    (analytic Minkowski sum, circumscribed polygonization => never thinner
//!    than the rule), plus, for same-net pads in Thermal mode, the gap ring
//!    with pad and spoke channels cut out (small local boolean per pad);
//! 2. copper = zone − ⋃ obstacles      (one overlay, NonZero clip fill) –
//!    a spoke that an other-net obstacle reaches is left out (`spoke_block.rs`);
//! 3. optional min-width opening (offset −w/2 then +w/2);
//! 4. islands that touch no same-net object are removed (dead copper).
//!
//! Hatched fill = the zone first intersected with a hatch grid.

use crate::board::{same_net, GeomBoard, Kind, NetId, Obj};
use crate::boolean::{self, Join, Shapes, GRID, IP};
use crate::dist::point_in_rings;
use crate::drc::ClearanceRule;
use crate::edgegrid::{EdgeGrid, Nearest};
use crate::index::{LayerId, ObjId};
use crate::shape::*;
use crate::spoke_block::{spoke_reach_of, zone_edges, SpokeBlock};
use crate::spokes::{
    land_spokes, spoke_angle, spoke_centre, spoke_lines, spoke_reach, AutoSpokes, SpokeLine,
};
use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay::{Overlay, ShapeType};
use i_overlay::core::overlay_rule::OverlayRule;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PadConnect {
    Direct,
    Thermal {
        gap: Coord,
        spoke_hw: Coord,
        spokes: u8,
        angle_deg: f64,
    },
    None,
}

/// Frame of the relief spoke angle (probe P6, UNVERIFIED which one RefEDA
/// uses; [`crate::model::SPOKE_FRAME`] picks it for model pours).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpokeFrame {
    /// Spokes at `angle + k·360°/n` on the board axes, whatever the pad's
    /// rotation (tr-geom's behaviour up to run 48).
    #[default]
    Board,
    /// Spokes turn with the pad: `angle + pad rotation + k·360°/n`
    /// ([`Obj::rot_deg`], component rotation included).
    Pad,
}

/// Where the relief spokes of a custom pad shape (a region linked to a pad,
/// [`Obj::anchor`]) leave from (probe P5, UNVERIFIED which one RefEDA uses;
/// [`crate::model::SPOKE_ORIGIN`] picks it for model pours). Other objects
/// always use their own centre ([`spoke_centre`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpokeOrigin {
    /// The shape's bbox centre (tr-geom's behaviour since run 43).
    #[default]
    ShapeCentre,
    /// The pad's anchor position.
    Anchor,
}

/// What a thermal relief with zero spoke width (and at least one spoke)
/// means (probes L3 for planes / L3b for pours, UNVERIFIED which one RefEDA
/// uses; [`crate::model::POUR_ZERO_WIDTH_RELIEF`] and
/// [`crate::model::PLANE_ZERO_WIDTH_RELIEF`] pick it for model boards).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ZeroWidthRelief {
    /// A zero-width spoke is no spoke: the land sits in a closed relief ring,
    /// unconnected and reported as a starved thermal (behaviour up to run 50).
    #[default]
    Isolated,
    /// A zero-width relief is a direct connection (no ring, no spokes).
    Direct,
}

/// Relief geometry of rectangular lands (probe P6 / L3b, RefEDA answered
/// R20261105T2309; [`crate::model::RELIEF_SHAPE`] picks the RefEDA form for
/// model pours, the default is tr-geom's form up to run 58).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReliefShape {
    /// The air-gap ring of a SHARP rectangle is the rectangle grown by the gap
    /// with sharp corners (RefEDA), not the rounded Minkowski sum.
    pub sharp_ring: bool,
    /// A spoke at a diagonal (45° + k·90°) angle in the frame of a
    /// non-square rectangle runs along the line through the land's corner of
    /// that quadrant (RefEDA: spoke edges y = ±x ± (hx − hy + w/(2 cos 45°))
    /// in the pad frame), not through the centre. Other angles and other
    /// shapes keep the centre line.
    pub corner_spokes: bool,
}

impl ReliefShape {
    /// The form RefEDA pours (probes P6 / L3b).
    pub const REFEDA: ReliefShape = ReliefShape {
        sharp_ring: true,
        corner_spokes: true,
    };
}

/// Join of the erosion step of [`remove_necks`] (probe P1c(a), UNVERIFIED
/// which one RefEDA's neck removal matches; [`crate::model::NECK_EROSION`]
/// picks it for model pours). It only matters at concave copper corners:
/// `Miter` erodes them square (a bridge narrower than `2h` is cut flush with
/// the copper it joins, behaviour since run 45), `Round` is the exact
/// erosion by a disk (the opening keeps every `2h` disk that fits: a small
/// lens stub stays in a bridge mouth, more copper stays next to sharp
/// notches).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NeckErosion {
    #[default]
    Miter,
    Round,
}

/// What the pour does with a piece the neck removal leaves thinner than the
/// minimum width (probe P1d, UNVERIFIED; [`crate::model::THIN_PIECES`] picks
/// it for model pours): the flat tip cuts of a small acute piece (a
/// triangle just larger than the `2h` disk) can leave a hexagon / pentagon
/// in which no `2h` disk fits any more. `Keep` (behaviour since run 45)
/// leaves it; `Drop` removes such whole pieces ([`drop_thin_pieces`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThinPieces {
    #[default]
    Keep,
    Drop,
}

/// Spoke angle of each land kind (degrees); a connect rule stores one per
/// kind (Q-438).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReliefAngles {
    pub pad: f64,
    pub smd: f64,
    pub via: f64,
}

impl ReliefAngles {
    pub const fn all(deg: f64) -> Self {
        Self {
            pad: deg,
            smd: deg,
            via: deg,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PourOpts {
    /// Through-hole pad connection.
    pub connect: PadConnect,
    /// SMD pad connection.
    pub smd_connect: PadConnect,
    /// Via connection (vias usually Direct).
    pub via_connect: PadConnect,
    /// Spoke angle for per-pad thermal overrides (they carry none).
    pub relief_angles: ReliefAngles,
    /// Land kinds whose rule places the spokes by the land's edges.
    pub auto_spokes: AutoSpokes,
    /// Whether spoke angles are board-absolute or turn with the pad.
    pub spoke_frame: SpokeFrame,
    /// Spoke origin of custom pad shapes (bbox centre or the pad anchor).
    pub spoke_origin: SpokeOrigin,
    /// Meaning of a thermal relief with zero spoke width.
    pub zero_width: ZeroWidthRelief,
    /// Relief ring corners / diagonal spoke lines of rectangular lands.
    pub relief_shape: ReliefShape,
    /// `false`: same-net tracks, arcs, fills and regions keep the clearance
    /// of the zone net against itself instead of being poured over (RefEDA
    /// "don't pour over same net objects"); pads and vias still connect.
    pub pour_over_same_net: bool,
    /// `false`: the copper of OTHER same-net pours keeps the clearance like
    /// another net's copper ("Don't Pour Over Same Net Objects").
    pub pour_over_same_net_pours: bool,
    /// Minimum copper width; 0 disables the opening step.
    pub min_width: Coord,
    /// Erosion join of the opening step ([`remove_necks_with`]).
    pub neck_erosion: NeckErosion,
    /// Pieces the neck removal leaves thinner than `min_width` ([`ThinPieces`]).
    pub thin_pieces: ThinPieces,
    pub remove_islands: bool,
    /// Hatched fill; None = solid.
    pub hatch: Option<Hatch>,
    pub tol: Coord,
    /// Zone clearance override (`None` = clearance rule zone-net vs
    /// object-net): a minimum – the larger of it and the rule applies.
    pub clearance: Option<Coord>,
    /// Remove copper components smaller than this area (model units²); 0 = keep.
    pub min_island_area: f64,
    /// Objects ignored by this pour (sorted): the zone's own previous fill
    /// and the fills of pours poured after it (lower priority).
    pub skip: Vec<ObjId>,
}

impl Default for PourOpts {
    fn default() -> Self {
        Self {
            connect: PadConnect::Thermal {
                gap: 250 * UM,
                spoke_hw: 125 * UM,
                spokes: 4,
                angle_deg: 45.0,
            },
            smd_connect: PadConnect::Thermal {
                gap: 250 * UM,
                spoke_hw: 125 * UM,
                spokes: 4,
                angle_deg: 45.0,
            },
            via_connect: PadConnect::Direct,
            relief_angles: ReliefAngles::all(45.0),
            auto_spokes: AutoSpokes::default(),
            spoke_frame: SpokeFrame::Board,
            spoke_origin: SpokeOrigin::ShapeCentre,
            zero_width: ZeroWidthRelief::Isolated,
            relief_shape: ReliefShape::default(),
            pour_over_same_net: true,
            pour_over_same_net_pours: true,
            min_width: 0,
            neck_erosion: NeckErosion::Miter,
            thin_pieces: ThinPieces::Keep,
            remove_islands: true,
            hatch: None,
            tol: 5 * UM,
            clearance: None,
            min_island_area: 0.0,
            skip: Vec::new(),
        }
    }
}

/// A rule stand-in for the pour itself (zone vs object). Same-net objects
/// return None.
fn zone_obj(net: Option<NetId>, clearance: Option<Coord>) -> Obj {
    Obj {
        id: ObjId::MAX,
        kind: Kind::Pour,
        net,
        clearance,
        connect: None,
        connect_detail: Default::default(),
        conductor_points: Vec::new(),
        layer_connects: Default::default(),
        comp: None,
        pin: None,
        smd: false,
        rot_deg: 0.0,
        anchor: None,
        parts: Vec::new(),
    }
}

/// Zone to pour: polygons on the boolean grid plus their bbox (model units).
#[derive(Clone, Debug)]
pub struct Zone {
    pub shapes: Shapes,
    pub bbox: BBox,
}

impl Zone {
    pub fn from_poly(p: &Poly, tol: Coord) -> Zone {
        Zone::from_shapes(boolean::to_polys(&Shape::Polygon(p.clone()), tol, false))
    }
    pub fn from_shapes(shapes: Shapes) -> Zone {
        let pts: Vec<Pt> = shapes
            .iter()
            .flat_map(|s| s.iter().flatten())
            .map(|p| boolean::pt(*p))
            .collect();
        let bbox = if pts.is_empty() {
            BBox {
                min: Pt::new(0, 0),
                max: Pt::new(0, 0),
            }
        } else {
            BBox::of_points(&pts)
        };
        Zone { shapes, bbox }
    }
}

/// Pour connection mode of a same-net object on `layer`, the spoke angle in the board
/// frame ([`PourOpts::spoke_frame`]); a zero-width relief as
/// [`PourOpts::zero_width`] says.
pub(crate) fn connect_mode(o: &Obj, layer: LayerId, opts: &PourOpts) -> PadConnect {
    match connect_mode_raw(o, layer, opts) {
        PadConnect::Thermal {
            spoke_hw, spokes, ..
        } if spoke_hw <= 0 && spokes > 0 && opts.zero_width == ZeroWidthRelief::Direct => {
            PadConnect::Direct
        }
        PadConnect::Thermal {
            gap,
            spoke_hw,
            spokes,
            angle_deg,
        } if opts.spoke_frame == SpokeFrame::Pad && o.rot_deg != 0.0 => PadConnect::Thermal {
            gap,
            spoke_hw,
            spokes,
            angle_deg: angle_deg + o.rot_deg,
        },
        m => m,
    }
}

/// [`connect_mode`] with the angle as the rule / override states it.
fn connect_mode_raw(o: &Obj, layer: LayerId, opts: &PourOpts) -> PadConnect {
    let (own, detail) = o.connect_on(layer);
    match own {
        Some(PadConnect::Thermal {
            gap,
            spoke_hw,
            spokes,
            ..
        }) => PadConnect::Thermal {
            gap,
            spoke_hw,
            spokes,
            angle_deg: spoke_angle(
                spokes,
                match (detail.angle, o.kind) {
                    (Some(own), _) if own.is_finite() => own,
                    (_, Kind::Via) => opts.relief_angles.via,
                    (_, Kind::Pad) if o.smd => opts.relief_angles.smd,
                    _ => opts.relief_angles.pad,
                },
            ),
        },
        Some(c) => c,
        None => match o.kind {
            Kind::Pad if o.smd => opts.smd_connect,
            Kind::Pad => opts.connect,
            Kind::Via => opts.via_connect,
            Kind::Track | Kind::Arc | Kind::Fill | Kind::Region if !opts.pour_over_same_net => {
                PadConnect::None
            }
            Kind::Pour if !opts.pour_over_same_net_pours => PadConnect::None,
            _ => PadConnect::Direct,
        },
    }
}

/// Clearance between the zone and an other-net object: the rule, raised to
/// the zone's clearance override and the object's own override (`zrep`
/// carries the zone override, [`ClearanceRule::required`] takes the largest).
/// The override never lowers the rule – the DRC checks pour copper against
/// the rules, so a pour must not come closer (KiCad's zone clearance is a
/// minimum in the same way; found by `tests/online_props.rs`).
pub(crate) fn zone_clearance(
    rule: &dyn ClearanceRule,
    o: &Obj,
    zrep: &Obj,
    layer: LayerId,
    _opts: &PourOpts,
) -> Option<Coord> {
    rule.required(o, zrep, layer)
}

fn ring_of(p: &[Pt]) -> Vec<IP> {
    p.iter().map(|q| boolean::ip(*q)).collect()
}

pub fn hatch_grid(bb: BBox, line: Coord, pitch: Coord) -> Shapes {
    // grid = bbox minus square holes; built directly as one shape with holes
    let mut shape = vec![ring_of(&[
        bb.min,
        Pt::new(bb.max.x, bb.min.y),
        bb.max,
        Pt::new(bb.min.x, bb.max.y),
    ])];
    let hole = pitch - line;
    let mut y = bb.min.y + line;
    while y + hole <= bb.max.y {
        let mut x = bb.min.x + line;
        while x + hole <= bb.max.x {
            // CW hole
            shape.push(ring_of(&[
                Pt::new(x, y),
                Pt::new(x, y + hole),
                Pt::new(x + hole, y + hole),
                Pt::new(x + hole, y),
            ]));
            x += pitch;
        }
        y += pitch;
    }
    vec![shape]
}

/// Hatch pattern: lines `line` wide with period `pitch`, orthogonal or at 45°.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hatch {
    pub line: Coord,
    pub pitch: Coord,
    pub diagonal: bool,
    /// Which lines the pattern has: the full grid, or the parallel lines of
    /// one direction only (`diagonal` is ignored then).
    pub lines: HatchLines,
}

/// The lines of a [`Hatch`]: both directions (a grid), or one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HatchLines {
    #[default]
    Both,
    Horizontal,
    Vertical,
}

pub struct PourResult {
    pub copper: Shapes,
    pub obstacles: usize,
    pub islands_removed: usize,
}

/// Hatch holes (CCW squares, to be added as clip contours) of the hatch grid
/// anchored at `origin` (the zone bbox), restricted to those touching `region`.
/// Grid lines are `line` wide with period `pitch`; the grid border runs along
/// the origin bbox, so tiled and untiled pours produce the same holes.
pub fn hatch_holes(origin: BBox, region: BBox, h: &Hatch) -> Vec<Vec<IP>> {
    if h.diagonal && h.lines == HatchLines::Both {
        return hatch_holes_45(origin, region, h.line, h.pitch);
    }
    let (line, pitch) = (h.line, h.pitch);
    let hole = pitch - line;
    let mut out = Vec::new();
    if hole <= 0 || pitch <= 0 {
        return out;
    }
    let first = |o: Coord, r: Coord| -> Coord {
        // smallest k with o + line + k*pitch + hole > r
        let k = (r - o - line - hole).div_euclid(pitch);
        o + line + k.max(0) * pitch
    };
    // lines of one direction only: the holes are strips between the lines,
    // from border line to border line of the origin bbox (the border along
    // the bbox stays, like the grid's). A strip is the same in every tile,
    // so tiled and untiled pours agree.
    if h.lines != HatchLines::Both {
        let horizontal = h.lines == HatchLines::Horizontal;
        let (lo, hi, rlo, rhi) = if horizontal {
            (origin.min.y, origin.max.y, region.min.y, region.max.y)
        } else {
            (origin.min.x, origin.max.x, region.min.x, region.max.x)
        };
        let (a0, a1) = if horizontal {
            (origin.min.x + line, origin.max.x - line)
        } else {
            (origin.min.y + line, origin.max.y - line)
        };
        if a1 <= a0 {
            return out;
        }
        let mut v = first(lo, rlo);
        while v + hole <= hi - line && v < rhi {
            out.push(if horizontal {
                ring_of(&[
                    Pt::new(a0, v),
                    Pt::new(a1, v),
                    Pt::new(a1, v + hole),
                    Pt::new(a0, v + hole),
                ])
            } else {
                ring_of(&[
                    Pt::new(v, a0),
                    Pt::new(v + hole, a0),
                    Pt::new(v + hole, a1),
                    Pt::new(v, a1),
                ])
            });
            v += pitch;
        }
        return out;
    }
    let mut y = first(origin.min.y, region.min.y);
    while y + hole <= origin.max.y && y < region.max.y {
        let mut x = first(origin.min.x, region.min.x);
        while x + hole <= origin.max.x && x < region.max.x {
            out.push(ring_of(&[
                Pt::new(x, y),
                Pt::new(x + hole, y),
                Pt::new(x + hole, y + hole),
                Pt::new(x, y + hole),
            ]));
            x += pitch;
        }
        y += pitch;
    }
    out
}

/// 45° hatch: diamond holes (squares of side `pitch - line` turned 45°) on
/// the lattice origin.min + i·(q, q) + j·(−q, q), q = pitch/√2; only holes
/// that keep a `line` wide border inside `origin` are made (border along the
/// zone bbox, like the orthogonal hatch). Every vertex is computed from the
/// integer lattice indices alone, so tiles agree with the untiled pour.
fn hatch_holes_45(origin: BBox, region: BBox, line: Coord, pitch: Coord) -> Vec<Vec<IP>> {
    let mut out = Vec::new();
    if pitch <= line || pitch <= 0 || !region.intersects(&origin) {
        return out;
    }
    // holes lie inside `origin`: a window far larger adds only lattice points
    let region = BBox {
        min: Pt::new(
            region.min.x.max(origin.min.x),
            region.min.y.max(origin.min.y),
        ),
        max: Pt::new(
            region.max.x.min(origin.max.x),
            region.max.y.min(origin.max.y),
        ),
    };
    let q = pitch as f64 / std::f64::consts::SQRT_2;
    let hd = ((pitch - line) as f64 / std::f64::consts::SQRT_2).floor() as Coord; // half diagonal
    let o = origin.min;
    let centre = |i: i64, j: i64| {
        Pt::new(
            o.x + ((i - j) as f64 * q).round() as Coord,
            o.y + ((i + j) as f64 * q).round() as Coord,
        )
    };
    // lattice index range covering the region (+1 margin)
    let ij = |p: Pt| {
        let (dx, dy) = ((p.x - o.x) as f64 / q, (p.y - o.y) as f64 / q);
        ((dx + dy) / 2.0, (dy - dx) / 2.0)
    };
    let corners = [
        region.min,
        Pt::new(region.max.x, region.min.y),
        region.max,
        Pt::new(region.min.x, region.max.y),
    ];
    let (mut i0, mut i1, mut j0, mut j1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
    for c in corners {
        let (i, j) = ij(c);
        i0 = i0.min(i);
        i1 = i1.max(i);
        j0 = j0.min(j);
        j1 = j1.max(j);
    }
    let (i0, i1, j0, j1) = (
        i0.floor() as i64 - 1,
        i1.ceil() as i64 + 1,
        j0.floor() as i64 - 1,
        j1.ceil() as i64 + 1,
    );
    let inner = origin.inflate(-line);
    for i in i0..=i1 {
        for j in j0..=j1 {
            let c = centre(i, j);
            let hb = BBox::around(c, hd, hd);
            if hb.min.x < inner.min.x
                || hb.max.x > inner.max.x
                || hb.min.y < inner.min.y
                || hb.max.y > inner.max.y
            {
                continue;
            }
            if !hb.intersects(&region) {
                continue;
            }
            out.push(ring_of(&[
                Pt::new(c.x, c.y - hd),
                Pt::new(c.x + hd, c.y),
                Pt::new(c.x, c.y + hd),
                Pt::new(c.x - hd, c.y),
            ]));
        }
    }
    out
}

pub fn rect_shapes(b: BBox) -> Shapes {
    let b = boolean::in_range(b);
    vec![vec![ring_of(&[
        b.min,
        Pt::new(b.max.x, b.min.y),
        b.max,
        Pt::new(b.min.x, b.max.y),
    ])]]
}

/// Clearance obstacle of `part` grown by `cl`, as needed inside `qbb`. Big
/// areas (indexed cores: other pours' fills, planes) reaching outside `qbb`
/// are clipped to `qbb` before the offset: `qbb` extends at least the pour
/// reach (>= `cl`) beyond the poured subject, so every point of the area
/// within `cl` of the subject lies in `qbb` and the result is exact there –
/// a tile no longer offsets a whole board-sized fill.
pub(crate) fn obstacle(part: &crate::board::Part, cl: Coord, tol: Coord, qbb: BBox) -> Shapes {
    let cl = crate::range::bounded_gap(cl);
    let cb = part.core.core_bbox();
    let inside = cb.min.x >= qbb.min.x
        && cb.min.y >= qbb.min.y
        && cb.max.x <= qbb.max.x
        && cb.max.y <= qbb.max.y;
    if part.core.edges.is_some() && !inside && matches!(part.shape, Shape::Polygon(_)) {
        let base = boolean::to_polys(&part.shape, tol, true);
        let clipped = boolean::intersection(&base, &rect_shapes(qbb));
        if clipped.is_empty() {
            return clipped;
        }
        return boolean::inflated_area(&clipped, cl, tol);
    }
    boolean::inflated(&part.shape, cl, tol, true)
}

/// Pour obstacle of a copper text box ([`crate::model::TextCopper::Box`]):
/// RefEDA (probe T1) cuts the box grown by the clearance as a RECTANGLE in the
/// text frame (square corners), not a rounded offset. `None` for every other
/// part. Corners rounded outward (+1 nm) so the hole contains the true one.
pub fn text_box_obstacle(o: &Obj, part: &crate::board::Part, cl: Coord) -> Option<Shapes> {
    let cl = crate::range::bounded_gap(cl);
    let r = text_box_ring(o, part)?;
    let d = cl.max(0) as f64 + 1.0;
    let n = r.len();
    let unit = |a: Pt, b: Pt| {
        let (dx, dy) = ((a.x - b.x) as f64, (a.y - b.y) as f64);
        let l = dx.hypot(dy).max(1.0);
        (dx / l, dy / l)
    };
    let grown: Vec<Pt> = (0..n)
        .map(|i| {
            let (p, prev, next) = (r[i], r[(i + n - 1) % n], r[(i + 1) % n]);
            let (u, v) = (unit(p, prev), unit(p, next));
            Pt::new(
                p.x + (d * (u.0 + v.0)).round() as Coord,
                p.y + (d * (u.1 + v.1)).round() as Coord,
            )
        })
        .collect();
    Some(boolean::to_polys(
        &Shape::Polygon(crate::shape::Poly {
            outer: crate::range::clip_ring(grown),
            holes: vec![],
        }),
        UM,
        false,
    ))
}

/// The 4 corners of a text-box part (a `Kind::Text` part that is one
/// rectangle without holes – [`crate::model::text_obj`] in `Box` mode).
pub fn text_box_ring(o: &Obj, part: &crate::board::Part) -> Option<[Pt; 4]> {
    if o.kind != Kind::Text {
        return None;
    }
    let Shape::Polygon(p) = &part.shape else {
        return None;
    };
    if !p.holes.is_empty() || p.outer.len() != 4 {
        return None;
    }
    let r = [p.outer[0], p.outer[1], p.outer[2], p.outer[3]];
    // right angles (rounded corners: within a few nm of the box diagonal)
    let d = |a: Pt, b: Pt| ((a.x - b.x) as f64).hypot((a.y - b.y) as f64);
    let rect = (d(r[0], r[2]) - d(r[1], r[3])).abs() <= 4.0
        && (d(r[0], r[1]) - d(r[2], r[3])).abs() <= 4.0;
    rect.then_some(r)
}

/// Reach of a pour change: an object change can alter copper at most this far
/// outside the object's bbox (obstacle clearance or thermal gap, plus the
/// min-width opening and polygonization slack; an object at the far end of a
/// spoke takes the whole spoke).
pub fn pour_reach(rule: &dyn ClearanceRule, opts: &PourOpts) -> Coord {
    // a sharp ring reaches gap·√2 beyond a rotated land's corner
    let grow = |g: Coord| {
        if opts.relief_shape.sharp_ring {
            g + g / 2
        } else {
            g
        }
    };
    let gap = |m: PadConnect| {
        if let PadConnect::Thermal { gap, .. } = m {
            grow(gap)
        } else {
            0
        }
    };
    rule.max_rule()
        .max(opts.clearance.unwrap_or(0))
        .max(gap(opts.connect))
        .max(gap(opts.smd_connect))
        .max(gap(opts.via_connect))
        + [opts.connect, opts.smd_connect, opts.via_connect]
            .map(spoke_reach_of)
            .into_iter()
            .fold(0, Coord::max)
        + neck_reach(opts.min_width)
        + 2 * opts.tol
        + 2 * GRID
}

/// Smallest interior angle (degrees) of an acute tip that [`remove_necks`]
/// cuts flat; sharper tips keep the plain opening (their give-back would
/// reach farther than [`neck_reach`] – it grows like 1/sin(θ/2)).
pub const FLAT_TIP_MIN_DEG: f64 = 20.0;

/// How far the neck removal of min width `w` can change copper from where
/// the copper changed: the opening reaches `w`, a corner give-back up to
/// `h / sin(FLAT_TIP_MIN_DEG / 2)` = 2.88 `w` from its corner, and the
/// corner test looks 0.71 `w` around the disk centre – so 4 `w`. Tile
/// margins and pour reaches use it.
pub const fn neck_reach(min_width: Coord) -> Coord {
    4 * min_width
}

/// How far the thermal reliefs and closed gaps of the objects on `layer` that
/// carry their own (pad and via overrides, which [`pour_reach`] – options only
/// – does not know) reach: the largest gap and the longest spoke.
fn override_reach(board: &GeomBoard, layer: LayerId, sharp_ring: bool) -> Coord {
    let own = board
        .iter()
        .filter(|o| o.part_on(layer).is_some())
        .map(|o| o.connect_on(layer));
    let (gap, spoke) = own.fold((0, 0), |(g, s), c| match c {
        (Some(c @ PadConnect::Thermal { gap, .. }), _) => (g.max(gap), s.max(spoke_reach_of(c))),
        (Some(PadConnect::None), own) => (g.max(own.closed_gap.unwrap_or(0)), s),
        _ => (g, s),
    });
    spoke + if sharp_ring { gap + gap / 2 } else { gap }
}

/// [`pour_reach`] including the per-object relief overrides on `layer`.
pub fn pour_reach_on(
    board: &GeomBoard,
    layer: LayerId,
    rule: &dyn ClearanceRule,
    opts: &PourOpts,
) -> Coord {
    // the square hole of a rotated text box (probe T1) or sharp pad reaches up
    // to cl·√2 beyond the object's bbox
    let tb = if board
        .iter()
        .filter_map(|o| Some((o, o.part_on(layer)?)))
        .any(|(o, part)| {
            o.kind == Kind::Text || sharp_pad(o, part).is_some_and(|r| r % 90.0 != 0.0)
        }) {
        rule.max_rule() / 2
    } else {
        0
    };
    pour_reach(rule, opts) + tb + override_reach(board, layer, opts.relief_shape.sharp_ring)
}

/// Core of a pour restricted to `subject` (already clipped to the region of
/// interest; `zone` is all of it): obstacles from objects whose bbox touches `qbb`, one overlay,
/// hatch, min width. Returns the copper (islands NOT removed) and the ids of
/// same-net anchor objects in `qbb`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pour_core(
    board: &GeomBoard,
    layer: LayerId,
    net: Option<NetId>,
    zone: &Shapes,
    subject: &Shapes,
    hatch: &[Vec<IP>],
    qbb: BBox,
    rule: &dyn ClearanceRule,
    opts: &PourOpts,
    window: Option<BBox>,
) -> (Shapes, Vec<ObjId>, usize) {
    let zrep = zone_obj(net, opts.clearance);
    let mut ov = Overlay::new(1 << 12);
    ov.add_source(subject, ShapeType::Subject);
    // the result is subject − ∪ clips, so a clip only matters inside the
    // subject's bbox: clips outside it are dropped and their vertices far
    // outside it thinned (exact, see `trim_outside`)
    let sbox = boolean::shape_bboxes(subject)
        .into_iter()
        .reduce(|a, b| a.union(b));
    let tbox = sbox.map_or(qbb, |b| b.inflate(TRIM_MARGIN));
    let add_clip = |ov: &mut Overlay<i32>, shapes: Shapes| {
        for mut sh in shapes {
            if trim_outside(&mut sh, tbox) {
                ov.add_source(&sh, ShapeType::Clip);
            }
        }
    };
    for h in hatch {
        ov.add_contour(h, ShapeType::Clip);
    }
    let mut n_obs = 0;
    let mut anchors: Vec<ObjId> = Vec::new();
    let cand: Vec<ObjId> = crate::stage!(1, {
        let mut c: Vec<ObjId> = board.index.query_box(layer, qbb).collect();
        c.sort_unstable();
        c
    });
    let block = || SpokeBlock {
        board,
        layer,
        net,
        zrep: &zrep,
        zone,
        edges: zone_edges(zone, qbb.inflate(20 * UM)),
        rule,
        opts,
    };
    let mut spokes: Option<SpokeBlock> = None;
    crate::stage!(
        2,
        for id in cand {
            if opts.skip.binary_search(&id).is_ok() {
                continue;
            }
            let o = board.get(id).unwrap();
            let Some(part) = o.part_on(layer) else {
                continue;
            };
            let mode = connect_mode(o, layer, opts);
            let own = !part.hole && same_net(o.net, net);
            if own && mode != PadConnect::None {
                anchors.push(id);
            }
            if let (true, PadConnect::Thermal { gap, spoke_hw, .. }) = (own, mode) {
                let lines = land_spokes(o, layer, &part.shape, mode, opts);
                let lines =
                    spokes
                        .get_or_insert_with(block)
                        .standing(&part.shape, gap, spoke_hw, lines);
                add_clip(
                    &mut ov,
                    crate::stage!(
                        13,
                        relief_obstacle(
                            &part.shape,
                            gap,
                            spoke_hw,
                            &lines,
                            opts.tol,
                            opts.relief_shape
                        )
                    ),
                );
                n_obs += 1;
                continue;
            }
            let Some(cl) = kept_clearance(rule, o, part, &zrep, net, layer, opts) else {
                continue;
            };
            add_clip(
                &mut ov,
                measured_hole(o, part, cl, net, layer, opts, qbb)
                    .unwrap_or_else(|| crate::stage!(13, obstacle(part, cl, opts.tol, qbb))),
            );
            n_obs += 1;
        }
    );
    // the big boolean
    let mut copper = crate::stage!(3, ov.overlay(OverlayRule::Difference, FillRule::NonZero));
    if opts.min_width > 0 {
        let h = opts.min_width / 2;
        let (kept, cuts) = remove_necks_cuts(
            &copper,
            h,
            opts.tol,
            window,
            opts.neck_erosion,
            crate::model::CUSP_CUT,
        );
        copper = if opts.thin_pieces == ThinPieces::Drop {
            let kept = drop_thin_pieces(kept, h, opts.tol, window);
            crate::full_width::full_width_pieces(kept, &copper, &cuts, h, opts.tol, window)
        } else {
            kept
        };
    }
    (copper, anchors, n_obs)
}

/// Neck removal of the pour (min width `2h`), RefEDA's reading (probe P1,
/// run 45, DESIGN.md §7b addendum 3): the morphological opening (erode by
/// `h`, grow back round, ∩ copper) removes every place narrower than `2h`,
/// and then every convex corner the opening rounded is given back –
///
/// * interior angle θ ≥ 90°: the whole corner (the kite between the corner,
///   the two tangent points and the disk centre) – right-angle corners stay
///   sharp, the 50 × 50 mm square keeps its 2500 mm² exactly;
/// * θ < 90° (an acute tip): the part of the tip at least `2h` wide – the tip
///   is cut flat by a chord of length `2h` perpendicular to its bisector
///   (RefEDA: 45° tips cut by a 0.127 mm chord at 5 mil).
///
/// Only corners a disk of radius `h` fits into are treated (a corner of a
/// thin strip goes with the strip), see [`corner_patches`]. `window` (the
/// tile's subject rectangle): corners on or outside it are clip artefacts
/// of the tiling and get nothing back. Deterministic (integer booleans,
/// decisions from the integer copper); result ⊆ copper.
pub fn remove_necks(copper: &Shapes, h: Coord, tol: Coord, window: Option<BBox>) -> Shapes {
    remove_necks_with(copper, h, tol, window, crate::model::NECK_EROSION)
}

/// [`remove_necks`] with the erosion join given (probe P1c(a), see
/// [`NeckErosion`]).
pub fn remove_necks_with(
    copper: &Shapes,
    h: Coord,
    tol: Coord,
    window: Option<BBox>,
    erosion: NeckErosion,
) -> Shapes {
    remove_necks_cusps(copper, h, tol, window, erosion, crate::model::CUSP_CUT)
}

/// [`remove_necks_with`] with the curved-cusp flat cut chosen (probe P1b,
/// [`cusp_caps`]; [`crate::model::CUSP_CUT`] picks it for every pour).
pub fn remove_necks_cusps(
    copper: &Shapes,
    h: Coord,
    tol: Coord,
    window: Option<BBox>,
    erosion: NeckErosion,
    cusp_cut: bool,
) -> Shapes {
    remove_necks_cuts(copper, h, tol, window, erosion, cusp_cut).0
}

/// [`remove_necks_cusps`] and the straight cuts it made (acute tips and
/// cusp caps) – what [`crate::full_width`] judges the small pieces by.
pub fn remove_necks_cuts(
    copper: &Shapes,
    h: Coord,
    tol: Coord,
    window: Option<BBox>,
    erosion: NeckErosion,
    cusp_cut: bool,
) -> (Shapes, Shapes) {
    if h <= 0 || copper.is_empty() {
        return (copper.clone(), Vec::new());
    }
    let (out, tips) = remove_necks_once(copper, h, tol, window, erosion, cusp_cut);
    let out = settle_tips(out, &tips, h, tol, window, erosion, cusp_cut);
    (out, tips)
}

/// Second, local pass after the flat tip cuts (run 62, DESIGN §7b addendum
/// 23 – the junction class of neck sweep seeds 144 / 173 / 186): a tip cut
/// through the inscribed disk of a triangle or strip end barely larger than
/// the `2h` disk leaves a lobe next to the chord in which no `2h` disk fits
/// any more, still joined to other copper (a spur, not a whole thin piece).
/// Around every cluster of cut tips the neck removal runs once more on the
/// first result (clipped to the cluster's box + [`neck_reach`], corners at
/// the clip are no corners); every component it removes that meets the
/// tips' `TIP_SETTLE` · h neighbourhood and is more than polygonization
/// noise is taken away. Removal only – the first result is never regrown,
/// so there are no seams. Decisions are local to the tips (tiled = untiled
/// within the tile margins, see `neck_reach`).
fn settle_tips(
    out: Shapes,
    tips: &Shapes,
    h: Coord,
    tol: Coord,
    window: Option<BBox>,
    erosion: NeckErosion,
    cusp_cut: bool,
) -> Shapes {
    if tips.is_empty() || out.is_empty() {
        return out;
    }
    let zone = boolean::offset(tips, TIP_SETTLE * h, Join::Round(tol.max(100)));
    let reach = neck_reach(2 * h);
    let noise = 2 * tol + 10 * crate::shape::NM;
    let mut gone: Shapes = Vec::new();
    for z in &zone {
        let zb = BBox::of_points(&z[0].iter().map(|p| boolean::pt(*p)).collect::<Vec<_>>());
        let mut m = zb.inflate(reach);
        if let Some(w) = window {
            m = BBox {
                min: Pt::new(m.min.x.max(w.min.x), m.min.y.max(w.min.y)),
                max: Pt::new(m.max.x.min(w.max.x), m.max.y.min(w.max.y)),
            };
            if m.min.x >= m.max.x || m.min.y >= m.max.y {
                continue;
            }
        }
        // cheap pre-test: every cut edge of the zone's tips has a check disk
        // inside the remaining copper right behind its middle → no lobe
        let near = boolean::intersection(&out, &rect_shapes(zb.inflate(2 * h)));
        if tips
            .iter()
            .filter(|t| zb.intersects(&ring_box(&t[0])))
            .all(|t| tip_backed(&near, &t[0], h, tol))
        {
            continue;
        }
        let local = boolean::intersection(&out, &rect_shapes(m));
        if local.is_empty() {
            continue;
        }
        // only where the neck check finds a bridge / spur next to the tips
        // (a whole thin piece is `drop_thin_pieces`' business; corner
        // roundings at the chord ends are no sites and stay)
        let zs = vec![z.clone()];
        let sites: Vec<Pt> = crate::neck::neck_sites(&local, 2 * (h + tol), tol)
            .into_iter()
            .filter(|st| st.contacts > 0)
            .map(|st| st.at)
            .filter(|at| {
                !boolean::intersection(&zs, &rect_shapes(BBox::around(*at, GRID, GRID))).is_empty()
            })
            .collect();
        if sites.is_empty() {
            continue;
        }
        let (again, _) = remove_necks_once(&local, h, tol, Some(m), erosion, cusp_cut);
        let lost = boolean::difference(&local, &again);
        for piece in lost {
            let p = vec![piece];

            if boolean::offset(&p, -noise, Join::Miter(0.5)).is_empty() {
                continue;
            }
            // `at` is the residual's deepest point, which may lie on the
            // copper boundary (a bridge's side): a box of h / 4 around it
            if sites.iter().any(|at| {
                !boolean::intersection(&p, &rect_shapes(BBox::around(*at, h / 4, h / 4))).is_empty()
            }) {
                gone.extend(p);
            }
        }
    }
    if gone.is_empty() {
        return out;
    }
    let mut res = boolean::difference(&out, &gone);
    res.retain(|piece| !is_speck(piece) && !is_crumb(piece, h, tol, window));
    res
}

pub(crate) fn ring_box(r: &[IP]) -> BBox {
    BBox::of_points(&r.iter().map(|p| boolean::pt(*p)).collect::<Vec<_>>())
}

/// Whether every cut edge of the tip (or cusp cap) `tip` – an edge at least
/// h / 2 long with copper of `near` just beyond its middle – has a disk of
/// the neck check's radius inside `near` tangent to it there: then the
/// opening still reaches the cut and the tip leaves no lobe (only corner
/// roundings at the chord ends, which are no neck sites).
fn tip_backed(near: &Shapes, tip: &[IP], h: Coord, tol: Coord) -> bool {
    let n = tip.len();
    if n < 3 {
        return true;
    }
    let p: Vec<(f64, f64)> = tip
        .iter()
        .map(|q| {
            let q = boolean::pt(*q);
            (q.x as f64, q.y as f64)
        })
        .collect();
    let a2: f64 = (0..n)
        .map(|j| p[j].0 * p[(j + 1) % n].1 - p[(j + 1) % n].0 * p[j].1)
        .sum();
    let sgn = if a2 >= 0.0 { 1.0 } else { -1.0 };
    let rings: Vec<Vec<Pt>> = near
        .iter()
        .flatten()
        .map(|r| r.iter().map(|q| boolean::pt(*q)).collect())
        .collect();
    let r = crate::neck::check_radius(2 * (h + tol), tol);
    let hf = h as f64;
    for j in 0..n {
        let (a, b) = (p[j], p[(j + 1) % n]);
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let len = (dx * dx + dy * dy).sqrt();
        if len < hf / 2.0 {
            continue;
        }
        // outward normal of a CCW ring is (dy, −dx)
        let (nx, ny) = (sgn * dy / len, -sgn * dx / len);
        let m = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        let at = |d: f64| {
            Pt::new(
                (m.0 + nx * d).round() as Coord,
                (m.1 + ny * d).round() as Coord,
            )
        };
        if !point_in_rings(at(hf / 8.0), &rings) {
            continue;
        }
        let fits = |c: Pt| {
            let disk = vec![vec![ring_of(&crate::shape::circle_poly(c, r, tol, false))]];
            boolean::area(&boolean::difference(&disk, near)) <= (tol as f64 / GRID as f64).powi(2)
        };
        if !fits(at(r as f64 + 2.0 * tol as f64)) {
            return false;
        }
        // and in the corners at both chord ends (cut edge + the copper side
        // the tip's side continues): a junction there (sweep seed 186 case
        // 107) shows as a corner disk that does not fit
        let unit = |v: (f64, f64)| {
            let l = (v.0 * v.0 + v.1 * v.1).sqrt().max(1e-9);
            (v.0 / l, v.1 / l)
        };
        for (e, o, side) in [(a, b, p[(j + n - 1) % n]), (b, a, p[(j + 2) % n])] {
            let u1 = unit((o.0 - e.0, o.1 - e.1));
            let u2 = unit((e.0 - side.0, e.1 - side.1));
            let bis = unit((u1.0 + u2.0, u1.1 + u2.1));
            let cos = (u1.0 * u2.0 + u1.1 * u2.1).clamp(-1.0, 1.0);
            let sin_half = ((1.0 - cos) / 2.0).sqrt();
            if sin_half < 0.2 {
                return false;
            }
            let d = (r as f64 + 2.0 * tol as f64) / sin_half;
            if !fits(Pt::new(
                (e.0 + bis.0 * d).round() as Coord,
                (e.1 + bis.1 * d).round() as Coord,
            )) {
                return false;
            }
        }
    }
    true
}

/// How far (units of `h`) along a cusp's bisector from the middle of its
/// regrowth chain [`cusp_caps`] probes for copper (run 67).
const CUSP_PROBE: f64 = 0.1;

/// Neighbourhood of cut tips (units of `h`) whose lobes [`settle_tips`] may
/// take away.
pub const TIP_SETTLE: Coord = 4;

/// One pass of [`remove_necks_cusps`]: (copper, tips and cusp caps cut).
fn remove_necks_once(
    copper: &Shapes,
    h: Coord,
    tol: Coord,
    window: Option<BBox>,
    erosion: NeckErosion,
    cusp_cut: bool,
) -> (Shapes, Shapes) {
    let join = match erosion {
        NeckErosion::Miter => Join::Miter(0.5),
        NeckErosion::Round => Join::Round(tol.max(100)),
    };
    // run 73 (pour-level tiled sweep, `pour_props.rs` case 3): two holes of
    // one piece touching in a vertex leave two convex copper corners there
    // whose edges sit on different rings; `corner_patches` walks ring by ring
    // and saw a reflex vertex on each hole, so the opening's rounding stayed
    // – while a tile's clip happened to trace the same copper as one
    // figure-8 hole and gave the corners back. Re-traced the way
    // `split_pinched` does (copper on the left, tightest turn at a repeated
    // vertex), consecutive edges of a ring always bound copper between them
    let pinched;
    let copper = if boolean::has_pinch(copper) {
        pinched = boolean::split_pinched(copper.clone());
        &pinched
    } else {
        copper
    };
    // erode a copy without the overlay's 1–2 nm jogs: a jog that turns back
    // (a stair at a reflex vertex, left by the previous pass's ∩ copper)
    // gets a bevelled miter join reaching h into the copper, which cut the
    // root of strips just wider than 2h on a second pass (run 54). Run 56:
    // 4 nm (was 2) – a 3 nm back-turning jog at a reflex vertex (sweep seed
    // 24 case 35) survived 2 nm and notched the copper there. The result is
    // still ∩ copper, so the ≤ 4 nm shift is harmless
    let src = boolean::drop_micro(copper, MICRO_JOG);
    // NECK_SLACK (run 58): a strip exactly 2h wide stays, whatever the
    // offset rounding does to it
    let he = (h - NECK_SLACK).max(1);
    let mut eroded = crate::stage!(4, boolean::offset(&src, -he, join));
    // run 70 (tiled neck sweep seed 111 case 62): an eroded piece thinner
    // than SLIVER (a 0.5 nm × 372 µm needle where a strip is 2 he wide to
    // within the grid) is rounding, not a disk centre – the untiled erosion
    // lost it and a tile's kept it, and its regrowth gave back the whole
    // strip in that tile only
    eroded.retain(|piece| !is_sliver(piece));
    let opened = crate::stage!(5, boolean::offset(&eroded, he, Join::Round(tol.max(100))));
    crate::stage!(6, {
        let opened = boolean::drop_spikes(
            boolean::drop_slit_holes(opened, boolean::SLIT_WIDTH),
            2 * GRID,
        );
        let (patches, mut tips) =
            crate::stage!(14, corner_patches(copper, &opened, h, tol, window));
        if cusp_cut {
            let caps = crate::stage!(
                15,
                cusp_caps(copper, &src, &opened, &patches, &tips, h, window)
            );
            tips.extend(caps);
            tips.extend(crate::neck_tip::chain_cuts(copper, h, window));
        }
        // ((opened ∪ patches) \ tips) ∩ copper, one overlay (run 46; was
        // three). The final ∩ copper clips the re-grown boundary, which may
        // stand a fraction of a nm outside the original (offset vertex
        // rounding) – i.e. closer to an obstacle than the rule (opening ⊆
        // copper); the patches are clipped to the copper the same way
        // run 64 (neck sweep seeds 456 / 795): the overlay can leave a
        // zero-width hair in a ring (out to a tip and back, 1–2 nm apart) at
        // a void wedge's apex; it carries no copper, but every later erosion
        // (the neck check, a second pass) cuts a capsule of radius h around
        // it – drop such spikes here
        let mut out = crate::stage!(
            16,
            boolean::drop_spikes(
                boolean::union_minus_within(&opened, &patches, &tips, copper),
                5 * GRID
            )
        );
        // overlay specks (run 55, extra-seed sweep: 3-vertex pieces 2–6 nm
        // across where a patch or tip edge grazes the opening) are no copper
        out.retain(|piece| !is_speck(piece) && !is_crumb(piece, h, tol, window));
        (out, tips)
    })
}

/// [`remove_necks`] erodes by `h − NECK_SLACK` (run 58, sweep seed 166 case
/// 53: a strip 2h − 0.3 nm wide – a channel at exactly the min width on the
/// grid – survived the first pass's erosion by rounding and vanished in the
/// second; a legal min-width channel must not depend on offset rounding).
/// Strips down to 2h − 6 nm are kept (run 70: an eroded piece thinner than
/// [`SLIVER`] is dropped, so narrower ones go whatever the rounding).
pub const NECK_SLACK: Coord = 5 * crate::shape::NM;

/// Overlay jogs (grid units) [`remove_necks`] drops from the copper it
/// erodes (run 54: 2, run 56: 4).
pub const MICRO_JOG: i64 = 4;

/// Largest bbox side, in grid units, of an overlay speck [`remove_necks`]
/// drops (run 55: 4 nm; run 57: 1 µm – sweep seed 29 case 59 left a 3-vertex
/// speck 6 nm tall that `drop_thin_pieces` removed while the neck check
/// ignores it as noise). Every real piece after neck removal holds a 2h
/// disk or is a flat-cut piece ≥ 1 h across
/// ([`crate::neck::THIN_PIECE_MIN_SIDE`]).
pub const SPECK: i64 = 1000;

/// A whole piece smaller in area than the neck check's noise² (run 66,
/// neck sweep seed 1251 case 43 Round: a 2.5 × 1.6 µm triangle left where a
/// patch grazed the opening at 15 mil – above [`SPECK`], ignored by the
/// check as noise, but dropped by [`drop_thin_pieces`], so `Keep` and `Drop`
/// disagreed about copper nobody wants). Such crumbs hold no copper of any
/// width; with a `window` only pieces strictly inside it (a clip fragment
/// of a larger piece is no crumb).
fn is_crumb(piece: &[Vec<boolean::IP>], h: Coord, tol: Coord, window: Option<BBox>) -> bool {
    let Some(outer) = piece.first().filter(|o| !o.is_empty()) else {
        return true;
    };
    let nz = crate::neck::noise(crate::neck::check_radius(2 * h, tol), tol) as f64;
    if boolean::area(&vec![piece.to_vec()]) >= nz * nz {
        return false;
    }
    let bb = ring_box(outer);
    window.is_none_or(|w| {
        bb.min.x > w.min.x && bb.min.y > w.min.y && bb.max.x < w.max.x && bb.max.y < w.max.y
    })
}

/// A whole piece whose outer ring's mean width (2 · area / perimeter) is
/// below [`SLIVER`] grid units.
pub(crate) fn is_sliver(piece: &[Vec<boolean::IP>]) -> bool {
    let Some(outer) = piece.first().filter(|o| o.len() >= 3) else {
        return true;
    };
    let n = outer.len();
    let (mut a2, mut per) = (0i128, 0f64);
    for j in 0..n {
        let (p, q) = (outer[j], outer[(j + 1) % n]);
        a2 += p.x as i128 * q.y as i128 - q.x as i128 * p.y as i128;
        per += ((q.x as f64 - p.x as f64).powi(2) + (q.y as f64 - p.y as f64).powi(2)).sqrt();
    }
    per > 0.0 && (a2.unsigned_abs() as f64) / per < SLIVER as f64
}

pub(crate) fn is_speck(piece: &[Vec<boolean::IP>]) -> bool {
    let Some(outer) = piece.first() else {
        return true;
    };
    let (mut x0, mut y0, mut x1, mut y1) = (i64::MAX, i64::MAX, i64::MIN, i64::MIN);
    for q in outer {
        (x0, y0, x1, y1) = (
            x0.min(q.x as i64),
            y0.min(q.y as i64),
            x1.max(q.x as i64),
            y1.max(q.y as i64),
        );
    }
    if outer.is_empty() || (x1 - x0).max(y1 - y0) <= SPECK {
        return true;
    }
    // a hair: mean width 2·area / perimeter below SLIVER (run 58, sweep seed
    // 72 case 35: a 1 nm × 217 µm sliver between a patch and the opening)
    let n = outer.len();
    let (mut a2, mut per) = (0i128, 0f64);
    for j in 0..n {
        let (p, q) = (outer[j], outer[(j + 1) % n]);
        a2 += p.x as i128 * q.y as i128 - q.x as i128 * p.y as i128;
        per += ((q.x as f64 - p.x as f64).powi(2) + (q.y as f64 - p.y as f64).powi(2)).sqrt();
    }
    per > 0.0 && (a2.unsigned_abs() as f64) / per < SLIVER as f64
}

/// Mean width (grid units) below which a whole piece [`remove_necks`] leaves
/// is an overlay sliver, not copper (run 58).
pub const SLIVER: i64 = 4;

/// Largest bbox side, in units of `h`, of a piece [`drop_thin_pieces`] may
/// drop. It keeps the decision local: a piece that meets a tile and is at
/// most 6 h across lies strictly inside the tile's margin rectangle
/// (`neck_reach` = 8 h), so every tile that sees it sees all of it and
/// decides alike (tiled == untiled). Thin pieces come from flat tip cuts of
/// pieces just larger than the `2h` disk, ~2–4 h across.
pub const THIN_PIECE_SPAN: Coord = 6;

/// Probe P1d's `Drop` answer: remove every whole piece of `copper` (after
/// [`remove_necks`]) in which no disk of the neck check's radius
/// ([`crate::neck::check_radius`] of `2h`, a little under `h`: the
/// polygonization band) fits – exactly the whole pieces the neck check
/// reports, so a strip exactly `2h` wide stays and whose bbox is at most
/// [`THIN_PIECE_SPAN`] · h across. With a `window` (the tile's margin
/// rectangle) a piece must lie strictly inside it – a piece touching the
/// window is a clip fragment of a larger one. Pieces are otherwise
/// untouched (no re-normalization), output order = input order.
pub fn drop_thin_pieces(copper: Shapes, h: Coord, tol: Coord, window: Option<BBox>) -> Shapes {
    if h <= 0 {
        return copper;
    }
    // the neck check's radius (run 55: was `h − tol`, which dropped pieces
    // whose largest disk lies between the two radii – no neck site, so a
    // `Drop` pour removed copper the check accepts; extra-seed sweep)
    let r = crate::neck::check_radius(2 * h, tol);
    copper
        .into_iter()
        .filter(|piece| {
            let Some(outer) = piece.first().filter(|o| !o.is_empty()) else {
                return false;
            };
            let bb = BBox::of_points(&outer.iter().map(|p| boolean::pt(*p)).collect::<Vec<_>>());
            if !crate::full_width::is_small_inside(&bb, h, window) {
                return true;
            }
            if (bb.max.x - bb.min.x).min(bb.max.y - bb.min.y) < 2 * r {
                return false;
            }
            // eroded as the neck check sees it (run 57, sweep seed 45 case
            // 103: a round blob whose largest disk is within nm of `r` kept
            // a 50 nm core raw but none after `neck::clean`'s collinear-vertex
            // drop – a site the `Drop` pour left)
            let core = boolean::offset(
                &crate::neck::clean(vec![piece.clone()]),
                -r,
                Join::Round(tol.max(100)),
            );
            // and with a real core, as the check's opening takes it (run 60,
            // sweep seed 130 case 112: a flat-cut piece whose core is a
            // 0.45 µm sliver read as a spur in the check and stayed here)
            core.iter().any(|c| !crate::neck::is_noise_core(c, r, tol))
        })
        .collect()
}

/// Angle noise allowed at the [`FLAT_TIP_MIN_DEG`] test (degrees): a tip of
/// exactly 20° (a drawn angle) is cut flat in every tile. Run 68, tiled neck
/// sweep (`NECK_TILED_SEED`): the generator's integer-degree triangles put
/// 20° tips on the threshold, and a tile measured an arm toward its clip
/// vertex (rounded to the grid, ~1.3 mm away) instead of the triangle's far
/// vertex – sin(θ/2) 2.6e-8 above sin 10° in the tile, below it untiled, so
/// one cut the tip flat and the other kept the plain opening (2426 µm² at
/// 5 mil). Arms are ≥ h / sin(θ/2) ≥ 2.8 w long, so 1 nm rounding moves θ
/// by < 3e-4° at w ≥ 5 mil; the threshold sits 0.01° below the drawn value.
const FLAT_TIP_EPS_DEG: f64 = 0.01;

/// cos of the interior angle below which a corner counts as acute
/// (−0.0115°: well above the angle noise of 1 nm rounding on µm arms).
const RIGHT_ANGLE_EPS: f64 = 2e-4;
/// A corner arm's direction is taken from its first vertex at least this
/// many grid units from the corner (closer ones are 1–2 nm stairs).
const ARM_DIR_MIN: f64 = 4.0;
/// Farther arm vertices may stray this many grid units from the arm's line
/// (overlay vertex rounding; polygonized arcs stray by µm and end the arm).
const ARM_EPS: f64 = 3.0;
/// An arm may fall this many grid units short of the length its corner
/// needs (run 58, sweep seed 30 case 97 Round: the second pass found the
/// arm ending at the first pass's tangent point 0.3 nm short of h and
/// rounded a right angle the first pass had kept).
const ARM_SLACK: f64 = 2.0;

/// The corner patches of [`remove_necks`] for the copper `copper`: (areas
/// given back, acute tips taken away – the tip before its `2h` chord, part
/// of which the round opening would keep near the tip's sides).
///
/// Corners are taken from the copper itself, not from its erosion: the
/// copper of a tile equals the untiled copper exactly (integer overlay)
/// while the eroded copper differs by offset rounding, so every decision
/// here is the same in every tile that sees the corner. A convex vertex `v`
/// with interior angle θ is a corner when
///
/// * both its arms are long enough (tangent points of the disk for
///   θ ≥ 90°, the chord ends `h / sin(θ/2)` from `v` for acute tips) – a
///   corner on an arc's chords keeps the plain opening; an arm is the
///   maximal straight run of edges from `v` (run 47: overlay output splits
///   straight edges with 1–2 nm stairs, which used to fail this test),
/// * θ ≥ [`FLAT_TIP_MIN_DEG`] and the corner is not nearly straight; it is
///   acute (flat cut) only below 90° − 0.0115° ([`RIGHT_ANGLE_EPS`]: rotated
///   right angles must stay right angles),
/// * no other copper edge (one not on an arm or within `tol` of an arm's
///   line) comes within [`DISK_FIT`] · h of the disk centre `c`, and none
///   meets the kite `v`, tangent points, `c` shrunk by [`KITE_EPS`] (the
///   disk and the patch lie in the corner; run 53, was "within 1.42 h of
///   `c` or crossing `v`–`c`"), and
/// * `v` lies strictly inside `window` (tile clip corners are no corners).
fn corner_patches(
    copper: &Shapes,
    opened: &Shapes,
    h: Coord,
    tol: Coord,
    window: Option<BBox>,
) -> (Shapes, Shapes) {
    use rstar::primitives::{GeomWithData, Line};
    use rstar::{PointDistance, AABB};
    let hf = h as f64;
    let g = GRID as f64;
    let min_sin_half = ((FLAT_TIP_MIN_DEG - FLAT_TIP_EPS_DEG) / 2.0)
        .to_radians()
        .sin();
    let mut out: Shapes = Vec::new();
    let mut tips: Shapes = Vec::new();
    let push = |dst: &mut Shapes, quad: &[(f64, f64)]| {
        let mut r: Vec<IP> = quad
            .iter()
            .map(|&(x, y)| boolean::ip(Pt::new(x.round() as Coord, y.round() as Coord)))
            .collect();
        // CCW for the union
        let m = r.len();
        let a2: i128 = (0..m)
            .map(|j| {
                let (p, q) = (r[j], r[(j + 1) % m]);
                p.x as i128 * q.y as i128 - q.x as i128 * p.y as i128
            })
            .sum();
        if a2 == 0 {
            return;
        }
        if a2 < 0 {
            r.reverse();
        }
        dst.push(vec![r]);
    };
    // copper edges tagged with their piece (index into `copper`)
    // (uniform grids, run 76: existence / winding queries only, same
    // selections as the rstar trees they replace – `edgegrid`)
    let mut tree: Option<EdgeGrid<usize>> = None;
    let mut otree: Option<EdgeGrid<()>> = None;
    let piece_bbs: std::cell::OnceCell<Vec<Option<BBox>>> = std::cell::OnceCell::new();
    let fp = |p: Pt| [p.x as f64, p.y as f64];
    // longest arm any corner needs (acute tip at FLAT_TIP_MIN_DEG: h / sin(θ/2))
    let arm_cap = hf / min_sin_half + 2.0 * g;
    // (unit direction, length, ring steps to the far vertex)
    let arm = |ring: &[IP], i: usize, step: usize, cap: f64| -> Option<((f64, f64), f64, usize)> {
        let n = ring.len();
        let v = boolean::pt(ring[i]);
        let (vx, vy) = (v.x as f64, v.y as f64);
        let mut far: Option<(f64, f64, f64)> = None; // unit direction, length
        let mut kfar = 0;
        for k in 1..n {
            let p = boolean::pt(ring[(i + k * step) % n]);
            let (dx, dy) = (p.x as f64 - vx, p.y as f64 - vy);
            let dist = dx.hypot(dy);
            match far {
                None => {
                    if dist >= ARM_DIR_MIN * g {
                        far = Some((dx / dist, dy / dist, dist));
                        kfar = k;
                    }
                }
                Some((ex, ey, len)) => {
                    let perp = (ex * dy - ey * dx).abs();
                    let proj = ex * dx + ey * dy;
                    // the direction is known to ± ARM_EPS over `len`; or,
                    // for a farther vertex, the current far end lies within
                    // 2 · ARM_EPS of the line to it (both ends may stray) (run 57, sweep seed 42 case
                    // 46: a 2 nm stair at the tangent point 1 h down a side
                    // tilted the short arm's direction so the side's far
                    // vertex 23 h on missed the cone by nm, the arm ended at
                    // 1.000006 h < h / tan(θ/2) and a second pass rounded a
                    // right angle the first had kept)
                    let cone = perp <= ARM_EPS * g * (1.0 + proj.max(0.0) / len);
                    let back =
                        dist > len && (dx * ey - dy * ex).abs() * len / dist <= 2.0 * ARM_EPS * g;
                    if !(cone || back) || proj < -ARM_EPS * g {
                        break;
                    }
                    if proj > len {
                        far = Some((dx / dist, dy / dist, dist));
                        kfar = k;
                    }
                }
            }
            if far.is_some_and(|f| f.2 >= cap) {
                break;
            }
        }
        far.map(|(ex, ey, len)| ((ex, ey), len, kfar))
    };
    for (piece, ring) in copper
        .iter()
        .enumerate()
        .flat_map(|(k, p)| p.iter().map(move |r| (k, r)))
    {
        let n = ring.len();
        if n < 3 {
            continue;
        }
        for i in 0..n {
            let v = boolean::pt(ring[i]);
            if let Some(w) = window {
                if v.x <= w.min.x || v.x >= w.max.x || v.y <= w.min.y || v.y >= w.max.y {
                    continue;
                }
            }
            // the corner's arms: maximal straight runs (run 47) – overlay
            // output splits a straight edge where other boundaries met it
            // (the opening's tangent points, 1–2 nm stairs), and a split arm
            // used to fail the length test (and its far part counted as
            // another edge near the disk centre)
            let Some((back, la, kb)) = arm(ring, i, n - 1, arm_cap) else {
                continue;
            };
            let Some((fwd, lb, kf)) = arm(ring, i, 1, arm_cap) else {
                continue;
            };
            let (u1, u2) = ((-back.0, -back.1), fwd);
            // left turn = convex corner (outer rings CCW, holes CW: copper on the left)
            if u1.0 * u2.1 - u1.1 * u2.0 <= 1e-9 {
                continue;
            }
            let cphi = (u1.0 * u2.0 + u1.1 * u2.1).clamp(-1.0, 1.0);
            let sin_half = ((1.0 + cphi) / 2.0).sqrt();
            let cos_half = ((1.0 - cphi) / 2.0).sqrt();
            if sin_half < min_sin_half || sin_half <= 0.0 {
                continue;
            }
            let d = hf / sin_half;
            // nearly straight (arc chords): the opening leaves < 1 grid unit
            if d - hf < g {
                continue;
            }
            let tan_half = sin_half / cos_half;
            // a right angle stays a right angle under 1 nm vertex rounding
            // (rotated rectangles: ±1e-5 rad); the flat cut of an acute tip
            // takes h² that a 90° corner keeps, so the cut needs a margin
            let acute = cphi < -RIGHT_ANGLE_EPS;
            let need = if acute { d } else { hf / tan_half };
            // ARM_SLACK: a tangent point the previous pass's kite left is the
            // arm's end, rounded to the grid (run 58)
            if la < need - ARM_SLACK * g || lb < need - ARM_SLACK * g {
                continue;
            }
            // inward bisector, disk centre, perpendicular
            let (bx, by) = (u2.0 - u1.0, u2.1 - u1.1);
            let bl = bx.hypot(by);
            let w = (bx / bl, by / bl);
            let vf = (v.x as f64, v.y as f64);
            let c = (vf.0 + d * w.0, vf.1 + d * w.1);
            let t = tree.get_or_insert_with(|| {
                let lines: Vec<GeomWithData<Line<[f64; 2]>, usize>> = copper
                    .iter()
                    .enumerate()
                    .flat_map(|(k, p)| p.iter().map(move |c| (k, c)))
                    .filter(|(_, c)| c.len() >= 2)
                    .flat_map(|(k, c)| {
                        (0..c.len()).map(move |i| {
                            GeomWithData::new(
                                Line::new(
                                    fp(boolean::pt(c[i])),
                                    fp(boolean::pt(c[(i + 1) % c.len()])),
                                ),
                                k,
                            )
                        })
                    })
                    .collect();
                EdgeGrid::new(lines)
            });
            let vv = fp(v);
            // edges of the arms (on either arm's line, on its side of v)
            let on_arm = |q: [f64; 2], e: (f64, f64), len: f64| {
                let (dx, dy) = (q[0] - vv[0], q[1] - vv[1]);
                let proj = e.0 * dx + e.1 * dy;
                (e.0 * dy - e.1 * dx).abs() <= ARM_EPS * g * (1.0 + proj.max(0.0) / len)
                    && proj >= -ARM_EPS * g
            };
            let adjacent = |l: &Line<[f64; 2]>| {
                l.from == vv
                    || l.to == vv
                    || (on_arm(l.from, back, la) && on_arm(l.to, back, la))
                    || (on_arm(l.from, fwd, lb) && on_arm(l.to, fwd, lb))
            };
            // the disk fits: no other edge within DISK_FIT · h of its centre
            // (run 53; was 1.42 h – an arc the opening made at a neighbouring
            // corner then refused this corner in a second pass, neck_props
            // seed 116 with round erosion)
            let rf = hf * if acute { ACUTE_DISK_FIT } else { DISK_FIT };
            // edges within the polygonization band `tol` of an arm's line
            // (on its side of v) count as the arm here: the opening cuts
            // sub-band ledges just past a tangent point, and the step it
            // leaves stands < h from c in the next pass
            let band = (tol as f64).max(ARM_EPS * g);
            let near_line = |q: [f64; 2], e: (f64, f64)| {
                let (dx, dy) = (q[0] - vv[0], q[1] - vv[1]);
                (e.0 * dy - e.1 * dx).abs() <= band && e.0 * dx + e.1 * dy >= -ARM_EPS * g
            };
            let banded = |l: &Line<[f64; 2]>| {
                (near_line(l.from, back) && near_line(l.to, back))
                    || (near_line(l.from, fwd) && near_line(l.to, fwd))
            };
            // an edge leaving an arm's far end with a small convex turn
            // (≤ CONT_TURN_DEG toward the copper) continues the side: it
            // only needs the disk to fit (≥ h − band from c). Run 55: a
            // neck cut next to a right angle left a 12° bend 1.28 h down
            // its arm, 1.04 h from c – the second pass refused the corner
            // the first pass gave back (extra-seed sweep, seed 2 case 107)
            let cont_cos = CONT_TURN_DEG.to_radians().cos();
            // run 63 (sweep seed 301 case 125): the side may continue past
            // an arm's far end through several convex edges – the arc the
            // opening made at a refused neighbouring corner whose single
            // turn the first pass accepted – as long as the turns add up
            // to at most CONT_TURN_DEG (edges in ring order, from → to)
            let chain = |k0: usize, step: usize, e: (f64, f64)| -> Vec<([f64; 2], [f64; 2])> {
                let at = |k: usize| fp(boolean::pt(ring[(i + k * step) % n]));
                let mut edges = Vec::new();
                let mut total = 0.0f64;
                let mut ledges = 0.0f64;
                let mut prev = e;
                let mut k = k0;
                while edges.len() < CONT_CHAIN_MAX && k < n {
                    let (a, b) = (at(k), at(k + 1));
                    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                    let dl = dx.hypot(dy);
                    // ledges within the band (the opening's µm steps at a
                    // refused corner, seed 301: 4 µm) belong to the chain
                    // but turn nothing; at most `band` of them in all
                    if dl <= band {
                        ledges += dl;
                        if ledges > band {
                            break;
                        }
                    } else {
                        let u = (dx / dl, dy / dl);
                        // walking backward the ring's left turn is a right turn
                        let pu = prev;
                        let turn = (pu.0 * u.1 - pu.1 * u.0).atan2(pu.0 * u.0 + pu.1 * u.1)
                            * if step == 1 { 1.0 } else { -1.0 };
                        total += turn;
                        if total > CONT_TURN_DEG.to_radians() || total < -CONT_BACK_RAD {
                            break;
                        }
                        prev = u;
                    }
                    edges.push(if step == 1 { (a, b) } else { (b, a) });
                    if (a[0] - c.0).hypot(a[1] - c.1) > rf + hf {
                        break;
                    }
                    k += 1;
                }
                edges
            };
            // built on first use (most corners have no edge in the circle)
            let chains = std::cell::OnceCell::new();
            let continues = |l: &Line<[f64; 2]>| {
                if l.distance_2(&[c.0, c.1]) < (hf - band) * (hf - band) {
                    return false;
                }
                if chains
                    .get_or_init(|| [chain(kb, n - 1, back), chain(kf, 1, fwd)])
                    .iter()
                    .flatten()
                    .any(|&(a, b)| a == l.from && b == l.to)
                {
                    return true;
                }
                [(back, la, -1.0), (fwd, lb, 1.0)]
                    .iter()
                    .any(|&(e, len, side)| {
                        let far = [vv[0] + e.0 * len, vv[1] + e.1 * len];
                        [(l.from, l.to), (l.to, l.from)].iter().any(|&(a, b)| {
                            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                            let dl = dx.hypot(dy);
                            (a[0] - far[0]).hypot(a[1] - far[1]) <= 2.0 * ARM_EPS * g
                                && dl > 0.0
                                && (e.0 * dx + e.1 * dy) / dl >= cont_cos
                                && side * (e.0 * dy - e.1 * dx) > 0.0
                        })
                    })
            };
            // an inward step of a side just past the tangent point (run 56,
            // sweep seed 2 case 107): the part of an edge within the
            // DISK_FIT circle lies beyond an arm's far end and at most
            // STEP_DEPTH · h inside its line. The miter opening cuts a side
            // ledge below a corner's tangent point, the first pass gives the
            // kite back, and the step it leaves cut the disk in a second pass
            let depth = STEP_DEPTH * hf;
            let dip_tan = DIP_TURN_DEG.to_radians().tan();
            let stepped = |l: &Line<[f64; 2]>| {
                let Some((a, b)) = clip_to_disk(l.from, l.to, [c.0, c.1], rf) else {
                    return true;
                };
                [(back, la, -1.0), (fwd, lb, 1.0)]
                    .iter()
                    .any(|&(e, len, side)| {
                        [a, b].iter().all(|q| {
                            let (dx, dy) = (q[0] - vv[0], q[1] - vv[1]);
                            let proj = e.0 * dx + e.1 * dy;
                            let inward = side * (e.0 * dy - e.1 * dx);
                            // run 65 (sweep seed 894 case 70, Miter): or an
                            // edge leaving the far end OUTWARD (within the band
                            // of the arm's line, on the void side) at most
                            // DIP_TURN_DEG past the perpendicular – the µm notch
                            // the miter erosion cut at the reflex vertex the arm
                            // ends in (two void corners 2.2 h apart overlap by
                            // 2 µm) turned the side away 12.7° past 90°, and the
                            // second pass refused a right angle the first kept.
                            // A sharper turn back (sweep seed 134 case 66: a
                            // strip end meeting a block's side at 41°) is a
                            // junction and keeps refusing the corner
                            (proj >= len - 2.0 * ARM_EPS * g && inward >= -band && inward <= depth)
                                || (inward >= -band
                                    && inward <= ARM_EPS * g
                                    && len - proj
                                        <= dip_tan * (-inward).max(0.0) + 2.0 * ARM_EPS * g)
                        })
                    })
            };
            // another piece's edge only needs the disk to fit (run 63, sweep
            // seed 265 case 105): the gap between two pieces is no side of
            // this corner, and a chord the first pass made on the other
            // piece may stand 1.04 h from c – the 1.1 h margin is for the
            // corner's own copper (arcs the opening made beside it)
            //
            // Run 68 (tiled neck sweep `NECK_TILED_SEED` 4 case 178): "another
            // piece" is decided in the copper within LOCAL_PIECE · h of `c`,
            // not by the global piece – a block and the copper across a 7 µm
            // slot above it were one piece untiled (joined far away) and two
            // in a tile whose clip cut that join, so only the tile gave the
            // block's corner back. The box stays inside every tile margin
            // (`neck_reach`) for any corner whose patch can reach the tile.
            let locals = std::cell::OnceCell::new();
            let other_fits = |e: &GeomWithData<Line<[f64; 2]>, usize>| {
                if acute || e.geom().distance_2(&[c.0, c.1]) < (hf - band) * (hf - band) {
                    return false;
                }
                let (vi, lp) = locals.get_or_init(|| {
                    let r = (LOCAL_PIECE * hf).ceil() as Coord;
                    let bx =
                        BBox::around(Pt::new(c.0.round() as Coord, c.1.round() as Coord), r, r);
                    // only the pieces whose bbox meets the box (run 70: the
                    // whole tile's copper went through the overlay for each
                    // corner – the pieces are disjoint, so the result is the same)
                    let near: Shapes = piece_bbs
                        .get_or_init(|| {
                            copper
                                .iter()
                                .map(|p| crate::tiled::ring_bbox(p))
                                .collect::<Vec<_>>()
                        })
                        .iter()
                        .zip(copper)
                        .filter(|(b, _)| b.is_some_and(|b| b.intersects(&bx)))
                        .map(|(_, p)| p.clone())
                        .collect();
                    let lp = if near.is_empty() {
                        Vec::new()
                    } else {
                        boolean::intersection(&near, &rect_shapes(bx))
                    };
                    (nearest_piece(&lp, vv), lp)
                });
                let l = e.geom();
                let q = closest_on_segment(l.from, l.to, [c.0, c.1]);
                match (*vi, nearest_piece(lp, q)) {
                    (Some((a, da)), Some((b, db))) if da <= 2.0 * g && db <= 2.0 * g => a != b,
                    _ => e.data != piece,
                }
            };
            // (rf − 1 grid unit: run 67, sweep seed 2178 case 56 – an 8 nm
            // overlay stair the first pass left stood 10 pm inside 1.1 h and
            // refused a right angle the first pass had given back)
            if t
                .within([c.0, c.1], (rf - g) * (rf - g))
                .any(|e| { let l = e.geom(); !adjacent(l) && !banded(l) && !continues(l) && !stepped(l) } && !other_fits(e))
            {
                continue;
            }
            // the patch fits: no other edge meets the region given back,
            // shrunk by KITE_EPS – θ ≥ 90°: the kite v, t2, c, t1 (tangent
            // points h / tan(θ/2) from v); acute: the tip up to the line
            // through c (the trapezoid reaches the sides there, h / cos(θ/2)
            // from c – outside the DISK_FIT disk)
            let kite = if acute {
                let s = d * tan_half;
                let p = (-w.1, w.0);
                let cl = (vf.0 + d * w.0, vf.1 + d * w.1);
                vec![
                    vv,
                    [cl.0 - s * p.0, cl.1 - s * p.1],
                    [cl.0 + s * p.0, cl.1 + s * p.1],
                ]
            } else {
                let lt = hf / tan_half;
                vec![
                    vv,
                    [vf.0 + lt * u2.0, vf.1 + lt * u2.1],
                    [c.0, c.1],
                    [vf.0 - lt * u1.0, vf.1 - lt * u1.1],
                ]
            };
            let (mut lo, mut hi) = (kite[0], kite[0]);
            for q in &kite[1..] {
                lo = [lo[0].min(q[0]), lo[1].min(q[1])];
                hi = [hi[0].max(q[0]), hi[1].max(q[1])];
            }
            if t.intersecting(AABB::from_corners(lo, hi)).any(|e| {
                let l = e.geom();
                !adjacent(l) && segment_meets_convex(l.from, l.to, &kite, KITE_EPS * g)
            }) {
                continue;
            }
            // the disk lies in the opening (run 53): c inside it and at least
            // h / 2 from its boundary – the copper test alone is not enough
            // with miter erosion, whose spikes at concave corners take
            // copper a 2h disk fits in (the patch would be an island)
            let ot = otree.get_or_insert_with(|| {
                let lines: Vec<GeomWithData<Line<[f64; 2]>, ()>> = opened
                    .iter()
                    .flatten()
                    .filter(|c| c.len() >= 2)
                    .flat_map(|c| {
                        (0..c.len()).map(move |i| {
                            GeomWithData::new(
                                Line::new(
                                    fp(boolean::pt(c[i])),
                                    fp(boolean::pt(c[(i + 1) % c.len()])),
                                ),
                                (),
                            )
                        })
                    })
                    .collect();
                EdgeGrid::new(lines)
            });
            let half = 0.5 * hf;
            if ot.within([c.0, c.1], half * half).next().is_some() {
                continue;
            }
            // NonZero winding of the opening at c: a ray to +x
            let wind: i32 = ot
                .ray_right([c.0, c.1])
                .map(|l| {
                    let (a, b) = (l.geom().from, l.geom().to);
                    let up = a[1] <= c.1 && b[1] > c.1;
                    let down = b[1] <= c.1 && a[1] > c.1;
                    if !(up || down) {
                        return 0;
                    }
                    let x = a[0] + (c.1 - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
                    if x <= c.0 {
                        0
                    } else if up {
                        1
                    } else {
                        -1
                    }
                })
                .sum();
            if wind == 0 {
                continue;
            }
            // outward normals of the incoming / outgoing edge
            let (n1, n2) = ((u1.1, -u1.0), (u2.1, -u2.0));
            if !acute {
                // θ ≥ 90°: the kite v, tangent point 1, c, tangent point 2,
                // grown by 2 grid units outward (∩ copper trims) so the
                // union leaves no seam
                let lt = hf / tan_half;
                let t1 = (
                    vf.0 - lt * u1.0 + 2.0 * g * n1.0,
                    vf.1 - lt * u1.1 + 2.0 * g * n1.1,
                );
                let t2 = (
                    vf.0 + lt * u2.0 + 2.0 * g * n2.0,
                    vf.1 + lt * u2.1 + 2.0 * g * n2.1,
                );
                let vo = (vf.0 - 2.0 * g * w.0, vf.1 - 2.0 * g * w.1);
                push(&mut out, &[vo, t2, c, t1]);
            } else {
                // θ < 90°: copper from the 2h-wide chord (bisector distance
                // h / tan(θ/2)) to the disk centre line is given back, the tip
                // before the chord taken away
                let p = (-w.1, w.0);
                let tb = hf / tan_half;
                let at = |t: f64, s: f64| (vf.0 + t * w.0 + s * p.0, vf.1 + t * w.1 + s * p.1);
                // half widths a little beyond the tip's sides (∩ copper trims)
                let hb = hf * 1.01 + 2.0 * g;
                let hd = d * tan_half * 1.01 + 2.0 * g;
                push(
                    &mut out,
                    &[
                        at(tb, -hb),
                        at(tb, hb),
                        at(d + 2.0 * g, hd),
                        at(d + 2.0 * g, -hd),
                    ],
                );
                push(&mut tips, &[at(-2.0 * g, 0.0), at(tb, hb), at(tb, -hb)]);
            }
        }
    }
    (out, tips)
}

/// Longest way (units of `h`) the curved-cusp chord may lie beyond the
/// opening's tangent points ([`cusp_caps`]): keeps the cut local (well
/// inside [`neck_reach`]); P1b's chord lies 0.14 h beyond them.
pub const CUSP_WALK: f64 = 2.0;

/// Distance (grid units) within which an opening vertex lies on a copper edge
/// for [`cusp_caps`] (run 68): a recomputed reflex vertex or regrowth
/// intersection point strays ~1 grid unit from the exact one, which itself
/// is rounded (≤ 0.71) – 1.5 missed one in neck moves sweep seed 28 case 2;
/// a polygonized arc's vertices next to its tangent points stand µm inside
/// the copper. Run 72: 8 (was 4) – exact moves sweep seed 908 case 15, the
/// opened straight edge after a shallow reflex vertex stood 4.8 nm off the
/// copper edge in one quarter turn and 3.5 nm in another, so the chain's
/// end was on the boundary in one turn only.
const CUSP_ON: f64 = 8.0;

/// Farthest (units of h) the opened ring may leave a one-vertex cusp side's
/// copper edge before that edge's clip point on the tile window for
/// [`cusp_caps`] to read the side on the copper edge (run 70; the round
/// regrowth meets a clip corner within h + tol of it).
const CUSP_CLIP_REACH: f64 = 1.5;

/// Cell size (grid units) of the vertex buckets behind [`cusp_caps`]' near-vertex test (run 70: 32;
/// run 72: 256, one cell per [`CUSP_SIDE_VERT`]).
const VERT_CELL: i32 = 256;

/// Distance (grid units, per axis) within which an opened side vertex is a
/// copper vertex for [`cusp_caps`]' side walk (run 69: 2 [`CUSP_ON`]; run 72:
/// 250 nm – exact moves sweep seeds 320 / 325: a reflex copper vertex between
/// edges 5–6° apart came back from the opening 10 / 19 nm along the edge in
/// one half turn of the board only, the recomputed offset-edge intersection
/// being ill-conditioned (error ≈ rounding / sin angle), and the side ended
/// there – no direction, no cap – in that turn only). A tangent point of
/// the opening lies h·tan(δ/2) ≥ 250 nm from a copper corner turning by δ ≥
/// 0.45° at h ≥ 63 µm; flatter corners turn less than [`CUSP_TURN_SIN`].
const CUSP_SIDE_VERT: i32 = 250;

/// Distance (grid units) within which a copper vertex is the opened side's
/// vertex in [`cusp_caps`]' side extension (run 69): the opening recomputes
/// reflex vertices from offset edges, up to 7 grid units off the copper's
/// in a tile (tiled sweep seed 65 case 183).
const CUSP_MATCH: f64 = 16.0;

/// cos of the largest turn (50°; run 68: 60°) at one vertex that still makes a cusp side
/// curved ([`cusp_caps`], run 68): a polygonized clearance arc turns by
/// 2 acos(1 − tol / r) ≤ 36° per vertex at r ≥ 10 tol; a sharper turn is a
/// corner of the copper. Tiled neck sweep seed 21 case 134: a 7° spike's
/// corner 1.5 h down a side was within the side walk in some tiles and not
/// in others (the opening's arc in the spike moved by µm), and only those
/// tiles capped the cusp. Run 72 (exact moves sweep seed 868 case 86): 50°,
/// off the generator's and drawings' common angles – a 120° copper corner
/// turns by exactly 60°, and 1 nm of vertex rounding decided "curved" in one
/// half turn of the board only.
const CUSP_ARC_TURN_COS: f64 = 0.643;

/// Shortest edge (model units, 4 µm) the curved-side test of [`cusp_caps`]
/// looks at (run 68): overlay stairs of 1–5 nm come and go with the tiling
/// and the board's orientation; a 5 nm step over 1 µm turns < 0.5°, and a
/// polygonized arc's segments are µm long at any pour tolerance. Run 76
/// (pour sweep seed 1636 case 4): 4 µm (was 1 µm) – a 1.25 µm last edge
/// turned 0.47° untiled and 0.503° in a tile with one vertex 1 nm off;
/// 2√2 nm of end point noise turns a 4 µm edge by ≤ 0.04°. Thinning to
/// 4 µm merges shorter arc chords, whose turns then add up.
const CUSP_SIMPLIFY: Coord = 4 * crate::shape::UM;

/// sin of the smallest turn (0.5°) that makes a cusp side curved
/// ([`cusp_caps`]): a polygonized arc turns by ≥ 2° per vertex at any
/// pour tolerance, overlay vertex stairs on straight edges by far less.
const CUSP_TURN_SIN: f64 = 0.0087;

/// Probe P1b (RefEDA R20261105T2309, DESIGN.md §7b addendum 20/21): an acute
/// tip with curved sides – the copper cusp between two round clearances
/// whose web the opening removed – is cut FLAT where its width reaches `2h`,
/// like the straight-sided tips of [`corner_patches`]; the opening alone
/// would end it in the h-disk's arc (less copper removed: the disk segment
/// beyond the chord stays).
///
/// For every chain of the opening's boundary that is not on the copper's
/// (a run of `opened` vertices that are no `copper` vertices – the arcs the
/// regrowth made; its end vertices `Ta`, `Tb` are the regrowth's
/// intersections with copper edges): the sides are the copper boundary
/// walked away from the chain (`opened` vertices that are copper vertices),
/// and at least one of them must turn (a polygonized arc, [`CUSP_TURN_SIN`]
/// – straight-sided tips are [`corner_patches`]' business);
/// their directions over the first `h / 2` give the tip angle θ and the
/// bisector `b`. For θ < 90° (acute) whose width across `b` at the chain's
/// ends is < `2h`, the chord is where the width across `b` first reaches
/// `2h` (exact, by linear interpolation of the side polylines – RefEDA snaps
/// it to the arc's vertices, ≤ one arc segment farther); the cap (sides from
/// the chord back to the chain, the chain, closed by the chord) is taken
/// away. Skipped: corners a patch or tip of [`corner_patches`] already
/// handles (their bbox meets the chain's), chains touching the tile
/// `window`, sides that turn back or reach `2h` only farther than
/// [`CUSP_WALK`] · h.
///
/// Run 74: when the copper stretch the chain replaces has a convex apex
/// within 4 h ([`Apex`]), θ, the bisector, the sides, the width and the cap
/// come from the copper (sides walked from the apex, width measured from
/// it, cap closed at it) and the opened ring only finds the candidate; the
/// opened-side reading above remains the fallback.
fn cusp_caps(
    copper: &Shapes,
    src: &Shapes,
    opened: &Shapes,
    patches: &Shapes,
    tips: &Shapes,
    h: Coord,
    window: Option<BBox>,
) -> Shapes {
    use rstar::primitives::{GeomWithData, Line, Rectangle};
    use rstar::{PointDistance, RTree, AABB};
    let hf = h as f64;
    let g = GRID as f64;
    let mut caps: Shapes = Vec::new();
    // the eroded copy's vertices (`drop_micro`): the opening returns those,
    // not the copper's – run 68, neck moves sweep seeds 68 / 72 / 28: a 1–4
    // nm jog of the copper came back as one vertex (which one depends on the
    // ring's orientation), the regrowth chain ran on through it, and the cusp
    // was capped in one quarter turn of the copper and not in another
    let verts: boolean::VertexSet = src.iter().flatten().flatten().map(|p| (p.x, p.y)).collect();
    if verts.is_empty() {
        return caps;
    }
    // the same vertices bucketed in VERT_CELL-unit cells for `near_vert`
    // (run 70: its (2m + 1)² exact lookups per side vertex were a third
    // of the 5 mil corpus-settings pour)
    let mut cells: boolean::VertexMap<Vec<(i32, i32)>> = boolean::VertexMap::default();
    for &(x, y) in &verts {
        cells
            .entry((x.div_euclid(VERT_CELL), y.div_euclid(VERT_CELL)))
            .or_default()
            .push((x, y));
    }
    let mut done: Option<RTree<Rectangle<[f64; 2]>>> = None;
    let edges: std::cell::OnceCell<EdgeGrid<()>> = std::cell::OnceCell::new();
    let rings: std::cell::OnceCell<Vec<Vec<Pt>>> = std::cell::OnceCell::new();
    let rings_ip: std::cell::OnceCell<Vec<Vec<IP>>> = std::cell::OnceCell::new();
    type CEdge = GeomWithData<Line<[f64; 2]>, (usize, usize)>;
    type EdgeTree = RTree<CEdge>;
    let cedges: std::cell::OnceCell<EdgeTree> = std::cell::OnceCell::new();
    // the same edges in a grid (run 76): nearest-edge lookups go to the rstar
    // tree only on a tie (its choice among tied edges is its own)
    let cgrid: std::cell::OnceCell<EdgeGrid<(usize, usize)>> = std::cell::OnceCell::new();
    let fp = |p: IP| {
        let q = boolean::pt(p);
        [q.x as f64, q.y as f64]
    };

    let edge_tree = || {
        edges.get_or_init(|| {
            EdgeGrid::new(
                copper
                    .iter()
                    .flatten()
                    .filter(|r| r.len() >= 2)
                    .flat_map(|r| {
                        (0..r.len()).map(move |i| {
                            GeomWithData::new(Line::new(fp(r[i]), fp(r[(i + 1) % r.len()])), ())
                        })
                    })
                    .collect(),
            )
        })
    };
    let near_vert = |p: IP| {
        let m = CUSP_SIDE_VERT;
        let (cx0, cx1) = (
            (p.x - m).div_euclid(VERT_CELL),
            (p.x + m).div_euclid(VERT_CELL),
        );
        let (cy0, cy1) = (
            (p.y - m).div_euclid(VERT_CELL),
            (p.y + m).div_euclid(VERT_CELL),
        );
        (cx0..=cx1).any(|cx| {
            (cy0..=cy1).any(|cy| {
                cells.get(&(cx, cy)).is_some_and(|v| {
                    v.iter()
                        .any(|&(x, y)| (x - p.x).abs() <= m && (y - p.y).abs() <= m)
                })
            })
        })
    };
    let crings0 = || -> &Vec<Vec<IP>> {
        rings_ip.get_or_init(|| {
            copper
                .iter()
                .flatten()
                .filter(|r| r.len() >= 3)
                .cloned()
                .collect()
        })
    };
    let cedge_list = || -> Vec<CEdge> {
        crings0()
            .iter()
            .enumerate()
            .flat_map(|(ri, r)| {
                (0..r.len()).map(move |i| {
                    GeomWithData::new(Line::new(fp(r[i]), fp(r[(i + 1) % r.len()])), (ri, i))
                })
            })
            .collect()
    };
    let ctree = || -> &EdgeTree { cedges.get_or_init(|| RTree::bulk_load(cedge_list())) };
    let cgrid_ =
        || -> &EdgeGrid<(usize, usize)> { cgrid.get_or_init(|| EdgeGrid::new(cedge_list())) };
    // rstar's nearest copper edge to `p` if within `r2`, else None
    let nearest_edge = |p: [f64; 2], r2: f64| -> Option<&CEdge> {
        match cgrid_().nearest_within(p, r2) {
            Nearest::None => None,
            Nearest::One(e) => Some(e),
            Nearest::Tie => ctree()
                .nearest_neighbor(p)
                .filter(|e| e.geom().distance_2(&p) <= r2),
        }
    };
    // run 74 (DESIGN §7b addendum 35): the tip from the copper alone. The
    // copper stretch the chain replaces (the copper edge at the chain's first
    // end forward to the edge at its last end, every vertex within 4 h of
    // the first end), its sharpest convex vertex (the apex), the copper
    // boundary walked from the apex on both sides ((CUSP_WALK + 3) h), and
    // the side directions = the chords from the apex to the copper boundary
    // at distance h. Pour sweep (run 73): where a clearance arc meets a
    // straight copper side almost tangentially, the opened ring's chain
    // started up to 170 µm earlier or later along that side with a nm move
    // of one regrowth vertex (tile extent alone), and the directions, the
    // width at the chain's ends and the cap read from the opened sides
    // flipped with it; the copper near the tip is the same in every tile.
    let apex = |pa: [f64; 2], pb: [f64; 2]| -> Option<Apex> {
        let r2 = (CUSP_SIDE_VERT as f64 * g).powi(2);
        let ea = nearest_edge(pa, r2)?;
        let eb = nearest_edge(pb, r2)?;
        if ea.data.0 != eb.data.0 {
            return None;
        }
        let r = &crings0()[ea.data.0];
        let m = r.len();
        let (ia, ib) = (ea.data.1, eb.data.1);
        let mut idx = Vec::new();
        let mut j = (ia + 1) % m;
        let mut k = 0;
        while ib != (j + m - 1) % m {
            let q = fp(r[j]);
            if (q[0] - pa[0]).hypot(q[1] - pa[1]) > 4.0 * hf {
                return None;
            }
            idx.push(j);
            j = (j + 1) % m;
            k += 1;
            if k > 256 {
                return None;
            }
        }
        let turn = |j: usize| {
            let (p, q, w) = (fp(r[(j + m - 1) % m]), fp(r[j]), fp(r[(j + 1) % m]));
            let (e1, e2) = ((q[0] - p[0], q[1] - p[1]), (w[0] - q[0], w[1] - q[1]));
            (e1.0 * e2.1 - e1.1 * e2.0).atan2(e1.0 * e2.0 + e1.1 * e2.1)
        };
        let &ap = idx
            .iter()
            .max_by(|x, y| turn(**x).partial_cmp(&turn(**y)).unwrap())?;
        if turn(ap) <= 0.0 {
            return None;
        }
        let c = fp(r[ap]);
        let poly = |step: usize| -> Vec<[f64; 2]> {
            let mut v = vec![c];
            let mut j = (ap + step) % m;
            for _ in 0..m {
                let q = fp(r[j]);
                v.push(q);
                if (q[0] - c[0]).hypot(q[1] - c[1]) > (CUSP_WALK + 3.0) * hf {
                    break;
                }
                j = (j + step) % m;
            }
            v
        };
        let walk = |step: usize| -> Option<(f64, f64)> {
            let mut prev = c;
            let mut j = (ap + step) % m;
            for _ in 0..m {
                let q = fp(r[j]);
                let d = (q[0] - c[0]).hypot(q[1] - c[1]);
                if d >= hf {
                    // the crossing of the distance-h circle on edge prev → q
                    let (ux, uy) = (q[0] - prev[0], q[1] - prev[1]);
                    let (fx, fy) = (prev[0] - c[0], prev[1] - c[1]);
                    let aa = ux * ux + uy * uy;
                    let bb = 2.0 * (fx * ux + fy * uy);
                    let cc = fx * fx + fy * fy - hf * hf;
                    let disc = (bb * bb - 4.0 * aa * cc).max(0.0);
                    let s = ((-bb + disc.sqrt()) / (2.0 * aa)).clamp(0.0, 1.0);
                    let x = (prev[0] + s * ux - c[0], prev[1] + s * uy - c[1]);
                    let l = x.0.hypot(x.1);
                    return (l > 0.0).then(|| (x.0 / l, x.1 / l));
                }
                prev = q;
                j = (j + step) % m;
            }
            None
        };
        Some(Apex {
            c,
            side_a: poly(m - 1),
            side_b: poly(1),
            da: walk(m - 1)?,
            db: walk(1)?,
        })
    };
    for ring in opened.iter().flatten() {
        // run 69 (tiled sweep seed 12): vertices on a straight line through
        // their neighbours dropped first – the same opened boundary came
        // with a vertex in mid-edge in some tiles (the end of a straight
        // regrowth chain continuing a side) and without it in others, and
        // the chains and sides differed
        let mut ring = drop_collinear(ring, CUSP_COLLINEAR);
        let n = ring.len();
        if n < 4 {
            continue;
        }
        // on the copper's boundary: a copper vertex, or within CUSP_ON grid
        // units of a copper edge (run 68, neck moves sweep seeds 68 / 72 / 31:
        // the opening recomputes a reflex vertex from the offset edges, 1 nm
        // off the copper's in one quarter turn of the board and exact in
        // another – the regrowth chain then ran on through it along the
        // side, its bbox passed 4 h, and the cusp was capped in one turn only)
        let mut on: Vec<bool> = ring
            .iter()
            .map(|p| {
                verts.contains(&(p.x, p.y)) || {
                    let t = edge_tree();
                    let q = fp(*p);
                    t.within(q, (CUSP_ON_CHAIN * g) * (CUSP_ON_CHAIN * g))
                        .next()
                        .is_some()
                }
            })
            .collect();
        // run 77 (pour sweep seed 1518 case 22; DESIGN §7b addendum 38): a
        // regrowth vertex next to a vertex on the copper and within
        // `CUSP_SNAP_VERT` of a copper vertex is that copper vertex. The
        // regrowth leaves the copper tangentially, at a copper corner `C`
        // where a polygonized clearance arc meets a straight edge: its last
        // arc vertex landed on the copper in the tiles (the chain ended at
        // or near `C`) and 124 nm off it, 0.76 µm from `C`, untiled, where
        // a 197 µm opened edge then converged on the copper – the chain ran
        // on to its far end and the opened sides read the tip as wide
        // enough. (Snapping by the vertex's offset relative to its edge's
        // length – tried first – moved the knife edge to that ratio: seeds
        // 502 / 613 / 822, a vertex 96 vs 130 nm off a 49 µm edge.) The
        // copper vertex nearest to the vertex (ties: smaller coordinates),
        // not the on-copper neighbour's own; per pass from a snapshot of
        // the flags (the ring's start vertex differs between tiles), up to
        // 4 passes.
        for _ in 0..4 {
            let snap = on.clone();
            let mut moved = false;
            for i in 0..n {
                if snap[i] {
                    continue;
                }
                let nb: Vec<[f64; 2]> = [(i + n - 1) % n, (i + 1) % n]
                    .into_iter()
                    .filter(|&j| snap[j])
                    .map(|j| fp(ring[j]))
                    .collect();
                if nb.is_empty() {
                    continue;
                }
                let p = fp(ring[i]);
                let r = CUSP_SNAP_VERT * g;
                let own = CUSP_ON_CHAIN * g;
                let mut best: Option<(f64, [f64; 2])> = None;
                for c in edge_tree()
                    .within(p, r * r)
                    .flat_map(|e| [e.geom().from, e.geom().to])
                {
                    let d = (c[0] - p[0]).hypot(c[1] - p[1]);
                    if d > r || nb.iter().any(|q| (c[0] - q[0]).hypot(c[1] - q[1]) <= own) {
                        continue;
                    }
                    if best
                        .is_none_or(|(d0, c0)| d < d0 || (d == d0 && (c[0], c[1]) < (c0[0], c0[1])))
                    {
                        best = Some((d, c));
                    }
                }
                let Some((_, c)) = best else { continue };
                ring[i] = boolean::ip(Pt::new(c[0].round() as Coord, c[1].round() as Coord));
                on[i] = true;
                moved = true;
            }
            if !moved {
                break;
            }
        }
        // run 79 (pour sweep seed 2057 case 18; DESIGN §7b addendum 39): an
        // opened edge from a vertex on the copper to one off it that passes
        // through a copper vertex (within `CUSP_ON_CHAIN` of the segment, not
        // the on end's own) leaves the copper there – that copper vertex is
        // inserted, on the copper, as the chain's end. The opened ring ran
        // straight on along a copper edge 2.011 µm past its end vertex `C` in
        // some clippings (1.1 nm off the line, the next vertex 391 nm off the
        // copper – just outside `CUSP_SNAP_VERT`) and had its vertex exactly
        // at `C` in others; the chain then started one edge earlier and the
        // opened sides read the tip wide enough (11 500 µm² XOR). The copper
        // vertex farthest from the on end (where the ring departs) is taken.
        {
            let n0 = ring.len();
            let own = CUSP_ON_CHAIN * g;
            let mut ins: Vec<(usize, IP)> = Vec::new();
            for i in 0..n0 {
                let j = (i + 1) % n0;
                if on[i] == on[j] {
                    continue;
                }
                let (u, v) = if on[i] {
                    (fp(ring[i]), fp(ring[j]))
                } else {
                    (fp(ring[j]), fp(ring[i]))
                };
                let (dx, dy) = (v[0] - u[0], v[1] - u[1]);
                let l2 = dx * dx + dy * dy;
                if l2 <= own * own {
                    continue;
                }
                let lo = [u[0].min(v[0]) - own, u[1].min(v[1]) - own];
                let hi = [u[0].max(v[0]) + own, u[1].max(v[1]) + own];
                let mut best: Option<(f64, [f64; 2])> = None;
                for c in edge_tree()
                    .intersecting(AABB::from_corners(lo, hi))
                    .flat_map(|e| [e.geom().from, e.geom().to])
                {
                    let t = ((c[0] - u[0]) * dx + (c[1] - u[1]) * dy) / l2;
                    if t <= 0.0 || t >= 1.0 {
                        continue;
                    }
                    let off = ((c[0] - u[0]) * dy - (c[1] - u[1]) * dx).abs() / l2.sqrt();
                    if off > own
                        || (c[0] - u[0]).hypot(c[1] - u[1]) <= own
                        || (c[0] - v[0]).hypot(c[1] - v[1]) <= own
                    {
                        continue;
                    }
                    // only a shallow copper corner (|turn| < `CUSP_PASS_TURN`;
                    // 2057: −11.25°, a polygonized clearance arc's vertex);
                    // at a sharp one (a hatch hole's 90° corner, seed 60 case
                    // 22 – broke without this limit, as did seeds 95 / 135 /
                    // 199 / …) the straight run is the opening's own and the
                    // side walk handles it
                    // (the grid returns an edge once per cell it is stored in)
                    let ends = |inc: bool| -> Vec<[f64; 2]> {
                        let mut v: Vec<[f64; 2]> = edge_tree()
                            .within(c, 1.0)
                            .filter(|e| {
                                if inc {
                                    e.geom().to == c
                                } else {
                                    e.geom().from == c
                                }
                            })
                            .map(|e| if inc { e.geom().from } else { e.geom().to })
                            .collect();
                        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
                        v.dedup();
                        v
                    };
                    let (inc, out) = (ends(true), ends(false));
                    if inc.len() != 1 || out.len() != 1 {
                        continue;
                    }
                    let (e1, e2) = (
                        (c[0] - inc[0][0], c[1] - inc[0][1]),
                        (out[0][0] - c[0], out[0][1] - c[1]),
                    );
                    let turn = (e1.0 * e2.1 - e1.1 * e2.0).atan2(e1.0 * e2.0 + e1.1 * e2.1);
                    if turn.abs() >= CUSP_PASS_TURN {
                        continue;
                    }
                    if best
                        .is_none_or(|(t0, c0)| t > t0 || (t == t0 && (c[0], c[1]) < (c0[0], c0[1])))
                    {
                        best = Some((t, c));
                    }
                }
                if let Some((_, c)) = best {
                    ins.push((
                        j,
                        boolean::ip(Pt::new(c[0].round() as Coord, c[1].round() as Coord)),
                    ));
                }
            }
            // insert back to front so earlier indices stay valid
            for (j, c) in ins.into_iter().rev() {
                let at = if j == 0 { n0 } else { j };
                ring.insert(at, c);
                on.insert(at, true);
            }
        }
        let n = ring.len();
        let ring = &ring;
        if on.iter().all(|&o| o) || on.iter().all(|&o| !o) {
            continue;
        }
        for a in 0..n {
            if !(on[a] && !on[(a + 1) % n]) {
                continue;
            }
            // chain a ..= b: the regrowth's vertices a+1 ..= b-1 (off the
            // copper boundary) between its intersection points with the
            // copper's edges, `a` and `b`
            let mut b = (a + 1) % n;
            let mut len = 2;
            while !on[b] {
                b = (b + 1) % n;
                len += 1;
            }
            let chain: Vec<[f64; 2]> = (0..len).map(|k| fp(ring[(a + k) % n])).collect();
            let (mut lo, mut hi) = (chain[0], chain[0]);
            for q in &chain {
                lo = [lo[0].min(q[0]), lo[1].min(q[1])];
                hi = [hi[0].max(q[0]), hi[1].max(q[1])];
            }
            if (hi[0] - lo[0]).max(hi[1] - lo[1]) > 4.0 * hf {
                continue;
            }
            if let Some(w) = window {
                let m = (CUSP_WALK + 1.0) * hf;
                if lo[0] - m <= w.min.x as f64
                    || lo[1] - m <= w.min.y as f64
                    || hi[0] + m >= w.max.x as f64
                    || hi[1] + m >= w.max.y as f64
                {
                    continue;
                }
            }
            // the sides: from the chain's end vertex along the copper
            // boundary (copper vertices), away from the chain
            // (through copper vertices only, up to CUSP_ON grid units off – the
            // opening's own tangent points on an edge are no side: run 68,
            // `thin_piece_exempt` case 1840, its chord at a 159° corner
            // turned 21° at each end and looked like a curved side; run 69:
            // 2 CUSP_ON – tiled sweep seed 8, a tile's opened copy of a
            // copper corner stood 4–6 grid units off the eroded copy's; run 72:
            // CUSP_SIDE_VERT, 10–19 nm off at shallow reflex corners)
            // Run 75: every step along the copper boundary (the segment to
            // the vertex within CUSP_ON_CHAIN of copper edges at ¼, ½, ¾ –
            // pour sweep seed 734 case 26: untiled, a 10 mm segment across a
            // hatched pour to a far copper vertex made a side), and besides
            // copper vertices also opened vertices on a copper edge within
            // the (CUSP_WALK + 1) h every tile sees around the chain: the
            // tangent points of a corner the opening rounded by a few nm
            // (seeds 97 / 11: a 0.4° vertex came back 362 nm off untiled and
            // as itself in a tile, `i_overlay` joining nearly collinear
            // offset edges either way; seed 525: tangent points 2.4 µm off a
            // 1.9° corner), a mid-edge vertex that `drop_collinear` kept in
            // some tiles only (seed 60 case 30: 1.7 µm from the chain's end,
            // 10.4 grid units off its neighbours' line). A chord across the
            // rounded corner leaves the copper by its sagitta and ends the
            // side. An off-vertex point farther out ends it, after the step
            // up to the reach circle (seed 392 case 38: 11 h on, clipped
            // away in a tile; neck tiled 602 case 16: 3.5 mm along a hole's
            // edge; seed 757 below).
            let along = |p: [f64; 2], q: [f64; 2]| {
                let t = edge_tree();
                let r2 = (CUSP_ON_CHAIN * g) * (CUSP_ON_CHAIN * g);
                [0.25, 0.5, 0.75].iter().all(|f| {
                    let x = [p[0] + (q[0] - p[0]) * f, p[1] + (q[1] - p[1]) * f];
                    t.within(x, r2).next().is_some()
                })
            };
            let reach = (CUSP_WALK + 1.0) * hf;
            let side = |start: usize, step: usize| -> Vec<[f64; 2]> {
                let mut v = vec![fp(ring[start])];
                let c = v[0];
                let mut i = (start + step) % n;
                let mut k = 0;
                while k < n {
                    let q = fp(ring[i]);
                    let last = v[v.len() - 1];
                    if !(on[i] && near_vert(ring[i])) && (q[0] - c[0]).hypot(q[1] - c[1]) > reach {
                        // an off-vertex point past the reach: the step up to
                        // the reach circle only (pour sweep seed 757 case 14:
                        // a tangent point 4.3 h on, 655 nm off its corner
                        // untiled, 58 nm in a tile – the tile's side went on
                        // along the same line; seed 421 case 16: also when
                        // the point is off the copper – the opened edge ran
                        // straight on across a removed hatch line's root,
                        // which a tile clipped on the copper)
                        let (ux, uy) = (q[0] - last[0], q[1] - last[1]);
                        let (fx, fy) = (last[0] - c[0], last[1] - c[1]);
                        let aa = ux * ux + uy * uy;
                        let bb = 2.0 * (fx * ux + fy * uy);
                        let cc = fx * fx + fy * fy - reach * reach;
                        if aa > 0.0 && cc < 0.0 {
                            let t = ((-bb + (bb * bb - 4.0 * aa * cc).max(0.0).sqrt())
                                / (2.0 * aa))
                                .clamp(0.0, 1.0);
                            let e = [last[0] + t * ux, last[1] + t * uy];
                            if along(last, e) {
                                v.push(e);
                            }
                        }
                        break;
                    }
                    if !on[i] || !along(last, q) {
                        break;
                    }
                    v.push(q);
                    let d = (q[0] - c[0]).hypot(q[1] - c[1]);
                    if d > (CUSP_WALK + 3.0) * hf {
                        break;
                    }
                    i = (i + step) % n;
                    k += 1;
                }
                v
            };
            let sa = side(a, n - 1);
            let sb = side(b, 1);
            let crings = crings0();
            // the side `s` (opened ring) extended by the copper vertex after
            // its last one (run 69): when the opened ring leaves the copper
            // there (another neck's opening, a tile clip corner the opening
            // rounded), the turn at that last vertex is judged on the copper
            // edge leaving it, which every tile and the untiled run see
            // with the same direction. Walks the copper ring from the
            // side's first vertex (forward for `b`, backward for `a`
            // – copper and opening come out of the overlay with the same
            // ring orientation) through vertices on `s`; any vertex off `s`
            // before its end, or a side that ended at the walk limit, keeps
            // `s` unchanged
            let near_side = |q: [f64; 2], s: &[[f64; 2]]| {
                let tol = CUSP_MATCH * g;
                s.windows(2)
                    .any(|w| Line::new(w[0], w[1]).distance_2(&q) <= tol * tol)
            };
            let extended = |forward: bool, s: &[[f64; 2]]| -> Vec<[f64; 2]> {
                let mut out = s.to_vec();
                let p0 = s[0];
                let last = s[s.len() - 1];
                if (last[0] - p0[0]).hypot(last[1] - p0[1]) > (CUSP_WALK + 3.0) * hf {
                    return out;
                }
                let t = cgrid_();
                let Some(e) = nearest_edge(p0, (CUSP_ON * g) * (CUSP_ON * g)) else {
                    return out;
                };
                let (ri, i) = e.data;
                let r = &crings[ri];
                let m = r.len();
                let mut j = if forward { (i + 1) % m } else { i };
                let tol = CUSP_MATCH * g;
                // a vertex the copper ring visits twice (pieces touching):
                // which edge continues the side is ambiguous – seed 12
                // class, the opened ring went on along the other branch in
                // one tile
                let pinch = |q: [f64; 2]| {
                    t.intersecting_unique(AABB::from_corners(
                        [q[0] - tol, q[1] - tol],
                        [q[0] + tol, q[1] + tol],
                    ))
                    .into_iter()
                    .filter(|e| {
                        let (u, w) = (e.geom().from, e.geom().to);
                        (u[0] - q[0]).abs().max((u[1] - q[1]).abs()) <= tol
                            || (w[0] - q[0]).abs().max((w[1] - q[1]).abs()) <= tol
                    })
                    .count()
                        > 2
                };
                for _ in 0..m {
                    let q = fp(r[j]);
                    if s.len() == 1 && (q[0] - p0[0]).abs().max((q[1] - p0[1]).abs()) > tol {
                        // (not through a pinch vertex either – run 72, tiled
                        // sweep seed 602 case 71: untiled the copper ring
                        // ran on straight through it, a tile's ring turned
                        // 45° into the other piece's edge, which read as an
                        // arc turn)
                        if pinch(q) {
                            return out;
                        }
                        // only the chain's end on the copper side: the
                        // copper edge it lies on gives the direction (a
                        // tile's opening rounded the clip corner before the
                        // edge's far vertex – tiled sweep seed 42)
                        // … and the vertex after it, as for a side that
                        // reached that vertex (exact moves sweep seed 51:
                        // the opened ring's copy of it stood 9 grid units
                        // off in one quarter turn only)
                        out.push(q);
                        // (only where the opened ring turns with the copper
                        // there: its boundary runs along the next copper
                        // edge h / 4 past `q` – run 72, tiled sweep seed 602
                        // case 71: a hole's apex 15 µm from `q`, the web
                        // between them opened away, the opened ring ran on
                        // straight along the hole's edge while the copper
                        // turned 45°; a tile that clipped the side short saw
                        // the copper's turn as an arc turn)
                        let nv = fp(r[if forward {
                            (j + 1) % m
                        } else {
                            (j + m - 1) % m
                        }]);
                        let l = (nv[0] - q[0]).hypot(nv[1] - q[1]);
                        if l > 0.0 {
                            let f = (0.25 * hf).min(l / 2.0) / l;
                            let x = [q[0] + (nv[0] - q[0]) * f, q[1] + (nv[1] - q[1]) * f];
                            let e2 = (CUSP_ON * g) * (CUSP_ON * g);
                            if (0..n).any(|i| {
                                Line::new(fp(ring[i]), fp(ring[(i + 1) % n])).distance_2(&x) <= e2
                            }) {
                                out.push(nv);
                            }
                        }
                        return out;
                    }
                    // (the side's last vertex is a copper vertex to within
                    // CUSP_SIDE_VERT – the side walk's own test, run 72)
                    let vt = CUSP_SIDE_VERT as f64 * g;
                    if (q[0] - last[0]).abs() <= vt && (q[1] - last[1]).abs() <= vt {
                        if pinch(q) {
                            return out;
                        }
                        let nx = fp(r[if forward {
                            (j + 1) % m
                        } else {
                            (j + m - 1) % m
                        }]);
                        out.push(nx);
                        return out;
                    }
                    if !near_side(q, s) {
                        return out;
                    }
                    j = if forward {
                        (j + 1) % m
                    } else {
                        (j + m - 1) % m
                    };
                }
                out
            };
            let (ca, cb) = (extended(false, &sa), extended(true, &sb));
            // run 70 (tiled sweep seeds 42 / 68 / 93): a side that holds only
            // the chain's end, where the opened ring runs on straight along
            // the copper edge to a vertex that is no copper vertex (a
            // tangent point: the opening rounded the corner the edge ends
            // in), is that straight run – when the run reaches past the walk
            // limit, or ends where the opening rounded a tile's clip corner
            // (the copper edge ends on the window's boundary within
            // CUSP_CLIP_REACH · h of it). Untiled, the edge of seed 42 case
            // 138 ran on to a copper vertex past the walk limit (a long
            // side), while a tile clipped it and rounded the clip corner (a
            // one-vertex side: no direction, no cap). Shorter runs keep
            // refusing the cusp (neck sweep seed 228 case 71 – capping one
            // left a 0.77 h² thin whole piece)
            // (`k`: the side's vertex count – the copper edge leaving the
            // side's last vertex ends at `c[k]`)
            let at_clip = |c: &[[f64; 2]], k: usize, nx: [f64; 2]| {
                window.is_some_and(|w| {
                    c.len() > k && {
                        let q = c[k];
                        let e = CUSP_ON * g;
                        (nx[0] - q[0]).hypot(nx[1] - q[1]) <= CUSP_CLIP_REACH * hf
                            && ((q[0] - w.min.x as f64).abs() <= e
                                || (q[0] - w.max.x as f64).abs() <= e
                                || (q[1] - w.min.y as f64).abs() <= e
                                || (q[1] - w.max.y as f64).abs() <= e)
                    }
                })
            };
            // (a run past the walk limit is cut there: its far end may be a
            // regrowth vertex off the copper boundary – seed 195 case 102,
            // the opened ring ran on straight through a reflex copper vertex
            // that `drop_collinear` then dropped)
            // Run 72 (tiled sweep seed 325 case 47): not only one-vertex
            // sides – any side all of whose vertices lie within h / 2 of the
            // chain's end (no direction) runs on along the copper edge
            // leaving its last vertex, under the same rules; a tile clipped
            // that edge 1.2 mm on and rounded the clip corner, untiled it
            // reached a far copper vertex
            // the farthest copper vertex on the segment p → e (within
            // CUSP_ON_CHAIN of it) reached through copper vertices on it with
            // every step's midpoint on a copper edge (run 76)
            let copper_run_end = |p: [f64; 2], e: [f64; 2]| -> Option<[f64; 2]> {
                let (ux, uy) = (e[0] - p[0], e[1] - p[1]);
                let len = ux.hypot(uy);
                if len <= 0.0 {
                    return None;
                }
                let (dx, dy) = (ux / len, uy / len);
                let tr = CUSP_ON_CHAIN * g;
                let bb = AABB::from_corners(
                    [p[0].min(e[0]) - tr, p[1].min(e[1]) - tr],
                    [p[0].max(e[0]) + tr, p[1].max(e[1]) + tr],
                );
                let mut cand: Vec<(f64, [f64; 2])> = edge_tree()
                    .intersecting(bb)
                    .flat_map(|l| [l.geom().from, l.geom().to])
                    .filter_map(|q| {
                        let (fx, fy) = (q[0] - p[0], q[1] - p[1]);
                        let t = fx * dx + fy * dy;
                        (t > tr && t <= len && (fx * dy - fy * dx).abs() <= tr).then_some((t, q))
                    })
                    .collect();
                cand.sort_by(|a, b| {
                    a.0.total_cmp(&b.0)
                        .then(a.1[0].total_cmp(&b.1[0]))
                        .then(a.1[1].total_cmp(&b.1[1]))
                });
                cand.dedup_by(|a, b| a.1 == b.1);
                let r2 = tr * tr;
                let (mut prev, mut best) = (p, None);
                for (_, q) in cand {
                    let m = [(prev[0] + q[0]) / 2.0, (prev[1] + q[1]) / 2.0];
                    if edge_tree().within(m, r2).next().is_none() {
                        break;
                    }
                    best = Some(q);
                    prev = q;
                }
                best
            };
            let straight = |s: Vec<[f64; 2]>, c: &[[f64; 2]], ni: usize| -> Vec<[f64; 2]> {
                let p0 = s[0];
                if s.iter()
                    .any(|q| (q[0] - p0[0]).hypot(q[1] - p0[1]) >= 0.5 * hf)
                {
                    return s;
                }
                let k = s.len();
                let (last, nx) = (s[k - 1], fp(ring[ni]));
                let d = (nx[0] - last[0]).hypot(nx[1] - last[1]);
                let lim = (CUSP_WALK + 3.0) * hf - (last[0] - p0[0]).hypot(last[1] - p0[1]);
                let e = if d > lim {
                    [
                        last[0] + (nx[0] - last[0]) * lim / d,
                        last[1] + (nx[1] - last[1]) * lim / d,
                    ]
                } else {
                    nx
                };
                if (e[0] - p0[0]).hypot(e[1] - p0[1]) < 0.5 * hf
                    || !(d > lim || (on[ni] && at_clip(c, k, nx)))
                {
                    return s;
                }
                // along a copper edge, not a chord across the copper (within
                // CUSP_ON_CHAIN, as the chain's end itself – run 75, pour sweep
                // seed 782 case 32: the end 10 nm off a straight zone edge,
                // the run's midpoint 8.4 nm off untiled, 7.7 nm in a tile
                // whose clip shortened the run, at CUSP_ON = 8)
                let mid = [(last[0] + e[0]) / 2.0, (last[1] + e[1]) / 2.0];
                let r2 = (CUSP_ON_CHAIN * g) * (CUSP_ON_CHAIN * g);
                let e = if [mid, e]
                    .iter()
                    .any(|q| edge_tree().within(*q, r2).next().is_none())
                {
                    // run 76 (pour sweep seed 1818 case 14): the run leaves
                    // the copper before `e` – it ends at the last copper
                    // vertex on it instead (if still ≥ h / 2 out). A hatch
                    // line's root: the opened edge ran straight on across
                    // it, with a vertex at the copper corner in the tiles
                    // (the run ended there, a side) and without one untiled
                    // (the run reached the walk limit off the copper: no side)
                    match copper_run_end(last, e) {
                        Some(q) if (q[0] - p0[0]).hypot(q[1] - p0[1]) >= 0.5 * hf => q,
                        _ => return s,
                    }
                } else {
                    e
                };
                let mut out = s;
                out.push(e);
                out
            };
            let sa = {
                let k = sa.len();
                straight(sa, &ca, (a + n - k) % n)
            };
            let sb = {
                let k = sb.len();
                straight(sb, &cb, (b + k) % n)
            };
            // the chord from the side's start to where the side crosses the
            // circle of radius h / 2 around it (run 75, pour sweep seed 172
            // case 4: was the first vertex at ≥ h / 2 – a vertex 0.3 nm
            // inside that circle untiled and 2.6 nm outside in a tile, and the
            // direction jumped 13°)
            let dir = |s: &[[f64; 2]]| -> Option<(f64, f64)> {
                let c = s[0];
                let r = 0.5 * hf;
                let k = s
                    .iter()
                    .position(|q| (q[0] - c[0]).hypot(q[1] - c[1]) >= r)?;
                let (p, q) = (s[k - 1], s[k]);
                let (ux, uy) = (q[0] - p[0], q[1] - p[1]);
                let (fx, fy) = (p[0] - c[0], p[1] - c[1]);
                let aa = ux * ux + uy * uy;
                let bb = 2.0 * (fx * ux + fy * uy);
                let cc = fx * fx + fy * fy - r * r;
                let t = if aa > 0.0 {
                    ((-bb + (bb * bb - 4.0 * aa * cc).max(0.0).sqrt()) / (2.0 * aa)).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let (dx, dy) = (p[0] + t * ux - c[0], p[1] + t * uy - c[1]);
                let l = dx.hypot(dy);
                (l > 0.0).then(|| (dx / l, dy / l))
            };
            let (Some(da), Some(db)) = (dir(&sa), dir(&sb)) else {
                continue;
            };
            // run 74: the tip's directions from the copper apex when it has
            // one ([`cusp_caps`]' `apex`), else from the opened sides
            let ad = apex(chain[0], chain[chain.len() - 1]);
            let (da, db) = ad.as_ref().map_or((da, db), |x| (x.da, x.db));
            if da.0 * db.0 + da.1 * db.1 <= RIGHT_ANGLE_EPS {
                continue; // θ ≥ 90°: no tip
            }
            // a curved cusp: a side turns (polygonized arc) within the walk;
            // straight-sided tips are the corner patches' (≥ FLAT_TIP_MIN_DEG)
            // or keep the opening (sharper; UNVERIFIED, probe P1e)
            // (vertices within CUSP_SIMPLIFY of the last one kept are dropped
            // first – run 68, neck moves sweep seed 31 case 29: a 1 nm stair
            // at a side's corner hid the turn in the copper turned by 90°;
            // tiled sweep seed 7 case 33: a 4.5 nm stair made one in a tile)
            // (run 75, pour sweep seed 392 case 38: the first kept vertex at
            // least CUSP_FIRST_ARM · h from the chain's end – the end is a
            // regrowth intersection that strays by tens of nm, and its 1.9 µm
            // edge to a mid-edge vertex turned 0.49° against the copper side
            // untiled, a "curved" side, and less in a tile)
            let first_arm = (CUSP_FIRST_ARM * hf).max(CUSP_SIMPLIFY as f64);
            let turns = |s: &[[f64; 2]]| {
                let mut k: Vec<[f64; 2]> = Vec::with_capacity(s.len());
                for q in s {
                    let lim = if k.len() == 1 {
                        first_arm
                    } else {
                        CUSP_SIMPLIFY as f64
                    };
                    if k.last()
                        .is_none_or(|l| (q[0] - l[0]).hypot(q[1] - l[1]) > lim)
                    {
                        k.push(*q);
                    }
                }
                // only turns within the chain-to-window margin (run 69):
                // a tile sees every copper vertex there and the direction of
                // the edges leaving them
                let s0 = s[0];
                k.windows(3).any(|w| {
                    if (w[1][0] - s0[0]).hypot(w[1][1] - s0[1]) >= (CUSP_WALK + 1.0) * hf {
                        return false;
                    }
                    let (e1, e2) = (
                        (w[1][0] - w[0][0], w[1][1] - w[0][1]),
                        (w[2][0] - w[1][0], w[2][1] - w[1][1]),
                    );
                    let (l1, l2) = (e1.0.hypot(e1.1), e2.0.hypot(e2.1));
                    l1 > ARM_DIR_MIN * g
                        && l2 > ARM_DIR_MIN * g
                        && (e1.0 * e2.1 - e1.1 * e2.0).abs() / (l1 * l2) > CUSP_TURN_SIN
                        && (e1.0 * e2.0 + e1.1 * e2.1) / (l1 * l2) >= CUSP_ARC_TURN_COS
                })
            };
            // run 69: the turn test reads the sides extended by the copper
            // edge leaving their last vertex (`extended`) and counts only
            // turns within (CUSP_WALK + 1) h of the chain's end – tiled
            // sweep seed 48 class: the opened side ended at the first vertex
            // past the walk limit, the far copper vertex untiled and nothing
            // in a tile whose clip corner the opening had rounded, and the
            // turn into that last edge decided "curved". Direction, width
            // and cap still come from the opened sides alone (extending
            // those too gave cusps without a direction one – neck sweep
            // seed 228 case 71 left a 0.77 h² whole piece)
            if !turns(&ca) && !turns(&cb) {
                continue;
            }
            // run 74: … and the cap from the copper tip – the copper sides
            // walked from the apex, closed at the apex (the opened chain lies
            // inside it; ∩ copper and the opening trim the rest)
            let (sa, sb, chain) = match ad {
                Some(x) => (x.side_a, x.side_b, vec![x.c]),
                None => (sa, sb, chain),
            };
            let (bx, by) = (da.0 + db.0, da.1 + db.1);
            let bl = bx.hypot(by);
            if bl <= 0.0 {
                continue;
            }
            let bv = (bx / bl, by / bl);
            let nv = (-bv.1, bv.0);
            let o = [(sa[0][0] + sb[0][0]) / 2.0, (sa[0][1] + sb[0][1]) / 2.0];
            // run 67 (neck sweep seed 1720 case 116, Round): the sides must
            // hold copper between them. A slot's convex apex (reflex for
            // the copper) whose vertex the regrowth moved looks like a cusp
            // too – two void edges converging at < 90° – and its "cap" cut
            // the corner of the copper inside the slot that the corner
            // patches had given back
            let probe = Pt::new(
                (o[0] + bv.0 * CUSP_PROBE * hf).round() as Coord,
                (o[1] + bv.1 * CUSP_PROBE * hf).round() as Coord,
            );
            let rings = rings.get_or_init(|| {
                copper
                    .iter()
                    .flatten()
                    .map(|r| r.iter().map(|q| boolean::pt(*q)).collect())
                    .collect()
            });
            if !crate::dist::point_in_rings(probe, rings) {
                continue;
            }
            let uv = |q: [f64; 2]| {
                (
                    (q[0] - o[0]) * bv.0 + (q[1] - o[1]) * bv.1,
                    (q[0] - o[0]) * nv.0 + (q[1] - o[1]) * nv.1,
                )
            };
            // side polylines in (u, v), cut where u stops increasing
            let mono = |s: &[[f64; 2]]| -> Vec<(f64, f64)> {
                let mut out: Vec<(f64, f64)> = Vec::new();
                for q in s {
                    let p = uv(*q);
                    if out.last().is_some_and(|l| p.0 <= l.0) {
                        break;
                    }
                    out.push(p);
                }
                out
            };
            let (ua, ub) = (mono(&sa), mono(&sb));
            if ua.len() < 2 || ub.len() < 2 {
                continue;
            }
            let at = |s: &[(f64, f64)], t: f64| -> Option<f64> {
                s.windows(2).find(|w| w[0].0 <= t && t <= w[1].0).map(|w| {
                    let f = if w[1].0 > w[0].0 {
                        (t - w[0].0) / (w[1].0 - w[0].0)
                    } else {
                        0.0
                    };
                    w[0].1 + f * (w[1].1 - w[0].1)
                })
            };
            let t0 = ua[0].0.max(ub[0].0);
            let t1 = (t0 + CUSP_WALK * hf)
                .min(ua[ua.len() - 1].0)
                .min(ub[ub.len() - 1].0);
            if t1 <= t0 {
                continue;
            }
            let width = |t: f64| -> Option<f64> { Some(at(&ub, t)? - at(&ua, t)?) };
            let Some(w0) = width(t0) else { continue };
            let sgn = if w0 >= 0.0 { 1.0 } else { -1.0 };
            let need = 2.0 * hf;
            // run 75 (pour sweep seed 394 case 10): an h-disk tangent to
            // both sides leaves w0 ≤ 2h (= 2h where the sides are parallel at
            // the tangent points – a clearance arc meeting a side almost
            // tangentially); the overlay's tangent points scatter it by tens
            // of nm either way, and the cap (the whole regrowth arc) came and
            // went with that. Up to CUSP_W0_SLACK above 2h it is the
            // tangent case: cut at the chain's ends
            if sgn * w0 >= need + CUSP_W0_SLACK * hf {
                continue; // wide enough at the chain: nothing to cut
            }
            let mut ts: Vec<f64> = ua
                .iter()
                .chain(ub.iter())
                .map(|p| p.0)
                .filter(|&t| t > t0 && t < t1)
                .collect();
            ts.push(t1);
            ts.sort_by(|x, y| x.partial_cmp(y).unwrap());
            let mut prev = (t0, sgn * w0);
            let mut cut: Option<f64> = None;
            for &t in &ts {
                let Some(w) = width(t) else { break };
                let w = sgn * w;
                if w >= need {
                    let f = if w > prev.1 {
                        (need - prev.1) / (w - prev.1)
                    } else {
                        1.0
                    };
                    cut = Some(prev.0 + f * (t - prev.0));
                    break;
                }
                prev = (t, w);
            }
            if sgn * w0 >= need {
                cut = Some(t0);
            }
            let Some(tc) = cut else { continue };
            // a corner the patches handle is theirs
            let d = done.get_or_insert_with(|| {
                RTree::bulk_load(
                    patches
                        .iter()
                        .chain(tips.iter())
                        .filter_map(|sh| {
                            let mut it = sh.iter().flatten();
                            let f = fp(*it.next()?);
                            let (mut l, mut u) = (f, f);
                            for q in it {
                                let q = fp(*q);
                                l = [l[0].min(q[0]), l[1].min(q[1])];
                                u = [u[0].max(q[0]), u[1].max(q[1])];
                            }
                            Some(Rectangle::from_corners(l, u))
                        })
                        .collect(),
                )
            });
            if d.locate_in_envelope_intersecting(AABB::from_corners(lo, hi))
                .next()
                .is_some()
            {
                continue;
            }
            let world = |u: f64, v: f64| [o[0] + u * bv.0 + v * nv.0, o[1] + u * bv.1 + v * nv.1];
            let (va, vb) = (at(&ua, tc).unwrap(), at(&ub, tc).unwrap());
            // cap: chord end on side a, side a back to the chain, the chain,
            // side b up to the chord, chord end on side b (ring order)
            let mut cap: Vec<[f64; 2]> = vec![world(tc, va)];
            let na = ua.iter().take_while(|p| p.0 < tc).count();
            for k in (1..na).rev() {
                cap.push(sa[k]);
            }
            cap.extend(chain.iter().copied());
            let nb = ub.iter().take_while(|p| p.0 < tc).count();
            cap.extend(sb.iter().take(nb).skip(1).copied());
            cap.push(world(tc, vb));
            // a hair beyond the chord ends along it, so no sliver of the
            // side stays at the chord's corners (∩ copper trims)
            let ext = 2.0 * g;
            let (pa, pb) = (cap[0], cap[cap.len() - 1]);
            let e = (
                (pb[0] - pa[0]) / need.max(1.0),
                (pb[1] - pa[1]) / need.max(1.0),
            );
            let el = e.0.hypot(e.1).max(1e-12);
            let e = (e.0 / el * ext, e.1 / el * ext);
            cap[0] = [pa[0] - e.0, pa[1] - e.1];
            let last = cap.len() - 1;
            cap[last] = [pb[0] + e.0, pb[1] + e.1];
            let mut r: Vec<IP> = cap
                .iter()
                .map(|q| boolean::ip(Pt::new(q[0].round() as Coord, q[1].round() as Coord)))
                .collect();
            r.dedup();
            if r.len() < 3 {
                continue;
            }
            let m = r.len();
            let a2: i128 = (0..m)
                .map(|j| {
                    let (p, q) = (r[j], r[(j + 1) % m]);
                    p.x as i128 * q.y as i128 - q.x as i128 * p.y as i128
                })
                .sum();
            if a2 == 0 {
                continue;
            }
            if a2 < 0 {
                r.reverse();
            }
            caps.push(vec![r]);
        }
    }
    caps
}

/// Shortest first edge (fraction of h) from a chain's end that
/// [`cusp_caps`]' curved-side test looks at (run 75; later edges:
/// [`CUSP_SIMPLIFY`]).
const CUSP_FIRST_ARM: f64 = 1.0 / 16.0;

/// Slack (fraction of h) above `2h` within which [`cusp_caps`] still takes
/// the width at the chain's ends for the tangent case w0 = 2h (run 75).
const CUSP_W0_SLACK: f64 = 1.0 / 64.0;

/// A cusp tip read from the copper ([`cusp_caps`], run 74): apex vertex,
/// copper side polylines from the apex (backward = side `a`, forward = side
/// `b`), unit chord directions from the apex to distance `h` on each side.
struct Apex {
    c: [f64; 2],
    side_a: Vec<[f64; 2]>,
    side_b: Vec<[f64; 2]>,
    da: (f64, f64),
    db: (f64, f64),
}

/// Distance (grid units) within which an opened vertex lies on a copper edge
/// for [`cusp_caps`]' chain extraction (run 74: 16, was [`CUSP_ON`] = 8 – with
/// the copper apex, pour sweep seed 227 case 8 still differed at 8 and passes
/// at 16; regrowth vertices on copper edges stray by up to ~15 nm, run 73).
const CUSP_ON_CHAIN: f64 = 16.0;

/// Distance (grid units) within which [`cusp_caps`] snaps a regrowth vertex
/// next to a vertex on the copper onto a copper vertex (run 77: 2 µm).
const CUSP_SNAP_VERT: f64 = 2000.0;

/// Largest turn (30°, either way) of a copper vertex that an opened edge
/// running through it may leave the copper at ([`cusp_caps`], run 79).
const CUSP_PASS_TURN: f64 = std::f64::consts::PI / 6.0;

/// Largest distance (grid units) of a vertex from the line through its
/// neighbours for which [`cusp_caps`] drops it (run 69: 2; run 70: 4 – tiled
/// sweep seed 157 case 163, a tile's opened side carried a 13 nm jog pair
/// 0.4 h from the chain, each vertex 2.7 units off its neighbours' line, and
/// the side ended there; untiled it ran on straight; run 72: 10 – tiled sweep
/// seeds 234 / 298 / 364, a tile's jog pair 17 nm long on a straight copper
/// edge 0.24 h from the chain stood 4.2 units off). Overlay rounding moves
/// a mid-edge vertex by units; a polygonized arc's vertex stands at least its
/// sagitta (µm) off its chord's neighbours.
const CUSP_COLLINEAR: f64 = 10.0;

/// `ring` without the vertices that lie within `tol` grid units of the
/// segment between their neighbours (repeated until none is left; a ring
/// that would fall below 3 vertices is returned as it was).
pub(crate) fn drop_collinear(ring: &[IP], tol: f64) -> Vec<IP> {
    let mut r: Vec<IP> = ring.to_vec();
    loop {
        let n = r.len();
        if n <= 3 {
            return if n < 3 { ring.to_vec() } else { r };
        }
        let keep: Vec<bool> = (0..n)
            .map(|i| {
                let (p, q, w) = (r[(i + n - 1) % n], r[i], r[(i + 1) % n]);
                let (dx, dy) = ((w.x - p.x) as f64, (w.y - p.y) as f64);
                let l2 = dx * dx + dy * dy;
                if l2 == 0.0 {
                    return true;
                }
                // projection within `tol` past either end counts (run 70,
                // tiled sweep seeds 20 / 93: a reflex copper vertex the
                // opened ring runs straight through came as a 2-unit jog
                // pair in a tile – each vertex projected 1e-6 past its
                // neighbour – and stayed, while untiled it was one vertex and
                // went; the cusp side then ran on in the tile only)
                let t = ((q.x - p.x) as f64 * dx + (q.y - p.y) as f64 * dy) / l2;
                let slack = tol / l2.sqrt();
                if !(-slack..=1.0 + slack).contains(&t) {
                    return true;
                }
                let cross = ((q.x - p.x) as f64 * dy - (q.y - p.y) as f64 * dx).abs() / l2.sqrt();
                cross > tol
            })
            .collect();
        if keep.iter().all(|&k| k) {
            return r;
        }
        // never drop two neighbours in one pass (each test assumed the
        // other stays)
        let mut out = Vec::with_capacity(n);
        let mut dropped_prev = false;
        for i in 0..n {
            if !keep[i] && !dropped_prev && !(i == n - 1 && !keep[0]) {
                dropped_prev = true;
                continue;
            }
            dropped_prev = false;
            out.push(r[i]);
        }
        if out.len() == n {
            return r;
        }
        r = out;
    }
}

/// Margin (grid units) of the corner test's kite (run 53).
const KITE_EPS: f64 = 4.0;
/// The corner test's disk: no other edge within `DISK_FIT · h` of the disk
/// centre (run 53; was 1.42 h). Above 1 so that strips just wider than 2 h
/// keep their round ends (their give-back would end exactly at the arms'
/// ends, which a second pass reads differently); 1.1 against 1.42 halves
/// the second-pass losses of neck_props over 16 seeds × 2 joins.
const DISK_FIT: f64 = 1.1;
/// Largest convex turn (degrees) at an arm's far end after which the next
/// edge still counts as the side for the [`DISK_FIT`] test (run 55).
const CONT_TURN_DEG: f64 = 30.0;
/// Longest chain of edges past an arm's far end that may continue the
/// side (run 63; a polygonized arc of ≤ 30° has a handful of chords).
const CONT_CHAIN_MAX: usize = 32;
/// Reflex turn (radians, 1 nm stairs) a continuing chain may make.
const CONT_BACK_RAD: f64 = 0.01;
/// Deepest inward step (units of `h`) of a side just past a corner's
/// tangent point that the [`DISK_FIT`] test ignores (run 56: 0.25; run 63:
/// 0.3 – sweep seed 427 case 92, the far side of a notch the first pass's
/// opening cut where a 2.1 h strip meets a block stood 0.27 h inside the
/// arm's line, 1.064 h from the disk centre). Strip ends stay safe: the
/// opposite side stands ~2 h inside.
const STEP_DEPTH: f64 = 0.3;

/// Largest turn past the perpendicular (degrees) of an edge leaving a
/// corner arm's far end outward that the [`DISK_FIT`] step test ignores
/// (run 65: seed 894's notch edge turns 12.7°, seed 134's junction 49°).
const DIP_TURN_DEG: f64 = 20.0;

/// The part of segment `a`–`b` within distance `r` of `c` (None: none).
/// Closest point of segment `a`–`b` to `p`.
fn closest_on_segment(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> [f64; 2] {
    let d = [b[0] - a[0], b[1] - a[1]];
    let qa = d[0] * d[0] + d[1] * d[1];
    let t = if qa == 0.0 {
        0.0
    } else {
        (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / qa).clamp(0.0, 1.0)
    };
    [a[0] + t * d[0], a[1] + t * d[1]]
}

/// Index of the shape in `s` whose boundary comes nearest to `p`, and that
/// distance (model units).
fn nearest_piece(s: &Shapes, p: [f64; 2]) -> Option<(usize, f64)> {
    let mut best: Option<(usize, f64)> = None;
    for (k, sh) in s.iter().enumerate() {
        for ring in sh {
            let n = ring.len();
            for j in 0..n {
                let (a, b) = (boolean::pt(ring[j]), boolean::pt(ring[(j + 1) % n]));
                let q = closest_on_segment([a.x as f64, a.y as f64], [b.x as f64, b.y as f64], p);
                let d = (q[0] - p[0]).hypot(q[1] - p[1]);
                if best.is_none_or(|(_, bd)| d < bd) {
                    best = Some((k, d));
                }
            }
        }
    }
    best
}

/// Half size (in h) of the box around a corner's disk centre in which
/// [`corner_patches`] tells the corner's own copper from another piece's
/// (run 68). Non-acute corners only: `v` lies ≤ 1.42 h from `c`, the disk
/// test looks ≤ 1.1 h around it; 2 h keeps the box within 0.71 w + 1 w of
/// the corner – inside the 4 w tile margin.
const LOCAL_PIECE: f64 = 2.0;

fn clip_to_disk(a: [f64; 2], b: [f64; 2], c: [f64; 2], r: f64) -> Option<([f64; 2], [f64; 2])> {
    let d = [b[0] - a[0], b[1] - a[1]];
    let f = [a[0] - c[0], a[1] - c[1]];
    let qa = d[0] * d[0] + d[1] * d[1];
    let qb = 2.0 * (f[0] * d[0] + f[1] * d[1]);
    let qc = f[0] * f[0] + f[1] * f[1] - r * r;
    if qa == 0.0 {
        return (qc <= 0.0).then_some((a, a));
    }
    let disc = qb * qb - 4.0 * qa * qc;
    if disc < 0.0 {
        return None;
    }
    let sq = disc.sqrt();
    let (t0, t1) = (
        ((-qb - sq) / (2.0 * qa)).max(0.0),
        ((-qb + sq) / (2.0 * qa)).min(1.0),
    );
    if t0 > t1 {
        return None;
    }
    let at = |t: f64| [a[0] + t * d[0], a[1] + t * d[1]];
    Some((at(t0), at(t1)))
}

/// [`DISK_FIT`] for acute tips: 1.42 as before run 53 – with 1.1 the flat
/// cuts of more tips leave whole pieces thinner than 2 h (a right triangle
/// with 3.8 h legs on the budget board: two 45° tips cut, a pentagon 1.95 h
/// wide; probe P1d asks what RefEDA keeps there).
const ACUTE_DISK_FIT: f64 = 1.42;

/// Whether segment `a`–`b` meets the convex CCW polygon `poly` shrunk by
/// `eps` (each side moved inward by `eps`): Cyrus–Beck clipping of the
/// segment by the inner half-planes.
pub(crate) fn segment_meets_convex(a: [f64; 2], b: [f64; 2], poly: &[[f64; 2]], eps: f64) -> bool {
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    let d = [b[0] - a[0], b[1] - a[1]];
    let n = poly.len();
    for k in 0..n {
        let (p, q) = (poly[k], poly[(k + 1) % n]);
        let e = [q[0] - p[0], q[1] - p[1]];
        let len = e[0].hypot(e[1]);
        if len == 0.0 {
            continue;
        }
        // signed distance to the left of p→q, minus eps: f(t) = f0 + t·df > 0
        let f0 = (e[0] * (a[1] - p[1]) - e[1] * (a[0] - p[0])) / len - eps;
        let df = (e[0] * d[1] - e[1] * d[0]) / len;
        if df == 0.0 {
            if f0 <= 0.0 {
                return false;
            }
        } else {
            let t = -f0 / df;
            if df > 0.0 {
                t0 = t0.max(t);
            } else {
                t1 = t1.min(t);
            }
            if t0 >= t1 {
                return false;
            }
        }
    }
    true
}

/// Slack between the subject bbox and the lines beyond which clip vertices
/// are thinned (1 µm; nothing beyond the bbox can reach the result).
const TRIM_MARGIN: Coord = UM;

/// Thin a clip shape against box `r` (model units) without changing it
/// inside `r`: per side line of `r`, every maximal cyclic run of ≥ 3
/// consecutive vertices strictly beyond that line is replaced by its first
/// and last vertex. The removed path and the new chord both lie in the open
/// half-plane beyond the line, so the closed loop they form has winding
/// number 0 at every point outside that half-plane: the NonZero fill (alone
/// or united with other clips) is unchanged in `r`. No new coordinates are
/// made (no rounding). Contours with every vertex beyond one line are
/// dropped. Returns `false` when nothing is left. (DESIGN.md §6t)
pub(crate) fn trim_outside(shape: &mut Vec<Vec<IP>>, r: BBox) -> bool {
    let beyond = |side: usize, p: IP| {
        let q = boolean::pt(p);
        match side {
            0 => q.x < r.min.x,
            1 => q.x > r.max.x,
            2 => q.y < r.min.y,
            _ => q.y > r.max.y,
        }
    };
    shape.retain_mut(|c| {
        for side in 0..4 {
            let n = c.len();
            if n < 3 {
                return false;
            }
            let out: Vec<bool> = c.iter().map(|p| beyond(side, *p)).collect();
            let n_out = out.iter().filter(|o| **o).count();
            if n_out == n {
                return false;
            }
            if n_out < 3 {
                continue;
            }
            // scan from a vertex inside, so no run wraps around the start
            let s0 = out.iter().position(|o| !*o).unwrap();
            let mut keep = vec![true; n];
            let mut k = 0;
            while k < n {
                if !out[(s0 + k) % n] {
                    k += 1;
                    continue;
                }
                let mut e = k;
                while e + 1 < n && out[(s0 + e + 1) % n] {
                    e += 1;
                }
                for m in k + 1..e {
                    keep[(s0 + m) % n] = false;
                }
                k = e + 1;
            }
            let mut j = 0;
            c.retain(|_| {
                j += 1;
                keep[j - 1]
            });
        }
        c.len() >= 3
    });
    !shape.is_empty()
}

/// Mark the pieces that touch a same-net anchor object (shape intersection:
/// a piece is anchored if it contains an anchor point or one of its edges
/// touches an anchor object's shape, so a pad whose centre is cut away by another
/// net's clearance still connects through its edge).
pub(crate) fn anchored_pieces(
    board: &GeomBoard,
    layer: LayerId,
    pieces: &[Vec<Vec<Pt>>],
    bbs: &[BBox],
    anchors: &[ObjId],
) -> Vec<bool> {
    use crate::dist::{core_dist, Core, CoreKind};
    use rstar::primitives::{GeomWithData, Rectangle};
    use rstar::{RTree, AABB};
    let mut hit = vec![false; pieces.len()];
    for &id in anchors {
        let a = anchor_of(&board.get(id).unwrap().part_on(layer).unwrap().shape);
        for (k, rings) in pieces.iter().enumerate() {
            if !hit[k] && bbs[k].intersects(&BBox { min: a, max: a }) && point_in_rings(a, rings) {
                hit[k] = true;
            }
        }
    }
    // pieces not hit by a point: does any edge touch an anchor shape?
    let failed = anchors;
    if failed.is_empty() || hit.iter().all(|h| *h) {
        return hit;
    }
    type E = GeomWithData<Rectangle<[f64; 2]>, ObjId>;
    let tree: RTree<E> = RTree::bulk_load(
        failed
            .iter()
            .map(|&id| {
                let b = board.core(id, layer).bbox();
                GeomWithData::new(
                    Rectangle::from_corners(
                        [b.min.x as f64, b.min.y as f64],
                        [b.max.x as f64, b.max.y as f64],
                    ),
                    id,
                )
            })
            .collect(),
    );
    let fb = failed
        .iter()
        .map(|&id| board.core(id, layer).bbox())
        .reduce(|a, b| a.union(b))
        .unwrap();
    for (k, rings) in pieces.iter().enumerate() {
        if hit[k] || !bbs[k].intersects(&fb) {
            continue;
        }
        'piece: for ring in rings {
            let n = ring.len();
            for i in 0..n {
                let (p, q) = (ring[i], ring[(i + 1) % n]);
                let e = BBox::of_points(&[p, q]);
                if !e.intersects(&fb) {
                    continue;
                }
                let env = AABB::from_corners(
                    [e.min.x as f64, e.min.y as f64],
                    [e.max.x as f64, e.max.y as f64],
                );
                for cand in tree.locate_in_envelope_intersecting(env) {
                    let c = board.core(cand.data, layer);
                    let seg = Core::new(CoreKind::Seg(p, q), 0.0);
                    if core_dist(c, &seg) <= c.r + 1.0 {
                        hit[k] = true;
                        break 'piece;
                    }
                }
            }
        }
    }
    hit
}

pub(crate) fn rings_of(shape: &[Vec<IP>]) -> Vec<Vec<Pt>> {
    shape
        .iter()
        .map(|c| c.iter().map(|p| boolean::pt(*p)).collect())
        .collect()
}

/// Untiled pour (one overlay over the whole zone). Reference implementation;
/// [`crate::tiled::TiledPour`] gives the same copper and supports incremental
/// re-pour.
pub fn pour(
    board: &GeomBoard,
    layer: LayerId,
    net: Option<NetId>,
    zone: &Zone,
    rule: &dyn ClearanceRule,
    opts: &PourOpts,
) -> PourResult {
    let zbb = zone.bbox;
    let zone_s = &zone.shapes;
    let hatch = match opts.hatch {
        Some(h) => hatch_holes(zbb, zbb, &h),
        None => Vec::new(),
    };
    let qbb = zbb.inflate(pour_reach_on(board, layer, rule, opts));
    let (copper, anchors, n_obs) = pour_core(
        board, layer, net, zone_s, zone_s, &hatch, qbb, rule, opts, None,
    );
    // copper that meets only in a vertex is not connected (zero width)
    let mut copper = boolean::split_pinched(copper);
    let mut removed = 0;
    if opts.remove_islands || opts.min_island_area > 0.0 {
        let rings: Vec<Vec<Vec<Pt>>> = copper.iter().map(|s| rings_of(s)).collect();
        let bbs: Vec<BBox> = rings.iter().map(|r| BBox::of_points(&r[0])).collect();
        let mut keep = if opts.remove_islands {
            anchored_pieces(board, layer, &rings, &bbs, &anchors)
        } else {
            vec![true; copper.len()]
        };
        for (k, s) in copper.iter().enumerate() {
            if boolean::area(&vec![s.clone()]) < opts.min_island_area {
                keep[k] = false;
            }
        }
        let before = copper.len();
        let mut it = keep.iter();
        copper.retain(|_| *it.next().unwrap());
        removed = before - copper.len();
    }
    copper.sort_by_key(|s| s[0].iter().map(|p| (p.x, p.y)).min());
    PourResult {
        copper,
        obstacles: n_obs,
        islands_removed: removed,
    }
}

/// The clearance a pour of `net` keeps to `part` of `o`; `None` = none (it flows over the part, connects to it or
/// cuts a thermal relief).
pub(crate) fn kept_clearance(
    rule: &dyn ClearanceRule,
    o: &Obj,
    part: &crate::board::Part,
    zrep: &Obj,
    net: Option<NetId>,
    layer: LayerId,
    opts: &PourOpts,
) -> Option<Coord> {
    if part.hole {
        // drill hole (npth, or a plated barrel without land): the "Hole"
        // object-kind clearance from every pour, own net included – a
        // pour never connects to a barrel without land (§6v)
        return Some(rule.required_hole(o, zrep, layer).unwrap_or_else(|| {
            let other = Obj {
                net: None,
                ..zrep.clone()
            };
            rule.required_hole(o, &other, layer)
                .unwrap_or_else(|| rule.max_rule())
        }));
    }
    if same_net(o.net, net) {
        // RefEDA "no connect": keep the clearance of the pair rule
        // as if the nets differed (rule for zone net vs itself), or the
        // land's own closed gap
        return (connect_mode(o, layer, opts) == PadConnect::None)
            .then(|| closed_gap(o, layer).unwrap_or_else(|| zone_self_gap(rule, o, zrep, layer)));
    }
    zone_clearance(rule, o, zrep, layer, opts)
}

/// The gap a land that is not connected on `layer` brings itself.
fn closed_gap(o: &Obj, layer: LayerId) -> Option<Coord> {
    match o.connect_on(layer) {
        (Some(PadConnect::None), own) => own
            .closed_gap
            .map(|gap| gap.clamp(0, crate::model::MAX_NECK_WIDTH)),
        _ => None,
    }
}

/// The holes the pour cuts at clearance `cl` in a way of their own (measured
/// in RefEDA, Q-449): with square corners around a text box of another net
/// ([`text_box_obstacle`]) and a sharp rectangular pad, and with every side
/// taken as a track without width around a free region, as needed inside `qbb`
/// (see [`obstacle`], which cuts the hole when this is `None`).
pub(crate) fn measured_hole(
    o: &Obj,
    part: &crate::board::Part,
    cl: Coord,
    net: Option<NetId>,
    layer: LayerId,
    opts: &PourOpts,
    qbb: BBox,
) -> Option<Shapes> {
    let cl = crate::range::bounded_gap(cl);
    if part.hole {
        return None;
    }
    if same_net(o.net, net) && closed_gap(o, layer).is_some() {
        // in the form of a relief: square around a sharp rectangle (measured)
        return Some(relief_ring(
            &part.shape,
            cl,
            opts.tol,
            true,
            opts.relief_shape,
        ));
    }
    if o.kind == Kind::Region {
        return region_hole(part, cl, opts.tol, qbb);
    }
    if sharp_pad(o, part).is_some() {
        let square = ReliefShape {
            sharp_ring: true,
            ..ReliefShape::default()
        };
        return (cl > 0).then(|| relief_ring(&part.shape, cl, UM, true, square));
    }
    if same_net(o.net, net) {
        return None;
    }
    text_box_obstacle(o, part, cl)
}

/// Most sides of a region whose hole is put together side by side; a larger
/// one gets the plain offset.
const REGION_SIDES: usize = 400;

/// The sides near `qbb` only: the others change nothing within `cl` of the poured part.
fn region_hole(part: &crate::board::Part, cl: Coord, tol: Coord, qbb: BBox) -> Option<Shapes> {
    let crate::dist::CoreKind::Area(rings) = &part.core.kind else {
        return None;
    };
    if cl <= 0 || rings.iter().map(Vec::len).sum::<usize>() > REGION_SIDES {
        return None;
    }
    let mut parts = vec![boolean::to_polys(&part.shape, tol, true)];
    for ring in rings {
        for (i, a) in ring.iter().enumerate() {
            let side = [*a, ring[(i + 1) % ring.len()]];
            if !BBox::of_points(&side).intersects(&qbb) {
                continue;
            }
            let r = (cl + boolean::OBSTACLE_SLACK) as f64;
            let grown = boolean::convex_round(&side, r, tol, true);
            parts.push(vec![vec![crate::range::grown_ring(grown)]]);
        }
    }
    Some(boolean::union_all(parts.iter()))
}

/// Rotation of a pad with a sharp rectangle for a land.
fn sharp_pad(o: &Obj, part: &crate::board::Part) -> Option<f64> {
    match part.shape {
        Shape::Rect {
            rot_deg,
            corner: Corner::Sharp,
            ..
        } if o.kind == Kind::Pad => Some(rot_deg),
        _ => None,
    }
}

/// Clearance for a same-net "no connect" object: the rule for the pair with
/// the nets treated as different (the zone stand-in without a net).
fn zone_self_gap(rule: &dyn ClearanceRule, o: &Obj, zrep: &Obj, layer: LayerId) -> Coord {
    let other = Obj {
        net: None,
        ..zrep.clone()
    };
    rule.required(o, &other, layer)
        .unwrap_or_else(|| rule.max_rule())
}

/// Thermal relief obstacle: the gap ring around the pad with the pad itself
/// and the spoke channels cut out (one small local overlay).
pub fn thermal_obstacle(pad: &Shape, mode: PadConnect, tol: Coord) -> Shapes {
    thermal_obstacle_at(pad, spoke_centre(pad), mode, tol)
}

/// [`thermal_obstacle`] with the spokes leaving from `c` (see
/// [`spoke_origin`]); the channels reach past the ring from any `c`.
pub fn thermal_obstacle_at(pad: &Shape, c: Pt, mode: PadConnect, tol: Coord) -> Shapes {
    thermal_obstacle_shaped(pad, c, mode, tol, ReliefShape::default())
}

/// [`thermal_obstacle_at`] with the ring / diagonal-spoke form `rs`.
pub fn thermal_obstacle_shaped(
    pad: &Shape,
    c: Pt,
    mode: PadConnect,
    tol: Coord,
    rs: ReliefShape,
) -> Shapes {
    let PadConnect::Thermal {
        gap,
        spoke_hw,
        spokes,
        angle_deg,
    } = mode
    else {
        return Vec::new();
    };
    let lines = spoke_lines(pad, c, angle_deg, spokes, spoke_hw, rs);
    relief_obstacle(pad, gap, spoke_hw, &lines, tol, rs)
}

/// The relief ring of `pad` with a channel cut out along each of `lines`.
fn relief_obstacle(
    pad: &Shape,
    gap: Coord,
    spoke_hw: Coord,
    lines: &[SpokeLine],
    tol: Coord,
    rs: ReliefShape,
) -> Shapes {
    let ring = relief_ring(pad, gap, tol, true, rs);
    let mut ov = Overlay::new(64);
    ov.add_source(&ring, ShapeType::Subject);
    ov.add_source(&boolean::to_polys(pad, tol, false), ShapeType::Clip);
    for &line in lines {
        ov.add_contour(
            &spoke_channel(pad, gap, spoke_hw, line, rs),
            ShapeType::Clip,
        );
    }
    ov.overlay(OverlayRule::Difference, FillRule::NonZero)
}

/// The channel of one spoke: a rectangle (no round cap needed, it extends past the ring).
pub(crate) fn spoke_channel(
    pad: &Shape,
    gap: Coord,
    spoke_hw: Coord,
    (s, a): SpokeLine,
    rs: ReliefShape,
) -> Vec<IP> {
    let reach = spoke_reach(
        &pad.bbox(),
        s,
        if rs.sharp_ring { gap + gap / 2 } else { gap },
        spoke_hw,
    );
    let e = Pt::new(
        s.x + (reach as f64 * a.cos()) as Coord,
        s.y + (reach as f64 * a.sin()) as Coord,
    );
    let (dx, dy) = ((e.x - s.x) as f64, (e.y - s.y) as f64);
    let l = (dx * dx + dy * dy).sqrt();
    let (nx, ny) = (-dy / l * spoke_hw as f64, dx / l * spoke_hw as f64);
    let q = |p: Pt, sx: f64, sy: f64| Pt::new(p.x + sx.round() as Coord, p.y + sy.round() as Coord);
    let rect = [q(s, -nx, -ny), q(e, -nx, -ny), q(e, nx, ny), q(s, nx, ny)];
    crate::range::grown_ring(rect.to_vec())
}

/// Outer boundary of a relief: `pad` grown by `gap` – the rounded Minkowski
/// sum, or for a sharp rectangle under [`ReliefShape::sharp_ring`] the
/// rectangle grown with sharp corners (`circumscribe` adds the obstacle
/// slack). Shared by the pour and the starved-thermal check.
pub(crate) fn relief_ring(
    pad: &Shape,
    gap: Coord,
    tol: Coord,
    circumscribe: bool,
    rs: ReliefShape,
) -> Shapes {
    match pad {
        Shape::Rect {
            c,
            hx,
            hy,
            rot_deg,
            corner: Corner::Sharp,
        } if rs.sharp_ring && gap > 0 => {
            let d = gap
                + if circumscribe {
                    boolean::OBSTACLE_SLACK
                } else {
                    0
                };
            boolean::grown_polys(
                &Shape::Rect {
                    c: *c,
                    hx: hx + d,
                    hy: hy + d,
                    rot_deg: *rot_deg,
                    corner: Corner::Sharp,
                },
                tol,
                false,
            )
        }
        _ => boolean::inflated(pad, gap, tol, circumscribe),
    }
}

pub(crate) fn anchor_of(s: &Shape) -> Pt {
    match s {
        Shape::Circle { c, .. } | Shape::Rect { c, .. } | Shape::Octagon { c, .. } => *c,
        Shape::Arc {
            c,
            radius,
            start_deg,
            ..
        } => {
            let a = start_deg.to_radians();
            Pt::new(
                c.x + (*radius as f64 * a.cos()) as Coord,
                c.y + (*radius as f64 * a.sin()) as Coord,
            )
        }
        Shape::Capsule { a, .. } => *a,
        Shape::Polygon(p) => p.outer[0],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{GeomBoard, Obj};
    use crate::drc::UniformClearance;
    use crate::index::LayerMask;
    use tr_model::NetId;

    /// Winding number of point `q` (overlay grid units) around closed ring `c`.
    fn winding(c: &[IP], q: (f64, f64)) -> i32 {
        let mut w = 0;
        for i in 0..c.len() {
            let (a, b) = (c[i], c[(i + 1) % c.len()]);
            let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
            let cross = (bx - ax) * (q.1 - ay) - (q.0 - ax) * (by - ay);
            if ay <= q.1 && by > q.1 && cross > 0.0 {
                w += 1;
            } else if ay > q.1 && by <= q.1 && cross < 0.0 {
                w -= 1;
            }
        }
        w
    }

    #[test]
    fn trim_outside_keeps_winding_inside_box() {
        // random (often self-intersecting) rings around and across a box; after
        // trimming, the winding number of every probe point in the box is
        // unchanged and no new coordinates appear
        let mut r = crate::synth::Rng::new(77);
        let bx = BBox {
            min: Pt::new(-MM, -MM),
            max: Pt::new(MM, MM),
        };
        let g = |v: Coord| (v / GRID) as i32;
        let mut thinned = 0usize;
        for _ in 0..400 {
            let n_rings = r.range(1, 3) as usize;
            let mut shape: Vec<Vec<IP>> = Vec::new();
            for _ in 0..n_rings {
                let (cx, cy) = (r.range(-3 * MM, 3 * MM), r.range(-3 * MM, 3 * MM));
                let n = r.range(3, 40) as usize;
                let ring: Vec<IP> = (0..n)
                    .map(|k| {
                        let a = k as f64 / n as f64 * std::f64::consts::TAU
                            + r.range(0, 100) as f64 / 300.0;
                        let rad = r.range(MM / 10, 4 * MM) as f64;
                        IP::new(
                            g(cx + (rad * a.cos()) as Coord),
                            g(cy + (rad * a.sin()) as Coord),
                        )
                    })
                    .collect();
                shape.push(ring);
            }
            let before = shape.clone();
            let n0: usize = before.iter().map(|c| c.len()).sum();
            let kept = trim_outside(&mut shape, bx);
            let n1: usize = shape.iter().map(|c| c.len()).sum();
            thinned += n0 - n1;
            let all: std::collections::HashSet<(i32, i32)> =
                before.iter().flatten().map(|p| (p.x, p.y)).collect();
            assert!(
                shape.iter().flatten().all(|p| all.contains(&(p.x, p.y))),
                "new coordinate"
            );
            for _ in 0..200 {
                let q = (
                    r.range(-MM, MM) as f64 / GRID as f64 + 0.25,
                    r.range(-MM, MM) as f64 / GRID as f64 + 0.125,
                );
                let w0: i32 = before.iter().map(|c| winding(c, q)).sum();
                let w1: i32 = if kept {
                    shape.iter().map(|c| winding(c, q)).sum()
                } else {
                    0
                };
                assert_eq!(w0, w1, "winding changed at {q:?}");
            }
        }
        assert!(
            thinned > 1000,
            "test does not exercise the thinning ({thinned})"
        );
    }

    fn sq(h: Coord) -> Poly {
        Poly {
            outer: vec![
                Pt::new(-h, -h),
                Pt::new(h, -h),
                Pt::new(h, h),
                Pt::new(-h, h),
            ],
            holes: vec![],
        }
    }

    #[test]
    fn clearance_respected_and_islands_removed() {
        let objs = vec![
            // other-net via in the middle
            Obj::single(
                0,
                Kind::Via,
                LayerMask::single(0),
                Some(NetId(2)),
                Shape::Circle {
                    c: Pt::new(0, 0),
                    r: 300 * UM,
                },
            ),
            // same-net pad
            Obj::single(
                1,
                Kind::Pad,
                LayerMask::single(0),
                Some(NetId(1)),
                Shape::Rect {
                    c: Pt::new(3 * MM, 3 * MM),
                    hx: 500 * UM,
                    hy: 500 * UM,
                    rot_deg: 0.0,
                    corner: Corner::Sharp,
                },
            ),
            // other-net closed ring of track cutting off an island at the corner
            Obj::single(
                2,
                Kind::Track,
                LayerMask::single(0),
                Some(NetId(3)),
                Shape::Capsule {
                    a: Pt::new(-5 * MM, -3 * MM),
                    b: Pt::new(-3 * MM, -5 * MM),
                    hw: 100 * UM,
                },
            ),
            // other-net track running through the NE thermal spoke of the pad
            Obj::single(
                3,
                Kind::Track,
                LayerMask::single(0),
                Some(NetId(4)),
                Shape::Capsule {
                    a: Pt::new(3 * MM + 700 * UM, 3 * MM + 700 * UM),
                    b: Pt::new(5 * MM, 3 * MM + 700 * UM),
                    hw: 50 * UM,
                },
            ),
        ];
        let b = GeomBoard::new(1, BBox::around(Pt::new(0, 0), 10 * MM, 10 * MM), objs);
        let rule = UniformClearance(200 * UM);
        let r = pour(
            &b,
            0,
            Some(NetId(1)),
            &Zone::from_poly(&sq(5 * MM), UM),
            &rule,
            &PourOpts::default(),
        );
        assert_eq!(r.islands_removed, 1);
        assert_eq!(r.copper.len(), 1);
        // every copper vertex keeps >= clearance from the via (minus tolerance)
        let via = Shape::Circle {
            c: Pt::new(0, 0),
            r: 300 * UM,
        };
        for c in &r.copper[0] {
            for p in c {
                let d = crate::dist::distance(
                    &via,
                    &Shape::Circle {
                        c: boolean::pt(*p),
                        r: 0,
                    },
                );
                assert!(
                    d >= (200 * UM - 2 * NM) as f64 || d > MM as f64,
                    "vertex at {d}"
                );
            }
        }
        // no copper within clearance of the track through the spoke
        let trk = b.get(3).unwrap().shape().clone();
        for c in &r.copper[0] {
            for w in c.windows(2) {
                let e = Shape::Capsule {
                    a: boolean::pt(w[0]),
                    b: boolean::pt(w[1]),
                    hw: 0,
                };
                assert!(
                    crate::dist::distance(&trk, &e) >= (200 * UM - 2 * NM) as f64,
                    "copper edge too close to other-net track"
                );
            }
        }
        // pad is connected: its centre is copper
        let rings: Vec<Vec<Pt>> = r.copper[0]
            .iter()
            .map(|c| c.iter().map(|p| boolean::pt(*p)).collect())
            .collect();
        assert!(point_in_rings(Pt::new(3 * MM, 3 * MM), &rings));
        // gap ring exists: a point between pad edge and gap boundary but off-spoke is not copper
        assert!(!point_in_rings(Pt::new(3 * MM + 600 * UM, 3 * MM), &rings));
        // deterministic
        let r2 = pour(
            &b,
            0,
            Some(NetId(1)),
            &Zone::from_poly(&sq(5 * MM), UM),
            &rule,
            &PourOpts::default(),
        );
        assert_eq!(r.copper, r2.copper);
    }

    #[test]
    fn hatched_pour_has_holes() {
        let objs = vec![Obj::single(
            0,
            Kind::Via,
            LayerMask::single(0),
            Some(NetId(1)),
            Shape::Circle {
                c: Pt::new(0, 0),
                r: 300 * UM,
            },
        )];
        let b = GeomBoard::new(1, BBox::around(Pt::new(0, 0), 10 * MM, 10 * MM), objs);
        for diagonal in [false, true] {
            let opts = PourOpts {
                hatch: Some(Hatch {
                    line: 300 * UM,
                    pitch: MM,
                    diagonal,
                    lines: Default::default(),
                }),
                ..PourOpts::default()
            };
            let r = pour(
                &b,
                0,
                Some(NetId(1)),
                &Zone::from_poly(&sq(5 * MM), UM),
                &UniformClearance(200 * UM),
                &opts,
            );
            let a = boolean::area(&r.copper);
            let full = (10 * MM) as f64 * (10 * MM) as f64;
            // open fraction ~ (0.7)² = 0.49 minus the border
            assert!(
                a < 0.65 * full && a > 0.4 * full,
                "diagonal {diagonal}: {}",
                a / full
            );
            assert_eq!(r.copper.len(), 1, "hatch stays one connected piece");
        }
    }

    /// QUEUE Q-099: Hatch Mode Horizontal / Vertical = the border along the
    /// zone box plus parallel lines of ONE direction; the openings are
    /// strips from border to border.
    #[test]
    fn hatch_lines_of_one_direction_are_strips() {
        let objs = vec![Obj::single(
            0,
            Kind::Via,
            LayerMask::single(0),
            Some(NetId(1)),
            Shape::Circle {
                c: Pt::new(0, 0),
                r: 300 * UM,
            },
        )];
        let b = GeomBoard::new(1, BBox::around(Pt::new(0, 0), 10 * MM, 10 * MM), objs);
        let zone = Zone::from_poly(&sq(5 * MM), UM);
        let (line, pitch) = (300 * UM, MM);
        let full = (10 * MM) as f64 * (10 * MM) as f64;
        let mut areas = Vec::new();
        for lines in [HatchLines::Horizontal, HatchLines::Vertical] {
            let h = Hatch {
                line,
                pitch,
                diagonal: true,
                lines,
            };
            let holes = hatch_holes(zone.bbox, zone.bbox, &h);
            // 10 mm box, 0.3 mm border, period 1 mm: strips at 0.3, 1.3 … 8.3 (the next would cut the border)
            assert_eq!(holes.len(), 9, "{lines:?}");
            for r in &holes {
                let pts: Vec<Pt> = r.iter().map(|p| boolean::pt(*p)).collect();
                let bb = BBox::of_points(&pts);
                let (w, hgt) = (bb.max.x - bb.min.x, bb.max.y - bb.min.y);
                let (along, across) = if lines == HatchLines::Horizontal {
                    (w, hgt)
                } else {
                    (hgt, w)
                };
                assert_eq!(
                    (along, across),
                    (10 * MM - 2 * line, pitch - line),
                    "{lines:?}"
                );
                assert!(
                    bb.min.x >= zone.bbox.min.x + line && bb.max.x <= zone.bbox.max.x - line,
                    "border kept"
                );
                assert!(
                    bb.min.y >= zone.bbox.min.y + line && bb.max.y <= zone.bbox.max.y - line,
                    "border kept"
                );
            }
            let opts = PourOpts {
                hatch: Some(h),
                ..PourOpts::default()
            };
            let r = pour(
                &b,
                0,
                Some(NetId(1)),
                &zone,
                &UniformClearance(200 * UM),
                &opts,
            );
            let a = boolean::area(&r.copper);
            // 9 strips of 9.4 × 0.7 mm are open: 59.22 of 100 mm²
            assert!((a / full - 0.4078).abs() < 0.01, "{lines:?}: {}", a / full);
            assert_eq!(r.copper.len(), 1, "the border joins the lines");
            areas.push(a);
        }
        assert!(
            (areas[0] - areas[1]).abs() < 1e-6 * full,
            "a square zone: both directions leave the same copper"
        );
    }

    #[test]
    fn pad_with_covered_centre_still_anchors() {
        // the other-net via's clearance disc covers the same-net pad's centre;
        // the copper still touches the pad's ends, so it is not dead copper.
        let objs = vec![
            Obj::single(
                0,
                Kind::Pad,
                LayerMask::single(0),
                Some(NetId(1)),
                Shape::Rect {
                    c: Pt::new(0, 0),
                    hx: MM,
                    hy: 300 * UM,
                    rot_deg: 0.0,
                    corner: Corner::Sharp,
                },
            ),
            Obj::single(
                1,
                Kind::Via,
                LayerMask::single(0),
                Some(NetId(2)),
                Shape::Circle {
                    c: Pt::new(0, 0),
                    r: 200 * UM,
                },
            ),
        ];
        let b = GeomBoard::new(1, BBox::around(Pt::new(0, 0), 3 * MM, 3 * MM), objs);
        let opts = PourOpts {
            connect: PadConnect::Direct,
            ..PourOpts::default()
        };
        let r = pour(
            &b,
            0,
            Some(NetId(1)),
            &Zone::from_poly(&sq(2 * MM), UM),
            &UniformClearance(200 * UM),
            &opts,
        );
        assert_eq!(r.islands_removed, 0);
        assert_eq!(r.copper.len(), 1);
    }
}
