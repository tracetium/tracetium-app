//! Length tuning: meanders inserted into the straight stretches of a track chain.
//!
//! Bump geometry (local frame: `u` along the stretch, `v` perpendicular to the chosen side),
//! chamfer `c`, top width `w`, amplitude `a ≥ 2c`:
//!
//! ```text
//!          (2c,a)────(2c+w,a)
//!         /                  \
//!     (c,a-c)              (3c+w,a-c)
//!       |                      |
//!     (c,c)                (3c+w,c)
//!     /                          \
//! (0,0)                      (4c+w,0)
//! ```
//! It replaces a straight piece of length `4c + w` and adds `2a + 4c(√2 − 2)` of length, so the
//! amplitude for a wanted extra length `e` is `a = e/2 + 2c(2 − √2)` (solved analytically for the
//! last bump). Bumps are spaced `g` apart; `w` and `g` are chosen so that parallel legs keep the
//! centre distance `spacing` (≥ width + clearance). Every bump is collision-checked against the
//! obstacles and shrunk (×¾ steps down to the minimum amplitude) or moved to the other side.
//!
//! Styles: **Accordion** – all bumps on one side (the other side is tried when blocked);
//! **Trombone** – bumps alternate sides (serpentine around the original centreline).
//! Delay targets: [`length_for_delay`].

use crate::geom::Rnd;
use crate::geom::{path_length, Coord, Pt, PtExt};
use crate::item::{ClearanceProvider, Item, ItemId, LayerId, NetId, Shape, NO_NET};
use std::collections::BTreeMap;

use crate::shove::Overlay;
use crate::world::{Obstacles, World};

use crate::line::ArcCorner;

#[path = "tune_fill.rs"]
mod fill;

const SQRT2: f64 = std::f64::consts::SQRT_2;
const HALF_PI: f64 = std::f64::consts::FRAC_PI_2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeanderStyle {
    Accordion,
    Trombone,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeanderSettings {
    pub style: MeanderStyle,
    pub min_amplitude: Coord,
    pub max_amplitude: Coord,
    /// Centre distance between parallel meander legs (≥ track width + clearance).
    pub spacing: Coord,
    /// 45° corner chamfer (0 = square corners); reduced automatically for small bumps.
    pub chamfer: Coord,
    /// Accept the result when |length − target| ≤ tolerance.
    pub tolerance: f64,
    /// Accordion: start on the left of the travel direction (else right).
    pub left_first: bool,
    /// Round the bump corners with quarter arcs of radius `chamfer` (tangent at the chamfer
    /// ends) instead of 45° chamfers; the result carries the arcs (`TuneResult::arcs`), the
    /// path holds their chords. Single tracks only (pair tuning keeps chamfers).
    pub arcs: bool,
    /// Allow the tuners to depart from `chamfer` as a fallback when a placement falls short
    /// (run 64; default on): the ¾ / ½-chamfer retries of single tracks (run 63), the
    /// ¾-chamfer pair bumps (runs 62 / 63) and the half chamfer of the taller skew bumps
    /// (run 62). Off, every bump keeps the configured chamfer (or less where a small bump
    /// needs it, as always) – the editor setting for users who want one corner style.
    pub chamfer_fallback: bool,
}

impl MeanderSettings {
    /// Reasonable defaults for a track of `width` with `clearance`.
    pub fn for_track(width: Coord, clearance: Coord) -> Self {
        let spacing = width + clearance.max(width);
        MeanderSettings {
            style: MeanderStyle::Accordion,
            min_amplitude: spacing,
            max_amplitude: 4 * spacing,
            spacing,
            chamfer: spacing / 3,
            tolerance: (tr_model::units::UNITS_PER_UM * 5) as f64,
            left_first: true,
            arcs: false,
            chamfer_fallback: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TuneStatus {
    /// Within tolerance of the target.
    Reached,
    /// Could not add enough length (no room); `missing` length units still needed.
    Short { missing: f64 },
    /// The track is already longer than target + tolerance (tuning only adds length).
    Long { excess: f64 },
}

#[derive(Clone, Debug, PartialEq)]
pub struct TuneResult {
    /// Tuned centreline (arc corners as chords).
    pub path: Vec<Pt>,
    /// Exact length (arcs counted as arcs, not chords).
    pub length: f64,
    pub status: TuneStatus,
    pub bumps: usize,
    /// Arc corners of the bumps (`MeanderSettings::arcs`), in path order.
    pub arcs: Vec<ArcCorner>,
}

/// Track length for a propagation delay `delay_ps` on a line with effective permittivity
/// `eps_eff`: `len = delay · c / √εeff`, in tr-model units.
pub fn length_for_delay(delay_ps: f64, eps_eff: f64) -> f64 {
    const C_MM_PER_PS: f64 = 0.299_792_458;
    delay_ps * C_MM_PER_PS / eps_eff.sqrt() * tr_model::units::UNITS_PER_MM as f64
}

/// Geometry of one bump.
#[derive(Clone, Copy, Debug)]
struct Bump {
    c: f64,
    w: f64,
    a: f64,
    /// Length of one 90° corner per unit of `c`: √2 (chamfer) or π/2 (quarter arc).
    k: f64,
}

impl Bump {
    fn footprint(&self) -> f64 {
        4.0 * self.c + self.w
    }
    fn added(&self) -> f64 {
        2.0 * self.a + 4.0 * self.c * (self.k - 2.0)
    }
    /// Local outline (excluding the first point (0,0)).
    fn local(&self) -> [(f64, f64); 7] {
        let Bump { c, w, a, .. } = *self;
        [
            (c, c),
            (c, a - c),
            (2.0 * c, a),
            (2.0 * c + w, a),
            (3.0 * c + w, a - c),
            (3.0 * c + w, c),
            (4.0 * c + w, 0.0),
        ]
    }
}

/// Amplitude giving extra length `e` with chamfer `c` (corner factor `k`).
fn amp_for(e: f64, c: f64, k: f64) -> f64 {
    e / 2.0 + 2.0 * c * (2.0 - k)
}

/// Amplitude and chamfer of the bump that adds exactly `e` (chamfer reduced when `a < 2c`).
fn finish(e: f64, c_set: f64, k: f64) -> (f64, f64) {
    let a = amp_for(e, c_set, k);
    if a >= 2.0 * c_set {
        (a, c_set)
    } else {
        // c = a/2: e = 2a(k − 1)
        let a = e / (2.0 * (k - 1.0));
        (a, a / 2.0)
    }
}

thread_local! {
    /// Placement effort of this thread in thousandths (run 31; per-kind weights since run 73,
    /// see [`EffortKind`]). A count, not a clock – what [`TuneSession::effort_budget`] is
    /// measured in (deterministic).
    static EFFORT_MILLI: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Placement effort counted so far on this thread (see [`TuneSession::effort_budget`]) – a
/// diagnostic for the editor's status bar and the timed tests.
pub fn effort_now() -> u64 {
    EFFORT_MILLI.with(|e| e.get()) / 1000
}

/// The exact (thousandths) effort counter: where an update's effort cap starts (run 80). The
/// cap used to compare `effort_now() - start` – both truncated to whole units of a counter that
/// runs on over the whole thread, so whether a placement still started depended by one unit on
/// the effort the thread had counted *before* the session (other sessions, other tests on the
/// same test thread): the same session settled in a different number of frames when run alone.
pub(crate) fn effort_mark() -> u64 {
    EFFORT_MILLI.with(|e| e.get())
}

/// Whole effort units counted since `mark` ([`effort_mark`]) – depends only on what was counted
/// in between.
pub(crate) fn effort_since(mark: u64) -> u64 {
    (EFFORT_MILLI.with(|e| e.get()) - mark) / 1000
}

pub(crate) fn effort_add(n: u64) {
    effort_add_as(EffortKind::Other, n);
}

/// What placement effort is counted for. Each kind is charged with its own weight
/// ([`EffortKind::weight_milli`]), fitted against wall time per frame (run 73, oracle tune
/// sessions, 1000 seeds: a least-squares fit of frame time on the per-kind counts). Before,
/// probe grid cells were charged one each and the self-clearance checks not at all: frames
/// spread 8 × in effort per ms (3 200 – 25 800, q5 – q95 of frames over 1 ms); with the
/// weights 2.9 × (1 700 – 4 900).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffortKind {
    /// Local grid cells a probe segment scans (`Ctx::clear`).
    ProbeCells = 0,
    /// Probes outside the local region (a full obstacle query, counted 4 each).
    ProbeFar = 1,
    /// Items fetched for a placement region (one per four).
    Region = 2,
    /// Head segments of shove attempts (`SHOVE_SEGMENT_EFFORT` each).
    Shove = 3,
    /// Everything else (corner checks, re-rounding, pair stages).
    Other = 4,
    /// Bump outlines built.
    Bump = 5,
    /// Outline points of the bumps' self-clearance checks.
    SelfClear = 6,
    /// Member points of skew meanders replayed from a pair session's cache (the stretch around
    /// them is recomputed: charged so a replaying frame is not under-counted).
    SkewReplay = 7,
    /// Result segments scanned when a squared corner gets its arc chords back
    /// (`restore_runs`, run 79: a box test each – charged as "other" before).
    Restore = 8,
    /// Corner-bump candidates checked (`place_corners`' `ok`, run 81). Most candidates fail
    /// before the obstacle probe (refused outline, the legs, the other bumps), so they were
    /// charged nothing: on a pair with many corners an update ran ≈ 18 000 checks (≈ 25 ms)
    /// below the cap.
    Corner = 9,
    /// Pusher segments the tuning shove stage's attempts examined
    /// ([`crate::shove::shove_work`], run 82), charged after each attempt: the per-segment
    /// charge of the head ([`EffortKind::Shove`]) is made before and cannot see how many
    /// victims the head meets (hostile tunes: ≈ 2 ms attempts charged 0.25 ms, 8 – 10 of them
    /// in one 20 ms frame).
    ShoveWork = 10,
}

impl EffortKind {
    /// Charged effort per counted unit, in thousandths (≈ 4 700 effort per ms on the 2-core
    /// test container, as the run 49 calibration the budget was set by). Fitted µs per unit:
    /// grid cell 0.005 – 0.012, bump outline 0.08, self-check point 0.012, shove head
    /// segment 2.1 (it was charged as 32 probe cells ≈ 6.8 µs), replayed skew member point
    /// ≈ 0.8 (the replayed stretch's uncached work), restored-corner result segment ≈ 0.1
    /// (run 79: `restore_runs` as a whole – its scan, `FarFrom` set-up and re-rounding – over
    /// these units; charged 0.21 as "other" before).
    pub const fn weight_milli(self) -> u64 {
        match self {
            EffortKind::ProbeCells => 65,
            EffortKind::Bump => 500,
            EffortKind::SelfClear => 77,
            EffortKind::SkewReplay => 5000,
            EffortKind::Restore => 480,
            EffortKind::Corner => CORNER_CHECK_EFFORT_MILLI,
            EffortKind::ShoveWork => SHOVE_WORK_EFFORT_MILLI,
            _ => 1000,
        }
    }
}

/// Number of [`EffortKind`]s.
pub const EFFORT_KINDS: usize = 11;

/// Weight of one corner-bump check in thousandths (run 81). A check costs ≈ 1 µs inclusive on
/// the slow hostile frames, its obstacle probe already charged as grid cells. Measured on the
/// hostile pair tunes (1000 seeds): 0.3 still left 16 ms frames, 0.7 – 3.0 kept every tune
/// frame under 14 ms; frames to settle (pair sessions, 1000 seeds) grow with the weight
/// (3.0: dense 11 → 14, arc meanders 23 → 28; 1.0: 12 / 25). Final results do not change.
const CORNER_CHECK_EFFORT_MILLI: u64 = 1000;

/// Weight of one examined pusher segment of a tuning shove attempt in thousandths (run 82).
/// Measured ≈ 4 – 5 µs per unit inclusive on the slow hostile tune frames (≈ 20 effort);
/// hostile single-track tunes, 1000 seeds, worst frame: 0 → 21.3 ms, 1.0 → 17.3, 4.0 → 10.7,
/// 8.0 → 7.6, 16.0 → 7.8 ms; oracle tune (arc rules) frames to settle p99 / max 6 / 9 → 8 / 12
/// at 8.0. Final results do not change (the cap only defers attempts to later frames).
const SHOVE_WORK_EFFORT_MILLI: u64 = 8000;

thread_local! {
    static EFFORT_BY_KIND: std::cell::Cell<[u64; EFFORT_KINDS]> =
        const { std::cell::Cell::new([0; EFFORT_KINDS]) };
}

/// Units counted so far on this thread per [`EffortKind`], unweighted (calibration data for the
/// timed tests: `TR_ROUTE_EFFORT_CSV`).
pub fn effort_by_kind() -> [u64; EFFORT_KINDS] {
    EFFORT_BY_KIND.with(|e| e.get())
}

/// Run a shove of the tuning shove stages and charge the pusher segments it examined
/// ([`EffortKind::ShoveWork`], run 82).
pub(crate) fn charged_shove<T>(f: impl FnOnce() -> T) -> T {
    let w0 = crate::shove::shove_work();
    let t = f();
    let work = crate::shove::shove_work() - w0;
    crate::prof::count("tune.shove_work_n", work as f64);
    effort_add_as(EffortKind::ShoveWork, work);
    t
}

pub(crate) fn effort_add_as(kind: EffortKind, n: u64) {
    EFFORT_MILLI.with(|e| e.set(e.get() + n * kind.weight_milli()));
    EFFORT_BY_KIND.with(|e| {
        let mut v = e.get();
        v[kind as usize] += n;
        e.set(v);
    });
}

/// Effort one shove attempt of the tuning shove stage counts per segment of the shoved head
/// (run 73: ≈ 2.1 µs per segment fitted, was 32).
pub(crate) const SHOVE_SEGMENT_EFFORT: u64 = 10;

/// Default [`TuneSession::effort_budget`]: fresh placements an update starts while its effort
/// is below this (≈ 4 700 per ms on the 2-core test container, run 73 weights).
pub const TUNE_EFFORT_BUDGET: u64 = 12_000;

/// Distance test of probe segments against a fixed polyline (`inner`): `far(a, b)` is true when
/// every segment of `inner` is at least `d - 1` from `a b`. A bounding-box test (boxes more
/// than `d` apart on either axis are farther than `d`) skips the exact test for distant
/// segments (run 31: the exact tests dominated tuning long chains with arc chords) – the
/// results are those of the exact test alone.
struct FarFrom<'a> {
    inner: &'a [Pt],
    d: f64,
    /// bbox of `inner` inflated by `d` (rounded up)
    zone: crate::geom::BBox,
}

impl<'a> FarFrom<'a> {
    fn new(inner: &'a [Pt], d: f64) -> Self {
        FarFrom {
            inner,
            d,
            zone: crate::geom::BBox::of_all(inner).inflate(d.ceil() as Coord + 1),
        }
    }
    /// The segment `a`–`b` misses the zone (so it is far) – run 63: inlined in the path scans
    /// of [`self_clear_adj`], which called [`Self::far`] for every path segment.
    #[inline(always)]
    fn outside(&self, a: Pt, b: Pt) -> bool {
        let z = &self.zone;
        (a.x < z.min.x && b.x < z.min.x)
            || (a.x > z.max.x && b.x > z.max.x)
            || (a.y < z.min.y && b.y < z.min.y)
            || (a.y > z.max.y && b.y > z.max.y)
    }
    fn far(&self, a: Pt, b: Pt) -> bool {
        if self.outside(a, b) {
            return true;
        }
        self.inner
            .windows(2)
            .all(|w| crate::geom::seg_seg_dist_ge(w[0], w[1], a, b, self.d - 1.0))
    }
    /// Every segment of the polyline `pts` far.
    fn far_all(&self, pts: &[Pt]) -> bool {
        if pts.is_empty() || !self.zone.intersects(&crate::geom::BBox::of_all(pts)) {
            return true;
        }
        pts.windows(2).all(|w| self.far(w[0], w[1]))
    }
}

/// Indices of the path segments other than `skip` that reach into `ff`'s zone (run 63: blocks
/// of [`BLOCK`] segments outside the zone skipped whole – those segments are all far).
fn near_segments<'a>(
    path: &'a [Pt],
    blocks: &'a [crate::geom::BBox],
    ff: &'a FarFrom<'a>,
    skip: usize,
) -> impl Iterator<Item = usize> + 'a {
    let n = path.len().saturating_sub(1);
    debug_assert_eq!(blocks.len(), n.div_ceil(BLOCK));
    blocks
        .iter()
        .enumerate()
        .filter(|(_, b)| ff.zone.intersects(b))
        .flat_map(move |(k, _)| k * BLOCK..(k * BLOCK + BLOCK).min(n))
        .filter(move |&i| i != skip && !ff.outside(path[i], path[i + 1]))
}

/// The new bump keeps centre distance ≥ `spacing` + amplitude from the other stretches of the path and
/// ≥ `spacing` from the bumps already placed (its own base stretch excluded).
fn self_clear(
    path: &[Pt],
    blocks: &[crate::geom::BBox],
    placed: &[Placed],
    p: &Placed,
    pts: &[Pt],
    spacing: f64,
) -> bool {
    self_clear_adj(path, blocks, placed, p, pts, spacing, None)
}

/// Relaxed neighbouring legs of [`self_clear_adj`]: centre distance, previous leg, next leg.
type Adj = (f64, bool, bool);

/// [`self_clear`]; with `adj = Some(d)` (run 53, last-resort pass) a neighbouring leg across a
/// corner whose outside the bump is on only keeps centre distance `d` (the track width: the
/// copper only meets at the vertex – that leg lies in the inside half-plane, away from the bump).
/// Run 69: the relaxation per side (`Adj`: distance, previous leg, next leg) – a square bump
/// flush with one corner relaxes only that corner's leg.
#[allow(clippy::too_many_arguments)]
fn self_clear_adj(
    path: &[Pt],
    blocks: &[crate::geom::BBox],
    placed: &[Placed],
    p: &Placed,
    pts: &[Pt],
    spacing: f64,
    adj: Option<Adj>,
) -> bool {
    let _p = crate::prof::scope("tune.self_clear");
    effort_add_as(EffortKind::SelfClear, pts.len() as u64);
    // run 60: a square bump's outline points are its four corners – without its first and last
    // point (on the path) the legs would go unchecked; they are checked from an eighth of a
    // spacing above the base (a chamfered bump's from its chamfer end)
    let square_inner: Vec<Pt>;
    let inner: &[Pt] = if p.b.c < 1.0 && p.b.a > 0.0 && pts.len() >= 4 {
        let mut q = pts.to_vec();
        q.dedup();
        let n = q.len();
        let t = (spacing / 8.0 / p.b.a).min(0.5);
        let mut v = Vec::with_capacity(n);
        v.push(crate::geom::lerp(q[0], q[1], t));
        v.extend_from_slice(&q[1..n - 1]);
        v.push(crate::geom::lerp(q[n - 1], q[n - 2], t));
        square_inner = v;
        &square_inner
    } else {
        &pts[1..pts.len() - 1]
    };
    let ff = FarFrom::new(inner, spacing);
    if let Some((d, prev, next)) = adj {
        let near = FarFrom::new(inner, d);
        let relaxed = |i: usize| {
            (prev && i + 1 == p.seg && outside_side(path, p.seg) == p.side)
                || (next && i == p.seg + 1 && outside_side(path, p.seg + 1) == p.side)
        };
        return near_segments(path, blocks, &ff, p.seg).all(|i| {
            if relaxed(i) {
                near.far(path[i], path[i + 1])
            } else {
                ff.far(path[i], path[i + 1])
            }
        }) && placed.iter().all(|q| {
            !ff.zone.intersects(&bump_bbox(path, q)) || ff.far_all(&bump_points(path, q))
        });
    }
    // other stretches of the own track: `spacing`, as between bumps (run 23: was `spacing +
    // amplitude` against every stretch, then only against stretches reaching into the bump's
    // side – both refused bumps near corners, so short legs between corners took none; the
    // centre distance `spacing` is what parallel legs of the meander keep anyway)
    let others_ok = near_segments(path, blocks, &ff, p.seg).all(|i| ff.far(path[i], path[i + 1]));
    others_ok
        && placed.iter().all(|q| {
            // same straight stretch: the gap along it bounds the distance from below
            if q.seg == p.seg {
                let gap = (p.u0 - (q.u0 + q.b.footprint())).max(q.u0 - (p.u0 + p.b.footprint()));
                if gap >= spacing + 2.0 {
                    return true;
                }
            }
            !ff.zone.intersects(&bump_bbox(path, q)) || ff.far_all(&bump_points(path, q))
        })
}

struct Ctx<'a> {
    obs: &'a dyn Obstacles,
    cp: &'a dyn ClearanceProvider,
    net: NetId,
    width: Coord,
    layer: LayerId,
    /// Obstacles on `layer` inside `region`, fetched once per placement: a probe inside the
    /// region is checked against these only (same test as `Obstacles::colliding`), a probe
    /// outside it against `obs`.
    region: crate::geom::BBox,
    /// (run 58: borrowed from `obs`; owned only when relabelled – no clone per placement)
    local: Vec<(crate::geom::BBox, std::borrow::Cow<'a, Item>)>,
    /// Uniform grid over `region` indexing `local` (run 31): cell size, cells per row / column
    /// and the item indices per cell (row-major).
    grid: LocalGrid,
    /// Boxes of the tuned path's segments in blocks of [`BLOCK`] (run 63): the self-spacing
    /// scans skip a whole block outside a bump's zone.
    blocks: Vec<crate::geom::BBox>,
    /// [`corner_frame`] of every vertex of the tuned path (run 65: the corner phase asked for
    /// each corner in every placement – 0.5 M frames, an `acos` each, per profile run).
    /// Built on the first ask (a tune that needs no corner bump never asks).
    frames: std::cell::OnceCell<Vec<Option<Frame>>>,
    /// Outline segments [`Ctx::clear`] refused, most recent last, at most [`REFUSED_KEEP`]
    /// (run 75). Whether a segment is clear depends only on the segment and this context, so
    /// a candidate containing one of them is refused without a test – the same answer. The
    /// amplitude steps of a bump keep its two base corners (same chamfer), so a base corner on
    /// foreign copper refused every lower amplitude again.
    /// (run 75: shared by every placement of one [`retried`] call – same obstacles, net,
    /// width and layer, so the same answers – chamfer steps and squared-corner rounds alike)
    refused: &'a Refused,
    /// Indices into `local` of the items that refused the most recent probes, most recent
    /// first, at most [`WITNESS_KEEP`] (run 77). [`Ctx::blocked_at`] tests every outline
    /// segment against these first: a collision with one of them is a real refusal (the item
    /// is in `local`, tested exactly as the grid scan tests it), so only the probe's answer
    /// can be reached sooner – accept / refuse is unchanged. Reset with `local`.
    witness: std::cell::RefCell<Vec<u32>>,
}

/// Size of [`Ctx::witness`].
const WITNESS_KEEP: usize = 4;

/// Refused outline segments ([`Ctx::refused`]).
type Refused = std::cell::RefCell<Vec<(Pt, Pt)>>;

/// Size of [`Ctx::refused`].
const REFUSED_KEEP: usize = 16;

impl Ctx<'_> {
    /// [`corner_frame`] of the tuned path's vertex `i` (`path`: the tuned path).
    fn frame(&self, path: &[Pt], i: usize) -> Option<Frame> {
        self.frames.get_or_init(|| path_frames(path))[i]
    }
}

