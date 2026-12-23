//! Item store with a uniform-grid spatial index. Deterministic: all queries
//! return ids in ascending order.
//!
//! Cheap clones: the items live in a shared, frozen base store (`Arc`, so a world stays `Send + Sync`) plus a small private
//! delta (inserted items, removed base ids). Cloning copies only the delta; a world built from
//! scratch keeps folding its delta into the base while the base is not shared (amortised), so
//! an imported board clones in microseconds instead of milliseconds (router layer changes,
//! incremental drag pushes copy the world).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::Arc;

use crate::geom::{BBox, Coord, Pt};
use crate::item::{collides, ClearanceProvider, Item, ItemId, LayerId, Shape};

/// Small multiplicative hasher for integer grid keys (deterministic, no dependency).
#[derive(Default, Clone, Copy)]
pub struct CellHasher(u64);

impl Hasher for CellHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0.rotate_left(5) ^ *b as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
    }
    fn write_i64(&mut self, i: i64) {
        self.0 = (self.0.rotate_left(5) ^ i as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

/// Hasher for item ids (dense small integers): one multiply (run 59 – the ordered map was the
/// largest single self cost of `World::get`).
#[derive(Default, Clone, Copy)]
pub struct IdHasher(u64);

impl Hasher for IdHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0.rotate_left(8) ^ *b as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        }
    }
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0 ^ i).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

type ItemMap = HashMap<ItemId, Item, BuildHasherDefault<IdHasher>>;

type Grid = HashMap<(i64, i64), Vec<(ItemId, BBox)>, BuildHasherDefault<CellHasher>>;

/// Flat copy of a [`Store`]'s grid (run 61): the occupied cell range as one array of cell
/// offsets into one entry array – a query walks rows of cells without hashing a key per cell.
/// Built lazily for the shared, frozen base of a world (see [`Store::query_flat`]).
#[derive(Clone)]
struct Flat {
    x0: i64,
    y0: i64,
    nx: i64,
    ny: i64,
    /// `nx · ny + 1` offsets into `ents`, row-major (y outer).
    offs: Vec<u32>,
    ents: Vec<(ItemId, BBox)>,
}

impl Flat {
    /// `None` when the occupied range is sparse (far more cells than occupied ones) or too big.
    fn build(grid: &Grid) -> Option<Flat> {
        let mut keys = grid.keys();
        let &(fx, fy) = keys.next()?;
        let (mut x0, mut y0, mut x1, mut y1) = (fx, fy, fx, fy);
        for &(x, y) in keys {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
        let (nx, ny) = (x1 - x0 + 1, y1 - y0 + 1);
        let n = nx.checked_mul(ny)?;
        let total: usize = grid.values().map(|v| v.len()).sum();
        if n > 4 * grid.len() as i64 + 4096 || total >= u32::MAX as usize {
            return None;
        }
        let mut offs = Vec::with_capacity(n as usize + 1);
        let mut ents = Vec::with_capacity(total);
        for y in y0..=y1 {
            for x in x0..=x1 {
                offs.push(ents.len() as u32);
                if let Some(v) = grid.get(&(x, y)) {
                    ents.extend_from_slice(v);
                }
            }
        }
        offs.push(ents.len() as u32);
        Some(Flat {
            x0,
            y0,
            nx,
            ny,
            offs,
            ents,
        })
    }

    fn query_into(&self, c: Coord, b: &BBox, out: &mut Vec<ItemId>) {
        let qx0 = (b.min.x.div_euclid(c) - self.x0).max(0);
        let qy0 = (b.min.y.div_euclid(c) - self.y0).max(0);
        let qx1 = (b.max.x.div_euclid(c) - self.x0).min(self.nx - 1);
        let qy1 = (b.max.y.div_euclid(c) - self.y0).min(self.ny - 1);
        if qx0 > qx1 || qy0 > qy1 {
            return;
        }
        for y in qy0..=qy1 {
            let row = (y * self.nx) as usize;
            // one row's cells are contiguous in `ents`
            let (lo, hi) = (
                self.offs[row + qx0 as usize] as usize,
                self.offs[row + qx1 as usize + 1] as usize,
            );
            out.extend(
                self.ents[lo..hi]
                    .iter()
                    .filter(|(_, bb)| bb.intersects(b))
                    .map(|(id, _)| *id & !SPARSE),
            );
        }
    }
}

impl Flat {
    /// Some entry intersecting `b` passes `f` (run 65); each item tested once – in the first
    /// cell of its box's overlap with the query's cells.
    fn any(&self, c: Coord, b: &BBox, f: &mut dyn FnMut(ItemId) -> bool) -> bool {
        let (bx0, by0) = (b.min.x.div_euclid(c), b.min.y.div_euclid(c));
        let qx0 = (bx0 - self.x0).max(0);
        let qy0 = (by0 - self.y0).max(0);
        let qx1 = (b.max.x.div_euclid(c) - self.x0).min(self.nx - 1);
        let qy1 = (b.max.y.div_euclid(c) - self.y0).min(self.ny - 1);
        if qx0 > qx1 || qy0 > qy1 {
            return false;
        }
        let mut seen = Vec::new();
        for y in qy0..=qy1 {
            let row = (y * self.nx) as usize;
            for x in qx0..=qx1 {
                let (lo, hi) = (
                    self.offs[row + x as usize] as usize,
                    self.offs[row + x as usize + 1] as usize,
                );
                let (cx, cy) = (x + self.x0, y + self.y0);
                // the first cell of the overlap: the item starts in this column / row, or
                // this is the query's first one (no division per entry)
                let (lx, ly) = (
                    if cx == bx0 { Coord::MIN } else { cx * c },
                    if cy == by0 { Coord::MIN } else { cy * c },
                );
                for (id, bb) in &self.ents[lo..hi] {
                    if bb.min.x >= lx
                        && bb.min.y >= ly
                        && bb.intersects(b)
                        && first_visit(&mut seen, *id)
                        && f(*id & !SPARSE)
                    {
                        return true;
                    }
                }
            }
        }
        false
    }
}

/// Queries since the last change of a [`Store`] (decides when its [`Flat`] copy pays off).
#[derive(Default)]
struct QueryCount(std::sync::atomic::AtomicUsize);

impl Clone for QueryCount {
    fn clone(&self) -> Self {
        QueryCount(std::sync::atomic::AtomicUsize::new(
            self.0.load(std::sync::atomic::Ordering::Relaxed),
        ))
    }
}

/// Items + grid index (the base or the delta of a [`World`]).
#[derive(Clone, Default)]
struct Store {
    /// Items by id (hash lookup); `ids` keeps the ascending order for iteration.
    items: ItemMap,
    ids: BTreeSet<ItemId>,
    grid: Grid,
    /// Flat copy of `grid` (`None` inside: not worth it); reset by every change.
    flat: std::sync::OnceLock<Option<Flat>>,
    queries: QueryCount,
}

impl Store {
    fn changed(&mut self) {
        self.flat = std::sync::OnceLock::new();
        *self.queries.0.get_mut() = 0;
    }

