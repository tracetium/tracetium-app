//! Adapters between `tr_model` (the shared document model) and the geometry
//! core: copper objects → per-layer shapes, the model's clearance rules as a
//! [`ClearanceRule`], polygon pours → zones / pour options, pour results →
//! `tr_model::Shape`s.
//!
//! Conventions taken from tr-model (README): 1 unit = 10 pm, Y up, angles in
//! degrees CCW, primitives in absolute coordinates, `Copper(0)` = top.

use crate::board::{GeomBoard, Kind, Obj, Part, Pin};
use crate::boolean::{self, Shapes};
use crate::drc::ClearanceRule;
use crate::index::{LayerId, LayerMask, ObjId, Placement};
use crate::pour::{Hatch, PadConnect, PourOpts, ReliefAngles, Zone};
use crate::shape::*;
use std::collections::HashMap;
use tr_model::rules::{scope_matches_known, Known, NetScope, ObjCtx, Scope};
use tr_model::{
    Board, ConnectStyle, Contour, CopperRef, Layer, NetId, ObjKind, ObjectId, PadShape,
    PadShapeKind, PolygonId, PourFill, RegionKind, RuleKind,
};

/// Chord tolerance for contours with arc edges (regions, custom pads, outlines).
pub const CONTOUR_TOL: Coord = DEFAULT_CHORD_TOL;

/// Default thermal relief when neither pad, pour settings nor a rule says
/// otherwise (RefEDA's out-of-the-box polygon connect: relief, 4 entries,
/// 10 mil conductor, 10 mil air gap, 45°).
pub const DEFAULT_RELIEF: PadConnect = PadConnect::Thermal {
    gap: 2_540_000 * 10,
    spoke_hw: 2_540_000 * 5,
    spokes: 4,
    angle_deg: 45.0,
};

/// Spoke angle when nothing says otherwise (RefEDA default relief: 45°).
pub const DEFAULT_ANGLE: f64 = 45.0;

/// Spoke frame of model pours: spokes turn with the pad (probe P6, RefEDA
/// answered R20261105T2309: every relief hole is identical in the pad frame
/// for pads at 0° / 30° / 45°; flipped run 59 – board-absolute up to run 58;
/// `tests/thermal_rotated.rs` covers both).
pub const SPOKE_FRAME: crate::pour::SpokeFrame = crate::pour::SpokeFrame::Pad;

/// Relief form of rectangular lands in model pours (probes P6 / L3b, RefEDA
/// answered R20261105T2309, run 59): sharp rectangles get a sharp-cornered
/// air-gap ring, and diagonal spokes of non-square rectangles run through
/// the land's corners (`tests/relief_shape.rs`).
pub const RELIEF_SHAPE: crate::pour::ReliefShape = crate::pour::ReliefShape::REFEDA;

/// Spoke origin of custom pad shapes in model pours: the shape's bbox
/// centre until probe P5 answers whether RefEDA starts them at the pad
/// anchor (then this one constant flips; `tests/custom_pad.rs` covers both).
pub const SPOKE_ORIGIN: crate::pour::SpokeOrigin = crate::pour::SpokeOrigin::ShapeCentre;

/// Whether a zero-width slit / spike of the board OUTLINE (a double line,
/// which the overlay drops from the outline's area) keeps pours and planes
/// the edge distance away along both sides (`true`, behaviour runs 24–58)
/// or is ignored by them (`false`). RefEDA probe P3 outline half answered
/// R20261105T2309: the pour under a slit outline is the full square –
/// ignored, as the flat cut-out half (run 45); flipped run 59
/// (`tests/refeda_probes.rs::outline_slit_*` covers both). The board-edge
/// DRC follows the constant (run 59: `false` measures to the outline without
/// its slits, [`boolean::drop_ring_spikes`], so a pour never reports itself
/// at a slit it ignored; RefEDA's DRC along the slit is not probed – P3d).
pub const OUTLINE_SLITS: bool = false;

/// Spoke angle of plane reliefs whose plane-connect rule stores no angle:
/// 0° (spokes on the board axes) until probe L2 answers RefEDA's default
/// (then this one constant flips, e.g. to 45.0;
/// `tests/refeda_probes.rs::probe_l2_*` covers both).
pub const PLANE_RELIEF_ANGLE: f64 = 0.0;

/// A plane relief with zero conductor width: no spoke, the land is isolated
/// and a starved relief (`Isolated`, behaviour up to run 50) until probe L3
/// answers whether RefEDA connects it directly (then this one constant
/// flips; `tests/refeda_probes.rs::probe_l3_*` covers both).
pub const PLANE_ZERO_WIDTH_RELIEF: crate::pour::ZeroWidthRelief =
    crate::pour::ZeroWidthRelief::Isolated;

/// The same for a pour's polygon-connect relief (probe L3b, the pour half
/// of L3; independent of the plane answer). RefEDA answered R20261105T2309:
/// a closed ring (the pad grown by the gap), the pad isolated – `Isolated`
/// is verified.
pub const POUR_ZERO_WIDTH_RELIEF: crate::pour::ZeroWidthRelief =
    crate::pour::ZeroWidthRelief::Isolated;

/// Whether the plane net's `BoardOutlineClearance` rule (queried as kind
/// "Polygon") applies to internal-plane copper: `true` (behaviour since
/// run 14) pulls the plane back to max(pull-back, rule) and the board-edge
/// DRC measures plane pieces against the rule; `false` keeps the bare
/// stack-up pull-back and the board-edge DRC skips plane pieces. Unverified
/// (RefEDA probe L1); its answer flips this one constant
/// (`tests/refeda_probes_relief.rs::probe_l1_*` covers both).
pub const PLANE_EDGE_RULE: bool = true;

/// Erosion join of pour neck removal: `Miter` (a sub-width bridge is cut
/// flush, behaviour since run 45). Verified by probe P1c(a) R20261105T2309:
/// RefEDA pours each square exactly, no lens stub (`Round` would leave one;
/// `tests/neck_corner_loss.rs::probe_p1c_*` covers both).
pub const NECK_EROSION: crate::pour::NeckErosion = crate::pour::NeckErosion::Miter;

/// Pieces the pour's neck removal leaves thinner than the min width (flat
/// tip cuts of a small triangle → a hexagon no `2h` disk fits in): `Drop`.
/// RefEDA probe P1d answered R20261105T2309: the 0.85 mm triangle under
/// 15 mil necks pours no region at all (`Keep`, runs 45–58, left the
/// hexagon); flipped run 59 – `tests/neck_corner_loss.rs::probe_p1d_*`
/// covers both.
pub const THIN_PIECES: crate::pour::ThinPieces = crate::pour::ThinPieces::Drop;

/// Curved cusps (probe P1b, RefEDA R20261105T2309): `true` = cut flat where
/// the cusp between two round clearances reaches the min width, like the
/// straight-sided tips (`pour::remove_necks_cusps`); `false` (runs 45–59)
/// ends it in the opening's h-disk arc. Since run 60;
/// `tests/neck_corner_loss.rs::probe_p1b_*` covers both.
pub const CUSP_CUT: bool = true;

/// What a copper text is for clearance checks and pour obstacles (probe T1,
/// RefEDA R20261106T0407): `Box` = its text box ([`text_box`]) – RefEDA
/// measures clearance, reports shorts and cuts pours against that rectangle,
/// for plain and inverted, stroke and TrueType texts alike; `Glyphs` (runs
/// 13–60) = the stroke capsules / outlines (an inverted text its box minus the
/// glyphs). Since run 61; a provider can override it
/// ([`TextGeometry::copper`]). Planes still void the glyphs (unprobed).
pub const TEXT_COPPER: TextCopper = TextCopper::Box;

/// See [`TEXT_COPPER`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextCopper {
    Glyphs,
    Box,
}

/// tr-model connect style → pour connection mode, spokes at `angle_deg`
/// (from `RuleKind::PolygonConnectFull`; pad overrides carry
/// none and take the pour's angle, see [`crate::pour::connect_mode`]).
pub fn connect_of(c: ConnectStyle, angle_deg: f64) -> PadConnect {
    match c {
        ConnectStyle::Direct => PadConnect::Direct,
        ConnectStyle::NoConnect => PadConnect::None,
        ConnectStyle::Relief {
            conductor_width,
            entries,
            air_gap,
        } => PadConnect::Thermal {
            gap: air_gap,
            spoke_hw: conductor_width / 2,
            spokes: entries,
            angle_deg,
        },
    }
}

/// Closed ring of a contour; arcs flattened with chord error ≤ `tol`.
pub fn ring_of(c: &Contour, tol: Coord) -> Vec<Pt> {
    c.flatten(tol)
}

/// tr-model area → geometry polygon (even-odd rings).
pub fn poly_of(s: &tr_model::Shape, tol: Coord) -> Poly {
    Poly {
        outer: ring_of(&s.outer, tol),
        holes: s.holes.iter().map(|h| ring_of(h, tol)).collect(),
    }
}

/// Pad copper shape at `pos` rotated by `rot` (degrees).
pub fn pad_shape(ps: &PadShape, pos: Pt, rot: f64) -> Shape {
    match ps {
        PadShape::Simple {
            kind,
            size_x,
            size_y,
            offset,
        } => {
            let c = Pt::new(pos.x + offset.x, pos.y + offset.y).rotated(pos, rot);
            let (hx, hy) = (size_x / 2, size_y / 2);
            let m = hx.min(hy);
            match kind {
                PadShapeKind::Round if hx == hy => Shape::Circle { c, r: hx },
                PadShapeKind::Round => {
                    // obround: capsule along the long axis
                    let (a, b) = if hx > hy {
                        (Pt::new(c.x - (hx - hy), c.y), Pt::new(c.x + (hx - hy), c.y))
                    } else {
                        (Pt::new(c.x, c.y - (hy - hx)), Pt::new(c.x, c.y + (hy - hx)))
                    };
                    Shape::Capsule {
                        a: a.rotated(c, rot),
                        b: b.rotated(c, rot),
                        hw: m,
                    }
                }
                PadShapeKind::Rect => Shape::Rect {
                    c,
                    hx,
                    hy,
                    rot_deg: rot,
                    corner: Corner::Sharp,
                },
                PadShapeKind::RoundedRect { radius_pct } => {
                    let r = (m as i128 * (*radius_pct).min(100) as i128 / 100) as Coord;
                    Shape::Rect {
                        c,
                        hx,
                        hy,
                        rot_deg: rot,
                        corner: Corner::Round(r),
                    }
                }
                PadShapeKind::Octagon => Shape::Octagon {
                    c,
                    hx,
                    hy,
                    rot_deg: rot,
                },
                PadShapeKind::Chamfered {
                    chamfer_pct,
                    corners,
                } => {
                    let k = (m as i128 * (*chamfer_pct).min(100) as i128 / 100) as Coord;
                    if corners & 0xF == 0xF || k == 0 {
                        let k = if corners & 0xF == 0 { 0 } else { k };
                        let corner = if k == 0 {
                            Corner::Sharp
                        } else {
                            Corner::Chamfer(k)
                        };
                        return Shape::Rect {
                            c,
                            hx,
                            hy,
                            rot_deg: rot,
                            corner,
                        };
                    }
                    // bit 0 = top-left, 1 = top-right, 2 = bottom-left, 3 = bottom-right (Y up)
                    let has = |bit: u8| corners & (1 << bit) != 0;
                    let mut ring = Vec::new();
                    let mut corner = |p: Pt, chamf: bool, from: (i64, i64), to: (i64, i64)| {
                        if chamf {
                            ring.push(Pt::new(p.x + from.0 * k, p.y + from.1 * k));
                            ring.push(Pt::new(p.x + to.0 * k, p.y + to.1 * k));
                        } else {
                            ring.push(p);
                        }
                    };
                    // CCW: bottom-left, bottom-right, top-right, top-left
                    corner(Pt::new(c.x - hx, c.y - hy), has(2), (0, 1), (1, 0));
                    corner(Pt::new(c.x + hx, c.y - hy), has(3), (-1, 0), (0, 1));
                    corner(Pt::new(c.x + hx, c.y + hy), has(1), (0, -1), (-1, 0));
                    corner(Pt::new(c.x - hx, c.y + hy), has(0), (1, 0), (0, -1));
                    Shape::Polygon(Poly {
                        outer: ring.into_iter().map(|p| p.rotated(c, rot)).collect(),
                        holes: vec![],
                    })
                }
            }
        }
        PadShape::Custom { shape } => {
            let moved = tr_model::Shape {
                outer: shape.outer.rotated(Pt::new(0, 0), rot).translated(pos),
                holes: shape
                    .holes
                    .iter()
                    .map(|h| h.rotated(Pt::new(0, 0), rot).translated(pos))
                    .collect(),
            };
            Shape::Polygon(poly_of(&moved, CONTOUR_TOL))
        }
    }
}

/// Per-layer part kind before grouping: a land / copper shape, a plated
/// barrel without land, or a non-plated hole (see [`Part::hole`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum PartTag {
    Copper,
    Barrel,
    Npth,
}

/// Group per-layer shapes into parts with disjoint layer masks.
fn group_parts_h(items: Vec<(LayerId, Shape, PartTag)>) -> Vec<Part> {
    let mut groups: Vec<(LayerMask, Shape, PartTag)> = Vec::new();
    for (l, s, h) in items {
        if let Some(g) = groups.iter_mut().find(|g| g.1 == s && g.2 == h) {
            g.0 .0 |= 1 << l;
        } else {
            groups.push((LayerMask::single(l), s, h));
        }
    }
    groups
        .into_iter()
        .map(|(m, s, h)| match h {
            PartTag::Copper => Part::new(m, s),
            PartTag::Barrel => Part::barrel(m, s),
            PartTag::Npth => Part::npth(m, s),
        })
        .collect()
}

/// A pad land that is no copper at all (zero size).
fn degenerate_land(s: &PadShape) -> bool {
    matches!(s, PadShape::Simple { size_x, size_y, .. } if *size_x <= 0 || *size_y <= 0)
}

/// Per-layer shapes of a pad incl. its drill (DESIGN.md §6b): the land where
/// there is one that holds the drill; else the drill itself – copper (barrel)
/// when plated, an npth part otherwise.
fn pad_items(p: &tr_model::Pad, n: u8, strip: u64) -> Vec<(LayerId, Shape, PartTag)> {
    let drill = p.hole.as_ref().filter(|h| h.diameter > 0).map(|h| {
        let c = (p.position + h.offset).rotated(p.position, p.rotation);
        (
            crate::holes::hole_shape(&h.kind, c, h.diameter, p.rotation),
            h.plated,
        )
    });
    let mut out = Vec::new();
    for l in 0..n {
        // a stripped (unused, removed) land leaves the drill / plated barrel
        let land = if strip >> l & 1 == 1 {
            None
        } else {
            p.shape_on(l, n)
                .filter(|s| !degenerate_land(s))
                .map(|s| pad_shape(s, p.position, p.rotation))
        };
        match (land, &drill) {
            (Some(s), None) => out.push((l, s, PartTag::Copper)),
            (Some(s), Some((d, plated))) => {
                if crate::dist::contains(&s, d) {
                    out.push((l, s, PartTag::Copper));
                } else if *plated {
                    // plated: the land is the copper (a drill breaking out is an
                    // annular-ring error); a land inside the drill (inner-layer
                    // size below the hole) leaves the barrel as the copper edge
                    // (main's R3 RefEDA DRC finding 3, run 34)
                    let s = if crate::dist::contains(d, &s) {
                        d.clone()
                    } else {
                        s
                    };
                    out.push((l, s, PartTag::Copper));
                } else {
                    // non-plated drill not held by its land: no copper on this layer
                    out.push((l, d.clone(), PartTag::Npth));
                }
            }
            (None, Some((d, plated))) => out.push((
                l,
                d.clone(),
                if *plated {
                    PartTag::Barrel
                } else {
                    PartTag::Npth
                },
            )),
            (None, None) => {}
        }
    }
    out
}

fn copper_index(l: Layer, n: u8) -> Option<LayerId> {
    match l {
        Layer::Copper(i) if i < n => Some(i),
        _ => None,
    }
}

/// Geometry object of a pad whose lands on the layers in the bit mask
/// `strip` are removed (unused inner pad shapes, see [`crate::unused`]): a
/// stripped layer keeps only the drill (plated barrel / NPTH hole).
pub fn pad_obj(p: &tr_model::Pad, n: u8, strip: u64) -> Option<Obj> {
    let parts = group_parts_h(pad_items(p, n, strip));
    (!parts.is_empty()).then(|| Obj {
        id: p.id.0,
        kind: Kind::Pad,
        net: p.net,
        clearance: p.clearance,
        connect: p.connect.map(|c| connect_of(c, DEFAULT_ANGLE)),
        comp: p.component.map(|c| c.0),
        pin: Some(Pin::of(p)),
        smd: p.is_smd(),
        rot_deg: p.rotation,
        anchor: None,
        parts,
    })
}

/// Geometry object for a copper primitive (`None` for non-copper objects or
/// objects without copper on any layer).
pub fn obj_of(c: CopperRef<'_>, n: u8) -> Option<Obj> {
    obj_of_planes(c, n, 0)
}

