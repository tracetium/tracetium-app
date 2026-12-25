//! Copper necks: places where a copper area is thinner than a minimum width
//! (DESIGN.md §6e) – the DRC counterpart of the pour's min-width opening.
//!
//! Morphology: with `h = min_width / 2`, the *opening* `O` of the copper `X`
//! (erode by `h`, grow back by `h`, ∩ `X` – exactly the pour's min-width
//! step) is the union of all disks of radius `h` inside `X`. The residual
//! `R = X − O` is the copper no such disk reaches. Not all of it is a neck:
//! every convex corner leaves a small residual (depth `h·(1/sin(θ/2) − 1)`,
//! 0.41·h at 90°). A residual component `C` is a **neck site** when
//!
//! * it touches `O` along two or more separate stretches (a *bridge* – a
//!   strip narrower than `min_width` between two wider areas),
//! * it touches no opened copper (a whole piece narrower than `min_width`), or
//! * it reaches deeper than `h` from `O` (a *spur*: a thin dead end longer
//!   than `h`, or a corner sharper than 60°),
//!
//! and in all cases deeper than the noise level (chord tolerance +
//! offset error: the opening of an already opened pour leaves sub-tolerance
//! slivers along every round arc – idempotence up to the polygonization).
//!
//! `thickness` of a site = twice the largest radius `r` at which the site
//! disappears (bisection over `r` on a window around it): the copper's local
//! width at the constriction (`w` for a bridge or spur of width `w`, ~0 for an
//! acute corner). Deterministic (integer booleans, fixed iteration count).

use crate::boolean::{self, Join, Place, Shapes, GRID, OFFSET_REL};
use crate::shape::{BBox, Coord, Pt, NM};
use rstar::primitives::{GeomWithData, Line, Rectangle};
use rstar::{PointDistance, RTree, AABB};

/// One place where copper is thinner than the asked width.
#[derive(Clone, Debug, PartialEq)]
pub struct NeckSite {
    /// The deepest point of the residual (bridge middle, spur tip, corner).
    pub at: Pt,
    /// Local copper width at the constriction (model units, ≤ `min_width`).
    pub thickness: Coord,
    /// Residual area at the asked width (model units²).
    pub area: f64,
    /// Separate contacts with the opened copper (0 = whole thin piece).
    pub contacts: usize,
    /// Largest distance of the residual from the opened copper.
    pub depth: Coord,
    pub bbox: BBox,
}

/// Bisection steps for `thickness` (resolution `min_width / 2^STEPS`).
const STEPS: u32 = 7;

/// How far a site's evaluation looks beyond its residual's bbox, besides its
/// depth ([`site_reach`]): the opening at a point depends on copper within
/// `2h` (+ polygonization), contacts on opened copper within [`CONTACT`].
///
/// `3h`: the opening changes within `2h` (+ polygonization) of a copper
/// change, and a residual's classification (depth against `noise` and
/// `h + noise`) only depends on opened copper within `h + noise` of it – so a
/// residual farther than this from every change keeps its shape and its
/// verdict (only a depth above `h + noise` can change).
pub fn reach(h: Coord, tol: Coord) -> Coord {
    3 * h + 4 * tol + 2 * noise(h, tol) + 2 * CONTACT + 20 * NM
}

/// Reach of one site: [`reach`] + its depth (every depth sample's nearest
/// opened copper lies within the depth; a whole thin piece – no contact – has
/// no depth). A site whose bbox grown by this misses a changed region is
/// unchanged; a window holding that grown bbox evaluates it exactly (the
/// window's own depth is ≥ the true one: its opened copper is a subset).
pub fn site_reach(depth: Coord, contacts: usize, h: Coord, tol: Coord) -> Coord {
    reach(h, tol) + if contacts == 0 { 0 } else { depth.max(0) }
}

/// Contact detection distance: residual boundary samples this close to the
/// opened copper lie on its boundary (boolean vertex rounding).
const CONTACT: Coord = 8 * NM;

/// Depth below which a residual is polygonization noise.
pub fn noise(h: Coord, tol: Coord) -> Coord {
    2 * tol + 2 * (h / OFFSET_REL) + 10 * NM
}

/// Radius the residual is taken at: `min_width / 2` less the polygonization
/// band (2 · tol + offset error). The pour's opening polygonizes its disks
/// as inscribed polygons, so a strip it keeps can be up to ~2 · tol narrower
/// than `min_width`, and a second opening at the full radius would erase it
/// (found by `online_props` seed 400: a 2h-wide lobe vanished, depth 2.5 ·
/// tol). Copper within that band of `min_width` is accepted.
pub fn check_radius(min_width: Coord, tol: Coord) -> Coord {
    let h = min_width / 2;
    (h - 2 * tol - 2 * (h / OFFSET_REL) - 10 * NM).max(h / 2)
}

/// The pour's min-width opening of `x` with radius `h` (∩ `x`).
pub fn opening(x: &Shapes, h: Coord, tol: Coord) -> Shapes {
    if h <= 0 || x.is_empty() {
        return x.clone();
    }
    let opened = boolean::offset(
        &boolean::offset(x, -h, Join::Round(tol.max(100))),
        h,
        Join::Round(tol.max(100)),
    );
    let opened = boolean::drop_spikes(
        boolean::drop_slit_holes(opened, boolean::SLIT_WIDTH),
        2 * GRID,
    );
    boolean::intersection(&opened, x)
}

/// Core erosion beyond which a small core counts as real ([`opening_cored`]):
/// a quarter of the noise level (≈ tol / 2). A strip the pour keeps at the
/// bottom of the polygonization band (2h − 2 tol) has a core ≈ `noise` wide
/// at the check radius, so it keeps its core; a piece whose largest disk is
/// within nm of the check radius (sweep seed 130 case 112: a 0.45 µm wide
/// core under a 5 µm tolerance) does not.
pub fn core_noise(h: Coord, tol: Coord) -> Coord {
    noise(h, tol) / 4
}

/// Core components at most this many `h` across are tested by
/// [`opening_cored`] (= `pour::THIN_PIECE_SPAN`: only pieces that small can
/// be whole thin pieces, and the test stays local).
pub const CORE_TEST_SPAN: Coord = 6;

/// True when the eroded core component `c` (radius `h`) is a sub-noise
/// speck or sliver: at most [`CORE_TEST_SPAN`] · h across and gone after a
/// further erosion by [`core_noise`].
pub fn is_noise_core(c: &[Vec<boolean::IP>], h: Coord, tol: Coord) -> bool {
    let b = ring_bbox(c);
    if (b.max.x - b.min.x).max(b.max.y - b.min.y) > CORE_TEST_SPAN * h {
        return false;
    }
    let d = core_noise(h, tol);
    if (b.max.x - b.min.x).min(b.max.y - b.min.y) < 2 * d {
        // no disk of radius d fits in the bbox
        return true;
    }
    boolean::area(&boolean::offset(
        &vec![c.to_vec()],
        -d,
        Join::Round(tol.max(100)),
    )) <= 0.0
}