    /// [`Self::query_into`] through the flat copy once the store has answered enough queries
    /// since its last change to amortise building it (a sixteenth of an entry per query –
    /// a base store mutated between queries, e.g. while a world is built, keeps hashing).
    fn query_flat(&self, cell: Coord, b: &BBox, out: &mut Vec<ItemId>) {
        if let Some(f) = self.flat.get() {
            match f {
                Some(f) => f.query_into(cell, b, out),
                None => self.query_into(cell, b, out),
            }
            return;
        }
        let n = self
            .queries
            .0
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if n >= 64 && n >= self.items.len() / 16 {
            if let Some(f) = self.flat.get_or_init(|| Flat::build(&self.grid)) {
                f.query_into(cell, b, out);
                return;
            }
        }
        self.query_into(cell, b, out);
    }

    /// [`Self::query_flat`] as an existence test (run 65): some id whose box intersects `b`
    /// passes `f`; no list, no sort; each item tested once.
    fn any(&self, cell: Coord, b: &BBox, f: &mut dyn FnMut(ItemId) -> bool) -> bool {
        if self.items.is_empty() {
            return false;
        }
        if let Some(f0) = self.flat.get() {
            if let Some(fl) = f0 {
                return fl.any(cell, b, f);
            }
        } else {
            let n = self
                .queries
                .0
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if n >= 64 && n >= self.items.len() / 16 {
                if let Some(fl) = self.flat.get_or_init(|| Flat::build(&self.grid)) {
                    return fl.any(cell, b, f);
                }
            }
        }
        let c = cell;
        let (bx0, by0) = (b.min.x.div_euclid(c), b.min.y.div_euclid(c));
        let mut seen = Vec::new();
        let mut test = |k: &(i64, i64), v: &Vec<(ItemId, BBox)>| {
            // (a cell before the query's first column / row – the huge-box scan visits it –
            // holds no first cell of an overlap)
            if k.0 < bx0 || k.1 < by0 {
                return false;
            }
            let (lx, ly) = (
                if k.0 == bx0 { Coord::MIN } else { k.0 * c },
                if k.1 == by0 { Coord::MIN } else { k.1 * c },
            );
            v.iter().any(|(id, bb)| {
                bb.min.x >= lx
                    && bb.min.y >= ly
                    && bb.intersects(b)
                    && first_visit(&mut seen, *id)
                    && f(*id & !SPARSE)
            })
        };
        let ncells =
            (b.max.x.div_euclid(c) - bx0 + 1) as u128 * (b.max.y.div_euclid(c) - by0 + 1) as u128;
        if ncells > self.grid.len() as u128 {
            self.grid.iter().any(|(k, v)| test(k, v))
        } else {
            cells(c, b).any(|k| self.grid.get(&k).is_some_and(|v| test(&k, v)))
        }
    }