/// [`obj_of`] on a board whose copper layers in the bit mask `planes` are
/// negative planes ([`crate::plane`]): pads and vias keep only their drill
/// (barrel) there, primitives drawn on a plane layer are plane voids, not
/// copper.
pub fn obj_of_planes(c: CopperRef<'_>, n: u8, planes: u64) -> Option<Obj> {
    let on_plane = |l: Layer| matches!(l, Layer::Copper(i) if planes >> i & 1 == 1);
    match c {
        CopperRef::Track(t) if on_plane(t.layer) => return None,
        CopperRef::Arc(t) if on_plane(t.layer) => return None,
        CopperRef::Fill(t) if on_plane(t.layer) => return None,
        CopperRef::Region(t) if on_plane(t.layer) => return None,
        CopperRef::Polygon(t) if on_plane(t.layer) => return None,
        _ => {}
    }
    let id = c.id().0;
    let net = c.net();
    let one = |kind, l: Layer, s: Shape| {
        copper_index(l, n).map(|i| Obj::single(id, kind, LayerMask::single(i), net, s))
    };
    let o = match c {
        CopperRef::Track(t) => one(
            Kind::Track,
            t.layer,
            Shape::Capsule {
                a: t.start,
                b: t.end,
                hw: t.width / 2,
            },
        ),
        CopperRef::Arc(a) => {
            let mut sweep = tr_model::units::norm_deg(a.end_angle - a.start_angle);
            if sweep == 0.0 {
                sweep = 360.0;
            }
            one(
                Kind::Arc,
                a.layer,
                Shape::Arc {
                    c: a.center,
                    radius: a.radius,
                    start_deg: a.start_angle,
                    sweep_deg: sweep,
                    hw: a.width / 2,
                },
            )
        }
        CopperRef::Via(v) => {
            // spanned layers without a land (diameter <= hole) keep the plated barrel
            let items: Vec<(LayerId, Shape, PartTag)> = (0..n)
                .filter(|l| v.spans(*l))
                .filter_map(|l| {
                    let land = if planes >> l & 1 == 1 {
                        0
                    } else {
                        v.diameter_on(l).unwrap_or(0)
                    };
                    let d = land.max(v.hole);
                    let tag = if land > v.hole {
                        PartTag::Copper
                    } else {
                        PartTag::Barrel
                    };
                    (d > 0).then_some((
                        l,
                        Shape::Circle {
                            c: v.position,
                            r: d / 2,
                        },
                        tag,
                    ))
                })
                .collect();
            let parts = group_parts_h(items);
            (!parts.is_empty()).then_some(Obj {
                id,
                kind: Kind::Via,
                net,
                clearance: None,
                connect: None,
                comp: None,
                pin: None,
                smd: false,
                rot_deg: 0.0,
                anchor: None,
                parts,
            })
        }
        CopperRef::Pad(p) => pad_obj(p, n, planes),
        CopperRef::Fill(f) => {
            let r = tr_model::Rect::new(f.corner1, f.corner2);
            let s = Shape::Rect {
                c: r.center(),
                hx: (r.max.x - r.min.x) / 2,
                hy: (r.max.y - r.min.y) / 2,
                rot_deg: f.rotation,
                corner: Corner::Sharp,
            };
            one(Kind::Fill, f.layer, s)
        }
        CopperRef::Region(r) => {
            // RefEDA probe P4 (run 45): a region without area (collinear
            // vertices) is no obstacle to a pour – it is no copper here at
            // all (pour, DRC and connectivity alike, so the pour stays clean)
            let poly = poly_of(&r.shape, CONTOUR_TOL);
            if boolean::ring_is_flat(&poly.outer) {
                return None;
            }
            one(Kind::Region, r.layer, Shape::Polygon(poly))
        }
        CopperRef::Polygon(p) => {
            // the computed fill (if poured) is copper; all pieces as one even-odd area
            let fill = p.fill.as_ref().filter(|f| !f.is_empty())?;
            let mut rings: Vec<Vec<Pt>> = Vec::new();
            for s in fill {
                rings.push(ring_of(&s.outer, CONTOUR_TOL));
                rings.extend(s.holes.iter().map(|h| ring_of(h, CONTOUR_TOL)));
            }
            let outer = rings.remove(0);
            one(
                Kind::Pour,
                p.layer,
                Shape::Polygon(Poly {
                    outer,
                    holes: rings,
                }),
            )
        }
    };
    let comp = match c {
        CopperRef::Track(t) => t.component,
        CopperRef::Arc(t) => t.component,
        CopperRef::Fill(t) => t.component,
        CopperRef::Region(t) => t.component,
        CopperRef::Pad(t) => t.component,
        CopperRef::Via(t) => t.component,
        CopperRef::Polygon(_) => None,
    };
    o.filter(|o| !o.parts.is_empty()).map(|mut o| {
        o.comp = comp.map(|c| c.0);
        o
    })
}

/// The pad a copper region is the shape of (tr-model 0.16 `Region::pad`,
/// RefEDA custom pad shapes: the pad itself is a tiny anchor), if that pad
/// exists.
pub fn linked_pad<'a>(b: &'a Board, r: &tr_model::Region) -> Option<&'a tr_model::Pad> {
    r.pad.and_then(|p| b.pad(p))
}

/// Copper regions that are the shape of pad `pad` (custom pad shapes).
pub fn pad_regions(
    b: &Board,
    pad: tr_model::PadId,
) -> impl Iterator<Item = &tr_model::Region> + '_ {
    b.regions()
        .iter()
        .filter(move |r| r.pad == Some(pad) && r.kind == RegionKind::Copper && !r.flags.keepout)
}

/// A custom pad shape region takes its pad's role (DESIGN.md §6y): kind
/// `Pad` (SMD or not like the pad), the pad's pin, connect override and
/// component, the pad's net when the region has none – so pours give it the
/// pad's thermal / direct connect, and rules scoped `IsPad` / `InComponent`
/// match it. Other objects are unchanged.
pub fn apply_pad_role(b: &Board, c: &CopperRef<'_>, o: &mut Obj) {
    if let CopperRef::Pad(p) = c {
        if anchor_covered(b, p, o) {
            o.connect = Some(PadConnect::Direct);
        }
        return;
    }
    let CopperRef::Region(r) = c else { return };
    let Some(p) = linked_pad(b, r) else { return };
    o.kind = Kind::Pad;
    o.anchor = Some(p.position);
    o.pin = Some(Pin::of(p));
    o.smd = p.is_smd();
    o.connect = p.connect.map(|c| connect_of(c, DEFAULT_ANGLE));
    if o.net.is_none() {
        o.net = p.net;
    }
    if o.comp.is_none() {
        o.comp = p.component.map(|c| c.0);
    }
    if o.clearance.is_none() {
        o.clearance = p.clearance;
    }
}

/// The anchor of a custom pad shape (a pad with at least one linked copper
/// region) whose every copper layer carries one of its regions: the shapes
/// stand for the pad there, so the pour treats the anchor as direct – no
/// relief ring or spokes of its own, which could cut the shape's spoke
/// channels when the anchor lies closer to the shape edge than the air gap
/// (DESIGN.md §6y, run 44). Anchors with a land on a layer without a shape
/// keep their own connect style.
fn anchor_covered(b: &Board, p: &tr_model::Pad, o: &Obj) -> bool {
    let n = b.copper_count();
    let mut cover = 0u64;
    for r in pad_regions(b, p.id) {
        if let Some(l) = copper_index(r.layer, n) {
            cover |= 1 << l;
        }
    }
    let lands = o
        .parts
        .iter()
        .filter(|q| !q.hole)
        .fold(0u64, |a, q| a | q.layers.0);
    cover != 0 && lands & !cover == 0
}

/// [`obj_of_planes`] + [`apply_pad_role`].
fn model_obj(b: &Board, c: CopperRef<'_>, n: u8, planes: u64) -> Option<Obj> {
    let mut o = obj_of_planes(c, n, planes)?;
    apply_pad_role(b, &c, &mut o);
    Some(o)
}

/// Copper reference of any model object id (None if not copper).
pub fn copper_ref(b: &Board, id: ObjectId) -> Option<CopperRef<'_>> {
    use tr_model::*;
    let raw = id.0;
    Some(match b.kind_of(id)? {
        ObjKind::Track => CopperRef::Track(b.track(TrackId(raw))?),
        ObjKind::Arc => CopperRef::Arc(b.arc(ArcId(raw))?),
        ObjKind::Via => CopperRef::Via(b.via(ViaId(raw))?),
        ObjKind::Pad => CopperRef::Pad(b.pad(PadId(raw))?),
        ObjKind::Fill => CopperRef::Fill(b.fill(FillId(raw))?),
        ObjKind::Region => {
            let r = b.region(RegionId(raw))?;
            if r.kind != RegionKind::Copper || r.flags.keepout {
                return None;
            }
            CopperRef::Region(r)
        }
        ObjKind::Polygon => CopperRef::Polygon(b.polygon(PolygonId(raw))?),
        _ => return None,
    })
}

/// Glyph geometry of one board text, in board coordinates (rotation,
/// mirroring, special strings already applied by the provider).
#[derive(Clone, Debug)]
pub enum TextGeom {
    /// Stroke font: centre-line polylines drawn with round ends and joins of
    /// width `width` (normally `Text::stroke_width`).
    Strokes { lines: Vec<Vec<Pt>>, width: Coord },
    /// Filled outlines (TrueType glyphs, barcode bars): areas, holes as
    /// rings of the same polygon (even-odd).
    Areas(Vec<Poly>),
}

/// Source of copper text geometry: the glyphs (ink) only – an inverted text
/// (`Text::inverted`, tr-model 0.10.0) is knocked out of its box by
/// [`text_shapes`], so the provider never applies the inversion itself.
/// tr-geom has no font of its own: the shared
/// stroke-font module (tr-render / tr-out, R4 – model request #8)
/// plugs in here. Without a provider texts are not copper for tr-geom (no
/// clearance, no pour obstacle) – the state before run 13.
pub trait TextGeometry: Send + Sync {
    /// Geometry of `t`, `None` = nothing to draw (empty string, unsupported font).
    fn geometry(&self, b: &Board, t: &tr_model::Text) -> Option<TextGeom>;
    /// Copper model of the texts (default [`TEXT_COPPER`]).
    fn copper(&self) -> TextCopper {
        TEXT_COPPER
    }
}

/// Area of a text's copper from `geom` (strokes as round capsules; an
/// inverted text is its box minus the glyphs, [`inverted_box`]), grid
/// shapes circumscribed with chord tolerance `tol`; `None` when the provider
/// gives nothing.
pub fn text_shapes(
    b: &Board,
    t: &tr_model::Text,
    geom: &dyn TextGeometry,
    tol: Coord,
) -> Option<Shapes> {
    let g = geom.geometry(b, t)?;
    let ink = glyph_shapes_of(&g, tol);
    if inverts(t) {
        // run 61 (probe T1): the box is RefEDA's text box + border
        let bx = text_box_of(t, &g)?;
        let rect = boolean::to_polys(
            &Shape::Polygon(Poly {
                outer: bx.to_vec(),
                holes: vec![],
            }),
            tol,
            false,
        );
        return Some(boolean::difference(&rect, &ink));
    }
    Some(ink)
}

/// The text carries an inverted box ([`text_box`] includes the border); a
/// barcode's inversion is `BarcodeParams::inverted` (the provider's bars).
fn inverts(t: &tr_model::Text) -> bool {
    t.inverted.is_some() && !matches!(t.font, tr_model::Font::Barcode { .. })
}

/// RefEDA's text box (probe T1, RefEDA R20261106T0407), corners in board
/// coordinates, counter-clockwise in the text frame: a rectangle in the
/// text's frame (rotated by `Text::rotation` about `Text::position`; a
/// mirrored text's glyphs are mirrored by the provider, so its box is too)
/// around the INK – stroke glyphs: the centre-line extents grown by the FULL
/// stroke width on every side (T1: the left edge sits one width before every
/// glyph, unverified against the shared stroke font); outline glyphs
/// (TrueType, barcode bars): the outline extents. An inverted text adds its
/// border (x along the text, y across). `None` when the provider gives
/// nothing. Corners rounded outward to whole nm in the text frame.
pub fn text_box(b: &Board, t: &tr_model::Text, geom: &dyn TextGeometry) -> Option<[Pt; 4]> {
    text_box_of(t, &geom.geometry(b, t)?)
}

fn text_box_of(t: &tr_model::Text, g: &TextGeom) -> Option<[Pt; 4]> {
    let at = t.position;
    let (s, c) = t.rotation.to_radians().sin_cos();
    let local = |p: Pt| -> (f64, f64) {
        let (dx, dy) = ((p.x - at.x) as f64, (p.y - at.y) as f64);
        (dx * c + dy * s, -dx * s + dy * c)
    };
    let (pts, grow): (Vec<Pt>, f64) = match g {
        TextGeom::Strokes { lines, width } => (
            lines.iter().flatten().copied().collect(),
            (*width).max(0) as f64,
        ),
        TextGeom::Areas(polys) => (
            polys
                .iter()
                .flat_map(|p| p.outer.iter().chain(p.holes.iter().flatten()))
                .copied()
                .collect(),
            0.0,
        ),
    };
    let mut bb: Option<(f64, f64, f64, f64)> = None;
    for p in pts {
        let (x, y) = local(p);
        bb = Some(bb.map_or((x, y, x, y), |(a, b2, c2, d)| {
            (a.min(x), b2.min(y), c2.max(x), d.max(y))
        }));
    }
    let (x0, y0, x1, y1) = bb?;
    let (mx, my) = match t.inverted {
        Some(m) if inverts(t) => (m.0.max(0) as f64, m.1.max(0) as f64),
        _ => (0.0, 0.0),
    };
    let (x0, y0, x1, y1) = (
        (x0 - grow - mx).floor(),
        (y0 - grow - my).floor(),
        (x1 + grow + mx).ceil(),
        (y1 + grow + my).ceil(),
    );
    let world = |x: f64, y: f64| {
        Pt::new(
            at.x + (x * c - y * s).round() as Coord,
            at.y + (x * s + y * c).round() as Coord,
        )
    };
    Some([world(x0, y0), world(x1, y0), world(x1, y1), world(x0, y1)])
}

/// Copper of an inverted text (run 24): its box minus the glyphs. The box is
/// the glyphs' bounding box in the text's own frame (rotated by
/// `Text::rotation` about `Text::position`; a mirrored text's box is aligned
/// the same way) grown by the margins (x along the text, y across). `None`
/// without glyphs. Since run 61 [`text_shapes`] no longer uses it: RefEDA's
/// box (probe T1) is [`text_box`] – for stroke glyphs larger than this ink
/// box by half the stroke width per side.
pub fn inverted_box(
    ink: &Shapes,
    at: Pt,
    rotation_deg: f64,
    margins: (Coord, Coord),
    tol: Coord,
) -> Option<Shapes> {
    let (s, c) = rotation_deg.to_radians().sin_cos();
    let local = |p: Pt| -> (f64, f64) {
        let (dx, dy) = ((p.x - at.x) as f64, (p.y - at.y) as f64);
        (dx * c + dy * s, -dx * s + dy * c)
    };
    let mut bb: Option<(f64, f64, f64, f64)> = None;
    for q in ink.iter().flatten().flatten() {
        let (x, y) = local(boolean::pt(*q));
        bb = Some(bb.map_or((x, y, x, y), |(a, b2, c2, d)| {
            (a.min(x), b2.min(y), c2.max(x), d.max(y))
        }));
    }
    let (x0, y0, x1, y1) = bb?;
    let (mx, my) = (margins.0.max(0) as f64, margins.1.max(0) as f64);
    let (x0, y0, x1, y1) = (
        (x0 - mx).floor(),
        (y0 - my).floor(),
        (x1 + mx).ceil(),
        (y1 + my).ceil(),
    );
    let world = |x: f64, y: f64| {
        Pt::new(
            at.x + (x * c - y * s).round() as Coord,
            at.y + (x * s + y * c).round() as Coord,
        )
    };
    let outer = vec![world(x0, y0), world(x1, y0), world(x1, y1), world(x0, y1)];
    let rect = boolean::to_polys(
        &Shape::Polygon(Poly {
            outer,
            holes: vec![],
        }),
        tol,
        false,
    );
    Some(boolean::difference(&rect, ink))
}

/// The glyphs (ink) of a text, grid shapes.
fn glyph_shapes_of(g: &TextGeom, tol: Coord) -> Shapes {
    match g.clone() {
        TextGeom::Strokes { lines, width } => {
            let hw = (width / 2).max(1);
            let mut v: Vec<Shapes> = Vec::new();
            for line in &lines {
                match line.len() {
                    0 => {}
                    1 => v.push(boolean::to_polys(
                        &Shape::Circle { c: line[0], r: hw },
                        tol,
                        true,
                    )),
                    _ => v.extend(line.windows(2).map(|w| {
                        boolean::to_polys(
                            &Shape::Capsule {
                                a: w[0],
                                b: w[1],
                                hw,
                            },
                            tol,
                            true,
                        )
                    })),
                }
            }
            boolean::union_all(v.iter())
        }
        TextGeom::Areas(polys) => {
            let v: Vec<Shapes> = polys
                .iter()
                .map(|p| boolean::to_polys(&Shape::Polygon(p.clone()), tol, true))
                .collect();
            boolean::union_all(v.iter())
        }
    }
}

/// Geometry object of a copper text: with [`TextCopper::Box`] its
/// [`text_box`]; with `Glyphs` one area per layer (the union of its
/// strokes / outlines, circumscribed with chord tolerance [`CONTOUR_TOL`], all
/// pieces as one even-odd area like pour fills), kind [`Kind::Text`], no net.
/// `None` for hidden texts, texts on non-copper layers or on plane layers in
/// the bit mask `planes` (a text on a negative plane is a void – not modelled
/// yet), or when the provider gives nothing.
pub fn text_obj(
    b: &Board,
    t: &tr_model::Text,
    planes: u64,
    geom: &dyn TextGeometry,
) -> Option<Obj> {
    let n = b.copper_count();
    let l = copper_index(t.layer, n)?;
    if t.hidden || planes >> l & 1 == 1 {
        return None;
    }
    let tol = CONTOUR_TOL;
    if geom.copper() == TextCopper::Box {
        // probe T1: the text box is the copper (pour obstacle grown square,
        // [`is_text_box`])
        let bx = text_box(b, t, geom)?;
        let mut o = Obj::single(
            t.id.0,
            Kind::Text,
            LayerMask::single(l),
            None,
            Shape::Polygon(Poly {
                outer: bx.to_vec(),
                holes: vec![],
            }),
        );
        o.comp = t.component.map(|c| c.0);
        return Some(o);
    }
    let parts = text_shapes(b, t, geom, tol)?;
    let mut rings: Vec<Vec<Pt>> = parts
        .iter()
        .flatten()
        .map(|r| r.iter().map(|q| boolean::pt(*q)).collect())
        .collect();
    if rings.is_empty() {
        return None;
    }
    let outer = rings.remove(0);
    let mut o = Obj::single(
        t.id.0,
        Kind::Text,
        LayerMask::single(l),
        None,
        Shape::Polygon(Poly {
            outer,
            holes: rings,
        }),
    );
    o.comp = t.component.map(|c| c.0);
    Some(o)
}

