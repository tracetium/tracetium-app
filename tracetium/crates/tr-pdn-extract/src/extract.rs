//! From the board model to [`NetCopper`].

use std::collections::{BTreeMap, BTreeSet};

use tr_geom::board::{GeomBoard, Kind, Obj};
use tr_geom::boolean::Shapes;
use tr_geom::conn::touching;
use tr_geom::holes::{drills_of, Drill};
use tr_geom::model::pad_regions;
use tr_geom::plane::{is_plane_id, plane_mask, plane_shapes};
use tr_geom::shape::{Corner, Poly, Pt, Shape, UM};
use tr_model::{Board, Coord, Layer, NetId, ObjectId, Pad, PadId, Polygon, RegionKind};
use tr_pdn::{
    Assumption, Barrel, CopperLayer, LayerContact, LayerCopper, LayerIndex, NetCopper, NetKey,
    PdnError, PinRef, Point, Terminal,
};

use crate::copper::{
    self, board_area, contact, layer_copper, objects_of, poly_of_rings, polygons, Piece,
};
use crate::finding::Finding;
use crate::stack::copper_layers;

/// Metres per model unit (10 pm).
const M_PER_UNIT: f64 = 1e-11;

/// Largest coordinate the polygon engine takes, with room for growth (its limit is about 1.07 m).
const MAX_COORD: Coord = tr_model::units::UNITS_PER_MM * 1000;

/// [`Assumption::code`]: the plating is thicker than half the hole, so the barrel is taken as solid copper.
const PLATING_CLOSES_HOLE: &str = "plating-closes-hole";

/// [`Assumption::code`]: the board does not say whether its hole sizes are before or after plating.
const HOLE_SIZE_AS_DRILLED: &str = "hole-size-as-drilled";

/// Whether `at` lies inside the closed ring `ring` (even-odd rule; on the edge counts either way).
fn inside_ring(ring: &[Point], at: Point) -> bool {
    let mut inside = false;
    let mut j = ring.len().wrapping_sub(1);
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[j]);
        if (a.y > at.y) != (b.y > at.y) && at.x < (b.x - a.x) * (at.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// [`Assumption::code`]: the leads of through-hole pads are taken as soldered on the side away from the component.
const LEAD_SOLDERED_OPPOSITE: &str = "lead-soldered-opposite";

/// A barrel meets copper that ends within this distance of its wall: covers the chord error of both polygons.
const BARREL_GAP: Coord = 2 * UM;

pub(crate) fn metres(v: Coord) -> f64 {
    v as f64 * M_PER_UNIT
}

fn point(p: Pt) -> Point {
    Point::new(metres(p.x), metres(p.y))
}

fn poly_m(p: &Poly) -> tr_pdn::Poly {
    tr_pdn::Poly {
        outer: p.outer.iter().map(|q| point(*q)).collect(),
        holes: p
            .holes
            .iter()
            .map(|h| h.iter().map(|q| point(*q)).collect())
            .collect(),
    }
}

fn layer_index(l: u8) -> LayerIndex {
    LayerIndex(u32::from(l))
}

/// Key of a net in the analysis. It names the net of this board in this session; it is not meant to be stored.
pub fn net_key(net: NetId) -> NetKey {
    NetKey(format!("net:{}", net.0))
}

/// Identifier of a pad in [`Terminal::pad_id`].
pub fn pad_id(pad: PadId) -> String {
    format!("pad:{}", pad.0)
}

/// Identifier of a via or plated pad hole in [`Barrel::id`].
pub fn barrel_id(object: ObjectId, via: bool) -> String {
    format!("{}:{}", if via { "via" } else { "pad" }, object.0)
}

/// Thickness of the copper on hole walls, in metres. The board model does not hold it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Plating {
    /// Not known: a net with plated holes is refused with [`PdnError::MissingData`].
    #[default]
    Unknown,
    /// Stated by the user, e.g. from the fabrication specification.
    Given(f64),
    /// A value nobody confirmed; the extraction lists it as an assumption.
    Assumed(f64),
}