/// [`corner_frame`]'s result: incoming / outgoing unit directions, outside normals, turn angle.
type Frame = ((f64, f64), (f64, f64), (f64, f64), (f64, f64), f64);

/// [`Ctx::frames`] of `path` (`None` at the ends).
fn path_frames(path: &[Pt]) -> Vec<Option<Frame>> {
    (0..path.len())
        .map(|i| {
            (i > 0 && i + 1 < path.len())
                .then(|| corner_frame(path, i))
                .flatten()
        })
        .collect()
}

/// Path segments per box in [`Ctx::blocks`].
const BLOCK: usize = 8;

/// [`Ctx::blocks`] of `path`.
fn path_blocks(path: &[Pt]) -> Vec<crate::geom::BBox> {
    let n = path.len().saturating_sub(1);
    (0..n)
        .step_by(BLOCK)
        .map(|i| crate::geom::BBox::of_all(&path[i..=(i + BLOCK).min(n)]))
        .collect()
}

/// Bucket grid of [`Ctx::local`] (an item is listed in every cell its bbox touches; a query
/// tests an item only in the first cell of the overlap, so each once).
#[derive(Default)]
struct LocalGrid {
    origin: Pt,
    cell: Coord,
    nx: i64,
    ny: i64,
    /// Cell `c`'s items are `items[start[c]..start[c + 1]]`, ascending (run 64: one offset and
    /// one entry array, counted then filled – a `Vec` per cell grew 350 k times per arc-meander
    /// row).
    start: Vec<u32>,
    items: Vec<u32>,
    /// First cell (x, y) of every item's range (run 61: the query's each-item-once test read
    /// it with four divisions per listed item).
    first: Vec<(i64, i64)>,
}

impl LocalGrid {
    fn build<T>(region: &crate::geom::BBox, items: &[(crate::geom::BBox, T)]) -> Self {
        let w = (region.max.x - region.min.x).max(1);
        let h = (region.max.y - region.min.y).max(1);
        // about two items per cell, at most 64 × 64 cells
        let n = ((items.len() as f64 / 2.0).sqrt().ceil() as i64).clamp(1, 64);
        let cell = (w.max(h) as f64 / n as f64).ceil().max(1.0) as Coord;
        let nx = (w / cell + 1).clamp(1, 65);
        let ny = (h / cell + 1).clamp(1, 65);
        let mut g = LocalGrid {
            origin: region.min,
            cell,
            nx,
            ny,
            start: vec![0; (nx * ny) as usize + 1],
            items: Vec::new(),
            first: Vec::with_capacity(items.len()),
        };
        let ranges: Vec<_> = items.iter().map(|(b, _)| g.range(b)).collect();
        for &(x0, y0, x1, y1) in &ranges {
            g.first.push((x0, y0));
            for y in y0..=y1 {
                for x in x0..=x1 {
                    g.start[(y * nx + x) as usize + 1] += 1;
                }
            }
        }
        for c in 1..g.start.len() {
            g.start[c] += g.start[c - 1];
        }
        g.items = vec![0; *g.start.last().unwrap() as usize];
        let mut fill = g.start.clone();
        for (k, &(x0, y0, x1, y1)) in ranges.iter().enumerate() {
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let c = (y * nx + x) as usize;
                    g.items[fill[c] as usize] = k as u32;
                    fill[c] += 1;
                }
            }
        }
        g
    }
    /// Items of cell (x, y), ascending.
    fn cell(&self, x: i64, y: i64) -> &[u32] {
        let c = (y * self.nx + x) as usize;
        &self.items[self.start[c] as usize..self.start[c + 1] as usize]
    }
    /// Cell range (clamped to the grid) of a bbox.
    fn range(&self, b: &crate::geom::BBox) -> (i64, i64, i64, i64) {
        let c = |v: Coord, o: Coord, n: i64| ((v - o).div_euclid(self.cell)).clamp(0, n - 1);
        (
            c(b.min.x, self.origin.x, self.nx),
            c(b.min.y, self.origin.y, self.ny),
            c(b.max.x, self.origin.x, self.nx),
            c(b.max.y, self.origin.y, self.ny),
        )
    }
}

impl<'a> Ctx<'a> {
    fn seg(&self, a: Pt, b: Pt) -> Item {
        Item {
            id: 0,
            net: self.net,
            shape: Shape::Track {
                a,
                b,
                width: self.width,
                layer: self.layer,
            },
            locked: false,
        }
    }
    /// Fetches the obstacles of `region`. Own-net tracks that branch off the tuned `path` (not
    /// lying on it, e.g. a T-junction at an end) are kept the clearance away like foreign
    /// copper (run 49 – before, every unlocked own track was transparent, and only the end
    /// margins kept a meander off a branch).
    fn with_region(mut self, region: crate::geom::BBox, paths: [&[Pt]; 2]) -> Self {
        let _p = crate::prof::scope("tune.with_region");
        let probe = self.seg(region.min, region.min);
        let near = |q: Pt, path: &[Pt]| {
            path.windows(2)
                .any(|w| crate::geom::dist_point_seg(q, w[0], w[1]) <= 2.0)
        };
        let on_path = |a: Pt, b: Pt| paths.iter().any(|p| near(a, p) && near(b, p));
        let net = self.net;
        let obs: &'a dyn Obstacles = self.obs;
        let _pi = crate::prof::scope("tune.wr_in_box");
        let items = obs.items_in_box(&region);
        drop(_pi);
        crate::prof::count("tune.wr_ids_n", items.len() as f64);
        let _pc = crate::prof::scope("tune.wr_collect");
        effort_add_as(EffortKind::Region, items.len() as u64 / 4);
        // (run 65: sized up front – the filtered `collect` regrew it, 35 k reallocations of
        // up to a few hundred entries per profile run)
        let mut local = Vec::with_capacity(items.len());
        local.extend(
            items
                .into_iter()
                .filter(|it| it.shares_layer(&probe))
                .map(|it| {
                    let it = match it.shape {
                        Shape::Track { a, b, .. }
                            if it.net == net && !it.locked && !on_path(a, b) =>
                        {
                            std::borrow::Cow::Owned(Item {
                                net: NO_NET,
                                ..it.clone()
                            })
                        }
                        _ => std::borrow::Cow::Borrowed(it),
                    };
                    (it.bbox(), it)
                }),
        );
        self.local = local;
        self.witness.get_mut().clear();
        drop(_pc);
        crate::prof::count("tune.wr_local_n", self.local.len() as f64);
        let _pb = crate::prof::scope("tune.wr_build");
        self.grid = LocalGrid::build(&region, &self.local);
        self.region = region;
        self
    }
    fn clear(&self, pts: &[Pt]) -> bool {
        match self.blocked_at(pts) {
            None => true,
            Some(i) => {
                let mut r = self.refused.borrow_mut();
                if r.len() == REFUSED_KEEP {
                    r.remove(0);
                }
                r.push((pts[i], pts[i + 1]));
                false
            }
        }
    }
    /// `pts` contains a segment [`Ctx::clear`] refused before ([`Ctx::refused`]): `clear(pts)`
    /// would be false.
    fn known_refused(&self, pts: &[Pt]) -> bool {
        let r = self.refused.borrow();
        let hit = !r.is_empty()
            && pts
                .windows(2)
                .any(|w| r.iter().any(|&(a, b)| a == w[0] && b == w[1]));
        crate::prof::count(
            if hit {
                "tune.refused_hit"
            } else {
                "tune.refused_miss"
            },
            1.0,
        );
        hit
    }
    /// Index of the first outline segment (`pts[i]`–`pts[i + 1]`) that is not clear, segments
    /// tested in order (run 75: tells the placement scan which part of a bump was refused).
    fn blocked_at(&self, pts: &[Pt]) -> Option<usize> {
        let _p = crate::prof::scope("tune.ctx_clear");
        crate::prof::count("tune.ctx_local_n", self.local.len() as f64);
        let m = self.cp.max_clearance();
        // the probe of segment `w` against item `it` (box `ib`): clear?
        let test = |probe: &Item, b: &crate::geom::BBox, ib: &crate::geom::BBox, it: &Item| {
            !ib.intersects(b)
                || if it.net == self.net && own_fixed(it) {
                    // own pads / vias / locked copper (run 23): meanders run off the
                    // pad, not over it – kept the clearance away like foreign copper
                    !crate::item::collides(
                        &Item {
                            net: NO_NET,
                            ..probe.clone()
                        },
                        it,
                        self.cp,
                    )
                } else {
                    !crate::item::collides(probe, it, self.cp)
                }
        };
        let inside = |b: &crate::geom::BBox| {
            b.min.x >= self.region.min.x
                && b.min.y >= self.region.min.y
                && b.max.x <= self.region.max.x
                && b.max.y <= self.region.max.y
        };
        // run 77: the recent blockers first (every segment inside the region)
        {
            let wit = self.witness.borrow();
            if !wit.is_empty() {
                let mut tests = 0u64;
                let hit = pts.windows(2).position(|w| {
                    let probe = self.seg(w[0], w[1]);
                    let b = probe.bbox().inflate(m);
                    inside(&b)
                        && wit.iter().any(|&k| {
                            let (ib, it) = &self.local[k as usize];
                            // (charged as one grid cell per item the box test lets through)
                            ib.intersects(&b) && {
                                tests += 1;
                                !test(&probe, &b, ib, it)
                            }
                        })
                });
                effort_add_as(EffortKind::ProbeCells, tests);
                crate::prof::count(
                    if hit.is_some() {
                        "tune.witness_hit"
                    } else {
                        "tune.witness_miss"
                    },
                    1.0,
                );
                if hit.is_some() {
                    return hit;
                }
            }
        }
        let mut blocker: Option<u32> = None;
        let r = pts.windows(2).position(|w| !{
            let probe = self.seg(w[0], w[1]);
            let b = probe.bbox().inflate(m);
            if inside(&b) {
                let g = &self.grid;
                let (x0, y0, x1, y1) = g.range(&b);
                effort_add_as(
                    EffortKind::ProbeCells,
                    ((x1 - x0 + 1) * (y1 - y0 + 1)) as u64,
                );
                (y0..=y1).all(|y| {
                    (x0..=x1).all(|x| {
                        g.cell(x, y).iter().all(|&k| {
                            let (ib, it) = &self.local[k as usize];
                            // (box test first: a disjoint item passes in every cell)
                            if !ib.intersects(&b) {
                                return true;
                            }
                            // each item once: in the first cell of its overlap with the query
                            let (ix0, iy0) = g.first[k as usize];
                            if ix0.max(x0) != x || iy0.max(y0) != y {
                                return true;
                            }
                            let ok = test(&probe, &b, ib, it);
                            if !ok {
                                blocker = Some(k);
                            }
                            ok
                        })
                    })
                })
            } else {
                effort_add_as(EffortKind::ProbeFar, 4);
                self.obs.is_clear(&probe, self.cp)
            }
        });
        if let Some(k) = blocker {
            let mut wit = self.witness.borrow_mut();
            wit.retain(|&x| x != k);
            if wit.len() == WITNESS_KEEP {
                wit.pop();
            }
            wit.insert(0, k);
        }
        r
    }
}

/// Copper of the tuned net that a meander must not run over: pads (imported locked), vias,
/// locked tracks.
fn own_fixed(it: &Item) -> bool {
    it.locked || matches!(it.shape, Shape::Via { .. })
}

/// A placed bump: stretch index, offset along the stretch, side (+1 left / −1 right), geometry.
#[derive(Clone, Copy, Debug)]
struct Placed {
    seg: usize,
    u0: f64,
    side: f64,
    b: Bump,
}

/// Smallest arc radius a bump corner is rounded with (below: chamfer).
fn min_arc_radius() -> f64 {
    2.0 * crate::model::arc_tolerance() as f64
}

/// An octilinear frame direction as an integer step: `(step, |step|)` for an axis or diagonal
/// unit vector `(dx, dy)`, else `None` (run 24: bumps on diagonal legs were off 45° by 10 pm –
/// every point rounded on its own; quantised in whole steps they are exact).
fn oct_step(dx: f64, dy: f64) -> Option<(Pt, f64)> {
    const EPS: f64 = 1e-9;
    let sg = |v: f64| if v > 0.0 { 1 } else { -1 };
    if dy.abs() < EPS {
        Some((Pt::new(sg(dx), 0), 1.0))
    } else if dx.abs() < EPS {
        Some((Pt::new(0, sg(dy)), 1.0))
    } else if (dx.abs() - dy.abs()).abs() < EPS {
        Some((Pt::new(sg(dx), sg(dy)), SQRT2))
    } else {
        None
    }
}

/// `o + d·ku + n·kv` in integer steps.
fn step_at(o: Pt, d: Pt, n: Pt, ku: i64, kv: i64) -> Pt {
    Pt::new(o.x + d.x * ku + n.x * kv, o.y + d.y * ku + n.y * kv)
}

/// Is the leg from `a` to `b` exactly octilinear (its points lie on integer steps)?
fn exact_oct(a: Pt, b: Pt) -> bool {
    let d = b - a;
    d.x == 0 || d.y == 0 || d.x.abs() == d.y.abs()
}

/// The drawn outline of a bump (start point included) and its arc corners: chamfer corners,
/// or – for an arc bump (`k` = π/2) – quarter arcs as chords between the chamfer ends.
fn bump_shape(path: &[Pt], p: &Placed) -> (Vec<Pt>, Vec<ArcCorner>) {
    let mut out = Vec::new();
    let mut arcs = Vec::new();
    bump_shape_into(path, p, &mut out, Some(&mut arcs));
    (out, arcs)
}

/// [`bump_shape`] into `out` (cleared first; run 65: the placement passes reuse one buffer –
/// 0.35 M outlines per profile run were an allocation and a free each); the arc corners go to
/// `arcs` when given.
fn bump_shape_into(path: &[Pt], p: &Placed, out: &mut Vec<Pt>, arcs: Option<&mut Vec<ArcCorner>>) {
    let _p = crate::prof::scope("tune.bump_shape");
    effort_add_as(EffortKind::Bump, 1);
    out.clear();
    let (s, e) = (path[p.seg], path[p.seg + 1]);
    let len = s.dist(e);
    let (dx, dy) = ((e.x - s.x) as f64 / len, (e.y - s.y) as f64 / len);
    let (nx, ny) = (-dy * p.side, dx * p.side);
    let at = |u: f64, v: f64| {
        Pt::new(
            (s.x as f64 + dx * (p.u0 + u) + nx * v).rnd(),
            (s.y as f64 + dy * (p.u0 + u) + ny * v).rnd(),
        )
    };
    let Bump { c, w, a, k } = p.b;
    let arc = k == HALF_PI && c >= min_arc_radius();
    if !arc && exact_oct(s, e) {
        if let (Some((sd, q)), Some((sn, _))) = (oct_step(dx, dy), oct_step(nx, ny)) {
            // whole steps: every segment exactly octilinear, the ends exactly on the leg
            let k = |x: f64| (x / q).rnd();
            let (ku0, kc, kw, ka) = (k(p.u0), k(c), k(w), k(a));
            out.extend(
                [
                    (0, 0),
                    (kc, kc),
                    (kc, ka - kc),
                    (2 * kc, ka),
                    (2 * kc + kw, ka),
                    (3 * kc + kw, ka - kc),
                    (3 * kc + kw, kc),
                    (4 * kc + kw, 0),
                ]
                .iter()
                .map(|&(u, v)| step_at(s, sd, sn, ku0 + u, v)),
            );
            out.dedup();
            return;
        }
    }
    let loc = p.b.local();
    let mut pts = [at(0.0, 0.0); 8];
    for (q, &(u, v)) in pts[1..].iter_mut().zip(&loc) {
        *q = at(u, v);
    }
    if !arc {
        out.extend_from_slice(&pts);
        return;
    }
    // corners (chamfer start index, local centre, ccw in the local frame); the local frame is
    // right-handed for side +1 (v = left normal) and mirrored for side −1
    let corners = [
        (0usize, (0.0, c), true),
        (2, (2.0 * c, a - c), false),
        (4, (2.0 * c + w, a - c), false),
        (6, (4.0 * c + w, c), true),
    ];
    let tol = crate::model::arc_tolerance();
    out.reserve(pts.len() + 32);
    let mut arcs = arcs;
    for (i, q) in pts.iter().enumerate() {
        out.push(*q);
        if let Some(&(_, (cu, cv), ccw)) = corners.iter().find(|x| x.0 == i) {
            let arc = ArcCorner {
                center: at(cu, cv),
                radius: c.rnd(),
                start: pts[i],
                end: pts[i + 1],
                ccw: ccw == (p.side > 0.0),
            };
            arc_points_cached_into(arc.center, arc.start, arc.end, arc.ccw, tol, out);
            if let Some(v) = arcs.as_deref_mut() {
                v.push(arc);
            }
        }
    }
    out.dedup();
}

/// [`tr_model::shape::arc_points`] through a per-thread cache (run 31: candidate bumps with arc
/// corners recomputed the same quarter arcs thousands of times per update). The points depend
/// on the centre only by translation (`c + round(r·(cos t, sin t))`, `r` / `t` from `a − c`,
/// `b − c`), so they are cached by the offsets – identical results.
fn arc_points_cached(c: Pt, a: Pt, b: Pt, ccw: bool, tol: Coord) -> Vec<Pt> {
    let mut v = Vec::new();
    arc_points_cached_into(c, a, b, ccw, tol, &mut v);
    v
}

/// [`arc_points_cached`] appended to `out` (run 65).
fn arc_points_cached_into(c: Pt, a: Pt, b: Pt, ccw: bool, tol: Coord, out: &mut Vec<Pt>) {
    type ArcHash = std::hash::BuildHasherDefault<crate::world::CellHasher>;
    type Key = (Coord, Coord, Coord, Coord, bool, Coord);
    thread_local! {
        // (run 66: the world's integer-key hasher – SipHash cost more than half of what the
        // cache saved once the re-rounded corners' arcs went through it)
        static CACHE: std::cell::RefCell<std::collections::HashMap<Key, Vec<Pt>, ArcHash>> =
            std::cell::RefCell::new(std::collections::HashMap::default());
    }
    let key = (a.x - c.x, a.y - c.y, b.x - c.x, b.y - c.y, ccw, tol);
    CACHE.with(|m| {
        let mut m = m.borrow_mut();
        if let Some(v) = m.get(&key) {
            out.extend(v.iter().map(|q| Pt::new(q.x + c.x, q.y + c.y)));
            return;
        }
        let o = Pt::new(0, 0);
        let v =
            tr_model::shape::arc_points(o, Pt::new(key.0, key.1), Pt::new(key.2, key.3), ccw, tol);
        out.extend(v.iter().map(|q| Pt::new(q.x + c.x, q.y + c.y)));
        if m.len() >= 4096 {
            m.clear();
        }
        m.insert(key, v);
    })
}

fn bump_points(path: &[Pt], p: &Placed) -> Vec<Pt> {
    bump_shape(path, p).0
}

/// A box holding every point [`bump_points`] returns (run 62): the bump's local rectangle
/// `[0, footprint] × [0, a]` on its base stretch, grown by a margin for the rounding of whole
/// octilinear steps and arc radii – so a bump whose box misses a [`FarFrom`] zone is far
/// without building its outline (the same answer as testing the outline).
fn bump_bbox(path: &[Pt], p: &Placed) -> crate::geom::BBox {
    let (s, e) = (path[p.seg], path[p.seg + 1]);
    let len = s.dist(e);
    let (dx, dy) = ((e.x - s.x) as f64 / len, (e.y - s.y) as f64 / len);
    let (nx, ny) = (-dy * p.side, dx * p.side);
    let (fp, a) = (p.b.footprint(), p.b.a.max(0.0));
    let at = |u: f64, v: f64| {
        Pt::new(
            (s.x as f64 + dx * (p.u0 + u) + nx * v).rnd(),
            (s.y as f64 + dy * (p.u0 + u) + ny * v).rnd(),
        )
    };
    let margin = 64 + ((fp + a) * 1e-3).ceil() as Coord;
    crate::geom::BBox::of_all(&[at(0.0, 0.0), at(fp, 0.0), at(0.0, a), at(fp, a)]).inflate(margin)
}

/// A bump across an interior corner of the path (run 24): the corner offset outwards by `h`,
/// entered and left at right angles a distance `s` before / after the corner – for legs too
/// short to hold a straight bump. Local frames at the corner `C`: leg 1 (`u` along the incoming
/// direction, `v` along its outside normal) and leg 2 (`u` along the outgoing direction):
///
/// ```text
///   leg 1: (−s,0) (−s+c,c) (−s+c,h−c) (−s+2c,h)  →  C' = C + h·(n1 + n2)/(1 + cos θ)
///   leg 2: (s−2c,h) (s−c,h−c) (s−c,c) (s,0)
/// ```
/// It adds `2h(1 + tan(θ/2)) + 4c(√2 − 2)` for a turn of `θ` (octilinear for 45° / 90° turns).
#[derive(Clone, Copy, Debug)]
struct CornerBump {
    /// Index of the corner vertex in the path.
    at: usize,
    s: f64,
    h: f64,
    c: f64,
    /// Inside the turn (run 28): the corner offset inwards by `h` (normals reversed, the top
    /// corner at `−h·tan(θ/2)`); adds `2h(1 − tan(θ/2)) + 4c(√2 − 2)` – used on 45° turns
    /// whose outside is blocked.
    inside: bool,
}