fn is_copper_obj(c: &CopperRef<'_>) -> bool {
    match c {
        CopperRef::Track(t) => !t.flags.keepout,
        CopperRef::Arc(t) => !t.flags.keepout,
        CopperRef::Fill(t) => !t.flags.keepout,
        CopperRef::Region(r) => r.kind == RegionKind::Copper && !r.flags.keepout,
        _ => true,
    }
}

/// Build the geometry board for a model board (all copper objects).
///
/// Plane layers (`CopperKind::Plane`) get their computed copper
/// ([`crate::plane`], default options); keep a [`crate::plane::PlaneCache`]
/// (see [`from_model_planes`]) to update it after edits.
pub fn from_model(b: &Board) -> GeomBoard {
    from_model_planes(b, crate::plane::PlaneOpts::default()).0
}

/// [`from_model`] plus the plane cache it used (empty without plane layers).
pub fn from_model_planes(
    b: &Board,
    opts: crate::plane::PlaneOpts,
) -> (GeomBoard, crate::plane::PlaneCache) {
    from_model_with_text(b, opts, None)
}

/// [`from_model_planes`] with copper texts from `text` (see [`TextGeometry`]);
/// the provider stays in the board for [`sync`].
pub fn from_model_with_text(
    b: &Board,
    opts: crate::plane::PlaneOpts,
    text: Option<std::sync::Arc<dyn TextGeometry>>,
) -> (GeomBoard, crate::plane::PlaneCache) {
    let n = b.copper_count();
    let planes = crate::plane::plane_mask(b);
    let mut objs = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for l in 0..n {
        for c in b.copper_on(l) {
            if is_copper_obj(&c) && seen.insert(c.id().0) {
                objs.extend(model_obj(b, c, n, planes));
            }
        }
    }
    if let Some(tg) = text.as_deref() {
        objs.extend(b.texts().iter().filter_map(|t| text_obj(b, t, planes, tg)));
    }
    let outline = if b.outline().is_empty() {
        b.bbox()
    } else {
        b.outline().bbox()
    };
    let mut opts = opts;
    if opts.text.is_none() {
        opts.text = text.clone();
    }
    let pc = crate::plane::PlaneCache::build(b, opts);
    objs.extend(pc.objs());
    let mut g = GeomBoard::new(n, BBox::from(outline), objs);
    g.text = text;
    (g, pc)
}

/// Bring one object of the geometry board in line with the model after an
/// edit (moved / reshaped / added / removed / net changed). Returns the
/// bboxes touched (old and new) for incremental re-pour.
pub fn sync(g: &mut GeomBoard, b: &Board, id: ObjectId) -> Vec<BBox> {
    let mut bbs = sync_one(g, b, id);
    for l in linked_ids(b, id) {
        bbs.extend(sync_one(g, b, l));
    }
    bbs
}

fn region_ids(b: &Board, pad: tr_model::PadId) -> Vec<ObjectId> {
    pad_regions(b, pad).map(|r| ObjectId::from(r.id)).collect()
}