/// Inputs the board does not hold.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ExtractOptions {
    /// Plating of vias and plated pad holes.
    pub plating: Plating,
}

/// Copper of one net plus everything to know about it.
#[derive(Debug, Clone, PartialEq)]
pub struct Extraction {
    /// Input of the solver.
    pub copper: NetCopper,
    /// Islands, missing fills and other observations.
    pub findings: Vec<Finding>,
    /// Values that do not come from the board.
    pub assumptions: Vec<Assumption>,
}

/// Plane copper by layer: the plane's net and its shapes.
type Planes = BTreeMap<u8, (Option<NetId>, Vec<tr_model::Shape>)>;

/// Board prepared for the extraction of any number of nets.
pub struct Extractor<'b> {
    board: &'b Board,
    layers: Vec<CopperLayer>,
    geom: GeomBoard,
    planes: Planes,
    plane_mask: u64,
    drills: Vec<Drill>,
    area: Option<Shapes>,
}

impl<'b> Extractor<'b> {
    /// Prepares `board`: stack-up, geometry of all copper objects, planes and drills.
    pub fn new(board: &'b Board) -> Result<Self, PdnError> {
        let layers = copper_layers(board)?;
        check_range(board)?;
        Ok(Extractor {
            board,
            layers,
            geom: tr_geom::unused::from_model_resolved(board),
            planes: plane_shapes(board)
                .into_iter()
                .map(|(l, net, shapes)| (l, (net, shapes)))
                .collect(),
            plane_mask: plane_mask(board),
            drills: drills_of(board),
            area: board_area(board),
        })
    }

    /// Copper layers of the board, for [`tr_pdn::DcProblem::layers`].
    pub fn layers(&self) -> &[CopperLayer] {
        &self.layers
    }

    /// Extracts the copper of `net`.
    pub fn extract(&self, net: NetId, opts: &ExtractOptions) -> Result<Extraction, PdnError> {
        let b = self.board;
        if b.net(net).is_none() {
            return Err(PdnError::MissingData {
                what: format!("net {} on the board", net.0),
            });
        }
        let mut findings = Vec::new();
        self.report_missing_copper(net, &mut findings);

        let objs = objects_of(&self.geom, net);
        let mut areas = Vec::new();
        // layers with copper of the net; true = cut at the board edge
        let mut copper: BTreeMap<u8, bool> = BTreeMap::new();
        let mut pieces = Vec::new();
        for (l, cu) in self.copper_by_layer(net, &objs) {
            if cu.off_board > 0.0 {
                findings.push(Finding::OffBoard {
                    layer: layer_index(l),
                    area_m2: cu.off_board * M_PER_UNIT * M_PER_UNIT,
                });
            }
            let polys: Vec<Poly> = cu.pieces.iter().filter_map(|s| poly_of_rings(s)).collect();
            if polys.is_empty() {
                continue;
            }
            areas.push(LayerCopper {
                layer: layer_index(l),
                polys: polys.iter().map(poly_m).collect(),
            });
            pieces.extend(polys.into_iter().map(|p| Piece::new(l, p)));
            copper.insert(l, cu.off_board > 0.0);
        }
        if areas.is_empty() {
            return Err(PdnError::MissingData {
                what: format!("copper of net {}", b.net_name(Some(net)).unwrap_or("?")),
            });
        }

        let mut assumptions = Vec::new();
        let drills: Vec<&Drill> = self
            .drills
            .iter()
            .filter(|d| d.plated && d.net == Some(net))
            .collect();
        let barrels = self.barrels(net, &drills, opts, &mut findings, &mut assumptions)?;
        let (mut terminals, lands) = self.terminals(net, &copper, &mut findings);
        // a lead's soldered side matters only where a plated barrel joins the pad's layers: an unplated hole keeps
        // its contacts at one potential and is not counted
        for t in &mut terminals {
            let plated = barrels
                .iter()
                .any(|b| t.contacts.iter().any(|c| inside_ring(&c.poly.outer, b.at)));
            if !plated {
                t.soldered = None;
            }
        }
        let soldered = terminals.iter().filter(|t| t.soldered.is_some()).count();
        if soldered > 0 {
            assumptions.push(Assumption::new(
                LEAD_SOLDERED_OPPOSITE,
                format!(
                    "{soldered} through-hole pad(s): the lead is taken as soldered on the copper layer farthest from \
                     its component, so the current to the other layers flows through the pad plating (where the solve \
                     finds no plating or copper that joins the pad's layers, it holds the pad at one potential and \
                     names it as plating not checked)."
                ),
            ));
        }
        report_connectivity(&pieces, &drills, &lands, &mut findings);
        for f in findings
            .iter()
            .filter(|f| matches!(f, Finding::Island { .. }))
        {
            assumptions.push(Assumption::new(
                Assumption::ISLAND_WITHOUT_TERMINAL,
                f.to_string(),
            ));
        }
        Ok(Extraction {
            copper: NetCopper {
                net: net_key(net),
                areas,
                barrels,
                terminals,
            },
            findings,
            assumptions,
        })
    }

