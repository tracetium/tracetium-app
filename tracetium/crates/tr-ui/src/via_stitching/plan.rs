//! Which stitching vias fit: a grid of points inside the copper of one net, each of them tried against the rules.
//!
//! A point stays when the whole land of the via lies in copper of the net on every chosen layer, touches no pad, via
//! or hole and stays on the board. Then all vias are put on a copy of the board and the design rule check
//! ([`tr_check::OnlineState`] with every type it has, and the solder mask slivers of the batch check) says which of
//! them break a rule; those are left out. So the rules are read in one place only, and a rule the check learns later
//! (a keep-out for vias, say) holds here at once.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use tr_check::{BatchOptions, OnlineState, Violation};
use tr_geom::board::{GeomBoard, Kind};
use tr_geom::dist::{core_dist, core_dist_below, core_of, Core, CoreKind};
use tr_geom::shape::{Poly, Shape};
use tr_model::units::{file_len, mm};
use tr_model::{
    Board, BoardBuilder, Coord, Layer, NetId, ObjectId, Point, Rect, RegionKind, RuleType, ViaId,
};

/// More vias than this in one run are refused: a pitch typed too small, not a wish.
const MOST: usize = 20_000;

/// The most points of the grid that are looked at, inside the copper or not.
const MOST_TRIED: Coord = 4_000_000;
/// What is said then.
const TOO_FINE: &str = "More than 20000 vias would fit. Choose a larger grid.";

/// Arcs in copper are cut to chords this far from the true curve; the land keeps this much more distance.
const TOL: Coord = tr_model::units::UNITS_PER_UM;

/// What the window asks for.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub net: NetId,
    /// Copper layers (stack indices) on which the via has to stand in copper of the net.
    pub layers: BTreeSet<u8>,
    /// Distance of two neighbours in a row, and of two rows.
    pub pitch: Coord,
    /// Every second row starts half a pitch to the right.
    pub offset_rows: bool,
    pub diameter: Coord,
    pub hole: Coord,
    /// Only inside the copper of these pours, fills and regions. None = everywhere on the net.
    pub inside: Option<Vec<ObjectId>>,
}

/// The vias that fit, and what the others failed on.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    pub at: Vec<Point>,
    /// Points of the grid inside the copper that were left out, by reason (a rule type, or [`ON_PAD`]).
    pub left_out: BTreeMap<String, usize>,
}

/// Reason of a point whose via would touch a pad, another via or a hole.
pub const ON_PAD: &str = "on a pad, via or hole";
/// Reason of a point whose via would stand in a keep-out.
pub const IN_KEEPOUT: &str = "in a keep-out";
/// Reason of a point whose via would cut a plane apart.
pub const IN_PLANE: &str = "too close to another hole or an edge in a plane";
/// Reason of a point whose via would reach over the board edge or into a cut-out.
pub const OFF_BOARD: &str = "over the board edge";

impl Plan {
    pub fn left(&self) -> usize {
        self.left_out.values().sum()
    }

    fn leave(&mut self, why: &str, n: usize) {
        if n > 0 {
            *self.left_out.entry(why.to_string()).or_default() += n;
        }
    }
}

/// What does not belong to an area, as an area: the distance from a point to it is the depth inside the area.
struct Outside(Core);

impl Outside {
    fn of(rings: impl IntoIterator<Item = Vec<Point>>) -> Option<Outside> {
        let rings: Vec<Vec<Point>> = rings.into_iter().filter(|r| r.len() > 2).collect();
        let points = || rings.iter().flatten();
        let far = mm(10.0);
        let min = Point::new(points().map(|p| p.x).min()?, points().map(|p| p.y).min()?);
        let max = Point::new(points().map(|p| p.x).max()?, points().map(|p| p.y).max()?);
        let r = Rect::new(
            min - Point::new(far, far),
            Point::new(max.x + far, max.y + far),
        );
        let frame = vec![
            r.min,
            Point::new(r.max.x, r.min.y),
            r.max,
            Point::new(r.min.x, r.max.y),
        ];
        let area = Shape::Polygon(Poly {
            outer: frame,
            holes: rings,
        });
        Some(Outside(core_of(&area, TOL)))
    }