/// Objects whose geometry object depends on `id` besides itself: the custom
/// shape regions of a pad (they take its connect style, net, component –
/// [`apply_pad_role`]).
pub fn linked_ids(b: &Board, id: ObjectId) -> Vec<ObjectId> {
    match b.kind_of(id) {
        Some(ObjKind::Pad) => region_ids(b, tr_model::PadId(id.0)),
        // a custom shape region's anchor pad (its connect role depends on the region, [`anchor_covered`])
        Some(ObjKind::Region) => b
            .region(tr_model::RegionId(id.0))
            .and_then(|r| linked_pad(b, r))
            .map(|p| ObjectId::from(p.id))
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

/// Pads whose geometry object still has the anchor role ([`anchor_covered`])
/// although no region covers them any more – after a region was removed or
/// unlinked (the journal no longer names the pad). Only called when a
/// region changed; O(pads + regions).
pub fn orphaned_anchors(g: &GeomBoard, b: &Board) -> Vec<ObjectId> {
    let linked: std::collections::HashSet<u64> = b
        .regions()
        .iter()
        .filter_map(|r| r.pad.map(|p| p.0))
        .collect();
    b.pads()
        .iter()
        .filter(|p| !linked.contains(&p.id.0) && p.connect != Some(tr_model::ConnectStyle::Direct))
        .filter(|p| {
            g.get(p.id.0)
                .is_some_and(|o| o.connect == Some(PadConnect::Direct))
        })
        .map(|p| ObjectId::from(p.id))
        .collect()
}

fn sync_one(g: &mut GeomBoard, b: &Board, id: ObjectId) -> Vec<BBox> {
    let n = b.copper_count();
    let planes = crate::plane::plane_mask(b);
    let new = if b.kind_of(id) == Some(ObjKind::Text) {
        let t = b.texts().get(tr_model::TextId(id.0));
        g.text
            .clone()
            .and_then(|tg| t.and_then(|t| text_obj(b, t, planes, &*tg)))
    } else {
        copper_ref(b, id)
            .filter(is_copper_obj)
            .and_then(|c| model_obj(b, c, n, planes))
    };
    match new {
        Some(o) => {
            let (old, nb) = g.upsert(o);
            old.into_iter().chain(std::iter::once(nb)).collect()
        }
        None => g.remove(id.0).into_iter().collect(),
    }
}

/// The regions an object edit touched, per layer: the parts of its old and
/// new placement (`None` = absent). `bbs` ([`sync`]'s result) is the
/// fallback on every layer when neither placement is known.
fn layered(
    old: Option<Placement>,
    new: Option<Placement>,
    bbs: Vec<BBox>,
) -> Vec<(LayerMask, BBox)> {
    if old.is_none() && new.is_none() {
        return bbs.into_iter().map(|b| (LayerMask(u64::MAX), b)).collect();
    }
    old.into_iter().chain(new).flat_map(|p| p.0).collect()
}

/// Ids touched by journal entries, each once, in first-seen order.
pub fn changed_ids(changes: &[tr_model::Change]) -> Vec<(ObjectId, ObjKind)> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for c in changes {
        let (tr_model::Change::Added(id, k)
        | tr_model::Change::Modified(id, k)
        | tr_model::Change::Removed(id, k)) = *c;
        if seen.insert(id) {
            out.push((id, k));
        }
    }
    out
}

/// [`changed_ids`] plus the objects linked to them ([`linked_ids`]: the
/// custom shape regions of a touched pad), each once.
pub fn changed_ids_linked(b: &Board, changes: &[tr_model::Change]) -> Vec<(ObjectId, ObjKind)> {
    let base = changed_ids(changes);
    let mut seen: std::collections::HashSet<ObjectId> = base.iter().map(|(i, _)| *i).collect();
    let mut out = base.clone();
    for (id, kind) in &base {
        let linked = match (kind, b.kind_of(*id)) {
            // a removed pad: regions that still name it lose its role
            (ObjKind::Pad, None) => region_ids(b, tr_model::PadId(id.0)),
            _ => linked_ids(b, *id),
        };
        for l in linked {
            if seen.insert(l) {
                out.push((l, b.kind_of(l).unwrap_or(ObjKind::Region)));
            }
        }
    }
    out
}

/// [`sync`] every object named by edit-journal entries
/// (`BoardBuilder::take_changes`), each once. Returns all touched bboxes
/// (old and new), ready for [`PourCache::update`]. Non-copper ids (components,
/// texts, bodies, …) are ignored.
pub fn sync_changes(g: &mut GeomBoard, b: &Board, changes: &[tr_model::Change]) -> Vec<BBox> {
    let ids = changed_ids_linked(b, changes);
    let region_edit = ids.iter().any(|(_, k)| *k == ObjKind::Region);
    let mut bbs: Vec<BBox> = ids
        .into_iter()
        .flat_map(|(id, _)| sync_one(g, b, id))
        .collect();
    if region_edit {
        for id in orphaned_anchors(g, b) {
            bbs.extend(sync_one(g, b, id));
        }
    }
    bbs
}

/// The model's clearance rules as a [`ClearanceRule`], precomputed for O(1)
/// lookups, with the semantics of `Board::clearance_between` (tr-model 0.4):
/// rules sorted by priority; the first rule whose scopes match the pair (in
/// either order) wins, rules that cannot be evaluated are skipped, the result
/// is raised to per-object overrides (pad clearance).
///
/// *Net-level* rules (scopes over net, class, diff pair, layer, simple
/// queries over those) are bit masks per net and layer: which rules match it
/// as scope 1 / scope 2. *Object-level* rules (component scopes, queries with
/// `InComponent` / `Is…`) are bit masks per object context (net, kind,
/// component), precomputed for every context on the board at construction;
/// contexts first seen later are evaluated on the fly. Boards without
/// object-level rules take the net-only path (no hashing).
///
/// Rebuild after rule, net-class or component edits
/// ([`Applied::needs_rebuild`] tells).
pub struct ModelClearance {
    n_layers: u8,
    /// gaps of the clearance rules in priority order
    gaps: Vec<Coord>,
    default: Coord,
    /// net slot (by NetId raw; 0 = no net) → dense index
    slot: Vec<u32>,
    /// [dense net][layer] → (scope1 mask, scope2 mask), net-level rules only
    masks: Vec<(Mask, Mask)>,
    max: Coord,
    /// object-level rules: (bit, scope1, scope2); empty = fast path
    obj_rules: Vec<(u32, Scope, Scope)>,
    /// per dense net: name, classes, diff pair
    net_ctx: Vec<NetCtx>,
    components: HashMap<u64, CompCtx>,
    unlisted_classes: Vec<String>,
    /// the class lists as captured (their edits are not in the journal)
    class_lists: (Vec<tr_model::ComponentClass>, Vec<tr_model::DiffPairClass>),
    /// name of every copper layer
    layer_names: Vec<String>,
    vias_span_all: bool,
    /// (dense net, kind code, component) → index into `ctx_masks` (× layers)
    ctx_index: HashMap<(u32, u8, Option<u64>), u32>,
    ctx_masks: Vec<(Mask, Mask)>,
    /// plane copper layers (bit mask) and the `PlaneClearance` gap per
    /// [dense net][layer] (anti-pad gap; 0 on other layers)
    planes: u64,
    plane_gap: Vec<Coord>,
    /// per clearance rule (same order as `gaps`): its per object-kind table
    /// (`RuleKind::ClearanceObjects`, tr-model 0.12) as [kind a × kind b]
    /// over [`KIND_NAMES`] codes + [`HOLE`]; `None` = the rule gap for all
    tables: Vec<Option<Box<[Coord; NK * NK]>>>,
}

/// One bit per clearance rule, the lowest bit = the first rule in priority order.
type Mask = u128;

/// Clearance rules beyond this number (the lowest priorities) are not looked at.
pub const MAX_CLEARANCE_RULES: usize = Mask::BITS as usize;

/// Object-kind code of a drill hole in the per-kind tables (RefEDA "Hole").
const HOLE: u8 = 10;
/// Kind codes in the per-kind tables (0 = unknown kind: the rule gap).
const NK: usize = 11;

/// Table code of a RefEDA object-kind name of `OBJECTCLEARANCES`.
fn table_code(name: &str) -> Option<u8> {
    Some(match name {
        "THPad" => 1,
        "SMDPad" => 2,
        "Via" => 3,
        "Track" => 4,
        "Arc" => 5,
        "Fill" => 6,
        "Region" => 7,
        "Poly" => 8,
        "Text" => 9,
        "Hole" => HOLE,
        _ => return None,
    })
}

/// The per-kind table of a clearance rule: its `ClearanceObjects` twin (same
/// name, same priority preferred), pairs symmetric, unset pairs = the gap.
fn kind_table(b: &Board, r: &tr_model::Rule, gap: Coord) -> Option<Box<[Coord; NK * NK]>> {
    let twins = b.rules().iter().filter(|x| {
        x.enabled && x.name == r.name && matches!(x.kind, RuleKind::ClearanceObjects { .. })
    });
    let twin = twins
        .clone()
        .find(|x| x.priority == r.priority)
        .or_else(|| twins.clone().next())?;
    let RuleKind::ClearanceObjects { pairs } = &twin.kind else {
        return None;
    };
    let mut t = Box::new([gap; NK * NK]);
    let mut any = false;
    for (ka, kb, g) in pairs {
        if let (Some(x), Some(y)) = (table_code(ka), table_code(kb)) {
            t[x as usize * NK + y as usize] = *g;
            t[y as usize * NK + x as usize] = *g;
            any |= *g != gap;
        }
    }
    any.then_some(t)
}

fn strs(v: &[String]) -> Vec<&str> {
    v.iter().map(String::as_str).collect()
}

fn diff_pair_classes(b: &Board, net: Option<NetId>) -> Vec<String> {
    net.and_then(|x| b.diff_pair_of(x))
        .map(|d| b.diff_pair_class_names(&d.name))
        .unwrap_or_default()
        .into_iter()
        .map(str::to_string)
        .collect()
}

/// What rule scopes ask about a component.
#[derive(Clone, Debug, PartialEq)]
struct CompCtx {
    designator: String,
    footprint: String,
    classes: Vec<String>,
}

impl CompCtx {
    fn of(c: &tr_model::Component, classes: Option<&Vec<&str>>) -> CompCtx {
        let names = classes.into_iter().flatten();
        CompCtx {
            designator: c.designator.clone(),
            footprint: c.footprint.clone(),
            classes: names.map(|s| s.to_string()).collect(),
        }
    }
}

#[derive(Clone, Debug, Default)]
struct NetCtx {
    name: Option<String>,
    classes: Vec<String>,
    diff_pair: Option<String>,
    diff_pair_classes: Vec<String>,
}

/// Rule-query kind names (`IsPad` …) per object; code 0 = no object (net-level look-ups).
const KIND_NAMES: [Option<&str>; 10] = [
    None,
    Some("Pad"),
    Some("SMDPad"),
    Some("Via"),
    Some("Track"),
    Some("Arc"),
    Some("Fill"),
    Some("Region"),
    Some("Polygon"),
    Some("Text"),
];

fn kind_code(o: &Obj) -> u8 {
    match o.kind {
        Kind::Pad if o.smd => 2,
        Kind::Pad => 1,
        Kind::Via => 3,
        Kind::Track => 4,
        Kind::Arc => 5,
        Kind::Fill => 6,
        Kind::Region => 7,
        Kind::Pour => 8,
        Kind::Text => 9,
    }
}

/// Does the scope's value depend on the object (kind, component) rather than
/// only on its net?
fn object_scope(s: &Scope) -> bool {
    matches!(s, Scope::Component(_))
        // a pad or via on all layers is not on the layer the pair is looked at on
        || layer_scope(s)
        || scope_word(s, |w| {
            w.contains("component")
                || w.contains("footprint")
                || (w.len() > 2 && w.starts_with("is"))
        })
}

/// Can the scope's value differ between the copper layers?
fn layer_scope(s: &Scope) -> bool {
    matches!(s, Scope::Layer(_))
        || scope_word(s, |w| {
            w.contains("layer") || w == "l" || w.starts_with("on")
        })
}

/// Is one of the words of a query (in lower case, quoted names left out) such as `f` asks for?
fn scope_word(s: &Scope, f: impl Fn(&str) -> bool) -> bool {
    match s {
        Scope::Query(q) => {
            // drop quoted literals (net names like 'ISO_5V'), then look at words
            let mut plain = String::with_capacity(q.len());
            let mut quoted = false;
            for ch in q.chars() {
                if ch == '\'' {
                    quoted = !quoted;
                } else if !quoted {
                    plain.push(ch.to_ascii_lowercase());
                }
            }
            plain
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .any(f)
        }
        _ => false,
    }
}

impl ModelClearance {
    pub fn new(b: &Board) -> Self {
        let n = b.copper_count();
        let mut rules: Vec<&tr_model::Rule> = b
            .rules()
            .iter()
            .filter(|r| r.enabled && matches!(r.kind, RuleKind::Clearance { .. }))
            // only pairs of different nets are asked for
            .filter(|r| r.net_scope != NetScope::SameNet)
            .collect();
        rules.sort_by_key(|r| (r.priority, r.id));
        rules.truncate(MAX_CLEARANCE_RULES);
        let gaps: Vec<Coord> = rules
            .iter()
            .map(|r| {
                if let RuleKind::Clearance { gap } = r.kind {
                    gap
                } else {
                    0
                }
            })
            .collect();
        let tables: Vec<Option<Box<[Coord; NK * NK]>>> = rules
            .iter()
            .zip(&gaps)
            .map(|(r, g)| kind_table(b, r, *g))
            .collect();
        let is_obj: Vec<bool> = rules
            .iter()
            .map(|r| object_scope(&r.scope1) || object_scope(&r.scope2))
            .collect();
        let obj_rules: Vec<(u32, Scope, Scope)> = rules
            .iter()
            .enumerate()
            .filter(|(i, _)| is_obj[*i])
            .map(|(i, r)| (i as u32, r.scope1.clone(), r.scope2.clone()))
            .collect();
        let max_id = b.nets().iter().map(|x| x.id.0).max().unwrap_or(0) as usize;
        let mut slot = vec![0u32; max_id + 1];
        let mut nets: Vec<Option<NetId>> = vec![None];
        for net in b.nets().iter() {
            slot[net.id.0 as usize] = nets.len() as u32;
            nets.push(Some(net.id));
        }
        let net_ctx: Vec<NetCtx> = nets
            .iter()
            .map(|net| NetCtx {
                name: net.and_then(|x| b.net(x)).map(|x| x.name.clone()),
                classes: net
                    .map(|x| b.classes_of(x).map(|c| c.name.clone()).collect())
                    .unwrap_or_default(),
                diff_pair: net.and_then(|x| b.diff_pair_of(x)).map(|d| d.name.clone()),
                diff_pair_classes: diff_pair_classes(b, *net),
            })
            .collect();
        let mut masks = Vec::with_capacity(nets.len() * n as usize);
        for nc in &net_ctx {
            let classes: Vec<&str> = nc.classes.iter().map(String::as_str).collect();
            for l in 0..n {
                let ctx = ObjCtx {
                    net: nc.name.as_deref(),
                    classes: &classes,
                    layer: Some(Layer::Copper(l)),
                    component: None,
                    diff_pair: nc.diff_pair.as_deref(),
                };
                let (mut m1, mut m2): (Mask, Mask) = (0, 0);
                for (i, r) in rules.iter().enumerate() {
                    if is_obj[i] {
                        continue;
                    }
                    if b.scope_holds(&r.scope1, &ctx, None) == Some(true) {
                        m1 |= 1 << i;
                    }
                    if b.scope_holds(&r.scope2, &ctx, None) == Some(true) {
                        m2 |= 1 << i;
                    }
                }
                masks.push((m1, m2));
            }
        }
        let default = b.defaults().clearance;
        let pad_max = b
            .pads()
            .iter()
            .filter_map(|p| p.clearance)
            .max()
            .unwrap_or(0);
        // only rules that can match some pair bound the search radius;
        // object-level rules count always (contexts may appear later)
        let (o1, o2) = masks
            .iter()
            .fold((0, 0), |(x, y), (m1, m2)| (x | m1, y | m2));
        let usable = (o1 & o2) | obj_rules.iter().fold(0, |a: Mask, r| a | 1 << r.0);
        let rule_max = gaps
            .iter()
            .zip(&tables)
            .enumerate()
            .filter(|(i, _)| usable & (1 << i) != 0)
            .map(|(_, (g, t))| {
                t.as_ref()
                    .map_or(*g, |t| t.iter().copied().max().unwrap_or(*g).max(*g))
            })
            .max()
            .unwrap_or(0);
        let planes = crate::plane::plane_mask(b);
        let mut plane_gap = vec![
            0;
            if planes != 0 {
                nets.len() * n as usize
            } else {
                0
            }
        ];
        let mut plane_max = 0;
        if planes != 0 {
            for (d, net) in nets.iter().enumerate() {
                for l in (0..n).filter(|l| planes >> l & 1 == 1) {
                    let gap = crate::plane::plane_clearance(b, *net, l);
                    plane_gap[d * n as usize + l as usize] = gap;
                    plane_max = plane_max.max(gap);
                }
            }
        }
        let max = rule_max.max(default).max(pad_max).max(plane_max);
        let comp_classes = b.component_class_map();
        let mut mc = ModelClearance {
            tables,
            planes,
            plane_gap,
            n_layers: n,
            gaps,
            default,
            slot,
            masks,
            max,
            obj_rules,
            net_ctx,
            components: b
                .components()
                .iter()
                .map(|c| {
                    let classes = comp_classes.get(c.designator.as_str());
                    (c.id.0, CompCtx::of(c, classes))
                })
                .collect(),
            class_lists: (
                b.component_classes().to_vec(),
                b.diff_pair_classes().to_vec(),
            ),
            unlisted_classes: b
                .unlisted_class_names()
                .into_iter()
                .map(str::to_string)
                .collect(),
            layer_names: b.copper_names(),
            vias_span_all: b.vias_span_all(),
            ctx_index: HashMap::new(),
            ctx_masks: Vec::new(),
        };
        if !mc.obj_rules.is_empty() {
            let mut keys: Vec<(u32, u8, Option<u64>)> =
                (0..mc.net_ctx.len() as u32).map(|d| (d, 0, None)).collect();
            for l in 0..n {
                for c in b.copper_on(l) {
                    let (code, comp) = match c {
                        CopperRef::Pad(p) => (if p.is_smd() { 2 } else { 1 }, p.component),
                        CopperRef::Via(v) => (3, v.component),
                        CopperRef::Track(t) => (4, t.component),
                        CopperRef::Arc(t) => (5, t.component),
                        CopperRef::Fill(t) => (6, t.component),
                        CopperRef::Region(t) => match linked_pad(b, t) {
                            Some(p) => {
                                (if p.is_smd() { 2 } else { 1 }, t.component.or(p.component))
                            }
                            None => (7, t.component),
                        },
                        CopperRef::Polygon(_) => (8, None),
                    };
                    let net = match c {
                        CopperRef::Region(t) if t.net.is_none() => {
                            linked_pad(b, t).and_then(|p| p.net)
                        }
                        _ => c.net(),
                    };
                    keys.push((mc.dense(net) as u32, code, comp.map(|c| c.0)));
                }
            }
            for net in &nets {
                keys.push((mc.dense(*net) as u32, 8, None)); // pours of every net
            }
            keys.sort_unstable();
            keys.dedup();
            let per_layer = mc
                .obj_rules
                .iter()
                .any(|(_, a, b)| layer_scope(a) || layer_scope(b));
            mc.ctx_masks.reserve(keys.len() * n as usize);
            for k in keys {
                let idx = mc.ctx_index.len() as u32;
                let m0 = mc.eval_obj(k, 0);
                mc.ctx_masks.push(m0);
                for l in 1..n {
                    let m = if per_layer { mc.eval_obj(k, l) } else { m0 };
                    mc.ctx_masks.push(m);
                }
                mc.ctx_index.insert(k, idx);
            }
        }
        mc
    }

    /// Object-level rule bits of a context on a layer.
    fn eval_obj(&self, (dense, kind, comp): (u32, u8, Option<u64>), l: LayerId) -> (Mask, Mask) {
        let nc = &self.net_ctx[dense as usize];
        let classes: Vec<&str> = nc.classes.iter().map(String::as_str).collect();
        let component = comp.and_then(|c| self.components.get(&c));
        let ctx = ObjCtx {
            net: nc.name.as_deref(),
            classes: &classes,
            layer: Some(Layer::Copper(l)),
            component: component.map(|c| c.designator.as_str()),
            diff_pair: nc.diff_pair.as_deref(),
        };
        let component_classes = component.map_or_else(Vec::new, |c| strs(&c.classes));
        let diff_pair_classes = strs(&nc.diff_pair_classes);
        let unlisted = strs(&self.unlisted_classes);
        let names: Vec<&str> = self.layer_names.iter().map(String::as_str).collect();
        let known = Known {
            all_layers: self.vias_span_all.then_some(&names[..]),
            copper_count: Some(self.n_layers),
            layer_name: self.layer_names.get(l as usize).map(String::as_str),
            footprint: component.map(|c| c.footprint.as_str()),
            component_classes: Some(&component_classes),
            diff_pair_classes: Some(&diff_pair_classes),
            unlisted_classes: &unlisted,
        };
        let kind = KIND_NAMES[kind as usize];
        let (mut m1, mut m2): (Mask, Mask) = (0, 0);
        for (bit, s1, s2) in &self.obj_rules {
            if scope_matches_known(s1, &ctx, kind, &known) == Some(true) {
                m1 |= 1 << bit;
            }
            if scope_matches_known(s2, &ctx, kind, &known) == Some(true) {
                m2 |= 1 << bit;
            }
        }
        (m1, m2)
    }

    #[inline]
    fn obj_masks(&self, key: (u32, u8, Option<u64>), l: usize) -> (Mask, Mask) {
        match self.ctx_index.get(&key) {
            Some(i) => self.ctx_masks[*i as usize * self.n_layers as usize + l],
            None => self.eval_obj(key, l as LayerId),
        }
    }

    #[inline]
    /// Still valid for `b` after the context edits `ctx` (journal entries of
    /// nets / classes / diff pairs / components): every net's name, classes
    /// and diff pair as captured (no net added or removed), and – when
    /// object-level rules exist – the designators and footprints of the edited
    /// components.
    /// Rule edits are not covered (see [`Applied::rules_changed`]).
    pub fn is_current(&self, b: &Board, ctx: &[(ObjectId, ObjKind)]) -> bool {
        let lists = &self.class_lists;
        if lists.0 != b.component_classes() || lists.1 != b.diff_pair_classes() {
            return false;
        }
        if !self.obj_rules.is_empty() && self.vias_span_all != b.vias_span_all() {
            return false;
        }
        if ctx
            .iter()
            .any(|(_, k)| matches!(k, ObjKind::Net | ObjKind::NetClass | ObjKind::DiffPair))
        {
            if b.nets().len() + 1 != self.net_ctx.len() {
                return false;
            }
            for net in b.nets().iter() {
                let d = self.dense(Some(net.id));
                if d == 0 {
                    return false; // a net the rule has never seen
                }
                let nc = &self.net_ctx[d];
                let same = nc.name.as_deref() == Some(net.name.as_str())
                    && nc.diff_pair.as_deref() == b.diff_pair_of(net.id).map(|x| x.name.as_str())
                    && nc.diff_pair_classes == diff_pair_classes(b, Some(net.id))
                    && b.classes_of(net.id)
                        .map(|c| c.name.as_str())
                        .eq(nc.classes.iter().map(String::as_str));
                if !same {
                    return false;
                }
            }
        }
        if !self.obj_rules.is_empty() {
            for (id, k) in ctx {
                if *k == ObjKind::Component {
                    let now = b
                        .component(tr_model::ComponentId(id.0))
                        .map(|c| CompCtx::of(c, Some(&b.component_class_names(&c.designator))));
                    if now.as_ref() != self.components.get(&id.0) {
                        return false;
                    }
                }
            }
        }
        true
    }

    fn dense(&self, net: Option<NetId>) -> usize {
        match net {
            None => 0,
            Some(x) => self.slot.get(x.0 as usize).copied().unwrap_or(0) as usize,
        }
    }

    /// Smallest gap any rule (or the default) can ask for.
    pub fn min_rule(&self) -> Coord {
        self.gaps.iter().copied().fold(self.default, Coord::min)
    }

    /// Are there component- or kind-scoped clearance rules?
    pub fn has_object_rules(&self) -> bool {
        !self.obj_rules.is_empty()
    }

    #[inline]
    fn pick(&self, m: Mask) -> Coord {
        if m == 0 {
            self.default
        } else {
            self.gaps[m.trailing_zeros() as usize]
        }
    }

    /// Rule clearance between two nets on a copper layer (no overrides, no
    /// object kind / component: equals `Board::clearance`).
    #[inline]
    pub fn between(&self, a: Option<NetId>, b: Option<NetId>, layer: LayerId) -> Coord {
        let l = layer.min(self.n_layers.saturating_sub(1)) as usize;
        let n = self.n_layers as usize;
        let (da, db) = (self.dense(a), self.dense(b));
        let (mut a1, mut a2) = self.masks[da * n + l];
        let (mut b1, mut b2) = self.masks[db * n + l];
        if !self.obj_rules.is_empty() {
            let (x1, x2) = self.obj_masks((da as u32, 0, None), l);
            let (y1, y2) = self.obj_masks((db as u32, 0, None), l);
            (a1, a2, b1, b2) = (a1 | x1, a2 | x2, b1 | y1, b2 | y2);
        }
        self.pick((a1 & b2) | (b1 & a2))
    }

    /// Rule clearance between two objects on a layer (no overrides): equals
    /// `Board::clearance_between` without the pad override, plus the per
    /// object-kind table of the winning rule (tr-model 0.12).
    #[inline]
    pub fn between_objs(&self, a: &Obj, b: &Obj, layer: LayerId) -> Coord {
        self.pick_kinds(self.mask_objs(a, b, layer), kind_code(a), kind_code(b))
    }

    /// Like [`Self::between_objs`] with `a` seen as a drill hole (table kind
    /// "Hole"; scopes still see `a`'s own kind, e.g. `IsPad`).
    #[inline]
    pub fn between_hole(&self, a: &Obj, b: &Obj, layer: LayerId) -> Coord {
        self.pick_kinds(self.mask_objs(a, b, layer), HOLE, kind_code(b))
    }

    /// Bits of the clearance rules that match the pair (either order).
    #[inline]
    fn mask_objs(&self, a: &Obj, b: &Obj, layer: LayerId) -> Mask {
        let l = layer.min(self.n_layers.saturating_sub(1)) as usize;
        let n = self.n_layers as usize;
        let (da, db) = (self.dense(a.net), self.dense(b.net));
        let (mut a1, mut a2) = self.masks[da * n + l];
        let (mut b1, mut b2) = self.masks[db * n + l];
        if !self.obj_rules.is_empty() {
            let (x1, x2) = self.obj_masks((da as u32, kind_code(a), a.comp), l);
            let (y1, y2) = self.obj_masks((db as u32, kind_code(b), b.comp), l);
            (a1, a2, b1, b2) = (a1 | x1, a2 | x2, b1 | y1, b2 | y2);
        }
        (a1 & b2) | (b1 & a2)
    }

    #[inline]
    fn pick_kinds(&self, m: Mask, ka: u8, kb: u8) -> Coord {
        if m == 0 {
            return self.default;
        }
        let i = m.trailing_zeros() as usize;
        match &self.tables[i] {
            Some(t) if ka != 0 && kb != 0 => t[ka as usize * NK + kb as usize],
            _ => self.gaps[i],
        }
    }

    /// Do clearance rules carry per object-kind tables?
    pub fn has_kind_tables(&self) -> bool {
        self.tables.iter().any(Option::is_some)
    }

    /// Plane anti-pad gap if `a` / `b` is plane copper on `layer`.
    #[inline]
    fn plane_pair(&self, a: &Obj, b: &Obj, layer: LayerId) -> Option<Coord> {
        if self.planes >> layer & 1 == 1 {
            let other = match (
                crate::plane::is_plane_id(a.id),
                crate::plane::is_plane_id(b.id),
            ) {
                (true, false) => Some(b),
                (false, true) => Some(a),
                _ => None,
            };
            if let Some(o) = other {
                let l = layer.min(self.n_layers.saturating_sub(1)) as usize;
                return Some(self.plane_gap[self.dense(o.net) * self.n_layers as usize + l]);
            }
        }
        None
    }
}

impl ClearanceRule for ModelClearance {
    #[inline]
    fn required(&self, a: &Obj, b: &Obj, layer: LayerId) -> Option<Coord> {
        if crate::board::same_net(a.net, b.net) {
            return None;
        }
        // plane copper keeps the anti-pad gap (`PlaneClearance`) to everything else
        if let Some(g) = self.plane_pair(a, b, layer) {
            return Some(g);
        }
        let r = self.between_objs(a, b, layer);
        Some(match (a.clearance, b.clearance) {
            (None, None) => r,
            (x, y) => x.unwrap_or(0).max(y.unwrap_or(0)).max(r),
        })
    }
    #[inline]
    fn required_hole(&self, hole: &Obj, b: &Obj, layer: LayerId) -> Option<Coord> {
        if crate::board::same_net(hole.net, b.net) {
            return None;
        }
        if let Some(g) = self.plane_pair(hole, b, layer) {
            return Some(g);
        }
        let r = self.between_hole(hole, b, layer);
        Some(match (hole.clearance, b.clearance) {
            (None, None) => r,
            (x, y) => x.unwrap_or(0).max(y.unwrap_or(0)).max(r),
        })
    }
    fn max_rule(&self) -> Coord {
        self.max
    }
}

/// Pour options from a polygon's settings and the board's rules.
///
/// Connection styles: the polygon's own `connect` (all pads and vias), else
/// the first matching `PolygonConnectFull` rule (separate through-hole pad /
/// SMD pad / via styles and spoke angles, tr-model 0.4), else the plain
/// `PolygonConnect { style }` rule for pads and vias alike, else
/// [`DEFAULT_RELIEF`]. Chord tolerance: `arc_tolerance` (clamped to
/// [`MIN_POUR_TOL`]); `pour_over_same_net = false` keeps same-net tracks, arcs,
/// fills and regions clear like other nets (pads / vias still connect).
pub fn pour_opts(b: &Board, p: &tr_model::Polygon) -> PourOpts {
    let s = &p.settings;
    let name = b.net_name(p.net);
    let classes: Vec<&str> = p
        .net
        .map(|x| b.classes_of(x).map(|c| c.name.as_str()).collect())
        .unwrap_or_default();
    let ctx = ObjCtx {
        net: name,
        classes: &classes,
        layer: Some(p.layer),
        component: None,
        diff_pair: p
            .net
            .and_then(|x| b.diff_pair_of(x))
            .map(|d| d.name.as_str()),
    };
    // Connect rules are binary (object, polygon): each land kind is resolved
    // as the pair (pour-net land of that kind, the polygon), so scopes such as
    // `IsVia` / `IsPoly` evaluate (run 15). A `PolygonConnectFull` rule wins
    // over a plain `PolygonConnect` (tr-io-refeda emits both for one rule).
    let poly_ctx = ctx;
    let style_for = |land: &str| -> (PadConnect, f64) {
        let full = resolve_pair(
            b,
            |k| matches!(k, RuleKind::PolygonConnectFull { .. }),
            (&poly_ctx, Some(land)),
            (&poly_ctx, Some("Polygon")),
        );
        if let Some(tr_model::Rule {
            kind:
                RuleKind::PolygonConnectFull {
                    th_pad,
                    smd_pad,
                    via,
                    th_pad_angle,
                    smd_pad_angle,
                    via_angle,
                },
            ..
        }) = full
        {
            let (st, a) = match land {
                "SMDPad" => (*smd_pad, *smd_pad_angle),
                "Via" => (*via, *via_angle),
                _ => (*th_pad, *th_pad_angle),
            };
            let a = if a.is_finite() { a } else { DEFAULT_ANGLE };
            return (connect_of(st, a), a);
        }
        match resolve_pair(
            b,
            |k| matches!(k, RuleKind::PolygonConnect { .. }),
            (&poly_ctx, Some(land)),
            (&poly_ctx, Some("Polygon")),
        ) {
            Some(tr_model::Rule {
                kind: RuleKind::PolygonConnect { style },
                ..
            }) => (connect_of(*style, DEFAULT_ANGLE), DEFAULT_ANGLE),
            _ => (DEFAULT_RELIEF, DEFAULT_ANGLE),
        }
    };
    let ((th, a_th), (smd, a_smd), (via, a_via)) =
        (style_for("Pad"), style_for("SMDPad"), style_for("Via"));
    let (th, smd, via) = match s.connect {
        Some(c) => (
            connect_of(c, a_th),
            connect_of(c, a_smd),
            connect_of(c, a_via),
        ),
        None => (th, smd, via),
    };
    let hatch = match s.fill {
        PourFill::Hatched {
            track_width,
            grid,
            hatch_45,
            lines,
        } => Some(Hatch {
            line: track_width,
            pitch: grid,
            diagonal: hatch_45,
            lines: match lines {
                tr_model::HatchLines::Both => crate::pour::HatchLines::Both,
                tr_model::HatchLines::Horizontal => crate::pour::HatchLines::Horizontal,
                tr_model::HatchLines::Vertical => crate::pour::HatchLines::Vertical,
            },
        }),
        _ => None,
    };
    PourOpts {
        connect: th,
        smd_connect: smd,
        via_connect: via,
        relief_angles: ReliefAngles {
            pad: a_th,
            smd: a_smd,
            via: a_via,
        },
        spoke_frame: SPOKE_FRAME,
        spoke_origin: SPOKE_ORIGIN,
        zero_width: POUR_ZERO_WIDTH_RELIEF,
        relief_shape: RELIEF_SHAPE,
        pour_over_same_net: s.pour_over_same_net,
        pour_over_same_net_pours: s.pour_over_same_net || !s.clear_same_net_pours,
        min_width: neck_width(b, p),
        neck_erosion: NECK_EROSION,
        thin_pieces: THIN_PIECES,
        remove_islands: s.remove_dead_copper,
        hatch,
        tol: pour_tol(s.arc_tolerance),
        clearance: s.clearance,
        min_island_area: s.min_island_area.max(0.0),
        skip: skip_list(b, p),
    }
}

/// The neck threshold of a pour: its typed `min_neck`, or with "Obey Rules"
/// (`neck_from_rule`) the Min Width of the Width rule that applies to a
/// track of the pour's net on its layer (the typed value when the board
/// has no such rule).
pub fn neck_width(b: &Board, p: &tr_model::Polygon) -> Coord {
    let s = &p.settings;
    if s.neck_from_rule {
        if let Some(w) = width_rule_min(b, p) {
            return w.min(MAX_NECK_WIDTH);
        }
    }
    s.min_neck.clamp(0, MAX_NECK_WIDTH)
}

/// Min Width of the Width rule for a track of the pour's net on the pour's
/// layer (`None`: the board has no Width rule for it).
pub fn width_rule_min(b: &Board, p: &tr_model::Polygon) -> Option<Coord> {
    let name = b.net_name(p.net);
    let classes: Vec<&str> = p
        .net
        .map(|x| b.classes_of(x).map(|c| c.name.as_str()).collect())
        .unwrap_or_default();
    let ctx = ObjCtx {
        net: name,
        classes: &classes,
        layer: Some(p.layer),
        component: None,
        diff_pair: p
            .net
            .and_then(|x| b.diff_pair_of(x))
            .map(|d| d.name.as_str()),
    };
    match resolve_unary(
        b,
        |k| matches!(k, RuleKind::Width { .. }),
        &ctx,
        Some("Track"),
    ) {
        Some(tr_model::Rule {
            kind: RuleKind::Width { width },
            ..
        }) => Some(width.min.max(0)),
        _ => None,
    }
}

/// Smallest chord tolerance a pour uses (finer `arc_tolerance` values are
/// raised to it: vertex counts and pour time grow as 1/√tol).
pub const MIN_POUR_TOL: Coord = UM;

/// Largest chord tolerance a pour uses. Real designs stay below 0.1 mm; a
/// larger value comes from a damaged file and overflowed the offsets built
/// from it (Q-432).
pub const MAX_POUR_TOL: Coord = 1000 * UM;

/// Largest neck width a pour uses: far above any real one, while the sums
/// built from it (a few neck widths) do not overflow (Q-432). Windows grown by it
/// may leave the coordinate range; [`crate::boolean::in_range`] cuts them.
pub const MAX_NECK_WIDTH: Coord = 250_000 * UM;

/// Pour chord tolerance from `PourSettings::arc_tolerance` (tr-model 0.4:
/// max deviation arc ↔ segments); 0 / negative = 5 µm, at most
/// [`MAX_POUR_TOL`].
pub fn pour_tol(arc_tolerance: Coord) -> Coord {
    if arc_tolerance <= 0 {
        5 * UM
    } else {
        arc_tolerance.clamp(MIN_POUR_TOL, MAX_POUR_TOL)
    }
}

/// Pour order on a layer: (priority, id) ascending = poured first.
fn order_key(p: &tr_model::Polygon) -> (u32, u64) {
    (p.settings.priority, p.id.0)
}

/// Fills a pour must ignore: its own and those of pours on its layer that
/// pour after it (RefEDA pour order: earlier pours do not see later ones).
fn skip_list(b: &Board, p: &tr_model::Polygon) -> Vec<ObjId> {
    let mut v: Vec<ObjId> = b
        .polygons()
        .iter()
        .filter(|q| q.layer == p.layer && order_key(q) >= order_key(p))
        .map(|q| q.id.0)
        .collect();
    v.sort_unstable();
    v
}

/// All polygons in pour order (per layer by priority, then id).
pub fn pour_order(b: &Board) -> Vec<PolygonId> {
    let mut v: Vec<&tr_model::Polygon> = b.polygons().iter().collect();
    v.sort_by_key(|p| (p.layer, order_key(p)));
    v.into_iter().map(|p| p.id).collect()
}

/// Re-pour every polygon of the board in pour order, storing each fill in the
/// model and syncing the geometry board before the next pour (later pours
/// keep clear of earlier ones of other nets). Outline-only polygons get
/// `fill = None`.
pub fn pour_all(g: &mut GeomBoard, b: &mut tr_model::BoardBuilder, rule: &dyn ClearanceRule) {
    for id in pour_order(b.board()) {
        let fill = pour_polygon(g, b.board(), id, rule);
        b.polygon_mut(id).expect("polygon").fill = fill;
        sync(g, b.board(), id.into());
    }
}

/// The area a polygon may pour into: its outline ∩ board outline − board
/// cut-outs − polygon cut-out regions on its layer − keepouts that restrict
/// pours on its layer.
pub fn zone_of(b: &Board, p: &tr_model::Polygon, tol: Coord) -> Zone {
    zone_of_slits(b, p, tol, OUTLINE_SLITS)
}

/// [`zone_of`] with the outline-slit choice given (`slits`, see
/// [`OUTLINE_SLITS`]); for the probe-P3 tests of both answers.
pub fn zone_of_slits(b: &Board, p: &tr_model::Polygon, tol: Coord, slits: bool) -> Zone {
    let n = b.copper_count();
    let poly = |c: &Contour| {
        boolean::to_polys(
            &Shape::Polygon(Poly {
                outer: ring_of(c, tol),
                holes: vec![],
            }),
            tol,
            false,
        )
    };
    let edge = edge_clearance_for(b, p.net, p.layer, Some("Polygon"));
    let mut z = poly(&p.outline);
    // The board contours are flattened with chord tolerance `tol` (chords
    // up to `tol` off the true arcs), and the DRC measures against the true
    // contours and reports copper that touches them (distance 0) even with no
    // edge rule: keep `slack` (+ `tol` where the contour has arcs) on top of
    // the rule (found by tests/online_props.rs).
    let slack = boolean::OBSTACLE_SLACK + boolean::OFFSET_SLACK;
    let arc_extra = |c: &Contour| if c.has_arcs() { tol } else { 0 };
    // With an edge rule the outline is shrunk (cut-outs grown) by the
    // circumscribed N-gon of the rule (`boolean::ngon_erode`), as RefEDA does
    // (main's R3 corpus comparison, run 15): straight edges then keep between
    // the rule and rule / cos(π/N) (≤ rule + tol) depending on direction.
    if !b.outline().is_empty() {
        let d = edge + slack + arc_extra(b.outline());
        let o = if edge > 0 {
            boolean::ngon_erode(&poly(b.outline()), d, tol)
        } else {
            boolean::offset(&poly(b.outline()), -d, boolean::Join::Miter(0.5))
        };
        z = boolean::intersection(&z, &o);
    }
    let mut cut: Vec<Shapes> = b
        .board_cutouts()
        .map(|(_, c)| {
            if edge > 0 {
                boolean::ngon_dilate(&poly(c), edge + slack + arc_extra(c), tol)
            } else {
                boolean::inflated_area(&poly(c), arc_extra(c).max(boolean::GRID), tol)
            }
        })
        .collect();
    // zero-area contour parts (outline slits / spikes, flat cut-outs) are
    // lost by the overlay but measured by the board-edge check (run 24)
    let lost_hw = |c: &Contour| {
        if edge > 0 {
            edge + slack + arc_extra(c)
        } else {
            slack.max(boolean::GRID) + arc_extra(c)
        }
    };
    if slits && !b.outline().is_empty() {
        cut.extend(boolean::lost_contour_edges(
            &ring_of(b.outline(), tol),
            true,
            lost_hw(b.outline()),
            tol,
        ));
    }
    for (_, c) in b.board_cutouts() {
        cut.extend(boolean::lost_contour_edges(
            &ring_of(c, tol),
            false,
            lost_hw(c),
            tol,
        ));
    }
    // polygon cut-outs of the pour's layer; board cut-out regions are among `board_cutouts` above (any layer, with
    // the board-edge clearance – Q-053)
    for r in b.regions().iter() {
        if r.layer == p.layer && r.kind == RegionKind::PolygonCutout {
            cut.push(boolean::to_polys(
                &Shape::Polygon(poly_of(&r.shape, tol)),
                tol,
                true,
            ));
        }
    }
    for k in b.keepouts().iter() {
        if k.restrict.pours && k.layers.contains(p.layer, n) {
            let s = match &k.geom {
                tr_model::KeepoutGeom::Area(a) => Shape::Polygon(poly_of(a, tol)),
                tr_model::KeepoutGeom::Track { start, end, width } => Shape::Capsule {
                    a: *start,
                    b: *end,
                    hw: width / 2,
                },
                tr_model::KeepoutGeom::Arc {
                    center,
                    radius,
                    start_angle,
                    end_angle,
                    width,
                } => {
                    let mut sw = tr_model::units::norm_deg(end_angle - start_angle);
                    if sw == 0.0 {
                        sw = 360.0;
                    }
                    Shape::Arc {
                        c: *center,
                        radius: *radius,
                        start_deg: *start_angle,
                        sweep_deg: sw,
                        hw: width / 2,
                    }
                }
            };
            cut.push(boolean::to_polys(&s, tol, true));
        }
    }
    // keep-out primitives (RefEDA: tracks / arcs / fills / regions on the
    // Keep-Out layer restrict every copper layer, copper primitives with the
    // keep-out flag their own layer), grown by the clearance rule between the
    // pour and the keep-out object (main's R3 RefEDA DRC finding 1, §6v)
    for (s, kind, comp) in keepout_prims(b, p.layer) {
        let gap = keepout_gap(b, p, kind, comp);
        cut.push(boolean::inflated(&s, gap + slack, tol, true));
    }
    if !cut.is_empty() {
        z = boolean::difference(&z, &boolean::union_all(cut.iter()));
    }
    Zone::from_shapes(z)
}

/// Does a primitive on `layer` with `flags` act as a keep-out for copper
/// layer `on`? (Keep-Out layer: every copper layer; keep-out flag: its own.)
pub fn is_keepout_for(layer: Layer, flags: &tr_model::PrimFlags, on: Option<Layer>) -> bool {
    layer == Layer::KeepOut || (flags.keepout && on.is_none_or(|l| l == layer))
}

/// Ids of every keep-out primitive of the board ([`is_keepout_prim`]).
pub fn keepout_ids(b: &Board) -> std::collections::BTreeSet<u64> {
    let mut s = std::collections::BTreeSet::new();
    s.extend(
        b.tracks()
            .iter()
            .filter(|t| is_keepout_for(t.layer, &t.flags, None))
            .map(|t| t.id.0),
    );
    s.extend(
        b.arcs()
            .iter()
            .filter(|t| is_keepout_for(t.layer, &t.flags, None))
            .map(|t| t.id.0),
    );
    s.extend(
        b.fills()
            .iter()
            .filter(|t| is_keepout_for(t.layer, &t.flags, None))
            .map(|t| t.id.0),
    );
    s.extend(
        b.regions()
            .iter()
            .filter(|t| t.kind == RegionKind::Copper && is_keepout_for(t.layer, &t.flags, None))
            .map(|t| t.id.0),
    );
    s
}

/// Is the model object a keep-out primitive (see [`is_keepout_for`])?
pub fn is_keepout_prim(b: &Board, id: ObjectId) -> bool {
    use tr_model::{ArcId, FillId, RegionId, TrackId};
    if let Some(t) = b.track(TrackId(id.0)) {
        return is_keepout_for(t.layer, &t.flags, None);
    }
    if let Some(t) = b.arc(ArcId(id.0)) {
        return is_keepout_for(t.layer, &t.flags, None);
    }
    if let Some(t) = b.fill(FillId(id.0)) {
        return is_keepout_for(t.layer, &t.flags, None);
    }
    if let Some(t) = b.region(RegionId(id.0)) {
        return t.kind == RegionKind::Copper && is_keepout_for(t.layer, &t.flags, None);
    }
    false
}

/// Keep-out primitives restricting copper layer `on`: (shape, rule-query
/// kind, component).
pub fn keepout_prims(
    b: &Board,
    on: Layer,
) -> Vec<(Shape, &'static str, Option<tr_model::ComponentId>)> {
    let ko = |l: Layer, f: &tr_model::PrimFlags| is_keepout_for(l, f, Some(on));
    let mut out = Vec::new();
    for t in b.tracks().iter().filter(|t| ko(t.layer, &t.flags)) {
        out.push((
            Shape::Capsule {
                a: t.start,
                b: t.end,
                hw: t.width / 2,
            },
            "Track",
            t.component,
        ));
    }
    for a in b.arcs().iter().filter(|t| ko(t.layer, &t.flags)) {
        let mut sw = tr_model::units::norm_deg(a.end_angle - a.start_angle);
        if sw == 0.0 {
            sw = 360.0;
        }
        out.push((
            Shape::Arc {
                c: a.center,
                radius: a.radius,
                start_deg: a.start_angle,
                sweep_deg: sw,
                hw: a.width / 2,
            },
            "Arc",
            a.component,
        ));
    }
    for f in b.fills().iter().filter(|t| ko(t.layer, &t.flags)) {
        let r = tr_model::Rect::new(f.corner1, f.corner2);
        let s = Shape::Rect {
            c: r.center(),
            hx: (r.max.x - r.min.x) / 2,
            hy: (r.max.y - r.min.y) / 2,
            rot_deg: f.rotation,
            corner: Corner::Sharp,
        };
        out.push((s, "Fill", f.component));
    }
    for r in b
        .regions()
        .iter()
        .filter(|r| r.kind == RegionKind::Copper && ko(r.layer, &r.flags))
    {
        out.push((
            Shape::Polygon(poly_of(&r.shape, CONTOUR_TOL)),
            "Region",
            r.component,
        ));
    }
    out
}

/// Clearance between pour `p` and a keep-out object of rule-query kind
/// `kind` (no net) on the pour's layer: the first matching `Clearance` rule,
/// its per object-kind table ("Poly" vs the kind) when it has one, else the
/// board default.
pub fn keepout_gap(
    b: &Board,
    p: &tr_model::Polygon,
    kind: &str,
    comp: Option<tr_model::ComponentId>,
) -> Coord {
    keepout_gap_for(b, p.net, Some("Polygon"), None, p.layer, kind, comp)
}

/// Clearance between a copper object (net `net`, rule-query kind
/// `copper_kind` – "Pad", "SMDPad", "Via", "Track", "Arc", "Fill", "Region",
/// "Polygon", "Text" – owned by component `copper_comp`) and a keep-out
/// primitive of query kind `kind` owned by `comp`, on `layer`: the first
/// matching `Clearance` rule (the keep-out has no net), its per object-kind
/// table entry when it has one, else the board default.
pub fn keepout_gap_for(
    b: &Board,
    net: Option<NetId>,
    copper_kind: Option<&str>,
    copper_comp: Option<tr_model::ComponentId>,
    layer: Layer,
    kind: &str,
    comp: Option<tr_model::ComponentId>,
) -> Coord {
    let name = b.net_name(net);
    let classes: Vec<&str> = net
        .map(|x| b.classes_of(x).map(|c| c.name.as_str()).collect())
        .unwrap_or_default();
    let dp = net.and_then(|x| b.diff_pair_of(x)).map(|d| d.name.as_str());
    let des = |c: Option<tr_model::ComponentId>| {
        c.and_then(|c| b.component(c))
            .map(|c| c.designator.as_str())
    };
    let pc = ObjCtx {
        net: name,
        classes: &classes,
        layer: Some(layer),
        component: des(copper_comp),
        diff_pair: dp,
    };
    let kc = ObjCtx {
        net: None,
        classes: &[],
        layer: Some(layer),
        component: des(comp),
        diff_pair: None,
    };
    let Some(r) = resolve_pair(
        b,
        |k| matches!(k, RuleKind::Clearance { .. }),
        (&pc, copper_kind),
        (&kc, Some(kind)),
    ) else {
        return b.defaults().clearance;
    };
    let RuleKind::Clearance { gap } = r.kind else {
        return b.defaults().clearance;
    };
    // rule-query kind names map 1:1 onto the table codes 1..=9 ("Polygon" = "Poly")
    let row = copper_kind
        .and_then(|k| KIND_NAMES.iter().position(|n| *n == Some(k)))
        .unwrap_or(0);
    match kind_table(b, r, gap) {
        Some(t) => t[row * NK + table_code(kind).map_or(0, |c| c as usize)].max(0),
        None => gap,
    }
}

/// One keep-out primitive of [`keepout_prims_all`].
pub type KeepoutPrim = (
    ObjId,
    Option<Layer>,
    Shape,
    &'static str,
    Option<tr_model::ComponentId>,
);

/// Keep-out primitives of the board with their ids: (id, copper layer it
/// restricts – `None` = every copper layer (Keep-Out layer), shape, rule-query
/// kind, component).
pub fn keepout_prims_all(b: &Board) -> Vec<KeepoutPrim> {
    let on = |l: Layer| if l == Layer::KeepOut { None } else { Some(l) };
    let ko = |l: Layer, f: &tr_model::PrimFlags| is_keepout_for(l, f, None);
    let mut out = Vec::new();
    for t in b.tracks().iter().filter(|t| ko(t.layer, &t.flags)) {
        out.push((
            gid(t.id),
            on(t.layer),
            Shape::Capsule {
                a: t.start,
                b: t.end,
                hw: t.width / 2,
            },
            "Track",
            t.component,
        ));
    }
    for a in b.arcs().iter().filter(|t| ko(t.layer, &t.flags)) {
        let mut sw = tr_model::units::norm_deg(a.end_angle - a.start_angle);
        if sw == 0.0 {
            sw = 360.0;
        }
        let s = Shape::Arc {
            c: a.center,
            radius: a.radius,
            start_deg: a.start_angle,
            sweep_deg: sw,
            hw: a.width / 2,
        };
        out.push((gid(a.id), on(a.layer), s, "Arc", a.component));
    }
    for f in b.fills().iter().filter(|t| ko(t.layer, &t.flags)) {
        let r = tr_model::Rect::new(f.corner1, f.corner2);
        let s = Shape::Rect {
            c: r.center(),
            hx: (r.max.x - r.min.x) / 2,
            hy: (r.max.y - r.min.y) / 2,
            rot_deg: f.rotation,
            corner: Corner::Sharp,
        };
        out.push((gid(f.id), on(f.layer), s, "Fill", f.component));
    }
    for r in b
        .regions()
        .iter()
        .filter(|r| r.kind == RegionKind::Copper && ko(r.layer, &r.flags))
    {
        out.push((
            gid(r.id),
            on(r.layer),
            Shape::Polygon(poly_of(&r.shape, CONTOUR_TOL)),
            "Region",
            r.component,
        ));
    }
    out
}

/// Copper ↔ keep-out primitive clearance check (RefEDA reports a pour or a
/// track too close to a region on the Keep-Out layer as a clearance
/// violation; main's R3 DRC finding, DESIGN.md §6w): every copper object of
/// `g` against every keep-out primitive restricting its layer, with the gap
/// of [`keepout_gap_for`]. A keep-out owned by a component is checked
/// against that component's own copper too (RefEDA probe K1, run 45: no
/// same-component exemption); drill holes (npth, landless barrels) are not
/// checked (probe K2: RefEDA agrees). Model `Keepout` objects (the editor's keep-outs) are
/// checked too, for the kinds they restrict (tracks → tracks / arcs, vias,
/// pads; pours are cut by them anyway), overlap only: `required` 0, touching
/// the edge allowed. Violations: `a` = copper object, `b` = keep-out id.
pub fn check_keepouts(g: &GeomBoard, b: &Board) -> Vec<crate::drc::Violation> {
    let mut kc = KeepoutChecker::new(b);
    let mut out = Vec::new();
    if kc.is_empty() {
        return out;
    }
    for o in g.iter() {
        kc.check_obj(b, g.n_layers, o, &mut out);
    }
    out.sort_by_key(|v| (v.layer, v.a, v.b));
    out
}

/// One keep-out of a [`KeepoutChecker`].
struct KoItem {
    id: ObjId,
    layers: LayerMask,
    core: crate::dist::Core,
    shape: Shape,
    /// rule-query kind of a keep-out primitive ("Track", "Region" …)
    kind: &'static str,
    comp: Option<tr_model::ComponentId>,
    /// copper kind codes it restricts (bit per [`KIND_NAMES`] code)
    kinds: u16,
    /// a model `Keepout` object: overlap only (gap 0, like its pour cut)
    exact: bool,
}
/// (copper net, copper kind code, copper component, layer, keep-out table code, keep-out component)
type KoGapKey = (Option<NetId>, u8, Option<u64>, LayerId, u8, Option<u64>);
/// Overlap a copper object must exceed to violate a model `Keepout` (chord
/// tolerance of the flattened shapes; touching the edge is allowed).
const KO_OVERLAP_TOL: Coord = 10 * NM;
type KoBox = rstar::primitives::GeomWithData<rstar::primitives::Rectangle<[f64; 2]>, u32>;

/// The keep-out primitives prepared for per-object checks ([`check_keepouts`]
/// is a loop over [`KeepoutChecker::check_obj`]); valid until a keep-out
/// primitive, a rule or a net context changes.
pub struct KeepoutChecker {
    /// (id, restricted copper layer or all, core, kind name, component)
    items: Vec<KoItem>,
    tree: rstar::RTree<KoBox>,
    /// largest gap any rule can ask for (search radius)
    reach: Coord,
    /// ids of the keep-out primitives
    ids: std::collections::BTreeSet<ObjId>,
    gaps: HashMap<KoGapKey, Coord>,
}

impl KeepoutChecker {
    pub fn new(b: &Board) -> Self {
        use rstar::primitives::{GeomWithData, Rectangle};
        let n = b.copper_count();
        let mut items = Vec::new();
        for (id, layer, s, kind, comp) in keepout_prims_all(b) {
            let layers = match layer {
                None => LayerMask::all(n),
                Some(l) => match copper_index(l, n) {
                    Some(i) => LayerMask::single(i),
                    None => continue,
                },
            };
            let core = crate::dist::core_of(&s, CONTOUR_TOL);
            items.push(KoItem {
                id,
                layers,
                core,
                shape: s,
                kind,
                comp,
                kinds: u16::MAX,
                exact: false,
            });
        }
        // model keep-out objects: tracks / arcs, vias, pads per restriction
        for k in b.keepouts().iter() {
            let r = &k.restrict;
            let kinds = if r.tracks { 1 << 4 | 1 << 5 } else { 0 }
                | if r.vias { 1 << 3 } else { 0 }
                | if r.pads { 1 << 1 | 1 << 2 } else { 0 };
            let mut layers = LayerMask(0);
            for l in 0..n {
                if k.layers.contains(Layer::Copper(l), n) {
                    layers.0 |= 1 << l;
                }
            }
            if kinds == 0 || layers.0 == 0 {
                continue;
            }
            let s = match &k.geom {
                tr_model::KeepoutGeom::Area(a) => Shape::Polygon(poly_of(a, CONTOUR_TOL)),
                tr_model::KeepoutGeom::Track { start, end, width } => Shape::Capsule {
                    a: *start,
                    b: *end,
                    hw: width / 2,
                },
                tr_model::KeepoutGeom::Arc {
                    center,
                    radius,
                    start_angle,
                    end_angle,
                    width,
                } => {
                    let mut sw = tr_model::units::norm_deg(end_angle - start_angle);
                    if sw == 0.0 {
                        sw = 360.0;
                    }
                    Shape::Arc {
                        c: *center,
                        radius: *radius,
                        start_deg: *start_angle,
                        sweep_deg: sw,
                        hw: width / 2,
                    }
                }
            };
            let core = crate::dist::core_of(&s, CONTOUR_TOL);
            items.push(KoItem {
                id: gid(k.id),
                layers,
                core,
                shape: s,
                kind: "Keepout",
                comp: k.component,
                kinds,
                exact: true,
            });
        }
        let boxes: Vec<KoBox> = items
            .iter()
            .enumerate()
            .map(|(k, it)| {
                let bb = it.core.bbox();
                GeomWithData::new(
                    Rectangle::from_corners(
                        [bb.min.x as f64, bb.min.y as f64],
                        [bb.max.x as f64, bb.max.y as f64],
                    ),
                    k as u32,
                )
            })
            .collect();
        let mut reach = b.defaults().clearance;
        for r in b.rules().iter().filter(|r| r.enabled) {
            if let RuleKind::Clearance { gap } = r.kind {
                reach = reach.max(gap);
                if let Some(t) = kind_table(b, r, gap) {
                    reach = reach.max(t.iter().copied().max().unwrap_or(0));
                }
            }
        }
        let ids = items.iter().map(|i| i.id).collect();
        KeepoutChecker {
            items,
            tree: rstar::RTree::bulk_load(boxes),
            reach,
            ids,
            gaps: HashMap::new(),
        }
    }

    /// No keep-out primitive on the board.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Ids of the keep-out primitives this checker was built from.
    pub fn ids(&self) -> &std::collections::BTreeSet<ObjId> {
        &self.ids
    }

    /// Keep-out violations of one copper object on layers `< n_layers`,
    /// appended to `out` (unsorted).
    pub fn check_obj(
        &mut self,
        b: &Board,
        n_layers: u8,
        o: &crate::board::Obj,
        out: &mut Vec<crate::drc::Violation>,
    ) {
        use crate::dist::{core_dist, core_witness_at};
        use rstar::AABB;
        if self.items.is_empty() {
            return;
        }
        let kc = kind_code(o);
        for part in o.parts.iter().filter(|p| !p.npth && !p.hole) {
            let bb = part.core.bbox().inflate(self.reach);
            let env = AABB::from_corners(
                [bb.min.x as f64, bb.min.y as f64],
                [bb.max.x as f64, bb.max.y as f64],
            );
            let mut near: Vec<usize> = self
                .tree
                .locate_in_envelope_intersecting(env)
                .map(|s| s.data as usize)
                .collect();
            near.sort_unstable();
            for k in near {
                let it = &self.items[k];
                if it.kinds & (1 << kc) == 0 {
                    continue;
                }
                for l in part
                    .layers
                    .iter()
                    .filter(|l| *l < n_layers && it.layers.has(*l))
                {
                    let raw = core_dist(&part.core, &it.core);
                    let d = (raw - part.core.r - it.core.r).max(0.0);
                    if it.exact {
                        // overlap only: penetration beyond the chord tolerance
                        // (round cores), or a shared area (two polygon cores)
                        let hit = if part.core.r + it.core.r > 0.0 {
                            part.core.r + it.core.r - raw > KO_OVERLAP_TOL as f64
                        } else {
                            raw == 0.0 && {
                                let pa = boolean::to_polys(&part.shape, CONTOUR_TOL, false);
                                let x = boolean::intersection(
                                    &pa,
                                    &boolean::to_polys(&it.shape, CONTOUR_TOL, false),
                                );
                                boolean::area(&x) > (KO_OVERLAP_TOL as f64).powi(2)
                            }
                        };
                        if hit {
                            let at = core_witness_at(&part.core, &it.core, raw);
                            out.push(crate::drc::Violation {
                                layer: l,
                                a: o.id,
                                b: it.id,
                                actual: 0.0,
                                required: 0,
                                at,
                            });
                        }
                        continue;
                    }
                    let key = (
                        o.net,
                        kc,
                        o.comp,
                        l,
                        table_code(it.kind).unwrap_or(0),
                        it.comp.map(|c| c.0),
                    );
                    let (kind, kcomp) = (it.kind, it.comp);
                    let gap = *self.gaps.entry(key).or_insert_with(|| {
                        keepout_gap_for(
                            b,
                            o.net,
                            KIND_NAMES[kc as usize],
                            o.comp.map(tr_model::ComponentId),
                            Layer::Copper(l),
                            kind,
                            kcomp,
                        )
                    });
                    if gap > 0 && d < gap as f64 - 1e-6 {
                        let at = core_witness_at(&part.core, &it.core, raw);
                        out.push(crate::drc::Violation {
                            layer: l,
                            a: o.id,
                            b: it.id,
                            actual: d,
                            required: gap,
                            at,
                        });
                    }
                }
            }
        }
    }
}

/// Board-edge clearance for copper of `net` on `layer` (`BoardOutlineClearance`
/// rule; 0 when there is none), object kind unknown: rules whose scope needs
/// the kind (`IsElectrical or IsPoly` …) are skipped – see
/// [`edge_clearance_for`].
pub fn edge_clearance(b: &Board, net: Option<NetId>, layer: Layer) -> Coord {
    edge_clearance_for(b, net, layer, None)
}

/// Board-edge clearance for copper of `net` on `layer` of object kind `kind`
/// (rule-query names: "Pad", "SMDPad", "Via", "Track", "Arc", "Fill",
/// "Region", "Polygon", "Text"), so kind queries such as the common
/// `IsElectrical or IsPoly` scope evaluate (run 15, main's R3 finding 1: with
/// the kind unknown every such rule was skipped and the edge gap was 0).
/// Pours use "Polygon", the DRC the object's own kind.
pub fn edge_clearance_for(
    b: &Board,
    net: Option<NetId>,
    layer: Layer,
    kind: Option<&str>,
) -> Coord {
    let name = b.net_name(net);
    let classes: Vec<&str> = net
        .map(|x| b.classes_of(x).map(|c| c.name.as_str()).collect())
        .unwrap_or_default();
    let ctx = ObjCtx {
        net: name,
        classes: &classes,
        layer: Some(layer),
        component: None,
        diff_pair: None,
    };
    match resolve_unary(
        b,
        |k| matches!(k, RuleKind::BoardOutlineClearance { .. }),
        &ctx,
        kind,
    ) {
        Some(tr_model::Rule {
            kind: RuleKind::BoardOutlineClearance { gap },
            ..
        }) => *gap,
        _ => 0,
    }
}

/// First enabled binary rule (by priority, id) of the wanted kind matching the
/// pair of objects `a`, `b` (context, query kind) in either order. Since run 18
/// this is tr-model 0.8.1's `Board::rule_for_kind` (LGEO request 20; tr-geom's
/// own copy was dropped – same priority / either-order / skip semantics).
pub fn resolve_pair<'b, F: Fn(&RuleKind) -> bool>(
    b: &'b Board,
    kind_ok: F,
    a: (&ObjCtx, Option<&str>),
    c: (&ObjCtx, Option<&str>),
) -> Option<&'b tr_model::Rule> {
    b.rule_for_kind(kind_ok, a, Some(c))
}