/// Turn of the path at vertex `i`: (incoming / outgoing unit directions, outside normals,
/// turn angle θ), `None` for a degenerate or straight vertex.
fn corner_frame(path: &[Pt], i: usize) -> Option<Frame> {
    let unit = |a: Pt, b: Pt| {
        let l = a.dist(b);
        (l > 0.0).then(|| ((b.x - a.x) as f64 / l, (b.y - a.y) as f64 / l))
    };
    let d1 = unit(path[i - 1], path[i])?;
    let d2 = unit(path[i], path[i + 1])?;
    let cross = d1.0 * d2.1 - d1.1 * d2.0;
    let cos = (d1.0 * d2.0 + d1.1 * d2.1).clamp(-1.0, 1.0);
    let theta = cos.acos();
    if cross.abs() < 1e-9 {
        return None;
    }
    // outside of a left turn is the right side, and vice versa
    let n = |d: (f64, f64)| {
        if cross > 0.0 {
            (d.1, -d.0)
        } else {
            (-d.1, d.0)
        }
    };
    Some((d1, d2, n(d1), n(d2), theta))
}

/// The nine outline points of a corner bump (start on leg 1, chamfer ends, offset corner, …,
/// end on leg 2; not deduplicated – zero-length bars repeat a point), `None` for a degenerate
/// corner.
fn corner_raw(path: &[Pt], cb: &CornerBump) -> Option<[Pt; 9]> {
    let (d1, d2, mut n1, mut n2, theta) = corner_frame(path, cb.at)?;
    if cb.inside {
        n1 = (-n1.0, -n1.1);
        n2 = (-n2.0, -n2.1);
    }
    let o = path[cb.at];
    let at = |d: (f64, f64), n: (f64, f64), u: f64, v: f64| {
        Pt::new(
            (o.x as f64 + d.0 * u + n.0 * v).rnd(),
            (o.y as f64 + d.1 * u + n.1 * v).rnd(),
        )
    };
    let CornerBump { s, h, c, .. } = *cb;
    if exact_oct(path[cb.at - 1], o) && exact_oct(o, path[cb.at + 1]) {
        if let Some(pts) = corner_points_oct(o, (d1, n1), (d2, n2), s, h, c) {
            return Some(pts);
        }
    }
    let t = (theta / 2.0).tan() * if cb.inside { -1.0 } else { 1.0 };
    Some([
        at(d1, n1, -s, 0.0),
        at(d1, n1, -s + c, c),
        at(d1, n1, -s + c, h - c),
        at(d1, n1, -s + 2.0 * c, h),
        at(d1, n1, h * t, h),
        at(d2, n2, s - 2.0 * c, h),
        at(d2, n2, s - c, h - c),
        at(d2, n2, s - c, c),
        at(d2, n2, s, 0.0),
    ])
}

/// The quarter arc replacing the 90° chamfer from `p` to `q` (tangent at both ends), turning
/// counter-clockwise when `ccw`; `None` when the chamfer is degenerate.
fn quarter_arc(p: Pt, q: Pt, ccw: bool) -> Option<ArcCorner> {
    let d = q - p;
    if d.x == 0 && d.y == 0 {
        return None;
    }
    // centre = midpoint + the half chord turned towards the inside of the turn
    let r = if ccw {
        Pt::new(-d.y, d.x)
    } else {
        Pt::new(d.y, -d.x)
    };
    let half = |v: Coord| (v as f64 / 2.0).rnd();
    let center = Pt::new(p.x + half(d.x + r.x), p.y + half(d.y + r.y));
    Some(ArcCorner {
        center,
        radius: p.dist(center).rnd(),
        start: p,
        end: q,
        ccw,
    })
}

/// A corner bump as drawn: its outline (arc corners as chords, start and end included), its arc
/// corners (arc meanders, run 25: the four chamfers become quarter arcs of radius `c` – the
/// offset corner itself stays a corner like the input's), and its entry / exit (first chamfer
/// and bar, last bar and chamfer) for the facing check.
struct CornerShape {
    pts: Vec<Pt>,
    arcs: Vec<ArcCorner>,
    entry: Vec<Pt>,
    exit: Vec<Pt>,
    /// `pts[inner.0..=inner.1]`: from the end of the first chamfer to the start of the last –
    /// the part that keeps a spacing from the other legs (the first / last chamfer or arc
    /// leaves the leg itself).
    inner: (usize, usize),
}

fn corner_shape(path: &[Pt], cb: &CornerBump, arcs: bool) -> CornerShape {
    let Some(raw) = corner_raw(path, cb) else {
        let o = vec![path[cb.at]];
        return CornerShape {
            pts: o.clone(),
            arcs: Vec::new(),
            entry: o.clone(),
            exit: o,
            inner: (0, 0),
        };
    };
    // the bump turns towards the outside first: towards the left normal on a right turn
    let left_n = corner_frame(path, cb.at).is_some_and(|f| {
        let (d1, d2) = (f.0, f.1);
        d1.0 * d2.1 - d1.1 * d2.0 < 0.0
    }) != cb.inside;
    let round = arcs && cb.c >= min_arc_radius();
    // chamfers: (start index in `raw`, counter-clockwise)
    let chamfers = [(0usize, left_n), (2, !left_n), (5, !left_n), (7, left_n)];
    let tol = crate::model::arc_tolerance();
    let mut out_arcs = Vec::new();
    let seq = |from: usize, to: usize, out_arcs: &mut Vec<ArcCorner>| {
        // (run 62: sized up front – the pushes regrew it 212 k times per profile run)
        let mut v = Vec::with_capacity(if round {
            16 * (to - from + 1)
        } else {
            to - from + 1
        });
        for i in from..=to {
            v.push(raw[i]);
            if i == to || !round {
                continue;
            }
            if let Some(&(_, ccw)) = chamfers.iter().find(|x| x.0 == i) {
                if let Some(a) = quarter_arc(raw[i], raw[i + 1], ccw) {
                    // (run 66: appended in place – no list per quarter arc)
                    arc_points_cached_into(a.center, a.start, a.end, a.ccw, tol, &mut v);
                    out_arcs.push(a);
                }
            }
        }
        v.dedup();
        v
    };
    let mut scratch = Vec::new();
    let entry = seq(0, 2, &mut scratch);
    let exit = seq(6, 8, &mut scratch);
    let pts = seq(0, 8, &mut out_arcs);
    let i0 = pts.iter().position(|q| *q == raw[1]).unwrap_or(0);
    let i1 = pts
        .iter()
        .rposition(|q| *q == raw[7])
        .unwrap_or(pts.len() - 1);
    CornerShape {
        pts,
        arcs: out_arcs,
        entry,
        exit,
        inner: (i0, i1.max(i0)),
    }
}

/// [`corner_raw`] in whole octilinear steps of both legs' frames; the offset corner is the
/// exact intersection of the two tops (`None` when a frame is not octilinear or the
/// intersection is not on the grid – the caller rounds then).
fn corner_points_oct(
    o: Pt,
    (d1, n1): ((f64, f64), (f64, f64)),
    (d2, n2): ((f64, f64), (f64, f64)),
    s: f64,
    h: f64,
    c: f64,
) -> Option<[Pt; 9]> {
    let (sd1, q1) = oct_step(d1.0, d1.1)?;
    let (sn1, _) = oct_step(n1.0, n1.1)?;
    let (sd2, q2) = oct_step(d2.0, d2.1)?;
    let (sn2, _) = oct_step(n2.0, n2.1)?;
    let k1 = |x: f64| (x / q1).rnd();
    let k2 = |x: f64| (x / q2).rnd();
    let (ks1, kc1, kh1) = (k1(s), k1(c), k1(h));
    let (ks2, kc2, kh2) = (k2(s), k2(c), k2(h));
    // C' = o + n1·kh1 + d1·a = o + n2·kh2 + d2·b
    let r = Pt::new(sn2.x * kh2 - sn1.x * kh1, sn2.y * kh2 - sn1.y * kh1);
    let det = sd2.x * sd1.y - sd1.x * sd2.y;
    if det == 0 {
        return None;
    }
    let num = sd2.x * r.y - sd2.y * r.x;
    if num % det != 0 {
        return None;
    }
    let a = num / det;
    let top = step_at(o, sd1, sn1, a, kh1);
    // the top must still run forwards on both sides of the offset corner
    if a < -ks1 + 2 * kc1 {
        return None;
    }
    let pts = [
        step_at(o, sd1, sn1, -ks1, 0),
        step_at(o, sd1, sn1, -ks1 + kc1, kc1),
        step_at(o, sd1, sn1, -ks1 + kc1, kh1 - kc1),
        step_at(o, sd1, sn1, -ks1 + 2 * kc1, kh1),
        top,
        step_at(o, sd2, sn2, ks2 - 2 * kc2, kh2),
        step_at(o, sd2, sn2, ks2 - kc2, kh2 - kc2),
        step_at(o, sd2, sn2, ks2 - kc2, kc2),
        step_at(o, sd2, sn2, ks2, 0),
    ];
    // the second top runs along d2 from C' to its chamfer: forwards
    let back = pts[5] - top;
    if back.x * sd2.x + back.y * sd2.y < 0 {
        return None;
    }
    Some(pts)
}

/// Length a corner bump adds (exact, after rounding; arcs counted as arcs).
fn corner_added(path: &[Pt], cb: &CornerBump, arcs: bool) -> f64 {
    let sh = corner_shape(path, cb, arcs);
    let o = path[cb.at];
    length_with_arcs(&sh.pts, &sh.arcs) - sh.pts[0].dist(o) - o.dist(*sh.pts.last().unwrap())
}

/// Turns a corner bump may take (rad): 45° and 90° turns, with slack for rounding.
const CORNER_TURN: (f64, f64) = (0.35, 1.75);

/// Largest turn an inside corner bump is tried on (rad): 45° turns (at 90° it adds nothing).
const INSIDE_TURN_MAX: f64 = 1.0;

/// Length of an arc corner minus the length of its chords (what the chord path is short of).
fn arc_excess(a: &ArcCorner) -> f64 {
    let ang = |q: Pt| ((q.y - a.center.y) as f64).atan2((q.x - a.center.x) as f64);
    let mut sweep = ang(a.end) - ang(a.start);
    if a.ccw {
        if sweep < 0.0 {
            sweep += 2.0 * std::f64::consts::PI;
        }
    } else if sweep > 0.0 {
        sweep -= 2.0 * std::f64::consts::PI;
    }
    let mut pts = vec![a.start];
    pts.extend(tr_model::shape::arc_points(
        a.center,
        a.start,
        a.end,
        a.ccw,
        crate::model::arc_tolerance(),
    ));
    pts.push(a.end);
    sweep.abs() * a.radius as f64 - path_length(&pts)
}

/// Exact length of a chord path carrying `arcs` (each arc's chords are part of the path).
pub fn length_with_arcs(path: &[Pt], arcs: &[ArcCorner]) -> f64 {
    path_length(path) + arcs.iter().map(arc_excess).sum::<f64>()
}

fn assemble(
    path: &[Pt],
    placed: &[Placed],
    corners: &[CornerBump],
    round: bool,
) -> (Vec<Pt>, Vec<ArcCorner>) {
    let mut out = vec![path[0]];
    let mut arcs = Vec::new();
    for i in 0..path.len() - 1 {
        for p in placed.iter().filter(|p| p.seg == i) {
            let (pts, a) = bump_shape(path, p);
            out.extend(pts);
            arcs.extend(a);
        }
        match corners.iter().find(|c| c.at == i + 1) {
            Some(cb) => {
                let sh = corner_shape(path, cb, round);
                out.extend(sh.pts);
                arcs.extend(sh.arcs);
            }
            None => out.push(path[i + 1]),
        }
    }
    // collinear points go; arc tangent points must survive (the export matches chords to
    // arcs) – keep the unsimplified path if simplifying would drop one
    let mut simple = out.clone();
    crate::geom::simplify(&mut simple);
    let keeps = |q: &Pt| simple.contains(q);
    if arcs.iter().all(|a| keeps(&a.start) && keeps(&a.end)) {
        out = simple;
    } else {
        out.dedup();
    }
    (out, arcs)
}

/// Insert meanders into `path` (a track of `width` on `layer`, net `net`) until its length is
/// within tolerance of `target`. `obs` should contain the original track (same net is ignored).
/// The bumps are spread over the usable length of `path` (packed from its start when spreading
/// falls short).
#[allow(clippy::too_many_arguments)]
pub fn tune_path(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    path: &[Pt],
    width: Coord,
    net: NetId,
    layer: LayerId,
    target: f64,
    s: &MeanderSettings,
) -> TuneResult {
    tune_path_in(obs, cp, path, width, net, layer, target, s, true)
}

/// [`tune_path`]; `spread = false` packs the bumps from the start of `path` (the interactive
/// tool: bumps stay put while the region grows), spreading them when packed bumps fall short
/// and spreading gets closer ([`Placement::PackedOrSpread`]).
#[allow(clippy::too_many_arguments)]
pub fn tune_path_in(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    path: &[Pt],
    width: Coord,
    net: NetId,
    layer: LayerId,
    target: f64,
    s: &MeanderSettings,
    spread: bool,
) -> TuneResult {
    let p = if spread {
        Placement::Spread
    } else {
        Placement::PackedOrSpread
    };
    tune_path_retried(obs, cp, path, width, net, layer, target, s, p)
}

/// [`tune_path_placed`], and when that falls short, once more with ¾ of the chamfer and, still
/// short, with ½ (run 63, as the pair bumps' run 62 retry: more length per bump height and a
/// shorter footprint, so the room between corners and neighbours fits more); each taken when
/// it is clearly longer. (A single track has no inner member whose chamfer could vanish.) The
/// single-track tools use this; the pair tuner has its own retry on the whole pair.
#[allow(clippy::too_many_arguments)]
pub fn tune_path_retried(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    path: &[Pt],
    width: Coord,
    net: NetId,
    layer: LayerId,
    target: f64,
    s: &MeanderSettings,
    placement: Placement,
) -> TuneResult {
    retried(
        obs, cp, path, width, net, layer, target, s, placement, false, true,
    )
}

/// [`tune_path`] for the pair's skew passes (run 63): the ½-chamfer step only after the ¾ step
/// gained – the skew passes tune short member stretches many times per frame; the ½ step after
/// a fruitless ¾ step cost +30 % of the arc-meander pair-session tune instructions for 0.2 mm
/// of the arc row's summed mismatch.
///
/// `retry_empty` (run 74): whether the ¾-chamfer step also follows a first placement that
/// placed no bump at all. The pair's whole-member skew pass passes `false`: it runs only after
/// the window stretch took no skew bump with every chamfer, and over the rest of the member
/// (the original legs) a smaller chamfer never found room – at 1000 seeds per pair-session row
/// the summed length + skew mismatch is identical without it, while it was ≈ 20 % of the
/// shoving pair tunes' settle tails on the sparse row.
#[allow(clippy::too_many_arguments)]
pub(crate) fn tune_path_skew(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    path: &[Pt],
    width: Coord,
    net: NetId,
    layer: LayerId,
    target: f64,
    s: &MeanderSettings,
    retry_empty: bool,
) -> TuneResult {
    retried(
        obs,
        cp,
        path,
        width,
        net,
        layer,
        target,
        s,
        Placement::Spread,
        true,
        retry_empty,
    )
}

#[allow(clippy::too_many_arguments)]
fn retried(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    path: &[Pt],
    width: Coord,
    net: NetId,
    layer: LayerId,
    target: f64,
    s: &MeanderSettings,
    placement: Placement,
    gated: bool,
    retry_empty: bool,
) -> TuneResult {
    let refused = Refused::default();
    let (r, bare) = placed_with(
        obs, cp, path, width, net, layer, target, s, placement, &refused, false,
    );
    let TuneStatus::Short { missing } = r.status else {
        return r;
    };
    // (gated on the first placement having placed bumps: arc zig-zags 191 → 190 reached)
    if s.chamfer < 4 || !s.chamfer_fallback {
        return r;
    }
    if r.bumps == 0 && !retry_empty {
        return r;
    }
    let mut best = r;
    let mut have = missing;
    for f in [3, 2] {
        if have <= s.tolerance {
            break;
        }
        let s3 = MeanderSettings {
            chamfer: s.chamfer * f / 4,
            ..*s
        };
        let _q = crate::prof::scope("tune.retried_chamfer");
        // (run 87) squared corners that took no bump at the full chamfer took none at the
        // smaller one either (1 267 of 1 268 retries, pair-session rows at 1000 seeds): the
        // retry tunes the path as it is
        let (t, _) = placed_with(
            obs, cp, path, width, net, layer, target, &s3, placement, &refused, bare,
        );
        drop(_q);
        let m = match t.status {
            TuneStatus::Reached => 0.0,
            TuneStatus::Short { missing: m } => m,
            TuneStatus::Long { .. } => f64::INFINITY,
        };
        if t.bumps > 0 && (m == 0.0 || m < have - s.tolerance) {
            have = m;
            best = t;
        } else if gated {
            break;
        }
    }
    best
}

/// [`tune_path`] with an explicit [`Placement`].
///
/// Arc-rounded corners of the input (runs of short chords turning 45° / 90° in total) take
/// corner bumps too (run 27): when the path falls short, the runs are squared into their
/// virtual corners (tangent-line intersection), the path tuned again, and every squared corner
/// that took no corner bump gets its original chords back.
#[allow(clippy::too_many_arguments)]
pub fn tune_path_placed(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    path: &[Pt],
    width: Coord,
    net: NetId,
    layer: LayerId,
    target: f64,
    s: &MeanderSettings,
    placement: Placement,
) -> TuneResult {
    let refused = Refused::default();
    placed_with(
        obs, cp, path, width, net, layer, target, s, placement, &refused, false,
    )
    .0
}

/// [`tune_path_placed`] with a refused-segment memo shared with other placements on the same
/// obstacles, net, width and layer ([`Ctx::refused`]). `no_square`: skip the squared-corner
/// rounds. Also returns whether the first squared round placed no bump at all.
#[allow(clippy::too_many_arguments)]
fn placed_with(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    path: &[Pt],
    width: Coord,
    net: NetId,
    layer: LayerId,
    target: f64,
    s: &MeanderSettings,
    placement: Placement,
    refused: &Refused,
    no_square: bool,
) -> (TuneResult, bool) {
    let tune = |p: &[Pt], t: f64| {
        tune_path_core(
            obs, cp, p, path, width, net, layer, t, s, placement, refused,
        )
    };
    let r = tune(path, target);
    if no_square || !matches!(r.status, TuneStatus::Short { .. }) {
        return (r, false);
    }
    let runs = arc_runs(path, s.spacing as f64);
    if runs.is_empty() {
        return (r, false);
    }
    let mut bare = false;
    let missing = |x: &TuneResult| (target - x.length).abs();
    // obstacle check of re-rounded (scaled) corners: chords of an arc, widened like imported
    // arc chords
    let chord_w = width + 2 * crate::model::arc_tolerance();
    let clear_of = |pts: &[Pt]| {
        let _p = crate::prof::scope("tune.clear_of");
        effort_add(pts.len().saturating_sub(1) as u64);
        pts.windows(2).all(|w| {
            let probe = Item {
                id: 0,
                net,
                shape: Shape::Track {
                    a: w[0],
                    b: w[1],
                    width: chord_w,
                    layer,
                },
                locked: false,
            };
            obs.is_clear(&probe, cp)
        })
    };
    let mut best = r;
    // first every run squared, aiming above the target by what squaring gains (the corners
    // that take no bump get their chords back, giving it back) – that finds the corners a
    // bump fits across; then only those squared, aiming at the target itself
    let all: Vec<usize> = (0..runs.len()).collect();
    let gain = {
        let (sq, _) = square_runs(path, &runs, &all);
        path_length(&sq) - path_length(path)
    };
    // rounds: (runs squared, aim); the second corrects the first's aim by its error (the
    // bumped corners keep what squaring gained)
    // (run 87: a third round squaring only the corners that kept being squared was dropped –
    // without it every pair-session row at 1000 seeds, the arc-rounded staircases and the
    // single-track oracles give identical results; it won 12 of its 250 rounds, never the end
    // result)
    let mut plan: Vec<(Vec<usize>, f64)> = vec![(all.clone(), target + gain)];
    let mut round = 0;
    while round < plan.len() && round < 2 {
        let (set, aim) = plan[round].clone();
        round += 1;
        let (sq, vs) = square_runs(path, &runs, &set);
        let _ps = crate::prof::scope("tune.square_round");
        let r2 = tune(&sq, aim);
        // (run 87) the squared path took no bump at all: the second round on the same squared
        // set aiming higher placed none either in all 2 157 such rounds of the four pair-session
        // rows (1000 seeds) – skipped (an empirical rule, not a proof: a higher aim changes the
        // bump count and amplitude). With bumps the higher aim does change the result.
        let r2_bare = r2.bumps == 0 && matches!(r2.status, TuneStatus::Short { .. });
        bare |= round == 1 && r2_bare;
        if matches!(r2.status, TuneStatus::Long { .. }) {
            continue;
        }
        let _pr = crate::prof::scope("tune.restore");
        let (r3, kept) = restore_runs(path, &runs, &set, &vs, r2, target, s, &clear_of);
        // a corner left square puts copper where the arc was not: its two legs at the
        // virtual corner must be clear of other copper (run 30: imported arcs with a pad
        // outside the corner), else the result is not used
        let square_clear = kept.iter().all(|k| {
            let Some(v) = set.iter().position(|x| x == k).and_then(|p| vs[p]) else {
                return true;
            };
            match r3.path.iter().position(|q| *q == v) {
                Some(at) if at > 0 && at + 1 < r3.path.len() => clear_of(&r3.path[at - 1..=at + 1]),
                _ => true,
            }
        });
        let reached = r3.status == TuneStatus::Reached;
        let better = square_clear
            && !matches!(r3.status, TuneStatus::Long { .. })
            && (missing(&r3) < missing(&best) - 1.0
                || (reached && best.status != TuneStatus::Reached));
        let err = r3.length - target;
        if better {
            best = r3;
        }
        if reached || kept.is_empty() {
            continue;
        }
        if round == 1 && !(r2_bare && err <= 0.0) {
            plan.push((all.clone(), aim - err));
        }
    }
    (best, bare)
}

