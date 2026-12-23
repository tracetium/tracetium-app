//! Global fallback for the walkaround: A* on a rasterised free-space grid of the track
//! centreline in a window around start and target, then octilinear string pulling.
//!
//! The local hull walk (walkaround.rs) is fast and pretty but fails in mazes (overlapping hulls,
//! dead ends). This search is complete up to the grid resolution inside its window:
//! * free space: a cell centre is free iff a dot of the track width there keeps the true capsule
//!   clearance (+ margin) from every obstacle – rasterised lazily per tile, tiles cached per
//!   session;
//! * A* (8-connected, octile metric, integer costs 100/141, deterministic tie-break), one search
//!   continued over growing windows;
//! * the cell path is reduced to its corners and pulled tight with octilinear two-leg shapes
//!   whose segments are verified with the exact collision test – the result is clean by
//!   construction (every emitted segment was checked).
//!
//! Literature: A* (Hart, Nilsson, Raphael 1968); octile-distance grid search and path
//! smoothing as in any-angle planning surveys (Daniel et al., "Theta*", JAIR 2010).

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use crate::geom::{BBox, Coord, Pt};
use crate::item::ClearanceProvider;
use crate::line::{shape, CornerMode};
use crate::walkaround::{walkaround, TrackStyle, WalkPolicy, WalkResult, WalkStatus, HULL_MARGIN};
use crate::world::Obstacles;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchSettings {
    /// Grid pitch; 0 = automatic ((width + max clearance) / 3: the narrowest legal corridor
    /// between two obstacles still contains a grid line).
    pub cell: Coord,
    /// Window margin around bbox(start, target); the search retries with 4× and 12× the margin.
    pub margin: Coord,
    /// Hard cap on the number of grid cells (window shrinks the resolution beyond it).
    pub max_cells: usize,
    /// A* expansion budget over all windows (bounds the time of hopeless searches).
    pub max_expansions: usize,
    /// Expansions per call of a search with a [`SearchCache`] (run 83): a longer search pauses
    /// and the next call with the same input resumes it – the router reports the update
    /// unsettled ([`crate::router::Router::is_settled`]) and refines on idle frames to the
    /// result of the uninterrupted search. Searches without a cache run uninterrupted.
    pub frame_expansions: usize,
}

impl Default for SearchSettings {
    fn default() -> Self {
        SearchSettings {
            cell: 0,
            margin: tr_model::mm(2.0),
            max_cells: 400_000,
            max_expansions: 150_000,
            frame_expansions: FRAME_EXPANSIONS,
        }
    }
}

/// Default [`SearchSettings::frame_expansions`] (≈ 0.12 µs per expansion on the test
/// container: ≈ 7 ms; the 150 000-expansion searches of the hostile router test took 18 ms).
pub const FRAME_EXPANSIONS: usize = 60_000;

/// Side of a raster tile in cells. Free space is rasterised lazily per tile (only where the
/// flood / A* actually looks) and tiles are cached per session: a cell's state depends only on
/// the obstacles near its centre (centres on the global lattice `k·g`), so a tile is the same
/// whatever window asked for it.
const TILE: i64 = 32;

/// Lazily rasterised free space of one track style on the global lattice of pitch `g`.
struct Tiles {
    g: Coord,
    tiles: HashMap<(i64, i64), Box<[bool]>>,
    hits: usize,
    misses: usize,
}

impl Tiles {
    fn new(g: Coord) -> Self {
        Tiles {
            g,
            tiles: HashMap::new(),
            hits: 0,
            misses: 0,
        }
    }
}

/// Source of tiles for a window: obstacles + rules + style and the tile store.
struct Src<'a> {
    obs: &'a dyn Obstacles,
    cp: &'a dyn ClearanceProvider,
    st: &'a TrackStyle,
    tiles: &'a mut Tiles,
}

