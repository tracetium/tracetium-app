//! Tiled copper pour with incremental re-pour (DESIGN.md §5).
//!
//! The zone bbox is split into a grid of tiles. Each tile is poured on its own
//! with [`crate::pour`]'s core (obstacles whose bbox touches the tile plus the
//! pour reach) on the zone clipped to the tile grown by a margin, then clipped
//! to the exact tile rectangle. Booleans commute with clipping, and the margin
//! covers the min-width opening, so the union of the tile pieces equals the
//! untiled pour.
//!
//! Connectivity across tiles: a piece edge lying exactly on a tile side is an
//! interval on that grid line; pieces of neighbouring tiles whose intervals
//! overlap with positive length are the same copper (union-find). Islands =
//! components with no piece touching a same-net anchor object.
//!
//! An edit re-pours only the tiles within the pour reach of the changed
//! bboxes and then redoes the (cheap) global connectivity pass.

use crate::board::{GeomBoard, NetId};
use crate::boolean::{self, snap_down, Shapes};
use crate::drc::ClearanceRule;
use crate::index::{LayerId, ObjId};
use crate::pour::{
    anchored_pieces, pour_core, pour_reach_on, rect_shapes, rings_of, PourOpts, Zone,
};
use crate::shape::*;

/// One tile's cached result.
#[derive(Clone, Debug)]
pub struct Tile {
    pub rect: BBox,
    /// Copper pieces clipped to `rect` (islands not yet removed).
    pub pieces: Shapes,
    /// Area of each piece (model units²).
    pub areas: Vec<f64>,
    pub anchored: Vec<bool>,
    /// Intervals on the four sides: (lo, hi, piece) – order L, R, B, T.
    sides: [Vec<(Coord, Coord, u32)>; 4],
    pub obstacles: usize,
}

fn rect_shapes_rot(r: [Pt; 4]) -> Shapes {
    vec![vec![crate::range::grown_ring(r.to_vec())]]
}

/// Spokes of one thermal relief: asked for vs actually connected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThermalCheck {
    pub id: ObjId,
    pub expected: u8,
    pub connected: u8,
}

impl ThermalCheck {
    pub fn starved(&self) -> bool {
        self.connected < self.expected
    }
}

pub struct TiledPour {
    pub layer: LayerId,
    pub net: Option<NetId>,
    pub zone: Zone,
    pub opts: PourOpts,
    /// Lattice tile edge (multiple of the boolean grid) and the lattice index
    /// of tile 0: tile (ix, iy) covers [(ix0+ix)·tile, (ix0+ix+1)·tile] × …
    /// The lattice is global (anchored at the origin), so a changed zone keeps
    /// the tiles it shares with the old one.
    tile: Coord,
    ix0: i64,
    iy0: i64,
    nx: usize,
    ny: usize,
    pub tiles: Vec<Tile>,
    /// Per tile, per piece: kept after island removal.
    keep: Vec<Vec<bool>>,
    pub islands_removed: usize,
    pub components: usize,
    /// Pour reach on this layer ([`pour_reach_on`]: rules, options and the
    /// largest per-pad relief gap); refreshed on every update.
    reach: Coord,
    /// [`crate::hatch::stroke_reach`] of a hatched pour.
    stroke_reach: Coord,
    /// Layout generation: bumped whenever the tile set may have been
    /// re-indexed ([`Self::rezone`]); a store that splices tiles
    /// (`model::PourCache`, DESIGN.md §6s) rebuilds fully when it changed.
    pub gen: u64,
    /// Tiles whose kept copper changed in the last incremental update
    /// (re-poured with different copper, or island flags flipped), sorted.
    pub changed: Vec<usize>,
}

/// Run `f(i)` for i in 0..n on scoped worker threads; results in index order
/// (deterministic regardless of scheduling).
pub fn par_map<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let threads = std::thread::available_parallelism()
        .map(|t| t.get())
        .unwrap_or(1)
        .min(n.max(1));
    if threads <= 1 || n <= 1 {
        return (0..n).map(f).collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut out: Vec<(usize, T)> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut v = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= n {
                            break;
                        }
                        v.push((i, f(i)));
                    }
                    v
                })
            })
            .collect();
        hs.into_iter()
            .flat_map(|h| h.join().expect("worker panicked"))
            .collect()
    });
    out.sort_by_key(|(i, _)| *i);
    out.into_iter().map(|(_, t)| t).collect()
}

struct Dsu(Vec<u32>);
impl Dsu {
    fn find(&mut self, mut x: u32) -> u32 {
        while self.0[x as usize] != x {
            let p = self.0[self.0[x as usize] as usize];
            self.0[x as usize] = p;
            x = p;
        }
        x
    }
    fn union(&mut self, a: u32, b: u32) {
        let (a, b) = (self.find(a), self.find(b));
        if a != b {
            let (lo, hi) = if a < b { (a, b) } else { (b, a) };
            self.0[hi as usize] = lo;
        }
    }
}

impl TiledPour {
    /// Pour reach on this layer: how far outside a changed object's bbox the
    /// copper (relief gaps included) may change.
    pub fn reach(&self) -> Coord {
        self.reach
    }

    /// Pour all tiles (in parallel). `tile` = nominal tile edge length.
    pub fn new(
        board: &GeomBoard,
        layer: LayerId,
        net: Option<NetId>,
        zone: &Zone,
        rule: &(dyn ClearanceRule + Sync),
        opts: &PourOpts,
        tile: Coord,
    ) -> Self {
        let tile = snap_down(tile).max(boolean::GRID);
        let (ix0, iy0, nx, ny) = Self::range(zone.bbox, tile);
        let mut tp = TiledPour {
            layer,
            net,
            zone: zone.clone(),
            opts: opts.clone(),
            tile,
            ix0,
            iy0,
            nx,
            ny,
            tiles: Vec::new(),
            keep: Vec::new(),
            islands_removed: 0,
            components: 0,
            reach: pour_reach_on(board, layer, rule, opts),
            stroke_reach: crate::hatch::stroke_reach(opts, crate::pour::pour_reach(rule, opts)),
            gen: 0,
            changed: Vec::new(),
        };
        let tiles = par_map(nx * ny, |i| tp.pour_tile(board, rule, i));
        tp.tiles = tiles;
        tp.connect();
        tp
    }