/// Runs of short chords rounding a 45° / 90° corner: (first, last) vertex index – the chords
/// run from `path[first]` to `path[last]`, the legs `path[first-1] → path[first]` and
/// `path[last] → path[last+1]` are straight and longer than every chord of the run.
fn arc_runs(path: &[Pt], spacing: f64) -> Vec<(usize, usize)> {
    let n = path.len();
    let mut out = Vec::new();
    if n < 4 {
        return out;
    }
    let turn = |i: usize| {
        let (a, b, c) = (path[i - 1], path[i], path[i + 1]);
        let d1 = ((b.x - a.x) as f64, (b.y - a.y) as f64);
        let d2 = ((c.x - b.x) as f64, (c.y - b.y) as f64);
        let cr = d1.0 * d2.1 - d1.1 * d2.0;
        let dt = d1.0 * d2.0 + d1.1 * d2.1;
        cr.atan2(dt)
    };
    let mut i = 1;
    while i + 1 < n {
        let t0 = turn(i);
        if t0.abs() < 1e-6 || t0.abs() >= CORNER_TURN.0 {
            i += 1;
            continue;
        }
        // extend while the turns keep their sign and stay small
        let mut j = i;
        let mut total = t0;
        while j + 2 < n {
            let t = turn(j + 1);
            if t.abs() < 1e-6 || t.abs() >= CORNER_TURN.0 || t.signum() != t0.signum() {
                break;
            }
            total += t;
            j += 1;
        }
        let chord_max = (i..j)
            .map(|k| path[k].dist(path[k + 1]))
            .fold(0.0, f64::max);
        let leg_in = path[i - 1].dist(path[i]);
        let leg_out = path[j].dist(path[j + 1]);
        if j > i
            && (CORNER_TURN.0..=CORNER_TURN.1).contains(&total.abs())
            && chord_max <= 2.0 * spacing
            && leg_in > chord_max
            && leg_out > chord_max
        {
            out.push((i, j));
            i = j + 1;
        } else {
            i = j.max(i) + 1;
        }
    }
    out
}

/// `path` with the runs in `set` squared into their virtual corners; the corners in `set`
/// order (`None` when the legs are parallel – such a run stays).
fn square_runs(path: &[Pt], runs: &[(usize, usize)], set: &[usize]) -> (Vec<Pt>, Vec<Option<Pt>>) {
    let vs: Vec<Option<Pt>> = set
        .iter()
        .map(|&k| {
            let (i, j) = runs[k];
            let (p, u) = (
                path[i],
                (path[i].x - path[i - 1].x, path[i].y - path[i - 1].y),
            );
            let (q, v) = (
                path[j],
                (path[j + 1].x - path[j].x, path[j + 1].y - path[j].y),
            );
            let (u, v) = ((u.0 as f64, u.1 as f64), (v.0 as f64, v.1 as f64));
            let den = u.0 * v.1 - u.1 * v.0;
            if den.abs() < 1e-9 {
                return None;
            }
            let w = ((q.x - p.x) as f64, (q.y - p.y) as f64);
            let t = (w.0 * v.1 - w.1 * v.0) / den;
            Some(Pt::new(
                (p.x as f64 + t * u.0).rnd(),
                (p.y as f64 + t * u.1).rnd(),
            ))
        })
        .collect();
    let mut out = Vec::with_capacity(path.len());
    let mut k = 0;
    while k < path.len() {
        if let Some(pos) = set.iter().position(|&r| runs[r].0 == k) {
            if let Some(v) = vs[pos] {
                out.push(v);
                k = runs[set[pos]].1 + 1;
                continue;
            }
        }
        out.push(path[k]);
        k += 1;
    }
    (out, vs)
}

/// Gives every squared corner of `r` that is still a plain vertex (no corner bump, the result's
/// neighbours on the legs at or beyond the tangent points) its original chords back when the
/// chords keep a spacing from the new meander segments (a squared corner alone never stands
/// in for a meander). A corner whose chords do not fit back is re-rounded smaller
/// ([`rescale_run`]). Returns the result and the runs (indices into `runs`) still squared or
/// re-rounded.
#[allow(clippy::too_many_arguments)]
fn restore_runs(
    path: &[Pt],
    runs: &[(usize, usize)],
    set: &[usize],
    vs: &[Option<Pt>],
    mut r: TuneResult,
    target: f64,
    s: &MeanderSettings,
    clear_of: &dyn Fn(&[Pt]) -> bool,
) -> (TuneResult, Vec<usize>) {
    let spacing = s.spacing as f64;
    let mut kept = Vec::new();
    // a result segment along the original path (a leg or a piece of one)
    // (run 63: the point's squared distance with a box test first – the same boolean as the
    // degenerate segment distance `dist_seg_seg(p, p, ..) <= 2`, √ being monotone and exact at 4)
    let on_path = |p: Pt| {
        path.windows(2).any(|w| {
            p.x >= w[0].x.min(w[1].x) - 2
                && p.x <= w[0].x.max(w[1].x) + 2
                && p.y >= w[0].y.min(w[1].y) - 2
                && p.y <= w[0].y.max(w[1].y) + 2
                && crate::geom::dist2_point_seg(p, w[0], w[1]) <= 4.0
        })
    };
    for (pos, &k) in set.iter().enumerate() {
        let Some(v) = vs[pos] else {
            continue;
        };
        let (i, j) = runs[k];
        let Some(at) = (1..r.path.len().saturating_sub(1)).find(|&x| r.path[x] == v) else {
            kept.push(k);
            continue;
        };
        let (a, b) = (r.path[at - 1], r.path[at + 1]);
        // the neighbours must lie on the legs at or beyond the tangent points
        let on_leg = |n: Pt, t: Pt| {
            let d = ((t.x - v.x) as f64, (t.y - v.y) as f64);
            let e = ((n.x - v.x) as f64, (n.y - v.y) as f64);
            let lt = (d.0 * d.0 + d.1 * d.1).sqrt();
            let cr = (d.0 * e.1 - d.1 * e.0).abs() / lt.max(1.0);
            let proj = (d.0 * e.0 + d.1 * e.1) / lt.max(1.0);
            cr <= 2.0 && proj >= lt - 1.0
        };
        if !(on_leg(a, path[i]) && on_leg(b, path[j])) {
            if let Some((cand, len, arc)) = rescale_run(&r, at, &path[i..=j], spacing, clear_of) {
                r.path = cand;
                r.length = len;
                r.arcs.push(arc);
            }
            kept.push(k);
            continue;
        }
        let mut cand = r.path[..at].to_vec();
        let run = &path[i..=j];
        for &q in run {
            if cand.last() != Some(&q) {
                cand.push(q);
            }
        }
        for &q in &r.path[at + 1..] {
            if cand.last() != Some(&q) {
                cand.push(q);
            }
        }
        let len = r.length
            - (path_length(&[a, v, b])
                - path_length(&[a, path[i]])
                - path_length(run)
                - path_length(&[path[j], b]));
        // the chords lie inside the squared corner: keep a spacing from the new segments
        // (run 32: the cheap tests first – the same boolean, but `on_path` scans the whole
        // path and made this cubic on long chains with many arc chords)
        // (run 58: per result segment, the run's chords through a bounding-box filter – the
        // same boolean; this was the slowest part of tuning a member with arc meanders)
        let run_far = FarFrom::new(run, spacing);
        effort_add_as(EffortKind::Restore, r.path.len() as u64);
        let clear = r.path.windows(2).all(|w| {
            w[0] == v || w[1] == v || run_far.far(w[0], w[1]) || (on_path(w[0]) && on_path(w[1]))
        });
        if !clear {
            if let Some((cand, len, arc)) = rescale_run(&r, at, run, spacing, clear_of) {
                r.path = cand;
                r.length = len;
                r.arcs.push(arc);
            }
            kept.push(k);
            continue;
        }
        r.path = cand;
        r.length = len;
    }
    let miss = target - r.length;
    r.status = if miss.abs() <= s.tolerance {
        TuneStatus::Reached
    } else if miss > 0.0 {
        TuneStatus::Short { missing: miss }
    } else {
        TuneStatus::Long { excess: -miss }
    };
    (r, kept)
}

/// Re-rounds the squared corner `r.path[at]` whose original chords `run` (tangent point to
/// tangent point) do not fit back (run 29): the chords are scaled about the corner (a
/// homothety keeps the arc tangent to both legs) so that they end on the legs no further out
/// than the corner's neighbours, then down in steps while they come closer than a spacing to
/// the rest of the path (beyond two spacings of path length, the self-spacing rule) or to
/// other copper. The scaled arc is an arc corner of its own (run 30: centre and radius scaled
/// from the run's circle, chords regenerated at the chord tolerance – exported as an arc, not
/// as a chord polyline). Returns the path, its length (with the arc) and the arc, `None` when
/// no scale ≥ [`RESCALE_MIN`] fits.
fn rescale_run(
    r: &TuneResult,
    at: usize,
    run: &[Pt],
    spacing: f64,
    clear_of: &dyn Fn(&[Pt]) -> bool,
) -> Option<(Vec<Pt>, f64, ArcCorner)> {
    let v = r.path[at];
    let (a, b) = (r.path[at - 1], r.path[at + 1]);
    let (t0, t1) = (run[0], *run.last()?);
    let (center, radius) = crate::reround::circumcircle_of(t0, run[run.len() / 2], t1)?;
    let ccw = crate::geom::orient(a, v, b) > 0;
    // largest scale that keeps the scaled tangent point between the corner and its neighbour
    let fit = |n: Pt, t: Pt| {
        let d = ((t.x - v.x) as f64, (t.y - v.y) as f64);
        let e = ((n.x - v.x) as f64, (n.y - v.y) as f64);
        let lt = (d.0 * d.0 + d.1 * d.1).sqrt();
        if lt < 1.0 {
            return None;
        }
        let cr = (d.0 * e.1 - d.1 * e.0).abs() / lt;
        let proj = (d.0 * e.0 + d.1 * e.1) / lt;
        (cr <= 2.0 && proj > 0.0).then(|| (proj / lt).min(1.0))
    };
    let f_max = fit(a, t0)?.min(fit(b, t1)?);
    // of the neighbour `n` and the original tangent point `t` on one leg: the one nearer the
    // corner (where the copper the original path already had begins)
    let leg_end = |n: Pt, t: Pt| {
        let d2 = |p: Pt| {
            let (x, y) = ((p.x - v.x) as f64, (p.y - v.y) as f64);
            x * x + y * y
        };
        if d2(n) < d2(t) {
            n
        } else {
            t
        }
    };
    let mut f = f_max;
    let scale = |f: f64, x: f64, y: f64| {
        Pt::new(
            (v.x as f64 + f * (x - v.x as f64)).rnd(),
            (v.y as f64 + f * (y - v.y as f64)).rnd(),
        )
    };
    while f >= RESCALE_MIN {
        let arc = ArcCorner {
            center: scale(f, center.0, center.1),
            radius: (f * radius).rnd(),
            start: scale(f, t0.x as f64, t0.y as f64),
            end: scale(f, t1.x as f64, t1.y as f64),
            ccw,
        };
        // (run 66: through the per-thread arc cache – the same points)
        let mids = arc_points_cached(
            arc.center,
            arc.start,
            arc.end,
            arc.ccw,
            crate::model::arc_tolerance(),
        );
        let mut sc = Vec::with_capacity(mids.len() + 2);
        sc.push(arc.start);
        sc.extend(mids);
        sc.push(arc.end);
        // (run 66: the candidate path is built only for chords clear of other copper – the
        // same tests in the same order, `&&` never ran the spacing test otherwise)
        // run 90 (session seed 1057): the legs now run straight from the scaled tangent
        // points out to where the original arc left them (or to the neighbour, if nearer) –
        // new copper as well, checked like the squared corner's legs
        if !clear_of(&sc)
            || !clear_of(&[leg_end(a, t0), arc.start])
            || !clear_of(&[arc.end, leg_end(b, t1)])
        {
            f *= 0.8;
            continue;
        }
        // (sized up front: run 64 – the candidate regrew from the prefix 48 k times a row)
        let mut cand = Vec::with_capacity(r.path.len() + sc.len());
        cand.extend_from_slice(&r.path[..at]);
        let lo = cand.len() - 1;
        for &q in &sc {
            if cand.last() != Some(&q) {
                cand.push(q);
            }
        }
        // index of b in `cand` (the scaled chords may end on it)
        let b_at = if cand.last() == Some(&b) {
            cand.len() - 1
        } else {
            cand.len()
        };
        for &q in &r.path[at + 1..] {
            if cand.last() != Some(&q) {
                cand.push(q);
            }
        }
        if spaced_near(&cand, lo, b_at, spacing) {
            let len = r.length - path_length(&[a, v, b])
                + path_length(&cand[lo..=b_at])
                + arc_excess(&arc);
            return Some((cand, len, arc));
        }
        f *= 0.8;
    }
    None
}

/// Smallest scale of a re-rounded corner's arc ([`rescale_run`]); below it the corner stays
/// square.
const RESCALE_MIN: f64 = 0.2;

/// Segments `lo..hi` of `path` (segment `k` = `path[k] → path[k+1]`) keep `spacing − 1` from
/// every segment further than two spacings of path length away (the self-spacing rule of the
/// meanders).
fn spaced_near(path: &[Pt], lo: usize, hi: usize, spacing: f64) -> bool {
    let n = path.len().saturating_sub(1);
    if lo >= hi.min(n) {
        return true;
    }
    // (run 58) segments outside the checked stretch's box grown by a spacing are farther than
    // a spacing from all of it: skipped before the exact test – the same boolean. (Run 66: the
    // near segments listed once, ascending, and each checked segment's first / last partner
    // beyond two spacings of path length found by summing the lengths outwards only that far
    // – the same sums in the same order as the full scans before, which walked every segment
    // for every checked one.)
    let zone =
        crate::geom::BBox::of_all(&path[lo..=hi.min(n)]).inflate(spacing.ceil() as Coord + 1);
    let mut near: Vec<usize> = Vec::with_capacity(n);
    for (j, w) in path.windows(2).enumerate() {
        let (p, q) = (w[0], w[1]);
        if !((p.x < zone.min.x && q.x < zone.min.x)
            || (p.x > zone.max.x && q.x > zone.max.x)
            || (p.y < zone.min.y && q.y < zone.min.y)
            || (p.y > zone.max.y && q.y > zone.max.y))
        {
            near.push(j);
        }
    }
    effort_add(n as u64 / 8);
    let seg_len = |k: usize| path[k].dist(path[k + 1]);
    let far = |i: usize, j: usize| {
        crate::geom::seg_seg_dist_ge(path[i], path[i + 1], path[j], path[j + 1], spacing - 1.0)
    };
    for i in lo..hi.min(n) {
        // forwards: the first partner checked is the first `j` with the lengths of
        // `i+1 .. j` summing to two spacings
        let mut between = 0.0;
        let mut j = i + 1;
        while j < n && between < 2.0 * spacing {
            between += seg_len(j);
            j += 1;
        }
        let from = near.partition_point(|&k| k < j);
        if near[from..].iter().any(|&k| !far(i, k)) {
            return false;
        }
        // backwards: the last partner checked likewise
        let mut between = 0.0;
        let mut j = i; // partners are `0 .. j`
        while j > 0 && between < 2.0 * spacing {
            j -= 1;
            between += seg_len(j);
        }
        let to = near.partition_point(|&k| k < j);
        if near[..to].iter().rev().any(|&k| !far(i, k)) {
            return false;
        }
    }
    true
}