/// Rasterise tile (ti, tj): cells `ti·TILE ..` × `tj·TILE ..`, centres at `(ci·g, cj·g)`.
fn rasterise_tile(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &TrackStyle,
    g: Coord,
    ti: i64,
    tj: i64,
) -> Box<[bool]> {
    let _p = crate::prof::scope("search.raster");
    let t = TILE as usize;
    let mut free = vec![true; t * t].into_boxed_slice();
    let (ci0, cj0) = (ti * TILE, tj * TILE);
    let tb = BBox {
        min: Pt::new(ci0 * g, cj0 * g),
        max: Pt::new((ci0 + TILE - 1) * g, (cj0 + TILE - 1) * g),
    };
    let probe = st.segment(tb.min, tb.min);
    // superset of everything that can reach a centre in the tile (the `r` test decides)
    let reach = tb.inflate(cp.max_clearance() + st.width + HULL_MARGIN + g);
    for id in obs.in_box(&reach) {
        let o = obs.get(id).expect("listed item");
        if !o.shares_layer(&probe) {
            continue;
        }
        let cl = cp.clearance(&probe, o);
        if cl == 0 && o.net == st.net {
            continue;
        }
        // + g/8: the clearance between two sampled cell centres may dip slightly at round caps
        let r = o.half_width() + cl + st.width / 2 + HULL_MARGIN + g / 8;
        let bb = o.core_bbox().inflate(r);
        let i0 = (bb.min.x.div_euclid(g) - ci0).max(0);
        let j0 = (bb.min.y.div_euclid(g) - cj0).max(0);
        let i1 = (bb.max.x.div_euclid(g) + 1 - ci0).min(TILE - 1);
        let j1 = (bb.max.y.div_euclid(g) + 1 - cj0).min(TILE - 1);
        if i1 < i0 || j1 < j0 {
            continue;
        }
        let rf = r as f64;
        for j in j0..=j1 {
            for i in i0..=i1 {
                let k = j as usize * t + i as usize;
                if free[k] && o.core_dist_point(Pt::new((ci0 + i) * g, (cj0 + j) * g)) < rf {
                    free[k] = false;
                }
            }
        }
    }
    free
}

/// Search window: cells `(ci0 + i, cj0 + j)` for `i < nx`, `j < ny`; cell states are pulled
/// from the tile store on first access (0 = unknown, 1 = free, 2 = blocked).
struct Grid<'a> {
    ci0: i64,
    cj0: i64,
    g: Coord,
    nx: usize,
    ny: usize,
    state: Vec<u8>,
    src: Src<'a>,
}

impl<'a> Grid<'a> {
    fn new(win: BBox, src: Src<'a>) -> Self {
        let g = src.tiles.g;
        let (ci0, cj0) = (win.min.x.div_euclid(g), win.min.y.div_euclid(g));
        let nx = (win.max.x.div_euclid(g) - ci0) as usize + 1;
        let ny = (win.max.y.div_euclid(g) - cj0) as usize + 1;
        Grid {
            ci0,
            cj0,
            g,
            nx,
            ny,
            state: vec![0; nx * ny],
            src,
        }
    }
    fn idx(&self, i: usize, j: usize) -> usize {
        j * self.nx + i
    }
    #[inline]
    fn free(&mut self, k: usize) -> bool {
        if self.state[k] == 0 {
            self.load(k);
        }
        self.state[k] == 1
    }
    /// Copy the tile holding cell `k` into the window states.
    fn load(&mut self, k: usize) {
        let (ci, cj) = (
            self.ci0 + (k % self.nx) as i64,
            self.cj0 + (k / self.nx) as i64,
        );
        let (ti, tj) = (ci.div_euclid(TILE), cj.div_euclid(TILE));
        let Src {
            obs,
            cp,
            st,
            ref mut tiles,
        } = self.src;
        let g = tiles.g;
        let tile: &[bool] = match tiles.tiles.entry((ti, tj)) {
            std::collections::hash_map::Entry::Occupied(e) => {
                tiles.hits += 1;
                e.into_mut()
            }
            std::collections::hash_map::Entry::Vacant(e) => {
                tiles.misses += 1;
                e.insert(rasterise_tile(obs, cp, st, g, ti, tj))
            }
        };
        // intersection of the tile with the window, in window cells
        let i0 = (ti * TILE - self.ci0).max(0);
        let j0 = (tj * TILE - self.cj0).max(0);
        let i1 = (ti * TILE + TILE - 1 - self.ci0).min(self.nx as i64 - 1);
        let j1 = (tj * TILE + TILE - 1 - self.cj0).min(self.ny as i64 - 1);
        for j in j0..=j1 {
            let tr = ((self.cj0 + j - tj * TILE) * TILE) as usize;
            let wr = j as usize * self.nx;
            for i in i0..=i1 {
                let tc = (self.ci0 + i - ti * TILE) as usize;
                self.state[wr + i as usize] = if tile[tr + tc] { 1 } else { 2 };
            }
        }
    }
    fn centre(&self, i: usize, j: usize) -> Pt {
        Pt::new(
            (self.ci0 + i as i64) * self.g,
            (self.cj0 + j as i64) * self.g,
        )
    }
    fn cell_of(&self, p: Pt) -> Option<(usize, usize)> {
        let i = (p.x + self.g / 2).div_euclid(self.g) - self.ci0;
        let j = (p.y + self.g / 2).div_euclid(self.g) - self.cj0;
        (i >= 0 && j >= 0 && (i as usize) < self.nx && (j as usize) < self.ny)
            .then_some((i as usize, j as usize))
    }
    /// Nearest free cell to `p` within two rings.
    fn free_near(&mut self, p: Pt) -> Option<(usize, usize)> {
        let (ci, cj) = self.cell_of(p)?;
        let mut best: Option<(i128, (usize, usize))> = None;
        for dj in -2i64..=2 {
            for di in -2i64..=2 {
                let (i, j) = (ci as i64 + di, cj as i64 + dj);
                if i < 0 || j < 0 || i as usize >= self.nx || j as usize >= self.ny {
                    continue;
                }
                let (i, j) = (i as usize, j as usize);
                let k = self.idx(i, j);
                if !self.free(k) {
                    continue;
                }
                let d = tr_model::units::dist2(self.centre(i, j), p);
                if best.is_none_or(|(bd, _)| d < bd) {
                    best = Some((d, (i, j)));
                }
            }
        }
        best.map(|b| b.1)
    }
}

