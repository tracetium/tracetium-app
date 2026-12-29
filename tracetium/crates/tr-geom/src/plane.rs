//! Negative plane layers (`CopperKind::Plane`) as positive copper (DESIGN.md §6c).
//!
//! A plane layer carries copper of its plane net everywhere inside the board
//! outline pulled back by the layer's pull-back distance, except
//! * **anti-pads** around drills of other nets, unnetted / non-plated drills
//!   and same-net drills whose plane connection is `NoConnect`: hole grown by
//!   the `PlaneClearance` rule (default 20 mil, measured from the hole edge);
//! * **relief air gaps** around same-net drills with a `Relief` plane
//!   connection: a ring from hole + expansion to hole + expansion + air gap,
//!   interrupted by `entries` spokes of the conductor width (angle from the
//!   rule, else [`PlaneOpts::relief_angle`]);
//! * **voids** drawn on the plane layer: tracks / arcs (split lines), fills,
//!   copper regions and polygon / board cut-out regions on the layer;
//! * board cut-outs grown by the pull-back.
//!
//! `Direct` same-net drills keep the plane around (and over) their barrel.
//! Pads and vias have no land on a plane layer, only their drill (barrel) –
//! see [`crate::model::from_model`]. Every connected piece of a plane is one
//! geometry object (kind `Pour`, id ≥ [`PLANE_BASE`], see [`is_plane_id`]) in
//! tile form like pour fills (tile pieces abut on tile seams; union = the
//! copper), so split lines show up in connectivity. Pieces are found from the
//! tile pieces' edges on the tile seams (exact, no union of the whole plane).
//! [`PlaneCache::update`] recomputes only the tiles touched by edited objects.
//!
//! All shapes are pre-polygonized cuts subtracted from the region in one
//! overlay per tile: `copper(tile) = (R ∩ tile) − ∪ cuts(tile)`. Cuts are
//! circumscribed polygons (the copper never reaches into the true gap).

use crate::board::{GeomBoard, Kind, Obj, Part};
use crate::boolean::{self, Shapes};
use crate::index::{LayerId, LayerMask, ObjId, Placement, SpatialIndex};
use crate::model::{poly_of, ring_of};
use crate::range::{bounded_gap, bounded_width, edge_distance, grown_ring};
use crate::shape::*;
use std::collections::HashMap;
use tr_model::rules::{resolve, ObjCtx};
use tr_model::{Board, ConnectStyle, CopperKind, Layer, NetId, ObjectId, RegionKind, RuleKind};

/// First id of the computed plane piece objects (`PLANE_BASE + (layer << 32)
/// + n`). Model ids never get there.
pub const PLANE_BASE: ObjId = 1 << 62;

/// `id` is a plane piece object (no model object behind it; layer =
/// `(id − PLANE_BASE) >> 32`).
pub fn is_plane_id(id: ObjId) -> bool {
    id >= PLANE_BASE
}

/// Bit mask of the plane copper layers of a board. Only inner layers count
/// (the reference tool has internal planes only; an outer layer marked as a
/// plane stays a signal layer, so SMD lands there are never lost).
pub fn plane_mask(b: &Board) -> u64 {
    let st = b.stackup();
    let n = b.copper_count();
    (1..n.saturating_sub(1))
        .filter(|&l| st.copper_kind(l) == Some(CopperKind::Plane))
        .fold(0, |m, l| m | 1 << l)
}

/// RefEDA's default plane clearance (20 mil from the hole edge).
pub const DEFAULT_PLANE_CLEARANCE: Coord = 20 * tr_model::units::UNITS_PER_MIL;

#[derive(Clone)]
pub struct PlaneOpts {
    /// Chord tolerance of the polygonized cuts.
    pub tol: Coord,
    /// Spoke angle (degrees) when the plane-connect rule stores none; default
    /// [`crate::model::PLANE_RELIEF_ANGLE`] = 45 = spokes at 45/135/225/315°.
    pub relief_angle: f64,
    /// Meaning of a relief with zero conductor width (probe L3); default
    /// [`crate::model::PLANE_ZERO_WIDTH_RELIEF`].
    pub zero_width: crate::pour::ZeroWidthRelief,
    /// Whether the board-edge rule pulls plane copper back (probe L1);
    /// default [`crate::model::PLANE_EDGE_RULE`], see [`plane_edge_distance_rule`].
    pub edge_rule: bool,
    /// Tile edge for incremental updates.
    pub tile: Coord,
    /// Copper text glyphs (run 14): a text drawn on a plane layer is a void of
    /// its glyph area (negative image). `None` = texts do not cut planes.
    /// `from_model_with_text` / `PourCache` fill it from the board's provider.
    pub text: Option<std::sync::Arc<dyn crate::model::TextGeometry>>,
}

impl std::fmt::Debug for PlaneOpts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlaneOpts")
            .field("tol", &self.tol)
            .field("relief_angle", &self.relief_angle)
            .field("zero_width", &self.zero_width)
            .field("edge_rule", &self.edge_rule)
            .field("tile", &self.tile)
            .field("text", &self.text.is_some())
            .finish()
    }
}

impl Default for PlaneOpts {
    fn default() -> Self {
        PlaneOpts {
            tol: UM,
            relief_angle: crate::model::PLANE_RELIEF_ANGLE,
            zero_width: crate::model::PLANE_ZERO_WIDTH_RELIEF,
            edge_rule: crate::model::PLANE_EDGE_RULE,
            tile: 10 * MM,
            text: None,
        }
    }
}

/// `PlaneClearance` rule gap for an object of `net` on plane `layer`.
pub fn plane_clearance(b: &Board, net: Option<NetId>, layer: LayerId) -> Coord {
    let name = b.net_name(net);
    let classes: Vec<&str> = net
        .map(|x| b.classes_of(x).map(|c| c.name.as_str()).collect())
        .unwrap_or_default();
    let ctx = ObjCtx {
        net: name,
        classes: &classes,
        layer: Some(Layer::Copper(layer)),
        component: None,
        diff_pair: None,
    };
    match resolve(
        b.rules().iter(),
        |k| matches!(k, RuleKind::PlaneClearance { .. }),
        &ctx,
        None,
    )
    .0
    .map(|r| &r.kind)
    {
        Some(RuleKind::PlaneClearance { gap }) => *gap,
        _ => DEFAULT_PLANE_CLEARANCE,
    }
}