/// `own`: the path as the obstacles hold it (`path` itself, or before its arc runs were
/// squared) – own tracks on `own` or `path` are the tuned track, other own tracks branches.
#[allow(clippy::too_many_arguments)]
fn tune_path_core(
    obs: &dyn Obstacles,
    cp: &dyn ClearanceProvider,
    path: &[Pt],
    own: &[Pt],
    width: Coord,
    net: NetId,
    layer: LayerId,
    target: f64,
    s: &MeanderSettings,
    placement: Placement,
    refused: &Refused,
) -> TuneResult {
    let _p = crate::prof::scope("tune.core");
    let spread = placement == Placement::Spread;
    let base_len = path_length(path);
    let need = target - base_len;
    if need < -s.tolerance {
        return TuneResult {
            path: path.to_vec(),
            length: base_len,
            status: TuneStatus::Long { excess: -need },
            bumps: 0,
            arcs: Vec::new(),
        };
    }
    let k_corner = if s.arcs { HALF_PI } else { SQRT2 };
    let ctx = Ctx {
        obs,
        cp,
        net,
        width: if s.arcs {
            width + 2 * crate::model::arc_tolerance()
        } else {
            width
        },
        layer,
        region: crate::geom::BBox::of_points(path[0], path[0]),
        local: Vec::new(),
        grid: LocalGrid::default(),
        blocks: path_blocks(path),
        frames: Default::default(),
        refused,
        witness: Default::default(),
    };
    let spacing = s.spacing as f64;
    let c_set = (s.chamfer as f64).min(spacing / 2.0);
    let amp_max = (s.max_amplitude as f64).max(s.min_amplitude as f64);
    // every bump (grown last bump: ≤ 1.5 × max amplitude) stays inside this region
    let ctx = ctx.with_region(
        crate::geom::BBox::of_all(path)
            .inflate((2.0 * amp_max + spacing) as Coord + width + 2 * cp.max_clearance()),
        [path, own],
    );
    let amp_min = s.min_amplitude as f64;
    // uniform amplitude from the minimal bump count
    let full = Bump {
        c: c_set,
        w: spacing - 2.0 * c_set,
        a: amp_max,
        k: k_corner,
    }
    .added();
    let k = (need / full).ceil().max(1.0);
    let a_uniform =
        std::cell::Cell::new(amp_for(need / k, c_set, k_corner).clamp(amp_min, amp_max));

    let need0 = need;
    let cs = CornerSettings {
        spacing,
        c: c_set,
        amp_min,
        amp_max,
        corner_margin: CORNER_MARGIN * spacing,
        tolerance: s.tolerance,
        arcs: s.arcs,
    };
    let place = |extra: f64, look: bool, half: bool| {
        // (run 65: one outline buffer for every candidate bump of the placement)
        let mut buf: Vec<Pt> = Vec::with_capacity(64);
        let adj: Option<Adj> = half.then_some((width as f64 / 2.0, true, true));
        let mut need = need0;
        let mut placed: Vec<Placed> = Vec::new();
        let mut side_flip = if s.left_first { 1.0 } else { -1.0 };
        'outer: for seg in 0..path.len() - 1 {
            let l = path[seg].dist(path[seg + 1]);
            // run 51: a leg that takes no bump with the full chamfer retries with half of it
            // (footprint 2c + spacing: short legs between corners / ends and foreign copper) –
            // only in the last-resort pass (`half`), after everything else fell short
            let before = placed.len();
            // run 60: then square corners (footprint one spacing – a leg of 1.5 spacings, e.g. a
            // short pair between its pads, takes one bump); not with arc corners
            let factors: &[f64] = match (half, s.arcs) {
                (true, false) => &[1.0, 0.5, 0.0],
                (true, true) => &[1.0, 0.5],
                _ => &[1.0],
            };
            for &cf in factors {
                if cf < 1.0 && (placed.len() > before || need <= s.tolerance) {
                    break;
                }
                let c_set = c_set * cf;
                // square corners keep the full own-track spacing and the corner margins (the
                // run 53 relaxation lets a square corner come within a few µm of the next leg) –
                // except flush with a corner they are on the outside of (run 69: the bump's
                // first / last leg continues the neighbouring leg through the vertex; a short
                // L-shaped pair's long leg holds one square bump that way)
                let square = cf == 0.0;
                let footprint_max = 2.0 * c_set + spacing;
                // keep away from the stretch's ends (a spacing: pads, vias, the rest of the chain)
                // and from its corners (half a spacing, run 23 – the own-track rule keeps the bump
                // a spacing from the neighbouring legs)
                let corner_margin = CORNER_MARGIN * spacing;
                let mut m0 = if seg == 0 { spacing } else { corner_margin };
                let mut m1 = if seg + 2 == path.len() {
                    spacing
                } else {
                    corner_margin
                };
                // an end leg too short for one bump with a full spacing at the path's end: a
                // quarter spacing there (run 49, as the corner bumps' short end legs)
                if m0 + footprint_max > l - m1 {
                    if seg == 0 {
                        m0 = END_MARGIN * spacing;
                    }
                    if seg + 2 == path.len() {
                        m1 = END_MARGIN * spacing;
                    }
                }
                // run 53: in the last-resort pass a bump on the outside of a corner needs no
                // margin there (the neighbouring leg lies on the inside half-plane; the bump
                // starts at the vertex) – per side: `m0` / `m1` become the smaller margin, a
                // side is only taken where its own margins hold
                let (m0b, m1b) = (m0, m1);
                let (out0, out1) = if half {
                    (
                        if seg > 0 {
                            outside_side(path, seg)
                        } else {
                            0.0
                        },
                        if seg + 2 < path.len() {
                            outside_side(path, seg + 1)
                        } else {
                            0.0
                        },
                    )
                } else {
                    (0.0, 0.0)
                };
                if out0 != 0.0 {
                    m0 = 0.0;
                }
                if out1 != 0.0 {
                    m1 = 0.0;
                }
                let side_ok = |side: f64, u: f64, m1: f64| {
                    let s0 = if out0 != 0.0 && out0 != side { m0b } else { m0 };
                    let s1 = if out1 != 0.0 && out1 != side { m1b } else { m1 };
                    let ok = u >= s0 - 1.0 && u + footprint_max <= l - s1 + 1.0;
                    // square: a relaxed corner only flush (else its full margin)
                    let full1 = if out1 != 0.0 { m1b } else { s1 };
                    ok && (!square
                        || ((u <= 1.0 || u >= m0b - 1.0)
                            && (u + footprint_max >= l - 1.0
                                || u + footprint_max <= l - full1 + 1.0)))
                };
                // the relaxation a candidate at `u` on `side` gets
                let adj_at = |side: f64, u: f64| -> Option<Adj> {
                    if !square {
                        return adj;
                    }
                    let f0 = out0 != 0.0 && out0 == side && u <= 1.0;
                    let f1 = out1 != 0.0 && out1 == side && u + footprint_max >= l - 1.0;
                    (f0 || f1).then_some((spacing / 16.0, f0, f1))
                };
                let mut u = m0;
                // run 51: when the half-spacing grid overshoots the room after a failed entry, the
                // room's end is tried once, then (end legs) the end-margin room's end – the grid
                // can stop up to half a spacing short of the room (as the corner bumps, run 50)
                let mut floor = m0;
                let mut last_tried = f64::NEG_INFINITY;
                let end_leg = seg + 2 == path.len();
                let mut start_tried = false;
                loop {
                    if need <= s.tolerance {
                        break;
                    }
                    if u + footprint_max > l - m1 {
                        let mut next = None;
                        for (m, relaxed) in [(m1, false), (END_MARGIN * spacing, true)] {
                            if relaxed && (!end_leg || m >= m1) {
                                continue;
                            }
                            let e = l - m - footprint_max;
                            if e > last_tried + 1.0 && e >= floor {
                                next = Some((e, m));
                                break;
                            }
                        }
                        // the first leg's start: the end-margin entry once, when nothing was placed
                        // on the leg (the grid starts a full spacing in)
                        if next.is_none()
                            && seg == 0
                            && !start_tried
                            && floor == m0
                            && END_MARGIN * spacing < m0
                            && END_MARGIN * spacing + footprint_max <= l - m1
                        {
                            start_tried = true;
                            next = Some((END_MARGIN * spacing, m1));
                        }
                        match next {
                            Some((e, m)) => {
                                u = e;
                                m1 = m;
                            }
                            None => break,
                        }
                    }
                    let (a_fin, _) = finish(need, c_set, k_corner);
                    if a_fin < amp_min && !placed.is_empty() {
                        break 'outer; // residual: grow the last bump below
                    }
                    let a0 = if a_fin < amp_min {
                        a_fin
                    } else {
                        a_fin.min(a_uniform.get())
                    };
                    let mut a = a0;
                    let sides: [f64; 2] = match s.style {
                        MeanderStyle::Accordion => [side_flip, -side_flip],
                        MeanderStyle::Trombone => [side_flip, side_flip],
                    };
                    let mut done = None;
                    'try_amp: loop {
                        let c = c_set.min(a / 2.0);
                        let b = Bump {
                            c,
                            w: spacing - 2.0 * c,
                            a,
                            k: k_corner,
                        };
                        for side in sides {
                            if !side_ok(side, u, m1) {
                                continue;
                            }
                            let p = Placed {
                                seg,
                                u0: u,
                                side,
                                b,
                            };
                            bump_shape_into(path, &p, &mut buf, None);
                            let pts = &buf;
                            if !ctx.known_refused(pts)
                                && self_clear_adj(
                                    path,
                                    &ctx.blocks,
                                    &placed,
                                    &p,
                                    pts,
                                    spacing,
                                    adj_at(side, u),
                                )
                                && ctx.clear(pts)
                            {
                                done = Some(p);
                                break 'try_amp;
                            }
                        }
                        if a <= amp_min {
                            break;
                        }
                        a = (a * 0.75).max(amp_min);
                    }
                    // packed: a bump lower than wanted here, but the wanted one fits within two
                    // spacings further on – take that one (run 22: the low bump could not take the
                    // residual, the stroke jumped to the whole chain's single full bump)
                    if look && done.is_some_and(|p| p.b.a < a0 - 1.0) {
                        let c = c_set.min(a0 / 2.0);
                        let b = Bump {
                            c,
                            w: spacing - 2.0 * c,
                            a: a0,
                            k: k_corner,
                        };
                        let mut v = u + spacing / 2.0;
                        'ahead: while v <= u + 2.0 * spacing && v + footprint_max <= l - m1 {
                            for side in sides {
                                if !side_ok(side, v, m1) {
                                    continue;
                                }
                                let p = Placed {
                                    seg,
                                    u0: v,
                                    side,
                                    b,
                                };
                                bump_shape_into(path, &p, &mut buf, None);
                                let pts = &buf;
                                if !ctx.known_refused(pts)
                                    && self_clear_adj(
                                        path,
                                        &ctx.blocks,
                                        &placed,
                                        &p,
                                        pts,
                                        spacing,
                                        adj_at(side, v),
                                    )
                                    && ctx.clear(pts)
                                {
                                    done = Some(p);
                                    u = v;
                                    break 'ahead;
                                }
                            }
                            v += spacing / 2.0;
                        }
                    }
                    match done {
                        Some(p) => {
                            need -= p.b.added();
                            placed.push(p);
                            if s.style == MeanderStyle::Trombone {
                                side_flip = -side_flip;
                            }
                            u += p.b.footprint() + spacing + extra;
                            floor = u;
                        }
                        None => {
                            last_tried = u;
                            u += spacing / 2.0;
                        }
                    }
                }
            }
        }
        // residual smaller than a minimum bump: grow the last bump instead; when that one is
        // blocked, the nearest earlier bump that can grow (run 22: a low bump squeezed in at
        // the end of a longer region could not grow, the shorter region reached – the stroke
        // jumped)
        if need > s.tolerance {
            for i in (0..placed.len()).rev() {
                let cur = placed[i];
                let (a, c) = finish(cur.b.added() + need, c_set, k_corner);
                if a > amp_max * 1.5 {
                    continue;
                }
                let p = Placed {
                    b: Bump {
                        c,
                        w: spacing - 2.0 * c,
                        a,
                        k: k_corner,
                    },
                    ..cur
                };
                bump_shape_into(path, &p, &mut buf, None);
                let pts = &buf;
                let others: Vec<Placed> = placed
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| *k != i)
                    .map(|(_, q)| *q)
                    .collect();
                if !ctx.known_refused(pts)
                    && self_clear(path, &ctx.blocks, &others, &p, pts, spacing)
                    && ctx.clear(pts)
                {
                    need -= p.b.added() - cur.b.added();
                    placed[i] = p;
                    break;
                }
            }
        }
        // still short by less than a minimum bump and no bump could grow (run 25): split –
        // lower a placed bump and add a second one for the rest, both at least the minimum
        // (equal when possible); the new bump takes the first free slot of the path
        if need > s.tolerance && !placed.is_empty() {
            let (a_lo, c_lo) = (amp_min, c_set.min(amp_min / 2.0));
            let e_min = Bump {
                c: c_lo,
                w: spacing - 2.0 * c_lo,
                a: a_lo,
                k: k_corner,
            }
            .added();
            let (a_res, _) = finish(need, c_set, k_corner);
            if a_res < amp_min {
                'split: for i in (0..placed.len()).rev() {
                    let cur = placed[i];
                    let total = cur.b.added() + need;
                    if total < 2.0 * e_min {
                        continue;
                    }
                    let mk = |e: f64| {
                        let (a, c) = finish(e, c_set, k_corner);
                        Bump {
                            c,
                            w: spacing - 2.0 * c,
                            a,
                            k: k_corner,
                        }
                    };
                    let half = (total / 2.0).max(e_min);
                    for (e_old, e_new) in [(half, total - half), (total - e_min, e_min)] {
                        if e_old < e_min - 1.0 || e_new < e_min - 1.0 {
                            continue;
                        }
                        let low = Placed {
                            b: mk(e_old),
                            ..cur
                        };
                        let mut others: Vec<Placed> = placed
                            .iter()
                            .enumerate()
                            .filter(|(k, _)| *k != i)
                            .map(|(_, q)| *q)
                            .collect();
                        bump_shape_into(path, &low, &mut buf, None);
                        let pts = &buf;
                        if !(!ctx.known_refused(pts)
                            && self_clear(path, &ctx.blocks, &others, &low, pts, spacing)
                            && ctx.clear(pts))
                        {
                            continue;
                        }
                        others.push(low);
                        let nb = mk(e_new);
                        let sides: [f64; 2] = match s.style {
                            MeanderStyle::Accordion => [-cur.side, cur.side],
                            MeanderStyle::Trombone => [side_flip, side_flip],
                        };
                        for seg in 0..path.len() - 1 {
                            let l = path[seg].dist(path[seg + 1]);
                            let m0 = if seg == 0 {
                                spacing
                            } else {
                                CORNER_MARGIN * spacing
                            };
                            let m1 = if seg + 2 == path.len() {
                                spacing
                            } else {
                                CORNER_MARGIN * spacing
                            };
                            let mut u = m0;
                            while u + nb.footprint() <= l - m1 {
                                for side in sides {
                                    let p = Placed {
                                        seg,
                                        u0: u,
                                        side,
                                        b: nb,
                                    };
                                    bump_shape_into(path, &p, &mut buf, None);
                                    let pts = &buf;
                                    if self_clear(path, &ctx.blocks, &others, &p, pts, spacing)
                                        && ctx.clear(pts)
                                    {
                                        need -= low.b.added() + p.b.added() - cur.b.added();
                                        others.push(p);
                                        others.sort_by(|x, y| {
                                            (x.seg, x.u0).partial_cmp(&(y.seg, y.u0)).unwrap()
                                        });
                                        placed = others;
                                        break 'split;
                                    }
                                }
                                u += spacing / 2.0;
                            }
                        }
                    }
                }
            }
        }
        // still short (legs too short for straight bumps, or all of them full): bumps across
        // the corners, outside the turn (run 24)
        let mut corners: Vec<CornerBump> = Vec::new();
        let _pc = crate::prof::scope("tune.corners");
        crate::prof::count("tune.path_n", path.len() as f64);
        if need > s.tolerance {
            need = place_corners(path, &placed, &mut corners, need, &cs, &ctx);
        }
        if need > s.tolerance && corners.is_empty() && !placed.is_empty() {
            if let Some((p2, c2, n2)) = split_into_corner(path, &placed, need, &cs, &ctx, k_corner)
            {
                (placed, corners, need) = (p2, c2, n2);
            }
        }
        (placed, corners, need)
    };
    // spread the bumps over the usable length; fall back to packing them when that falls short
    let fp = 2.0 * c_set + spacing;
    let usable: f64 = path
        .windows(2)
        .map(|w| (w[0].dist(w[1]) - 2.0 * spacing).max(0.0))
        .sum();
    let spread_extra = ((usable - k * (fp + spacing)) / k).max(0.0);
    let extra = if spread { spread_extra } else { 0.0 };
    let look = !spread;
    let _pp = crate::prof::scope("tune.place_all");
    let (mut placed, mut corners, mut need) = place(extra, look, false);
    // the legs with a straight bump in the packed pass (extra 0) – the last-resort pass below
    // can only differ on the others
    let mut packed_segs: Vec<usize> = Vec::new();
    if extra == 0.0 {
        packed_segs = placed.iter().map(|q| q.seg).collect();
    }
    if need > s.tolerance && extra > 0.0 {
        (placed, corners, need) = place(0.0, look, false);
        packed_segs = placed.iter().map(|q| q.seg).collect();
    } else if need > s.tolerance && placement == Placement::PackedOrSpread && spread_extra > 0.0 {
        // packed falls short (bumps blocked behind each other): spreading may still fit
        let (p2, c2, n2) = place(spread_extra, false, false);
        if n2 < need - s.tolerance {
            (placed, corners, need) = (p2, c2, n2);
        }
    }
    // last resort (run 51): legs that took nothing retry with half the chamfer. Run 52: only
    // when such a leg has room for a half-chamfer bump (footprint c + spacing between its
    // smallest margins) – otherwise the pass repeats the packed pass exactly
    let half_room = |seg: usize| {
        let l = path[seg].dist(path[seg + 1]);
        let m0 = if seg == 0 {
            END_MARGIN * spacing
        } else {
            CORNER_MARGIN * spacing
        };
        let m1 = if seg + 2 == path.len() {
            END_MARGIN * spacing
        } else {
            CORNER_MARGIN * spacing
        };
        // run 53: a side on the outside of a corner needs no margin there
        let (o0, o1) = (
            if seg > 0 {
                outside_side(path, seg)
            } else {
                0.0
            },
            if seg + 2 < path.len() {
                outside_side(path, seg + 1)
            } else {
                0.0
            },
        );
        // run 60: room for a square bump; run 69: flush with an outside corner too
        [1.0, -1.0].iter().any(|&side| {
            let a = if o0 == side { 0.0 } else { m0 };
            let b = if o1 == side { 0.0 } else { m1 };
            l - a - b >= c_set + spacing || (!s.arcs && l - a - b >= spacing)
        })
    };
    let half_worth = (0..path.len() - 1).any(|seg| !packed_segs.contains(&seg) && half_room(seg));
    crate::prof::count("tune.half_skipped", (!half_worth) as u8 as f64);
    if need > s.tolerance && half_worth {
        let (p2, c2, n2) = place(0.0, look, true);
        if n2 < need - s.tolerance {
            (placed, corners, need) = (p2, c2, n2);
        }
    }
    // too many bumps for the room: sharing the length among them made each lower than it had to be, so the path took
    // less than it can – full bumps, the last one for the rest
    if need > s.tolerance && a_uniform.get() < amp_max && !placed.is_empty() {
        a_uniform.set(amp_max);
        let (p2, c2, n2) = place(0.0, look, false);
        if n2 < need - s.tolerance {
            (placed, corners, need) = (p2, c2, n2);
        }
    }
    let _ = need;
    let _pa = crate::prof::scope("tune.assemble");
    let (out, arcs) = assemble(path, &placed, &corners, s.arcs);
    let length = length_with_arcs(&out, &arcs);
    let miss = target - length;
    let status = if miss.abs() <= s.tolerance {
        TuneStatus::Reached
    } else if miss > 0.0 {
        TuneStatus::Short { missing: miss }
    } else {
        TuneStatus::Long { excess: -miss }
    };
    TuneResult {
        path: out,
        length,
        status,
        bumps: placed.len() + corners.len(),
        arcs,
    }
}

/// Parameters of the corner-bump phase ([`place_corners`]).
struct CornerSettings {
    spacing: f64,
    c: f64,
    amp_min: f64,
    amp_max: f64,
    corner_margin: f64,
    tolerance: f64,
    /// Arc meanders: the corner bumps' chamfers are quarter arcs.
    arcs: bool,
}

/// Corner bumps for the remaining `need`, corners in path order; returns what is still missing.
/// Each corner tries the bump for the whole residual (capped at the maximum amplitude, then
/// lower ones down to the minimum), entered `s` = one, 1.5 and 2 spacings before the corner;
/// a residual below the smallest corner bump grows the last corner bump (≤ 1.5 × maximum).
fn place_corners(
    path: &[Pt],
    placed: &[Placed],
    corners: &mut Vec<CornerBump>,
    mut need: f64,
    cs: &CornerSettings,
    ctx: &Ctx,
) -> f64 {
    let k = if cs.arcs { HALF_PI } else { SQRT2 };
    let c_set = cs.c;
    // chamfer of a bump of height `h` (halved for low bumps, as `finish`)
    let c_of = |h: f64| c_set.min(h / 2.0);
    let h_floor = corner_floor(cs);
    // outlines of the straight bumps (fixed during the corner phase; run 31: were rebuilt for
    // every corner candidate)
    let placed_pts: Vec<Vec<Pt>> = placed.iter().map(|q| bump_points(path, q)).collect();
    // run 85: their bboxes, and the placed-bump segment that refused the last candidate (tested
    // first: ≈ 90 % of the candidates on hostile pair tunes are refused by a straight bump, the
    // neighbouring candidates mostly by the same segment). A pure reordering of the same tests.
    let placed_box: Vec<crate::geom::BBox> = placed_pts
        .iter()
        .map(|q| crate::geom::BBox::of_all(q))
        .collect();
    let witness = std::cell::Cell::new(None::<(usize, usize)>);
    // height adding `e` at a turn with tan(θ/2) = t
    let h_for = |e: f64, t: f64| {
        let h = (e - 4.0 * c_set * (k - 2.0)) / (2.0 * (1.0 + t));
        if h >= 2.0 * c_set {
            h
        } else {
            e / (2.0 * (t + k - 1.0))
        }
    };
    let ok = |cb: &CornerBump, corners: &[CornerBump]| {
        let _p = crate::prof::scope("tune.corner_ok");
        effort_add_as(EffortKind::Corner, 1);
        // run 85: without arc corners the shape's inner outline is the raw outline's points
        // 1 – 7 (deduplicated) – test the remembered refusing segment on it before the shape is
        // built (the same test as below)
        if let (Some((q, j)), false) = (witness.get(), cs.arcs && cb.c >= min_arc_radius()) {
            if let Some(raw) = corner_raw(path, cb) {
                let mut inner = [raw[1]; 7];
                let mut n = 1;
                for &p in &raw[2..=7] {
                    if p != inner[n - 1] {
                        inner[n] = p;
                        n += 1;
                    }
                }
                let w = &placed_pts[q];
                if n >= 2 && !FarFrom::new(&inner[..n], cs.spacing).far(w[j], w[j + 1]) {
                    crate::prof::count("tune.corner_witness_raw", 1.0);
                    return false;
                }
            }
        }
        let sh = {
            let _q = crate::prof::scope("tune.corner_shape");
            corner_shape(path, cb, cs.arcs)
        };
        let pts = &sh.pts;
        if pts.len() < 3 || ctx.known_refused(pts) {
            return false;
        }
        let ff = FarFrom::new(&pts[sh.inner.0..=sh.inner.1], cs.spacing);
        let far = |a: Pt, b: Pt| ff.far(a, b);
        // the straight bumps first (run 85, see `witness`)
        if let Some((q, j)) = witness.get() {
            let w = &placed_pts[q];
            if !ff.far(w[j], w[j + 1]) {
                crate::prof::count("tune.corner_witness", 1.0);
                return false;
            }
        }
        for (q, (w, bb)) in placed_pts.iter().zip(&placed_box).enumerate() {
            if w.len() < 2 || !ff.zone.intersects(bb) {
                continue;
            }
            if let Some(j) = w.windows(2).position(|s| !ff.far(s[0], s[1])) {
                witness.set(Some((q, j)));
                return false;
            }
        }
        // entry and exit (chamfer + bar each) face each other across the corner: a spacing
        // apart, as the legs of a straight bump
        let facing_ok = sh.entry.len() < 2
            || sh.exit.len() < 2
            || FarFrom::new(&sh.entry, cs.spacing).far_all(&sh.exit);
        // inside the turn the top runs between the two legs' remaining parts: keep it a
        // spacing from them (outside, the construction guarantees that)
        let inside_ok = !cb.inside
            || corner_raw(path, cb).is_some_and(|r| {
                [(path[cb.at - 1], r[0]), (r[8], path[cb.at + 1])]
                    .iter()
                    .all(|&(a, b)| {
                        r[3..=5].windows(2).all(|w| {
                            crate::geom::seg_seg_dist_ge(w[0], w[1], a, b, cs.spacing - 1.0)
                        })
                    })
            });
        let _q = crate::prof::scope("tune.corner_legs");
        let legs_ok = facing_ok
            && inside_ok
            // (run 75: the path blocks outside the bump's zone skipped whole, as the straight
            // bumps' scan – the same segments tested exactly)
            && near_segments(path, &ctx.blocks, &ff, cb.at)
                .filter(|&i| i + 1 != cb.at)
                .all(|i| far(path[i], path[i + 1]));
        legs_ok
            && corners
                .iter()
                .all(|q| ff.far_all(&corner_shape(path, q, cs.arcs).pts))
            && ctx.clear(pts)
    };
    // inside the turn (run 28): only full-chamfer bumps add length there (a low bump at 45°
    // adds nothing with chamfers); heights from the residual's down to the floor, entry from
    // where the top still runs forwards (`2c + h·t`) in eighths of a spacing
    let inside_corner = |i: usize,
                         need: f64,
                         (r1, r2): (f64, f64),
                         t: f64,
                         ok: &dyn Fn(&CornerBump) -> bool|
     -> Option<CornerBump> {
        let lo = cs.amp_min.max(h_floor).max(2.0 * c_set);
        let mut h = h_for(need, -t).min(cs.amp_max);
        if !h.is_finite() || h < lo {
            return None;
        }
        // run 90: entries whose legs at the lowest height are refused by a straight bump
        // (every height here has the full chamfer, so their legs contain those) – by entry
        let mut legs_memo: Vec<(u64, bool)> = Vec::new();
        let prunable = !(cs.arcs && c_set >= min_arc_radius());
        let mut legs_out = |sv: f64| {
            if !prunable {
                return false;
            }
            if let Some(&(_, b)) = legs_memo.iter().find(|x| x.0 == sv.to_bits()) {
                return b;
            }
            let b = legs_blocked(
                ctx.frame(path, i),
                path[i],
                true,
                sv,
                lo,
                c_set,
                &placed_pts,
                &placed_box,
                cs.spacing,
            );
            legs_memo.push((sv.to_bits(), b));
            b
        };
        loop {
            let c = c_of(h);
            debug_assert!(c == c_set);
            let s_lo = (2.0 * c + h * t + cs.spacing / 8.0).max(cs.spacing / 2.0);
            let s_hi = r1.min(r2).min(s_lo + 2.0 * cs.spacing);
            let mut sv = s_lo;
            while sv <= s_hi {
                let cb = CornerBump {
                    at: i,
                    s: sv,
                    h,
                    c,
                    inside: true,
                };
                crate::prof::count("tune.corner_inside_n", 1.0);
                if legs_out(sv) {
                    crate::prof::count("tune.corner_legs_pruned_in", 1.0);
                } else if corner_added(path, &cb, cs.arcs) > cs.tolerance && ok(&cb) {
                    return Some(cb);
                }
                sv += cs.spacing / 8.0;
            }
            if h <= lo {
                return None;
            }
            h = (h * 0.75).max(lo);
        }
    };
    for i in 1..path.len().saturating_sub(1) {
        if need <= cs.tolerance {
            break;
        }
        let Some((_, _, _, _, theta)) = ctx.frame(path, i) else {
            continue;
        };
        if theta < CORNER_TURN.0 || theta > CORNER_TURN.1 {
            continue;
        }
        let t = (theta / 2.0).tan();
        let h_need = h_for(need, t);
        // residual below the smallest corner bump here: a flatter turn further on may still
        // take it (run 26), else the last one grows below; at a 45° turn an inside bump, which
        // needs a higher bump for the same length, may still take it (run 28)
        let outside = h_need >= h_floor;
        if !outside && theta > INSIDE_TURN_MAX {
            continue;
        }
        let l1 = path[i - 1].dist(path[i]);
        let l2 = path[i].dist(path[i + 1]);
        let m1 = if i == 1 { cs.spacing } else { cs.corner_margin };
        let m2 = if i + 2 == path.len() {
            cs.spacing
        } else {
            cs.corner_margin
        };
        // entry and exit keep a spacing apart (they diverge from there): 2s·cos(θ/2) ≥ spacing
        let s_min = (2.0 * c_set).max(cs.spacing / (2.0 * (theta / 2.0).cos()));
        let mut done = None;
        // entry distance from the corner: from `s_min` in eighths of a spacing, up to three
        // times `s_min` (the bump's length does not depend on it – the closest that clears)
        let s_full = (3.0 * s_min).min(l1 - m1).min(l2 - m2);
        // margins at the path's ends when a full spacing leaves no room
        let e1 = if i == 1 { END_MARGIN * cs.spacing } else { m1 };
        let e2 = if i + 2 == path.len() {
            END_MARGIN * cs.spacing
        } else {
            m2
        };
        // a short end leg (two-leg zig-zags, run 26; run 49: a quarter spacing from the end,
        // was half) – the clearance check holds the bump off the copper there (pads, vias,
        // branches, the rest of a session's chain). Run 50: also when the full-margin room
        // holds entries but none clears (the chamfers of a 45° bump face each other closer
        // than `s_min` assumes) – the end-margin entries follow the full-margin ones.
        let s_end = (3.0 * s_min).min(l1 - e1).min(l2 - e2);
        let s_max = s_full.max(s_end);
        let eighth = cs.spacing / 8.0;
        let steps = ((s_max - s_min) / eighth).floor().max(-1.0) as i64;
        // arc meanders: the entry and exit arcs bulge towards each other – `s_min` is a little
        // short of the facing spacing, the next eighth often too far for the neighbouring
        // legs; try 1/32 … 3/32 of a spacing first (run 25)
        let fine: &[f64] = if cs.arcs && steps >= 0 {
            &[1.0 / 32.0, 2.0 / 32.0, 3.0 / 32.0]
        } else {
            &[]
        };
        let grid = |hi: f64| {
            let n = ((hi - s_min) / eighth).floor().max(-1.0) as i64;
            let mut v = (0..=n)
                .flat_map(|j| {
                    let base = s_min + j as f64 * eighth;
                    std::iter::once(base).chain(
                        fine.iter()
                            .filter(move |_| j == 0)
                            .map(move |f| base + f * cs.spacing)
                            .filter(move |v| *v <= hi),
                    )
                })
                .collect::<Vec<f64>>();
            // the eighths stop short of the room's end, which may be the only entry that
            // clears on a short leg (run 50)
            if v.last().is_some_and(|&x| x < hi - cs.spacing / 64.0) {
                v.push(hi);
            }
            v
        };
        let mut svs = if s_full >= s_min {
            grid(s_full)
        } else {
            Vec::new()
        };
        if s_end > s_full + cs.spacing / 64.0 {
            let lo = svs.last().copied().unwrap_or(f64::NEG_INFINITY);
            svs.extend(grid(s_end).into_iter().filter(|&v| v > lo + 1.0));
        }
        let _q = crate::prof::scope("tune.corner_outside");
        'try_s: for sv in svs.into_iter().filter(|_| outside) {
            let mut h = h_need.min(cs.amp_max);
            let lo = h.min(cs.amp_min.max(h_floor));
            // run 90: the entry / exit legs of the lowest full-chamfer height here are part of
            // every higher one's (same chamfer) – a straight bump that refuses them refuses all
            let legs_out = !(cs.arcs && c_set >= min_arc_radius())
                && legs_blocked(
                    ctx.frame(path, i),
                    path[i],
                    false,
                    sv,
                    lowest_full(h, lo, c_set),
                    c_set,
                    &placed_pts,
                    &placed_box,
                    cs.spacing,
                );
            loop {
                let cb = CornerBump {
                    at: i,
                    s: sv,
                    h,
                    c: c_of(h),
                    inside: false,
                };
                if legs_out && cb.c == c_set && h >= 2.0 * c_set {
                    crate::prof::count("tune.corner_legs_pruned", 1.0);
                } else if ok(&cb, corners) {
                    done = Some(cb);
                    break 'try_s;
                }
                if h <= lo {
                    break;
                }
                h = (h * 0.75).max(lo);
            }
        }
        if done.is_none() && theta <= INSIDE_TURN_MAX {
            let _q = crate::prof::scope("tune.corner_inside");
            let room = (l1 - m1.min(cs.corner_margin), l2 - m2.min(cs.corner_margin));
            done = inside_corner(i, need, room, t, &|cb| ok(cb, corners));
        }
        if let Some(cb) = done {
            need -= corner_added(path, &cb, cs.arcs);
            corners.push(cb);
        }
    }
    if need > cs.tolerance {
        if let Some(last) = corners.pop() {
            let t = ctx.frame(path, last.at).map_or(0.0, |f| (f.4 / 2.0).tan())
                * if last.inside { -1.0 } else { 1.0 };
            let h = h_for(corner_added(path, &last, cs.arcs) + need, t);
            let grown = CornerBump {
                h,
                c: c_of(h),
                ..last
            };
            let h = h.min(1.5 * cs.amp_max);
            let at = |h: f64| CornerBump {
                h,
                c: c_of(h),
                ..last
            };
            let mut keep = last;
            if ok(&grown, corners) && grown.h == h {
                keep = grown;
            } else {
                // run 50: grown as far as it clears (the board blocks the full height) –
                // bisect between the placed and the needed height
                let (mut lo, mut hi) = (last.h, h);
                for _ in 0..4 {
                    let mid = (lo + hi) / 2.0;
                    if hi - lo < cs.spacing / 16.0 {
                        break;
                    }
                    if ok(&at(mid), corners) {
                        lo = mid;
                        keep = at(mid);
                    } else {
                        hi = mid;
                    }
                }
            }
            need -= corner_added(path, &keep, cs.arcs) - corner_added(path, &last, cs.arcs);
            corners.push(keep);
        }
    }
    need
}

