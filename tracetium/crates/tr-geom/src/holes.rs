//! Drill holes and the hole-to-hole clearance check (for tr-check).
//!
//! Every pad hole and via hole of an tr-model board becomes a [`Drill`]: its
//! shape (round = circle, square = rect, slot = capsule), the copper span it
//! drills through and its net. [`check_hole_to_hole`] reports all pairs whose
//! edge-to-edge distance is below the board's `HoleToHoleClearance` rule.
//!
//! Conventions (documented assumptions about the model, see DESIGN.md §8):
//! * pad hole centre = pad position + `Hole::offset` rotated by the pad rotation;
//! * hole rotation (square / slot) = pad rotation + slot rotation;
//! * spans: through pads drill every copper layer, vias drill `from..=to`. Two
//!   drills interact only if their spans share at least one dielectric
//!   (`max(from) < min(to)`): stacked micro vias meeting on one copper layer
//!   (1–2 on 2–3) are not hole-to-hole violations, and two single-layer spans
//!   never interact.

use crate::check::{short_of, HOLE_SLACK};
use crate::dist::{core_dist, core_of, core_witness, Core};
use crate::drc::Violation;
use crate::index::{LayerMask, ObjId, Placement, SpatialIndex};
use crate::shape::*;
use tr_model::rules::ObjCtx;
use tr_model::{Board, ComponentId, HoleKind, NetId, RuleKind};

/// One drilled hole.
#[derive(Clone, Debug)]
pub struct Drill {
    /// Model id of the pad or via.
    pub id: ObjId,
    pub net: Option<NetId>,
    /// Copper span (inclusive stack indices).
    pub from: u8,
    pub to: u8,
    pub plated: bool,
    /// A via's drill (else a pad's).
    pub via: bool,
    /// The pad is a surface-mount pad.
    pub smd: bool,
    /// Component the pad or via belongs to.
    pub comp: Option<ComponentId>,
    pub shape: Shape,
    pub core: Core,
}

impl Drill {
    fn new(id: ObjId, net: Option<NetId>, from: u8, to: u8, plated: bool, shape: Shape) -> Self {
        let core = core_of(&shape, DEFAULT_CHORD_TOL);
        Drill {
            id,
            net,
            from,
            to,
            plated,
            via: false,
            smd: false,
            comp: None,
            shape,
            core,
        }
    }

    /// What the rule look-ups see of this drill.
    pub fn key(&self) -> DrillKey {
        let kind = if self.via { "Via" } else { pad_kind(self.smd) };
        (self.net, kind, self.comp)
    }

    /// Spans share a dielectric (see module docs).
    pub fn overlaps_in_z(&self, o: &Drill) -> bool {
        self.from.max(o.from) < self.to.min(o.to)
    }
}

/// Hole shape at `c` with diameter `d`, rotated by `rot` degrees.
pub fn hole_shape(kind: &HoleKind, c: Pt, d: Coord, rot: f64) -> Shape {
    match kind {
        HoleKind::Round => Shape::Circle { c, r: d / 2 },
        HoleKind::Square => Shape::Rect {
            c,
            hx: d / 2,
            hy: d / 2,
            rot_deg: rot,
            corner: Corner::Sharp,
        },
        HoleKind::Slot { length, rotation } => {
            let half = ((*length - d).max(0) as f64) / 2.0;
            let (sn, cs) = (rot + rotation).to_radians().sin_cos();
            let (dx, dy) = ((half * cs).round() as Coord, (half * sn).round() as Coord);
            Shape::Capsule {
                a: Pt::new(c.x - dx, c.y - dy),
                b: Pt::new(c.x + dx, c.y + dy),
                hw: d / 2,
            }
        }
    }
}