    fn insert(&mut self, cell: Coord, it: Item) {
        self.changed();
        let id = it.id;
        let bb = it.bbox();
        for_cover(cell, &it, &bb, &mut |k, cb, sparse| {
            let e = if sparse { id | SPARSE } else { id };
            self.grid.entry(k).or_default().push((e, cb));
        });
        self.items.insert(id, it);
        self.ids.insert(id);
    }

    fn remove(&mut self, cell: Coord, id: ItemId) -> Option<Item> {
        let it = self.items.remove(&id)?;
        self.changed();
        self.ids.remove(&id);
        let grid = &mut self.grid;
        for_cover(cell, &it, &it.bbox(), &mut |k, _, _| {
            if let Some(v) = grid.get_mut(&k) {
                v.retain(|&(x, _)| x & !SPARSE != id);
            }
        });
        Some(it)
    }

    /// Ids whose bbox intersects `b` (unsorted, may repeat).
    fn query_into(&self, cell: Coord, b: &BBox, out: &mut Vec<ItemId>) {
        if self.items.is_empty() {
            return;
        }
        let c = cell;
        let ncells = (b.max.x.div_euclid(c) - b.min.x.div_euclid(c) + 1) as u128
            * (b.max.y.div_euclid(c) - b.min.y.div_euclid(c) + 1) as u128;
        if ncells > self.grid.len() as u128 {
            // huge query box: scanning the occupied cells is cheaper than enumerating all cells
            for v in self.grid.values() {
                out.extend(
                    v.iter()
                        .filter(|(_, bb)| bb.intersects(b))
                        .map(|(id, _)| *id & !SPARSE),
                );
            }
        } else {
            for k in cells(c, b) {
                if let Some(v) = self.grid.get(&k) {
                    out.extend(
                        v.iter()
                            .filter(|(_, bb)| bb.intersects(b))
                            .map(|(id, _)| *id & !SPARSE),
                    );
                }
            }
        }
    }
}

/// Cells a grid entry of `it` (box `bb`) goes into, with the box stored there (run 80). Most
/// items: every cell of the box, the box itself. A slanted track whose box spans more than
/// [`SPARSE_MIN_CELLS`] cells: only the cells its copper can touch (per column, the cells the
/// segment crosses within the column, grown by its half width), each with the box clipped to
/// that cell. Before, a long diagonal track went into every cell of its box – a 1 m track from a
/// cursor far off the board put ≈ 400 000 entries into the grid, and every query near it paid.
///
/// Queries stay exact for copper: a copper point of the item inside a query box lies in a
/// covered cell, inside that cell's clipped box. The run 65 first-cell rule of `any` (an item
/// is tested in the first cell of its box's overlap with the query) holds for the clipped boxes
/// as for whole ones – a clipped box starts in its own cell, so such an item is tested in every
/// covered cell of the query instead (never missed, at worst tested again).
fn for_cover(c: Coord, it: &Item, bb: &BBox, f: &mut dyn FnMut((i64, i64), BBox, bool)) {
    let (x0, x1) = (bb.min.x.div_euclid(c), bb.max.x.div_euclid(c));
    let (y0, y1) = (bb.min.y.div_euclid(c), bb.max.y.div_euclid(c));
    let n = (x1 - x0 + 1) as u128 * (y1 - y0 + 1) as u128;
    let seg = match it.shape {
        crate::item::Shape::Track { a, b, .. } if a.x != b.x && a.y != b.y => Some((a, b)),
        _ => None,
    };
    let Some((a, b)) = seg.filter(|_| n > SPARSE_MIN_CELLS) else {
        for k in cells(c, bb) {
            f(k, *bb, false);
        }
        return;
    };
    // the copper lies within `r` of the segment (half width, rounded up, plus a unit)
    let r = it.half_width() + 2;
    let (p, q) = if a.x <= b.x { (a, b) } else { (b, a) };
    let (dx, dy) = ((q.x - p.x) as f64, (q.y - p.y) as f64);
    for x in x0..=x1 {
        // the segment's part within the column grown by `r`, as its y range
        let (lo, hi) = ((x * c - r).max(p.x), ((x + 1) * c - 1 + r).min(q.x));
        if lo > hi {
            continue;
        }
        let y_at = |xx: Coord| p.y as f64 + dy * ((xx - p.x) as f64 / dx);
        let (ya, yb) = (y_at(lo), y_at(hi));
        let (ymin, ymax) = (
            ya.min(yb).floor() as Coord - r,
            ya.max(yb).ceil() as Coord + r,
        );
        let (cy0, cy1) = (ymin.div_euclid(c).max(y0), ymax.div_euclid(c).min(y1));
        for y in cy0..=cy1 {
            let cell = BBox {
                min: Pt::new(x * c, y * c),
                max: Pt::new((x + 1) * c - 1, (y + 1) * c - 1),
            };
            let cb = BBox {
                min: Pt::new(bb.min.x.max(cell.min.x), bb.min.y.max(cell.min.y)),
                max: Pt::new(bb.max.x.min(cell.max.x), bb.max.y.min(cell.max.y)),
            };
            f((x, y), cb, true);
        }
    }
}

/// Grid entries of a sparse track ([`for_cover`]) carry this bit in their id (ids stay far
/// below it). `any` tests such an item once per query through [`first_visit`] – its clipped
/// boxes start in every covered cell, so the first-cell rule alone would test it in each.
const SPARSE: ItemId = 1 << 62;

/// Entry `e` not tested yet in this query: always for whole-box entries (the first-cell rule
/// already makes them unique), once per id for sparse ones (`seen` holds those tested).
fn first_visit(seen: &mut Vec<ItemId>, e: ItemId) -> bool {
    if e & SPARSE == 0 {
        return true;
    }
    if seen.contains(&e) {
        return false;
    }
    seen.push(e);
    true
}

/// Slanted tracks whose box spans more cells than this go into the cells their copper touches
/// only ([`for_cover`]).
const SPARSE_MIN_CELLS: u128 = 16;

fn cells(c: Coord, b: &BBox) -> impl Iterator<Item = (i64, i64)> {
    let (x0, x1) = (b.min.x.div_euclid(c), b.max.x.div_euclid(c));
    let (y0, y1) = (b.min.y.div_euclid(c), b.max.y.div_euclid(c));
    (x0..=x1).flat_map(move |x| (y0..=y1).map(move |y| (x, y)))
}

/// The delta is folded into an unshared base once it holds this many entries.
const FOLD_AT: usize = 64;

#[derive(Clone)]
pub struct World {
    cell: Coord,
    next_id: ItemId,
    /// Frozen items, shared between clones.
    base: Arc<Store>,
    /// Base ids removed in this world.
    removed: BTreeSet<ItemId>,
    /// Items inserted in this world (never ids that are live in the base).
    delta: Store,
    /// Board object each imported item came from (see `crate::model::import`).
    origins: Arc<BTreeMap<ItemId, tr_model::ObjectId>>,
    /// Drill of imported vias (the router's via shape has no hole).
    holes: Arc<BTreeMap<ItemId, Coord>>,
    /// Imported items that are pad drills (a bare non-plated hole, or the drill of a plated pad
    /// imported next to its lands): RefEDA object kind "Hole" for per-kind clearance tables.
    drills: Arc<BTreeSet<ItemId>>,
    /// `crate::model::import` added the drills of plated pads (the board's clearance rules have
    /// a per-kind "Hole" gap).
    pad_drills: bool,
    /// Content stamp: equal stamps ⇒ equal content (clones share it; every edit takes a fresh
    /// one). Used to keep caches across frames (`Router::with_search_cache`).
    stamp: u64,
    /// Copper layer count of the board this world was imported from (0 = not imported).
    copper_layers: u8,
    /// Closed wall rings (board outline, cut-outs) registered at import (run 81, see [`Ring`]).
    rings: Arc<Vec<Ring>>,
}

/// A closed chain of wall tracks (run 81): the board outline or a cut-out, imported as one thin
/// locked track per edge on every copper layer. While every edge's wall is live (same id, same
/// end points, same layer), no copper on that layer can get from one side of the ring to the
/// other without crossing a wall – a route between the two sides is impossible, and the grid
/// search can say so at once instead of flooding the whole board (or everything outside it).
#[derive(Clone, Debug)]
pub struct Ring {
    pts: Vec<Pt>,
    bbox: BBox,
    /// Per layer: the wall item of edge `i` (`pts[i]` → `pts[(i + 1) % n]`).
    walls: Vec<(LayerId, Vec<ItemId>)>,
}

impl Ring {
    /// `pts`: the ring's corners (at least 3, not repeated at the end).
    pub fn new(pts: Vec<Pt>) -> Option<Ring> {
        if pts.len() < 3 {
            return None;
        }
        let mut bbox = BBox::of_points(pts[0], pts[0]);
        for p in &pts {
            bbox.min = Pt::new(bbox.min.x.min(p.x), bbox.min.y.min(p.y));
            bbox.max = Pt::new(bbox.max.x.max(p.x), bbox.max.y.max(p.y));
        }
        Some(Ring {
            pts,
            bbox,
            walls: Vec::new(),
        })
    }