/// Raster cache for one routing session (same obstacles, same track style): tiles of free
/// space rasterised by earlier searches are reused, so cursor moves near each other do not
/// rasterise again. Clear it whenever the obstacles change (`Router` does on start / layer
/// change / cancel). `hits` / `misses` count tile loads served from the cache / rasterised.
#[derive(Default)]
pub struct SearchCache {
    entry: Option<(CacheKey, Tiles)>,
    /// Recent search results by their whole input (run 80): a resting cursor on a spot the
    /// search cannot reach ran the A* to its expansion cap on every frame (≈ 20 ms). Valid under
    /// the raster's own contract – same `ctx` (world stamp, rules tag); cleared with it.
    memo: Vec<(SearchKey, Option<Vec<Pt>>)>,
    /// Searches answered from `memo`.
    pub memo_hits: usize,
    /// A search paused at its frame budget in the current router update (run 83).
    pending: Vec<Pending>,
    /// The search paused in the previous update, offered to this update's search with the
    /// same input ([`SearchCache::begin_update`]).
    resume: Vec<Pending>,
    /// Frame expansions left in the current update (shared by all its searches; set by the
    /// first search of the update).
    frame_left: Option<usize>,
    /// Consecutive updates at the same cursor that ended with a paused search: from
    /// [`MAX_REFINES`] on an update runs its searches without a frame budget (a guaranteed end
    /// however the caller's flow branches on paused searches). A moving cursor never gets an
    /// unbudgeted frame.
    refines: u32,
    /// Cursor of the last router update (travels with the cache, like the paused searches).
    last_cursor: Option<Pt>,
    /// Inside a router update: searches pause at [`SearchSettings::frame_expansions`]
    /// (other users of the cache always run their searches to the end).
    frame_active: bool,
    /// (world stamp, rules tag) the raster belongs to (set by the router).
    pub(crate) ctx: Option<(u64, u64)>,
    pub hits: usize,
    pub misses: usize,
}

/// Everything a search result depends on besides the obstacle world and rules.
#[derive(Clone, Copy, PartialEq, Eq)]
struct SearchKey {
    st: TrackStyle,
    start: Pt,
    end: Pt,
    s: SearchSettings,
}

/// Search results kept per cache ([`SearchCache::memo`]).
const SEARCH_MEMO: usize = 32;

/// Paused updates in a row after which an update searches without a frame budget.
pub const MAX_REFINES: u32 = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
struct CacheKey {
    width: Coord,
    net: crate::item::NetId,
    layer: crate::item::LayerId,
    g: Coord,
}

/// A paused search: its input, the window group it is in, the expansion budget left and the
/// A* state.
struct Pending {
    key: SearchKey,
    group: usize,
    budget: usize,
    state: AstarState,
}

impl SearchCache {
    /// Start of a router update: a search paused in the last update may be resumed by this
    /// update's search with the same input; anything else drops it.
    pub(crate) fn begin_update(&mut self, cursor: Pt) {
        self.stash_pending();
        self.frame_active = true;
        self.frame_left = None;
        if self.last_cursor != Some(cursor) {
            self.refines = 0;
        }
        self.last_cursor = Some(cursor);
    }

    /// Offer the paused search to the next update (and report settled until then): a router
    /// built per frame by the editor starts its session again every frame with the carried
    /// cache – a matching search still resumes (its input, world stamp and rules tag are the
    /// key, so resuming is exact).
    pub(crate) fn stash_pending(&mut self) {
        let p = std::mem::take(&mut self.pending);
        self.resume.extend(p);
    }

    /// End of a router update: an unclaimed paused search is dropped.
    pub(crate) fn end_update(&mut self) {
        self.resume.clear();
        self.frame_active = false;
        self.frame_left = None;
        self.refines = if self.pending.is_empty() {
            0
        } else {
            self.refines + 1
        };
    }

    /// Forget a paused search (a cancel).
    pub(crate) fn drop_pending(&mut self) {
        self.pending.clear();
        self.resume.clear();
        self.refines = 0;
    }

    /// A search of the current update is paused at its frame budget.
    pub fn is_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn clear(&mut self) {
        self.memo.clear();
        self.pending.clear();
        self.resume.clear();
        self.refines = 0;
        if let Some((_, t)) = self.entry.take() {
            self.hits += t.hits;
            self.misses += t.misses;
        }
    }