/// Air-gap ring with spokes around a hole: `inner` = hole + expansion,
/// `outer` = inner + air gap; spokes of width `cw` at `angle + k·360/entries`.
pub fn relief_cut(
    hole: &Shape,
    expansion: Coord,
    air_gap: Coord,
    cw: Coord,
    entries: u8,
    angle: f64,
    tol: Coord,
) -> Shapes {
    let outer = boolean::inflated(hole, expansion + air_gap, tol, true);
    let inner = boolean::inflated(hole, expansion, tol, false);
    let ring = boolean::difference(&outer, &inner);
    if entries == 0 || cw <= 0 {
        return ring;
    }
    let bb = hole.bbox();
    let c = Pt::new((bb.min.x + bb.max.x) / 2, (bb.min.y + bb.max.y) / 2);
    let reach = ((bb.max.x - bb.min.x).max(bb.max.y - bb.min.y) as f64 * 0.75) as Coord
        + expansion
        + air_gap
        + 10 * UM;
    let mut spokes: Shapes = Vec::new();
    for k in 0..entries {
        let a = angle + k as f64 * 360.0 / entries as f64;
        let (sn, cs) = a.to_radians().sin_cos();
        let mid = Pt::new(
            c.x + (reach as f64 / 2.0 * cs).round() as Coord,
            c.y + (reach as f64 / 2.0 * sn).round() as Coord,
        );
        let r = Shape::Rect {
            c: mid,
            hx: reach / 2,
            hy: cw / 2,
            rot_deg: a,
            corner: Corner::Sharp,
        };
        spokes.extend(boolean::grown_polys(&r, tol, false));
    }
    boolean::difference(&ring, &spokes)
}

/// Drill of a pad / via on `layer`: (hole shape, plated).
fn drill_on(b: &Board, id: ObjectId, layer: LayerId) -> Option<(Shape, bool)> {
    use tr_model::ObjKind;
    match b.kind_of(id)? {
        ObjKind::Pad => {
            let p = b.pad(tr_model::PadId(id.0))?;
            let h = p.hole.as_ref().filter(|h| h.diameter > 0)?;
            let c = (p.position + h.offset).rotated(p.position, p.rotation);
            Some((
                crate::holes::hole_shape(&h.kind, c, h.diameter, p.rotation),
                h.plated,
            ))
        }
        ObjKind::Via => {
            let v = b.via(tr_model::ViaId(id.0))?;
            (v.hole > 0 && v.spans(layer)).then_some((
                Shape::Circle {
                    c: v.position,
                    r: v.hole / 2,
                },
                true,
            ))
        }
        _ => None,
    }
}

/// The cut a model object makes in the plane on `layer` (plane net `net`),
/// `None` if it makes none.
pub fn cut_of(
    b: &Board,
    id: ObjectId,
    layer: LayerId,
    net: Option<NetId>,
    opts: &PlaneOpts,
) -> Option<Shapes> {
    cut_info(b, id, layer, net, opts).map(|c| c.0)
}

/// A relief connection of a same-net drill to a plane (for the spoke check).
#[derive(Clone, Debug, PartialEq)]
pub struct Relief {
    pub hole: Shape,
    pub expansion: Coord,
    pub air_gap: Coord,
    pub conductor_width: Coord,
    pub entries: u8,
    pub angle: f64,
}

/// Spoke check of one plane relief: spokes asked for vs spokes that connect
/// the island around the drill to the plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaneRelief {
    pub id: ObjId,
    pub layer: LayerId,
    pub expected: u8,
    pub connected: u8,
}

impl PlaneRelief {
    pub fn starved(&self) -> bool {
        self.connected < self.expected
    }
}

/// `c` with its lengths as [`bounded_gap`] and, for the conductor, [`bounded_width`] allow them.
fn bounded(mut c: tr_model::PlaneConnection) -> tr_model::PlaneConnection {
    c.expansion = bounded_gap(c.expansion);
    if let ConnectStyle::Relief {
        conductor_width,
        air_gap,
        ..
    } = &mut c.style
    {
        *conductor_width = bounded_width(*conductor_width);
        *air_gap = bounded_gap(*air_gap);
    }
    c
}

/// [`cut_of`] plus the relief it makes (same-net `Relief` drills).
pub fn cut_info(
    b: &Board,
    id: ObjectId,
    layer: LayerId,
    net: Option<NetId>,
    opts: &PlaneOpts,
) -> Option<(Shapes, Option<Relief>)> {
    use tr_model::ObjKind;
    let tol = opts.tol;
    let on = |l: Layer| l == Layer::Copper(layer);
    if b.kind_of(id)? == ObjKind::Text {
        // a text on a negative plane is a void of its glyph area
        let tg = opts.text.as_deref()?;
        let t = b.texts().get(tr_model::TextId(id.0))?;
        if !on(t.layer) || t.hidden {
            return None;
        }
        return crate::model::text_shapes(b, t, tg, tol)
            .filter(|s| !s.is_empty())
            .map(|s| (s, None));
    }
    let s = match b.kind_of(id)? {
        ObjKind::Pad | ObjKind::Via => {
            let (hole, plated) = drill_on(b, id, layer)?;
            let (onet, conn) = match b.kind_of(id)? {
                ObjKind::Pad => {
                    let p = b.pad(tr_model::PadId(id.0))?;
                    (p.net, b.plane_connection_pad(p))
                }
                _ => {
                    let v = b.via(tr_model::ViaId(id.0))?;
                    (v.net, b.plane_connection_via(v))
                }
            };
            let conn = bounded(conn);
            let connected = plated && onet.is_some() && onet == net;
            match (connected, conn.style) {
                (true, ConnectStyle::Direct) => return None,
                (
                    true,
                    ConnectStyle::Relief {
                        conductor_width,
                        entries,
                        ..
                    },
                ) if conductor_width <= 0
                    && entries > 0
                    && opts.zero_width == crate::pour::ZeroWidthRelief::Direct =>
                {
                    return None
                }
                (
                    true,
                    ConnectStyle::Relief {
                        conductor_width,
                        entries,
                        air_gap,
                    },
                ) => {
                    let angle = conn.relief_angle.unwrap_or(opts.relief_angle);
                    let cut = relief_cut(
                        &hole,
                        conn.expansion,
                        air_gap,
                        conductor_width,
                        entries,
                        angle,
                        tol,
                    );
                    let r = Relief {
                        hole,
                        expansion: conn.expansion,
                        air_gap,
                        conductor_width,
                        entries,
                        angle,
                    };
                    return Some((cut, Some(r)));
                }
                _ => {
                    return Some((
                        boolean::inflated(
                            &hole,
                            bounded_gap(plane_clearance(b, onet, layer)),
                            tol,
                            true,
                        ),
                        None,
                    ))
                }
            }
        }
        ObjKind::Track => {
            let t = b.track(tr_model::TrackId(id.0))?;
            if !on(t.layer) {
                return None;
            }
            Shape::Capsule {
                a: t.start,
                b: t.end,
                hw: t.width / 2,
            }
        }
        ObjKind::Arc => {
            let a = b.arc(tr_model::ArcId(id.0))?;
            if !on(a.layer) {
                return None;
            }
            let mut sweep = tr_model::units::norm_deg(a.end_angle - a.start_angle);
            if sweep == 0.0 {
                sweep = 360.0;
            }
            Shape::Arc {
                c: a.center,
                radius: a.radius,
                start_deg: a.start_angle,
                sweep_deg: sweep,
                hw: a.width / 2,
            }
        }
        ObjKind::Fill => {
            let f = b.fill(tr_model::FillId(id.0))?;
            if !on(f.layer) {
                return None;
            }
            let r = tr_model::Rect::new(f.corner1, f.corner2);
            Shape::Rect {
                c: r.center(),
                hx: (r.max.x - r.min.x) / 2,
                hy: (r.max.y - r.min.y) / 2,
                rot_deg: f.rotation,
                corner: Corner::Sharp,
            }
        }
        ObjKind::Region => {
            let r = b.region(tr_model::RegionId(id.0))?;
            let voids = matches!(
                r.kind,
                RegionKind::Copper | RegionKind::PolygonCutout | RegionKind::BoardCutout
            );
            if !on(r.layer) || !voids || (r.kind == RegionKind::Copper && r.flags.keepout) {
                return None;
            }
            Shape::Polygon(poly_of(&r.shape, tol))
        }
        _ => return None,
    };
    Some((boolean::to_polys(&s, tol, true), None))
}