    pub fn grid(&self) -> (usize, usize) {
        (self.nx, self.ny)
    }

    /// Lattice range (ix0, iy0, nx, ny) covering a bbox.
    fn range(b: BBox, tile: Coord) -> (i64, i64, usize, usize) {
        let (ix0, iy0) = (b.min.x.div_euclid(tile), b.min.y.div_euclid(tile));
        let (ix1, iy1) = (b.max.x.div_euclid(tile), b.max.y.div_euclid(tile));
        (ix0, iy0, (ix1 - ix0 + 1) as usize, (iy1 - iy0 + 1) as usize)
    }

    /// Lattice coordinates of tile i.
    fn lat(&self, i: usize) -> (i64, i64) {
        (
            self.ix0 + (i % self.nx) as i64,
            self.iy0 + (i / self.nx) as i64,
        )
    }

    fn tile_rect(&self, i: usize) -> BBox {
        // lattice boundaries are multiples of the boolean grid, so piece edges on
        // a seam compare exactly
        let (x, y) = self.lat(i);
        let t = self.tile;
        BBox {
            min: Pt::new(x * t, y * t),
            max: Pt::new((x + 1) * t, (y + 1) * t),
        }
    }

    /// The zone changed (polygon outline, board outline, cut-outs, keepouts),
    /// options and net did not. Re-pours only tiles whose zone part changed
    /// (bbox of each piece of old XOR new zone, against the tile's grown
    /// subject rect) and tiles new to the lattice range; drops tiles that left
    /// it. A hatched pour whose zone bbox moved is re-poured fully (the hatch
    /// grid is anchored at the zone bbox). Returns the rects whose copper may
    /// have changed (re-poured, dropped, island flips).
    pub fn rezone(
        &mut self,
        board: &GeomBoard,
        rule: &(dyn ClearanceRule + Sync),
        zone: &Zone,
    ) -> Vec<BBox> {
        if zone.shapes == self.zone.shapes {
            return Vec::new();
        }
        let old_rects: Vec<BBox> = (0..self.tiles.len()).map(|i| self.tiles[i].rect).collect();
        self.gen += 1;
        self.changed.clear();
        if self.opts.hatch.is_some() && zone.bbox != self.zone.bbox {
            let gen = self.gen;
            let fresh = TiledPour::new(
                board, self.layer, self.net, zone, rule, &self.opts, self.tile,
            );
            *self = fresh;
            self.gen = gen;
            return old_rects
                .into_iter()
                .chain(self.tiles.iter().map(|t| t.rect))
                .collect();
        }
        let xor = boolean::union(
            &boolean::difference(&self.zone.shapes, &zone.shapes),
            &boolean::difference(&zone.shapes, &self.zone.shapes),
        );
        let bbs: Vec<BBox> = xor
            .iter()
            .map(|sh| BBox::of_points(&sh[0].iter().map(|p| boolean::pt(*p)).collect::<Vec<_>>()))
            .collect();
        let margin = self.neck_margin();
        let (ix0, iy0, nx, ny) = Self::range(zone.bbox, self.tile);
        let old = std::mem::take(&mut self.tiles);
        let old_keep = std::mem::take(&mut self.keep);
        let (oix0, oiy0, onx, ony) = (self.ix0, self.iy0, self.nx, self.ny);
        let old_index = |x: i64, y: i64| -> Option<usize> {
            let (dx, dy) = (x - oix0, y - oiy0);
            (dx >= 0 && dy >= 0 && (dx as usize) < onx && (dy as usize) < ony)
                .then(|| dy as usize * onx + dx as usize)
        };
        self.zone = zone.clone();
        (self.ix0, self.iy0, self.nx, self.ny) = (ix0, iy0, nx, ny);
        let mut slots: Vec<Option<Tile>> = Vec::with_capacity(nx * ny);
        let mut kept_from: Vec<Option<usize>> = Vec::with_capacity(nx * ny);
        let mut old = old.into_iter().map(Some).collect::<Vec<_>>();
        let mut todo = Vec::new();
        for i in 0..nx * ny {
            let (x, y) = self.lat(i);
            let rect = self.tile_rect(i);
            let dirty = bbs.iter().any(|b| b.intersects(&rect.inflate(margin)));
            match old_index(x, y) {
                Some(k) if !dirty => {
                    slots.push(old[k].take());
                    kept_from.push(Some(k));
                }
                _ => {
                    slots.push(None);
                    kept_from.push(None);
                    todo.push(i);
                }
            }
        }
        let fresh = par_map(todo.len(), |k| self.pour_tile(board, rule, todo[k]));
        for (i, t) in todo.iter().zip(fresh) {
            slots[*i] = Some(t);
        }
        self.tiles = slots.into_iter().map(|t| t.expect("tile")).collect();
        crate::stage!(11, self.connect());
        // changed: re-poured tiles, tiles that left the range, island flips
        let mut out: Vec<BBox> = Vec::new();
        for (i, from) in kept_from.iter().enumerate() {
            match from {
                Some(k) if old_keep.get(*k) == self.keep.get(i) => {}
                _ => out.push(self.tiles[i].rect),
            }
        }
        for (k, t) in old.iter().enumerate() {
            if t.is_some() {
                out.push(old_rects[k]);
            }
        }
        out
    }