/// Smallest height of the descending sequence `h, 0.75·h, …` (clamped at `lo`) that is still a
/// full-chamfer bump (`≥ 2c`); `NaN` when none is.
fn lowest_full(mut h: f64, lo: f64, c: f64) -> f64 {
    let mut best = f64::NAN;
    loop {
        if h >= 2.0 * c {
            best = h;
        }
        if h <= lo {
            return best;
        }
        h = (h * 0.75).max(lo);
    }
}

/// Margin (nm) of [`legs_blocked`]: covers the rounding of the bump's outline points (float or
/// octilinear steps) against the float legs tested here.
const LEGS_MARGIN: f64 = 8.0;

/// Run 90: the entry and exit legs (`c` … `h − c` above the path, `s ∓ c` from the corner) of a
/// corner bump of height `h` and chamfer `c` pass a straight bump's segment closer than
/// `spacing − 1 − LEGS_MARGIN` – then every bump at this corner and entry `s` with the same
/// chamfer and a height ≥ `h` is refused by that straight bump (its legs contain these, up to
/// rounding). Legs shrunk by `LEGS_MARGIN / 2` at both ends.
#[allow(clippy::too_many_arguments)]
fn legs_blocked(
    frame: Option<Frame>,
    o: Pt,
    inside: bool,
    s: f64,
    h: f64,
    c: f64,
    placed_pts: &[Vec<Pt>],
    placed_box: &[crate::geom::BBox],
    spacing: f64,
) -> bool {
    let Some((d1, d2, mut n1, mut n2, _)) = frame else {
        return false;
    };
    let m = LEGS_MARGIN / 2.0;
    if !h.is_finite() || h - 2.0 * c < 2.0 * m {
        return false;
    }
    effort_add_as(EffortKind::Corner, 1);
    if inside {
        n1 = (-n1.0, -n1.1);
        n2 = (-n2.0, -n2.1);
    }
    let at = |d: (f64, f64), n: (f64, f64), u: f64, v: f64| {
        Pt::new(
            (o.x as f64 + d.0 * u + n.0 * v).rnd(),
            (o.y as f64 + d.1 * u + n.1 * v).rnd(),
        )
    };
    let legs = [
        (at(d1, n1, -s + c, c + m), at(d1, n1, -s + c, h - c - m)),
        (at(d2, n2, s - c, c + m), at(d2, n2, s - c, h - c - m)),
    ];
    let r = spacing - 1.0 - LEGS_MARGIN;
    let reach = r.ceil() as Coord + 1;
    legs.iter().any(|&(a, b)| {
        let zone = crate::geom::BBox::of_all(&[a, b]).inflate(reach);
        placed_pts.iter().zip(placed_box).any(|(w, bb)| {
            zone.intersects(bb)
                && w.windows(2)
                    .any(|q| !crate::geom::seg_seg_dist_ge(a, b, q[0], q[1], r))
        })
    })
}

/// Lowest corner bump: the top starts `2c` past the leg's end, `h` above it – that point keeps
/// the centre distance `spacing` from the remaining leg, √(4c² + h²) ≥ spacing.
fn corner_floor(cs: &CornerSettings) -> f64 {
    if cs.spacing / SQRT2 <= 2.0 * cs.c {
        cs.spacing / SQRT2
    } else {
        (cs.spacing * cs.spacing - 4.0 * cs.c * cs.c).sqrt()
    }
}

/// Length the lowest corner bump adds at a turn of `theta` (nominal, before rounding).
fn corner_min_added(cs: &CornerSettings, theta: f64) -> f64 {
    let k = if cs.arcs { HALF_PI } else { SQRT2 };
    let t = (theta / 2.0).tan();
    let h = corner_floor(cs);
    if h >= 2.0 * cs.c {
        2.0 * h * (1.0 + t) + 4.0 * cs.c * (k - 2.0)
    } else {
        2.0 * h * (t + k - 1.0)
    }
}

/// Still short by less than the lowest corner bump after the straight bumps (one capped by
/// the board) and no corner bump fits (run 26): lower a straight bump and take the rest – at
/// least a lowest corner bump – across a corner. Tries the bumps from the last, the split
/// halves first, then the straight bump as high as possible; `None` when nothing reaches.
#[allow(clippy::too_many_arguments)]
fn split_into_corner(
    path: &[Pt],
    placed: &[Placed],
    need: f64,
    cs: &CornerSettings,
    ctx: &Ctx,
    k_corner: f64,
) -> Option<(Vec<Placed>, Vec<CornerBump>, f64)> {
    let spacing = cs.spacing;
    let c_set = cs.c;
    let e_min = {
        let c = c_set.min(cs.amp_min / 2.0);
        Bump {
            c,
            w: spacing - 2.0 * c,
            a: cs.amp_min,
            k: k_corner,
        }
        .added()
    };
    // the lowest corner bump of each usable turn (a little above, for rounding)
    let mut e_cs: Vec<f64> = (1..path.len().saturating_sub(1))
        .filter_map(|i| ctx.frame(path, i).map(|f| f.4))
        .filter(|th| (CORNER_TURN.0..=CORNER_TURN.1).contains(th))
        .map(|th| corner_min_added(cs, th) + 2.0 * cs.tolerance.min(spacing * 1e-3))
        .collect();
    e_cs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    e_cs.dedup_by(|a, b| (*a - *b).abs() < 1.0);
    if e_cs.is_empty() {
        return None;
    }
    let mut tries = 0;
    for i in (0..placed.len()).rev() {
        let cur = placed[i];
        let total = cur.b.added() + need;
        let mut cands: Vec<f64> = Vec::new();
        for &e in &e_cs {
            cands.push((total / 2.0).max(e));
            cands.push(e.max(need));
        }
        cands.dedup_by(|a, b| (*a - *b).abs() < 1.0);
        for e_c in cands {
            let e_old = total - e_c;
            if e_old < e_min - 1.0 || e_c < need {
                continue;
            }
            let (a, c) = finish(e_old, c_set, k_corner);
            let low = Placed {
                b: Bump {
                    c,
                    w: spacing - 2.0 * c,
                    a,
                    k: k_corner,
                },
                ..cur
            };
            let mut others: Vec<Placed> = placed
                .iter()
                .enumerate()
                .filter(|(k, _)| *k != i)
                .map(|(_, q)| *q)
                .collect();
            let pts = bump_points(path, &low);
            if !(!ctx.known_refused(&pts)
                && self_clear(path, &ctx.blocks, &others, &low, &pts, spacing)
                && ctx.clear(&pts))
            {
                continue;
            }
            others.push(low);
            others.sort_by(|x, y| (x.seg, x.u0).partial_cmp(&(y.seg, y.u0)).unwrap());
            // run 88: at most `SPLIT_CORNER_TRIES` corner phases (each up to ≈ 1 000 corner
            // checks): a long chain of straight bumps tried them all (76 phases, 30 ms in one
            // placement on a hostile pair tune); every success seen came at the 1st or 2nd
            if tries == SPLIT_CORNER_TRIES {
                return None;
            }
            tries += 1;
            let mut corners = Vec::new();
            let rest = place_corners(path, &others, &mut corners, e_c, cs, ctx);
            if rest.abs() <= cs.tolerance {
                return Some((others, corners, rest));
            }
        }
    }
    None
}

/// Most corner phases one [`split_into_corner`] runs (run 88; successes at 1 – 2 on the pair
/// rows at 1000 seeds, the hostile pair tunes at 9000 and the tune oracle at 2000).
const SPLIT_CORNER_TRIES: usize = 8;

/// The bump side (`Placed::side`, +1 = left of travel) on the outside of the turn at vertex `i`
/// of `path`, 0 for a straight or degenerate vertex.
fn outside_side(path: &[Pt], i: usize) -> f64 {
    let (a, b, c) = (path[i - 1], path[i], path[i + 1]);
    let cross =
        (b.x - a.x) as i128 * (c.y - b.y) as i128 - (b.y - a.y) as i128 * (c.x - b.x) as i128;
    match cross.signum() {
        1 => -1.0,
        -1 => 1.0,
        _ => 0.0,
    }
}

/// Distance of a bump from a corner of the stretch, in spacings (run 23; the stretch's own
/// ends keep one spacing).
const CORNER_MARGIN: f64 = 0.5;

/// Distance (in spacings) a bump keeps from the ends of the tuned path when a full spacing
/// leaves no room (run 49; was [`CORNER_MARGIN`]): copper at the ends – pads, vias, branches
/// (own tracks off the path), the rest of a session's chain – is checked by clearance.
const END_MARGIN: f64 = 0.25;

/// Member legs adding up to at most this many spacings at a pair's end are a degenerate
/// pad-entry stub (run 59: a few µm), not part of the coupled run (`diffpair` tune window).
pub(crate) const DEGENERATE_LEG: f64 = 0.02;

/// Goal bisections after a failed meander shove ([`TuneSession::shove`]).
pub const SHOVE_RETRIES: usize = 3;

/// After the full-target meanders failed to shove ([`TuneSession::shove`],
/// `PairTuneSession::shove`): `attempt(settings, goal)` places and shoves the meanders with
/// these settings towards `goal` and returns a result when it shoves and beats the walkaround;
/// `missing(t)` measures it against the session target. Two stages, at most
/// [`SHOVE_RETRIES`] attempts each, the result closest to the target wins:
/// 1. lower bumps, full target – bisect `max_amplitude` between `min_amplitude` and the
///    setting (a bump that pushes the neighbours into fixed copper usually is too tall; more,
///    lower bumps can still reach the target);
/// 2. fewer bumps – bisect the goal between the walkaround length and the target, at the
///    lowest amplitude that shoved in stage 1 (else the setting).
///
/// Shove success is not monotonic in either parameter, so this is a bounded heuristic search,
/// deterministic for the same input.
pub fn retry_shove<T>(
    s: &MeanderSettings,
    target: f64,
    walk_len: f64,
    mut attempt: impl FnMut(&MeanderSettings, f64) -> Option<T>,
    missing: impl Fn(&T) -> f64,
) -> Option<T> {
    let mut best: Option<(f64, T)> = None;
    let keep = |t: T, best: &mut Option<(f64, T)>| {
        let m = missing(&t);
        if best
            .as_ref()
            .is_none_or(|(b, _)| m < *b - s.tolerance / 2.0)
        {
            *best = Some((m, t));
        }
    };
    // 1. amplitude
    let (mut lo, mut hi) = (s.min_amplitude, s.max_amplitude);
    let mut amp_ok = None;
    for _ in 0..SHOVE_RETRIES {
        if hi - lo <= (s.spacing / 8).max(1) {
            break;
        }
        let mid = lo + (hi - lo) / 2;
        let sm = MeanderSettings {
            max_amplitude: mid,
            ..*s
        };
        match attempt(&sm, target) {
            Some(t) => {
                lo = mid;
                amp_ok = Some(mid);
                keep(t, &mut best);
            }
            None => hi = mid,
        }
    }
    if best.as_ref().is_some_and(|(m, _)| *m <= s.tolerance) {
        return best.map(|(_, t)| t);
    }
    // 2. length
    let sm = MeanderSettings {
        max_amplitude: amp_ok.unwrap_or(s.max_amplitude),
        ..*s
    };
    let (mut lo, mut hi) = (walk_len, target);
    for _ in 0..SHOVE_RETRIES {
        if hi - lo <= 2.0 * s.tolerance {
            break;
        }
        let mid = (lo + hi) / 2.0;
        match attempt(&sm, mid) {
            Some(t) => {
                lo = mid;
                keep(t, &mut best);
            }
            None => hi = mid,
        }
    }
    best.map(|(_, t)| t)
}

/// Obstacle view for meanders that may shove: base-board tracks that are not locked are left
/// out (the shove moves them afterwards), and with `vias` also free vias (the shove moves them
/// with their stubs); pads, locked copper, the other vias and items added to an overlay (the
/// rest of the tuned chain) stay obstacles.
pub struct FixedOnly<'a> {
    pub inner: &'a dyn Obstacles,
    pub vias: bool,
}

impl FixedOnly<'_> {
    fn keep(&self, id: ItemId) -> bool {
        id >= crate::shove::TMP_ID_BASE || self.inner.get(id).is_none_or(|it| self.keep_item(it))
    }
    fn keep_item(&self, it: &Item) -> bool {
        it.id >= crate::shove::TMP_ID_BASE
            || it.locked
            || match it.shape {
                Shape::Track { .. } => false,
                Shape::Via { .. } => !self.vias,
                _ => true,
            }
    }
}

impl Obstacles for FixedOnly<'_> {
    fn colliding(&self, probe: &Item, cp: &dyn ClearanceProvider) -> Vec<ItemId> {
        self.inner
            .colliding_kept(probe, cp, &|it| self.keep_item(it))
    }
    fn colliding_kept(
        &self,
        probe: &Item,
        cp: &dyn ClearanceProvider,
        keep: &dyn Fn(&Item) -> bool,
    ) -> Vec<ItemId> {
        self.inner
            .colliding_kept(probe, cp, &|it| self.keep_item(it) && keep(it))
    }
    fn clear_kept(
        &self,
        probe: &Item,
        cp: &dyn ClearanceProvider,
        keep: &dyn Fn(&Item) -> bool,
    ) -> bool {
        self.inner
            .clear_kept(probe, cp, &|it| self.keep_item(it) && keep(it))
    }
    fn get(&self, id: ItemId) -> Option<&Item> {
        self.inner.get(id).filter(|_| self.keep(id))
    }
    fn separated_kept(
        &self,
        a: crate::geom::Pt,
        b: crate::geom::Pt,
        layer: crate::item::LayerId,
        keep: &dyn Fn(&Item) -> bool,
    ) -> bool {
        self.inner
            .separated_kept(a, b, layer, &|it| self.keep_item(it) && keep(it))
    }
    fn in_box(&self, b: &crate::geom::BBox) -> Vec<ItemId> {
        let mut v = self.inner.in_box(b);
        v.retain(|id| self.keep(*id));
        v
    }
    fn items_in_box(&self, b: &crate::geom::BBox) -> Vec<&Item> {
        let mut v = self.inner.items_in_box(b);
        v.retain(|it| self.keep_item(it));
        v
    }
}

/// Edit produced by tuning one chain.
#[derive(Clone, Debug, PartialEq)]
pub struct ChainTune {
    pub result: TuneResult,
    /// Base items of the chain (to remove).
    pub removed: Vec<ItemId>,
    /// New segments (ids 0); arc corners as chords.
    pub added: Vec<Item>,
    /// Arc corners of the new segments (`MeanderSettings::arcs`).
    pub arcs: Vec<crate::router::NewArc>,
    /// Chains of other nets moved out of the meanders' way ([`TuneSession::shove`]); their
    /// base items are in `removed`, their new geometry in `added`.
    pub shoved_chains: usize,
    /// Shove diagnostics of the shove used (`moved_chains` = `shoved_chains`; zero without
    /// a shove), for the editor's status bar.
    pub shove: crate::shove::ShoveStats,
    /// Shoves tried in this update (full target, then [`retry_shove`]'s lower / fewer bumps,
    /// for fixed and then pushed vias) – effort indicator; 0 when the walkaround sufficed.
    pub shove_attempts: usize,
}

/// Segment `a`–`b` of the tuned `chain`: an original chord of an imported arc the chain spans
/// (`chords`, [`crate::shove::tune_chain_of`]) keeps the widened chord width, so the commit can
/// rebuild the arc ([`crate::reround::reround_arcs`]) and the rest of the chain is seen as
/// wide as the arc copper; everything else at the track width.
pub(crate) fn chain_seg(
    chain: &crate::shove::Chain,
    chords: &BTreeMap<crate::reround::ChordKey, f64>,
    a: Pt,
    b: Pt,
) -> Item {
    let mut it = chain.segment(a, b);
    if !chords.is_empty() && chords.contains_key(&crate::reround::chord_key(a, b)) {
        if let Shape::Track { width, .. } = &mut it.shape {
            *width += 2 * crate::model::arc_tolerance();
        }
    }
    it
}

/// What the original arc chords left in `path` add over their chords (`chords` from
/// [`crate::shove::tune_chain_of`]): the copper is exported as the arcs.
pub(crate) fn chord_excess(path: &[Pt], chords: &BTreeMap<crate::reround::ChordKey, f64>) -> f64 {
    if chords.is_empty() {
        return 0.0;
    }
    path.windows(2)
        .filter_map(|w| chords.get(&crate::reround::chord_key(w[0], w[1])))
        .sum()
}