/// Model objects that may cut a plane (pads, vias, primitives, regions).
fn cutter_ids(b: &Board, opts: &PlaneOpts) -> Vec<ObjectId> {
    let mut v: Vec<ObjectId> = Vec::new();
    v.extend(b.pads().iter().map(|p| ObjectId::from(p.id)));
    v.extend(b.vias().iter().map(|p| ObjectId::from(p.id)));
    v.extend(b.tracks().iter().map(|p| ObjectId::from(p.id)));
    v.extend(b.arcs().iter().map(|p| ObjectId::from(p.id)));
    v.extend(b.fills().iter().map(|p| ObjectId::from(p.id)));
    v.extend(b.regions().iter().map(|p| ObjectId::from(p.id)));
    if opts.text.is_some() {
        v.extend(b.texts().iter().map(|t| ObjectId::from(t.id)));
    }
    v
}

/// The plane net of copper layer `layer` (stack-up `plane_net`), if any.
pub fn plane_net_of(b: &Board, layer: LayerId) -> Option<NetId> {
    match b.stackup().copper(layer) {
        Some(tr_model::StackEntry::Copper {
            plane_net: Some(n), ..
        }) => b.net_by_name(n).map(|x| x.id),
        _ => None,
    }
}

/// Distance the plane copper keeps from the board contours: the stack-up
/// pull-back (reference behaviour), raised where the plane net's
/// `BoardOutlineClearance` rule needs more – rule + [`boolean::offset_extra`]
/// (grid / offset slack and chord tolerance `tol`: the contours are flattened
/// with chords up to `tol` inside true arcs) – so the board-edge DRC never
/// reports plane copper (run 14 decision, DESIGN.md §6c). Without a rule and
/// with zero pull-back the plane still keeps that slack off the edge.
///
/// Rule queries see plane copper as kind "Polygon" (plane pieces are
/// `Kind::Pour` objects, which the board-edge DRC resolves as "Polygon" too –
/// run 15; whether RefEDA's `IsPoly` matches plane copper is UNVERIFIED).
pub fn plane_edge_distance(b: &Board, layer: LayerId, tol: Coord) -> Coord {
    plane_edge_distance_rule(b, layer, tol, crate::model::PLANE_EDGE_RULE)
}

/// [`plane_edge_distance`] with the probe-L1 choice given: `rule = false`
/// ignores the `BoardOutlineClearance` rule (bare pull-back plus the slack),
/// see [`crate::model::PLANE_EDGE_RULE`].
pub fn plane_edge_distance_rule(b: &Board, layer: LayerId, tol: Coord, rule: bool) -> Coord {
    let pull = edge_distance(b.stackup().plane_pullback(layer));
    let gap = if rule {
        edge_distance(crate::model::edge_clearance_for(
            b,
            plane_net_of(b, layer),
            Layer::Copper(layer),
            Some("Polygon"),
        ))
    } else {
        0
    };
    pull.max(gap + boolean::offset_extra(gap, tol))
}

/// Copper region of a plane before cuts: outline − edge distance, minus board
/// cut-outs grown by the edge distance (board bbox when there is no outline);
/// see [`plane_edge_distance`].
pub fn plane_region(b: &Board, layer: LayerId, tol: Coord) -> Shapes {
    plane_region_slits(b, layer, tol, crate::model::OUTLINE_SLITS)
}

/// [`plane_region`] with the probe-L1 edge-rule choice given (`edge_rule`,
/// see [`crate::model::PLANE_EDGE_RULE`]).
pub fn plane_region_edge(b: &Board, layer: LayerId, tol: Coord, edge_rule: bool) -> Shapes {
    plane_region_with(b, layer, tol, crate::model::OUTLINE_SLITS, edge_rule)
}

/// [`plane_region`] with the outline-slit choice given (`slits`, see
/// [`crate::model::OUTLINE_SLITS`]); for the probe-P3 tests of both answers.
pub fn plane_region_slits(b: &Board, layer: LayerId, tol: Coord, slits: bool) -> Shapes {
    plane_region_with(b, layer, tol, slits, crate::model::PLANE_EDGE_RULE)
}