/// First enabled rule (by priority, id) of the wanted kind whose first scope
/// matches an object of query kind `kind` – tr-model's `Board::rule_for_kind`
/// for one object (scopes that cannot be evaluated are skipped).
pub fn resolve_unary<'b, F: Fn(&RuleKind) -> bool>(
    b: &'b Board,
    kind_ok: F,
    ctx: &ObjCtx,
    kind: Option<&str>,
) -> Option<&'b tr_model::Rule> {
    b.rule_for_kind(kind_ok, (ctx, kind), None)
}

/// Pseudo object id used in [`check_board_edge`] violations for the board
/// outline (cut-outs report their `CutoutId`).
pub const OUTLINE_ID: ObjId = ObjId::MAX;

/// Copper closer to the board outline or a board cut-out than the
/// `BoardOutlineClearance` rule, sticking out of the board or lying in a
/// cut-out. Violations have `a` = copper object, `b` = [`OUTLINE_ID`] or the
/// cut-out id; `actual` = 0 for copper outside the board / inside a cut-out.
///
/// Outline and cut-out edges sit in an R-tree; a part whose bbox (+ rule) meets
/// no edge is entirely inside or outside, which one representative point decides.
pub fn check_board_edge(g: &GeomBoard, b: &Board) -> Vec<crate::drc::Violation> {
    let mut ec = EdgeChecker::new(b);
    let mut out = Vec::new();
    for o in g.iter() {
        ec.check_obj(b, g.n_layers, o, &mut out);
    }
    out.sort_by_key(|v| (v.layer, v.a, v.b));
    out
}