/// All drills of a board (pads with a hole, vias), ordered by id.
pub fn drills_of(b: &Board) -> Vec<Drill> {
    let n = b.copper_count().max(1);
    let mut v = Vec::new();
    for p in b.pads().iter() {
        let Some(h) = &p.hole else { continue };
        if h.diameter <= 0 {
            continue;
        }
        let c = (p.position + h.offset).rotated(p.position, p.rotation);
        v.push(Drill {
            smd: p.is_smd(),
            comp: p.component,
            ..Drill::new(
                p.id.0,
                p.net,
                0,
                n - 1,
                h.plated,
                hole_shape(&h.kind, c, h.diameter, p.rotation),
            )
        });
    }
    for via in b.vias().iter() {
        if via.hole > 0 {
            v.push(Drill {
                via: true,
                comp: via.component,
                ..Drill::new(
                    via.id.0,
                    via.net,
                    via.from,
                    via.to,
                    true,
                    Shape::Circle {
                        c: via.position,
                        r: via.hole / 2,
                    },
                )
            });
        }
    }
    v.sort_by_key(|d| d.id);
    v
}

/// What the rule queries see of a drill: its net, the kind word of its pad or via, its component.
pub type DrillKey = (Option<NetId>, &'static str, Option<ComponentId>);

/// Query kind word of a pad (`IsSMDPad` tells the two apart).
fn pad_kind(smd: bool) -> &'static str {
    if smd {
        "SMDPad"
    } else {
        "Pad"
    }
}

fn designator(b: &Board, c: Option<ComponentId>) -> Option<&str> {
    c.and_then(|c| b.component(c))
        .map(|c| c.designator.as_str())
}

/// The board's hole-to-hole rules, cached per net pair. `None` = no rule
/// applies (no check).
pub struct HoleRule<'b> {
    board: &'b Board,
    cache: std::collections::HashMap<(DrillKey, DrillKey), Option<Coord>>,
    max: Coord,
}

impl<'b> HoleRule<'b> {
    pub fn new(board: &'b Board) -> Self {
        let max = board
            .rules()
            .iter()
            .filter(|r| r.enabled)
            .filter_map(|r| {
                if let RuleKind::HoleToHoleClearance { gap } = r.kind {
                    Some(gap)
                } else {
                    None
                }
            })
            .max()
            .unwrap_or(0);
        HoleRule {
            board,
            cache: Default::default(),
            max,
        }
    }

    /// Largest gap of any enabled hole-to-hole rule (index margin).
    pub fn max_rule(&self) -> Coord {
        self.max
    }

    /// Rule for two pad drills of nets `a`, `b` (see [`HoleRule::gap_kinds`]).
    pub fn gap(&mut self, a: Option<NetId>, b: Option<NetId>) -> Option<Coord> {
        self.gap_kinds((a, "Pad", None), (b, "Pad", None))
    }

    /// Rule for two drills: rule queries see their nets, kinds and components
    /// (`IsVia`, `IsPad`, `InComponent` scopes evaluate).
    pub fn gap_kinds(&mut self, a: DrillKey, b: DrillKey) -> Option<Coord> {
        let key = if a <= b { (a, b) } else { (b, a) };
        if let Some(g) = self.cache.get(&key) {
            return *g;
        }
        let bd = self.board;
        let names = |n: Option<NetId>| {
            let name = n.and_then(|x| bd.net(x)).map(|x| x.name.as_str());
            let classes: Vec<&str> = n
                .map(|x| bd.classes_of(x).map(|c| c.name.as_str()).collect())
                .unwrap_or_default();
            let dp = n.and_then(|x| bd.diff_pair_of(x)).map(|d| d.name.as_str());
            (name, classes, dp)
        };
        let (an, ac, ad) = names(a.0);
        let (bn, bc, bdp) = names(b.0);
        let ca = ObjCtx {
            net: an,
            classes: &ac,
            layer: None,
            component: designator(bd, a.2),
            diff_pair: ad,
        };
        let cb = ObjCtx {
            net: bn,
            classes: &bc,
            layer: None,
            component: designator(bd, b.2),
            diff_pair: bdp,
        };
        let g = match crate::model::resolve_pair(
            bd,
            |k| matches!(k, RuleKind::HoleToHoleClearance { .. }),
            (&ca, Some(a.1)),
            (&cb, Some(b.1)),
        ) {
            Some(r) => match r.kind {
                RuleKind::HoleToHoleClearance { gap } => Some(gap),
                _ => None,
            },
            None => None,
        };
        self.cache.insert(key, g);
        g
    }
}