    fn tiles_for(&mut self, st: &TrackStyle, g: Coord) -> &mut Tiles {
        let key = CacheKey {
            width: st.width,
            net: st.net,
            layer: st.layer,
            g,
        };
        if !matches!(&self.entry, Some((k, _)) if *k == key) {
            self.clear();
            self.entry = Some((key, Tiles::new(g)));
        }
        &mut self.entry.as_mut().unwrap().1
    }

    /// Whether a raster is held (for tests / diagnostics).
    pub fn has_raster(&self) -> bool {
        self.entry.is_some()
    }

    /// (tile hits, tiles rasterised) so far, including the current entry.
    pub fn stats(&self) -> (usize, usize) {
        let (h, m) = self
            .entry
            .as_ref()
            .map_or((0, 0), |(_, t)| (t.hits, t.misses));
        (self.hits + h, self.misses + m)
    }
}

/// Window snapped outwards to the global grid lattice (multiples of `g`).
fn snap(w: BBox, g: Coord) -> BBox {
    BBox {
        min: Pt::new(w.min.x.div_euclid(g) * g, w.min.y.div_euclid(g) * g),
        max: Pt::new(
            (w.max.x + g - 1).div_euclid(g) * g,
            (w.max.y + g - 1).div_euclid(g) * g,
        ),
    }
}

const DIRS: [(i64, i64, u32); 8] = [
    (1, 0, 100),
    (1, 1, 141),
    (0, 1, 100),
    (-1, 1, 141),
    (-1, 0, 100),
    (-1, -1, 141),
    (0, -1, 100),
    (1, -1, 141),
];

/// Heuristic weight W_NUM / W_DEN (weighted A* would be possible, the path is tightened by
/// string pulling anyway). Run 8: 6/5 needed *more* expansions on the dense boards (greedy
/// dives into dead ends between buses) – plain A* (1/1) stays.
const W_NUM: u32 = 1;
const W_DEN: u32 = 1;

fn octile(a: (usize, usize), b: (usize, usize)) -> u32 {
    let dx = (a.0 as i64 - b.0 as i64).unsigned_abs() as u32;
    let dy = (a.1 as i64 - b.1 as i64).unsigned_abs() as u32;
    let (mn, mx) = (dx.min(dy), dx.max(dy));
    141 * mn + 100 * (mx - mn)
}

/// Flood budget of the closed-pocket test around the target.
const POCKET_BUDGET: usize = 4_000;

/// Heap entries packed into one `u64` (half the size of a tuple, one compare): f (21 bits,
/// saturating), then `KEY_G_MAX - g` (21 bits, saturating: deeper first), then the cell index
/// (22 bits). Saturation only merges priorities of paths > 20 000 cells long (never in a
/// window of ≤ 4 M cells within the expansion budget's reach).
const KEY_G_MAX: u32 = (1 << 21) - 1;
const KEY_IDX_MASK: u64 = (1 << 22) - 1;

#[inline]
fn key(f: u32, g: u32, idx: usize) -> u64 {
    let f = f.min(KEY_G_MAX) as u64;
    let ig = (KEY_G_MAX - g.min(KEY_G_MAX)) as u64;
    (f << 43) | (ig << 22) | idx as u64
}

#[inline]
fn unkey(e: u64) -> (u32, usize) {
    let g = KEY_G_MAX - ((e >> 22) & KEY_G_MAX as u64) as u32;
    (g, (e & KEY_IDX_MASK) as usize)
}

/// A* result: the cell path, or whether the exhausted search ever reached the window border
/// (if not, the target is unreachable whatever the window).
enum Astar {
    Found(Vec<(usize, usize)>),
    Exhausted {
        touched_border: bool,
    },
    OutOfBudget,
    /// The frame budget ran out: the state to continue from.
    Paused(AstarState),
}

/// Everything the A* loop carries (run 83: kept across frames by a paused search).
struct AstarState {
    gcost: Vec<u32>,
    parent: Vec<u32>,
    heap: BinaryHeap<Reverse<u64>>,
    level: usize,
    deferred: Vec<usize>,
    touched_border: bool,
}

/// Cell rectangle `(i0, j0, i1, j1)` (inclusive) of a window inside the grid.
type Bounds = (usize, usize, usize, usize);