    fn pour_tile(&self, board: &GeomBoard, rule: &dyn ClearanceRule, i: usize) -> Tile {
        let rect = self.tile_rect(i);
        let o = &self.opts;
        // the neck removal looks up to `neck_reach` beyond the tile, so the
        // subject is grown by a margin and the copper clipped back to the tile
        // afterwards; without the opening (and its slit / spike clean-up) the
        // pour is a pure difference, which is local: (zone ∩ tile) ∖ clips
        // equals ((zone ∩ margin rect) ∖ clips) ∩ tile, so the subject is the
        // tile itself and the clip boolean is skipped (DESIGN.md §6t)
        let local = o.min_width == 0 && o.hatch.is_none();
        let margin = if local { 0 } else { self.neck_margin() };
        let mrect = rect.inflate(margin);
        let subject = crate::stage!(
            0,
            boolean::intersection(&self.zone.shapes, &rect_shapes(mrect))
        );
        if subject.is_empty() {
            return Tile {
                rect,
                pieces: Vec::new(),
                areas: Vec::new(),
                anchored: Vec::new(),
                sides: Default::default(),
                obstacles: 0,
            };
        }
        let hatch = crate::hatch::cells(o.hatch, self.zone.bbox, mrect);
        let qbb = mrect.inflate(self.reach);
        let (copper, anchors, n_obs) = pour_core(
            board,
            self.layer,
            self.net,
            &self.zone.shapes,
            &subject,
            &hatch,
            qbb,
            rule,
            o,
            Some(mrect),
        );
        // copper meeting only in a vertex is not connected (zero width); the
        // clip overlay may group such regions into one shape again
        let pieces = crate::stage!(7, {
            let mut pieces = boolean::split_pinched(if local {
                copper
            } else {
                boolean::intersection(&copper, &rect_shapes(rect))
            });
            pieces.sort_by_key(|s| s[0].iter().map(|p| (p.x, p.y)).min());
            pieces
        });
        let rings: Vec<Vec<Vec<Pt>>> = pieces.iter().map(|s| rings_of(s)).collect();
        let bbs: Vec<BBox> = rings.iter().map(|r| BBox::of_points(&r[0])).collect();
        // anchors touching this tile only
        let anchors: Vec<ObjId> = anchors
            .into_iter()
            .filter(|id| board.core(*id, self.layer).bbox().intersects(&rect))
            .collect();
        let anchored = crate::stage!(
            8,
            anchored_pieces(board, self.layer, &rings, &bbs, &anchors)
        );
        let areas: Vec<f64> = crate::stage!(
            9,
            pieces
                .iter()
                .map(|p| boolean::area(&vec![p.clone()]))
                .collect()
        );
        let sides = crate::stage!(10, {
            let mut sides: [Vec<(Coord, Coord, u32)>; 4] = Default::default();
            // seam edges: the overlay may snap a vertex next to the clip line by a
            // grid unit (found by tests/pour_props.rs: a piece crossing the seam
            // ended at x = seam − 1 nm and lost its link), so an edge counts as on
            // a side when both ends lie within SEAM_SNAP of it
            const SEAM_SNAP: Coord = 2 * boolean::GRID;
            let near = |v: Coord, line: Coord| (v - line).abs() <= SEAM_SNAP;
            for (k, rs) in rings.iter().enumerate() {
                for ring in rs {
                    let n = ring.len();
                    for j in 0..n {
                        let (a, b) = (ring[j], ring[(j + 1) % n]);
                        if a.y != b.y {
                            let iv = (a.y.min(b.y), a.y.max(b.y), k as u32);
                            if near(a.x, rect.min.x) && near(b.x, rect.min.x) {
                                sides[0].push(iv);
                            } else if near(a.x, rect.max.x) && near(b.x, rect.max.x) {
                                sides[1].push(iv);
                            }
                        }
                        if a.x != b.x {
                            let iv = (a.x.min(b.x), a.x.max(b.x), k as u32);
                            if near(a.y, rect.min.y) && near(b.y, rect.min.y) {
                                sides[2].push(iv);
                            } else if near(a.y, rect.max.y) && near(b.y, rect.max.y) {
                                sides[3].push(iv);
                            }
                        }
                    }
                }
            }
            for s in sides.iter_mut() {
                s.sort_unstable();
            }
            sides
        });
        Tile {
            rect,
            pieces,
            areas,
            anchored,
            sides,
            obstacles: n_obs,
        }
    }

    /// Global connectivity + island removal over the cached tiles.
    fn connect(&mut self) {
        let mut base = Vec::with_capacity(self.tiles.len());
        let mut n = 0u32;
        for t in &self.tiles {
            base.push(n);
            n += t.pieces.len() as u32;
        }
        let mut dsu = Dsu((0..n).collect());
        let link = |dsu: &mut Dsu,
                    a: &[(Coord, Coord, u32)],
                    ba: u32,
                    b: &[(Coord, Coord, u32)],
                    bb: u32| {
            // both sorted by lo; two-pointer sweep of overlapping intervals
            let (mut i, mut j) = (0, 0);
            while i < a.len() && j < b.len() {
                let (x, y) = (a[i], b[j]);
                if x.0.max(y.0) < x.1.min(y.1) {
                    dsu.union(ba + x.2, bb + y.2);
                }
                if x.1 < y.1 {
                    i += 1;
                } else {
                    j += 1;
                }
            }
        };
        for iy in 0..self.ny {
            for ix in 0..self.nx {
                let i = iy * self.nx + ix;
                if ix + 1 < self.nx {
                    let r = i + 1;
                    link(
                        &mut dsu,
                        &self.tiles[i].sides[1],
                        base[i],
                        &self.tiles[r].sides[0],
                        base[r],
                    );
                }
                if iy + 1 < self.ny {
                    let u = i + self.nx;
                    link(
                        &mut dsu,
                        &self.tiles[i].sides[3],
                        base[i],
                        &self.tiles[u].sides[2],
                        base[u],
                    );
                }
            }
        }
        let mut root_ok = vec![!self.opts.remove_islands; n as usize];
        let mut root_area = vec![0.0f64; n as usize];
        for (ti, t) in self.tiles.iter().enumerate() {
            for (k, a) in t.anchored.iter().enumerate() {
                let r = dsu.find(base[ti] + k as u32) as usize;
                root_area[r] += t.areas[k];
                if *a {
                    root_ok[r] = true;
                }
            }
        }
        let min_area = self.opts.min_island_area;
        let mut roots = std::collections::BTreeSet::new();
        let mut removed_roots = std::collections::BTreeSet::new();
        self.keep = self
            .tiles
            .iter()
            .enumerate()
            .map(|(ti, t)| {
                (0..t.pieces.len())
                    .map(|k| {
                        let r = dsu.find(base[ti] + k as u32);
                        let ok = root_ok[r as usize] && root_area[r as usize] >= min_area;
                        if ok {
                            roots.insert(r);
                        } else {
                            removed_roots.insert(r);
                        }
                        ok
                    })
                    .collect()
            })
            .collect();
        self.components = roots.len();
        self.islands_removed = removed_roots.len();
    }