/// Hole-to-hole check: every drill pair closer than its rule (edge to edge),
/// sorted by (a, b). `layer` of a violation = the first shared copper layer.
pub fn check_hole_to_hole(b: &Board) -> Vec<Violation> {
    let drills = drills_of(b);
    let mut rule = HoleRule::new(b);
    if rule.max_rule() <= 0 || drills.len() < 2 {
        return Vec::new();
    }
    let ix = SpatialIndex::bulk(
        1,
        drills.iter().enumerate().map(|(k, d)| {
            (
                k as ObjId,
                Placement::one(LayerMask::single(0), d.core.bbox()),
            )
        }),
    );
    let mut pairs = Vec::new();
    ix.candidate_pairs(0, rule.max_rule(), |i, j| {
        pairs.push((i as usize, j as usize))
    });
    let mut out: Vec<Violation> = pairs
        .into_iter()
        .filter_map(|(i, j)| h2h_pair(&mut rule, &drills[i], &drills[j]))
        .collect();
    out.sort_by_key(|v| (v.a, v.b));
    out
}

/// The hole-to-hole violations of [`check_hole_to_hole`] that involve at
/// least one of `ids` (sorted), over the board's `drills` ([`drills_of`]) –
/// the incremental re-check after an edit (run 33): O(|ids| · drills) bbox
/// tests instead of a new index. Sorted by (a, b).
pub fn check_hole_to_hole_of(b: &Board, drills: &[Drill], ids: &[ObjId]) -> Vec<Violation> {
    let mut rule = HoleRule::new(b);
    let m = rule.max_rule();
    if m <= 0 || drills.len() < 2 || ids.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for x in drills.iter().filter(|d| ids.binary_search(&d.id).is_ok()) {
        let xb = x.core.bbox().inflate(m);
        for y in drills {
            // a pair of two edited drills once (from its smaller id)
            if y.id == x.id
                || (y.id < x.id && ids.binary_search(&y.id).is_ok())
                || !xb.intersects(&y.core.bbox())
            {
                continue;
            }
            out.extend(h2h_pair(&mut rule, x, y));
        }
    }
    out.sort_by_key(|v| (v.a, v.b));
    out
}

fn h2h_pair(rule: &mut HoleRule, x: &Drill, y: &Drill) -> Option<Violation> {
    if !x.overlaps_in_z(y) {
        return None;
    }
    let req = rule.gap_kinds(x.key(), y.key())?;
    let raw = core_dist(&x.core, &y.core) - x.core.r - y.core.r;
    if short_of(raw, req, HOLE_SLACK) {
        let (a, bb) = if x.id < y.id { (x, y) } else { (y, x) };
        Some(Violation {
            layer: x.from.max(y.from),
            a: a.id,
            b: bb.id,
            actual: raw.max(0.0),
            required: req,
            at: core_witness(&a.core, &bb.core),
        })
    } else {
        None
    }
}

/// Minimum-annular-ring check: every plated drill against its land on each
/// copper layer that has one (`MinAnnularRing` rule per net and layer; no rule
/// = no check). `a` = `b` = the pad / via id, `actual` = the ring (0 when the
/// drill breaks out of the land), `at` = the drill centre. Sorted by (layer, id).
pub fn check_annular_ring(b: &Board) -> Vec<Violation> {
    check_annular_ring_in(b, &drills_of(b), None)
}