/// A* over growing windows: the search runs inside `bounds[0]`; when it is exhausted after
/// touching that window's border, the window grows to the next bounds and the search
/// *continues* – the border nodes are expanded again into the new cells, everything already
/// settled is kept (no restart per window). The last bounds are the grid.
#[allow(clippy::too_many_arguments)]
fn astar(
    grid: &mut Grid,
    s: (usize, usize),
    t: (usize, usize),
    bounds: &[Bounds],
    budget: &mut usize,
    frame: &mut usize,
    resume: Option<AstarState>,
) -> Astar {
    let _p = crate::prof::scope("search.astar");
    let n = grid.nx * grid.ny;
    debug_assert!(n <= KEY_IDX_MASK as usize + 1);
    crate::prof::count("n.cells", n as f64);
    let st = resume.unwrap_or_else(|| {
        let mut st = AstarState {
            gcost: vec![u32::MAX; n],
            parent: vec![u32::MAX; n],
            heap: BinaryHeap::new(),
            level: 0,
            deferred: Vec::new(),
            touched_border: false,
        };
        let si = grid.idx(s.0, s.1);
        st.gcost[si] = 0;
        // ties on f: deeper node first, then index – fewer expansions, deterministic
        st.heap
            .push(Reverse(key(W_NUM * octile(s, t) / W_DEN, 0, si)));
        st
    });
    debug_assert_eq!(st.gcost.len(), n);
    let AstarState {
        mut gcost,
        mut parent,
        mut heap,
        mut level,
        mut deferred,
        mut touched_border,
    } = st;
    loop {
        let (bi0, bj0, bi1, bj1) = bounds[level];
        while let Some(Reverse(e)) = heap.pop() {
            let (gc, k) = unkey(e);
            if gc > gcost[k].min(KEY_G_MAX) {
                continue;
            }
            if *budget == 0 {
                return Astar::OutOfBudget;
            }
            if *frame == 0 {
                heap.push(Reverse(e));
                return Astar::Paused(AstarState {
                    gcost,
                    parent,
                    heap,
                    level,
                    deferred,
                    touched_border,
                });
            }
            *frame -= 1;
            *budget -= 1;
            crate::prof::count("n.expand", 1.0);
            let (i, j) = (k % grid.nx, k / grid.nx);
            if i == bi0 || j == bj0 || i == bi1 || j == bj1 {
                touched_border = true;
                if level + 1 < bounds.len() {
                    deferred.push(k);
                }
            }
            if (i, j) == t {
                let mut out = vec![(i, j)];
                let mut c = k;
                while parent[c] != u32::MAX {
                    c = parent[c] as usize;
                    out.push((c % grid.nx, c / grid.nx));
                }
                out.reverse();
                return Astar::Found(out);
            }
            // free state of the 8 neighbours inside the bounds (each looked up once)
            let mut nb = [usize::MAX; 8];
            for (d, (di, dj, _)) in DIRS.iter().enumerate() {
                let (a, b) = (i as i64 + di, j as i64 + dj);
                if a < bi0 as i64 || b < bj0 as i64 || a > bi1 as i64 || b > bj1 as i64 {
                    continue;
                }
                let m = grid.idx(a as usize, b as usize);
                if grid.free(m) {
                    nb[d] = m;
                }
            }
            for (d, &(di, dj, w)) in DIRS.iter().enumerate() {
                let m = nb[d];
                if m == usize::MAX {
                    continue;
                }
                // no corner cutting between two blocked orthogonal neighbours (DIRS alternates
                // orthogonal / diagonal: the diagonal d sits between d - 1 and d + 1)
                if d % 2 == 1 && (nb[d - 1] == usize::MAX || nb[(d + 1) % 8] == usize::MAX) {
                    continue;
                }
                let ng = gc + w;
                if ng < gcost[m] {
                    gcost[m] = ng;
                    parent[m] = k as u32;
                    let (a, b) = ((i as i64 + di) as usize, (j as i64 + dj) as usize);
                    heap.push(Reverse(key(ng + W_NUM * octile((a, b), t) / W_DEN, ng, m)));
                }
            }
        }
        if !touched_border || level + 1 == bounds.len() {
            return Astar::Exhausted { touched_border };
        }
        // grow: expand the old border nodes again (same g) into the new cells
        level += 1;
        touched_border = false;
        deferred.sort_unstable();
        deferred.dedup();
        for k in deferred.drain(..) {
            let (i, j) = (k % grid.nx, k / grid.nx);
            let gc = gcost[k];
            heap.push(Reverse(key(gc + W_NUM * octile((i, j), t) / W_DEN, gc, k)));
        }
    }
}

