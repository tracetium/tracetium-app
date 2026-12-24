//! Router items: the copper the router sees, a flattened view of tr-model objects
//! (tracks, vias, pads, arcs) – see `crate::model` for the import / export.
//!
//! Item ids of imported tracks and vias are the tr-model object ids (`ObjectId.0`), so a
//! transaction's `removed` list addresses board objects directly.

use crate::geom::{dist_point_seg, dist_seg_seg, orient, BBox, Coord, Octagon, Pt};

pub use tr_model::NetId;

pub type ItemId = u64;
/// Copper stack index (tr-model `Layer::Copper(i)`), 0 = top.
pub type LayerId = u8;

/// Net id used for items that belong to no net (keep-outs, unconnected copper).
pub const NO_NET: NetId = NetId(u64::MAX);

/// Pseudo net of board-edge and keep-out walls: walls never collide with each other, every
/// real net keeps its clearance to them.
pub const FIXED_NET: NetId = NetId(u64::MAX - 1);

/// Router pseudo nets live at the top of the id space (`u64::MAX - 0x101 ..`); real tr-model
/// nets are small sequential ids.
///
/// Pseudo net of keep-out walls that restrict tracks only (an editor `Keepout` whose
/// `restrict` excludes vias, run 68): they never interact with vias.
pub const KEEPOUT_TRACKS: NetId = NetId(u64::MAX - 0x100);

/// Pseudo net of keep-out walls that restrict vias only: they never interact with tracks.
pub const KEEPOUT_VIAS: NetId = NetId(u64::MAX - 0x101);

/// Pseudo net of keep-out primitives (tracks, arcs, fills, regions of the board) that forbid tracks but no vias.
/// Unlike a wall such an object keeps the clearance the rules give a net-less object of its kind, as with [`NO_NET`].
pub const KEEPOUT_PRIM_TRACKS: NetId = NetId(u64::MAX - 0xFE);

/// Pseudo net of keep-out primitives that forbid vias but no tracks, see [`KEEPOUT_PRIM_TRACKS`].
pub const KEEPOUT_PRIM_VIAS: NetId = NetId(u64::MAX - 0xFF);

/// A wall net ([`FIXED_NET`], [`KEEPOUT_TRACKS`], [`KEEPOUT_VIAS`]).
pub fn is_wall_net(n: NetId) -> bool {
    n == FIXED_NET || n == KEEPOUT_TRACKS || n == KEEPOUT_VIAS
}

/// tr-model `Option<NetId>` → router net (None ↔ [`NO_NET`]).
pub fn net_of(n: Option<NetId>) -> NetId {
    n.unwrap_or(NO_NET)
}

/// Router net → tr-model `Option<NetId>`.
pub fn model_net(n: NetId) -> Option<NetId> {
    let keepout = n == KEEPOUT_PRIM_TRACKS || n == KEEPOUT_PRIM_VIAS;
    (n != NO_NET && !is_wall_net(n) && !keepout).then_some(n)
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    /// Straight track segment with round ends (capsule).
    Track {
        a: Pt,
        b: Pt,
        width: Coord,
        layer: LayerId,
    },
    /// Through via spanning `layers` (inclusive).
    Via {
        p: Pt,
        diameter: Coord,
        layers: (LayerId, LayerId),
    },
    /// Fixed convex copper (pads, fills): the convex polygon `pts` (≥ 3 vertices, either
    /// orientation) inflated by `r` – exact for rectangles, rounded rectangles, octagons and
    /// chamfered rectangles. Never moved by shove (import marks it locked).
    Poly {
        pts: Vec<Pt>,
        r: Coord,
        layer: LayerId,
    },
}

/// The core of an item: a segment (tracks; a point for vias) or a solid convex polygon.
enum Core<'a> {
    Seg(Pt, Pt),
    Poly(&'a [Pt]),
}

/// Point inside or on a convex polygon (either orientation).
pub fn in_convex(p: Pt, pts: &[Pt]) -> bool {
    let (mut pos, mut neg) = (false, false);
    for i in 0..pts.len() {
        let o = orient(pts[i], pts[(i + 1) % pts.len()], p);
        pos |= o > 0;
        neg |= o < 0;
        if pos && neg {
            return false;
        }
    }
    true
}