    /// Is the circle of radius `r` about `p` inside the area?
    fn holds(&self, p: Point, r: Coord) -> bool {
        let b = self.0.core_bbox();
        let inside = p.x > b.min.x && p.x < b.max.x && p.y > b.min.y && p.y < b.max.y;
        inside && core_dist_below(&point(p), &self.0, r as f64).is_none()
    }

    /// The box around the area itself.
    fn extent(&self) -> Rect {
        let (b, far) = (self.0.core_bbox(), mm(10.0));
        let far = Point::new(far, far);
        Rect {
            min: Point::new(b.min.x + far.x, b.min.y + far.y),
            max: b.max - far,
        }
    }
}

fn point(p: Point) -> Core {
    Core::new(CoreKind::Point(p), 0.0)
}

/// One coherent source of copper of the net on one layer.
struct Copper {
    layer: u8,
    /// The pour, fill or region; None = a plane.
    of: Option<ObjectId>,
    area: Outside,
}

fn rings(shapes: &[tr_model::Shape]) -> Vec<Vec<Point>> {
    let contours = shapes
        .iter()
        .flat_map(|s| std::iter::once(&s.outer).chain(&s.holes));
    contours.map(|c| c.flatten(TOL)).collect()
}

/// The areas of copper of `net`: poured polygons, fills, solid regions and planes.
fn copper_of(b: &Board, net: NetId) -> Vec<Copper> {
    let mut out = Vec::new();
    let mut add = |layer: u8, of: Option<ObjectId>, rings: Vec<Vec<Point>>| {
        out.extend(Outside::of(rings).map(|area| Copper { layer, of, area }));
    };
    for p in b.polygons().iter().filter(|p| p.net == Some(net)) {
        if let (Layer::Copper(l), Some(fill)) = (p.layer, &p.fill) {
            add(l, Some(p.id.into()), rings(fill));
        }
    }
    for f in b.fills().iter().filter(|f| f.net == Some(net)) {
        if let Layer::Copper(l) = f.layer {
            add(l, Some(f.id.into()), vec![f.contour().flatten(TOL)]);
        }
    }
    let solid = |r: &&tr_model::Region| r.net == Some(net) && r.kind == RegionKind::Copper;
    for r in b.regions().iter().filter(solid) {
        if let Layer::Copper(l) = r.layer {
            add(l, Some(r.id.into()), rings(std::slice::from_ref(&r.shape)));
        }
    }
    if tr_geom::plane::plane_mask(b) != 0 {
        for (l, _, shapes) in tr_geom::plane::plane_shapes(b)
            .into_iter()
            .filter(|p| p.1 == Some(net))
        {
            add(l, None, rings(&shapes));
        }
    }
    out
}

/// The nets with areas of copper, and the copper layers these are on.
pub fn layers_by_net(b: &Board) -> BTreeMap<NetId, BTreeSet<u8>> {
    let pours = b.polygons().iter().filter(|p| p.fill.is_some());
    let solid = b.regions().iter().filter(|r| r.kind == RegionKind::Copper);
    let planes = tr_geom::plane::plane_mask(b);
    let planes = (0..b.copper_count()).filter(|l| planes >> l & 1 == 1);
    let areas = pours
        .map(|p| (p.net, p.layer))
        .chain(b.fills().iter().map(|f| (f.net, f.layer)))
        .chain(solid.map(|r| (r.net, r.layer)))
        .chain(planes.map(|l| (tr_geom::plane::plane_net_of(b, l), Layer::Copper(l))));
    let mut out: BTreeMap<NetId, BTreeSet<u8>> = BTreeMap::new();
    for area in areas {
        if let (Some(net), Layer::Copper(l)) = area {
            out.entry(net).or_default().insert(l);
        }
    }
    out
}