fn plane_region_with(
    b: &Board,
    layer: LayerId,
    tol: Coord,
    slits: bool,
    edge_rule: bool,
) -> Shapes {
    let d = plane_edge_distance_rule(b, layer, tol, edge_rule);
    let poly = |c: &tr_model::Contour| {
        boolean::to_polys(
            &Shape::Polygon(Poly {
                outer: ring_of(c, tol),
                holes: vec![],
            }),
            tol,
            false,
        )
    };
    // flattened arcs are chords up to `tol` off the true contour, which the
    // board-edge check measures (run 24: a 10 µm cut-out circle left the
    // plane 0.26 µm short of the rule; zone_of does the same)
    let arc_extra = |c: &tr_model::Contour| if c.has_arcs() { tol } else { 0 };
    let mut z = if b.outline().is_empty() {
        let r = b.bbox();
        crate::pour::rect_shapes(BBox::from(r))
    } else {
        boolean::offset(
            &poly(b.outline()),
            -(d + arc_extra(b.outline())),
            boolean::Join::Round(tol),
        )
    };
    let mut cuts: Vec<Shapes> = b
        .board_cutouts()
        .map(|(_, c)| boolean::offset(&poly(c), d + arc_extra(c), boolean::Join::Round(tol)))
        .collect();
    // zero-area contour parts (outline slits / spikes, flat cut-outs) are
    // lost by the overlay but measured by the board-edge check (run 24)
    if slits && !b.outline().is_empty() {
        cuts.extend(boolean::lost_contour_edges(
            &ring_of(b.outline(), tol),
            true,
            d,
            tol,
        ));
    }
    for (_, c) in b.board_cutouts() {
        cuts.extend(boolean::lost_contour_edges(&ring_of(c, tol), false, d, tol));
    }
    if !cuts.is_empty() {
        z = boolean::difference(&z, &boolean::union_all(cuts.iter()));
    }
    z
}

/// A copper piece edge on a tile border: (axis 0 = vertical line x / 1 =
/// horizontal line y, line coordinate, lo, hi) in grid units, piece index.
type Seam = ((u8, i32), i32, i32, u32);

/// Copper of one tile and its pieces' edges on the tile border.
struct Tile {
    shapes: Shapes,
    seams: Vec<Seam>,
}

type PieceKey = ((i32, i32), u32);

/// One plane layer: region, cuts (indexed), the tiles of its copper and the
/// connected pieces (one geometry object each).
pub struct PlaneLayer {
    pub layer: LayerId,
    pub net: Option<NetId>,
    region: Shapes,
    origin: Pt,
    cuts: HashMap<ObjId, (BBox, Shapes)>,
    reliefs: HashMap<ObjId, Relief>,
    cut_index: SpatialIndex,
    tiles: HashMap<(i32, i32), Tile>,
    /// Connected pieces: object id, member tile pieces (sorted).
    groups: Vec<(ObjId, Vec<PieceKey>)>,
    next_id: u64,
}

impl PlaneLayer {
    fn tile_range(&self, bb: BBox, t: Coord) -> impl Iterator<Item = (i32, i32)> {
        let f = |v: Coord, o: Coord| (v - o).div_euclid(t) as i32;
        let (i0, i1) = (f(bb.min.x, self.origin.x), f(bb.max.x, self.origin.x));
        let (j0, j1) = (f(bb.min.y, self.origin.y), f(bb.max.y, self.origin.y));
        (i0..=i1).flat_map(move |i| (j0..=j1).map(move |j| (i, j)))
    }

    fn tile_box(&self, k: (i32, i32), t: Coord) -> BBox {
        let x0 = self.origin.x + k.0 as Coord * t;
        let y0 = self.origin.y + k.1 as Coord * t;
        BBox {
            min: Pt::new(x0, y0),
            max: Pt::new(x0 + t, y0 + t),
        }
    }

    fn compute_tile(&self, k: (i32, i32), t: Coord) -> Tile {
        let tb = self.tile_box(k, t);
        let base = boolean::intersection(&self.region, &crate::pour::rect_shapes(tb));
        let shapes = if base.is_empty() {
            base
        } else {
            let mut cuts: Shapes = Vec::new();
            for id in self.cut_index.query_box(0, tb) {
                cuts.extend(self.cuts[&id].1.iter().cloned());
            }
            if cuts.is_empty() {
                base
            } else {
                // regions meeting only in a vertex are separate pieces
                boolean::split_pinched(boolean::difference(&base, &cuts))
            }
        };
        let (gx0, gy0) = (
            boolean::to_grid(tb.min.x) as i32,
            boolean::to_grid(tb.min.y) as i32,
        );
        let (gx1, gy1) = (
            boolean::to_grid(tb.max.x) as i32,
            boolean::to_grid(tb.max.y) as i32,
        );
        let mut seams = Vec::new();
        for (pi, sh) in shapes.iter().enumerate() {
            for ring in sh {
                for (i, a) in ring.iter().enumerate() {
                    let b = ring[(i + 1) % ring.len()];
                    // within SNAP of the tile line: the overlay may snap a
                    // vertex next to it by a grid unit (see tiled.rs)
                    const SNAP: i32 = 2;
                    for x in [gx0, gx1] {
                        if (a.x - x).abs() <= SNAP && (b.x - x).abs() <= SNAP && a.y != b.y {
                            seams.push(((0, x), a.y.min(b.y), a.y.max(b.y), pi as u32));
                        }
                    }
                    for y in [gy0, gy1] {
                        if (a.y - y).abs() <= SNAP && (b.y - y).abs() <= SNAP && a.x != b.x {
                            seams.push(((1, y), a.x.min(b.x), a.x.max(b.x), pi as u32));
                        }
                    }
                }
            }
        }
        Tile { shapes, seams }
    }

    /// The plane copper in tile form (pieces abut on tile seams).
    pub fn copper(&self) -> Shapes {
        let mut keys: Vec<_> = self.tiles.keys().copied().collect();
        keys.sort_unstable();
        keys.iter()
            .flat_map(|k| self.tiles[k].shapes.iter().cloned())
            .collect()
    }

    /// The plane copper as seamless shapes (tile pieces unioned): one shape
    /// per connected piece, for outputs and renderers.
    pub fn merged(&self) -> Shapes {
        boolean::union_all(std::iter::once(&self.copper()))
    }