/// [`opening`] without sub-noise core components ([`is_noise_core`]): the
/// neck check's opening (run 60). A piece whose only core is noise reads as
/// a whole thin piece (no contacts) – as [`crate::pour::drop_thin_pieces`]
/// sees it – instead of a spur off a core that holds no real disk.
pub fn opening_cored(x: &Shapes, h: Coord, tol: Coord) -> Shapes {
    if h <= 0 || x.is_empty() {
        return x.clone();
    }
    let mut e = boolean::offset(x, -h, Join::Round(tol.max(100)));
    e.retain(|c| !is_noise_core(c, h, tol));
    let opened = boolean::offset(&e, h, Join::Round(tol.max(100)));
    let opened = boolean::drop_spikes(
        boolean::drop_slit_holes(opened, boolean::SLIT_WIDTH),
        2 * GRID,
    );
    boolean::intersection(&opened, x)
}

/// Width below which a residual part is overlay noise (grid units, nm).
const HAIR: Coord = 3 * GRID;

/// The residual without its sub-[`HAIR`] slivers: copper and opened copper
/// share their straight edges up to vertex snapping, so the difference can
/// join two residual pieces millimetres apart through a zero-width double
/// edge along such an edge – whether it does depends on how the window was
/// cut, so the component's bbox (its identity for the blocks) did too
/// (run 23, `tests/degenerate_model.rs`: a 7.5 mm hair along a zero-width
/// track's clearance edge; live ≠ fresh). A tiny opening (miter, so straight
/// edges and corners stay put) splits them; the result moves by ≤ HAIR.
fn ring_bbox(shape: &[Vec<boolean::IP>]) -> BBox {
    BBox::of_points(
        &shape
            .iter()
            .flatten()
            .map(|p| boolean::pt(*p))
            .collect::<Vec<_>>(),
    )
}

fn drop_hairs(r: Shapes) -> Shapes {
    if r.is_empty() {
        return r;
    }
    boolean::offset(
        &boolean::offset(&r, -HAIR, Join::Miter(0.05)),
        HAIR,
        Join::Miter(0.05),
    )
}

#[derive(Clone, Debug, PartialEq)]
struct Raw {
    at: Pt,
    depth: Coord,
    contacts: usize,
    area: f64,
    bbox: BBox,
}

fn fp(p: boolean::IP) -> [f64; 2] {
    [p.x as f64 * GRID as f64, p.y as f64 * GRID as f64]
}

/// Neck sites of `x` at radius `h` (no thickness).
fn raw_sites(x: &Shapes, h: Coord, tol: Coord) -> Vec<Raw> {
    raw_sites_in(x, h, tol, None)
}

/// [`raw_sites`], restricted to residual components whose bbox meets `probe`
/// (`None`: all). With a probe the residual keeps its hairs, and the sites
/// (verdict, bbox, contacts) are those of the hair-keeping full evaluation
/// meeting `probe`: a component's verdict and bbox depend on itself and the
/// opened copper within `h + noise` of it only. With a probe, `depth` (and
/// `at`) are exact only up to `h + noise` – deeper is all one verdict.
fn raw_sites_in(x: &Shapes, h: Coord, tol: Coord, probe: Option<&BBox>) -> Vec<Raw> {
    raw_sites_sel(
        x,
        h,
        tol,
        probe
            .map(|pb| move |b: &BBox| b.intersects(pb))
            .as_ref()
            .map(|f| f as &dyn Fn(&BBox) -> bool),
        probe.is_some(),
        probe.is_none(),
    )
}