/// Does `id` hold copper a via can stand in: a poured polygon, a fill or a solid region on copper, with a net?
pub fn area_net(b: &Board, id: ObjectId) -> Option<NetId> {
    let copper = |l: Layer| matches!(l, Layer::Copper(_));
    let pour = b.polygons().iter().find(|p| ObjectId::from(p.id) == id);
    let fill = b.fills().iter().find(|f| ObjectId::from(f.id) == id);
    let region = b.regions().iter().find(|r| ObjectId::from(r.id) == id);
    pour.filter(|p| copper(p.layer) && p.fill.is_some())
        .and_then(|p| p.net)
        .or_else(|| fill.filter(|f| copper(f.layer)).and_then(|f| f.net))
        .or_else(|| {
            region
                .filter(|r| copper(r.layer) && r.kind == RegionKind::Copper)
                .and_then(|r| r.net)
        })
}

/// Why these numbers cannot be used at all.
pub fn refusal(o: &Options) -> Option<&'static str> {
    if o.hole <= 0 || o.diameter <= o.hole {
        Some("The hole has to be smaller than the diameter.")
    } else if o.pitch <= o.diameter {
        Some("The grid has to be larger than the diameter: the vias would touch.")
    } else if o.layers.len() < 2 {
        Some("Choose two layers at least: a stitching via joins copper on different layers.")
    } else {
        None
    }
}

const FAR_PLANES: &str =
    "The copper of the plane layers is not computed: the board or an object on it reaches farther \
    than 1.07 m from the origin.";

/// The vias of `o` that fit on `board`. None when `stop` was set meanwhile.
pub fn plan(board: &Board, o: &Options, stop: &AtomicBool) -> Result<Option<Plan>, String> {
    if let Some(why) = refusal(o) {
        return Err(why.into());
    }
    if tr_geom::reach::plane_board(board).1.is_some() {
        return Err(FAR_PLANES.into());
    }
    let mut out = Plan::default();
    let grid = points(board, o)?;
    let free = free_of_pads(board, o, grid, &mut out);
    let free = beside_planes(board, o, free, &mut out);
    if stop.load(Ordering::Relaxed) {
        return Ok(None);
    }
    out.at = allowed(board, o, free, stop, &mut out);
    Ok((!stop.load(Ordering::Relaxed)).then_some(out))
}

/// The points of the grid whose land lies in the copper of the net on every chosen layer. The grid starts at the
/// relative origin of the board, so a second run hits the same points.
fn points(board: &Board, o: &Options) -> Result<Vec<Point>, String> {
    let copper = copper_of(board, o.net);
    let on = |c: &&Copper| o.layers.contains(&c.layer);
    // a selection says where; the net has to have copper there on all chosen layers all the same
    let chosen = |c: &&Copper| {
        o.inside
            .as_ref()
            .is_none_or(|s| c.of.is_some_and(|id| s.contains(&id)))
    };
    let r = o.diameter / 2 + TOL;
    let area = (copper.iter().filter(on).filter(chosen))
        .fold(Rect::EMPTY, |a, c| a.union(c.area.extent()));
    if area.is_empty() {
        return Ok(Vec::new());
    }
    let (from, at) = (board.origin(), |n: i64| n * o.pitch);
    let rows = (area.min.y - from.y).div_euclid(o.pitch)..=(area.max.y - from.y) / o.pitch + 1;
    let columns =
        (area.min.x - from.x).div_euclid(o.pitch) - 1..=(area.max.x - from.x) / o.pitch + 1;
    let tries = (rows.end() - rows.start() + 1).saturating_mul(columns.end() - columns.start() + 1);
    if tries > MOST_TRIED {
        return Err(TOO_FINE.into());
    }
    let mut out = Vec::new();
    for row in rows {
        let shift = if o.offset_rows && row.rem_euclid(2) == 1 {
            o.pitch / 2
        } else {
            0
        };
        for column in columns.clone() {
            let p = Point::new(
                file_len(from.x + at(column) + shift),
                file_len(from.y + at(row)),
            );
            let within = |c: &Copper| c.area.holds(p, r);
            let mut picked = copper.iter().filter(on).filter(chosen);
            if !picked.any(within)
                || !(o.layers.iter()).all(|l| copper.iter().filter(|c| c.layer == *l).any(within))
            {
                continue;
            }
            out.push(p);
            if out.len() > MOST {
                return Err(TOO_FINE.into());
            }
        }
    }
    Ok(out)
}