    /// Unites the copper of every layer, several layers at a time; the result is in layer order.
    fn copper_by_layer(&self, net: NetId, objs: &[&Obj]) -> Vec<(u8, copper::LayerCopper)> {
        let one = |l: u8| {
            let plane = self
                .planes
                .get(&l)
                .filter(|(n, _)| *n == Some(net))
                .map(|(_, shapes)| shapes.as_slice());
            let area = self.area.as_ref();
            (
                l,
                layer_copper(self.board, objs, l, plane, area, &self.drills),
            )
        };
        let one = &one;
        let layers: Vec<u8> = (0..self.board.copper_count()).collect();
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
        let mut out = Vec::new();
        for batch in layers.chunks(workers) {
            std::thread::scope(|s| {
                let running: Vec<_> = batch.iter().map(|&l| s.spawn(move || one(l))).collect();
                for r in running {
                    // a panic in a worker is a bug; pass it on unchanged
                    out.push(
                        r.join()
                            .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
                    );
                }
            });
        }
        out
    }

    /// Pours without a fill, objects without copper and unnetted copper touching the net.
    fn report_missing_copper(&self, net: NetId, findings: &mut Vec<Finding>) {
        let b = self.board;
        for p in b.polygons().iter().filter(|p| p.net == Some(net)) {
            let Layer::Copper(l) = p.layer else { continue };
            if p.fill.as_ref().is_some_and(|f| !f.is_empty())
                || self.is_plane(l)
                || (!p.shelved && self.has_fill_tracks(p))
            {
                continue;
            }
            findings.push(Finding::NotPoured {
                polygon: p.id,
                name: p.name.clone(),
                layer: layer_index(l),
                shelved: p.shelved,
            });
        }

        let mut own: Vec<(ObjectId, Layer, bool)> = Vec::new();
        let on = |n: Option<NetId>| n == Some(net);
        for t in b.tracks().iter().filter(|t| on(t.net) && !t.flags.keepout) {
            own.push((t.id.into(), t.layer, t.width <= 0));
        }
        for a in b.arcs().iter().filter(|a| on(a.net) && !a.flags.keepout) {
            own.push((a.id.into(), a.layer, a.width <= 0));
        }
        for f in b.fills().iter().filter(|f| on(f.net) && !f.flags.keepout) {
            let flat = f.corner1.x == f.corner2.x || f.corner1.y == f.corner2.y;
            own.push((f.id.into(), f.layer, flat));
        }
        for r in b.regions().iter() {
            if on(r.net) && r.kind == RegionKind::Copper && !r.flags.keepout {
                own.push((r.id.into(), r.layer, false));
            }
        }
        own.sort_by_key(|o| o.0);
        for (object, layer, empty) in own {
            let Layer::Copper(l) = layer else { continue };
            // a primitive drawn on a plane layer is a void of the plane, not copper
            if !self.is_plane(l) && (empty || self.geom.get(object.0).is_none()) {
                findings.push(Finding::NoCopper { object });
            }
        }

        let mut loose: Vec<u64> = self
            .geom
            .iter()
            .filter(|o| o.net.is_none() && o.kind != Kind::Text && !is_plane_id(o.id))
            .filter(|o| {
                touching(&self.geom, o.id)
                    .iter()
                    .any(|t| self.geom.get(*t).is_some_and(|t| t.net == Some(net)))
            })
            .map(|o| o.id)
            .collect();
        loose.sort_unstable();
        findings.extend(loose.into_iter().map(|id| Finding::UnnettedCopper {
            object: ObjectId(id),
        }));
    }