type EdgeSeg = rstar::primitives::GeomWithData<rstar::primitives::Rectangle<[f64; 2]>, u32>;

/// The board outline and cut-outs prepared for per-object board-edge checks
/// ([`check_board_edge`] is a loop over [`EdgeChecker::check_obj`]); valid
/// until the outline, a cut-out or a `BoardOutlineClearance` rule changes.
pub struct EdgeChecker {
    /// (id, ring, closed polyline core)
    contours: Vec<(ObjId, Vec<Pt>, crate::dist::Core)>,
    tree: rstar::RTree<EdgeSeg>,
    outline_k: Option<usize>,
    gaps: std::collections::HashMap<(Option<NetId>, u8, u8), Coord>,
    /// Whether plane pieces are checked ([`PLANE_EDGE_RULE`]).
    plane_rule: bool,
}

impl EdgeChecker {
    pub fn new(b: &Board) -> Self {
        Self::with_plane_edge_rule(b, PLANE_EDGE_RULE)
    }

    /// [`EdgeChecker::new`] with the probe-L1 choice given: `plane_rule =
    /// false` skips plane pieces (see [`PLANE_EDGE_RULE`]).
    pub fn with_plane_edge_rule(b: &Board, plane_rule: bool) -> Self {
        use crate::dist::{Core, CoreKind};
        use rstar::primitives::{GeomWithData, Rectangle};
        let mut contours: Vec<(ObjId, Vec<Pt>, Core)> = Vec::new();
        let mut add = |id: ObjId, c: &Contour, cutout: bool| {
            let ring = ring_of(c, CONTOUR_TOL);
            // the outline's zero-width slits are no board edge when pours
            // ignore them (RefEDA probe P3 outline half, run 59)
            let ring = if !cutout && !OUTLINE_SLITS {
                boolean::drop_ring_spikes(&ring)
            } else {
                ring
            };
            // a zero-area cut-out is no board edge (RefEDA probe P3, run 45)
            if ring.len() < 3 || (cutout && boolean::ring_is_flat(&ring)) {
                return;
            }
            let mut closed = ring.clone();
            closed.push(ring[0]);
            contours.push((id, ring, Core::new(CoreKind::Polyline(closed), 0.0)));
        };
        if !b.outline().is_empty() {
            add(OUTLINE_ID, b.outline(), false);
        }
        for (id, c) in b.board_cutouts() {
            add(id.0, c, true);
        }
        let mut segs: Vec<EdgeSeg> = Vec::new();
        for (k, (_, ring, _)) in contours.iter().enumerate() {
            for i in 0..ring.len() {
                let (p, q) = (ring[i], ring[(i + 1) % ring.len()]);
                let r = Rectangle::from_corners(
                    [p.x.min(q.x) as f64, p.y.min(q.y) as f64],
                    [p.x.max(q.x) as f64, p.y.max(q.y) as f64],
                );
                segs.push(GeomWithData::new(r, k as u32));
            }
        }
        let outline_k = contours.iter().position(|c| c.0 == OUTLINE_ID);
        EdgeChecker {
            contours,
            tree: rstar::RTree::bulk_load(segs),
            outline_k,
            gaps: Default::default(),
            plane_rule,
        }
    }