/// Chord keys of the arc corners `arcs` (empty when the chain spans no imported arc).
fn own_chords(
    chords: &BTreeMap<crate::reround::ChordKey, f64>,
    arcs: &[ArcCorner],
) -> std::collections::BTreeSet<crate::reround::ChordKey> {
    let mut own = std::collections::BTreeSet::new();
    if !chords.is_empty() {
        for a in arcs {
            let mut pts = vec![a.start];
            pts.extend(tr_model::shape::arc_points(
                a.center,
                a.start,
                a.end,
                a.ccw,
                crate::model::arc_tolerance(),
            ));
            pts.push(a.end);
            own.extend(
                pts.windows(2)
                    .map(|w| crate::reround::chord_key(w[0], w[1])),
            );
        }
    }
    own
}

/// The segments of the tuned `path` ([`chain_seg`]); chords of the result's own arc corners
/// stay at the track width even where they coincide with original arc chords (a corner
/// re-rounded at full scale): they are exported as those arcs, not rebuilt a second time.
fn chain_segs(
    chain: &crate::shove::Chain,
    chords: &BTreeMap<crate::reround::ChordKey, f64>,
    path: &[Pt],
    arcs: &[ArcCorner],
) -> Vec<Item> {
    let own = own_chords(chords, arcs);
    path.windows(2)
        .map(|w| {
            if own.contains(&crate::reround::chord_key(w[0], w[1])) {
                chain.segment(w[0], w[1])
            } else {
                chain_seg(chain, chords, w[0], w[1])
            }
        })
        .collect()
}

fn new_arcs(chain: &crate::shove::Chain, arcs: &[ArcCorner]) -> Vec<crate::router::NewArc> {
    arcs.iter()
        .map(|&arc| crate::router::NewArc {
            arc,
            layer: chain.layer,
            width: chain.width,
            net: chain.net,
        })
        .collect()
}

/// Tune the movable track chain through item `id` of `world` to `target` length (one-shot,
/// whole chain, walkaround only – the editor uses [`TuneSession`]). `None` if `id` is not a
/// movable track. The chain spans imported arcs ([`crate::shove::tune_chain_of`]); lengths are
/// as exported (run 33): an original arc chord left in the result counts as its arc, so
/// `result.length` is the length after the caller gives the chord runs back as arcs with
/// [`crate::reround::reround_arcs`] on the transaction (`added` / `removed` / `arcs`).
pub fn tune_chain(
    world: &World,
    cp: &dyn ClearanceProvider,
    id: ItemId,
    target: f64,
    s: &MeanderSettings,
) -> Option<ChainTune> {
    let (chain, chords) = crate::shove::tune_chain_of(world, id)?;
    let mut ov = Overlay::new(world);
    for i in &chain.ids {
        ov.remove(*i);
    }
    let mut result = tune_path(
        &ov,
        cp,
        &chain.path,
        chain.width,
        chain.net,
        chain.layer,
        target - chord_excess(&chain.path, &chords),
        s,
    );
    if !chords.is_empty() {
        // as `TuneSession::tune_window`: original chords that became chords of a result arc
        // count once (as that arc)
        let own = own_chords(&chords, &result.arcs);
        let excess: f64 = result
            .path
            .windows(2)
            .map(|w| crate::reround::chord_key(w[0], w[1]))
            .filter(|k| !own.contains(k))
            .filter_map(|k| chords.get(&k))
            .sum();
        result.length = length_with_arcs(&result.path, &result.arcs) + excess;
        let miss = target - result.length;
        result.status = if miss.abs() <= s.tolerance {
            TuneStatus::Reached
        } else if miss > 0.0 {
            TuneStatus::Short { missing: miss }
        } else {
            TuneStatus::Long { excess: -miss }
        };
    }
    let added = chain_segs(&chain, &chords, &result.path, &result.arcs);
    Some(ChainTune {
        arcs: new_arcs(&chain, &result.arcs),
        result,
        removed: chain.ids.clone(),
        added,
        shoved_chains: 0,
        shove: Default::default(),
        shove_attempts: 0,
    })
}

/// The tuned chain `r` (whole chain path) as a shove head anchored at both ends; `None` when
/// the shove fails (locked copper or a via in the way, unresolvable, too many chains).
#[allow(clippy::too_many_arguments)]
fn shove_tuned(
    world: &World,
    cp: &dyn ClearanceProvider,
    chain: &crate::shove::Chain,
    chords: &BTreeMap<crate::reround::ChordKey, f64>,
    fixed: &[ItemId],
    r: TuneResult,
    s: &MeanderSettings,
    ss: crate::shove::ShoveSettings,
) -> Option<ChainTune> {
    // arc meanders are checked with their chords widened by the arc tolerance (as in
    // `tune_path`), so the shove keeps that much more room
    let width = if s.arcs {
        chain.width + 2 * crate::model::arc_tolerance()
    } else {
        chain.width
    };
    let head = crate::shove::Head {
        path: &r.path,
        width,
        net: chain.net,
        layer: chain.layer,
        via: None,
        exclude: &chain.ids,
        anchored_end: true,
        free_ends: false,
        friendly: &[],
        discs: &[],
    };
    let sr = crate::shove::shove_heads_fixing(world, cp, &[head], ss, fixed).ok()?;
    let stats = sr.stats();
    let mut removed = chain.ids.clone();
    removed.extend_from_slice(&sr.removed);
    removed.sort_unstable();
    removed.dedup();
    let mut added: Vec<Item> = chain_segs(chain, chords, &r.path, &r.arcs);
    added.extend(sr.added);
    Some(ChainTune {
        arcs: new_arcs(chain, &r.arcs),
        result: r,
        removed,
        added,
        shoved_chains: sr.moved_chains,
        shove: stats,
        shove_attempts: 1,
    })
}

/// Why a tuning session could not start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TuneError {
    /// The item is not a movable track (locked, pad, via, unknown).
    NotMovable(ItemId),
    NotTuning,
}

/// How the bumps of one placement are distributed along the stretch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Placement {
    /// Spread over the usable length (packed when spreading falls short) – `tune_path`.
    Spread,
    /// Packed from the start of the stretch, nothing else (stroke coherence).
    Packed,
    /// Packed, spread when packed bumps fall short (blocked behind each other) and spreading
    /// gets closer.
    PackedOrSpread,
}

/// Stretches an interactive tuning update tries, in order (`(s0, s1, reversed, placement)`;
/// the first that reaches the target wins, else the one closest to it, earlier ones on a tie).
/// `s0..s1` is the grab–cursor stretch. Without anchoring: that stretch spread when open (at
/// least `open` long), else the whole chain spread. With anchored bumps: the open stretch
/// packed; the bumps packed from the grab point towards the chain end on the cursor's side
/// (the same bumps the stretch packs once it is long enough – `open` assumes full-amplitude
/// bumps, a narrow channel needs more, lower ones – so the stroke does not jump while it
/// opens); both again with the spread fallback (run 22: a short stretch that reaches only
/// spread would replace the packed bumps and jump back once it packs them); the whole chain
/// spread. The meanders may thus run past the cursor until the stretch can hold them (as the
/// whole-chain fallback always did).
pub(crate) fn window_candidates(
    s0: f64,
    s1: f64,
    grab: f64,
    total: f64,
    rev: bool,
    open: f64,
    anchor: bool,
) -> Vec<(f64, f64, bool, Placement)> {
    let mut v = Vec::new();
    let is_open = s1 - s0 >= open;
    if !anchor {
        if is_open {
            v.push((s0, s1, rev, Placement::Spread));
        } else {
            v.push((0.0, total, false, Placement::Spread));
        }
        return v;
    }
    let (a, b) = if rev { (0.0, grab) } else { (grab, total) };
    for p in [Placement::Packed, Placement::PackedOrSpread] {
        if is_open {
            v.push((s0, s1, rev, p));
        }
        if b - a >= open && !v.contains(&(a, b, rev, p)) {
            v.push((a, b, rev, p));
        }
    }
    v.push((0.0, total, false, Placement::Spread));
    v
}

/// Most stretch lengths [`scan_windows`] tries.
pub(crate) const SCAN_MAX: usize = 48;

/// Anchored, open grab–cursor stretch (run 22): the stretches from the grab point towards the
/// cursor of length `open + k · step` (`step` = one meander spacing, grid fixed at the grab
/// point, at most [`SCAN_MAX`]) that fit into it, shortest first, packed. The shortest that
/// reaches the target (by walkaround) wins, so the result no longer changes while the cursor
/// moves on (stateless; the greedy placement is not monotonic in the stretch length – a longer
/// stretch may squeeze a low bump in where a shorter one grows the previous bump, and the
/// stroke would jump back and forth).
///
/// Run 23: the bumps packed from the grab point to the chain end on the cursor's side come
/// first – when they reach the target they stay the result for the whole stroke (before, the
/// first scanned stretch that reached replaced them once the cursor opened it, with the bumps
/// placed differently near the stretch's end: one jump per stroke).
#[allow(clippy::too_many_arguments)]
pub(crate) fn scan_windows(
    s0: f64,
    s1: f64,
    grab: f64,
    total: f64,
    rev: bool,
    open: f64,
    step: f64,
) -> Vec<(f64, f64, bool, Placement)> {
    let mut v = Vec::new();
    if s1 - s0 < open || step <= 0.0 {
        return v;
    }
    let (a, b) = if rev { (0.0, grab) } else { (grab, total) };
    if b - a >= open {
        v.push((a, b, rev, Placement::Packed));
    }
    let mut e = open;
    let mut k = 0;
    while e <= s1 - s0 && k < SCAN_MAX {
        k += 1;
        let w = if rev {
            (grab - e, grab)
        } else {
            (grab, grab + e)
        };
        v.push((w.0, w.1, rev, Placement::Packed));
        e += step;
    }
    v
}

/// Key of one tuning placement within a session: stretch ends (f64 bits), reversed,
/// placement, shove stage allowed.
pub(crate) type WindowKey = (u64, u64, bool, Placement, bool);

pub(crate) fn window_key(s0: f64, s1: f64, rev: bool, p: Placement, shove: bool) -> WindowKey {
    (s0.to_bits(), s1.to_bits(), rev, p, shove)
}

/// One attempt of a stretch's placement / shove stage: the stretch, shove on, free vias
/// pushed, the meander settings (`Debug` text – they hold an `f64`) and the goal.
pub(crate) type AttemptKey = (WindowKey, bool, bool, String, u64);

pub(crate) fn attempt_key(
    w: WindowKey,
    shove: bool,
    vias: bool,
    s: &MeanderSettings,
    goal: f64,
) -> AttemptKey {
    (w, shove, vias, format!("{s:?}"), goal.to_bits())
}

/// Most attempts an [`AttemptMemo`] keeps before it starts over (a stretch needs at most
/// ≈ 2 × 16 + 1).
const ATTEMPT_MAX: usize = 4096;

/// Attempts of the stretches of one tuning session (run 33, DESIGN §3.46): every placement and
/// every shove attempt of a stretch's shove stage, memoised on its own, so the update's effort
/// cap can stop between two attempts of one stretch (a shove stage was atomic, up to ≈ 34 ms on
/// a spanning pair chain). An attempt is pure in (session configuration, stretch, attempt), so
/// a stretch resumed on a later update replays the attempts it already made and continues with
/// the next one – the settled result is exactly the unbudgeted one. Each update makes at least
/// one fresh attempt (progress). Interior mutability: the stretch placement runs on `&self`.
pub(crate) struct AttemptMemo<T> {
    map: std::cell::RefCell<std::collections::HashMap<AttemptKey, (T, usize)>>,
    /// (effort at the update's start, budget) – `None`: no cap.
    cap: std::cell::Cell<Option<(u64, u64)>>,
    fresh: std::cell::Cell<u64>,
    /// Effort of the largest fresh attempt of the running update (run 88): the next one is not
    /// started when it would likely end past the budget.
    fresh_max: std::cell::Cell<u64>,
    stopped: std::cell::Cell<bool>,
}

impl<T> Default for AttemptMemo<T> {
    fn default() -> Self {
        AttemptMemo {
            map: Default::default(),
            cap: Default::default(),
            fresh: Default::default(),
            fresh_max: Default::default(),
            stopped: Default::default(),
        }
    }
}

impl<T: Clone> AttemptMemo<T> {
    pub fn clear(&mut self) {
        self.map.get_mut().clear();
    }

    pub fn len(&self) -> usize {
        self.map.borrow().len()
    }

    /// Cap for the next stretch: `(start, budget)` of the running update. A new update (another
    /// `start`) resets the fresh-attempt count; the stop flag is reset per stretch.
    pub fn set_cap(&self, cap: Option<(u64, u64)>) {
        if self.cap.get().map(|c| c.0) != cap.map(|c| c.0) {
            self.fresh.set(0);
            self.fresh_max.set(0);
        }
        self.cap.set(cap);
        self.stopped.set(false);
    }

    /// Did the effort cap stop the current stretch (its result must be discarded)?
    pub fn stopped(&self) -> bool {
        self.stopped.get()
    }

    /// The attempt `key` (with its placed-bump count): cached, or made afresh unless the cap
    /// is spent (then `None` and [`Self::stopped`]).
    pub fn get_or(&self, key: AttemptKey, f: impl FnOnce() -> (T, usize)) -> Option<(T, usize)> {
        if let Some(t) = self.map.borrow().get(&key) {
            return Some(t.clone());
        }
        if self.stopped.get() {
            return None;
        }
        if let Some((start, budget)) = self.cap.get() {
            if self.fresh.get() > 0
                && effort_since(start) + ATTEMPT_PREDICT * self.fresh_max.get() / 4 >= budget
            {
                self.stopped.set(true);
                return None;
            }
        }
        self.fresh.set(self.fresh.get() + 1);
        let e0 = effort_mark();
        let t = f();
        self.fresh_max
            .set(self.fresh_max.get().max(effort_since(e0)));
        let mut m = self.map.borrow_mut();
        if m.len() >= ATTEMPT_MAX {
            m.clear();
        }
        m.insert(key, t.clone());
        Some(t)
    }
}

/// Share (in quarters) of the largest fresh attempt of an update that must still fit under the
/// budget before another fresh attempt starts (run 88; 0 = the run 46 rule).
const ATTEMPT_PREDICT: u64 = 3;

/// Most placements a [`WindowMemo`] keeps before it starts over.
pub(crate) const MEMO_MAX: usize = 512;

/// Placements of one tuning session by stretch (run 23, DESIGN §3.28): a placement depends only
/// on the session's chain(s), configuration and the stretch, so an update reuses every stretch
/// an earlier update already placed – the fixed-grid scan, the packed-to-the-end and the
/// whole-chain fallbacks – and places only the stretches that are new (the scan grows by about
/// one stretch per cursor step instead of re-placing up to [`SCAN_MAX`]). Results are identical
/// to placing afresh (the cache is cleared when the configuration `C` changes, on start and on
/// cancel), so the session stays deterministic and stateless in its results.
#[derive(Debug)]
pub(crate) struct WindowMemo<T, C> {
    cfg: Option<C>,
    map: std::collections::HashMap<WindowKey, T>,
    pub hits: usize,
    pub misses: usize,
}

impl<T, C> Default for WindowMemo<T, C> {
    fn default() -> Self {
        WindowMemo {
            cfg: None,
            map: Default::default(),
            hits: 0,
            misses: 0,
        }
    }
}

impl<T: Clone, C: PartialEq> WindowMemo<T, C> {
    /// Drops every placement (new chain); the counters stay.
    pub fn clear(&mut self) {
        self.cfg = None;
        self.map.clear();
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    /// Starts over when the configuration differs from the one the placements were made with.
    pub fn check(&mut self, cfg: C) {
        if self.cfg.as_ref() != Some(&cfg) {
            self.map.clear();
            self.cfg = Some(cfg);
        }
    }

    pub fn contains(&self, key: &WindowKey) -> bool {
        self.map.contains_key(key)
    }

    /// Would [`Self::get_or`] after [`Self::check`]`(cfg)` return a cached placement for `key`?
    pub fn has(&self, cfg: &C, key: &WindowKey) -> bool {
        self.cfg.as_ref() == Some(cfg) && self.map.contains_key(key)
    }

    /// Were the cached placements made with `cfg`?
    pub fn same_cfg(&self, cfg: &C) -> bool {
        self.cfg.as_ref() == Some(cfg)
    }

    /// [`Self::get_or`] for a placement that may be stopped (`None`, e.g. by the effort cap
    /// between shove attempts): a stopped placement is not cached.
    pub fn try_get_or(&mut self, key: WindowKey, f: impl FnOnce() -> Option<T>) -> Option<T> {
        if let Some(t) = self.map.get(&key) {
            self.hits += 1;
            return Some(t.clone());
        }
        let t = f()?;
        self.misses += 1;
        if self.map.len() >= MEMO_MAX {
            self.map.clear();
        }
        self.map.insert(key, t.clone());
        Some(t)
    }
}

/// Straight length a region needs to hold the bumps for `need` extra length at full amplitude
/// (packed: a spacing clear at both ends, a spacing between bumps; see `tune_path_in`).
pub(crate) fn region_needed(s: &MeanderSettings, need: f64) -> f64 {
    if need <= s.tolerance {
        return 0.0;
    }
    let spacing = s.spacing as f64;
    let c = (s.chamfer as f64).min(spacing / 2.0);
    let k_corner = if s.arcs { HALF_PI } else { SQRT2 };
    let full = Bump {
        c,
        w: spacing - 2.0 * c,
        a: (s.max_amplitude as f64).max(s.min_amplitude as f64),
        k: k_corner,
    };
    let k = (need / full.added()).ceil().max(1.0);
    2.0 * spacing + k * full.footprint() + (k - 1.0) * spacing
}

/// A tuned path in the opposite direction (vertices and arc corners reversed).
pub(crate) fn reversed(mut r: TuneResult) -> TuneResult {
    r.path.reverse();
    r.arcs.reverse();
    for a in &mut r.arcs {
        std::mem::swap(&mut a.start, &mut a.end);
        a.ccw = !a.ccw;
    }
    r
}

/// Interactive length tuning of one track chain (editor tool): `start` on a track at the grab
/// point, `update(cursor)` places meanders only between the grab point and the cursor's
/// projection on the chain (the whole chain while that stretch is shorter than four meander
/// spacings), `commit` returns one transaction, `cancel` drops it. Every update starts from the
/// original chain (stateless, deterministic). The rest of the chain is an obstacle to the
/// meanders, so they never fold back onto their own track.
pub struct TuneSession<'w> {
    world: &'w World,
    cp: &'w dyn ClearanceProvider,
    pub settings: MeanderSettings,
    /// Target length of the whole chain (tr-model units).
    pub target: f64,
    chain: Option<crate::shove::Chain>,
    /// Original chords of the imported arcs the chain spans ([`crate::shove::tune_chain_of`]).
    chords: BTreeMap<crate::reround::ChordKey, f64>,
    /// Every item of the tuned net (run 89): fixed for the tuning shoves – a victim pushed on
    /// into another branch of the net moved that branch, a length change outside the tune's
    /// figure.
    net_items: Vec<ItemId>,
    grab: f64,
    last: Option<ChainTune>,
    /// Meanders may push neighbouring copper (push & shove): when the walkaround placement
    /// falls short of the target, the meanders are placed against fixed copper only (pads,
    /// vias, locked items, the rest of the chain) and the tuned chain shoves the other nets'
    /// tracks as a head anchored at both ends; used when the shove succeeds and the result is
    /// closer to the target. A failed shove retries with lower, then fewer bumps
    /// ([`retry_shove`]); still short, the same again with free vias left to the shove as well
    /// (moved with their stubs). `None` (default): walkaround only.
    pub shove: Option<crate::shove::ShoveSettings>,
    /// Stroke coherence (default on): once the cursor has opened a region (≥ four spacings),
    /// the bumps are packed from the grab point instead of spread over the region, so placed
    /// bumps stay where they are while the cursor moves on. Off: spread over the region (the
    /// bumps re-space on every cursor move).
    pub anchor_bumps: bool,
    /// Stop at the target (default). Off: the pattern fills the stretch between the grab point and the cursor with
    /// bumps of the full height, and the length may go past the target; nothing is pushed away (`shove` is not used).
    pub clip_to_target: bool,
    /// Effort cap of one update (run 31, DESIGN §3.44): an update starts no fresh placement
    /// (one not in the session's placement cache) once the placements it made count this much
    /// effort (obstacle probes, see [`TUNE_EFFORT_BUDGET`]); it returns the best result of the
    /// placements evaluated so far and is *pending* ([`Self::is_settled`] false). The next
    /// update continues from the cache, so updates at a resting cursor converge to exactly the
    /// unbudgeted result; [`Self::settle`] finishes at once and [`Self::commit`] settles first.
    /// `None`: no cap (every update settled).
    pub effort_budget: Option<u64>,
    memo: WindowMemo<ChainTune, TuneConfig>,
    /// Placements / shove attempts of the stretches (run 33, [`AttemptMemo`]).
    attempts: AttemptMemo<(Option<ChainTune>, bool)>,
    /// Cursor of the last update and whether that update stopped at the effort cap.
    cursor: Option<Pt>,
    pending: bool,
    /// A cache handed over by [`Self::with_cache`], adopted by [`Self::start`] when it fits.
    carried: Option<TuneCache>,
    rules_tag: u64,
}

/// The placements of a [`TuneSession`], detached so the next frame's session can continue
/// from them (run 81). The editor builds a fresh session every frame (it borrows the world
/// and the rules), so without this every frame starts from nothing: a frame stopped at the
/// effort cap is followed by one that stops at the same point, and a resting cursor never
/// settles. Valid only for the same world content (stamp), the same rules (the caller's tag)
/// and the same chain; [`TuneSession::start`] drops it otherwise. Results are identical with
/// and without it.
#[derive(Default)]
pub struct TuneCache {
    /// (world stamp, rules tag, chain ids, chain path) the placements were made on.
    ctx: Option<(u64, u64, Vec<ItemId>, Vec<Pt>)>,
    memo: WindowMemo<ChainTune, TuneConfig>,
    attempts: AttemptMemo<(Option<ChainTune>, bool)>,
}