    fn is_plane(&self, layer: u8) -> bool {
        u32::from(layer) < u64::BITS && self.plane_mask >> layer & 1 == 1
    }

    /// The copper of a hatched or outline-only pour is stored as tracks. A track that does not name its pour counts
    /// for every such pour of its net and layer.
    fn has_fill_tracks(&self, p: &Polygon) -> bool {
        self.board.tracks().iter().any(|t| {
            t.layer == p.layer
                && t.net == p.net
                && (t.pour == Some(p.id) || (t.pour.is_none() && t.flags.polygon_fill))
        })
    }

    fn barrels(
        &self,
        net: NetId,
        drills: &[&Drill],
        opts: &ExtractOptions,
        findings: &mut Vec<Finding>,
        assumptions: &mut Vec<Assumption>,
    ) -> Result<Vec<Barrel>, PdnError> {
        let several_layers = self.layers.len() > 1;
        let last = self.board.copper_count().saturating_sub(1);
        let mut out = Vec::new();
        let (mut shaped, mut closed) = (0usize, 0usize);
        for d in drills {
            let object = ObjectId(d.id);
            let (from, to) = (d.from.min(d.to), d.from.max(d.to).min(last));
            if from >= to {
                if several_layers {
                    findings.push(Finding::NoBarrel { object });
                }
                continue;
            }
            let Some((at, wall, round)) = wall_of(&d.shape) else {
                findings.push(Finding::NoBarrel { object });
                continue;
            };
            shaped += usize::from(!round);
            let drill_m = wall / std::f64::consts::PI;
            let plating = plating_of(opts.plating)?;
            closed += usize::from(plating > drill_m / 2.0);
            out.push(Barrel {
                id: barrel_id(object, d.via),
                at: point(at),
                drill_m,
                plating_m: plating.min(drill_m / 2.0),
                from: layer_index(from),
                to: layer_index(to),
            });
        }
        // a via without a drill is not in the drill list at all
        for v in self.board.vias().iter() {
            if v.net == Some(net) && v.hole <= 0 && several_layers {
                findings.push(Finding::NoBarrel {
                    object: v.id.into(),
                });
            }
        }
        if let (Plating::Assumed(t), false) = (opts.plating, out.is_empty()) {
            assumptions.push(Assumption::new(
                Assumption::PLATING_DEFAULT,
                format!(
                    "Hole plating of {:.1} µm is assumed; the board does not state it.",
                    t * 1e6
                ),
            ));
        }
        if shaped > 0 {
            assumptions.push(Assumption::new(
                Assumption::SLOT_AS_ROUND_BARREL,
                format!("{shaped} slot or square hole(s) are modelled as round barrels with the same wall length."),
            ));
        }
        if closed > 0 {
            assumptions.push(Assumption::new(
                PLATING_CLOSES_HOLE,
                format!("{closed} hole(s) are narrower than twice the plating and are taken as filled with copper."),
            ));
        }
        // wall of a drilled hole: π t (d − t); of a finished hole of the same size: π t (d + t)
        let more = |b: &Barrel| (b.drill_m + b.plating_m) / (b.drill_m - b.plating_m) - 1.0;
        if let Some(most) = out.iter().map(more).reduce(f64::max) {
            assumptions.push(Assumption::new(
                HOLE_SIZE_AS_DRILLED,
                format!(
                    "The hole sizes of the board are taken as drilled diameters. If they are finished diameters, the \
                     barrel walls hold up to {:.0} % more copper than computed: real barrel resistance and current \
                     density are lower.",
                    most * 100.0
                ),
            ));
        }
        Ok(out)
    }