/// Flood from `from` (budget-limited). True if its free component is closed inside the window
/// (never touches the border) and does not contain `other`: then no path exists at all.
///
/// The flood is greedy towards the window border (bucket queue on the cell's distance to the
/// nearest border): an open component is recognised after about as many cells as a shortest
/// way out has, a closed one is flooded completely either way – the answer does not depend on
/// the order (a pocket larger than `budget` counts as open in any order).
fn enclosed(grid: &mut Grid, from: (usize, usize), other: (usize, usize), budget: usize) -> bool {
    let _p = crate::prof::scope("search.enclosed");
    let (nx, ny) = (grid.nx, grid.ny);
    let border = |i: usize, j: usize| i.min(j).min(nx - 1 - i).min(ny - 1 - j);
    let mut seen = vec![false; nx * ny];
    let mut buckets: Vec<Vec<(u32, u32)>> = vec![Vec::new(); nx.min(ny) / 2 + 1];
    let mut lo = border(from.0, from.1);
    buckets[lo].push((from.0 as u32, from.1 as u32));
    seen[grid.idx(from.0, from.1)] = true;
    let mut count = 0;
    loop {
        while lo < buckets.len() && buckets[lo].is_empty() {
            lo += 1;
        }
        let Some((i, j)) = buckets.get_mut(lo).and_then(|b| b.pop()) else {
            return true;
        };
        let (i, j) = (i as usize, j as usize);
        if (i, j) == other || lo == 0 {
            return false;
        }
        count += 1;
        crate::prof::count("n.flood", 1.0);
        if count > budget {
            return false;
        }
        for (di, dj, _) in DIRS {
            let (a, b) = ((i as i64 + di) as usize, (j as i64 + dj) as usize);
            let k = grid.idx(a, b);
            if seen[k] || !grid.free(k) {
                continue;
            }
            if di != 0 && dj != 0 && {
                let (p, q) = (grid.idx(a, j), grid.idx(i, b));
                !grid.free(p) || !grid.free(q)
            } {
                continue;
            }
            seen[k] = true;
            let d = border(a, b);
            lo = lo.min(d);
            buckets[d].push((a as u32, b as u32));
        }
    }
}

fn clean_leg(obs: &dyn Obstacles, cp: &dyn ClearanceProvider, st: &TrackStyle, pts: &[Pt]) -> bool {
    pts.windows(2)
        .all(|w| obs.is_clear(&st.segment(w[0], w[1]), cp))
}

/// Octilinear string pulling over `pts` (corner points; consecutive points are connected by
/// clean straight segments). Every emitted leg is collision-checked.
fn pull(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &TrackStyle,
    pts: &[Pt],
) -> Option<Vec<Pt>> {
    let _p = crate::prof::scope("search.pull");
    let mut out = vec![pts[0]];
    let mut i = 0;
    let try_leg = |i: usize, j: usize| -> Option<Vec<Pt>> {
        [
            CornerMode::Mitred45 {
                diagonal_first: false,
            },
            CornerMode::Mitred45 {
                diagonal_first: true,
            },
        ]
        .into_iter()
        .map(|m| shape(pts[i], pts[j], m))
        .find(|leg| clean_leg(obs, cp, st, leg))
    };
    while i + 1 < pts.len() {
        // gallop forward (1, 2, 4, …) while clean, then refine downwards; the direct leg to
        // the end is tried first
        let last = pts.len() - 1;
        let mut next = try_leg(i, last).map(|l| (last, l));
        if next.is_none() {
            let mut good: Option<(usize, Vec<Pt>)> = None;
            let mut step = 1;
            let mut bad = last;
            while i + step < last {
                match try_leg(i, i + step) {
                    Some(l) => good = Some((i + step, l)),
                    None => {
                        bad = i + step;
                        break;
                    }
                }
                step *= 2;
            }
            if let Some((g, _)) = &good {
                // linear refine between the last good and the first bad candidate (≤ 8 tries)
                let g = *g;
                for j in (g + 1..bad).rev().take(8) {
                    if let Some(l) = try_leg(i, j) {
                        good = Some((j, l));
                        break;
                    }
                }
            }
            next = good;
        }
        let (j, leg) = next?;
        out.extend_from_slice(&leg[1..]);
        i = j;
    }
    crate::geom::simplify(&mut out);
    Some(out)
}

/// Find a clean octilinear path from `start` to `end`, or `None`.
pub fn search_route(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &TrackStyle,
    start: Pt,
    end: Pt,
    s: &SearchSettings,
) -> Option<Vec<Pt>> {
    search_route_cached(obs, cp, st, start, end, s, None)
}

/// [`search_route`] reusing rasterised free space from `cache`. Results are identical with and
/// without the cache: windows are snapped to the global lattice `k·g`, and a cell's state only
/// depends on obstacles within reach of it.
pub fn search_route_cached(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &TrackStyle,
    start: Pt,
    end: Pt,
    s: &SearchSettings,
    cache: Option<&mut SearchCache>,
) -> Option<Vec<Pt>> {
    let Some(c) = cache else {
        return match search_route_inner(obs, cp, st, start, end, s, None, None) {
            Outcome::Done(r) => r,
            Outcome::Paused(_) => unreachable!("no frame budget without a cache"),
        };
    };
    let key = SearchKey {
        st: *st,
        start,
        end,
        s: *s,
    };
    if let Some((_, r)) = c.memo.iter().find(|(k, _)| *k == key) {
        c.memo_hits += 1;
        return r.clone();
    }
    // a search of this input paused in the last update continues
    let resume = c
        .resume
        .iter()
        .position(|p| p.key == key)
        .map(|i| c.resume.swap_remove(i));
    let r = match search_route_inner(obs, cp, st, start, end, s, Some(&mut *c), resume) {
        Outcome::Done(r) => r,
        Outcome::Paused(mut p) => {
            crate::prof::count("n.paused", 1.0);
            p.key = key;
            c.pending.push(*p);
            return None;
        }
    };
    if c.memo.len() == SEARCH_MEMO {
        c.memo.remove(0);
    }
    c.memo.push((key, r.clone()));
    r
}