    /// Geometry object ids of the connected plane pieces.
    pub fn ids(&self) -> impl Iterator<Item = ObjId> + '_ {
        self.groups.iter().map(|g| g.0)
    }

    /// Number of connected plane pieces (islands included).
    pub fn pieces(&self) -> usize {
        self.groups.len()
    }

    fn group_obj(&self, id: ObjId, members: &[PieceKey]) -> Obj {
        let mut rings: Vec<Vec<Pt>> = Vec::new();
        for (k, pi) in members {
            let sh = &self.tiles[k].shapes[*pi as usize];
            rings.extend(
                sh.iter()
                    .map(|r| r.iter().map(|p| boolean::pt(*p)).collect::<Vec<_>>()),
            );
        }
        let outer = rings.remove(0);
        Obj {
            id,
            kind: Kind::Pour,
            net: self.net,
            clearance: None,
            connect: None,
            connect_detail: Default::default(),
            conductor_points: Vec::new(),
            layer_connects: Default::default(),
            comp: None,
            pin: None,
            smd: false,
            rot_deg: 0.0,
            anchor: None,
            parts: vec![Part::new(
                LayerMask::single(self.layer),
                Shape::Polygon(Poly {
                    outer,
                    holes: rings,
                }),
            )],
        }
    }

    /// Connected pieces from the tile pieces: pieces of neighbouring tiles
    /// sharing a seam stretch of positive length are one piece (exact – the
    /// seam vertices are grid points of the tile rectangle).
    fn components(&self) -> Vec<Vec<PieceKey>> {
        let mut keys: Vec<PieceKey> = Vec::new();
        let mut seams: Vec<((u8, i32), i32, i32, usize)> = Vec::new();
        let mut tk: Vec<_> = self.tiles.keys().copied().collect();
        tk.sort_unstable();
        for k in tk {
            let t = &self.tiles[&k];
            let base = keys.len();
            keys.extend((0..t.shapes.len() as u32).map(|i| (k, i)));
            seams.extend(
                t.seams
                    .iter()
                    .map(|&(l, lo, hi, pi)| (l, lo, hi, base + pi as usize)),
            );
        }
        let mut parent: Vec<usize> = (0..keys.len()).collect();
        fn find(p: &mut [usize], mut x: usize) -> usize {
            while p[x] != x {
                p[x] = p[p[x]];
                x = p[x];
            }
            x
        }
        seams.sort_unstable();
        let mut active: Vec<(i32, usize)> = Vec::new();
        let mut line = None;
        for (l, lo, hi, piece) in seams {
            if line != Some(l) {
                active.clear();
                line = Some(l);
            }
            active.retain(|&(h, _)| h > lo);
            for &(_, other) in &active {
                let (a, b) = (find(&mut parent, piece), find(&mut parent, other));
                if a != b {
                    parent[a.max(b)] = a.min(b);
                }
            }
            active.push((hi, piece));
        }
        let mut by_root: std::collections::BTreeMap<usize, Vec<PieceKey>> = Default::default();
        for (i, k) in keys.iter().enumerate() {
            let r = find(&mut parent, i);
            by_root.entry(r).or_default().push(*k);
        }
        by_root.into_values().collect()
    }

    /// Recompute the pieces after the tiles `dirty` changed; returns the
    /// objects to (re)insert, the ids to remove and what changed (see
    /// [`PlaneChanges`]). Unchanged pieces keep their object; a changed piece
    /// keeps the id of the old piece holding its first member where possible.
    fn regroup(
        &mut self,
        dirty: &std::collections::HashSet<(i32, i32)>,
        old_tiles: &HashMap<(i32, i32), Shapes>,
        ch: &mut PlaneChanges,
    ) -> (Vec<Obj>, Vec<ObjId>) {
        let comps = self.components();
        let old: HashMap<PieceKey, ObjId> = self
            .groups
            .iter()
            .flat_map(|(id, m)| m.iter().map(move |k| (*k, *id)))
            .collect();
        let old_members: HashMap<ObjId, &Vec<PieceKey>> =
            self.groups.iter().map(|(id, m)| (*id, m)).collect();
        let clean = |m: &[PieceKey]| {
            m.iter()
                .filter(|(k, _)| !dirty.contains(k))
                .copied()
                .collect::<Vec<_>>()
        };
        let mut used = std::collections::HashSet::new();
        let mut groups = Vec::new();
        let mut ups = Vec::new();
        for m in comps {
            let cand = old.get(&m[0]).copied().filter(|id| !used.contains(id));
            let id = match cand {
                Some(id) => {
                    let om = old_members[&id];
                    if om == &m && !m.iter().any(|(k, _)| dirty.contains(k)) {
                        // untouched piece
                    } else if clean(om) == clean(&m) {
                        // the piece's own copper diff (run 19): its members in
                        // the recomputed tiles, old vs new – also right when a
                        // member's piece index in its tile changed or a part
                        // left the piece far from the edit
                        let o: Shapes = om
                            .iter()
                            .filter(|(k, _)| dirty.contains(k))
                            .filter_map(|(k, i)| {
                                old_tiles.get(k).and_then(|s| s.get(*i as usize)).cloned()
                            })
                            .collect();
                        let n: Shapes = m
                            .iter()
                            .filter(|(k, _)| dirty.contains(k))
                            .filter_map(|(k, i)| {
                                self.tiles
                                    .get(k)
                                    .and_then(|t| t.shapes.get(*i as usize))
                                    .cloned()
                            })
                            .collect();
                        let mut bx = Vec::new();
                        edge_diff_boxes(&o, &n, &mut bx);
                        ch.regions.push((id, bx));
                        ups.push(self.group_obj(id, &m));
                    } else {
                        ch.replaced.push(id);
                        ups.push(self.group_obj(id, &m));
                    }
                    id
                }
                None => {
                    self.next_id += 1;
                    let id = PLANE_BASE + ((self.layer as u64) << 32) + self.next_id;
                    ch.replaced.push(id);
                    ups.push(self.group_obj(id, &m));
                    id
                }
            };
            used.insert(id);
            groups.push((id, m));
        }
        let removed: Vec<ObjId> = self
            .groups
            .iter()
            .map(|g| g.0)
            .filter(|id| !used.contains(id))
            .collect();
        ch.replaced.extend(removed.iter().copied());
        self.groups = groups;
        (ups, removed)
    }

    fn set_cut(&mut self, id: ObjId, cut: Option<(Shapes, Option<Relief>)>, dirty: &mut Vec<BBox>) {
        self.reliefs.remove(&id);
        let cut = cut.map(|(c, r)| {
            if let Some(r) = r {
                self.reliefs.insert(id, r);
            }
            c
        });
        if let Some((bb, _)) = self.cuts.remove(&id) {
            self.cut_index.remove(id);
            dirty.push(bb);
        }
        if let Some(c) = cut.filter(|c| !c.is_empty()) {
            let bb = boolean::shape_bboxes(&c)
                .into_iter()
                .reduce(|a, b| a.union(b))
                .expect("non-empty cut");
            self.cut_index
                .update(id, Placement(vec![(LayerMask::single(0), bb)]));
            self.cuts.insert(id, (bb, c));
            dirty.push(bb);
        }
    }

    /// Spoke check of the reliefs on this layer, sorted by id; `only` =
    /// (boxes where the copper changed, edited ids sorted) restricts it to
    /// the reliefs whose result can have changed. A spoke connects when, in
    /// its channel (spoke rectangle widened by the tolerance, cut to the hole
    /// grown by expansion + gap + conductor width), one copper piece reaches
    /// from the island (≤ expansion from the hole) past the air gap.
    pub fn relief_report(&self, t: Coord, only: Option<(&[BBox], &[ObjId])>) -> Vec<PlaneRelief> {
        self.relief_report_impl(t, only, true)
    }

    /// [`Self::relief_report`] with every entry decided by the channel
    /// overlay (no empty-channel reject, no box clip) – the reference the
    /// shortcuts are tested against (`tests/plane_props.rs`).
    #[doc(hidden)]
    pub fn relief_report_overlay_only(
        &self,
        t: Coord,
        only: Option<(&[BBox], &[ObjId])>,
    ) -> Vec<PlaneRelief> {
        self.relief_report_impl(t, only, false)
    }

    fn relief_report_impl(
        &self,
        t: Coord,
        only: Option<(&[BBox], &[ObjId])>,
        fast: bool,
    ) -> Vec<PlaneRelief> {
        use crate::dist::distance;
        let mut ids: Vec<ObjId> = self.reliefs.keys().copied().collect();
        ids.sort_unstable();
        let mut out = Vec::new();
        for id in ids {
            let r = &self.reliefs[&id];
            let tol = UM;
            let delta = 2 * tol + 10 * UM;
            let reach_d = r.expansion + r.air_gap + r.conductor_width.max(delta);
            let hb = r.hole.bbox();
            let rb = hb.inflate(reach_d + tol);
            if let Some((boxes, changed)) = only {
                if changed.binary_search(&id).is_err() && !boxes.iter().any(|b| b.intersects(&rb)) {
                    continue;
                }
            }
            let mut near: Shapes = Vec::new();
            for k in self.tile_range(rb, t) {
                if let Some(tile) = self.tiles.get(&k) {
                    // only the anti-pads near the relief matter (run 19)
                    let kept = tile
                        .shapes
                        .iter()
                        .filter_map(|sh| boolean::rings_near(sh, &rb));
                    if fast {
                        // clipped to a box around the region: the overlay cost
                        // follows the vertex count (see the pour thermal report)
                        let cb = rb.inflate(10 * UM);
                        near.extend(kept.filter_map(|sh| boolean::clip_shape_to_box(&sh, &cb)));
                    } else {
                        near.extend(kept);
                    }
                }
            }
            let region = boolean::inflated(&r.hole, reach_d, tol, false);
            // tile shapes abut on the seams: one overlay (non-zero fill = union)
            let copper = if near.is_empty() {
                near
            } else {
                boolean::intersection(&near, &region)
            };
            let c = Pt::new((hb.min.x + hb.max.x) / 2, (hb.min.y + hb.max.y) / 2);
            let len = ((hb.max.x - hb.min.x).max(hb.max.y - hb.min.y) + 2 * reach_d) as f64;
            let hw = (r.conductor_width / 2 + tol) as f64;
            let mut connected = 0u8;
            let rings: Vec<Vec<Pt>> = if fast {
                copper
                    .iter()
                    .flatten()
                    .map(|r| r.iter().map(|p| boolean::pt(*p)).collect())
                    .collect()
            } else {
                Vec::new()
            };
            for k in 0..r.entries {
                let a = (r.angle + 360.0 * k as f64 / r.entries.max(1) as f64).to_radians();
                let (ux, uy) = (a.cos(), a.sin());
                let qp = |s: f64, w: f64| {
                    Pt::new(
                        c.x + (s * ux - w * uy).round() as Coord,
                        c.y + (s * uy + w * ux).round() as Coord,
                    )
                };
                if fast {
                    // no copper in the (2-grid-unit grown) channel: empty overlay
                    let g2 = (2 * boolean::GRID) as f64;
                    if rings.is_empty()
                        || crate::tiled::channel_misses(
                            &[
                                qp(-g2, -hw - g2),
                                qp(len + g2, -hw - g2),
                                qp(len + g2, hw + g2),
                                qp(-g2, hw + g2),
                            ],
                            &rings,
                        )
                    {
                        continue;
                    }
                }
                let channel = [qp(0.0, -hw), qp(len, -hw), qp(len, hw), qp(0.0, hw)];
                let channel: Shapes = vec![vec![grown_ring(channel.to_vec())]];
                let pieces = boolean::intersection(&copper, &channel);
                let ok = pieces.iter().any(|sh| {
                    let d: Vec<f64> = sh
                        .iter()
                        .flatten()
                        .map(|p| {
                            distance(
                                &r.hole,
                                &Shape::Circle {
                                    c: boolean::pt(*p),
                                    r: 0,
                                },
                            )
                        })
                        .collect();
                    let near_in = d.iter().any(|x| *x <= r.expansion as f64);
                    let far = d
                        .iter()
                        .any(|x| *x >= (r.expansion + r.air_gap + delta / 2) as f64);
                    near_in && far
                });
                if ok {
                    connected += 1;
                }
            }
            out.push(PlaneRelief {
                id,
                layer: self.layer,
                expected: r.entries,
                connected,
            });
        }
        out
    }

    fn apply(g: &mut GeomBoard, ups: Vec<Obj>, removed: Vec<ObjId>) {
        for id in removed {
            g.remove(id);
        }
        for o in ups {
            g.upsert(o);
        }
    }
}