    /// Terminals of the net and, per pad, the contact polygons in model units.
    fn terminals(
        &self,
        net: NetId,
        copper: &BTreeMap<u8, bool>,
        findings: &mut Vec<Finding>,
    ) -> (Vec<Terminal>, Vec<(PadId, Vec<Piece>)>) {
        let b = self.board;
        let mut pads: Vec<&Pad> = b.pads().iter().filter(|p| p.net == Some(net)).collect();
        pads.sort_by_key(|p| p.id);
        let mut terminals = Vec::new();
        let mut lands = Vec::new();
        for p in pads {
            // a custom pad is a small anchor plus the copper regions linked to it
            let ids: BTreeSet<u64> = std::iter::once(p.id.0)
                .chain(pad_regions(b, p.id).map(|r| r.id.0))
                .collect();
            let mut contacts = Vec::new();
            let mut patches = Vec::new();
            for (&l, &cut) in copper {
                let land: Vec<Shapes> = ids
                    .iter()
                    .filter_map(|id| self.geom.get(*id)?.part_on(l))
                    .filter(|part| !part.hole && !part.npth)
                    .map(|part| polygons(&part.shape))
                    .collect();
                if land.is_empty() {
                    continue;
                }
                let area = self.area.as_ref().filter(|_| cut);
                let on = contact(&land, l, area, &self.drills);
                for poly in on.iter().filter_map(|s| poly_of_rings(s)) {
                    contacts.push(LayerContact {
                        layer: layer_index(l),
                        poly: poly_m(&poly),
                    });
                    patches.push(Piece::new(l, poly));
                }
                // the solver holds all contacts of a terminal at one potential; without a component lead in the
                // hole that would short the barrel, so such a pad is a probe on its uppermost copper only
                if p.component.is_none() && !contacts.is_empty() {
                    break;
                }
            }
            if contacts.is_empty() {
                findings.push(Finding::PadWithoutCopper { pad: p.id });
            } else {
                let component = p.component.and_then(|c| b.component(c));
                // a lead through several layers is soldered on the side away from its component (wave or hand
                // soldering from below a top part); the solver then checks the plating up to the other layers
                let layers: BTreeSet<u32> = contacts.iter().map(|c| c.layer.0).collect();
                let soldered = match (component, layers.first(), layers.last()) {
                    (Some(c), Some(&top), Some(&bottom)) if layers.len() > 1 => {
                        Some(LayerIndex(if c.side == tr_model::Side::Bottom {
                            top
                        } else {
                            bottom
                        }))
                    }
                    _ => None,
                };
                terminals.push(Terminal {
                    pad_id: pad_id(p.id),
                    pin: PinRef::new(
                        component.map_or("", |c| c.designator.as_str()),
                        p.name.as_str(),
                    ),
                    contacts,
                    soldered,
                });
            }
            lands.push((p.id, patches));
        }
        (terminals, lands)
    }
}

fn plating_of(p: Plating) -> Result<f64, PdnError> {
    match p {
        Plating::Unknown => Err(PdnError::MissingData {
            what: "plating thickness of the holes".into(),
        }),
        Plating::Given(t) | Plating::Assumed(t) if t.is_finite() && t > 0.0 => Ok(t),
        Plating::Given(_) | Plating::Assumed(_) => Err(PdnError::InvalidInput {
            field: "plating thickness".into(),
            reason: "must be a positive number of metres".into(),
        }),
    }
}

/// Centre, wall length in metres and roundness of a drilled hole.
fn wall_of(s: &Shape) -> Option<(Pt, f64, bool)> {
    let circle = |r: Coord| std::f64::consts::TAU * metres(r);
    match s {
        Shape::Circle { c, r } => Some((*c, circle(*r), true)),
        Shape::Capsule { a, b, hw } => {
            let mid = Pt::new(a.x + (b.x - a.x) / 2, a.y + (b.y - a.y) / 2);
            let len = (*b - *a).len() * M_PER_UNIT;
            Some((mid, circle(*hw) + 2.0 * len, a == b))
        }
        Shape::Rect {
            c,
            hx,
            hy,
            corner: Corner::Sharp,
            ..
        } => Some((*c, 4.0 * (metres(*hx) + metres(*hy)), false)),
        _ => None,
    }
}