/// A search's answer, or its paused state (only with a cache: frame budget).
enum Outcome {
    Done(Option<Vec<Pt>>),
    Paused(Box<Pending>),
}

#[allow(clippy::too_many_arguments)]
fn search_route_inner(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &TrackStyle,
    start: Pt,
    end: Pt,
    s: &SearchSettings,
    cache: Option<&mut SearchCache>,
    resume: Option<Pending>,
) -> Outcome {
    let mut frame = match cache.as_deref() {
        Some(c) if c.frame_active && c.refines < MAX_REFINES => {
            c.frame_left.unwrap_or(s.frame_expansions)
        }
        _ => usize::MAX,
    };
    let mut cache = cache;
    let r = search_route_run(
        obs,
        cp,
        st,
        start,
        end,
        s,
        cache.as_deref_mut(),
        resume,
        &mut frame,
    );
    if let Some(c) = cache {
        if c.frame_active && c.refines < MAX_REFINES {
            c.frame_left = Some(frame);
        }
    }
    match r {
        Ok(r) => Outcome::Done(r),
        Err(p) => Outcome::Paused(p),
    }
}

#[allow(clippy::too_many_arguments)]
fn search_route_run(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &TrackStyle,
    start: Pt,
    end: Pt,
    s: &SearchSettings,
    mut cache: Option<&mut SearchCache>,
    resume: Option<Pending>,
    frame: &mut usize,
) -> Result<Option<Vec<Pt>>, Box<Pending>> {
    // an end point in collision can never be reached (the walkaround reports Partial)
    if !clean_leg(obs, cp, st, &[start, start]) || !clean_leg(obs, cp, st, &[end, end]) {
        return Ok(None);
    }
    // start and end on different sides of the board outline (or a cut-out): no path at all.
    // Without this the A* floods the whole board interior (or everything outside it) up to its
    // expansion cap – a cursor dragged off the board cost ≈ 15 – 25 ms per frame (run 81).
    if obs.separated(start, end, st.layer) {
        crate::prof::count("n.separated", 1.0);
        return Ok(None);
    }
    let base_g = if s.cell > 0 {
        s.cell
    } else {
        ((st.width + cp.max_clearance()) / 3).max(1)
    };
    let (resume_group, mut budget, mut resume_state) = match resume {
        Some(p) => (p.group, p.budget, Some(p.state)),
        None => (0, s.max_expansions, None),
    };
    // the packed A* keys hold cell indices < 2^22 (with headroom for the lattice snap)
    let max_cells = s.max_cells.min(4_000_000);
    // windows (margin 1×, 4×, 12×) with their pitch: the base pitch unless the window is too big
    let wins: Vec<(BBox, Coord)> = [s.margin, 4 * s.margin, 12 * s.margin]
        .into_iter()
        .map(|margin| {
            let win = BBox::of_points(start, end).inflate(margin);
            let area = ((win.max.x - win.min.x) / base_g + 1) as f64
                * ((win.max.y - win.min.y) / base_g + 1) as f64;
            let g = if area > max_cells as f64 {
                (base_g as f64 * (area / max_cells as f64).sqrt()).ceil() as Coord
            } else {
                base_g
            };
            (snap(win, g), g)
        })
        .collect();
    // the base-pitch windows are searched as one growing A* in the largest of them; each
    // coarser window afterwards on its own (rare: very long connections)
    let nbase = wins.iter().take_while(|w| w.1 == base_g).count();
    let mut groups: Vec<&[(BBox, Coord)]> = Vec::new();
    if nbase > 0 {
        groups.push(&wins[..nbase]);
    }
    for k in nbase..wins.len() {
        groups.push(&wins[k..=k]);
    }
    for (gi, group) in groups.into_iter().enumerate() {
        if gi < resume_group {
            continue; // done in the frames before
        }
        let resumed = if gi == resume_group {
            resume_state.take()
        } else {
            None
        };
        let (win, g) = *group.last().unwrap();
        let _w =
            crate::prof::scope(["search.win1", "search.win4", "search.win12"][group.len() - 1]);
        // only the base resolution is cached (coarser fallback grids are rare)
        let mut local = Tiles::new(g);
        let tiles = match cache.as_deref_mut() {
            Some(c) if g == base_g => c.tiles_for(st, g),
            _ => &mut local,
        };
        let mut grid = Grid::new(win, Src { obs, cp, st, tiles });
        let bounds: Vec<Bounds> = group
            .iter()
            .map(|(w, _)| {
                let (i0, j0) = (
                    w.min.x.div_euclid(g) - grid.ci0,
                    w.min.y.div_euclid(g) - grid.cj0,
                );
                let (i1, j1) = (
                    w.max.x.div_euclid(g) - grid.ci0,
                    w.max.y.div_euclid(g) - grid.cj0,
                );
                (i0 as usize, j0 as usize, i1 as usize, j1 as usize)
            })
            .collect();
        let (Some(a), Some(b)) = (grid.free_near(start), grid.free_near(end)) else {
            continue;
        };
        // closed pocket around the target: unreachable – A* from the start would flood the
        // whole outer region in vain (pockets found in the fuzz runs: median 290, max ≈ 3 500
        // cells; larger budgets mostly flood board regions inside the outline in vain). A
        // pocket around the start needs no test: A* exhausts it just as fast.
        // (a resumed search passed this test in its first frame)
        if resumed.is_none() && enclosed(&mut grid, b, a, POCKET_BUDGET) {
            return Ok(None);
        }
        let cells = match astar(&mut grid, a, b, &bounds, &mut budget, frame, resumed) {
            Astar::Found(c) => c,
            Astar::Exhausted {
                touched_border: false,
            } => return Ok(None),
            Astar::Exhausted {
                touched_border: true,
            } => continue,
            Astar::OutOfBudget => return Ok(None),
            Astar::Paused(state) => {
                return Err(Box::new(Pending {
                    key: SearchKey {
                        st: *st,
                        start,
                        end,
                        s: *s,
                    },
                    group: gi,
                    budget,
                    state,
                }))
            }
        };
        // corners of the cell path (direction changes)
        let mut pts = vec![start];
        for k in 0..cells.len() {
            let keep = k == 0 || k + 1 == cells.len() || {
                let (p, c, n) = (cells[k - 1], cells[k], cells[k + 1]);
                (c.0 as i64 - p.0 as i64, c.1 as i64 - p.1 as i64)
                    != (n.0 as i64 - c.0 as i64, n.1 as i64 - c.1 as i64)
            };
            if keep {
                pts.push(grid.centre(cells[k].0, cells[k].1));
            }
        }
        pts.push(end);
        crate::geom::simplify(&mut pts);
        if let Some(p) = pull(obs, cp, st, &pts) {
            return Ok(Some(p));
        }
    }
    Ok(None)
}