/// What the last [`PlaneCache::update`] changed in the geometry board.
#[derive(Clone, Debug, Default)]
pub struct PlaneChanges {
    /// Pieces that kept their id and changed only inside these boxes (feed
    /// to `OnlineDrc::update_region` / `OnlineConn::update_with_regions`).
    /// Since run 19 the boxes are the layer's [`PlaneChanges::copper`] boxes
    /// (empty when the piece's copper did not change at all).
    pub regions: Vec<(ObjId, Vec<BBox>)>,
    /// Pieces added, removed, split or merged: treat like edited objects.
    pub replaced: Vec<ObjId>,
    /// Recomputed tile boxes per plane layer (`None` = everything, after
    /// [`PlaneCache::install`]).
    pub boxes: Option<Vec<(LayerId, Vec<BBox>)>>,
    /// Where the copper of a layer actually changed (run 18): bboxes of the
    /// tile ring edges that are not in both the old and the new tile shapes,
    /// one box per ring – the copper XOR is bounded by those edges, so it
    /// lies inside them. Much smaller than `boxes` (a moved via changes
    /// two anti-pads, not whole tiles). Empty when `boxes` is `None`.
    pub copper: Vec<(LayerId, Vec<BBox>)>,
}

/// Bboxes of the edges of `old` and `new` that only one of them has
/// (undirected, exact grid points), one per ring, grown by 2 grid units,
/// then overlapping boxes merged into their union box until none overlap.
/// The regions where `old` and `new` differ are bounded by such edges; a
/// region's boundary is a closed chain of them (consecutive edges share an
/// end point, so their grown boxes overlap), hence each region lies inside
/// one merged box – also a region whose boundary mixes edges of several
/// rings (per-ring boxes alone could leave its interior uncovered).
pub fn edge_diff_boxes(old: &Shapes, new: &Shapes, out: &mut Vec<BBox>) {
    let mut raw = Vec::new();
    edge_diff_ring_boxes(old, new, &mut raw);
    out.extend(merge_overlapping(raw));
}