/// Residual components whose vertex bbox `select`s (`None`: all); `capped`:
/// opened edges farther than `h + noise` (+ margin) from every selected
/// component are left out of the depth search (depth exact only up to there);
/// `hairs`: residual slivers are dropped first ([`drop_hairs`]; block and
/// whole-fill evaluation – the thickness bisection reads one window per
/// site, the same live and fresh, and skips the cost).
fn raw_sites_sel(
    x: &Shapes,
    h: Coord,
    tol: Coord,
    select: Option<&dyn Fn(&BBox) -> bool>,
    capped: bool,
    hairs: bool,
) -> Vec<Raw> {
    // run 61: the opening stays exact (noise cores included – a piece that
    // also holds a real core keeps the copper round its noise core, sweep
    // seed 114); a whole piece whose cores are ALL noise is a whole thin
    // piece outright (contacts 0), as `pour::drop_thin_pieces` sees it
    let (thin, rest): (Vec<_>, Vec<_>) = x.iter().partition(|p| is_noise_piece(p, h, tol));
    let o = opening(x, h, tol);
    let mut thin_raws: Vec<Raw> = Vec::new();
    for p in &thin {
        let bbox = ring_bbox(p);
        if select.is_some_and(|sel| !sel(&bbox)) {
            continue;
        }
        let v = p.iter().flatten().min_by_key(|q| (q.x, q.y)).unwrap();
        let a = boolean::area(&vec![(*p).clone()]).abs();
        thin_raws.push(Raw {
            at: boolean::pt(*v),
            depth: 0,
            contacts: 0,
            area: a,
            bbox,
        });
    }
    let xr: Shapes = if thin.is_empty() {
        x.clone()
    } else {
        rest.into_iter().cloned().collect()
    };
    let mut r = boolean::difference(&xr, &o);
    if hairs {
        // hair removal only shrinks a component: the ones not selected with
        // their hairs are not selected without them either
        if let Some(sel) = select {
            r.retain(|shape| sel(&ring_bbox(shape)));
        }
        r = drop_hairs(r);
    }
    let nz = noise(h, tol);
    // probe mode: the kept components' bbox grown by the largest distance a
    // verdict compares (h + noise) plus a margin – opened edges outside it
    // only matter for depths above that, which decide nothing
    let mut near: Option<[f64; 4]> = None;
    if let Some(sel) = select {
        let mut all: Option<BBox> = None;
        r.retain(|shape| {
            let b = shape.iter().flatten().fold(None::<BBox>, |acc, p| {
                let pp = BBox::of_points(&[boolean::pt(*p)]);
                Some(acc.map_or(pp, |a| a.union(pp)))
            });
            let keep = b.is_some_and(|b| sel(&b));
            if keep {
                let b = b.unwrap();
                all = Some(all.map_or(b, |a| a.union(b)));
            }
            keep
        });
        if let Some(a) = all.filter(|_| capped) {
            let m = (h + nz + 4 * CONTACT + 1000 * NM) as f64;
            near = Some([
                a.min.x as f64 - m,
                a.min.y as f64 - m,
                a.max.x as f64 + m,
                a.max.y as f64 + m,
            ]);
        }
    }
    if r.is_empty() {
        return thin_raws;
    }
    let lines: Vec<Line<[f64; 2]>> = o
        .iter()
        .flatten()
        .flat_map(|c| (0..c.len()).map(move |i| Line::new(fp(c[i]), fp(c[(i + 1) % c.len()]))))
        .filter(|l| {
            near.is_none_or(|n| {
                let (p, q) = (l.from, l.to);
                p[0].max(q[0]) >= n[0]
                    && p[0].min(q[0]) <= n[2]
                    && p[1].max(q[1]) >= n[1]
                    && p[1].min(q[1]) <= n[3]
            })
        })
        .collect();
    let tree = RTree::bulk_load(lines);
    let dist = |p: [f64; 2]| -> f64 {
        tree.nearest_neighbor(p)
            .map_or(f64::INFINITY, |l| l.distance_2(&p).sqrt())
    };
    let mut out = Vec::new();
    for shape in &r {
        let a = boolean::area(&vec![shape.clone()]).abs();
        if a < (nz as f64) * (nz as f64) {
            continue;
        }
        let mut contacts = 0usize;
        let mut depth = 0.0f64;
        let mut at = [0.0, 0.0];
        let mut bb: Option<BBox> = None;
        for (ri, ring) in shape.iter().enumerate() {
            if ring.is_empty() || (ri > 0 && is_hair_ring(ring)) {
                continue;
            }
            // samples in cyclic order: vertex, points along the edge (midpoint;
            // every h/2 on long edges), vertex, …
            let n = ring.len();
            let mut ds: Vec<f64> = Vec::with_capacity(2 * n);
            let step = (h as f64 / 2.0).max(1.0);
            for i in 0..n {
                let (p, q) = (fp(ring[i]), fp(ring[(i + 1) % n]));
                let len = ((q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2)).sqrt();
                let k = ((len / step).ceil() as usize).clamp(2, 64);
                for j in 0..k {
                    let t = j as f64 / k as f64;
                    let s = [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
                    let d = dist(s);
                    if d > depth || (d == depth && (s[0], s[1]) < (at[0], at[1])) {
                        depth = d;
                        at = s;
                    }
                    ds.push(d);
                }
                let pp = boolean::pt(ring[i]);
                bb = Some(bb.map_or(BBox::of_points(&[pp]), |b| b.union(BBox::of_points(&[pp]))));
            }
            contacts += ring_contacts(&ds, nz as f64);
        }
        let mut d = if depth.is_finite() {
            depth.round() as Coord
        } else {
            Coord::MAX / 4
        };
        if contacts == 0 {
            // a whole thin piece: its distance to other (opened) copper is
            // no property of the piece – depth 0, marker = its lowest-left
            // vertex (a geometric extreme: independent of extra collinear
            // vertices)
            d = 0;
            let v = shape.iter().flatten().min_by_key(|p| (p.x, p.y)).unwrap();
            at = fp(*v);
        }
        let site = if tree.size() == 0 || contacts == 0 {
            true
        } else {
            d > nz && (contacts >= 2 || d > h + nz)
        };
        if site {
            out.push(Raw {
                at: Pt::new(at[0].round() as Coord, at[1].round() as Coord),
                depth: d,
                contacts,
                area: a,
                bbox: bb.unwrap(),
            });
        }
    }
    out.extend(thin_raws);
    out
}

/// A piece of `x` (outer ring + holes) at most [`CORE_TEST_SPAN`] · h across
/// whose erosion by `h` leaves cores, all of them noise ([`is_noise_core`]):
/// a whole thin piece for the check (run 61) – the same test
/// `pour::drop_thin_pieces` applies (pieces without any core keep the plain
/// residual evaluation).
fn is_noise_piece(p: &[Vec<boolean::IP>], h: Coord, tol: Coord) -> bool {
    let Some(outer) = p.first().filter(|o| !o.is_empty()) else {
        return false;
    };
    let bb = ring_bbox(std::slice::from_ref(outer));
    let (w, hh) = (bb.max.x - bb.min.x, bb.max.y - bb.min.y);
    if w.max(hh) > CORE_TEST_SPAN * h {
        return false;
    }
    // (no min-size shortcut: offset rounding leaves a sliver core in a piece
    // nm narrower than 2h – sweep seed 130 case 112)
    let core = boolean::offset(&clean(vec![p.to_vec()]), -h, Join::Round(tol.max(100)));
    !core.is_empty() && core.iter().all(|c| is_noise_core(c, h, tol))
}

/// A ring thinner than [`HAIR`] on average (2 · area / perimeter): a
/// degenerate hole the overlay or [`drop_hairs`] leaves at a tangent point
/// (run 57, neck sweep seed 46 case 102: a 3-vertex hole 4 nm long and 2 nm²
/// in the cusp of a flat tip cut's chord end counted as a second contact, so
/// the cusp read as a bridge).
fn is_hair_ring(ring: &[boolean::IP]) -> bool {
    let n = ring.len();
    if n < 3 {
        return true;
    }
    let mut a2: i128 = 0;
    let mut per = 0.0f64;
    for i in 0..n {
        let (p, q) = (ring[i], ring[(i + 1) % n]);
        a2 += p.x as i128 * q.y as i128 - q.x as i128 * p.y as i128;
        per += (q.x as f64 - p.x as f64).hypot(q.y as f64 - p.y as f64);
    }
    // grid units: mean width a2 / per (a2 = 2 · area)
    (a2.unsigned_abs() as f64) < (HAIR / GRID) as f64 * per
}

/// Separate contacts of one residual ring with the opened copper, from the
/// cyclic sample distances `ds`: runs of samples on the opened copper's
/// boundary (≤ [`CONTACT`]), where two runs are one contact unless the ring
/// between them leaves the opened copper by more than `nz` (a vertex or
/// sample that merely misses the boundary by a few nm – e.g. a collinear
/// vertex of a cell cut next to a tangential junction – splits nothing).
fn ring_contacts(ds: &[f64], nz: f64) -> usize {
    let n = ds.len();
    let near = |i: usize| ds[i % n] <= CONTACT as f64;
    let Some(start) = (0..n).find(|&i| !near(i) && near(i + 1)) else {
        // all near: one contact (a residual along the opened copper); none near: 0
        return usize::from(near(0));
    };
    // walk one cycle from the end of a far run: count far runs deeper than nz
    let mut deep = 0usize;
    let mut i = start + 1;
    let mut far_max = 0.0f64;
    let mut in_far = false;
    while i <= start + n {
        if near(i) {
            if in_far && far_max > nz {
                deep += 1;
            }
            in_far = false;
            far_max = 0.0;
        } else {
            in_far = true;
            far_max = far_max.max(ds[i % n]);
        }
        i += 1;
    }
    // the far run ending at `start` closes the cycle
    if in_far && far_max > nz {
        deep += 1;
    }
    // k deep far runs separate k contacts (at least one: some sample is near)
    deep.max(1)
}

/// A fill's copper as pieces with a bbox index – grid cells of one slicing
/// pass ([`FillCells::sliced`]) or the tile pieces of a tile-form fill
/// ([`FillCells::of_model_fill`]): the copper inside any window (∪ of the
/// pieces meeting it, ⊇ fill ∩ window, ⊆ fill) without a global union.
#[derive(Clone, Debug)]
pub struct FillCells {
    pieces: Shapes,
    tree: RTree<GeomWithData<Rectangle<[i64; 2]>, usize>>,
    bbox: Option<BBox>,
    /// model fill shape hash → its pieces (for [`FillCells::of_model_fill_reusing`])
    src: Vec<(u64, std::ops::Range<usize>)>,
}

impl FillCells {
    /// Any decomposition whose union is the fill (pieces may overlap).
    pub fn from_pieces(pieces: Shapes) -> Self {
        let bbs = boolean::shape_bboxes(&pieces);
        let bbox = bbs.iter().copied().reduce(|a, b| a.union(b));
        let items = bbs
            .into_iter()
            .enumerate()
            .map(|(i, b)| {
                GeomWithData::new(
                    Rectangle::from_corners([b.min.x, b.min.y], [b.max.x, b.max.y]),
                    i,
                )
            })
            .collect();
        FillCells {
            pieces,
            tree: RTree::bulk_load(items),
            bbox,
            src: Vec::new(),
        }
    }

    /// `fill` cut along a square grid of `pitch`.
    pub fn sliced(fill: &Shapes, pitch: Coord) -> Self {
        Self::from_pieces(boolean::grid_slice(fill, pitch))
    }

    /// A model fill shape by shape (tile pieces stay pieces).
    pub fn of_model_fill(fill: &[tr_model::Shape], tol: Coord) -> Self {
        Self::of_model_fill_reusing(fill, tol, None)
    }

    /// [`FillCells::of_model_fill`], taking the pieces of shapes `prev` (built
    /// from the previous fill with the same `tol`) already converted – after a
    /// tile re-pour only the re-poured tiles' shapes are new.
    pub fn of_model_fill_reusing(
        fill: &[tr_model::Shape],
        tol: Coord,
        prev: Option<&FillCells>,
    ) -> Self {
        use std::hash::{Hash, Hasher};
        let old: std::collections::HashMap<u64, std::ops::Range<usize>> = prev
            .map(|p| p.src.iter().cloned().collect())
            .unwrap_or_default();
        let hashes: Vec<u64> = fill
            .iter()
            .map(|s| {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                s.hash(&mut h);
                h.finish()
            })
            .collect();
        let conv: Vec<Option<Shapes>> = crate::tiled::par_map(fill.len(), |i| {
            (!old.contains_key(&hashes[i])).then(|| {
                if fill[i].outer.vertices.is_empty() {
                    return Vec::new();
                }
                boolean::to_polys(
                    &crate::shape::Shape::Polygon(crate::model::poly_of(&fill[i], tol)),
                    tol,
                    false,
                )
            })
        });
        let mut pieces: Shapes = Vec::new();
        let mut src = Vec::with_capacity(fill.len());
        for (i, c) in conv.into_iter().enumerate() {
            let start = pieces.len();
            match c {
                Some(c) => pieces.extend(c),
                None => pieces.extend(
                    prev.unwrap().pieces[old[&hashes[i]].clone()]
                        .iter()
                        .cloned(),
                ),
            }
            src.push((hashes[i], start..pieces.len()));
        }
        let mut c = Self::from_pieces(pieces);
        c.src = src;
        c
    }

    pub fn bbox(&self) -> Option<BBox> {
        self.bbox
    }

    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    /// The copper inside `w` (cleaned: no slit holes, no needle spikes, no
    /// cut vertices): the pieces meeting `w`, united and clipped to `w` in one
    /// overlay (tile pieces of a tiled pour are much larger than a window).
    pub fn window(&self, w: BBox) -> Shapes {
        let env = AABB::from_corners([w.min.x, w.min.y], [w.max.x, w.max.y]);
        let mut ids: Vec<usize> = self
            .tree
            .locate_in_envelope_intersecting(env)
            .map(|g| g.data)
            .collect();
        ids.sort_unstable();
        let parts: Shapes = ids.into_iter().map(|i| self.pieces[i].clone()).collect();
        if parts.is_empty() {
            return Vec::new();
        }
        clean(boolean::intersection_local(
            &parts,
            &crate::pour::rect_shapes(w),
        ))
    }
}

/// Zero-width spikes / slit holes carry no copper (stored fills may have them).
/// Vertices a cell cut left on straight edges are dropped too, so a window
/// and the whole fill share their vertices around a site.
pub fn clean(x: Shapes) -> Shapes {
    boolean::canonical(boolean::drop_collinear(
        boolean::drop_spikes(boolean::drop_slit_holes(x, boolean::SLIT_WIDTH), 2 * GRID),
        GRID,
    ))
}

fn contains(outer: &BBox, inner: &BBox) -> bool {
    outer.min.x <= inner.min.x
        && outer.min.y <= inner.min.y
        && outer.max.x >= inner.max.x
        && outer.max.y >= inner.max.y
}

/// Two evaluations of one residual component (from different windows: equal
/// up to boolean vertex details).
const DUP: Coord = 200 * NM;

fn same(a: &BBox, b: &BBox) -> bool {
    (a.min.x - b.min.x).abs() <= DUP
        && (a.min.y - b.min.y).abs() <= DUP
        && (a.max.x - b.max.x).abs() <= DUP
        && (a.max.y - b.max.y).abs() <= DUP
}

/// Drop repeated evaluations of the same component (first one wins), sorted.
fn dedup(mut v: Vec<Raw>) -> Vec<Raw> {
    v.sort_by_key(|r| (r.bbox.min.x, r.bbox.min.y, r.bbox.max.x, r.bbox.max.y));
    let mut out: Vec<Raw> = Vec::with_capacity(v.len());
    for r in v {
        let dup = out
            .iter()
            .rev()
            .take_while(|o| r.bbox.min.x - o.bbox.min.x <= DUP)
            .any(|o| {
                same(&o.bbox, &r.bbox) && (o.area - r.area).abs() <= 1e-3 * o.area.max(r.area) + 1e6
            });
        if !dup {
            out.push(r);
        }
    }
    out
}

/// Exact sites (at radius `h`) whose residual bbox `accept`s, evaluated on
/// windows around `region`: a site counts once its bbox grown by [`reach`]
/// lies inside the window (or the window holds the whole fill); a site cut by
/// the window's border is evaluated again on a window around it, grown until
/// it fits. Repeated evaluations are left for [`dedup`].
fn sites_near(
    cells: &FillCells,
    region: BBox,
    h: Coord,
    tol: Coord,
    accept: &dyn Fn(&BBox) -> bool,
) -> (Vec<Raw>, BBox) {
    let m = reach(h, tol);
    // a first window two reaches out: most sites meeting `region` fit
    let mut w = region.inflate(2 * m);
    let mut covered = w;
    let Some(fb) = cells.bbox() else {
        return (Vec::new(), covered);
    };
    let all = fb.inflate(m);
    let mut out = Vec::new();
    // components to look for (None: all meeting `region`)
    let mut near: Option<Vec<BBox>> = None;
    for pass in 0.. {
        let whole = contains(&w, &all);
        covered = covered.union(w);
        let mut cut: Vec<BBox> = Vec::new();
        let mut grow = w;
        let pick = |bb: &BBox| {
            accept(bb)
                && near
                    .as_ref()
                    .is_none_or(|n| n.iter().any(|b| b.intersects(bb)))
        };
        for r in raw_sites_sel(&cells.window(w), h, tol, Some(&pick), false, true) {
            let ms = site_reach(r.depth, r.contacts, h, tol);
            if whole || contains(&w, &r.bbox.inflate(ms)) {
                out.push(r);
            } else {
                // cut by the border (or a border artifact): all of them again
                // on one window grown to hold each with its reach + `reach`
                grow = grow.union(r.bbox.inflate(ms.saturating_add(m)));
                cut.push(r.bbox);
            }
        }
        if cut.is_empty() {
            break;
        }
        // (bounded: the whole fill after a few passes)
        w = if pass >= 4 || contains(&grow, &all) {
            all
        } else {
            grow
        };
        near = Some(cut);
    }
    (out, covered)
}

/// Local copper width at a raw site (bisection, [`STEPS`]).
fn thickness(cells: &FillCells, s: &Raw, h: Coord, tol: Coord) -> NeckSite {
    let nz = noise(h, tol);
    // exact for every radius ≤ h (residuals shrink with the radius): the
    // result does not depend on how the copper around was cut into pieces
    // (the bisection only asks for verdicts, which see opened copper within
    // h + noise: `reach`, no diagonal)
    let xw = cells.window(s.bbox.inflate(reach(h, tol)));
    let probe = s.bbox.inflate(nz);
    let exists = |r: Coord| {
        raw_sites_in(&xw, r, tol, Some(&probe))
            .iter()
            .any(|t| t.bbox.intersects(&probe))
    };
    // largest radius at which the site is gone: lo gone (or noise), hi exists
    let (mut lo, mut hi) = (nz.min(h), h);
    if exists(lo) {
        hi = lo;
        lo = 0;
    } else {
        for _ in 0..STEPS {
            let mid = lo + (hi - lo) / 2;
            if exists(mid) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
    }
    NeckSite {
        at: s.at,
        thickness: lo + hi,
        area: s.area,
        contacts: s.contacts,
        depth: s.depth,
        bbox: s.bbox,
    }
}

fn finish(cells: &FillCells, raw: Vec<Raw>, h: Coord, tol: Coord) -> Vec<NeckSite> {
    let mut out: Vec<NeckSite> =
        crate::tiled::par_map(raw.len(), |k| thickness(cells, &raw[k], h, tol));
    out.sort_by_key(|a| (a.at.x, a.at.y, a.bbox.min.x, a.bbox.min.y));
    out
}

/// Every place where `fill` (grid shapes, one copper area) is thinner than
/// `min_width`, sorted by location. `tol` = chord tolerance of the round
/// regrowth (the pour's). Empty when `min_width <= 0`. One opening of the
/// whole fill (the reference for [`BlockSites`]).
pub fn neck_sites(fill: &Shapes, min_width: Coord, tol: Coord) -> Vec<NeckSite> {
    if min_width <= 0 || fill.is_empty() {
        return Vec::new();
    }
    let h = check_radius(min_width, tol);
    let fill = &clean(fill.clone());
    let raw = raw_sites(fill, h, tol);
    if raw.is_empty() {
        return Vec::new();
    }
    // thickness windows from grid cells (one slicing pass instead of a clip
    // of the whole fill per window)
    let cells = FillCells::sliced(fill, (4 * h).max(crate::shape::MM));
    finish(&cells, raw, h, tol)
}

/// One block of [`BlockSites`]: the exact sites found for it and the region
/// its windows read (it depends on the copper there only).
#[derive(Clone, Debug, PartialEq)]
struct Block {
    covered: BBox,
    raws: Vec<Raw>,
}

/// Neck sites of one fill evaluated block by block on a fixed grid (anchored
/// at the origin, `pitch` square blocks, each read through a window
/// [`reach`] larger – in parallel; sites cut by a window's border re-evaluated
/// on grown windows; duplicates of blocks sharing a site dropped).
///
/// Every block's result is a pure function of the copper in the region its
/// windows read (windows are clipped with a local-precision overlay and
/// canonicalized), and every site's thickness one of the copper around it.
/// So [`BlockSites::update`] after a change recomputes only blocks and
/// thicknesses that read a changed region and gets *exactly* the result
/// [`BlockSites::new`] gives for the new fill. Against the one-opening
/// reference [`neck_sites`] the sites agree up to the overlay's vertex
/// snapping (sub-µm; DESIGN.md §6f).
#[derive(Clone, Debug, PartialEq)]
pub struct BlockSites {
    pub width: Coord,
    pub tol: Coord,
    pub pitch: Coord,
    fill_bbox: Option<BBox>,
    blocks: std::collections::BTreeMap<(i64, i64), Block>,
    /// All sites, sorted by location.
    pub sites: Vec<NeckSite>,
}

/// Default block edge: a few reaches, small enough that a moved object
/// re-reads little copper.
pub const BLOCK_PITCH: Coord = 5 * crate::shape::MM;

impl BlockSites {
    fn h(&self) -> Coord {
        check_radius(self.width, self.tol)
    }

    fn keys(&self) -> Vec<(i64, i64)> {
        let Some(fb) = self.fill_bbox else {
            return Vec::new();
        };
        let p = self.pitch;
        let (i0, i1) = (fb.min.x.div_euclid(p), fb.max.x.div_euclid(p));
        let (j0, j1) = (fb.min.y.div_euclid(p), fb.max.y.div_euclid(p));
        (j0..=j1)
            .flat_map(|j| (i0..=i1).map(move |i| (i, j)))
            .collect()
    }

    fn eval(&self, cells: &FillCells, k: (i64, i64)) -> Block {
        let p = self.pitch;
        let min = Pt::new(k.0 * p, k.1 * p);
        let b = BBox {
            min,
            max: Pt::new(min.x + p - 1, min.y + p - 1),
        };
        let (raws, covered) =
            sites_near(cells, b, self.h(), self.tol, &|bb: &BBox| bb.intersects(&b));
        Block { covered, raws }
    }

    /// Sites of `cells` (one copper area) thinner than `width`; `tol` = the
    /// pour's chord tolerance; `pitch` = block edge (raised to [`reach`]).
    pub fn new(cells: &FillCells, width: Coord, tol: Coord, pitch: Coord) -> Self {
        let mut s = BlockSites {
            width,
            tol,
            pitch: 1,
            fill_bbox: cells.bbox(),
            blocks: Default::default(),
            sites: Vec::new(),
        };
        if width <= 0 {
            s.fill_bbox = None;
            return s;
        }
        s.pitch = pitch.max(reach(s.h(), tol));
        let keys = s.keys();
        let blocks = crate::tiled::par_map(keys.len(), |i| s.eval(cells, keys[i]));
        s.blocks = keys.into_iter().zip(blocks).collect();
        s.sites = s.assemble(cells, None);
        s
    }

    /// The same for the changed fill `cells`, whose copper differs from the
    /// previous one only inside `changed` (the pour cache's dirty regions).
    /// Equal to `BlockSites::new(cells, width, tol, pitch)`.
    pub fn update(&mut self, cells: &FillCells, changed: &[BBox]) {
        if self.width <= 0 {
            return;
        }
        let hit = |b: &BBox| changed.iter().any(|d| d.intersects(b));
        if cells.bbox() != self.fill_bbox {
            // the block grid and the whole-fill windows follow the fill's bbox
            *self = BlockSites::new(cells, self.width, self.tol, self.pitch);
            return;
        }
        let keys: Vec<(i64, i64)> = self
            .blocks
            .iter()
            .filter(|(_, b)| hit(&b.covered))
            .map(|(k, _)| *k)
            .collect();
        let fresh = crate::tiled::par_map(keys.len(), |i| self.eval(cells, keys[i]));
        for (k, b) in keys.into_iter().zip(fresh) {
            self.blocks.insert(k, b);
        }
        let old = std::mem::take(&mut self.sites);
        self.sites = self.assemble(cells, Some((&old, changed)));
    }

    /// The blocks' sites in block order, duplicates dropped, thickness taken
    /// from `old` where the site and the copper around it are unchanged.
    fn assemble(&self, cells: &FillCells, old: Option<(&[NeckSite], &[BBox])>) -> Vec<NeckSite> {
        let (h, tol) = (self.h(), self.tol);
        let raw = dedup(
            self.blocks
                .values()
                .flat_map(|b| b.raws.iter().cloned())
                .collect(),
        );
        let m = reach(h, tol);
        let key = |at: Pt, b: BBox| (at.x, at.y, b.min.x, b.min.y, b.max.x, b.max.y);
        let by_key: std::collections::HashMap<_, &NeckSite> = old
            .map(|(o, _)| o.iter().map(|s| (key(s.at, s.bbox), s)).collect())
            .unwrap_or_default();
        let mut out: Vec<NeckSite> = crate::tiled::par_map(raw.len(), |k| {
            let r = &raw[k];
            if let Some((_, changed)) = old {
                let w = r.bbox.inflate(m);
                if !changed.iter().any(|d| d.intersects(&w)) {
                    if let Some(o) = by_key.get(&key(r.at, r.bbox)).filter(|o| {
                        o.area == r.area && o.contacts == r.contacts && o.depth == r.depth
                    }) {
                        return (*o).clone();
                    }
                }
            }
            thickness(cells, r, h, tol)
        });
        out.sort_by_key(|a| (a.at.x, a.at.y, a.bbox.min.x, a.bbox.min.y));
        out
    }
}

/// Probe P1d's `Keep` answer on the check side: is `s` (a site of a fill
/// checked at `width`) a whole piece the pour's flat tip cuts may leave
/// thinner than `width` – so a fill poured under `Keep` would report it as a
/// neck? Such a piece held a `2h` disk before its acute tips were cut at
/// their `2h` chords, so it is compact and about the disk's size. A site's
/// thickness is the *local* width at its thinnest point (down to 0.2 h at a
/// cut 20° tip), so the test reads the residual's size instead. Exempt when
/// the site has no contact with opened copper (a whole piece), its bbox is
/// at most [`THIN_PIECE_SPAN`](crate::pour::THIN_PIECE_SPAN) · h across (the
/// span `drop_thin_pieces` uses) and at least [`THIN_PIECE_MIN_SIDE`] · h on
/// each side, its area is at least [`THIN_PIECE_MIN_AREA`] · h² and at
/// least [`THIN_PIECE_MIN_FILL`] of its bbox. A sliver or a small square –
/// a stored piece no `2h` disk ever fitted in – fails and stays a finding.
/// Bounds: theory (the disk less three tip caps) and the sweep
/// `tests/thin_piece_exempt.rs` (3000 random small triangles / quads).
pub fn is_flat_cut_piece(s: &NeckSite, width: Coord) -> bool {
    let h = width / 2;
    if h <= 0 || s.contacts != 0 {
        return false;
    }
    let (w, hh) = (s.bbox.max.x - s.bbox.min.x, s.bbox.max.y - s.bbox.min.y);
    if w.max(hh) > crate::pour::THIN_PIECE_SPAN * h {
        return false;
    }
    let hf = h as f64;
    let (wf, hhf) = (w as f64, hh as f64);
    wf.min(hhf) >= THIN_PIECE_MIN_SIDE * hf
        && s.area >= THIN_PIECE_MIN_AREA * hf * hf
        && s.area >= THIN_PIECE_MIN_FILL * wf * hhf
}

/// Least area, in h², of a piece [`is_flat_cut_piece`] exempts: a `2h` disk
/// less the caps of three tip chords (equilateral, chords h/2 from the
/// centre: 1.30 h²), with margin (sweep minimum: see the test).
pub const THIN_PIECE_MIN_AREA: f64 = 1.0;

/// Least bbox side, in h, of a piece [`is_flat_cut_piece`] exempts
/// (equilateral minimum: 1.5 h).
pub const THIN_PIECE_MIN_SIDE: f64 = 1.0;

/// Least share of its bbox a piece [`is_flat_cut_piece`] exempts covers (a
/// triangle covers ≥ 1/2 of its bbox; tip cuts shrink both).
pub const THIN_PIECE_MIN_FILL: f64 = 0.35;

/// Width a polygon's copper must keep: `override_width` when > 0, else the
/// polygon's own min-neck setting (0 = not checked).
pub fn polygon_min_width(p: &tr_model::Polygon, override_width: Coord) -> Coord {
    let w = if override_width > 0 {
        override_width
    } else {
        // a hatched pour is drawn with its line width even if that is smaller
        crate::hatch::hatch_of(&p.settings)
            .map_or(p.settings.min_neck, |h| p.settings.min_neck.min(h.line))
    };
    w.clamp(0, crate::model::MAX_NECK_WIDTH)
}

/// Neck sites of one model polygon's fill (stored or poured; tile-form fills
/// are united first, so tile seams are no necks) at
/// [`polygon_min_width`]. Empty without a fill or a width.
pub fn polygon_necks(p: &tr_model::Polygon, override_width: Coord) -> Vec<NeckSite> {
    polygon_blocks(p, override_width)
        .map(|b| b.sites)
        .unwrap_or_default()
}

/// [`BlockSites`] of one model polygon's fill at [`polygon_min_width`]
/// (tile pieces stay pieces; [`BLOCK_PITCH`]). `None` without a fill or a
/// width.
pub fn polygon_blocks(p: &tr_model::Polygon, override_width: Coord) -> Option<BlockSites> {
    polygon_blocks_cells(p, override_width).map(|x| x.0)
}

/// [`polygon_blocks`] and the fill's cells (kept for the next update).
pub fn polygon_blocks_cells(
    p: &tr_model::Polygon,
    override_width: Coord,
) -> Option<(BlockSites, FillCells)> {
    let w = polygon_min_width(p, override_width);
    let fill = p.fill.as_ref().filter(|f| !f.is_empty() && w > 0)?;
    let tol = crate::model::pour_tol(p.settings.arc_tolerance);
    sites_of_model_fill(fill, w, tol)
}

/// The sites of a model fill at `width`, with the cells they were taken from. Copper beyond the range of the overlay
/// is computed near the origin (the cells then lie there, the sites at their place). `None`: the fill is
/// [`too_large`].
pub fn sites_of_model_fill(
    fill: &[tr_model::Shape],
    width: Coord,
    tol: Coord,
) -> Option<(BlockSites, FillCells)> {
    let d = match place(fill) {
        Place::InRange => {
            let cells = FillCells::of_model_fill(fill, tol);
            return Some((BlockSites::new(&cells, width, tol, BLOCK_PITCH), cells));
        }
        Place::Move(d) => d,
        Place::TooLarge => return None,
    };
    let moved: Vec<_> = fill.iter().map(|s| s.translated(d)).collect();
    let cells = FillCells::of_model_fill(&moved, tol);
    let mut found = BlockSites::new(&cells, width, tol, BLOCK_PITCH);
    let back = |p: Pt| Pt::new(p.x - d.x, p.y - d.y);
    for s in &mut found.sites {
        s.at = back(s.at);
        s.bbox = BBox {
            min: back(s.bbox.min),
            max: back(s.bbox.max),
        };
    }
    Some((found, cells))
}

pub(crate) fn place(fill: &[tr_model::Shape]) -> Place {
    let boxes = fill.iter().map(tr_model::Shape::bbox_with_holes);
    boolean::place_of(boxes.filter(|r| !r.is_empty()).map(BBox::from))
}

/// Is the fill larger than the overlay can hold (over 2 m), so that its narrow places are not looked for?
pub fn too_large(fill: &[tr_model::Shape]) -> bool {
    place(fill) == Place::TooLarge
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::{MM, UM};

    fn rect(x0: Coord, y0: Coord, x1: Coord, y1: Coord) -> Shapes {
        crate::pour::rect_shapes(BBox {
            min: Pt::new(x0, y0),
            max: Pt::new(x1, y1),
        })
    }

    /// Two 2 mm squares joined by a bridge of width `w`, length 1 mm.
    fn dumbbell(w: Coord) -> Shapes {
        let a = rect(0, 0, 2 * MM, 2 * MM);
        let b = rect(3 * MM, 0, 5 * MM, 2 * MM);
        let br = rect(2 * MM - UM, MM - w / 2, 3 * MM + UM, MM + w / 2);
        boolean::union(&boolean::union(&a, &b), &br)
    }

    #[test]
    fn bridge_narrower_than_the_width_is_one_site_with_its_width() {
        let tol = 5 * UM;
        let s = neck_sites(&dumbbell(200 * UM), 300 * UM, tol);
        assert_eq!(s.len(), 1, "{s:?}");
        assert!(s[0].contacts >= 2);
        assert!(
            (s[0].thickness - 200 * UM).abs() <= 300 * UM / 64,
            "thickness {}",
            s[0].thickness
        );
        assert!(s[0].at.x > 2 * MM - 200 * UM && s[0].at.x < 3 * MM + 200 * UM);
        // wide enough bridge: nothing (its 90° corners are not necks)
        assert!(neck_sites(&dumbbell(400 * UM), 300 * UM, tol).is_empty());
        assert!(neck_sites(&dumbbell(200 * UM), 0, tol).is_empty());
        // short bridge (100 µm long, shallower than h): found by its two contacts
        let a = rect(0, 0, 2 * MM, 2 * MM);
        let b = rect(2 * MM + 100 * UM, 0, 4 * MM, 2 * MM);
        let br = rect(2 * MM - UM, MM - 100 * UM, 2 * MM + 101 * UM, MM + 100 * UM);
        let s = neck_sites(&boolean::union(&boolean::union(&a, &b), &br), 300 * UM, tol);
        assert_eq!(s.len(), 1, "{s:?}");
        assert!(s[0].contacts >= 2 && s[0].depth < 150 * UM, "{s:?}");
        // local thickness of a short bridge: the largest disc through its
        // middle reaches into both squares – r² − (r − 50 µm)² = (100 µm)²
        // gives r = 125 µm, i.e. 250 µm (not the 200 µm cross-section)
        assert!(
            (s[0].thickness - 250 * UM).abs() <= 300 * UM / 64,
            "thickness {}",
            s[0].thickness
        );
    }

    /// The probe-restricted evaluation (thickness bisection) equals the full
    /// one restricted to the probe: same components, bboxes, areas, contacts
    /// and verdicts; depth equal wherever it decides anything (≤ h + noise).
    #[test]
    fn probe_restricted_sites_equal_the_full_sites_meeting_the_probe() {
        let tol = 5 * UM;
        let mut rng = crate::synth::Rng::new(7);
        let mut probes = 0;
        for seed in 0..40 {
            let mut x = rect(0, 0, 6 * MM, 6 * MM);
            for _ in 0..12 {
                let (px, py) = (rng.range(0, 6 * MM), rng.range(0, 6 * MM));
                let (w, l) = (rng.range(60, 500) * UM, rng.range(300, 3000) * UM);
                let f = if rng.chance(0.5) {
                    rect(px, py, px + l, py + w)
                } else {
                    rect(px, py, px + w, py + l)
                };
                x = if rng.chance(0.5) {
                    boolean::union(&x, &f)
                } else {
                    boolean::difference(&x, &f)
                };
            }
            let x = clean(x);
            for h in [60 * UM, 110 * UM, 160 * UM] {
                let full = raw_sites_sel(&x, h, tol, None, false, false);
                let nz = noise(h, tol);
                for s in full.iter().take(6) {
                    let probe = s.bbox.inflate(nz);
                    let want: Vec<&Raw> =
                        full.iter().filter(|t| t.bbox.intersects(&probe)).collect();
                    let got = raw_sites_in(&x, h, tol, Some(&probe));
                    assert_eq!(got.len(), want.len(), "seed {seed} h {h}");
                    for (g, w) in got.iter().zip(&want) {
                        assert_eq!(
                            (g.bbox, g.contacts, g.area),
                            (w.bbox, w.contacts, w.area),
                            "seed {seed} h {h}"
                        );
                        if w.depth <= h + nz {
                            assert_eq!((g.depth, g.at), (w.depth, w.at), "seed {seed} h {h}");
                        } else {
                            assert!(g.depth > h + nz, "seed {seed} h {h}");
                        }
                    }
                    probes += 1;
                }
            }
        }
        assert!(probes > 100, "{probes}");
    }

    #[test]
    fn plain_rectangle_and_opened_copper_have_no_sites() {
        let tol = 5 * UM;
        assert!(neck_sites(&rect(0, 0, 3 * MM, MM), 400 * UM, tol).is_empty());
        // idempotence: the opening of a shape with round notches has no necks
        let x = boolean::difference(
            &rect(0, 0, 4 * MM, 4 * MM),
            &boolean::inflated(
                &crate::shape::Shape::Circle {
                    c: Pt::new(2 * MM, 2 * MM),
                    r: 700 * UM,
                },
                0,
                tol,
                true,
            ),
        );
        let o = opening(&dumbbell(200 * UM), 150 * UM, tol);
        let s = neck_sites(&o, 300 * UM, tol);
        assert!(s.is_empty(), "{s:?}");
        let ox = opening(&x, 250 * UM, tol);
        let s = neck_sites(&ox, 500 * UM, tol);
        assert!(s.is_empty(), "{s:?}");
    }

    #[test]
    fn spur_and_thin_piece_are_sites_short_stub_is_not() {
        let tol = 5 * UM;
        // 150 µm wide spur, 1 mm long, on a 2 mm square
        let spur = boolean::union(
            &rect(0, 0, 2 * MM, 2 * MM),
            &rect(2 * MM - UM, MM, 3 * MM, MM + 150 * UM),
        );
        let s = neck_sites(&spur, 300 * UM, tol);
        assert_eq!(s.len(), 1, "{s:?}");
        assert_eq!(s[0].contacts, 1);
        assert!(
            (s[0].thickness - 150 * UM).abs() <= 300 * UM / 64,
            "{}",
            s[0].thickness
        );
        // a thin separate strip: whole piece, no contact
        let two = boolean::union(
            &rect(0, 0, 2 * MM, 2 * MM),
            &rect(3 * MM, 0, 5 * MM, 100 * UM),
        );
        let s = neck_sites(&two, 300 * UM, tol);
        assert_eq!(s.len(), 1, "{s:?}");
        assert_eq!(s[0].contacts, 0);
        assert!(
            (s[0].thickness - 100 * UM).abs() <= 300 * UM / 64,
            "{}",
            s[0].thickness
        );
        // a stub shorter than h is not reported
        let stub = boolean::union(
            &rect(0, 0, 2 * MM, 2 * MM),
            &rect(2 * MM - UM, MM, 2 * MM + 60 * UM, MM + 150 * UM),
        );
        assert!(
            neck_sites(&stub, 300 * UM, tol).is_empty(),
            "{:?}",
            neck_sites(&stub, 300 * UM, tol)
        );
    }

    /// Run 60: a short piece whose core at the check radius is a sub-noise
    /// sliver is a whole thin piece; one with a core at least
    /// `2 · core_noise` wide is clean (strips at the bottom of the
    /// polygonization band stay legal).
    #[test]
    fn noise_core_piece_is_whole_and_thin() {
        let tol = 5 * UM;
        let w = 254 * UM;
        let r = check_radius(w, tol);
        let d = core_noise(r, tol);
        let len = 3 * w / 2; // 3 h long: a possible whole thin piece
                             // core 2 · (d / 4) wide: noise
        let thin = rect(0, 0, len, 2 * r + d / 2);
        let s = neck_sites(&thin, w, tol);
        assert_eq!(s.len(), 1, "{s:?}");
        assert_eq!(s[0].contacts, 0, "{s:?}");
        // core 3 d wide: real
        let ok = rect(0, 0, len, 2 * r + 3 * d);
        assert!(
            neck_sites(&ok, w, tol).is_empty(),
            "{:?}",
            neck_sites(&ok, w, tol)
        );
        // the pour's band: a strip 2h − 2 tol wide keeps its core
        let band = rect(0, 0, len, w - 2 * tol);
        assert!(
            neck_sites(&band, w, tol).is_empty(),
            "{:?}",
            neck_sites(&band, w, tol)
        );
        // drop_thin_pieces agrees
        let h = w / 2;
        assert!(crate::pour::drop_thin_pieces(thin.clone(), h, tol, None).is_empty());
        assert_eq!(
            crate::pour::drop_thin_pieces(ok.clone(), h, tol, None).len(),
            1
        );
        assert_eq!(
            crate::pour::drop_thin_pieces(band.clone(), h, tol, None).len(),
            1
        );
    }

    #[test]
    fn acute_corner_is_a_site_with_small_thickness() {
        let tol = 5 * UM;
        // triangle with a 20° tip
        let l = 3 * MM;
        let a = 10f64.to_radians();
        let tri: Shapes = vec![vec![vec![
            boolean::ip(Pt::new(0, 0)),
            boolean::ip(Pt::new(l, -(l as f64 * a.tan()) as Coord)),
            boolean::ip(Pt::new(l, (l as f64 * a.tan()) as Coord)),
        ]]];
        let s = neck_sites(&tri, 300 * UM, tol);
        assert_eq!(s.len(), 1, "{s:?}");
        assert!(s[0].at.x < 300 * UM, "{:?}", s[0].at);
        assert!(s[0].thickness < 300 * UM / 4, "{}", s[0].thickness);
    }
}