fn poly_seg_dist(pts: &[Pt], a: Pt, b: Pt) -> f64 {
    if in_convex(a, pts) || in_convex(b, pts) {
        return 0.0;
    }
    (0..pts.len())
        .map(|i| dist_seg_seg(pts[i], pts[(i + 1) % pts.len()], a, b))
        .fold(f64::MAX, f64::min)
}

fn core_dist(x: &Core, y: &Core) -> f64 {
    match (x, y) {
        (Core::Seg(a, b), Core::Seg(c, d)) => {
            if c == d {
                dist_point_seg(*c, *a, *b)
            } else {
                dist_seg_seg(*a, *b, *c, *d)
            }
        }
        (Core::Poly(p), Core::Seg(a, b)) | (Core::Seg(a, b), Core::Poly(p)) => {
            poly_seg_dist(p, *a, *b)
        }
        (Core::Poly(p), Core::Poly(q)) => {
            if in_convex(q[0], p) {
                return 0.0;
            }
            (0..q.len())
                .map(|i| poly_seg_dist(p, q[i], q[(i + 1) % q.len()]))
                .fold(f64::MAX, f64::min)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: ItemId,
    pub net: NetId,
    pub shape: Shape,
    /// Fixed items (pads, locked tracks) are never pushed by shove.
    pub locked: bool,
}

impl Item {
    pub fn on_layer(&self, l: LayerId) -> bool {
        match self.shape {
            Shape::Track { layer, .. } | Shape::Poly { layer, .. } => layer == l,
            Shape::Via { layers: (a, b), .. } => a <= l && l <= b,
        }
    }

    /// A keep-out that forbids vias only: no obstacle for tracks.
    pub fn ignores_tracks(&self) -> bool {
        matches!(self.net, KEEPOUT_VIAS | KEEPOUT_PRIM_VIAS)
    }

    pub fn shares_layer(&self, o: &Item) -> bool {
        // kind-restricted keep-outs (run 68) ignore the other kind of copper
        if self.net.0 >= KEEPOUT_VIAS.0 || o.net.0 >= KEEPOUT_VIAS.0 {
            let via = |it: &Item| matches!(it.shape, Shape::Via { .. });
            let skip = |w: &Item, x: &Item| {
                (matches!(w.net, KEEPOUT_TRACKS | KEEPOUT_PRIM_TRACKS) && via(x))
                    || (w.ignores_tracks() && !via(x))
            };
            if skip(self, o) || skip(o, self) {
                return false;
            }
        }
        match (&self.shape, &o.shape) {
            (Shape::Track { layer, .. } | Shape::Poly { layer, .. }, _) => o.on_layer(*layer),
            (_, Shape::Track { layer, .. } | Shape::Poly { layer, .. }) => self.on_layer(*layer),
            (
                Shape::Via {
                    layers: (a0, a1), ..
                },
                Shape::Via {
                    layers: (b0, b1), ..
                },
            ) => a0 <= b1 && b0 <= a1,
        }
    }

    /// Half the copper extent perpendicular to the centreline.
    pub fn half_width(&self) -> Coord {
        match self.shape {
            Shape::Track { width, .. } => width / 2,
            Shape::Via { diameter, .. } => diameter / 2,
            Shape::Poly { r, .. } => r,
        }
    }

    /// Centreline as a (possibly degenerate) segment; for [`Shape::Poly`] the diagonal of its
    /// bounding box (only used for ordering heuristics – geometry goes through
    /// [`Item::gap_to`], [`Item::core_dist_point`], [`Item::hull`]).
    pub fn spine(&self) -> (Pt, Pt) {
        match &self.shape {
            Shape::Track { a, b, .. } => (*a, *b),
            Shape::Via { p, .. } => (*p, *p),
            Shape::Poly { pts, .. } => {
                let bb = BBox::of_all(pts);
                (bb.min, bb.max)
            }
        }
    }

    fn core(&self) -> Core<'_> {
        match &self.shape {
            Shape::Track { a, b, .. } => Core::Seg(*a, *b),
            Shape::Via { p, .. } => Core::Seg(*p, *p),
            Shape::Poly { pts, .. } => Core::Poly(pts),
        }
    }

    /// Bounding box of the core (without the radius).
    pub fn core_bbox(&self) -> BBox {
        match &self.shape {
            Shape::Poly { pts, .. } => BBox::of_all(pts),
            _ => {
                let (a, b) = self.spine();
                BBox::of_points(a, b)
            }
        }
    }

    pub fn bbox(&self) -> BBox {
        self.core_bbox().inflate(self.half_width())
    }

    /// Distance from `p` to the core (0 inside a polygon core).
    pub fn core_dist_point(&self, p: Pt) -> f64 {
        core_dist(&self.core(), &Core::Seg(p, p))
    }

    /// Copper-to-copper distance (negative = overlap depth, approx.).
    pub fn gap_to(&self, o: &Item) -> f64 {
        core_dist(&self.core(), &o.core()) - (self.half_width() + o.half_width()) as f64
    }

    /// Octagonal hull inflated by `extra` (clearance + half width of the moving item).
    pub fn hull(&self, extra: Coord) -> Octagon {
        match &self.shape {
            Shape::Poly { pts, r, .. } => Octagon::around(pts, r + extra),
            _ => {
                let (a, b) = self.spine();
                Octagon::around(&[a, b], self.half_width() + extra)
            }
        }
    }
}

/// Source of clearance values. `tr-geom` / the rule engine plugs in here later.
pub trait ClearanceProvider {
    /// Required copper-to-copper clearance between two items; 0 = no constraint
    /// (e.g. same net).
    fn clearance(&self, a: &Item, b: &Item) -> Coord;
    /// Upper bound of `clearance` over all pairs (used to size spatial queries).
    fn max_clearance(&self) -> Coord;
}

/// Extra clearance (3 nm) kept where a search stops new copper at first contact with copper
/// that cannot give way (the limit bisections of the router and the drag sweep, run 88): such
/// a stop lands within a nanometre of the exact clearance, and the editor's file-grid snap
/// (2.54 nm grid, ≤ 1.3 nm per coordinate) must not take it under the rule. Shoved and
/// walked-around copper keeps the 4 nm hull margin instead.
pub const SNAP_MARGIN: Coord = 3 * tr_model::units::UNITS_PER_NM;

/// A clearance provider with a margin added to every non-zero clearance.
pub struct WithMargin<'a>(pub &'a dyn ClearanceProvider, pub Coord);