    pub fn points(&self) -> &[Pt] {
        &self.pts
    }

    /// Registers the walls of `layer` (edge order).
    pub fn set_walls(&mut self, layer: LayerId, ids: Vec<ItemId>) {
        assert_eq!(ids.len(), self.pts.len());
        self.walls.retain(|(l, _)| *l != layer);
        self.walls.push((layer, ids));
    }

    /// Every edge of the ring has its wall on `layer` (live in `obs` and kept by `keep`).
    fn closed_on<'a>(&self, layer: LayerId, get: impl Fn(ItemId) -> Option<&'a Item>) -> bool {
        let Some((_, ids)) = self.walls.iter().find(|(l, _)| *l == layer) else {
            return false;
        };
        let n = self.pts.len();
        ids.iter().enumerate().all(|(i, id)| {
            get(*id).is_some_and(|it| match it.shape {
                Shape::Track { a, b, layer: l, .. } => {
                    l == layer && a == self.pts[i] && b == self.pts[(i + 1) % n]
                }
                _ => false,
            })
        })
    }

    /// Even-odd point in polygon (a point on the ring's line may land on either side – copper
    /// there collides with the wall anyway).
    pub fn inside(&self, p: Pt) -> bool {
        if p.x < self.bbox.min.x
            || p.x > self.bbox.max.x
            || p.y < self.bbox.min.y
            || p.y > self.bbox.max.y
        {
            return false;
        }
        let n = self.pts.len();
        let mut inside = false;
        for i in 0..n {
            let (a, b) = (self.pts[i], self.pts[(i + 1) % n]);
            if (a.y > p.y) != (b.y > p.y) {
                // x of the edge at p.y compared with p.x, exactly (i128)
                let lhs = (p.x as i128 - a.x as i128) * (b.y as i128 - a.y as i128);
                let rhs = (p.y as i128 - a.y as i128) * (b.x as i128 - a.x as i128);
                let left = if b.y > a.y { lhs < rhs } else { lhs > rhs };
                if left {
                    inside = !inside;
                }
            }
        }
        inside
    }
}