    /// How far from a changed place the steps after the big boolean (neck
    /// removal, strokes of a hatched pour) can change the copper.
    fn neck_margin(&self) -> Coord {
        let o = &self.opts;
        let steps = match o.hatch {
            Some(_) => self.stroke_reach,
            None => crate::pour::neck_reach(o.min_width),
        };
        steps + 2 * o.tol + 10 * UM
    }

    /// Tiles affected by changes inside the given bboxes (old and new bbox of
    /// every moved / added / removed object).
    pub fn dirty_tiles(&self, _rule: &dyn ClearanceRule, changed: &[BBox]) -> Vec<usize> {
        let reach = self.reach + self.neck_margin();
        let mut d: Vec<usize> = (0..self.tiles.len())
            .filter(|&i| {
                changed
                    .iter()
                    .any(|b| b.inflate(reach).intersects(&self.tiles[i].rect))
            })
            .collect();
        d.dedup();
        d
    }

    /// Incremental re-pour after edits. `changed` = old and new bboxes of
    /// the touched objects (board already updated). Returns re-poured tiles.
    pub fn update(
        &mut self,
        board: &GeomBoard,
        rule: &(dyn ClearanceRule + Sync),
        changed: &[BBox],
    ) -> usize {
        self.update_inner(board, rule, changed).0
    }

    /// Like [`Self::update`], returning where the kept copper changed: the
    /// bboxes of old XOR new copper in re-poured tiles plus the pieces whose
    /// island-removal status flipped elsewhere. Copper outside them is
    /// unchanged (empty = no change at all).
    pub fn update_tiles(
        &mut self,
        board: &GeomBoard,
        rule: &(dyn ClearanceRule + Sync),
        changed: &[BBox],
    ) -> Vec<BBox> {
        self.update_inner(board, rule, changed).1
    }

    /// [`Self::update_tiles`] with the number of re-poured tiles.
    pub fn update_tiles_counted(
        &mut self,
        board: &GeomBoard,
        rule: &(dyn ClearanceRule + Sync),
        changed: &[BBox],
    ) -> (usize, Vec<BBox>) {
        self.update_inner(board, rule, changed)
    }

    fn update_inner(
        &mut self,
        board: &GeomBoard,
        rule: &(dyn ClearanceRule + Sync),
        changed: &[BBox],
    ) -> (usize, Vec<BBox>) {
        // an edit may have changed a pad's relief gap (or the rules); a larger
        // reach only widens the dirty set
        self.reach = self
            .reach
            .max(pour_reach_on(board, self.layer, rule, &self.opts));
        let dirty = self.dirty_tiles(rule, changed);
        self.changed.clear();
        if dirty.is_empty() {
            return (0, Vec::new());
        }
        let fresh = par_map(dirty.len(), |k| self.pour_tile(board, rule, dirty[k]));
        let kept = |tp: &TiledPour, i: usize| -> Shapes {
            tp.tiles[i]
                .pieces
                .iter()
                .zip(&tp.keep[i])
                .filter(|(_, k)| **k)
                .map(|(p, _)| p.clone())
                .collect()
        };
        let old_kept: Vec<Shapes> = dirty.iter().map(|&i| kept(self, i)).collect();
        for (k, t) in dirty.iter().zip(fresh) {
            self.tiles[*k] = t;
        }
        let old_keep = std::mem::take(&mut self.keep);
        crate::stage!(11, self.connect());
        // where the copper actually changed: per re-poured tile the bboxes of
        // old XOR new kept copper; per other tile the pieces whose keep flag
        // flipped (island removal). Later pours / online DRC only look there.
        let mut out = Vec::new();
        let xors = crate::stage!(
            12,
            par_map(dirty.len(), |j| {
                let new = kept(self, dirty[j]);
                if new == old_kept[j] {
                    None
                } else {
                    Some(boolean::shape_bboxes(&boolean::xor(&old_kept[j], &new)))
                }
            })
        );
        let mut ch = Vec::new();
        for (j, x) in xors.into_iter().enumerate() {
            if let Some(x) = x {
                ch.push(dirty[j]);
                out.extend(x);
            }
        }
        for i in (0..self.tiles.len()).filter(|i| dirty.binary_search(i).is_err()) {
            let (Some(o), Some(n)) = (old_keep.get(i), self.keep.get(i)) else {
                continue;
            };
            if o == n {
                continue;
            }
            ch.push(i);
            for (k, piece) in self.tiles[i].pieces.iter().enumerate() {
                if o.get(k) != n.get(k) {
                    out.extend(boolean::shape_bboxes(&vec![piece.clone()]));
                }
            }
        }
        ch.sort_unstable();
        self.changed = ch;
        (dirty.len(), out)
    }