/// Merge boxes that overlap (transitively) into their union boxes; result
/// sorted by (min.x, min.y) for determinism.
pub fn merge_overlapping(mut v: Vec<BBox>) -> Vec<BBox> {
    loop {
        let mut merged = false;
        let mut out: Vec<BBox> = Vec::with_capacity(v.len());
        for b in v {
            let mut b = b;
            let mut i = 0;
            while i < out.len() {
                if out[i].intersects(&b) {
                    b = b.union(out.swap_remove(i));
                    merged = true;
                } else {
                    i += 1;
                }
            }
            out.push(b);
        }
        v = out;
        if !merged {
            v.sort_unstable_by_key(|b| (b.min.x, b.min.y, b.max.x, b.max.y));
            return v;
        }
    }
}

fn edge_diff_ring_boxes(old: &Shapes, new: &Shapes, out: &mut Vec<BBox>) {
    use std::collections::HashSet;
    type E = ((i32, i32), (i32, i32));
    fn edges(s: &Shapes) -> impl Iterator<Item = (usize, E)> + '_ {
        s.iter().flatten().enumerate().flat_map(|(ri, ring)| {
            (0..ring.len()).map(move |i| {
                let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                let (a, b) = ((a.x, a.y), (b.x, b.y));
                (ri, if a <= b { (a, b) } else { (b, a) })
            })
        })
    }
    let eo: HashSet<E> = edges(old).map(|e| e.1).collect();
    let en: HashSet<E> = edges(new).map(|e| e.1).collect();
    for (s, other) in [(old, &en), (new, &eo)] {
        let mut boxes: HashMap<usize, BBox> = HashMap::new();
        for (ri, e) in edges(s) {
            if other.contains(&e) {
                continue;
            }
            let bb = BBox::of_points(&[
                boolean::pt(boolean::IP::new(e.0 .0, e.0 .1)),
                boolean::pt(boolean::IP::new(e.1 .0, e.1 .1)),
            ]);
            boxes
                .entry(ri)
                .and_modify(|b| *b = b.union(bb))
                .or_insert(bb);
        }
        let mut v: Vec<(usize, BBox)> = boxes.into_iter().collect();
        v.sort_unstable_by_key(|x| x.0);
        out.extend(v.into_iter().map(|(_, b)| b.inflate(2 * boolean::GRID)));
    }
}

/// Plane copper of every plane layer of a board, kept per tile.
pub struct PlaneCache {
    pub opts: PlaneOpts,
    pub layers: Vec<PlaneLayer>,
    changes: PlaneChanges,
}

impl PlaneCache {
    /// Compute every plane layer of `b` (none: an empty cache).
    pub fn build(b: &Board, opts: PlaneOpts) -> Self {
        let mask = plane_mask(b);
        let ids = cutter_ids(b, &opts);
        let mut layers = Vec::new();
        for l in (0..b.copper_count()).filter(|l| mask >> l & 1 == 1) {
            let net = plane_net_of(b, l);
            let region = plane_region_edge(b, l, opts.tol, opts.edge_rule);
            let rb = boolean::shape_bboxes(&region)
                .into_iter()
                .reduce(|a, b| a.union(b));
            let mut pl = PlaneLayer {
                layer: l,
                net,
                origin: rb.map_or(Pt::new(0, 0), |r| r.min),
                region,
                cuts: HashMap::new(),
                reliefs: HashMap::new(),
                cut_index: SpatialIndex::new(1),
                tiles: HashMap::new(),
                groups: Vec::new(),
                next_id: 0,
            };
            let mut sink = Vec::new();
            for &id in &ids {
                let c = cut_info(b, id, l, net, &opts);
                pl.set_cut(id.0, c, &mut sink);
            }
            if let Some(rb) = rb {
                let keys: Vec<_> = pl.tile_range(rb, opts.tile).collect();
                let tiles = par_tiles(&pl, &keys, opts.tile);
                pl.tiles = keys
                    .into_iter()
                    .zip(tiles)
                    .filter(|(_, s)| !s.shapes.is_empty())
                    .collect();
            }
            pl.regroup(
                &Default::default(),
                &HashMap::new(),
                &mut PlaneChanges::default(),
            );
            layers.push(pl);
        }
        PlaneCache {
            opts,
            layers,
            changes: PlaneChanges::default(),
        }
    }

    pub fn layer(&self, l: LayerId) -> Option<&PlaneLayer> {
        self.layers.iter().find(|p| p.layer == l)
    }

    pub fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    /// The plane piece objects of every layer.
    pub fn objs(&self) -> Vec<Obj> {
        self.layers
            .iter()
            .flat_map(|pl| pl.groups.iter().map(move |(id, m)| pl.group_obj(*id, m)))
            .collect()
    }

    /// Put the plane objects into `g`, replacing every plane object there.
    /// [`PlaneCache::changes`] then lists every old and new piece as replaced.
    pub fn install(&mut self, g: &mut GeomBoard) {
        let old: Vec<ObjId> = g.plane_objs().map(|o| o.id).collect();
        self.changes = PlaneChanges {
            regions: Vec::new(),
            replaced: old.clone(),
            boxes: None,
            copper: Vec::new(),
        };
        for id in old {
            g.remove(id);
        }
        for o in self.objs() {
            self.changes.replaced.push(o.id);
            g.upsert(o);
        }
        self.changes.replaced.sort_unstable();
        self.changes.replaced.dedup();
    }