    /// Board-edge violations of one object on copper layers `< n_layers`,
    /// appended to `out` (unsorted).
    pub fn check_obj(
        &mut self,
        b: &Board,
        n_layers: u8,
        o: &crate::board::Obj,
        out: &mut Vec<crate::drc::Violation>,
    ) {
        use crate::dist::{core_dist, core_witness, point_in_rings};
        use rstar::AABB;
        if !self.plane_rule && crate::plane::is_plane_id(o.id) {
            return;
        }
        let mut near: Vec<usize> = Vec::new();
        for part in o.parts.iter().filter(|p| !p.npth) {
            let c = &part.core;
            let rep = core_point(c);
            for l in part.layers.iter().filter(|l| *l < n_layers) {
                let kc = kind_code(o);
                let gap = *self.gaps.entry((o.net, l, kc)).or_insert_with(|| {
                    edge_clearance_for(b, o.net, Layer::Copper(l), KIND_NAMES[kc as usize])
                });
                let bb = c.bbox().inflate(gap);
                near.clear();
                let env = AABB::from_corners(
                    [bb.min.x as f64, bb.min.y as f64],
                    [bb.max.x as f64, bb.max.y as f64],
                );
                near.extend(
                    self.tree
                        .locate_in_envelope_intersecting(env)
                        .map(|s| s.data as usize),
                );
                near.sort_unstable();
                near.dedup();
                for (k, (eid, ring, e)) in self.contours.iter().enumerate() {
                    let is_outline = Some(k) == self.outline_k;
                    if near.binary_search(&k).is_err() {
                        // no edge within reach: entirely inside or outside this contour
                        let inside = point_in_rings(rep, std::slice::from_ref(ring));
                        if inside != is_outline {
                            out.push(crate::drc::Violation {
                                layer: l,
                                a: o.id,
                                b: *eid,
                                actual: 0.0,
                                required: gap,
                                at: rep,
                            });
                        }
                        continue;
                    }
                    let raw = core_dist(c, e) - c.r;
                    // copper crossing the outline / sitting in a cut-out counts as 0
                    let wrong_side =
                        raw <= 0.0 || point_in_rings(rep, std::slice::from_ref(ring)) != is_outline;
                    let actual = if wrong_side { 0.0 } else { raw };
                    if wrong_side || raw < gap as f64 - 1e-6 {
                        out.push(crate::drc::Violation {
                            layer: l,
                            a: o.id,
                            b: *eid,
                            actual,
                            required: gap,
                            at: core_witness(c, e),
                        });
                    }
                }
            }
        }
    }
}

/// A point of a core's skeleton (first vertex).
fn core_point(c: &crate::dist::Core) -> Pt {
    use crate::dist::CoreKind;
    match &c.kind {
        CoreKind::Point(p) | CoreKind::Seg(p, _) => *p,
        CoreKind::Polyline(v) => v[0],
        CoreKind::Arc(a) => a.poly[0],
        CoreKind::Area(r) => r[0][0],
    }
}

/// Grid shapes → model shapes (outer contour + holes, model units).
pub fn to_model_shapes(s: &Shapes) -> Vec<tr_model::Shape> {
    s.iter()
        .filter(|sh| !sh.is_empty())
        .map(|sh| tr_model::Shape {
            outer: Contour::from_points(sh[0].iter().map(|p| boolean::pt(*p))),
            holes: sh[1..]
                .iter()
                .map(|h| Contour::from_points(h.iter().map(|p| boolean::pt(*p))))
                .collect(),
        })
        .collect()
}

/// Pour one polygon of the model (untiled, reference path). Returns the copper
/// as model shapes, ready for `Polygon::fill`. `None` if the polygon does not
/// exist, is not on a copper layer, or is outline-only.
pub fn pour_polygon(
    g: &GeomBoard,
    b: &Board,
    id: PolygonId,
    rule: &dyn ClearanceRule,
) -> Option<Vec<tr_model::Shape>> {
    let p = b.polygon(id)?;
    let layer = copper_index(p.layer, b.copper_count())?;
    if matches!(p.settings.fill, PourFill::None) {
        return None;
    }
    let opts = pour_opts(b, p);
    let zone = zone_of(b, p, opts.tol);
    let r = crate::pour::pour(g, layer, p.net, &zone, rule, &opts);
    Some(to_model_shapes(&r.copper))
}

/// Geometry id of a model id.
pub fn gid(id: impl Into<ObjectId>) -> ObjId {
    id.into().0
}

/// What [`PourCache::apply`] did: the journal ids it synced (feed them to
/// [`crate::drc::OnlineDrc::update`]) and the polygons it re-poured (their
/// changed regions: [`PourCache::dirty`]).
#[derive(Clone, Debug, Default)]
pub struct Applied {
    pub synced: Vec<ObjId>,
    pub repoured: Vec<PolygonId>,
    /// A rule was added / changed / removed: the caller must rebuild its
    /// [`ModelClearance`] and re-pour (`pour_all`) – pours here used the old rules.
    pub rules_changed: bool,
    /// Journal entries of nets, net classes, diff pairs and components: the
    /// rule *context* (net names, class membership, designators) may have
    /// changed – see [`Applied::needs_rebuild`].
    pub ctx_changes: Vec<(ObjectId, ObjKind)>,
    /// The board outline changed (tr-model 0.7 journals it): pours were
    /// re-zoned and planes rebuilt here; `OnlineCheck::update` re-runs the
    /// board-edge check.
    pub outline_changed: bool,
    /// A keep-out primitive (Keep-Out layer or keep-out flag) was added,
    /// edited or removed, or a primitive gained / lost the flag:
    /// `OnlineCheck::update` re-runs the copper ↔ keep-out check.
    pub keepouts_changed: bool,
}

impl Applied {
    /// True when `rule` (and the pours made with it) no longer match the
    /// board: a rule changed, or a net / class / diff-pair edit or a
    /// designator edit changed what a rule scope matches. The caller then
    /// rebuilds `rule` and re-pours (`pour_all`).
    pub fn needs_rebuild(&self, rule: &ModelClearance, b: &Board) -> bool {
        self.rules_changed || !rule.is_current(b, &self.ctx_changes)
    }

    /// A net, net class or diff pair was edited (net-level rule contexts).
    pub fn nets_changed(&self) -> bool {
        self.ctx_changes
            .iter()
            .any(|(_, k)| matches!(k, ObjKind::Net | ObjKind::NetClass | ObjKind::DiffPair))
    }
}

/// What `PourCache::repour` has to do besides the dirty tiles.
#[derive(Default)]
struct Work {
    /// re-pour fully (added, or layer / net / settings changed)
    full: std::collections::BTreeSet<u64>,
    /// recompute the zone and re-pour the tiles where it changed
    rezone: std::collections::BTreeSet<u64>,
    zones_dirty: bool,
    rules_changed: bool,
    /// polygons added / removed / re-prioritized: refresh skip lists
    order_changed: bool,
}

/// How [`PourCache`] writes `Polygon::fill`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillForm {
    /// One shape per kept tile piece (pieces are interior-disjoint and abut
    /// exactly along tile seams; their union is the copper). Cheap to update –
    /// the interactive form. [`PourCache::merge_fills`] turns it into `Merged`.
    Tiles,
    /// Tile seams merged: one shape per connected copper area (export form).
    Merged,
}

/// Tiled pours of model polygons kept across edits: a full pour once per
/// polygon, then only the tiles near edited objects are re-poured.
pub struct PourCache {
    /// Nominal tile edge length.
    pub tile: Coord,
    /// Form of the fills written to the model (default [`FillForm::Tiles`]).
    pub form: FillForm,
    pours: std::collections::BTreeMap<u64, crate::tiled::TiledPour>,
    /// Pour inputs of each cached polygon (re-pour fully when they change).
    inputs: std::collections::BTreeMap<u64, PourInputs>,
    /// Hash of the fill last written to the model per polygon (a journal
    /// entry for a polygon whose inputs and fill are unchanged is a no-op).
    written: std::collections::BTreeMap<u64, u64>,
    /// Regions whose copper changed in the last `update` / `apply`, per polygon.
    dirty: Vec<(PolygonId, Vec<BBox>)>,
    /// Tiles re-poured incrementally in the last `update` / `apply`, per polygon.
    retiled: Vec<(PolygonId, usize)>,
    /// Plane layers (built on the first `pour_all` / `apply` of a board with
    /// plane layers, kept current by `apply`).
    planes: Option<crate::plane::PlaneCache>,
    /// Per polygon written in [`FillForm::Tiles`] by [`PourCache::store_tiled`]:
    /// how its model fill and geometry object split into tiles, so that the
    /// next store splices only the changed tiles (DESIGN.md §6s).
    layouts: std::collections::BTreeMap<u64, Layout>,
    /// Polygons whose fill the last `update` / `apply` stored by splicing tiles.
    spliced: Vec<PolygonId>,
    /// Ids of the keep-out primitives (zone inputs, [`keepout_prims`]) as of
    /// the last full pour / journal sync: an edit of one re-zones the pours.
    keepouts: std::collections::BTreeSet<u64>,
}

/// Tile split of a stored fill: `TiledPour::gen` it was written for, and per
/// tile the number of model shapes and the [`tile_hash`] of them (in place
/// of [`PourCache::written`], which holds no entry for such a polygon).
struct Layout {
    gen: u64,
    shapes: Vec<usize>,
    hashes: Vec<u64>,
}

impl Layout {
    /// The model fill is still exactly the one stored with this layout
    /// (same shapes, same order).
    fn matches(&self, f: &Option<Vec<tr_model::Shape>>) -> bool {
        let Some(v) = f else { return false };
        if v.len() != self.shapes.iter().sum::<usize>() {
            return false;
        }
        let mut at = 0;
        self.shapes.iter().zip(&self.hashes).all(|(&n, &h)| {
            at += n;
            tile_hash(&v[at - n..at]) == h
        })
    }
}

fn fill_hash(f: &Option<Vec<tr_model::Shape>>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    f.hash(&mut h);
    h.finish()
}

/// Order-dependent hash of one tile's model shapes.
fn tile_hash(v: &[tr_model::Shape]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// Model shapes of pour pieces (empty pieces dropped), like [`to_model_shapes`].
fn model_shapes<'a>(it: impl Iterator<Item = &'a Vec<Vec<boolean::IP>>>) -> Vec<tr_model::Shape> {
    it.filter(|sh| !sh.is_empty())
        .map(|sh| tr_model::Shape {
            outer: Contour::from_points(sh[0].iter().map(|p| boolean::pt(*p))),
            holes: sh[1..]
                .iter()
                .map(|h| Contour::from_points(h.iter().map(|p| boolean::pt(*p))))
                .collect(),
        })
        .collect()
}

/// Geometry rings of model shapes, exactly as [`sync`] reads them.
fn shape_rings(v: &[tr_model::Shape]) -> Vec<Vec<Pt>> {
    let mut out = Vec::new();
    for s in v {
        out.push(ring_of(&s.outer, CONTOUR_TOL));
        out.extend(s.holes.iter().map(|h| ring_of(h, CONTOUR_TOL)));
    }
    out
}

/// The polygon fields a pour depends on (everything but the fill).
#[derive(Clone, Debug, PartialEq)]
struct PourInputs {
    layer: Layer,
    outline: Contour,
    net: Option<NetId>,
    settings: tr_model::PourSettings,
}

impl PourInputs {
    fn of(p: &tr_model::Polygon) -> Self {
        PourInputs {
            layer: p.layer,
            outline: p.outline.clone(),
            net: p.net,
            settings: p.settings,
        }
    }
}

impl PourCache {
    /// Recommended tile edge for interactive use (run 31, DESIGN.md §6s):
    /// with the tile-spliced store, 6.25–8.33 mm tiles give the lowest live
    /// edit times on the budget board (flip median ~20 vs ~25 ms at 12.5 mm,
    /// track move ~5 vs ~7 ms); full pours cost ~5–10 % more than at 12.5 mm.
    pub const RECOMMENDED_TILE: Coord = 6_250 * crate::shape::UM;

    pub fn new(tile: Coord) -> Self {
        Self::with_form(tile, FillForm::Tiles)
    }

    pub fn with_form(tile: Coord, form: FillForm) -> Self {
        PourCache {
            tile,
            form,
            pours: Default::default(),
            inputs: Default::default(),
            written: Default::default(),
            dirty: Vec::new(),
            retiled: Vec::new(),
            planes: None,
            layouts: Default::default(),
            spliced: Vec::new(),
            keepouts: Default::default(),
        }
    }

    fn fill_of(&self, tp: &crate::tiled::TiledPour) -> Vec<tr_model::Shape> {
        match self.form {
            FillForm::Tiles => to_model_shapes(&tp.pieces().cloned().collect()),
            FillForm::Merged => to_model_shapes(&tp.merged()),
        }
    }

    /// Write the merged (seamless) fill of every cached polygon to the model
    /// and sync it (before save / export when the cache runs in
    /// [`FillForm::Tiles`]). The copper is the same; only the shape split
    /// changes.
    pub fn merge_fills(&mut self, g: &mut GeomBoard, b: &mut tr_model::BoardBuilder) {
        let ids: Vec<u64> = self.pours.keys().copied().collect();
        for raw in ids {
            let id = PolygonId(raw);
            if b.board().polygon(id).is_some() {
                let fill = Some(to_model_shapes(&self.pours[&raw].merged()));
                self.store(g, b, id, fill);
            }
        }
    }

    /// Full tiled pour of one polygon (replaces cached state; call after the
    /// polygon's outline or settings changed). `None` = not pourable.
    pub fn pour(
        &mut self,
        g: &GeomBoard,
        b: &Board,
        id: PolygonId,
        rule: &(dyn ClearanceRule + Sync),
    ) -> Option<Vec<tr_model::Shape>> {
        self.pour_tp(g, b, id, rule)
            .then(|| self.fill_of(&self.pours[&id.0]))
    }

    /// [`Self::pour`] without building the model fill; `false` = not pourable.
    fn pour_tp(
        &mut self,
        g: &GeomBoard,
        b: &Board,
        id: PolygonId,
        rule: &(dyn ClearanceRule + Sync),
    ) -> bool {
        self.layouts.remove(&id.0);
        let Some(p) = b.polygon(id) else { return false };
        let layer = copper_index(p.layer, b.copper_count());
        let (Some(layer), false) = (layer, matches!(p.settings.fill, PourFill::None)) else {
            self.pours.remove(&id.0);
            self.inputs.remove(&id.0);
            return false;
        };
        self.inputs.insert(id.0, PourInputs::of(p));
        self.keepouts = keepout_ids(b);
        let opts = pour_opts(b, p);
        let zone = zone_of(b, p, opts.tol);
        let tp = crate::tiled::TiledPour::new(g, layer, p.net, &zone, rule, &opts, self.tile);
        self.pours.insert(id.0, tp);
        true
    }

    /// Pour `id` fully and store it (tile-spliceable in [`FillForm::Tiles`]).
    fn pour_store(
        &mut self,
        g: &mut GeomBoard,
        b: &mut tr_model::BoardBuilder,
        id: PolygonId,
        rule: &(dyn ClearanceRule + Sync),
    ) -> Vec<BBox> {
        if !self.pour_tp(g, b.board(), id, rule) {
            return self.store(g, b, id, None);
        }
        match self.form {
            FillForm::Tiles => self.store_tiled(g, b, id),
            FillForm::Merged => {
                let fill = Some(self.fill_of(&self.pours[&id.0]));
                self.store(g, b, id, fill)
            }
        }
    }

    /// Thermal relief spokes of a cached pour (see
    /// [`crate::tiled::TiledPour::thermal_report`]); empty if not cached.
    pub fn thermal_report(&self, g: &GeomBoard, id: PolygonId) -> Vec<crate::tiled::ThermalCheck> {
        self.pours
            .get(&id.0)
            .map(|tp| tp.thermal_report(g))
            .unwrap_or_default()
    }

    /// [`PourCache::thermal_report`] for the pads / vias in `ids` (sorted)
    /// or near the boxes (see [`crate::tiled::TiledPour::thermal_report_in`]).
    pub fn thermal_report_in(
        &self,
        g: &GeomBoard,
        id: PolygonId,
        boxes: &[BBox],
        ids: &[ObjId],
    ) -> Vec<crate::tiled::ThermalCheck> {
        self.pours
            .get(&id.0)
            .map(|tp| tp.thermal_report_in(g, Some((boxes, ids))))
            .unwrap_or_default()
    }

    /// Pour reach of a cached pour ([`crate::tiled::TiledPour::reach`]).
    /// Min width the cached pour of `id` was opened with (its fill has no
    /// neck narrower than that – DESIGN.md §6e); `None` = not poured here.
    pub fn poured_min_width(&self, id: PolygonId) -> Option<Coord> {
        self.pours.get(&id.0).map(|tp| tp.opts.min_width)
    }

    pub fn reach(&self, id: PolygonId) -> Option<Coord> {
        self.pours.get(&id.0).map(|tp| tp.reach())
    }

    pub fn forget(&mut self, id: PolygonId) {
        self.layouts.remove(&id.0);
        self.pours.remove(&id.0);
        self.inputs.remove(&id.0);
        self.written.remove(&id.0);
    }