static STAMPS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn fresh_stamp() -> u64 {
    STAMPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Anything the walkaround can route around: the board, a shove overlay, or a small item set.
pub trait Obstacles {
    /// Ids of items colliding with `probe`, ascending.
    fn colliding(&self, probe: &Item, cp: &dyn ClearanceProvider) -> Vec<ItemId>;
    /// [`Self::colliding`] restricted to items passing `keep` (run 60): the filter runs before
    /// the exact clearance test, so filtering wrappers ([`crate::tune::FixedOnly`],
    /// `diffpair::Without*`) no longer pay for exact tests of items they drop. Same ids as
    /// `colliding` followed by `retain(keep(get(id)))`.
    fn colliding_kept(
        &self,
        probe: &Item,
        cp: &dyn ClearanceProvider,
        keep: &dyn Fn(&Item) -> bool,
    ) -> Vec<ItemId> {
        let mut v = self.colliding(probe, cp);
        v.retain(|id| self.get(*id).is_some_and(keep));
        v
    }
    /// No item passing `keep` collides with `probe` (run 65): `colliding_kept(..).is_empty()`
    /// without building the id list – the implementations stop at the first collision.
    fn clear_kept(
        &self,
        probe: &Item,
        cp: &dyn ClearanceProvider,
        keep: &dyn Fn(&Item) -> bool,
    ) -> bool {
        self.colliding_kept(probe, cp, keep).is_empty()
    }
    /// Nothing collides with `probe`: `colliding(..).is_empty()` (run 65).
    fn is_clear(&self, probe: &Item, cp: &dyn ClearanceProvider) -> bool {
        self.clear_kept(probe, cp, &|_| true)
    }
    fn get(&self, id: ItemId) -> Option<&Item>;
    /// Proven unreachable (run 81): a closed wall ring whose walls on `layer` are all live
    /// obstacles passing `keep` has `a` and `b` on different sides, so no copper path on `layer`
    /// connects them. `false` = unknown. Wrappers that hide items narrow `keep` the way they
    /// narrow `colliding_kept`.
    fn separated_kept(&self, a: Pt, b: Pt, layer: LayerId, keep: &dyn Fn(&Item) -> bool) -> bool {
        let _ = (a, b, layer, keep);
        false
    }
    /// [`Self::separated_kept`] with every item kept.
    fn separated(&self, a: Pt, b: Pt, layer: LayerId) -> bool {
        self.separated_kept(a, b, layer, &|_| true)
    }
    /// Live items whose bounding box intersects `b`, ascending.
    fn in_box(&self, b: &BBox) -> Vec<ItemId>;
    /// [`Self::in_box`] with the items (run 58: one lookup per item, or none for a shove
    /// overlay's repeated box).
    fn items_in_box(&self, b: &BBox) -> Vec<&Item> {
        self.in_box(b)
            .into_iter()
            .filter_map(|id| self.get(id))
            .collect()
    }
}

impl Obstacles for World {
    fn colliding(&self, probe: &Item, cp: &dyn ClearanceProvider) -> Vec<ItemId> {
        World::colliding(self, probe, cp)
    }
    fn colliding_kept(
        &self,
        probe: &Item,
        cp: &dyn ClearanceProvider,
        keep: &dyn Fn(&Item) -> bool,
    ) -> Vec<ItemId> {
        let b = probe.bbox().inflate(cp.max_clearance());
        self.query_bbox(&b)
            .into_iter()
            .filter(|id| {
                *id != probe.id && {
                    let o = self.get(*id).unwrap();
                    keep(o) && collides(probe, o, cp)
                }
            })
            .collect()
    }
    fn clear_kept(
        &self,
        probe: &Item,
        cp: &dyn ClearanceProvider,
        keep: &dyn Fn(&Item) -> bool,
    ) -> bool {
        let b = probe.bbox().inflate(cp.max_clearance());
        !self.any_in_bbox(&b, &mut |o| {
            o.id != probe.id && keep(o) && collides(probe, o, cp)
        })
    }
    fn get(&self, id: ItemId) -> Option<&Item> {
        World::get(self, id)
    }
    fn separated_kept(&self, a: Pt, b: Pt, layer: LayerId, keep: &dyn Fn(&Item) -> bool) -> bool {
        self.separated_where(a, b, layer, keep)
    }
    fn in_box(&self, b: &BBox) -> Vec<ItemId> {
        self.query_bbox(b)
    }
    fn items_in_box(&self, b: &BBox) -> Vec<&Item> {
        let ids = self.query_bbox(b);
        let mut out = Vec::with_capacity(ids.len());
        out.extend(ids.into_iter().filter_map(|id| self.get(id)));
        out
    }
}

/// A small, linearly scanned obstacle set (e.g. the pushers in one shove step).
/// Items are addressed by their own `id`, which must be unique within the set.
#[derive(Clone, Debug, Default)]
pub struct ItemSet(pub Vec<Item>);

impl Obstacles for ItemSet {
    fn colliding(&self, probe: &Item, cp: &dyn ClearanceProvider) -> Vec<ItemId> {
        let mut v: Vec<ItemId> = self
            .0
            .iter()
            .filter(|o| o.id != probe.id && collides(probe, o, cp))
            .map(|o| o.id)
            .collect();
        v.sort_unstable();
        v
    }
    fn colliding_kept(
        &self,
        probe: &Item,
        cp: &dyn ClearanceProvider,
        keep: &dyn Fn(&Item) -> bool,
    ) -> Vec<ItemId> {
        let mut v: Vec<ItemId> = self
            .0
            .iter()
            .filter(|o| o.id != probe.id && keep(o) && collides(probe, o, cp))
            .map(|o| o.id)
            .collect();
        v.sort_unstable();
        v
    }
    fn clear_kept(
        &self,
        probe: &Item,
        cp: &dyn ClearanceProvider,
        keep: &dyn Fn(&Item) -> bool,
    ) -> bool {
        !self
            .0
            .iter()
            .any(|o| o.id != probe.id && keep(o) && collides(probe, o, cp))
    }
    fn get(&self, id: ItemId) -> Option<&Item> {
        self.0.iter().find(|o| o.id == id)
    }
    fn in_box(&self, b: &BBox) -> Vec<ItemId> {
        let mut v: Vec<ItemId> = self
            .0
            .iter()
            .filter(|o| o.bbox().intersects(b))
            .map(|o| o.id)
            .collect();
        v.sort_unstable();
        v
    }
}

impl World {
    /// `cell` should be a few track pitches (e.g. 1 mm).
    pub fn new(cell: Coord) -> Self {
        assert!(cell > 0);
        World {
            cell,
            next_id: 1,
            base: Arc::new(Store::default()),
            removed: BTreeSet::new(),
            delta: Store::default(),
            origins: Arc::new(BTreeMap::new()),
            holes: Arc::new(BTreeMap::new()),
            drills: Arc::new(BTreeSet::new()),
            pad_drills: false,
            stamp: fresh_stamp(),
            copper_layers: 0,
            rings: Arc::new(Vec::new()),
        }
    }

    /// Registers a closed wall ring (see [`Ring`]); `crate::model::import` adds the outline and
    /// the cut-outs.
    pub fn add_ring(&mut self, r: Ring) {
        Arc::make_mut(&mut self.rings).push(r);
    }

    pub fn rings(&self) -> &[Ring] {
        &self.rings
    }

    /// Forgets the registered rings (the walls stay): searches then prove separation the slow
    /// way – for tests comparing both.
    pub fn clear_rings(&mut self) {
        self.rings = Arc::new(Vec::new());
    }

    /// `a` and `b` lie on different sides of a registered ring whose walls on `layer` are all
    /// live and pass `keep`: no copper path on `layer` connects them.
    pub fn separated_where(
        &self,
        a: Pt,
        b: Pt,
        layer: LayerId,
        keep: &dyn Fn(&Item) -> bool,
    ) -> bool {
        self.rings.iter().any(|r| {
            r.inside(a) != r.inside(b)
                && r.closed_on(layer, |id| self.get(id).filter(|it| keep(it)))
        })
    }

    /// Content stamp (see the field): two worlds with the same stamp hold the same items.
    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    /// Copper layer count recorded by `crate::model::import` (0 for hand-built worlds).
    pub fn copper_layers(&self) -> u8 {
        self.copper_layers
    }

    pub fn set_copper_layers(&mut self, n: u8) {
        self.copper_layers = n;
    }

    /// Remove every item imported from one of `objs` (with its origin and drill entries).
    /// Returns the number of items removed.
    pub fn remove_imported(&mut self, objs: &BTreeSet<tr_model::ObjectId>) -> usize {
        if objs.is_empty() {
            return 0;
        }
        let ids: Vec<ItemId> = self
            .origins
            .iter()
            .filter(|(_, o)| objs.contains(o))
            .map(|(i, _)| *i)
            .collect();
        if ids.is_empty() {
            return 0;
        }
        let origins = Arc::make_mut(&mut self.origins);
        for i in &ids {
            origins.remove(i);
        }
        let holes = Arc::make_mut(&mut self.holes);
        for i in &ids {
            holes.remove(i);
        }
        if !self.drills.is_empty() {
            let drills = Arc::make_mut(&mut self.drills);
            for i in &ids {
                drills.remove(i);
            }
        }
        for i in &ids {
            self.remove(*i);
        }
        self.stamp = fresh_stamp();
        ids.len()
    }

    /// Fresh ids handed out by [`World::insert`] start at `next` or above.
    pub fn reserve_ids(&mut self, next: ItemId) {
        self.next_id = self.next_id.max(next);
    }

    /// Insert and remember the board object the item came from.
    pub fn insert_with_origin(&mut self, it: Item, origin: tr_model::ObjectId) -> ItemId {
        let id = self.insert(it);
        Arc::make_mut(&mut self.origins).insert(id, origin);
        id
    }

    /// Remember the drill of an imported via.
    pub fn set_via_hole(&mut self, id: ItemId, hole: Coord) {
        self.stamp = fresh_stamp();
        Arc::make_mut(&mut self.holes).insert(id, hole);
    }

    /// Drill of an imported via.
    pub fn via_hole(&self, id: ItemId) -> Option<Coord> {
        self.holes.get(&id).copied()
    }

    /// Mark an imported item as a pad drill (see the `drills` field).
    pub fn mark_drill(&mut self, id: ItemId) {
        self.stamp = fresh_stamp();
        Arc::make_mut(&mut self.drills).insert(id);
    }

    /// Is the item a pad drill (RefEDA object kind "Hole")?
    pub fn is_drill(&self, id: ItemId) -> bool {
        self.drills.contains(&id)
    }

    /// Were the drills of plated pads imported (see `crate::model::import`)?
    pub fn pad_drills(&self) -> bool {
        self.pad_drills
    }

    pub fn set_pad_drills(&mut self, yes: bool) {
        self.pad_drills = yes;
    }

    /// Board object of an imported item (None for items created by the router).
    pub fn origin(&self, id: ItemId) -> Option<tr_model::ObjectId> {
        self.origins.get(&id).copied()
    }

    fn in_base(&self, id: ItemId) -> bool {
        !self.removed.contains(&id) && self.base.items.contains_key(&id)
    }

    /// Fold the delta into the base when the base is not shared (amortised O(1) per edit).
    fn maybe_fold(&mut self) {
        if self.delta.items.len() + self.removed.len() < FOLD_AT {
            return;
        }
        if let Some(base) = Arc::get_mut(&mut self.base) {
            for id in std::mem::take(&mut self.removed) {
                base.remove(self.cell, id);
            }
            let mut items = std::mem::take(&mut self.delta.items);
            for id in std::mem::take(&mut self.delta.ids) {
                base.insert(self.cell, items.remove(&id).unwrap());
            }
            self.delta.grid.clear();
        }
    }

    /// Insert; an id of 0 is replaced by a fresh one. Returns the id. Inserting an id that is
    /// already present replaces that item.
    pub fn insert(&mut self, mut it: Item) -> ItemId {
        if it.id == 0 {
            it.id = self.next_id;
        }
        self.next_id = self.next_id.max(it.id + 1);
        self.stamp = fresh_stamp();
        let id = it.id;
        if self.delta.items.is_empty() && self.removed.is_empty() {
            if let Some(base) = Arc::get_mut(&mut self.base) {
                // unshared, no delta: edit the base in place
                if base.items.contains_key(&id) {
                    base.remove(self.cell, id);
                }
                base.insert(self.cell, it);
                return id;
            }
        }
        if self.delta.items.contains_key(&id) {
            self.delta.remove(self.cell, id);
        } else if self.in_base(id) {
            self.removed.insert(id);
        }
        self.delta.insert(self.cell, it);
        self.maybe_fold();
        id
    }

    pub fn remove(&mut self, id: ItemId) -> Option<Item> {
        self.stamp = fresh_stamp();
        if let Some(it) = self.delta.remove(self.cell, id) {
            return Some(it);
        }
        if !self.in_base(id) {
            return None;
        }
        if self.delta.items.is_empty() && self.removed.is_empty() {
            if let Some(base) = Arc::get_mut(&mut self.base) {
                return base.remove(self.cell, id);
            }
        }
        self.removed.insert(id);
        let it = self.base.items[&id].clone();
        self.maybe_fold();
        Some(it)
    }

    pub fn get(&self, id: ItemId) -> Option<&Item> {
        if !self.delta.items.is_empty() {
            if let Some(it) = self.delta.items.get(&id) {
                return Some(it);
            }
        }
        if !self.removed.is_empty() && self.removed.contains(&id) {
            return None;
        }
        self.base.items.get(&id)
    }

    pub fn len(&self) -> usize {
        self.base.items.len() - self.removed.len() + self.delta.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// All items, ascending id.
    pub fn iter(&self) -> impl Iterator<Item = &Item> {
        let (base, delta) = (&*self.base, &self.delta);
        let mut a = base
            .ids
            .iter()
            .filter(|id| !self.removed.contains(id))
            .map(|id| &base.items[id])
            .peekable();
        let mut b = delta.ids.iter().map(|id| &delta.items[id]).peekable();
        std::iter::from_fn(move || match (a.peek(), b.peek()) {
            (Some(x), Some(y)) => {
                if x.id < y.id {
                    a.next()
                } else {
                    b.next()
                }
            }
            (Some(_), None) => a.next(),
            (None, _) => b.next(),
        })
    }

    /// Ids whose bbox intersects `b`, ascending.
    pub fn query_bbox(&self, b: &BBox) -> Vec<ItemId> {
        let mut out = Vec::with_capacity(32); // (run 58: most queries are small – no regrowth)
        self.base.query_flat(self.cell, b, &mut out);
        if !self.removed.is_empty() {
            out.retain(|id| !self.removed.contains(id));
        }
        self.delta.query_into(self.cell, b, &mut out);
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Some live item whose box intersects `b` passes `f` (run 65: [`Self::query_bbox`] as an
    /// existence test – no id list, no sort; each item tested once, in no particular order).
    pub fn any_in_bbox(&self, b: &BBox, f: &mut dyn FnMut(&Item) -> bool) -> bool {
        self.base.any(self.cell, b, &mut |id| {
            (self.removed.is_empty() || !self.removed.contains(&id))
                && f(self.base.items.get(&id).unwrap())
        }) || self.delta.any(self.cell, b, &mut |id| {
            f(self.delta.items.get(&id).unwrap())
        })
    }

    /// Nothing collides with `probe` (run 65: [`Obstacles::is_clear`], stops at the first hit).
    pub fn is_clear(&self, probe: &Item, cp: &dyn ClearanceProvider) -> bool {
        <Self as Obstacles>::is_clear(self, probe, cp)
    }

    /// Items colliding with `probe` (which need not be in the world), ascending.
    pub fn colliding(&self, probe: &Item, cp: &dyn ClearanceProvider) -> Vec<ItemId> {
        let b = probe.bbox().inflate(cp.max_clearance());
        self.query_bbox(&b)
            .into_iter()
            .filter(|id| *id != probe.id && collides(probe, self.get(*id).unwrap(), cp))
            .collect()
    }
}