    /// Kept copper pieces of tile `i`, in [`Self::pieces`] order.
    pub fn tile_pieces(&self, i: usize) -> impl Iterator<Item = &Vec<Vec<boolean::IP>>> + '_ {
        self.tiles[i]
            .pieces
            .iter()
            .zip(&self.keep[i])
            .filter(|(_, k)| **k)
            .map(|(p, _)| p)
    }

    /// Kept copper pieces (clipped to tiles), deterministic order.
    pub fn pieces(&self) -> impl Iterator<Item = &Vec<Vec<boolean::IP>>> + '_ {
        self.tiles
            .iter()
            .zip(&self.keep)
            .flat_map(|(t, k)| t.pieces.iter().zip(k).filter(|(_, k)| **k).map(|(p, _)| p))
    }

    pub fn area(&self) -> f64 {
        self.pieces().map(|p| boolean::area(&vec![p.clone()])).sum()
    }

    pub fn obstacles(&self) -> usize {
        self.tiles.iter().map(|t| t.obstacles).sum()
    }

    /// Thermal relief check: for every same-net object in thermal mode inside
    /// the zone, how many of its spokes actually connect it to the pour vs how
    /// many were asked for. Spoke k is checked inside its own channel (the
    /// spoke rectangle widened by the tolerance, cut to the pad grown by the
    /// gap + δ): connected if a copper piece there touches the pad and reaches
    /// past the relief gap (into the pour side). Spokes cut by other-net
    /// clearances or keepouts count as missing ("starved thermal"). Sorted by id.
    pub fn thermal_report(&self, board: &GeomBoard) -> Vec<ThermalCheck> {
        self.thermal_report_in(board, None)
    }

    /// [`TiledPour::thermal_report`] restricted to the pads / vias whose
    /// result can have changed: those listed in `only.1` (sorted; changed
    /// objects) and those whose relief region (pad + gap + tolerance) meets a
    /// box of `only.0` (where the kept copper changed). `None` = all.
    pub fn thermal_report_in(
        &self,
        board: &GeomBoard,
        only: Option<(&[BBox], &[ObjId])>,
    ) -> Vec<ThermalCheck> {
        self.thermal_report_impl(board, only, true)
    }

    /// [`Self::thermal_report_in`] with every spoke decided by the channel
    /// overlay (no box clip, no axis fast path, no empty-channel reject) –
    /// the reference the fast path is tested
    /// against (`tests/pour_props.rs`).
    #[doc(hidden)]
    pub fn thermal_report_overlay_only(
        &self,
        board: &GeomBoard,
        only: Option<(&[BBox], &[ObjId])>,
    ) -> Vec<ThermalCheck> {
        self.thermal_report_impl(board, only, false)
    }

    fn thermal_report_impl(
        &self,
        board: &GeomBoard,
        only: Option<(&[BBox], &[ObjId])>,
        fast: bool,
    ) -> Vec<ThermalCheck> {
        use crate::board::same_net;
        use crate::dist::{core_dist, core_of, distance};
        use crate::pour::{connect_mode, PadConnect};
        let mut out = Vec::new();
        let tol = self.opts.tol;
        let mut cand: Vec<ObjId> = match only {
            // incremental call (run 33): the given ids that sit in the zone
            // and what the index finds around the dirty boxes – the relief
            // filter below needs core bbox ∩ box.inflate(gap + 3 tol + 10 µm),
            // and `reach` ≥ every relief gap on the layer
            Some((boxes, ids)) => {
                let m = self.reach + 3 * tol + 10 * UM;
                let mut v: Vec<ObjId> = ids.to_vec();
                for bx in boxes {
                    if bx.inflate(m).intersects(&self.zone.bbox) {
                        v.extend(board.index.query_box(self.layer, bx.inflate(m)));
                    }
                }
                v.retain(|id| {
                    board
                        .get(*id)
                        .and_then(|o| o.part_on(self.layer))
                        .is_some_and(|p| p.core.bbox().intersects(&self.zone.bbox))
                });
                v
            }
            None => board.index.query_box(self.layer, self.zone.bbox).collect(),
        };
        cand.sort_unstable();
        cand.dedup();
        // kept piece bboxes, once per call and tile, only for tiles a
        // relief region reaches (run 33: an incremental call touches a few)
        let piece_bbs: Vec<std::cell::OnceCell<Vec<Option<BBox>>>> = self
            .tiles
            .iter()
            .map(|_| std::cell::OnceCell::new())
            .collect();
        let bbs_of = |i: usize| -> &Vec<Option<BBox>> {
            piece_bbs[i].get_or_init(|| {
                self.tiles[i]
                    .pieces
                    .iter()
                    .zip(&self.keep[i])
                    .map(|(p, keep)| if *keep { ring_bbox(p) } else { None })
                    .collect()
            })
        };
        for id in cand {
            if self.opts.skip.binary_search(&id).is_ok() {
                continue;
            }
            let o = board.get(id).expect("object");
            let Some(part) = o.part_on(self.layer) else {
                continue;
            };
            if part.hole || !same_net(o.net, self.net) {
                continue;
            }
            let mode = connect_mode(o, self.layer, &self.opts);
            let PadConnect::Thermal {
                gap,
                spoke_hw,
                spokes,
                ..
            } = mode
            else {
                continue;
            };
            let delta = 2 * tol + 10 * UM;
            let rb = part.core.bbox().inflate(gap + delta + tol);
            if let Some((boxes, ids)) = only {
                if ids.binary_search(&id).is_err() && !boxes.iter().any(|b| b.intersects(&rb)) {
                    continue;
                }
            }
            // the region offset only for pads / vias that are evaluated (run
            // 33: built before the filter, it was ~60 % of a flip's thermals)
            let region = crate::pour::relief_ring(
                &part.shape,
                gap + delta,
                tol,
                false,
                self.opts.relief_shape,
            );
            // kept pieces of the tiles around the pad whose bbox meets the region
            let mut near: Shapes = Vec::new();
            for (ti, t) in self.tiles.iter().enumerate() {
                if !t.rect.intersects(&rb) {
                    continue;
                }
                let bbs = bbs_of(ti);
                for (piece, bb) in t.pieces.iter().zip(bbs) {
                    if bb.is_some_and(|bb| bb.intersects(&rb)) {
                        // holes away from the relief region cannot change the
                        // copper inside it (run 19: tile pieces carry
                        // hundreds of anti-pads; dropping them keeps the
                        // overlay small)
                        // and the rest is clipped to a box around the
                        // region (the overlay cost follows the vertex count)
                        if let Some(r) = boolean::rings_near(piece, &rb) {
                            if fast {
                                near.extend(boolean::clip_shape_to_box(&r, &rb.inflate(10 * UM)));
                            } else {
                                near.push(r);
                            }
                        }
                    }
                }
            }
            let lines = crate::spokes::land_spokes(o, self.layer, &part.shape, mode, &self.opts);
            let mut connected = 0u8;
            if !near.is_empty() {
                // the kept pieces abut along the tile seams: one overlay of
                // them (non-zero fill = their union) against the region
                let copper = boolean::intersection(&near, &region);
                let inner = core_of(&part.shape, DEFAULT_CHORD_TOL);
                let rs = self.opts.relief_shape;
                let gap_r = if rs.sharp_ring { gap + gap / 2 } else { gap };
                let hw = (spoke_hw + tol) as f64;
                // the axis fast path needs a convex land (distance to it is
                // convex along any segment) and the copper rings once
                let convex = fast && !matches!(part.shape, Shape::Polygon(_) | Shape::Arc { .. });
                let rings: Vec<Vec<Pt>> = if fast {
                    copper
                        .iter()
                        .flatten()
                        .map(|r| r.iter().map(|p| boolean::pt(*p)).collect())
                        .collect()
                } else {
                    Vec::new()
                };
                let far_min = (gap + delta / 2) as f64;
                for &(c, a) in &lines {
                    let len = (crate::spokes::spoke_reach(&part.shape.bbox(), c, gap_r, spoke_hw)
                        + 2 * delta) as f64;
                    let (ux, uy) = (a.cos(), a.sin());
                    let q = |s: f64, t: f64| {
                        Pt::new(
                            c.x + (s * ux - t * uy).round() as Coord,
                            c.y + (s * uy + t * ux).round() as Coord,
                        )
                    };
                    if convex
                        && spoke_on_axis(
                            &inner,
                            &rings,
                            &q,
                            len,
                            far_min,
                            far_min + (2 * boolean::GRID) as f64,
                        )
                    {
                        connected += 1;
                        continue;
                    }
                    if fast {
                        // no copper in (a 2-grid-unit grown) channel: the
                        // overlay would be empty – not connected
                        let g2 = (2 * boolean::GRID) as f64;
                        let quad = [
                            q(-g2, -hw - g2),
                            q(len + g2, -hw - g2),
                            q(len + g2, hw + g2),
                            q(-g2, hw + g2),
                        ];
                        if channel_misses(&quad, &rings) {
                            continue;
                        }
                    }
                    let channel =
                        rect_shapes_rot([q(0.0, -hw), q(len, -hw), q(len, hw), q(0.0, hw)]);
                    let pieces = boolean::intersection(&copper, &channel);
                    let ok = pieces.iter().any(|sh| {
                        let pts: Vec<Pt> = sh.iter().flatten().map(|p| boolean::pt(*p)).collect();
                        let pc = core_of(
                            &Shape::Polygon(Poly {
                                outer: pts.clone(),
                                holes: vec![],
                            }),
                            DEFAULT_CHORD_TOL,
                        );
                        let touches =
                            core_dist(&pc, &inner) <= inner.r + (2 * boolean::GRID) as f64;
                        let far = pts
                            .iter()
                            .map(|p| distance(&part.shape, &Shape::Circle { c: *p, r: 0 }))
                            .fold(0.0f64, f64::max);
                        touches && far >= (gap + delta / 2) as f64
                    });
                    if ok {
                        connected += 1;
                    }
                }
            }
            out.push(ThermalCheck {
                id,
                // Conductors Auto finds no edge long enough: the land is isolated
                expected: if spokes == 0 {
                    0
                } else {
                    lines.len().max(1) as u8
                },
                connected,
            });
        }
        out
    }

    /// Final polygons (tile seams merged): one union over the kept pieces.
    pub fn merged(&self) -> Shapes {
        let all: Shapes = self.pieces().cloned().collect();
        let mut s = boolean::union_all(std::iter::once(&all));
        s.sort_by_key(|s| s[0].iter().map(|p| (p.x, p.y)).min());
        s
    }
}