impl TuneCache {
    /// Placements held (walkaround windows; shove attempts) – a diagnostic.
    pub fn len(&self) -> (usize, usize) {
        (self.memo.len(), self.attempts.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == (0, 0)
    }
}

/// What a [`TuneSession`] placement depends on besides the chain and the stretch.
type TuneConfig = (
    MeanderSettings,
    u64,
    Option<crate::shove::ShoveSettings>,
    bool,
);

impl<'w> TuneSession<'w> {
    pub fn new(
        world: &'w World,
        cp: &'w dyn ClearanceProvider,
        settings: MeanderSettings,
        target: f64,
    ) -> Self {
        TuneSession {
            world,
            cp,
            settings,
            target,
            chain: None,
            chords: BTreeMap::new(),
            net_items: Vec::new(),
            grab: 0.0,
            last: None,
            shove: None,
            anchor_bumps: true,
            clip_to_target: true,
            effort_budget: Some(TUNE_EFFORT_BUDGET),
            memo: WindowMemo::default(),
            attempts: AttemptMemo::default(),
            cursor: None,
            pending: false,
            carried: None,
            rules_tag: 0,
        }
    }

    /// Continue from the placements of an earlier session ([`Self::take_cache`]): adopted by
    /// the next [`Self::start`] if that session tuned the same chain on a world with the same
    /// content stamp and `rules_tag` is the same (the tag must change whenever the clearance
    /// provider may answer differently – as for [`crate::router::Router::with_search_cache`]).
    pub fn with_cache(mut self, cache: TuneCache, rules_tag: u64) -> Self {
        self.carried = Some(cache);
        self.rules_tag = rules_tag;
        self
    }

    /// The session's placements for the next frame's session (the session keeps none).
    pub fn take_cache(&mut self) -> TuneCache {
        let ctx = self.chain.as_ref().map(|c| {
            (
                self.world.stamp(),
                self.rules_tag,
                c.ids.clone(),
                c.path.clone(),
            )
        });
        TuneCache {
            ctx,
            memo: std::mem::take(&mut self.memo),
            attempts: std::mem::take(&mut self.attempts),
        }
    }

    pub fn start(&mut self, id: ItemId, grab: Pt) -> Result<(), TuneError> {
        let (chain, chords) =
            crate::shove::tune_chain_of(self.world, id).ok_or(TuneError::NotMovable(id))?;
        self.grab = crate::geom::along_path(&chain.path, grab);
        self.memo.clear();
        self.attempts.clear();
        if let Some(c) = self.carried.take() {
            let fits = c.ctx.as_ref().is_some_and(|(stamp, tag, ids, path)| {
                *stamp == self.world.stamp()
                    && *tag == self.rules_tag
                    && *ids == chain.ids
                    && *path == chain.path
            });
            if fits {
                (self.memo, self.attempts) = (c.memo, c.attempts);
            }
        }
        self.net_items = self
            .world
            .iter()
            .filter(|it| it.net == chain.net)
            .map(|it| it.id)
            .collect();
        self.net_items.sort_unstable();
        self.chain = Some(chain);
        self.chords = chords;
        self.last = None;
        self.cursor = None;
        self.pending = false;
        Ok(())
    }

    /// Did the last update evaluate every placement it needed (not stopped at
    /// [`Self::effort_budget`])? A pending session refines on further updates at the same cursor
    /// (the editor's idle frames) or at once with [`Self::settle`].
    pub fn is_settled(&self) -> bool {
        !self.pending
    }

    /// Finishes the last update without the effort cap (its result is then exactly that of an
    /// unbudgeted update at that cursor).
    pub fn settle(&mut self) -> Result<&ChainTune, TuneError> {
        let c = self.cursor.ok_or(TuneError::NotTuning)?;
        if !self.pending {
            return self.last.as_ref().ok_or(TuneError::NotTuning);
        }
        let b = self.effort_budget.take();
        let r = self.update(c).map(|_| ());
        self.effort_budget = b;
        r?;
        self.last.as_ref().ok_or(TuneError::NotTuning)
    }

    /// Placements reused from earlier updates / placed afresh since the session was created
    /// (see DESIGN §3.28).
    pub fn memo_stats(&self) -> (usize, usize) {
        (self.memo.hits, self.memo.misses)
    }

    fn config(&self) -> TuneConfig {
        let clip = self.clip_to_target;
        (self.settings, self.target.to_bits(), self.shove, clip)
    }

    /// [`Self::tune_window`] through the session's placement cache.
    fn tune_window_memo(
        &mut self,
        s0: f64,
        s1: f64,
        rev: bool,
        placement: Placement,
        allow_shove: bool,
    ) -> Option<ChainTune> {
        let mut memo = std::mem::take(&mut self.memo);
        let cfg = self.config();
        if !memo.same_cfg(&cfg) {
            self.attempts.clear();
        }
        memo.check(cfg);
        let t = memo.try_get_or(window_key(s0, s1, rev, placement, allow_shove), || {
            self.tune_window(s0, s1, rev, placement, allow_shove)
        });
        self.memo = memo;
        t
    }

    /// [`Self::tune_window_memo`] under the update's effort cap: `None` (not placed) when the
    /// placement is not cached and the update has spent `budget` already (counted from
    /// `start`, the thread's effort when the update began).
    #[allow(clippy::too_many_arguments)]
    fn tune_window_capped(
        &mut self,
        s0: f64,
        s1: f64,
        rev: bool,
        placement: Placement,
        allow_shove: bool,
        start: u64,
        have: bool,
    ) -> Option<ChainTune> {
        let key = window_key(s0, s1, rev, placement, allow_shove);
        let cfg = self.config();
        let cached = self.memo.cfg.as_ref() == Some(&cfg) && self.memo.contains(&key);
        let _ = have;
        if let (Some(b), false) = (self.effort_budget, cached) {
            if effort_since(start) >= b {
                return None;
            }
        }
        self.attempts
            .set_cap(self.effort_budget.map(|b| (start, b)));
        self.tune_window_memo(s0, s1, rev, placement, allow_shove)
    }

    pub fn is_tuning(&self) -> bool {
        self.chain.is_some()
    }

    /// Length of the chain before tuning.
    pub fn base_length(&self) -> Option<f64> {
        self.chain
            .as_ref()
            .map(|c| path_length(&c.path) + chord_excess(&c.path, &self.chords))
    }

    pub fn update(&mut self, cursor: Pt) -> Result<&ChainTune, TuneError> {
        let chain = self.chain.as_ref().ok_or(TuneError::NotTuning)?;
        let path = &chain.path;
        let total = path_length(path);
        let s = self.settings;
        let spacing = s.spacing as f64;
        let c = crate::geom::along_path(path, cursor);
        let (s0, s1) = (self.grab.min(c), self.grab.max(c));
        // stroke coherence (run 21): the placement is greedy from the start of the region, so
        // it runs from the grab point – with the cursor before the grab point (in chain
        // order) on the reversed region – and the bumps stay put while the cursor moves
        let rev = c < self.grab;
        if !self.clip_to_target {
            self.cursor = Some(cursor);
            return Ok(self.update_fill(s0, s1, rev));
        }
        // with anchored bumps the region opens once it can hold the bumps the target needs
        // (else the result flips from `Reached` to a short region and back while the cursor
        // opens the region)
        let open = if self.anchor_bumps {
            let base = total + chord_excess(path, &self.chords);
            (4.0 * spacing).max(region_needed(&s, self.target - base))
        } else {
            4.0 * spacing
        };
        let windows = window_candidates(s0, s1, self.grab, total, rev, open, self.anchor_bumps);
        let scan = if self.anchor_bumps {
            scan_windows(s0, s1, self.grab, total, rev, open, spacing)
        } else {
            Vec::new()
        };
        // every stretch by walkaround first, then with the shove stage (run 22: a shove is
        // used only when no stretch reaches the target without one – else the stroke jumps
        // between pushed and unpushed neighbours)
        let mut best: Option<(f64, ChainTune)> = None;
        let start = effort_mark();
        self.cursor = Some(cursor);
        self.pending = false;
        'phases: for allow_shove in [false, true] {
            if allow_shove && self.shove.is_none() {
                break;
            }
            if !allow_shove {
                // the scanned stretches count only when they reach the target
                for &(a, b, rev, placement) in &scan {
                    let Some(t) =
                        self.tune_window_capped(a, b, rev, placement, false, start, best.is_some())
                    else {
                        self.pending = true;
                        break 'phases;
                    };
                    if t.result.status == TuneStatus::Reached {
                        best = Some((0.0, t));
                        break 'phases;
                    }
                }
            }
            for &(a, b, rev, placement) in &windows {
                let Some(t) = self.tune_window_capped(
                    a,
                    b,
                    rev,
                    placement,
                    allow_shove,
                    start,
                    best.is_some(),
                ) else {
                    self.pending = true;
                    break 'phases;
                };
                let miss = match t.result.status {
                    TuneStatus::Short { missing } => missing,
                    _ => 0.0,
                };
                if best.as_ref().is_none_or(|(m, _)| miss < *m - s.tolerance) {
                    best = Some((miss, t));
                }
                if miss <= s.tolerance {
                    break 'phases;
                }
            }
        }
        // pending without a result of its own: the previous result stays on screen, or – on
        // the first update – the untuned chain (nothing changed yet)
        if best.is_some() || !self.pending {
            self.last = best.map(|(_, t)| t);
        } else if self.last.is_none() {
            self.last = Some(self.untuned());
        }
        Ok(self.last.as_ref().unwrap())
    }

    /// The chain as it is, with no pattern.
    fn untuned(&self) -> ChainTune {
        let chain = self.chain.as_ref().expect("tuning");
        let length = path_length(&chain.path) + chord_excess(&chain.path, &self.chords);
        let miss = self.target - length;
        ChainTune {
            result: TuneResult {
                path: chain.path.clone(),
                length,
                status: if miss.abs() <= self.settings.tolerance {
                    TuneStatus::Reached
                } else if miss > 0.0 {
                    TuneStatus::Short { missing: miss }
                } else {
                    TuneStatus::Long { excess: -miss }
                },
                bumps: 0,
                arcs: Vec::new(),
            },
            removed: Vec::new(),
            added: Vec::new(),
            arcs: Vec::new(),
            shoved_chains: 0,
            shove: Default::default(),
            shove_attempts: 0,
        }
    }

    /// One placement on the stretch `s0..s1` of the chain (`rev`: packed from `s1` backwards;
    /// `spread`: bumps spread over the stretch), incl. the shove stage.
    fn tune_window(
        &self,
        s0: f64,
        s1: f64,
        rev: bool,
        placement: Placement,
        allow_shove: bool,
    ) -> Option<ChainTune> {
        let wkey = window_key(s0, s1, rev, placement, allow_shove);
        // run 79: the walkaround placement does not depend on whether the window may shove –
        // the shoving window replays the placement of its walkaround twin
        let wkey_walk = window_key(s0, s1, rev, placement, false);
        let chain = self.chain.as_ref().expect("tuning");
        let path = &chain.path;
        let total = path_length(path);
        let (s, goal) = self.aim(total);
        let s = &s;
        let spacing = s.spacing as f64;
        let middle = crate::geom::sub_path(path, s0, s1);
        let middle_rev: Vec<Pt> = middle.iter().rev().copied().collect();
        let mut ov = Overlay::new(self.world);
        for i in &chain.ids {
            ov.remove(*i);
        }
        // the rest of the own chain as foreign copper, kept a spacing away from the region
        for (a, b) in [(0.0, s0 - spacing), (s1 + spacing, total)] {
            if b - a > 1.0 {
                let rest = crate::geom::sub_path(path, a, b);
                for w in rest.windows(2) {
                    ov.add(Item {
                        id: 0,
                        net: crate::item::NO_NET,
                        ..chain_seg(chain, &self.chords, w[0], w[1])
                    });
                }
            }
        }
        // lengths as exported: original arc chords count as their arcs; the middle is tuned as
        // a polyline, its arc chords assumed kept (a bumped corner gives back < 1 µm per arc)
        let mid_excess = chord_excess(&middle, &self.chords);
        let fixed = total + chord_excess(path, &self.chords) - path_length(&middle) - mid_excess;
        let tune = |obs: &dyn Obstacles, s: &MeanderSettings, goal: f64, placement: Placement| {
            let mut result = if rev {
                // same sides as unreversed: left of the reversed path is right of the chain
                let sr = MeanderSettings {
                    left_first: !s.left_first,
                    ..*s
                };
                let r = tune_path_retried(
                    obs,
                    self.cp,
                    &middle_rev,
                    chain.width,
                    chain.net,
                    chain.layer,
                    goal - fixed - mid_excess,
                    &sr,
                    placement,
                );
                reversed(r)
            } else {
                tune_path_retried(
                    obs,
                    self.cp,
                    &middle,
                    chain.width,
                    chain.net,
                    chain.layer,
                    goal - fixed - mid_excess,
                    s,
                    placement,
                )
            };
            // splice the tuned region back into the chain
            let mut full = crate::geom::sub_path(path, 0.0, s0);
            full.extend_from_slice(&result.path);
            full.extend(crate::geom::sub_path(path, s1, total));
            if result.arcs.is_empty() {
                crate::geom::simplify(&mut full);
            } else {
                full.dedup();
            }
            // original chords that became chords of a result arc count once (as that arc)
            let own = own_chords(&self.chords, &result.arcs);
            let excess: f64 = full
                .windows(2)
                .map(|w| crate::reround::chord_key(w[0], w[1]))
                .filter(|k| !own.contains(k))
                .filter_map(|k| self.chords.get(&k))
                .sum();
            result.length = length_with_arcs(&full, &result.arcs) + excess;
            result.path = full;
            // status against the session target (a retry tunes to a lower goal)
            let miss = self.target - result.length;
            result.status = if miss.abs() <= s.tolerance {
                TuneStatus::Reached
            } else if miss > 0.0 {
                TuneStatus::Short { missing: miss }
            } else {
                TuneStatus::Long { excess: -miss }
            };
            result
        };
        let _pw = crate::prof::scope(if allow_shove {
            "tune.window_shove"
        } else {
            "tune.window"
        });
        // the walkaround placement and every shove attempt memoised by stretch and attempt
        // (run 33, `AttemptMemo`): a stretch the effort cap stopped resumes on the next update
        let (base, _) =
            self.attempts
                .get_or(attempt_key(wkey_walk, false, false, s, goal), || {
                    let result = tune(&ov, s, goal, placement);
                    let t = ChainTune {
                        arcs: new_arcs(chain, &result.arcs),
                        added: chain_segs(chain, &self.chords, &result.path, &result.arcs),
                        result,
                        removed: chain.ids.clone(),
                        shoved_chains: 0,
                        shove: Default::default(),
                        shove_attempts: 0,
                    };
                    ((Some(t), false), 0)
                })?;
        let mut out = base.0.expect("walkaround placement");
        let attempts = std::cell::Cell::new(0usize);
        let shove = if allow_shove { self.shove } else { None };
        if let (Some(ss), TuneStatus::Short { missing }) = (shove, out.result.status.clone()) {
            // vias fixed first (the meanders avoid them), then free vias pushed as well; run 59:
            // then both again with the bumps on the other side first (against fixed copper only
            // both sides are free – the preferred side always won, even where its shove fails)
            let flipped = MeanderSettings {
                left_first: !s.left_first,
                ..*s
            };
            for (vias, s) in [(false, s), (true, s), (false, &flipped), (true, &flipped)] {
                let fixed_view = FixedOnly { inner: &ov, vias };
                let have = match out.result.status {
                    TuneStatus::Short { missing } => missing,
                    _ => break,
                };
                // bumps the last placement found (none at the full target: no lower or fewer
                // bumps fit either – the placement already tries every amplitude down to the
                // minimum at every position)
                let placed = std::cell::Cell::new(0);
                let attempt_fresh = |sm: &MeanderSettings, goal: f64| -> Option<ChainTune> {
                    // pushing free vias: spread bumps leave the vias room between them (packed
                    // bumps cluster the vias, the shove fails)
                    let _pp = crate::prof::scope("tune.att_place");
                    let r = tune(
                        &fixed_view,
                        sm,
                        goal,
                        if vias { Placement::Spread } else { placement },
                    );
                    placed.set(r.bumps);
                    let better = match r.status {
                        TuneStatus::Reached => true,
                        TuneStatus::Short { missing: m } => m < have - s.tolerance,
                        TuneStatus::Long { .. } => false,
                    };
                    if !better {
                        return None;
                    }
                    attempts.set(attempts.get() + 1);
                    effort_add_as(
                        EffortKind::Shove,
                        SHOVE_SEGMENT_EFFORT * r.path.len() as u64,
                    );
                    drop(_pp);
                    crate::prof::count("tune.att_head_n", r.path.len() as f64);
                    let _ps = crate::prof::scope("tune.att_shove");
                    charged_shove(|| {
                        shove_tuned(
                            self.world,
                            self.cp,
                            chain,
                            &self.chords,
                            &self.net_items,
                            r,
                            sm,
                            ss,
                        )
                    })
                };
                let attempt = |sm: &MeanderSettings, goal: f64| -> Option<ChainTune> {
                    let key = attempt_key(wkey, true, vias, sm, goal);
                    let ((t, tried), bumps) = self.attempts.get_or(key, || {
                        let a0 = attempts.get();
                        let t = attempt_fresh(sm, goal);
                        // whether a shove was tried: counted below on every replay as well
                        let tried = attempts.get() > a0;
                        attempts.set(a0);
                        ((t, tried), placed.get())
                    })?;
                    placed.set(bumps);
                    attempts.set(attempts.get() + tried as usize);
                    t
                };
                // full target first; when that shove fails, lower / fewer bumps
                if let Some(t) = attempt(s, self.target).or_else(|| {
                    if placed.get() == 0 {
                        return None;
                    }
                    retry_shove(s, self.target, self.target - missing, attempt, |t| match t
                        .result
                        .status
                    {
                        TuneStatus::Short { missing } => missing,
                        _ => 0.0,
                    })
                }) {
                    out = t;
                }
            }
        }
        if self.attempts.stopped() {
            return None;
        }
        out.shove_attempts = attempts.get();
        Some(out)
    }

    /// One transaction (chain replaced by the tuned chain); `None` if nothing was added. When
    /// the chain spans imported arcs, their chord runs left in place are rebuilt into sub-arcs
    /// of the original circles ([`crate::reround::reround_arcs`]; exported at the arc's width).
    pub fn commit(&mut self) -> Option<crate::router::Transaction> {
        if self.pending {
            self.settle().ok()?;
        }
        let t = self.last.take()?;
        self.chain = None;
        let chords = std::mem::take(&mut self.chords);
        if t.result.bumps == 0 {
            return None;
        }
        let tx = crate::router::Transaction {
            added: t.added,
            removed: t.removed,
            arcs: t.arcs,
            ..Default::default()
        };
        Some(if chords.is_empty() {
            tx
        } else {
            crate::reround::reround_arcs(&tx, self.world, self.cp)
        })
    }

    pub fn cancel(&mut self) {
        self.chain = None;
        self.chords.clear();
        self.last = None;
        self.memo.clear();
        self.attempts.clear();
        self.cursor = None;
        self.pending = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gen::Rng;

    /// Run 90: whenever [`legs_blocked`] refuses the legs of a lower bump, every corner bump at
    /// the same corner, entry and chamfer with a height ≥ that one has an inner outline closer
    /// than the spacing to the refusing straight-bump segments (so `place_corners`' check would
    /// refuse it too) – octilinear and any-angle corners, outside and inside, 45° and 90°.
    #[test]
    fn pruned_corner_bumps_are_refused() {
        let mut rng = Rng::new(90);
        let (mut blocked, mut checked) = (0, 0);
        for _ in 0..4000 {
            // micrometre-sized bumps (rounding at its worst) and board-sized ones
            let k: i64 = if rng.chance(50) { 1 } else { 100 };
            let o = Pt::new(rng.range(-50_000, 50_000), rng.range(-50_000, 50_000));
            let len = (k * rng.range(800_000, 3_000_000)) as f64;
            // incoming direction and a 45° / 90° turn, octilinear or not
            let a0 = if rng.chance(60) {
                (rng.range(0, 8) as f64) * std::f64::consts::FRAC_PI_4
            } else {
                rng.range(0, 6283) as f64 / 1000.0
            };
            let turn = if rng.chance(50) { 1.0 } else { 2.0 } * std::f64::consts::FRAC_PI_4;
            let a1 = a0 + if rng.chance(50) { turn } else { -turn };
            let p0 = Pt::new(o.x - (len * a0.cos()).rnd(), o.y - (len * a0.sin()).rnd());
            let p2 = Pt::new(o.x + (len * a1.cos()).rnd(), o.y + (len * a1.sin()).rnd());
            let path = [p0, o, p2];
            let spacing = (k * rng.range(150_000, 400_000)) as f64;
            let c = (k * rng.range(20_000, 120_000)) as f64;
            let s = rng.range(2 * c as i64 + 10_000 * k, 700_000 * k) as f64;
            let inside = rng.chance(30);
            let h_ref = rng.range(2 * c as i64 + 20, 2 * c as i64 + 600_000 * k) as f64;
            // a few straight-bump-like segments near the corner
            let placed: Vec<Vec<Pt>> = (0..3)
                .map(|_| {
                    let q = Pt::new(
                        o.x + k * rng.range(-900_000, 900_000),
                        o.y + k * rng.range(-900_000, 900_000),
                    );
                    let r = Pt::new(
                        q.x + k * rng.range(-400_000, 400_000),
                        q.y + k * rng.range(-400_000, 400_000),
                    );
                    vec![q, r]
                })
                .collect();
            let boxes: Vec<crate::geom::BBox> = placed
                .iter()
                .map(|q| crate::geom::BBox::of_all(q))
                .collect();
            let frame = corner_frame(&path, 1);
            if !legs_blocked(frame, o, inside, s, h_ref, c, &placed, &boxes, spacing) {
                continue;
            }
            blocked += 1;
            for j in 0..6 {
                let h = h_ref + j as f64 * (k * rng.range(0, 200_000)) as f64;
                let cb = CornerBump {
                    at: 1,
                    s,
                    h,
                    c,
                    inside,
                };
                let sh = corner_shape(&path, &cb, false);
                if sh.pts.len() < 3 {
                    continue;
                }
                checked += 1;
                let ff = FarFrom::new(&sh.pts[sh.inner.0..=sh.inner.1], spacing);
                assert!(
                    placed.iter().any(|w| !ff.far(w[0], w[1])),
                    "pruned bump {cb:?} clears: path {path:?}, spacing {spacing}, h_ref {h_ref}"
                );
            }
        }
        assert!(blocked > 300 && checked > 1000, "{blocked} / {checked}");
    }
}