    /// The polygons in the cache, by id.
    pub fn cached(&self) -> impl Iterator<Item = PolygonId> + '_ {
        self.pours.keys().map(|k| PolygonId(*k))
    }

    pub fn is_cached(&self, id: PolygonId) -> bool {
        self.pours.contains_key(&id.0)
    }

    /// Pour every polygon in pour order through the cache, storing the fills in
    /// the model and syncing the geometry board.
    /// Plane layers are (re)built too.
    pub fn pour_all(
        &mut self,
        g: &mut GeomBoard,
        b: &mut tr_model::BoardBuilder,
        rule: &(dyn ClearanceRule + Sync),
    ) {
        self.rebuild_planes(g, b.board());
        for id in pour_order(b.board()) {
            self.pour_store(g, b, id, rule);
        }
    }

    /// Rebuild the plane layers from scratch and install them in `g` (after
    /// outline / stack-up edits, which tr-model does not journal yet).
    pub fn rebuild_planes(&mut self, g: &mut GeomBoard, b: &Board) {
        let mut opts = self
            .planes
            .as_ref()
            .map(|p| p.opts.clone())
            .unwrap_or_default();
        // copper texts on plane layers are voids: the planes use the board's text provider
        opts.text = g.text.clone();
        let mut pc = crate::plane::PlaneCache::build(b, opts);
        pc.install(g);
        self.planes = Some(pc);
    }

    /// The plane layers (`None` before the first `pour_all` / `apply`).
    pub fn planes(&self) -> Option<&crate::plane::PlaneCache> {
        self.planes.as_ref()
    }

    /// Plane pieces changed by the last [`PourCache::apply`] /
    /// [`PourCache::pour_all`] (empty when the board has no planes).
    pub fn plane_changes(&self) -> crate::plane::PlaneChanges {
        self.planes
            .as_ref()
            .map(|p| p.changes().clone())
            .unwrap_or_default()
    }

    /// Write a fill to the model, remember its hash, sync the geometry.
    fn store(
        &mut self,
        g: &mut GeomBoard,
        b: &mut tr_model::BoardBuilder,
        id: PolygonId,
        fill: Option<Vec<tr_model::Shape>>,
    ) -> Vec<BBox> {
        self.layouts.remove(&id.0);
        if self.pours.contains_key(&id.0) {
            self.written.insert(id.0, fill_hash(&fill));
        }
        b.polygon_mut(id).expect("polygon").fill = fill;
        sync(g, b.board(), id.into())
    }

    /// Store the cached pour of `id` in [`FillForm::Tiles`] (DESIGN.md §6s):
    /// when the model fill and the geometry object still have the split of
    /// the last store (same tile generation, fill not touched by anyone
    /// else), only the tiles in `TiledPour::changed` are spliced into the
    /// model fill and into the object (only their edge grids are rebuilt);
    /// otherwise both are written whole, with the object's core chunked per
    /// tile. The result equals [`Self::store`] of [`Self::fill_of`] up to the
    /// object's edge index layout. Returns the object's old and new bbox.
    fn store_tiled(
        &mut self,
        g: &mut GeomBoard,
        b: &mut tr_model::BoardBuilder,
        id: PolygonId,
    ) -> Vec<BBox> {
        let tp = &self.pours[&id.0];
        let n = tp.tiles.len();
        let old_bb = g.get(id.0).map(|o| o.bbox());
        let chunked = g
            .get(id.0)
            .and_then(|o| {
                (o.parts.len() == 1)
                    .then(|| o.parts[0].core.chunk_ranges())
                    .flatten()
            })
            .is_some_and(|r| r.len() == n);
        let fill_some = b.board().polygon(id).is_some_and(|p| p.fill.is_some());
        let same = self
            .layouts
            .get(&id.0)
            .is_some_and(|l| l.gen == tp.gen && l.shapes.len() == n);
        if same && chunked && fill_some {
            let changed = tp.changed.clone();
            if changed.is_empty() {
                return old_bb.into_iter().collect();
            }
            let lay = self.layouts.get_mut(&id.0).expect("layout");
            let mut tiles: Vec<(usize, Vec<tr_model::Shape>)> = changed
                .iter()
                .map(|&i| (i, model_shapes(tp.tile_pieces(i))))
                .collect();
            let rings: Vec<(usize, Vec<Vec<Pt>>)> =
                tiles.iter().map(|(i, v)| (*i, shape_rings(v))).collect();
            // model: splice back to front, shape offsets from the old layout
            let mut start = Vec::with_capacity(n + 1);
            start.push(0usize);
            for k in 0..n {
                start.push(start[k] + lay.shapes[k]);
            }
            let fill = b
                .polygon_mut(id)
                .expect("polygon")
                .fill
                .as_mut()
                .expect("fill");
            for (i, v) in tiles.iter_mut().rev() {
                lay.hashes[*i] = tile_hash(v);
                lay.shapes[*i] = v.len();
                fill.splice(start[*i]..start[*i + 1], std::mem::take(v));
            }
            if lay.shapes.iter().all(|&k| k == 0) {
                g.remove(id.0);
                self.layouts.remove(&id.0);
            } else if g.splice_area(id.0, rings) {
                self.spliced.push(id);
            } else {
                // cannot happen with a chunked object and rings left; stay correct anyway
                self.layouts.remove(&id.0);
                sync(g, b.board(), id.into());
            }
            return old_bb
                .into_iter()
                .chain(g.get(id.0).map(|o| o.bbox()))
                .collect();
        }
        // whole store
        let per: Vec<Vec<tr_model::Shape>> =
            (0..n).map(|i| model_shapes(tp.tile_pieces(i))).collect();
        let hashes: Vec<u64> = per.iter().map(|v| tile_hash(v)).collect();
        let shapes: Vec<usize> = per.iter().map(|v| v.len()).collect();
        let chunks: Vec<Vec<Vec<Pt>>> = per.iter().map(|v| shape_rings(v)).collect();
        let fill: Vec<tr_model::Shape> = per.into_iter().flatten().collect();
        let gen = tp.gen;
        let verts: usize = chunks.iter().flatten().map(|r| r.len()).sum();
        if verts <= crate::dist::EDGE_INDEX_MIN {
            // a small fill is not indexed (like `sync` builds it): store it whole
            return self.store(g, b, id, Some(fill));
        }
        self.written.remove(&id.0);
        b.polygon_mut(id).expect("polygon").fill = Some(fill);
        let p = b.board().polygon(id).expect("polygon");
        let planes = crate::plane::plane_mask(b.board());
        let on_plane = matches!(p.layer, Layer::Copper(i) if planes >> i & 1 == 1);
        let layer = copper_index(p.layer, b.board().copper_count());
        match (
            on_plane,
            layer,
            crate::dist::Core::area_chunked(chunks.clone()),
        ) {
            (false, Some(l), Some(core)) => {
                let flat: Vec<Vec<Pt>> = chunks.into_iter().flatten().collect();
                let mut it = flat.into_iter();
                let outer = it.next().expect("rings");
                let shape = Shape::Polygon(Poly {
                    outer,
                    holes: it.collect(),
                });
                let part = crate::board::Part {
                    layers: LayerMask::single(l),
                    shape,
                    core,
                    npth: false,
                    hole: false,
                };
                let o = Obj {
                    id: id.0,
                    kind: Kind::Pour,
                    net: p.net,
                    clearance: None,
                    connect: None,
                    comp: None,
                    pin: None,
                    smd: false,
                    rot_deg: 0.0,
                    anchor: None,
                    parts: vec![part],
                };
                let (_, nb) = g.upsert(o);
                self.layouts.insert(
                    id.0,
                    Layout {
                        gen,
                        shapes,
                        hashes,
                    },
                );
                old_bb.into_iter().chain(std::iter::once(nb)).collect()
            }
            _ => {
                let h = fill_hash(&b.board().polygon(id).expect("polygon").fill);
                self.written.insert(id.0, h);
                g.remove(id.0);
                old_bb.into_iter().collect()
            }
        }
    }

    /// Regions (tile rects, or old + new bbox for a full re-pour) whose copper
    /// changed in the last [`PourCache::update`] / [`PourCache::apply`], per
    /// polygon – feed them to [`crate::drc::OnlineDrc::update_region`].
    pub fn dirty(&self) -> &[(PolygonId, Vec<BBox>)] {
        &self.dirty
    }

    /// Tiles re-poured incrementally in the last [`PourCache::update`] /
    /// [`PourCache::apply`], per polygon with at least one (full re-pours and
    /// re-zoning not counted) – a work counter for tests and profiling.
    pub fn retiled(&self) -> &[(PolygonId, usize)] {
        &self.retiled
    }

    /// Polygons whose fill the last [`PourCache::update`] /
    /// [`PourCache::apply`] stored by splicing only the changed tiles into
    /// the model fill and the geometry object (DESIGN.md §6s) – a work
    /// counter for tests and profiling.
    pub fn spliced(&self) -> &[PolygonId] {
        &self.spliced
    }

    /// Journal-driven update (the editor path): drain `b`'s edit journal,
    /// [`sync`] every touched object, re-pour polygons whose outline / net /
    /// layer / settings changed or that were added (fully), drop removed ones,
    /// and re-pour the dirty tiles of the others – all in pour order, so a
    /// changed pour dirties later pours of its layer. The fill writes made here
    /// are drained from the journal again (they are already synced). Returns
    /// the polygons whose fill was rewritten.
    pub fn apply(
        &mut self,
        g: &mut GeomBoard,
        b: &mut tr_model::BoardBuilder,
        rule: &(dyn ClearanceRule + Sync),
    ) -> Applied {
        let changes = b.take_changes();
        let mut changed = Vec::new();
        let mut work = Work::default();
        let mut synced = Vec::new();
        let mut ctx_changes = Vec::new();
        let mut outline_changed = false;
        let mut keepouts_changed = false;
        let journaled: std::collections::HashSet<ObjectId> =
            changed_ids(&changes).into_iter().map(|(i, _)| i).collect();
        for (id, kind) in changed_ids_linked(b.board(), &changes) {
            match kind {
                // a custom pad shape region re-synced for its pad's edit: copper, not a zone input
                ObjKind::Region if !journaled.contains(&id) => {}
                // zone inputs of every pour: polygon / board cut-out regions, keepouts, board cut-outs
                ObjKind::Cutout => work.zones_dirty = true,
                ObjKind::Keepout => {
                    work.zones_dirty = true;
                    keepouts_changed = true;
                }
                ObjKind::Region => {
                    work.zones_dirty = true;
                    let now = is_keepout_prim(b.board(), id);
                    let was = if now {
                        !self.keepouts.insert(id.0)
                    } else {
                        self.keepouts.remove(&id.0)
                    };
                    keepouts_changed |= now || was;
                }
                // keep-out primitives (Keep-Out layer / keep-out flag) are zone inputs too
                ObjKind::Track | ObjKind::Arc | ObjKind::Fill => {
                    let now = is_keepout_prim(b.board(), id);
                    let was = if now {
                        !self.keepouts.insert(id.0)
                    } else {
                        self.keepouts.remove(&id.0)
                    };
                    if now || was {
                        work.zones_dirty = true;
                        keepouts_changed = true;
                    }
                }
                ObjKind::Rule => work.rules_changed = true,
                // board outline (tr-model 0.7): every pour zone, the planes and the board-edge check
                ObjKind::Outline => {
                    work.zones_dirty = true;
                    outline_changed = true;
                    let o = b.board().outline();
                    g.outline = BBox::from(if o.is_empty() {
                        b.board().bbox()
                    } else {
                        o.bbox()
                    });
                    continue;
                }
                ObjKind::Net | ObjKind::NetClass | ObjKind::DiffPair | ObjKind::Component => {
                    ctx_changes.push((id, kind))
                }
                _ => {}
            }
            if kind == ObjKind::Polygon {
                let pid = PolygonId(id.0);
                match b.board().polygon(pid) {
                    None => {
                        self.forget(pid);
                        work.order_changed = true;
                    }
                    Some(p) if self.inputs.get(&id.0) != Some(&PourInputs::of(p)) => {
                        let old = self.inputs.get(&id.0);
                        match old {
                            // outline only: re-pour the tiles whose zone part changed
                            Some(o)
                                if o.layer == p.layer
                                    && o.net == p.net
                                    && o.settings == p.settings =>
                            {
                                work.rezone.insert(id.0);
                            }
                            _ => {
                                work.order_changed = true;
                                work.full.insert(id.0);
                            }
                        }
                    }
                    // handed out but unchanged: nothing to do
                    Some(p)
                        if self.layouts.get(&id.0).map_or(
                            self.written.get(&id.0) == Some(&fill_hash(&p.fill)),
                            |l| l.matches(&p.fill),
                        ) =>
                    {
                        continue
                    }
                    // only the fill was touched: keep the user's fill in the geometry
                    // (it no longer has the stored tile split)
                    Some(_) => {
                        self.layouts.remove(&id.0);
                    }
                }
            }
            let old = g.get(id.0).map(|o| o.placement());
            let bbs = sync_one(g, b.board(), id);
            // a polygon's own fill change reaches later pours through the
            // per-layer changed tiles in `repour`; its whole bbox here would
            // dirty every tile of every pour on the layer
            if !(kind == ObjKind::Polygon
                && (work.full.contains(&id.0) || work.rezone.contains(&id.0)))
            {
                changed.extend(layered(old, g.get(id.0).map(|o| o.placement()), bbs));
            }
            synced.push(id.0);
        }
        // anchors left without their custom shape (region removed / unlinked) get their own connect style back
        if changed_ids(&changes)
            .iter()
            .any(|(_, k)| *k == ObjKind::Region)
        {
            for id in orphaned_anchors(g, b.board()) {
                let old = g.get(id.0).map(|o| o.placement());
                let bbs = sync_one(g, b.board(), id);
                changed.extend(layered(old, g.get(id.0).map(|o| o.placement()), bbs));
                synced.push(id.0);
            }
        }
        if work.zones_dirty {
            work.rezone.extend(self.pours.keys().copied());
        }
        // plane layers: rules, net names (plane net), board cut-outs → rebuild; else per object
        let planes_stale = work.rules_changed
            || ctx_changes
                .iter()
                .any(|(_, k)| matches!(k, ObjKind::Net | ObjKind::NetClass))
            || outline_changed
            || changed_ids(&changes)
                .iter()
                .any(|(_, k)| *k == ObjKind::Cutout);
        let mask = crate::plane::plane_mask(b.board());
        let cached = self
            .planes
            .as_ref()
            .map(|pc| pc.layers.iter().fold(0u64, |m, l| m | 1 << l.layer));
        match cached {
            // stack-up edits are not journaled: a changed set of plane layers rebuilds too
            Some(c) if !planes_stale && c == mask => {
                if mask != 0 {
                    let ids: Vec<ObjectId> = synced.iter().map(|&i| ObjectId(i)).collect();
                    self.planes
                        .as_mut()
                        .expect("plane cache")
                        .update(g, b.board(), &ids);
                }
            }
            None if mask == 0 => {}
            _ => self.rebuild_planes(g, b.board()),
        }
        let rules_changed = work.rules_changed;
        let repoured = self.repour(g, b, rule, &changed, &work);
        b.take_changes();
        Applied {
            synced,
            repoured,
            rules_changed,
            ctx_changes,
            outline_changed,
            keepouts_changed,
        }
    }

    /// After edits (`changed` = the bboxes returned by [`sync`] for the edited
    /// objects): re-pour the dirty tiles of every cached polygon in pour order,
    /// store changed fills in the model and sync them. Tiles re-poured for an
    /// earlier pour count as changed for later pours on the same layer. Returns
    /// the polygons whose fill was rewritten.
    pub fn update(
        &mut self,
        g: &mut GeomBoard,
        b: &mut tr_model::BoardBuilder,
        rule: &(dyn ClearanceRule + Sync),
        changed: &[BBox],
    ) -> Vec<PolygonId> {
        let changed: Vec<(LayerMask, BBox)> =
            changed.iter().map(|b| (LayerMask(u64::MAX), *b)).collect();
        self.repour(g, b, rule, &changed, &Work::default())
    }

    /// `changed`: old and new per-layer placements of the edited objects – a
    /// pour only looks at the ones on its own layer (run 30: a flipped part's
    /// top / bottom copper re-poured inner-layer tiles to identical copper).
    fn repour(
        &mut self,
        g: &mut GeomBoard,
        b: &mut tr_model::BoardBuilder,
        rule: &(dyn ClearanceRule + Sync),
        changed: &[(LayerMask, BBox)],
        work: &Work,
    ) -> Vec<PolygonId> {
        let mut per_layer: std::collections::BTreeMap<LayerId, Vec<BBox>> = Default::default();
        let mut done = Vec::new();
        self.dirty.clear();
        self.retiled.clear();
        self.spliced.clear();
        let mut full = work.full.clone();
        if work.order_changed {
            // pour order relations may have changed: refresh skip lists; a cached
            // pour whose relation to another *cached, pre-existing* pour flipped
            // re-pours fully (new and removed pours only need the list update).
            // This includes a pre-existing pour that is itself re-poured fully:
            // when it moves behind this one, this pour is poured first and never
            // sees its changed tiles (found by tests/online_props.rs)
            for id in pour_order(b.board()) {
                let Some(tp) = self.pours.get_mut(&id.0) else {
                    continue;
                };
                let p = b.board().polygon(id).expect("polygon");
                let new_skip = skip_list(b.board(), p);
                if new_skip != tp.opts.skip {
                    let flipped = tp
                        .opts
                        .skip
                        .iter()
                        .filter(|x| new_skip.binary_search(x).is_err())
                        .chain(
                            new_skip
                                .iter()
                                .filter(|x| tp.opts.skip.binary_search(x).is_err()),
                        )
                        .any(|x| *x != id.0 && self.inputs.contains_key(x));
                    tp.opts.skip = new_skip;
                    if flipped {
                        full.insert(id.0);
                    }
                }
            }
        }
        for id in pour_order(b.board()) {
            // tiles this pour re-zoned: passed on to later pours, not re-poured again here
            let mut own: Vec<BBox> = Vec::new();
            if work.rezone.contains(&id.0) && !full.contains(&id.0) {
                if let Some(tp) = self.pours.get_mut(&id.0) {
                    let p = b.board().polygon(id).expect("polygon");
                    let zone = zone_of(b.board(), p, tp.opts.tol);
                    own = tp.rezone(g, rule, &zone);
                    self.inputs.insert(id.0, PourInputs::of(p));
                }
            }
            if full.contains(&id.0) {
                let bbs = self.pour_store(g, b, id, rule);
                // a full re-pour (new net / settings / layer) owes a verdict to
                // every pad and via in the zone, also where no copper is left
                // (a pad without any spoke lies outside every fill bbox)
                let mut dirty = bbs.clone();
                let ob = b.board().polygon(id).expect("polygon").outline.bbox();
                if !ob.is_empty() {
                    dirty.push(BBox::from(ob));
                }
                self.dirty.push((id, dirty));
                if let Some(l) = copper_index(
                    b.board().polygon(id).expect("polygon").layer,
                    b.board().copper_count(),
                ) {
                    per_layer.entry(l).or_default().extend(bbs);
                }
                done.push(id);
                continue;
            }
            let Some(tp) = self.pours.get_mut(&id.0) else {
                continue;
            };
            let extra = per_layer.entry(tp.layer).or_default();
            let layer = tp.layer;
            let all: Vec<BBox> = changed
                .iter()
                .filter(|(m, _)| m.has(layer))
                .map(|(_, b)| *b)
                .chain(extra.iter().copied())
                .collect();
            let (n, mut rects) = tp.update_tiles_counted(g, rule, &all);
            if n > 0 {
                self.retiled.push((id, n));
            }
            rects.extend(own);
            if rects.is_empty() {
                continue;
            }
            extra.extend(rects.iter().copied());
            self.dirty.push((id, rects));
            match self.form {
                FillForm::Tiles => {
                    self.store_tiled(g, b, id);
                }
                FillForm::Merged => {
                    let fill = self.fill_of(&self.pours[&id.0]);
                    self.store(g, b, id, Some(fill));
                }
            }
            done.push(id);
        }
        done
    }
}