/// The points whose via touches no pad, via or hole, whatever its net, and stays on the board.
fn free_of_pads(board: &Board, o: &Options, grid: Vec<Point>, out: &mut Plan) -> Vec<Point> {
    let g: GeomBoard = tr_geom::model::from_model(board);
    let r = o.diameter / 2 + TOL;
    let outline = Outside::of([board.outline().flatten(TOL)]);
    let cutouts = board.board_cutouts().filter_map(|(_, c)| {
        let ring = c.flatten(TOL);
        (ring.len() > 2).then(|| {
            let hole = Shape::Polygon(Poly {
                outer: ring,
                holes: Vec::new(),
            });
            core_of(&hole, TOL)
        })
    });
    let cutouts: Vec<Core> = cutouts.collect();
    let on_pad = |p: Point| {
        let land = core_of(&Shape::Circle { c: p, r }, TOL);
        let near = |l: u8| {
            let touched = g.index.query_box(l, land.bbox());
            touched.filter_map(|id| g.get(id)).any(|x| {
                let parts = x.parts.iter().filter(|part| part.layers.has(l));
                (matches!(x.kind, Kind::Pad | Kind::Via) || x.parts.iter().any(|part| part.hole))
                    && parts
                        .into_iter()
                        .any(|part| core_dist(&land, &part.core) <= land.r + part.core.r)
            })
        };
        (0..board.copper_count()).any(near)
    };
    let mut keep = Vec::with_capacity(grid.len());
    for p in grid {
        if outline.as_ref().is_some_and(|b| !b.holds(p, r))
            || cutouts.iter().any(|c| core_dist(&point(p), c) < r as f64)
        {
            out.leave(OFF_BOARD, 1);
        } else if on_pad(p) {
            out.leave(ON_PAD, 1);
        } else {
            keep.push(p);
        }
    }
    keep
}

/// A via makes a hole in the plane of another net, and a ring with spokes in one of its own. The points stay whose
/// holes touch neither each other nor another edge of the plane: so no plane falls into pieces, and the copper between
/// two holes is as wide as the width rule asks for.
fn beside_planes(board: &Board, o: &Options, at: Vec<Point>, out: &mut Plan) -> Vec<Point> {
    let Some(first) = at
        .first()
        .filter(|_| tr_geom::plane::plane_mask(board) != 0)
    else {
        return at;
    };
    let (one, ids) = with_vias(board, o, &[*first]);
    let mut planes: Vec<(Coord, Coord, Outside, Vec<Core>)> = Vec::new();
    for (l, net, shapes) in tr_geom::plane::plane_shapes(board) {
        let opts = tr_geom::plane::PlaneOpts::default();
        let cut = |id: &ObjectId| tr_geom::plane::cut_of(&one, *id, l, net, &opts);
        let cut = ids.keys().filter_map(cut);
        let cut = cut.flat_map(|c| tr_geom::model::to_model_shapes(&c));
        let points = cut.flat_map(|s| s.outer.flatten(TOL));
        let reach = points.map(|p| {
            let (dx, dy) = ((p.x - first.x) as f64, (p.y - first.y) as f64);
            dx.hypot(dy).ceil() as Coord
        });
        if let Some(r) = reach.max() {
            let web = board.width_rule(net, Layer::Copper(l)).min.max(0) + 2 * TOL;
            let pieces = shapes.iter().filter(|s| s.outer.flatten(TOL).len() > 2);
            let pieces = pieces.map(|s| {
                let area = Shape::Polygon(Poly {
                    outer: s.outer.flatten(TOL),
                    holes: s.holes.iter().map(|h| h.flatten(TOL)).collect(),
                });
                core_of(&area, TOL)
            });
            let pieces: Vec<Core> = pieces.collect();
            planes.extend(Outside::of(rings(&shapes)).map(|o| (r, web, o, pieces)));
        }
    }
    let apart = planes.iter().map(|(r, web, ..)| 2 * r + web).max();
    let Some(apart) = apart else {
        return at;
    };
    let whole = |p: Point| {
        planes.iter().all(|(r, web, outside, copper)| {
            let far = |c: &Core| core_dist_below(&point(p), c, (r + web) as f64).is_none();
            outside.holds(p, r + web) || copper.iter().all(far)
        })
    };
    let cell = |p: Point| (p.x.div_euclid(apart), p.y.div_euclid(apart));
    let mut taken: BTreeMap<(Coord, Coord), Vec<Point>> = BTreeMap::new();
    let mut keep = Vec::with_capacity(at.len());
    for p in at {
        let (x, y) = cell(p);
        let near = (x - 1..=x + 1).flat_map(|x| (y - 1..=y + 1).map(move |y| (x, y)));
        let close = |q: &Point| ((p.x - q.x) as f64).hypot((p.y - q.y) as f64) < apart as f64;
        if !whole(p) || near.filter_map(|c| taken.get(&c)).flatten().any(close) {
            out.leave(IN_PLANE, 1);
        } else {
            taken.entry((x, y)).or_default().push(p);
            keep.push(p);
        }
    }
    keep
}