impl ClearanceProvider for WithMargin<'_> {
    fn clearance(&self, a: &Item, b: &Item) -> Coord {
        match self.0.clearance(a, b) {
            0 => 0,
            c => c + self.1,
        }
    }
    fn max_clearance(&self) -> Coord {
        self.0.max_clearance() + self.1
    }
}

/// Naive test implementation: one global clearance, same-net items never collide.
#[derive(Clone, Copy, Debug)]
pub struct ConstClearance(pub Coord);

impl ClearanceProvider for ConstClearance {
    fn clearance(&self, a: &Item, b: &Item) -> Coord {
        if a.net == b.net && a.net != NO_NET {
            0
        } else {
            self.0
        }
    }
    fn max_clearance(&self) -> Coord {
        self.0
    }
}

/// True if the two items violate clearance (same-layer copper closer than required).
pub fn collides(a: &Item, b: &Item, cp: &dyn ClearanceProvider) -> bool {
    if !a.shares_layer(b) {
        return false;
    }
    let cl = cp.clearance(a, b);
    if cl == 0 && a.net == b.net && a.net != NO_NET {
        return false;
    }
    // (run 60) the gap between the core boxes bounds the core distance from below: boxes at
    // least `cl` + both half widths apart cannot collide – the same boolean, no exact test
    // (+1 nm: no float rounding of the exact distance can matter at that margin)
    let need = (cl + a.half_width() + b.half_width() + 1) as f64;
    let (ba, bb) = (a.core_bbox(), b.core_bbox());
    let gx = (bb.min.x - ba.max.x).max(ba.min.x - bb.max.x).max(0) as f64;
    let gy = (bb.min.y - ba.max.y).max(ba.min.y - bb.max.y).max(0) as f64;
    if need >= 0.0 && gx * gx + gy * gy >= need * need {
        return false;
    }
    a.gap_to(b) < cl as f64
}