/// Walkaround first (fast, hugs obstacles); when it cannot reach the target, the grid search.
pub fn walk_or_search(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &TrackStyle,
    proposal: Vec<Pt>,
    policy: WalkPolicy,
    max_iter: u32,
    s: &SearchSettings,
) -> WalkResult {
    walk_or_search_cached(obs, cp, st, proposal, policy, max_iter, s, None)
}

/// [`walk_or_search`] with a session raster cache for the search.
#[allow(clippy::too_many_arguments)]
pub fn walk_or_search_cached(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    st: &TrackStyle,
    proposal: Vec<Pt>,
    policy: WalkPolicy,
    max_iter: u32,
    s: &SearchSettings,
    cache: Option<&mut SearchCache>,
) -> WalkResult {
    let (start, end) = (proposal[0], *proposal.last().unwrap());
    let r = {
        let _p = crate::prof::scope("walkaround");
        walkaround(obs, cp, st, proposal, policy, max_iter)
    };
    if r.status != WalkStatus::Partial {
        return r;
    }
    match search_route_cached(obs, cp, st, start, end, s, cache) {
        Some(path) => WalkResult {
            path,
            status: WalkStatus::Done,
            iterations: r.iterations,
        },
        None => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_keys_order_like_the_tuple() {
        // (f asc, g desc, idx asc), round trip of g and idx
        let cases = [
            (5, 3, 9),
            (5, 4, 2),
            (5, 4, 7),
            (6, 0, 0),
            (100, 99, 4_000_000),
        ];
        for w in cases.windows(2) {
            let (a, b) = (w[0], w[1]);
            let (ka, kb) = (key(a.0, a.1, a.2), key(b.0, b.1, b.2));
            let ta = (a.0, u32::MAX - a.1, a.2);
            let tb = (b.0, u32::MAX - b.1, b.2);
            assert_eq!(ka.cmp(&kb), ta.cmp(&tb), "{a:?} {b:?}");
        }
        for (f, g, i) in cases {
            assert_eq!(unkey(key(f, g, i)), (g, i));
        }
        // saturation keeps the order monotone
        assert!(key(KEY_G_MAX + 5, 0, 0) >= key(KEY_G_MAX - 1, 0, 0));
    }
}