/// [`check_annular_ring`] of the drills with an id in `ids` (sorted) only.
pub fn check_annular_ring_of(b: &Board, drills: &[Drill], ids: &[ObjId]) -> Vec<Violation> {
    check_annular_ring_in(b, drills, Some(ids))
}

fn check_annular_ring_in(b: &Board, drills: &[Drill], only: Option<&[ObjId]>) -> Vec<Violation> {
    use tr_model::Layer;
    let n = b.copper_count().max(1);
    let any = b
        .rules()
        .iter()
        .any(|r| r.enabled && matches!(r.kind, RuleKind::MinAnnularRing { .. }));
    if !any {
        return Vec::new();
    }
    type Key = (Option<NetId>, u8, &'static str, Option<ComponentId>);
    let mut cache: std::collections::HashMap<Key, Option<Coord>> = Default::default();
    let mut rule = |net, l: u8, kind: &'static str, comp: Option<ComponentId>| -> Option<Coord> {
        *cache.entry((net, l, kind, comp)).or_insert_with(|| {
            let name = b.net_name(net);
            let classes: Vec<&str> = net
                .map(|x| b.classes_of(x).map(|c| c.name.as_str()).collect())
                .unwrap_or_default();
            let ctx = ObjCtx {
                net: name,
                classes: &classes,
                layer: Some(Layer::Copper(l)),
                component: designator(b, comp),
                diff_pair: net.and_then(|x| b.diff_pair_of(x)).map(|d| d.name.as_str()),
            };
            match crate::model::resolve_unary(
                b,
                |k| matches!(k, RuleKind::MinAnnularRing { .. }),
                &ctx,
                Some(kind),
            ) {
                Some(tr_model::Rule {
                    kind: RuleKind::MinAnnularRing { ring },
                    ..
                }) => Some(*ring),
                _ => None,
            }
        })
    };
    let mut out = Vec::new();
    let mut push = |l: u8, id: ObjId, land: &Core, d: &Drill, req: Coord| {
        let ring = crate::dist::annular_ring(land, &d.core);
        if short_of(ring, req, 0) {
            let at = d.shape.bbox();
            let at = Pt::new((at.min.x + at.max.x) / 2, (at.min.y + at.max.y) / 2);
            out.push(Violation {
                layer: l,
                a: id,
                b: id,
                actual: ring.max(0.0),
                required: req,
                at,
            });
        }
    };
    for d in drills
        .iter()
        .filter(|d| d.plated && only.is_none_or(|ids| ids.binary_search(&d.id).is_ok()))
    {
        let id = tr_model::ObjectId(d.id);
        if let Some(p) = b.pad(tr_model::PadId(id.0)) {
            for l in 0..n {
                let Some(s) = p.shape_on(l, n) else { continue };
                if matches!(s, tr_model::PadShape::Simple { size_x, size_y, .. } if *size_x <= 0 || *size_y <= 0)
                {
                    continue; // no land on this layer
                }
                let Some(req) = rule(p.net, l, pad_kind(p.is_smd()), p.component) else {
                    continue;
                };
                let land = core_of(
                    &crate::model::pad_shape(s, p.position, p.rotation),
                    DEFAULT_CHORD_TOL,
                );
                push(l, d.id, &land, d, req);
            }
        } else if let Some(v) = b.via(tr_model::ViaId(id.0)) {
            for l in v.from..=v.to.min(n - 1) {
                let Some(dia) = v.diameter_on(l) else {
                    continue;
                };
                let Some(req) = rule(v.net, l, "Via", v.component) else {
                    continue;
                };
                let land = core_of(
                    &Shape::Circle {
                        c: v.position,
                        r: dia / 2,
                    },
                    DEFAULT_CHORD_TOL,
                );
                push(l, d.id, &land, d, req);
            }
        }
    }
    out.sort_by_key(|v| (v.layer, v.a));
    out
}