    /// After edits of the model objects `ids` (moved / added / removed /
    /// net changed): refresh their cuts, recompute the touched tiles and the
    /// changed pieces in `g`. Returns the changed areas per plane layer.
    /// Outline, cut-out, stack-up and rule edits need a new
    /// [`PlaneCache::build`] + [`PlaneCache::install`].
    pub fn update(
        &mut self,
        g: &mut GeomBoard,
        b: &Board,
        ids: &[ObjectId],
    ) -> Vec<(LayerId, Vec<BBox>)> {
        let opts = self.opts.clone();
        self.update_with(g, ids, |id, layer, net| cut_info(b, id, layer, net, &opts))
    }

    /// [`PlaneCache::update`] for model objects SHOWN moved by (`dx`, `dy`)
    /// while a drag runs (the model still has them at their old place): their
    /// cuts and reliefs are the model's, translated (to the 1 nm boolean grid).
    /// `dx = dy = 0` (or a plain [`PlaneCache::update`]) puts them back. The
    /// rules are those of the old place (a rule scoped by location is not
    /// re-resolved until the drop).
    pub fn update_moved(
        &mut self,
        g: &mut GeomBoard,
        b: &Board,
        ids: &[ObjectId],
        dx: Coord,
        dy: Coord,
    ) -> Vec<(LayerId, Vec<BBox>)> {
        let opts = self.opts.clone();
        let (gx, gy) = (
            (dx as f64 / boolean::GRID as f64).round() as i32,
            (dy as f64 / boolean::GRID as f64).round() as i32,
        );
        self.update_with(g, ids, |id, layer, net| {
            cut_info(b, id, layer, net, &opts).map(|(s, r)| {
                let s = s
                    .into_iter()
                    .map(|sh| {
                        sh.into_iter()
                            .map(|c| {
                                c.into_iter()
                                    .map(|p| boolean::IP::new(p.x + gx, p.y + gy))
                                    .collect()
                            })
                            .collect()
                    })
                    .collect();
                let r = r.map(|r| Relief {
                    hole: crate::board::translate(&r.hole, dx, dy),
                    ..r
                });
                (s, r)
            })
        })
    }

    fn update_with(
        &mut self,
        g: &mut GeomBoard,
        ids: &[ObjectId],
        cut: impl Fn(ObjectId, LayerId, Option<NetId>) -> Option<(Shapes, Option<Relief>)>,
    ) -> Vec<(LayerId, Vec<BBox>)> {
        let mut out = Vec::new();
        let t = self.opts.tile;
        self.changes = PlaneChanges {
            boxes: Some(Vec::new()),
            ..PlaneChanges::default()
        };
        for pl in &mut self.layers {
            let mut dirty = Vec::new();
            for &id in ids {
                let c = cut(id, pl.layer, pl.net);
                // unchanged cut: nothing to do
                if let (Some((new, r)), Some((_, old))) = (&c, pl.cuts.get(&id.0)) {
                    if new == old && r.as_ref() == pl.reliefs.get(&id.0) {
                        continue;
                    }
                }
                if c.is_none() && !pl.cuts.contains_key(&id.0) {
                    continue;
                }
                pl.set_cut(id.0, c, &mut dirty);
            }
            if dirty.is_empty() {
                continue;
            }
            let mut keys: Vec<(i32, i32)> =
                dirty.iter().flat_map(|bb| pl.tile_range(*bb, t)).collect();
            keys.sort_unstable();
            keys.dedup();
            let tiles = par_tiles(pl, &keys, t);
            let mut copper = Vec::new();
            let none: Shapes = Vec::new();
            let mut old_tiles: HashMap<(i32, i32), Shapes> = HashMap::new();
            for (k, s) in keys.iter().zip(tiles) {
                edge_diff_boxes(
                    pl.tiles.get(k).map_or(&none, |o| &o.shapes),
                    &s.shapes,
                    &mut copper,
                );
                let old = if s.shapes.is_empty() {
                    pl.tiles.remove(k)
                } else {
                    pl.tiles.insert(*k, s)
                };
                if let Some(o) = old {
                    old_tiles.insert(*k, o.shapes);
                }
            }
            let boxes: Vec<BBox> = keys.iter().map(|k| pl.tile_box(*k, t)).collect();
            // pieces changed in place carry their own changed-copper boxes
            // (run 19), not the recomputed tiles
            let (ups, removed) = pl.regroup(
                &keys.iter().copied().collect(),
                &old_tiles,
                &mut self.changes,
            );
            self.changes.copper.push((pl.layer, copper));
            PlaneLayer::apply(g, ups, removed);
            if let Some(bx) = self.changes.boxes.as_mut() {
                bx.push((pl.layer, boxes.clone()));
            }
            out.push((pl.layer, boxes));
        }
        out
    }

    /// Spoke check of every plane relief (see [`PlaneLayer::relief_report`]).
    pub fn relief_report(&self) -> Vec<PlaneRelief> {
        self.layers
            .iter()
            .flat_map(|pl| pl.relief_report(self.opts.tile, None))
            .collect()
    }

    /// What the last [`PlaneCache::update`] / [`PlaneCache::install`] changed.
    pub fn changes(&self) -> &PlaneChanges {
        &self.changes
    }
}

/// Compute tiles on all cores (scoped threads, deterministic order).
fn par_tiles(pl: &PlaneLayer, keys: &[(i32, i32)], t: Coord) -> Vec<Tile> {
    let n = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(8);
    if n <= 1 || keys.len() < 8 {
        return keys.iter().map(|k| pl.compute_tile(*k, t)).collect();
    }
    let chunk = keys.len().div_ceil(n);
    std::thread::scope(|s| {
        let hs: Vec<_> = keys
            .chunks(chunk)
            .map(|ks| {
                s.spawn(move || {
                    ks.iter()
                        .map(|k| pl.compute_tile(*k, t))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        hs.into_iter()
            .flat_map(|h| h.join().expect("plane tile thread"))
            .collect()
    })
}

/// Plane copper of a model board for outputs (Gerber / ODB++ / 3D / render):
/// per plane layer its copper index, plane net and seamless shapes (model
/// units). The same geometry DRC and connectivity use.
pub fn plane_shapes(b: &Board) -> Vec<(u8, Option<NetId>, Vec<tr_model::Shape>)> {
    PlaneCache::build(b, PlaneOpts::default())
        .layers
        .iter()
        .map(|pl| {
            (
                pl.layer,
                pl.net,
                crate::model::to_model_shapes(&pl.merged()),
            )
        })
        .collect()
}