/// Bbox of a piece's outer ring (`None` for an empty piece).
pub(crate) fn ring_bbox(piece: &[Vec<boolean::IP>]) -> Option<BBox> {
    let r = piece.first().filter(|r| !r.is_empty())?;
    let (mut lo, mut hi) = (r[0], r[0]);
    for p in r {
        lo.x = lo.x.min(p.x);
        lo.y = lo.y.min(p.y);
        hi.x = hi.x.max(p.x);
        hi.y = hi.y.max(p.y);
    }
    Some(BBox {
        min: boolean::pt(lo),
        max: boolean::pt(hi),
    })
}

/// `true` when the convex quad and the rings (even-odd) share no point:
/// no edge of one meets an edge of the other (touching counts as meeting)
/// and no vertex of one lies inside the other.
pub(crate) fn channel_misses(quad: &[Pt; 4], rings: &[Vec<Pt>]) -> bool {
    use crate::dist::{point_in_rings, segs_intersect};
    let qb = BBox::of_points(quad);
    let qr = [quad.to_vec()];
    if point_in_rings(quad[0], rings) {
        return false;
    }
    for r in rings {
        if r.is_empty() || !BBox::of_points(r).intersects(&qb) {
            continue;
        }
        for i in 0..r.len() {
            let (a, b) = (r[i], r[(i + 1) % r.len()]);
            if !BBox::of_points(&[a, b]).intersects(&qb) {
                continue;
            }
            if point_in_rings(a, &qr)
                || (0..4).any(|k| segs_intersect(a, b, quad[k], quad[(k + 1) % 4]))
            {
                return false;
            }
        }
    }
    true
}