/// Finds islands and unjoined parts: pieces of copper are nodes, barrels join the pieces they touch.
fn report_connectivity(
    pieces: &[Piece],
    drills: &[&Drill],
    lands: &[(PadId, Vec<Piece>)],
    findings: &mut Vec<Finding>,
) {
    let mut group: Vec<usize> = (0..pieces.len()).collect();
    for d in drills {
        let (from, to) = (d.from.min(d.to), d.from.max(d.to));
        let bb = d.core.bbox();
        let mut first = None;
        for (i, p) in pieces.iter().enumerate() {
            if (from..=to).contains(&p.layer) && p.within(&d.core, &bb, BARREL_GAP) {
                let root = find(&mut group, i);
                match first {
                    None => first = Some(root),
                    Some(f) => {
                        let f = find(&mut group, f);
                        group[root.max(f)] = root.min(f);
                    }
                }
            }
        }
    }
    let mut parts: BTreeMap<usize, Vec<PadId>> = BTreeMap::new();
    for (pad, patches) in lands {
        let mut on = BTreeSet::new();
        for patch in patches {
            for (i, p) in pieces.iter().enumerate() {
                if p.layer == patch.layer && p.within(&patch.core, &patch.bb, 0) {
                    on.insert(find(&mut group, i));
                }
            }
        }
        for g in on {
            parts.entry(g).or_default().push(*pad);
        }
    }
    let mut islands: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..pieces.len() {
        let g = find(&mut group, i);
        if !parts.contains_key(&g) {
            islands.entry(g).or_default().push(i);
        }
    }
    for members in islands.values() {
        findings.push(Finding::Island {
            pieces: members
                .iter()
                .map(|&i| {
                    let area = pieces[i].area() * M_PER_UNIT * M_PER_UNIT;
                    (layer_index(pieces[i].layer), area)
                })
                .collect(),
            at: point(pieces[members[0]].poly.outer[0]),
        });
    }
    if parts.len() > 1 {
        findings.push(Finding::SplitNet {
            parts: parts.into_values().collect(),
        });
    }
}

fn find(group: &mut [usize], mut i: usize) -> usize {
    while group[i] != i {
        group[i] = group[group[i]];
        i = group[i];
    }
    i
}

/// The polygon engine panics outside about ±1.07 m, so such a board is refused here.
fn check_range(b: &Board) -> Result<(), PdnError> {
    let inside =
        |p: Pt| p.x.unsigned_abs() <= MAX_COORD as u64 && p.y.unsigned_abs() <= MAX_COORD as u64;
    let bad = |what: String| PdnError::InvalidInput {
        field: what,
        reason: "lies more than 1 m from the origin".into(),
    };
    for l in 0..b.copper_count() {
        for c in b.copper_on(l) {
            let r = c.bbox();
            if !inside(r.min) || !inside(r.max) {
                return Err(bad(format!("copper object {}", c.id().0)));
            }
        }
    }
    for p in b.polygons().iter() {
        for s in p.fill.iter().flatten() {
            let r = s.bbox();
            if !inside(r.min) || !inside(r.max) {
                return Err(bad(format!("fill of polygon {}", p.name)));
            }
        }
    }
    for d in drills_of(b) {
        let r = d.shape.bbox();
        if !inside(r.min) || !inside(r.max) {
            return Err(bad(format!("hole of object {}", d.id)));
        }
    }
    let contours = std::iter::once(b.outline()).chain(b.board_cutouts().map(|(_, c)| c));
    for c in contours.filter(|c| !c.is_empty()) {
        let r = c.bbox();
        if !inside(r.min) || !inside(r.max) {
            return Err(bad("board outline".into()));
        }
    }
    Ok(())
}