/// A copy of the board with the vias on it.
fn with_vias(board: &Board, o: &Options, at: &[Point]) -> (Board, BTreeMap<ObjectId, usize>) {
    let mut b = BoardBuilder::from_board(board.clone());
    let ids = add(&mut b, o, at);
    let numbered = ids.into_iter().enumerate();
    (b.build(), numbered.map(|(i, id)| (id.into(), i)).collect())
}

/// Places the vias.
pub fn add(b: &mut BoardBuilder, o: &Options, at: &[Point]) -> Vec<ViaId> {
    let via = |p: &Point| b.add_via(*p, o.diameter, o.hole, Some(o.net));
    at.iter().map(via).collect()
}

/// The points whose vias break no rule, on the board and among each other.
fn allowed(
    board: &Board,
    o: &Options,
    at: Vec<Point>,
    stop: &AtomicBool,
    out: &mut Plan,
) -> Vec<Point> {
    if at.is_empty() {
        return at;
    }
    let types: BTreeSet<RuleType> = tr_check::online_types().collect();
    let (full, vias) = with_vias(board, o, &at);
    let mut found = OnlineState::new(&full, &types).violations();
    if stop.load(Ordering::Relaxed) {
        return Vec::new();
    }
    let slivers = BatchOptions {
        types: BTreeSet::from([RuleType::MinimumSolderMaskSliver]),
        stop_after: 0,
        polygon_necks: false,
        ..BatchOptions::default()
    };
    found.extend(tr_check::run_batch(&full, &slivers, stop, &mut |_| ()).violations);
    let mut gone = vec![false; at.len()];
    let of = |v: &Violation| -> Vec<usize> {
        let mine = v.objects.iter().filter_map(|id| vias.get(id));
        mine.copied().collect()
    };
    // the keep-outs that are areas of their own (a KiCad board): the design rule check does not list them
    let g = tr_geom::model::from_model(&full);
    for v in tr_geom::model::check_keepouts(&g, &full) {
        if let Some(i) = vias.get(&ObjectId(v.a)) {
            out.leave(IN_KEEPOUT, usize::from(!gone[*i]));
            gone[*i] = true;
        }
    }
    // first what stands against the board, then pairs of the new vias: the later one goes
    for v in found.iter().filter(|v| of(v).len() == 1) {
        for i in of(v) {
            out.leave(v.type_name(), usize::from(!gone[i]));
            gone[i] = true;
        }
    }
    for v in &found {
        let pair = of(v);
        if pair.len() < 2 || pair.iter().any(|i| gone[*i]) {
            continue;
        }
        if let Some(last) = pair.into_iter().max() {
            out.leave(v.type_name(), 1);
            gone[last] = true;
        }
    }
    let kept = |gone: &[bool]| -> Vec<Point> {
        let left = at.iter().zip(gone).filter(|(_, g)| !**g);
        left.map(|(p, _)| *p).collect()
    };
    kept(&gone)
}