/// Axis fast path of the thermal spoke test: `true` when the spoke axis
/// segment from just outside the land (land distance in (0, 2 grid units])
/// to a point at land distance ≥ `far_min` lies in the interior of `copper`
/// (crosses and touches none of its rings). Then the piece of copper ∩
/// channel holding that segment touches the land core (it contains the
/// near point) and has a vertex at least `far_min` from the land (the land
/// is convex, so the distance is convex along the piece and its maximum
/// sits at a vertex, ≥ its value at the far point) – exactly the overlay
/// test's verdict. `false` = not proven (the caller runs the overlay).
fn spoke_on_axis(
    inner: &crate::dist::Core,
    copper: &[Vec<Pt>],
    q: &dyn Fn(f64, f64) -> Pt,
    len: f64,
    far_min: f64,
    far_target: f64,
) -> bool {
    use crate::dist::{core_dist, point_in_rings, segs_intersect, Core, CoreKind};
    if copper.is_empty() {
        return false;
    }
    let d =
        |s: f64| (core_dist(&Core::new(CoreKind::Point(q(s, 0.0)), 0.0), inner) - inner.r).max(0.0);
    // walk back from the channel end towards the land: d is 1-Lipschitz, so
    // a step of d(s) − target (less 2 units for the rounding of `q`) keeps
    // d ≥ target; a few steps land close above the target (one step where the
    // axis is normal to the land edge). Any such point serves – the verdict
    // is checked on the points actually used.
    let back = |target: f64| -> Option<f64> {
        let mut s = len.floor();
        let mut v = d(s);
        if v < target {
            return None;
        }
        for _ in 0..16 {
            let step = (v - target - 2.0).floor();
            if step < 1.0 {
                break;
            }
            let v2 = d(s - step);
            if v2 < target {
                break;
            }
            s -= step;
            v = v2;
        }
        Some(s)
    };
    let g = boolean::GRID as f64;
    let Some(s1) = back(far_target) else {
        return false;
    };
    let p1 = q(s1, 0.0);
    if d(s1) < far_min || !point_in_rings(p1, copper) {
        return false;
    }
    let Some(s0) = back(g) else { return false };
    let p0 = q(s0, 0.0);
    let d0 = d(s0);
    if s1 <= s0 || d0 <= 0.0 || d0 > 2.0 * g || !point_in_rings(p0, copper) {
        return false;
    }
    !copper
        .iter()
        .any(|r| (0..r.len()).any(|i| segs_intersect(p0, p1, r[i], r[(i + 1) % r.len()])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::translate;
    use crate::drc::UniformClearance;
    use crate::pour::{pour, Hatch};
    use crate::synth::{generate, GenSpec};

    fn small_spec() -> GenSpec {
        GenSpec {
            n_layers: 2,
            size: 30 * MM,
            pads: 200,
            tracks: 800,
            vias: 60,
            nets: 40,
            seed: 7,
        }
    }
    fn zone(b: &GeomBoard) -> Zone {
        let o = b.outline.inflate(-MM / 2);
        Zone::from_poly(
            &Poly {
                outer: vec![
                    o.min,
                    Pt::new(o.max.x, o.min.y),
                    o.max,
                    Pt::new(o.min.x, o.max.y),
                ],
                holes: vec![],
            },
            UM,
        )
    }
    const AREA_TOL: f64 = 1e6 * (NM as f64) * (NM as f64);

    fn check_equiv(opts: &PourOpts) {
        let s = generate(&small_spec());
        let b = s.geom();
        let rule = UniformClearance(200 * UM);
        let z = zone(&b);
        for layer in [0u8, 1] {
            let full = pour(&b, layer, Some(s.gnd), &z, &rule, opts);
            let t = TiledPour::new(&b, layer, Some(s.gnd), &z, &rule, opts, 7 * MM);
            let (af, at) = (boolean::area(&full.copper), t.area());
            assert!(
                (af - at).abs() <= 1e-6 * af + AREA_TOL,
                "layer {layer}: full {af} vs tiled {at}"
            );
            assert_eq!(
                full.copper.len(),
                t.components,
                "layer {layer}: component count"
            );
            let m = t.merged();
            assert_eq!(m.len(), full.copper.len());
            assert!((boolean::area(&m) - af).abs() <= 1e-6 * af + AREA_TOL);
        }
    }

    #[test]
    fn tiled_equals_untiled_solid() {
        check_equiv(&PourOpts::default());
    }

    #[test]
    fn tiled_equals_untiled_min_width_and_hatch() {
        check_equiv(&PourOpts {
            min_width: 300 * UM,
            ..PourOpts::default()
        });
        // probe P1d's `Drop` answer is local too (THIN_PIECE_SPAN < margin)
        check_equiv(&PourOpts {
            min_width: 381 * UM,
            thin_pieces: crate::pour::ThinPieces::Drop,
            ..PourOpts::default()
        });
        check_equiv(&PourOpts {
            hatch: Some(Hatch {
                line: 250 * UM,
                pitch: 1500 * UM,
                diagonal: false,
                lines: Default::default(),
            }),
            ..PourOpts::default()
        });
        check_equiv(&PourOpts {
            hatch: Some(Hatch {
                line: 250 * UM,
                pitch: 1500 * UM,
                diagonal: true,
                lines: Default::default(),
            }),
            ..PourOpts::default()
        });
        // lines of one direction (QUEUE Q-099): a strip is cut the same in every tile
        for lines in [
            crate::pour::HatchLines::Horizontal,
            crate::pour::HatchLines::Vertical,
        ] {
            check_equiv(&PourOpts {
                hatch: Some(Hatch {
                    line: 250 * UM,
                    pitch: 1500 * UM,
                    diagonal: false,
                    lines,
                }),
                ..PourOpts::default()
            });
        }
    }

    #[test]
    fn tiled_equals_untiled_min_island_area() {
        let mm2 = (MM as f64) * (MM as f64);
        check_equiv(&PourOpts {
            min_island_area: 2.0 * mm2,
            ..PourOpts::default()
        });
        check_equiv(&PourOpts {
            min_island_area: 2.0 * mm2,
            remove_islands: false,
            ..PourOpts::default()
        });
    }

    #[test]
    fn incremental_matches_fresh_pour() {
        let s = generate(&small_spec());
        let mut b = s.geom();
        let rule = UniformClearance(200 * UM);
        let z = zone(&b);
        let opts = PourOpts::default();
        let net = Some(s.gnd);
        let mut t = TiledPour::new(&b, 0, net, &z, &rule, &opts, 7 * MM);
        let ids: Vec<ObjId> = b
            .iter()
            .filter(|o| o.layers().has(0) && o.parts.len() == 1)
            .map(|o| o.id)
            .collect();
        for (n, k) in [3usize, 101, 250, 777].iter().enumerate() {
            let id = ids[k % ids.len()];
            let sh = translate(
                b.get(id).unwrap().shape(),
                900 * UM * (n as i64 + 1),
                -700 * UM,
            );
            let old = b.set_shape(id, sh);
            let new = b.get(id).unwrap().bbox();
            let re = t.update(&b, &rule, &[old, new]);
            assert!(re >= 1 && re < t.tiles.len());
            let fresh = TiledPour::new(&b, 0, net, &z, &rule, &opts, 7 * MM);
            assert_eq!(t.merged(), fresh.merged(), "move {n}");
            assert_eq!(t.components, fresh.components);
        }
    }

    #[test]
    fn rezone_matches_fresh_pour() {
        let s = generate(&small_spec());
        let b = s.geom();
        let rule = UniformClearance(200 * UM);
        let z = zone(&b);
        let opts = PourOpts::default();
        let net = Some(s.gnd);
        let mut t = TiledPour::new(&b, 0, net, &z, &rule, &opts, 5 * MM);
        let o = b.outline.inflate(-MM / 2);
        let square = |x0: Coord, y0: Coord, x1: Coord, y1: Coord| {
            vec![
                Pt::new(x0, y0),
                Pt::new(x1, y0),
                Pt::new(x1, y1),
                Pt::new(x0, y1),
            ]
        };
        // 1: shrink the right side, 2: cut a hole (keepout), 3: grow back past the old bbox
        let zones = [
            Zone::from_poly(
                &Poly {
                    outer: square(o.min.x, o.min.y, o.max.x - 7 * MM, o.max.y),
                    holes: vec![],
                },
                UM,
            ),
            Zone::from_poly(
                &Poly {
                    outer: square(o.min.x, o.min.y, o.max.x - 7 * MM, o.max.y),
                    holes: vec![square(8 * MM, 8 * MM, 13 * MM, 12 * MM)
                        .into_iter()
                        .rev()
                        .collect()],
                },
                UM,
            ),
            Zone::from_poly(
                &Poly {
                    outer: square(o.min.x - 2 * MM, o.min.y, o.max.x, o.max.y),
                    holes: vec![],
                },
                UM,
            ),
        ];
        for (k, nz) in zones.iter().enumerate() {
            let n_before = t.tiles.len();
            let changed = t.rezone(&b, &rule, nz);
            assert!(!changed.is_empty());
            let fresh = TiledPour::new(&b, 0, net, nz, &rule, &opts, 5 * MM);
            assert_eq!(t.grid(), fresh.grid(), "step {k}");
            assert_eq!(t.merged(), fresh.merged(), "step {k}");
            assert_eq!(t.components, fresh.components);
            if k == 1 {
                // a local hole re-pours only the tiles around it
                assert!(
                    changed.len() < n_before / 2,
                    "step {k}: {} of {n_before}",
                    changed.len()
                );
            }
        }
        assert!(
            t.rezone(&b, &rule, &zones[2].clone()).is_empty(),
            "same zone: no work"
        );
    }

    #[test]
    fn thermal_report_counts_spokes() {
        use crate::board::{Kind, Obj};
        use crate::index::LayerMask;
        use tr_model::NetId;
        let pad = |id, c: Pt| {
            Obj::single(
                id,
                Kind::Pad,
                LayerMask::single(0),
                Some(NetId(1)),
                Shape::Rect {
                    c,
                    hx: 500 * UM,
                    hy: 500 * UM,
                    rot_deg: 0.0,
                    corner: Corner::Sharp,
                },
            )
        };
        let objs = vec![
            pad(1, Pt::new(3 * MM, 3 * MM)),
            pad(2, Pt::new(-3 * MM, -3 * MM)),
            // other-net track through the NE spoke of pad 1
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
            // pad on the tile seam x = 0 (tile 2 mm): spokes cross tiles
            pad(4, Pt::new(0, MM)),
        ];
        let b = GeomBoard::new(1, BBox::around(Pt::new(0, 0), 10 * MM, 10 * MM), objs);
        let rule = UniformClearance(200 * UM);
        let z = Zone::from_poly(
            &Poly {
                outer: vec![
                    Pt::new(-5 * MM, -5 * MM),
                    Pt::new(5 * MM, -5 * MM),
                    Pt::new(5 * MM, 5 * MM),
                    Pt::new(-5 * MM, 5 * MM),
                ],
                holes: vec![],
            },
            UM,
        );
        let t = TiledPour::new(
            &b,
            0,
            Some(NetId(1)),
            &z,
            &rule,
            &PourOpts::default(),
            2 * MM,
        );
        let rep = t.thermal_report(&b);
        let got: Vec<(ObjId, u8, u8)> = rep
            .iter()
            .map(|r| (r.id, r.expected, r.connected))
            .collect();
        assert_eq!(got, vec![(1, 4, 3), (2, 4, 4), (4, 4, 4)]);
        assert!(rep[0].starved() && !rep[1].starved());
    }

    #[test]
    fn deterministic() {
        let s = generate(&small_spec());
        let b = s.geom();
        let rule = UniformClearance(200 * UM);
        let z = zone(&b);
        let a =
            TiledPour::new(&b, 0, Some(s.gnd), &z, &rule, &PourOpts::default(), 5 * MM).merged();
        let c =
            TiledPour::new(&b, 0, Some(s.gnd), &z, &rule, &PourOpts::default(), 5 * MM).merged();
        assert_eq!(a, c);
    }
}
